import MetatheoryUnified

/-!
Effect rows are upper bounds. A term can retain a user label in its
row and still be safe at every reachable state. Here a local control
derivation supplies progress for every such row. Terminal exhaustion
uses resource typing alone, even when no graph has been supplied.
-/
namespace Vesper.MetatheoryOpen

open Vesper.Metatheory.Polymorphism Vesper.OperationalGhostBridge
open Vesper.MetatheoryUnified

/-- Only consumption and resumption inspect the resource store. Typing
of the focused redex gives the required entry in both cases. -/
private theorem replay_head
    (head : Head Sig expression witness counter action result unused next)
    (typed : HasType Sig Ctx.empty region expression ty mode row)
    (included : ∀ id entry, region id = some entry → live id = some entry) :
    ∃ store, Head Sig expression live counter action result store next := by
  cases head with
  | letV value => exact ⟨_, .letV value⟩
  | letAbort => exact ⟨_, .letAbort⟩
  | letPairV left right => exact ⟨_, .letPairV left right⟩
  | ifzZ => exact ⟨_, .ifzZ⟩
  | ifzS => exact ⟨_, .ifzS⟩
  | mint => exact ⟨_, .mint⟩
  | consume =>
    cases typed with
    | consume _ owner =>
      obtain ⟨_, same, present⟩ := canon_hdl owner (.hdlV _)
      cases same
      exact ⟨_, .consume (included _ _ present)⟩
  | arithOk ok => exact ⟨_, .arithOk ok⟩
  | arithAbort failed => exact ⟨_, .arithAbort failed⟩
  | handleRet state value => exact ⟨_, .handleRet state value⟩
  | handleAbort => exact ⟨_, .handleAbort⟩
  | capture free value state clause => exact ⟨_, .capture free value state clause⟩
  | resume _ value state =>
    cases typed with
    | resume _ _ _ ctx _ split _ continuation _ _ _ =>
      rw [(split_empty ctx).1] at continuation
      obtain ⟨_, _, same, present⟩ := canon_kont continuation (.kontV _ _)
      cases same
      exact ⟨_, .resume (sub_left split included _ _ present) value state⟩
  | app function argument => exact ⟨_, .app function argument⟩
  | appFix function argument => exact ⟨_, .appFix function argument⟩
  | rapp value => exact ⟨_, .rapp value⟩
  | get value read => exact ⟨_, .get value read⟩
  | swap old incoming read write => exact ⟨_, .swap old incoming read write⟩
  | swap2 value write => exact ⟨_, .swap2 value write⟩

/-- A control step witnessed at any store can be replayed in every
store that types the same expression. -/
theorem replay_step (step : Step Sig before action after)
    (typed : HasType Sig Ctx.empty live before.e ty mode row) :
    ∃ store, Step Sig ⟨before.e, live, before.next⟩ action ⟨after.e, store, after.next⟩ := by
  cases step with
  | ctx context head =>
    obtain ⟨_, _, _, _, _, split, inner, _, _⟩ := plug_inv context typed
    obtain ⟨_, actual⟩ := replay_head head inner (sub_left split (fun _ _ present => present))
    exact ⟨_, .ctx context actual⟩

/-- All finite prefixes replay with identical control and allocator
counters under a fresh store that types the starting expression. -/
theorem replay_steps (run : Steps Sig before actions after)
    (typed : WT Sig ⟨before.e, live, before.next⟩ ty mode row) :
    ∃ store, Steps Sig ⟨before.e, live, before.next⟩ actions ⟨after.e, store, after.next⟩ ∧
      WT Sig ⟨after.e, store, after.next⟩ ty mode row := by
  induction run generalizing live with
  | refl => exact ⟨_, .refl _, typed⟩
  | cons step _ ih =>
    obtain ⟨_, actual⟩ := replay_step step typed.1
    obtain ⟨_, tail, final⟩ := ih (preservation actual typed)
    exact ⟨_, .cons actual tail, final⟩

/-- The graph supplies an actual next redex at every nonterminal
vertex. Replay it against the typed store, without excluding user labels. -/
theorem certified_progress
    (typed : HasType Sig Ctx.empty live expression ty mode row)
    (checked : GuardTyping.Certified Sig modes expression counter guards) :
    IsVal expression ∨ expression = .abort ∨
    ∃ action after stack,
      Step Sig ⟨expression, live, counter⟩ action after ∧
      Vesper.OrderedContexts.Typed guards (guardEvents modes [action]) stack ∧
      GuardTyping.Certified Sig modes after.e after.next stack := by
  cases GuardTyping.certified_closed _ _ _ checked with
  | value value => exact .inl value
  | abort => exact .inr (.inl rfl)
  | focus context head valid successor =>
    obtain ⟨_, step⟩ := replay_step (.ctx context head) typed
    exact .inr (.inr ⟨_, _, _, step, Vesper.OrderedContexts.checked_is_typed _ _ _ valid, successor⟩)

theorem checked_progress (checked : GuardTyping.Checked Sig modes state ty mode row) :
    (Ready state.annotated ∧
      (IsVal state.annotated.runtime.e ∨ state.annotated.runtime.e = .abort)) ∨
      ∃ action after, Transition Sig instrument modes state action after := by
  obtain ⟨⟨runtime, pending⟩, guards⟩ := state
  cases pending with
  | cons proof rest =>
    obtain ⟨_, _, _, _, completed, _⟩ := checked_ghost_terminates proof
    exact .inr ⟨none, _, .ghost (.ghost completed)⟩
  | nil =>
    rcases certified_progress checked.1.1 checked.2.2 with value | abort | ⟨action, _, _, step, order, _⟩
    · exact .inl ⟨rfl, .inl value⟩
    · exact .inl ⟨rfl, .inr abort⟩
    · exact .inr ⟨some action, _, .runtime (.runtime step) order⟩

theorem checked_safe (checked : GuardTyping.Checked Sig modes state ty mode row) :
    Reachable.Safe Sig instrument modes state ty mode row :=
  ⟨checked, checked_progress checked,
    fun _ _ step => GuardTyping.checked_preservation step checked,
    fun _ _ => GuardTyping.checked_ghost_erasure checked.2.2⟩

/-- Every erased prefix has a unique guard stack. Even with arbitrary
pending annotations the resulting configuration progresses, preserves
its typing in a step and reflects further erased traces. -/
theorem reachable_safety
    (checked : GuardTyping.Checked Sig modes initial ty mode row)
    (taken : Steps Sig initial.annotated.runtime events current)
    (instrument : Instrumentation) :
    ∃ output, Transitions Sig instrument modes initial events ⟨⟨current, []⟩, output⟩ ∧
      (∀ ghosts, Reachable.Safe Sig instrument modes ⟨⟨current, ghosts⟩, output⟩ ty mode row) ∧
      (∀ stack, Vesper.OrderedContexts.Typed initial.guards (guardEvents modes events) stack →
        stack = output) := by
  obtain ⟨_, run, typed, unique⟩ := Reachable.checked_reachable checked taken instrument
  exact ⟨_, run, fun _ => checked_safe typed, unique⟩

/-- Instrumented prefixes include partially drained ghost queues. -/
theorem transition_safety
    (checked : GuardTyping.Checked Sig modes initial ty mode row)
    (run : Transitions Sig instrument modes initial events current) :
    Reachable.Safe Sig instrument modes current ty mode row := by
  induction run with
  | refl => exact checked_safe checked
  | ghost step _ ih => exact ih (GuardTyping.checked_preservation step checked)
  | runtime step _ ih => exact ih (GuardTyping.checked_preservation step checked)


/-- Runtime occupancy counts handles and continuations, including affine
continuations that remain available when an aborting clause exits. -/
def occupancy (store : RCtx) (id : Nat) : Nat :=
  if (store id).isSome then 1 else 0

def allocates (id : Nat) : Act → Bool
  | .mint other | .capture other _ => other == id
  | _ => false

