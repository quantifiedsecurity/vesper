-- A model of generator resumption and owned slot extraction (manuscript §8.6).
-- The abstract drivers model ownership transitions. PollCfg validates a
-- phase and resume-dispatch projection of a lowered affine polling graph.
namespace Vesper.Generator

structure Frame (Slots : Type) where
  resume : Option Nat
  slots : Slots

inductive Step (Slots Item Error : Type) where
  | yielded (item : Item) (resume : Nat) (slots : Slots)
  | finished
  | aborted (error : Error)

def next (step : Nat → Slots → Step Slots Item Error) (frame : Frame Slots) :
    Except Error (Option Item) × Frame Slots :=
  match frame.resume with
  | none => (.ok none, frame)
  | some pc =>
    let fused := { frame with resume := none }
    match step pc frame.slots with
    | .yielded item resume slots => (.ok (some item), ⟨some resume, slots⟩)
    | .finished => (.ok none, fused)
    | .aborted error => (.error error, fused)

theorem done_does_not_step (step : Nat → Slots → Step Slots Item Error) (slots : Slots) :
    next step ⟨none, slots⟩ = (.ok none, ⟨none, slots⟩) := rfl

theorem completion_fuses (step : Nat → Slots → Step Slots Item Error) (pc : Nat) (slots : Slots)
    (h : step pc slots = .finished) :
    next step ⟨some pc, slots⟩ = (.ok none, ⟨none, slots⟩) := by
  simp [next, h]

theorem abort_fuses (step : Nat → Slots → Step Slots Item Error) (pc : Nat) (slots : Slots)
    (error : Error) (h : step pc slots = .aborted error) :
    next step ⟨some pc, slots⟩ = (.error error, ⟨none, slots⟩) := by
  simp [next, h]

theorem resumption_requires_yield (step : Nat → Slots → Step Slots Item Error)
    (frame : Frame Slots) (pc : Nat) (h : (next step frame).2.resume = some pc) :
    ∃ item, (next step frame).1 = .ok (some item) := by
  cases hp : frame.resume with
  | none => simp [next, hp] at h
  | some saved =>
    cases hs : step saved frame.slots with
    | yielded item resume slots => exact ⟨item, by simp [next, hp, hs]⟩
    | finished => simp [next, hp, hs] at h
    | aborted error => simp [next, hp, hs] at h

abbrev SlotsTable (Value : Type) := Nat → Option Value

-- Replacing a slot with `None` returns its former owner and leaves the rest
-- of the frame intact. Slot indices name fields rather than addresses.
def takeSlot (slots : SlotsTable Value) (index : Nat) : Option Value × SlotsTable Value :=
  (slots index, fun other => if other = index then none else slots other)

theorem take_clears_slot (slots : SlotsTable Value) (index : Nat) :
    (takeSlot slots index).1 = slots index ∧ (takeSlot slots index).2 index = none := by
  simp [takeSlot]

theorem take_preserves_other_slot (slots : SlotsTable Value) (index other : Nat)
    (h : other ≠ index) : (takeSlot slots index).2 other = slots other := by
  simp [takeSlot, h]

theorem take_twice_has_no_owner (slots : SlotsTable Value) (index : Nat) :
    (takeSlot (takeSlot slots index).2 index).1 = none := by
  simp [takeSlot]

inductive Edge (Slots Item Error : Type) where
  | jump (target : Nat) (slots : Slots)
  | yieldItem (item : Item) (resume : Nat) (slots : Slots)
  | finish
  | fail (error : Error)

-- Fuel bounds the modeled internal graph steps between observable yields.
def runGraph (edge : Nat → Slots → Edge Slots Item Error) (fuel : Nat) :
    Nat → Slots → Option (Step Slots Item Error) :=
  Nat.rec (motive := fun _ => Nat → Slots → Option (Step Slots Item Error))
    (fun _ _ => none)
    (fun _ recur pc slots => match edge pc slots with
      | .jump target slots => recur target slots
      | .yieldItem item resume slots => some (.yielded item resume slots)
      | .finish => some .finished
      | .fail error => some (.aborted error)) fuel

