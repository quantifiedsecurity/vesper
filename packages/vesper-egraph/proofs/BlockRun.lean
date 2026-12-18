namespace Vesper.ArenaCorrespondence

/-- An executable block either returns a value independently of all
successors or invokes exactly one successor. Quantification over every
continuation excludes observations of an arbitrary fuel or fallback value. -/
inductive BlockRun {S R : Type} (block : S → (S → R) → R) : S → Nat → R → Prop where
  | done {s : S} {v : R} (returns : ∀ k, block s k = v) : BlockRun block s 1 v
  | jump {s t : S} {n : Nat} {v : R}
      (go : ∀ k, block s k = k t) (tail : BlockRun block t n v) : BlockRun block s (n + 1) v

def FuelStep {S R : Type} (block : S → (S → R) → R) (fuelled : Nat → S → Option R) : Prop :=
  ∀ n s, (∃ v, (∀ k, block s k = v) ∧ fuelled (n + 1) s = some v) ∨
    ∃ t, (∀ k, block s k = k t) ∧ fuelled (n + 1) s = fuelled n t

private theorem no_jump_return {S R : Type} (alt : ∀ v : R, ∃ w, v ≠ w)
    {t : S} {v : R} (h : ∀ k : S → R, v = k t) : False := by
  obtain ⟨w, ne⟩ := alt v
  exact ne (h (fun _ => w))

private theorem same_jump {S R : Type} (alt : ∀ v : R, ∃ w, v ≠ w) (v : R)
    {t u : S} (h : ∀ k : S → R, k t = k u) : t = u := by
  classical
  obtain ⟨w, ne⟩ := alt v
  by_cases bad : t = u
  · exact bad
  · exact (ne (by simpa [Ne.symm bad] using h (fun p => if p = t then v else w))).elim

/-- Arbitrary state spaces and arbitrary control-flow graphs. A finite
trace and a successful fuelled computation characterize one another. -/
theorem block_run_iff {S R : Type} (alt : ∀ v : R, ∃ w, v ≠ w)
    {block : S → (S → R) → R} {fuelled : Nat → S → Option R}
    (zero : ∀ s, fuelled 0 s = none) (step : FuelStep block fuelled)
    (n : Nat) (s : S) (v : R) :
    fuelled n s = some v ↔ ∃ cost, cost ≤ n ∧ BlockRun block s cost v := by
  constructor
  · induction n generalizing s with
    | zero => simp [zero]
    | succ n ih =>
      intro ok
      rcases step n s with ⟨x, done, eq⟩ | ⟨t, go, eq⟩
      · have equal := Option.some.inj (eq.symm.trans ok)
        exact ⟨1, by omega, .done (fun k => (done k).trans equal)⟩
      · obtain ⟨c, h, run⟩ := ih t (eq.symm.trans ok)
        exact ⟨c + 1, by omega, .jump go run⟩
  · rintro ⟨cost, enough, run⟩
    induction run generalizing n with
    | @done s v returns =>
      cases n with
      | zero => omega
      | succ n =>
        rcases step n s with ⟨x, done, eq⟩ | ⟨t, go, eq⟩
        · have h : x = v := (done (fun _ => v)).symm.trans (returns _)
          exact h ▸ eq
        · exact (no_jump_return alt (fun k => (returns k).symm.trans (go k))).elim
    | @jump s t c v jump run ih =>
      cases n with
      | zero => omega
      | succ n =>
        rcases step n s with ⟨x, done, eq⟩ | ⟨u, go, eq⟩
        · exact (no_jump_return alt (fun k => (done k).symm.trans (jump k))).elim
        · have equal : t = u := same_jump alt v (fun k => (jump k).symm.trans (go k))
          subst u
          exact eq.trans (ih n (by omega))

theorem block_run_unique {S R : Type} (alt : ∀ v : R, ∃ w, v ≠ w)
    {block : S → (S → R) → R} {s : S} {m n : Nat} {v w : R}
    (first : BlockRun block s m v) (second : BlockRun block s n w) : m = n ∧ v = w := by
  induction first generalizing n with
  | @done s v ret =>
    cases second with
    | done ret' => exact ⟨rfl, (ret (fun _ => v)).symm.trans (ret' _)⟩
    | jump go _ => exact (no_jump_return alt (fun k => (ret k).symm.trans (go k))).elim
  | @jump s t n v go first ih =>
    cases second with
    | done ret => exact (no_jump_return alt (fun k => (ret k).symm.trans (go k))).elim
    | @jump _ u _ _ go' tail =>
      have eq : t = u := same_jump alt v (fun k => (go k).symm.trans (go' k))
      subst u
      have h := ih tail
      exact ⟨congrArg Nat.succ h.1, h.2⟩

end Vesper.ArenaCorrespondence
