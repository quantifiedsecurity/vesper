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

end Vesper.Generator