inductive GraphFailure (Error : Type) where
  | step (error : Error)
  | outOfFuel

def nextGraph (edge : Nat → Slots → Edge Slots Item Error) (fuel : Nat) (frame : Frame Slots) :
    Except (GraphFailure Error) (Option Item) × Frame Slots :=
  next (fun pc slots =>
    match runGraph edge fuel pc slots with
    | none => .aborted .outOfFuel
    | some (.aborted error) => .aborted (.step error)
    | some .finished => .finished
    | some (.yielded item resume slots) => .yielded item resume slots) frame

theorem graph_completion_fuses (edge : Nat → Slots → Edge Slots Item Error)
    (fuel pc : Nat) (slots : Slots) (h : runGraph edge fuel pc slots = some .finished) :
    nextGraph edge fuel ⟨some pc, slots⟩ = (.ok none, ⟨none, slots⟩) := by
  simp [nextGraph, next, h]

theorem graph_failure_fuses (edge : Nat → Slots → Edge Slots Item Error)
    (fuel pc : Nat) (slots : Slots) (error : Error)
    (h : runGraph edge fuel pc slots = some (.aborted error)) :
    nextGraph edge fuel ⟨some pc, slots⟩ = (.error (.step error), ⟨none, slots⟩) := by
  simp [nextGraph, next, h]

theorem graph_resumption_requires_yield (edge : Nat → Slots → Edge Slots Item Error)
    (fuel : Nat) (frame : Frame Slots) (pc : Nat)
    (h : (nextGraph edge fuel frame).2.resume = some pc) :
    ∃ item, (nextGraph edge fuel frame).1 = .ok (some item) :=
  resumption_requires_yield _ frame pc h

-- A delegated source returns its updated state even when exhausted.
def delegate (poll : Slots → Except Error (Option Item × Slots)) (pc after : Nat) (slots : Slots) :
    Edge Slots Item Error :=
  match poll slots with
  | .ok (some item, slots) => .yieldItem item pc slots
  | .ok (none, slots) => .jump after slots
  | .error error => .fail error

theorem delegated_yield_resumes_at_poll (poll : Slots → Except Error (Option Item × Slots))
    (pc after : Nat) (slots updated : Slots) (item : Item) (h : poll slots = .ok (some item, updated)) :
    delegate poll pc after slots = .yieldItem item pc updated := by
  simp [delegate, h]

theorem delegated_exhaustion_runs_successor (edge : Nat → Slots → Edge Slots Item Error)
    (poll : Slots → Except Error (Option Item × Slots)) (fuel pc after : Nat)
    (slots updated : Slots) (hp : poll slots = .ok (none, updated))
    (he : edge pc slots = delegate poll pc after slots) :
    runGraph edge (fuel + 1) pc slots = runGraph edge fuel after updated := by
  change (match edge pc slots with
    | .jump target slots => runGraph edge fuel target slots
    | .yieldItem item resume slots => some (.yielded item resume slots)
    | .finish => some .finished
    | .fail error => some (.aborted error)) = _
  simp [he, delegate, hp]

-- A linear continuation owns the payload of exactly one active state.
-- An idle state cannot contain the owners of a suspended computation.
inductive Continuation (Slots : Type) where
  | idle
  | active (pc : Nat) (slots : Slots)

def Continuation.observe : Continuation Slots → Option (Nat × Slots)
  | .idle => none
  | .active pc slots => some (pc, slots)

-- This is the generated exchange with the idle constructor. The driver
-- consumes the old continuation as it evaluates the selected step.
def takeContinuation (state : Continuation Slots) : Continuation Slots × Continuation Slots :=
  (state, .idle)

theorem takeContinuation_clears_frame (state : Continuation Slots) :
    (takeContinuation state).1 = state ∧ (takeContinuation state).2 = .idle :=
  ⟨rfl, rfl⟩

