import ExtractorSoundness
import VesperExtracted.SaturatingProduction

namespace VesperProofs.ProductionWideMultiply

open Vesper.ExtractorSoundness.UnsignedArithmetic

theorem emitted_mul_wide_matches (a b : UInt64) :
    Vesper.mul_wide a b = wideMultiply64 a b := by
  rfl

theorem emitted_saturation_matches (a b : UInt64) :
    (Vesper.saturating_mul_u64 a b).toNat =
      min (a.toNat * b.toNat) (2 ^ 64 - 1) := by
  change (if (Vesper.mul_wide a b).2 != 0 then (18446744073709551615 : UInt64)
    else (Vesper.mul_wide a b).1).toNat = _
  rw [emitted_mul_wide_matches]
  have maximum : (18446744073709551615 : UInt64) = UInt64.ofNat (2 ^ 64 - 1) := by decide
  rw [maximum]
  simpa only [saturatingProduct64, bne_iff_ne] using saturatingProduct64_value a b

end VesperProofs.ProductionWideMultiply

namespace VesperProofs.ProductionNarrowMultiply

private theorem widen_value (n : Nat) (fits : n < 2 ^ 32) :
    (UInt64.ofInt (Int.ofNat n)).toNat = n := by
  have wide : n < 2 ^ 64 := Nat.lt_trans fits (by decide)
  have wideInt : (n : Int) < 2 ^ 64 := by exact_mod_cast wide
  change (UInt64.ofNat (((n : Int) % 2 ^ 64).toNat)).toNat = n
  rw [Int.emod_eq_of_lt (Int.natCast_nonneg _) wideInt, Int.toNat_natCast,
    UInt64.toNat_ofNat_of_lt' wide]

private theorem product_value (a b : Nat) (ha : a < 2 ^ 32) (hb : b < 2 ^ 32) :
    (UInt64.ofInt (Int.ofNat a) * UInt64.ofInt (Int.ofNat b)).toNat = a * b := by
  rw [UInt64.toNat_mul, widen_value a ha, widen_value b hb]
  have bounded : a * b < (2 ^ 32) * (2 ^ 32) := Nat.mul_lt_mul_of_lt_of_lt ha hb
  exact Nat.mod_eq_of_lt bounded

private theorem clamp_value (product limit : Nat) (positive : 0 < limit) :
    (if limit - 1 < product then limit - 1 else product % limit) =
      min product (limit - 1) := by
  by_cases overflow : limit - 1 < product
  · rw [ite_eq_left overflow, Nat.min_eq_right (Nat.le_of_lt overflow)]
  · have fits : product < limit := by omega
    rw [ite_eq_right overflow, Nat.mod_eq_of_lt fits, Nat.min_eq_left (by omega)]

theorem emitted_u8_product (a b : UInt8) :
    (Vesper.saturating_mul_u8 a b).toNat = min (a.toNat * b.toNat) (2 ^ 8 - 1) := by
  let p := UInt64.ofInt (Int.ofNat a.toNat) * UInt64.ofInt (Int.ofNat b.toNat)
  have exactProduct := product_value a.toNat b.toNat
    (Nat.lt_trans a.toNat_lt (by decide)) (Nat.lt_trans b.toNat_lt (by decide))
  change (if decide (p > (255 : UInt64)) then (255 : UInt8)
    else UInt8.ofInt (Int.ofNat p.toNat)).toNat = _
  simp only [decide_eq_true_eq, UInt64.lt_iff_toNat_lt]
  have narrowed : (UInt8.ofInt (Int.ofNat p.toNat)).toNat = p.toNat % 2 ^ 8 := by
    change (((p.toNat : Int) % 2 ^ 8).toNat % 2 ^ 8) = _
    rw [Int.toNat_emod (Int.natCast_nonneg _) (by decide)]
    exact Nat.mod_mod _ _
  rw [apply_ite UInt8.toNat, narrowed, ← exactProduct]
  exact clamp_value p.toNat (2 ^ 8) (by decide)

theorem emitted_u16_product (a b : UInt16) :
    (Vesper.saturating_mul_u16 a b).toNat = min (a.toNat * b.toNat) (2 ^ 16 - 1) := by
  let p := UInt64.ofInt (Int.ofNat a.toNat) * UInt64.ofInt (Int.ofNat b.toNat)
  have exactProduct := product_value a.toNat b.toNat
    (Nat.lt_trans a.toNat_lt (by decide)) (Nat.lt_trans b.toNat_lt (by decide))
  change (if decide (p > (65535 : UInt64)) then (65535 : UInt16)
    else UInt16.ofInt (Int.ofNat p.toNat)).toNat = _
  simp only [decide_eq_true_eq, UInt64.lt_iff_toNat_lt]
  have narrowed : (UInt16.ofInt (Int.ofNat p.toNat)).toNat = p.toNat % 2 ^ 16 := by
    change (((p.toNat : Int) % 2 ^ 16).toNat % 2 ^ 16) = _
    rw [Int.toNat_emod (Int.natCast_nonneg _) (by decide)]
    exact Nat.mod_mod _ _
  rw [apply_ite UInt16.toNat, narrowed, ← exactProduct]
  exact clamp_value p.toNat (2 ^ 16) (by decide)

theorem emitted_u32_product (a b : UInt32) :
    (Vesper.saturating_mul_u32 a b).toNat = min (a.toNat * b.toNat) (2 ^ 32 - 1) := by
  let p := UInt64.ofInt (Int.ofNat a.toNat) * UInt64.ofInt (Int.ofNat b.toNat)
  have exactProduct := product_value a.toNat b.toNat
    a.toNat_lt b.toNat_lt
  change (if decide (p > (4294967295 : UInt64)) then (4294967295 : UInt32)
    else UInt32.ofInt (Int.ofNat p.toNat)).toNat = _
  simp only [decide_eq_true_eq, UInt64.lt_iff_toNat_lt]
  have narrowed : (UInt32.ofInt (Int.ofNat p.toNat)).toNat = p.toNat % 2 ^ 32 := by
    change (((p.toNat : Int) % 2 ^ 32).toNat % 2 ^ 32) = _
    rw [Int.toNat_emod (Int.natCast_nonneg _) (by decide)]
    exact Nat.mod_mod _ _
  rw [apply_ite UInt32.toNat, narrowed, ← exactProduct]
  exact clamp_value p.toNat (2 ^ 32) (by decide)

end VesperProofs.ProductionNarrowMultiply

namespace VesperProofs.ProductionSignedMultiply

open Vesper.ExtractorSoundness.UnsignedArithmetic

private def signedLimit : Nat := 2 ^ 63
private def wordLimit : Nat := 2 ^ 64

private theorem unsigned_of_int_bits (x : Int) :
    (UInt64.ofInt x).toBitVec = BitVec.ofInt 64 x := by
  apply BitVec.eq_of_toNat_eq
  rw [UInt64.toNat_toBitVec, UInt64.ofInt, BitVec.toNat_ofInt]
  apply UInt64.toNat_ofNat_of_lt'
  have nonneg := Int.emod_nonneg x (show (2 : Int) ^ 64 ≠ 0 by decide)
  have fits := Int.emod_lt_of_pos x (show (0 : Int) < 2 ^ 64 by decide)
  change (x % (2 : Int) ^ 64).toNat < 2 ^ 64
  exact (Int.toNat_lt nonneg).mpr fits

private theorem unsigned_of_int_small (x : Int) (nonneg : 0 ≤ x) (fits : x < (wordLimit : Int)) :
    (UInt64.ofInt x).toNat = x.toNat := by
  change x < (↑(2 ^ 64 : Nat) : Int) at fits
  rw [← UInt64.toNat_toBitVec, unsigned_of_int_bits, BitVec.toNat_ofInt,
    Int.emod_eq_of_lt nonneg fits]

private theorem unsigned_negate_of_int (x : Int) :
    (0 : UInt64) - UInt64.ofInt x = UInt64.ofInt (-x) := by
  apply UInt64.toBitVec_inj.mp
  rw [UInt64.toBitVec_sub, unsigned_of_int_bits, unsigned_of_int_bits, BitVec.ofInt_neg]
  exact BitVec.zero_sub _

private theorem magnitude_exact (x : Int64) : (Vesper.magnitude_i64 x).toNat = x.toInt.natAbs := by
  change (if decide (x < 0) = true then (0 : UInt64) - UInt64.ofInt x.toInt
    else UInt64.ofInt x.toInt).toNat = _
  simp only [decide_eq_true_eq, Int64.lt_iff_toInt_lt]
  change (if x.toInt < 0 then (0 : UInt64) - UInt64.ofInt x.toInt else UInt64.ofInt x.toInt).toNat = _
  have lower := Int64.le_toInt x
  have upper := Int64.toInt_lt x
  by_cases neg : x.toInt < 0
  · rw [ite_eq_left neg, unsigned_negate_of_int, unsigned_of_int_small]
    · omega
    · omega
    · change -x.toInt < (18446744073709551616 : Int)
      omega
  · rw [ite_eq_right neg, unsigned_of_int_small]
    · omega
    · omega
    · change x.toInt < (18446744073709551616 : Int)
      omega


private theorem unsigned_rebuild (x : UInt64) : UInt64.ofInt (x.toNat : Int) = x := by
  apply UInt64.toNat_inj.mp
  rw [unsigned_of_int_small]
  · rfl
  · omega
  · exact Int.ofNat_lt.mpr x.toNat_lt

private theorem negative_result (lo : UInt64) (fits : lo.toNat ≤ signedLimit) :
    (Int64.ofInt ((0 - lo).toNat : Int)).toInt = -(lo.toNat : Int) := by
  have cast_neg : Int64.ofInt ((0 - lo).toNat : Int) = Int64.ofInt (-(lo.toNat : Int)) := by
    apply Int64.toBitVec_inj.mp
    rw [Int64.toBitVec_ofInt, Int64.toBitVec_ofInt, ← unsigned_of_int_bits, ← unsigned_of_int_bits,
      unsigned_rebuild, ← unsigned_negate_of_int, unsigned_rebuild]
  rw [cast_neg]
  apply Int64.toInt_ofInt_of_le
  · change lo.toNat ≤ 9223372036854775808 at fits
    omega
  · omega

private theorem positive_result (lo : UInt64) (fits : lo.toNat < signedLimit) :
    (Int64.ofInt (lo.toNat : Int)).toInt = lo.toNat := by
  apply Int64.toInt_ofInt_of_le
  · omega
  · exact Int.ofNat_lt.mpr fits

private theorem split_fits (a b : UInt64) {limit : Nat} (small : limit < wordLimit) :
    let (lo, hi) := wideMultiply64 a b
    (hi = 0 ∧ lo.toNat ≤ limit) ↔ a.toNat * b.toNat ≤ limit := by
  have lowWord : (wideMultiply64 a b).1.toNat = a.toNat * b.toNat % wordLimit :=
    (wideMultiply64_words a b).1
  have highWord : (wideMultiply64 a b).2.toNat = a.toNat * b.toNat / wordLimit :=
    (wideMultiply64_words a b).2
  dsimp only
  rw [← UInt64.toNat_inj, lowWord, highWord]
  change ((a.toNat * b.toNat) / wordLimit = 0 ∧ (a.toNat * b.toNat) % wordLimit ≤ limit) ↔ _
  have positive : 0 < wordLimit := by decide
  constructor
  · rintro ⟨zero, bound⟩
    have decomposition := Nat.mod_add_div (a.toNat * b.toNat) wordLimit
    rw [zero, Nat.mul_zero, Nat.add_zero] at decomposition
    exact decomposition ▸ bound
  · intro bound
    have fits := Nat.lt_of_le_of_lt bound small
    exact ⟨Nat.div_eq_of_lt fits, by rwa [Nat.mod_eq_of_lt fits]⟩

private theorem product_sign (a b : Int) :
    a * b = if (decide (a < 0) != decide (b < 0)) then
      -((a.natAbs * b.natAbs : Nat) : Int)
    else ((a.natAbs * b.natAbs : Nat) : Int) := by
  by_cases aneg : a < 0 <;> by_cases bneg : b < 0
  · have ea := Int.eq_neg_natAbs_of_nonpos (Int.le_of_lt aneg)
    have eb := Int.eq_neg_natAbs_of_nonpos (Int.le_of_lt bneg)
    simp [aneg, bneg, Int.natCast_mul]
    calc
      a * b = -(a.natAbs : Int) * -(b.natAbs : Int) := by rw [← ea, ← eb]
      _ = _ := Int.neg_mul_neg _ _
  · have ea := Int.eq_neg_natAbs_of_nonpos (Int.le_of_lt aneg)
    have eb := Int.eq_natAbs_of_nonneg (Int.le_of_not_gt bneg)
    simp [aneg, bneg, Int.natCast_mul]
    calc
      a * b = -(a.natAbs : Int) * (b.natAbs : Int) := by rw [← ea, ← eb]
      _ = _ := Int.neg_mul _ _
  · have ea := Int.eq_natAbs_of_nonneg (Int.le_of_not_gt aneg)
    have eb := Int.eq_neg_natAbs_of_nonpos (Int.le_of_lt bneg)
    simp [aneg, bneg, Int.natCast_mul]
    calc
      a * b = (a.natAbs : Int) * -(b.natAbs : Int) := by rw [← ea, ← eb]
      _ = _ := Int.mul_neg _ _
  · have ea := Int.eq_natAbs_of_nonneg (Int.le_of_not_gt aneg)
    have eb := Int.eq_natAbs_of_nonneg (Int.le_of_not_gt bneg)
    simp [aneg, bneg, Int.natCast_mul]
    rw [← ea, ← eb]


private def magnitudeOverflow (lo hi limit : UInt64) : Bool :=
  if hi != 0 then true else decide (limit < lo)

private def finish (negative : Bool) (lo hi : UInt64) : Int64 :=
  let limit : UInt64 := if negative then 9223372036854775808 else 9223372036854775807
  if magnitudeOverflow lo hi limit then Vesper.bound_i64 negative
  else if negative then Int64.ofInt ((0 - lo).toNat : Int)
  else Int64.ofInt (lo.toNat : Int)

private theorem emitted_signed_layout (a b : Int64) :
    Vesper.saturating_mul_i64 a b =
      let (lo, hi) := wideMultiply64 (Vesper.magnitude_i64 a) (Vesper.magnitude_i64 b)
      finish (decide (a < 0) != decide (b < 0)) lo hi := by
  unfold Vesper.saturating_mul_i64 Vesper.«$block_saturating_mul_i64_0»
  dsimp only
  rw [VesperProofs.ProductionWideMultiply.emitted_mul_wide_matches]
  generalize wideMultiply64 (Vesper.magnitude_i64 a) (Vesper.magnitude_i64 b) = words
  obtain ⟨lo, hi⟩ := words
  by_cases sign : (decide (a < 0) != decide (b < 0)) = true <;>
    by_cases high : (hi != 0) = true <;>
    simp only [Id.run, pure, sign, high, reduceIte, finish, magnitudeOverflow,
      Vesper.«$block_saturating_mul_i64_1», Vesper.«$block_saturating_mul_i64_2»,
      Vesper.«$block_saturating_mul_i64_4», Vesper.«$block_saturating_mul_i64_5»,
      Vesper.«$block_saturating_mul_i64_10», Vesper.«$block_saturating_mul_i64_11»] <;> rfl

private theorem overflow_iff (a b limit : UInt64) :
    let (lo, hi) := wideMultiply64 a b
    magnitudeOverflow lo hi limit = true ↔ limit.toNat < a.toNat * b.toNat := by
  have fits := split_fits a b (limit := limit.toNat) limit.toNat_lt
  dsimp only at fits ⊢
  by_cases zero : (wideMultiply64 a b).2 = 0
  · have upper : (wideMultiply64 a b).1.toNat ≤ limit.toNat ↔ a.toNat * b.toNat ≤ limit.toNat := by
      simpa only [zero, true_and] using fits
    simp only [magnitudeOverflow, zero, bne_self_eq_false, Bool.false_eq_true, reduceIte,
      decide_eq_true_eq, UInt64.lt_iff_toNat_lt]
    omega
  · have overflow : ¬a.toNat * b.toNat ≤ limit.toNat := fun small => zero (fits.mpr small).1
    simp [magnitudeOverflow, zero, Nat.lt_of_not_ge overflow]

private theorem finish_exact (negative : Bool) (a b : UInt64) :
    let (lo, hi) := wideMultiply64 a b
    (finish negative lo hi).toInt =
      if negative then -((min (a.toNat * b.toNat) signedLimit : Nat) : Int)
      else (min (a.toNat * b.toNat) (signedLimit - 1) : Nat) := by
  let lo := (wideMultiply64 a b).1
  let hi := (wideMultiply64 a b).2
  let product := a.toNat * b.toNat
  have lowWord : lo.toNat = product % wordLimit := (wideMultiply64_words a b).1
  cases negative
  · have overflow : magnitudeOverflow lo hi 9223372036854775807 = true ↔ signedLimit - 1 < product :=
      overflow_iff a b 9223372036854775807
    change (if magnitudeOverflow lo hi 9223372036854775807 then Vesper.bound_i64 false
      else Int64.ofInt (lo.toNat : Int)).toInt = (min product (signedLimit - 1) : Nat)
    by_cases fits : product ≤ signedLimit - 1
    · have noOverflow : ¬magnitudeOverflow lo hi 9223372036854775807 = true :=
        fun yes => (Nat.not_lt_of_ge fits) (overflow.mp yes)
      have small : product < wordLimit := Nat.lt_of_le_of_lt fits (by decide)
      have lowExact := lowWord.trans (Nat.mod_eq_of_lt small)
      have lowFits : lo.toNat < signedLimit := by
        rw [lowExact]
        have nonzero : 0 < signedLimit := by decide
        omega
      rw [ite_eq_right noOverflow, positive_result lo lowFits, lowExact, Nat.min_eq_left fits]
    · rw [ite_eq_left (overflow.mpr (Nat.lt_of_not_ge fits)), Nat.min_eq_right (by omega)]
      rfl
  · have overflow : magnitudeOverflow lo hi 9223372036854775808 = true ↔ signedLimit < product :=
      overflow_iff a b 9223372036854775808
    change (if magnitudeOverflow lo hi 9223372036854775808 then Vesper.bound_i64 true
      else Int64.ofInt ((0 - lo).toNat : Int)).toInt = -((min product signedLimit : Nat) : Int)
    by_cases fits : product ≤ signedLimit
    · have noOverflow : ¬magnitudeOverflow lo hi 9223372036854775808 = true :=
        fun yes => (Nat.not_lt_of_ge fits) (overflow.mp yes)
      have small : product < wordLimit := Nat.lt_of_le_of_lt fits (by decide)
      have lowExact := lowWord.trans (Nat.mod_eq_of_lt small)
      have lowFits : lo.toNat ≤ signedLimit := lowExact ▸ fits
      rw [ite_eq_right noOverflow, negative_result lo lowFits, lowExact, Nat.min_eq_left fits]
    · rw [ite_eq_left (overflow.mpr (Nat.lt_of_not_ge fits)), Nat.min_eq_right (by omega)]
      rfl

private theorem clamp_negative (product : Nat) :
    -((min product signedLimit : Nat) : Int) =
      min (9223372036854775807 : Int) (max (-9223372036854775808 : Int) (-(product : Int))) := by
  have limit : signedLimit = 9223372036854775808 := rfl
  by_cases fits : product ≤ signedLimit
  · rw [Nat.min_eq_left fits, Int.max_eq_right (by omega), Int.min_eq_right (by omega)]
  · rw [Nat.min_eq_right (by omega), Int.max_eq_left (by omega), Int.min_eq_right (by omega)]
    rw [limit]
    rfl

private theorem clamp_positive (product : Nat) :
    ((min product (signedLimit - 1) : Nat) : Int) =
      min (9223372036854775807 : Int) (max (-9223372036854775808 : Int) (product : Int)) := by
  have limit : signedLimit - 1 = 9223372036854775807 := rfl
  rw [Int.max_eq_right (by omega), limit]
  by_cases fits : product ≤ 9223372036854775807
  · rw [Nat.min_eq_left fits, Int.min_eq_right (by omega)]
  · rw [Nat.min_eq_right (by omega), Int.min_eq_left (by omega)]
    rfl

/-- The extracted signed saturating multiplier clamps the exact integer product. -/
theorem emitted_signed_saturation_matches (a b : Int64) :
    (Vesper.saturating_mul_i64 a b).toInt =
      min (9223372036854775807 : Int) (max (-9223372036854775808 : Int) (a.toInt * b.toInt)) := by
  have sign_matches (value : Int64) : (value < 0) ↔ value.toInt < 0 :=
    Int64.lt_iff_toInt_lt
  calc
    _ = _ := congrArg Int64.toInt (emitted_signed_layout a b)
    _ = _ := finish_exact (decide (a < 0) != decide (b < 0)) (Vesper.magnitude_i64 a) (Vesper.magnitude_i64 b)
    _ = _ := by
      simp only [magnitude_exact, sign_matches, product_sign a.toInt b.toInt]
      by_cases negative : (decide (a.toInt < 0) != decide (b.toInt < 0)) = true
      · simpa only [negative, Bool.false_eq_true, reduceIte] using clamp_negative (a.toInt.natAbs * b.toInt.natAbs)
      · simpa only [negative, Bool.false_eq_true, reduceIte] using clamp_positive (a.toInt.natAbs * b.toInt.natAbs)

end VesperProofs.ProductionSignedMultiply

namespace VesperProofs.ProductionSignedNarrowMultiply

/-- The emitted i8 clamp agrees with clamping an exact integer. -/
theorem emitted_clamp_i8_matches (x : Int64) :
    (Vesper.clamp_i8 x).toInt =
      min (127 : Int) (max (-128 : Int) x.toInt) := by
  have lower : (-128 : Int64).toInt = -128 := by decide
  have upper : (127 : Int64).toInt = 127 := by decide
  simp only [Vesper.clamp_i8, Vesper.«$block_clamp_i8_0»,
    Vesper.«$block_clamp_i8_1», Vesper.«$block_clamp_i8_2»,
    Vesper.«$block_clamp_i8_3», Vesper.«$block_clamp_i8_4»,
    Vesper.«$block_clamp_i8_5», Vesper.«$block_clamp_i8_6»,
    Id.run, pure, decide_eq_true_eq, Int64.lt_iff_toInt_lt, gt_iff_lt, lower, upper]
  split
  · rw [Int.max_eq_left (by omega), Int.min_eq_right (by decide)]
    decide
  · split
    · rw [Int.max_eq_right (by omega), Int.min_eq_left (by omega)]
      decide
    · rw [Int.max_eq_right (by omega), Int.min_eq_right (by omega)]
      exact Int8.toInt_ofInt_of_le (by omega) (by omega)

/-- The emitted i16 clamp agrees with clamping an exact integer. -/
theorem emitted_clamp_i16_matches (x : Int64) :
    (Vesper.clamp_i16 x).toInt =
      min (32767 : Int) (max (-32768 : Int) x.toInt) := by
  have lower : (-32768 : Int64).toInt = -32768 := by decide
  have upper : (32767 : Int64).toInt = 32767 := by decide
  simp only [Vesper.clamp_i16, Vesper.«$block_clamp_i16_0»,
    Vesper.«$block_clamp_i16_1», Vesper.«$block_clamp_i16_2»,
    Vesper.«$block_clamp_i16_3», Vesper.«$block_clamp_i16_4»,
    Vesper.«$block_clamp_i16_5», Vesper.«$block_clamp_i16_6»,
    Id.run, pure, decide_eq_true_eq, Int64.lt_iff_toInt_lt, gt_iff_lt, lower, upper]
  split
  · rw [Int.max_eq_left (by omega), Int.min_eq_right (by decide)]
    decide
  · split
    · rw [Int.max_eq_right (by omega), Int.min_eq_left (by omega)]
      decide
    · rw [Int.max_eq_right (by omega), Int.min_eq_right (by omega)]
      exact Int16.toInt_ofInt_of_le (by omega) (by omega)

/-- The emitted i32 clamp agrees with clamping an exact integer. -/
theorem emitted_clamp_i32_matches (x : Int64) :
    (Vesper.clamp_i32 x).toInt =
      min (2147483647 : Int) (max (-2147483648 : Int) x.toInt) := by
  have lower : (-2147483648 : Int64).toInt = -2147483648 := by decide
  have upper : (2147483647 : Int64).toInt = 2147483647 := by decide
  simp only [Vesper.clamp_i32, Vesper.«$block_clamp_i32_0»,
    Vesper.«$block_clamp_i32_1», Vesper.«$block_clamp_i32_2»,
    Vesper.«$block_clamp_i32_3», Vesper.«$block_clamp_i32_4»,
    Vesper.«$block_clamp_i32_5», Vesper.«$block_clamp_i32_6»,
    Id.run, pure, decide_eq_true_eq, Int64.lt_iff_toInt_lt, gt_iff_lt, lower, upper]
  split
  · rw [Int.max_eq_left (by omega), Int.min_eq_right (by decide)]
    decide
  · split
    · rw [Int.max_eq_right (by omega), Int.min_eq_left (by omega)]
      decide
    · rw [Int.max_eq_right (by omega), Int.min_eq_right (by omega)]
      exact Int32.toInt_ofInt_of_le (by omega) (by omega)

private theorem exact_signed_product (a b : BitVec width) (positive : 0 < width)
    (wideEnough : 2 * width ≤ 64) :
    (Int64.ofInt a.toInt * Int64.ofInt b.toInt).toInt = a.toInt * b.toInt :=
  Vesper.ExtractorSoundness.SignedArithmetic.widened_signed_product a b positive wideEnough

/-- The emitted i8 saturating multiplier clamps the exact integer product. -/
theorem emitted_saturating_mul_i8_matches (a b : Int8) :
    (Vesper.saturating_mul_i8 a b).toInt =
      min (127 : Int) (max (-128 : Int) (a.toInt * b.toInt)) := by
  change (Vesper.clamp_i8 (Int64.ofInt a.toInt * Int64.ofInt b.toInt)).toInt = _
  have exactProduct := exact_signed_product a.toBitVec b.toBitVec (by decide) (by decide)
  simp only [Int8.toInt_toBitVec] at exactProduct
  rw [emitted_clamp_i8_matches, exactProduct]

/-- The emitted i16 saturating multiplier clamps the exact integer product. -/
theorem emitted_saturating_mul_i16_matches (a b : Int16) :
    (Vesper.saturating_mul_i16 a b).toInt =
      min (32767 : Int) (max (-32768 : Int) (a.toInt * b.toInt)) := by
  change (Vesper.clamp_i16 (Int64.ofInt a.toInt * Int64.ofInt b.toInt)).toInt = _
  have exactProduct := exact_signed_product a.toBitVec b.toBitVec (by decide) (by decide)
  simp only [Int16.toInt_toBitVec] at exactProduct
  rw [emitted_clamp_i16_matches, exactProduct]

/-- The emitted i32 saturating multiplier clamps the exact integer product. -/
theorem emitted_saturating_mul_i32_matches (a b : Int32) :
    (Vesper.saturating_mul_i32 a b).toInt =
      min (2147483647 : Int) (max (-2147483648 : Int) (a.toInt * b.toInt)) := by
  change (Vesper.clamp_i32 (Int64.ofInt a.toInt * Int64.ofInt b.toInt)).toInt = _
  have exactProduct := exact_signed_product a.toBitVec b.toBitVec (by decide) (by decide)
  simp only [Int32.toInt_toBitVec] at exactProduct
  rw [emitted_clamp_i32_matches, exactProduct]

/-- Multiplying in the input width before clamping loses the positive
overflow in the product of the minimum signed byte and negative one. -/
theorem narrow_product_loses_saturation :
    Vesper.saturating_mul_i8 (-128) (-1) ≠ (-128 : Int8) * (-1 : Int8) := by
  decide

end VesperProofs.ProductionSignedNarrowMultiply