private theorem head_balance
    (head : Head Sig expression before counter action result after next)
    (fresh : Fresh before counter) (id : Nat) :
    occupancy after id + (if isRel id action then 1 else 0) =
      occupancy before id + (if allocates id action then 1 else 0) := by
  cases head <;> try rfl
  case mint =>
    by_cases same : id = counter
    · subst id
      simp [occupancy, RCtx.set, isRel, allocates, fresh _ (Nat.le_refl _)]
    · simp [occupancy, RCtx.set, isRel, allocates, same, Ne.symm same]
  case consume =>
    rename_i owner present
    by_cases same : id = owner
    · subst id
      simp [occupancy, RCtx.set, isRel, allocates, present]
    · simp [occupancy, RCtx.set, isRel, allocates, same, Ne.symm same]
  case capture =>
    by_cases same : id = counter
    · subst id
      simp [occupancy, RCtx.set, isRel, allocates, fresh _ (Nat.le_refl _)]
    · simp [occupancy, RCtx.set, isRel, allocates, same, Ne.symm same]
  case resume =>
    rename_i owner _ _ _ _ _ _ present
    by_cases same : id = owner
    · subst id
      simp [occupancy, RCtx.set, isRel, allocates, present]
    · simp [occupancy, RCtx.set, isRel, allocates, same, Ne.symm same]

/-- Per-identifier conservation holds at every prefix, including prefixes
of nonterminating programs. No effect, result, or order premise is needed. -/
theorem store_balance (run : Steps Sig before actions after)
    (fresh : Fresh before.live before.next) (id : Nat) :
    occupancy after.live id + relCount id actions =
      occupancy before.live id + actions.countP (allocates id) := by
  induction run with
  | refl => rfl
  | cons step _ ih =>
    have tail := ih (step_fresh step fresh)
    cases step with
    | ctx _ head =>
      have first := head_balance head fresh id
      simp only [relCount, List.countP_cons] at tail ⊢
      omega

theorem prefix_balance (run : ClockedTransitions Sig instrument modes budget
    before actions remaining after) (fresh : Fresh before.annotated.runtime.live
      before.annotated.runtime.next) (id : Nat) :
    actions.length + remaining = budget ∧
    occupancy after.annotated.runtime.live id + relCount id actions =
      occupancy before.annotated.runtime.live id + actions.countP (allocates id) ∧
    after.guards.count id + Vesper.OrderedContexts.releases id (guardEvents modes actions) =
      before.guards.count id + Vesper.OrderedContexts.acquisitions id (guardEvents modes actions) := by
  obtain ⟨steps, clock⟩ := clocked_transitions_iff.mp run
  obtain ⟨annotated, ordered⟩ := erase_ordered steps
  exact ⟨clock, store_balance (erase_annotated_steps annotated) fresh id,
    Vesper.OrderedContexts.ordered_conservation ordered id⟩


/-- An abort returns no resources. For a value, either its usage bound
or its intrinsic kind must allow discarding it. A linear result can
instead transfer an obligation to the caller. -/
def Finished (state : Conf) (ty : Ty) (mode : Mode) : Prop :=
  (IsVal state.e ∧ (Mode.Le mode .affine ∨ Mode.Le ty.kind .affine)) ∨ state.e = .abort

theorem terminal_discardable (typed : WT Sig state ty mode row)
    (finished : Finished state ty mode) : DiscardR state.live := by
  rcases finished with ⟨value, discardable⟩ | abort
  · obtain ⟨_, _, split, discarded, actual, kind⟩ := val_inv typed.1 value
    have bound := discardable.elim (Mode.le_trans kind) id
    exact discardR_join split (rleM_affine_discard (rleM_mono (vt_rleM actual) bound)) discarded
  · exact terminal_no_linear typed (.inr abort)

def Obligation (live : RCtx) (actions : List Act) (id : Nat) : Prop :=
  (∃ entry, live id = some entry ∧ entry.q = .linear) ∨
    Act.mint id ∈ actions ∨ Act.capture id .linear ∈ actions

def LinearAt (live : RCtx) (id : Nat) : Prop :=
  ∃ entry, live id = some entry ∧ entry.q = .linear

private theorem linear_origin_step {id : Nat} (head : Head Sig expr before n action result after next)
    (present : LinearAt after id) :
    LinearAt before id ∨ action = .mint id ∨ action = .capture id .linear := by
  obtain ⟨entry, found, linear⟩ := present
  cases head <;> try exact .inl ⟨entry, found, linear⟩
  all_goals
    simp only [RCtx.set] at found
    split at found
    · rename_i same
      subst id
      cases found <;> first
        | exact .inr (.inl rfl)
        | exact .inr (.inr (congrArg (Act.capture _) linear))
    · exact .inl ⟨entry, found, linear⟩

private theorem linear_origin {id : Nat} (run : Steps Sig before actions after)
    (present : LinearAt after.live id) : Obligation before.live actions id := by
  induction run with
  | refl => exact .inl present
  | cons step _ ih =>
    rcases ih present with held | minted | captured
    · cases step with
      | ctx _ head =>
        rcases linear_origin_step head held with old | rfl | rfl
        · exact .inl old
        · exact .inr (.inl (List.mem_cons_self ..))
        · exact .inr (.inr (List.mem_cons_self ..))
    · exact .inr (.inl (List.mem_cons_of_mem _ minted))
    · exact .inr (.inr (List.mem_cons_of_mem _ captured))

/-- The residual linear store consists exactly of obligations that have
not been released. This holds at every prefix, before any assumption on
the result type or even on the typing of the program. -/
theorem linear_store_iff (run : Steps Sig before actions after)
    (fresh : Fresh before.live before.next) (id : Nat) :
    LinearAt after.live id ↔ Obligation before.live actions id ∧ relCount id actions = 0 := by
  constructor
  · intro present
    refine ⟨linear_origin run present, ?_⟩
    obtain ⟨_, found, _⟩ := present
    by_cases any : 0 < relCount id actions
    · have dead := (release_at_most_once run fresh id).2.2 any
      rw [dead.2] at found
      contradiction
    · omega
  · rintro ⟨held, unused⟩
    rcases held with ⟨entry, owner, linear⟩ | created
    · exact ⟨entry, steps_keep run fresh owner unused, linear⟩
    · exact alloc_live run fresh created unused

private theorem exact_linear_entry {id : Nat} (split : SplitR live returned discarded)
    (safe : DiscardR discarded) (present : live id = some entry)
    (linear : entry.q = .linear) : returned id = some entry := by
  rcases split id with ⟨_, rest⟩ | ⟨_, actual⟩
  · have contradiction := safe id entry (rest.symm.trans present)
    rw [linear] at contradiction
    cases contradiction
  · exact actual.symm.trans present

/-- A linear result may transfer ownership. Its exact value typing
accounts for every outstanding obligation, including returned handles
and one-shot continuations. Every owner not transferred was released once. -/
theorem returned_owners (run : Steps Sig before actions after)
    (typed : WT Sig before ty mode row) (value : IsVal after.e) :
    ∃ returned discarded, SplitR after.live returned discarded ∧ DiscardR discarded ∧
      VT Sig returned after.e ty ∧
      (∀ id, LinearAt returned id ↔ Obligation before.live actions id ∧ relCount id actions = 0) ∧
      (∀ id, Obligation before.live actions id → ¬ LinearAt returned id →
        relCount id actions = 1) := by
  obtain ⟨returned, discarded, split, safe, actual, _⟩ := val_inv (steps_pres run typed).1 value
  have exactValue (id : Nat) : LinearAt returned id ↔
      Obligation before.live actions id ∧ relCount id actions = 0 := by
    rw [← linear_store_iff run typed.2]
    constructor
    · rintro ⟨entry, found, linear⟩
      exact ⟨entry, sub_left split (fun _ _ h => h) _ _ found, linear⟩
    · rintro ⟨entry, found, linear⟩
      exact ⟨entry, exact_linear_entry split safe found linear, linear⟩
  refine ⟨_, _, split, safe, actual, exactValue, ?_⟩
  intro id held gone
  have upper := (release_at_most_once run typed.2 id).1
  have released : relCount id actions ≠ 0 :=
    fun unused => gone ((exactValue id).mpr ⟨held, unused⟩)
  omega