theorem takeContinuation_twice_cannot_recover_owner (state : Continuation Slots) :
    (takeContinuation (takeContinuation state).2).1.observe = none := rfl

def finishStep : Step Slots Item Error → Except Error (Option Item) × Continuation Slots
  | .yielded item resume slots => (.ok (some item), .active resume slots)
  | .finished => (.ok none, .idle)
  | .aborted error => (.error error, .idle)

def nextContinuation (step : Nat → Slots → Step Slots Item Error) (state : Continuation Slots) :
    Except Error (Option Item) × Continuation Slots :=
  match (takeContinuation state).1 with
  | .idle => (.ok none, .idle)
  | .active pc slots => finishStep (step pc slots)

-- The affine model may retain bytes after completion; both models expose the
-- same active states and results, regardless of the contents of inactive bytes.
theorem continuation_refines_next (step : Nat → Slots → Step Slots Item Error)
    (frame : Frame Slots) (state : Continuation Slots)
    (h : state.observe = frame.resume.map (fun pc => (pc, frame.slots))) :
    let observed := next step frame
    let linear := nextContinuation step state
    linear.1 = observed.1 ∧
      linear.2.observe = observed.2.resume.map (fun pc => (pc, observed.2.slots)) := by
  cases state with
  | idle =>
    cases hr : frame.resume with
    | none => simp [next, nextContinuation, takeContinuation, Continuation.observe, hr]
    | some pc => simp [Continuation.observe, hr] at h
  | active pc slots =>
    cases hr : frame.resume with
    | none => simp [Continuation.observe, hr] at h
    | some saved =>
      simp [Continuation.observe, hr] at h
      obtain ⟨rfl, rfl⟩ := h
      cases hs : step pc frame.slots <;>
        simp [next, nextContinuation, takeContinuation, finishStep, Continuation.observe, hr, hs]

def Continuation.owners (owned : Slots → List Resource) : Continuation Slots → List Resource
  | .idle => []
  | .active _ slots => owned slots

def itemOwners (owned : Item → List Resource) : Except Error (Option Item) → List Resource
  | .ok (some item) => owned item
  | _ => []

-- A step's certificate accounts for every input or freshly allocated owner
-- as retired, yielded, or carried by its next active continuation.
def Accounts (owned : Slots → List Resource) (yielded : Item → List Resource)
    (prior : Slots) (allocated retired : List Resource) (step : Step Slots Item Error) : Prop :=
  (owned prior ++ allocated).Perm
    (retired ++ itemOwners yielded (finishStep step).1 ++ (finishStep step).2.owners owned)

theorem validated_step_conserves_owners
    (owned : Slots → List Resource) (yielded : Item → List Resource)
    (step : Nat → Slots → Step Slots Item Error) (pc : Nat) (slots : Slots)
    (allocated retired : List Resource)
    (checked : Accounts owned yielded slots allocated retired (step pc slots)) :
    let polled := nextContinuation step (.active pc slots)
    (owned slots ++ allocated).Perm (retired ++ itemOwners yielded polled.1 ++ polled.2.owners owned) :=
  checked

theorem validated_step_does_not_duplicate
    (owned : Slots → List Resource) (yielded : Item → List Resource)
    (slots : Slots) (allocated retired : List Resource) (step : Step Slots Item Error)
    (checked : Accounts owned yielded slots allocated retired step)
    (unique : (owned slots ++ allocated).Nodup) :
    (retired ++ itemOwners yielded (finishStep step).1 ++ (finishStep step).2.owners owned).Nodup :=
  checked.nodup_iff.mp unique

-- Abort publishes no item and leaves no live continuation. A certificate
-- therefore has to account for every owner as already retired on this edge.
theorem validated_abort_retires_every_owner
    (owned : Slots → List Resource) (yielded : Item → List Resource)
    (slots : Slots) (allocated retired : List Resource) (error : Error)
    (checked : Accounts owned yielded slots allocated retired (.aborted error)) :
    (owned slots ++ allocated).Perm retired := by
  simpa [Accounts, finishStep, itemOwners, Continuation.owners] using checked

