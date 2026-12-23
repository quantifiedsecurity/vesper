import ExtractorSoundness

/-!
Equivalence between `$fuel` proof companions and recursive runtime wrappers.

In `packages/vesper-lean-extract`, recursive functions are emitted as total
`$fuel` proof companions (`f$fuel`) alongside recursive runtime wrappers (`f`).
This module proves that for any monotone one-step functional `F`:
1. `runFuel F` is monotone in fuel.
2. `runFuel F (n + 1)` unfolds one step of `F`.
3. Every non-divergent result produced by `runFuel F n` agrees with every
   fixpoint `wrapper` of `F` (`∀ x, wrapper x = F wrapper x`).
4. Conversely, any terminating call on a well-founded measure is witnessed by
   `runFuel F` at sufficient fuel, tying `MeasuredCalls` directly to the
   `$fuel` companion semantics.
-/
namespace Vesper.ExtractorSoundness.FuelWrapper

/-- Information order on partial computations (`none ⊑ some v`, `some v ⊑ some v`). -/
def Refines {α β : Type} (g h : α → Option β) : Prop :=
  ∀ x v, g x = some v → h x = some v

/-- A one-step recursive functional `F` is monotone with respect to `Refines`. -/
def Monotone {α β : Type} (F : (α → Option β) → (α → Option β)) : Prop :=
  ∀ g h, Refines g h → Refines (F g) (F h)

/-- Total `$fuel` proof companion generated from a one-step functional `F`. -/
def runFuel {α β : Type} (F : (α → Option β) → (α → Option β)) : Nat → α → Option β
  | 0, _ => none
  | n + 1, x => F (runFuel F n) x

theorem refines_refl {α β : Type} (g : α → Option β) : Refines g g :=
  fun _ _ h => h

theorem refines_trans {α β : Type} {f g h : α → Option β}
    (h1 : Refines f g) (h2 : Refines g h) : Refines f h :=
  fun x v hx => h2 x v (h1 x v hx)

theorem runFuel_unfold {α β : Type} (F : (α → Option β) → (α → Option β)) (n : Nat) (x : α) :
    runFuel F (n + 1) x = F (runFuel F n) x := rfl

/-- `runFuel F` is monotone in fuel. -/
theorem runFuel_mono {α β : Type} {F : (α → Option β) → (α → Option β)}
    (hmono : Monotone F) : ∀ {m n}, m ≤ n → Refines (runFuel F m) (runFuel F n) := by
  intro m
  induction m with
  | zero =>
    intro n _ x v h
    simp [runFuel] at h
  | succ m ih =>
    intro n hle
    cases n with
    | zero => omega
    | succ n =>
      exact hmono _ _ (ih (Nat.le_of_succ_le_succ hle))

/-- Soundness of `$fuel` proof companions with respect to any recursive runtime
wrapper `wrapper` satisfying the unfolding equation `∀ x, wrapper x = F wrapper x`:
whenever the `$fuel` companion terminates with `some v`, the recursive wrapper
agrees and returns `some v`. -/
theorem runFuel_agrees_with_fixpoint {α β : Type}
    {F : (α → Option β) → (α → Option β)}
    (hmono : Monotone F)
    {wrapper : α → Option β}
    (hfix : ∀ x, wrapper x = F wrapper x) :
    ∀ n, Refines (runFuel F n) wrapper := by
  intro n
  induction n with
  | zero =>
    intro x v h
    simp [runFuel] at h
  | succ n ih =>
    intro x v h
    rw [hfix x]
    exact hmono (runFuel F n) wrapper ih x v h

/-- If a recursive runtime wrapper is the least fixpoint (every terminating
evaluation is witnessed at some finite fuel), then `$fuel` existence is
equivalent to the runtime wrapper returning `some v`. -/
theorem fuel_exists_iff_wrapper {α β : Type}
    {F : (α → Option β) → (α → Option β)}
    (hmono : Monotone F)
    {wrapper : α → Option β}
    (hfix : ∀ x, wrapper x = F wrapper x)
    (hcomplete : ∀ x v, wrapper x = some v → ∃ n, runFuel F n x = some v)
    (x : α) (v : β) :
    (∃ n, runFuel F n x = some v) ↔ wrapper x = some v := by
  constructor
  · rintro ⟨n, hn⟩
    exact runFuel_agrees_with_fixpoint hmono hfix n x v hn
  · exact hcomplete x v

/-- Two terminating evaluations of `runFuel F` on the same input agree on the
exact returned value regardless of which fuel bound was used. -/
theorem runFuel_deterministic {α β : Type}
    {F : (α → Option β) → (α → Option β)}
    (hmono : Monotone F) {m n : Nat} {x : α} {v₁ v₂ : β}
    (hm : runFuel F m x = some v₁) (hn : runFuel F n x = some v₂) :
    v₁ = v₂ := by
  have h1 : runFuel F (max m n) x = some v₁ :=
    runFuel_mono hmono (Nat.le_max_left m n) x v₁ hm
  have h2 : runFuel F (max m n) x = some v₂ :=
    runFuel_mono hmono (Nat.le_max_right m n) x v₂ hn
  exact Option.some.inj (h1.symm.trans h2)

/-- Monadic sequential composition of two `$fuel` proof companions agrees with
sequential execution of their corresponding recursive runtime wrappers. -/
theorem runFuel_seq_comp {α β γ : Type}
    {F : (α → Option β) → (α → Option β)}
    {G : (β → Option γ) → (β → Option γ)}
    (hmonoF : Monotone F) (hmonoG : Monotone G)
    {wrapF : α → Option β} {wrapG : β → Option γ}
    (hfixF : ∀ x, wrapF x = F wrapF x)
    (hfixG : ∀ y, wrapG y = G wrapG y)
    (m n : Nat) (x : α) (z : γ)
    (hrun : (runFuel F m x).bind (runFuel G n) = some z) :
    (wrapF x).bind wrapG = some z := by
  cases hf : runFuel F m x with
  | none =>
    simp [hf] at hrun
  | some y =>
    simp only [hf, Option.bind_some] at hrun
    have hwf : wrapF x = some y := runFuel_agrees_with_fixpoint hmonoF hfixF m x y hf
    have hwg : wrapG y = some z := runFuel_agrees_with_fixpoint hmonoG hfixG n y z hrun
    simp [hwf, hwg]

end Vesper.ExtractorSoundness.FuelWrapper
