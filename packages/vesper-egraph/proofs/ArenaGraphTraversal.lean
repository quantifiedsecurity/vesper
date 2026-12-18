namespace Vesper.ArenaCorrespondence
open TableEquations

variable (p : Pass) (a : Ast)

theorem attempt_sufficient (body : UInt32) (n : Nat)
    (done : ∀ r, «production_proposal$fuel» (m := Option) (n+2) .Search r = some (p.propose r)) :
    boundAttempt p a body (n+8) = some (p.step a body) := by
  rw [attempt_exact]
  unfold boundAttempt
  cases tail : tail_at a.exprs.items a.lists.items p.syn body with
  | none =>
    simp only [«bound_attempt_body$fuel», «$block_bound_attempt_body_0$fuel»,
      «$block_bound_attempt_body_2$fuel», tail]
    rfl
  | some id =>
    cases request : interner_request a p.k p.rows p.syn p.keys id with
    | none =>
      simp only [«bound_attempt_body$fuel», «$block_bound_attempt_body_0$fuel»,
        «$block_bound_attempt_body_3$fuel», «$block_bound_attempt_body_1$fuel»,
        «$block_bound_attempt_body_6$fuel», tail, request]
      rfl
    | some r =>
      simp only [«bound_attempt_body$fuel», «$block_bound_attempt_body_0$fuel»,
        «$block_bound_attempt_body_3$fuel», «$block_bound_attempt_body_1$fuel»,
        «$block_bound_attempt_body_7$fuel», «$block_bound_attempt_body_5$fuel», tail, request,
        done, Option.bind_eq_bind, Option.bind_some]
      cases p.propose r <;> rfl

/-- Seven frames enter the checked search through production_proposal. -/
def proposalDepth : Nat := searchDepth + 7

theorem attempt_at (body : UInt32) (n : Nat) (go : p.propose = checked_candidate)
    (enough : proposalDepth+6 ≤ n) :
    boundAttempt p a body n = some (p.step a body) := by
  unfold proposalDepth searchDepth at enough
  obtain ⟨m, rfl⟩ : ∃ m, n = m+8 := ⟨n-8, by omega⟩
  apply attempt_sufficient
  intro r
  rw [go, show m+2 = (m+2-proposalDepth)+searchDepth+7 by
    unfold proposalDepth searchDepth
    omega]
  exact proposal_complete _ r

theorem traversal_budget {r : ModuleRows} {start limit : UInt64} {xs : List RowVisit}
    (go : p.propose = checked_candidate) (trace : BodyTrace r limit start xs) :
    ∃ need : Nat, ∀ a c, p.read a = r → ∀ n ≥ need,
      boundLoop p a start limit c n = some (drive p xs a c) := by
  induction trace with
  | @done i next cost scan =>
    refine ⟨max cost 2 + 1, ?_⟩
    intro a c stable n enough
    obtain ⟨m, rfl⟩ : ∃ m, n = m+1 := ⟨n-1, by omega⟩
    rw [bound_next, stable, scan_result scan, ite_eq_left (by omega)]
    obtain ⟨j, rfl⟩ : ∃ j, m = j+2 := ⟨m-2, by omega⟩
    rfl
  | @hit i next cost b xs scan tail ih =>
    obtain ⟨need, ih⟩ := ih
    refine ⟨max (max cost (need+4)) (proposalDepth+8) + 1, ?_⟩
    intro a c stable n enough
    obtain ⟨m, rfl⟩ : ∃ m, n = m+1 := ⟨n-1, by omega⟩
    rw [bound_next, stable, scan_result scan, ite_eq_left (by omega)]
    simp only [Option.bind_some, bound_visit, ite_eq_left (show 4 ≤ m by omega),
      attempt_at p a b _ go (show proposalDepth+6 ≤ m-2 by omega)]
    exact ih _ _ ((attempt_frame ..).trans stable) _ (by omega)

open _root_.Lookup.Vesper.InternerProof

theorem operators_budget (a : Ast) (rows : Array TypeRow) (ids : Option (UInt32 × UInt32)) :
    ∃ need result, ∀ n ≥ need,
      «bound_specialize_operators$fuel» (m := Option) n a rows ids .Search = some result ∧
      «specialize_operators$fuel» (m := Option) n a rows ids checked_candidate = some result := by
  cases ids with
  | none =>
    refine ⟨6, (false, a), ?_⟩
    intro n enough
    rw [← Nat.sub_add_cancel enough]
    exact ⟨(bound_select a (n-6) rows 0 0).2, (specialize_fuel a rows checked_candidate 0 0 (n-6+2)).2⟩
  | some pair =>
    obtain ⟨le, add⟩ := pair
    let p := operatorPass rows checked_candidate le add
    obtain ⟨xs, trace⟩ := body_trace_total (p.read a) 0 a.m_items.size.toUInt64
    obtain ⟨need, run⟩ := traversal_budget p rfl trace
    obtain ⟨cost, regular⟩ := pass_budget p trace
    refine ⟨max need cost+6, drive p xs a false, ?_⟩
    intro n enough
    obtain ⟨m, rfl⟩ : ∃ m, n = m+6 := ⟨n-6, by omega⟩
    rw [(bound_select a m rows le add).1]
    refine ⟨run a false rfl m (by omega), ?_⟩
    rw [(specialize_fuel a rows checked_candidate le add (m+2)).1]
    have rhs := regular a false rfl m
    rw [ite_eq_left (by omega)] at rhs
    exact rhs