-- Finite validation of the frame phase in a lowered affine polling CFG.
-- A projection of checked IR marks operations that can evaluate the step or
-- touch a slot as work. Transfer models the order of those operations, even
-- when a block or its successors can repeat.
namespace PollCfg

inductive Phase where
  | entry
  | captured
  | fused
  | published (label : Nat)
  deriving DecidableEq

inductive Action where
  | readResume
  | fuse
  | work
  | publish (label : Nat)
  | administrative
  deriving DecidableEq

def transfer : Phase → Action → Option Phase
  | .entry, .readResume => some .captured
  | .captured, .fuse => some .fused
  | .fused, .work => some .fused
  | .fused, .publish label => some (.published label)
  | phase, .administrative => some phase
  | _, _ => none

def actions (phase : Phase) (code : List Action) : Option Phase :=
  code.foldlM transfer phase

theorem work_after_fused_prefix (before outgoing : Phase)
    (preceding remaining : List Action)
    (h : actions before (preceding ++ .work :: remaining) = some outgoing) :
    actions before preceding = some .fused := by
  induction preceding generalizing before with
  | nil => cases before <;> simp [actions, transfer] at *
  | cons action rest ih =>
    cases took : transfer before action with
    | none => simp [actions, took] at h
    | some next =>
      have walked := ih next (by simpa [actions, took] using h)
      simpa [actions, took] using walked

inductive Exit where
  | branch (targets : List Nat)
  | dispatch (arms : List (Nat × Nat)) (idle : Nat)
  | yielded
  | finished
  deriving DecidableEq

def Exit.successors : Exit → List Nat
  | .branch targets => targets
  | .dispatch arms idle => idle :: arms.map Prod.snd
  | .yielded | .finished => []

structure Block where
  phase : Phase
  code : List Action
  exit : Exit

structure Cfg where
  blocks : List (Option Block)
  dispatcher : Nat

def lookup (cfg : Cfg) (pc : Nat) : Option Block :=
  cfg.blocks[pc]?.join

def phaseAt (cfg : Cfg) (pc : Nat) : Option Phase :=
  (lookup cfg pc).map Block.phase

-- A published label must select an explicit arm, never the idle fallback.
-- `none` represents the negative sentinel stored in a fused frame.
def dispatchTarget (cfg : Cfg) (resume : Option Nat) : Option Nat :=
  match lookup cfg cfg.dispatcher with
  | some ⟨_, _, .dispatch arms idle⟩ =>
    match resume with
    | none => some idle
    | some label => (arms.find? (fun arm => arm.1 == label)).map Prod.snd
  | _ => none

def acceptsExit (cfg : Cfg) (outgoing : Phase) (exit : Exit) : Bool :=
  exit.successors.all (fun target => decide (phaseAt cfg target = some outgoing)) &&
    match exit with
    | .yielded =>
      match outgoing with
      | .published label =>
        match dispatchTarget cfg (some label) with
        | some target => decide (phaseAt cfg target = some .fused)
        | none => false
      | _ => false
    | .finished => decide (outgoing = .fused)
    | .branch _ | .dispatch _ _ => true

def acceptsBlock (cfg : Cfg) (block : Block) : Bool :=
  match actions block.phase block.code with
  | some outgoing => acceptsExit cfg outgoing block.exit
  | none => false

def administrativeOnly (code : List Action) : Bool :=
  code.all (fun action => decide (action = .administrative))

def acceptsIdle (cfg : Cfg) (idle : Nat) : Bool :=
  match lookup cfg idle with
  | some ⟨.fused, code, .finished⟩ => administrativeOnly code
  | _ => false

def acceptsDispatch (cfg : Cfg) : Bool :=
  match lookup cfg 0, lookup cfg cfg.dispatcher with
  | some entry, some ⟨.fused, code, .dispatch arms idle⟩ =>
    decide (entry.exit = .branch [cfg.dispatcher]) &&
      (administrativeOnly code && (decide ((arms.map Prod.fst).Nodup) && acceptsIdle cfg idle))
  | _, _ => false

