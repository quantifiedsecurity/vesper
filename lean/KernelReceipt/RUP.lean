import Std.Tactic.BVDecide.LRAT.Actions
import Std.Tactic

/-! The RUP-only replay used for Coma receipts. Like `check_rup_validated`
in `packages/vesper-cert/src/lib.ves`, negate the whole candidate, reject
satisfied/competing hints and require the last hint to be a conflict. Each
derived clause is entailed by the original clauses (a stronger invariant
than the satisfiability preservation needed for general RAT).
-/
namespace Vesper.Kernel.RUP
open Std.Sat
open Std.Tactic.BVDecide.LRAT (IntAction)

abbrev Lit := Literal Nat
abbrev Clause := List Lit
private def opposite (l : Lit) : Lit := (l.1, !l.2)
def holds (a : Nat → Bool) (c : Clause) : Prop := ∃ l ∈ c, a l.1 = l.2
private def respects (a : Nat → Bool) (assigned : List Lit) : Prop :=
  ∀ l ∈ assigned, a l.1 = l.2

inductive Hint
  | reject | conflict | unit (lit : Lit)

private def scan (assigned : List Lit) (c : Clause) : Hint :=
  if c.any assigned.contains then .reject else
  match c.filter (fun l => !assigned.contains (opposite l)) with
  | [] => .conflict
  | x :: rest => if rest.all (· == x) then .unit x else .reject

/-- State of the single-pass loop in check_rup_validated. A pending
conflict means no unit has yet been found. Rejection ends the scan. -/
private noncomputable def visit (allowed : Bool → Bool → Bool → Bool) (assigned : List Lit)
    (pending : Hint) (l : Lit) : Hint :=
  let satisfied := assigned.contains l
  let falsified := !satisfied && assigned.contains (opposite l)
  let competing := match pending with
    | .unit old => old != l
    | _ => false
  match pending with
  | .reject => .reject
  | _ =>
    if allowed satisfied falsified competing then
      if falsified then pending else .unit l
    else .reject

private noncomputable def remaining (assigned : List Lit) (pending : Hint) (c : Clause) : Hint :=
  match pending with
  | .reject => .reject
  | .conflict => scan assigned c
  | .unit old =>
    if c.any assigned.contains then .reject else
      if (c.filter (fun l => !assigned.contains (opposite l))).all (· == old)
      then .unit old else .reject

private theorem visit_spec (allowed : Bool → Bool → Bool → Bool)
    (spec : ∀ s f c, allowed s f c = (!s && (f || !c))) (assigned : List Lit)
    (pending : Hint) (l : Lit) (tail : Clause) :
    remaining assigned (visit allowed assigned pending l) tail =
      remaining assigned pending (l :: tail) := by
  cases pending with
  | reject => rfl
  | conflict =>
    cases hs : assigned.contains l <;> cases hf : assigned.contains (opposite l) <;>
      simp only [visit, spec, hs, hf, remaining, scan, List.any_cons, List.filter_cons,
        Bool.false_or, Bool.true_or, Bool.not_false, Bool.not_true, Bool.true_and, Bool.false_and,
        ite_true, Bool.false_eq_true, ite_false]
  | unit old =>
    by_cases eq : old = l
    · subst old
      cases hs : assigned.contains l <;> cases hf : assigned.contains (opposite l) <;>
        simp only [visit, spec, hs, hf, remaining, List.any_cons, List.filter_cons,
          Bool.false_or, Bool.true_or, Bool.not_false, Bool.not_true, Bool.true_and, Bool.false_and,
          ite_true, Bool.false_eq_true, ite_false, bne_self_eq_false, List.all_cons, beq_self_eq_true]
    · cases hs : assigned.contains l <;> cases hf : assigned.contains (opposite l) <;>
        simp only [visit, spec, hs, hf, remaining, List.any_cons, List.filter_cons, Bool.false_or] <;>
        simp [eq, Ne.symm eq]

/-- For every assignment and occurrence order, including repeated units,
the streaming loop agrees with the independent filter-based rule. -/
theorem scan_eq_fold (allowed : Bool → Bool → Bool → Bool)
    (spec : ∀ s f c, allowed s f c = (!s && (f || !c))) (assigned : List Lit)
    (c : Clause) :
    c.foldl (visit allowed assigned) .conflict = scan assigned c := by
  suffices ∀ pending, c.foldl (visit allowed assigned) pending = remaining assigned pending c from
    this .conflict
  induction c with
  | nil => intro pending; cases pending <;> rfl
  | cons l tail ih =>
    intro pending
    rw [List.foldl_cons, ih, visit_spec allowed spec]


