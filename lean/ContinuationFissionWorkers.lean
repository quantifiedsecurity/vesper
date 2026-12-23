/-!
Chapter 6. Abstract ticket ownership and the two exits from a suspended
frame, as implemented by the Pulse escrow workers. A completion is an input
from the device. No fairness or progress of that device, or correspondence
with generated machine code, is assumed.

This model sits beside `lean/ContinuationFission.lean`, the model cited by
the manuscript, and does not change it. That model treats each transition as
partial and starts from installed loans. This one adds the loan step, the
resume/reap choice, quarantine admission arithmetic, generation-tagged
completion polling and per-shard slab conservation used by the workers.
-/
namespace Vesper.ContinuationFissionWorkers

inductive PlaceState where
  | cpuOwned
  | escrowed (ticketId : Nat)
  | quarantined (ticketId : Nat)
  | recycled
  deriving DecidableEq, Repr

inductive TicketState where
  | active (placeId escrowBytes : Nat)
  | committed
  | reaping (placeId escrowBytes : Nat)
  | reaped
  deriving DecidableEq, Repr

structure FissionWorld where
  places : Nat → PlaceState
  tickets : Nat → TicketState

def Holds (w : FissionWorld) (t p : Nat) : Prop :=
  ∃ b, w.tickets t = .active p b ∨ w.tickets t = .reaping p b

def HwDmaMayTouch (w : FissionWorld) (p : Nat) : Prop :=
  ∃ t, Holds w t p

def WellFormedEscrow (w : FissionWorld) : Prop :=
  ∀ t p b, (w.tickets t = .active p b → w.places p = .escrowed t) ∧
           (w.tickets t = .reaping p b → w.places p = .quarantined t)

private def update (w : FissionWorld) (t p : Nat) (ticket : TicketState)
    (place : PlaceState) : FissionWorld :=
  { places := fun q => if q = p then place else w.places q
    tickets := fun u => if u = t then ticket else w.tickets u }

def loan (w : FissionWorld) (t p b : Nat) :=
  update w t p (.active p b) (.escrowed t)

def claim (w : FissionWorld) (t p : Nat) :=
  update w t p .committed .cpuOwned

def detachToReaper (w : FissionWorld) (t p b : Nat) :=
  update w t p (.reaping p b) (.quarantined t)

def completeReapCqe (w : FissionWorld) (t p : Nat) :=
  update w t p .reaped .recycled

private theorem preserves (w : FissionWorld) (t p : Nat) (s : TicketState) (r : PlaceState)
    (wf : WellFormedEscrow w)
    (exclusive : ∀ u, u ≠ t → w.places p ≠ .escrowed u ∧ w.places p ≠ .quarantined u)
    (next : ∀ q b, (s = .active q b → p = q ∧ r = .escrowed t) ∧
                   (s = .reaping q b → p = q ∧ r = .quarantined t)) :
    WellFormedEscrow (update w t p s r) := by
  intro u q b
  by_cases h : u = t
  · subst u
    simp only [update, ite_true]
    constructor
    · intro a
      obtain ⟨eq, val⟩ := (next q b).1 a
      simp [eq, val]
    · intro a
      obtain ⟨eq, val⟩ := (next q b).2 a
      simp [eq, val]
  · simp only [update, h, ite_false]
    by_cases eq : q = p
    · subst q
      exact ⟨fun a => absurd ((wf u p b).1 a) (exclusive u h).1,
             fun a => absurd ((wf u p b).2 a) (exclusive u h).2⟩
    · simpa [eq] using wf u q b

theorem loan_preserves_well_formed (w : FissionWorld) (t p b : Nat)
    (wf : WellFormedEscrow w) (owned : w.places p = .cpuOwned)
    (fresh : w.tickets t = .reaped ∨ w.tickets t = .committed) :
    WellFormedEscrow (loan w t p b) ∧ ¬ ∃ q n, w.tickets t = .active q n ∨
                                                 w.tickets t = .reaping q n := by
  constructor
  · apply preserves w t p _ _ wf
    · simp [owned]
    · simp
  · rcases fresh with h | h <;> simp [h]

