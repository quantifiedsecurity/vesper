namespace Vesper

-- This value is extracted from the package through max_load_test_capacity.
-- The load test multiplies by eight. Its largest safe power of two is 2^60.
theorem capacity_limit_spec :
    max_load_test_capacity.toNat = 2 ^ 60 ∧
    max_load_test_capacity.toNat < UInt64.size - 1 := by decide

/-- All three branches of the emitted decision, with word arithmetic at the call boundary. -/
theorem rebuild_capacity_decision (capacity size tombs : UInt64) :
    rebuild_capacity capacity size tombs =
      (if (size + tombs + 1) * 8 ≤ capacity * 7 then 0
       else if (size + 1) * 2 ≤ capacity then capacity
       else capacity * 2) := by
  simp [rebuild_capacity, Id.run, pure]
  by_cases loads : (size + tombs + 1) * 8 ≤ capacity * 7
  · simp [loads, UInt64.not_lt.mpr loads]
  · have rebuild := UInt64.not_le.mp loads
    by_cases room : (size + 1) * 2 ≤ capacity
    · simp [loads, rebuild, room, UInt64.not_lt.mpr room]
    · simp [loads, rebuild, room, UInt64.not_le.mp room]

-- The actual u64 arithmetic in FlatTable.insert's capacity decision.
-- The first branch retains tombstones. Rebuilding discards them, so the
-- second branch needs room only for the live keys and the new binding.
theorem rebuild_leaves_room (capacity size tombs : UInt64)
    (capacityBound : capacity ≤ max_load_test_capacity) (liveBound : size < capacity)
    (usedBound : tombs < capacity - size) :
    (rebuild_capacity capacity size tombs = 0 → size + tombs + 1 < capacity) ∧
    (rebuild_capacity capacity size tombs ≠ 0 → size + 1 < rebuild_capacity capacity size tombs) := by
  simp [rebuild_capacity, Id.run, pure]
  have sub := UInt64.toNat_sub_of_le capacity size (UInt64.le_of_lt liveBound)
  have boundNat := UInt64.le_iff_toNat_le.mp capacityBound
  rw [capacity_limit_spec.1] at boundNat
  split <;> (try split) <;>
    simp only [UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt, ← UInt64.toNat_inj,
      UInt64.toNat_add, UInt64.toNat_mul, UInt64.toNat_ofNat, sub, Nat.reducePow,
      Nat.reduceMod] at * <;> simp (disch := omega) only [Nat.mod_eq_of_lt] at * <;> omega

theorem rebuild_power_of_two (capacity size tombs : UInt64)
    (bound : capacity ≤ max_load_test_capacity) (power : capacity.toNat.isPowerOfTwo)
    (rebuilding : rebuild_capacity capacity size tombs ≠ 0) :
    (rebuild_capacity capacity size tombs).toNat.isPowerOfTwo := by
  simp [rebuild_capacity, Id.run, pure] at rebuilding ⊢
  split <;> (try split) <;> simp_all
  have boundNat := UInt64.le_iff_toNat_le.mp bound
  rw [capacity_limit_spec.1] at boundNat
  rw [Nat.mod_eq_of_lt (show capacity.toNat * 2 < 2 ^ 64 by omega)]
  apply Nat.isPowerOfTwo_mul_two_of_isPowerOfTwo
  exact power

end Vesper
