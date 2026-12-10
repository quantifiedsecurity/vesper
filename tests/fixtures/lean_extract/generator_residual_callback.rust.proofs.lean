namespace Vesper.ResidualCallbackProof

-- Each poll gets its own interpreter for the same saved callback.
theorem changing_handlers {code : Type} {m : Type → Type} [Monad m] [LawfulMonad m]
    [Effect_Read m] (first second : «Effect_$generator_invoke_readings» code m) (saved : code) :
    (do
      let (a, rest) ← «_generator_frame_readings::next» («$cap1» := first) (readings saved)
      let (b, last) ← «_generator_frame_readings::next» («$cap1» := second) rest
      let (c, _) ← «_generator_frame_readings::next» («$cap1» := second) last
      pure [a, b, c] : m (List (Option Int64))) =
    (do
      let x ← first.call saved
      let a ← Effect_Read.adjust x
      let y ← second.call saved
      let b ← Effect_Read.adjust y
      pure [some a, some b, none]) := by
  let Frame := «_generator_frame_readings» code
  have one : «_generator_frame_readings::next» («$cap1» := first) (readings saved) =
      (do let x ← first.call saved; let a ← Effect_Read.adjust x
          pure (some a, (⟨1, some saved⟩ : Frame)) : m _) := by
    simp [«_generator_frame_readings::next», readings]
    rfl
  have two : «_generator_frame_readings::next» («$cap1» := second) (⟨1, some saved⟩ : Frame) =
      (do let x ← second.call saved; let b ← Effect_Read.adjust x
          pure (some b, (⟨0, none⟩ : Frame)) : m _) := by
    simp [«_generator_frame_readings::next»]
    rfl
  have done : «_generator_frame_readings::next» («$cap1» := second) (⟨0, none⟩ : Frame) =
      pure (none, ⟨-1, none⟩) := rfl
  simp only [one, bind_assoc, pure_bind, two, done]

end Vesper.ResidualCallbackProof
