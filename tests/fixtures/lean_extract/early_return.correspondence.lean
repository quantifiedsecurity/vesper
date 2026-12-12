import ExtractorSoundness
import VesperExtracted.EarlyReturn
import VesperExtracted.EarlyReturnInput

namespace VesperProofs.EarlyReturn

open Vesper.Generator.OwnedIR
open Vesper.ExtractorSoundness (invokeEmitted)

private def encodeDecision : Vesper.Decision → Value
  | .First => .data "Decision::First" []
  | .Second => .data "Decision::Second" []

private def returnedTuple (result : Result) : Option (UInt64 × UInt64 × UInt64) :=
  match result.value, result.outputs with
  | .word answer, [.word left, .word right] => some (answer, left, right)
  | _, _ => none

theorem emitted_branches_agree (left right : UInt64) (decision : Vesper.Decision) :
    (invokeEmitted sourceProgram 3 "choose" [.word left, encodeDecision decision, .word right]).bind
      returnedTuple = some (Vesper.choose left decision right) := by
  cases decision <;> rfl

theorem source_branches_agree (left right : UInt64) (decision : Vesper.Decision) :
    (invoke sourceProgram 3 "choose" [.word left, encodeDecision decision, .word right]).bind
      returnedTuple = some (Vesper.choose left decision right) := by
  rw [← Vesper.ExtractorSoundness.invocation_correspondence]
  exact emitted_branches_agree left right decision

theorem tree_branches_agree (left right : UInt64) (decision : Vesper.Decision) :
    (Vesper.ExtractorSoundness.invokeInput sourceTree sourceNames 3 "choose"
      [.word left, encodeDecision decision, .word right]).map (·.bind returnedTuple) =
      .ok (some (Vesper.choose left decision right)) := by
  rw [Vesper.ExtractorSoundness.invocation_checked (Validation.input_decoded sourceProgram_validated)]
  exact congrArg Except.ok (emitted_branches_agree left right decision)

namespace Linked

/-- A synthetic PlaceIR caller links against the extracted callee. The
    false branch returns the first slot without making a call. The true
    branch passes two mutable places and returns the callee's answer.
    Reversing only the output places gives the negative control below. -/
def callerName := "driver"

abbrev Triple := UInt64 × UInt64 × UInt64

def encodeResult (t : Triple) : Result := ⟨.word t.1, [.word t.2.1, .word t.2.2], []⟩

def caller (swapped : Bool) : Function :=
  let first := if swapped then "b" else "a"
  let second := if swapped then "a" else "b"
  ⟨callerName, [("a", .inoutArg), ("b", .inoutArg), ("go", .inArg), ("choice", .sink)],
    [⟨[], [(0, .read .inoutArg ("go", []))], .branch 0 1 2⟩,
     ⟨[], [(1, .read .inoutArg ("a", [])), (2, .read .sink ("choice", [])),
       (3, .read .inoutArg ("b", [])),
       (4, .call "choose" [⟨.inoutArg, 1, some (first, [])⟩, ⟨.sink, 2, none⟩,
         ⟨.inoutArg, 3, some (second, [])⟩])], .ret 4⟩,
     ⟨[], [(5, .read .inoutArg ("a", []))], .ret 5⟩]⟩

def inputs (go : Bool) (decision : Vesper.Decision) (a b : UInt64) : List Value :=
  [.word a, .word b, .word (if go then 1 else 0), encodeDecision decision]

def linked (program : Program) (swapped : Bool) : Program := (callerName, caller swapped) :: program

def target (go : Bool) (decision : Vesper.Decision) (a b : UInt64) : Triple :=
  if go then Vesper.choose a decision b else (a, a, b)

/-- The longer path takes two caller blocks and three callee blocks. -/
def driverBudget := 5

theorem driver_agrees (extra : Nat) (go : Bool) (decision : Vesper.Decision) (a b : UInt64) :
    invoke (linked sourceProgram false) (extra + driverBudget) callerName (inputs go decision a b) =
      some (encodeResult (target go decision a b)) := by
  cases go <;> cases decision <;> rfl

abbrev Step := Bool → Vesper.Decision → UInt64 → UInt64 → Option Triple

