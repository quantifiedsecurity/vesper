namespace Vesper.ResidualHelperProof

private abbrev Frame := «_generator_frame_readings» Sensor
private abbrev poll {m : Type → Type} [Monad m] [Effect_Read m] [Effect_Offset m] :=
  «_generator_frame_readings::next$mono$4-0-Offset-2.Sensor» (m := m)

-- The first poll reaches the residual effect through a selected Source
-- implementation. The second invokes the known Read effect directly.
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
  have a : poll («readings$mono$4-0-Offset-2.Sensor» sensor) =
      (do let n ← Effect_Offset.offset; pure (some (n + sensor.bias), (⟨1, none⟩ : Frame)) : m _) := by
    change «$block__generator_frame_readings::next$mono$4-0-Offset-2.Sensor_11» (m := m)
      ⟨-1, none⟩ sensor = _
    simp [«fetch$mono$4-0-Offset-2.Sensor», «impl$Source-0-4-0-Offset-2-2.Sensor$value»]
  have b : poll (⟨1, none⟩ : Frame) =
      (do let n ← Effect_Read.read; pure (some n, (⟨0, none⟩ : Frame)) : m _) := by
    change «$block__generator_frame_readings::next$mono$4-0-Offset-2.Sensor_5» (m := m)
      ⟨-1, none⟩ = _
    simp
  have c : poll (m := m) (⟨0, none⟩ : Frame) = pure (none, ⟨-1, none⟩) := rfl
  simp only [a, bind_assoc, pure_bind, b, c]

end Vesper.ResidualHelperProof
