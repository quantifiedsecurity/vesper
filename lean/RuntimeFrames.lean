import Std

namespace Vesper.RuntimeFrames

structure Address where
  frame : Nat
  offset : Nat
  deriving DecidableEq

structure Frame where
  base : Nat
  bytes : List UInt8

abbrev Heap := Nat → Option Frame

/-- Relocation changes physical bases, never stored frame identities or bytes. -/
def relocate (heap : Heap) (bases : Nat → Nat) : Heap := fun id =>
  (heap id).map fun frame => { frame with base := bases id }

def read (heap : Heap) (address : Address) (width : Nat) : Option (List UInt8) := do
  let frame ← heap address.frame
  if address.offset + width ≤ frame.bytes.length then
    some ((frame.bytes.drop address.offset).take width)
  else none

/-- This is a property of the frame representation, not a compiler theorem. -/
theorem relocation_preserves_reads (heap : Heap) (bases : Nat → Nat)
    (address : Address) (width : Nat) :
    read (relocate heap bases) address width = read heap address width := by
  simp only [read, relocate]
  cases heap address.frame <;> rfl

/-- Reused storage cannot revive an erased logical frame ID. -/
def remove (heap : Heap) (id : Nat) : Heap := fun queried =>
  if queried = id then none else heap queried

theorem removed_address_is_stale (heap : Heap) (address : Address) (width : Nat) :
    read (remove heap address.frame) address width = none := by
  simp [read, remove]

def disjoint (a : Address) (aWidth : Nat) (b : Address) (bWidth : Nat) : Prop :=
  a.frame ≠ b.frame ∨ a.offset + aWidth ≤ b.offset ∨ b.offset + bWidth ≤ a.offset

/-- Two disjoint projections within one frame stay disjoint at any new base. -/
theorem within_frame_disjoint_at_any_base (a b : Address) (aWidth bWidth base : Nat)
    (same : a.frame = b.frame) (separate : disjoint a aWidth b bWidth) :
    base + a.offset + aWidth ≤ base + b.offset ∨
    base + b.offset + bWidth ≤ base + a.offset := by
  simp [disjoint, same] at separate
  omega

/-! ## Frame, Lease, and Completion Admission -/

def minPageBytes : Nat := 4096
def stackAlignBytes : Nat := 16

structure DriverFrameReservation where
  pageBytes : Nat
  guardBytes : Nat
  usableBytes : Nat
  baseAddr : Nat
  schedLow : Nat
  schedHigh : Nat
  deriving DecidableEq, Repr

def DriverFrameReservation.usableBase (r : DriverFrameReservation) : Nat :=
  r.baseAddr + r.guardBytes

def DriverFrameReservation.stackTop (r : DriverFrameReservation) : Nat :=
  r.baseAddr + r.guardBytes + r.usableBytes

def admitTargetFrame (r : DriverFrameReservation) : Bool :=
  decide (minPageBytes ≤ r.pageBytes) &&
  decide (r.pageBytes ≤ r.guardBytes) &&
  decide (r.pageBytes ≤ r.usableBytes) &&
  decide (r.stackTop % stackAlignBytes = 0) &&
  decide (r.stackTop ≤ r.schedLow ∨ r.schedHigh ≤ r.baseAddr)

theorem admitted_frame_aligned_and_separated (r : DriverFrameReservation)
    (h : admitTargetFrame r = true) :
    minPageBytes ≤ r.guardBytes ∧
    r.usableBase < r.stackTop ∧
    r.stackTop % stackAlignBytes = 0 ∧
    (r.stackTop ≤ r.schedLow ∨ r.schedHigh ≤ r.baseAddr) := by
  simp only [admitTargetFrame, Bool.and_eq_true, decide_eq_true_eq] at h
  obtain ⟨⟨⟨⟨hPage, hGuard⟩, hUsable⟩, hAlign⟩, hSep⟩ := h
  unfold DriverFrameReservation.usableBase DriverFrameReservation.stackTop minPageBytes at *
  refine ⟨by omega, by omega, hAlign, hSep⟩

structure LeaseSlot where
  generation : Nat
  active : Bool
  pendingOp : Nat
  deriving DecidableEq, Repr

structure DriverCompletion where
  opId : Nat
  generation : Nat
  resultBytes : Nat
  deriving DecidableEq, Repr

def issueDriverLease (slot : LeaseSlot) (opId : Nat) : LeaseSlot :=
  { generation := slot.generation + 1, active := true, pendingOp := opId }

def matchCompletion (slot : LeaseSlot) (cqe : DriverCompletion) : Option (Nat × LeaseSlot) :=
  if slot.active && decide (cqe.opId = slot.pendingOp) && decide (cqe.generation = slot.generation) then
    some (cqe.resultBytes, { slot with active := false })
  else
    none

theorem monotonic_lease_rejects_stale_cqe (slot : LeaseSlot) (nextOp : Nat)
    (stale : DriverCompletion) (hStale : stale.generation ≤ slot.generation) :
    matchCompletion (issueDriverLease slot nextOp) stale = none := by
  have hNe : stale.generation ≠ slot.generation + 1 := by omega
  simp [matchCompletion, issueDriverLease, hNe]

theorem single_delivery_completion_once (slot : LeaseSlot) (cqe : DriverCompletion)
    (bytes : Nat) (after : LeaseSlot)
    (hFirst : matchCompletion slot cqe = some (bytes, after)) :
    cqe.opId = slot.pendingOp ∧
    cqe.generation = slot.generation ∧
    after.active = false ∧
    matchCompletion after cqe = none := by
  unfold matchCompletion at hFirst
  split at hFirst
  · rename_i hCond
    injection hFirst with hPair
    cases hPair
    simp only [Bool.and_eq_true, decide_eq_true_eq] at hCond
    exact ⟨hCond.1.2, hCond.2, rfl, by simp [matchCompletion]⟩
  · simp at hFirst

end Vesper.RuntimeFrames
