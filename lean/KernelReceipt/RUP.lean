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

end Vesper.Kernel.RUP
