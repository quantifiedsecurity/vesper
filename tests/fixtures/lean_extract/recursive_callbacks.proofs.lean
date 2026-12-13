namespace VesperProofs.RecursiveCallbacks
open Vesper

-- A deterministic tail call either returns an observable outcome (including
-- an error) or transfers control with a new state. No fuel is consulted by
-- this operational model. Its fixed point has a kernel-visible unfolding
-- equation. Keep the proof projection free of unsafe code generation.
noncomputable def execute {S R : Type} (step : S → Sum R S) (s : S) : Option R :=
  match step s with
  | .inl result => some result
  | .inr next => execute step next
partial_fixpoint

-- Check the extracted companion's one-step equation at *every* depth.
-- A ranking argument is needed only for the converse, to rule out exhaustion.
def Simulates {S R : Type} (step : S → Sum R S) (companion : Nat → S → Option R) : Prop :=
  (∀ s, companion 0 s = none) ∧
  (∀ k s, companion (k + 1) s =
    match step s with
    | .inl result => some result
    | .inr next => companion k next)

theorem successful_run {S R : Type} {step : S → Sum R S} {companion : Nat → S → Option R}
    (sim : Simulates step companion) (k : Nat) (s : S) (r : R)
    (ok : companion k s = some r) : execute step s = some r := by
  induction k generalizing s with
  | zero => rw [sim.1] at ok; contradiction
  | succ k ih =>
    rw [sim.2] at ok
    rw [execute]
    cases h : step s with
    | inl value => simp only [h] at ok; exact ok
    | inr next => simp only [h] at ok; exact ih next ok

theorem sufficient_fuel {S R : Type} {step : S → Sum R S} {companion : Nat → S → Option R}
    (sim : Simulates step companion) (rank : S → Nat)
    (descends : ∀ s next, step s = .inr next → rank next < rank s)
    (k : Nat) (s : S) (enough : rank s < k) :
    companion k s = execute step s := by
  induction k generalizing s with
  | zero => omega
  | succ k ih =>
    rw [sim.2, execute]
    cases h : step s with
    | inl value => rfl
    | inr next =>
      have smaller := descends s next h
      exact ih next (by omega)

def callbackStep {R : Type} (base : R) (n : UInt64) : Sum R UInt64 :=
  if n = 0 then .inl base else .inr (n - 1)

theorem predecessor_descends {R : Type} (base : R) (n next : UInt64)
    (h : callbackStep base n = .inr next) : next.toNat < n.toNat := by
  unfold callbackStep at h
  split at h
  · contradiction
  · cases h
    rw [UInt64.toNat_sub_of_le]
    all_goals simp [← UInt64.toNat_inj, UInt64.le_iff_toNat_le] at * <;> omega

theorem callback_result {R : Type} (base : R) (n : UInt64) :
    execute (callbackStep base) n = some base := by
  induction n using (measure UInt64.toNat).wf.induction with
  | h n ih =>
    rw [execute]
    cases h : callbackStep base n with
    | inl result =>
      unfold callbackStep at h
      split at h
      · cases h; rfl
      · contradiction
    | inr next => exact ih next (predecessor_descends base n next h)

theorem forward_once (f : UInt64 → UInt64) (n : UInt64) :
    Vesper.apply f n = f n := by rfl

abbrev Errors := ExceptT (Sum UInt64 UInt64) Option
abbrev leftFailure : Effect_Fail UInt64 Errors := ⟨fun e => throw (Sum.inl e : Sum UInt64 UInt64)⟩
abbrev rightFailure : Effect_Fail UInt64 Errors := ⟨fun e => throw (Sum.inr e : Sum UInt64 UInt64)⟩

theorem bounce_step :
    Simulates (callbackStep (42 : UInt64)) («bounce$fuel» (m := Option)) := by
  constructor
  · intro s; rfl
  · intro k n
    rw [«bounce$fuel»]
    unfold callbackStep
    by_cases z : n = 0 <;> simp [z]

theorem down_step (T : Type) (v : T) :
    Simulates (callbackStep (Except.ok v : Except UInt64 T))
      (fun k n => («down$fuel» (m := ExceptT UInt64 Option) k v n).run) := by
  constructor
  · intro s; rfl
  · intro k n
    conv => lhs; unfold «down$fuel»
    unfold callbackStep
    by_cases z : n = 0
    · subst n; rfl
    · simp [z, ExceptT.run]

noncomputable abbrev taggedFuel (k : Nat) (n : UInt64) :=
  («tagged$fuel» (m := Errors) («$cap0» := leftFailure) («$cap1» := rightFailure) k n).run

theorem tagged_step :
    Simulates (callbackStep (Except.error (.inl 7) : Except (Sum UInt64 UInt64) UInt64))
      taggedFuel := by
  constructor
  · intro s; rfl
  · intro k n
    unfold taggedFuel callbackStep
    conv => lhs; unfold «tagged$fuel»
    by_cases z : n = 0
    · subst n; rfl
    · simp [z, ExceptT.run]

theorem callback_agreement (T : Type) (v : T) (n : UInt64) (k : Nat)
    (enough : n.toNat < k) :
    «bounce$fuel» (m := Option) k n = execute (callbackStep (42 : UInt64)) n ∧
    («down$fuel» (m := ExceptT UInt64 Option) k v n).run =
      execute (callbackStep (Except.ok v : Except UInt64 T)) n ∧
    taggedFuel k n =
      execute (callbackStep (Except.error (.inl 7) : Except (Sum UInt64 UInt64) UInt64)) n :=
  ⟨sufficient_fuel bounce_step UInt64.toNat (predecessor_descends _) k n enough,
   sufficient_fuel (down_step T v) UInt64.toNat (predecessor_descends _) k n enough,
   sufficient_fuel tagged_step UInt64.toNat (predecessor_descends _) k n enough⟩

theorem bounce_contract : «bounce$contract» := by
  intro n k r run
  have result := successful_run bounce_step k n r run
  rw [callback_result] at result
  cases result
  rfl

theorem bounce_input : «bounce$admissible» := ⟨3, trivial⟩

theorem bounce_total (n : UInt64) (fuel : Nat) (h : n.toNat < fuel) :
    «bounce$fuel» (m := Option) fuel n = some 42 :=
  (sufficient_fuel bounce_step UInt64.toNat (predecessor_descends _) fuel n h).trans
    (callback_result _ n)

theorem generic_total (T : Type) (v : T) (n : UInt64) (fuel : Nat) (h : n.toNat < fuel) :
    («down$fuel» (m := ExceptT UInt64 Option) fuel v n).run = some (.ok v) :=
  (sufficient_fuel (down_step T v) UInt64.toNat (predecessor_descends _) fuel n h).trans
    (callback_result _ n)

theorem labelled_dispatch (n : UInt64) (fuel : Nat) (h : n.toNat < fuel) :
    taggedFuel fuel n = some (.error (.inl 7)) :=
  (sufficient_fuel tagged_step UInt64.toNat (predecessor_descends _) fuel n h).trans
    (callback_result _ n)

theorem insufficient : «bounce$fuel» (m := Option) 3 3 = none := by rfl

end VesperProofs.RecursiveCallbacks
