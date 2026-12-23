import Std

/- Source environments are innermost first. The direct fiber ABI stores
   installations in the opposite order. Resolve a lexical site once,
   then carry the selected identity across a park and an unwind. -/
namespace Vesper.HandlerEvidence

structure Site where
  effect : Nat
  key : Nat
  label : Option Nat
  deriving DecidableEq

inductive Query where
  | effect (tag : Nat)
  | instanceKey (key : Nat)
  | labelled (label : Nat)

def provides (q : Query) (s : Site) : Bool :=
  match q with
  | .effect tag => s.effect == tag
  | .instanceKey key => s.key == key
  | .labelled l => s.label == some l

structure Slot where
  site : Site
  identity : Nat
  deriving DecidableEq

-- The static computation can inspect effect keys and labels, never the
-- fresh installation identities chosen at run time.
def depth (q : Query) : List Site → Option Nat
  | [] => none
  | site :: outer => if provides q site then some outer.length else depth q outer

def dispatch (q : Query) (env : List Slot) :=
  env.find? (fun slot => provides q slot.site)

def load (slots : List Slot) (offset : Option Nat) :=
  offset.bind fun i => slots[i]?

theorem depth_in_bounds (q : Query) (env : List Site) (i : Nat)
    (resolved : depth q env = some i) : i < env.length := by
  induction env with
  | nil => simp [depth] at resolved
  | cons site outer ih =>
    simp only [depth] at resolved
    split at resolved
    · simp_all
    · exact Nat.lt_succ_of_lt (ih resolved)

theorem lexical_load (q : Query) (env : List Slot) :
    load env.reverse (depth q (env.map Slot.site)) = dispatch q env := by
  induction env with
  | nil => rfl
  | cons slot outer ih =>
    simp only [List.map_cons, depth, List.reverse_cons, List.length_map,
      dispatch, List.find?_cons]
    cases hp : provides q slot.site with
    | true => simp [load]
    | false =>
      simp only [Bool.false_eq_true, ↓reduceIte]
      rw [← show load outer.reverse (depth q (outer.map Slot.site)) =
        outer.find? (fun s => provides q s.site) from ih]
      cases h : depth q (outer.map Slot.site) with
      | none => rfl
      | some i =>
        have bound := depth_in_bounds q _ i h
        simp only [List.length_map] at bound
        simp only [load, Option.bind_some]
        apply List.getElem?_append_left
        simpa using bound

-- A register and a frame offset live in distinct address spaces even
-- when they have the same numeric index.
inductive Location where
  | reg (index : Nat)
  | spill (offset : Nat)
  deriving DecidableEq

abbrev Bank := Location → Option Slot

def put (bank : Bank) (dst : Location) (value : Option Slot) : Bank :=
  fun atLoc => if atLoc = dst then value else bank atLoc

def save (bank : Bank) (reg offset : Nat) :=
  put bank (.spill offset) (bank (.reg reg))

def restore (bank : Bank) (reg offset : Nat) :=
  put bank (.reg reg) (bank (.spill offset))

def execute (bank : Bank) : List (Location × Option Slot) → Bank
  | [] => bank
  | (atLoc, value) :: rest => execute (put bank atLoc value) rest

theorem untouched (bank : Bank) (loc : Location) (writes : List (Location × Option Slot))
    (separate : loc ∉ writes.map Prod.fst) : execute bank writes loc = bank loc := by
  induction writes generalizing bank with
  | nil => rfl
  | cons w rest ih =>
    obtain ⟨dst, value⟩ := w
    simp only [List.map_cons, List.mem_cons, not_or] at separate
    rw [execute, ih _ separate.2]
    simp [put, separate.1]

theorem spill_round_trip (q : Query) (env : List Slot) (bank : Bank) (reg offset : Nat)
    (writes : List (Location × Option Slot))
    (disjoint : Location.spill offset ∉ writes.map Prod.fst) :
    let loaded := put bank (.reg reg) (load env.reverse (depth q (env.map Slot.site)))
    let after := execute (save loaded reg offset) writes
    restore after reg offset (.reg reg) = dispatch q env := by
  simp [restore, put, untouched _ _ _ disjoint, save, lexical_load]

