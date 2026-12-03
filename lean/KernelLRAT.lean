import Std.Tactic.BVDecide.LRAT.Checker
import Std.Data.HashMap
import KernelReceipt.Decode
import KernelReceipt.RUP

/-! Independent replay of a Vesper certificate against the caller's exact CNF.
The checker receives only the two input arrays and the proof. It obtains no
formula, assumptions or result from the certificate producer. Std's verified
LRAT checker addresses slots by insertion order, whereas Vesper accepts
sparse clause IDs. Resolve live wire IDs before handing over the actions.
-/

namespace Vesper.Kernel.LRAT

open Std.Sat
open Std.Tactic.BVDecide.LRAT (IntAction)

private def ranges (offsets : Array UInt64) : List (UInt64 × UInt64) :=
  let values := offsets.toList
  values.zipWithTR Prod.mk values.tail

private def validInput (literals offsets : Array UInt64) : Bool :=
  offsets[0]? == some 0 &&
    offsets.back?.map UInt64.toNat == some literals.size &&
    (ranges offsets).all (fun (lo, hi) => lo ≤ hi) &&
    literals.all (· ≥ 2)

/-- Source variable one is assignment slot zero. An even wire literal is positive. -/
def literal (wire : UInt64) : Literal Nat :=
  (wire.toNat / 2 - 1, wire.toNat % 2 == 0)

/-- Every adjacent offset pair contributes one clause, including repeated
offsets (empty clauses). No solver clauses or receipt fields enter here. -/
def clauses (literals offsets : Array UInt64) : List (List (Literal Nat)) :=
  (ranges offsets).map fun (lo, hi) =>
    (literals.extract lo.toNat hi.toNat).toList.map literal

def evalFlat (literals offsets : Array UInt64) (a : Nat → Bool) : Bool :=
  (clauses literals offsets).all fun c => c.any fun l => a l.1 == l.2

private def formulaOf (cs : List (List (Literal Nat))) : CNF Nat :=
  ⟨(cs.map CNF.Clause.ofLiterals).toArray⟩

private def formula (literals offsets : Array UInt64) : CNF Nat :=
  formulaOf (clauses literals offsets)

theorem formula_eval (literals offsets : Array UInt64) (a : Nat → Bool) :
    (formula literals offsets).eval a = evalFlat literals offsets a := by
  simp [formula, formulaOf, CNF.eval, CNF.Clause.eval, evalFlat, CNF.Clause.literals_ofLiterals,
    List.all_map, Function.comp_def]

private abbrev LiveIDs := Std.HashMap Nat Nat

private def hints (live : LiveIDs) (ids : Array Nat) : Option (Array Nat) :=
  ids.mapM fun id => live[id]?

/-- A strict live-ID pass. Do not allocate a table indexed by the largest
proof ID: those IDs can be sparse. `next` is the dense one-based checker ID. -/
private inductive Mode | rup | mixed deriving BEq

private def normalize (mode : Mode) (inputCount : Nat) (actions : Array IntAction) :
    Option (Array IntAction) := do
  let mut live : LiveIDs := {}
  for slot in [0:inputCount] do
    live := live.insert (slot + 1) (slot + 1)
  let mut previous := inputCount
  let mut next := inputCount + 1
  let mut result := #[]
  let mut ended := false
  for action in actions do
    -- The fast RUP reader records additions and validates deletes separately.
    -- Mixed live replay instead closes the stream on its first empty clause.
    guard (mode == .rup || !ended)
    match action with
    | .del ids =>
      let mut slots := #[]
      for id in ids do
        let slot ← live[id]?
        slots := slots.push slot
        live := live.erase id
      result := result.push (.del slots)
    | .addEmpty id refs =>
      guard (previous < id)
      result := result.push (.addEmpty next (← hints live refs))
      live := live.insert id next
      previous := id
      next := next + 1
      ended := true
    | .addRup id clause refs =>
      guard (previous < id)
      let first ← clause[0]?
      guard (first != 0)
      -- The mixed Vesper reader treats this wire shape as RUP or pure RAT.
      -- Std's RAT replay first tries the conflict, then checks every clause
      -- containing the opposite pivot if the prefix remains nonconflicting.
      let pivot : Literal Nat := (first.natAbs, decide (first > 0))
      let dense ← hints live refs
      result := result.push (if mode == .mixed then .addRat next clause pivot dense #[]
        else .addRup next clause dense)
      live := live.insert id next
      previous := id
      next := next + 1
      ended := false
    | .addRat id clause pivot refs groups =>
      guard (mode == .mixed && previous < id)
      let first ← clause[0]?
      guard (first != 0 && pivot == (first.natAbs, decide (first > 0)))
      let targets ← groups.mapM fun (id, block) => do
        return (← live[id]?, ← hints live block)
      result := result.push (.addRat next clause pivot (← hints live refs) targets)
      live := live.insert id next
      previous := id
      next := next + 1
  guard ended
  return result

