import ClockQuotientSafety
import HandlerGrades
import Metatheory.Labels
import OperationalGhostBridge
import OrderedContexts
import PlacePolymorphismBridge
import ResourceGrades

/-!
The shared runtime boundary for typed places and erased ghost steps. A place
exchange enters the polymorphic machine as a swap in its evaluation context,
where ghost annotations and subsequent handler steps use the same runtime
configuration and resource store.
-/
namespace Vesper.MetatheoryUnified

open Vesper.Metatheory.Polymorphism Vesper.OperationalGhostBridge
open Vesper.PlacePolymorphismBridge
open Vesper.UnifiedTypeTheory (GuardId ModeVec UsageMode Portability Contention OrderAxis)

namespace LexicalRows

open Vesper.Metatheory.Labels (LCtx)

def concrete (labels : List Nat) : Row := labels.map Label.user

def Allocated (context : LCtx) (labels : List Nat) : Prop :=
  ∀ label ∈ labels, ∃ signature, context label = some signature

private theorem concrete_closed (labels : List Nat) : RowClosed (concrete labels) := by
  intro variableIndex included
  obtain ⟨_, _, impossible⟩ := List.mem_map.mp included
  cases impossible

private theorem fresh_lacks {context : LCtx} {next : Nat} {labels : List Nat}
    (fresh : context.Fresh next) (allocated : Allocated context labels) :
    Avoids (concrete labels) [next] := by
  intro label singleton included
  have same : label = next := by simpa using singleton
  subst label
  obtain ⟨existing, member, equal⟩ := List.mem_map.mp included
  have same := Label.user.inj equal
  obtain ⟨signature, live⟩ := allocated next (same ▸ member)
  rw [fresh next (Nat.le_refl _)] at live
  cases live

private theorem lacks_after_steps
    (fresh : LCtx.Fresh initial counter) (allocated : Allocated initial labels)
    (typed : Vesper.Metatheory.Labels.HasType initial [] source sourceType sourceEffects)
    (run : Vesper.Metatheory.Labels.Steps source counter after next) :
    Avoids (concrete labels) [next] := by
  obtain ⟨context, extension, fresh, _⟩ := Vesper.Metatheory.Labels.preservation_steps fresh typed run
  have retained : Allocated context labels := by
    intro label member
    obtain ⟨signature, live⟩ := allocated label member
    exact ⟨signature, extension label signature live⟩
  exact fresh_lacks fresh retained

/-- Earlier allocated capabilities remain live across lexical reductions.
Their concrete row can instantiate a polymorphic value that excludes the
next handler label. -/
theorem instantiate_after_lexical_steps
    (fresh : LCtx.Fresh initial counter) (allocated : Allocated initial labels)
    (typed : Vesper.Metatheory.Labels.HasType initial [] source sourceType sourceEffects)
    (run : Vesper.Metatheory.Labels.Steps source counter after next)
    (atom : IsAtom value)
    (polymorphic : HasType Sig Γ R value (.rall [next] result) mode effects) :
    HasType Sig Γ R (.rapp value (concrete labels))
      (result.inst (openθ (concrete labels))) mode effects := by
  exact .rapp atom polymorphic (concrete_closed labels) (lacks_after_steps fresh allocated typed run)

/-- Specializing a closed row abstraction after lexical allocation erases the
row application in one step, preserving the typed value and its resource store. -/
theorem reduce_instantiation_after_lexical_steps
    (fresh : LCtx.Fresh initial counter) (allocated : Allocated initial labels)
    (typed : Vesper.Metatheory.Labels.HasType initial [] source sourceType sourceEffects)
    (run : Vesper.Metatheory.Labels.Steps source counter after next)
    (valueForm : IsVal value)
    (polymorphic : HasType Sig Ctx.empty R (.rlam value) (.rall [next] result) mode effects)
    (live : RCtx) (resourceCounter : Nat) :
    Head Sig (.rapp (.rlam value) (concrete labels)) live resourceCounter
      .silent value live resourceCounter ∧
    HasType Sig Ctx.empty R value (result.inst (openθ (concrete labels))) mode effects :=
  ⟨.rapp valueForm, rapp_inst polymorphic (lacks_after_steps fresh allocated typed run)⟩

end LexicalRows

/-- The outer typing environment declares the four axes for guard owners.
The ordinary resource store still accounts for each mint and consume. -/
structure GuardModes where
  lookup : GuardId → Option ModeVec
  orderedLinear : ∀ id mode, lookup id = some mode → mode.ord = .lifo → mode.usage = .linear

def orderedGuard (modes : GuardModes) (id : GuardId) : Bool :=
  (modes.lookup id).any (·.ord == .lifo)

theorem orderedGuard_has_linear_mode {id : GuardId} (marked : orderedGuard modes id = true) :
    ∃ mode, modes.lookup id = some mode ∧ mode.ord = .lifo ∧ mode.usage = .linear := by
  cases found : modes.lookup id with
  | none => simp [orderedGuard, found] at marked
  | some mode =>
    have ordered : mode.ord = .lifo := by simpa [orderedGuard, found] using marked
    exact ⟨mode, rfl, ordered, modes.orderedLinear id mode found ordered⟩

private def upperBy (rank : Axis → Nat) (first second : Axis) : Axis :=
  if rank first ≤ rank second then second else first

private theorem upperBy_rank (rank : Axis → Nat) (first second : Axis) :
    rank (upperBy rank first second) = max (rank first) (rank second) := by
  unfold upperBy
  split <;> omega

def modalJoin (first second : ModeVec) : ModeVec where
  usage := upperBy UsageMode.rank first.usage second.usage
  port := upperBy Portability.rank first.port second.port
  cont := upperBy Contention.rank first.cont second.cont
  ord := upperBy OrderAxis.rank first.ord second.ord

theorem modalJoin_bounds (first second : ModeVec) :
    ModeVec.Le first (modalJoin first second) ∧ ModeVec.Le second (modalJoin first second) := by
  simp only [ModeVec.Le, modalJoin, upperBy_rank]
  exact ⟨⟨Nat.le_max_left .., Nat.le_max_left .., Nat.le_max_left .., Nat.le_max_left ..⟩,
    ⟨Nat.le_max_right .., Nat.le_max_right .., Nat.le_max_right .., Nat.le_max_right ..⟩⟩

def coreUsage : UsageMode → Mode
  | .copy => .copy
  | .affine => .affine
  | .linear => .linear

private theorem coreUsage_join (first second : UsageMode) :
    coreUsage (upperBy UsageMode.rank first second) = Mode.join (coreUsage first) (coreUsage second) := by
  cases first <;> cases second <;> rfl

structure ModalField where
  ty : Ty
  intrinsic : ModeVec
  floor : ModeVec
  kindMatches : coreUsage intrinsic.usage = ty.kind
  wellFormed : ModeVec.Le intrinsic floor

def modalPairType (declared : ModeVec) (left right : ModalField) : Ty :=
  .pair (coreUsage declared.usage)
    left.ty (coreUsage left.floor.usage) right.ty (coreUsage right.floor.usage)

def modalPairKind (declared : ModeVec) (left right : ModalField) : ModeVec :=
  modalJoin declared (modalJoin left.floor right.floor)

theorem modalPair_usage (declared : ModeVec) (left right : ModalField) :
    (modalPairType declared left right).kind = coreUsage (modalPairKind declared left right).usage := by
  simp only [modalPairType, modalPairKind, Ty.kind, modalJoin, coreUsage_join]

theorem modalPair_preserves_field_floors (declared : ModeVec) (left right : ModalField) :
    ModeVec.Le left.intrinsic (modalPairKind declared left right) ∧
      ModeVec.Le right.intrinsic (modalPairKind declared left right) := by
  have floors := modalJoin_bounds left.floor right.floor
  have aggregate := (modalJoin_bounds declared (modalJoin left.floor right.floor)).2
  exact ⟨Vesper.UnifiedTypeTheory.modevec_le_trans left.wellFormed
      (Vesper.UnifiedTypeTheory.modevec_le_trans floors.1 aggregate),
    Vesper.UnifiedTypeTheory.modevec_le_trans right.wellFormed
      (Vesper.UnifiedTypeTheory.modevec_le_trans floors.2 aggregate)⟩

/-- Every alternative contributes its fields, even when another variant
    happens to be live at the use site. -/
def aggregateMode (declared : ModeVec) (variants : List (List ModalField)) : ModeVec :=
  variants.flatten.foldl (fun mode field => modalJoin mode field.floor) declared

theorem join_le_iff (x y limit : ModeVec) :
    ModeVec.Le (modalJoin x y) limit ↔ ModeVec.Le x limit ∧ ModeVec.Le y limit := by
  simp only [ModeVec.Le, modalJoin, upperBy_rank, Nat.max_le]
  grind

theorem aggregate_le_iff (declared limit : ModeVec) (variants : List (List ModalField)) :
    ModeVec.Le (aggregateMode declared variants) limit ↔
    ModeVec.Le declared limit ∧ ∀ row ∈ variants, ∀ field ∈ row, ModeVec.Le field.floor limit := by
  have fold (fields : List ModalField) (start : ModeVec) :
      ModeVec.Le (fields.foldl (fun mode field => modalJoin mode field.floor) start) limit ↔
      ModeVec.Le start limit ∧ ∀ f ∈ fields, ModeVec.Le f.floor limit := by
    induction fields generalizing start with
    | nil => simp
    | cons f rest ih =>
      rw [List.foldl_cons, ih, join_le_iff]
      simp only [List.forall_mem_cons, and_assoc]
  rw [aggregateMode, fold]
  simp only [List.mem_flatten]
  grind

/-- Model of dependency edges from an aggregate or alias to a component.
    Cycles are allowed. Only a stable solution may be used for admission. -/
inductive Depends (edge : Nat → Nat → Prop) : Nat → Nat → Prop where
  | direct {a b} : edge a b → Depends edge a b
  | via {a b c} : edge a b → Depends edge b c → Depends edge a c

theorem inherited_restrictions {edge : Nat → Nat → Prop} {a b : Nat}
    (modes : Nat → ModeVec)
    (stable : ∀ i j, edge i j → ModeVec.Le (modes j) (modes i))
    (path : Depends edge a b) : ModeVec.Le (modes b) (modes a) := by
  induction path with
  | direct h => exact stable _ _ h
  | via h _ ih => exact Vesper.UnifiedTypeTheory.modevec_le_trans ih (stable _ _ h)

theorem ordered_dependency_rejected {edge : Nat → Nat → Prop} {a b : Nat}
    (modes : Nat → ModeVec)
    (stable : ∀ i j, edge i j → ModeVec.Le (modes j) (modes i))
    (path : Depends edge a b) (ordered : (modes b).ord = .lifo) :
    (modes a).ord ≠ .unordered := by
  have bound := (inherited_restrictions modes stable path).2.2.2
  intro unordered
  simp [ordered, unordered] at bound

private theorem coreUsage_rank (usage : UsageMode) :
    (coreUsage usage).rank = usage.rank := by
  cases usage <;> rfl

private theorem ModalField.core_floor (field : ModalField) :
    Mode.Le field.ty.kind (coreUsage field.floor.usage) := by
  rw [← field.kindMatches]
  simpa only [Mode.Le, coreUsage_rank] using field.wellFormed.1

theorem typed_modal_pair (declared demand : ModeVec) (left right : ModalField)
    (leftAtom : IsAtom a) (rightAtom : IsAtom b)
    (environment : Split Γ Γ₁ Γ₂) (resources : SplitR R R₁ R₂)
    (leftTyped : HasType Sig Γ₁ R₁ a left.ty ma row)
    (rightTyped : HasType Sig Γ₂ R₂ b right.ty mb row)
    (admitted : ModeVec.Le (modalPairKind declared left right) demand) :
    HasType Sig Γ R (.pair a b) (modalPairType declared left right) (coreUsage demand.usage) row := by
  refine .pair leftAtom rightAtom environment resources leftTyped rightTyped
    left.core_floor right.core_floor ?_
  change Mode.Le (modalPairType declared left right).kind (coreUsage demand.usage)
  rw [modalPair_usage]
  simpa only [Mode.Le, coreUsage_rank] using admitted.1

theorem modal_field_rejects_copy_handle (field : ModalField) (handle : field.ty = .hdl) :
    field.floor.usage ≠ .copy := by
  intro copy
  have bound := field.core_floor
  rw [handle, copy] at bound
  exact (by decide : ¬ Mode.Le .linear .copy) bound

def guardEvent (modes : GuardModes) : Act → Option Vesper.OrderedContexts.Event
  | .mint id => if orderedGuard modes id then some (.acquire id) else none
  | .consume id => if orderedGuard modes id then some (.release id) else none
  | _ => none

def guardEvents (modes : GuardModes) (actions : List Act) : List Vesper.OrderedContexts.Event :=
  actions.filterMap (guardEvent modes)

private theorem guardEvents_append (modes : GuardModes) (first second : List Act) :
    guardEvents modes (first ++ second) = guardEvents modes first ++ guardEvents modes second :=
  List.filterMap_append

structure Configuration where
  annotated : State
  guards : List GuardId

def GuardsLive (modes : GuardModes) (state : Configuration) : Prop :=
  state.guards.Nodup ∧
    ∀ id ∈ state.guards, orderedGuard modes id = true ∧
      state.annotated.runtime.live id = some .hdl