def accepts (cfg : Cfg) : Bool :=
  decide (phaseAt cfg 0 = some .entry) && (acceptsDispatch cfg &&
    cfg.blocks.all (fun row => match row with
      | some block => acceptsBlock cfg block
      | none => true))

private theorem accepts_lookup (cfg : Cfg) (checked : accepts cfg = true)
    (pc : Nat) (block : Block) (atPc : lookup cfg pc = some block) :
    acceptsBlock cfg block = true := by
  have rows := (Bool.and_eq_true_iff.mp (Bool.and_eq_true_iff.mp checked).2).2
  cases hit : cfg.blocks[pc]? with
  | none => simp [lookup, hit] at atPc
  | some row =>
    have member := List.mem_of_getElem? hit
    have good := List.all_eq_true.mp rows row member
    simp [lookup, hit] at atPc
    simpa [atPc] using good

-- The path relation does not evaluate branch conditions. Validating all
-- listed targets is sufficient for paths with arbitrarily many back edges.
inductive Reaches (cfg : Cfg) : Nat → Phase → Prop where
  | entry : Reaches cfg 0 .entry
  | branch {pc phase block outgoing target} :
      Reaches cfg pc phase →
      lookup cfg pc = some block →
      actions phase block.code = some outgoing →
      target ∈ block.exit.successors →
      Reaches cfg target outgoing

theorem accepted_reachable_phase (cfg : Cfg) (checked : accepts cfg = true)
    (pc : Nat) (phase : Phase) (reached : Reaches cfg pc phase) :
    phaseAt cfg pc = some phase := by
  induction reached with
  | entry => exact of_decide_eq_true (Bool.and_eq_true_iff.mp checked).1
  | @branch source before block after target _ hit walked member ih =>
    have phaseEq : block.phase = before := by simpa [phaseAt, hit] using ih
    have valid := accepts_lookup cfg checked source block hit
    have allowed : acceptsExit cfg after block.exit = true := by
      simpa [acceptsBlock, phaseEq, walked] using valid
    have successors := (Bool.and_eq_true_iff.mp allowed).1
    exact of_decide_eq_true (List.all_eq_true.mp successors target member)

theorem accepted_reachable_exit (cfg : Cfg) (checked : accepts cfg = true)
    (pc : Nat) (phase : Phase) (reached : Reaches cfg pc phase)
    (block : Block) (hit : lookup cfg pc = some block) :
    ∃ outgoing, actions phase block.code = some outgoing ∧
      acceptsExit cfg outgoing block.exit = true := by
  have phaseEq : block.phase = phase := by
    simpa [phaseAt, hit] using accepted_reachable_phase cfg checked pc phase reached
  have valid := accepts_lookup cfg checked pc block hit
  cases h : actions phase block.code with
  | none => simp [acceptsBlock, phaseEq, h] at valid
  | some outgoing => exact ⟨outgoing, rfl, by simpa [acceptsBlock, phaseEq, h] using valid⟩

theorem accepted_work_is_fused (cfg : Cfg) (checked : accepts cfg = true)
    (pc : Nat) (phase : Phase) (reached : Reaches cfg pc phase)
    (block : Block) (hit : lookup cfg pc = some block) (preceding remaining : List Action)
    (code : block.code = preceding ++ .work :: remaining) :
    actions phase preceding = some .fused := by
  obtain ⟨outgoing, walked, _⟩ := accepted_reachable_exit cfg checked pc phase reached block hit
  exact work_after_fused_prefix phase outgoing preceding remaining (by simpa [code] using walked)