private def consistent (a : Nat → Bool) : Hint → Prop
  | .reject => True
  | .conflict => False
  | .unit l => a l.1 = l.2

private theorem scan_consistent {a : Nat → Bool} {assigned : List Lit} {c : Clause}
    (ha : respects a assigned) (hc : holds a c) : consistent a (scan assigned c) := by
  obtain ⟨l, member, sat⟩ := hc
  have notOpp : opposite l ∉ assigned := by
    intro opp
    have contra := ha _ opp
    simp [opposite, sat] at contra
  have left : l ∈ c.filter (fun t => !assigned.contains (opposite t)) := by
    simpa using And.intro member notOpp
  unfold scan
  split
  · trivial
  · split
    next he => rw [he] at left; contradiction
    next x rest he =>
      rw [he, List.mem_cons] at left
      split
      next same =>
        have equal : l = x := left.elim id (fun h => eq_of_beq (List.all_eq_true.mp same l h))
        exact equal ▸ sat
      · trivial

private def chain (db : Array Clause) (assigned : List Lit) : List Nat → Bool
  | [] => false
  | id :: more =>
    match db[id-1]? with
    | none => false
    | some c =>
      match scan assigned c with
      | .reject => false
      | .conflict => more.isEmpty
      | .unit l => chain db (l :: assigned) more

private theorem chain_no_model (db : Array Clause) (a : Nat → Bool)
    (model : ∀ c ∈ db, holds a c) (assigned : List Lit) (ha : respects a assigned)
    (ids : List Nat) : chain db assigned ids = false := by
  induction ids generalizing assigned with
  | nil => rfl
  | cons i ids ih =>
    unfold chain
    split
    · rfl
    next c found =>
      have ok := scan_consistent ha (model c (Array.mem_of_getElem? found))
      split
      · rfl
      next result => rw [result] at ok; exact False.elim ok
      next l result =>
        rw [result] at ok
        apply ih
        intro x member
        rcases List.mem_cons.mp member with rfl | prev
        · exact ok
        · exact ha _ prev

private def checkClause (db : Array Clause) (c : Clause) (hints : Array Nat) : Bool :=
  !c.any (fun l => c.contains (opposite l)) &&
    chain db (c.map opposite) hints.toList

private theorem checkClause_sound {db : Array Clause} {c : Clause} {hints : Array Nat}
    (ok : checkClause db c hints = true) (a : Nat → Bool) (model : ∀ d ∈ db, holds a d) :
    holds a c := by
  apply Classical.byContradiction
  intro none
  have negated : respects a (c.map opposite) := by
    intro l member
    obtain ⟨old, mem, rfl⟩ := List.mem_map.mp member
    have h : a old.1 ≠ old.2 := fun equal => none ⟨old, mem, equal⟩
    cases hv : a old.1 <;> cases hp : old.2 <;> simp_all [opposite]
  have no := chain_no_model db a model _ negated hints.toList
  simp [checkClause, no] at ok

private def unpack (i : Int) : Lit := (i.natAbs - 1, decide (i > 0))

/-- Input IDs and hints have been resolved by the live ID pass. Keeping the
derived clause array append-only makes dense slots stable across deletions.
Deleted clauses cannot be referenced by that pass. -/
def replay (db : Array Clause) : List IntAction → Bool
  | [] => false
  | .del _ :: rest => replay db rest
  | .addEmpty _ refs :: rest =>
    checkClause db [] refs && (rest.all (fun | .del _ => true | _ => false) || replay (db.push []) rest)
  | .addRup _ clause refs :: rest =>
    let c := clause.toList.map unpack
    checkClause db c refs && replay (db.push c) rest
  | .addRat .. :: _ => false

theorem replay_sound {db : Array Clause} {actions : List IntAction}
    (accepted : replay db actions = true) (a : Nat → Bool) :
    ¬ ∀ c ∈ db, holds a c := by
  intro model
  induction actions generalizing db with
  | nil => contradiction
  | cons act rest ih =>
    cases act with
    | del => exact ih accepted model
    | addRat => contradiction
    | addEmpty id hints =>
      have empty := checkClause_sound (Bool.and_eq_true_iff.mp accepted).1 a model
      simp [holds] at empty
    | addRup id clause hints =>
      obtain ⟨step, next⟩ := Bool.and_eq_true_iff.mp accepted
      apply ih next
      intro c mem
      rcases Array.mem_push.mp mem with old | rfl
      · exact model _ old
      · exact checkClause_sound step a model