/-- Every initial or newly created linear obligation is released exactly
once. The proof uses preservation without a progress or ordering premise. -/
theorem terminal_exhaustion (run : Steps Sig before actions after)
    (typed : WT Sig before ty mode row) (finished : Finished after ty mode) :
    DiscardR after.live ∧
    ∀ id, Obligation before.live actions id → relCount id actions = 1 := by
  have discarded := terminal_discardable (steps_pres run typed) finished
  refine ⟨discarded, ?_⟩
  intro id held
  have upper := (release_at_most_once run typed.2 id).1
  have released : relCount id actions ≠ 0 := by
    intro unused
    obtain ⟨entry, present, linear⟩ := (linear_store_iff run typed.2 id).mpr ⟨held, unused⟩
    rw [discarded id entry present] at linear
    contradiction
  omega

/-- Consumption and resumption cannot substitute for each other, even for
owners already present at the start of a run. -/
theorem terminal_per_kind (run : Steps Sig before actions after)
    (typed : WT Sig before ty mode row) (finished : Finished after ty mode) (id : Nat) :
    ((before.live id = some .hdl ∨ Act.mint id ∈ actions) →
      actions.count (.consume id) = 1 ∧ actions.count (.resume id) = 0) ∧
    ((before.live id = some (.kont .linear) ∨ Act.capture id .linear ∈ actions) →
      actions.count (.resume id) = 1 ∧ actions.count (.consume id) = 0) := by
  have once := (terminal_exhaustion run typed finished).2 id
  rw [relCount_eq] at once
  constructor
  · intro owner
    have none : actions.count (.resume id) = 0 := List.count_eq_zero.mpr
      (owner.elim (live_hdl_never_resumed run typed.2) (minted_never_resumed run typed.2))
    have total := once (owner.elim (fun h => .inl ⟨.hdl, h, rfl⟩) (fun h => .inr (.inl h)))
    exact ⟨by omega, none⟩
  · intro owner
    have none : actions.count (.consume id) = 0 := List.count_eq_zero.mpr
      (owner.elim (live_kont_never_consumed run typed.2) (captured_never_consumed run typed.2))
    have total := once (owner.elim (fun h => .inl ⟨.kont .linear, h, rfl⟩)
      (fun h => .inr (.inr h)))
    exact ⟨by omega, none⟩

private theorem live_after (run : Transitions Sig instrument modes before actions after)
    (typed : WellTyped Sig before.annotated ty mode row)
    (guards : GuardsLive modes before) : GuardsLive modes after := by
  induction run with
  | refl => exact guards
  | ghost step _ ih =>
    have next := keeps_live_guards step typed.2 guards
    cases step with
    | ghost h => exact ih (annotated_preservation h typed) next
  | runtime step _ ih =>
    have next := keeps_live_guards step typed.2 guards
    cases step with
    | runtime h _ => exact ih (annotated_preservation h typed) next

/-- For a result of any usage mode, every remaining guard belongs to
the exact resources of the returned value. The clock and guard counts
also account for owners transferred instead of released. -/
theorem clocked_return
    (run : ClockedTransitions Sig instrument modes budget before actions remaining after)
    (typed : WellTyped Sig before.annotated ty mode row)
    (guards : GuardsLive modes before) (value : IsVal after.annotated.runtime.e) :
    actions.length + remaining = budget ∧
    ∃ returned discarded,
      SplitR after.annotated.runtime.live returned discarded ∧ DiscardR discarded ∧
      VT Sig returned after.annotated.runtime.e ty ∧
      (∀ guard ∈ after.guards, orderedGuard modes guard = true ∧ returned guard = some .hdl) ∧
      (∀ id, LinearAt returned id ↔
        Obligation before.annotated.runtime.live actions id ∧ relCount id actions = 0) ∧
      (∀ id, Obligation before.annotated.runtime.live actions id → ¬ LinearAt returned id →
        relCount id actions = 1) ∧
      (∀ id, after.guards.count id + Vesper.OrderedContexts.releases id (guardEvents modes actions) =
        before.guards.count id + Vesper.OrderedContexts.acquisitions id (guardEvents modes actions)) := by
  obtain ⟨taken, spent⟩ := clocked_transitions_iff.mp run
  obtain ⟨annotated, ordered⟩ := erase_ordered taken
  obtain ⟨_, _, split, safe, exactValue, origin, once⟩ :=
    returned_owners (erase_annotated_steps annotated) typed value
  refine ⟨spent, _, _, split, safe, exactValue, ?_, origin, once,
    Vesper.OrderedContexts.ordered_conservation ordered⟩
  intro guard member
  obtain ⟨marked, owner⟩ := (live_after taken typed guards).2 guard member
  exact ⟨marked, exact_linear_entry split safe owner rfl⟩


/-- Terminal traces empty the guard stack, including previously held
guards. The initial state requires only ordinary resource typing and
live guards, with no graph or row closure. -/
theorem unified_exhaustion (run : Transitions Sig instrument modes before actions after)
    (typed : WellTyped Sig before.annotated ty mode row)
    (guards : GuardsLive modes before)
    (finished : Finished after.annotated.runtime ty mode) :
    after.guards = [] ∧ DiscardR after.annotated.runtime.live ∧
    (∀ id, Obligation before.annotated.runtime.live actions id → relCount id actions = 1) ∧
    (∀ id, Vesper.OrderedContexts.releases id (guardEvents modes actions) =
      before.guards.count id + Vesper.OrderedContexts.acquisitions id (guardEvents modes actions)) := by
  obtain ⟨annotated, order⟩ := erase_ordered run
  obtain ⟨discarded, once⟩ := terminal_exhaustion (erase_annotated_steps annotated) typed finished
  have live := live_after run typed guards
  have empty : after.guards = [] := by
    cases eq : after.guards with
    | nil => rfl
    | cons guard rest =>
      have owner := (live.2 guard (by simp [eq])).2
      cases discarded guard .hdl owner
  refine ⟨empty, discarded, once, fun id => ?_⟩
  simpa [empty] using Vesper.OrderedContexts.ordered_conservation order id


/-- For any terminal erased execution, one finite trace check is
necessary and sufficient for a graph covering every execution prefix.
The input need not be typed, and the counter may start above zero. -/
theorem terminal_check_iff (run : Steps Sig before actions after)
    (terminal : IsVal after.e ∨ after.e = .abort) :
    GuardTyping.Certified Sig modes before.e before.next guards ↔
      ∃ output, Vesper.OrderedContexts.check guards (guardEvents modes actions) = some output := by
  constructor
  · intro checked
    obtain ⟨_, valid⟩ := GuardTyping.certified_order checked _ _ run
    exact ⟨_, Vesper.OrderedContexts.typed_checks valid⟩
  · rintro ⟨_, valid⟩
    exact GuardTyping.certified_of_terminal_path run terminal valid

/-- A typed terminal trace with discardable result has exactly one
possible successful checker output, the empty stack. -/
theorem terminal_stack_iff
    (run : Steps Sig initial.annotated.runtime actions stop)
    (typed : WellTyped Sig initial.annotated ty mode row)
    (live : GuardsLive modes initial) (finished : Finished stop ty mode) :
    GuardTyping.Checked Sig modes initial ty mode row ↔
      Vesper.OrderedContexts.check initial.guards (guardEvents modes actions) = some [] := by
  have terminal := finished.imp And.left id
  constructor
  · intro checked
    obtain ⟨output, lifted, _⟩ := Reachable.checked_reachable checked run everyStep
    have empty : output = [] := (unified_exhaustion lifted typed live finished).1
    subst output
    exact Vesper.OrderedContexts.typed_checks (erase_ordered lifted).2
  · exact fun valid => ⟨typed, live, GuardTyping.certified_of_terminal_path run terminal valid⟩

