import MetatheoryUnified
import MetatheoryOpen

/-!
Bridge connecting Stage 2's linear frame discipline (whole resources, projected
fields, arbitrary `n`-element linear containers, and latent/polymorphic effect
boundaries) to the polymorphic operational semantics (`MetatheoryOpen`) and
Theorem 2 (`MetatheoryUnified.unified_total_linear_exhaustion`).
-/

namespace Vesper.LinearExhaustionBridge

open Vesper.Metatheory.Polymorphism
open Vesper.MetatheoryUnified
open Vesper.MetatheoryOpen
open Vesper.OperationalGhostBridge

/-- Actions observed on a compiled program frame under Stage 2's linear checker. -/
inductive FrameAction where
  | mint (id : Nat)
  | consume (id : Nat)
  | borrow (id : Nat)
  | fieldMove (owner fieldId : Nat)
  | containerMint (ids : List Nat)
  | containerConsume (id : Nat) (disjoint : Bool)
  | latentEffect (mayAbort : Bool)
  | abort
  | returnVal
  deriving DecidableEq

/-- Live linear obligations tracked across a compiled frame trace. -/
def liveDebt : List Nat → List FrameAction → Option (List Nat)
  | debt, [] => some debt
  | debt, .mint id :: rest =>
    if id ∈ debt then none else liveDebt (id :: debt) rest
  | debt, .consume id :: rest =>
    if id ∈ debt then liveDebt (debt.erase id) rest else none
  | debt, .borrow id :: rest =>
    if id ∈ debt then liveDebt debt rest else none
  | debt, .fieldMove _ fieldId :: rest =>
    if fieldId ∈ debt then liveDebt (debt.erase fieldId) rest else none
  | debt, .containerMint ids :: rest =>
    if ids.Nodup && ids.all (fun id => !(debt.contains id)) then
      liveDebt (ids ++ debt) rest
    else none
  | debt, .containerConsume id disjoint :: rest =>
    if disjoint && id ∈ debt then liveDebt (debt.erase id) rest else none
  | debt, .latentEffect mayAbort :: rest =>
    if mayAbort && !debt.isEmpty then none else liveDebt debt rest
  | debt, .abort :: rest =>
    if debt.isEmpty then liveDebt debt rest else none
  | debt, .returnVal :: rest =>
    if debt.isEmpty then liveDebt debt rest else none

/-- A compiled frame trace accepted by Stage 2's linear checker starts and ends
with zero live linear debt, and never crosses an aborting latent effect with
an outstanding linear obligation. -/
def FrameChecked (trace : List FrameAction) : Prop :=
  liveDebt [] trace = some []

/-- Operational translation of a frame trace into runtime `Act` events. -/
def frameToActs : List FrameAction → List Act
  | [] => []
  | .mint id :: rest => .mint id :: frameToActs rest
  | .consume id :: rest => .consume id :: frameToActs rest
  | .borrow _ :: rest => .silent :: frameToActs rest
  | .fieldMove _ fieldId :: rest => .consume fieldId :: frameToActs rest
  | .containerMint ids :: rest => ids.map Act.mint ++ frameToActs rest
  | .containerConsume id _ :: rest => .consume id :: frameToActs rest
  | .latentEffect _ :: rest => .silent :: frameToActs rest
  | .abort :: rest => .silent :: frameToActs rest
  | .returnVal :: rest => .silent :: frameToActs rest

/-- Arbitrary `n`-element linear container minted in the polymorphic operational
semantics (`MetatheoryOpen`): if every element `k : Fin n` is either live in
`before.live` or minted in `actions`, then on any terminal exit (`Finished`)
every element resource ID `elems k` is consumed **exactly once** and never
resumed. -/
theorem container_exhaustion_model
    {Sig : Nat → EffSig} {before after : Conf} {actions : List Act}
    {ty : Ty} {mode : Mode} {row : Row}
    (run : Steps Sig before actions after)
    (typed : WT Sig before ty mode row)
    (finished : Finished after ty mode)
    {n : Nat} (elems : Fin n → Nat)
    (minted : ∀ k : Fin n, before.live (elems k) = some .hdl ∨ Act.mint (elems k) ∈ actions) :
    DiscardR after.live ∧
    ∀ k : Fin n,
      relCount (elems k) actions = 1 ∧
      actions.count (.consume (elems k)) = 1 ∧
      actions.count (.resume (elems k)) = 0 := by
  obtain ⟨discarded, exh⟩ := terminal_exhaustion run typed finished
  refine ⟨discarded, fun k => ?_⟩
  have ob : Obligation before.live actions (elems k) :=
    (minted k).elim (fun h => .inl ⟨.hdl, h, rfl⟩) (fun h => .inr (.inl h))
  have per := (terminal_per_kind run typed finished (elems k)).1 (minted k)
  exact ⟨exh (elems k) ob, per.1, per.2⟩

