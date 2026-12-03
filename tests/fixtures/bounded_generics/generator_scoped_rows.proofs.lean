namespace Vesper.ScopedRowProof

-- Both instances implement Source for Sensor. The labelled requirements
-- select the appropriate handler even when the handlers have the same type.
theorem selected_conformances {m : Type → Type} [Monad m] [LawfulMonad m]
    (left right : Effect_Offset m) :
    from_function («$cap0» := left) («$cap1» := right) = (do
      let a ← left.offset
      let b ← right.offset
      pure (a * 2 + b)) := by
  let Frame := _generator_frame_readings Sensor
  have a : «_generator_frame_readings::next$mono$4-0-6-$fncap:from_function:0-Offset-2.Sensor»
      («$cap0» := left) («readings$mono$4-0-6-$fncap:from_function:0-Offset-2.Sensor» {}) =
      (do let n ← left.offset; pure (some n, (⟨0, none⟩ : Frame)) : m _) := by
    simp [«readings$mono$4-0-6-$fncap:from_function:0-Offset-2.Sensor»,
      «_generator_frame_readings::next$mono$4-0-6-$fncap:from_function:0-Offset-2.Sensor»,
      «impl$Source-0-4-0-6-left-Offset-2-2.Sensor$value»]
    rfl
  have b : «_generator_frame_readings::next$mono$4-0-6-$fncap:from_function:1-Offset-2.Sensor»
      («$cap0» := right) («readings$mono$4-0-6-$fncap:from_function:1-Offset-2.Sensor» {}) =
      (do let n ← right.offset; pure (some n, (⟨0, none⟩ : Frame)) : m _) := by
    simp [«readings$mono$4-0-6-$fncap:from_function:1-Offset-2.Sensor»,
      «_generator_frame_readings::next$mono$4-0-6-$fncap:from_function:1-Offset-2.Sensor»,
      «impl$Source-0-4-0-6-right-Offset-2-2.Sensor$value»]
    rfl
  simp [from_function, a, b, «Option::unwrap_or»]

end Vesper.ScopedRowProof