private noncomputable def assumeOpposite (state : Option (List Lit)) (l : Lit) : Option (List Lit) :=
  match state with
  | none => none
  | some assigned =>
    if assigned.contains l then none
    else if assigned.contains (opposite l) then some assigned
    else some (assigned ++ [opposite l])

private theorem seed_respects {a : Nat → Bool} {c : Clause} {assigned : List Lit}
    (no : ¬holds a c) (formed : c.foldl assumeOpposite (some []) = some assigned) :
    respects a assigned := by
  let invariant := fun state : Option (List Lit) => ∀ ls, state = some ls → respects a ls
  have inv : invariant (c.foldl assumeOpposite (some [])) := by
    apply List.foldlRecOn (motive := invariant)
    · rintro ls h
      obtain rfl := Option.some.inj h
      simp [respects]
    · intro state ih l mem ls next
      cases state with
      | none => contradiction
      | some old =>
        have valid := ih old rfl
        simp only [assumeOpposite] at next
        split at next <;> try contradiction
        split at next
        · obtain rfl := Option.some.inj next
          exact valid
        · obtain rfl := Option.some.inj next
          intro m hm
          rcases List.mem_append.mp hm with before | last
          · exact valid _ before
          obtain rfl := List.mem_singleton.mp last
          have ne : a l.1 ≠ l.2 := fun eq => no ⟨l, mem, eq⟩
          simp only [opposite]
          exact Bool.eq_not.mpr ne
  exact inv assigned formed

-- Vesper uses zero-based dense slots from the live-ID lookup, and pushes
-- propagated units at the end of the assignment.
private noncomputable def runHints (allowed : Bool → Bool → Bool → Bool)
    (db : Array Clause) (assigned : List Lit) : List Nat → Bool
  | [] => false
  | slot :: rest =>
    match db[slot]? with
    | none => false
    | some c =>
      match c.foldl (visit allowed assigned) .conflict with
      | .reject => false
      | .conflict => rest.isEmpty
      | .unit l => runHints allowed db (assigned ++ [l]) rest

private theorem runHints_no_model {allowed : Bool → Bool → Bool → Bool}
    (spec : ∀ s f c, allowed s f c = (!s && (f || !c))) {db : Array Clause} {a : Nat → Bool}
    (model : ∀ d ∈ db, holds a d) {assigned : List Lit} (ok : respects a assigned)
    (slots : List Nat) : runHints allowed db assigned slots = false := by
  induction slots generalizing assigned with
  | nil => rfl
  | cons slot tail ih =>
    unfold runHints
    split
    · rfl
    next c found =>
      rw [scan_eq_fold allowed spec]
      have valid := scan_consistent ok (model c (Array.mem_of_getElem? found))
      split
      · rfl
      next h => rw [h] at valid; exact False.elim valid
      next l h =>
        rw [h] at valid
        apply ih
        intro x hx
        rcases List.mem_append.mp hx with old | last
        · exact ok x old
        · obtain rfl := List.mem_singleton.mp last
          exact valid

/-- Literal and slot inputs have been decoded. The remaining loops follow
the Vesper checker, including assignment deduplication and conflict order. -/
noncomputable def sourceCheck (allowed : Bool → Bool → Bool → Bool)
    (db : Array Clause) (candidate : Clause) (slots : List Nat) : Bool :=
  match candidate.foldl assumeOpposite (some []) with
  | none => false
  | some assigned => runHints allowed db assigned slots

theorem sourceCheck_sound {allowed : Bool → Bool → Bool → Bool}
    (spec : ∀ s f c, allowed s f c = (!s && (f || !c)))
    {db : Array Clause} {candidate : Clause} {slots : List Nat}
    (ok : sourceCheck allowed db candidate slots = true)
    (a : Nat → Bool) (model : ∀ d ∈ db, holds a d) : holds a candidate := by
  apply Classical.byContradiction
  intro no
  unfold sourceCheck at ok
  split at ok <;> try contradiction
  rename_i assigned seed
  rw [runHints_no_model spec model (seed_respects no seed)] at ok
  contradiction


end Vesper.Kernel.RUP
