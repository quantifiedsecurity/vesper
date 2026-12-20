namespace VesperProofs.ScalarConstants

theorem enum_widths : Vesper.byte_edge = (255 : UInt8) ∧ Vesper.wide_edge = (255 : UInt64) :=
  ⟨rfl, rfl⟩

theorem nullary_callback : Vesper.main = Vesper.byte_edge := rfl

theorem no_fuel (n : UInt64) :
    Vesper.«select_byte$fuel» (m := Option) 0 n = none := rfl

theorem constant_in_recursion :
    Vesper.«select_byte$fuel» (m := Option) 16 2 = some 255 := rfl

end VesperProofs.ScalarConstants