private theorem head_retains_handle {id : Nat}
    (step : Head Sig e live next action e' live' next') (fresh : Fresh live next)
    (owner : live id = some .hdl) (other : action ≠ .consume id) :
    live' id = some .hdl := by
  cases step <;> try exact owner
  all_goals
    simp only [Fresh] at fresh
    simp only [RCtx.set]
    split
    · next same => subst id; first | rfl | contradiction | simp_all
    · exact owner

private theorem step_retains_handle {id : Nat} (step : Step Sig before action after)
    (fresh : Fresh before.live before.next) (owner : before.live id = some .hdl)
    (other : action ≠ .consume id) : after.live id = some .hdl := by
  cases step with
  | ctx _ head => exact head_retains_handle head fresh owner other

private theorem step_mints_handle {id : Nat} (step : Step Sig before (.mint id) after) :
    after.live id = some .hdl := by
  cases step with
  | ctx _ head => cases head; simp [RCtx.set]

/-- A guard update and the runtime action that minted or consumed its owner
are atomic. An erased ghost step cannot alter the guard stack. -/
inductive Transition (Sig : Nat → EffSig) (instrument : Instrumentation) (modes : GuardModes) :
    Configuration → Option Act → Configuration → Prop where
  | ghost : AnnotatedStep Sig instrument before none after →
      Transition Sig instrument modes ⟨before, guards⟩ none ⟨after, guards⟩
  | runtime : AnnotatedStep Sig instrument before (some action) after →
      Vesper.OrderedContexts.Typed guards (guardEvents modes [action]) next →
      Transition Sig instrument modes ⟨before, guards⟩ (some action) ⟨after, next⟩

private theorem unmarked_retains_guards
    (step : Step Sig before action after) (fresh : Fresh before.live before.next)
    (unmarked : guardEvent modes action = none)
    (live : GuardsLive modes ⟨⟨before, pending⟩, stack⟩) :
    GuardsLive modes ⟨⟨after, pending'⟩, stack⟩ := by
  refine ⟨live.1, ?_⟩
  intro id member
  obtain ⟨ordered, owner⟩ := live.2 id member
  refine ⟨ordered, step_retains_handle step fresh owner ?_⟩
  intro consumed
  rw [consumed, guardEvent, ite_eq_left ordered] at unmarked
  contradiction

private theorem marked_acquire {id : GuardId}
    (marked : guardEvent modes action = some (.acquire id)) :
    action = .mint id ∧ orderedGuard modes id = true := by
  cases action <;> simp [guardEvent] at marked
  exact ⟨congrArg Act.mint marked.2, marked.2 ▸ marked.1⟩

private theorem marked_release {id : GuardId}
    (marked : guardEvent modes action = some (.release id)) : action = .consume id := by
  cases action <;> simp [guardEvent] at marked
  all_goals simp_all

theorem keeps_live_guards (step : Transition Sig instrument modes before action after)
    (fresh : Fresh before.annotated.runtime.live before.annotated.runtime.next)
    (live : GuardsLive modes before) : GuardsLive modes after := by
  cases step with
  | ghost step =>
    have same := (ghost_step_keeps_runtime step).1
    exact ⟨live.1, fun id member => by simpa only [same] using live.2 id member⟩
  | @runtime before action after stack next step ordered =>
    have run := runtime_step_erases step
    cases event : guardEvent modes action with
    | none =>
      simp [guardEvents, event] at ordered
      cases ordered
      exact unmarked_retains_guards run fresh event live
    | some eventKind =>
      cases eventKind with
      | acquire id =>
        obtain ⟨minted, declared⟩ := marked_acquire event
        simp [guardEvents, event] at ordered
        cases ordered with
        | acquire unique rest =>
          cases rest
          refine ⟨List.nodup_cons.mpr ⟨unique, live.1⟩, ?_⟩
          intro guard member
          rcases List.mem_cons.mp member with same | earlier
          · subst guard
            exact ⟨declared, step_mints_handle (minted ▸ run)⟩
          · obtain ⟨tag, owner⟩ := live.2 guard earlier
            exact ⟨tag, step_retains_handle run fresh owner (by simp [minted])⟩
      | release id =>
        have consumed := marked_release event
        simp [guardEvents, event] at ordered
        cases ordered with
        | release rest =>
          cases rest
          obtain ⟨unique, tail⟩ := List.nodup_cons.mp live.1
          refine ⟨tail, ?_⟩
          intro guard member
          obtain ⟨tag, owner⟩ := live.2 guard (List.mem_cons_of_mem _ member)
          refine ⟨tag, step_retains_handle run fresh owner ?_⟩
          intro same
          have sameId := Act.consume.inj (consumed.symm.trans same)
          subst guard
          exact unique member

inductive Transitions (Sig : Nat → EffSig) (instrument : Instrumentation) (modes : GuardModes) :
    Configuration → List Act → Configuration → Prop where
  | refl (state) : Transitions Sig instrument modes state [] state
  | ghost : Transition Sig instrument modes before none mid →
      Transitions Sig instrument modes mid actions after →
      Transitions Sig instrument modes before actions after
  | runtime : Transition Sig instrument modes before (some action) mid →
      Transitions Sig instrument modes mid actions after →
      Transitions Sig instrument modes before (action :: actions) after

private theorem append_ordered (first : Vesper.OrderedContexts.Typed before leading mid)
    (second : Vesper.OrderedContexts.Typed mid suffix after) :
    Vesper.OrderedContexts.Typed before (leading ++ suffix) after := by
  induction first with
  | done => exact second
  | acquire fresh _ ih => exact .acquire fresh (ih second)
  | release _ ih => exact .release (ih second)

theorem erase_ordered (run : Transitions Sig instrument modes before actions after) :
    AnnotatedSteps Sig instrument before.annotated actions after.annotated ∧
      Vesper.OrderedContexts.Typed before.guards (guardEvents modes actions) after.guards := by
  induction run with
  | refl state => exact ⟨.refl _, .done _⟩
  | ghost step _ ih =>
    cases step with
    | ghost step => exact ⟨.ghost step ih.1, ih.2⟩
  | @runtime before action mid actions after step _ ih =>
    cases step with
    | runtime step guard =>
      refine ⟨.runtime step ih.1, ?_⟩
      rw [show action :: actions = [action] ++ actions from rfl, guardEvents_append]
      exact append_ordered guard ih.2

theorem lift_ordered (run : AnnotatedSteps Sig instrument before actions after)
    (guards : Vesper.OrderedContexts.Typed stack (guardEvents modes actions) final) :
    Transitions Sig instrument modes ⟨before, stack⟩ actions ⟨after, final⟩ := by
  induction run generalizing stack with
  | refl state =>
    have same : stack = final := by cases guards; rfl
    subst final
    exact .refl _
  | ghost step _ ih => exact .ghost (.ghost step) (ih guards)
  | @runtime before action mid actions after step _ ih =>
    have split : Vesper.OrderedContexts.Typed stack
        (guardEvents modes [action] ++ guardEvents modes actions) final := by
      rw [← guardEvents_append]
      exact guards
    obtain ⟨next, first, rest⟩ := Vesper.OrderedContexts.typed_prefix split
    exact .runtime (.runtime step first) (ih rest)

/-- Erasing annotations preserves and reflects precisely the traces that
follow the declared LIFO discipline. -/
theorem unified_ghost_erasure_bisimulation :
    Transitions Sig instrument modes ⟨⟨before, pending⟩, stack⟩ actions ⟨⟨after, []⟩, final⟩ ↔
      Steps Sig before actions after ∧
        Vesper.OrderedContexts.Typed stack (guardEvents modes actions) final := by
  constructor
  · intro run
    obtain ⟨annotated, guards⟩ := erase_ordered run
    exact ⟨erase_annotated_steps annotated, guards⟩
  · rintro ⟨runtime, guards⟩
    exact lift_ordered (lift_runtime_steps runtime pending) guards

def Configuration.erase (state : Configuration) : Conf × List GuardId :=
  (state.annotated.runtime, state.guards)

def SameRuntime (left right : Configuration) : Prop := left.erase = right.erase

/-- The observation budget counts runtime steps. Erased annotation steps
cannot spend a tick or change the ordered resource state. -/
def Observes (Sig : Nat → EffSig) (instrument : Instrumentation) (modes : GuardModes)
    (actions : List Act) (result : Conf × List GuardId) (state : Configuration) (ticks : Nat) : Prop :=
  actions.length ≤ ticks ∧
    Transitions Sig instrument modes state actions ⟨⟨result.1, []⟩, result.2⟩

theorem observation_ignores_annotations (same : SameRuntime left right) :
    Observes Sig instrument modes actions result left ticks ↔
      Observes Sig instrument modes actions result right ticks := by
  obtain ⟨⟨leftRuntime, leftPending⟩, leftGuards⟩ := left
  obtain ⟨⟨rightRuntime, rightPending⟩, rightGuards⟩ := right
  obtain ⟨rfl, rfl⟩ : leftRuntime = rightRuntime ∧ leftGuards = rightGuards :=
    Prod.mk.inj same
  simp only [Observes, unified_ghost_erasure_bisimulation]

def publicObservation (Sig : Nat → EffSig) (instrument : Instrumentation) (modes : GuardModes)
    (actions : List Act) (result : Conf × List GuardId) :
    Quot SameRuntime → Vesper.ClockQuotientSafety.ClockedProp :=
  Quot.lift (Observes Sig instrument modes actions result)
    (fun _ _ same => funext fun _ => propext (observation_ignores_annotations same))

theorem publicObservation_force
    (observed : Vesper.ClockQuotientSafety.ClockClosed
      (Vesper.ClockQuotientSafety.Later (publicObservation Sig instrument modes actions result state))) :
    Vesper.ClockQuotientSafety.ClockClosed
      (publicObservation Sig instrument modes actions result state) :=
  Vesper.ClockQuotientSafety.force_clock_closed observed

/-- A runtime reduction spends one clock tick. An erased ghost
reduction keeps the same tick budget. -/
inductive ClockedTransitions (Sig : Nat → EffSig) (instrument : Instrumentation)
    (modes : GuardModes) : Nat → Configuration → List Act → Nat → Configuration → Prop where
  | refl (budget state) : ClockedTransitions Sig instrument modes budget state [] budget state
  | ghost : Transition Sig instrument modes before none mid →
      ClockedTransitions Sig instrument modes budget mid actions remaining after →
      ClockedTransitions Sig instrument modes budget before actions remaining after
  | runtime : Transition Sig instrument modes before (some action) mid →
      ClockedTransitions Sig instrument modes budget mid actions remaining after →
      ClockedTransitions Sig instrument modes (budget + 1) before (action :: actions) remaining after

theorem clocked_transitions_iff :
    ClockedTransitions Sig instrument modes budget before actions remaining after ↔
      Transitions Sig instrument modes before actions after ∧ actions.length + remaining = budget := by
  constructor
  · intro run
    induction run with
    | refl ticks state => exact ⟨.refl state, by simp⟩
    | ghost step _ ih => exact ⟨.ghost step ih.1, ih.2⟩
    | runtime step _ ih => exact ⟨.runtime step ih.1, by simp only [List.length_cons]; omega⟩
  · rintro ⟨run, rfl⟩
    induction run with
    | refl state =>
      simpa only [List.length_nil, Nat.zero_add] using
        (ClockedTransitions.refl (Sig := Sig) (instrument := instrument) (modes := modes) remaining state)
    | ghost step _ ih => exact .ghost step ih
    | runtime step _ ih =>
      simpa only [List.length_cons, Nat.add_right_comm] using ClockedTransitions.runtime step ih

theorem clocked_observation_iff :
    Observes Sig instrument modes actions result state ticks ↔
      ∃ remaining, ClockedTransitions Sig instrument modes ticks state actions remaining
        ⟨⟨result.1, []⟩, result.2⟩ := by
  constructor
  · rintro ⟨fits, run⟩
    refine ⟨ticks - actions.length, clocked_transitions_iff.mpr ⟨run, ?_⟩⟩
    omega
  · rintro ⟨remaining, clocked⟩
    obtain ⟨run, budget⟩ := clocked_transitions_iff.mp clocked
    exact ⟨by omega, run⟩

theorem clocked_ghost_erasure_bisimulation :
    ClockedTransitions Sig instrument modes budget ⟨⟨before, pending⟩, stack⟩ actions remaining
      ⟨⟨after, []⟩, final⟩ ↔
      Steps Sig before actions after ∧
        Vesper.OrderedContexts.Typed stack (guardEvents modes actions) final ∧
        actions.length + remaining = budget := by
  rw [clocked_transitions_iff, unified_ghost_erasure_bisimulation, and_assoc]

theorem no_runtime_step_at_zero_ticks
    (run : ClockedTransitions Sig instrument modes 0 before actions remaining after) :
    actions = [] ∧ remaining = 0 := by
  have consumed := (clocked_transitions_iff.mp run).2
  have empty : actions.length = 0 := by omega
  exact ⟨List.length_eq_zero_iff.mp empty, by omega⟩

/-- A cost interpretation charges only projected runtime actions.
It measures model work under the supplied cost table. -/
def chargeTrace (cost : Act → Nat) (actions : List Act) (result : α) :
    Vesper.HandlerGrades.Cost α :=
  actions.foldr (fun action rest => Vesper.HandlerGrades.charge (cost action) rest) ⟨result, 0⟩

def chargeResumption (resource cost : Nat) (action : Act) : Nat :=
  if action = .resume resource then cost else 0

theorem resumption_charge_counts (resource cost : Nat) (actions : List Act) (result : α) :
    (chargeTrace (chargeResumption resource cost) actions result).work =
      actions.count (.resume resource) * cost := by
  induction actions with
  | nil => simp [chargeTrace]
  | cons action actions ih =>
    simp only [chargeTrace, Vesper.HandlerGrades.charge, chargeResumption] at ih
    by_cases isResume : action = .resume resource
    · subst action
      simp [chargeTrace, Vesper.HandlerGrades.charge, chargeResumption]
      rw [ih, Nat.add_mul, Nat.one_mul, Nat.add_comm]
    · simp [chargeTrace, Vesper.HandlerGrades.charge, chargeResumption, isResume, ih]

theorem unified_resumption_at_most_once (run : Transitions Sig instrument modes before actions after)
    (fresh : Fresh before.annotated.runtime.live before.annotated.runtime.next)
    (resource cost : Nat) :
    Vesper.ResourceGrades.Satisfies
      (chargeTrace (chargeResumption resource cost) actions after.erase).work (.atMost cost) := by
  rw [resumption_charge_counts]
  have runtime := erase_annotated_steps (erase_ordered run).1
  have once := one_shot_resumption runtime fresh resource
  simpa [Vesper.ResourceGrades.Satisfies] using Nat.mul_le_mul_right cost once

/-- Semantic order typing for a runtime configuration. A checked source
lowering must discharge this premise for every reachable runtime prefix. -/
def OrderSafe (Sig : Nat → EffSig) (modes : GuardModes) (state : Conf)
    (guards : List GuardId) : Prop :=
  ∀ actions after, Steps Sig state actions after →
    ∃ final, Vesper.OrderedContexts.Typed guards (guardEvents modes actions) final

def Typed (Sig : Nat → EffSig) (modes : GuardModes) (state : Configuration)
    (ty : Ty) (mode : Mode) (row : Row) : Prop :=
  WellTyped Sig state.annotated ty mode row ∧
    OrderSafe Sig modes state.annotated.runtime state.guards ∧ GuardsLive modes state

namespace GuardTyping

/-- The table names at most one ordered guard. Other handles and
continuations remain unrestricted. -/
def Single (modes : GuardModes) (guard : GuardId) : Prop :=
  ∀ id, orderedGuard modes id = true → id = guard

def stack (modes : GuardModes) (guard : GuardId) (live : RCtx) : List GuardId :=
  if orderedGuard modes guard = true ∧ live guard = some .hdl then [guard] else []

theorem stack_live (modes : GuardModes) (guard : GuardId) (state : State) :
    GuardsLive modes ⟨state, stack modes guard state.runtime.live⟩ := by
  unfold GuardsLive stack
  split <;> simp_all

private theorem stack_update_other {id guard : GuardId} (modes : GuardModes) (different : id ≠ guard)
    (live : RCtx) (resource : Option Ent) :
    stack modes guard (live.set id resource) = stack modes guard live := by
  simp [stack, RCtx.set, Ne.symm different]

private theorem head_stack {guard : GuardId} (single : Single modes guard)
    (head : Head Sig expression live counter action result nextLive nextCounter)
    (fresh : Fresh live counter) :
    Vesper.OrderedContexts.Typed (stack modes guard live)
      (guardEvents modes [action]) (stack modes guard nextLive) := by
  cases head <;> try exact .done _
  · by_cases same : counter = guard
    · subst counter
      have free := fresh guard (Nat.le_refl _)
      cases marked : orderedGuard modes guard <;>
        simp [stack, guardEvents, guardEvent, marked, free, RCtx.set]
      · exact .done _
      · exact .acquire (by simp) (.done _)
    · have unmarked : orderedGuard modes counter = false :=
        Bool.eq_false_iff.mpr (fun marked => same (single _ marked))
      rw [stack_update_other modes same]
      simp [guardEvents, guardEvent, unmarked]
      exact .done _
  · rename_i id owner
    by_cases same : id = guard
    · subst id
      cases marked : orderedGuard modes guard <;>
        simp [stack, guardEvents, guardEvent, marked, owner, RCtx.set]
      · exact .done _
      · exact .release (.done _)
    · have unmarked : orderedGuard modes id = false :=
        Bool.eq_false_iff.mpr (fun marked => same (single _ marked))
      rw [stack_update_other modes same]
      simp [guardEvents, guardEvent, unmarked]
      exact .done _
  · by_cases same : counter = guard
    · subst counter
      have free := fresh guard (Nat.le_refl _)
      simp [stack, RCtx.set, free]
      exact .done _
    · rw [stack_update_other modes same]
      exact .done _
  · rename_i id _ _ _ _ _ _ continuation
    by_cases same : id = guard
    · subst id
      simp [stack, RCtx.set, continuation]
      exact .done _
    · rw [stack_update_other modes same]
      exact .done _

/-- The stack can be recovered from the actual handle store even when
the allocator gives the marked identifier to a continuation. -/
theorem single_guard_trace {guard : GuardId} (single : Single modes guard)
    (run : Steps Sig before actions after) (fresh : Fresh before.live before.next) :
    Vesper.OrderedContexts.Typed (stack modes guard before.live)
      (guardEvents modes actions) (stack modes guard after.live) := by
  induction run with
  | refl => exact .done _
  | @cons before action mid actions after step _ ih =>
    rw [show action :: actions = [action] ++ actions from rfl, guardEvents_append]
    refine append_ordered ?_ (ih (step_fresh step fresh))
    cases step with
    | ctx _ head => exact head_stack single head fresh

theorem single_guard_typing {guard : GuardId} (single : Single modes guard)
    (typed : WellTyped Sig state ty mode row) :
    Typed Sig modes ⟨state, stack modes guard state.runtime.live⟩ ty mode row :=
  ⟨typed, fun _ _ run => ⟨_, single_guard_trace single run typed.2⟩, stack_live ..⟩

private theorem perform_unique (outer inner : EC)
    (same : plug outer (.perform label op argument) = plug inner (.perform other index value)) :
    label = other ∧ op = index ∧ argument = value ∧ outer = inner := by
  induction outer generalizing inner with
  | hole =>
    cases inner <;> simp [plug] at same
    exact ⟨same.1, same.2.1, same.2.2, rfl⟩
  | letC context body ih =>
    cases inner <;> simp [plug] at same
    obtain ⟨rfl, rfl, rfl, rfl⟩ := ih _ same.1
    exact ⟨rfl, rfl, rfl, by rw [same.2]⟩
  | handleC _ _ _ _ _ ih =>
    cases inner <;> simp [plug] at same
    obtain ⟨rfl, rfl, rfl, rfl⟩ := ih _ same.2.2.1
    exact ⟨rfl, rfl, rfl, by rw [same.1, same.2.1, same.2.2.2.1, same.2.2.2.2]⟩

private theorem perform_not_value (context : EC)
    (value : IsVal (plug context (.perform label op argument))) : False := by
  cases context <;> cases value

private theorem perform_not_abort (context : EC) :
    plug context (.perform label op argument) ≠ .abort := by
  cases context <;> intro same <;> cases same

private theorem free_perform_no_head {context : EC} (free : context.Free (.user label))
    (redex : Head Sig expression live next action result newLive newNext)
    (same : expression = plug context (.perform label op argument)) : False := by
  cases context with
  | hole => subst expression; cases redex
  | letC inner body =>
    cases redex <;> simp [plug] at same
    · rename_i value
      exact perform_not_value inner (same.1 ▸ value)
    · exact perform_not_abort inner same.1.symm
  | handleC enclosing state inner ret clauses =>
    cases redex <;> simp [plug] at same
    · rename_i value
      exact perform_not_value inner (same.2.2.1 ▸ value)
    · exact perform_not_abort inner same.2.2.1.symm
    · have clash := perform_unique _ inner same.2.2.1
      exact free.1 (congrArg Label.user (clash.1.symm.trans same.1))

private theorem free_perform_no_inner (outer inner : EC) (free : outer.Free (.user label))
    (redex : Head Sig expression live next action result newLive newNext)
    (same : plug inner expression = plug outer (.perform label op argument)) : False := by
  induction inner generalizing outer with
  | hole => exact free_perform_no_head free redex same
  | letC _ _ ih =>
    cases outer <;> simp [plug] at same
    rename_i parent _
    exact ih parent free same.1
  | handleC _ _ _ _ _ ih =>
    cases outer <;> simp [plug] at same
    exact ih _ free.2 same.2.2.1

private theorem value_no_inner (context : EC)
    (head : Head Sig expression live next action result newLive newNext)
    (value : IsVal (plug context expression)) : False := by
  cases context with
  | hole => simp only [plug] at value; cases value <;> cases head
  | letC | handleC => cases value

private theorem abort_no_inner (context : EC)
    (head : Head Sig expression live next action result newLive newNext)
    (same : plug context expression = .abort) : False := by
  cases context with
  | hole => simp only [plug] at same; subst expression; cases head
  | letC | handleC => cases same

private theorem head_no_inner (outer : Head Sig redex store count event body store' count')
    (inner : Head Sig expression live next action result newLive newNext) (context : EC)
    (nested : context ≠ .hole) (same : redex = plug context expression) : False := by
  cases context with
  | hole => contradiction
  | letC context _ =>
    cases outer <;> simp [plug] at same
    · rename_i value
      exact value_no_inner context inner (same.1 ▸ value)
    · exact abort_no_inner context inner same.1.symm
  | handleC _ _ context _ _ =>
    cases outer <;> simp [plug] at same
    · rename_i value
      exact value_no_inner context inner (same.2.2.1 ▸ value)
    · exact abort_no_inner context inner same.2.2.1.symm
    · rename_i free _ _ _
      exact free_perform_no_inner _ context free inner same.2.2.1.symm

/-- An enabling store only discharges liveness checks. The term and
allocation counter uniquely determine the event and next control state. -/
private theorem unique_head
    (left : Head Sig expression live next action result live' next')
    (right : Head Sig other store next event body store' count')
    (same : expression = other) :
    action = event ∧ result = body ∧ next' = count' := by
  cases left
  all_goals first
    | solve
      | subst other; cases right <;> first
        | exact ⟨rfl, rfl, rfl⟩
        | contradiction
        | exact ⟨rfl, Option.some.inj (Eq.trans (Eq.symm (by assumption)) (by assumption)), rfl⟩
        | simp_all
    | (cases right <;> simp at same)
  case handleRet.handleRet =>
    obtain ⟨rfl, rfl, rfl, rfl, rfl⟩ := same
    exact ⟨rfl, rfl, rfl⟩
  case handleRet.handleAbort =>
    rename_i value _ _ _ _
    have abort : IsVal .abort := same.2.2.1 ▸ value
    cases abort
  case handleRet.capture =>
    rename_i value _ _ _ _ _ _ _ _ _ _ _ _
    exact False.elim (perform_not_value _ (same.2.2.1 ▸ value))
  case handleAbort.handleRet =>
    rename_i value
    have abort : IsVal .abort := same.2.2.1.symm ▸ value
    cases abort
  case handleAbort.handleAbort => exact ⟨rfl, rfl, rfl⟩
  case handleAbort.capture => exact False.elim (perform_not_abort _ same.2.2.1.symm)
  case capture.handleRet =>
    rename_i value
    exact False.elim (perform_not_value _ (same.2.2.1.symm ▸ value))
  case capture.handleAbort => exact False.elim (perform_not_abort _ same.2.2.1)
  case capture.capture =>
    obtain ⟨rfl, rfl, bodyEq, rfl, rfl⟩ := same
    obtain ⟨_, rfl, rfl, rfl⟩ := perform_unique _ _ bodyEq
    simp_all

private theorem unique_focus (outer inner : EC)
    (left : Head Sig expression live next action result live' next')
    (right : Head Sig other store next event body store' count')
    (same : plug outer expression = plug inner other) :
    action = event ∧ plug outer result = plug inner body ∧ next' = count' := by
  induction outer generalizing inner with
  | hole =>
    by_cases empty : inner = .hole
    · subst inner
      exact unique_head left right same
    · exact False.elim (head_no_inner left right inner empty same)
  | letC _ _ ih =>
    cases inner with
    | hole => exact False.elim (head_no_inner right left _ (by intro h; cases h) same.symm)
    | handleC => cases same
    | letC _ _ =>
      simp only [plug, Expr.letE.injEq] at same
      obtain ⟨rfl, eq, rfl⟩ := ih _ same.1
      exact ⟨rfl, by simp only [plug, eq, same.2], rfl⟩
  | handleC _ _ _ _ _ ih =>
    cases inner with
    | hole => exact False.elim (head_no_inner right left _ (by intro h; cases h) same.symm)
    | letC => cases same
    | handleC _ _ _ _ _ =>
      simp only [plug, Expr.handle.injEq] at same
      obtain ⟨rfl, eq, rfl⟩ := ih _ same.2.2.1
      exact ⟨rfl, by simp only [plug, eq, same.1, same.2.1, same.2.2.2.1, same.2.2.2.2], rfl⟩

theorem control_deterministic (first : Step Sig state action after)
    (second : Step Sig other event result)
    (term : state.e = other.e) (counter : state.next = other.next) :
    action = event ∧ after.e = result.e ∧ after.next = result.next := by
  cases first with
  | ctx outer left =>
    cases second with
    | ctx inner right =>
      simp only at counter
      subst_vars
      exact unique_focus outer inner left right term

/-- A vertex of the order derivation describes a term, the allocation
counter and the pending guards. The resource store and annotations are
absent. Cycles are allowed, so checking does not depend on termination. -/
abbrev Graph := Expr → Nat → List GuardId → Prop

inductive Local (Sig : Nat → EffSig) (modes : GuardModes) (vertices : Graph) :
    Expr → Nat → List GuardId → Prop where
  | value : IsVal expression → Local Sig modes vertices expression counter guards
  | abort : Local Sig modes vertices .abort counter guards
  | focus (context : EC) :
      Head Sig redex witness counter action result unused next →
      Vesper.OrderedContexts.check guards (guardEvents modes [action]) = some output →
      vertices (plug context result) next output →
      Local Sig modes vertices (plug context redex) counter guards

def Closed (Sig : Nat → EffSig) (modes : GuardModes) (vertices : Graph) : Prop :=
  ∀ expression counter guards, vertices expression counter guards →
    Local Sig modes vertices expression counter guards

def Certified (Sig : Nat → EffSig) (modes : GuardModes) (expression : Expr)
    (counter : Nat) (guards : List GuardId) : Prop :=
  ∃ vertices, Closed Sig modes vertices ∧ vertices expression counter guards

private theorem Local.mono
    (node : Local Sig modes source expression counter guards)
    (includeVertex : ∀ e n stack, source e n stack → target e n stack) :
    Local Sig modes target expression counter guards := by
  cases node with
  | value value => exact .value value
  | abort => exact .abort
  | focus context head valid successor => exact .focus context head valid (includeVertex _ _ _ successor)

theorem certified_closed : Closed Sig modes (Certified Sig modes) := by
  rintro e n stack ⟨vertices, closed, entry⟩
  exact (closed _ _ _ entry).mono (fun _ _ _ member => ⟨vertices, closed, member⟩)

/-- A finite derivation can be built from the leaves up, without manually
constructing a graph. A checked cycle can also be shared as a suffix. -/
theorem certified_of_local
    (node : Local Sig modes (Certified Sig modes) expression counter guards) :
    Certified Sig modes expression counter guards := by
  refine ⟨Local Sig modes (Certified Sig modes), ?_, node⟩
  intro e n stack member
  exact member.mono certified_closed

theorem certified_step (checked : Certified Sig modes state.e state.next guards)
    (step : Step Sig state action after) :
    ∃ output, Vesper.OrderedContexts.Typed guards (guardEvents modes [action]) output ∧
      Certified Sig modes after.e after.next output := by
  obtain ⟨vertices, closed, entry⟩ := checked
  have node := closed _ _ _ entry
  obtain ⟨expression, store, counter⟩ := state
  simp only at node
  cases node with
  | value value =>
    cases step with
    | ctx context head => exact False.elim (value_no_inner context head value)
  | abort =>
    generalize eq : Expr.abort = expression at step
    cases step with
    | ctx context head => exact False.elim (abort_no_inner context head eq.symm)
  | focus context head valid successor =>
    rename_i output
    obtain ⟨actionEq, termEq, nextEq⟩ := control_deterministic step (.ctx context head) rfl rfl
    refine ⟨output, ?_, vertices, closed, ?_⟩
    · rw [actionEq]
      exact Vesper.OrderedContexts.checked_is_typed _ _ _ valid
    · rw [termEq, nextEq]
      exact successor

theorem certified_order (checked : Certified Sig modes state.e state.next guards) :
    OrderSafe Sig modes state guards := by
  intro actions after steps
  induction steps generalizing guards with
  | refl => exact ⟨_, .done _⟩
  | @cons before action mid suffix after step _ ih =>
    obtain ⟨_, first, next⟩ := certified_step checked step
    obtain ⟨_, rest⟩ := ih next
    rw [show action :: suffix = [action] ++ suffix from rfl, guardEvents_append]
    exact ⟨_, append_ordered first rest⟩

/-- A single accepted terminal path suffices, including when the concrete
store used to construct that path is unavailable at the check site. -/
theorem certified_of_terminal_path (run : Steps Sig before actions after)
    (finished : IsVal after.e ∨ after.e = .abort)
    (valid : Vesper.OrderedContexts.check guards (guardEvents modes actions) = some output) :
    Certified Sig modes before.e before.next guards := by
  induction run generalizing guards with
  | refl =>
    apply certified_of_local
    rcases finished with value | abort
    · exact .value value
    · rw [abort]
      exact .abort
  | @cons before action mid actions after step _ ih =>
    rw [show action :: actions = [action] ++ actions from rfl, guardEvents_append] at valid
    obtain ⟨_, first, rest⟩ := Vesper.OrderedContexts.typed_prefix
      (Vesper.OrderedContexts.checked_is_typed _ _ _ valid)
    have tail := ih finished (Vesper.OrderedContexts.typed_checks rest)
    cases step with
    | ctx context head =>
      exact certified_of_local (.focus context head (Vesper.OrderedContexts.typed_checks first) tail)

theorem certified_typing (wellTyped : WellTyped Sig state.annotated ty mode row)
    (live : GuardsLive modes state)
    (checked : Certified Sig modes state.annotated.runtime.e state.annotated.runtime.next state.guards) :
    Typed Sig modes state ty mode row :=
  ⟨wellTyped, certified_order checked, live⟩

end GuardTyping

theorem unified_progress (typed : Typed Sig modes state ty mode row)
    (closed : ∀ label, Label.user label ∉ row) :
    (Ready state.annotated ∧
      (IsVal state.annotated.runtime.e ∨ state.annotated.runtime.e = .abort)) ∨
      ∃ action after, Transition Sig instrument modes state action after := by
  obtain ⟨annotated, stack⟩ := state
  rcases annotated_progress (instrument := instrument) typed.1 closed with done | ⟨action, after, step⟩
  · exact .inl done
  · cases action with
    | none => exact .inr ⟨none, ⟨after, stack⟩, .ghost step⟩
    | some action =>
      have runtime := runtime_step_erases step
      obtain ⟨next, guard⟩ := typed.2.1 [action] after.runtime (.cons runtime (.refl _))
      exact .inr ⟨some action, ⟨after, next⟩, .runtime step guard⟩

theorem unified_preservation (step : Transition Sig instrument modes before action after)
    (typed : Typed Sig modes before ty mode row) :
    Typed Sig modes after ty mode row := by
  have live := keeps_live_guards step typed.1.2 typed.2.2
  cases step with
  | ghost step =>
    have same := (ghost_step_keeps_runtime step).1
    exact ⟨annotated_preservation step typed.1, by simpa only [same] using typed.2.1, live⟩
  | @runtime beforeAnnotated action afterAnnotated guards next step guard =>
    refine ⟨annotated_preservation step typed.1, ?_, live⟩
    intro actions final run
    obtain ⟨closed, full⟩ := typed.2.1 (action :: actions) final (.cons (runtime_step_erases step) run)
    rw [show action :: actions = [action] ++ actions from rfl, guardEvents_append] at full
    obtain ⟨mid, first, rest⟩ := Vesper.OrderedContexts.typed_prefix full
    have same : mid = next :=
      Option.some.inj ((Vesper.OrderedContexts.typed_checks first).symm.trans
        (Vesper.OrderedContexts.typed_checks guard))
    exact ⟨closed, same ▸ rest⟩

namespace GuardTyping

/-- Order checking is local and complete on the typed, closed fragment.
The graph may be infinite, and no terminating run has to be supplied. -/
theorem certified_iff_order_safe (typed : WT Sig state ty mode row)
    (closed : ∀ label, Label.user label ∉ row) :
    Certified Sig modes state.e state.next guards ↔ OrderSafe Sig modes state guards := by
  refine ⟨certified_order, fun ordered => ?_⟩
  let vertices : Graph := fun expression counter stack =>
    ∃ store, WT Sig ⟨expression, store, counter⟩ ty mode row ∧
      OrderSafe Sig modes ⟨expression, store, counter⟩ stack
  refine ⟨vertices, ?_, state.live, typed, ordered⟩
  rintro expression counter stack ⟨store, wellTyped, safe⟩
  rcases progress wellTyped closed with value | aborted | ⟨action, after, step⟩
  · exact .value value
  · simp only at aborted
    subst expression
    exact .abort
  · obtain ⟨output, first⟩ := safe [action] after (.cons step (.refl _))
    have tail : OrderSafe Sig modes after output := by
      intro actions final run
      obtain ⟨stack', all⟩ := safe _ _ (.cons step run)
      rw [show action :: actions = [action] ++ actions from rfl, guardEvents_append] at all
      obtain ⟨middle, leading, rest⟩ := Vesper.OrderedContexts.typed_prefix all
      have same : middle = output :=
        Option.some.inj ((Vesper.OrderedContexts.typed_checks leading).symm.trans
          (Vesper.OrderedContexts.typed_checks first))
      exact ⟨stack', same ▸ rest⟩
    have preserved := preservation step wellTyped
    cases step with
    | ctx context head =>
      exact .focus context head (Vesper.OrderedContexts.typed_checks first) ⟨_, preserved, tail⟩

/-- This judgment uses the ordinary resource typing rules and the
store-independent control graph. Its premises do not quantify over runs. -/
def Checked (Sig : Nat → EffSig) (modes : GuardModes) (state : Configuration)
    (ty : Ty) (mode : Mode) (row : Row) : Prop :=
  WellTyped Sig state.annotated ty mode row ∧ GuardsLive modes state ∧
    Certified Sig modes state.annotated.runtime.e state.annotated.runtime.next state.guards

theorem checked_progress (checked : Checked Sig modes state ty mode row)
    (closed : ∀ label, Label.user label ∉ row) :
    (Ready state.annotated ∧
      (IsVal state.annotated.runtime.e ∨ state.annotated.runtime.e = .abort)) ∨
      ∃ action after, Transition Sig instrument modes state action after :=
  unified_progress (certified_typing checked.1 checked.2.1 checked.2.2) closed

theorem checked_preservation (step : Transition Sig instrument modes before action after)
    (checked : Checked Sig modes before ty mode row) :
    Checked Sig modes after ty mode row := by
  have live := keeps_live_guards step checked.1.2 checked.2.1
  cases step with
  | ghost step =>
    have same := (ghost_step_keeps_runtime step).1
    exact ⟨annotated_preservation step checked.1, live, by simpa only [same] using checked.2.2⟩
  | runtime step guard =>
    obtain ⟨_, typed, successor⟩ := certified_step checked.2.2 (runtime_step_erases step)
    have same := Option.some.inj ((Vesper.OrderedContexts.typed_checks typed).symm.trans
      (Vesper.OrderedContexts.typed_checks guard))
    exact ⟨annotated_preservation step checked.1, live, same ▸ successor⟩

/-- For a checked term, erasure reflects every runtime trace. In particular,
the erased side need not supply an additional trace-order proof. -/
theorem checked_ghost_erasure
    (checked : Certified Sig modes before.e before.next guards) :
    (∃ final, Transitions Sig instrument modes ⟨⟨before, pending⟩, guards⟩ actions ⟨⟨after, []⟩, final⟩) ↔
      Steps Sig before actions after := by
  constructor
  · rintro ⟨_, run⟩
    exact (unified_ghost_erasure_bisimulation.mp run).1
  · intro run
    obtain ⟨_, ordered⟩ := certified_order checked _ _ run
    exact ⟨_, unified_ghost_erasure_bisimulation.mpr ⟨run, ordered⟩⟩

/-- One cyclic vertex suffices to check an unbounded recursive call. -/
theorem checked_recursive_loop (modes : GuardModes) (pending : List CheckedGhost) :
    Checked exSig modes ⟨⟨⟨loop, RCtx.empty, 0⟩, pending⟩, []⟩ .nat .copy [] := by
  refine ⟨⟨loop_typed, fun _ _ => rfl⟩, ⟨List.nodup_nil, by simp⟩, ?_⟩
  refine ⟨fun term _ _ => term = loop, ?_, rfl⟩
  rintro expression counter guards rfl
  exact .focus .hole (Head.appFix (L := RCtx.empty) (body := .app (.var 2) (.var 0))
    .unitV .unitV) rfl rfl

theorem rejects_reversed_release (different : inner ≠ outer)
    (marked : orderedGuard modes outer = true) :
    ¬ Certified Sig modes (.consume (.hdlV outer)) next (inner :: outer :: rest) := by
  intro checked
  let state : Conf := ⟨.consume (.hdlV outer), RCtx.single outer .hdl, next⟩
  have event : Step Sig state (.consume outer) ⟨.unitV, state.live.set outer none, next⟩ :=
    .ctx .hole (.consume (by simp [RCtx.single]))
  obtain ⟨_, typed, _⟩ := certified_step checked event
  have rejected := Vesper.OrderedContexts.out_of_order_release_rejected outer inner rest different []
  have accepted := Vesper.OrderedContexts.typed_checks typed
  simp [guardEvents, guardEvent, marked, rejected] at accepted

end GuardTyping

theorem clocked_progress (typed : Typed Sig modes state ty mode row)
    (closed : ∀ label, Label.user label ∉ row) (ticks : Nat) :
    (Ready state.annotated ∧
      (IsVal state.annotated.runtime.e ∨ state.annotated.runtime.e = .abort)) ∨
      ∃ action after remaining, Transition Sig instrument modes state action after ∧
        ClockedTransitions Sig instrument modes (ticks + 1) state action.toList remaining after := by
  rcases unified_progress (instrument := instrument) typed closed with done | ⟨action, after, step⟩
  · exact .inl done
  · cases action with
    | none => exact .inr ⟨none, after, ticks + 1, step, .ghost step (.refl _ _)⟩
    | some action => exact .inr ⟨some action, after, ticks, step, .runtime step (.refl _ _)⟩

theorem clocked_preservation
    (run : ClockedTransitions Sig instrument modes budget before actions remaining after)
    (typed : Typed Sig modes before ty mode row) : Typed Sig modes after ty mode row := by
  induction run with
  | refl => exact typed
  | ghost step _ ih => exact ih (unified_preservation step typed)
  | runtime step _ ih => exact ih (unified_preservation step typed)

private theorem live_guards_along_run (run : Transitions Sig instrument modes before actions after)
    (typed : WellTyped Sig before.annotated ty mode row)
    (live : GuardsLive modes before) : GuardsLive modes after := by
  induction run with
  | refl => exact live
  | ghost step _ ih =>
    have retained := keeps_live_guards step typed.2 live
    cases step with
    | ghost step => exact ih (annotated_preservation step typed) retained
  | runtime step _ ih =>
    have retained := keeps_live_guards step typed.2 live
    cases step with
    | runtime step _ => exact ih (annotated_preservation step typed) retained

theorem unified_total_linear_exhaustion
    (typed : HasType Sig Ctx.empty RCtx.empty expression ty .copy row)
    (closed : ∀ label, Label.user label ∉ row)
    (run : Transitions Sig instrument modes ⟨⟨⟨expression, RCtx.empty, 0⟩, pending⟩, []⟩
      actions ⟨after, final⟩)
    (finished : IsVal after.runtime.e ∨ after.runtime.e = .abort) :
    final = [] ∧
    (∀ resource, (Act.mint resource ∈ actions ∨ Act.capture resource .linear ∈ actions) →
      relCount resource actions = 1) ∧
    (∀ guard, Vesper.OrderedContexts.releases guard (guardEvents modes actions) =
      Vesper.OrderedContexts.acquisitions guard (guardEvents modes actions)) := by
  obtain ⟨annotated, ordered⟩ := erase_ordered run
  have initial : WellTyped Sig ⟨⟨expression, RCtx.empty, 0⟩, pending⟩ ty .copy row :=
    ⟨typed, fun _ _ => rfl⟩
  have live := live_guards_along_run run initial ⟨List.nodup_nil, by simp⟩
  have finalTyped := (type_safety (erase_annotated_steps annotated) initial closed).1
  have discardable := terminal_no_linear finalTyped (finished.imp (fun value => ⟨value, rfl⟩) id)
  have empty : final = [] := by
    cases final with
    | nil => rfl
    | cons guard rest =>
      have owner := (live.2 guard (List.mem_cons_self ..)).2
      have impossible := discardable guard .hdl owner
      cases impossible
  subst final
  exact ⟨rfl, annotated_linear_exhaustion typed closed annotated finished,
    Vesper.OrderedContexts.closed_trace_exhausts ordered⟩

/-- Terminal runs also discharge linear obligations already live at entry.
The guard balance includes acquisitions that precede this run. -/
theorem unified_linear_exhaustion_from_store
    (typed : WellTyped Sig before.annotated ty .copy row)
    (guards : GuardsLive modes before)
    (closed : ∀ label, Label.user label ∉ row)
    (run : Transitions Sig instrument modes before actions ⟨after, final⟩)
    (finished : IsVal after.runtime.e ∨ after.runtime.e = .abort) :
    final = [] ∧
    (∀ resource, ((∃ entry, before.annotated.runtime.live resource = some entry ∧ entry.q = .linear) ∨
      Act.mint resource ∈ actions ∨ Act.capture resource .linear ∈ actions) →
      relCount resource actions = 1) ∧
    (∀ guard, Vesper.OrderedContexts.releases guard (guardEvents modes actions) =
      before.guards.count guard + Vesper.OrderedContexts.acquisitions guard (guardEvents modes actions)) := by
  obtain ⟨annotated, ordered⟩ := erase_ordered run
  have runtime := erase_annotated_steps annotated
  have live := live_guards_along_run run typed guards
  have finalTyped := (type_safety runtime typed closed).1
  have discardable := terminal_no_linear finalTyped (finished.imp (fun value => ⟨value, rfl⟩) id)
  have empty : final = [] := by
    cases final with
    | nil => rfl
    | cons guard rest =>
      have owner := (live.2 guard (List.mem_cons_self ..)).2
      have impossible := discardable guard .hdl owner
      cases impossible
  subst final
  refine ⟨rfl, ?_, fun guard => ?_⟩
  · intro resource included
    have countBound := (release_at_most_once runtime typed.2 resource).1
    cases noRelease : relCount resource actions with
    | zero =>
      have remaining : ∃ entry, after.runtime.live resource = some entry ∧ entry.q = .linear := by
        rcases included with ⟨entry, owner, linear⟩ | allocated
        · exact ⟨entry, steps_keep runtime typed.2 owner noRelease, linear⟩
        · exact alloc_live runtime typed.2 allocated noRelease
      obtain ⟨entry, owner, linear⟩ := remaining
      rw [discardable resource entry owner] at linear
      cases linear
    | succ count => omega
  · simpa using Vesper.OrderedContexts.ordered_conservation ordered guard

theorem clocked_total_linear_exhaustion
    (typed : HasType Sig Ctx.empty RCtx.empty expression ty .copy row)
    (closed : ∀ label, Label.user label ∉ row)
    (run : ClockedTransitions Sig instrument modes budget
      ⟨⟨⟨expression, RCtx.empty, 0⟩, pending⟩, []⟩ actions remaining ⟨after, final⟩)
    (finished : IsVal after.runtime.e ∨ after.runtime.e = .abort) :
    actions.length + remaining = budget ∧ final = [] ∧
    (∀ resource, (Act.mint resource ∈ actions ∨ Act.capture resource .linear ∈ actions) →
      relCount resource actions = 1) ∧
    (∀ guard, Vesper.OrderedContexts.releases guard (guardEvents modes actions) =
      Vesper.OrderedContexts.acquisitions guard (guardEvents modes actions)) :=
  let ⟨unclocked, spent⟩ := clocked_transitions_iff.mp run
  ⟨spent, unified_total_linear_exhaustion typed closed unclocked finished⟩

theorem out_of_order_consume_rejected (different : inner ≠ outer)
    (marked : orderedGuard modes outer = true) :
    ¬ Transition Sig instrument modes ⟨before, inner :: outer :: rest⟩
      (some (.consume outer)) after := by
  intro step
  cases step with
  | runtime _ guard =>
    have rejected := Vesper.OrderedContexts.out_of_order_release_rejected outer inner rest different []
    have accepted := Vesper.OrderedContexts.typed_checks guard
    simp [guardEvents, guardEvent, marked, rejected] at accepted

private def closureGuardModes : GuardModes where
  lookup id := if id = 0 then some ⟨.linear, .pinned, .uncontended, .lifo⟩ else none
  orderedLinear := by
    intro id mode found _
    by_cases zero : id = 0
    · simp [zero] at found
      subst mode
      rfl
    · simp [zero] at found

/-- A run can begin with an already held guard and discharge it without an
acquisition in the run itself. -/
theorem held_guard_exhausts :
    let store := RCtx.single 0 .hdl
    let before : Configuration := ⟨⟨⟨.consume (.hdlV 0), store, 1⟩, []⟩, [0]⟩
    ∃ after, Transitions exSig everyStep closureGuardModes before [.consume 0] ⟨after, []⟩ ∧
      IsVal after.runtime.e ∧ relCount 0 [.consume 0] = 1 := by
  let store := RCtx.single 0 .hdl
  let before : Configuration := ⟨⟨⟨.consume (.hdlV 0), store, 1⟩, []⟩, [0]⟩
  let after : State := ⟨⟨.unitV, store.set 0 none, 1⟩, []⟩
  have head : Head exSig before.annotated.runtime.e store 1 (.consume 0) after.runtime.e after.runtime.live 1 :=
    .consume rfl
  have runtime : Steps exSig before.annotated.runtime [.consume 0] after.runtime :=
    .cons (.ctx .hole head) (.refl _)
  have run : Transitions exSig everyStep closureGuardModes before [.consume 0] ⟨after, []⟩ :=
    unified_ghost_erasure_bisimulation.mpr ⟨runtime, .release (.done [])⟩
  have typed : WellTyped exSig before.annotated .unit .copy [] := by
    refine ⟨.consume (.val (.hdlV 0))
      (.hdlV 0 discard_empty (splitR_empty_right _) discardR_empty (Mode.le_refl _)), ?_⟩
    intro resource past
    change 1 ≤ resource at past
    have different : resource ≠ 0 := by omega
    simp [before, store, RCtx.single, different]
  have guards : GuardsLive closureGuardModes before := by
    simp [GuardsLive, before, store, orderedGuard, closureGuardModes, RCtx.single]
  have exhausted := unified_linear_exhaustion_from_store typed guards (by simp) run (Or.inl IsVal.unitV)
  exact ⟨after, run, .unitV, exhausted.2.1 0 (Or.inl ⟨.hdl, rfl, rfl⟩)⟩

private theorem closure_guard_single : GuardTyping.Single closureGuardModes 0 := by
  intro id ordered
  by_cases different : id = 0
  · exact different
  simp [orderedGuard, closureGuardModes, different] at ordered

theorem ordered_mint_typing_inhabited :
    Typed exSig closureGuardModes ⟨⟨⟨.mint, RCtx.empty, 0⟩, [resourceGhost]⟩, []⟩ .hdl .linear [] := by
  exact GuardTyping.single_guard_typing (state := ⟨⟨.mint, RCtx.empty, 0⟩, [resourceGhost]⟩)
    closure_guard_single ⟨.mint discard_empty discardR_empty (Mode.le_refl _), fun _ _ => rfl⟩

theorem ordered_linear_closure_runs :
    HasType exSig Ctx.empty RCtx.empty linClosure .unit .copy [] ∧
      ∃ live next, Transitions exSig everyStep closureGuardModes
        ⟨⟨⟨linClosure, RCtx.empty, 0⟩, [resourceGhost]⟩, []⟩
        [.mint 0, .silent, .silent, .silent, .consume 0] ⟨⟨⟨.unitV, live, next⟩, []⟩, []⟩ := by
  obtain ⟨live, next, run⟩ := lin_closure_runs
  refine ⟨lin_closure_typed, live, next, unified_ghost_erasure_bisimulation.mpr ⟨run, ?_⟩⟩
  change Vesper.OrderedContexts.Typed [] [.acquire 0, .release 0] []
  exact .acquire (by simp) (.release (.done []))

theorem ordered_stateful_handler_runs :
    HasType exSig Ctx.empty RCtx.empty stHandler .nat .copy [] ∧
      ∃ live next, Transitions exSig everyStep closureGuardModes
        ⟨⟨⟨stHandler, RCtx.empty, 0⟩, [resourceGhost]⟩, []⟩
        stActs ⟨⟨⟨.natV 7, live, next⟩, []⟩, []⟩ := by
  obtain ⟨live, next, run⟩ := st_handler_runs
  refine ⟨st_handler_typed, live, next, unified_ghost_erasure_bisimulation.mpr ⟨run, ?_⟩⟩
  change Vesper.OrderedContexts.Typed [] [.acquire 0, .release 0] []
  exact .acquire (by simp) (.release (.done []))

-- Labels 1 and 2 give two distinct affine aborting effects in the model.
-- The operation clause consumes the owned handler state before returning.
private def abortingHandler (label : Nat) : Expr :=
  .letE .mint (.handle (label + 1) (.var 0) (.perform (label + 1) 0 .unitV)
    (.consume (.var 0)) (.ccons (.consume (.var 1)) .cnil))

private theorem aborting_handler_typed (label : Nat) :
    HasType exSig Ctx.empty RCtx.empty (abortingHandler label) .unit .copy [] := by
  refine .letE (split_left_all _) (splitR_empty_left _) (ε1 := []) (τ1 := .hdl) (m1 := .linear)
    (.mint discard_empty discardR_empty (Mode.le_refl _)) ?_ (frame_empty _) (rowSub_refl _) (rowSub_refl _)
  refine .handle (εb := [.user (label + 1)]) (εc := []) (τb := .nat) (mb := .copy)
    (τs := .hdl) (ms := .linear) (.var 0)
    (split_left_all _) (split_left_all _) allCopy_empty (splitR_empty_left _)
    (var_only0 (b := (.hdl, .linear)) (Mode.le_refl _)) (by decide)
    ?_ (rowSub_refl _) ?_ ?_ ?_ (rowSub_refl _) (by simp) (by simp [Ty.Lab])
  · exact .perform (o := 0) (by simp [exSig]) (.val .unitV)
      (.unitV discard_empty discardR_empty) (by simp) (Mode.le_refl _)
  · refine .consume (.var 0) (.var (mx := .linear) rfl ?_ discardR_empty (Mode.le_refl _))
    intro i t m other found
    match i with
    | 0 => exact absurd rfl other
    | 1 => simp [Ctx.ext] at found; rw [← found.2]; decide
    | i + 2 => simp [Ctx.ext, Ctx.empty] at found
  · intro op valid
    cases op with
    | zero => rfl
    | succ op => simp [exSig] at valid
  · intro op clause found
    cases op with
    | zero =>
      simp only [nthC, Option.some.injEq] at found
      subst clause
      refine .consume (.var 1) (.var (mx := .linear) rfl ?_ discardR_empty (Mode.le_refl _))
      intro i t m other included
      match i with
      | 0 => simp [clauseCtx, Ctx.ext, exSig, RMode.toMode] at included; rw [← included.2]; decide
      | 1 => exact absurd rfl other
      | 2 => simp [clauseCtx, Ctx.ext, exSig, Ty.kind] at included; rw [← included.2]; decide
      | i + 3 => simp [clauseCtx, Ctx.ext, Ctx.empty] at included
    | succ op => simp [nthC] at found

private def afterAbort (live : RCtx) (counter : Nat) : RCtx :=
  ((live.set counter (some .hdl)).set (counter + 1) (some (.kont .affine))).set counter none

private def abortActions (counter : Nat) : List Act :=
  [.mint counter, .silent, .capture (counter + 1) .affine, .consume counter]

private theorem abort_in_store (label counter : Nat) (live : RCtx) :
    Steps exSig ⟨abortingHandler label, live, counter⟩ (abortActions counter)
      ⟨.unitV, afterAbort live counter, counter + 2⟩ := by
  apply Steps.cons (Step.ctx (.letC .hole _) Head.mint)
  apply Steps.cons (Step.ctx .hole (Head.letV (.hdlV counter)))
  refine Steps.cons (Step.ctx .hole
    (Head.capture (E := .hole) (o := 0) trivial .unitV (.hdlV counter) rfl)) ?_
  apply Steps.cons (Step.ctx .hole (Head.consume (by simp [RCtx.set])))
  exact .refl _

private theorem aborting_handler_steps (label : Nat) : ∃ live next,
    Steps exSig ⟨abortingHandler label, RCtx.empty, 0⟩
      [.mint 0, .silent, .capture 1 .affine, .consume 0] ⟨.unitV, live, next⟩ :=
  ⟨_, _, abort_in_store label 0 RCtx.empty⟩

theorem ordered_aborting_handler_exhausts (label : Nat) :
    ∃ live next, Transitions exSig everyStep closureGuardModes
      ⟨⟨⟨abortingHandler label, RCtx.empty, 0⟩, [resourceGhost]⟩, []⟩
      [.mint 0, .silent, .capture 1 .affine, .consume 0] ⟨⟨⟨.unitV, live, next⟩, []⟩, []⟩ ∧
      relCount 0 [.mint 0, .silent, .capture 1 .affine, .consume 0] = 1 := by
  obtain ⟨live, next, runtime⟩ := aborting_handler_steps label
  have ordered : Vesper.OrderedContexts.Typed []
      (guardEvents closureGuardModes [.mint 0, .silent, .capture 1 .affine, .consume 0]) [] :=
    .acquire (by simp) (.release (.done []))
  have run : Transitions exSig everyStep closureGuardModes
      ⟨⟨⟨abortingHandler label, RCtx.empty, 0⟩, [resourceGhost]⟩, []⟩
      [.mint 0, .silent, .capture 1 .affine, .consume 0] ⟨⟨⟨.unitV, live, next⟩, []⟩, []⟩ :=
    unified_ghost_erasure_bisimulation.mpr ⟨runtime, ordered⟩
  have exhausted := unified_total_linear_exhaustion (aborting_handler_typed label)
    (by simp) run (Or.inl IsVal.unitV)
  exact ⟨live, next, run, exhausted.2.1 0 (Or.inl (by simp))⟩

namespace HandlerEntry

open Vesper.Metatheory.Labels (LCtx)

/-- A closed handler template is checked at every label the supply may
choose. The chosen label is excluded from the result type and outward row. -/
structure Template (Sig : Nat → EffSig) (ty : Ty) (mode : Mode) (row : Row) where
  firstLabel : Nat
  signature : Vesper.Metatheory.Labels.Sig
  specialize : Nat → Expr
  checked : ∀ label, firstLabel ≤ label →
    HasType Sig Ctx.empty RCtx.empty (specialize label) ty mode row
  noEscape : ∀ label, firstLabel ≤ label → ¬ ty.Lab label ∧ .user label ∉ row

structure Supply where
  allocated : LCtx
  next : Nat
  fresh : allocated.Fresh next

def Supply.reserve (supply : Supply) (signature : Vesper.Metatheory.Labels.Sig) : Supply :=
  ⟨supply.allocated.ext supply.next signature, supply.next + 1, LCtx.fresh_ext supply.fresh signature⟩

/-- Every enclosing handler must already own a label in the current supply. -/
noncomputable def AllocatedContext (allocated : LCtx) : EC → Prop
  | .hole => True
  | .letC context _ => AllocatedContext allocated context
  | .handleC label _ context _ _ =>
    (∃ signature, allocated label = some signature) ∧ AllocatedContext allocated context

theorem fresh_for_context (supply : Supply) (context : EC)
    (allocated : AllocatedContext supply.allocated context) :
    context.Free (.user supply.next) := by
  induction context with
  | hole => trivial
  | letC _ _ ih => exact ih allocated
  | handleC label _ _ _ _ ih =>
    obtain ⟨⟨signature, found⟩, inner⟩ := allocated
    refine ⟨?_, ih inner⟩
    intro equal
    exact Vesper.Metatheory.Labels.gen_label_fresh supply.fresh found (Label.user.inj equal).symm

/-- Contexts are checked from the hole outwards. A let frame supplies its
own resources and resumption bound. A handler frame checks its state,
return branch and every clause, including label discharge. -/
inductive ContextTyping (Sig : Nat → EffSig) (input : Ty) (usage : Mode) (effects : Row) :
    EC → RCtx → Ty → Mode → Row → Prop where
  | hole : ContextTyping Sig input usage effects .hole RCtx.empty input usage effects
  | letC :
      ContextTyping Sig input usage effects inner inside bound boundMode boundRow →
      SplitR live inside outside →
      HasType Sig (Ctx.empty.ext (bound, boundMode)) outside body ty mode bodyRow →
      FrameOK Ctx.empty outside (res Sig boundRow) →
      RowSub boundRow row → RowSub bodyRow row →
      ContextTyping Sig input usage effects (.letC inner body) live ty mode row
  | handleC :
      ContextTyping Sig input usage effects inner inside bodyType bodyMode bodyRow →
      IsAtom state → SplitR live outside inside →
      HasType Sig Ctx.empty outside state stateType stateMode clauseRow →
      Mode.Le stateMode (res Sig clauseRow).toMode →
      RowSub bodyRow (.user label :: clauseRow) →
      HasType Sig (Ctx.two (bodyType, bodyMode) (stateType, stateMode))
        RCtx.empty ret ty mode clauseRow →
      (∀ op, op < (Sig label).nops → (nthC clauses op).isSome) →
      (∀ op clause, nthC clauses op = some clause →
        HasType Sig (clauseCtx Sig Ctx.empty label op stateType stateMode ty mode clauseRow)
          RCtx.empty clause ty mode clauseRow) →
      RowSub clauseRow row → .user label ∉ clauseRow → ¬ ty.Lab label →
      ContextTyping Sig input usage effects (.handleC label state inner ret clauses) live ty mode row

theorem ContextTyping.plug_typed
    (checked : ContextTyping Sig input usage effects context live ty mode row)
    (body : HasType Sig Ctx.empty RCtx.empty expression input usage effects) :
    HasType Sig Ctx.empty live (plug context expression) ty mode row := by
  induction checked with
  | hole => exact body
  | letC _ split rest frame left right ih =>
    exact .letE (split_left_all _) split ih rest frame left right
  | handleC _ atom split state bound sub ret total clauses outer lacks escape ih =>
    exact .handle atom (split_left_all _) (split_left_all _) allCopy_empty split state bound
      ih sub ret total clauses outer lacks escape

/-- A pending installation carries the live evaluator context and its store. -/
structure ContextualTemplate (Sig : Nat → EffSig) (ty : Ty) (mode : Mode) (row : Row) where
  holeType : Ty
  holeMode : Mode
  holeRow : Row
  template : Template Sig holeType holeMode holeRow
  context : EC
  live : RCtx
  counter : Nat
  ghosts : List CheckedGhost
  guards : List GuardId
  checked : ContextTyping Sig holeType holeMode holeRow context live ty mode row

def contextualState (site : ContextualTemplate Sig ty mode row) (supply : Supply) : Configuration :=
  ⟨⟨⟨plug site.context (site.template.specialize supply.next), site.live, site.counter⟩,
    site.ghosts⟩, site.guards⟩

theorem contextual_state_typed (site : ContextualTemplate Sig ty mode row) (supply : Supply)
    (bound : site.template.firstLabel ≤ supply.next) (fresh : Fresh site.live site.counter)
    (ordered : OrderSafe Sig modes (contextualState site supply).annotated.runtime site.guards)
    (guards : GuardsLive modes (contextualState site supply)) :
    Typed Sig modes (contextualState site supply) ty mode row :=
  ⟨⟨site.checked.plug_typed (site.template.checked _ bound), fresh⟩, ordered, guards⟩

inductive EntryState (Sig : Nat → EffSig) (ty : Ty) (mode : Mode) (row : Row) where
  | pending (template : Template Sig ty mode row) (supply : Supply) (ghosts : List CheckedGhost)
  | contextual (site : ContextualTemplate Sig ty mode row) (supply : Supply)
  | running (supply : Supply) (configuration : Configuration)

def initialState (template : Template Sig ty mode row) (supply : Supply) (ghosts : List CheckedGhost) :
    Configuration :=
  ⟨⟨⟨template.specialize supply.next, RCtx.empty, 0⟩, ghosts⟩, []⟩

inductive EntryStep (Sig : Nat → EffSig) (instrument : Instrumentation) (modes : GuardModes)
    (ty : Ty) (mode : Mode) (row : Row) : EntryState Sig ty mode row → Option Act → EntryState Sig ty mode row → Prop where
  | install : template.firstLabel ≤ supply.next →
      EntryStep Sig instrument modes ty mode row (.pending template supply ghosts) none
        (.running (supply.reserve template.signature) (initialState template supply ghosts))
  | installContext : site.template.firstLabel ≤ supply.next →
      AllocatedContext supply.allocated site.context →
      EntryStep Sig instrument modes ty mode row (.contextual site supply) none
        (.running (supply.reserve site.template.signature) (contextualState site supply))
  | runtime : Transition Sig instrument modes before action after →
      EntryStep Sig instrument modes ty mode row (.running supply before) action (.running supply after)

theorem install_is_typed (template : Template Sig ty mode row) (supply : Supply)
    (bound : template.firstLabel ≤ supply.next) (ghosts : List CheckedGhost) :
    WellTyped Sig (initialState template supply ghosts).annotated ty mode row ∧
      ¬ ty.Lab supply.next ∧ .user supply.next ∉ row :=
  ⟨⟨template.checked _ bound, fun _ _ => rfl⟩, template.noEscape _ bound⟩

/-- Before installation, the pending template must satisfy order typing at
the selected fresh label. After installation, the ordinary configuration
judgment carries typing, ordering and live guards through runtime steps. -/
inductive EntryTyped (Sig : Nat → EffSig) (modes : GuardModes) (ty : Ty) (mode : Mode) (row : Row) :
    EntryState Sig ty mode row → Prop where
  | pending (bound : template.firstLabel ≤ supply.next)
      (ordered : OrderSafe Sig modes (initialState template supply ghosts).annotated.runtime []) :
      EntryTyped Sig modes ty mode row (.pending template supply ghosts)
  | contextual (bound : site.template.firstLabel ≤ supply.next)
      (allocated : AllocatedContext supply.allocated site.context)
      (fresh : Fresh site.live site.counter)
      (ordered : OrderSafe Sig modes (contextualState site supply).annotated.runtime site.guards)
      (guards : GuardsLive modes (contextualState site supply)) :
      EntryTyped Sig modes ty mode row (.contextual site supply)
  | running (typed : Typed Sig modes configuration ty mode row) :
      EntryTyped Sig modes ty mode row (.running supply configuration)

theorem entry_progress (typed : EntryTyped Sig modes ty mode row state)
    (closed : ∀ label, Label.user label ∉ row) :
    (∃ supply configuration, state = .running supply configuration ∧ Ready configuration.annotated ∧
      (IsVal configuration.annotated.runtime.e ∨ configuration.annotated.runtime.e = .abort)) ∨
      ∃ action after, EntryStep Sig instrument modes ty mode row state action after := by
  cases typed with
  | pending bound _ => exact .inr ⟨none, _, .install bound⟩
  | contextual bound allocated _ _ _ => exact .inr ⟨none, _, .installContext bound allocated⟩
  | running typed =>
    rcases unified_progress (instrument := instrument) typed closed with done | ⟨action, after, step⟩
    · exact .inl ⟨_, _, rfl, done⟩
    · exact .inr ⟨action, _, .runtime step⟩

theorem entry_preservation (step : EntryStep Sig instrument modes ty mode row before action after)
    (typed : EntryTyped Sig modes ty mode row before) : EntryTyped Sig modes ty mode row after := by
  cases step with
  | install bound =>
    cases typed with
    | pending _ ordered =>
      refine .running ⟨(install_is_typed _ _ bound _).1, ordered, ?_⟩
      exact ⟨List.nodup_nil, by simp [initialState]⟩
  | installContext bound _ =>
    cases typed with
    | contextual _ _ fresh ordered guards =>
      exact .running (contextual_state_typed _ _ bound fresh ordered guards)
  | runtime step =>
    cases typed with
    | running typed => exact .running (unified_preservation step typed)

/-- A typed pending handler installs at a fresh label and lifts a terminal
erased execution to a clocked, typed execution with no live ordered guards. -/
theorem installed_handler_terminal_run
    (template : Template Sig ty .copy row) (supply : Supply) (ghosts : List CheckedGhost)
    (typed : EntryTyped Sig modes ty .copy row (.pending template supply ghosts))
    (closed : ∀ label, Label.user label ∉ row)
    (run : Steps Sig (initialState template supply ghosts).annotated.runtime actions after)
    (finished : IsVal after.e ∨ after.e = .abort)
    (fits : actions.length ≤ budget) :
    let installed := initialState template supply ghosts
    let final : Configuration := ⟨⟨after, []⟩, []⟩
    EntryStep Sig instrument modes ty .copy row (.pending template supply ghosts) none
      (.running (supply.reserve template.signature) installed) ∧
    ClockedTransitions Sig instrument modes budget installed actions (budget - actions.length) final ∧
    EntryTyped Sig modes ty .copy row (.running (supply.reserve template.signature) final) ∧
    ¬ ty.Lab supply.next ∧ .user supply.next ∉ row ∧
    (∀ resource, (Act.mint resource ∈ actions ∨ Act.capture resource .linear ∈ actions) →
      relCount resource actions = 1) ∧
    (∀ guard, Vesper.OrderedContexts.releases guard (guardEvents modes actions) =
      Vesper.OrderedContexts.acquisitions guard (guardEvents modes actions)) := by
  cases typed with
  | pending bound ordered =>
    obtain ⟨guards, checked⟩ := ordered actions after run
    have lifted : Transitions Sig instrument modes (initialState template supply ghosts) actions
        ⟨⟨after, []⟩, guards⟩ :=
      unified_ghost_erasure_bisimulation.mpr ⟨run, checked⟩
    obtain ⟨empty, resources, balances⟩ :=
      unified_total_linear_exhaustion (template.checked supply.next bound) closed lifted finished
    subst guards
    have clocked := clocked_transitions_iff.mpr ⟨lifted, Nat.add_sub_of_le fits⟩
    have installed := install_is_typed template supply bound ghosts
    have initialTyped : Typed Sig modes (initialState template supply ghosts) ty .copy row :=
      ⟨installed.1, ordered, List.nodup_nil, by simp [initialState]⟩
    exact ⟨.install bound, clocked, .running (clocked_preservation clocked initialTyped),
      installed.2.1, installed.2.2, resources, balances⟩

theorem install_keeps_other_instances (supply : Supply)
    (signature previous : Vesper.Metatheory.Labels.Sig) {label : Nat}
    (allocated : supply.allocated label = some previous) :
    label ≠ supply.next ∧
      (supply.reserve signature).allocated label = some previous ∧
      (supply.reserve signature).allocated supply.next = some signature := by
  have distinct := Vesper.Metatheory.Labels.gen_label_fresh supply.fresh allocated
  exact ⟨distinct, by simpa only [Supply.reserve, LCtx.ext_other signature distinct] using allocated,
    LCtx.ext_self supply.allocated supply.next signature⟩

theorem contextual_install_fresh_and_preserves_store
    (step : EntryStep Sig instrument modes ty mode row (.contextual site supply) action after) :
    site.context.Free (.user supply.next) ∧
    action = none ∧
    ∃ installed, after = .running (supply.reserve site.template.signature) installed ∧
      installed.annotated.runtime.live = site.live ∧
      installed.annotated.runtime.next = site.counter ∧
      installed.annotated.pending = site.ghosts ∧ installed.guards = site.guards := by
  cases step with
  | installContext _ allocated =>
    exact ⟨fresh_for_context supply site.context allocated, rfl, _, rfl, rfl, rfl, rfl, rfl⟩

theorem contextual_install_rejects_unallocated_handler
    (missing : ¬ AllocatedContext supply.allocated site.context) :
    ¬ EntryStep Sig instrument modes ty mode row (.contextual site supply) action after := by
  intro step
  cases step with
  | installContext _ allocated => exact missing allocated

/-- A completed run after contextual installation releases the linear owners
of the surrounding frame as well as those allocated after installation. -/
theorem contextual_terminal_run_exhausts
    (typed : EntryTyped Sig modes ty .copy row (.contextual site supply))
    (closed : ∀ label, Label.user label ∉ row)
    (run : Transitions Sig instrument modes (contextualState site supply) actions ⟨after, final⟩)
    (finished : IsVal after.runtime.e ∨ after.runtime.e = .abort) :
    final = [] ∧
    (∀ resource, ((∃ entry, site.live resource = some entry ∧ entry.q = .linear) ∨
      Act.mint resource ∈ actions ∨ Act.capture resource .linear ∈ actions) →
      relCount resource actions = 1) ∧
    (∀ guard, Vesper.OrderedContexts.releases guard (guardEvents modes actions) =
      site.guards.count guard + Vesper.OrderedContexts.acquisitions guard (guardEvents modes actions)) := by
  cases typed with
  | contextual bound _ fresh ordered guards =>
    exact unified_linear_exhaustion_from_store (contextual_state_typed _ _ bound fresh ordered guards).1
      guards closed run finished

/-- A contextual installation and a completed erased execution lift to a
single typed run with the same runtime actions and an exact clock balance. -/
theorem contextual_install_terminal_run
    (typed : EntryTyped Sig modes ty .copy row (.contextual site supply))
    (closed : ∀ label, Label.user label ∉ row)
    (run : Steps Sig (contextualState site supply).annotated.runtime actions after)
    (finished : IsVal after.e ∨ after.e = .abort)
    (fits : actions.length ≤ budget) :
    let installed := contextualState site supply
    let reserved := supply.reserve site.template.signature
    let final : Configuration := ⟨⟨after, []⟩, []⟩
    EntryStep Sig instrument modes ty .copy row (.contextual site supply) none
      (.running reserved installed) ∧
    ClockedTransitions Sig instrument modes budget installed actions (budget - actions.length) final ∧
    EntryTyped Sig modes ty .copy row (.running reserved final) ∧
    (∀ resource, ((∃ entry, site.live resource = some entry ∧ entry.q = .linear) ∨
      Act.mint resource ∈ actions ∨ Act.capture resource .linear ∈ actions) →
      relCount resource actions = 1) ∧
    (∀ guard, Vesper.OrderedContexts.releases guard (guardEvents modes actions) =
      site.guards.count guard + Vesper.OrderedContexts.acquisitions guard (guardEvents modes actions)) := by
  cases typed with
  | contextual bound allocated fresh ordered guards =>
    have initialTyped := contextual_state_typed site supply bound fresh ordered guards
    obtain ⟨remainingGuards, checked⟩ := ordered actions after run
    have lifted : Transitions Sig instrument modes (contextualState site supply) actions
        ⟨⟨after, []⟩, remainingGuards⟩ :=
      unified_ghost_erasure_bisimulation.mpr ⟨run, checked⟩
    obtain ⟨empty, resources, balance⟩ :=
      unified_linear_exhaustion_from_store initialTyped.1 guards closed lifted finished
    subst remainingGuards
    have clocked := clocked_transitions_iff.mpr ⟨lifted, Nat.add_sub_of_le fits⟩
    exact ⟨.installContext bound allocated, clocked,
      .running (clocked_preservation clocked initialTyped), resources, balance⟩

/-- Successive installations extend the supply in order. -/
def Supply.reserveAll (supply : Supply) (signatures : List Vesper.Metatheory.Labels.Sig) : Supply :=
  signatures.foldl Supply.reserve supply

theorem reserveAll_next (supply : Supply) (signatures : List Vesper.Metatheory.Labels.Sig) :
    (supply.reserveAll signatures).next = supply.next + signatures.length := by
  induction signatures generalizing supply with
  | nil => rfl
  | cons signature rest ih =>
    change ((supply.reserve signature).reserveAll rest).next = _
    simp only [ih, Supply.reserve, List.length_cons]
    omega

theorem reserveAll_keeps_allocations (supply : Supply)
    (signatures : List Vesper.Metatheory.Labels.Sig) :
    supply.allocated.Sub (supply.reserveAll signatures).allocated := by
  intro label signature allocated
  induction signatures generalizing supply with
  | nil => exact allocated
  | cons next rest ih =>
    exact ih (supply.reserve next) (install_keeps_other_instances supply next signature allocated).2.1

/-- Each installation occupies its own offset from the original counter,
and looking it up after subsequent installations finds its exact signature. -/
theorem reserveAll_lookup (supply : Supply) (signatures : List Vesper.Metatheory.Labels.Sig)
    {offset : Nat} {signature : Vesper.Metatheory.Labels.Sig}
    (atOffset : signatures[offset]? = some signature) :
    (supply.reserveAll signatures).allocated (supply.next + offset) = some signature := by
  induction signatures generalizing supply offset with
  | nil => simp at atOffset
  | cons first rest ih =>
    cases offset with
    | zero =>
      simp only [List.getElem?_cons_zero, Option.some.injEq] at atOffset
      subst first
      exact reserveAll_keeps_allocations (supply.reserve signature) rest supply.next signature
        (LCtx.ext_self supply.allocated supply.next signature)
    | succ offset =>
      have kept := ih (supply.reserve first) (by simpa using atOffset)
      have counter : (supply.reserve first).next + offset = supply.next + (offset + 1) := by
        change (supply.next + 1) + offset = supply.next + (offset + 1)
        omega
      rw [counter] at kept
      exact kept

/-- Reservation preserves every earlier lookup, including unallocated gaps,
and its only allocations at or above the original counter are the batch
entries in their original order. -/
theorem reserveAll_allocated (supply : Supply) (signatures : List Vesper.Metatheory.Labels.Sig)
    (label : Nat) :
    (supply.reserveAll signatures).allocated label =
      if label < supply.next then supply.allocated label else signatures[label - supply.next]? := by
  by_cases older : label < supply.next
  · rw [ite_eq_left older]
    induction signatures generalizing supply with
    | nil => rfl
    | cons first rest ih =>
      change ((supply.reserve first).reserveAll rest).allocated label = supply.allocated label
      rw [ih (supply.reserve first) (by simpa [Supply.reserve] using Nat.lt_succ_of_lt older)]
      exact LCtx.ext_other first (Nat.ne_of_lt older)
  · rw [ite_eq_right older]
    have atOrAfter : supply.next ≤ label := by omega
    cases found : signatures[label - supply.next]? with
    | none =>
      apply (supply.reserveAll signatures).fresh
      rw [reserveAll_next]
      have beyond : signatures.length ≤ label - supply.next :=
        List.getElem?_eq_none_iff.mp found
      omega
    | some signature =>
      have allocated := reserveAll_lookup supply signatures found
      rwa [Nat.add_sub_of_le atOrAfter] at allocated

/-- Every label used by a batch is fresh in the surrounding, already
allocated handler context and remains associated with its own signature. -/
theorem reserveAll_context_labels
    (supply : Supply) (context : EC) (allocated : AllocatedContext supply.allocated context)
    (signatures : List Vesper.Metatheory.Labels.Sig) {offset : Nat}
    {signature : Vesper.Metatheory.Labels.Sig} (atOffset : signatures[offset]? = some signature) :
    context.Free (.user (supply.next + offset)) ∧
    (supply.reserveAll signatures).allocated (supply.next + offset) = some signature := by
  let later : Supply := ⟨supply.allocated, supply.next + offset,
    fun label bound => supply.fresh label (by omega)⟩
  exact ⟨fresh_for_context later context allocated, reserveAll_lookup supply signatures atOffset⟩

namespace Source

/-- Labels of the surrounding polymorphic handlers, in the same order as
the lexical source context's frame list. -/
noncomputable def frames : EC → List Nat
  | .hole => []
  | .letC inner _ => frames inner
  | .handleC label _ inner _ _ => label :: frames inner

private theorem allocated_of_frames (context : EC)
    (declared : ∀ label ∈ frames context, ∃ signature, allocated label = some signature) :
    AllocatedContext allocated context := by
  induction context with
  | hole => trivial
  | letC _ _ ih => exact ih declared
  | handleC label _ _ _ _ ih =>
    exact ⟨declared label (List.mem_cons_self ..),
      ih (fun _ h => declared _ (List.mem_cons_of_mem _ h))⟩

/-- Every finite lexical execution has the same counter and signature
table as a batch of successive reservations in the one-shot machine.
This holds even for initial tables with gaps. -/
theorem source_steps_reserve (supply : Supply)
    (typed : Vesper.Metatheory.Labels.HasType supply.allocated [] source sourceTy effects)
    (run : Vesper.Metatheory.Labels.Steps source supply.next after counter) :
    ∃ signatures, (supply.reserveAll signatures).next = counter ∧
      Vesper.Metatheory.Labels.HasType (supply.reserveAll signatures).allocated [] after sourceTy effects := by
  generalize start : supply.next = first at run
  induction run generalizing supply with
  | refl => exact ⟨[], start, typed⟩
  | step step _ ih =>
    subst_vars
    obtain ⟨_, change, _, _, mid⟩ :=
      Vesper.Metatheory.Labels.preservation_exact supply.fresh typed step
    cases change with
    | unchanged => exact ih supply mid rfl
    | generated signature =>
      obtain ⟨later, count, final⟩ := ih (supply.reserve signature) mid rfl
      exact ⟨signature :: later, count, final⟩

/-- Inversion of a real lexical redex supplies the exact signature used
by its generation step. A target template with that signature and the same
surrounding frame labels needs no extra premise about enclosing allocations. -/
theorem generation_request (supply : Supply)
    (typed : Vesper.Metatheory.Labels.HasType supply.allocated []
      (Vesper.Metatheory.Labels.plug outer (.handle body ret clause)) sourceTy effects) :
    let generated := Vesper.Metatheory.Labels.plug outer
      (.hnd supply.next (Vesper.Metatheory.Labels.subst 0 (.lbl supply.next) body) ret clause)
    ∃ signature,
      Vesper.Metatheory.Labels.Step (Vesper.Metatheory.Labels.plug outer (.handle body ret clause))
        supply.next generated (supply.reserve signature).next ∧
      Vesper.Metatheory.Labels.HasType (supply.reserve signature).allocated [] generated sourceTy effects ∧
      ∀ site : ContextualTemplate Sig ty mode row,
        site.template.signature = signature → frames site.context = outer.frames →
        site.template.firstLabel ≤ supply.next →
        site.context.Free (.user supply.next) ∧
        EntryStep Sig instrument modes ty mode row (.contextual site supply) none
          (.running (supply.reserve signature) (contextualState site supply)) := by
  intro generated
  have step : Vesper.Metatheory.Labels.Step
      (Vesper.Metatheory.Labels.plug outer (.handle body ret clause))
      supply.next generated (supply.next + 1) :=
    .ctx (E := outer) .gen
  generalize successor : supply.next + 1 = next at step
  obtain ⟨_, allocation, _, _, preserved⟩ :=
    Vesper.Metatheory.Labels.preservation_exact supply.fresh typed step
  cases allocation with
  | unchanged => omega
  | generated signature =>
    refine ⟨signature, step, preserved, ?_⟩
    intro site matching same ready
    have declared : AllocatedContext supply.allocated site.context := by
      apply allocated_of_frames
      intro label member
      rw [same] at member
      exact Vesper.Metatheory.Labels.frame_signature typed member
    subst signature
    exact ⟨fresh_for_context supply _ declared, .installContext ready declared⟩

end Source

private def affineTemplate : Template exSig .unit .copy [] where
  firstLabel := 1
  signature := ⟨.unit, .nat⟩
  specialize label := abortingHandler (label - 1)
  checked label _ := aborting_handler_typed (label - 1)
  noEscape := by simp [Ty.Lab]

private def firstSupply : Supply := ⟨LCtx.empty, 1, LCtx.empty_fresh 1⟩

/-- Installing an affine instance allocates the label used by both the
handler and its operation. An enclosing instance retains its own label. -/
theorem affine_install_uses_reserved_label (supply : Supply) (ready : 1 ≤ supply.next)
    (oldSignature : Vesper.Metatheory.Labels.Sig) (existing : supply.allocated old = some oldSignature) :
    let next := supply.reserve affineTemplate.signature
    let initial := initialState affineTemplate supply []
    EntryStep exSig everyStep closureGuardModes .unit .copy []
      (.pending affineTemplate supply []) none (.running next initial) ∧
    next.allocated supply.next = some affineTemplate.signature ∧
    next.allocated old = some oldSignature ∧ old ≠ supply.next ∧
    initial.annotated.runtime.e =
      .letE .mint (.handle supply.next (.var 0) (.perform supply.next 0 .unitV)
        (.consume (.var 0)) (.ccons (.consume (.var 1)) .cnil)) := by
  obtain ⟨distinct, kept, added⟩ := install_keeps_other_instances supply affineTemplate.signature
    oldSignature existing
  refine ⟨.install ready, added, kept, distinct, ?_⟩
  simp [initialState, affineTemplate, abortingHandler, Nat.sub_add_cancel ready]

theorem two_affine_instances_allocate_distinct_labels :
    let second := firstSupply.reserve affineTemplate.signature
    let third := second.reserve affineTemplate.signature
    EntryStep exSig everyStep closureGuardModes .unit .copy []
      (.pending affineTemplate firstSupply []) none (.running second (initialState affineTemplate firstSupply [])) ∧
    EntryStep exSig everyStep closureGuardModes .unit .copy []
      (.pending affineTemplate second []) none (.running third (initialState affineTemplate second [])) ∧
    firstSupply.next ≠ second.next ∧
    third.allocated firstSupply.next = some affineTemplate.signature ∧
    third.allocated second.next = some affineTemplate.signature := by
  exact ⟨.install (by decide), .install (by decide), by decide, rfl, rfl⟩

private noncomputable def appendContext : EC → EC → EC
  | .hole, inner => inner
  | .letC outer body, inner => .letC (appendContext outer inner) body
  | .handleC label state outer ret clauses, inner =>
    .handleC label state (appendContext outer inner) ret clauses

private theorem appendContext_plug (outer inner : EC) (expression : Expr) :
    plug (appendContext outer inner) expression = plug outer (plug inner expression) := by
  induction outer <;> simp_all [appendContext, plug]

private def contextualize (outer : EC) (state : Conf) : Conf :=
  { state with e := plug outer state.e }

private theorem contextualize_step (outer : EC) (step : Step Sig before action after) :
    Step Sig (contextualize outer before) action (contextualize outer after) := by
  cases step with
  | ctx inner head =>
    simpa only [contextualize, appendContext_plug] using Step.ctx (appendContext outer inner) head

private theorem contextualize_steps (outer : EC) (run : Steps Sig before actions after) :
    Steps Sig (contextualize outer before) actions (contextualize outer after) := by
  induction run with
  | refl => exact .refl _
  | cons step _ ih => exact .cons (contextualize_step outer step) ih

private def enclosingHandler : EC :=
  .handleC 1 .unitV .hole (.var 1) (.ccons .unitV .cnil)

private theorem enclosing_handler_context :
    ContextTyping exSig .unit .copy [] enclosingHandler RCtx.empty .unit .copy [] := by
  refine .handleC (clauseRow := []) (stateType := .unit) (stateMode := .copy)
    .hole (.val .unitV) (splitR_empty_left _)
    (.unitV discard_empty discardR_empty) (Mode.copy_le _) (by simp [RowSub])
    ?_ ?_ ?_ (rowSub_refl _) (by simp) (by simp [Ty.Lab])
  · refine .var (mx := .copy) rfl ?_ discardR_empty (Mode.le_refl _)
    intro i t m other found
    match i with
    | 0 => simp [Ctx.two, Ctx.ext] at found; rw [← found.2]; decide
    | 1 => exact absurd rfl other
    | i + 2 => simp [Ctx.two, Ctx.one, Ctx.ext, Ctx.empty] at found
  · intro op valid
    cases op with
    | zero => rfl
    | succ op => simp [exSig] at valid
  · intro op clause found
    cases op with
    | zero =>
      simp only [nthC, Option.some.injEq] at found
      subst clause
      refine .unitV ?_ discardR_empty
      intro i t m included
      match i with
      | 0 => simp [clauseCtx, Ctx.ext, exSig, RMode.toMode] at included; rw [← included.2]; decide
      | 1 => simp [clauseCtx, Ctx.ext] at included; rw [← included.2]; decide
      | 2 => simp [clauseCtx, Ctx.ext, exSig, Ty.kind] at included; rw [← included.2]; decide
      | i + 3 => simp [clauseCtx, Ctx.ext, Ctx.empty] at included
    | succ op => simp [nthC] at found

private def nestedTemplate : Template exSig .unit .copy [] where
  firstLabel := 2
  signature := affineTemplate.signature
  specialize label := plug enclosingHandler (abortingHandler (label - 1))
  checked label _ := enclosing_handler_context.plug_typed (aborting_handler_typed (label - 1))
  noEscape := by simp [Ty.Lab]

/-- A checked installation under an existing handler uses the next label,
leaving the enclosing handler's label allocated. The newly installed
handler's affine clause consumes its state inside that context. -/
theorem nested_installation_runs :
    let second := firstSupply.reserve affineTemplate.signature
    let third := second.reserve nestedTemplate.signature
    EntryStep exSig everyStep closureGuardModes .unit .copy []
      (.pending nestedTemplate second []) none (.running third (initialState nestedTemplate second [])) ∧
    ∃ live next, Transitions exSig everyStep closureGuardModes (initialState nestedTemplate second [])
      [.mint 0, .silent, .capture 1 .affine, .consume 0]
      ⟨⟨⟨plug enclosingHandler .unitV, live, next⟩, []⟩, []⟩ := by
  refine ⟨.install (by decide), ?_⟩
  obtain ⟨live, next, run⟩ := aborting_handler_steps 1
  refine ⟨live, next, unified_ghost_erasure_bisimulation.mpr
    ⟨contextualize_steps enclosingHandler run, ?_⟩⟩
  change Vesper.OrderedContexts.Typed [] [.acquire 0, .release 0] []
  exact .acquire (by simp) (.release (.done []))

private def enclosingSite : ContextualTemplate exSig .unit .copy [] where
  holeType := .unit
  holeMode := .copy
  holeRow := []
  template := affineTemplate
  context := enclosingHandler
  live := RCtx.empty
  counter := 0
  ghosts := []
  guards := []
  checked := enclosing_handler_context

/-- Installation directly fills the active hole under an allocated handler;
the installed term runs the inner clause and resumes in the outer context. -/
theorem contextual_installation_runs :
    let supply := firstSupply.reserve affineTemplate.signature
    let installed := contextualState enclosingSite supply
    EntryStep exSig everyStep closureGuardModes .unit .copy [] (.contextual enclosingSite supply) none
      (.running (supply.reserve affineTemplate.signature) installed) ∧
    WellTyped exSig installed.annotated .unit .copy [] ∧
    ∃ live next, Transitions exSig everyStep closureGuardModes installed
      [.mint 0, .silent, .capture 1 .affine, .consume 0]
      ⟨⟨⟨plug enclosingHandler .unitV, live, next⟩, []⟩, []⟩ := by
  refine ⟨.installContext (by decide) ⟨⟨affineTemplate.signature, rfl⟩, trivial⟩, ?_, ?_⟩
  · exact ⟨enclosing_handler_context.plug_typed (aborting_handler_typed 1), fun _ _ => rfl⟩
  · exact nested_installation_runs.2

namespace Source

/-- A handled, aborting unit request. The lexical body invokes the
capability bound by the surrounding handler and the clause discards the
affine resumption. -/
def affineAbort : Vesper.Metatheory.Labels.Expr :=
  .handle (.perform (.var 0) .unit) .unit .unit

private theorem abort_typed (allocated : LCtx) (effects : Vesper.Metatheory.Labels.Row) :
    Vesper.Metatheory.Labels.HasType allocated [] affineAbort .unit effects := by
  refine .handle (s := Vesper.Metatheory.Labels.opSig) (τ := .nat) (εh := [])
    (fun label _ => ?_) .unit .unit (fun _ member => by cases member)
  exact .perform (.var rfl) .unit (LCtx.ext_self _ _ _) (List.mem_cons_self ..)

private theorem abort_steps (outer : Vesper.Metatheory.Labels.EC) (counter : Nat) :
    Vesper.Metatheory.Labels.Steps (Vesper.Metatheory.Labels.plug outer affineAbort) counter
      (Vesper.Metatheory.Labels.plug outer .unit) (counter + 1) := by
  unfold affineAbort
  refine .step (.ctx (E := outer) .gen) ?_
  exact .step (.ctx (E := outer)
    (.capture (ι := counter) (E := .hole) (r := .unit) (c := .unit) .unit (by simp
      [Vesper.Metatheory.Labels.EC.frames]))) .refl

def abortSite (context : EC) (live : RCtx) (counter : Nat) (guards : List GuardId)
    (pending : List CheckedGhost)
    (checked : ContextTyping exSig .unit .copy [] context live ty mode row) :
    ContextualTemplate exSig ty mode row where
  holeType := .unit
  holeMode := .copy
  holeRow := []
  template := affineTemplate
  context := context
  live := live
  counter := counter
  ghosts := pending
  guards := guards
  checked := checked

/-- The lexical generation and capture reduce to the enclosing unit hole.
The one-shot handler installs at the same fresh label, mints and consumes its
state, and returns to the corresponding runtime hole. It leaves the outer
guard stack unchanged, including when the state handle itself is ordered. -/
theorem affine_abort_correspondence (supply : Supply) (ready : 1 ≤ supply.next)
    (outer : Vesper.Metatheory.Labels.EC)
    (source : Vesper.Metatheory.Labels.HasType supply.allocated []
      (Vesper.Metatheory.Labels.plug outer .unit) sourceType sourceEffects)
    (same : frames context = outer.frames)
    (checked : ContextTyping exSig .unit .copy [] context live ty mode row)
    (fresh : Fresh live counter) (pending : List CheckedGhost)
    (held : GuardsLive modes ⟨⟨⟨plug context .unitV, live, counter⟩, pending⟩, guards⟩) :
    let site := abortSite context live counter guards pending checked
    let installed := contextualState site supply
    let reserved := supply.reserve Vesper.Metatheory.Labels.opSig
    let result : Configuration :=
      ⟨⟨⟨plug context .unitV, afterAbort live counter, counter + 2⟩, []⟩, guards⟩
    Vesper.Metatheory.Labels.HasType supply.allocated []
      (Vesper.Metatheory.Labels.plug outer affineAbort) sourceType sourceEffects ∧
    Vesper.Metatheory.Labels.Steps (Vesper.Metatheory.Labels.plug outer affineAbort) supply.next
      (Vesper.Metatheory.Labels.plug outer .unit) reserved.next ∧
    Vesper.Metatheory.Labels.HasType reserved.allocated []
      (Vesper.Metatheory.Labels.plug outer .unit) sourceType sourceEffects ∧
    context.Free (.user supply.next) ∧
    EntryStep exSig instrument modes ty mode row (.contextual site supply) none
      (.running reserved installed) ∧
    ClockedTransitions exSig instrument modes ((abortActions counter).length + ticks)
      installed (abortActions counter) ticks result ∧
    WellTyped exSig result.annotated ty mode row ∧ GuardsLive modes result ∧
    result.annotated.runtime.live counter = none ∧
    (∀ resource, resource < counter → result.annotated.runtime.live resource = live resource) := by
  intro site installed reserved result
  have allocated : AllocatedContext supply.allocated context := by
    apply allocated_of_frames
    intro label member
    rw [same] at member
    exact Vesper.Metatheory.Labels.frame_signature source member
  have extension : supply.allocated.Sub reserved.allocated :=
    LCtx.sub_ext _ (supply.fresh _ (Nat.le_refl _))
  have input : Vesper.Metatheory.Labels.HasType supply.allocated []
      (Vesper.Metatheory.Labels.plug outer affineAbort) sourceType sourceEffects := by
    obtain ⟨_, _, unitTyped, replace⟩ := Vesper.Metatheory.Labels.decompose outer source
    cases unitTyped
    exact replace _ [] _ (LCtx.sub_refl _) (abort_typed _ _)
  have runtime : Steps exSig installed.annotated.runtime (abortActions counter)
      result.annotated.runtime :=
    contextualize_steps context (abort_in_store (supply.next - 1) counter live)
  have available : counter ∉ guards := by
    intro member
    have occupied := (held.2 counter member).2
    exact absurd occupied (by simp [fresh counter (Nat.le_refl _)])
  have order : Vesper.OrderedContexts.Typed guards (guardEvents modes (abortActions counter)) guards := by
    cases ordered : orderedGuard modes counter <;>
      simp [guardEvents, abortActions, List.filterMap_cons, guardEvent, ordered]
    · exact .done _
    · exact .acquire available (.release (.done _))
  have clocked : ClockedTransitions exSig instrument modes ((abortActions counter).length + ticks)
      installed (abortActions counter) ticks result :=
    clocked_ghost_erasure_bisimulation.mpr ⟨runtime, order, rfl⟩
  have body : WellTyped exSig installed.annotated ty mode row :=
    ⟨checked.plug_typed (aborting_handler_typed _), fresh⟩
  refine ⟨input, abort_steps outer supply.next,
    Vesper.Metatheory.Labels.weaken_sig source extension,
    fresh_for_context supply context allocated, .installContext ready allocated, clocked,
    steps_pres runtime body, live_guards_along_run (clocked_transitions_iff.mp clocked).1 body held,
    by simp [result, afterAbort, RCtx.set], ?_⟩
  intro resource earlier
  simp [result, afterAbort, RCtx.set, Nat.ne_of_lt earlier, Nat.ne_of_lt (Nat.lt_succ_of_lt earlier)]

end Source

/-- A real lexical request under one existing handler fills a nonempty
runtime context. The fresh inner handle is also a LIFO guard. -/
theorem nested_affine_abort_correspondence :
    let outer := Vesper.Metatheory.Labels.EC.hnd 1 .hole (.var 0) .unit
    let supply := firstSupply.reserve Vesper.Metatheory.Labels.opSig
    let reserved := supply.reserve Vesper.Metatheory.Labels.opSig
    let installed := contextualState enclosingSite supply
    let result : Configuration := ⟨⟨⟨plug enclosingHandler .unitV, afterAbort RCtx.empty 0, 2⟩, []⟩, []⟩
    Vesper.Metatheory.Labels.HasType supply.allocated []
      (Vesper.Metatheory.Labels.plug outer Source.affineAbort) .unit [] ∧
    Vesper.Metatheory.Labels.Steps (Vesper.Metatheory.Labels.plug outer Source.affineAbort) supply.next
      (Vesper.Metatheory.Labels.plug outer .unit) reserved.next ∧
    EntryStep exSig everyStep closureGuardModes .unit .copy [] (.contextual enclosingSite supply)
      none (.running reserved installed) ∧
    ClockedTransitions exSig everyStep closureGuardModes (abortActions 0).length
      installed (abortActions 0) 0 result ∧
    Typed exSig closureGuardModes result .unit .copy [] := by
  intro outer supply reserved installed result
  have source : Vesper.Metatheory.Labels.HasType supply.allocated []
      (Vesper.Metatheory.Labels.plug outer .unit) .unit [] :=
    .hnd (εh := []) (s := Vesper.Metatheory.Labels.opSig) rfl .unit (.var rfl) .unit
      (Vesper.Metatheory.Labels.RowSub.refl _)
  obtain ⟨typed, run, _, _, install, clocked, final, _⟩ :=
    Source.affine_abort_correspondence (instrument := everyStep) (modes := closureGuardModes)
      (guards := []) (counter := 0) (ticks := 0)
      supply (by decide) outer source rfl enclosing_handler_context
      (fun _ _ => rfl) [] ⟨List.nodup_nil, by simp⟩
  exact ⟨typed, run, install, clocked, GuardTyping.single_guard_typing closure_guard_single final⟩

end HandlerEntry

structure Exchange where
  stored : PVal
  incoming : PVal
  root : PTy
  field : PTy
  path : Vesper.Metatheory.Places.Path
  storedTyped : Vesper.Metatheory.Places.VT stored root
  incomingTyped : Vesper.Metatheory.Places.VT incoming field
  valid : root.at path = some field

namespace Exchange

def before (exchange : Exchange) (context : EC) (live : RCtx) (next : Nat) : Conf :=
  ⟨plug context (.swap (encodeValue exchange.stored) exchange.path (encodeValue exchange.incoming)),
    live, next⟩

def after (exchange : Exchange) (context : EC) (live : RCtx) (next : Nat) : Conf :=
  ⟨plug context (.pair (encodeValue (exchange.stored.at exchange.path))
    (encodeValue (exchange.stored.set exchange.path exchange.incoming))), live, next⟩

theorem step (exchange : Exchange) (Sig : Nat → EffSig) (context : EC) (live : RCtx) (next : Nat) :
    Step Sig (exchange.before context live next) .silent (exchange.after context live next) :=
  contextual_exchange_step Sig context exchange.storedTyped exchange.incomingTyped exchange.valid live next

/-- The exchange takes one runtime step. Checked annotations may run on both
sides without affecting the updated root or the displaced owner. -/
theorem annotated_exchange (exchange : Exchange) (Sig : Nat → EffSig)
    (instrument : Instrumentation) (context : EC) (live : RCtx) (next : Nat)
    (pending : List CheckedGhost) :
    AnnotatedSteps Sig instrument ⟨exchange.before context live next, pending⟩
      [.silent] ⟨exchange.after context live next, []⟩ :=
  lift_runtime_steps (.cons (exchange.step Sig context live next) (.refl _)) pending

theorem preserved_typing (exchange : Exchange) (Sig : Nat → EffSig)
    (context : EC) (live : RCtx) (next : Nat) (pending : List CheckedGhost)
    {ty : Ty} {mode : Mode} {row : Row}
    (typed : WellTyped Sig ⟨exchange.before context live next, pending⟩ ty mode row) :
    WellTyped Sig ⟨exchange.after context live next, []⟩ ty mode row :=
  preservation (exchange.step Sig context live next) typed

theorem preserves_owners (exchange : Exchange) (id : Nat) :
    (exchange.stored.at exchange.path).cnt id +
      (exchange.stored.set exchange.path exchange.incoming).cnt id =
      exchange.stored.cnt id + exchange.incoming.cnt id :=
  exchange_preserves_each_handle exchange.storedTyped exchange.valid id

/-- The postcondition is evaluated at the pre-write snapshot. The same
exchange transition retains the displaced owner and leaves any live
second-class loans well typed under the mutable-place overlap premise. -/
theorem frame_snapshot (exchange : Exchange) (Sig : Nat → EffSig)
    (instrument : Instrumentation) (modes : GuardModes) (context : EC)
    (live : RCtx) (next : Nat) (pending : List CheckedGhost) (guards : List GuardId)
    (program : Vesper.Metatheory.Places.Prog) (stack : List Vesper.Metatheory.Places.Frame)
    (position localIndex : Nat)
    (P : Vesper.TypedPlaceRefinements.TypedValue exchange.root → Prop)
    (pre : P ⟨exchange.stored, exchange.storedTyped⟩)
    (atRoot : Vesper.Metatheory.Places.stGet stack position localIndex = exchange.stored)
    (well : Vesper.Metatheory.Places.StackOK program stack)
    (safe : ∀ i a location, Vesper.Metatheory.Places.slotAt stack i a = some location →
      location.pos = position → location.x = localIndex →
      Vesper.Metatheory.Places.Ovl location.path exchange.path →
      Vesper.Metatheory.Places.Pre location.path exchange.path) :
    ∃ snapshot : Vesper.TypedPlaceRefinements.TypedValue exchange.root,
      Transitions Sig instrument modes
        ⟨⟨exchange.before context live next, pending⟩, guards⟩ [.silent]
        ⟨⟨exchange.after context live next, []⟩, guards⟩ ∧
      snapshot.val = exchange.stored.set exchange.path exchange.incoming ∧
      Vesper.Metatheory.Places.stGet
        (Vesper.TypedPlaceRefinements.writeStack stack position localIndex exchange.path exchange.incoming)
        position localIndex = snapshot.val ∧
      Vesper.RefinementPlaces.Post (Vesper.TypedPlaceRefinements.valueLens exchange.path exchange.valid)
        (fun _ => ⟨exchange.incoming, exchange.incomingTyped⟩) P snapshot ∧
      Vesper.Metatheory.Places.StackOK program
        (Vesper.TypedPlaceRefinements.writeStack stack position localIndex exchange.path exchange.incoming) := by
  let original : Vesper.TypedPlaceRefinements.TypedValue exchange.root :=
    ⟨exchange.stored, exchange.storedTyped⟩
  let incoming : Vesper.TypedPlaceRefinements.TypedValue exchange.field :=
    ⟨exchange.incoming, exchange.incomingTyped⟩
  refine ⟨(Vesper.TypedPlaceRefinements.valueLens exchange.path exchange.valid).2 original incoming,
    lift_ordered (exchange.annotated_exchange Sig instrument context live next pending) (.done guards),
    rfl, ?_, ?_, ?_⟩
  · exact Vesper.TypedPlaceRefinements.stack_write_matches_lens stack position localIndex exchange.path
      exchange.valid original incoming atRoot
  · exact Vesper.TypedPlaceRefinements.typed_write_snapshot exchange.path exchange.valid
      (fun _ => incoming) P original pre
  · exact Vesper.TypedPlaceRefinements.stack_write_keeps_borrows program stack position localIndex
      exchange.path exchange.valid original incoming atRoot well safe

/-- An exchange into the left part of a split frame window cannot change an
observation in its right part. Indices refer to owned local slots in the
same frame, and the write uses the mutable-place stack setter. -/
theorem frame_split_right_unchanged (exchange : Exchange)
    (stack : List Vesper.Metatheory.Places.Frame) (position start width split : Nat)
    (localIndex observedIndex : Nat)
    (left : start ≤ localIndex ∧ localIndex < start + split)
    (right : start + split ≤ observedIndex ∧ observedIndex < start + width)
    (atRoot : Vesper.Metatheory.Places.stGet stack position localIndex = exchange.stored) :
    Vesper.Metatheory.Places.stGet
      (Vesper.TypedPlaceRefinements.writeStack stack position localIndex exchange.path exchange.incoming)
      position observedIndex =
      Vesper.Metatheory.Places.stGet stack position observedIndex := by
  open Vesper.Metatheory.Places in
  have initialized : VT ((stGet stack position localIndex).at exchange.path) exchange.field := by
    rw [atRoot]
    exact vt_at exchange.storedTyped exchange.valid
  have inStack := Vesper.Metatheory.Places.stGet_lt initialized
  have inFrame := Vesper.Metatheory.Places.get_lt (by
    simpa only [Vesper.Metatheory.Places.stGet] using initialized)
  have disjoint : localIndex ≠ observedIndex := by omega
  simp [Vesper.TypedPlaceRefinements.writeStack,
    Vesper.Metatheory.Places.stGet_set_wr stack position localIndex exchange.path exchange.incoming
      position observedIndex inStack inFrame, disjoint]

/-- The isolated exchange owns exactly the old root and the incoming
payload. No closed-run or guard-order hypothesis is needed: its only
runtime edge is a silent swap returning the displaced value and the root. -/
theorem checked_exchange (edit : Exchange) (Sig : Nat → EffSig)
    (instrument : Instrumentation) (modes : GuardModes)
    (counter ticks : Nat) (pending : List CheckedGhost) (guards : List GuardId)
    (unique : Unique (.pair edit.stored edit.incoming))
    (fresh : Fresh (resources (.pair edit.stored edit.incoming)) counter)
    (held : GuardsLive modes
      ⟨⟨edit.before .hole (resources (.pair edit.stored edit.incoming)) counter, pending⟩, guards⟩) :
    let live := resources (.pair edit.stored edit.incoming)
    let initial : Configuration := ⟨⟨edit.before .hole live counter, pending⟩, guards⟩
    let final : Configuration := ⟨⟨edit.after .hole live counter, []⟩, guards⟩
    let result := leafRoot (encodeType edit.field) (encodeType edit.root)
    GuardTyping.Checked Sig modes initial result .linear [] ∧
    ClockedTransitions Sig instrument modes (ticks + 1) initial [.silent] ticks final ∧
    GuardTyping.Checked Sig modes final result .linear [] ∧
    IsVal final.annotated.runtime.e ∧
    (∀ r, (edit.stored.at edit.path).cnt r +
      (edit.stored.set edit.path edit.incoming).cnt r = edit.stored.cnt r + edit.incoming.cnt r) := by
  intro live initial final result
  have old := Vesper.Metatheory.Places.vt_at edit.storedTyped edit.valid
  have updated := Vesper.Metatheory.Places.vt_replace edit.storedTyped old edit.incomingTyped
  have value : IsVal final.annotated.runtime.e :=
    .pair (encoded_value_is_value old) (encoded_value_is_value updated)
  have typed : WellTyped Sig initial.annotated result .linear [] :=
    ⟨exchange_typing Sig edit.storedTyped edit.incomingTyped edit.valid unique, fresh⟩
  have step : Step Sig initial.annotated.runtime .silent final.annotated.runtime :=
    edit.step Sig .hole live counter
  have run := Steps.cons step (.refl _)
  have clocked : ClockedTransitions Sig instrument modes (ticks + 1) initial [.silent] ticks final :=
    clocked_ghost_erasure_bisimulation.mpr ⟨run, .done guards, Nat.add_comm 1 ticks⟩
  exact ⟨⟨typed, held, GuardTyping.certified_of_terminal_path (output := guards) run (.inl value) rfl⟩,
    clocked, ⟨preservation step typed, held, GuardTyping.certified_of_local (.value value)⟩,
    value, edit.preserves_owners⟩

end Exchange

namespace FrameSlice

open Vesper.Metatheory.Places (Frame Prog StackOK stGet slotAt Ovl Pre cntFrames cntFrames_set
  cnt_frame_wr stGet_lt get_lt vt_at vt_valid)
open Vesper.TypedPlaceRefinements (writeStack stack_write_keeps_borrows)

/-- Sequential writes through the left view of a split frame. Each update
must satisfy the mutable-place overlap rule for live borrow slots. -/
inductive Exchanges (position start split : Nat) : List Exchange → List Frame → List Frame → Prop where
  | done (stack : List Frame) : Exchanges position start split [] stack stack
  | write (edit : Exchange) (index : Nat) {history : List Exchange} {before after : List Frame}
      (within : start ≤ index ∧ index < start + split)
      (stored : stGet before position index = edit.stored)
      (safe : ∀ i a location, slotAt before i a = some location →
        location.pos = position → location.x = index →
        Ovl location.path edit.path → Pre location.path edit.path)
      (rest : Exchanges position start split history
        (writeStack before position index edit.path edit.incoming) after) :
      Exchanges position start split (edit :: history) before after

theorem exchanges_preserve_right {position start split width observed : Nat}
    {history : List Exchange} {before after : List Frame} (program : Prog)
    (writes : Exchanges position start split history before after)
    (typed : StackOK program before)
    (right : start + split ≤ observed ∧ observed < start + width) :
    StackOK program after ∧ stGet after position observed = stGet before position observed := by
  induction writes with
  | done => exact ⟨typed, rfl⟩
  | write edit index within stored safe rest ih =>
    have updated := stack_write_keeps_borrows program _ position index edit.path edit.valid
      ⟨edit.stored, edit.storedTyped⟩ ⟨edit.incoming, edit.incomingTyped⟩ stored typed safe
    obtain ⟨typedAfter, kept⟩ := ih updated
    exact ⟨typedAfter, kept.trans
      (edit.frame_split_right_unchanged _ position start width split index observed within right stored)⟩

private theorem edit_balance (resource : Nat) (edit : Exchange)
    (stack : List Frame) (position index : Nat)
    (stored : stGet stack position index = edit.stored) :
    cntFrames resource (writeStack stack position index edit.path edit.incoming) +
      (edit.stored.at edit.path).cnt resource =
    cntFrames resource stack + edit.incoming.cnt resource := by
  have initialized : Vesper.Metatheory.Places.VT
      ((stGet stack position index).at edit.path) edit.field := by
    rw [stored]
    exact vt_at edit.storedTyped edit.valid
  have positionOK := stGet_lt initialized
  let frame := stack[position]'positionOK
  have read : frame.get index = edit.stored := by
    simpa [stGet, frame, List.getElem?_eq_getElem positionOK] using stored
  have indexOK : index < frame.own.length := get_lt (by
    rw [read]
    exact vt_at edit.storedTyped edit.valid)
  have pathOK : Vesper.Metatheory.Places.ValidP (frame.get index) edit.path := by
    rw [read]
    exact vt_valid edit.storedTyped edit.valid
  have cell := cnt_frame_wr resource edit.incoming indexOK pathOK
  have frames := cntFrames_set resource (frame.wr index edit.path edit.incoming) positionOK
  rw [read] at cell
  change cntFrames resource (stack.set position (frame.wr index edit.path edit.incoming)) +
    Vesper.Metatheory.Places.cntVals resource frame.own = cntFrames resource stack +
    Vesper.Metatheory.Places.cntVals resource (frame.wr index edit.path edit.incoming).own at frames
  simp only [writeStack, List.getElem?_eq_getElem positionOK, Option.getD_some]
  change cntFrames resource (stack.set position (frame.wr index edit.path edit.incoming)) + _ = _
  omega

/-- The exchange history accounts for both the values supplied to the
left view and the old values returned to its caller. -/
theorem exchanges_balance_handles {position start split : Nat}
    {history : List Exchange} {before after : List Frame}
    (writes : Exchanges position start split history before after) (resource : Nat) :
    cntFrames resource after + (history.map (fun edit => (edit.stored.at edit.path).cnt resource)).sum =
    cntFrames resource before + (history.map (fun edit => edit.incoming.cnt resource)).sum := by
  induction writes with
  | done => rfl
  | write edit index _ stored _ _ ih =>
    have balance := edit_balance resource edit _ position index stored
    simp only [List.map_cons, List.sum_cons]
    omega

private theorem count_cell (resource : Nat) (values : List PVal) (index : Nat) :
    (values[index]?.getD .undef).cnt resource ≤ Vesper.Metatheory.Places.cntVals resource values := by
  induction values generalizing index with
  | nil => simp [Vesper.Metatheory.Places.Val.cnt, Vesper.Metatheory.Places.cntVals]
  | cons value values ih =>
    cases index with
    | zero => simp [Vesper.Metatheory.Places.cntVals]
    | succ index =>
      have bound := ih index
      simpa [Vesper.Metatheory.Places.cntVals] using
        Nat.le_trans bound (Nat.le_add_left _ (value.cnt resource))

private theorem count_read (resource : Nat) (stack : List Frame) (position index : Nat) :
    (stGet stack position index).cnt resource ≤ cntFrames resource stack := by
  cases found : stack[position]? with
  | none =>
    simp only [stGet, found]
    exact Nat.zero_le _
  | some frame =>
    have member : frame ∈ stack := List.mem_of_getElem? found
    simp only [stGet, found, Option.getD_some, Vesper.Metatheory.Places.Frame.get]
    exact Nat.le_trans (count_cell resource frame.own index)
      (Vesper.Metatheory.Places.cntVals_le_frames resource member)

/-- The initial stack and all supplied payloads jointly own at most one
copy of each identifier, and none at or beyond the allocation frontier. -/
def LinearInputs (counter : Nat) (stack : List Frame) (history : List Exchange) : Prop :=
  ∀ resource, cntFrames resource stack + (history.map (fun edit => edit.incoming.cnt resource)).sum ≤
    if resource < counter then 1 else 0

/-- The bound is checked once on the inputs. At each later swap the
displaced owner has already left the stack, so it cannot be counted twice. -/
theorem exchanges_separate_inputs {position start split counter : Nat}
    {history : List Exchange} {before after : List Frame}
    (writes : Exchanges position start split history before after)
    (linear : LinearInputs counter before history) :
    ∀ edit ∈ history, Unique (.pair edit.stored edit.incoming) ∧
      Fresh (resources (.pair edit.stored edit.incoming)) counter := by
  induction writes with
  | done => simp
  | @write edit index rest stack final _ stored _ _ ih =>
    have bound (r : Nat) := linear r
    simp only [List.map_cons, List.sum_cons] at bound
    have cell (r : Nat) : edit.stored.cnt r ≤ cntFrames r stack := by
      rw [← stored]
      exact count_read r stack position index
    intro current member
    rcases List.mem_cons.mp member with same | later
    · subst current
      constructor
      · intro resource
        have := bound resource
        have read := cell resource
        simp only [Vesper.Metatheory.Places.Val.cnt]
        split at this <;> omega
      · intro resource past
        have := bound resource
        rw [ite_eq_right (Nat.not_lt.mpr past)] at this
        have read := cell resource
        have empty : edit.stored.cnt resource + edit.incoming.cnt resource = 0 := by omega
        simp [resources, Vesper.Metatheory.Places.Val.cnt, empty]
    · apply ih _ current later
      intro resource
      have := bound resource
      have balance := edit_balance resource edit stack position index stored
      omega

/-- A split-frame history gives each of its exchanges an independently
well-typed, single-tick execution. The stack itself keeps its live loans
and right-view observations across the whole history. -/
theorem checked_slice_exchanges {position start split counter : Nat}
    {history : List Exchange} {before after : List Frame}
    (Sig : Nat → EffSig) (instrument : Instrumentation) (modes : GuardModes)
    (program : Prog) (writes : Exchanges position start split history before after)
    (typed : StackOK program before) (linear : LinearInputs counter before history) :
    StackOK program after ∧
    (∀ observed, start + split ≤ observed →
      stGet after position observed = stGet before position observed) ∧
    (∀ edit ∈ history, ∀ pending : List CheckedGhost,
      let live := resources (.pair edit.stored edit.incoming)
      let initial : Configuration := ⟨⟨edit.before .hole live counter, pending⟩, []⟩
      let final : Configuration := ⟨⟨edit.after .hole live counter, []⟩, []⟩
      let result := leafRoot (encodeType edit.field) (encodeType edit.root)
      GuardTyping.Checked Sig modes initial result .linear [] ∧
      ClockedTransitions Sig instrument modes 1 initial [.silent] 0 final ∧
      GuardTyping.Checked Sig modes final result .linear [] ∧ IsVal final.annotated.runtime.e) := by
  have right (observed : Nat) (bound : start + split ≤ observed) :=
    exchanges_preserve_right (width := observed + 1) (observed := observed)
      program writes typed ⟨bound, by omega⟩
  refine ⟨(right _ (Nat.le_refl _)).1, fun index range => (right index range).2, ?_⟩
  intro edit member pending
  obtain ⟨unique, fresh⟩ := exchanges_separate_inputs writes linear edit member
  obtain ⟨initial, step, final, value, _⟩ :=
    edit.checked_exchange Sig instrument modes counter 0 pending [] unique fresh
      ⟨List.nodup_nil, by simp⟩
  exact ⟨initial, step, final, value⟩

open Vesper.Metatheory.Places (VSL SlotsOK Pcg Place rd SinksOK SinkDisj moveSinks clearSinks cntVals)

private theorem bounded_value {value : PVal} {counter : Nat}
    (bound : ∀ r, value.cnt r ≤ if r < counter then 1 else 0) :
    Unique value ∧ Fresh (resources value) counter := by
  constructor
  · intro r
    have limit := bound r
    split at limit <;> omega
  · intro r past
    have limit := bound r
    rw [ite_eq_right (Nat.not_lt.mpr past)] at limit
    simp [resources, Nat.eq_zero_of_le_zero limit]

/-- An actual second-class borrow resolves to an older frame. A copy read
returns the projected value and its original borrowed root without
duplicating a handle. The polymorphic machine needs one runtime tick. -/
theorem checked_borrow_read {older : List Frame} {frame : Frame} {context : Pcg}
    {counter slot : Nat} {path : Vesper.Metatheory.Places.Path} {field : PTy}
    (Sig : Nat → EffSig) (instrument : Instrumentation) (modes : GuardModes)
    (pending : List CheckedGhost)
    (slots : SlotsOK older older.length frame.slots context.slots)
    (read : context.read ⟨.bor slot, path⟩ = some field)
    (copy : field.kind = .copy)
    (linear : ∀ r, cntFrames r older ≤ if r < counter then 1 else 0) :
    ∃ location root, frame.slots[slot]? = some location ∧ location.pos < older.length ∧
      let value := (stGet older location.pos location.x).at location.path
      let result := rd older frame ⟨.bor slot, path⟩
      let ty := leafRoot (encodeType field) (encodeType root)
      let initial : Configuration :=
        ⟨⟨⟨.get (encodeValue value) path, resources value, counter⟩, pending⟩, []⟩
      let final : Configuration :=
        ⟨⟨⟨.pair (encodeValue result) (encodeValue value), resources value, counter⟩, []⟩, []⟩
      GuardTyping.Checked Sig modes initial ty .linear [] ∧
      ClockedTransitions Sig instrument modes 1 initial [.silent] 0 final ∧
      GuardTyping.Checked Sig modes final ty .linear [] ∧
      (∀ r, result.cnt r = 0) := by
  obtain ⟨location, root, found, _, earlier, base, valid⟩ :=
    Vesper.Metatheory.Places.read_bor slots read
  refine ⟨location, root, found, earlier, ?_⟩
  intro value result ty initial final
  have resultEq : result = value.at path := by
    simp [result, value, rd, found, Vesper.Metatheory.Places.at_append]
  have bound (r : Nat) : value.cnt r ≤ if r < counter then 1 else 0 := by
    have count := Vesper.Metatheory.Places.cnt_set r .undef
      (Vesper.Metatheory.Places.valid_of_vt_at base)
    simp only [Vesper.Metatheory.Places.Val.cnt, Nat.add_zero] at count
    have limit := Nat.le_trans (count_read r older location.pos location.x) (linear r)
    exact Nat.le_trans (Nat.le_add_left _ _) (count ▸ limit)
  obtain ⟨unique, fresh⟩ := bounded_value bound
  have rootValue := encoded_value_is_value base
  have resultTyped : Vesper.Metatheory.Places.VT result field :=
    resultEq.symm ▸ vt_at base valid
  have typed : WellTyped Sig initial.annotated ty .linear [] := by
    refine ⟨.get (ma := (encodeType root).kind) (.val rootValue) ?_ (encoded_type_at valid) ?_
      (Mode.le_linear _), fresh⟩
    · exact val_ty (encoded_value_typed Sig base unique) discard_empty discardR_empty
        (splitR_empty_right _) (Mode.le_refl _)
    · rw [encode_kind, copy]; rfl
  have step : Step Sig initial.annotated.runtime .silent final.annotated.runtime := by
    have projection : vAt (encodeValue value) path = some (encodeValue result) := by
      rw [resultEq]
      exact encoded_at base valid
    exact .ctx .hole (.get rootValue projection)
  have terminal : IsVal final.annotated.runtime.e :=
    .pair (encoded_value_is_value resultTyped) rootValue
  have run := Steps.cons step (.refl _)
  refine ⟨⟨typed, ⟨List.nodup_nil, by simp [initial]⟩,
    GuardTyping.certified_of_terminal_path (output := []) run (.inl terminal) rfl⟩,
    clocked_ghost_erasure_bisimulation.mpr ⟨run, .done _, rfl⟩,
    ⟨preservation step typed, ⟨List.nodup_nil, by simp [final]⟩, GuardTyping.certified_of_local (.value terminal)⟩,
    fun r => Vesper.Metatheory.Places.cnt_droppable r resultTyped ?_⟩
  rw [copy]
  decide

/-- Each disjoint sink argument enters the polymorphic machine as a
checked value with precisely its own resources. The caller loses those
resources collectively. Its disjoint sibling reads still agree. -/
theorem checked_sink_arguments {older : List Frame} {frame : Frame} {context : Pcg}
    {arguments : List Place} {types : List PTy} {counter : Nat}
    (Sig : Nat → EffSig) (modes : GuardModes)
    (owned : VSL frame.own context.own)
    (slots : SlotsOK older older.length frame.slots context.slots)
    (sinks : SinksOK context arguments types) (apart : SinkDisj arguments)
    (linear : ∀ r, cntVals r frame.own ≤ if r < counter then 1 else 0) :
    let remaining := clearSinks frame arguments
    let moved := arguments.map (rd older frame)
    VSL remaining.own (moveSinks context arguments types).own ∧
    (∀ r, cntVals r remaining.own + cntVals r moved = cntVals r frame.own) ∧
    (∀ place, (∀ arg ∈ arguments, arg.Disj place) → (∃ index, place.root = .own index) →
      rd older remaining place = rd older frame place) ∧
    ∀ (index : Nat) ty, types[index]? = some ty → ∃ value, moved[index]? = some value ∧
      GuardTyping.Checked Sig modes ⟨⟨⟨encodeValue value, resources value, counter⟩, []⟩, []⟩
        (encodeType ty) (encodeType ty).kind [] := by
  intro remaining moved
  obtain ⟨updated, typed, balance, preserved, _⟩ :=
    Vesper.Metatheory.Places.sinks_ok owned slots sinks apart
  refine ⟨updated, balance, preserved, ?_⟩
  intro index ty present
  have shape : (types.map Vesper.Metatheory.Places.Sh.full)[index]? = some (.full ty) := by
    simp [present]
  obtain ⟨value, atIndex, full⟩ := Vesper.Metatheory.Places.vsl_get typed shape
  have bound (r : Nat) : value.cnt r ≤ if r < counter then 1 else 0 := by
    have count := count_cell r moved index
    change moved[index]? = some value at atIndex
    rw [atIndex, Option.getD_some] at count
    have total : cntVals r remaining.own + cntVals r moved ≤ if r < counter then 1 else 0 :=
      (balance r).symm ▸ linear r
    exact Nat.le_trans count (Nat.le_trans (Nat.le_add_left ..) total)
  obtain ⟨unique, fresh⟩ := bounded_value bound
  have item := Vesper.Metatheory.Places.vs_full full (t := ty) rfl
  exact ⟨value, atIndex,
    ⟨val_ty (encoded_value_typed Sig item unique) discard_empty discardR_empty
      (splitR_empty_right _) (Mode.le_refl _), fresh⟩,
    ⟨List.nodup_nil, by simp⟩, GuardTyping.certified_of_local (.value (encoded_value_is_value item))⟩

private def firstExampleEdit : Exchange :=
  ⟨.hdl 1, .hdl 4, .hdl, .hdl, [], trivial, trivial, rfl⟩

private def secondExampleEdit : Exchange :=
  ⟨.hdl 2, .hdl 5, .hdl, .hdl, [], trivial, trivial, rfl⟩

theorem two_left_exchanges_keep_right :
    let initial : List Frame := [⟨[.hdl 1, .hdl 2, .hdl 3], [], []⟩]
    let updated := writeStack (writeStack initial 0 0 [] (.hdl 4)) 0 1 [] (.hdl 5)
    Exchanges 0 0 2 [firstExampleEdit, secondExampleEdit] initial updated ∧
    stGet updated 0 0 = .hdl 4 ∧ stGet updated 0 1 = .hdl 5 ∧
    stGet updated 0 2 = stGet initial 0 2 := by
  let initial : List Frame := [⟨[.hdl 1, .hdl 2, .hdl 3], [], []⟩]
  have noSlots (i a : Nat) : slotAt initial i a = none := by
    cases i <;> simp [slotAt, initial]
  have noSlotsAfter (i a : Nat) :
      slotAt (writeStack initial 0 0 [] (.hdl 4)) i a = none := by
    cases i <;> simp [slotAt, initial, writeStack, Vesper.Metatheory.Places.Frame.wr]
  refine ⟨.write firstExampleEdit 0 (by decide) rfl ?_
    (.write secondExampleEdit 1 (by decide) rfl ?_ (.done _)), rfl, rfl, rfl⟩
  · intro i a location found
    rw [noSlots i a] at found
    cases found
  · intro i a location found
    change slotAt (writeStack initial 0 0 [] (.hdl 4)) i a = some location at found
    rw [noSlotsAfter i a] at found
    cases found

end FrameSlice

namespace Output

open Vesper.Metatheory.Places

private theorem valid_suffix (leading suffix : Vesper.Metatheory.Places.Path)
    (value : PVal) (valid : ValidP value (leading ++ suffix)) :
    ValidP (value.at leading) suffix := by
  induction leading generalizing value with
  | nil => simpa [Val.at] using valid
  | cons bit leading ih =>
    cases value <;> cases bit <;> simp [ValidP, Val.at] at valid ⊢
    all_goals first | exact ih _ valid | cases suffix <;> simp [ValidP]

private theorem valid_typed_path_is_initialized (path : Vesper.Metatheory.Places.Path)
    (value : PVal) (type : PTy) (typed : VT value type) (valid : ValidP value path) :
    value.at path ≠ .undef := by
  induction path generalizing value type with
  | nil =>
    intro unset
    simp only [Val.at] at unset
    subst value
    exact vt_not_undef typed
  | cons bit path ih =>
    cases value <;> cases type <;> cases bit <;>
      simp [Vesper.Metatheory.Places.VT, ValidP, Val.at] at typed valid ⊢
    all_goals first | exact ih _ _ typed.1 valid | exact ih _ _ typed.2 valid

/-- A live borrow has a fully initialized view. A valid output write to an
uninitialized projection cannot overlap that view. -/
theorem initialized_loan_disjoint {value : PVal} {type : PTy}
    {output loan : Vesper.Metatheory.Places.Path}
    (valid : ValidP value output) (uninitialized : value.at output = .undef)
    (loanTyped : VT (value.at loan) type) : ¬ Ovl output loan := by
  rintro (below | above)
  · obtain ⟨rest, rfl⟩ := pre_exists below
    rw [at_append, uninitialized, undef_at] at loanTyped
    exact vt_not_undef loanTyped
  · obtain ⟨rest, rfl⟩ := pre_exists above
    rw [at_append] at uninitialized
    exact valid_typed_path_is_initialized rest _ _ loanTyped (valid_suffix loan rest value valid)
      uninitialized

/-- A write to a moved projection initializes the named place. The frame
gains exactly the incoming owners, since the old projection was unreadable
and contained no value. This is the owned-frame write used by output
initialization. -/
theorem initialize_moved_projection (frame : Frame) (context : Pcg)
    (index : Nat) (path : Vesper.Metatheory.Places.Path) (shape : Sh) (field : PTy) (incoming : PVal)
    (frameTyped : VSL frame.own context.own)
    (root : context.own[index]? = some shape)
    (moved : shape.at path = some (.moved field))
    (incomingTyped : VT incoming field) :
    context.read ⟨.own index, path⟩ = none ∧
    TyAsg context ⟨.own index, path⟩ field (context.setOwn index path (.full field)) ∧
    VSL (frame.wr index path incoming).own (context.setOwn index path (.full field)).own ∧
    ((frame.wr index path incoming).get index).at path = incoming ∧
    (∀ other, ¬ Ovl path other →
      ((frame.wr index path incoming).get index).at other = (frame.get index).at other) ∧
    ∀ id, cntVals id (frame.wr index path incoming).own =
      cntVals id frame.own + incoming.cnt id := by
  obtain ⟨previous, lookup, typed⟩ := vsl_get frameTyped root
  have inFrame := List.getElem?_eq_some_iff.mp lookup
  have old := frame_get_of lookup
  have valid := vs_valid typed moved
  have uninitialized : previous.at path = .undef := by
    simpa using vs_at typed moved
  have written : (frame.wr index path incoming).get index = previous.set path incoming := by
    rw [frame_wr_get, ite_eq_left ⟨rfl, inFrame.1⟩, old]
  refine ⟨by simp [Pcg.read, root, moved, Sh.full?], .own root moved rfl trivial,
    vsl_setOwn frameTyped root moved (by simpa using incomingTyped), ?_, ?_, ?_⟩
  · rw [written]
    exact at_set_same incoming valid
  · intro other disjoint
    rw [written, old]
    exact at_set_disj previous incoming disjoint
  · intro id
    have balance := cnt_frame_wr id incoming inFrame.1 (by simpa [old] using valid)
    rw [old, uninitialized] at balance
    simpa [Val.cnt] using balance

/-- Two disjoint outputs can initialize fields of the same local. The second
write leaves the first output in place and retains the active borrow slots. -/
theorem initialize_disjoint_outputs (frame : Frame) (context : Pcg)
    (index : Nat) (first second : Vesper.Metatheory.Places.Path) (shape : Sh)
    (firstType secondType : PTy) (left right : PVal)
    (frameTyped : VSL frame.own context.own)
    (root : context.own[index]? = some shape)
    (firstMoved : shape.at first = some (.moved firstType))
    (secondMoved : shape.at second = some (.moved secondType))
    (separate : ¬ Ovl first second) (leftTyped : VT left firstType)
    (rightTyped : VT right secondType) :
    let next := (frame.wr index first left).wr index second right
    let checked := (context.setOwn index first (.full firstType)).setOwn index second (.full secondType)
    VSL next.own checked.own ∧ next.slots = frame.slots ∧ checked.slots = context.slots ∧
    (next.get index).at first = left ∧ (next.get index).at second = right ∧
    (∀ loan loanType, VT ((frame.get index).at loan) loanType →
      (next.get index).at loan = (frame.get index).at loan) ∧
    ∀ id, cntVals id next.own = cntVals id frame.own + left.cnt id + right.cnt id := by
  obtain ⟨_, _, firstTyped, installed, firstUnchanged, firstBalance⟩ :=
    initialize_moved_projection frame context index first shape firstType left frameTyped root
      firstMoved leftTyped
  have inside := (List.getElem?_eq_some_iff.mp root).1
  have root' : (context.setOwn index first (.full firstType)).own[index]? =
      some (shape.set first (.full firstType)) := by
    simp [Pcg.setOwn, root, List.getElem?_set_self inside]
  have secondMoved' : (shape.set first (.full firstType)).at second = some (.moved secondType) :=
    (sh_at_set_disj shape (.full firstType) separate).trans secondMoved
  obtain ⟨_, _, secondTyped, secondInstalled, unchanged, secondBalance⟩ :=
    initialize_moved_projection (frame.wr index first left) (context.setOwn index first (.full firstType))
      index second _ secondType right firstTyped root' secondMoved' rightTyped
  refine ⟨secondTyped, by simp [frame_wr_slots], by simp [setOwn_slots],
    (unchanged first (fun overlap => separate (ovl_symm overlap))).trans installed,
    secondInstalled, ?_, fun id => by rw [secondBalance, firstBalance]⟩
  intro loan loanType loanTyped
  obtain ⟨previous, lookup, typed⟩ := vsl_get frameTyped root
  have old := frame_get_of lookup
  rw [old] at loanTyped
  have apartFirst := initialized_loan_disjoint (vs_valid typed firstMoved)
    (by simpa using vs_at typed firstMoved) loanTyped
  have apartSecond := initialized_loan_disjoint (vs_valid typed secondMoved)
    (by simpa using vs_at typed secondMoved) loanTyped
  exact (unchanged loan apartSecond).trans (firstUnchanged loan apartFirst)

theorem sibling_outputs_preserve_initialized_third_field :
    let frame : Frame := ⟨[.pair (.pair .undef .undef) (.hdl 2)], [], []⟩
    let next := (frame.wr 0 [false, false] (.hdl 0)).wr 0 [false, true] (.hdl 1)
    (next.get 0).at [false, false] = .hdl 0 ∧
    (next.get 0).at [false, true] = .hdl 1 ∧
    (next.get 0).at [true] = .hdl 2 ∧
    cntVals 0 next.own = 1 ∧ cntVals 1 next.own = 1 ∧ cntVals 2 next.own = 1 := by
  let frame : Frame := ⟨[.pair (.pair .undef .undef) (.hdl 2)], [], []⟩
  let shape : Sh := .pair (.pair (.moved .hdl) (.moved .hdl)) (.full .hdl)
  let context : Pcg := ⟨[shape], []⟩
  obtain ⟨_, _, _, left, right, retained, balance⟩ :=
    initialize_disjoint_outputs frame context 0 [false, false] [false, true] shape
      .hdl .hdl (.hdl 0) (.hdl 1) ⟨⟨⟨rfl, rfl⟩, trivial⟩, trivial⟩ rfl rfl rfl
      (by simp [Ovl, Pre]) trivial trivial
  exact ⟨left, right, retained [true] .hdl trivial, balance 0, balance 1, balance 2⟩

theorem initialize_handle_beside_live_owner :
    let frame : Frame := ⟨[.pair (.hdl 0) .undef], [], []⟩
    let after := frame.wr 0 [true] (.hdl 1)
    (after.get 0).at [false] = .hdl 0 ∧ (after.get 0).at [true] = .hdl 1 ∧
      cntVals 0 after.own = 1 ∧ cntVals 1 after.own = 1 := by
  let frame : Frame := ⟨[.pair (.hdl 0) .undef], [], []⟩
  let shape : Sh := .pair (.full .hdl) (.moved .hdl)
  let context : Pcg := ⟨[shape], []⟩
  obtain ⟨_, _, _, installed, unchanged, balance⟩ :=
    initialize_moved_projection frame context 0 [true] shape .hdl (.hdl 1)
      ⟨⟨trivial, rfl⟩, trivial⟩ rfl rfl trivial
  exact ⟨unchanged [false] (by simp [Ovl, Pre]), installed, balance 0, balance 1⟩

end Output

namespace FrameSlice

open Vesper.Metatheory.Places (Frame Pcg Sh VSL TyAsg cntVals)

/-- A moved output accepts a checked payload. The post-write frame satisfies
the same per-identifier allocation bound as the frame and payload together
did at entry. The observed value is the incoming owner, not an extra copy. -/
theorem checked_output (Sig : Nat → EffSig) (modes : GuardModes)
    (frame : Frame) (context : Pcg) (index : Nat)
    (path : Vesper.Metatheory.Places.Path) (shape : Sh) (field : PTy)
    (incoming : PVal) (counter : Nat)
    (frameTyped : VSL frame.own context.own)
    (root : context.own[index]? = some shape)
    (moved : shape.at path = some (.moved field))
    (incomingTyped : Vesper.Metatheory.Places.VT incoming field)
    (linear : ∀ r, cntVals r frame.own + incoming.cnt r ≤ if r < counter then 1 else 0) :
    let nextFrame := frame.wr index path incoming
    let nextContext := context.setOwn index path (.full field)
    let target := (nextFrame.get index).at path
    context.read ⟨.own index, path⟩ = none ∧
    TyAsg context ⟨.own index, path⟩ field nextContext ∧
    VSL nextFrame.own nextContext.own ∧ target = incoming ∧
    GuardTyping.Checked Sig modes ⟨⟨⟨encodeValue target, resources target, counter⟩, []⟩, []⟩
      (encodeType field) (encodeType field).kind [] ∧
    (∀ r, cntVals r nextFrame.own ≤ if r < counter then 1 else 0) ∧
    (∀ loan loanType, Vesper.Metatheory.Places.VT ((frame.get index).at loan) loanType →
      (nextFrame.get index).at loan = (frame.get index).at loan) := by
  intro nextFrame nextContext target
  obtain ⟨unreadable, assignment, typed, read, untouched, conservation⟩ :=
    Output.initialize_moved_projection frame context index path shape field incoming
      frameTyped root moved incomingTyped
  obtain ⟨unique, fresh⟩ := bounded_value (value := incoming) (counter := counter)
    (fun r => Nat.le_trans (Nat.le_add_left ..) (linear r))
  refine ⟨unreadable, assignment, typed, read, ?_, ?_, ?_⟩
  · change target = incoming at read
    rw [read]
    exact ⟨⟨val_ty (encoded_value_typed Sig incomingTyped unique) discard_empty discardR_empty
      (splitR_empty_right _) (Mode.le_refl _), fresh⟩,
      ⟨List.nodup_nil, by simp⟩, GuardTyping.certified_of_local (.value (encoded_value_is_value incomingTyped))⟩
  · intro r
    simpa only [nextFrame, conservation r] using linear r
  · intro loan loanType loanTyped
    obtain ⟨_, lookup, shapeOK⟩ := Vesper.Metatheory.Places.vsl_get frameTyped root
    have old := Vesper.Metatheory.Places.frame_get_of lookup
    rw [old] at loanTyped
    exact untouched loan (Output.initialized_loan_disjoint
      (Vesper.Metatheory.Places.vs_valid shapeOK moved)
      (by simpa using Vesper.Metatheory.Places.vs_at shapeOK moved) loanTyped)

theorem rejects_aliasing_output (resource counter : Nat) :
    ¬ (∀ r, cntVals r [.hdl resource, .undef] +
      (Vesper.Metatheory.Places.Val.hdl resource).cnt r ≤ if r < counter then 1 else 0) := by
  intro linear
  have duplicate := linear resource
  simp [cntVals, Vesper.Metatheory.Places.Val.cnt] at duplicate
  split at duplicate <;> omega

end FrameSlice

private def replaceHandle : Exchange where
  stored := .pair (.hdl 0) (.nat 7)
  incoming := .hdl 1
  root := .pair .hdl .nat
  field := .hdl
  path := [false]
  storedTyped := ⟨trivial, trivial⟩
  incomingTyped := trivial
  valid := rfl

theorem two_handle_exchange (Sig : Nat → EffSig) :
    AnnotatedSteps Sig everyStep
      ⟨replaceHandle.before .hole (resources (.pair replaceHandle.stored replaceHandle.incoming)) 2,
        [resourceGhost]⟩ [.silent]
      ⟨⟨.pair (.hdlV 0) (.pair (.hdlV 1) (.natV 7)),
        resources (.pair replaceHandle.stored replaceHandle.incoming), 2⟩, []⟩ := by
  exact replaceHandle.annotated_exchange Sig everyStep .hole _ 2 [resourceGhost]

end Vesper.MetatheoryUnified

#print axioms Vesper.MetatheoryUnified.Exchange.annotated_exchange
#print axioms Vesper.MetatheoryUnified.Output.initialized_loan_disjoint
#print axioms Vesper.MetatheoryUnified.Output.initialize_moved_projection
#print axioms Vesper.MetatheoryUnified.Output.initialize_handle_beside_live_owner
#print axioms Vesper.MetatheoryUnified.LexicalRows.instantiate_after_lexical_steps
#print axioms Vesper.MetatheoryUnified.orderedGuard_has_linear_mode
#print axioms Vesper.MetatheoryUnified.modalPair_usage
#print axioms Vesper.MetatheoryUnified.modalPair_preserves_field_floors
#print axioms Vesper.MetatheoryUnified.typed_modal_pair
#print axioms Vesper.MetatheoryUnified.modal_field_rejects_copy_handle
#print axioms Vesper.MetatheoryUnified.unified_progress
#print axioms Vesper.MetatheoryUnified.unified_preservation
#print axioms Vesper.MetatheoryUnified.unified_total_linear_exhaustion
#print axioms Vesper.MetatheoryUnified.unified_linear_exhaustion_from_store
#print axioms Vesper.MetatheoryUnified.held_guard_exhausts
#print axioms Vesper.MetatheoryUnified.unified_ghost_erasure_bisimulation
#print axioms Vesper.MetatheoryUnified.observation_ignores_annotations
#print axioms Vesper.MetatheoryUnified.publicObservation_force
#print axioms Vesper.MetatheoryUnified.unified_resumption_at_most_once
#print axioms Vesper.MetatheoryUnified.out_of_order_consume_rejected
#print axioms Vesper.MetatheoryUnified.ordered_linear_closure_runs
#print axioms Vesper.MetatheoryUnified.ordered_mint_typing_inhabited
#print axioms Vesper.MetatheoryUnified.ordered_stateful_handler_runs
#print axioms Vesper.MetatheoryUnified.ordered_aborting_handler_exhausts
#print axioms Vesper.MetatheoryUnified.HandlerEntry.install_is_typed
#print axioms Vesper.MetatheoryUnified.HandlerEntry.installed_handler_terminal_run
#print axioms Vesper.MetatheoryUnified.HandlerEntry.install_keeps_other_instances
#print axioms Vesper.MetatheoryUnified.HandlerEntry.affine_install_uses_reserved_label
#print axioms Vesper.MetatheoryUnified.HandlerEntry.two_affine_instances_allocate_distinct_labels
#print axioms Vesper.MetatheoryUnified.HandlerEntry.nested_installation_runs
#print axioms Vesper.MetatheoryUnified.HandlerEntry.fresh_for_context
#print axioms Vesper.MetatheoryUnified.HandlerEntry.contextual_state_typed
#print axioms Vesper.MetatheoryUnified.HandlerEntry.contextual_install_fresh_and_preserves_store
#print axioms Vesper.MetatheoryUnified.HandlerEntry.reserveAll_allocated
#print axioms Vesper.MetatheoryUnified.HandlerEntry.reserveAll_context_labels
#print axioms Vesper.MetatheoryUnified.HandlerEntry.contextual_install_rejects_unallocated_handler
#print axioms Vesper.MetatheoryUnified.HandlerEntry.contextual_installation_runs
#print axioms Vesper.MetatheoryUnified.HandlerEntry.contextual_terminal_run_exhausts
#print axioms Vesper.MetatheoryUnified.HandlerEntry.contextual_install_terminal_run
#print axioms Vesper.MetatheoryUnified.Exchange.preserved_typing
#print axioms Vesper.MetatheoryUnified.Exchange.preserves_owners
#print axioms Vesper.MetatheoryUnified.Exchange.frame_snapshot
#print axioms Vesper.MetatheoryUnified.Exchange.frame_split_right_unchanged
#print axioms Vesper.MetatheoryUnified.two_handle_exchange

#print axioms Vesper.MetatheoryUnified.clocked_ghost_erasure_bisimulation
#print axioms Vesper.MetatheoryUnified.no_runtime_step_at_zero_ticks
#print axioms Vesper.MetatheoryUnified.Exchange.checked_exchange
#print axioms Vesper.MetatheoryUnified.FrameSlice.checked_borrow_read
#print axioms Vesper.MetatheoryUnified.FrameSlice.checked_output
#print axioms Vesper.MetatheoryUnified.FrameSlice.checked_sink_arguments
#print axioms Vesper.MetatheoryUnified.FrameSlice.checked_slice_exchanges
#print axioms Vesper.MetatheoryUnified.FrameSlice.exchanges_separate_inputs
#print axioms Vesper.MetatheoryUnified.FrameSlice.rejects_aliasing_output
#print axioms Vesper.MetatheoryUnified.GuardTyping.certified_closed
#print axioms Vesper.MetatheoryUnified.GuardTyping.certified_iff_order_safe
#print axioms Vesper.MetatheoryUnified.GuardTyping.certified_of_local
#print axioms Vesper.MetatheoryUnified.GuardTyping.certified_of_terminal_path
#print axioms Vesper.MetatheoryUnified.GuardTyping.certified_order
#print axioms Vesper.MetatheoryUnified.GuardTyping.certified_step
#print axioms Vesper.MetatheoryUnified.GuardTyping.certified_typing
#print axioms Vesper.MetatheoryUnified.GuardTyping.checked_ghost_erasure
#print axioms Vesper.MetatheoryUnified.GuardTyping.checked_preservation
#print axioms Vesper.MetatheoryUnified.GuardTyping.checked_progress
#print axioms Vesper.MetatheoryUnified.GuardTyping.checked_recursive_loop
#print axioms Vesper.MetatheoryUnified.GuardTyping.control_deterministic
#print axioms Vesper.MetatheoryUnified.GuardTyping.rejects_reversed_release
#print axioms Vesper.MetatheoryUnified.GuardTyping.single_guard_trace
#print axioms Vesper.MetatheoryUnified.GuardTyping.single_guard_typing
#print axioms Vesper.MetatheoryUnified.HandlerEntry.ContextTyping.plug_typed
#print axioms Vesper.MetatheoryUnified.HandlerEntry.Source.affine_abort_correspondence
#print axioms Vesper.MetatheoryUnified.HandlerEntry.Source.generation_request
#print axioms Vesper.MetatheoryUnified.HandlerEntry.Source.source_steps_reserve
#print axioms Vesper.MetatheoryUnified.HandlerEntry.nested_affine_abort_correspondence

/-!
A lexical handler and a linear-state realization of it. The lexical
operation has a natural error code for Fail and carries no argument for
Cancel. The caller supplies the result used by the cancellation clause.
The captured continuation is affine and discarded in both clauses.
-/
namespace Vesper.MetatheoryUnified.Dispatch

open Vesper.Metatheory.Polymorphism Vesper.OperationalGhostBridge
open Vesper.PlacePolymorphismBridge

inductive Family where
  | fail
  | cancel

inductive Exit where
  | returned (value : Nat)
  | raised (code : Nat)

def Family.argument : Family → Ty
  | .fail => .nat
  | .cancel => .unit

def Family.payload : Family → Nat → Expr
  | .fail, code => .natV code
  | .cancel, _ => .unitV

def Family.answer : Family → Nat → Nat → Nat
  | .fail, _, code => code
  | .cancel, fallback, _ => fallback

def Family.signature (family : Family) : EffSig :=
  ⟨.affine, 1, fun _ => family.argument, fun _ => .nat⟩

def signatures (families : Nat → Family) (label : Nat) : EffSig :=
  (families label).signature

def result (family : Family) (fallback : Nat) : Exit → Nat
  | .returned value => value
  | .raised code => family.answer fallback code

def body (family : Family) (label : Nat) : Exit → Expr
  | .returned value => .natV value
  | .raised code => .perform label 0 (family.payload code)

/-- The return clause releases the state before giving back the value.
The extra let binder shifts the old return value to index two. -/
def onReturn : Expr := .letE (.consume (.var 0)) (.var 2)

/-- In the operation clause, the continuation, state and argument occupy
indices zero through two. The argument moves to index three at the let. -/
def onRaise (family : Family) (fallback : Nat) : Expr :=
  .letE (.consume (.var 1)) (match family with
    | .fail => .var 3
    | .cancel => .natV fallback)

def handler (family : Family) (label fallback : Nat) (state computation : Expr) : Expr :=
  .handle label state computation onReturn (.ccons (onRaise family fallback) .cnil)

private theorem frame_pure (Sig : Nat → EffSig) (Γ : Ctx) :
    FrameOK Γ RCtx.empty (res Sig []) :=
  ⟨fun _ _ _ _ => Mode.le_linear _, fun _ _ none => by cases none⟩

private theorem onReturn_typed (Sig : Nat → EffSig) :
    HasType Sig (Ctx.two (.nat, .copy) (.hdl, .linear))
      RCtx.empty onReturn .nat .copy [] := by
  refine .letE (split_two (.nat, .copy) (.hdl, .linear)) (splitR_empty_left _)
    (τ1 := .unit) (m1 := .copy) (ε1 := [])
    (.consume (.var 0) (var_only0 (b := (.hdl, .linear)) (Mode.le_refl _)))
    ?_ (frame_pure Sig _) (rowSub_refl _) (rowSub_refl _)
  refine .var (mx := .copy) rfl ?_ discardR_empty (Mode.le_refl _)
  intro i t m _ found
  cases i <;> simp [Ctx.ext, Ctx.only1] at found
  · rw [← found.2]; decide
  · rw [← found.2.2]; decide

private def savedArgument (family : Family) : Ctx := Ctx.at 2 (family.argument, .copy)

private theorem clause_split (families : Nat → Family) (label : Nat) :
    Split (clauseCtx (signatures families) Ctx.empty label 0 .hdl .linear .nat .copy [])
      (Ctx.only1 (.hdl, .linear))
      (fun i => if i = 0 then some
        (.kont .nat .hdl .linear .nat .copy [] .affine, .affine) else savedArgument (families label) i) := by
  intro i
  match i with
  | 0 => exact .right _
  | 1 => exact .left _
  | 2 =>
    change SplitE (some ((families label).argument, (families label).argument.kind)) none
      (some ((families label).argument, .copy))
    cases families label <;> exact .right _
  | i + 3 => exact .none

private theorem onRaise_typed (families : Nat → Family) (label fallback : Nat) :
    let Sig := signatures families
    HasType Sig (clauseCtx Sig Ctx.empty label 0 .hdl .linear .nat .copy [])
      RCtx.empty (onRaise (families label) fallback) .nat .copy [] := by
  intro Sig
  unfold onRaise
  refine .letE (clause_split families label) (splitR_empty_left _)
    (τ1 := .unit) (m1 := .copy) (ε1 := [])
    (.consume (.var 1) (var_only1 (b := (.hdl, .linear)) (Mode.le_refl _)))
    ?_ (frame_pure Sig _) (rowSub_refl _) (rowSub_refl _)
  cases families label with
  | fail =>
    refine .var (mx := .copy) rfl ?_ discardR_empty (Mode.le_refl _)
    intro i t m _ found
    match i with
    | 0 | 1 | 3 => cases found; decide
    | 2 | _ + 4 => cases found
  | cancel =>
    refine .natV fallback ?_ discardR_empty
    intro i t m found
    match i with
    | 0 | 1 | 3 => cases found; decide
    | 2 | _ + 4 => cases found

private theorem body_typed (families : Nat → Family) (label : Nat) (outcome : Exit) :
    HasType (signatures families) Ctx.empty RCtx.empty (body (families label) label outcome)
      .nat .copy [.user label] := by
  cases outcome with
  | returned value => exact .natV value discard_empty discardR_empty
  | raised code =>
    refine .perform (o := 0) (Nat.lt_succ_self _) (.val ?_) ?_ (by simp) (Mode.le_refl _)
    · cases families label
      · exact .natV code
      · exact .unitV
    · change HasType _ _ _ ((families label).payload code) (families label).argument _ _
      cases families label
      · exact .natV code discard_empty discardR_empty
      · exact .unitV discard_empty discardR_empty

private theorem handler_typed (families : Nat → Family) (label fallback : Nat)
    (outcome : Exit)
    (atom : IsAtom state)
    (owner : HasType (signatures families) Γ R state .hdl .linear []) :
    HasType (signatures families) Γ R
      (handler (families label) label fallback state (body (families label) label outcome)) .nat .copy [] := by
  refine .handle (εb := [.user label]) (εc := []) (τb := .nat) (mb := .copy)
    (τs := .hdl) (ms := .linear) atom (split_left_all _) (split_left_all _) allCopy_empty
    (splitR_empty_right _) owner (Mode.le_refl _) (body_typed families label outcome)
    (rowSub_refl _) (onReturn_typed _) ?_ ?_ (rowSub_refl _) (by simp) (by simp [Ty.Lab])
  · intro op valid
    cases op with
    | zero => rfl
    | succ op => simp [signatures, Family.signature] at valid
  · intro op clause found
    cases op with
    | zero =>
      simp [nthC] at found
      subst clause
      exact onRaise_typed families label fallback
    | succ op => simp [nthC] at found

/-- After the protected computation returns, the caller still owns the
new root. Release this root and forward the handler's answer. -/
def afterHandler : Expr := .letE (.consume (.var 1)) (.var 1)

private theorem split_flipped (high low : Ty × Mode) :
    Split (Ctx.two high low) (Ctx.only1 high) (Ctx.only0 low) := by
  intro i
  match i with
  | 0 => exact .right _
  | 1 => exact .left _
  | _ + 2 => exact .none

private theorem afterHandler_typed (Sig : Nat → EffSig) :
    HasType Sig (Ctx.two (.hdl, .linear) (.nat, .copy))
      RCtx.empty afterHandler .nat .copy [] := by
  refine .letE (split_flipped (.hdl, .linear) (.nat, .copy)) (splitR_empty_left _)
    (τ1 := .unit) (m1 := .copy) (ε1 := [])
    (.consume (.var 1) (var_only1 (b := (.hdl, .linear)) (Mode.le_refl _)))
    ?_ (frame_pure Sig _) (rowSub_refl _) (rowSub_refl _)
  refine .var (mx := .copy) rfl ?_ discardR_empty (Mode.le_refl _)
  intro i t m _ found
  match i with
  | 0 | 1 => cases found; decide
  | _ + 2 => cases found

def afterExchange (family : Family) (label fallback : Nat) (outcome : Exit) : Expr :=
  .letPair (.var 0) (.letE (handler family label fallback (.var 1) (body family label outcome))
    afterHandler)

/-- The exchange uses the same mutable-place encoding as FrameSlice.
It returns a pair of distinct linear handles. The old one becomes handler
state and the new one stays in the enclosing continuation. -/
def program (family : Family) (label fallback old incoming : Nat) (outcome : Exit) : Expr :=
  .letE (.swap (.hdlV old) [] (.hdlV incoming)) (afterExchange family label fallback outcome)

def owners (old incoming : Nat) : RCtx := resources (.pair (.hdl old) (.hdl incoming))

private theorem owners_distinct (different : old ≠ incoming) :
    Unique (.pair (.hdl old) (.hdl incoming)) := by
  intro r
  simp only [Vesper.Metatheory.Places.Val.cnt]
  split <;> split <;> omega

theorem program_typed (families : Nat → Family) (label fallback old incoming : Nat)
    (different : old ≠ incoming) (outcome : Exit) :
    HasType (signatures families) Ctx.empty (owners old incoming)
      (program (families label) label fallback old incoming outcome) .nat .copy [] := by
  let owner : Ty × Mode := (.hdl, .linear)
  have exchange := exchange_typing (signatures families) (root := .hdl) (field := .hdl)
    (path := []) (value := .hdl old) (incoming := .hdl incoming)
    trivial trivial rfl (owners_distinct different)
  refine .letE (split_left_all _) (splitR_empty_right _) exchange ?_
    (frame_empty _) (rowSub_refl _) (rowSub_refl _)
  refine .letPair (.var 0) (split_left_all _) (splitR_empty_left _)
    (md := .copy) (t1 := .hdl) (t2 := .hdl) (m1 := .linear) (m2 := .linear)
    (m0 := .linear) (k1 := .linear) (k2 := .linear)
    (var_only0 (b := (leafRoot .hdl .hdl, .linear)) (Mode.le_linear _))
    (Mode.le_refl _) (Mode.le_refl _) ?_
  exact .letE (split_flipped owner owner) (splitR_empty_left _)
    (handler_typed families label fallback outcome (.var 1)
      (var_only1 (b := owner) (Mode.le_refl _))) (afterHandler_typed _)
    (frame_pure _ _) (rowSub_refl _) (rowSub_refl _)

def dispatchAction (next : Nat) : Exit → Act
  | .returned _ => .silent
  | .raised _ => .capture next .affine

def dispatchStore (live : RCtx) (next : Nat) : Exit → RCtx
  | .returned _ => live
  | .raised _ => live.set next (some (.kont .affine))

def dispatchNext (next : Nat) : Exit → Nat
  | .returned _ => next
  | .raised _ => next + 1

def cleanup (owner answer : Nat) : Expr :=
  .letE (.consume (.hdlV owner)) (.natV answer)

/-- The handler consumes its own state when its clause runs. No
continuation is resumed on the aborting path. -/
theorem handler_dispatch (families : Nat → Family) (label fallback owner : Nat)
    (live : RCtx) (next : Nat) (outcome : Exit) :
    let family := families label
    Head (signatures families)
      (handler family label fallback (.hdlV owner) (body family label outcome)) live next
      (dispatchAction next outcome) (cleanup owner (result family fallback outcome))
      (dispatchStore live next outcome) (dispatchNext next outcome) := by
  intro family
  cases outcome with
  | returned value =>
    exact .handleRet (ret := onReturn) (.hdlV owner) (.natV value)
  | raised code =>
    change Head _ (handler (families label) label fallback (.hdlV owner)
      (body (families label) label (.raised code))) _ _ _
      (cleanup owner ((families label).answer fallback code)) _ _
    cases chosen : families label with
    | fail =>
      exact .capture (E := .hole) (o := 0) (c := onRaise .fail fallback)
        trivial (.natV code) (.hdlV owner) rfl
    | cancel =>
      exact .capture (E := .hole) (o := 0) (c := onRaise .cancel fallback)
        trivial .unitV (.hdlV owner) rfl

def trace (old incoming next : Nat) (outcome : Exit) : List Act :=
  [.silent, .silent, .silent, dispatchAction next outcome,
    .consume old, .silent, .silent, .consume incoming, .silent]

def remaining (old incoming next : Nat) (outcome : Exit) : RCtx :=
  ((dispatchStore (owners old incoming) next outcome).set old none).set incoming none

theorem program_steps (families : Nat → Family) (label fallback old incoming next : Nat)
    (different : old ≠ incoming) (oldFresh : old < next) (incomingFresh : incoming < next)
    (outcome : Exit) :
    Steps (signatures families)
      ⟨program (families label) label fallback old incoming outcome, owners old incoming, next⟩
      (trace old incoming next outcome)
      ⟨.natV (result (families label) fallback outcome), remaining old incoming next outcome,
        dispatchNext next outcome⟩ := by
  let family := families label
  let answer := result family fallback outcome
  have heldOld : dispatchStore (owners old incoming) next outcome old = some .hdl := by
    cases outcome <;> simp [owners, resources, Vesper.Metatheory.Places.Val.cnt, dispatchStore,
      RCtx.set, Nat.ne_of_lt oldFresh, different.symm]
  have heldNew : (dispatchStore (owners old incoming) next outcome).set old none incoming = some .hdl := by
    cases outcome <;> simp [owners, resources, Vesper.Metatheory.Places.Val.cnt, dispatchStore,
      RCtx.set, Nat.ne_of_lt incomingFresh, different, different.symm]
  refine .cons (.ctx (.letC .hole (afterExchange family label fallback outcome))
    (.swap (p := []) (.hdlV old) (.hdlV incoming) rfl rfl)) ?_
  refine .cons (.ctx .hole (.letV (.pair (.hdlV old) (.hdlV incoming)))) ?_
  refine .cons (.ctx .hole (.letPairV (.hdlV old) (.hdlV incoming))) ?_
  have openPair (family : Family) :
      subst 0 (.hdlV old)
        (subst 0 (.hdlV incoming)
          (subst 2 (.pair (.hdlV old) (.hdlV incoming))
            (.letE (handler family label fallback (.var 1) (body family label outcome)) afterHandler))) =
      .letE (handler family label fallback (.hdlV old) (body family label outcome))
        (subst 1 (.hdlV incoming) afterHandler) := by
    cases outcome <;> cases family <;> rfl
  simp only [plug]
  rw [openPair]
  refine .cons (.ctx (.letC .hole (subst 1 (.hdlV incoming) afterHandler))
    (handler_dispatch families label fallback old _ next outcome)) ?_
  refine .cons (.ctx (.letC (.letC .hole (.natV answer)) _) (.consume heldOld)) ?_
  refine .cons (.ctx (.letC .hole _) (.letV .unitV)) ?_
  refine .cons (.ctx .hole (.letV (.natV answer))) ?_
  refine .cons (.ctx (.letC .hole _) (.consume heldNew)) ?_
  exact .cons (.ctx .hole (.letV .unitV)) (.refl _)

def before (families : Nat → Family) (label fallback old incoming next : Nat)
    (outcome : Exit) (pending : List CheckedGhost) : Configuration :=
  ⟨⟨⟨program (families label) label fallback old incoming outcome, owners old incoming, next⟩,
    pending⟩, [old, incoming]⟩

def after (families : Nat → Family) (label fallback old incoming next : Nat)
    (outcome : Exit) : Configuration :=
  ⟨⟨⟨.natV (result (families label) fallback outcome), remaining old incoming next outcome,
    dispatchNext next outcome⟩, []⟩, []⟩

private theorem guard_trace {old incoming : Nat} (next : Nat) (outcome : Exit)
    (oldOrdered : orderedGuard modes old = true)
    (newOrdered : orderedGuard modes incoming = true) :
    guardEvents modes (trace old incoming next outcome) = [.release old, .release incoming] := by
  cases outcome <;> simp [guardEvents, trace, dispatchAction, List.filterMap_cons,
    guardEvent, oldOrdered, newOrdered]

theorem exchange_handler_exhausts (families : Nat → Family) (label fallback old incoming next : Nat)
    (different : old ≠ incoming) (oldFresh : old < next) (incomingFresh : incoming < next)
    (oldOrdered : orderedGuard modes old = true) (newOrdered : orderedGuard modes incoming = true)
    (instrument : Instrumentation) (pending : List CheckedGhost) (outcome : Exit) (ticks : Nat) :
    let initial := before families label fallback old incoming next outcome pending
    let final := after families label fallback old incoming next outcome
    let actions := trace old incoming next outcome
    GuardTyping.Checked (signatures families) modes initial .nat .copy [] ∧
    ClockedTransitions (signatures families) instrument modes (actions.length + ticks)
      initial actions ticks final ∧
    Typed (signatures families) modes final .nat .copy [] ∧
    (∀ resource, owners old incoming resource = some .hdl → relCount resource actions = 1) ∧
    (∀ resource, Vesper.OrderedContexts.releases resource (guardEvents modes actions) =
      [old, incoming].count resource) := by
  intro initial final actions
  have runtime := program_steps families label fallback old incoming next different oldFresh
    incomingFresh outcome
  have typed : WellTyped (signatures families) initial.annotated .nat .copy [] :=
    ⟨program_typed families label fallback old incoming different outcome,
      encoded_fresh (value := .pair (.hdl old) (.hdl incoming)) ⟨oldFresh, incomingFresh⟩⟩
  have live : GuardsLive modes initial := by
    refine ⟨by simp [initial, before, different], ?_⟩
    intro resource present
    simp [initial, before] at present
    rcases present with rfl | rfl <;>
      simp [initial, before, owners, resources, Vesper.Metatheory.Places.Val.cnt,
        different, different.symm, oldOrdered, newOrdered]
  have order : Vesper.OrderedContexts.Typed [old, incoming] (guardEvents modes actions) [] := by
    rw [guard_trace next outcome oldOrdered newOrdered]
    exact .release (.release (.done _))
  have valid := GuardTyping.certified_of_terminal_path runtime (.inl (.natV _))
    (Vesper.OrderedContexts.typed_checks order)
  have clocked : ClockedTransitions (signatures families) instrument modes (actions.length + ticks)
      initial actions ticks final :=
    clocked_ghost_erasure_bisimulation.mpr ⟨runtime, order, rfl⟩
  have released := unified_linear_exhaustion_from_store typed live (by simp)
    (clocked_transitions_iff.mp clocked).1 (.inl (.natV _))
  refine ⟨⟨typed, live, valid⟩, clocked,
    clocked_preservation clocked (GuardTyping.certified_typing typed live valid),
    fun resource owner => released.2.1 resource (.inl ⟨.hdl, owner, rfl⟩), ?_⟩
  intro resource
  have balance := released.2.2 resource
  simp only [actions, guard_trace next outcome oldOrdered newOrdered,
    Vesper.OrderedContexts.acquisitions, Nat.add_zero] at balance ⊢
  exact balance

def lexicalPayload : Family → Nat → Vesper.Metatheory.Labels.Expr
  | .fail, code => .nat code
  | .cancel, _ => .unit

def lexicalClause : Family → Nat → Vesper.Metatheory.Labels.Expr
  | .fail, _ => .var 0
  | .cancel, fallback => .nat fallback

def lexicalBody (family : Family) : Exit → Vesper.Metatheory.Labels.Expr
  | .returned value => .nat value
  | .raised code => .perform (.var 0) (lexicalPayload family code)

def lexical (family : Family) (fallback : Nat) (outcome : Exit) : Vesper.Metatheory.Labels.Expr :=
  .handle (lexicalBody family outcome) (.var 0) (lexicalClause family fallback)

def lexicalSignature : Family → Vesper.Metatheory.Labels.Sig
  | .fail => ⟨.nat, .nat⟩
  | .cancel => ⟨.unit, .nat⟩

theorem lexical_typed (supply : HandlerEntry.Supply) (family : Family) (fallback : Nat)
    (outcome : Exit) :
    Vesper.Metatheory.Labels.HasType supply.allocated [] (lexical family fallback outcome) .nat [] := by
  refine .handle (s := lexicalSignature family) (τ := .nat) (εh := [])
    (fun label _ => ?_) (.var rfl) ?_ (Vesper.Metatheory.Labels.RowSub.refl _)
  · cases outcome with
    | returned => exact .nat
    | raised code =>
      cases family with
      | fail =>
        exact .perform (.var rfl) .nat (Vesper.Metatheory.Labels.LCtx.ext_self _ _ _)
          (List.mem_cons_self ..)
      | cancel =>
        exact .perform (.var rfl) .unit (Vesper.Metatheory.Labels.LCtx.ext_self _ _ _)
          (List.mem_cons_self ..)
  · cases family with
    | fail => exact .var rfl
    | cancel => exact .nat

private theorem free_from_frames (inner : EC) (absent : label ∉ HandlerEntry.Source.frames inner) :
    inner.Free (.user label) := by
  induction inner with
  | hole => trivial
  | letC _ _ ih => exact ih absent
  | handleC _ _ _ _ _ ih =>
    simp only [HandlerEntry.Source.frames, List.mem_cons, not_or] at absent
    exact ⟨fun eq => absent.1 (Label.user.inj eq), ih absent.2⟩

/-- The two machines catch the same operation under any pair of contexts
that agree on the active labels. Frames for other instances can intervene.
The runtime clause starts cleanup with the exact lexical answer. -/
theorem contextual_dispatch (families : Nat → Family) (label fallback code owner next counter : Nat)
    (live : RCtx) (source : Vesper.Metatheory.Labels.EC) (target : EC)
    (aligned : HandlerEntry.Source.frames target = source.frames)
    (nearest : label ∉ source.frames) :
    let family := families label
    Vesper.Metatheory.Labels.Head
      (.hnd label (Vesper.Metatheory.Labels.plug source
        (.perform (.lbl label) (lexicalPayload family code))) (.var 0)
        (lexicalClause family fallback))
      counter (.nat (family.answer fallback code)) counter ∧
    Head (signatures families)
      (handler family label fallback (.hdlV owner)
        (plug target (.perform label 0 (family.payload code))))
      live next (.capture next .affine) (cleanup owner (family.answer fallback code))
      (live.set next (some (.kont .affine))) (next + 1) := by
  have free := free_from_frames target (label := label) (by rwa [aligned])
  dsimp only
  cases families label with
  | fail =>
    exact ⟨.capture (E := source) (.nat code) nearest,
      .capture (E := target) (o := 0) (c := onRaise .fail fallback)
        free (.natV code) (.hdlV owner) rfl⟩
  | cancel =>
    exact ⟨.capture (E := source) .unit nearest,
      .capture (E := target) (o := 0) (c := onRaise .cancel fallback)
        free .unitV (.hdlV owner) rfl⟩

/-- Discarding the continuation cannot strand a linear resource in the
intervening evaluation frames. This follows from the resumption frame
condition and the copy payload, including with nested handlers. -/
theorem captured_frame_discardable (families : Nat → Family) (label code : Nat)
    (inner : EC) (nearest : inner.Free (.user label))
    (typed : HasType (signatures families) Ctx.empty live
      (plug inner (.perform label 0 ((families label).payload code))) ty mode row) :
    DiscardR live := by
  obtain ⟨payload, _, _, _, _, split, operation, _, frame⟩ := plug_inv inner typed
  cases operation with
  | perform _ _ value included _ =>
    refine discardR_join split ?_ (rleM_affine_discard (frame _ nearest included).2)
    change HasType _ _ _ ((families label).payload code) (families label).argument _ _ at value
    cases found : families label with
    | fail =>
      rw [found] at value
      cases value with
      | natV _ _ discarded => exact discarded
    | cancel =>
      rw [found] at value
      cases value with
      | unitV _ discarded => exact discarded

theorem lexical_steps (outer : Vesper.Metatheory.Labels.EC) (counter : Nat)
    (family : Family) (fallback : Nat) (outcome : Exit) :
    Vesper.Metatheory.Labels.Steps
      (Vesper.Metatheory.Labels.plug outer (lexical family fallback outcome)) counter
      (Vesper.Metatheory.Labels.plug outer (.nat (result family fallback outcome))) (counter + 1) := by
  unfold lexical
  refine .step (.ctx (E := outer) .gen) ?_
  cases outcome with
  | returned value =>
    exact .step (.ctx (E := outer) (.ret (r := .var 0) (.nat value))) .refl
  | raised code =>
    have step := (contextual_dispatch (fun _ => family) counter fallback code 0 0
      (counter + 1) RCtx.empty .hole .hole rfl
      (by simp [Vesper.Metatheory.Labels.EC.frames])).1
    cases family <;> exact .step (.ctx (E := outer) step) .refl

namespace Places

open Vesper.Metatheory.Places (Place Stmt Val Frame Cfg CfgOK Pcg TyB Done
  cntFrames cntFibers cntVals liveN FreshSt slotAt upd)

def left : Place := ⟨.own 0, [false]⟩
def right : Place := ⟨.own 0, [true]⟩

def releaseRoot : List Stmt := [.consume (.move left)]
def releaseBoth : List Stmt := .consume (.move right) :: releaseRoot
def exchangeAndRelease : List Stmt := .swap left right :: releaseBoth

def machine (value : Val) (code : List Stmt) (live : Nat → Bool) (next : Nat) : Cfg :=
  ⟨[⟨0, [⟨[value], [], code⟩], false⟩], ⟨live, next⟩⟩

def owned (old incoming : Nat) : Nat → Bool :=
  fun r => decide (old = r ∨ incoming = r)

def initial (old incoming next : Nat) : Cfg :=
  machine (.pair (.hdl old) (.hdl incoming)) exchangeAndRelease (owned old incoming) next

def swapped (old incoming next : Nat) : Cfg :=
  machine (.pair (.hdl incoming) (.hdl old)) releaseBoth (owned old incoming) next

def displacedReleased (old incoming next : Nat) : Cfg :=
  machine (.pair (.hdl incoming) .undef) releaseRoot (upd (owned old incoming) old false) next

def final (old incoming next : Nat) : Cfg :=
  machine (.pair .undef .undef) [] (upd (upd (owned old incoming) old false) incoming false) next

private def entry : Pcg := ⟨[.full (.pair .hdl .hdl)], []⟩

private theorem moves_typed : ∃ next, TyB [] entry exchangeAndRelease next ∧ Done next := by
  refine ⟨_, .cons (.swap (t := .hdl) trivial rfl rfl ?_)
    (.cons (.consume (.move rfl)) (.cons (.consume (.move rfl)) (.nil _))), ?_⟩
  · simp [left, Vesper.Metatheory.Places.Place.Disj, Vesper.Metatheory.Places.Ovl,
      Vesper.Metatheory.Places.Pre]
  · intro shape member
    simp [entry, Vesper.Metatheory.Places.Pcg.setOwn, Vesper.Metatheory.Places.Sh.set] at member
    subst shape
    exact ⟨trivial, trivial⟩

theorem initial_typed {old incoming next : Nat} (different : old ≠ incoming)
    (oldFresh : old < next) (incomingFresh : incoming < next) :
    CfgOK [] (initial old incoming next) := by
  refine ⟨by simp [Vesper.Metatheory.Places.ProgOK], ?_, ?_, ?_, ?_⟩
  · intro fiber present
    simp [initial, machine] at present
    subst fiber
    constructor
    · intro i frame found
      cases i with
      | zero =>
        cases found
        exact ⟨entry, ⟨⟨⟨trivial, trivial⟩, trivial⟩, trivial, moves_typed⟩⟩
      | succ => simp at found
    · intro i a j b la lb ha
      cases i <;> simp [slotAt] at ha
  · intro resource
    simp [initial, machine, cntFibers, cntFrames, cntVals, Val.cnt, liveN, owned]
    split <;> split <;> split <;> simp_all
  · intro r live
    simp [initial, machine, owned] at live
    change r < next
    rcases live with rfl | rfl <;> assumption
  · intro fiber member
    simp [initial, machine] at member
    subst fiber
    simp [FreshSt, initial, machine, Val.allLt, oldFresh, incomingFresh]

theorem place_steps {old incoming next : Nat} (different : old ≠ incoming) :
    Vesper.Metatheory.Places.Step [] (initial old incoming next) (swapped old incoming next) ∧
    Vesper.Metatheory.Places.Step [] (swapped old incoming next)
      (displacedReleased old incoming next) ∧
    Vesper.Metatheory.Places.Step [] (displacedReleased old incoming next) (final old incoming next) := by
  let f₀ : Frame := ⟨[.pair (.hdl old) (.hdl incoming)], [], exchangeAndRelease⟩
  let f₁ : Frame := ⟨[.pair (.hdl incoming) (.hdl old)], [], releaseBoth⟩
  let f₂ : Frame := ⟨[.pair (.hdl incoming) .undef], [], releaseRoot⟩
  refine ⟨.run (i := 0) (f := ⟨0, [f₀], false⟩) rfl
    (.swap (pre := []) (fr := f₀) (p := left) (q := right) (rest := releaseBoth) rfl rfl rfl),
    .run (i := 0) (f := ⟨0, [f₁], false⟩) rfl
      (.consume (pre := []) (fr := f₁) (o := .move right) (rest := releaseRoot)
        (fr1 := f₁.wr 0 [true] .undef) (r := old) (S1 := ⟨owned old incoming, next⟩)
        rfl rfl rfl rfl ?_),
    .run (i := 0) (f := ⟨0, [f₂], false⟩) rfl
      (.consume (pre := []) (fr := f₂) (o := .move left) (rest := [])
        (fr1 := f₂.wr 0 [false] .undef) (r := incoming)
        (S1 := ⟨upd (owned old incoming) old false, next⟩) rfl rfl rfl rfl ?_)⟩
  · simp [owned]
  · simp [upd, owned, different.symm]

theorem place_execution {old incoming next : Nat} (different : old ≠ incoming)
    (oldFresh : old < next) (incomingFresh : incoming < next) :
    Vesper.Metatheory.Places.Steps [] (initial old incoming next) (final old incoming next) ∧
    CfgOK [] (initial old incoming next) ∧ CfgOK [] (final old incoming next) ∧
    ∀ r, (final old incoming next).st.live r = false := by
  obtain ⟨swap, releaseOld, releaseNew⟩ := place_steps (next := next) different
  have run := Vesper.Metatheory.Places.Steps.step swap (.step releaseOld (.step releaseNew (.refl _)))
  have checked := initial_typed different oldFresh incomingFresh
  refine ⟨run, checked, Vesper.Metatheory.Places.preservation_steps checked run, ?_⟩
  intro r
  simp [final, machine, upd, owned]
  intro hi ho
  exact ⟨Ne.symm ho, Ne.symm hi⟩

end Places

/-- An affine continuation token is internal to the control machine.
Project only owning handles onto the mutable-place store. -/
def Reflects (place : Vesper.Metatheory.Places.Cfg) (runtime : RCtx) : Prop :=
  ∀ r, place.st.live r = true ↔ runtime r = some .hdl

theorem exchange_projection (old incoming next : Nat)
    (oldFresh : old < next) (incomingFresh : incoming < next) (outcome : Exit) :
    let entered := owners old incoming
    let dispatched := dispatchStore entered next outcome
    Reflects (Places.initial old incoming next) entered ∧
    Reflects (Places.swapped old incoming next) dispatched ∧
    Reflects (Places.displacedReleased old incoming next) (dispatched.set old none) ∧
    Reflects (Places.final old incoming next) (remaining old incoming next outcome) := by
  have initial : Reflects (Places.initial old incoming next) (owners old incoming) := by
    intro resource
    simp [Places.initial, Places.machine, Places.owned, owners, resources,
      Vesper.Metatheory.Places.Val.cnt]
    by_cases held : old = resource <;> simp [held]
  have dispatched : Reflects (Places.swapped old incoming next)
      (dispatchStore (owners old incoming) next outcome) := by
    intro resource
    cases outcome with
    | returned => exact initial resource
    | raised =>
      by_cases fresh : resource = next
      · subst resource
        simp [Places.swapped, Places.machine, Places.owned, dispatchStore, RCtx.set,
          Nat.ne_of_lt oldFresh, Nat.ne_of_lt incomingFresh]
      · simp only [dispatchStore, RCtx.set, ite_eq_right fresh]
        exact initial resource
  have displaced : Reflects (Places.displacedReleased old incoming next)
      ((dispatchStore (owners old incoming) next outcome).set old none) := by
    intro resource
    by_cases gone : resource = old
    · subst resource
      simp [Places.displacedReleased, Places.machine, Vesper.Metatheory.Places.upd, RCtx.set]
    · simp only [Places.displacedReleased, Places.machine, Vesper.Metatheory.Places.upd,
        RCtx.set, ite_eq_right gone]
      exact dispatched resource
  refine ⟨initial, dispatched, displaced, ?_⟩
  intro resource
  by_cases gone : resource = incoming
  · subst resource
    simp [Places.final, Places.machine, Vesper.Metatheory.Places.upd, remaining, RCtx.set]
  · simp only [Places.final, Places.machine, Vesper.Metatheory.Places.upd,
      remaining, RCtx.set, ite_eq_right gone]
    exact displaced resource

/-- Both machines return the same natural, including when the clause
aborts. Handle ownership agrees with the checked place execution before
and after the exchange, after clause cleanup and at termination. -/
theorem source_place_correspondence (supply : HandlerEntry.Supply) (families : Nat → Family)
    (fallback old incoming next : Nat) (different : old ≠ incoming)
    (oldFresh : old < next) (incomingFresh : incoming < next)
    (oldOrdered : orderedGuard modes old = true) (newOrdered : orderedGuard modes incoming = true)
    (instrument : Instrumentation) (pending : List CheckedGhost) (outcome : Exit) (ticks : Nat) :
    let label := supply.next
    let family := families label
    let reserved := supply.reserve (lexicalSignature family)
    let answer := result family fallback outcome
    let start := before families label fallback old incoming next outcome pending
    let stop := after families label fallback old incoming next outcome
    let actions := trace old incoming next outcome
    let dispatched := dispatchStore start.annotated.runtime.live next outcome
    Vesper.Metatheory.Labels.HasType supply.allocated [] (lexical family fallback outcome) .nat [] ∧
    Vesper.Metatheory.Labels.Steps (lexical family fallback outcome) label
      (.nat answer) reserved.next ∧
    reserved.allocated label = some (lexicalSignature family) ∧
    (∀ older sig, supply.allocated older = some sig →
      older ≠ label ∧ reserved.allocated older = some sig) ∧
    GuardTyping.Checked (signatures families) modes start .nat .copy [] ∧
    ClockedTransitions (signatures families) instrument modes (actions.length + ticks)
      start actions ticks stop ∧
    Typed (signatures families) modes stop .nat .copy [] ∧
    stop.annotated.runtime.e = .natV answer ∧
    Vesper.Metatheory.Places.CfgOK [] (Places.initial old incoming next) ∧
    Vesper.Metatheory.Places.Steps [] (Places.initial old incoming next) (Places.final old incoming next) ∧
    Vesper.Metatheory.Places.CfgOK [] (Places.final old incoming next) ∧
    Reflects (Places.initial old incoming next) start.annotated.runtime.live ∧
    Reflects (Places.swapped old incoming next) dispatched ∧
    Reflects (Places.displacedReleased old incoming next) (dispatched.set old none) ∧
    Reflects (Places.final old incoming next) stop.annotated.runtime.live ∧
    guardEvents modes actions = [.release old, .release incoming] ∧
    (∀ resource, (Places.initial old incoming next).st.live resource = true →
      relCount resource actions = 1) ∧
    (∀ resource, (Places.final old incoming next).st.live resource = false ∧
      stop.annotated.runtime.live resource ≠ some .hdl) := by
  intro label family reserved answer start stop actions dispatched
  obtain ⟨checked, run, typed, once, _⟩ :=
    exchange_handler_exhausts families label fallback old incoming next different oldFresh
      incomingFresh oldOrdered newOrdered instrument pending outcome ticks
  obtain ⟨steps, initial, final, released⟩ := Places.place_execution different oldFresh incomingFresh
  obtain ⟨entry, exchange, cleanup, exit⟩ :=
    exchange_projection old incoming next oldFresh incomingFresh outcome
  refine ⟨lexical_typed supply family fallback outcome,
    lexical_steps .hole label family fallback outcome,
    Vesper.Metatheory.Labels.LCtx.ext_self _ _ _, ?_, checked, run, typed, rfl,
    initial, steps, final, entry, exchange, cleanup, exit,
    guard_trace next outcome oldOrdered newOrdered, ?_, ?_⟩
  · intro older sig live
    obtain ⟨fresh, kept, _⟩ := HandlerEntry.install_keeps_other_instances supply
      (lexicalSignature family) sig live
    exact ⟨fresh, kept⟩
  · exact fun r live => once r ((entry r).mp live)
  · intro r
    refine ⟨released r, fun live => ?_⟩
    have available := (exit r).mpr live
    rw [released] at available
    contradiction


theorem rejects_linear_capture {live : RCtx} (families : Nat → Family) (label code : Nat)
    (inner : EC) (nearest : inner.Free (.user label))
    (owned : live resource = some .hdl) :
    ¬ HasType (signatures families) Ctx.empty live
      (plug inner (.perform label 0 ((families label).payload code))) ty mode row := by
  intro typed
  have impossible := captured_frame_discardable families label code inner nearest typed
    resource .hdl owned
  cases impossible

/-- The rejected order is witnessed by a well-typed execution of the
program, even if the computation raises before returning a value. -/
theorem rejects_reversed_exchange (families : Nat → Family) (label fallback old incoming next : Nat)
    (different : old ≠ incoming) (oldFresh : old < next) (incomingFresh : incoming < next)
    (oldOrdered : orderedGuard modes old = true) (newOrdered : orderedGuard modes incoming = true)
    (outcome : Exit) :
    ¬ GuardTyping.Certified (signatures families) modes
      (program (families label) label fallback old incoming outcome) next [incoming, old] := by
  intro checked
  have steps := program_steps families label fallback old incoming next different oldFresh
    incomingFresh outcome
  obtain ⟨_, typed⟩ := GuardTyping.certified_order checked _ _ steps
  have tested := Vesper.OrderedContexts.typed_checks typed
  rw [guard_trace next outcome oldOrdered newOrdered,
    Vesper.OrderedContexts.out_of_order_release_rejected old incoming [] different.symm] at tested
  contradiction

def stackGuards : GuardModes where
  lookup _ := some ⟨.linear, .pinned, .uncontended, .lifo⟩
  orderedLinear := by
    intro _ mode found _
    injection found with same
    subst mode
    rfl

/-- A concrete store and guard stack meet the exhaustion premises for
both families, arbitrary payloads and fallback values. -/
theorem two_handles_exhaust (family : Family) (fallback : Nat) (outcome : Exit) :
    let families := fun _ : Nat => family
    let actions := trace 1 0 2 outcome
    let start := before families 0 fallback 1 0 2 outcome []
    let stop := after families 0 fallback 1 0 2 outcome
    GuardTyping.Checked (signatures families) stackGuards start .nat .copy [] ∧
    ClockedTransitions (signatures families) everyStep stackGuards 9 start actions 0 stop ∧
    stop.annotated.runtime.e = .natV (result family fallback outcome) ∧
    relCount 1 actions = 1 ∧ relCount 0 actions = 1 := by
  intro families actions start stop
  obtain ⟨checked, run, _, once, _⟩ := exchange_handler_exhausts (modes := stackGuards)
    families 0 fallback 1 0 2 (by decide) (by decide) (by decide) rfl rfl everyStep [] outcome 0
  exact ⟨checked, run, rfl, once 1 rfl, once 0 rfl⟩

end Vesper.MetatheoryUnified.Dispatch

#print axioms Vesper.MetatheoryUnified.Dispatch.program_typed
#print axioms Vesper.MetatheoryUnified.Dispatch.handler_dispatch
#print axioms Vesper.MetatheoryUnified.Dispatch.program_steps
#print axioms Vesper.MetatheoryUnified.Dispatch.exchange_handler_exhausts
#print axioms Vesper.MetatheoryUnified.Dispatch.lexical_typed
#print axioms Vesper.MetatheoryUnified.Dispatch.contextual_dispatch
#print axioms Vesper.MetatheoryUnified.Dispatch.captured_frame_discardable
#print axioms Vesper.MetatheoryUnified.Dispatch.lexical_steps
#print axioms Vesper.MetatheoryUnified.Dispatch.Places.initial_typed
#print axioms Vesper.MetatheoryUnified.Dispatch.Places.place_steps
#print axioms Vesper.MetatheoryUnified.Dispatch.Places.place_execution
#print axioms Vesper.MetatheoryUnified.Dispatch.exchange_projection
#print axioms Vesper.MetatheoryUnified.Dispatch.source_place_correspondence
#print axioms Vesper.MetatheoryUnified.Dispatch.rejects_linear_capture
#print axioms Vesper.MetatheoryUnified.Dispatch.rejects_reversed_exchange
#print axioms Vesper.MetatheoryUnified.Dispatch.two_handles_exhaust

namespace Vesper.MetatheoryUnified.Reachable

open Vesper.Metatheory.Polymorphism Vesper.OperationalGhostBridge
open HandlerEntry Dispatch

private theorem both_consumed {live residual : RCtx}
    (split : SplitR (owners 1 0) live residual)
    (exchange : HasType Sig Γ live (.swap (.hdlV 1) [] (.hdlV 0)) ty mode row) :
    residual = RCtx.empty := by
  cases exchange with
  | swap _ _ _ branches left _ right _ =>
    cases left with
    | hdlV _ _ old _ _ =>
      cases right with
      | hdlV _ _ incoming _ _ =>
        funext i
        match i with
        | 0 =>
          have first := split 0
          have second := branches 0
          have third := incoming 0
          simp [SRE, RCtx.single] at first second third
          change residual 0 = none
          grind
        | 1 =>
          have first := split 1
          have second := branches 1
          have third := old 1
          simp [SRE, RCtx.single] at first second third
          change residual 1 = none
          grind
        | n + 2 =>
          have free : owners 1 0 (n + 2) = none := by
            simp [owners, Vesper.PlacePolymorphismBridge.resources,
              Vesper.Metatheory.Places.Val.cnt]
          rcases split (n + 2) with ⟨_, eq⟩ | ⟨eq, _⟩
          · exact eq.symm.trans free
          · exact eq

def allocated (continuation : Expr) : Expr :=
  .letE .mint (.letE .mint (.letE (.swap (.var 0) [] (.var 1)) continuation))

/-- Recover a closed source allocation from a typing derivation over
the two concrete handles it produces. No restriction on the continuation
or its result type is needed. -/
theorem allocate_from_exchange
    (typed : HasType Sig Ctx.empty (owners 1 0)
      (.letE (.swap (.hdlV 1) [] (.hdlV 0)) continuation) ty mode row) :
    HasType Sig Ctx.empty RCtx.empty (allocated continuation) ty mode row := by
  let handle : Ty × Mode := (.hdl, .linear)
  refine .letE (split_left_all _) (splitR_empty_left _) (ε1 := []) (τ1 := .hdl) (m1 := .linear)
    (.mint discard_empty discardR_empty (Mode.le_refl _)) ?_ (frame_empty _)
    (by simp [RowSub]) (rowSub_refl _)
  refine .letE (split_right_all _) (splitR_empty_left _) (ε1 := []) (τ1 := .hdl) (m1 := .linear)
    (.mint discard_empty discardR_empty (Mode.le_refl _)) ?_
    ⟨fun _ _ _ _ => Mode.le_linear _, fun _ _ none => by cases none⟩
    (by simp [RowSub]) (rowSub_refl _)
  cases typed with
  | letE ctx split exchange tail _ lhs rhs =>
    have frameEmpty := both_consumed split exchange
    rw [frameEmpty, (split_empty ctx).2] at tail
    cases exchange with
    | swap _ _ _ _ old _ incoming modeOk =>
      cases old with
      | hdlV _ _ _ _ _ =>
        cases incoming with
        | hdlV _ _ _ _ _ =>
          exact .letE (split_left_all _) (splitR_empty_left _)
            (.swap (.var 0) (.var 1) (split_two handle handle) (splitR_empty_left _)
              (var_only0 (b := handle) (Mode.le_refl _)) rfl
              (var_only1 (b := handle) (Mode.le_refl _)) modeOk)
            tail (frame_empty _) lhs rhs

def closed (family : Family) (label fallback : Nat) (outcome : Exit) : Expr :=
  allocated (afterExchange family label fallback outcome)

def environment (family : Family) := signatures (fun _ => family)

def template (family : Family) (fallback : Nat) (outcome : Exit) :
    Template (environment family) .nat .copy [] where
  firstLabel := 0
  signature := lexicalSignature family
  specialize label := closed family label fallback outcome
  checked label _ :=
    allocate_from_exchange (program_typed (fun _ => family) label fallback 1 0 (by decide) outcome)
  noEscape := by simp [Ty.Lab]

def actions (outcome : Exit) : List Act :=
  .mint 0 :: .silent :: .mint 1 :: .silent :: trace 1 0 2 outcome

def answer (family : Family) (fallback : Nat) (outcome : Exit) : Conf :=
  ⟨.natV (result family fallback outcome), remaining 1 0 2 outcome, dispatchNext 2 outcome⟩

private theorem allocations :
    (RCtx.empty.set 0 (some .hdl)).set 1 (some .hdl) = owners 1 0 := by
  funext r
  match r with
  | 0 | 1 => rfl
  | r + 2 =>
    simp [RCtx.empty, RCtx.set, owners, Vesper.PlacePolymorphismBridge.resources,
      Vesper.Metatheory.Places.Val.cnt]

theorem closed_steps (family : Family) (label fallback : Nat) (outcome : Exit) :
    Steps (environment family) ⟨closed family label fallback outcome, RCtx.empty, 0⟩
      (actions outcome) (answer family fallback outcome) := by
  let tail := afterExchange family label fallback outcome
  let exchange := Expr.letE (.swap (.var 0) [] (.var 1)) tail
  refine .cons (.ctx (.letC .hole (.letE .mint exchange)) .mint) ?_
  refine .cons (.ctx .hole (.letV (.hdlV 0))) ?_
  refine .cons (.ctx (.letC .hole (subst 1 (.hdlV 0) exchange)) .mint) ?_
  refine .cons (.ctx .hole (.letV (.hdlV 1))) ?_
  have close : subst 0 (.hdlV 1) (subst 1 (.hdlV 0) exchange) =
      program family label fallback 1 0 outcome := by
    cases outcome <;> cases family <;> rfl
  simp only [plug, close, Nat.zero_add, allocations]
  exact program_steps (fun _ => family) label fallback 1 0 2
    (by decide) (by decide) (by decide) outcome

/-- The acquisition order comes from allocation in the program. Every
assignment of LIFO markers checks, including the two simultaneous guards. -/
theorem closed_guards (modes : GuardModes) (outcome : Exit) :
    Vesper.OrderedContexts.check [] (guardEvents modes (actions outcome)) = some [] := by
  cases older : orderedGuard modes 0 <;> cases newer : orderedGuard modes 1 <;>
    cases outcome <;>
    simp [actions, trace, dispatchAction, guardEvents, List.filterMap_cons, guardEvent, older, newer] <;> rfl

theorem closed_checked (modes : GuardModes) (family : Family) (supply : Supply)
    (fallback : Nat) (outcome : Exit) (pending : List CheckedGhost) :
    GuardTyping.Checked (environment family) modes
      (initialState (template family fallback outcome) supply pending) .nat .copy [] :=
  ⟨(install_is_typed _ supply (Nat.zero_le _) _).1,
    ⟨List.nodup_nil, by simp [initialState]⟩,
    GuardTyping.certified_of_terminal_path (closed_steps family supply.next fallback outcome)
      (.inl (.natV _)) (closed_guards modes outcome)⟩

private def update (live : RCtx) : Act → RCtx
  | .silent => live
  | .mint id => live.set id (some .hdl)
  | .consume id => live.set id none
  | .capture id mode => live.set id (some (.kont mode))
  | .resume id => live.set id none

private theorem step_update (step : Step Sig start action stop) :
    stop.live = update start.live action := by
  cases step with
  | ctx _ head => cases head <;> rfl

theorem deterministic (first : Step Sig start action stop)
    (second : Step Sig start event target) :
    action = event ∧ stop = target := by
  obtain ⟨same, term, counter⟩ := GuardTyping.control_deterministic first second rfl rfl
  have store := (step_update first).trans ((congrArg (update start.live) same).trans
    (step_update second).symm)
  cases stop
  cases target
  simp only at term store counter
  exact ⟨same, by cases term; cases store; cases counter; rfl⟩

private theorem no_terminal_step (terminal : IsVal start.e ∨ start.e = .abort)
    (step : Step Sig start action stop) : False := by
  cases step with
  | ctx context head =>
    rcases terminal with value | abort
    · cases context with
      | hole =>
        simp only [plug] at value
        cases head <;> cases value
      | letC | handleC => cases value
    · cases context with
      | hole =>
        simp only [plug] at abort
        subst_vars
        cases head
      | letC | handleC => cases abort

/-- Every erased prefix factors a complete execution through the same
intermediate store and control state. -/
theorem erased_prefix (complete : Steps Sig start full stop)
    (terminal : IsVal stop.e ∨ stop.e = .abort)
    (taken : Steps Sig start leading current) :
    ∃ rest, full = leading ++ rest ∧ Steps Sig current rest stop := by
  induction taken generalizing full with
  | refl => exact ⟨_, rfl, complete⟩
  | cons step _ ih =>
    cases complete with
    | refl => exact False.elim (no_terminal_step terminal step)
    | cons first remaining =>
      obtain ⟨rfl, rfl⟩ := deterministic first step
      obtain ⟨rest, same, tail⟩ := ih remaining
      exact ⟨rest, by simp [same], tail⟩

theorem erased_terminal_unique (first : Steps Sig start full stop)
    (terminal : IsVal stop.e ∨ stop.e = .abort)
    (second : Steps Sig start leading current)
    (finished : IsVal current.e ∨ current.e = .abort) :
    full = leading ∧ stop = current := by
  obtain ⟨rest, same, tail⟩ := erased_prefix first terminal second
  cases tail with
  | refl => exact ⟨by simpa using same, rfl⟩
  | cons step _ => exact False.elim (no_terminal_step finished step)

/-- The guard stack of an erased prefix is unique. No order derivation
for the trace or for any intermediate term is supplied. -/
theorem checked_reachable (checked : GuardTyping.Checked Sig modes initial ty mode row)
    (taken : Steps Sig initial.annotated.runtime leading current)
    (instrument : Instrumentation) :
    ∃ output, Transitions Sig instrument modes initial leading ⟨⟨current, []⟩, output⟩ ∧
      GuardTyping.Checked Sig modes ⟨⟨current, []⟩, output⟩ ty mode row ∧
      (∀ stack, Vesper.OrderedContexts.Typed initial.guards (guardEvents modes leading) stack →
        stack = output) := by
  obtain ⟨stack, run⟩ := (GuardTyping.checked_ghost_erasure (instrument := instrument)
    (pending := initial.annotated.pending) checked.2.2).mpr taken
  have preserved {before after : Configuration} {trace : List Act}
      (run : Transitions Sig instrument modes before trace after)
      (typed : GuardTyping.Checked Sig modes before ty mode row) :
      GuardTyping.Checked Sig modes after ty mode row := by
    induction run with
    | refl => exact typed
    | ghost step _ ih => exact ih (GuardTyping.checked_preservation step typed)
    | runtime step _ ih => exact ih (GuardTyping.checked_preservation step typed)
  refine ⟨stack, run, preserved run checked, ?_⟩
  intro alternative valid
  exact Option.some.inj ((Vesper.OrderedContexts.typed_checks valid).symm.trans
    (Vesper.OrderedContexts.typed_checks (erase_ordered run).2))

def Safe (Sig : Nat → EffSig) (instrument : Instrumentation) (modes : GuardModes)
    (state : Configuration) (ty : Ty) (mode : Mode) (row : Row) : Prop :=
  GuardTyping.Checked Sig modes state ty mode row ∧
  ((Ready state.annotated ∧ (IsVal state.annotated.runtime.e ∨ state.annotated.runtime.e = .abort)) ∨
    ∃ action after, Transition Sig instrument modes state action after) ∧
  (∀ action after, Transition Sig instrument modes state action after →
    GuardTyping.Checked Sig modes after ty mode row) ∧
  (∀ actions result, (∃ output, Transitions Sig instrument modes state actions ⟨⟨result, []⟩, output⟩) ↔
    Steps Sig state.annotated.runtime actions result)

theorem checked_safe (checked : GuardTyping.Checked Sig modes state ty mode row)
    (closed : ∀ label, Label.user label ∉ row) :
    Safe Sig instrument modes state ty mode row :=
  ⟨checked, GuardTyping.checked_progress checked closed,
    fun _ _ step => GuardTyping.checked_preservation step checked,
    fun _ _ => GuardTyping.checked_ghost_erasure checked.2.2⟩

/-- Every reachable erased state of the generated program has a safe
annotation for every assignment of guard modes. The rest of its execution
is determined, including both handle releases and any affine capture. -/
theorem dispatch_prefix (modes : GuardModes) (instrument : Instrumentation)
    (family : Family) (supply : Supply) (fallback : Nat) (outcome : Exit)
    (pending : List CheckedGhost)
    (taken : Steps (environment family)
      ⟨closed family supply.next fallback outcome, RCtx.empty, 0⟩ leading current) :
    let Sig := environment family
    let start := initialState (template family fallback outcome) supply pending
    ∃ stack rest,
      actions outcome = leading ++ rest ∧
      Transitions Sig instrument modes start leading ⟨⟨current, []⟩, stack⟩ ∧
      (∀ ghosts, Safe Sig instrument modes ⟨⟨current, ghosts⟩, stack⟩ .nat .copy []) ∧
      Steps Sig current rest (answer family fallback outcome) := by
  have checked := closed_checked modes family supply fallback outcome pending
  obtain ⟨stack, lifted, preserved, _⟩ := checked_reachable checked taken instrument
  obtain ⟨rest, same, tail⟩ := erased_prefix (closed_steps family supply.next fallback outcome)
    (.inl (.natV _)) taken
  exact ⟨stack, rest, same, lifted, fun _ => checked_safe preserved (by simp), tail⟩

/-- Generating the lexical label and installing the checked template use
the same supply. Installation starts from the empty store. The thirteen
runtime actions include both acquisitions and all cleanup. -/
theorem dispatch_installs (modes : GuardModes) (instrument : Instrumentation)
    (family : Family) (supply : Supply) (fallback : Nat) (outcome : Exit)
    (pending : List CheckedGhost) (extra : Nat) :
    let Sig := environment family
    let site := template family fallback outcome
    let reserved := supply.reserve (lexicalSignature family)
    let start := initialState site supply pending
    let stop : Configuration := ⟨⟨answer family fallback outcome, []⟩, []⟩
    Vesper.Metatheory.Labels.HasType supply.allocated [] (lexical family fallback outcome) .nat [] ∧
    Vesper.Metatheory.Labels.Steps (lexical family fallback outcome) supply.next
      (.nat (result family fallback outcome)) reserved.next ∧
    reserved.allocated supply.next = some site.signature ∧
    EntryTyped Sig modes .nat .copy [] (.pending site supply pending) ∧
    EntryStep Sig instrument modes .nat .copy [] (.pending site supply pending) none
      (.running reserved start) ∧
    ClockedTransitions Sig instrument modes (13 + extra) start (actions outcome) extra stop ∧
    EntryTyped Sig modes .nat .copy [] (.running reserved stop) ∧
    stop.annotated.runtime.e = .natV (result family fallback outcome) ∧
    (∀ id, (Act.mint id ∈ actions outcome ∨ Act.capture id .linear ∈ actions outcome) →
      relCount id (actions outcome) = 1) ∧
    (∀ id, Vesper.OrderedContexts.releases id (guardEvents modes (actions outcome)) =
      Vesper.OrderedContexts.acquisitions id (guardEvents modes (actions outcome))) := by
  intro Sig site reserved start stop
  have checked := closed_checked modes family supply fallback outcome pending
  have ready : EntryTyped Sig modes .nat .copy [] (.pending site supply pending) :=
    .pending (Nat.zero_le _) (GuardTyping.certified_order checked.2.2)
  have len : (actions outcome).length = 13 := rfl
  obtain ⟨install, timed, final, _, _, released, balanced⟩ :=
    installed_handler_terminal_run (instrument := instrument) (budget := 13 + extra)
      site supply pending ready (by simp) (closed_steps family supply.next fallback outcome)
      (.inl (.natV _)) (by omega)
  rw [len, Nat.add_sub_cancel_left] at timed
  exact ⟨lexical_typed supply family fallback outcome,
    lexical_steps .hole supply.next family fallback outcome,
    Vesper.Metatheory.Labels.LCtx.ext_self _ _ _, ready, install, timed, final, rfl,
    released, balanced⟩

/-- Uniqueness and exact exhaustion apply to every terminal erased run.
No execution, order, or termination premise is needed for existence,
which follows independently from dispatch_installs. -/
theorem dispatch_terminal (family : Family) (label fallback : Nat) (outcome : Exit)
    (run : Steps (environment family) ⟨closed family label fallback outcome, RCtx.empty, 0⟩
      taken stop)
    (finished : IsVal stop.e ∨ stop.e = .abort) :
    taken = actions outcome ∧ stop = answer family fallback outcome ∧
    relCount 0 taken = 1 ∧ relCount 1 taken = 1 ∧
    (∀ id, stop.live id ≠ some .hdl) := by
  obtain ⟨rfl, rfl⟩ := erased_terminal_unique run finished
    (closed_steps family label fallback outcome) (.inl (.natV _))
  have empty := (Dispatch.Places.place_execution (old := 1) (incoming := 0) (next := 2)
    (by decide) (by decide) (by decide)).2.2.2
  have reflects := (exchange_projection 1 0 2 (by decide) (by decide) outcome).2.2.2
  refine ⟨rfl, rfl, ?_, ?_, ?_⟩
  · cases outcome <;> rfl
  · cases outcome <;> rfl
  · intro id owned
    have live := (reflects id).mpr owned
    rw [empty] at live
    contradiction

end Vesper.MetatheoryUnified.Reachable

#print axioms Vesper.MetatheoryUnified.Reachable.allocate_from_exchange
#print axioms Vesper.MetatheoryUnified.Reachable.closed_steps
#print axioms Vesper.MetatheoryUnified.Reachable.closed_guards
#print axioms Vesper.MetatheoryUnified.Reachable.closed_checked
#print axioms Vesper.MetatheoryUnified.Reachable.deterministic
#print axioms Vesper.MetatheoryUnified.Reachable.erased_prefix
#print axioms Vesper.MetatheoryUnified.Reachable.erased_terminal_unique
#print axioms Vesper.MetatheoryUnified.Reachable.checked_reachable
#print axioms Vesper.MetatheoryUnified.Reachable.checked_safe
#print axioms Vesper.MetatheoryUnified.Reachable.dispatch_prefix
#print axioms Vesper.MetatheoryUnified.Reachable.dispatch_installs
#print axioms Vesper.MetatheoryUnified.Reachable.dispatch_terminal

namespace Vesper.MetatheoryUnified.Reachable

open Vesper.Metatheory.Polymorphism Vesper.OperationalGhostBridge
open Vesper.ClockQuotientSafety (ClockedProp ClockClosed Later force_clock_closed)
open HandlerEntry
open Dispatch (Family Exit)

/-- The quotient forgets the ghost queue. At any budget it reflects the
runtime trace and its exact input and output stacks. -/
theorem public_observation_budget (state : Configuration) :
    publicObservation Sig instrument modes events result (Quot.mk SameRuntime state) ticks ↔
      events.length ≤ ticks ∧
      Steps Sig state.annotated.runtime events result.1 ∧
      Vesper.OrderedContexts.Typed state.guards (guardEvents modes events) result.2 := by
  change Observes Sig instrument modes events result state ticks ↔ _
  unfold Observes
  exact and_congr_right fun _ => unified_ghost_erasure_bisimulation

/-- A single fixed nonempty trace cannot be observed from budget zero.
This also bounds the use of publicObservation_force at the unshifted clock. -/
theorem nonempty_not_clock_closed (events : List Act) (nonempty : events ≠ []) :
    ¬ ClockClosed (Later (publicObservation Sig instrument modes events result state)) := by
  intro delayed
  induction state using Quot.ind with
  | _ representative =>
    have zero := force_clock_closed delayed 0
    have length := ((public_observation_budget representative).mp zero).1
    exact nonempty (List.length_eq_zero_iff.mp (Nat.eq_zero_of_le_zero length))

/-- The clock index counts unused ticks beyond an explicit minimum.
The minimum is charged even when there are no spare ticks. -/
def fromBudget (minimum : Nat) (observation : ClockedProp) : ClockedProp :=
  fun extra => observation (minimum + extra)

/-- At every lower bound, delayed validity for all spare ticks is
equivalent to a real execution within that bound. -/
theorem delayed_observation_exact (state : Configuration) (minimum : Nat) :
    ClockClosed (Later (fromBudget minimum
      (publicObservation Sig instrument modes events result (Quot.mk SameRuntime state)))) ↔
    ∃ remaining, ClockedTransitions Sig instrument modes minimum state events remaining
      ⟨⟨result.1, []⟩, result.2⟩ := by
  rw [← clocked_observation_iff]
  constructor
  · intro delayed
    exact force_clock_closed delayed 0
  · rintro ⟨fits, run⟩ tick
    cases tick with
    | zero => trivial
    | succ extra => exact ⟨Nat.le_trans fits (Nat.le_add_right _ _), run⟩

/-- For a checked program with a terminating erased run, every terminal
observation on the quotient recovers the same events and result. This
also rules out a shorter execution returning some different answer. -/
theorem terminal_observation {result : Conf}
    (checked : GuardTyping.Checked Sig modes initial ty mode row)
    (complete : Steps Sig initial.annotated.runtime full stop)
    (finished : IsVal stop.e ∨ stop.e = .abort)
    (terminal : IsVal result.e ∨ result.e = .abort) :
    (∃ guards, publicObservation Sig instrument modes events (result, guards)
      (Quot.mk SameRuntime initial) ticks) ↔
      events = full ∧ result = stop ∧ full.length ≤ ticks := by
  constructor
  · rintro ⟨guards, observed⟩
    obtain ⟨fits, run, _⟩ := (public_observation_budget initial).mp observed
    obtain ⟨same, equal⟩ := erased_terminal_unique run terminal complete finished
    exact ⟨same, equal, same ▸ fits⟩
  · rintro ⟨rfl, rfl, fits⟩
    obtain ⟨guards, valid⟩ := GuardTyping.certified_order checked.2.2 _ _ complete
    exact ⟨guards, (public_observation_budget initial).mpr ⟨fits, complete, valid⟩⟩


/-- Forcing a delayed observation at the chosen minimum yields the
ordinary observation at every larger budget, on any representative. -/
theorem force_from_budget
    (delayed : ClockClosed (Later (fromBudget minimum
      (publicObservation Sig instrument modes events result state))))
    (fits : minimum ≤ budget) :
    publicObservation Sig instrument modes events result state budget := by
  have valid := force_clock_closed delayed (budget - minimum)
  unfold fromBudget at valid
  rwa [Nat.add_sub_of_le fits] at valid

/-- A generated program witnesses clock closure with a nonempty trace.
All thirteen actions must fit, even if the observer allows other values,
abort, different traces and different final guard stacks. -/
theorem dispatch_observation (modes : GuardModes) (instrument : Instrumentation)
    (family : Family) (supply : Supply) (fallback : Nat) (outcome : Exit)
    (pending : List CheckedGhost) :
    let Sig := environment family
    let start := initialState (template family fallback outcome) supply pending
    let state := Quot.mk SameRuntime start
    let observation := publicObservation Sig instrument modes (actions outcome)
      (answer family fallback outcome, []) state
    (actions outcome).length = 13 ∧
    ClockClosed (Later (fromBudget 13 observation)) ∧
    ClockClosed (fromBudget 13 observation) ∧
    (∀ ticks, observation ticks ↔ 13 ≤ ticks) ∧
    (∀ ticks, (∃ events result guards, (IsVal result.e ∨ result.e = .abort) ∧
      publicObservation Sig instrument modes events (result, guards) state ticks) ↔
      13 ≤ ticks) := by
  intro Sig start state observation
  obtain ⟨_, _, _, _, _, clocked, _⟩ :=
    dispatch_installs modes instrument family supply fallback outcome pending 0
  have delayed : ClockClosed (Later (fromBudget 13 observation)) :=
    (delayed_observation_exact start 13).mpr ⟨0, clocked⟩
  have fits (ticks : Nat) (bound : 13 ≤ ticks) : observation ticks :=
    force_from_budget delayed bound
  refine ⟨rfl, delayed, force_clock_closed delayed, ?_, ?_⟩
  · intro ticks
    exact ⟨fun observed => ((public_observation_budget start).mp observed).1, fits ticks⟩
  · intro ticks
    constructor
    · rintro ⟨events, result, guards, terminal, observed⟩
      have checked := closed_checked modes family supply fallback outcome pending
      have complete := closed_steps family supply.next fallback outcome
      exact ((terminal_observation (instrument := instrument) (ticks := ticks)
        (events := events) checked complete (.inl (.natV _)) terminal).mp
        ⟨guards, observed⟩).2.2
    · intro bound
      exact ⟨actions outcome, answer family fallback outcome, [], .inl (.natV _), fits ticks bound⟩

end Vesper.MetatheoryUnified.Reachable

#print axioms Vesper.MetatheoryUnified.Reachable.public_observation_budget
#print axioms Vesper.MetatheoryUnified.Reachable.nonempty_not_clock_closed
#print axioms Vesper.MetatheoryUnified.Reachable.delayed_observation_exact
#print axioms Vesper.MetatheoryUnified.Reachable.terminal_observation
#print axioms Vesper.MetatheoryUnified.Reachable.force_from_budget
#print axioms Vesper.MetatheoryUnified.Reachable.dispatch_observation

/-! Field moves in the tracked record fragment of stage2/src/linear.ves.
Inputs are instantiated fields after substitution. A split is the immutable
part list behind a snapshot index. Unknown records and unavailable paths
fail the move. -/
namespace Vesper.MetatheoryUnified.FieldMoves

open Vesper.UnifiedTypeTheory (ModeVec UsageMode)
open Vesper.Metatheory.Polymorphism (Ty)

structure Field where
  name : Nat
  modal : ModalField
  explicitFloor : Bool
  omitted : explicitFloor = false → modal.floor.usage = modal.intrinsic.usage

/-- The world reserves zero for an omitted floor. -/
def modality (f : Field) : Nat :=
  if f.explicitFloor then f.modal.floor.usage.rank + 1 else 0

def tracked (f : Field) : Bool :=
  modality f == UsageMode.linear.rank + 1 || f.modal.ty.kind == .linear

theorem tracked_iff_floor (f : Field) : tracked f = true ↔ f.modal.floor.usage = .linear := by
  have bound := f.modal.wellFormed.1
  have omitted := f.omitted
  unfold tracked modality
  rw [← f.modal.kindMatches]
  cases e : f.explicitFloor <;> cases i : f.modal.intrinsic.usage <;>
    cases m : f.modal.floor.usage <;> simp [e, i, m, coreUsage] at *

theorem required_of_tracked (declared : ModeVec) (fields : List Field)
    (member : f ∈ fields) (linear : tracked f = true) :
    (aggregateMode declared [fields.map Field.modal]).usage = .linear := by
  let mode := aggregateMode declared [fields.map Field.modal]
  have bound := ((aggregate_le_iff declared mode [fields.map Field.modal]).mp
    (by simp [mode])).2 _ (List.mem_singleton_self _) _ (List.mem_map_of_mem member)
  have usage := bound.1
  rw [(tracked_iff_floor f).mp linear] at usage
  change mode.usage = .linear
  cases h : mode.usage <;> simp [h] at usage ⊢

inductive State where
  | live
  | moved
  | unknown
  | split (name : Nat) (child tail : State)
  deriving DecidableEq

def owed : State → Bool
  | .live => true
  | .split _ child tail => owed child || owed tail
  | _ => false

/-- A moved tail ends the scan. An omitted field has no recorded move. -/
def scan (name : Nat) : State → State
  | .split key child tail => if key = name then child else scan name tail
  | _ => .live

def fieldState (name : Nat) (old : State) : State :=
  match old with
  | .split .. => scan name old
  | _ => old

def nextChild (selected : Nat) (old : State) (descend : Field → State) (f : Field) : State :=
  if f.name = selected then descend f else fieldState f.name old

/-- Reverse iteration with prepend_part. The callback performs the move
at the remaining path. A failed recursive move poisons the whole result. -/
def rebuild (selected : Nat) (old : State) (descend : Field → State) : List Field → State
  | [] => .moved
  | f :: fs =>
    let tail := rebuild selected old descend fs
    if !tracked f then tail else
    let child := nextChild selected old descend f
    if tail = .unknown ∨ (f.name = selected ∧ child = .unknown) then .unknown
    else .split f.name child tail

def moveField (world : Ty → List Field) (ty : Ty) (old : State) : List Nat → State
  | [] => .moved
  | name :: path =>
    let fields := world ty
    if fields.any (fun f => tracked f && f.name == name) then
      rebuild name old (fun f => moveField world f.modal.ty (fieldState f.name old) path) fields
    else .unknown

variable {fields : List Field} {sibling : Field} {selected : Nat} {old : State}
    {descend : Field → State}

theorem rebuild_owed (ok : rebuild selected old descend fields ≠ .unknown) :
    owed (rebuild selected old descend fields) = true ↔
      ∃ f ∈ fields, f.modal.floor.usage = .linear ∧ owed (nextChild selected old descend f) = true := by
  induction fields with
  | nil => simp [rebuild, owed]
  | cons f fs ih =>
    simp only [rebuild] at ok ⊢
    by_cases keep : tracked f = true
    · simp only [keep, Bool.not_true, Bool.false_eq_true, ↓reduceIte] at ok ⊢
      split at ok
      · contradiction
      next good =>
        rw [ite_eq_right good, owed, Bool.or_eq_true, ih (fun bad => good (.inl bad))]
        have floor := (tracked_iff_floor f).mp keep
        simp only [List.mem_cons]
        grind
    · simp [keep] at ok ⊢
      rw [ih ok]
      have skip := mt (tracked_iff_floor f).mpr keep
      grind

private theorem scan_child (member : sibling ∈ fields)
    (linear : tracked sibling = true)
    (distinct : ∀ f ∈ fields, f.name = sibling.name → f.name = selected → f = sibling)
    (ok : rebuild selected old descend fields ≠ .unknown) :
    scan sibling.name (rebuild selected old descend fields) = nextChild selected old descend sibling ∧
    rebuild selected old descend fields ≠ .moved ∧
    (sibling.name = selected → nextChild selected old descend sibling ≠ .unknown) := by
  induction fields with
  | nil => contradiction
  | cons f fs ih =>
    simp only [rebuild] at ok ⊢
    by_cases keep : tracked f = true
    · simp only [keep, Bool.not_true, Bool.false_eq_true, ↓reduceIte] at ok ⊢
      split at ok
      · contradiction
      next good =>
        rw [ite_eq_right good, scan]
        split
        next same =>
          by_cases hit : f.name = selected
          · have eq := distinct f (by simp) same hit
            subst f
            exact ⟨rfl, by simp, fun selected' bad => good (.inr ⟨selected', bad⟩)⟩
          · simp [nextChild, same.symm, hit]
        next other =>
          have inside := (List.mem_cons.mp member).resolve_left (fun h => other (h ▸ rfl))
          have sub := ih inside (fun g m => distinct g (.tail _ m)) (fun bad => good (.inl bad))
          exact ⟨sub.1, by simp, sub.2.2⟩
    · simp [keep] at ok ⊢
      exact ih ((List.mem_cons.mp member).resolve_left (fun h => keep (h ▸ linear)))
        (fun g m => distinct g (.tail _ m)) ok

