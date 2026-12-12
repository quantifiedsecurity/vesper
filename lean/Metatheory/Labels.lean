/-
Vesper mechanized metatheory, issue #584 (Appendix A, §4-§6): generative
handler labels.

The wave-eight calculus (`lean/Metatheory/Polymorphism.lean`) names every
handler by a static, global label `l`. A capability-performing closure that is
passed to code which itself handles `l` would be caught by the wrong handler,
so that calculus rejects it: [T-Handle] discharges `l` and row instantiation
requires the instance row to avoid every label handled inside the polymorphic
value.

This file replaces the global label by a generative one. It is a separate,
self-contained calculus; it does not import or change the wave-seven or
wave-eight models.
* A label context `L` (the Σ of the judgment `Σ; Γ ⊢ e : τ | ε`) maps each
  allocated runtime label to its operation signature.
* `handle body ret cls` binds a capability variable in `body`. Typing checks
  `body` against every label that is fresh for `L`, so the derivation does not
  depend on which label the runtime picks. Evaluating `handle` allocates the
  configuration's next label `n` (one fresh label per handler instance),
  extends the label context with it and substitutes the capability `lbl n`.
* `perform c v` is caught by the nearest handler frame carrying the *same
  runtime label* as `c`. Frames of other instances, including instances of
  the same handler code with the same signature, are transparent.

Proved: progress, preservation and type safety over configurations
(expression and label counter) with a growing label context; every reachable
`perform` is enclosed by the frame of its own instance; a capability or a
closure that performs it cannot be returned out of its handler; and a worked
example in which a closure performing the outer capability is run inside a
second handler for the same signature and reaches its lexical handler, while
the same configuration with one global label is caught by the inner handler.

The fragment has no modes, resources or linear continuations: continuations
are ordinary multi-shot functions, so Theorem 2 (linear exhaustion) is not
restated here. All statements are theorems about this Lean model, not about
the Rust compiler or checker.
-/
namespace Vesper.Metatheory.Labels

/-! ## Types, rows and label contexts -/

/-- An effect row: the runtime labels a computation may perform. -/
abbrev Row := List Nat

def RowSub (ε₁ ε₂ : Row) : Prop := ∀ l, l ∈ ε₁ → l ∈ ε₂

theorem RowSub.refl (ε : Row) : RowSub ε ε := fun _ h => h

theorem RowSub.trans {ε₁ ε₂ ε₃ : Row} (h₁ : RowSub ε₁ ε₂) (h₂ : RowSub ε₂ ε₃) :
    RowSub ε₁ ε₃ := fun l h => h₂ l (h₁ l h)

inductive Ty : Type where
  | unit
  | nat
  /-- the capability to perform the operation of the handler instance `ι` -/
  | cap (ι : Nat)
  /-- a function `dom -[row]-> cod` -/
  | arrow (dom : Ty) (row : Row) (cod : Ty)
  deriving DecidableEq, Repr

/-- An operation signature: argument and result types. -/
structure Sig where
  arg : Ty
  res : Ty
  deriving DecidableEq, Repr

/-- The label context Σ: runtime label ↦ signature of its handler instance. -/
abbrev LCtx := Nat → Option Sig

namespace LCtx

def empty : LCtx := fun _ => none

def ext (L : LCtx) (ι : Nat) (s : Sig) : LCtx := fun l => if l = ι then some s else L l