theorem accepted_yield_resumes (cfg : Cfg) (checked : accepts cfg = true)
    (pc : Nat) (phase : Phase) (reached : Reaches cfg pc phase)
    (block : Block) (hit : lookup cfg pc = some block) (exit : block.exit = .yielded) :
    ∃ label target, actions phase block.code = some (.published label) ∧
      dispatchTarget cfg (some label) = some target ∧ phaseAt cfg target = some .fused := by
  obtain ⟨outgoing, walked, allowed⟩ :=
    accepted_reachable_exit cfg checked pc phase reached block hit
  cases outgoing with
  | entry | captured | fused => simp [exit, acceptsExit, Exit.successors] at allowed
  | published label =>
    cases target : dispatchTarget cfg (some label) with
    | none => simp [exit, acceptsExit, Exit.successors, target] at allowed
    | some targetPc =>
      exact ⟨label, targetPc, walked, target,
        by simpa [exit, acceptsExit, Exit.successors, target] using allowed⟩

theorem accepted_completion_is_fused (cfg : Cfg) (checked : accepts cfg = true)
    (pc : Nat) (phase : Phase) (reached : Reaches cfg pc phase)
    (block : Block) (hit : lookup cfg pc = some block) (exit : block.exit = .finished) :
    actions phase block.code = some .fused := by
  obtain ⟨outgoing, walked, allowed⟩ :=
    accepted_reachable_exit cfg checked pc phase reached block hit
  have eq : outgoing = .fused := by simpa [exit, acceptsExit, Exit.successors] using allowed
  simpa [eq] using walked

private theorem checked_dispatch (cfg : Cfg) (checked : accepts cfg = true) :
    ∃ entry code arms idle, lookup cfg 0 = some entry ∧ entry.exit = .branch [cfg.dispatcher] ∧
      lookup cfg cfg.dispatcher = some ⟨.fused, code, .dispatch arms idle⟩ ∧
      acceptsIdle cfg idle = true := by
  have dispatch := (Bool.and_eq_true_iff.mp (Bool.and_eq_true_iff.mp checked).2).1
  cases entry : lookup cfg 0 with
  | none => simp [acceptsDispatch, entry] at dispatch
  | some entryBlock =>
    cases selected : lookup cfg cfg.dispatcher with
    | none => simp [acceptsDispatch, entry, selected] at dispatch
    | some dispatchBlock =>
      obtain ⟨phase, code, exit⟩ := dispatchBlock
      cases phase <;> cases exit <;> simp [acceptsDispatch, entry, selected] at dispatch
      rename_i arms idle
      exact ⟨entryBlock, code, arms, idle, rfl, dispatch.1, rfl, dispatch.2.2.2⟩

theorem accepted_entry_dispatches_fused (cfg : Cfg) (checked : accepts cfg = true) :
    ∃ entry, lookup cfg 0 = some entry ∧ entry.exit = .branch [cfg.dispatcher] ∧
      actions .entry entry.code = some .fused := by
  obtain ⟨entry, _, _, _, hit, exit, selected, _⟩ := checked_dispatch cfg checked
  obtain ⟨outgoing, walked, allowed⟩ := accepted_reachable_exit cfg checked 0 .entry .entry entry hit
  have phase : phaseAt cfg cfg.dispatcher = some outgoing := by
    simpa [acceptsExit, exit, Exit.successors] using allowed
  have fused : outgoing = .fused := by simpa [phaseAt, selected, eq_comm] using phase
  exact ⟨entry, hit, exit, by simpa [fused] using walked⟩

theorem accepted_idle_finishes (cfg : Cfg) (checked : accepts cfg = true) :
    ∃ target code, dispatchTarget cfg none = some target ∧
      lookup cfg target = some ⟨.fused, code, .finished⟩ ∧ administrativeOnly code = true := by
  obtain ⟨_, _, _, idle, _, _, selected, accepted⟩ := checked_dispatch cfg checked
  cases idleBlock : lookup cfg idle with
  | none => simp [acceptsIdle, idleBlock] at accepted
  | some block =>
    obtain ⟨phase, code, exit⟩ := block
    cases phase <;> cases exit <;> simp [acceptsIdle, idleBlock] at accepted
    exact ⟨idle, code, by simp [dispatchTarget, selected], idleBlock, accepted⟩

end PollCfg

end Vesper.Generator