-- Unwinding pops a suffix of the physical vector. Freshness prevents a
-- captured slot from being mistaken for the next handler at that depth.
def resume (vector : List Slot) (identity : Nat) :=
  vector.find? (fun s => s.identity == identity)

theorem unwound_rejected (inner outer : List Slot) (slot : Slot)
    (fresh : ((inner ++ outer).map Slot.identity).Nodup)
    (captured : slot ∈ inner) : resume outer.reverse slot.identity = none := by
  have disjoint := (List.nodup_append.mp (by simpa using fresh :
      (inner.map Slot.identity ++ outer.map Slot.identity).Nodup)).2.2
  have gone : slot.identity ∉ outer.map Slot.identity :=
    fun present => disjoint slot.identity (List.mem_map_of_mem captured) slot.identity present rfl
  simp [resume, List.find?_eq_none]
  grind

-- Entry adaptation checks a prefix. An extra enclosing installation
-- beyond the required depths is immaterial. The prototype uses direct
-- calls only for Clock and parks for all other effects.
structure Required where
  effect : Nat
  direct : Bool
  deriving DecidableEq

structure Installed where
  required : Required
  depth : Nat

def accepts : Nat → List Required → List Installed → Bool
  | _, [], _ => true
  | _, _ :: _, [] => false
  | d, r :: rs, s :: ss =>
    decide (r = s.required) && decide (d = s.depth) && accepts (d + 1) rs ss

theorem checked_slot (base : Nat) (rs : List Required) (ss : List Installed)
    (ok : accepts base rs ss = true) (i : Nat) (r : Required) (atDepth : rs[i]? = some r) :
    ∃ s, ss[i]? = some s ∧ r = s.required ∧ s.depth = base + i := by
  induction rs generalizing base ss i with
  | nil => simp at atDepth
  | cons req rest ih =>
    cases ss with
    | nil => simp [accepts] at ok
    | cons slot tail =>
      simp only [accepts, Bool.and_eq_true, decide_eq_true_eq] at ok
      cases i with
      | zero =>
        simp only [List.getElem?_cons_zero, Option.some.injEq] at atDepth
        exact ⟨slot, rfl, atDepth ▸ ok.1.1, ok.1.2.symm⟩
      | succ i =>
        obtain ⟨s, h, eq, depth⟩ := ih (base + 1) tail ok.2 i atDepth
        exact ⟨s, h, eq, by omega⟩

-- offsets::SLOT_SIZE and SLOT_STATE_PTR are statically checked against
-- the layout in packages/vesper-fiber-abi/src/fibers.ves.
def slotSize : Nat := 32
def stateOffset : Nat := 24
def wordSize : Nat := 8

theorem load_bounds (rs : List Required) (ss : List Installed)
    (ok : accepts 0 rs ss = true) (i : Nat) (r : Required) (atDepth : rs[i]? = some r)
    (lengthFits : ss.length < 2 ^ 32) :
    i * slotSize + stateOffset + wordSize ≤ ss.length * slotSize ∧
    i * slotSize + stateOffset + wordSize < 2 ^ 63 := by
  obtain ⟨s, atSlot, _, _⟩ := checked_slot _ _ _ ok i r atDepth
  have lt := (List.getElem?_eq_some_iff.mp atSlot).choose
  unfold slotSize stateOffset wordSize
  omega

-- Multi-target ABI, non-aliasing register/spill allocation, and
-- prologue-derived unwind soundness across arm64, sysvX64, and winX64.
inductive TargetABI where
  | arm64
  | sysvX64
  | winX64
  deriving DecidableEq

def calleeSaved : TargetABI → List Nat
  | .arm64 => [19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29]
  | .sysvX64 => [15, 14, 13, 12, 3, 5]
  | .winX64 => [15, 14, 13, 12, 6, 7, 3, 5]

def alignedSpill (addr : Nat) : Prop := addr % wordSize = 0

def locDisjoint : Location → Location → Prop
  | .reg r1, .reg r2 => r1 ≠ r2
  | .reg _, .spill _ => True
  | .spill _, .reg _ => True
  | .spill o1, .spill o2 => o1 + wordSize ≤ o2 ∨ o2 + wordSize ≤ o1

