namespace NativeFrames.Vesper
open FrameBlocks

abbrev PResume := UInt64 → UInt64 → Array UInt64 → Array UInt64 → Array UInt64

def pSteps : Nat → PResume → PResume
  | 0, k => k
  | n + 1, k => openP1 (pSteps n k)

theorem copied (words : Array UInt64) (fits : words.size < UInt64.size) :
    copy_u64s words = words := by
  simp [copy_u64s, copy_seq, Id.run, pure]
  intro zero
  have same : (UInt64.ofNat words.size).toNat = words.size := Nat.mod_eq_of_lt fits
  rw [zero] at same
  exact Array.eq_empty_of_size_eq_zero same.symm

theorem prefix_scan (n : Nat) (k : PResume) (words : Array UInt64)
    (i stop : UInt64) (fits : stop.toNat ≤ words.size) (before : i ≤ stop)
    (time : stop.toNat - i.toNat < n) :
    pSteps n k i stop (words.extract 0 i.toNat) words = words.extract 0 stop.toNat := by
  induction n generalizing i with
  | zero => omega
  | succ n ih =>
    by_cases more : i < stop
    · have succ := next_index i stop more
      have inside := UInt64.lt_iff_toNat_lt.mp more
      have next := ih (i+1) succ.2 (by rw [succ.1]; omega)
      have atI : i.toNat < words.size := Nat.lt_of_lt_of_le (UInt64.lt_iff_toNat_lt.mp more) fits
      rw [succ.1, Array.extract_succ_right (by omega) atI] at next
      simp [pSteps, openP1, Id.run, pure, more, u64_at, Array.getElem?_eq_getElem atI]
      exact next
    · have equal := UInt64.le_antisymm before (UInt64.not_lt.mp more)
      subst i
      simp [pSteps, openP1, Id.run, pure]

theorem prefix_exact (n : Nat) (k : PResume) (words : Array UInt64) (stop : UInt64)
    (fits : stop.toNat ≤ words.size) (time : stop.toNat < n) :
    openP (pSteps n k) words stop = words.extract 0 stop.toNat := by
  have init := prefix_scan n k words 0 stop fits UInt64.zero_le time
  change pSteps n k 0 stop #[] words = _
  simpa using init

/-- Changes made to the machine word stream after the explicit slots.
The header length is saved before emitting the entry block. -/
inductive EmittedWords (header : Array UInt64) : Array UInt64 → Prop where
  | start : EmittedWords header header
  | append {m : Machine} (op a b c : UInt64) : EmittedWords header m.words →
      EmittedWords header («Machine::append» m op a b c).2.words
  | update {words : Array UInt64} (i value : UInt64) : i.toNat < headerWords →
      EmittedWords header words → EmittedWords header (set_u64 words i value).2
  | copy {words : Array UInt64} : words.size < UInt64.size →
      EmittedWords header words → EmittedWords header (copy_u64s words)
  | reset {m : Machine} {stop : UInt64} : stop.toNat = header.size →
      EmittedWords header m.words → EmittedWords header (reset_frame m stop).2.words
  | restart {words : Array UInt64} {stop : UInt64} (n : Nat) (k : PResume) :
      stop.toNat = header.size → stop.toNat < n → EmittedWords header words →
      EmittedWords header (openP (pSteps n k) words stop)

variable {header words : Array UInt64}

theorem slot_update (p : SlotPrefix header words) (i value : UInt64)
    (head : i.toNat < headerWords) : SlotPrefix header (set_u64 words i value).2 := by
  intro index first valid
  change (words.setIfInBounds i.toNat value)[index]? = _
  rw [Array.getElem?_setIfInBounds, ite_eq_right (by omega)]
  exact p index first valid

theorem slot_extract (p : SlotPrefix header words) (size : header.size ≤ words.size)
    (n : Nat) (bound : n = header.size) :
    header.size ≤ (words.extract 0 n).size ∧ SlotPrefix header (words.extract 0 n) := by
  constructor
  · rw [Array.size_extract]; omega
  intro i left right
  rw [Array.getElem?_extract, ite_eq_left (by omega), Nat.zero_add]
  exact p i left right