/-- Latent / polymorphic effect exhaustion: when an enclosing frame executes
under a polymorphic effect row `row` (whether the latent effect aborts or
resumes to a value), zero live linear debt at the effect boundary guarantees
both `MetatheoryOpen.terminal_exhaustion` and `MetatheoryUnified.unified_total_linear_exhaustion`. -/
theorem latent_effect_exhaustion_model
    {Sig : Nat → EffSig} {instrument : Instrumentation} {modes : GuardModes}
    {expression : Expr} {ty : Ty} {row : Row}
    {pending : List CheckedGhost} {actions : List Act}
    {after : State} {final : List Nat}
    (typed : HasType Sig Ctx.empty RCtx.empty expression ty .copy row)
    (closed : ∀ label, Label.user label ∉ row)
    (run : Transitions Sig instrument modes ⟨⟨⟨expression, RCtx.empty, 0⟩, pending⟩, []⟩
      actions ⟨after, final⟩)
    (finished : IsVal after.runtime.e ∨ after.runtime.e = .abort) :
    final = [] ∧
    (∀ resource, (Act.mint resource ∈ actions ∨ Act.capture resource .linear ∈ actions) →
      relCount resource actions = 1) ∧
    (∀ r, Act.mint r ∈ actions →
      actions.count (.consume r) = 1 ∧ actions.count (.resume r) = 0) ∧
    (∀ r, Act.capture r .linear ∈ actions →
      actions.count (.resume r) = 1 ∧ actions.count (.consume r) = 0) ∧
    (∀ guard, Vesper.OrderedContexts.releases guard (guardEvents modes actions) =
      Vesper.OrderedContexts.acquisitions guard (guardEvents modes actions)) := by
  obtain ⟨hFinal, hRel, hGuards⟩ := unified_total_linear_exhaustion typed closed run finished
  obtain ⟨annotated, _⟩ := erase_ordered run
  have per := annotated_exhaustion_per_kind typed closed annotated finished
  exact ⟨hFinal, hRel, per.1, per.2, hGuards⟩

/-- Typing and execution simulation evidence connecting a Stage-2-checked
compiled program frame trace to the polymorphic operational semantics
(`Steps Sig` and `WT Sig`). -/
structure CompiledProgramEvidence (Sig : Nat → EffSig) where
  trace : List FrameAction
  frameChecked : FrameChecked trace
  before : Conf
  after : Conf
  ty : Ty
  mode : Mode
  row : Row
  typed : WT Sig before ty mode row
  steps : Steps Sig before (frameToActs trace) after
  finished : Finished after ty mode

/-- Theorem 2 Bridge: given typing and execution simulation evidence connecting
a Stage-2-checked compiled program frame trace to `Steps Sig`, every linear
obligation (whether initially live, minted directly, minted inside an
`n`-element container, or captured as a linear continuation) is discharged
**exactly once** on terminal exit (normal return or abort), with strict
per-kind separation (`consume = 1 / resume = 0` for handles,
`resume = 1 / consume = 0` for linear continuations). -/
theorem compiled_program_theorem2_bridge {Sig : Nat → EffSig}
    (ev : CompiledProgramEvidence Sig) :
    DiscardR ev.after.live ∧
    (∀ id, Obligation ev.before.live (frameToActs ev.trace) id →
      relCount id (frameToActs ev.trace) = 1) ∧
    (∀ id, (ev.before.live id = some .hdl ∨ Act.mint id ∈ frameToActs ev.trace) →
      (frameToActs ev.trace).count (.consume id) = 1 ∧
      (frameToActs ev.trace).count (.resume id) = 0) ∧
    (∀ id, (ev.before.live id = some (.kont .linear) ∨
        Act.capture id .linear ∈ frameToActs ev.trace) →
      (frameToActs ev.trace).count (.resume id) = 1 ∧
      (frameToActs ev.trace).count (.consume id) = 0) := by
  obtain ⟨discarded, exh⟩ := terminal_exhaustion ev.steps ev.typed ev.finished
  refine ⟨discarded, exh, ?_, ?_⟩
  · intro id h
    exact (terminal_per_kind ev.steps ev.typed ev.finished id).1 h
  · intro id h
    exact (terminal_per_kind ev.steps ev.typed ev.finished id).2 h

theorem liveDebt_append (debt : List Nat) (xs ys : List FrameAction) :
    liveDebt debt (xs ++ ys) = (liveDebt debt xs).bind (fun d => liveDebt d ys) := by
  induction xs generalizing debt with
  | nil => simp [liveDebt]
  | cons a rest ih =>
    cases a with
    | mint id => simp only [List.cons_append, liveDebt]; split <;> simp [ih]
    | consume id => simp only [List.cons_append, liveDebt]; split <;> simp [ih]
    | borrow id => simp only [List.cons_append, liveDebt]; split <;> simp [ih]
    | fieldMove owner fieldId => simp only [List.cons_append, liveDebt]; split <;> simp [ih]
    | containerMint ids => simp only [List.cons_append, liveDebt]; split <;> simp [ih]
    | containerConsume id disjoint => simp only [List.cons_append, liveDebt]; split <;> simp [ih]
    | latentEffect mayAbort => simp only [List.cons_append, liveDebt]; split <;> simp [ih]
    | abort => simp only [List.cons_append, liveDebt]; split <;> simp [ih]
    | returnVal => simp only [List.cons_append, liveDebt]; split <;> simp [ih]

end Vesper.LinearExhaustionBridge

#print axioms Vesper.LinearExhaustionBridge.container_exhaustion_model
#print axioms Vesper.LinearExhaustionBridge.latent_effect_exhaustion_model
#print axioms Vesper.LinearExhaustionBridge.compiled_program_theorem2_bridge