theorem move_preserves_sibling {world : Ty → List Field} {ty : Ty} {path : List Nat}
    (member : sibling ∈ world ty) (linear : tracked sibling = true)
    (different : sibling.name ≠ selected)
    (ok : moveField world ty old (selected :: path) ≠ .unknown) :
    let result := moveField world ty old (selected :: path)
    fieldState sibling.name result = fieldState sibling.name old ∧
      (owed (fieldState sibling.name old) = true → owed result = true) := by
  simp only [moveField] at ok ⊢
  split at ok
  next found =>
    rw [ite_eq_left found]
    obtain ⟨preserved, splitState, _⟩ := scan_child member linear
      (fun _ _ same hit => (different (same.symm.trans hit)).elim) ok
    simp only [nextChild, different, ↓reduceIte] at preserved
    refine ⟨?_, fun debt => (rebuild_owed ok).mpr
      ⟨sibling, member, (tracked_iff_floor sibling).mp linear, by simp [nextChild, different, debt]⟩⟩
    generalize rebuild _ _ _ _ = result at *
    cases result <;> simp_all [fieldState, scan]
  · contradiction

theorem move_selected {world : Ty → List Field} {ty : Ty} {path : List Nat}
    (member : sibling ∈ world ty) (linear : tracked sibling = true)
    (unique : ∀ f ∈ world ty, f.name = sibling.name → f = sibling)
    (ok : moveField world ty old (sibling.name :: path) ≠ .unknown) :
    let result := moveField world ty old (sibling.name :: path)
    let child := moveField world sibling.modal.ty (fieldState sibling.name old) path
    fieldState sibling.name result = child ∧ child ≠ .unknown ∧
      (owed child = true → owed result = true) := by
  simp only [moveField] at ok ⊢
  split at ok
  next found =>
    rw [ite_eq_left found]
    obtain ⟨preserved, splitState, defined⟩ := scan_child member linear
      (fun f m eq _ => unique f m eq) ok
    simp only [nextChild, ↓reduceIte] at preserved defined
    refine ⟨?_, defined trivial, fun debt => (rebuild_owed ok).mpr
      ⟨sibling, member, (tracked_iff_floor sibling).mp linear, by simp [nextChild, debt]⟩⟩
    generalize rebuild _ _ _ _ = result at *
    cases result <;> simp_all [fieldState, scan]
  · contradiction

