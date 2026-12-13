import MetatheoryOpen

/-!
Constructive static guard-order witnesses for `MetatheoryUnified` and
`MetatheoryOpen`.

Rather than assuming an existential `GuardTyping.Certified` witness or
restricting generative handler templates to terminating runs, this module
formalizes the production compiler's lexical LIFO stack-discipline invariants
(`StaticWitness`, `StaticFlow`) and proves:

1. Every static witness constructively yields a `GuardTyping.Certified` control
   graph (including cyclic/non-terminating control graphs and branch joins).
2. On closed effect rows, a static witness directly discharges `OrderSafe`
   and `GuardTyping.Checked` (hence `checked_progress` and `checked_safe`).
3. For any generative `Template` or `ContextualTemplate` whose specialization
   satisfies `StaticWitness` uniformly for all fresh labels `label ≥ firstLabel`,
   `EntryTyped.pending` and `EntryTyped.contextual` hold directly without
   requiring a terminating installation trace.
-/
namespace Vesper.MetatheoryOpen.StaticGuard

open Vesper.Metatheory.Polymorphism Vesper.OperationalGhostBridge
open Vesper.UnifiedTypeTheory
open Vesper.MetatheoryUnified Vesper.MetatheoryUnified.HandlerEntry

/-- A static LIFO stack transition mirroring `packages/vesper-check-diagnostics/src/modal_state.ves`
(`Flow.stack` bind/release discipline) lifted to a single operational `Head` step. -/
inductive StaticStep (Sig : Nat → EffSig) (modes : GuardModes)
    (inv : GuardTyping.Graph) (expression : Expr) (counter : Nat) (guards : List GuardId) : Prop where
  | mk (context : EC) (redex : Expr) (witness : RCtx) (action : Act) (result : Expr)
      (unused : RCtx) (next : Nat) (output : List GuardId)
      (eq_expr : expression = plug context redex)
      (head : Head Sig redex witness counter action result unused next)
      (stack_ok : Vesper.OrderedContexts.check guards (guardEvents modes [action]) = some output)
      (target_in : inv (plug context result) next output) :
      StaticStep Sig modes inv expression counter guards

/-- A static guard-order witness is a predicate `inv` over `(Expr, Nat, List GuardId)`
(corresponding to the compiler's finite control-flow points paired with their
lexical LIFO guard stacks) that is locally closed under values, aborts, and
checked `StaticStep` transitions. -/
structure StaticWitness (Sig : Nat → EffSig) (modes : GuardModes) where
  inv : GuardTyping.Graph
  closed : ∀ e n guards, inv e n guards →
    IsVal e ∨ e = .abort ∨ StaticStep Sig modes inv e n guards

/-- Every `StaticWitness` satisfies `GuardTyping.Closed`. -/
theorem StaticWitness.is_closed (w : StaticWitness Sig modes) :
    GuardTyping.Closed Sig modes w.inv := by
  intro e n guards hmem
  rcases w.closed e n guards hmem with hval | habort | hstep
  · exact .value hval
  · subst habort
    exact .abort
  · rcases hstep with ⟨ctx, redex, wit, act, res, unused, next, out, rfl, hhead, hok, htarget⟩
    exact .focus ctx hhead hok htarget

/-- Any vertex accepted by a `StaticWitness` is constructively `GuardTyping.Certified`. -/
theorem StaticWitness.certified (w : StaticWitness Sig modes)
    (hmem : w.inv e n guards) :
    GuardTyping.Certified Sig modes e n guards :=
  ⟨w.inv, w.is_closed, hmem⟩

/-- Compositional union of two static witnesses (modeling branch joins and
control-flow merges in `modal_branches.ves` / `modal_control.ves`). -/
def StaticWitness.union (w₁ w₂ : StaticWitness Sig modes) : StaticWitness Sig modes where
  inv e n guards := w₁.inv e n guards ∨ w₂.inv e n guards
  closed := by
    intro e n guards hmem
    rcases hmem with h₁ | h₂
    · rcases w₁.closed e n guards h₁ with hval | habort | hstep
      · exact .inl hval
      · exact .inr (.inl habort)
      · rcases hstep with ⟨ctx, redex, wit, act, res, unused, next, out, eqe, hhead, hok, htarget⟩
        exact .inr (.inr ⟨ctx, redex, wit, act, res, unused, next, out, eqe, hhead, hok, .inl htarget⟩)
    · rcases w₂.closed e n guards h₂ with hval | habort | hstep
      · exact .inl hval
      · exact .inr (.inl habort)
      · rcases hstep with ⟨ctx, redex, wit, act, res, unused, next, out, eqe, hhead, hok, htarget⟩
        exact .inr (.inr ⟨ctx, redex, wit, act, res, unused, next, out, eqe, hhead, hok, .inr htarget⟩)

