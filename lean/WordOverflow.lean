import Std

/- The overflow tests in vesper-sundance/src/terms.ves after interpreting
   each circuit word as a BitVec. Each successful test gives the exact
   mathematical result of the corresponding wrapping operation. -/
namespace Vesper.WordOverflow

variable {w : Nat} (x y : BitVec w)

theorem unsigned_add (safe : ¬ x + y < x) :
    (x + y).toNat = x.toNat + y.toNat := by
  rw [BitVec.lt_def, BitVec.toNat_add] at safe
  apply BitVec.toNat_add_of_lt
  by_cases h : x.toNat + y.toNat < 2 ^ w
  · exact h
  have hx := x.isLt
  have hy := y.isLt
  rw [Nat.mod_eq_sub_mod (by omega), Nat.mod_eq_of_lt (by omega)] at safe
  omega

theorem unsigned_sub (safe : ¬ x < y) :
    (x - y).toNat = x.toNat - y.toNat := by
  exact BitVec.toNat_sub_of_not_usubOverflow (by simpa [BitVec.usubOverflow_eq] using safe)

theorem signed_add (safe : ¬ (x.msb = y.msb ∧ (x + y).msb ≠ x.msb)) :
    (x + y).toInt = x.toInt + y.toInt := by
  apply BitVec.toInt_add_of_not_saddOverflow
  rw [BitVec.saddOverflow_eq]
  simpa using safe

theorem signed_sub (safe : ¬ (x.msb ≠ y.msb ∧ (x - y).msb ≠ x.msb)) :
    (x - y).toInt = x.toInt - y.toInt := by
  apply BitVec.toInt_sub_of_not_ssubOverflow
  rw [BitVec.ssubOverflow_eq]
  cases hx : x.msb <;> cases hy : y.msb <;> cases hr : (x - y).msb <;>
    simp_all

theorem unsigned_product
    (safe : x.zeroExtend (w * 2) * y.zeroExtend (w * 2) = (x * y).zeroExtend (w * 2)) :
    (x * y).toNat = x.toNat * y.toNat := by
  have eq := congrArg BitVec.toNat safe
  simp only [BitVec.zeroExtend, BitVec.toNat_mul, BitVec.toNat_setWidth_of_le (show w ≤ w * 2 by omega)] at eq
  rw [Nat.mod_eq_of_lt BitVec.toNat_mul_toNat_lt] at eq
  exact eq.symm

theorem signed_product
    (safe : x.signExtend (w * 2) * y.signExtend (w * 2) = (x * y).signExtend (w * 2)) :
    (x * y).toInt = x.toInt * y.toInt := by
  apply BitVec.toInt_mul_of_not_smulOverflow
  rw [BitVec.smulOverflow_eq, safe]
  simp only [BitVec.slt, BitVec.toInt_signExtend_of_le (show w ≤ w * 2 by omega),
    Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq]
  have upper := @BitVec.toInt_lt w (x * y)
  have lower := BitVec.le_toInt (x * y)
  rintro ⟨pos, bad⟩
  rw [BitVec.toInt_intMax, BitVec.toInt_intMin_of_pos pos] at bad
  omega

-- Above the widening threshold the unsigned checker tests recovery by
-- division. The zero factor short-circuits the nonzero division circuit.
theorem unsigned_quotient (safe : x = 0 ∨ x * y / x = y) :
    (x * y).toNat = x.toNat * y.toNat := by
  by_cases zero : x = 0
  · simp [zero]
  have recovers := congrArg BitVec.toNat (safe.resolve_left zero)
  rw [BitVec.toNat_udiv] at recovers
  apply Nat.le_antisymm
  · rw [BitVec.toNat_mul]
    exact Nat.mod_le _ _
  · rw [← recovers, Nat.mul_comm]
    exact Nat.div_mul_le_self _ _