theorem slots_preserved (trace : EmittedWords header words) :
    header.size ≤ words.size ∧ SlotPrefix header words := by
  induction trace with
  | start => exact ⟨Nat.le_refl _, fun _ _ _ => rfl⟩
  | @append m op a b c _ ih =>
    change header.size ≤ ((((m.words.push op).push a).push b).push c).size ∧
      SlotPrefix header ((((m.words.push op).push a).push b).push c)
    constructor
    · simp only [Array.size_push]; omega
    intro j first valid
    simp only [Array.getElem?_push, Array.size_push]
    repeat' rw [ite_eq_right (by omega)]
    exact ih.2 j first valid
  | @update source i value head _ ih =>
    exact ⟨by change header.size ≤ (source.setIfInBounds i.toNat value).size
              rw [Array.size_setIfInBounds]; exact ih.1, slot_update ih.2 i value head⟩
  | copy fits _ ih => rw [copied _ fits]; exact ih
  | @reset m stop bound _ ih =>
    have saved := slot_extract ih.2 ih.1 stop.toNat bound
    change header.size ≤ ((m.words.extract 0 stop.toNat).setIfInBounds 1 _).size ∧ _
    rw [Array.size_setIfInBounds]
    exact ⟨saved.1, slot_update saved.2 1 (~~~0) (by decide)⟩
  | restart n k bound time _ ih =>
    rw [prefix_exact n k _ _ (by omega) time]
    exact slot_extract ih.2 ih.1 _ bound

def ProgramSlots (header : Array UInt64) (p : Program) : Prop :=
  SlotPrefix header p.words ∧ (p.has_fallback = true → SlotPrefix header p.fallback)

theorem single_slots (relocations : Bool) (fits : words.size < UInt64.size)
    (trace : EmittedWords header words) :
    ProgramSlots header (one_program words relocations) := by
  exact ⟨(slots_preserved (.copy fits trace)).2, by intro impossible; contradiction⟩

theorem choice_slots (m : Machine) (linear : Array UInt64)
    (linearRelocs relocs labeled : Bool)
    (first : EmittedWords header linear) (second : EmittedWords header m.words)
    (fits : linear.size < UInt64.size) (candidate : m.words.size < UInt64.size) :
    ProgramSlots header (choose_program m linear linearRelocs relocs labeled) := by
  have old := single_slots linearRelocs fits first
  simp only [choose_program, «$block_choose_program_0», «$block_choose_program_1»,
    «$block_choose_program_2», «$block_choose_program_3», «$block_choose_program_4»,
    «$block_choose_program_5», «$block_choose_program_6», Id.run, pure]
  split
  · split
    · exact ⟨(slots_preserved (.copy candidate second)).2, fun _ => (slots_preserved first).2⟩
    · exact old
  · exact old

theorem windows_slots (p : Program) (ok : ProgramSlots header p) :
    ProgramSlots header (windows_finish p) := by
  simp only [windows_finish, «$block_windows_finish_0», «$block_windows_finish_1»,
    «$block_windows_finish_2», «$block_windows_finish_3», «$block_windows_finish_5»,
    «$block_windows_finish_6», «$block_windows_finish_7», Id.run, pure]
  split
  · exact ok
  split
  · rename_i yes
    exact ⟨slot_update ok.1 _ _ (by decide), fun _ => slot_update (ok.2 yes) _ _ (by decide)⟩
  · exact ⟨slot_update ok.1 _ _ (by decide), ok.2⟩

/-- A successful program may retain a linear fallback. Windows marks
both argument-count words after selection. -/
inductive Images (header : Array UInt64) : Program → Prop where
  | single {words : Array UInt64} (relocations : Bool) : words.size < UInt64.size →
      EmittedWords header words → Images header (one_program words relocations)
  | choose {m : Machine} {linear : Array UInt64} (lr cr labeled : Bool) :
      EmittedWords header linear → EmittedWords header m.words →
      linear.size < UInt64.size → m.words.size < UInt64.size →
      Images header (choose_program m linear lr cr labeled)
  | windows {p : Program} : Images header p → Images header (windows_finish p)

theorem image_slots {p : Program} (images : Images header p)
    (selected : words = p.words ∨ p.has_fallback = true ∧ words = p.fallback) :
    SlotPrefix header words := by
  have both : ProgramSlots header p := by
    clear selected
    induction images with
    | single relocations fits trace => exact single_slots relocations fits trace
    | choose lr cr labeled first second fits candidate =>
      exact choice_slots _ _ lr cr labeled first second fits candidate
    | windows _ ih => exact windows_slots _ ih
  rcases selected with rfl | ⟨yes, rfl⟩
  · exact both.1
  · exact both.2 yes