theorem locDisjoint_symm {a b : Location} (h : locDisjoint a b) : locDisjoint b a := by
  cases a <;> cases b
  · exact Ne.symm h
  · trivial
  · trivial
  · exact h.symm

theorem locDisjoint_ne {a b : Location} (h : locDisjoint a b) : a ≠ b := by
  cases a <;> cases b
  · intro eq
    exact h (Location.reg.inj eq)
  · intro eq
    cases eq
  · intro eq
    cases eq
  · intro eq
    have heq := Location.spill.inj eq
    subst heq
    unfold locDisjoint wordSize at h
    omega

theorem aligned_distinct_spills_disjoint {a b : Nat}
    (ha : alignedSpill a) (hb : alignedSpill b) (hne : a ≠ b) :
    a + wordSize ≤ b ∨ b + wordSize ≤ a := by
  unfold alignedSpill wordSize at ha hb
  unfold wordSize
  omega

structure AllocationEntry where
  query : Query
  location : Location

structure AllocationTable where
  target : TargetABI
  entries : List AllocationEntry

def NonAliasing (locs : List Location) : Prop :=
  locs.Pairwise locDisjoint

def inCalleeSavedOrSpill (t : TargetABI) : Location → Prop
  | .reg r => r ∈ calleeSaved t
  | .spill off => alignedSpill off

theorem nonAliasing_nodup {locs : List Location} (h : NonAliasing locs) : locs.Nodup := by
  induction h with
  | nil => exact List.nodup_nil
  | @cons a l hRel _ ih =>
    exact List.nodup_cons.mpr ⟨fun hMem => locDisjoint_ne (hRel a hMem) rfl, ih⟩

def loadTable (env : List Slot) (bank : Bank) : List AllocationEntry → Bank
  | [] => bank
  | e :: rest =>
      loadTable env (put bank e.location (load env.reverse (depth e.query (env.map Slot.site)))) rest

theorem loadTable_untouched (env : List Slot) (bank : Bank) (entries : List AllocationEntry)
    (loc : Location) (hNotMem : loc ∉ entries.map AllocationEntry.location) :
    loadTable env bank entries loc = bank loc := by
  induction entries generalizing bank with
  | nil => rfl
  | cons e rest ih =>
    simp only [List.map_cons, List.mem_cons, not_or] at hNotMem
    rw [loadTable, ih _ hNotMem.2]
    simp [put, hNotMem.1]

theorem loadTable_lookup (env : List Slot) (bank : Bank) (entries : List AllocationEntry)
    (hNodup : (entries.map AllocationEntry.location).Nodup)
    (e : AllocationEntry) (hMem : e ∈ entries) :
    loadTable env bank entries e.location = dispatch e.query env := by
  induction entries generalizing bank with
  | nil => cases hMem
  | cons hd tl ih =>
    simp only [List.map_cons, List.nodup_cons] at hNodup
    cases hMem with
    | head =>
      rw [loadTable, loadTable_untouched _ _ _ _ hNodup.1]
      simp [put, lexical_load]
    | tail _ hTail =>
      exact ih _ hNodup.2 hTail

theorem multi_slot_preservation (env : List Slot) (bank : Bank) (table : AllocationTable)
    (hNoAlias : NonAliasing (table.entries.map AllocationEntry.location))
    (writes : List (Location × Option Slot))
    (hDisjoint : ∀ e ∈ table.entries, e.location ∉ writes.map Prod.fst) :
    ∀ e ∈ table.entries,
      execute (loadTable env bank table.entries) writes e.location = dispatch e.query env := by
  intro e hMem
  rw [untouched _ _ _ (hDisjoint e hMem)]
  exact loadTable_lookup env bank table.entries (nonAliasing_nodup hNoAlias) e hMem

def saveMany (bank : Bank) : List (Nat × Nat) → Bank
  | [] => bank
  | (reg, offset) :: rest => saveMany (save bank reg offset) rest

def restoreMany (bank : Bank) : List (Nat × Nat) → Bank
  | [] => bank
  | (reg, offset) :: rest => restoreMany (restore bank reg offset) rest