theorem signed_neg (hw : 0 < w) (safe : x ≠ BitVec.intMin w) :
    (-x).toInt = -x.toInt := by
  have hlt : x.toInt < (2 ^ (w - 1) : Nat) := by simpa using @BitVec.toInt_lt w x
  have hle : -((2 ^ (w - 1) : Nat) : Int) ≤ x.toInt := by simpa using BitVec.le_toInt x
  have hpow : 2 ^ w = 2 * 2 ^ (w - 1) := by
    cases w with
    | zero => omega
    | succ k => simp [Nat.pow_succ, Nat.mul_comm]
  have hpos : 0 < 2 ^ (w - 1) := Nat.pow_pos (by omega)
  have hne : x.toInt ≠ -(2 ^ (w - 1) : Nat) := by
    intro heq
    apply safe
    apply BitVec.eq_of_toInt_eq
    rw [heq, BitVec.toInt_intMin_of_pos hw]
    simp
  rw [BitVec.toInt_neg]
  exact Int.bmod_eq_of_le (by omega) (by omega)

theorem signed_div_safe (hw : 0 < w) (hdiv : y ≠ 0)
    (safe : ¬ (x = BitVec.intMin w ∧ y = -1#w)) :
    (BitVec.sdiv x y).toInt = x.toInt.tdiv y.toInt := by
  rw [BitVec.toInt_sdiv]
  have hpow : 2 ^ w = 2 * 2 ^ (w - 1) := by
    cases w with
    | zero => omega
    | succ k => simp [Nat.pow_succ, Nat.mul_comm]
  have hpos : 0 < 2 ^ (w - 1) := Nat.pow_pos (by omega)
  have hx_lt : x.toInt < (2 ^ (w - 1) : Nat) := by simpa using @BitVec.toInt_lt w x
  have hx_le : -((2 ^ (w - 1) : Nat) : Int) ≤ x.toInt := by simpa using BitVec.le_toInt x
  have hy_ne : y.toInt ≠ 0 := by
    intro h
    apply hdiv
    apply BitVec.eq_of_toInt_eq
    simpa using h
  have hrange : -((2 ^ (w - 1) : Nat) : Int) ≤ x.toInt.tdiv y.toInt ∧
      x.toInt.tdiv y.toInt < (2 ^ (w - 1) : Nat) := by
    by_cases hy1 : y.toInt = 1
    · rw [hy1, Int.tdiv_one]; exact ⟨hx_le, hx_lt⟩
    · by_cases hym1 : y.toInt = -1
      · rw [hym1, Int.tdiv_neg, Int.tdiv_one]
        have hx_ne : x.toInt ≠ -((2 ^ (w - 1) : Nat) : Int) := by
          intro hxm
          apply safe
          refine ⟨?_, ?_⟩
          · apply BitVec.eq_of_toInt_eq
            rw [hxm, BitVec.toInt_intMin_of_pos hw]
            simp
          · apply BitVec.eq_of_toInt_eq
            rw [hym1]
            have hall : (-1#w) = BitVec.allOnes w := by
              apply BitVec.eq_of_toNat_eq
              simp [BitVec.toNat_neg, BitVec.toNat_allOnes]
              rw [Nat.mod_eq_of_lt (show 1 < 2 ^ w by omega)]
              exact Nat.mod_eq_of_lt (by omega)
            rw [hall, BitVec.toInt_allOnes]
            simp [Nat.ne_of_gt hw]
        omega
      · have habs_y : 2 ≤ y.toInt.natAbs := by omega
        have hq : (x.toInt.tdiv y.toInt).natAbs = x.toInt.natAbs / y.toInt.natAbs :=
          Int.natAbs_tdiv x.toInt y.toInt
        have hx_abs : x.toInt.natAbs ≤ 2 ^ (w - 1) := by omega
        have hdiv_le : x.toInt.natAbs / y.toInt.natAbs ≤ 2 ^ (w - 1) / 2 :=
          Nat.le_trans (Nat.div_le_div_right hx_abs) (Nat.div_le_div_left habs_y (by omega))
        have hlt_pow : 2 ^ (w - 1) / 2 < 2 ^ (w - 1) := by omega
        omega
  exact Int.bmod_eq_of_le (by omega) (by omega)

end Vesper.WordOverflow