theorem detach_preserves_well_formed (w : FissionWorld) (t p b : Nat)
    (wf : WellFormedEscrow w) (active : w.tickets t = .active p b) :
    WellFormedEscrow (detachToReaper w t p b) := by
  apply preserves w t p _ _ wf
  · intro u h
    simp [(wf t p b).1 active, Ne.symm h]
  · simp

theorem claim_preserves_well_formed (w : FissionWorld) (t p b : Nat)
    (wf : WellFormedEscrow w) (active : w.tickets t = .active p b) :
    WellFormedEscrow (claim w t p) := by
  apply preserves w t p _ _ wf
  · intro u h
    simp [(wf t p b).1 active, Ne.symm h]
  · simp

theorem completion_preserves_well_formed (w : FissionWorld) (t p b : Nat)
    (wf : WellFormedEscrow w) (pending : w.tickets t = .reaping p b) :
    WellFormedEscrow (completeReapCqe w t p) := by
  apply preserves w t p _ _ wf
  · intro u h
    simp [(wf t p b).2 pending, Ne.symm h]
  · simp

theorem zero_uaf_during_escrow_and_quarantine (w : FissionWorld) (p : Nat)
    (wf : WellFormedEscrow w) (dma : HwDmaMayTouch w p) :
    w.places p ≠ .cpuOwned ∧ w.places p ≠ .recycled := by
  obtain ⟨t, b, a | a⟩ := dma
  · simp [(wf t p b).1 a]
  · simp [(wf t p b).2 a]

theorem exclusive_custody (w : FissionWorld) (p t u : Nat)
    (wf : WellFormedEscrow w) (left : Holds w t p) (right : Holds w u p) : t = u := by
  obtain ⟨b, first | first⟩ := left
  · obtain ⟨c, second | second⟩ := right
    · exact PlaceState.escrowed.inj (((wf t p b).1 first).symm.trans ((wf u p c).1 second))
    · cases ((wf t p b).1 first).symm.trans ((wf u p c).2 second)
  · obtain ⟨c, second | second⟩ := right
    · cases ((wf t p b).2 first).symm.trans ((wf u p c).1 second)
    · exact PlaceState.quarantined.inj (((wf t p b).2 first).symm.trans ((wf u p c).2 second))

inductive FissionChoice where
  | resumePath
  | reapPath
  deriving DecidableEq

/-- Reaping exhausts the CPU obligation on detachment. Completion is
    still required before the device obligation is exhausted. -/
def eliminate (w : FissionWorld) (t p b : Nat) : FissionChoice → FissionWorld
  | .resumePath => claim w t p
  | .reapPath => detachToReaper w t p b

theorem fission_choice_exhausts_linear_obligation (w : FissionWorld)
    (t p b : Nat) (choice : FissionChoice) (wf : WellFormedEscrow w)
    (active : w.tickets t = .active p b) :
    let next := eliminate w t p b choice
    WellFormedEscrow next ∧ next.tickets t ≠ .active p b ∧
      ((next.tickets t = .committed ∧ next.places p = .cpuOwned) ∨
       (next.tickets t = .reaping p b ∧ next.places p = .quarantined t ∧
        (completeReapCqe next t p).tickets t = .reaped)) := by
  cases choice
  · exact ⟨claim_preserves_well_formed w t p b wf active, by simp [eliminate, claim, update]⟩
  · exact ⟨detach_preserves_well_formed w t p b wf active,
           by simp [eliminate, detachToReaper, completeReapCqe, update]⟩

theorem quarantine_admission (fibers peak capacity live : Nat)
    (admitted : fibers * peak ≤ capacity) (bounded : live ≤ peak) :
    fibers * live ≤ capacity :=
  Nat.le_trans (Nat.mul_le_mul_left fibers bounded) admitted