def sourceStep (program : Program) (extra : Nat) : Step := fun go decision a b =>
  (invoke (linked program false) (extra + driverBudget) callerName (inputs go decision a b)).bind returnedTuple

def targetStep : Step := fun go decision a b => some (target go decision a b)

theorem step_agrees (extra : Nat) : sourceStep sourceProgram extra = targetStep := by
  funext go decision a b
  rw [sourceStep, driver_agrees]
  rfl

abbrev Add := UInt64 → UInt64 → Option UInt64

def sourceAdd : Add := WordWidth.checked .bits64 false .add

open Vesper.ExtractorSoundness.Scalar in
def targetAdd : Add := fun a b =>
  (checked false .add (narrow .bits64 a) (narrow .bits64 b)).map encode

theorem add_agrees : sourceAdd = targetAdd := by
  funext a b
  exact (Vesper.ExtractorSoundness.Scalar.checked_agrees .bits64 false .add a b).symm

/-- A finite caller context. A test can see both current slots and a
    continuation can branch on the previous answer. The addition uses
    the current slots and leaves them intact on overflow. -/
inductive Control where
  | finish (answer : UInt64)
  | call (test : UInt64 → UInt64 → Bool) (decision : Vesper.Decision) (resume : UInt64 → Control)
  | add (resume : UInt64 → Control)

abbrev Observation := Option UInt64 × UInt64 × UInt64

def interpret (step : Step) (checkedAdd : Add) : Control → UInt64 → UInt64 → Observation
  | .finish answer, a, b => (some answer, a, b)
  | .call test decision resume, a, b =>
    match step (test a b) decision a b with
    | none => (none, a, b)
    | some (answer, left, right) => interpret step checkedAdd (resume answer) left right
  | .add resume, a, b =>
    match checkedAdd a b with
    | none => (none, a, b)
    | some sum => interpret step checkedAdd (resume sum) a b

def source (program : Program) (extra : Nat) := interpret (sourceStep program extra) sourceAdd

def emitted := interpret targetStep targetAdd

theorem control_agrees (extra : Nat) : source sourceProgram extra = emitted := by
  rw [source, step_agrees, add_agrees]
  rfl

/-- Recheck the complete input before linking. Each call receives its own
    budget. The same context can observe both writes from the actual Lean
    callee, including when a later addition fails. -/
theorem tree_control_iff (extra : Nat) (script : Control) (a b : UInt64) (outcome : Observation) :
    (Validation.checkedInput sourceNames sourceTree).map
      (fun program => source program extra script a b) = .ok outcome ↔
        emitted script a b = outcome := by
  rw [sourceProgram_validated]
  change Except.ok (ε := String) (source sourceProgram extra script a b) = _ ↔ _
  rw [control_agrees, Except.ok.injEq]

theorem reversed_outputs_detected :
    invoke (linked sourceProgram true) driverBudget callerName (inputs true .First 1 2) ≠
      some (encodeResult (target true .First 1 2)) := by
  intro h
  have wrong : (2 : UInt64) = 7 := by cases h
  contradiction

theorem short_budget_distinguishes_paths (a b : UInt64) :
    invoke (linked sourceProgram false) (driverBudget - 1) callerName (inputs true .First a b) =
      some (encodeResult (target true .First a b)) ∧
    invoke (linked sourceProgram false) (driverBudget - 1) callerName (inputs true .Second a b) =
      none := ⟨rfl, rfl⟩

private def probe : Control :=
  .call (fun _ _ => true) .First (fun _ =>
    .add (fun sum => .call (fun left _ => decide (left < sum)) .Second .finish))

theorem overflow_preserves_prior_write (extra : Nat) (a : UInt64) :
    source sourceProgram extra probe a (UInt64.ofNat (UInt64.size - 1)) =
      (none, 7, UInt64.ofNat (UInt64.size - 1)) := by
  rw [control_agrees]
  rfl

theorem successful_add_resumes (extra : Nat) (a : UInt64) :
    source sourceProgram extra probe a 4 = (some 4, 7, 9) := by
  rw [control_agrees]
  rfl

#print axioms tree_control_iff
#print axioms overflow_preserves_prior_write

end Linked

end VesperProofs.EarlyReturn
