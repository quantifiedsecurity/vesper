namespace Vesper.SortDepthCount

open WordCastWire (narrowCast32 widenCast64)

private theorem selfCast64 (x : UInt64) : UInt64.ofInt (Int.ofNat x.toNat) = x := by
  apply UInt64.toNat_inj.mp
  have fits : (x.toNat : Int) < 2 ^ 64 := by exact_mod_cast x.toNat_lt
  change (UInt64.ofNat (((x.toNat : Int) % 2 ^ 64).toNat)).toNat = x.toNat
  rw [Int.emod_eq_of_lt (Int.natCast_nonneg _) fits, Int.toNat_natCast, UInt64.toNat_ofNat_of_lt' x.toNat_lt]

theorem extracted_count (n : UInt64) : (Vesper.leading_zeros_u64 n).toBitVec =
    (64 : BitVec 32) - countFilled (spread n.toBitVec 6) := by
  simp only [Vesper.leading_zeros_u64, Vesper.«$block_leading_zeros_u64_0», Id.run, pure,
    selfCast64, narrowCast32, UInt32.toBitVec_sub, UInt64.toBitVec_or, UInt64.toBitVec_and,
    UInt64.toBitVec_sub, UInt64.toBitVec_add, UInt64.toBitVec_mul, UInt64.toBitVec_shiftRight,
    BitVec.ushiftRight_eq']
  rfl


theorem castWire_matches_extraction (x : UInt64) (index : Nat) :
    WordCastWire.castWire 32 64 (WordCastWire.castWire 64 32 x.toBitVec.getLsbD) index =
      (UInt64.ofInt (Int.ofNat (UInt32.ofInt (Int.ofNat x.toNat)).toNat)).toBitVec.getLsbD index := by
  rw [widenCast64, narrowCast32, ← WordCastWire.castWire_matches_setWidth]
  congr 1
  funext i
  exact WordCastWire.castWire_matches_setWidth x.toBitVec 32 i

theorem extracted_count_word (n : UInt64) :
    (Vesper.leading_zeros_u64 n).toBitVec = n.toBitVec.clz.setWidth 32 := by
  rw [extracted_count, spread_count]
  have count : n.toBitVec.clz.toNat ≤ 64 := BitVec.le_def.mp (BitVec.clz_le (x := n.toBitVec))
  have fits : 64 - n.toBitVec.clz.toNat < 2 ^ 32 := by omega
  apply BitVec.eq_of_toNat_eq
  have calculated : (BitVec.ofNat 32 (64 - n.toBitVec.clz.toNat)).toNat =
      64 - n.toBitVec.clz.toNat := Nat.mod_eq_of_lt fits
  have room : BitVec.ofNat 32 (64 - n.toBitVec.clz.toNat) ≤ (64 : BitVec 32) := by
    apply BitVec.le_def.mpr
    rw [calculated]
    exact Nat.sub_le _ _
  rw [BitVec.toNat_sub_of_le room, calculated, BitVec.toNat_setWidth, Nat.mod_eq_of_lt (by omega)]
  change 64 - (64 - n.toBitVec.clz.toNat) = _
  omega

theorem extracted_count_priority (n : UInt64) :
    (Vesper.leading_zeros_u64 n).toBitVec = priorityCount n.toBitVec 64 := by
  rw [priorityCount_matches_clz, extracted_count_word]

theorem extracted_count_wire_trace (n : UInt64) (wire : Nat → Nat → Bool)
    (initial : ∀ j, wire 0 j = (64 : BitVec 32).getLsbD j)
    (step : ∀ i < 64, ∀ j, wire (i + 1) j =
      selectWire (n.toBitVec.getLsbD i) ((BitVec.ofNat 32 (64 - 1 - i)).getLsbD j) (wire i j))
    (j : Nat) : wire 64 j = (Vesper.leading_zeros_u64 n).toBitVec.getLsbD j := by
  rw [extracted_count_priority]
  exact priorityCount_trace n.toBitVec wire initial step 64 (Nat.le_refl _) j

theorem extracted_depth_word (n : UInt64) :
    (Vesper.depth_limit n).toBitVec = SortPartitionSource.depthLimitWord n.toBitVec := by
  simp only [Vesper.depth_limit, Vesper.«$block_depth_limit_0», Id.run, pure,
    UInt64.toBitVec_mul, widenCast64, UInt32.toBitVec_sub, extracted_count_word]
  rfl

theorem extracted_depth_shift_contract (n : UInt64) :
    (Vesper.depth_limit n).toBitVec =
      (((64 : BitVec 32) - (Vesper.leading_zeros_u64 n).toBitVec).setWidth 64) <<< (1 : Nat) := by
  rw [extracted_depth_word, extracted_count_word]
  apply BitVec.eq_of_toNat_eq
  simp only [SortPartitionSource.depthLimitWord, BitVec.toNat_mul, BitVec.toNat_shiftLeft, Nat.shiftLeft_eq]
  rfl

theorem extracted_depth_wide_contract (n : UInt64) :
    (Vesper.depth_limit n).toBitVec =
      ((64 : BitVec 64) - (Vesper.leading_zeros_u64 n).toBitVec.setWidth 64) <<< (1 : Nat) := by
  rw [extracted_depth_word, extracted_count_word]
  let count := n.toBitVec.clz.setWidth 32
  have bound : n.toBitVec.clz.toNat ≤ 64 := BitVec.le_def.mp (BitVec.clz_le (x := n.toBitVec))
  have countBound : count.toNat ≤ 64 := by
    unfold count
    rw [BitVec.toNat_setWidth, Nat.mod_eq_of_lt (by omega)]
    exact bound
  have narrowRoom : count ≤ (64 : BitVec 32) := BitVec.le_def.mpr countBound
  have wideRoom : count.setWidth 64 ≤ (64 : BitVec 64) := by
    apply BitVec.le_def.mpr
    rw [BitVec.toNat_setWidth_of_le (by decide)]
    exact countBound
  apply BitVec.eq_of_toNat_eq
  change (((64 : BitVec 32) - count).setWidth 64 * 2).toNat =
    (((64 : BitVec 64) - count.setWidth 64) <<< (1 : Nat)).toNat
  rw [BitVec.toNat_mul, BitVec.toNat_setWidth_of_le (b := (64 : BitVec 32) - count) (by decide),
    BitVec.toNat_sub_of_le narrowRoom,
    BitVec.toNat_shiftLeft, Nat.shiftLeft_eq, BitVec.toNat_sub_of_le wideRoom,
    BitVec.toNat_setWidth_of_le (b := count) (by decide : 32 ≤ 64)]
  rfl

theorem extracted_depth_exact (n : UInt64) :
    (Vesper.depth_limit n).toNat = if n = 0 then 0 else 2 * (n.toNat.log2 + 1) := by
  have zero : n.toBitVec = 0#64 ↔ n = 0 := UInt64.toBitVec_inj
  rw [← UInt64.toNat_toBitVec, extracted_depth_word, SortPartitionSource.depthLimitWord_value]
  simp only [zero, UInt64.toNat_toBitVec]

/-- The budget constrains the number of partitions along each quicksort path. -/
theorem extracted_depth_bound (n : UInt64) : (Vesper.depth_limit n).toNat ≤ 2 * 64 := by
  rw [extracted_depth_exact]
  split
  · omega
  · rename_i nonzero
    have positive : n.toNat ≠ 0 := fun h => nonzero (UInt64.toNat_inj.mp h)
    have logBound : n.toNat.log2 < 64 := (Nat.log2_lt positive).mpr n.toNat_lt
    omega

theorem extracted_depth_monotone (x y : UInt64) (h : x ≤ y) :
    (Vesper.depth_limit x).toNat ≤ (Vesper.depth_limit y).toNat := by
  rw [extracted_depth_exact, extracted_depth_exact]
  by_cases hx : x = 0
  · simp [hx]
  have positive : x.toNat ≠ 0 := fun h => hx (UInt64.toNat_inj.mp h)
  have ordered : x.toNat ≤ y.toNat := h
  have hy : y ≠ 0 := by
    intro eq
    subst y
    change x.toNat ≤ 0 at ordered
    omega
  have yPositive : y.toNat ≠ 0 := fun h => hy (UInt64.toNat_inj.mp h)
  have logs : x.toNat.log2 ≤ y.toNat.log2 :=
    (Nat.le_log2 yPositive).mpr (Nat.le_trans (Nat.log2_self_le positive) ordered)
  simp only [ite_eq_right hx, ite_eq_right hy]
  omega

theorem extracted_depth_cutoff (n : UInt64) (bits : Nat) :
    (Vesper.depth_limit n).toNat ≤ 2 * bits ↔ n.toNat < 2 ^ bits := by
  rw [extracted_depth_exact]
  by_cases zero : n = 0
  · subst n
    have powerPositive : 0 < 2 ^ bits := Nat.two_pow_pos _
    simp [powerPositive]
  have positive : n.toNat ≠ 0 := fun h => zero (UInt64.toNat_inj.mp h)
  rw [ite_eq_right zero, ← Nat.log2_lt positive]
  omega

end Vesper.SortDepthCount
