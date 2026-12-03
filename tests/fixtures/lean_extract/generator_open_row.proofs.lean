namespace Vesper.OpenRowProof

private abbrev Frame := «_generator_frame_readings»

private theorem first_step {m : Type → Type} [Monad m] [LawfulMonad m] [Effect_Read m] :
    «_generator_frame_readings::next» readings =
      (do let x ← Effect_Read.read; pure (some x, (⟨1⟩ : Frame)) : m _) := by
  change «$block__generator_frame_readings::next_2» (m := m) ⟨-1⟩ (fun _ => pure ()) = _
  simp [relay]

private theorem second_step {m : Type → Type} [Monad m] [LawfulMonad m] [Effect_Read m] :
    «_generator_frame_readings::next» (⟨1⟩ : Frame) =
      (do let x ← Effect_Read.read; pure (some x, (⟨2⟩ : Frame)) : m _) := by
  change «$block__generator_frame_readings::next_3» (m := m) ⟨-1⟩ (fun _ => pure ()) = _
  simp

private theorem last_step {m : Type → Type} [Monad m] [Effect_Read m] :
    «_generator_frame_readings::next» (m := m) (⟨2⟩ : Frame) = pure (none, ⟨-1⟩) := rfl

private theorem idle_step {m : Type → Type} [Monad m] [Effect_Read m] :
    «_generator_frame_readings::next» (m := m) (⟨-1⟩ : Frame) = pure (none, ⟨-1⟩) := rfl

-- Quantify over the residual monad so the known operation may change state,
-- abort, or return a different value on each poll.
theorem readings_trace {m : Type → Type} [Monad m] [LawfulMonad m] [Effect_Read m] :
    (do
      let (a, second) ← «_generator_frame_readings::next» readings
      let (b, last) ← «_generator_frame_readings::next» second
      let (c, idle) ← «_generator_frame_readings::next» last
      let (d, _) ← «_generator_frame_readings::next» idle
      pure [a, b, c, d] : m (List (Option Int64))) =
    (do
      let a ← Effect_Read.read
      let b ← Effect_Read.read
      pure [some a, some b, none, none]) := by
  simp only [first_step, bind_assoc, pure_bind, second_step, last_step, idle_step]

theorem tail_only_trace {m : Type → Type} [Monad m] [LawfulMonad m] (input : Int64) :
    (do
      let (item, last) ← «_generator_frame_single::next» (single input)
      let (done, _) ← «_generator_frame_single::next» last
      pure (item, done) : m (Option Int64 × Option Int64)) = pure (some input, none) := by
  have first : «_generator_frame_single::next» (m := m) (single input) =
      pure (some input, ⟨1, input⟩) := by
    change «$block__generator_frame_single::next_2» (m := m) ⟨-1, input⟩ (fun _ => pure ()) = _
    simp [relay]
  have doneStep : «_generator_frame_single::next» (m := m) ⟨1, input⟩ =
      pure (none, ⟨-1, input⟩) := rfl
  simp only [first, doneStep, pure_bind]

end Vesper.OpenRowProof