theorem saveMany_reg_unchanged (bank : Bank) (pairs : List (Nat × Nat)) (r : Nat) :
    saveMany bank pairs (.reg r) = bank (.reg r) := by
  induction pairs generalizing bank with
  | nil => rfl
  | cons p rest ih =>
    obtain ⟨reg, offset⟩ := p
    rw [saveMany, ih]
    simp [save, put]

theorem saveMany_spill_untouched (bank : Bank) (pairs : List (Nat × Nat)) (off : Nat)
    (hNotMem : off ∉ pairs.map Prod.snd) :
    saveMany bank pairs (.spill off) = bank (.spill off) := by
  induction pairs generalizing bank with
  | nil => rfl
  | cons p rest ih =>
    obtain ⟨reg, offset⟩ := p
    simp only [List.map_cons, List.mem_cons, not_or] at hNotMem
    rw [saveMany, ih _ hNotMem.2]
    simp [save, put, hNotMem.1]

theorem saveMany_spill_lookup (bank : Bank) (pairs : List (Nat × Nat))
    (hSpills : (pairs.map Prod.snd).Nodup) (p : Nat × Nat) (hMem : p ∈ pairs) :
    saveMany bank pairs (.spill p.2) = bank (.reg p.1) := by
  induction pairs generalizing bank with
  | nil => cases hMem
  | cons hd tl ih =>
    obtain ⟨reg, offset⟩ := hd
    simp only [List.map_cons, List.nodup_cons] at hSpills
    cases hMem with
    | head =>
      rw [saveMany, saveMany_spill_untouched _ _ _ hSpills.1]
      simp [save, put]
    | tail _ hTail =>
      rw [saveMany, ih _ hSpills.2 hTail]
      simp [save, put]

theorem restoreMany_spill_unchanged (bank : Bank) (pairs : List (Nat × Nat)) (off : Nat) :
    restoreMany bank pairs (.spill off) = bank (.spill off) := by
  induction pairs generalizing bank with
  | nil => rfl
  | cons p rest ih =>
    obtain ⟨reg, offset⟩ := p
    rw [restoreMany, ih]
    simp [restore, put]

theorem restoreMany_reg_untouched (bank : Bank) (pairs : List (Nat × Nat)) (r : Nat)
    (hNotMem : r ∉ pairs.map Prod.fst) :
    restoreMany bank pairs (.reg r) = bank (.reg r) := by
  induction pairs generalizing bank with
  | nil => rfl
  | cons p rest ih =>
    obtain ⟨reg, offset⟩ := p
    simp only [List.map_cons, List.mem_cons, not_or] at hNotMem
    rw [restoreMany, ih _ hNotMem.2]
    simp [restore, put, hNotMem.1]

theorem restoreMany_reg_lookup (bank : Bank) (pairs : List (Nat × Nat))
    (hRegs : (pairs.map Prod.fst).Nodup) (p : Nat × Nat) (hMem : p ∈ pairs) :
    restoreMany bank pairs (.reg p.1) = bank (.spill p.2) := by
  induction pairs generalizing bank with
  | nil => cases hMem
  | cons hd tl ih =>
    obtain ⟨reg, offset⟩ := hd
    simp only [List.map_cons, List.nodup_cons] at hRegs
    cases hMem with
    | head =>
      rw [restoreMany, restoreMany_reg_untouched _ _ _ hRegs.1]
      simp [restore, put]
    | tail _ hTail =>
      rw [restoreMany, ih _ hRegs.2 hTail]
      simp [restore, put]

theorem spill_restore_multi (bank : Bank) (pairs : List (Nat × Nat))
    (hRegs : (pairs.map Prod.fst).Nodup)
    (hSpills : (pairs.map Prod.snd).Nodup)
    (writes : List (Location × Option Slot))
    (hDisjoint : ∀ p ∈ pairs, Location.spill p.2 ∉ writes.map Prod.fst) :
    ∀ p ∈ pairs,
      restoreMany (execute (saveMany bank pairs) writes) pairs (.reg p.1) = bank (.reg p.1) := by
  intro p hMem
  rw [restoreMany_reg_lookup _ pairs hRegs p hMem]
  rw [untouched _ _ _ (hDisjoint p hMem)]
  exact saveMany_spill_lookup bank pairs hSpills p hMem

structure SavedRegEntry where
  reg : Nat
  cfaOffset : Nat
  deriving DecidableEq

