namespace ParserAttachment
open Vesper

local instance : Effect_Fail ArithOverflow Option where
  raise _ := none

abbrev encodeDiagnostic := encode (m := Option)

private theorem mul_failure (code offset : Int64)
    (hm : inI64 (code.toInt * result_code_scale.toInt) = false) :
    encode (m := Option) code offset = none := by
  simp only [encode]
  rw [hm]
  rfl

private theorem add_failure (code offset : Int64)
    (hm : inI64 (code.toInt * result_code_scale.toInt) = true)
    (ha : inI64 ((code * result_code_scale).toInt + offset.toInt) = false) :
    encode (m := Option) code offset = none := by
  simp only [encode]
  rw [hm]
  simp only [Bool.not_true, Bool.false_eq_true, ite_false, pure_bind]
  rw [ha]
  rfl

private theorem sub_failure (code offset : Int64)
    (hm : inI64 (code.toInt * result_code_scale.toInt) = true)
    (ha : inI64 ((code * result_code_scale).toInt + offset.toInt) = true)
    (hs : inI64 ((-1 : Int64).toInt - (code * result_code_scale + offset).toInt) = false) :
    encode (m := Option) code offset = none := by
  simp only [encode]
  rw [hm]
  simp only [Bool.not_true, Bool.false_eq_true, ite_false, pure_bind]
  rw [ha]
  simp only [Bool.not_true, Bool.false_eq_true, ite_false]
  rw [hs]
  rfl

private theorem success (code offset : Int64)
    (hm : inI64 (code.toInt * result_code_scale.toInt) = true)
    (ha : inI64 ((code * result_code_scale).toInt + offset.toInt) = true)
    (hs : inI64 ((-1 : Int64).toInt - (code * result_code_scale + offset).toInt) = true) :
    encode (m := Option) code offset = some (-1 - (code * result_code_scale + offset)) := by
  simp only [encode]
  rw [hm]
  simp only [Bool.not_true, Bool.false_eq_true, ite_false, pure_bind]
  rw [ha]
  simp only [Bool.not_true, Bool.false_eq_true, ite_false]
  rw [hs]
  rfl
private theorem checkedValue {x : Int} (ok : inI64 x = true) :
    x.bmod (2 ^ 64) = x := by
  have bounds := of_decide_eq_true ok
  apply Int.bmod_eq_of_le
  · exact bounds.1
  · change x < 9223372036854775808
    omega

-- Every returning diagnostic encoding for nonnegative codes and offsets
-- is strictly negative, including when the inputs approach Int64 limits.
theorem recovery_is_negative (code offset result : Int64)
    (validCode : 0 ≤ code) (validOffset : 0 ≤ offset)
    (returned : encode (m := Option) code offset = some result) : result < 0 := by
  cases hm : inI64 (code.toInt * result_code_scale.toInt) with
  | false => exact False.elim (Option.some_ne_none result (returned.symm.trans (mul_failure code offset hm)))
  | true =>
    cases ha : inI64 ((code * result_code_scale).toInt + offset.toInt) with
    | false => exact False.elim (Option.some_ne_none result (returned.symm.trans (add_failure code offset hm ha)))
    | true =>
      cases hs : inI64 ((-1 : Int64).toInt - (code * result_code_scale + offset).toInt) with
      | false => exact False.elim (Option.some_ne_none result (returned.symm.trans (sub_failure code offset hm ha hs)))
      | true =>
        have equal := Option.some.inj ((success code offset hm ha hs).symm.trans returned)
        rw [← equal, Int64.lt_iff_toInt_lt, Int64.toInt_sub, checkedValue hs, Int64.toInt_add,
          checkedValue ha, Int64.toInt_mul, checkedValue hm]
        have hc := Int64.le_iff_toInt_le.mp validCode
        have ho := Int64.le_iff_toInt_le.mp validOffset
        change 0 ≤ code.toInt at hc
        change 0 ≤ offset.toInt at ho
        change -1 - (code.toInt * 4294967296 + offset.toInt) < 0
        exact Int.sub_neg_of_lt (Int.lt_of_lt_of_le (by decide : (-1 : Int) < 0)
          (Int.add_nonneg (Int.mul_nonneg hc (by decide)) ho))
end ParserAttachment
