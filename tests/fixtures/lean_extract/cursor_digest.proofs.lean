namespace VesperProofs.CursorDigest

/-- Stage 2 emits the cursor digest with a wrapping product and signed quotient. -/
theorem emitted_mix (hash word : Int64) :
    Vesper.mix hash word =
      let product := (hash + word) * 1099511628211
      product + product / 2147483648 := by
  rfl

/-- The feedback wire computation agrees with the emitted division at every input. -/
theorem emitted_feedback (product : Int64) :
    let bits := product.toBitVec
    let bias : Int := if bits.toInt < 0 then (2 : Int)^31 - 1 else 0
    ((bits + BitVec.ofInt 64 bias).sshiftRight 31).toInt =
      (product / (2147483648 : Int64)).toInt := by
  rw [Int64.toInt_div_of_ne_right _ _ (by decide)]
  exact Vesper.SignedDivision.power_two_quotient product.toBitVec 31 (by decide)

end VesperProofs.CursorDigest
