import ExtractedReceiptBounds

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
end Vesper.Kernel.SourceBounds