/-- The widened QF_UFBV multiplication used at admission cannot truncate. -/
theorem widened_product_exact (fibers peak : BitVec 64) :
    ((fibers.zeroExtend 128) * (peak.zeroExtend 128)).toNat =
      fibers.toNat * peak.toNat := by
  have hf := fibers.isLt
  have hp := peak.isLt
  have prod : fibers.toNat * peak.toNat < 2^128 := by
    exact Nat.lt_of_le_of_lt (Nat.mul_le_mul_right _ (Nat.le_of_lt hf))
      (Nat.mul_lt_mul_of_pos_left hp (by decide))
  unfold BitVec.zeroExtend
  rw [BitVec.toNat_mul, BitVec.toNat_setWidth, BitVec.toNat_setWidth,
      Nat.mod_eq_of_lt (show fibers.toNat < 2^128 by omega),
      Nat.mod_eq_of_lt (show peak.toNat < 2^128 by omega), Nat.mod_eq_of_lt prod]

theorem admission_excludes_overflow (fibers peak capacity : BitVec 64)
    (admit : ((fibers.zeroExtend 128) * (peak.zeroExtend 128)).toNat ≤ capacity.toNat) :
    fibers.toNat * peak.toNat < 2^64 := by
  rw [widened_product_exact] at admit
  exact Nat.lt_of_le_of_lt admit capacity.isLt

/-- Generation tags travel with the CQE, independently of ring order. -/
def pollCell (w : FissionWorld) (t p generation cqe : Nat) (terminal : Bool) :=
  if generation = cqe ∧ terminal then completeReapCqe w t p else w

theorem pending_or_stale_preserves_quarantine (w : FissionWorld)
    (t p b generation cqe : Nat) (terminal : Bool)
    (wf : WellFormedEscrow w) (pending : w.tickets t = .reaping p b)
    (late : generation ≠ cqe ∨ terminal = false) :
    (pollCell w t p generation cqe terminal).places p = .quarantined t := by
  have skip : ¬(generation = cqe ∧ terminal = true) := by
    rintro ⟨same, done⟩
    simp [same, done] at late
  simpa [pollCell, skip] using (wf t p b).2 pending

/-- Terminal device evidence and a finished reaper are independent.
    The worker can rotate a completed request while its step is pending. -/
def workerPoll (w : FissionWorld) (t p generation cqe : Nat)
    (terminal ready : Bool) : FissionWorld :=
  match w.tickets t with
  | .reaping q _ =>
    if p = q ∧ ready then pollCell w t p generation cqe terminal else w
  | _ => w

theorem recycle_requires_both_completions (w : FissionWorld)
    (t p generation cqe : Nat) (terminal ready : Bool)
    (changed : workerPoll w t p generation cqe terminal ready ≠ w) :
    (∃ b, w.tickets t = .reaping p b) ∧ generation = cqe ∧
      terminal = true ∧ ready = true := by
  cases active : w.tickets t with
  | reaping q b =>
    by_cases eligible : p = q ∧ ready = true
    · obtain ⟨rfl, rfl⟩ := eligible
      by_cases device : generation = cqe ∧ terminal = true
      · exact ⟨⟨b, rfl⟩, device.1, device.2, rfl⟩
      · simp [workerPoll, active, pollCell, device] at changed
    · simp [workerPoll, active, eligible] at changed
  | _ => simp [workerPoll, active] at changed

theorem terminal_poll_is_idempotent (w : FissionWorld) (t p b gen : Nat)
    (pending : w.tickets t = .reaping p b) :
    let done := workerPoll w t p gen gen true true
    done.places p = .recycled ∧ workerPoll done t p gen gen true true = done := by
  simp [workerPoll, pending, pollCell, completeReapCqe, update]

/-- The shard preallocates a completion slot per ticket. Model the unset
    slots by their indices. Only a matching terminal CQE clears a slot. -/
structure Completion where
  generation : Nat
  index : Nat
  terminal : Bool

def receive (generation : Nat) (pending : List Nat) (event : Completion) : List Nat :=
  if event.generation = generation ∧ event.terminal then
    pending.filter (· != event.index)
  else pending

theorem duplicate_completion_is_idempotent (generation : Nat) (pending : List Nat)
    (event : Completion) :
    receive generation (receive generation pending event) event =
      receive generation pending event := by
  unfold receive
  split <;> simp [List.filter_filter]

