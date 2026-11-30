namespace Vesper

theorem accepted_range_equal (fuel : Nat) (left right : Array UInt8)
    (start count : UInt64)
    (accepted : «same_range$fuel» (m := Option) fuel left right start count = some true)
    (fits : start.toNat + count.toNat ≤ 2 ^ 64)
    (idx : Nat) (first : start.toNat ≤ idx) (last : idx < start.toNat + count.toNat) :
    left[idx]? = right[idx]? := by
  induction fuel generalizing start count idx with
  | zero => simp [«same_range$fuel», VesperDiverge.diverge] at accepted
  | succ rest ih =>
    by_cases empty : count = 0
    · subst count
      simp at last
      omega
    by_cases single : count = 1
    · subst count
      have pos : idx = start.toNat := by
        simp at last
        omega
      subst idx
      cases hl : left[start.toNat]? with
      | none => simp [«same_range$fuel», hl] at accepted
      | some l =>
        cases hr : right[start.toNat]? with
        | none => simp [«same_range$fuel», hl, hr] at accepted
        | some r =>
          simp [«same_range$fuel», hl, hr] at accepted
          simp [accepted]
    have nonzero : count.toNat ≠ 0 := fun h => empty (UInt64.toNat_inj.mp (by simpa using h))
    have notOne : count.toNat ≠ 1 := fun h => single (UInt64.toNat_inj.mp (by simpa using h))
    let half := count / 2
    let tail := count - half
    have halfNat : half.toNat = count.toNat / 2 := by simp [half, UInt64.toNat_div]
    have headBound : half.toNat ≤ count.toNat := by omega
    have tailNat : tail.toNat = count.toNat - half.toNat :=
      UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr headBound)
    have nextNat : (start + half).toNat = start.toNat + half.toNat := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt]
      omega
    cases headResult : «same_range$fuel» (m := Option) rest left right start half with
    | none =>
      simp [«same_range$fuel», empty, single, half, headResult] at accepted
    | some passes =>
      cases passes with
      | false =>
        simp [«same_range$fuel», empty, single, half, headResult] at accepted
      | true =>
        have tailResult : «same_range$fuel» (m := Option) rest left right (start + half) tail = some true := by
          simpa [«same_range$fuel», empty, single, half, tail, headResult] using accepted
        by_cases head : idx < start.toNat + half.toNat
        · exact ih start half headResult (by omega) idx first head
        · exact ih (start + half) tail tailResult (by omega) idx (by omega) (by omega)

theorem accepted_bytes_equal (fuel : Nat) (left right : Array UInt8)
    (leftFits : left.size < 2 ^ 64) (rightFits : right.size < 2 ^ 64)
    (accepted : «same_bytes$fuel» (m := Option) fuel left right = some true) :
    left = right := by
  cases fuel with
  | zero => simp [«same_bytes$fuel», VesperDiverge.diverge] at accepted
  | succ rest =>
    have leftSize : left.size.toUInt64.toNat = left.size := by
      simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt leftFits
    have rightSize : right.size.toUInt64.toNat = right.size := by
      simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt rightFits
    by_cases sameSize : left.size.toUInt64 = right.size.toUInt64
    · have length : left.size = right.size := by
        simpa only [leftSize, rightSize] using congrArg UInt64.toNat sameSize
      have acceptedRange : «same_range$fuel» (m := Option) rest left right 0 left.size.toUInt64 = some true := by
        simpa [«same_bytes$fuel», sameSize] using accepted
      apply Array.ext_getElem?
      intro index
      by_cases within : index < left.size
      · exact accepted_range_equal rest left right 0 left.size.toUInt64 acceptedRange
          (by simp only [UInt64.toNat_zero, leftSize]; omega)
          index (by simp) (by simpa only [UInt64.toNat_zero, leftSize, Nat.zero_add] using within)
      · rw [Array.getElem?_eq_none (by omega : left.size ≤ index),
            Array.getElem?_eq_none (by omega : right.size ≤ index)]
    · simp [«same_bytes$fuel», sameSize] at accepted

theorem equal_range_completes (depth : Nat) (bytes : Array UInt8)
    (start count : UInt64)
    (fits : bytes.size < 2 ^ 64)
    (range : start.toNat + count.toNat ≤ bytes.size)
    (budget : count.toNat ≤ 2 ^ depth) :
    «same_range$fuel» (m := Option) (depth + 1) bytes bytes start count = some true := by
  induction depth generalizing start count with
  | zero =>
    have small : count.toNat ≤ 1 := by simpa using budget
    by_cases empty : count = 0
    · simp [«same_range$fuel», empty]
    · have single : count = 1 := by
        apply UInt64.toNat_inj.mp
        have nz : count.toNat ≠ 0 := fun h => empty (UInt64.toNat_inj.mp (by simpa using h))
        simp
        omega
      have within : start.toNat < bytes.size := by
        simp only [single, UInt64.toNat_one] at range
        omega
      simp [«same_range$fuel», single, Array.getElem?_eq_getElem within]
  | succ level ih =>
    by_cases empty : count = 0
    · simp [«same_range$fuel», empty]
    by_cases single : count = 1
    · have within : start.toNat < bytes.size := by
        simp only [single, UInt64.toNat_one] at range
        omega
      simp [«same_range$fuel», single, Array.getElem?_eq_getElem within]
    let half := count / 2
    let tail := count - half
    have halfNat : half.toNat = count.toNat / 2 := by simp [half, UInt64.toNat_div]
    have headBound : half.toNat ≤ count.toNat := by omega
    have tailNat : tail.toNat = count.toNat - half.toNat :=
      UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr headBound)
    have nextNat : (start + half).toNat = start.toNat + half.toNat := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt]
      omega
    rw [Nat.pow_succ] at budget
    have headResult := ih start half (by omega) (by omega)
    have tailResult := ih (start + half) tail (by omega) (by omega)
    have headExact : «same_range$fuel» (m := Option) (level + 1) bytes bytes start (count / 2) = some true := headResult
    have tailExact : «same_range$fuel» (m := Option) (level + 1) bytes bytes
        (start + count / 2) (count - count / 2) = some true := tailResult
    rw [«same_range$fuel»]
    simp [empty, single, headExact, tailExact]

theorem equal_bytes_complete (bytes : Array UInt8) (fits : bytes.size < 2 ^ 64) :
    «same_bytes$fuel» (m := Option) 66 bytes bytes = some true := by
  have size : bytes.size.toUInt64.toNat = bytes.size := by
    simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt fits
  have completes := equal_range_completes 64 bytes 0 bytes.size.toUInt64 fits
    (by simp only [UInt64.toNat_zero, size, Nat.zero_add, Nat.le_refl])
    (by simpa only [size] using Nat.le_of_lt fits)
  simpa [«same_bytes$fuel»] using completes

end Vesper