open HandlerEntry

/-- Installation requires local frame typing, fresh labels and resources,
live guards, and a single finite check on the terminal trace. A separate
semantic safety hypothesis on all executions is unnecessary. -/
theorem contextual_install
    (site : ContextualTemplate Sig ty mode row) (supply : Supply)
    (bound : site.template.firstLabel ≤ supply.next)
    (allocated : AllocatedContext supply.allocated site.context)
    (fresh : Fresh site.live site.counter)
    (live : GuardsLive modes (contextualState site supply))
    (run : Steps Sig (contextualState site supply).annotated.runtime events stop)
    (finished : Finished stop ty mode)
    (valid : Vesper.OrderedContexts.check site.guards (guardEvents modes events) = some output)
    (fits : events.length ≤ budget) (instrument : Instrumentation) :
    let installed := contextualState site supply
    let reserved := supply.reserve site.template.signature
    let final : Configuration := ⟨⟨stop, []⟩, []⟩
    EntryTyped Sig modes ty mode row (.contextual site supply) ∧
    EntryStep Sig instrument modes ty mode row (.contextual site supply) none
      (.running reserved installed) ∧
    Reachable.Safe Sig instrument modes installed ty mode row ∧
    ClockedTransitions Sig instrument modes budget installed events (budget - events.length) final ∧
    EntryTyped Sig modes ty mode row (.running reserved final) ∧
    Reachable.Safe Sig instrument modes final ty mode row ∧
    output = [] ∧ DiscardR stop.live ∧
    (∀ id, Obligation site.live events id → relCount id events = 1) ∧
    (∀ id, Vesper.OrderedContexts.releases id (guardEvents modes events) =
      site.guards.count id + Vesper.OrderedContexts.acquisitions id (guardEvents modes events)) := by
  intro installed reserved final
  have typed : WellTyped Sig installed.annotated ty mode row :=
    ⟨site.checked.plug_typed (site.template.checked _ bound), fresh⟩
  have checked : GuardTyping.Checked Sig modes installed ty mode row :=
    ⟨typed, live, GuardTyping.certified_of_terminal_path run (finished.imp And.left id) valid⟩
  have ordered : OrderSafe Sig modes installed.annotated.runtime site.guards :=
    GuardTyping.certified_order checked.2.2
  have lifted : Transitions Sig instrument modes installed events ⟨⟨stop, []⟩, output⟩ :=
    unified_ghost_erasure_bisimulation.mpr ⟨run, Vesper.OrderedContexts.check_iff_typed.mp valid⟩
  obtain ⟨empty, discarded, once, balanced⟩ := unified_exhaustion lifted typed live finished
  change output = [] at empty
  subst output
  have timed : ClockedTransitions Sig instrument modes budget installed events
      (budget - events.length) final := clocked_transitions_iff.mpr ⟨lifted, Nat.add_sub_of_le fits⟩
  exact ⟨.contextual bound allocated fresh ordered live, .installContext bound allocated,
    checked_safe checked, timed, .running (clocked_preservation timed ⟨typed, ordered, live⟩),
    transition_safety checked lifted, rfl, discarded, once, balanced⟩


/-- A simple installation is the hole-context case. The signature,
bound and specializing derivation come from the template. -/
theorem install
    (site : Template Sig ty mode row) (supply : Supply) (pending : List CheckedGhost)
    (bound : site.firstLabel ≤ supply.next)
    (run : Steps Sig (initialState site supply pending).annotated.runtime events stop)
    (finished : Finished stop ty mode)
    (valid : Vesper.OrderedContexts.check [] (guardEvents modes events) = some output)
    (fits : events.length ≤ budget) (instrument : Instrumentation) :
    let installed := initialState site supply pending
    let reserved := supply.reserve site.signature
    let final : Configuration := ⟨⟨stop, []⟩, []⟩
    EntryTyped Sig modes ty mode row (.pending site supply pending) ∧
    EntryStep Sig instrument modes ty mode row (.pending site supply pending) none
      (.running reserved installed) ∧
    Reachable.Safe Sig instrument modes installed ty mode row ∧
    ClockedTransitions Sig instrument modes budget installed events (budget - events.length) final ∧
    EntryTyped Sig modes ty mode row (.running reserved final) ∧
    Reachable.Safe Sig instrument modes final ty mode row ∧
    output = [] ∧ DiscardR stop.live ∧
    (∀ id, (Act.mint id ∈ events ∨ Act.capture id .linear ∈ events) →
      relCount id events = 1) ∧
    (∀ id, Vesper.OrderedContexts.releases id (guardEvents modes events) =
      Vesper.OrderedContexts.acquisitions id (guardEvents modes events)) := by
  intro installed reserved final
  let whole : ContextualTemplate Sig ty mode row :=
    ⟨ty, mode, row, site, .hole, RCtx.empty, 0, pending, [], .hole⟩
  have live : GuardsLive modes installed :=
    ⟨List.nodup_nil, by simp [installed, initialState]⟩
  obtain ⟨_, _, safe, timed, typed, finalSafe, empty, discarded, once, balanced⟩ :=
    contextual_install whole supply bound trivial (fun _ _ => rfl) live run finished valid fits instrument
  have ordered : OrderSafe Sig modes installed.annotated.runtime [] :=
    GuardTyping.certified_order safe.1.2.2
  exact ⟨.pending bound ordered, .install bound, safe, timed, typed, finalSafe, empty,
    discarded, fun id created => once id (.inr created), fun id => by simpa [whole] using balanced id⟩


private theorem extend_run (run : Steps Sig before actions mid)
    (step : Step Sig mid event after) : Steps Sig before (actions ++ [event]) after := by
  induction run with
  | refl => exact .cons step (.refl _)
  | cons head _ ih => exact .cons head (ih step)

/-- A rejection admits a finite counterexample. The trace either fails
the stack check or stops at a nonterminal expression that cannot reduce. -/
def Counterexample (Sig : Nat → EffSig) (modes : GuardModes) (initial : Conf)
    (guards : List Nat) : Prop :=
  ∃ events current, Steps Sig initial events current ∧
    (Vesper.OrderedContexts.check guards (guardEvents modes events) = none ∨
      (¬ IsVal current.e ∧ current.e ≠ .abort ∧
        ¬ ∃ event after, Step Sig current event after))