/-- No shape, type-code validity or matching-body hypothesis is
necessary for termination of the closed traversal. For each input,
all sufficiently deep runs return the same answer. The higher-order
checker starts one frame later. Its lookup starts after both entry
frames and its proposal calls the checked candidate directly. -/
theorem closed_sufficient (a : Ast) (codes : Array UInt64) {capacity : UInt64} {initial : Lookup.Vesper.Interner}
    {history : List String} (start : Initializes capacity initial)
    (added : Added initial history (lookupTable a.names)) :
    ∃ need result, ∀ n ≥ need, «closed_specialize_tail_arenas$fuel» (m := Option) n a codes =
      some result ∧
      «specialize_checked$fuel» (m := Option) (n-1) a codes (lookupFrom emptyBase (n-2)) checked_candidate =
        some result := by
  let table := finished codes (appended codes (rowCount codes) true #[])
  obtain ⟨lookupLimit, lookup⟩ := history_lookup a start added emptyBase
  obtain ⟨scanLimit, result, scan⟩ := operators_budget a table.2 (historyIds history)
  let need := max (3 * rowCount codes + 4) (max lookupLimit scanLimit)
  refine ⟨need+2, ?_⟩
  by_cases guard : (table.1 && «Arena::len» a.effect_decls != 0) = true
  · refine ⟨((result.1, table.2), result.2), ?_⟩
    intro n enough
    obtain ⟨m, rfl⟩ : ∃ m, n = m+2 := ⟨n-2, by omega⟩
    unfold need at enough
    have ids := lookup m (by omega)
    have calls := scan m (by omega)
    rw [closed_run, Nat.add_sub_cancel, show m+2-1 = m+1 by omega, entry_fuel,
      checked_type_rows_exact, ite_eq_left (by omega)]
    change (some table).bind _ = _ ∧ (some table).bind _ = _
    simp only [Option.bind_eq_bind, Option.bind_some, guard, ↓reduceIte, ids.1, ids.2, calls.1, calls.2]
    exact ⟨rfl, rfl⟩
  · refine ⟨((false, table.2), a), ?_⟩
    intro n enough
    obtain ⟨m, rfl⟩ : ∃ m, n = m+2 := ⟨n-2, by omega⟩
    unfold need at enough
    rw [closed_run, show m+2-1 = m+1 by omega, entry_fuel,
      checked_type_rows_exact, ite_eq_left (by omega)]
    change (some table).bind _ = _ ∧ (some table).bind _ = _
    simp only [Option.bind_some, guard]
    exact ⟨rfl, rfl⟩

end Vesper.ArenaCorrespondence

namespace Vesper.ArenaCorrespondence
open TableEquations
open _root_.Lookup.Vesper.InternerProof

-- Retain the outer failure channel for malformed returns and machine faults.
-- The two scope words remain in the caller, outside the four-word leaf ABI.
def linkedPlan (caller : Caller) (r : ArenaRequest) : Option (Option ArenaBump) :=
  (callLinked r.cursor r.bytes r.limit r.alignment caller).map fun result =>
    result.map fun (address, next, work) => ArenaBump.mk r.handler r.token address next work

theorem linked_candidate (caller : Caller) (r : ArenaRequest) :
    linkedPlan caller r = some (checked_candidate r) := by
  rw [linkedPlan, linked_dispatch, dispatch_exact, candidate_guard]
  split
  · rename_i ok
    obtain ⟨_, handler, token, _⟩ := (check_exact _ _).mp ok
    simp only [Option.map_some, ← handler, ← token]
  · rfl

theorem generated_linked (caller : Caller) (r : ArenaRequest) (depth : Nat)
    (enough : proposalDepth ≤ depth) :
    «production_proposal$fuel» (m := Option) depth .Search r = linkedPlan caller r := by
  obtain ⟨n, rfl⟩ : ∃ n, depth = n + searchDepth + 7 :=
    ⟨depth - proposalDepth, by unfold proposalDepth at *; omega⟩
  exact (proposal_complete n r).trans (linked_candidate caller r).symm

def nativePlan (choose : ArenaRequest → Caller) (r : ArenaRequest) : Option ArenaBump :=
  (linkedPlan (choose r) r).get (by rw [linked_candidate]; rfl)

theorem closed_linked (a : Ast) (codes : Array UInt64) {capacity : UInt64}
    {initial : Lookup.Vesper.Interner} {history : List String}
    (start : Initializes capacity initial) (added : Added initial history (lookupTable a.names)) :
    ∃ need result, ∀ n ≥ need, ∀ choose,
      «closed_specialize_tail_arenas$fuel» (m := Option) n a codes = some result ∧
      «specialize_checked$fuel» (m := Option) (n-1) a codes (lookupFrom emptyBase (n-2))
        (nativePlan choose) = some result := by
  obtain ⟨need, result, stable⟩ := closed_sufficient a codes start added
  refine ⟨need, result, ?_⟩
  intro n enough choose
  have same : nativePlan choose = checked_candidate := by
    funext r
    simp only [nativePlan, linked_candidate, Option.get_some]
  rw [same]
  exact stable n enough

/-- Count successful publications, including earlier writes in the same
traversal. A rejected visit cannot contribute any rows. -/
def PublicationCount (before : Ast) (prior : Bool) (out : Bool × Ast) : Prop :=
  ∃ writes : Nat,
    out.2.exprs.items.size = before.exprs.items.size + 5 * writes ∧
    out.2.lits.items.size = before.lits.items.size + 2 * writes ∧
    (writes = 0 → out.2 = before) ∧
    (out.1 = false ↔ prior = false ∧ writes = 0)

theorem count_zero (a : Ast) (prior : Bool) : PublicationCount a prior (prior, a) :=
  ⟨0, rfl, rfl, fun _ => rfl, fun h => ⟨h,rfl⟩, fun h => h.1⟩

theorem count_visits (p : Pass) {n xs a prior out} (trace : BoundRun p n xs a prior out)
    (fits : FitsAst a) : PublicationCount a prior out := by
  induction trace with
  | done => exact count_zero _ _
  | @visit n j body a prior xs out attempt rest ih =>
    let q := boundPass p (n-9)
    obtain ⟨width, step⟩ := attempt_result q a body fits
    have suffix : PublicationCount (q.step a body).2 ((q.step a body).1 || prior) out := ih width
    split at step
    · rename_i hit
      obtain ⟨b, published⟩ := step
      obtain ⟨id, r, _, _, applied⟩ := publish_selected a q.k q.rows q.syn q.keys body b _ published
      rw [interner_install_exact] at applied
      obtain ⟨accepted, result⟩ := Prod.mk.inj applied
      obtain ⟨_, nodes, values⟩ := install_growth q.rows q.syn b _ _ _ _ _ _ _ _ _ _ accepted
      rw [hit, ← result] at suffix
      obtain ⟨k, exprs, lits, _, flag⟩ := suffix
      dsimp only at exprs lits
      refine ⟨k+1, ?_, ?_, by omega, ?_⟩
      · rw [exprs,nodes,Nat.mul_succ]
        omega
      · rw [lits,values,Nat.mul_succ]
        omega
      · simpa using flag
    · rename_i miss
      rw [step, Bool.eq_false_iff.mpr miss, Bool.false_or] at suffix
      exact suffix

theorem count_selection (a : Ast) (rows : Array TypeRow) (pair : Option (UInt32 × UInt32))
    (n : Nat) (fits : FitsAst a) {out}
    (run : «bound_specialize_operators$fuel» (m := Option) (n+4) a rows pair .Search = some out) :
    PublicationCount a false out := by
  cases pair with
  | none =>
    change some (false,a) = some out at run
    rw [← Option.some.inj run]
    exact count_zero _ _
  | some pair =>
    obtain ⟨le,add⟩ := pair
    match n with
    | 0 | 1 => contradiction
    | k+2 =>
      rw [(bound_select a k rows le add).1] at run
      let p := selectedPass rows le add k
      obtain ⟨xs, trace⟩ := body_trace_total (p.read a) 0 a.m_items.size.toUInt64
      exact count_visits p (bound_trace p trace a false rfl k out run) fits

/-- No source grammar, name history, valid type encoding or sufficient
depth premise. Every completed refusal leaves the whole AST unchanged.
Every changed result reports the exact growth of both backing arrays. -/
theorem closed_growth (a : Ast) (codes : Array UInt64) (budget : Nat) (fits : FitsAst a)
    {changed : Bool} {rows : Array TypeRow} {after : Ast}
    (run : «closed_specialize_tail_arenas$fuel» (m := Option) budget a codes =
      some ((changed,rows),after)) : PublicationCount a false (changed,after) := by
  match budget with
  | 0 | 1 => contradiction
  | n+2 =>
    rw [closed_run] at run
    simp only [Option.bind_eq_bind, Option.bind_eq_some_iff] at run
    obtain ⟨table, read, hit⟩ := run
    split at hit
    · rw [Option.bind_eq_some_iff] at hit
      obtain ⟨pair, _, hit⟩ := hit
      rw [Option.bind_eq_some_iff] at hit
      obtain ⟨out, selected, answer⟩ := hit
      rw [checked_type_rows_exact] at read
      split at read
      · rename_i enough
        obtain ⟨k,rfl⟩ : ∃ k, n = k+4 := ⟨n-4, by omega⟩
        obtain ⟨c,t⟩ := out
        cases answer
        exact count_selection a table.2 pair k fits selected
      · contradiction
    · cases hit
      exact count_zero _ _

end Vesper.ArenaCorrespondence
