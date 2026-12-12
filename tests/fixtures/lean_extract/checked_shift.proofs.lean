namespace VesperProofs.CheckedShift

theorem checked_left_guard (value : UInt16) (count : UInt64) :
    Vesper.checked_left (m := Except Vesper.ArithOverflow) value count =
      if (count.toNat : Int) < 16 then
        .ok (value <<< UInt16.ofInt ((count.toNat : Int) % 16))
      else .error Vesper.ArithOverflow.mk := by
  by_cases fits : (count.toNat : Int) < 16 <;>
    simp [Vesper.checked_left, fits] <;> rfl

theorem checked_right_guard (value : Int64) (count : Int8) :
    Vesper.checked_right (m := Except Vesper.ArithOverflow) value count =
      if 0 ≤ count.toInt ∧ count.toInt < 64 then
        .ok (value >>> Int64.ofInt (count.toInt % 64))
      else .error Vesper.ArithOverflow.mk := by
  by_cases fits : 0 ≤ count.toInt ∧ count.toInt < 64 <;>
    simp [Vesper.checked_right, fits] <;> rfl

theorem negative_count_raises : Vesper.handle_right (-128) (-1) = 42 := by
  rfl

theorem signed_shift_fills_sign_bits : Vesper.handle_right (-128) 7 = -1 := by
  rfl

theorem count_at_width_raises : Vesper.handle_left 3 16 = 7 := by
  rfl

theorem original_wide_count_raises : Vesper.handle_left 3 65537 = 7 := by
  rfl

theorem count_below_width_passes : Vesper.handle_left 3 1 = 6 := by
  rfl

theorem fixed_shift_needs_no_failure_handler : Vesper.fixed_high_word 4294967296 = 1 := by
  rfl

theorem shift_failure_keeps_the_prior_write : Vesper.state_after_shift_failure = 7 := by
  rfl

theorem main_value : Vesper.main = 42 := by
  rfl

end VesperProofs.CheckedShift
