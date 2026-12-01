-- A model of generator resumption and owned slot extraction (manuscript §8.6).
-- Theorems apply to this abstract driver. A correspondence proof for the
-- compiler's generated code and its ownership analysis is separate.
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
def runGraph (edge : Nat → Slots → Edge Slots Item Error) :
    Nat → Nat → Slots → Option (Step Slots Item Error)
  | 0, _, _ => none
  | fuel + 1, pc, slots =>
    match edge pc slots with
    | .jump target slots => runGraph edge fuel target slots
    | .yieldItem item resume slots => some (.yielded item resume slots)
    | .finish => some .finished
    | .fail error => some (.aborted error)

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
  simp [runGraph, he, delegate, hp]

end Vesper.Generator