/-- The statement concerns existence, not a termination bound for a
decision procedure. The graph itself may have infinitely many vertices. -/
theorem counterexample_iff (typed : WT Sig initial ty mode row) :
    Counterexample Sig modes initial guards ↔
      ¬ GuardTyping.Certified Sig modes initial.e initial.next guards := by
  constructor
  · rintro ⟨events, current, run, bad⟩ checked
    obtain ⟨stack, valid⟩ := GuardTyping.certified_order checked _ _ run
    rcases bad with rejected | ⟨notValue, notAbort, stuck⟩
    · rw [Vesper.OrderedContexts.typed_checks valid] at rejected
      contradiction
    · have successor {before after : Conf} {events guards}
          (run : Steps Sig before events after)
          (check : GuardTyping.Certified Sig modes before.e before.next guards) :
          ∃ stack, GuardTyping.Certified Sig modes after.e after.next stack := by
        induction run generalizing guards with
        | refl => exact ⟨_, check⟩
        | cons step _ ih =>
          obtain ⟨_, _, next⟩ := GuardTyping.certified_step check step
          exact ih next
      obtain ⟨_, next⟩ := successor run checked
      rcases certified_progress (steps_pres run typed).1 next with h | h | ⟨_, _, _, step, _⟩
      · exact notValue h
      · exact notAbort h
      · exact stuck ⟨_, _, step⟩
  · intro rejected
    apply Classical.byContradiction
    intro noFailure
    let graph : GuardTyping.Graph := fun expression counter stack =>
      ∃ events live, Steps Sig initial events ⟨expression, live, counter⟩ ∧
        Vesper.OrderedContexts.Typed guards (guardEvents modes events) stack
    refine rejected ⟨graph, ?_, [], initial.live, .refl _, .done _⟩
    rintro expression counter stack ⟨events, live, run, valid⟩
    by_cases value : IsVal expression
    · exact .value value
    by_cases abort : expression = .abort
    · subst expression
      exact .abort
    have reducible : ∃ action after, Step Sig ⟨expression, live, counter⟩ action after := by
      exact Classical.byContradiction fun stuck =>
        noFailure ⟨_, _, run, .inr ⟨value, abort, stuck⟩⟩
    obtain ⟨action, after, step⟩ := reducible
    have longer := extend_run run step
    cases found : Vesper.OrderedContexts.check guards (guardEvents modes (events ++ [action])) with
    | none => exact False.elim (noFailure ⟨_, _, longer, .inl found⟩)
    | some output =>
      have full := Vesper.OrderedContexts.check_iff_typed.mp found
      have parts : Vesper.OrderedContexts.Typed guards
          (guardEvents modes events ++ guardEvents modes [action]) output := by
        simpa only [guardEvents, List.filterMap_append] using full
      obtain ⟨middle, earlier, last⟩ := Vesper.OrderedContexts.typed_prefix parts
      have same : middle = stack := Option.some.inj
        ((Vesper.OrderedContexts.typed_checks earlier).symm.trans
          (Vesper.OrderedContexts.typed_checks valid))
      subst middle
      cases step with
      | ctx context head =>
        exact .focus context head (Vesper.OrderedContexts.typed_checks last) ⟨_, _, longer, full⟩

/-- A stuck nonterminal prefix of an otherwise typed program exposes a
request at a label in the original row. -/
theorem stuck_request (typed : WT Sig initial ty mode row)
    (run : Steps Sig initial events current)
    (notValue : ¬ IsVal current.e) (notAbort : current.e ≠ .abort)
    (stuck : ¬ ∃ action after, Step Sig current action after) :
    ∃ context label operation value, context.Free (.user label) ∧
      IsVal value ∧ operation < (Sig label).nops ∧
      current.e = plug context (.perform label operation value) ∧ Label.user label ∈ row := by
  obtain ⟨expression, live, counter⟩ := current
  rcases progress_gen (steps_pres run typed).1 rfl (L := live) (n := counter) (fun _ _ h => h)
      with value | abort | request | ⟨context, _, _, _, _, _, same, head⟩
  · contradiction
  · contradiction
  · exact request
  · simp only at same
    subst expression
    exact False.elim (stuck ⟨_, _, .ctx context head⟩)


/-- A checked prefix can be attached to any certificate for its
successor. This also applies when the successor never terminates. -/
theorem certified_prefix (run : Steps Sig before events after)
    (valid : Vesper.OrderedContexts.check guards (guardEvents modes events) = some output)
    (tail : GuardTyping.Certified Sig modes after.e after.next output) :
    GuardTyping.Certified Sig modes before.e before.next guards := by
  induction run generalizing guards with
  | refl =>
    have eq : some guards = some output := valid
    exact (Option.some.inj eq).symm ▸ tail
  | @cons start action mid suffix stop step rest ih =>
    have parts : Vesper.OrderedContexts.Typed guards
        (guardEvents modes [action] ++ guardEvents modes suffix) output := by
      change Vesper.OrderedContexts.check guards (guardEvents modes ([action] ++ suffix)) = _ at valid
      simpa only [guardEvents, List.filterMap_append] using
        Vesper.OrderedContexts.check_iff_typed.mp valid
    obtain ⟨_, first, remaining⟩ := Vesper.OrderedContexts.typed_prefix parts
    cases step with
    | ctx context head =>
      exact GuardTyping.certified_of_local (.focus context head
        (Vesper.OrderedContexts.typed_checks first) (ih (Vesper.OrderedContexts.typed_checks remaining) tail))

/-- A single symbolic iteration suffices to certify a recursive term.
Neither the witness store nor the allocation counter must return to its
original value. The nonempty iteration condition excludes empty proofs. -/
theorem certified_iteration (expression : Expr) (counter : Nat)
    (iteration : ∀ start, ∃ live events stop, events ≠ [] ∧
      Steps Sig ⟨expression, live, start⟩ events stop ∧ stop.e = expression ∧
      Vesper.OrderedContexts.check guards (guardEvents modes events) = some guards) :
    GuardTyping.Certified Sig modes expression counter guards := by
  let graph : GuardTyping.Graph := fun term n stack =>
    ∃ live events stop, events ≠ [] ∧ Steps Sig ⟨term, live, n⟩ events stop ∧
      stop.e = expression ∧ Vesper.OrderedContexts.Typed stack (guardEvents modes events) guards
  have entry (start : Nat) : graph expression start guards := by
    obtain ⟨_, _, _, nonempty, run, back, checked⟩ := iteration start
    exact ⟨_, _, _, nonempty, run, back, Vesper.OrderedContexts.check_iff_typed.mp checked⟩
  refine ⟨graph, ?_, entry counter⟩
  rintro term n stack ⟨live, events, stop, nonempty, run, back, valid⟩
  cases run with
  | refl => contradiction
  | @cons _ action mid suffix _ step tail =>
    change Vesper.OrderedContexts.Typed stack (guardEvents modes ([action] ++ suffix)) _ at valid
    have parts : Vesper.OrderedContexts.Typed stack
        (guardEvents modes [action] ++ guardEvents modes suffix) guards := by
      simpa only [guardEvents, List.filterMap_append] using valid
    obtain ⟨output, first, remaining⟩ := Vesper.OrderedContexts.typed_prefix parts
    have successor : graph mid.e mid.next output := by
      by_cases done : suffix = []
      · subst suffix
        cases tail
        change Vesper.OrderedContexts.Typed output [] guards at remaining
        cases remaining
        rw [back]
        exact entry _
      · exact ⟨mid.live, suffix, _, done, tail, back, remaining⟩
    cases step with
    | ctx context head =>
      exact .focus context head (Vesper.OrderedContexts.typed_checks first) successor


namespace Recursion

/-!
The same recursive function takes a natural argument and has a user
effect in its row. Zero enters a loop allocating two handles per
iteration. A positive argument performs the exposed operation. Exchanging
the release order preserves ordinary resource typing but fails the
ordered checker when both handles are guards.
-/

def effects : Row := [.user 1]
def request : Expr := .perform 1 0 .unitV
def first (reversed : Bool) : Nat := if reversed then 1 else 0
def second (reversed : Bool) : Nat := if reversed then 1 else 2

def cycleBody (reversed : Bool) : Expr :=
  .letE .mint (.letE .mint
    (.letE (.consume (.var (first reversed)))
      (.letE (.consume (.var (second reversed))) (.app (.var 6) (.var 4)))))

def function (reversed : Bool) : Expr :=
  .fixc .unitV (.ifz (.var 0) (cycleBody reversed) request)

def start (reversed : Bool) (input : Nat) : Expr :=
  .app (function reversed) (.natV input)

private def fnTy : Ty := .arrow .nat .nat .copy effects .copy
private def arguments := Ctx.three (fnTy, .copy) (.unit, .copy) (.nat, .copy)
private def owner : Ty × Mode := (.hdl, .linear)
private def clear (ctx : Ctx) (i : Nat) : Ctx := fun j => if j = i then none else ctx j

private theorem split_owner (found : ctx i = some owner) :
    Split ctx (Ctx.at i owner) (clear ctx i) := by
  intro j
  by_cases same : j = i
  · subst j
    simp [Ctx.at, clear, found]
    exact .left _
  · simp [Ctx.at, clear, same]
    cases ctx j with
    | none => exact .none
    | some => exact .right _

