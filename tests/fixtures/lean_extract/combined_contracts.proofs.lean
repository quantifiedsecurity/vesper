namespace VesperProofs.CombinedContracts
open Vesper

-- Only the generated equations are supplied to the simplifier.
theorem success_projection (T E : Type) (value : T) (after : E) :
    (pure (value, after).1 : ExceptT E Option T).run = some (.ok value) := by
  simp only [«$model_simps»]

theorem error_projection (T E : Type) (value : T) (err : E) :
    (throw (value, err).2 : ExceptT E Option T).run = some (.error err) := by
  simp only [«$model_simps»]

theorem bump_contract : «bump$contract» := by
  intro T before which result run
  unfold bump at run
  dsimp only at run
  split at run
  · change Except.error (Sum.inl before.tag) = Except.ok result at run
    contradiction
  · split at run
    · change Except.error (Sum.inr true) = Except.ok result at run
      contradiction
    · change Except.ok (before.tag, { before with tag := before.tag + 1 }) = Except.ok result at run
      cases run
      simp [ensures_bump]

theorem settle_contract : «settle$contract» := by
  intro T before which n fuel
  revert n
  induction fuel with
  | zero =>
    intro n result run
    change none = some (Except.ok result : Except (Sum UInt64 Bool) _) at run
    contradiction
  | succ fuel ih =>
    intro n result run
    unfold «settle$fuel» at run
    by_cases zero : n = 0
    · simp [zero, ExceptT.run] at run
      unfold bump at run
      dsimp only at run
      split at run
      · change some (Except.error (Sum.inl before.tag)) = some (Except.ok result) at run
        simp at run
      · split at run
        · change some (Except.error (Sum.inr true)) = some (Except.ok result) at run
          simp at run
        · change some (Except.ok (before.tag, { before with tag := before.tag + 1 })) =
            some (Except.ok result) at run
          cases run
          simp [ensures_settle]
    · simp [zero, ExceptT.run] at run
      exact ih (n - 1) result run

theorem bump_input : «bump$admissible» := ⟨Bool, ⟨true, 41⟩, 2, trivial⟩
theorem settle_input : «settle$admissible» := ⟨Bool, ⟨true, 41⟩, 2, 3, trivial⟩

abbrev Outcome := ExceptT (Sum UInt64 Bool) Option
abbrev leftFail : Effect_Fail UInt64 Outcome := ⟨fun e => throw (Sum.inl e : Sum UInt64 Bool)⟩
abbrev rightFail : Effect_Fail Bool Outcome := ⟨fun e => throw (Sum.inr e : Sum UInt64 Bool)⟩

-- This includes the exact result on both exceptional exits. The payload
-- is returned intact on success, with no Copy assumption on its type.
theorem settle_total (T : Type) (cell : Tagged T) (which n : UInt64)
    (fuel : Nat) (enough : n.toNat < fuel) :
    («settle$fuel» (m := Outcome) («$cap0» := leftFail) («$cap1» := rightFail)
      fuel cell which n).run =
    some (if which = 0 then .error (.inl cell.tag)
          else if which = 1 then .error (.inr true)
          else .ok (cell.tag, { cell with tag := cell.tag + 1 })) := by
  induction fuel generalizing n with
  | zero => omega
  | succ k ih =>
    unfold «settle$fuel»
    by_cases z : n = 0
    · subst n
      by_cases first : which = 0
      · subst which
        rfl
      · by_cases second : which = 1
        · subst which
          rfl
        · simp [first, second, bump, ExceptT.run]
          rfl
    · simp [z, ExceptT.run]
      apply ih
      rw [UInt64.toNat_sub_of_le]
      all_goals simp [← UInt64.toNat_inj, UInt64.le_iff_toNat_le] at * <;> omega

end VesperProofs.CombinedContracts