private def checked (cs : List RUP.Clause) (actions : Array IntAction) : Bool :=
  match normalize .rup cs.length actions with
  | some proof => RUP.replay cs.toArray proof.toList
  | none => false

private theorem checked_no_model {cs : List RUP.Clause} {actions : Array IntAction}
    (ok : checked cs actions = true) (a : Nat → Bool) :
    ¬ ∀ c ∈ cs, RUP.holds a c := by
  unfold checked at ok
  split at ok
  · simpa using RUP.replay_sound ok a
  · contradiction

def acceptsActions (literals offsets : Array UInt64) (actions : Array IntAction) : Bool :=
  validInput literals offsets && checked (clauses literals offsets) actions

/-- Every derived clause follows from the original database. -/
theorem acceptsActions_sound {literals offsets : Array UInt64} {actions : Array IntAction}
    (h : acceptsActions literals offsets actions = true) :
    ∀ a, evalFlat literals offsets a = false := by
  intro a
  have unsat := checked_no_model (Bool.and_eq_true_iff.mp h).2 a
  apply Bool.eq_false_iff.mpr
  intro sat
  apply unsat
  intro c hc
  simpa [RUP.holds] using List.all_eq_true.mp sat c hc

/-- Replay the actual proof bytes, not a separately supplied list of actions. -/
def accepts (literals offsets : Array UInt64) (proof : ByteArray) : Bool :=
  match Vesper.KernelReceipt.decodeActions proof with
  | some actions => acceptsActions literals offsets actions
  | none => false

theorem accepts_sound {literals offsets : Array UInt64} {proof : ByteArray}
    (h : accepts literals offsets proof = true) : ∀ a, evalFlat literals offsets a = false := by
  unfold accepts at h
  split at h
  · exact acceptsActions_sound h
  · contradiction

/-- General LRAT entry point, including resolution-asymmetric-tautology
additions. Production Coma receipts select the RUP-only entry above. -/
def acceptsMixed (literals offsets : Array UInt64) (bytes : ByteArray) : Bool :=
  validInput literals offsets &&
    match Vesper.KernelReceipt.decodeActions bytes >>= normalize .mixed (offsets.size - 1) with
    | some proof => Std.Tactic.BVDecide.LRAT.check proof (formula literals offsets)
    | none => false

/-- RAT steps preserve satisfiability. A RAT addition itself need not follow
logically from the previous clauses. -/
theorem acceptsMixed_sound {literals offsets : Array UInt64} {bytes : ByteArray}
    (accepted : acceptsMixed literals offsets bytes = true) :
    ∀ a, evalFlat literals offsets a = false := by
  obtain ⟨_, checked⟩ := Bool.and_eq_true_iff.mp accepted
  cases record : Vesper.KernelReceipt.decodeActions bytes >>= normalize .mixed (offsets.size - 1) with
  | none => simp [record] at checked
  | some proof =>
    simp only [record] at checked
    intro a
    rw [← formula_eval]
    exact Std.Tactic.BVDecide.LRAT.check_sound proof _ checked a

private def unpack (word : Nat) : Literal Nat :=
  (word / 2 - 1, word % 2 == 0)

/-- Coma theory suffixes also require RUP. The declarations arrive in
source (one-based) literal encoding. Never silently truncate a large value. -/
def acceptsClauses (cs : List (List Nat)) (bytes : ByteArray) : Bool :=
  cs.all (fun c => c.all (fun lit => 2 ≤ lit && lit < UInt64.size)) &&
    match Vesper.KernelReceipt.decodeActions bytes with
    | none => false
    | some proof => checked (cs.map (List.map unpack)) proof

theorem acceptsClauses_sound {clauses : List (List Nat)} {bytes : ByteArray}
    (accepted : acceptsClauses clauses bytes = true) (v : Nat → Bool) :
    ¬ ∀ c ∈ clauses, ∃ lit ∈ c, v (lit / 2) != (lit % 2 == 1) := by
  obtain ⟨valid, ok⟩ := Bool.and_eq_true_iff.mp accepted
  cases record : Vesper.KernelReceipt.decodeActions bytes with
  | none => simp [record] at ok
  | some proof =>
    simp only [record] at ok
    intro model
    apply checked_no_model ok (fun i => v (i+1))
    intro decoded member
    obtain ⟨c, hc, rfl⟩ := List.mem_map.mp member
    obtain ⟨lit, hl, hval⟩ := model c hc
    refine ⟨unpack lit, List.mem_map_of_mem hl, ?_⟩
    have bounds := List.all_eq_true.mp (List.all_eq_true.mp valid c hc) lit hl
    have low : 2 ≤ lit := by simpa using (Bool.and_eq_true_iff.mp bounds).1
    have atom : lit / 2 - 1 + 1 = lit / 2 := by omega
    simp only [unpack, atom]
    have litCases : lit % 2 = 0 ∨ lit % 2 = 1 := by omega
    rcases litCases with h | h <;> cases hv : v (lit / 2) <;> simp_all

end Vesper.Kernel.LRAT