private theorem acquire
    (tail : HasType exSig (ctx.ext owner) RCtx.empty rest .nat .copy effects) :
    HasType exSig ctx RCtx.empty (.letE .mint rest) .nat .copy effects :=
  .letE (split_right_all _) (splitR_empty_left _) (ε1 := []) (τ1 := .hdl) (m1 := .linear)
    (.mint discard_empty discardR_empty (Mode.le_refl _)) tail
    ⟨fun _ _ _ _ => Mode.le_linear _, fun _ _ impossible => by cases impossible⟩
    (by simp [RowSub]) (rowSub_refl _)

private theorem release (found : ctx i = some owner)
    (tail : HasType exSig ((clear ctx i).ext (.unit, .copy)) RCtx.empty rest .nat .copy effects) :
    HasType exSig ctx RCtx.empty (.letE (.consume (.var i)) rest) .nat .copy effects :=
  .letE (split_owner found) (splitR_empty_left _) (ε1 := [])
    (.consume (.var i) (var_at (b := owner) (Mode.le_refl _))) tail
    ⟨fun _ _ _ _ => Mode.le_linear _, fun _ _ impossible => by cases impossible⟩
    (by simp [RowSub]) (rowSub_refl _)

private theorem cycle_typed (reversed : Bool) :
    HasType exSig arguments RCtx.empty (cycleBody reversed) .nat .copy effects := by
  let held := (arguments.ext owner).ext owner
  let halfway := (clear held (first reversed)).ext (.unit, .copy)
  let released := (clear halfway (second reversed)).ext (.unit, .copy)
  have copy : AllCopy released := by
    intro i ty mode found
    cases reversed <;>
      match i with
      | 0 | 1 | 2 | 3 | 4 | 5 | 6 | _ + 7 => cases found <;> rfl
  refine acquire (acquire (release (ctx := held) ?_ (release (ctx := halfway) ?_ ?_)))
  · cases reversed <;> rfl
  · cases reversed <;> rfl
  · exact .app (.var 6) (.var 4) (split_self_copy copy) (splitR_empty_left _)
      (var_copy (τ := fnTy) copy (by cases reversed <;> rfl) (Mode.le_refl _))
      (var_copy copy (by cases reversed <;> rfl) (Mode.copy_le _)) (rowSub_refl _)

theorem resource_typed (reversed : Bool) (input : Nat) :
    HasType exSig Ctx.empty RCtx.empty (start reversed input) .nat .copy effects := by
  have copy := allCopy_three fnTy .unit .nat
  refine .app (σ := .nat) (mf := .copy) (εf := effects)
    (.val (.fixc _ .unitV)) (.val (.natV input)) (split_left_all _) (splitR_empty_left _)
    ?_ (.natV _ discard_empty discardR_empty) (rowSub_refl _)
  refine .fixc (mσ := .copy) (.val .unitV) (.unitV discard_empty discardR_empty)
    (Mode.le_refl _) ?_ (Mode.le_refl _)
  refine .ifz (.var 0) (split_self_copy copy) (splitR_empty_left _)
    (var_copy copy rfl (Mode.le_refl _)) (cycle_typed reversed) ?_
  exact .perform (o := 0) (by decide) (.val .unitV)
    (.unitV (allCopy_discard copy) discardR_empty) (by simp [effects]) (Mode.le_refl _)

def releasedFirst (reversed : Bool) (n : Nat) := if reversed then n else n + 1
def releasedLast (reversed : Bool) (n : Nat) := if reversed then n + 1 else n

def events (reversed : Bool) (n : Nat) : List Act :=
  [.silent, .silent, .mint n, .silent, .mint (n + 1), .silent,
    .consume (releasedFirst reversed n), .silent, .consume (releasedLast reversed n), .silent]

private def heldStore (live : RCtx) (n : Nat) :=
  (live.set n (some .hdl)).set (n + 1) (some .hdl)

private theorem restored (reversed : Bool) (fresh : Fresh live n) :
    ((heldStore live n).set (releasedFirst reversed n) none).set (releasedLast reversed n) none =
      live := by
  funext i
  by_cases older : i = n
  · subst i
    cases reversed <;> simp [RCtx.set, releasedFirst, releasedLast, fresh _ (Nat.le_refl _)]
  by_cases newer : i = n + 1
  · subst i
    cases reversed <;> simp [RCtx.set, releasedFirst, releasedLast,
      fresh _ (Nat.le_succ _)]
  cases reversed <;> simp [heldStore, RCtx.set, releasedFirst, releasedLast, older, newer]

theorem iteration_steps (reversed : Bool) (fresh : Fresh live n) :
    Steps exSig ⟨start reversed 0, live, n⟩ (events reversed n)
      ⟨start reversed 0, live, n + 2⟩ := by
  have firstHeld : heldStore live n (releasedFirst reversed n) = some .hdl := by
    cases reversed <;> simp [heldStore, RCtx.set, releasedFirst]
  have lastHeld : (heldStore live n).set (releasedFirst reversed n) none
      (releasedLast reversed n) = some .hdl := by
    cases reversed <;> simp [heldStore, RCtx.set, releasedFirst, releasedLast]
  refine .cons (.ctx .hole (.appFix .unitV (.natV 0))) ?_
  refine .cons (.ctx .hole .ifzZ) ?_
  refine .cons (.ctx (.letC .hole _) .mint) ?_
  refine .cons (.ctx .hole (.letV (.hdlV n))) ?_
  refine .cons (.ctx (.letC .hole _) .mint) ?_
  refine .cons (.ctx .hole (.letV (.hdlV (n + 1)))) ?_
  have finish (b : Bool) : Steps exSig
      ⟨start b 0, ((heldStore live n).set (releasedFirst b n) none).set (releasedLast b n) none,
        n + 2⟩ [] ⟨start b 0, live, n + 2⟩ := by
    rw [restored b fresh]
    exact .refl _
  cases reversed <;>
    refine .cons (.ctx (.letC .hole _) (.consume firstHeld)) ?_ <;>
    refine .cons (.ctx .hole (.letV .unitV)) ?_ <;>
    refine .cons (.ctx (.letC .hole _) (.consume lastHeld)) ?_ <;>
    refine .cons (.ctx .hole (.letV .unitV)) ?_
  · exact finish false
  · exact finish true


private theorem iteration_order (modes : GuardModes) (n : Nat) :
    Vesper.OrderedContexts.check [] (guardEvents modes (events false n)) = some [] := by
  cases older : orderedGuard modes n <;> cases newer : orderedGuard modes (n + 1) <;>
    simp [events, releasedFirst, releasedLast, guardEvents, List.filterMap_cons,
      guardEvent, older, newer, Vesper.OrderedContexts.check, Vesper.UnifiedTypeTheory.popLifo]

/-- Only the untaken branch exposes the user effect. One certificate
works for any marking of arbitrarily many fresh identifiers. -/
theorem checked (modes : GuardModes) (pending : List CheckedGhost) (n : Nat) :
    GuardTyping.Checked exSig modes ⟨⟨⟨start false 0, RCtx.empty, n⟩, pending⟩, []⟩
      .nat .copy effects := by
  refine ⟨⟨resource_typed _ _, fun _ _ => rfl⟩, ⟨List.nodup_nil, by simp⟩,
    certified_iteration _ _ ?_⟩
  intro next
  exact ⟨RCtx.empty, events false next, _, by simp [events],
    iteration_steps false (fun _ _ => rfl), rfl, iteration_order modes next⟩

/-- The reversed variant still has the same typing derivation shape.
The first two marked guards suffice to reject it. -/
theorem reversed_rejected
    (older : orderedGuard modes n = true) (newer : orderedGuard modes (n + 1) = true) :
    let initial : Conf := ⟨start true 0, RCtx.empty, n⟩
    WT exSig initial .nat .copy effects ∧
    Counterexample exSig modes initial [] ∧
    ¬ GuardTyping.Certified exSig modes initial.e n [] := by
  intro initial
  have typed : WT exSig initial .nat .copy effects := ⟨resource_typed _ _, fun _ _ => rfl⟩
  have bad : Counterexample exSig modes initial [] := by
    refine ⟨events true n, _, iteration_steps true (fun _ _ => rfl), .inl ?_⟩
    simp [events, releasedFirst, releasedLast, guardEvents, List.filterMap_cons,
      guardEvent, older, newer, Vesper.OrderedContexts.check, Vesper.UnifiedTypeTheory.popLifo]
  exact ⟨typed, bad, (counterexample_iff typed).mp bad⟩

