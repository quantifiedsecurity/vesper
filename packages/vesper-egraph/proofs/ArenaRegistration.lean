namespace Vesper.ArenaCorrespondence
open _root_.Lookup.Vesper.InternerProof

def historyIds (history : List String) : Option (UInt32 × UInt32) :=
  if "<=" ∈ history ∧ "+%" ∈ history then
    some ((history.eraseDups.idxOf "<=").toUInt32, (history.eraseDups.idxOf "+%").toUInt32)
  else none

/-- Only the recursive calls of the emitted operator lookup are opened.
At depth zero the caller can supply arbitrary results for them. -/
noncomputable def lookupFrom (init : Base) (depth : Nat) : OperatorLookup :=
  fun names => _root_.Lookup.Vesper.LookupEquations.openI (lookup init depth) (lookupTable names)

variable (a : Ast) {capacity : UInt64} {initial : Lookup.Vesper.Interner} {history : List String}

theorem history_lookup (start : Initializes capacity initial)
    (added : Added initial history (lookupTable a.names)) (base : Base) :
    ∃ limit, ∀ d ≥ limit,
      _root_.Lookup.Vesper.«arena_operator_ids$fuel» d (lookupTable a.names) = some (historyIds history) ∧
      lookupFrom base d a.names = historyIds history := by
  have ids := (registered_operators start added (historyIds history)).mpr rfl
  obtain ⟨⟨fuel, run⟩, ⟨depth, opened⟩⟩ := ids base
  exact ⟨fuel + depth, fun d ge => ⟨run d (by omega), Option.some.inj (opened d (by omega))⟩⟩

theorem history_selection (start : Initializes capacity initial)
    (added : Added initial history (lookupTable a.names)) (rows : Array TypeRow)
    (propose : Proposal) (n : Nat) :
    OperatorIds a.names (historyIds history) ∧
    (("<=" ∉ history ∨ "+%" ∉ history) →
      «specialize_operators$fuel» (m := Option) (n+4) a rows (historyIds history) propose =
        some (false, a) ∧
      ∀ k syn keys id, interner_request a k rows syn keys id = none) ∧
    (∀ k syn keys id r, interner_request a k rows syn keys id = some r →
      historyIds history = some (keys.le, keys.add) ∧
      let p := operatorPass rows propose keys.le keys.add
      «specialize_operators$fuel» (m := Option) (n+4) a rows (historyIds history) propose =
        «rewrite_module$fuel» (m := Option) n a p.k rows p.syn p.keys p.tag propose) := by
  have reg : Registered (lookupTable a.names) history := by
    simpa using registered_history (initialized_empty start) added
  have ready : ReadyLookup a.names := active_ready _ reg.1
  obtain ⟨ids, run, miss, found⟩ := operator_selection a rows propose ready n
  have eq : ids = historyIds history := (registered_operators start added ids).mp run
  subst ids
  refine ⟨run, ?_, found⟩
  intro absent
  have nothing : OperatorIds a.names none := (missing_registration start added).mpr absent
  exact (miss ((operator_ids_missing a.names ready).mp nothing)).2

theorem history_no_change (start : Initializes capacity initial)
    (added : Added initial history (lookupTable a.names)) (absent : "<=" ∉ history ∨ "+%" ∉ history)
    (base : Base) (codes : Array UInt64) (search : PlanSearch) :
    ∃ limit, ∀ d ≥ limit, ∀ n valid rows,
      «checked_type_rows$fuel» (m := Option) (n+4) codes = some (valid, rows) →
      «specialize_tail_arenas$fuel» (m := Option) (n+6) a codes (lookupFrom base d) search =
        some ((false, rows), a) := by
  obtain ⟨limit, hit⟩ := history_lookup a start added base
  refine ⟨limit, ?_⟩
  intro d ge n valid rows table
  let proposal := fun r => proposal .Search r search
  have skip := ((history_selection a start added rows proposal n).2.1 absent).1
  rw [plans_fuel a codes _ search (n+5), entry_fuel a codes _ _ (n+4), table]
  simp only [Option.bind_eq_bind, Option.bind, (hit d ge).2]
  split
  · rw [skip]
    rfl
  · rfl