theorem pending_after_completions (generation ticket : Nat)
    (events : List Completion) (pending : List Nat) :
    ticket ∈ events.foldl (receive generation) pending ↔
      ticket ∈ pending ∧ ∀ e ∈ events,
        e.generation = generation → e.terminal = true → ticket ≠ e.index := by
  induction events generalizing pending with
  | nil => simp
  | cons e rest ih =>
    rw [List.foldl_cons, ih]
    by_cases valid : e.generation = generation ∧ e.terminal = true
    · simp [receive, valid, and_assoc]
    · simp [receive, valid]
      grind

theorem empty_batch_requires_every_terminal (generation count : Nat)
    (events : List Completion)
    (done : events.foldl (receive generation) (List.range count) = []) :
    ∀ ticket < count, ∃ e ∈ events,
      e.generation = generation ∧ e.terminal = true ∧ e.index = ticket := by
  intro ticket live
  have cleared : ticket ∉ events.foldl (receive generation) (List.range count) := by
    simp [done]
  rw [pending_after_completions] at cleared
  have member := List.mem_range.mpr live
  grind

/-- A pending operation remains charged to its shard after the CPU
    continuation is gone. One ring entry occupies one slab cell. -/
structure Shard where
  free : Nat
  active : Nat
  pending : Nat

def Conserved (capacity : Nat) (s : Shard) : Prop :=
  s.free + s.active + s.pending = capacity

inductive Tick : Shard → Shard → Prop where
  | acquire (s) (h : 0 < s.free) :
    Tick s {s with free := s.free - 1, active := s.active + 1}
  | claim (s) (h : 0 < s.active) :
    Tick s {s with free := s.free + 1, active := s.active - 1}
  | detach (s) (h : 0 < s.active) :
    Tick s {s with active := s.active - 1, pending := s.pending + 1}
  | rotate (s) : Tick s s
  | terminal (s) (h : 0 < s.pending) :
    Tick s {s with pending := s.pending - 1, free := s.free + 1}

theorem tick_conserves_slab {capacity : Nat} {s next : Shard}
    (owned : Conserved capacity s) (step : Tick s next) : Conserved capacity next := by
  cases step <;> simp only [Conserved] at * <;> omega

inductive Schedule : Shard → Shard → Prop where
  | empty (s) : Schedule s s
  | append {s mid next} (steps : Schedule s mid) (last : Tick mid next) : Schedule s next

theorem schedule_conserves_slab {capacity : Nat} {s next : Shard}
    (owned : Conserved capacity s) (history : Schedule s next) : Conserved capacity next := by
  induction history with
  | empty => exact owned
  | append _ last ih => exact tick_conserves_slab ih last

theorem ring_has_space_to_detach {capacity : Nat} {s : Shard}
    (owned : Conserved capacity s) (live : 0 < s.active) : s.pending < capacity := by
  unfold Conserved at owned
  omega

theorem shard_stays_within_admission {fibers peak capacity : Nat} {s : Shard}
    (owned : Conserved fibers s) (admitted : fibers * peak ≤ capacity) :
    (s.active + s.pending) * peak ≤ capacity := by
  unfold Conserved at owned
  exact Nat.le_trans (Nat.mul_le_mul_right peak (by omega : s.active + s.pending ≤ fibers)) admitted

/-- A captured place at a suspension point, including mutable `inout`/`escrow` aliases. -/
structure CaptureSite where
  ownerId : Nat
  baseAddr : Nat
  spanBytes : Nat
  isMutableAlias : Bool
  deriving DecidableEq

/-- Two captures are conflict-free if neither is a mutable alias, they have
different owners, or their byte intervals are disjoint. Distinct owners stand
for distinct allocations. -/
def capturesCompatible (a b : CaptureSite) : Bool :=
  !(a.isMutableAlias || b.isMutableAlias) ||
    decide (a.ownerId ≠ b.ownerId) ||
    decide (a.baseAddr + a.spanBytes ≤ b.baseAddr) ||
    decide (b.baseAddr + b.spanBytes ≤ a.baseAddr)

def pairwiseCompatible : List CaptureSite → Bool
  | [] => true
  | c :: rest => rest.all (capturesCompatible c) && pairwiseCompatible rest

def ownerResolved (resolvedOwners : List Nat) (c : CaptureSite) : Bool :=
  resolvedOwners.contains c.ownerId

