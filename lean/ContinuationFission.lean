/-! Local escrow transitions for the Chapter 6 language proposal.

A completion event represents the matching terminal acknowledgement supplied
by the I/O boundary. The model starts with ticket and buffer ownership already
installed and tracks detachment and reuse one ticket at a time.
-/
namespace Vesper.ContinuationFission

inductive PlaceState where
  | cpuOwned
  | escrowed (ticketId : Nat)
  | quarantined (ticketId : Nat)
  | recycled
  deriving DecidableEq

inductive TicketState where
  | active (placeId escrowBytes : Nat)
  | committed
  | reaping (placeId escrowBytes : Nat)
  | reaped
  deriving DecidableEq

structure FissionWorld where
  places : Nat → PlaceState
  tickets : Nat → TicketState

def HwDmaMayTouch (w : FissionWorld) (p : Nat) : Prop :=
  ∃ tid bytes, w.tickets tid = .active p bytes ∨ w.tickets tid = .reaping p bytes

def WellFormedEscrow (w : FissionWorld) : Prop :=
  ∀ tid p bytes,
    (w.tickets tid = .active p bytes → w.places p = .escrowed tid) ∧
    (w.tickets tid = .reaping p bytes → w.places p = .quarantined tid)

private def update (w : FissionWorld) (tid p : Nat) (ticket : TicketState)
    (place : PlaceState) : FissionWorld :=
  ⟨fun q => if q = p then place else w.places q,
   fun t => if t = tid then ticket else w.tickets t⟩

def detachToReaper (w : FissionWorld) (tid : Nat) : Option FissionWorld :=
  match w.tickets tid with
  | .active p bytes => some (update w tid p (.reaping p bytes) (.quarantined tid))
  | _ => none

def completeReapCqe (w : FissionWorld) (tid reportedPlace : Nat) : Option FissionWorld :=
  match w.tickets tid with
  | .reaping p _ =>
      if p = reportedPlace then some (update w tid p .reaped .recycled) else none
  | _ => none

def commitAfterCompletion (w : FissionWorld) (tid reportedPlace : Nat) : Option FissionWorld :=
  match w.tickets tid with
  | .active p _ =>
      if p = reportedPlace then some (update w tid p .committed .cpuOwned) else none
  | _ => none

private theorem update_preserves (w : FissionWorld) (tid p : Nat)
    (ticket : TicketState) (place : PlaceState) (wf : WellFormedEscrow w)
    (owns : w.places p = .escrowed tid ∨ w.places p = .quarantined tid)
    (consistent : ∀ q bytes,
      (ticket = .active q bytes → q = p ∧ place = .escrowed tid) ∧
      (ticket = .reaping q bytes → q = p ∧ place = .quarantined tid)) :
    WellFormedEscrow (update w tid p ticket place) := by
  intro other q bytes
  by_cases sameTicket : other = tid
  · subst other
    obtain ⟨active, reaping⟩ := consistent q bytes
    simp only [update, ↓reduceIte]
    constructor
    · intro h
      obtain ⟨rfl, rfl⟩ := active h
      simp
    · intro h
      obtain ⟨rfl, rfl⟩ := reaping h
      simp
  · simp only [update, sameTicket, ↓reduceIte]
    obtain ⟨active, reaping⟩ := wf other q bytes
    constructor
    · intro h
      have distinct : q ≠ p := by
        rintro rfl
        have owner := active h
        rcases owns with own | own <;> rw [own] at owner
        · exact sameTicket ((PlaceState.escrowed.inj owner).symm)
        · contradiction
      simp [distinct, active h]
    · intro h
      have distinct : q ≠ p := by
        rintro rfl
        have owner := reaping h
        rcases owns with own | own <;> rw [own] at owner
        · contradiction
        · exact sameTicket ((PlaceState.quarantined.inj owner).symm)
      simp [distinct, reaping h]

theorem detach_preserves_well_formed (w next : FissionWorld) (tid : Nat)
    (wf : WellFormedEscrow w) (h : detachToReaper w tid = some next) :
    WellFormedEscrow next := by
  unfold detachToReaper at h
  split at h <;> try contradiction
  rename_i p bytes active
  injection h with result
  subst next
  apply update_preserves w tid p _ _ wf (.inl ((wf tid p bytes).1 active))
  intro q count
  simp
  intro equalPlace _
  exact equalPlace.symm

theorem completion_preserves_well_formed (w next : FissionWorld) (tid reportedPlace : Nat)
    (wf : WellFormedEscrow w) (h : completeReapCqe w tid reportedPlace = some next) :
    WellFormedEscrow next := by
  unfold completeReapCqe at h
  split at h <;> try contradiction
  rename_i p bytes reaping
  split at h <;> try contradiction
  injection h with result
  subst next
  apply update_preserves w tid p _ _ wf (.inr ((wf tid p bytes).2 reaping))
  simp