theorem drive_names (p : Pass) (visits : List RowVisit) (c : Bool) (fit : FitsAst a) :
    (drive p visits a c).2.names = a.names := by
  induction visits generalizing a c with
  | nil => rfl
  | cons visit rest ih =>
    obtain ⟨fits, result⟩ := attempt_result p a visit.2 fit
    apply (ih _ _ fits).trans
    split at result
    · obtain ⟨b, h⟩ := result
      have frame := (publish_frame a p.k p.rows p.syn p.keys visit.2 b p.tag p.syn.absent).1
      rw [h] at frame
      exact frame
    · exact congrArg Ast.names result

/-- The very same lookup equations provide the actual callback for every
sufficiently deep unfolding. Successful visits retain the starting names
and the particular positions selected from that history. -/
theorem history_plans (start : Initializes capacity initial)
    (added : Added initial history (lookupTable a.names))
    (base : Base) (codes : Array UInt64) (search : PlanSearch)
    (size : codes.size < 2^64) (fit : a.m_items.size < 2^64) (width : FitsAst a) :
    ∃ limit, ∀ d ≥ limit, ∀ n rows after,
      «specialize_tail_arenas$fuel» (m := Option) (n+6) a codes (lookupFrom base d) search =
        some ((true, rows), after) →
      Prefix codes rows ∧ codes.size = rows.size * 3 ∧
      "<=" ∈ history ∧ "+%" ∈ history ∧
      let le := (history.eraseDups.idxOf "<=").toUInt32
      let add := (history.eraseDups.idxOf "+%").toUInt32
      let p := operatorPass rows (fun r => proposal .Search r search) le add
      ∃ xs, (∀ j b, (j, b) ∈ xs ↔ Eligible (p.read a) j b) ∧
        Executed p a.m_items.size.toUInt64 0 xs a false (true, after) ∧
        after.names = a.names ∧
        ∀ pre post j body, xs = pre ++ (j, body) :: post →
          let before := drive p pre a false
          before.2.names = a.names ∧
          _root_.Lookup.Vesper.«arena_operator_ids$fuel» d (lookupTable before.2.names) =
            some (some (le, add)) ∧
          ((p.step before.2 body).1 = true → ∀ caller cont,
            LinkedAttempt p before.2 body caller cont ∧
            ∃ id r b plan, tail_at before.2.exprs.items before.2.lists.items p.syn body = some id ∧
              interner_request before.2 p.k rows p.syn p.keys id = some r ∧
              search r (arena_candidate r) = some plan ∧ readPlan r plan = some b) := by
  obtain ⟨limit, lookup⟩ := history_lookup a start added base
  refine ⟨limit, ?_⟩
  intro d ge n rows after changed
  obtain ⟨pref, len, le, add, pair, xs, all, trace, each⟩ :=
    plans_linked a codes (lookupFrom base d) search size fit width n rows after changed
  obtain ⟨fuel, byHistory⟩ := lookup d ge
  rw [byHistory] at pair
  rw [pair] at fuel
  unfold historyIds at pair
  split at pair
  · next has =>
    obtain ⟨rfl, rfl⟩ := Prod.mk.inj (Option.some.inj pair)
    refine ⟨pref, len, has.1, has.2, xs, all, trace, ?_, ?_⟩
    · have ran := (execution_trace _ _ _ trace).2
      change (true, after).2.names = a.names
      rw [ran]
      exact drive_names a _ xs false width
    intro pre post j body split before
    have names : before.2.names = a.names := drive_names a _ pre false width
    refine ⟨names, by rw [names]; exact fuel, ?_⟩
    intro hit caller cont
    obtain ⟨linked, id, r, b, plan, tail, request, proposed, decoded, _⟩ :=
      each pre post j body split hit caller cont
    exact ⟨linked, id, r, b, plan, tail, request, proposed, decoded⟩
  · contradiction

end Vesper.ArenaCorrespondence