/-- `L'` extends `L`: every allocated label keeps its signature. -/
def Sub (L L' : LCtx) : Prop := ∀ ι s, L ι = some s → L' ι = some s

/-- No label at or above the counter `n` is allocated yet. -/
def Fresh (L : LCtx) (n : Nat) : Prop := ∀ ι, n ≤ ι → L ι = none

theorem sub_refl (L : LCtx) : Sub L L := fun _ _ h => h

theorem sub_trans {L₁ L₂ L₃ : LCtx} (h₁ : Sub L₁ L₂) (h₂ : Sub L₂ L₃) : Sub L₁ L₃ :=
  fun ι s h => h₂ ι s (h₁ ι s h)

theorem ext_self (L : LCtx) (ι : Nat) (s : Sig) : L.ext ι s ι = some s := by
  simp [ext]

theorem ext_other {L : LCtx} {ι l : Nat} (s : Sig) (h : l ≠ ι) : L.ext ι s l = L l := by
  simp [ext, h]

theorem sub_ext {L : LCtx} {ι : Nat} (s : Sig) (h : L ι = none) : Sub L (L.ext ι s) := by
  intro l t hl
  have hne : l ≠ ι := by
    intro he
    subst he
    rw [h] at hl
    cases hl
  rw [ext_other s hne]
  exact hl

theorem ext_mono {L L' : LCtx} (h : Sub L L') (ι : Nat) (s : Sig) :
    Sub (L.ext ι s) (L'.ext ι s) := by
  intro l t hl
  by_cases he : l = ι
  · subst he
    rw [ext_self] at hl ⊢
    exact hl
  · rw [ext_other s he] at hl ⊢
    exact h l t hl

theorem none_of_sub {L L' : LCtx} (h : Sub L L') {ι : Nat} (hn : L' ι = none) : L ι = none := by
  cases hl : L ι with
  | none => rfl
  | some s =>
    rw [h ι s hl] at hn
    cases hn

theorem empty_fresh (n : Nat) : Fresh empty n := fun _ _ => rfl

/-- Allocating the counter's label keeps the context fresh above the next counter. -/
theorem fresh_ext {L : LCtx} {n : Nat} (h : Fresh L n) (s : Sig) : Fresh (L.ext n s) (n + 1) := by
  intro ι hι
  have hne : ι ≠ n := by omega
  rw [ext_other s hne]
  exact h ι (by omega)

/-- Every allocated label lies below the counter. -/
theorem allocated_below {L : LCtx} {n ι : Nat} {s : Sig} (h : Fresh L n) (hι : L ι = some s) :
    ι < n := by
  apply Nat.lt_of_not_le
  intro hle
  rw [h ι hle] at hι
  cases hι

end LCtx

/-! ## Syntax -/

inductive Expr : Type where
  | var (n : Nat)
  | unit
  | nat (k : Nat)
  /-- the runtime capability of handler instance `ι` -/
  | lbl (ι : Nat)
  | lam (body : Expr)
  | app (f a : Expr)
  | perform (c a : Expr)
  /-- `handle (c. body) with { return x => ret, op(x, k) => cls }`: `body`
  binds the capability `c` (var 0), `ret` binds `x` (var 0), `cls` binds
  `x` (var 0) and the continuation `k` (var 1). -/
  | handle (body ret cls : Expr)
  /-- a running handler frame of instance `ι` (not written by programmers) -/
  | hnd (ι : Nat) (body ret cls : Expr)
  deriving DecidableEq, Repr

inductive IsVal : Expr → Prop where
  | unit : IsVal .unit
  | nat (k : Nat) : IsVal (.nat k)
  | lbl (ι : Nat) : IsVal (.lbl ι)
  | lam (b : Expr) : IsVal (.lam b)

/-- Substitute the closed value `v` for `var j`, lowering the variables above `j`. -/
def subst (j : Nat) (v : Expr) : Expr → Expr
  | .var n => if n = j then v else if j < n then .var (n - 1) else .var n
  | .unit => .unit
  | .nat k => .nat k
  | .lbl ι => .lbl ι
  | .lam b => .lam (subst (j + 1) v b)
  | .app f a => .app (subst j v f) (subst j v a)
  | .perform c a => .perform (subst j v c) (subst j v a)
  | .handle b r c => .handle (subst (j + 1) v b) (subst (j + 1) v r) (subst (j + 2) v c)
  | .hnd ι b r c => .hnd ι (subst j v b) (subst (j + 1) v r) (subst (j + 2) v c)

/-! ## Typing: Σ; Γ ⊢ e : τ | ε -/

abbrev Ctx := List Ty

def lookup : Ctx → Nat → Option Ty
  | [], _ => none
  | t :: _, 0 => some t
  | _ :: Γ, n + 1 => lookup Γ n

/-- The context of a handler's operation clause: the operation argument and
the deep continuation, whose latent row is the frame's own row. -/
def clsCtx (s : Sig) (εh : Row) (τr : Ty) (Γ : Ctx) : Ctx :=
  s.arg :: .arrow s.res εh τr :: Γ

inductive HasType : LCtx → Ctx → Expr → Ty → Row → Prop where
  | var {L Γ n τ ε} : lookup Γ n = some τ → HasType L Γ (.var n) τ ε
  | unit {L Γ ε} : HasType L Γ .unit .unit ε
  | nat {L Γ k ε} : HasType L Γ (.nat k) .nat ε
  | lbl {L Γ ι s ε} : L ι = some s → HasType L Γ (.lbl ι) (.cap ι) ε
  | lam {L Γ b A B ε₁ ε} : HasType L (A :: Γ) b B ε₁ → HasType L Γ (.lam b) (.arrow A ε₁ B) ε
  | app {L Γ f a A B ε₁ ε} :
      HasType L Γ f (.arrow A ε₁ B) ε → HasType L Γ a A ε → RowSub ε₁ ε →
      HasType L Γ (.app f a) B ε
  | perform {L Γ c a ι s ε} :
      HasType L Γ c (.cap ι) ε → HasType L Γ a s.arg ε → L ι = some s → ι ∈ ε →
      HasType L Γ (.perform c a) s.res ε
  /-- [T-Handle] with a generative label: the body is checked against every
  label `ι` fresh for Σ, with its capability in scope and `ι` in its row. The
  frame's row `εh` is the continuation's latent row; the result type and `εh`
  are fixed before `ι` is chosen. -/
  | handle {L Γ b r c s τ τr εh ε} :
      (∀ ι, L ι = none → HasType (L.ext ι s) (.cap ι :: Γ) b τ (ι :: εh)) →
      HasType L (τ :: Γ) r τr εh →
      HasType L (clsCtx s εh τr Γ) c τr εh →
      RowSub εh ε →
      HasType L Γ (.handle b r c) τr ε
  /-- a running frame of the allocated instance `ι` -/
  | hnd {L Γ ι b r c s τ τr εh ε} :
      L ι = some s →
      HasType L Γ b τ (ι :: εh) →
      HasType L (τ :: Γ) r τr εh →
      HasType L (clsCtx s εh τr Γ) c τr εh →
      RowSub εh ε →
      HasType L Γ (.hnd ι b r c) τr ε

/-! ## Context lookup -/

section Lookup

theorem lookup_append_left {Γ : Ctx} {n : Nat} {t : Ty} (h : lookup Γ n = some t) (Δ : Ctx) :
    lookup (Γ ++ Δ) n = some t := by
  induction Γ generalizing n with
  | nil => cases h
  | cons u Γ ih =>
    cases n with
    | zero => exact h
    | succ n => exact ih h

theorem lookup_mid_lt {Γ₁ Γ₂ : Ctx} {U : Ty} {n : Nat} (h : n < Γ₁.length) :
    lookup (Γ₁ ++ U :: Γ₂) n = lookup (Γ₁ ++ Γ₂) n := by
  induction Γ₁ generalizing n with
  | nil => cases h
  | cons u Γ₁ ih =>
    cases n with
    | zero => rfl
    | succ n => exact ih (by simp at h; omega)

theorem lookup_mid_eq {Γ₁ Γ₂ : Ctx} {U : Ty} :
    lookup (Γ₁ ++ U :: Γ₂) Γ₁.length = some U := by
  induction Γ₁ with
  | nil => rfl
  | cons u Γ₁ ih => exact ih

theorem lookup_mid_gt {Γ₁ Γ₂ : Ctx} {U : Ty} {n : Nat} (h : Γ₁.length < n) :
    lookup (Γ₁ ++ U :: Γ₂) n = lookup (Γ₁ ++ Γ₂) (n - 1) := by
  induction Γ₁ generalizing n with
  | nil =>
    cases n with
    | zero => cases h
    | succ n => rfl
  | cons u Γ₁ ih =>
    cases n with
    | zero => cases h
    | succ n =>
      have h' : Γ₁.length < n := by simp at h; omega
      have hn : n + 1 - 1 = (n - 1) + 1 := by omega
      show lookup (Γ₁ ++ U :: Γ₂) n = lookup (u :: (Γ₁ ++ Γ₂)) (n + 1 - 1)
      rw [hn]
      exact ih h'

end Lookup

/-! ## Weakening -/

section Weaken

/-- Appending variables at the outer end of the context keeps every index. -/
theorem weaken_append {L Γ e τ ε} (h : HasType L Γ e τ ε) (Δ : Ctx) :
    HasType L (Γ ++ Δ) e τ ε := by
  induction h with
  | var hl => exact .var (lookup_append_left hl Δ)
  | unit => exact .unit
  | nat => exact .nat
  | lbl hs => exact .lbl hs
  | lam _ ih => exact .lam ih
  | app _ _ hsub ihf iha => exact .app ihf iha hsub
  | perform _ _ hs hin ihc iha => exact .perform ihc iha hs hin
  | handle _ _ _ hsub ihb ihr ihc => exact .handle (fun ι hι => ihb ι hι) ihr ihc hsub
  | hnd hs _ _ _ hsub ihb ihr ihc => exact .hnd hs ihb ihr ihc hsub

/-- A closed term is typed in every context. -/
theorem weaken_closed {L e τ ε} (h : HasType L [] e τ ε) (Γ : Ctx) : HasType L Γ e τ ε :=
  weaken_append h Γ

/-- Typing is stable under extending the label context. -/
theorem weaken_sig {L Γ e τ ε} (h : HasType L Γ e τ ε) {L'} (hL : LCtx.Sub L L') :
    HasType L' Γ e τ ε := by
  induction h generalizing L' with
  | var hl => exact .var hl
  | unit => exact .unit
  | nat => exact .nat
  | lbl hs => exact .lbl (hL _ _ hs)
  | lam _ ih => exact .lam (ih hL)
  | app _ _ hsub ihf iha => exact .app (ihf hL) (iha hL) hsub
  | perform _ _ hs hin ihc iha => exact .perform (ihc hL) (iha hL) (hL _ _ hs) hin
  | handle _ _ _ hsub ihb ihr ihc =>
    exact .handle (fun ι hι => ihb ι (LCtx.none_of_sub hL hι) (LCtx.ext_mono hL ι _))
      (ihr hL) (ihc hL) hsub
  | hnd hs _ _ _ hsub ihb ihr ihc => exact .hnd (hL _ _ hs) (ihb hL) (ihr hL) (ihc hL) hsub

/-- Effect subsumption: a computation may be used at any larger row. -/
theorem weaken_row {L Γ e τ ε} (h : HasType L Γ e τ ε) {ε'} (hε : RowSub ε ε') :
    HasType L Γ e τ ε' := by
  induction h generalizing ε' with
  | var hl => exact .var hl
  | unit => exact .unit
  | nat => exact .nat
  | lbl hs => exact .lbl hs
  | lam hb => exact .lam hb
  | app _ _ hsub ihf iha => exact .app (ihf hε) (iha hε) (RowSub.trans hsub hε)
  | perform _ _ hs hin ihc iha => exact .perform (ihc hε) (iha hε) hs (hε _ hin)
  | handle hb hr hc hsub => exact .handle hb hr hc (RowSub.trans hsub hε)
  | hnd hs hb hr hc hsub => exact .hnd hs hb hr hc (RowSub.trans hsub hε)

/-- Values have every row. -/
theorem value_row {L Γ v τ ε} (hv : IsVal v) (h : HasType L Γ v τ ε) (ε' : Row) :
    HasType L Γ v τ ε' := by
  cases hv <;> cases h
  · exact .unit
  · exact .nat
  · rename_i hs
    exact .lbl hs
  · rename_i hb
    exact .lam hb

end Weaken

/-! ## Substitution -/

section Subst

theorem subst_ty_gen {L Γ e τ ε} (h : HasType L Γ e τ ε) :
    ∀ {Γ₁ U Γ₂ v}, Γ = Γ₁ ++ U :: Γ₂ → (∀ ε', HasType L [] v U ε') →
      HasType L (Γ₁ ++ Γ₂) (subst Γ₁.length v e) τ ε := by
  induction h with
  | @var L Γ n τ ε hl =>
    intro Γ₁ U Γ₂ v hΓ hv
    subst hΓ
    unfold subst
    split
    · rename_i he
      subst he
      rw [lookup_mid_eq] at hl
      cases hl
      exact weaken_closed (hv ε) _
    · split
      · rename_i _ hlt
        rw [lookup_mid_gt hlt] at hl
        exact .var hl
      · rename_i he hlt
        rw [lookup_mid_lt (by omega)] at hl
        exact .var hl
  | unit => intros; exact .unit
  | nat => intros; exact .nat
  | lbl hs => intros; exact .lbl hs
  | @lam L Γ b A B ε₁ ε _ ih =>
    intro Γ₁ U Γ₂ v hΓ hv
    subst hΓ
    exact .lam (ih (Γ₁ := A :: Γ₁) rfl hv)
  | app _ _ hsub ihf iha =>
    intro Γ₁ U Γ₂ v hΓ hv
    exact .app (ihf hΓ hv) (iha hΓ hv) hsub
  | perform _ _ hs hin ihc iha =>
    intro Γ₁ U Γ₂ v hΓ hv
    exact .perform (ihc hΓ hv) (iha hΓ hv) hs hin
  | @handle L Γ b r c s τ τr εh ε _ _ _ hsub ihb ihr ihc =>
    intro Γ₁ U Γ₂ v hΓ hv
    subst hΓ
    refine .handle (fun ι hι => ?_) (ihr (Γ₁ := τ :: Γ₁) rfl hv)
      (ihc (Γ₁ := s.arg :: .arrow s.res εh τr :: Γ₁) rfl hv) hsub
    exact ihb ι hι (Γ₁ := .cap ι :: Γ₁) rfl
      (fun ε' => weaken_sig (hv ε') (LCtx.sub_ext s hι))
  | @hnd L Γ ι b r c s τ τr εh ε hs _ _ _ hsub ihb ihr ihc =>
    intro Γ₁ U Γ₂ v hΓ hv
    subst hΓ
    exact .hnd hs (ihb rfl hv) (ihr (Γ₁ := τ :: Γ₁) rfl hv)
      (ihc (Γ₁ := s.arg :: .arrow s.res εh τr :: Γ₁) rfl hv) hsub

/-- Substitution of a closed value for the variable at depth `|Γ₁|`. -/
theorem subst_ty {L Γ₁ U Γ₂ e τ ε v} (h : HasType L (Γ₁ ++ U :: Γ₂) e τ ε)
    (hv : ∀ ε', HasType L [] v U ε') :
    HasType L (Γ₁ ++ Γ₂) (subst Γ₁.length v e) τ ε :=
  subst_ty_gen h rfl hv

end Subst

/-! ## Evaluation contexts -/

inductive EC : Type where
  | hole
  | appL (E : EC) (a : Expr)
  | appR (f : Expr) (E : EC)
  | perfL (E : EC) (a : Expr)
  | perfR (c : Expr) (E : EC)
  | hnd (ι : Nat) (E : EC) (r c : Expr)

def plug : EC → Expr → Expr
  | .hole, e => e
  | .appL E a, e => .app (plug E e) a
  | .appR f E, e => .app f (plug E e)
  | .perfL E a, e => .perform (plug E e) a
  | .perfR c E, e => .perform c (plug E e)
  | .hnd ι E r c, e => .hnd ι (plug E e) r c

/-- The runtime labels of the handler frames around the hole. -/
def EC.frames : EC → List Nat
  | .hole => []
  | .appL E _ => E.frames
  | .appR _ E => E.frames
  | .perfL E _ => E.frames
  | .perfR _ E => E.frames
  | .hnd ι E _ _ => ι :: E.frames

/-- The deep continuation captured by the frame of instance `ι` around `E`:
resuming reinstalls the same instance's frame. -/
def kont (ι : Nat) (E : EC) (r c : Expr) : Expr := .lam (.hnd ι (plug E (.var 0)) r c)

section Decompose

/-- Typing of a plugged term types the plugged subterm, and any replacement of
the same type (under a larger label context and appended variables) plugs back. -/
theorem decompose {L Γ e τ ε} (E : EC) (h : HasType L Γ (plug E e) τ ε) :
    ∃ τh εh, HasType L Γ e τh εh ∧
      ∀ L' Δ e', LCtx.Sub L L' → HasType L' (Γ ++ Δ) e' τh εh →
        HasType L' (Γ ++ Δ) (plug E e') τ ε := by
  induction E generalizing τ ε with
  | hole => exact ⟨τ, ε, h, fun _ _ _ _ he => he⟩
  | appL E a ih =>
    cases h with
    | app hf ha hsub =>
      obtain ⟨τh, εh, he, hrep⟩ := ih hf
      exact ⟨τh, εh, he, fun L' Δ e' hL he' =>
        .app (hrep L' Δ e' hL he') (weaken_append (weaken_sig ha hL) Δ) hsub⟩
  | appR f E ih =>
    cases h with
    | app hf ha hsub =>
      obtain ⟨τh, εh, he, hrep⟩ := ih ha
      exact ⟨τh, εh, he, fun L' Δ e' hL he' =>
        .app (weaken_append (weaken_sig hf hL) Δ) (hrep L' Δ e' hL he') hsub⟩
  | perfL E a ih =>
    cases h with
    | perform hc ha hs hin =>
      obtain ⟨τh, εh, he, hrep⟩ := ih hc
      exact ⟨τh, εh, he, fun L' Δ e' hL he' =>
        .perform (hrep L' Δ e' hL he') (weaken_append (weaken_sig ha hL) Δ) (hL _ _ hs) hin⟩
  | perfR c E ih =>
    cases h with
    | perform hc ha hs hin =>
      obtain ⟨τh, εh, he, hrep⟩ := ih ha
      exact ⟨τh, εh, he, fun L' Δ e' hL he' =>
        .perform (weaken_append (weaken_sig hc hL) Δ) (hrep L' Δ e' hL he') (hL _ _ hs) hin⟩
  | hnd ι E r c ih =>
    cases h with
    | hnd hs hb hr hc hsub =>
      obtain ⟨τh, εh, he, hrep⟩ := ih hb
      exact ⟨τh, εh, he, fun L' Δ e' hL he' =>
        .hnd (hL _ _ hs) (hrep L' Δ e' hL he') (weaken_append (weaken_sig hr hL) Δ)
          (weaken_append (weaken_sig hc hL) Δ) hsub⟩

/-- Lexical scoping: a typed `perform` of instance `ι` is enclosed by a frame of
`ι`, unless the ambient row admits `ι`. -/
theorem perform_handled {L Γ τ ε ι v} (E : EC)
    (h : HasType L Γ (plug E (.perform (.lbl ι) v)) τ ε) : ι ∈ E.frames ∨ ι ∈ ε := by
  induction E generalizing τ ε with
  | hole =>
    cases h with
    | perform hc _ _ hin =>
      cases hc
      exact .inr hin
  | appL E _ ih => cases h with | app hf _ _ => exact ih hf
  | appR _ E ih => cases h with | app _ ha hsub =>
      rcases ih ha with h | h
      · exact .inl h
      · exact .inr h
  | perfL E _ ih => cases h with | perform hc _ _ _ => exact ih hc
  | perfR _ E ih => cases h with | perform _ ha _ _ => exact ih ha
  | hnd κ E _ _ ih =>
    cases h with
    | hnd _ hb _ _ hsub =>
      rcases ih hb with h | h
      · exact .inl (List.mem_cons_of_mem κ h)
      · cases h with
        | head => exact .inl (List.mem_cons_self ..)
        | tail _ h => exact .inr (hsub _ h)

end Decompose

/-! ## Small-step semantics over configurations (expression, label counter) -/

inductive Head : Expr → Nat → Expr → Nat → Prop where
  | beta {b v n} : IsVal v → Head (.app (.lam b) v) n (subst 0 v b) n
  /-- generation: the instance gets the counter's label, which is then bumped -/
  | gen {b r c n} : Head (.handle b r c) n (.hnd n (subst 0 (.lbl n) b) r c) (n + 1)
  | ret {ι v r c n} : IsVal v → Head (.hnd ι v r c) n (subst 0 v r) n
  /-- dispatch by instance: the nearest frame with the performed label -/
  | capture {ι E v r c n} : IsVal v → ι ∉ E.frames →
      Head (.hnd ι (plug E (.perform (.lbl ι) v)) r c) n
        (subst 0 v (subst 1 (kont ι E r c) c)) n

inductive Step : Expr → Nat → Expr → Nat → Prop where
  | ctx {E e n e' n'} : Head e n e' n' → Step (plug E e) n (plug E e') n'

inductive Steps : Expr → Nat → Expr → Nat → Prop where
  | refl {e n} : Steps e n e n
  | step {e n e₁ n₁ e₂ n₂} : Step e n e₁ n₁ → Steps e₁ n₁ e₂ n₂ → Steps e n e₂ n₂

section Semantics

theorem step_head {e n e' n'} (h : Head e n e' n') : Step e n e' n' :=
  Step.ctx (E := .hole) h

theorem step_wrap (w : Expr → Expr) (W : EC → EC) (hw : ∀ E e, plug (W E) e = w (plug E e))
    {e n e' n'} (h : Step e n e' n') : Step (w e) n (w e') n' := by
  cases h with
  | ctx hh =>
    rw [← hw, ← hw]
    exact Step.ctx hh

theorem step_in {E : EC} {e n e' n' a b} (h : Head e n e' n') (ha : plug E e = a)
    (hb : plug E e' = b) : Step a n b n' := by
  subst ha hb
  exact Step.ctx h

theorem steps_trans {e n e₁ n₁ e₂ n₂} (h₁ : Steps e n e₁ n₁) (h₂ : Steps e₁ n₁ e₂ n₂) :
    Steps e n e₂ n₂ := by
  induction h₁ with
  | refl => exact h₂
  | step hs _ ih => exact .step hs (ih h₂)

theorem steps_one {e n e' n'} (h : Step e n e' n') : Steps e n e' n' := .step h .refl

end Semantics

/-! ## Canonical forms -/

section Canonical

theorem canon_arrow {L Γ v A ε₁ B ε} (hv : IsVal v) (h : HasType L Γ v (.arrow A ε₁ B) ε) :
    ∃ b, v = .lam b := by
  cases hv <;> cases h
  exact ⟨_, rfl⟩

theorem canon_cap {L Γ v ι ε} (hv : IsVal v) (h : HasType L Γ v (.cap ι) ε) : v = .lbl ι := by
  cases hv <;> cases h
  rfl

end Canonical

/-! ## Preservation (Theorem 1, first half) -/

section Preservation

/-- A lexical step either leaves the entire signature table alone or fills
exactly its next slot. In particular, earlier gaps stay empty. -/
inductive Allocation (L : LCtx) (n : Nat) : LCtx → Nat → Prop where
  | unchanged : Allocation L n L n
  | generated (signature : Sig) : Allocation L n (L.ext n signature) (n + 1)

theorem head_pres_exact {L e n e' n' τ ε} (hf : L.Fresh n) (h : HasType L [] e τ ε)
    (hs : Head e n e' n') :
    ∃ L', Allocation L n L' n' ∧ LCtx.Sub L L' ∧ L'.Fresh n' ∧ HasType L' [] e' τ ε := by
  cases hs with
  | beta hv =>
    cases h with
    | app hf' ha hsub =>
      cases hf' with
      | lam hb =>
        refine ⟨L, .unchanged, LCtx.sub_refl L, hf, ?_⟩
        exact weaken_row (subst_ty (Γ₁ := []) (Γ₂ := []) hb (value_row hv ha)) hsub
  | @gen b r c _ =>
    cases h with
    | @handle _ _ _ _ _ s τb _ εh _ hb hr hc hsub =>
      have hn : L n = none := hf n (Nat.le_refl n)
      have hL := LCtx.sub_ext s hn
      refine ⟨L.ext n s, .generated s, hL, LCtx.fresh_ext hf s, ?_⟩
      refine .hnd (LCtx.ext_self L n s) ?_ (weaken_sig hr hL) (weaken_sig hc hL) hsub
      exact subst_ty (Γ₁ := []) (Γ₂ := []) (hb n hn)
        (fun _ => .lbl (LCtx.ext_self L n s))
  | ret hv =>
    cases h with
    | hnd _ hb hr _ hsub =>
      refine ⟨L, .unchanged, LCtx.sub_refl L, hf, ?_⟩
      exact weaken_row (subst_ty (Γ₁ := []) (Γ₂ := []) hr (value_row hv hb)) hsub
  | @capture ι E v r c _ hv _ =>
    cases h with
    | @hnd _ _ _ _ _ _ s τb _ εh _ hs hb hr hc hsub =>
      refine ⟨L, .unchanged, LCtx.sub_refl L, hf, ?_⟩
      obtain ⟨τh, εp, hp, hrep⟩ := decompose E hb
      cases hp with
      | @perform _ _ _ _ ι₂ s₂ _ hl ha hs₂ _ =>
        cases hl
        rw [hs] at hs₂
        cases hs₂
        have hk : ∀ ε', HasType L [] (kont ι E r c) (.arrow s.res εh τ) ε' := by
          intro ε'
          refine .lam (.hnd hs ?_ (weaken_append hr [s.res]) (weaken_append hc [s.res])
            (RowSub.refl _))
          exact hrep L [s.res] (.var 0) (LCtx.sub_refl L) (.var rfl)
        have h1 := subst_ty (Γ₁ := [s.arg]) (Γ₂ := []) hc hk
        have h2 := subst_ty (Γ₁ := []) (Γ₂ := []) h1 (value_row hv ha)
        exact weaken_row h2 hsub

theorem head_pres {L e n e' n' τ ε} (hf : L.Fresh n) (h : HasType L [] e τ ε)
    (hs : Head e n e' n') :
    ∃ L', LCtx.Sub L L' ∧ L'.Fresh n' ∧ HasType L' [] e' τ ε := by
  obtain ⟨L', _, result⟩ := head_pres_exact hf h hs
  exact ⟨L', result⟩

theorem preservation_exact {L e n e' n' τ ε} (hf : L.Fresh n) (h : HasType L [] e τ ε)
    (hs : Step e n e' n') :
    ∃ L', Allocation L n L' n' ∧ LCtx.Sub L L' ∧ L'.Fresh n' ∧ HasType L' [] e' τ ε := by
  cases hs with
  | @ctx E e₀ _ e₀' _ hh =>
    obtain ⟨τh, εh, he, hrep⟩ := decompose E h
    obtain ⟨L', allocation, hL, hf', he'⟩ := head_pres_exact hf he hh
    exact ⟨L', allocation, hL, hf', hrep L' [] e₀' hL he'⟩

/-- **Preservation**: a step of a closed typed configuration keeps its type and
row under a label context that extends Σ and stays fresh above the counter. -/
theorem preservation {L e n e' n' τ ε} (hf : L.Fresh n) (h : HasType L [] e τ ε)
    (hs : Step e n e' n') :
    ∃ L', LCtx.Sub L L' ∧ L'.Fresh n' ∧ HasType L' [] e' τ ε := by
  obtain ⟨L', _, result⟩ := preservation_exact hf h hs
  exact ⟨L', result⟩

theorem preservation_steps {L e n e' n' τ ε} (hf : L.Fresh n) (h : HasType L [] e τ ε)
    (hs : Steps e n e' n') :
    ∃ L', LCtx.Sub L L' ∧ L'.Fresh n' ∧ HasType L' [] e' τ ε := by
  induction hs generalizing L with
  | refl => exact ⟨L, LCtx.sub_refl L, hf, h⟩
  | step hs _ ih =>
    obtain ⟨L₁, hL₁, hf₁, h₁⟩ := preservation hf h hs
    obtain ⟨L₂, hL₂, hf₂, h₂⟩ := ih hf₁ h₁
    exact ⟨L₂, LCtx.sub_trans hL₁ hL₂, hf₂, h₂⟩

end Preservation

/-! ## Progress (Theorem 1, second half) -/

section Progress

/-- A configuration performs `ι` with no frame of `ι` around the redex. -/
def Unhandled (e : Expr) (ι : Nat) : Prop :=
  ∃ E v, e = plug E (.perform (.lbl ι) v) ∧ IsVal v ∧ ι ∉ E.frames

theorem progress_gen {L Γ e τ ε} (h : HasType L Γ e τ ε) (hΓ : Γ = []) (n : Nat) :
    IsVal e ∨ (∃ ι, ι ∈ ε ∧ Unhandled e ι) ∨ ∃ e' n', Step e n e' n' := by
  induction h generalizing n with
  | var hl =>
    subst hΓ
    cases hl
  | unit => exact .inl .unit
  | nat => exact .inl (.nat _)
  | lbl => exact .inl (.lbl _)
  | lam => exact .inl (.lam _)
  | @app _ _ f a _ _ _ _ hf ha _ ihf iha =>
    rcases ihf hΓ n with hvf | ⟨ι, hin, E, v, he, hv, hnf⟩ | ⟨f', n', hs⟩
    · obtain ⟨b, rfl⟩ := canon_arrow hvf hf
      rcases iha hΓ n with hva | ⟨ι, hin, E, v, he, hv, hnf⟩ | ⟨a', n', hs⟩
      · exact .inr (.inr ⟨_, _, step_head (.beta hva)⟩)
      · subst he
        exact .inr (.inl ⟨ι, hin, .appR (.lam b) E, v, rfl, hv, hnf⟩)
      · exact .inr (.inr ⟨_, _, step_wrap (fun x => .app (.lam b) x) (fun E => .appR (.lam b) E)
          (fun _ _ => rfl) hs⟩)
    · subst he
      exact .inr (.inl ⟨ι, hin, .appL E a, v, rfl, hv, hnf⟩)
    · exact .inr (.inr ⟨_, _, step_wrap (fun x => .app x a) (fun E => .appL E a)
        (fun _ _ => rfl) hs⟩)
  | @perform _ _ c a ι _ _ hc _ _ hin ihc iha =>
    rcases ihc hΓ n with hvc | ⟨κ, hκ, E, v, he, hv, hnf⟩ | ⟨c', n', hs⟩
    · have hcl := canon_cap hvc hc
      subst hcl
      rcases iha hΓ n with hva | ⟨κ, hκ, E, v, he, hv, hnf⟩ | ⟨a', n', hs⟩
      · exact .inr (.inl ⟨ι, hin, .hole, a, rfl, hva, List.not_mem_nil⟩)
      · subst he
        exact .inr (.inl ⟨κ, hκ, .perfR (.lbl ι) E, v, rfl, hv, hnf⟩)
      · exact .inr (.inr ⟨_, _, step_wrap (fun x => .perform (.lbl ι) x)
          (fun E => .perfR (.lbl ι) E) (fun _ _ => rfl) hs⟩)
    · subst he
      exact .inr (.inl ⟨κ, hκ, .perfL E a, v, rfl, hv, hnf⟩)
    · exact .inr (.inr ⟨_, _, step_wrap (fun x => .perform x a) (fun E => .perfL E a)
        (fun _ _ => rfl) hs⟩)
  | handle => exact .inr (.inr ⟨_, _, step_head .gen⟩)
  | @hnd _ _ ι b r c _ _ _ _ ε _ _ _ _ hsub ihb _ _ =>
    rcases ihb hΓ n with hvb | ⟨κ, hκ, E, v, he, hv, hnf⟩ | ⟨b', n', hs⟩
    · exact .inr (.inr ⟨_, _, step_head (.ret hvb)⟩)
    · subst he
      by_cases hk : κ = ι
      · subst hk
        exact .inr (.inr ⟨_, _, step_head (.capture hv hnf)⟩)
      · have hκ' : κ ∈ ε := by
          cases hκ with
          | head => exact absurd rfl hk
          | tail _ h => exact hsub _ h
        refine .inr (.inl ⟨κ, hκ', .hnd ι E r c, v, rfl, hv, ?_⟩)
        intro hm
        cases hm with
        | head => exact hk rfl
        | tail _ h => exact hnf h
    · exact .inr (.inr ⟨_, _, step_wrap (fun x => .hnd ι x r c) (fun E => .hnd ι E r c)
        (fun _ _ => rfl) hs⟩)

/-- **Progress**: a closed typed configuration is a value, steps, or performs
an instance that its row admits. -/
theorem progress {L e τ ε} (h : HasType L [] e τ ε) (n : Nat) :
    IsVal e ∨ (∃ ι, ι ∈ ε ∧ Unhandled e ι) ∨ ∃ e' n', Step e n e' n' :=
  progress_gen h rfl n

/-- A pure closed program never performs an unhandled operation. -/
theorem progress_pure {L e τ} (h : HasType L [] e τ []) (n : Nat) :
    IsVal e ∨ ∃ e' n', Step e n e' n' := by
  rcases progress h n with hv | ⟨_, hin, _⟩ | hs
  · exact .inl hv
  · cases hin
  · exact .inr hs

end Progress

/-! ## Type safety and lexical scoping -/

section Safety

/-- **Type safety**: every configuration reachable from a pure closed typed
program is a value or steps; no reachable configuration is stuck. -/
theorem type_safety {L e τ n e' n'} (hf : L.Fresh n) (h : HasType L [] e τ [])
    (hs : Steps e n e' n') : IsVal e' ∨ ∃ e'' n'', Step e' n' e'' n'' := by
  obtain ⟨L', _, _, h'⟩ := preservation_steps hf h hs
  exact progress_pure h' n'

/-- Every reachable `perform` is enclosed by the frame of its own handler
instance. -/
theorem reachable_perform_handled {L e τ n E ι v n'} (hf : L.Fresh n)
    (h : HasType L [] e τ []) (hs : Steps e n (plug E (.perform (.lbl ι) v)) n') :
    ι ∈ E.frames := by
  obtain ⟨L', _, _, h'⟩ := preservation_steps hf h hs
  rcases perform_handled E h' with h | h
  · exact h
  · cases h

/-- No reachable configuration has an unhandled operation. -/
theorem no_unhandled_effect {L e τ n e' n' ι} (hf : L.Fresh n) (h : HasType L [] e τ [])
    (hs : Steps e n e' n') : ¬ Unhandled e' ι := by
  rintro ⟨E, v, rfl, _, hnf⟩
  exact hnf (reachable_perform_handled hf h hs)

/-- Generation allocates a label that no existing instance carries. -/
theorem gen_label_fresh {L : LCtx} {n ι : Nat} {s : Sig} (hf : L.Fresh n) (hι : L ι = some s) :
    ι ≠ n := Nat.ne_of_lt (LCtx.allocated_below hf hι)

/-- A later allocation cannot reuse an earlier instance's label, including
when both handlers use the same operation signature. -/
theorem reachable_allocation_non_aliasing {L e τ ε n e' n' ι s}
    (hf : L.Fresh n) (ht : HasType L [] e τ ε) (run : Steps e n e' n')
    (allocated : L ι = some s) :
    ∃ L', HasType L' [] e' τ ε ∧ L' ι = some s ∧ ι < n' ∧ L' n' = none := by
  obtain ⟨L', extension, fresh, typed⟩ := preservation_steps hf ht run
  have retained := extension ι s allocated
  exact ⟨L', typed, retained, LCtx.allocated_below fresh retained, fresh n' (Nat.le_refl _)⟩

theorem frame_signature {L Γ E e τ ε ι} (h : HasType L Γ (plug E e) τ ε)
    (hι : ι ∈ E.frames) : ∃ signature, L ι = some signature := by
  induction E generalizing τ ε with
  | hole => cases hι
  | appL E _ ih => cases h with | app hf' _ _ => exact ih hf' hι
  | appR _ E ih => cases h with | app _ ha _ => exact ih ha hι
  | perfL E _ ih => cases h with | perform hc _ _ _ => exact ih hc hι
  | perfR _ E ih => cases h with | perform _ ha _ _ => exact ih ha hι
  | hnd κ E _ _ ih =>
    cases h with
    | hnd hs hb _ _ _ =>
      cases hι with
      | head => exact ⟨_, hs⟩
      | tail _ h => exact ih hb h

/-- Every frame of a typed configuration carries an allocated label, which
lies below the counter. -/
theorem frame_allocated {L Γ E e τ ε n ι} (hf : L.Fresh n) (h : HasType L Γ (plug E e) τ ε)
    (hι : ι ∈ E.frames) : ι < n := by
  obtain ⟨_, signature⟩ := frame_signature h hι
  exact LCtx.allocated_below hf signature

/-- An upper bound on the labels of a row. -/
def rowBound : Row → Nat
  | [] => 0
  | l :: ε => Nat.max (l + 1) (rowBound ε)

theorem lt_rowBound {l : Nat} {ε : Row} (h : l ∈ ε) : l < rowBound ε := by
  induction ε with
  | nil => cases h
  | cons m ε ih =>
    unfold rowBound
    cases h with
    | head => exact Nat.lt_of_lt_of_le (Nat.lt_succ_self _) (Nat.le_max_left _ _)
    | tail _ h => exact Nat.lt_of_lt_of_le (ih h) (Nat.le_max_right _ _)

/-- A handler cannot return its own capability: the body's type is fixed
before the label is chosen. -/
theorem capability_escape_rejected {L Γ r c τ ε n} (hf : L.Fresh n) :
    ¬ HasType L Γ (.handle (.var 0) r c) τ ε := by
  intro h
  cases h with
  | handle hb _ _ _ =>
    have h₁ := hb n (hf n (Nat.le_refl n))
    have h₂ := hb (n + 1) (hf (n + 1) (Nat.le_succ n))
    cases h₁ with
    | var hl₁ =>
      cases h₂ with
      | var hl₂ =>
        cases hl₁
        cases hl₂

/-- A handler cannot return a closure that performs its capability: the
closure's latent row would have to contain every fresh label. -/
theorem performing_closure_escape_rejected {L Γ r c τ ε n} (hf : L.Fresh n) :
    ¬ HasType L Γ (.handle (.lam (.perform (.var 1) .unit)) r c) τ ε := by
  intro h
  cases h with
  | @handle _ _ _ _ _ _ τb _ _ _ hb _ _ _ =>
    have h₁ := hb n (hf n (Nat.le_refl n))
    cases h₁ with
    | @lam _ _ _ A B ε₁ _ _ =>
      let ι := n + rowBound ε₁
      have h₂ := hb ι (hf ι (Nat.le_add_right n _))
      cases h₂ with
      | lam hbody =>
        cases hbody with
        | perform hcap _ _ hin =>
          cases hcap with
          | var hl =>
            cases hl
            have := lt_rowBound hin
            omega

end Safety

/-! ## Worked example: lexical dispatch through a handler of the same signature

The outer handler binds `c₁`; its clause answers `1`. Its body passes the
closure `f = λ_. perform c₁ ()` to `g = λf. handle (c₂. f ()) with { return
x => x, op(x, k) => 2 }`, a second handler for the same signature. With
generative labels `f` reaches its lexical handler: the program evaluates to
`1`. With a single global label the inner handler would catch it and answer
`2`; the wave-eight calculus rejects the program for that reason. -/

section Example

/-- The shared signature: an operation `unit → nat`. -/
def opSig : Sig := ⟨.unit, .nat⟩

/-- The outer handler's answer. -/
def outerAnswer : Nat := 1
/-- The inner handler's answer. -/
def innerAnswer : Nat := 2

/-- `g`: installs its own handler of `opSig` and calls its argument inside it. -/
def gFun : Expr := .lam (.handle (.app (.var 1) .unit) (.var 0) (.nat innerAnswer))
/-- `f`: performs the capability bound one level out (`c₁`). -/
def fClosure : Expr := .lam (.perform (.var 1) .unit)

def lexicalProgram : Expr :=
  .handle (.app gFun fClosure) (.var 0) (.nat outerAnswer)

theorem lexicalProgram_typed : HasType LCtx.empty [] lexicalProgram .nat [] := by
  refine .handle (s := opSig) (τ := .nat) (εh := []) (fun ι₁ _ => ?_) (.var rfl) .nat
    (RowSub.refl _)
  have hs₁ : (LCtx.empty.ext ι₁ opSig) ι₁ = some opSig := LCtx.ext_self _ _ _
  -- `f : unit -[ι₁]-> nat`, `g : (unit -[ι₁]-> nat) -[ι₁]-> nat`
  refine .app (A := .arrow .unit [ι₁] .nat) (ε₁ := [ι₁]) ?_ ?_ (RowSub.refl _)
  · refine .lam (.handle (s := opSig) (τ := .nat) (εh := [ι₁]) (fun ι₂ hι₂ => ?_) (.var rfl) .nat
      (RowSub.refl _))
    refine .app (A := .unit) (ε₁ := [ι₁]) (.var rfl) .unit ?_
    intro l hl
    cases hl with
    | head => exact List.mem_cons_of_mem _ (List.mem_cons_self ..)
    | tail _ h => cases h
  · refine .lam (.perform (s := opSig) (.var rfl) .unit ?_ (List.mem_cons_self ..))
    exact hs₁

/-- The configuration after both instances are allocated and `f ()` has run:
`f`'s `perform` of label 0 sits directly inside the frame of label 1. -/
def performPoint : Expr :=
  .hnd 0 (.hnd 1 (.perform (.lbl 0) .unit) (.var 0) (.nat innerAnswer)) (.var 0) (.nat outerAnswer)

theorem lexicalProgram_reaches_perform : Steps lexicalProgram 0 performPoint 2 := by
  refine .step (step_head .gen) ?_
  refine .step (step_in (E := .hnd 0 .hole (.var 0) (.nat outerAnswer)) (.beta (.lam _)) rfl rfl) ?_
  refine .step (step_in (E := .hnd 0 .hole (.var 0) (.nat outerAnswer)) .gen rfl rfl) ?_
  refine .step (step_in (E := .hnd 0 (.hnd 1 .hole (.var 0) (.nat innerAnswer)) (.var 0)
    (.nat outerAnswer)) (.beta .unit) rfl rfl) ?_
  exact .refl

/-- The `perform` of label 0 skips the frame of label 1 and reaches its own
instance, which answers `1`. -/
theorem lexical_dispatch : Steps performPoint 2 (.nat outerAnswer) 2 :=
  steps_one (step_head (.capture (E := .hnd 1 .hole (.var 0) (.nat innerAnswer)) .unit (by decide)))

theorem lexicalProgram_runs : Steps lexicalProgram 0 (.nat outerAnswer) 2 :=
  steps_trans lexicalProgram_reaches_perform lexical_dispatch

/-- The same configuration with one global label for both instances. -/
def globalPerformPoint : Expr :=
  .hnd 0 (.hnd 0 (.perform (.lbl 0) .unit) (.var 0) (.nat innerAnswer)) (.var 0) (.nat outerAnswer)

/-- Forget instance identity: every label becomes the one global label `0`. -/
def collapse : Expr → Expr
  | .var n => .var n
  | .unit => .unit
  | .nat k => .nat k
  | .lbl _ => .lbl 0
  | .lam b => .lam (collapse b)
  | .app f a => .app (collapse f) (collapse a)
  | .perform c a => .perform (collapse c) (collapse a)
  | .handle b r c => .handle (collapse b) (collapse r) (collapse c)
  | .hnd _ b r c => .hnd 0 (collapse b) (collapse r) (collapse c)

theorem collapse_performPoint : collapse performPoint = globalPerformPoint := rfl

/-- With a global label the inner handler catches the closure's operation. -/
theorem global_label_misroutes :
    Steps globalPerformPoint 2 (.hnd 0 (.nat innerAnswer) (.var 0) (.nat outerAnswer)) 2 ∧
      Steps globalPerformPoint 2 (.nat innerAnswer) 2 := by
  have h₁ : Step globalPerformPoint 2 (.hnd 0 (.nat innerAnswer) (.var 0) (.nat outerAnswer)) 2 :=
    step_in (E := .hnd 0 .hole (.var 0) (.nat outerAnswer))
      (.capture (E := .hole) .unit (by decide)) rfl rfl
  refine ⟨steps_one h₁, .step h₁ (steps_one (step_head (.ret (.nat _))))⟩

/-- The two semantics disagree on the same program point. -/
theorem generative_differs_from_global : outerAnswer ≠ innerAnswer := by decide

/-- The worked program is safe: every reachable configuration is a value or steps. -/
theorem lexicalProgram_safe {e n} (hs : Steps lexicalProgram 0 e n) :
    IsVal e ∨ ∃ e' n', Step e n e' n' :=
  type_safety (LCtx.empty_fresh 0) lexicalProgram_typed hs

end Example

end Vesper.Metatheory.Labels

#print axioms Vesper.Metatheory.Labels.RowSub.refl
#print axioms Vesper.Metatheory.Labels.RowSub.trans
#print axioms Vesper.Metatheory.Labels.LCtx.sub_refl
#print axioms Vesper.Metatheory.Labels.LCtx.sub_trans
#print axioms Vesper.Metatheory.Labels.LCtx.ext_self
#print axioms Vesper.Metatheory.Labels.LCtx.ext_other
#print axioms Vesper.Metatheory.Labels.LCtx.sub_ext
#print axioms Vesper.Metatheory.Labels.LCtx.ext_mono
#print axioms Vesper.Metatheory.Labels.LCtx.none_of_sub
#print axioms Vesper.Metatheory.Labels.LCtx.empty_fresh
#print axioms Vesper.Metatheory.Labels.LCtx.fresh_ext
#print axioms Vesper.Metatheory.Labels.LCtx.allocated_below
#print axioms Vesper.Metatheory.Labels.lookup_append_left
#print axioms Vesper.Metatheory.Labels.lookup_mid_lt
#print axioms Vesper.Metatheory.Labels.lookup_mid_eq
#print axioms Vesper.Metatheory.Labels.lookup_mid_gt
#print axioms Vesper.Metatheory.Labels.weaken_append
#print axioms Vesper.Metatheory.Labels.weaken_closed
#print axioms Vesper.Metatheory.Labels.weaken_sig
#print axioms Vesper.Metatheory.Labels.weaken_row
#print axioms Vesper.Metatheory.Labels.value_row
#print axioms Vesper.Metatheory.Labels.subst_ty_gen
#print axioms Vesper.Metatheory.Labels.subst_ty
#print axioms Vesper.Metatheory.Labels.decompose
#print axioms Vesper.Metatheory.Labels.perform_handled
#print axioms Vesper.Metatheory.Labels.step_head
#print axioms Vesper.Metatheory.Labels.step_wrap
#print axioms Vesper.Metatheory.Labels.step_in
#print axioms Vesper.Metatheory.Labels.steps_trans
#print axioms Vesper.Metatheory.Labels.steps_one
#print axioms Vesper.Metatheory.Labels.canon_arrow
#print axioms Vesper.Metatheory.Labels.canon_cap
#print axioms Vesper.Metatheory.Labels.head_pres
#print axioms Vesper.Metatheory.Labels.head_pres_exact
#print axioms Vesper.Metatheory.Labels.preservation_exact
#print axioms Vesper.Metatheory.Labels.frame_signature
#print axioms Vesper.Metatheory.Labels.preservation
#print axioms Vesper.Metatheory.Labels.preservation_steps
#print axioms Vesper.Metatheory.Labels.progress_gen
#print axioms Vesper.Metatheory.Labels.progress
#print axioms Vesper.Metatheory.Labels.progress_pure
#print axioms Vesper.Metatheory.Labels.type_safety
#print axioms Vesper.Metatheory.Labels.reachable_perform_handled
#print axioms Vesper.Metatheory.Labels.no_unhandled_effect
#print axioms Vesper.Metatheory.Labels.gen_label_fresh
#print axioms Vesper.Metatheory.Labels.reachable_allocation_non_aliasing
#print axioms Vesper.Metatheory.Labels.frame_allocated
#print axioms Vesper.Metatheory.Labels.lt_rowBound
#print axioms Vesper.Metatheory.Labels.capability_escape_rejected
#print axioms Vesper.Metatheory.Labels.performing_closure_escape_rejected
#print axioms Vesper.Metatheory.Labels.lexicalProgram_typed
#print axioms Vesper.Metatheory.Labels.lexicalProgram_reaches_perform
#print axioms Vesper.Metatheory.Labels.lexical_dispatch
#print axioms Vesper.Metatheory.Labels.lexicalProgram_runs
#print axioms Vesper.Metatheory.Labels.collapse_performPoint
#print axioms Vesper.Metatheory.Labels.global_label_misroutes
#print axioms Vesper.Metatheory.Labels.generative_differs_from_global
#print axioms Vesper.Metatheory.Labels.lexicalProgram_safe