structure FrameDescriptor where
  target : TargetABI
  frameSize : Nat
  saved : List SavedRegEntry

def ValidFrameDescriptor (fd : FrameDescriptor) : Prop :=
  fd.frameSize > 0 ∧
  fd.frameSize % 16 = 0 ∧
  (∀ e ∈ fd.saved,
    e.reg ∈ calleeSaved fd.target ∧
    wordSize ≤ e.cfaOffset ∧
    e.cfaOffset ≤ fd.frameSize ∧
    e.cfaOffset % wordSize = 0) ∧
  (fd.saved.map SavedRegEntry.reg).Nodup ∧
  (fd.saved.map SavedRegEntry.cfaOffset).Nodup

theorem map_nodup_ne {α β : Type} {f : α → β} {l : List α}
    (hNodup : (l.map f).Nodup) {x y : α} (hx : x ∈ l) (hy : y ∈ l) (hne : x ≠ y) :
    f x ≠ f y := by
  induction l with
  | nil => cases hx
  | cons a tl ih =>
    simp only [List.map_cons, List.nodup_cons] at hNodup
    cases hx with
    | head =>
      cases hy with
      | head => exact absurd rfl hne
      | tail _ hyTail =>
        intro eq
        exact hNodup.1 (eq ▸ List.mem_map_of_mem hyTail)
    | tail _ hxTail =>
      cases hy with
      | head =>
        intro eq
        exact hNodup.1 (eq.symm ▸ List.mem_map_of_mem hxTail)
      | tail _ hyTail =>
        exact ih hNodup.2 hxTail hyTail

theorem valid_frame_save_slots_disjoint (fd : FrameDescriptor) (cfa : Nat)
    (hValid : ValidFrameDescriptor fd) (hRoom : fd.frameSize ≤ cfa)
    {e1 e2 : SavedRegEntry} (h1 : e1 ∈ fd.saved) (h2 : e2 ∈ fd.saved) (hne : e1 ≠ e2) :
    (cfa - e1.cfaOffset) + wordSize ≤ cfa - e2.cfaOffset ∨
    (cfa - e2.cfaOffset) + wordSize ≤ cfa - e1.cfaOffset := by
  obtain ⟨_, _, hEntries, _, hOffNodup⟩ := hValid
  have h1Prop := hEntries e1 h1
  have h2Prop := hEntries e2 h2
  have hOffNe : e1.cfaOffset ≠ e2.cfaOffset := map_nodup_ne hOffNodup h1 h2 hne
  unfold wordSize at h1Prop h2Prop ⊢
  omega

def prologueSave (cfa : Nat) (callerRegs : Nat → UInt64) (mem : Nat → UInt64) :
    List SavedRegEntry → (Nat → UInt64)
  | [] => mem
  | e :: rest =>
      let mem' := fun addr => if addr = cfa - e.cfaOffset then callerRegs e.reg else mem addr
      prologueSave cfa callerRegs mem' rest

theorem prologueSave_untouched (cfa : Nat) (callerRegs : Nat → UInt64) (mem : Nat → UInt64)
    (entries : List SavedRegEntry) (addr : Nat)
    (hNot : ∀ e ∈ entries, addr ≠ cfa - e.cfaOffset) :
    prologueSave cfa callerRegs mem entries addr = mem addr := by
  induction entries generalizing mem with
  | nil => rfl
  | cons e rest ih =>
    have hHead : addr ≠ cfa - e.cfaOffset := hNot e List.mem_cons_self
    have hTail : ∀ e' ∈ rest, addr ≠ cfa - e'.cfaOffset :=
      fun e' hm => hNot e' (List.mem_cons_of_mem e hm)
    rw [prologueSave, ih _ hTail]
    simp [hHead]