/-- A static witness combined with `WellTyped` and `GuardsLive` yields
`GuardTyping.Checked`, discharging the existential `Certified` premise. -/
theorem StaticWitness.checked (w : StaticWitness Sig modes)
    {state : Configuration}
    (wt : WellTyped Sig state.annotated ty mode row)
    (live : GuardsLive modes state)
    (hmem : w.inv state.annotated.runtime.e state.annotated.runtime.next state.guards) :
    GuardTyping.Checked Sig modes state ty mode row :=
  ⟨wt, live, w.certified hmem⟩

/-- On closed effect rows, a static witness directly discharges `OrderSafe`. -/
theorem StaticWitness.order_safe (w : StaticWitness Sig modes)
    {state : Configuration}
    (wt : WellTyped Sig state.annotated ty mode row)
    (closed : ∀ label, Label.user label ∉ row)
    (hmem : w.inv state.annotated.runtime.e state.annotated.runtime.next state.guards) :
    OrderSafe Sig modes state.annotated.runtime state.guards :=
  (GuardTyping.certified_iff_order_safe wt closed).mp (w.certified hmem)

/-- A uniform static guard-order certificate for a general generative handler
`Template`: for every fresh label `label ≥ template.firstLabel`, the specialized
expression is accepted by a `StaticWitness` starting from the empty guard stack. -/
structure TemplateStaticSafe (Sig : Nat → EffSig) (modes : GuardModes)
    (template : Template Sig ty mode row) : Prop where
  witness : ∀ label, template.firstLabel ≤ label →
    ∃ w : StaticWitness Sig modes, w.inv (template.specialize label) 0 []

/-- General generative handler installation without requiring termination:
a `TemplateStaticSafe` witness directly discharges `EntryTyped.pending` on
closed effect rows. -/
theorem template_static_entry_typed
    (template : Template Sig ty mode row)
    (supply : Supply)
    (ghosts : List CheckedGhost)
    (bound : template.firstLabel ≤ supply.next)
    (closed : ∀ label, Label.user label ∉ row)
    (safe : TemplateStaticSafe Sig modes template) :
    EntryTyped Sig modes ty mode row (.pending template supply ghosts) := by
  rcases safe.witness supply.next bound with ⟨w, hmem⟩
  have wt : WellTyped Sig (initialState template supply ghosts).annotated ty mode row :=
    (install_is_typed template supply bound ghosts).1
  have hord : OrderSafe Sig modes (initialState template supply ghosts).annotated.runtime [] :=
    w.order_safe (state := initialState template supply ghosts) wt closed hmem
  exact .pending bound hord

/-- A uniform static guard-order certificate for a `ContextualTemplate`: for
every fresh label `label ≥ site.template.firstLabel`, the plugged expression
is accepted by a `StaticWitness` at `(site.counter, site.guards)`. -/
structure ContextualTemplateStaticSafe (Sig : Nat → EffSig) (modes : GuardModes)
    (site : ContextualTemplate Sig ty mode row) : Prop where
  witness : ∀ label, site.template.firstLabel ≤ label →
    ∃ w : StaticWitness Sig modes,
      w.inv (plug site.context (site.template.specialize label)) site.counter site.guards

/-- General contextual generative handler installation without requiring
termination: `ContextualTemplateStaticSafe` directly discharges
`EntryTyped.contextual` on closed effect rows. -/
theorem contextual_template_static_entry_typed
    (site : ContextualTemplate Sig ty mode row)
    (supply : Supply)
    (bound : site.template.firstLabel ≤ supply.next)
    (allocated : AllocatedContext supply.allocated site.context)
    (fresh : Fresh site.live site.counter)
    (guards : GuardsLive modes (contextualState site supply))
    (closed : ∀ label, Label.user label ∉ row)
    (safe : ContextualTemplateStaticSafe Sig modes site) :
    EntryTyped Sig modes ty mode row (.contextual site supply) := by
  rcases safe.witness supply.next bound with ⟨w, hmem⟩
  have wt : WellTyped Sig (contextualState site supply).annotated ty mode row :=
    ⟨site.checked.plug_typed (site.template.checked _ bound), fresh⟩
  have hord : OrderSafe Sig modes (contextualState site supply).annotated.runtime site.guards :=
    w.order_safe (state := contextualState site supply) wt closed hmem
  exact .contextual bound allocated fresh hord guards

/-- Direct progress for statically certified generative handler templates. -/
theorem template_static_progress
    (template : Template Sig ty mode row)
    (supply : Supply)
    (ghosts : List CheckedGhost)
    (bound : template.firstLabel ≤ supply.next) :
    ∃ action after,
      EntryStep Sig instrument modes ty mode row (.pending template supply ghosts) action after :=
  ⟨none, _, .install bound⟩

end Vesper.MetatheoryOpen.StaticGuard