theorem commit_preserves_well_formed (w next : FissionWorld) (tid reportedPlace : Nat)
    (wf : WellFormedEscrow w) (h : commitAfterCompletion w tid reportedPlace = some next) :
    WellFormedEscrow next := by
  unfold commitAfterCompletion at h
  split at h <;> try contradiction
  rename_i p bytes active
  split at h <;> try contradiction
  injection h with result
  subst next
  apply update_preserves w tid p _ _ wf (.inl ((wf tid p bytes).1 active))
  simp

theorem zero_uaf_during_escrow_and_quarantine (w : FissionWorld) (p : Nat)
    (wf : WellFormedEscrow w) (dma : HwDmaMayTouch w p) :
    w.places p ≠ .cpuOwned ∧ w.places p ≠ .recycled := by
  obtain ⟨tid, bytes, active | reaping⟩ := dma
  · simp [(wf tid p bytes).1 active]
  · simp [(wf tid p bytes).2 reaping]

inductive Step : FissionWorld → FissionWorld → Prop where
  | detach (h : detachToReaper w tid = some next) : Step w next
  | reap (h : completeReapCqe w tid p = some next) : Step w next
  | commit (h : commitAfterCompletion w tid p = some next) : Step w next

inductive Trace : FissionWorld → FissionWorld → Prop where
  | refl : Trace w w
  | step : Trace start w → Step w next → Trace start next

theorem trace_preserves_well_formed {start finish : FissionWorld}
    (wf : WellFormedEscrow start) (trace : Trace start finish) :
    WellFormedEscrow finish := by
  induction trace with
  | refl => exact wf
  | step _ transition ih =>
      cases transition with
      | detach h => exact detach_preserves_well_formed _ _ _ ih h
      | reap h => exact completion_preserves_well_formed _ _ _ _ ih h
      | commit h => exact commit_preserves_well_formed _ _ _ _ ih h

theorem completed_paths_discharge_ticket (w : FissionWorld) (tid p bytes : Nat)
    (active : w.tickets tid = .active p bytes) :
    (∃ committed, commitAfterCompletion w tid p = some committed ∧
      committed.tickets tid = .committed ∧ committed.places p = .cpuOwned) ∧
    (∃ pending reaped, detachToReaper w tid = some pending ∧
      pending.tickets tid = .reaping p bytes ∧ pending.places p = .quarantined tid ∧
      completeReapCqe pending tid p = some reaped ∧
      reaped.tickets tid = .reaped ∧ reaped.places p = .recycled) := by
  constructor
  · refine ⟨update w tid p .committed .cpuOwned, ?_, ?_, ?_⟩ <;>
      simp [commitAfterCompletion, active, update]
  · let pending := update w tid p (.reaping p bytes) (.quarantined tid)
    refine ⟨pending, update pending tid p .reaped .recycled, ?_, ?_, ?_, ?_, ?_⟩ <;>
      simp [pending, detachToReaper, completeReapCqe, active, update]

-- A second simultaneous loan witnesses that a detach must leave other tickets live.
private def initial : FissionWorld :=
  ⟨fun p => if p = 7 then .escrowed 1 else if p = 8 then .escrowed 2 else .cpuOwned,
   fun t => if t = 1 then .active 7 64 else if t = 2 then .active 8 32 else .reaped⟩

theorem escrow_preconditions_inhabited :
    WellFormedEscrow initial ∧ HwDmaMayTouch initial 7 ∧ HwDmaMayTouch initial 8 := by
  refine ⟨?_, ⟨1, 64, Or.inl rfl⟩, ⟨2, 32, Or.inl rfl⟩⟩
  intro tid p bytes
  by_cases first : tid = 1
  · subst tid
    simp [initial]
    intro hp _
    subst p
    simp
  · by_cases second : tid = 2
    · subst tid
      simp [initial]
      intro hp _
      subst p
      simp
    · simp [initial, first, second]

private def quarantined : FissionWorld := update initial 1 7 (.reaping 7 64) (.quarantined 1)
private def finished : FissionWorld := update quarantined 1 7 .reaped .recycled

theorem matched_completion_recycles_only_target :
    detachToReaper initial 1 = some quarantined ∧
    completeReapCqe quarantined 1 7 = some finished ∧
    finished.places 7 = .recycled ∧ finished.tickets 1 = .reaped ∧
    HwDmaMayTouch finished 8 := by
  exact ⟨rfl, rfl, rfl, rfl, ⟨2, 32, Or.inl rfl⟩⟩

theorem premature_mismatched_and_duplicate_completions_rejected :
    completeReapCqe initial 1 7 = none ∧
    completeReapCqe quarantined 1 8 = none ∧
    completeReapCqe finished 1 7 = none := ⟨rfl, rfl, rfl⟩

theorem premature_recycle_breaks_escrow :
    let bad := update quarantined 1 7 (.reaping 7 64) .recycled
    HwDmaMayTouch bad 7 ∧ bad.places 7 = .recycled ∧ ¬ WellFormedEscrow bad := by
  exact ⟨⟨1, 64, Or.inr rfl⟩, rfl, fun wf => by cases (wf 1 7 64).2 rfl⟩

end Vesper.ContinuationFission