theorem prologueSave_lookup (cfa : Nat) (callerRegs : Nat → UInt64) (mem : Nat → UInt64)
    (entries : List SavedRegEntry) (hRoom : ∀ e ∈ entries, e.cfaOffset ≤ cfa)
    (hOffNodup : (entries.map SavedRegEntry.cfaOffset).Nodup)
    (e : SavedRegEntry) (hMem : e ∈ entries) :
    prologueSave cfa callerRegs mem entries (cfa - e.cfaOffset) = callerRegs e.reg := by
  induction entries generalizing mem with
  | nil => cases hMem
  | cons hd tl ih =>
    simp only [List.map_cons, List.nodup_cons] at hOffNodup
    have hHeadRoom : hd.cfaOffset ≤ cfa := hRoom hd List.mem_cons_self
    have hTailRoom : ∀ e' ∈ tl, e'.cfaOffset ≤ cfa :=
      fun e' hm => hRoom e' (List.mem_cons_of_mem hd hm)
    cases hMem with
    | head =>
      rw [prologueSave, prologueSave_untouched]
      · simp
      · intro e' hm eq
        have hRoom' := hTailRoom e' hm
        have hOffEq : e.cfaOffset = e'.cfaOffset := by omega
        exact hOffNodup.1 (hOffEq ▸ List.mem_map_of_mem hm)
    | tail _ hTail =>
      exact ih _ hTailRoom hOffNodup.2 hTail

def unwindReg (cfa : Nat) (fd : FrameDescriptor)
    (calleeRegs : Nat → UInt64) (mem : Nat → UInt64) (reg : Nat) : UInt64 :=
  match fd.saved.find? (fun e => e.reg == reg) with
  | some e => mem (cfa - e.cfaOffset)
  | none => calleeRegs reg

theorem prologue_save_unwind_roundtrip (fd : FrameDescriptor) (cfa : Nat)
    (hValid : ValidFrameDescriptor fd) (hRoom : fd.frameSize ≤ cfa)
    (callerRegs calleeRegs : Nat → UInt64) (mem : Nat → UInt64)
    (hPreserved : ∀ r ∈ calleeSaved fd.target,
      r ∉ fd.saved.map SavedRegEntry.reg → calleeRegs r = callerRegs r) :
    ∀ r ∈ calleeSaved fd.target,
      unwindReg cfa fd calleeRegs (prologueSave cfa callerRegs mem fd.saved) r = callerRegs r := by
  intro r hr
  obtain ⟨_, _, hEntries, _, hOffNodup⟩ := hValid
  have hEntryRoom : ∀ e ∈ fd.saved, e.cfaOffset ≤ cfa := by
    intro e he
    have := (hEntries e he).2.2.1
    omega
  unfold unwindReg
  cases hFind : fd.saved.find? (fun e => e.reg == r) with
  | some e =>
    have hMem : e ∈ fd.saved := List.mem_of_find?_eq_some hFind
    have hEq : e.reg = r := by
      have hb := List.find?_some hFind
      exact beq_iff_eq.mp hb
    dsimp only []
    rw [prologueSave_lookup cfa callerRegs mem fd.saved hEntryRoom hOffNodup e hMem, hEq]
  | none =>
    have hNotMem : r ∉ fd.saved.map SavedRegEntry.reg := by
      intro hm
      obtain ⟨e, he, hreg⟩ := List.mem_map.mp hm
      have hNone := List.find?_eq_none.mp hFind e he
      simp [hreg] at hNone
    exact hPreserved r hr hNotMem

def unwindChain (mem : Nat → UInt64) :
    List (Nat × FrameDescriptor) → (Nat → UInt64) → (Nat → UInt64)
  | [], regs => regs
  | (cfa, fd) :: rest, regs => unwindChain mem rest (unwindReg cfa fd regs mem)

def FrameChainValid (target : TargetABI) (mem : Nat → UInt64) :
    List (Nat × FrameDescriptor) → (Nat → UInt64) → (Nat → UInt64) → Prop
  | [], innerRegs, outerRegs =>
      ∀ r ∈ calleeSaved target, innerRegs r = outerRegs r
  | (cfa, fd) :: rest, innerRegs, outerRegs =>
      ∃ midRegs,
        fd.target = target ∧
        ValidFrameDescriptor fd ∧
        fd.frameSize ≤ cfa ∧
        (∀ e ∈ fd.saved, mem (cfa - e.cfaOffset) = midRegs e.reg) ∧
        (∀ r ∈ calleeSaved target,
          r ∉ fd.saved.map SavedRegEntry.reg → innerRegs r = midRegs r) ∧
        FrameChainValid target mem rest midRegs outerRegs