/-- Follow resolved declarations through a nested record. Distinct field
names identify the type used for the recursive descent. -/
inductive LinearPath (world : Ty → List Field) : Ty → List Nat → Prop where
  | endAt (ty : Ty) : LinearPath world ty []
  | step {ty : Ty} {f : Field} {rest : List Nat} :
      f ∈ world ty → f.modal.floor.usage = .linear →
      (∀ g ∈ world ty, g.name = f.name → g = f) →
      LinearPath world f.modal.ty rest → LinearPath world ty (f.name :: rest)

def separate : List Nat → List Nat → Prop
  | i :: p, j :: q => i ≠ j ∨ separate p q
  | _, _ => False

def owedAt : List Nat → State → Prop
  | [], s => s = .live
  | i :: p, s => owed s = true ∧ owedAt p (fieldState i s)

theorem owedAt_live (p : List Nat) : owedAt p .live := by
  induction p with
  | nil => rfl
  | cons i p ih => exact ⟨rfl, ih⟩

theorem owed_of_owedAt {p : List Nat} {s : State} (h : owedAt p s) : owed s = true := by
  cases p with
  | nil => cases h; rfl
  | cons => exact h.1

theorem move_preserves_path {p q : List Nat} {world : Ty → List Field} {ty : Ty}
    (route : LinearPath world ty p) (apart : separate p q) (prior : owedAt p old)
    (ok : moveField world ty old q ≠ .unknown) : owedAt p (moveField world ty old q) := by
  induction route generalizing old q with
  | endAt => cases q <;> contradiction
  | @step ty f rest member floor unique route ih =>
    cases q with
    | nil => contradiction
    | cons key more =>
      have linear := (tracked_iff_floor f).mpr floor
      by_cases same : f.name = key
      · subst key
        obtain ⟨selectedChild, known, inherits⟩ := move_selected member linear unique ok
        have child := ih (apart.resolve_left (fun eq => eq rfl)) prior.2 known
        exact ⟨inherits (owed_of_owedAt child), by rw [selectedChild]; exact child⟩
      · obtain ⟨preserved, inherits⟩ := move_preserves_sibling member linear same ok
        exact ⟨inherits (owed_of_owedAt prior.2), by rw [preserved]; exact prior.2⟩

