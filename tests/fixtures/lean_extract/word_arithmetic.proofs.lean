namespace VesperProofs.WordArithmetic

/-- This instance checks both outcomes, including the exact error payload. -/
theorem signed_overflow :
    Vesper.mul_i8 (m := Except Vesper.ArithOverflow) (-128) (-1) = .error .mk ∧
    Vesper.mul_i8 (m := Except Vesper.ArithOverflow) (-128) 1 = .ok (-128) := ⟨rfl, rfl⟩

end VesperProofs.WordArithmetic