theorem multi_frame_unwind_sound (target : TargetABI) (mem : Nat → UInt64)
    (frames : List (Nat × FrameDescriptor)) (innerRegs outerRegs : Nat → UInt64)
    (hChain : FrameChainValid target mem frames innerRegs outerRegs) :
    ∀ r ∈ calleeSaved target, unwindChain mem frames innerRegs r = outerRegs r := by
  induction frames generalizing innerRegs with
  | nil =>
    intro r hr
    exact hChain r hr
  | cons frame rest ih =>
    obtain ⟨cfa, fd⟩ := frame
    obtain ⟨midRegs, hTarget, _, _, hSavedMem, hUnsaved, hRest⟩ := hChain
    have hStep : ∀ r ∈ calleeSaved target, unwindReg cfa fd innerRegs mem r = midRegs r := by
      intro r hr
      unfold unwindReg
      cases hFind : fd.saved.find? (fun e => e.reg == r) with
      | some e =>
        have hMem := List.mem_of_find?_eq_some hFind
        have hEq : e.reg = r := by
          have hb := List.find?_some hFind
          exact beq_iff_eq.mp hb
        dsimp only []
        rw [hSavedMem e hMem, hEq]
      | none =>
        have hNotMem : r ∉ fd.saved.map SavedRegEntry.reg := by
          intro hm
          obtain ⟨e, he, hreg⟩ := List.mem_map.mp hm
          have hNone := List.find?_eq_none.mp hFind e he
          simp [hreg] at hNone
        exact hUnsaved r hr hNotMem
    have hChainStep : FrameChainValid target mem rest (unwindReg cfa fd innerRegs mem) outerRegs := by
      clear ih
      cases rest with
      | nil =>
        intro r hr
        rw [hStep r hr]
        exact hRest r hr
      | cons next tail =>
        obtain ⟨cfa', fd'⟩ := next
        obtain ⟨mid', ht', hv', hr', hm', hu', htail⟩ := hRest
        exact ⟨mid', ht', hv', hr', hm', fun r hr hnm => (hStep r hr).trans (hu' r hr hnm), htail⟩
    exact ih (unwindReg cfa fd innerRegs mem) hChainStep

/-- Every non-aliasing pair of distinct aligned spill slots in an allocation table
is strictly byte-disjoint (no partial-word aliasing). -/
theorem table_spills_disjoint (table : AllocationTable)
    (hNoAlias : NonAliasing (table.entries.map AllocationEntry.location))
    (hPlaced : ∀ e ∈ table.entries, inCalleeSavedOrSpill table.target e.location)
    {e1 e2 : AllocationEntry} (h1 : e1 ∈ table.entries) (h2 : e2 ∈ table.entries)
    {o1 o2 : Nat} (hl1 : e1.location = .spill o1) (hl2 : e2.location = .spill o2)
    (hne : e1 ≠ e2) :
    o1 + wordSize ≤ o2 ∨ o2 + wordSize ≤ o1 := by
  have ha : alignedSpill o1 := by
    have := hPlaced e1 h1
    simpa [inCalleeSavedOrSpill, hl1] using this
  have hb : alignedSpill o2 := by
    have := hPlaced e2 h2
    simpa [inCalleeSavedOrSpill, hl2] using this
  have hLocNe : e1.location ≠ e2.location :=
    map_nodup_ne (nonAliasing_nodup hNoAlias) h1 h2 hne
  have hOffNe : o1 ≠ o2 := by
    intro eq
    exact hLocNe (by rw [hl1, hl2, eq])
  exact aligned_distinct_spills_disjoint ha hb hOffNe

end Vesper.HandlerEvidence

#print axioms Vesper.HandlerEvidence.locDisjoint_symm
#print axioms Vesper.HandlerEvidence.aligned_distinct_spills_disjoint
#print axioms Vesper.HandlerEvidence.multi_slot_preservation
#print axioms Vesper.HandlerEvidence.spill_restore_multi
#print axioms Vesper.HandlerEvidence.valid_frame_save_slots_disjoint
#print axioms Vesper.HandlerEvidence.prologue_save_unwind_roundtrip
#print axioms Vesper.HandlerEvidence.multi_frame_unwind_sound