/-! Numeric snapshots. The three reserved states precede the split list
indices. A representation witnesses successful arena lookups and the
cached obligation bit, including for nested records. -/
def live : Nat := 0
def moved : Nat := 1
def unknown : Nat := 2
def firstSplit : Nat := 3

structure Part where
  name : Nat
  child : Nat
  tail : Nat
  debt : Bool

abbrev Arena := List Part

inductive Represents (arena : Arena) : Nat → State → Prop where
  | live : Represents arena live .live
  | moved : Represents arena moved .moved
  | unknown : Represents arena unknown .unknown
  | split {i : Nat} {p : Part} {c t : State} :
      arena[i]? = some p →
      Represents arena p.child c →
      Represents arena p.tail t →
      p.tail < i + firstSplit →
      p.debt = (owed c || owed t) →
      Represents arena (i + firstSplit) (.split p.name c t)

variable {a b : Arena} {index : Nat} {s t : State}

theorem Represents.unique (r : Represents a index s) (r' : Represents a index t) :
    s = t := by
  induction r generalizing t with
  | live => cases r'; rfl
  | moved => cases r'; rfl
  | unknown => cases r'; rfl
  | split get child tail smaller cached ihc iht =>
    cases r' with
    | split found c t _ _ =>
      have same := Option.some.inj (get.symm.trans found)
      cases same
      rw [ihc c, iht t]

def Extends (a b : Arena) : Prop := ∀ (i : Nat) (p : Part), a[i]? = some p → b[i]? = some p

theorem Extends.refl (a : Arena) : Extends a a := fun _ _ h => h

theorem Extends.trans {c : Arena} (ab : Extends a b) (bc : Extends b c) : Extends a c :=
  fun _ _ h => bc _ _ (ab _ _ h)

theorem Represents.extend (r : Represents a index s) (ab : Extends a b) :
    Represents b index s := by
  induction r with
  | live => exact .live
  | moved => exact .moved
  | unknown => exact .unknown
  | split get _ _ smaller cached ihc iht => exact .split (ab _ _ get) ihc iht smaller cached

def cachedOwed (a : Arena) (index : Nat) : Bool :=
  if index < firstSplit then index == live
  else ((a[index - firstSplit]?).map Part.debt).getD true

theorem Represents.cached (r : Represents a index s) : cachedOwed a index = owed s := by
  cases r with
  | live | moved | unknown => rfl
  | split get _ _ _ cached =>
    simp [cachedOwed, get, cached, owed]
    omega

def Valid (a : Arena) : Prop :=
  ∀ (i : Nat) (p : Part), a[i]? = some p → ∃ c t,
    Represents a p.child c ∧ Represents a p.tail t ∧ p.tail < i + firstSplit ∧
    p.debt = (owed c || owed t)

theorem Represents.bound (r : Represents a index s) : index < a.length + firstSplit := by
  cases r with
  | live | moved | unknown =>
    simp only [FieldMoves.live, FieldMoves.moved, FieldMoves.unknown, firstSplit]
    omega
  | split get _ _ _ _ =>
    exact Nat.add_lt_add_right (List.getElem?_eq_some_iff.mp get).choose _

theorem empty_valid : Valid [] := by simp [Valid]

def matchesPart (key child tail : Nat) (p : Part) : Bool :=
  p.name == key && p.child == child && p.tail == tail

def prependPart (a : Arena) (key child tail : Nat) : Arena × Nat :=
  let i := a.findIdx (matchesPart key child tail)
  if i < a.length then (a, i + firstSplit)
  else (a ++ [⟨key, child, tail, cachedOwed a child || cachedOwed a tail⟩], a.length + firstSplit)

structure Outcome (a : Arena) (out : Arena × Nat) (expected : State) : Prop where
  valid : Valid out.1
  extendsArena : Extends a out.1
  represents : Represents out.1 out.2 expected

theorem prepend_correct (key : Nat) {child tail : Nat} (valid : Valid a)
    (c : Represents a child s) (t' : Represents a tail t) :
    Outcome a (prependPart a key child tail) (.split key s t) := by
  unfold prependPart
  dsimp only
  split
  next hit =>
    have same := List.findIdx_getElem (w := hit)
    simp only [matchesPart, Bool.and_eq_true, beq_iff_eq] at same
    obtain ⟨⟨nameEq, childEq⟩, tailEq⟩ := same
    obtain ⟨x, y, childRep, tailRep, smaller, debt⟩ := valid _ _ (List.getElem?_eq_getElem hit)
    have rep := Represents.split (List.getElem?_eq_getElem hit) childRep tailRep smaller debt
    rw [childEq] at childRep
    rw [tailEq] at tailRep
    rw [nameEq, childRep.unique c, tailRep.unique t'] at rep
    exact ⟨valid, .refl _, rep⟩
  next miss =>
    let p : Part := ⟨key, child, tail, cachedOwed a child || cachedOwed a tail⟩
    have append : Extends a (a ++ [p]) := by
      intro i q found
      rw [List.getElem?_append_left (List.getElem?_eq_some_iff.mp found).choose]
      exact found
    have debt : p.debt = (owed s || owed t) := by simp [p, c.cached, t'.cached]
    have last : (a ++ [p])[a.length]? = some p := by simp
    refine ⟨?_, append, .split last (c.extend append) (t'.extend append) t'.bound debt⟩
    intro i q found
    change (a ++ [p])[i]? = some q at found
    by_cases old : i < a.length
    · rw [List.getElem?_append_left old] at found
      obtain ⟨x, y, xc, yt, smaller, cached⟩ := valid i q found
      exact ⟨x, y, xc.extend append, yt.extend append, smaller, cached⟩
    · have bound := (List.getElem?_eq_some_iff.mp found).choose
      simp only [List.length_append, List.length_cons, List.length_nil] at bound
      have eq : i = a.length := by omega
      rw [eq, last] at found
      cases found
      subst i
      exact ⟨s, t, c.extend append, t'.extend append, t'.bound, debt⟩

/-- The termination guard follows from prepend_part allocating strictly
after the tail. It cannot fail on represented lists. -/
def scanIndex (a : Arena) (name index : Nat) : Nat :=
  if index < firstSplit then live else
  match a[index - firstSplit]? with
  | none => moved
  | some part =>
    if part.name = name then part.child
    else if _smaller : part.tail < index then scanIndex a name part.tail else moved
termination_by index

def fieldIndex (a : Arena) (name index : Nat) : Nat :=
  if index < firstSplit then index else scanIndex a name index

theorem scan_correct (r : Represents a index s) (name : Nat) :
    Represents a (scanIndex a name index) (scan name s) := by
  induction r with
  | live | moved | unknown =>
    rw [scanIndex, ite_eq_left (by decide)]
    exact .live
  | @split i p c t get child tail smaller cached ihc iht =>
    rw [scanIndex, ite_eq_right (by omega), Nat.add_sub_cancel, get]
    simp only [scan]
    split
    · exact child
    · exact iht

theorem field_correct (r : Represents a index s) (name : Nat) :
    Represents a (fieldIndex a name index) (fieldState name s) := by
  have scanned := scan_correct r name
  cases r with
  | live => exact .live
  | moved => exact .moved
  | unknown => exact .unknown
  | split =>
    rw [fieldIndex, ite_eq_right (by omega)]
    exact scanned

/-- Numerical version of the backwards field loop. Each iteration reads
the current parts table after all later fields have been processed. -/
def rebuildIndex (selected index : Nat) (step : Field → Arena → Nat → Arena × Nat)
    (a : Arena) : List Field → Arena × Nat
  | [] => (a, moved)
  | f :: fs =>
    let out := rebuildIndex selected index step a fs
    if !tracked f then out else
    if out.2 = unknown then out else
    let child := fieldIndex out.1 f.name index
    if f.name = selected then
      let next := step f out.1 child
      if next.2 = unknown then next else prependPart next.1 f.name next.2 out.2
    else prependPart out.1 f.name child out.2

def moveIndex (world : Ty → List Field) (ty : Ty) (a : Arena) (index : Nat) :
    List Nat → Arena × Nat
  | [] => (a, moved)
  | name :: path =>
    let fields := world ty
    let out := rebuildIndex name index
      (fun f arena n => moveIndex world f.modal.ty arena n path) a fields
    if fields.any (fun f => tracked f && f.name == name) then out
    else (out.1, unknown)

theorem Represents.unknown_iff (r : Represents a index s) :
    index = FieldMoves.unknown ↔ s = .unknown := by
  cases r with
  | live | moved | unknown => decide
  | @split i =>
    have diff : i + firstSplit ≠ FieldMoves.unknown := by
      unfold firstSplit FieldMoves.unknown
      omega
    simp [diff]

theorem Outcome.weaken {out : Arena × Nat} (o : Outcome b out s) (ab : Extends a b) :
    Outcome a out s :=
  ⟨o.valid, ab.trans o.extendsArena, o.represents⟩

theorem rebuild_correct {step : Field → Arena → Nat → Arena × Nat}
    (valid : Valid a) (r : Represents a index old)
    (recursive : ∀ (f : Field) {b : Arena} {n : Nat}, Valid b →
      Represents b n (fieldState f.name old) → Outcome b (step f b n) (descend f)) :
    Outcome a (rebuildIndex selected index step a fields)
      (rebuild selected old descend fields) := by
  induction fields with
  | nil => exact ⟨valid, .refl _, .moved⟩
  | cons f fs ih =>
    simp only [rebuildIndex, rebuild]
    by_cases keep : tracked f = true
    · simp only [keep, Bool.not_true, Bool.false_eq_true, ↓reduceIte]
      have child := field_correct (r.extend ih.extendsArena) f.name
      simp only [ih.represents.unknown_iff]
      split
      next bad =>
        simp only [bad, true_or, ↓reduceIte]
        rwa [bad] at ih
      next ok =>
        simp only [ok, false_or, nextChild]
        by_cases same : f.name = selected
        · subst selected
          have nested := recursive f ih.valid child
          simp only [↓reduceIte, true_and, nested.represents.unknown_iff]
          split
          next bad =>
            have weakened := nested.weaken ih.extendsArena
            rwa [bad] at weakened
          next good =>
            exact (prepend_correct _ nested.valid nested.represents
              (ih.represents.extend nested.extendsArena)).weaken
                (ih.extendsArena.trans nested.extendsArena)
        · simp only [same, ↓reduceIte, false_and]
          exact (prepend_correct _ ih.valid child ih.represents).weaken ih.extendsArena
    · simpa [keep] using ih

theorem move_correct (world : Ty → List Field) (path : List Nat) {ty : Ty}
    (valid : Valid a) (r : Represents a index old) :
    Outcome a (moveIndex world ty a index path) (moveField world ty old path) := by
  induction path generalizing a index old ty with
  | nil => exact ⟨valid, .refl _, .moved⟩
  | cons name path ih =>
    have proof := rebuild_correct (selected := name) (fields := world ty)
      (descend := fun f => moveField world f.modal.ty (fieldState f.name old) path)
      (step := fun f b n => moveIndex world f.modal.ty b n path)
      valid r (fun f {_ _} v r' => ih v r')
    simp only [moveIndex, moveField]
    split
    · exact proof
    · exact ⟨proof.valid, proof.extendsArena, .unknown⟩

/-- The required-binding arm of join_into. None in a snapshot means a
dead edge. None as the result indicates the E0309 mismatch. -/
def merge (left right : Option Nat) : Option (Option Nat) :=
  match left, right with
  | none, r => some r
  | l, none => some l
  | some l, some r =>
    if l = r then some (some l)
    else if l = unknown ∨ r = unknown then some (some unknown)
    else none

theorem merge_known {l r : Nat} (left : l ≠ unknown) (right : r ≠ unknown) :
    merge (some l) (some r) = if l = r then some (some l) else none := by
  simp [merge, left, right]

theorem mismatch_rejected {l r : Nat} (left : Represents a l s) (right : Represents a r t)
    (ls : s ≠ .unknown) (rs : t ≠ .unknown) (different : s ≠ t) :
    merge (some l) (some r) = none := by
  rw [merge_known (mt left.unknown_iff.mp ls) (mt right.unknown_iff.mp rs)]
  split
  next same => subst r; exact (different (left.unique right)).elim
  · rfl

def pathIndex (a : Arena) (index : Nat) : List Nat → Nat
  | [] => index
  | key :: more => pathIndex a (fieldIndex a key index) more

/-- Successful projected takes in walk_record_field, including its
precheck against repeating a move. -/
def project (world : Ty → List Field) (ty : Ty) (a : Arena) (index : Nat)
    (key : Nat) (more : List Nat) : Option (Arena × Nat) :=
  if pathIndex a index (key :: more) ≠ live then none else
  let out := moveIndex world ty a index (key :: more)
  if out.2 = unknown then none else some out

structure Obligation (a : Arena) (index : Nat) (key : List Nat) : Prop where
  preserved : ∃ state, Represents a index state ∧ owedAt key state

theorem Obligation.extend {key : List Nat} (o : Obligation a index key) (ab : Extends a b) :
    Obligation b index key := by
  obtain ⟨s, rep, preserved⟩ := o.preserved
  exact ⟨s, rep.extend ab, preserved⟩

theorem Obligation.debt {key : List Nat} (o : Obligation a index key) :
    cachedOwed a index = true ∧ index ≠ unknown := by
  obtain ⟨s, rep, preserved⟩ := o.preserved
  have debt := owed_of_owedAt preserved
  exact ⟨rep.cached.trans debt, fun eq => by rw [rep.unknown_iff.mp eq] at debt; contradiction⟩

theorem project_correct {world : Ty → List Field} {ty : Ty} {more : List Nat}
    {out : Arena × Nat} {key : List Nat} (route : LinearPath world ty key)
    (different : separate key (selected :: more))
    (valid : Valid a) (prior : Obligation a index key)
    (accepted : project world ty a index selected more = some out) :
    Valid out.1 ∧ Extends a out.1 ∧ Obligation out.1 out.2 key := by
  obtain ⟨state, rep, preserved⟩ := prior.preserved
  have correct := move_correct world (selected :: more) (ty := ty) valid rep
  unfold project at accepted
  split at accepted
  · contradiction
  next available =>
    dsimp only at accepted
    split at accepted
    · contradiction
    next known =>
      cases accepted
      have ok := mt correct.represents.unknown_iff.mpr known
      exact ⟨correct.valid, correct.extendsArena,
        ⟨_, correct.represents, move_preserves_path route different preserved ok⟩⟩

def Retains (a : Arena) (key : List Nat) (snap : Option Nat) : Prop :=
  ∀ i, snap = some i → Obligation a i key

theorem merge_retains {key : List Nat} {l r joined : Option Nat}
    (left : Retains a key l) (right : Retains a key r) (ok : merge l r = some joined) :
    Retains a key joined := by
  cases l with
  | none => cases ok; exact right
  | some i =>
    cases r with
    | none => cases ok; exact left
    | some j =>
      rw [merge_known (left _ rfl).debt.2 (right _ rfl).debt.2] at ok
      split at ok
      · cases ok; exact left
      · contradiction

/-- The projection events for one binding between its initialization and
the next whole-value operation. A stopped edge has no successor at this
join. Checks on returns and other exits are separate. -/
inductive Flow where
  | stay
  | stop
  | take (key : Nat) (more : List Nat)
  | seq (first second : Flow)
  | branch (first second : Flow)

def avoids (key : List Nat) : Flow → Prop
  | .stay | .stop => True
  | .take name more => separate key (name :: more)
  | .seq x y | .branch x y => avoids key x ∧ avoids key y

/-- The second arm restores the incoming index. It keeps every interned
part from the first arm so the snapshots share a table at merge. -/
def run (world : Ty → List Field) (ty : Ty) :
    Flow → Arena → Nat → Option (Arena × Option Nat)
  | .stay, a, i => some (a, some i)
  | .stop, a, _ => some (a, none)
  | .take name more, a, i =>
    (project world ty a i name more).map (fun out => (out.1, some out.2))
  | .seq x y, a, i =>
    match run world ty x a i with
    | some (b, some j) => run world ty y b j
    | other => other
  | .branch x y, a, i => do
    let (b, l) ← run world ty x a i
    let (c, r) ← run world ty y b i
    let joined ← merge l r
    pure (c, joined)

theorem run_retains {world : Ty → List Field} {ty : Ty} {flow : Flow}
    {out : Arena × Option Nat} {path : List Nat} (route : LinearPath world ty path)
    (apart : avoids path flow) (valid : Valid a) (prior : Obligation a index path)
    (accepted : run world ty flow a index = some out) :
    Valid out.1 ∧ Extends a out.1 ∧ Retains out.1 path out.2 := by
  induction flow generalizing a index out with
  | stay =>
    cases accepted
    exact ⟨valid, .refl _, by intro i eq; cases eq; exact prior⟩
  | stop =>
    cases accepted
    exact ⟨valid, .refl _, by simp [Retains]⟩
  | take key more =>
    rw [run, Option.map_eq_some_iff] at accepted
    obtain ⟨pair, taken, rfl⟩ := accepted
    obtain ⟨v, e, o⟩ := project_correct route apart valid prior taken
    exact ⟨v, e, by intro i eq; cases eq; exact o⟩
  | seq x y ix iy =>
    rw [run] at accepted
    cases first : run world ty x a index with
    | none => rw [first] at accepted; contradiction
    | some pair =>
      rw [first] at accepted
      obtain ⟨b, snap⟩ := pair
      obtain ⟨v, ab, keep⟩ := ix apart.1 valid prior first
      cases snap with
      | none => cases accepted; exact ⟨v, ab, keep⟩
      | some j =>
        obtain ⟨v', bc, result⟩ := iy apart.2 v (keep j rfl) accepted
        exact ⟨v', ab.trans bc, result⟩
  | branch x y ix iy =>
    simp only [run, bind, Option.bind_eq_some_iff] at accepted
    obtain ⟨⟨b, left⟩, first, ⟨c, right⟩, second, snap, joined, accepted⟩ := accepted
    cases accepted
    obtain ⟨v, ab, keep⟩ := ix apart.1 valid prior first
    obtain ⟨v', bc, keep'⟩ := iy apart.2 v (prior.extend ab) second
    exact ⟨v', ab.trans bc, merge_retains (fun i h => (keep i h).extend bc) keep' joined⟩

def checkLive (declared : ModeVec) (fields : List Field) (arena : Arena) (index : Nat) : Bool :=
  (aggregateMode declared [fields.map Field.modal]).usage != .linear || !cachedOwed arena index

/-- Every continuing accepted projection trace that leaves a linear
sibling untouched fails the owned binding's scope-exit check. Arbitrary
nested paths, branch orders and previously interned parts are allowed. -/
theorem projected_floor_cannot_exit {world : Ty → List Field} {ty : Ty} {flow : Flow}
    {last name : Nat} {rest : List Nat} (declared : ModeVec)
    (route : LinearPath world ty (name :: rest)) (apart : avoids (name :: rest) flow)
    (valid : Valid a) (accepted : run world ty flow a live = some (b, some last)) :
    checkLive declared (world ty) b last = false := by
  have start : Obligation a live (name :: rest) := ⟨.live, .live, owedAt_live _⟩
  have result := (run_retains route apart valid start accepted).2.2 last rfl
  cases route with
  | step member floor _ _ =>
    have linear := required_of_tracked declared _ member ((tracked_iff_floor _).mpr floor)
    simp [checkLive, linear, result.debt.1]

private theorem rebuild_leaf_defined (key : Nat) (source : State) (fs : List Field) :
    rebuild key source (fun _ => .moved) fs ≠ .unknown := by
  induction fs with
  | nil => simp [rebuild]
  | cons f fs ih =>
    by_cases chosen : f.name = key <;> simp [rebuild, nextChild, chosen, ih]
    all_goals split <;> simp_all

theorem Represents.moved_iff (r : Represents a index s) :
    index = FieldMoves.moved ↔ s = .moved := by
  cases r with
  | live | moved | unknown => decide
  | @split i =>
    have diff : i + firstSplit ≠ FieldMoves.moved := by
      unfold firstSplit FieldMoves.moved
      omega
    simp [diff]

/-- A first projection of a linear resource succeeds in every valid
arena. Looking it up again finds the moved marker, including when the
other fields still contain live resources. -/
theorem take_once {world : Ty → List Field} {ty : Ty} {f : Field}
    (valid : Valid a) (member : f ∈ world ty) (linear : f.modal.ty.kind = .linear)
    (unique : ∀ g ∈ world ty, g.name = f.name → g = f) :
    ∃ b j, project world ty a live f.name [] = some (b, j) ∧
      fieldIndex b f.name j = moved ∧ project world ty b j f.name [] = none := by
  have trackedField : tracked f = true := by simp [tracked, linear]
  have found : (world ty).any (fun g => tracked g && g.name == f.name) = true :=
    List.any_eq_true.mpr ⟨f, member, by simp [trackedField]⟩
  have known : moveField world ty .live [f.name] ≠ .unknown := by
    simp only [moveField, found, ↓reduceIte]
    exact rebuild_leaf_defined _ _ _
  have computed := move_correct world [f.name] (ty := ty) valid (.live : Represents a live .live)
  have ok := mt computed.represents.unknown_iff.mp known
  have marker := (field_correct computed.represents f.name).moved_iff.mpr
    (move_selected member trackedField unique known).1
  refine ⟨_, _, ?_, marker, ?_⟩
  · simp only [project, pathIndex, ok, ↓reduceIte]
    rfl
  · simp only [project, pathIndex, marker]
    rw [ite_eq_left (by decide : moved ≠ live)]

/-- Boundary case of the field loop. A successful move of any resource
cannot silently drop a scalar sibling whose only obligation is the explicit
floor. Its branch snapshot is usable for a join but cannot leave scope. -/
theorem mixed_record_rejected {world : Ty → List Field} {ty : Ty} {f : Field}
    (valid : Valid a) (declared : ModeVec) (member : f ∈ world ty)
    (linear : f.modal.ty.kind = .linear) (other : sibling ∈ world ty)
    (scalar : sibling.modal.ty.kind = .copy)
    (explicitFloor : modality sibling = UsageMode.linear.rank + 1)
    (unique : ∀ g ∈ world ty, ∀ h ∈ world ty, g.name = h.name → g = h) :
    ∃ b j, project world ty a live f.name [] = some (b, j) ∧
      checkLive declared (world ty) b j = false := by
  obtain ⟨b, j, ok, _⟩ := take_once valid member linear (fun g m => unique g m f member)
  refine ⟨b, j, ok, ?_⟩
  have apart : sibling.name ≠ f.name := by
    intro same
    rw [unique sibling other f member same, linear] at scalar
    contradiction
  have floor := (tracked_iff_floor sibling).mp (by simp [tracked, explicitFloor])
  have route : LinearPath world ty [sibling.name] :=
    .step other floor (fun g m => unique g m sibling other) (.endAt _)
  apply projected_floor_cannot_exit (flow := .take f.name []) declared route
    (Or.inl apart) valid
  simp [run, ok]

end Vesper.MetatheoryUnified.FieldMoves

#print axioms Vesper.MetatheoryUnified.FieldMoves.tracked_iff_floor
#print axioms Vesper.MetatheoryUnified.FieldMoves.required_of_tracked
#print axioms Vesper.MetatheoryUnified.FieldMoves.rebuild_owed
#print axioms Vesper.MetatheoryUnified.FieldMoves.move_preserves_sibling
#print axioms Vesper.MetatheoryUnified.FieldMoves.move_selected
#print axioms Vesper.MetatheoryUnified.FieldMoves.move_preserves_path
#print axioms Vesper.MetatheoryUnified.FieldMoves.prepend_correct
#print axioms Vesper.MetatheoryUnified.FieldMoves.field_correct
#print axioms Vesper.MetatheoryUnified.FieldMoves.move_correct
#print axioms Vesper.MetatheoryUnified.FieldMoves.mismatch_rejected
#print axioms Vesper.MetatheoryUnified.FieldMoves.merge_retains
#print axioms Vesper.MetatheoryUnified.FieldMoves.run_retains
#print axioms Vesper.MetatheoryUnified.FieldMoves.projected_floor_cannot_exit
#print axioms Vesper.MetatheoryUnified.FieldMoves.take_once
#print axioms Vesper.MetatheoryUnified.FieldMoves.mixed_record_rejected
