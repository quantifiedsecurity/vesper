namespace VesperProofs.Recursion
open Vesper

theorem length_two :
    «length$fuel» (m := Option) 8 (.Cons 7 (.Cons 8 .Nil)) = some 2 := by
  rfl

/-- Partial correctness by induction on fuel: whenever `drain` returns, it
returns zero. -/
theorem drain_returns_zero : ∀ (fuel : Nat) (n r : UInt64),
    «drain$fuel» (m := Option) fuel n = some r → r = 0 := by
  intro fuel
  induction fuel with
  | zero => intro n r h; simp [«drain$fuel», VesperDiverge.diverge] at h
  | succ fuel ih =>
    intro n r h
    unfold «drain$fuel» at h
    by_cases z : n = 0
    · simp [z] at h; exact h.symm
    · simp [z] at h; exact ih _ _ h

theorem countdown_sub (n : UInt64) (positive : n ≠ 0) :
    (n - 1).toNat = n.toNat - 1 := by
  have nonzero : n.toNat ≠ 0 := fun h => positive (UInt64.toNat_inj.mp h)
  apply UInt64.toNat_sub_of_le
  apply UInt64.le_iff_toNat_le.mpr
  change 1 ≤ n.toNat
  omega

/-- The counter itself is a well-founded measure for the emitted recursion. -/
noncomputable def drainMeasured (n : UInt64) : UInt64 :=
  if n = 0 then 0 else drainMeasured (n - 1)
termination_by n.toNat
decreasing_by
  rename_i positive
  have nonzero : n.toNat ≠ 0 := fun h => positive (UInt64.toNat_inj.mp h)
  rw [countdown_sub n positive]
  omega

theorem drain_fuel_step (fuel : Nat) (n : UInt64) :
    «drain$fuel» (m := Option) (fuel + 1) n =
      if n = 0 then some 0 else «drain$fuel» (m := Option) fuel (n - 1) := by
  by_cases done : n = 0 <;> simp [«drain$fuel», done]

theorem drain_fuel_succeeds_iff (fuel : Nat) (n : UInt64) :
    («drain$fuel» (m := Option) fuel n).isSome ↔ n.toNat < fuel := by
  induction fuel generalizing n with
  | zero => simp [«drain$fuel», VesperDiverge.diverge]
  | succ fuel ih =>
    rw [drain_fuel_step]
    by_cases done : n = 0
    · simp [done]
    · rw [ite_eq_right done, ih, countdown_sub n done]
      have nonzero : n.toNat ≠ 0 := fun h => done (UInt64.toNat_inj.mp h)
      omega

theorem drain_fuel_agrees_with_measure (fuel : Nat) (n : UInt64) (enough : n.toNat < fuel) :
    «drain$fuel» (m := Option) fuel n = some (drainMeasured n) := by
  induction fuel generalizing n with
  | zero => omega
  | succ fuel ih =>
    rw [drain_fuel_step, drainMeasured]
    by_cases done : n = 0
    · simp [done]
    · rw [ite_eq_right done, ite_eq_right done]
      apply ih
      rw [countdown_sub n done]
      have nonzero : n.toNat ≠ 0 := fun h => done (UInt64.toNat_inj.mp h)
      omega

theorem drain_state_fuel_step (fuel : Nat) (n : UInt64) :
    «drain_state$fuel» (m := Option) (fuel + 1) n =
      if n = 0 then some (0, 0) else «drain_state$fuel» (m := Option) fuel (n - 1) := by
  by_cases done : n = 0
  · simp [«drain_state$fuel», done]
  · rw [ite_eq_right done]
    simp only [«drain_state$fuel», done, beq_iff_eq, ↓reduceIte]
    cases «drain_state$fuel» (m := Option) fuel (n - 1) with
    | none => rfl
    | some result => cases result; rfl

/-- The real emitted `inout` companion returns exactly the result and final
counter of the well-founded countdown, including on early return. -/
theorem drain_state_fuel_exact (fuel : Nat) (n : UInt64) :
    «drain_state$fuel» (m := Option) fuel n =
      if n.toNat < fuel then some (drainMeasured n, 0) else none := by
  induction fuel generalizing n with
  | zero => simp [«drain_state$fuel», VesperDiverge.diverge]
  | succ fuel ih =>
    rw [drain_state_fuel_step, drainMeasured]
    by_cases done : n = 0
    · simp [done]
    · rw [ite_eq_right done, ite_eq_right done, ih]
      have nonzero : n.toNat ≠ 0 := fun h => done (UInt64.toNat_inj.mp h)
      have bound : (n - 1).toNat < fuel ↔ n.toNat < fuel + 1 := by
        rw [countdown_sub n done]
        omega
      simp only [bound]

/-- Mutual recursion: the companions decide parity on small inputs. -/
theorem parity : «is_even$fuel» (m := Option) 20 10 = some true ∧
    «is_odd$fuel» (m := Option) 20 7 = some true := by
  constructor <;> rfl

/-- Running out of fuel is divergence, never a fabricated result. -/
theorem no_fuel (n : UInt64) : «drain$fuel» (m := Option) 0 n = none := by
  rfl

theorem main_value : «main$fuel» (m := Option) 8 = some 2 := by
  rfl

end VesperProofs.Recursion
