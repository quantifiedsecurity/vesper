namespace Vesper.ResidualHelperProof

private abbrev Frame := «_generator_frame_readings» Sensor
private abbrev poll {m : Type → Type} [Monad m] [Effect_Read m] [Effect_Offset m] :=
  «_generator_frame_readings::next$mono$4-0-Offset-2.Sensor» (m := m)

-- The first poll reaches the residual effect through a selected Source
-- implementation. The second invokes the known Read effect directly. Each poll
-- is stated by what it does and the frame it hands on, which the proof finds
-- by unification, so it holds for whatever slots the generator frame lays out.
theorem residual_trace {m : Type → Type} [Monad m] [LawfulMonad m]
    [Effect_Read m] [Effect_Offset m] (sensor : Sensor) :
    (do
      let (a, second) ← poll («readings$mono$4-0-Offset-2.Sensor» sensor)
      let (b, last) ← poll second
      let (c, _) ← poll last
      pure [a, b, c] : m (List (Option Int64))) =
    (do
      let offset ← Effect_Offset.offset
      let reading ← Effect_Read.read
      pure [some (offset + sensor.bias), some reading, none]) := by
  obtain ⟨f1, f2, f3, a, b, c⟩ : ∃ f1 f2 f3 : Frame,
      poll («readings$mono$4-0-Offset-2.Sensor» sensor) =
        (do let n ← Effect_Offset.offset; pure (some (n + sensor.bias), f1) : m _) ∧
      poll f1 = (do let n ← Effect_Read.read; pure (some n, f2) : m _) ∧
      poll (m := m) f2 = pure (none, f3) := by
    refine ⟨?f1, ?f2, ?f3, ?a, ?b, ?c⟩
    case a =>
      simp [poll, «_generator_frame_readings::next$mono$4-0-Offset-2.Sensor»,
        «readings$mono$4-0-Offset-2.Sensor», «fetch$mono$4-0-Offset-2.Sensor»,
        «impl$Source-0-4-0-Offset-2-2.Sensor$value»]
      rfl
    case b =>
      simp [poll, «_generator_frame_readings::next$mono$4-0-Offset-2.Sensor»]
      rfl
    case c =>
      simp [poll, «_generator_frame_readings::next$mono$4-0-Offset-2.Sensor»]
      rfl
  simp only [a, bind_assoc, pure_bind, b, c]

end Vesper.ResidualHelperProof
