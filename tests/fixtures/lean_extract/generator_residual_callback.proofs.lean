namespace Vesper.ResidualCallbackProof

-- A callback is a code value the frame holds (`source`); its effects are the
-- `call` operation of the generator's invoke effect, so each poll interprets
-- the saved callback with that poll's own handlers, never the construction-time
-- ones. The frame keeps the callback in place across polls.
theorem changing_handlers {code : Type} {m : Type → Type} [Monad m] [LawfulMonad m]
    [Effect_Read m] (first second : «Effect_Generator_Invoke_readings» code m) (saved : code) :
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
          pure (some a, (⟨1, saved⟩ : Frame)) : m _) := by
    simp [«_generator_frame_readings::next», readings]
    rfl
  have two : «_generator_frame_readings::next» («$cap1» := second) (⟨1, saved⟩ : Frame) =
      (do let x ← second.call saved; let b ← Effect_Read.adjust x
          pure (some b, (⟨2, saved⟩ : Frame)) : m _) := by
    simp [«_generator_frame_readings::next»]
    rfl
  have done : «_generator_frame_readings::next» («$cap1» := second) (⟨2, saved⟩ : Frame) =
      pure (none, ⟨-1, saved⟩) := rfl
  simp only [one, bind_assoc, pure_bind, two, done]

end Vesper.ResidualCallbackProof
