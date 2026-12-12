import ExtractorSoundness
import VesperExtracted.CheckedShift

namespace VesperProofs.CheckedShift
open Vesper.ExtractorSoundness.ShiftArithmetic

theorem extracted_unsigned_left (value : UInt16) (count : UInt64) :
    ((Vesper.checked_left (m := Except Vesper.ArithOverflow) value count).toOption.map
      UInt16.toBitVec) = checked .left value.toBitVec count.toNat := by
  rw [checked_left_guard, ← checked_unsigned_left_emission]
  split <;> rfl

theorem extracted_signed_right (value : Int64) (count : Int8) :
    ((Vesper.checked_right (m := Except Vesper.ArithOverflow) value count).toOption.map
      Int64.toBitVec) = checked .rightSigned value.toBitVec count.toInt := by
  rw [checked_right_guard, ← checked_signed_right_emission]
  split <;> rfl

end VesperProofs.CheckedShift

/-!
A contextual equivalence result of the actual generated callee. The source assignment
precedes the checked operation. An arbitrary outer frame can observe the
write before either continuation. The call result is a pair on success.
-/
namespace VesperProofs.CheckedShiftState
open Vesper.ExtractorSoundness.ShiftArithmetic

abbrev Word := BitVec 64
abbrev Result := Option (Word × Int64)
def written : Int64 := 7

def source (count : Int8) : Result :=
  (checked .rightSigned written.toBitVec count.toInt).map (·, written)

def invoke {Frame Answer : Type} (write : Int64 → Frame → Frame)
    (k : Result → Frame → Answer) (initial : Int64) (count : Int8)
    (frame : Frame) : Answer :=
  letI : Vesper.Effect_Fail Vesper.ArithOverflow (Vesper.HandlerCPS Frame Answer Id) :=
    ⟨fun _ _ current => k none current⟩
  Vesper.shift_after_write (m := Vesper.HandlerCPS Frame Answer Id)
    initial count (fun x next old => next () (write x old))
    (fun returned => k (some (returned.1.toBitVec, returned.2))) frame

theorem write_before_outcome {Frame Answer : Type} (write : Int64 → Frame → Frame)
    (k : Result → Frame → Answer) (initial : Int64) (count : Int8)
    (frame : Frame) :
    invoke write k initial count frame = k (source count) (write written frame) := by
  unfold source
  rw [← checked_signed_right_emission]
  by_cases h : 0 ≤ count.toInt ∧ count.toInt < 64 <;>
    simp [invoke, Vesper.shift_after_write, h, written] <;> rfl

/-- Any single observer may erase information. Quantification over return and
failure continuations allows the pair of result and new frame to be recovered. -/
theorem context_iff {Frame : Type} (write : Int64 → Frame → Frame)
    (initial : Int64) (count : Int8) (frame next : Frame) (out : Result) :
    (∀ (A : Type) (k : Result → Frame → A), invoke write k initial count frame = k out next) ↔
      source count = out ∧ write written frame = next := by
  constructor
  · intro all
    have pair := all (Result × Frame) Prod.mk
    rw [write_before_outcome] at pair
    exact Prod.mk.inj pair
  · rintro ⟨rfl, rfl⟩ A k
    exact write_before_outcome write k initial count frame

theorem invalid_count_iff {Frame : Type} (write : Int64 → Frame → Frame)
    (initial : Int64) (count : Int8) (frame : Frame) :
    invoke write Prod.mk initial count frame = (none, write written frame) ↔
      count.toInt < 0 ∨ 64 ≤ count.toInt := by
  rw [write_before_outcome]
  simp only [source, checked, Prod.mk.injEq, and_true]
  split <;> simp_all <;> omega

theorem deferred_write_is_observable (old : Int64) (different : old ≠ written) :
    invoke (fun x _ => x) (fun _ s => s) old (-1) old ≠ old := by
  rw [write_before_outcome]
  exact Ne.symm different

theorem observed_by_printed_caller :
    Vesper.state_after_shift_failure =
      invoke (fun x _ => x) (fun _ s => s) 138 (-1) (138 : Int64) := by
  rfl

end VesperProofs.CheckedShiftState
#print axioms VesperProofs.CheckedShiftState.write_before_outcome
#print axioms VesperProofs.CheckedShiftState.context_iff
#print axioms VesperProofs.CheckedShiftState.invalid_count_iff
#print axioms VesperProofs.CheckedShiftState.deferred_write_is_observable
#print axioms VesperProofs.CheckedShiftState.observed_by_printed_caller
