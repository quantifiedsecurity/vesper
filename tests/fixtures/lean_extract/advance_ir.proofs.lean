open Vesper VesperProofs.Calls

theorem lowered_step (n a : UInt64) :
    iteration lowered n a =
      if n == 0 then some (.word a) else some (.call (n - 1) (a + 1)) := by
  change visit lowered n a (lowered.length - 1) (if n == 0 then 1 else 2)
    (set (set (set (fun _ => none) 0 (.word n)) 1 (.word 0)) 2 (.flag (n == 0))) [] = _
  cases h : (n == 0) <;> rfl

theorem wrong_lowering_refuted : iteration faulty 1 41 ≠ some (.call 0 42) := by
  intro h
  cases h

theorem lowering_correct (n a r : UInt64) : Source n a r ↔ Returns lowered n a r := by
  constructor
  · intro h
    induction h with
    | stop a => exact .done (by rw [lowered_step]; rfl)
    | next nz _ ih => exact .tail (by simp [lowered_step, nz]) ih
  · intro h
    induction h with
    | @done n a r eq =>
      rw [lowered_step] at eq
      by_cases h : n = 0
      · subst n
        simp at eq
        subst r
        exact .stop a
      · simp [h] at eq
    | @tail n a m b r eq _ ih =>
      rw [lowered_step] at eq
      by_cases h : n = 0
      · simp [h] at eq
      · simp [h] at eq
        obtain ⟨rfl, rfl⟩ := eq
        exact .next h ih

theorem extraction_correct (n a r : UInt64) : Source n a r ↔ r = advance n a := by
  constructor
  · intro h
    induction h with
    | stop a => rw [advance]; simp
    | next nz _ ih => rw [advance]; simp [nz, ih]
  · rintro rfl
    induction n, a using advance.induct with
    | case1 n a ih =>
      rw [advance]
      by_cases h : n = 0
      · subst n
        simpa using Source.stop a
      · simp [h] at ih ⊢
        exact .next h ih

theorem source_to_linked (n a : UInt64) (fp lr : Nat) (frames : List (Nat × Nat)) (z : Bool) :
    Source n a (advance n a) ∧ Returns lowered n a (advance n a) ∧
    run advance_code (steps n) (start n a fp lr frames z) =
      some (finish (advance n a) fp lr frames) := by
  have src := (extraction_correct n a (advance n a)).mpr rfl
  exact ⟨src, (lowering_correct _ _ _).mp src, advance_refines n a fp lr frames z⟩

end VesperProofs.Lowering