private theorem request_stuck (live : RCtx) (n : Nat) :
    ¬ ∃ action after, Step exSig ⟨request, live, n⟩ action after := by
  rintro ⟨action, after, step⟩
  generalize eq : (⟨request, live, n⟩ : Conf) = current at step
  cases step with
  | ctx context head =>
    cases context <;> simp [request, plug] at eq
    obtain ⟨same, _, _⟩ := eq
    subst_vars
    cases head

private theorem silent_prefix
    (complete : Steps Sig before full stop)
    (silent : ∀ action ∈ full, action = .silent)
    (stuck : ¬ ∃ action after, Step Sig stop action after)
    (taken : Steps Sig before leading current) :
    ∀ action ∈ leading, action = .silent := by
  induction taken generalizing full with
  | refl => simp
  | cons step _ ih =>
    cases complete with
    | refl => exact False.elim (stuck ⟨_, _, step⟩)
    | cons first rest =>
      obtain ⟨rfl, rfl⟩ := Reachable.deterministic first step
      simp only [List.forall_mem_cons] at silent ⊢
      exact ⟨silent.1, ih rest silent.2⟩

/-- A positive input actually takes the effectful branch. Every erased
prefix respects guard order, but the unhandled operation blocks progress.
Ordinary ordering alone cannot replace the graph for open effect rows. -/
theorem unhandled (modes : GuardModes) (input : Nat) :
    let state : Configuration := ⟨⟨⟨start false (input + 1), RCtx.empty, 0⟩, []⟩, []⟩
    Typed exSig modes state .nat .copy effects ∧
    Steps exSig state.annotated.runtime [.silent, .silent] ⟨request, RCtx.empty, 0⟩ ∧
    Counterexample exSig modes state.annotated.runtime [] ∧
    ¬ GuardTyping.Checked exSig modes state .nat .copy effects := by
  intro state
  have run : Steps exSig state.annotated.runtime [.silent, .silent] ⟨request, RCtx.empty, 0⟩ :=
    .cons (.ctx .hole (.appFix .unitV (.natV _))) (.cons (.ctx .hole .ifzS) (.refl _))
  have typed : WellTyped exSig state.annotated .nat .copy effects :=
    ⟨resource_typed _ _, fun _ _ => rfl⟩
  have bad : Counterexample exSig modes state.annotated.runtime [] :=
    ⟨_, _, run, .inr ⟨(by intro value; cases value), (by intro equal; cases equal), request_stuck _ _⟩⟩
  refine ⟨⟨typed, ?_, List.nodup_nil, by simp [state]⟩, run, bad,
    fun graph => (counterexample_iff typed).mp bad graph.2.2⟩
  intro events current taken
  have silent := silent_prefix run (by simp) (request_stuck _ _) taken
  have skipped : guardEvents modes events = [] := by
    clear taken
    induction events with
    | nil => rfl
    | cons head tail ih =>
      simp only [List.forall_mem_cons] at silent
      simpa [guardEvents, silent.1, guardEvent] using ih silent.2
  rw [skipped]
  exact ⟨_, .done _⟩


def trace : Nat → Nat → List Act
  | 0, _ => []
  | rounds + 1, n => events false n ++ trace rounds (n + 2)

theorem trace_length (rounds n : Nat) : (trace rounds n).length = 10 * rounds := by
  induction rounds generalizing n with
  | zero => rfl
  | succ rounds ih =>
    rw [trace, List.length_append, ih]
    have size : (events false n).length = 10 := rfl
    omega

private theorem append_steps (first : Steps Sig before a mid) (second : Steps Sig mid b after) :
    Steps Sig before (a ++ b) after := by
  induction first with
  | refl => exact second
  | cons step _ ih => exact .cons step (ih second)

theorem repeated_steps (rounds n : Nat) :
    Steps exSig ⟨start false 0, RCtx.empty, n⟩ (trace rounds n)
      ⟨start false 0, RCtx.empty, n + 2 * rounds⟩ := by
  induction rounds generalizing n with
  | zero => exact .refl _
  | succ rounds ih =>
    rw [trace, show n + 2 * (rounds + 1) = n + 2 + 2 * rounds by omega]
    exact append_steps (iteration_steps false (fun _ _ => rfl)) (ih _)

theorem release_window (rounds n id : Nat) :
    relCount id (trace rounds n) =
      if n ≤ id ∧ id < n + 2 * rounds then 1 else 0 := by
  induction rounds generalizing n with
  | zero => simp [trace, relCount]
  | succ rounds ih =>
    rw [trace, relCount, List.countP_append]
    change relCount id (events false n) + relCount id (trace rounds (n + 2)) = _
    rw [ih]
    simp [relCount, events, releasedFirst, releasedLast, List.countP_cons, isRel]
    split <;> split <;> split <;> split <;> omega

/-- Iterating from any frontier spends ten ticks per pair of fresh
identifiers. The graph lifts all of these prefixes, including when the
guard mode table changes with the identifier. -/
theorem repeated_execution (modes : GuardModes) (instrument : Instrumentation)
    (pending : List CheckedGhost) (rounds n ticks : Nat) :
    let initial : Configuration := ⟨⟨⟨start false 0, RCtx.empty, n⟩, pending⟩, []⟩
    let final : Configuration := ⟨⟨⟨start false 0, RCtx.empty, n + 2 * rounds⟩, []⟩, []⟩
    ClockedTransitions exSig instrument modes (10 * rounds + ticks)
      initial (trace rounds n) ticks final ∧
    Reachable.Safe exSig instrument modes final .nat .copy effects ∧
    (∀ id, relCount id (trace rounds n) = if n ≤ id ∧ id < n + 2 * rounds then 1 else 0) ∧
    (∀ id, Vesper.OrderedContexts.releases id (guardEvents modes (trace rounds n)) =
      Vesper.OrderedContexts.acquisitions id (guardEvents modes (trace rounds n))) := by
  intro initial final
  obtain ⟨stack, run, typed, _⟩ := Reachable.checked_reachable (checked modes pending n)
    (repeated_steps rounds n) instrument
  have empty : stack = [] := by
    cases stack with
    | nil => rfl
    | cons id rest =>
      have present := (typed.2.1.2 id (List.mem_cons_self ..)).2
      cases present
  subst stack
  exact ⟨clocked_transitions_iff.mpr ⟨run, by rw [trace_length]⟩,
    checked_safe typed, release_window rounds n,
    Vesper.OrderedContexts.closed_trace_exhausts (erase_ordered run).2⟩

theorem diverges
    (run : Steps exSig ⟨start false 0, RCtx.empty, n⟩ taken stop) :
    ¬ (IsVal stop.e ∨ stop.e = .abort) := by
  intro terminal
  obtain ⟨rest, same, _⟩ := Reachable.erased_prefix run terminal (repeated_steps (taken.length + 1) n)
  have impossible := congrArg List.length same
  rw [List.length_append, trace_length] at impossible
  omega


end Recursion


