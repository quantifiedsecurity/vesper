namespace Vesper

-- Exact exclusive endpoint of an insertion run, either half of a merge
-- pass, or a doubled width. The statement includes the top u64 boundary.
theorem run_end_exact (start width limit : UInt64) (h : start ≤ limit) :
    (run_end start width limit).toNat = min (start.toNat + width.toNat) limit.toNat := by
  have sub := UInt64.toNat_sub_of_le limit start h
  have bounded := limit.toNat_lt
  simp [run_end, min_u64, Id.run, pure]
  split <;> simp only [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le,
    sub] at * <;>
    simp (disch := omega) only [Nat.mod_eq_of_lt] <;> omega

theorem run_end_progress (start width limit : UInt64) (h : start < limit) (w : 0 < width) :
    start < run_end start width limit ∧ run_end start width limit ≤ limit := by
  have exactEnd := run_end_exact start width limit (UInt64.le_of_lt h)
  simp only [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le, UInt64.toNat_zero] at *
  omega

end Vesper
