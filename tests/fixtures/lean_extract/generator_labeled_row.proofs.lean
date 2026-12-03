namespace Vesper.LabelledRowProof

private abbrev Frame := «_generator_frame_readings»

-- Supply both instances explicitly. Swapping the dictionaries at either
-- the helper call or the direct operation changes the theorem.
private def poll {m : Type → Type} [Monad m] (left right : Effect_Read m) (f : Frame) :=
  «_generator_frame_readings::next» («$cap0» := left) («$cap1» := right) f

theorem readings_trace {m : Type → Type} [Monad m] [LawfulMonad m]
    (left right : Effect_Read m) :
    (do
      let (a, second) ← poll left right readings
      let (b, last) ← poll left right second
      let (c, _) ← poll left right last
      pure [a, b, c]) =
    (do
      let a ← @Effect_Read.read m left
      let b ← @Effect_Read.read m right
      pure [some a, some b, none]) := by
  have a : poll left right readings =
      (do let n ← @Effect_Read.read m left; pure (some n, (⟨1⟩ : Frame))) := by
    change «$block__generator_frame_readings::next_2» («$cap0» := left) («$cap1» := right)
      ⟨-1⟩ = _
    simp [first]
  have b : poll left right ⟨1⟩ =
      (do let n ← @Effect_Read.read m right; pure (some n, (⟨2⟩ : Frame))) := by
    change «$block__generator_frame_readings::next_3» («$cap0» := left) («$cap1» := right)
      ⟨-1⟩ = _
    simp
  have c : poll left right ⟨2⟩ = pure (none, ⟨-1⟩) := rfl
  simp only [a, bind_assoc, pure_bind, b, c]

end Vesper.LabelledRowProof