/-- A fresh guard returned as a linear result is transferred intact.
Requiring an empty final stack for this result would be false. -/
theorem transferred_guard (pending : List CheckedGhost) (instrument : Instrumentation) :
    let initial : Configuration := ⟨⟨⟨.mint, RCtx.empty, 0⟩, pending⟩, []⟩
    let final : Configuration :=
      ⟨⟨⟨.hdlV 0, RCtx.empty.set 0 (some .hdl), 1⟩, []⟩, [0]⟩
    GuardTyping.Checked exSig Dispatch.stackGuards initial .hdl .linear [.user 1] ∧
    ClockedTransitions exSig instrument Dispatch.stackGuards 1 initial [.mint 0] 0 final ∧
    ¬ Finished final.annotated.runtime .hdl .linear ∧
    final.guards ≠ [] ∧ relCount 0 [.mint 0] = 0 ∧
    ∃ returned, VT exSig returned final.annotated.runtime.e .hdl ∧ returned 0 = some .hdl := by
  intro initial final
  have steps : Steps exSig initial.annotated.runtime [.mint 0] final.annotated.runtime :=
    .cons (.ctx .hole .mint) (.refl _)
  have checked : GuardTyping.Checked exSig Dispatch.stackGuards initial .hdl .linear [.user 1] :=
    ⟨⟨.mint discard_empty discardR_empty (Mode.le_refl _), fun _ _ => rfl⟩,
      ⟨List.nodup_nil, by simp [initial]⟩,
      GuardTyping.certified_of_terminal_path (output := [0]) steps (.inl (.hdlV 0)) rfl⟩
  have run : ClockedTransitions exSig instrument Dispatch.stackGuards 1 initial [.mint 0] 0 final :=
    clocked_ghost_erasure_bisimulation.mpr ⟨steps, .acquire (by simp) (.done _), rfl⟩
  obtain ⟨_, _, _, _, _, actual, held, _⟩ := clocked_return run checked.1 checked.2.1 (.hdlV 0)
  refine ⟨checked, run, ?_, by simp [final], rfl, _, actual, (held 0 (by simp [final])).2⟩
  rintro (⟨_, bound⟩ | abort)
  · cases bound <;> contradiction
  · cases abort

private def affineResult : Ty := .kont .nat .unit .copy .nat .copy [] .affine
private def storedContinuation : Expr := .kontV 1 (.var 1)
private def initialStore := (RCtx.single 1 (.kont .affine)).set 0 (some .hdl)

/-- Exhaustion of the pre-held linear guard leaves the affine result
available. Its store is nonempty and contains no linear resources. -/
theorem affine_return (pending : List CheckedGhost) (instrument : Instrumentation) :
    let initial : Configuration :=
      ⟨⟨⟨.letE (.consume (.hdlV 0)) storedContinuation, initialStore, 2⟩, pending⟩, [0]⟩
    let final : Configuration :=
      ⟨⟨⟨storedContinuation, initialStore.set 0 none, 2⟩, []⟩, []⟩
    let actions := [Act.consume 0, .silent]
    GuardTyping.Checked exSig Dispatch.stackGuards initial affineResult .affine [.user 1] ∧
    ClockedTransitions exSig instrument Dispatch.stackGuards 2 initial actions 0 final ∧
    relCount 0 actions = 1 ∧ DiscardR final.annotated.runtime.live ∧
    final.annotated.runtime.live 1 = some (.kont .affine) := by
  intro initial final actions
  have split : SplitR initialStore (RCtx.single 0 .hdl) (RCtx.single 1 (.kont .affine)) := by
    intro i
    cases i with
    | zero => exact .inr ⟨rfl, rfl⟩
    | succ => exact .inl ⟨rfl, rfl⟩
  have typed : WellTyped exSig initial.annotated affineResult .affine [.user 1] := by
    refine ⟨.letE (split_left_all _) split (ε1 := []) (τ1 := .unit) (m1 := .copy)
      (.consume (.val (.hdlV 0)) (.hdlV 0 discard_empty (splitR_empty_right _)
        discardR_empty (Mode.le_refl _))) ?_ ?_ (by simp [RowSub]) (rowSub_refl _), ?_⟩
    · refine .kontV 1 _ (mσ := .copy) (allCopy_discard (allCopy_ext allCopy_empty _))
        (splitR_empty_right _) discardR_empty (splitR_empty_right _) (Mode.le_refl _)
        ?_ (fun _ _ impossible => by cases impossible) (Mode.le_refl _)
      exact var_copy (allCopy_two _ _) rfl (Mode.le_refl _)
    · exact ⟨fun _ _ _ _ => Mode.le_linear _, fun _ _ _ => Mode.le_linear _⟩
    · intro i past
      change 2 ≤ i at past
      simp [initial, initialStore, RCtx.set, RCtx.single, show i ≠ 0 by omega, show i ≠ 1 by omega]
  have guards : GuardsLive Dispatch.stackGuards initial := by
    refine ⟨by simp [initial], ?_⟩
    intro i member
    simp [initial] at member
    subst i
    exact ⟨rfl, rfl⟩
  have steps : Steps exSig initial.annotated.runtime actions final.annotated.runtime :=
    .cons (.ctx (.letC .hole storedContinuation) (.consume rfl))
      (.cons (.ctx .hole (.letV .unitV)) (.refl _))
  have done : Finished final.annotated.runtime affineResult .affine :=
    .inl ⟨.kontV _ _, .inl (Mode.le_refl _)⟩
  have checked := (terminal_stack_iff steps typed guards done).mpr rfl
  have run : ClockedTransitions exSig instrument Dispatch.stackGuards 2 initial actions 0 final :=
    clocked_ghost_erasure_bisimulation.mpr ⟨steps, .release (.done _), rfl⟩
  obtain ⟨_, discarded, once, _⟩ :=
    unified_exhaustion (clocked_transitions_iff.mp run).1 typed guards done
  exact ⟨checked, run, once 0 (.inl ⟨.hdl, rfl, rfl⟩), discarded, rfl⟩

end Vesper.MetatheoryOpen

#print axioms Vesper.MetatheoryOpen.replay_step
#print axioms Vesper.MetatheoryOpen.replay_steps
#print axioms Vesper.MetatheoryOpen.certified_progress
#print axioms Vesper.MetatheoryOpen.checked_progress
#print axioms Vesper.MetatheoryOpen.checked_safe
#print axioms Vesper.MetatheoryOpen.reachable_safety
#print axioms Vesper.MetatheoryOpen.transition_safety
#print axioms Vesper.MetatheoryOpen.store_balance
#print axioms Vesper.MetatheoryOpen.prefix_balance
#print axioms Vesper.MetatheoryOpen.terminal_discardable
#print axioms Vesper.MetatheoryOpen.linear_store_iff
#print axioms Vesper.MetatheoryOpen.returned_owners
#print axioms Vesper.MetatheoryOpen.terminal_exhaustion
#print axioms Vesper.MetatheoryOpen.terminal_per_kind
#print axioms Vesper.MetatheoryOpen.clocked_return
#print axioms Vesper.MetatheoryOpen.unified_exhaustion
#print axioms Vesper.MetatheoryOpen.terminal_check_iff
#print axioms Vesper.MetatheoryOpen.terminal_stack_iff
#print axioms Vesper.MetatheoryOpen.contextual_install
#print axioms Vesper.MetatheoryOpen.install
#print axioms Vesper.MetatheoryOpen.counterexample_iff
#print axioms Vesper.MetatheoryOpen.stuck_request
#print axioms Vesper.MetatheoryOpen.certified_prefix
#print axioms Vesper.MetatheoryOpen.certified_iteration
#print axioms Vesper.MetatheoryOpen.Recursion.resource_typed
#print axioms Vesper.MetatheoryOpen.Recursion.iteration_steps
#print axioms Vesper.MetatheoryOpen.Recursion.checked
#print axioms Vesper.MetatheoryOpen.Recursion.reversed_rejected
#print axioms Vesper.MetatheoryOpen.Recursion.unhandled
#print axioms Vesper.MetatheoryOpen.Recursion.trace_length
#print axioms Vesper.MetatheoryOpen.Recursion.repeated_steps
#print axioms Vesper.MetatheoryOpen.Recursion.release_window
#print axioms Vesper.MetatheoryOpen.Recursion.repeated_execution
#print axioms Vesper.MetatheoryOpen.Recursion.diverges
#print axioms Vesper.MetatheoryOpen.transferred_guard
#print axioms Vesper.MetatheoryOpen.affine_return