def admitSuspension (resolvedOwners : List Nat) (captures : List CaptureSite) : Bool :=
  captures.all (ownerResolved resolvedOwners) && pairwiseCompatible captures

theorem accepted_suspension_alias_free (resolvedOwners : List Nat)
    (captures : List CaptureSite) (ok : admitSuspension resolvedOwners captures = true) :
    (∀ c ∈ captures, c.ownerId ∈ resolvedOwners) ∧
    (captures.Pairwise (fun a b => capturesCompatible a b = true)) := by
  simp only [admitSuspension, Bool.and_eq_true] at ok
  obtain ⟨hAll, hPair⟩ := ok
  constructor
  · intro c hc
    have := List.all_eq_true.mp hAll c hc
    simpa [ownerResolved] using this
  · clear hAll
    induction captures with
    | nil => exact List.Pairwise.nil
    | cons c rest ih =>
        simp only [pairwiseCompatible, Bool.and_eq_true] at hPair
        exact List.pairwise_cons.mpr
          ⟨fun b hb => List.all_eq_true.mp hPair.1 b hb, ih hPair.2⟩

theorem overlapping_mutable_alias_rejected (resolvedOwners : List Nat)
    (a b : CaptureSite)
    (hSameOwner : a.ownerId = b.ownerId)
    (hMut : a.isMutableAlias = true ∨ b.isMutableAlias = true)
    (byte : Nat)
    (hInA : a.baseAddr ≤ byte ∧ byte < a.baseAddr + a.spanBytes)
    (hInB : b.baseAddr ≤ byte ∧ byte < b.baseAddr + b.spanBytes) :
    admitSuspension resolvedOwners [a, b] = false := by
  have hOrMut : (a.isMutableAlias || b.isMutableAlias) = true := by
    rcases hMut with ha | hb
    · simp [ha]
    · simp [hb]
  have hNoLeft : ¬ (a.baseAddr + a.spanBytes ≤ b.baseAddr) := by omega
  have hNoRight : ¬ (b.baseAddr + b.spanBytes ≤ a.baseAddr) := by omega
  have hCompat : capturesCompatible a b = false := by
    simp [capturesCompatible, hSameOwner, hOrMut, hNoLeft, hNoRight]
  simp [admitSuspension, pairwiseCompatible, hCompat]

/-- Transitive custody across reaper detachment and completion: an active ticket
transfers exclusive place ownership through quarantine to recycling with zero UAF. -/
theorem suspension_custody_transitive (w : FissionWorld) (t p b : Nat)
    (wf : WellFormedEscrow w) (active : w.tickets t = .active p b) :
    let detached := detachToReaper w t p b
    let reaped := completeReapCqe detached t p
    WellFormedEscrow detached ∧
    detached.places p = .quarantined t ∧
    HwDmaMayTouch detached p ∧
    (detached.places p ≠ .cpuOwned ∧ detached.places p ≠ .recycled) ∧
    WellFormedEscrow reaped ∧
    reaped.places p = .recycled ∧
    reaped.tickets t = .reaped := by
  have hDetWf := detach_preserves_well_formed w t p b wf active
  have hDetPlace : (detachToReaper w t p b).places p = .quarantined t := by
    simp [detachToReaper, update]
  have hDetTicket : (detachToReaper w t p b).tickets t = .reaping p b := by
    simp [detachToReaper, update]
  have hDma : HwDmaMayTouch (detachToReaper w t p b) p := ⟨t, b, Or.inr hDetTicket⟩
  have hNoUaf := zero_uaf_during_escrow_and_quarantine (detachToReaper w t p b) p hDetWf hDma
  have hReapWf := completion_preserves_well_formed (detachToReaper w t p b) t p b hDetWf hDetTicket
  have hReapPlace : (completeReapCqe (detachToReaper w t p b) t p).places p = .recycled := by
    simp [completeReapCqe, update]
  have hReapTicket : (completeReapCqe (detachToReaper w t p b) t p).tickets t = .reaped := by
    simp [completeReapCqe, update]
  exact ⟨hDetWf, hDetPlace, hDma, hNoUaf, hReapWf, hReapPlace, hReapTicket⟩

end Vesper.ContinuationFissionWorkers
