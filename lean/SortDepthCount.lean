import Init.Data.BitVec.Lemmas

namespace Vesper.SortDepthCount

def spread (n : BitVec 64) : Nat → BitVec 64
  | 0 => n
  | k + 1 =>
    let v := spread n k
    v ||| (v >>> (2 ^ k : Nat))

theorem spread_bit (n : BitVec 64) (k i : Nat) :
    (spread n k).getLsbD i = true ↔
      ∃ j, i ≤ j ∧ j < i + 2 ^ k ∧ n.getLsbD j = true := by
  induction k generalizing i with
  | zero =>
    simp only [spread, Nat.pow_zero]
    constructor
    · exact fun h => ⟨i, Nat.le_refl _, Nat.lt_succ_self _, h⟩
    · rintro ⟨j, lo, hi, h⟩
      exact (show j = i by omega) ▸ h
  | succ k ih =>
    simp only [spread, BitVec.getLsbD_or, BitVec.getLsbD_ushiftRight,
      Bool.or_eq_true, ih, Nat.pow_succ]
    constructor
    · rintro (⟨j, lo, hi, h⟩ | ⟨j, lo, hi, h⟩)
      · exact ⟨j, lo, by omega, h⟩
      · exact ⟨j, by omega, by omega, h⟩
    · rintro ⟨j, lo, hi, h⟩
      by_cases first : j < i + 2 ^ k
      · exact Or.inl ⟨j, lo, first, h⟩
      · exact Or.inr ⟨j, by omega, by omega, h⟩

theorem spread_full (n : BitVec 64) :
    spread n 6 = BitVec.ofNat 64 (2 ^ (64 - n.clz.toNat) - 1) := by
  have zeros : n.clz.toNat ≤ 64 := BitVec.le_def.mp (BitVec.clz_le (x := n))
  let width := 64 - n.clz.toNat
  have widthLe : width ≤ 64 := Nat.sub_le _ _
  have bound : 2 ^ width - 1 < 2 ^ 64 := by
    have powers : 2 ^ width ≤ 2 ^ 64 := Nat.pow_le_pow_right (by decide) widthLe
    omega
  apply BitVec.eq_of_getLsbD_eq_iff.mpr
  intro i hi
  have rhs : (BitVec.ofNat 64 (2 ^ width - 1)).getLsbD i = decide (i < width) := by
    rw [BitVec.getLsbD, BitVec.toNat_ofNat, Nat.mod_eq_of_lt bound, Nat.testBit_two_pow_sub_one]
  rw [rhs]
  apply Bool.eq_iff_iff.mpr
  rw [spread_bit, decide_eq_true_eq]
  constructor
  · rintro ⟨j, above, _, set⟩
    have jBound : j < 64 := by
      apply Nat.lt_of_not_ge
      intro outside
      have clear : n.getLsbD j = false := BitVec.getLsbD_of_ge _ _ outside
      rw [clear] at set
      contradiction
    by_cases whole : width = 64
    · omega
    · apply Nat.lt_of_not_ge
      intro out
      have max := BitVec.toNat_lt_two_pow_sub_clz (x := n)
      have jAbove : j = width + (j - width) := by omega
      have clear := (BitVec.toNat_lt_iff_getLsbD_eq_false width (by omega)).mp max (j - width)
      rw [← jAbove, set] at clear
      contradiction
  · intro inside
    have nonzero : n ≠ 0#64 := by
      intro empty
      have all : n.clz = (64 : BitVec 64) := BitVec.clz_eq_iff_eq_zero.mpr empty
      have : width = 0 := by simp [width, all]
      omega
    have set := BitVec.getLsbD_true_clz_of_ne_zero (by decide) nonzero
    have pos : 64 - 1 - n.clz.toNat = width - 1 := by unfold width; omega
    rw [pos] at set
    exact ⟨width - 1, by omega, by omega, set⟩


private def pairMask : BitVec 64 := 6148914691236517205
private def pairSumMask : BitVec 64 := 3689348814741910323
private def byteCountMask : BitVec 64 := 1085102592571150095
private def byteSumMultiplier : BitVec 64 := 72340172838076673
private def highByteOffset : Nat := 56

def countFilled (word : BitVec 64) : BitVec 32 :=
  let pairs := word - ((word >>> (1 : Nat)) &&& pairMask)
  let nibbles := (pairs &&& pairSumMask) + ((pairs >>> (2 : Nat)) &&& pairSumMask)
  let bytes := (nibbles + (nibbles >>> (4 : Nat))) &&& byteCountMask
  ((bytes * byteSumMultiplier) >>> highByteOffset).setWidth 32

theorem countFilled_mask :
    ∀ width : Fin (64 + 1), countFilled (BitVec.ofNat 64 (2 ^ width.val - 1)) =
      BitVec.ofNat 32 width.val := by decide

theorem spread_count (word : BitVec 64) :
    countFilled (spread word 6) = BitVec.ofNat 32 (64 - word.clz.toNat) := by
  rw [spread_full]
  exact countFilled_mask ⟨64 - word.clz.toNat, by omega⟩

/-- Scan low bits first so a higher set bit replaces the previous count. -/
def priorityCount (word : BitVec 64) : Nat → BitVec 32
  | 0 => 64
  | i + 1 => if word.getLsbD i then BitVec.ofNat 32 (64 - 1 - i) else priorityCount word i

def selectWire (choose yes no : Bool) : Bool := !(!(choose && yes) && !(!choose && no))

/-- One bit of a scan step has the AND and inversion semantics checked by
the verifier's word selection rule. -/
theorem priorityCount_step_wire (word : BitVec 64) (i j : Nat) :
    (priorityCount word (i + 1)).getLsbD j =
      selectWire (word.getLsbD i) ((BitVec.ofNat 32 (64 - 1 - i)).getLsbD j)
        ((priorityCount word i).getLsbD j) := by
  cases selected : word.getLsbD i <;> simp [priorityCount, selectWire, selected]

theorem priorityCount_trace (word : BitVec 64) (wire : Nat → Nat → Bool)
    (initial : ∀ j, wire 0 j = (64 : BitVec 32).getLsbD j)
    (step : ∀ i < 64, ∀ j, wire (i + 1) j =
      selectWire (word.getLsbD i) ((BitVec.ofNat 32 (64 - 1 - i)).getLsbD j) (wire i j)) :
    ∀ i ≤ 64, ∀ j, wire i j = (priorityCount word i).getLsbD j := by
  intro i
  induction i with
  | zero => exact fun _ => initial
  | succ i ih =>
    intro hi j
    rw [step i (by omega) j, ih (by omega) j, priorityCount_step_wire]

private theorem priorityCount_succ (word : BitVec 64) (i : Nat) :
    priorityCount word (i + 1) = (word.clzAuxRec i).setWidth 32 := by
  induction i with
  | zero =>
    rw [priorityCount, BitVec.clzAuxRec_zero]
    split <;> simp [priorityCount, BitVec.setWidth_ofNat_of_le (by decide : 32 ≤ 64)]
  | succ i ih =>
    rw [priorityCount, BitVec.clzAuxRec_succ]
    split <;> simp_all [BitVec.setWidth_ofNat_of_le (by decide : 32 ≤ 64)]

theorem priorityCount_matches_clz (word : BitVec 64) :
    priorityCount word 64 = word.clz.setWidth 32 := by
  exact priorityCount_succ word (64 - 1)

end Vesper.SortDepthCount
