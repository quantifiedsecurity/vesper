namespace Vesper

-- The actual u64 arithmetic in FlatTable.insert's capacity decision.
-- The first branch retains tombstones. Rebuilding discards them, so the
-- second branch needs room only for the live keys and the new binding.
theorem rebuild_leaves_room (capacity size tombs : UInt64)
    (capacityBound : capacity ≤ 1152921504606846976) (liveBound : size < capacity)
    (usedBound : tombs < capacity - size) :
    (rebuild_capacity capacity size tombs = 0 → size + tombs + 1 < capacity) ∧
    (rebuild_capacity capacity size tombs ≠ 0 → size + 1 < rebuild_capacity capacity size tombs) := by
  simp [rebuild_capacity, Id.run, pure]
  have sub := UInt64.toNat_sub_of_le capacity size (UInt64.le_of_lt liveBound)
  split <;> (try split) <;>
    simp only [UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt, ← UInt64.toNat_inj,
      UInt64.toNat_add, UInt64.toNat_mul, UInt64.toNat_ofNat, sub, Nat.reducePow,
      Nat.reduceMod] at * <;> simp (disch := omega) only [Nat.mod_eq_of_lt] at * <;> omega

end Vesper
