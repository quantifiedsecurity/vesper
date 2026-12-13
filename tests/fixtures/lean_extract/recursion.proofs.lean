namespace VesperProofs.Recursion
open Vesper

theorem length_two :
    Vesper.length (.Cons 7 (.Cons 8 .Nil)) = 2 := by
  rfl

theorem drain_returns_zero (n : UInt64) : drain n = 0 := by
  induction n using drain.induct <;> rw [drain] <;> simp_all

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

theorem parity : is_even 10 = true ∧ is_odd 7 = true := by
  simp [is_even, is_odd]

theorem main_value : Vesper.main = 2 := by
  rfl

end VesperProofs.Recursion