theorem graph_images {b last : Resumption.Vesper.SessionBuilder} {budget : Nat}
    (growth : Resumption.Vesper.Session.SlotGrowth b budget last)
    (extra : Array SlotData) (n : Nat) (m image : Machine) (words : Array UInt64)
    (count extent : UInt64) (slots : Array FrameSlot)
    (room : last.raw.f.slots.size + extra.size < UInt64.size)
    (head : m.words.size = headerWords)
    (emitted : openM (mSteps n) (last.raw.f.slots.map descriptor ++ extra) m = some image)
    (p : Program) (images : Images image.words p)
    (selected : words = p.words ∨ p.has_fallback = true ∧ words = p.fallback)
    (fits : image.words.size ≤ UInt64.size)
    (enough : last.raw.f.slots.size + extra.size ≤ count.toNat)
    (layout : Layout words count slots extent) :
    ∃ types : Array Resumption.Vesper.Ty, types.size ≤ budget ∧
      last.raw.f.slots = b.raw.f.slots ++ types.map Resumption.Vesper.Session.localDescriptor ∧
      ∀ i ty, types[i]? = some ty → Placed slots extent (b.raw.f.slots.size+i) ty := by
  exact graph_placement growth extra n m image words count extent slots room head emitted
    (image_slots images selected) fits enough layout

open Resumption.Vesper.Scalar

/-- Each explicit slot descriptor is followed by any number of later
descriptors, then lowering selects either available word image. -/
def PhysicalSpill (data : Array Resumption.Vesper.SlotData) (index : Nat)
    (ty : Resumption.Vesper.Ty) : Prop :=
  ∀ (extra : Array SlotData) (n : Nat) (m image : Machine) (p : Program)
    (words : Array UInt64) (count extent : UInt64) (slots : Array FrameSlot),
    data.size + extra.size < UInt64.size → m.words.size = headerWords →
    openM (mSteps n) (data.map descriptor ++ extra) m = some image →
    image.words.size ≤ UInt64.size → Images image.words p →
    (words = p.words ∨ p.has_fallback = true ∧ words = p.fallback) →
    data.size + extra.size ≤ count.toNat → Layout words count slots extent →
    Placed slots extent index ty

theorem spill_images (b : Resumption.Vesper.SessionBuilder) (ty : Resumption.Vesper.Ty)
    (ready : Resumption.Vesper.«Builder::ok» b.raw = true)
    (space : b.raw.f.slots.size < Resumption.Vesper.invalid.toNat) :
    PhysicalSpill (b.raw.f.slots.push ⟨spillWidth ty, spillAlignShift⟩)
      b.raw.f.slots.size ty := by
  let pair := savedSlot b (spillWidth ty) spillAlignShift
  have alloc : Resumption.Vesper.create_stack_slot b (spillWidth ty) spillAlignShift = pair := by
    rw [slot_create, ready, ite_eq_left rfl]
  have fresh := spill_allocation b ty ready space
  rw [alloc] at fresh
  have index : pair.1.id.toNat = b.raw.f.slots.size := fresh.2.1
  intro extra n m image p words count extent slots room head emitted fits images selected enough layout
  rw [← index]
  exact spill_placement b ty ready space pair.1 pair.2 alloc extra n m image words
    count extent slots room head emitted (image_slots images selected) fits enough layout

end NativeFrames.Vesper

namespace Resumption.Vesper.Session
open Transfer ResumeEquations Scalar Temporaries

theorem local_frame (s : ParkSeeds) (seed : Scalar.Seeds) (body : Body) (b : SessionBuilder)
    (ty : Ty) (key : UInt64) (x : Value) (valid : key.toNat < body.addresses.size)
    (source : LocalName b.raw (var_at body.locals key).id x.id) (typed : ty.code ≠ invalid) :
    let ready := commitRaw b (afterUse b)
    SpillInput x (spillCost ready x) (x,ready) → ready.raw.f.slots.size < invalid.toNat →
    ∃ (state : SessionBuilder) (address : Var), address.id ≠ invalid ∧
      (spillAddress body key address).addresses[key.toNat]? = some address.id ∧
      NativeFrames.Vesper.PhysicalSpill state.raw.f.slots b.raw.f.slots.size (value_type ready x).1 ∧
      ∃ bound, ∀ k ≥ bound, «Body::spill$fuel» (m := Option) k body b ty key =
        some ((),spillAddress body key address,state) := by
  intro ready input room
  obtain ⟨state, address, fresh, stored, table, run⟩ :=
    local_spill_slots s seed body b ty key x valid source typed input room
  refine ⟨state, address, fresh, stored, ?_, run⟩
  rw [table]
  have keep : ready.raw.f.slots = b.raw.f.slots := ensured_slots b.raw
  have physical := NativeFrames.Vesper.spill_images ready (value_type ready x).1
    (no_error _ input.space.ready) room
  rw [keep] at physical
  exact physical

end Resumption.Vesper.Session
