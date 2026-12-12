import ExtractedReceiptBounds
import KernelReceipt.Decode
import KernelReceipt.RUP

/-! ExtractedReceiptBounds is compiled directly from the production
    Vesper source for each check. This proof quantifies over the emitted
    CFG (including its return type, both branches and modular arithmetic).
    No copy of the implementation or generated Lean is stored here. -/
namespace Vesper.Kernel.SourceBounds

theorem checked_payload_end_exact (len start size : UInt64) :
    (Vesper.checked_payload_end len start size).map UInt64.toNat =
      (if start.toNat + size.toNat ≤ len.toNat then some (start.toNat + size.toNat) else none) := by
  by_cases enough : start ≤ len
  · have init := UInt64.toNat_sub_of_le len start enough
    have startInRange : ¬ len < start := by
      simpa [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le] using enough
    by_cases fits : size ≤ len - start
    · have inRange : start.toNat + size.toNat ≤ len.toNat := by
        have := UInt64.le_iff_toNat_le.mp fits
        have := UInt64.le_iff_toNat_le.mp enough
        omega
      have noWrap : start.toNat + size.toNat < 2^64 :=
        Nat.lt_of_le_of_lt inRange len.toNat_lt
      have sizeInRange : ¬ len - start < size := by
        simpa [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le] using fits
      simp [Vesper.checked_payload_end, startInRange, sizeInRange,
        inRange, UInt64.toNat_add, Nat.mod_eq_of_lt noWrap]
    · have past : len - start < size := by
        simpa [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le] using fits
      have noFit : ¬ start.toNat + size.toNat ≤ len.toNat := by
        have := UInt64.lt_iff_toNat_lt.mp past
        omega
      simp [Vesper.checked_payload_end, startInRange, past, noFit]
  · have past : len < start := by
      simpa [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le] using enough
    have noFit : ¬ start.toNat + size.toNat ≤ len.toNat := by
      have := UInt64.lt_iff_toNat_lt.mp past
      omega
    simp [Vesper.checked_payload_end, past, noFit]

/-- info: 'Vesper.Kernel.SourceBounds.checked_payload_end_exact' depends on axioms: [propext, Quot.sound] -/
#guard_msgs in
#print axioms checked_payload_end_exact

theorem input_clause_id_exact (i : UInt64) (fit : i.toNat + 1 < 2^64) :
    (Vesper.input_clause_id i).toNat = i.toNat + 1 := by
  change (i + 1).toNat = _
  rw [UInt64.toNat_add]
  exact Nat.mod_eq_of_lt fit

theorem signed_magnitude_exact (n : UInt64) :
    (Vesper.signed_magnitude n).toNat = n.toNat / 2 := by
  change (n >>> 1).toNat = _
  rw [UInt64.toNat_shiftRight, Nat.shiftRight_eq_div_pow]
  rfl

open Vesper.KernelReceipt (payloadBits retainedBits digitRadix overflowUnit)

theorem varint_overflow_exact (high : UInt64) :
    (Vesper.varint_overflow_bits high).toNat = high.toNat / overflowUnit := by
  change (high >>> retainedBits.toUInt64).toNat = _
  rw [UInt64.toNat_shiftRight, Nat.shiftRight_eq_div_pow]
  rfl

theorem varint_digit_exact (high byte : UInt64) :
    (Vesper.append_varint_digit high byte).toNat =
      (high.toNat * digitRadix + byte.toNat % digitRadix) % 2^64 := by
  change ((high <<< payloadBits.toUInt64) + (byte &&& (digitRadix-1).toUInt64)).toNat = _
  rw [UInt64.toNat_add, UInt64.toNat_shiftLeft, UInt64.toNat_and, Nat.shiftLeft_eq, Nat.mod_add_mod]
  change (high.toNat * digitRadix + (byte.toNat &&& (2^payloadBits - 1))) % 2^64 = _
  rw [Nat.and_two_pow_sub_one_eq_mod]
  rfl

/-- Composing the extracted guard and join with the bounded recursive
reader accepts exactly a canonical field, leaving the suffix untouched. -/
theorem varint_exact (fuel : Nat) (input rest : List UInt8) (v : UInt64) :
    KernelReceipt.sourceVarint Vesper.varint_overflow_bits Vesper.append_varint_digit
        fuel input = some (v,rest) ↔
      ∃ field, input = field ++ rest ∧ field.length ≤ fuel ∧
        KernelReceipt.EncodesWord field v.toNat :=
  KernelReceipt.sourceVarint_iff varint_overflow_exact varint_digit_exact fuel input rest v

theorem occurrence_exact (s f c : Bool) :
    Vesper.rup_occurrence_allowed s f c = (!s && (f || !c)) := by
  cases s <;> cases f <;> cases c <;> rfl

/-- Each submitted clause follows from the database at that step, using
the emitted helper for every occurrence in every hint. -/
theorem rup_sound {db : Array RUP.Clause} {c : RUP.Clause} {slots : List Nat}
    (ok : RUP.sourceCheck Vesper.rup_occurrence_allowed db c slots = true)
    (a : Nat → Bool) (model : ∀ d ∈ db, RUP.holds a d) : RUP.holds a c :=
  RUP.sourceCheck_sound occurrence_exact ok a model

theorem model_lookup_exact (model : Array UInt64) (i fallback : UInt64)
    (fits : model.size < 2^64) :
    (Vesper.read_model_assignment model i fallback : Except Vesper.RuntimeError UInt64) =
      .ok (model[i.toNat]?.getD fallback) := by
  have len : model.size.toUInt64.toNat = model.size := Nat.mod_eq_of_lt fits
  by_cases h : i.toNat < model.size
  · have small : i < model.size.toUInt64 := by rw [UInt64.lt_iff_toNat_lt, len]; exact h
    simp [Vesper.read_model_assignment, small, h]
    rfl
  · have past : ¬ i < model.size.toUInt64 := by rw [UInt64.lt_iff_toNat_lt, len]; exact h
    simp [Vesper.read_model_assignment, past, Array.getElem?_eq_none (Nat.le_of_not_gt h)]
    rfl


end Vesper.Kernel.SourceBounds
