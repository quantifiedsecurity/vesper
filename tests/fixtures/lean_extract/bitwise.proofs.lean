namespace VesperProofs.Bitwise

theorem mask_bits (value mask set : UInt64) :
    (Vesper.mask_u64 value mask set).toBitVec = (value.toBitVec &&& mask.toBitVec) ||| set.toBitVec := by
  rfl

theorem xor_bits (left right : Int64) :
    (Vesper.xor_i64 left right).toBitVec = left.toBitVec ^^^ right.toBitVec := by
  rfl

theorem xor_inside_fuelled_recursion :
    Vesper.«xor_down$fuel» (m := Option) 4 3 41 = some 41 := by
  rfl

theorem negative_shift_count :
    Vesper.shift_signed (-128) (-1) = -1 := by
  rfl

theorem count_wraps_to_narrow_width :
    Vesper.shift_unsigned 3 17 = 6 := by
  rfl

theorem shift_inside_fuelled_recursion :
    Vesper.«shift_down$fuel» (m := Option) 4 3 1 (-15) = some 8 := by
  rfl

theorem main_value : Vesper.main = 42 := by
  rfl

end VesperProofs.Bitwise
