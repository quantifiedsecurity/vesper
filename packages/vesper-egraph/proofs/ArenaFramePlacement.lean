namespace NativeFrames.Vesper
open FrameBlocks

abbrev stackAlign : UInt64 := 16
abbrev returnBytes : UInt64 := 8
abbrev slotOpcode : UInt64 := 30
abbrev armLimit : UInt64 := 262144
abbrev displacementLimit : Nat := UInt32.size

/-- The backend mask rounds up without wrapping. Division by the
alignment removes exactly the low bits cleared by the mask. -/
theorem aligned_offset (used a : UInt64) (nz : a ≠ 0) (mask : a &&& (a - 1) = 0)
    (safe : used.toNat + a.toNat ≤ UInt64.size) :
    used ≤ align_up used a ∧ (align_up used a).toNat ≤ used.toNat + a.toNat - 1 ∧
    (align_up used a).toNat % a.toNat = 0 := by
  have zero : (0 : UInt64).toNat = 0 := rfl
  have one : (1 : UInt64).toNat = 1 := rfl
  have size : UInt64.size = 2^64 := rfl
  have ne : a.toNat ≠ (0 : UInt64).toNat := fun h => nz (UInt64.toNat_inj.mp h)
  have pos : 0 < a.toNat := by omega
  have pred := UInt64.toNat_sub_of_le a 1 (by rw [UInt64.le_iff_toNat_le]; omega)
  have low := congrArg UInt64.toNat mask
  rw [UInt64.toNat_and, pred] at low
  obtain ⟨k, hk⟩ := (Nat.and_sub_one_eq_zero_iff_isPowerOfTwo (by omega : a.toNat ≠ 0)).mp low
  have small : k ≤ 64 := by
    by_cases h : k ≤ 64
    · exact h
    have := a.toNat_lt
    have bad := Nat.pow_le_pow_right (by decide : 0 < 2) (by omega : 64 ≤ k)
    omega
  have power : UInt64.size = 2 ^ (64 - k) * a.toNat := by
    rw [hk, ← Nat.pow_add, Nat.sub_add_cancel small]
  let x := used + (a - 1)
  have add : x.toNat = used.toNat + a.toNat - 1 := by
    unfold x
    rw [UInt64.toNat_add, pred, Nat.mod_eq_of_lt (by omega)]
    omega
  have neq : (~~~(a - 1)).toNat / a.toNat = 2 ^ (64 - k) - 1 := by
    rw [UInt64.toNat_not, pred]
    have h : UInt64.size - 1 - (a.toNat - (1 : UInt64).toNat) =
        (2 ^ (64 - k) - 1) * a.toNat := by
      rw [Nat.sub_mul, Nat.one_mul]
      omega
    rw [h, Nat.mul_div_cancel _ pos]
  have div : (align_up used a).toNat / a.toNat = x.toNat / a.toNat := by
    change (x &&& ~~~(a - 1)).toNat / _ = _
    rw [UInt64.toNat_and, hk, Nat.and_div_two_pow, ← hk, neq]
    apply Nat.and_two_pow_sub_one_of_lt_two_pow
    rw [Nat.div_lt_iff_lt_mul pos, ← power]
    exact x.toNat_lt
  have rem : (align_up used a).toNat % a.toNat = 0 := by
    rw [hk, ← Nat.and_two_pow_sub_one_eq_mod, ← hk]
    change (x &&& ~~~(a - 1)).toNat &&& (a.toNat - 1) = _
    rw [show a.toNat - 1 = (a - 1).toNat from pred.symm,
      ← UInt64.toNat_and, UInt64.and_assoc, UInt64.and_comm _ (a - 1),
      UInt64.and_not_self, UInt64.and_zero]
    rfl
  have lhs := Nat.mod_add_div (align_up used a).toNat a.toNat
  rw [rem, div] at lhs
  have rhs := Nat.mod_add_div x.toNat a.toNat
  have := Nat.mod_lt x.toNat pos
  rw [UInt64.le_iff_toNat_le]
  omega

/-- Every slot matches its machine record and starts after every
earlier slot. Empty slots are allowed. -/
def Packed (words : Array UInt64) (slots : Array FrameSlot) (extent : UInt64) : Prop :=
  ∀ (i : Nat) (s : FrameSlot), slots[i]? = some s →
    let recd := read_record words i.toUInt64
    recd.op = slotOpcode ∧ s.size = recd.left ∧ recd.right ≠ 0 ∧
    s.offset.toNat % recd.right.toNat = 0 ∧
    s.offset.toNat + s.size.toNat ≤ extent.toNat ∧
    ∀ j < i, ∀ earlier, slots[j]? = some earlier →
      earlier.offset.toNat + earlier.size.toNat ≤ s.offset.toNat

variable {words : Array UInt64} {slots : Array FrameSlot}
  {i count used limit : UInt64}

theorem Packed.extend (packed : Packed words slots used)
    {size : UInt64} (fit : used.toNat ≤ size.toNat) : Packed words slots size := by
  intro index slot atSlot
  obtain ⟨op, width, nz, aligned, room, prior⟩ := packed index slot atSlot
  exact ⟨op, width, nz, aligned, Nat.le_trans room fit, prior⟩

theorem slot_alignment_valid (size a : UInt64) (nz : a ≠ 0)
    (small : ¬stackAlign < a) (mask : a &&& (a - 1) = 0) :
    let effective := slot_alignment size a
    effective ≠ 0 ∧ ¬stackAlign < effective ∧ effective &&& (effective - 1) = 0 ∧
      a.toNat ∣ effective.toNat := by
  dsimp only
  by_cases h1 : (16 : UInt64) ≤ size
  · by_cases h2 : a < 16
    · have eq : slot_alignment size a = 16 := by
        simp [slot_alignment, Id.run, pure, h1, h2]
      rw [eq]
      refine ⟨by decide, by decide, by decide, ?_⟩
      have zero : (0 : UInt64).toNat = 0 := rfl
      have one : (1 : UInt64).toNat = 1 := rfl
      have cap := UInt64.le_iff_toNat_le.mp (UInt64.not_lt.mp small)
      simp [stackAlign] at cap
      have ne : a.toNat ≠ (0 : UInt64).toNat := fun h => nz (UInt64.toNat_inj.mp h)
      have pred := UInt64.toNat_sub_of_le a 1 (by rw [UInt64.le_iff_toNat_le]; omega)
      have low := congrArg UInt64.toNat mask
      rw [UInt64.toNat_and, pred] at low
      obtain ⟨k, hk⟩ := (Nat.and_sub_one_eq_zero_iff_isPowerOfTwo (by omega : a.toNat ≠ 0)).mp low
      have kbound : k ≤ 4 := by
        by_cases h : k ≤ 4
        · exact h
        have := Nat.pow_le_pow_right (by decide : 0 < 2) (by omega : 5 ≤ k)
        omega
      rw [hk]
      exact Nat.pow_dvd_pow 2 kbound
    · have eq : slot_alignment size a = a := by
        simp [slot_alignment, Id.run, pure, h1, h2]
      rw [eq]
      exact ⟨nz, small, mask, Nat.dvd_refl _⟩
  · have eq : slot_alignment size a = a := by
      simp [slot_alignment, Id.run, pure, h1]
    rw [eq]
    exact ⟨nz, small, mask, Nat.dvd_refl _⟩

theorem Packed.push (packed : Packed words slots used)
    (bound : limit.toNat ≤ displacementLimit) (within : used ≤ limit)
    (cursor : slots.size = i.toNat)
    (op : (read_record words i).op = slotOpcode)
    (nz : (read_record words i).right ≠ 0)
    (small : ¬stackAlign < (read_record words i).right)
    (mask : (read_record words i).right &&& ((read_record words i).right - 1) = 0)
    (width : ¬limit < (read_record words i).left) :
    let recd := read_record words i
    let offset := align_up used (slot_alignment recd.left recd.right)
    Packed words (slots.push ⟨offset, recd.left⟩) (offset + recd.left) := by
  dsimp only
  obtain ⟨enz, esmall, emask, edvd⟩ :=
    slot_alignment_valid (read_record words i).left (read_record words i).right nz small mask
  have cap := UInt64.le_iff_toNat_le.mp (UInt64.not_lt.mp esmall)
  simp [stackAlign] at cap
  have w := UInt64.le_iff_toNat_le.mp (UInt64.not_lt.mp width)
  have u := UInt64.le_iff_toNat_le.mp within
  have size : UInt64.size = 2^64 := rfl
  unfold displacementLimit UInt32.size at bound
  obtain ⟨before, after, aligned⟩ := aligned_offset used _ enz emask (by omega)
  have aligned_declared :
      (align_up used (slot_alignment (read_record words i).left (read_record words i).right)).toNat %
        (read_record words i).right.toNat = 0 :=
    Nat.dvd_iff_mod_eq_zero.mp (Nat.dvd_trans edvd (Nat.dvd_iff_mod_eq_zero.mpr aligned))
  rw [UInt64.le_iff_toNat_le] at before
  have bytes := UInt64.toNat_add (align_up used (slot_alignment (read_record words i).left (read_record words i).right)) (read_record words i).left
  rw [Nat.mod_eq_of_lt (by omega)] at bytes
  intro k slot found
  rw [Array.getElem?_push] at found
  split at found
  · rename_i last
    subst k
    cases found
    dsimp only
    simp only [cursor, Nat.toUInt64, UInt64.ofNat_toNat]
    refine ⟨op, trivial, nz, aligned_declared, Nat.le_of_eq bytes.symm, ?_⟩
    intro j hj t atT
    rw [Array.getElem?_push, ite_eq_right (by omega)] at atT
    exact Nat.le_trans (packed j t atT).2.2.2.2.1 before
  · have inRange := Array.getElem?_eq_some_iff.mp found |>.choose
    obtain ⟨tag, len, positive, ok, fits, prior⟩ := packed k slot found
    refine ⟨tag, len, positive, ok, by omega, ?_⟩
    intro j hj t atT
    rw [Array.getElem?_push, ite_eq_right (Nat.ne_of_lt (Nat.lt_trans hj inRange))] at atT
    exact prior j hj t atT

abbrev XResume := UInt64 → UInt64 → Array FrameSlot → UInt64 → UInt64 → Array UInt64 → Option FrameLayout
abbrev AResume := UInt64 → UInt64 → Array FrameSlot → UInt64 → Array UInt64 → Option ArmLayout

-- Cut the extracted loops at the back edge. Running out of steps can
-- never supply a successful layout.
def xSteps : Nat → XResume
  | 0 => fun _ _ _ _ _ _ => none
  | n + 1 => openX1 (xSteps n)

def aSteps : Nat → AResume
  | 0 => fun _ _ _ _ _ => none
  | n + 1 => openA1 (aSteps n)

def Complete (words : Array UInt64) (slots : Array FrameSlot) (count : UInt64) : Prop :=
  slots.size = count.toNat ∨
    (slots.size < count.toNat ∧ (read_record words slots.size.toUInt64).op ≠ slotOpcode)

theorem next_index (i count : UInt64) (next : i < count) :
    (i + 1).toNat = i.toNat + 1 ∧ i + 1 ≤ count := by
  have room := count.toNat_lt
  rw [UInt64.lt_iff_toNat_lt] at next
  rw [UInt64.le_iff_toNat_le, UInt64.toNat_add, show (1 : UInt64).toNat = 1 from rfl,
    Nat.mod_eq_of_lt (by omega)]
  omega

theorem x86_room (used : UInt64) (room : used.toNat ≤ displacementLimit) :
    used.toNat ≤ (aligned_frame_size used).toNat := by
  unfold displacementLimit UInt32.size at room
  have whole : UInt64.size = 2^64 := rfl
  have sum := UInt64.toNat_add used returnBytes
  rw [Nat.mod_eq_of_lt (by simp [returnBytes]; omega)] at sum
  have fit := (aligned_offset (used + returnBytes) stackAlign (by decide)
    (by decide) (by simp [stackAlign, returnBytes] at sum ⊢; omega)).1
  rw [UInt64.le_iff_toNat_le] at fit
  change used.toNat ≤ (align_up (used + returnBytes) stackAlign - returnBytes).toNat
  rw [UInt64.toNat_sub_of_le _ _ (by rw [UInt64.le_iff_toNat_le]; omega)]
  omega

variable {words : Array UInt64} {slots : Array FrameSlot}
  {i count used limit : UInt64}

theorem empty_packed (cursor : slots.size = i.toNat) (zero : UInt64.ofNat slots.size = 0) :
    Packed words slots 0 := by
  have empty : slots.size = 0 := by
    rw [cursor, UInt64.ofNat_toNat] at zero
    rw [cursor, zero]
    rfl
  intro j slot found
  have h := (Array.getElem?_eq_some_iff.mp found).choose
  omega

theorem stopped (cursor : slots.size = i.toNat) (next : i < count)
    (tag : ¬(read_record words i).op = slotOpcode) : Complete words slots count := by
  right
  rw [cursor]
  exact ⟨UInt64.lt_iff_toNat_lt.mp next, by simpa [Nat.toUInt64] using tag⟩

theorem exhausted (words : Array UInt64) (cursor : slots.size = i.toNat)
    (before : i ≤ count) (done : ¬i < count) : Complete words slots count :=
  .inl (cursor.trans (congrArg UInt64.toNat (UInt64.le_antisymm before (UInt64.not_lt.mp done))))

theorem x86_scan (n : Nat) (out : FrameLayout) (bound : limit.toNat ≤ displacementLimit)
    (cursor : slots.size = i.toNat) (before : i ≤ count) (within : used ≤ limit)
    (packed : Packed words slots used)
    (ok : xSteps n i count slots used limit words = some out) :
    Packed words out.slots out.size ∧ Complete words out.slots count ∧ out.size ≤ limit := by
  induction n generalizing i slots used with
  | zero => simp [xSteps] at ok
  | succ n ih =>
    simp [xSteps, openX1, Id.run, pure] at ok
    repeat' first | split at ok | contradiction
    · rename_i next op nz small mask width room
      exact ih (by rw [Array.size_push, cursor, (next_index i count next).1])
        (next_index i count next).2 (UInt64.not_lt.mp room)
        (packed.push bound within cursor op nz small mask width) ok
    · rename_i next tag zero
      cases ok
      exact ⟨empty_packed cursor zero, stopped cursor next tag, UInt64.zero_le⟩
    · rename_i next tag _ room
      cases ok
      exact ⟨packed.extend (x86_room used (Nat.le_trans (UInt64.le_iff_toNat_le.mp within) bound)),
        stopped cursor next tag, UInt64.not_lt.mp room⟩
    · rename_i done zero
      cases ok
      exact ⟨empty_packed cursor zero, exhausted words cursor before done, UInt64.zero_le⟩
    · rename_i done _ room
      cases ok
      exact ⟨packed.extend (x86_room used (Nat.le_trans (UInt64.le_iff_toNat_le.mp within) bound)),
        exhausted words cursor before done, UInt64.not_lt.mp room⟩

theorem arm_room (used : UInt64) (room : used ≤ armLimit) :
    used.toNat ≤ (align_up used stackAlign).toNat := by
  have cap := UInt64.le_iff_toNat_le.mp room
  simp [armLimit] at cap
  have whole : UInt64.size = 2^64 := rfl
  exact UInt64.le_iff_toNat_le.mp (aligned_offset used stackAlign (by decide)
    (by decide) (by simp [stackAlign]; omega)).1

theorem arm_scan (n : Nat) (out : ArmLayout) (cursor : slots.size = i.toNat)
    (before : i ≤ count) (within : used ≤ armLimit) (packed : Packed words slots used)
    (ok : aSteps n i count slots used words = some out) :
    Packed words out.slots out.size ∧ Complete words out.slots count := by
  induction n generalizing i slots used with
  | zero => simp [aSteps] at ok
  | succ n ih =>
    simp [aSteps, openA1, Id.run, pure] at ok
    repeat' first | split at ok | contradiction
    · rename_i next op nz small mask width _ room
      exact ih (by rw [Array.size_push, cursor, (next_index i count next).1])
        (next_index i count next).2 (UInt64.not_lt.mp room)
        (packed.push (by decide) within cursor op nz small mask width) ok
    · rename_i next tag
      cases ok
      exact ⟨packed.extend (arm_room used within), stopped cursor next tag⟩
    · rename_i done
      cases ok
      exact ⟨packed.extend (arm_room used within), exhausted words cursor before done⟩

theorem x86_frame (n : Nat) (out : FrameLayout) (bound : limit.toNat ≤ displacementLimit)
    (ok : openX (xSteps n) words count limit = some out) :
    Packed words out.slots out.size ∧ Complete words out.slots count ∧ out.size ≤ limit := by
  exact x86_scan (slots := #[]) (i := 0) (used := 0) n out bound rfl UInt64.zero_le
    UInt64.zero_le (by simp [Packed]) ok

theorem arm_frame (n : Nat) (out : ArmLayout)
    (ok : openA (aSteps n) words count = some out) :
    Packed words out.slots out.size ∧ Complete words out.slots count := by
  exact arm_scan (slots := #[]) (i := 0) (used := 0) n out rfl UInt64.zero_le
    UInt64.zero_le (by simp [Packed]) ok

abbrev MResume := UInt64 → UInt64 → Machine → Array SlotData → Option Machine

def mSteps : Nat → MResume
  | 0 => fun _ _ _ _ => none
  | n + 1 => openM1 (mSteps n)

abbrev headerWords : Nat := 2
abbrev recordWords : Nat := 4
abbrev opField : Nat := 0
abbrev leftField : Nat := 1
abbrev rightField : Nat := 2
abbrev extraField : Nat := 3

def start (j : Nat) := headerWords + j * recordWords

def Encoded (words : Array UInt64) (j : Nat) (d : SlotData) : Prop :=
  words[start j + opField]? = some slotOpcode ∧
  words[start j + leftField]? = some (w d.size) ∧
  words[start j + rightField]? = some (wrapping_shl_u64 1 d.align_shift) ∧
  words[start j + extraField]? = some 0

def Header (rows : Array SlotData) (words : Array UInt64) (k : Nat) : Prop :=
  words.size = start k ∧ ∀ j < k, ∀ d, rows[j]? = some d → Encoded words j d

def slotWords (words : Array UInt64) (d : SlotData) :=
  (((words.push slotOpcode).push (w d.size)).push (wrapping_shl_u64 1 d.align_shift)).push 0

theorem header_push {rows : Array SlotData} {words : Array UInt64} {k : Nat}
    (h : Header rows words k) (d : SlotData) (entry : rows[k]? = some d) :
    Header rows (slotWords words d) (k + 1) := by
  obtain ⟨len, prev⟩ := h
  simp only [start, headerWords, recordWords] at len
  constructor
  · simp only [slotWords, Array.size_push, start, headerWords, recordWords]
    omega
  intro j hj s atS
  by_cases last : j = k
  · subst j
    have := Option.some.inj (entry.symm.trans atS)
    subst s
    simp only [Encoded, slotWords, Array.getElem?_push, Array.size_push, start,
      headerWords, recordWords, opField, leftField, rightField, extraField, len]
    simp
    rw [ite_eq_right (by omega), ite_eq_right (by omega)]
  · have prior := prev j (by omega) s atS
    simp only [Encoded, slotWords, Array.getElem?_push, Array.size_push, start,
      headerWords, recordWords, opField, leftField, rightField, extraField, len] at prior ⊢
    repeat' rw [ite_eq_right (by omega)]
    exact prior

theorem header_scan (n : Nat) (rows : Array SlotData) (m out : Machine) (i stop : UInt64)
    (size : stop.toNat = rows.size) (before : i ≤ stop) (h : Header rows m.words i.toNat)
    (ok : mSteps n i stop m rows = some out) : Header rows out.words rows.size := by
  induction n generalizing m i with
  | zero => simp [mSteps] at ok
  | succ n ih =>
    simp [mSteps, openM1, Id.run, pure] at ok
    split at ok
    · rename_i next
      have inside : i.toNat < rows.size := size ▸ UInt64.lt_iff_toNat_lt.mp next
      rw [Array.getElem?_eq_getElem inside] at ok
      split at ok
      · contradiction
      refine ih _ _ (next_index i stop next).2 ?_ ok
      rw [(next_index i stop next).1]
      exact header_push h rows[i.toNat] (Array.getElem?_eq_getElem inside)
    · rename_i done
      cases ok
      rw [UInt64.le_antisymm before (UInt64.not_lt.mp done), size] at h
      exact h

theorem header_complete (n : Nat) (rows : Array SlotData) (m out : Machine)
    (size : rows.size < UInt64.size) (head : m.words.size = headerWords)
    (ok : openM (mSteps n) rows m = some out) : Header rows out.words rows.size := by
  refine header_scan n rows m out 0 rows.size.toUInt64 ?_ UInt64.zero_le ?_ ok
  · simp [Nat.toUInt64, UInt64.toNat_ofNat', Nat.mod_eq_of_lt size]
  · exact ⟨head, fun j hj => False.elim (Nat.not_lt_zero _ hj)⟩

/-- Later instructions can change the function header and extend the
word stream. Only the explicit slot records must be preserved. -/
def SlotPrefix (header words : Array UInt64) : Prop :=
  ∀ k, headerWords ≤ k → k < header.size → words[k]? = header[k]?

theorem header_record {rows : Array SlotData} {header words : Array UInt64}
    (h : Header rows header rows.size) (kept : SlotPrefix header words)
    (fits : header.size ≤ UInt64.size) (j : Nat) (d : SlotData) (atD : rows[j]? = some d) :
    read_record words j.toUInt64 = ⟨slotOpcode, w d.size, wrapping_shl_u64 1 d.align_shift, 0⟩ := by
  obtain ⟨length, data⟩ := h
  have inside := (Array.getElem?_eq_some_iff.mp atD).choose
  obtain ⟨op, left, right, extra⟩ := data j inside d atD
  simp only [start, headerWords, recordWords, opField, leftField, rightField,
    extraField, Nat.add_zero, UInt64.size] at length fits op left right extra
  unfold SlotPrefix headerWords at kept
  simp [read_record, word_at, Id.run, pure]
  repeat' rw [Nat.mod_eq_of_lt (by omega)]
  repeat' rw [kept _ (by omega) (by omega)]
  simp [op, left, right, extra]

theorem all_slots {rows : Array SlotData} {header words : Array UInt64}
    {count : UInt64} {slots : Array FrameSlot}
    (h : Header rows header rows.size) (kept : SlotPrefix header words)
    (fits : header.size ≤ UInt64.size) (enough : rows.size ≤ count.toNat)
    (complete : Complete words slots count) : rows.size ≤ slots.size := by
  rcases complete with done | ⟨_, stop⟩
  · omega
  by_cases early : slots.size < rows.size
  · have row := header_record h kept fits _ _ (Array.getElem?_eq_getElem early)
    exact False.elim (stop (congrArg Record.op row))
  omega

theorem frame_slot {rows : Array SlotData} {header words : Array UInt64}
    {count extent : UInt64} {slots : Array FrameSlot}
    (h : Header rows header rows.size) (kept : SlotPrefix header words)
    (fits : header.size ≤ UInt64.size) (enough : rows.size ≤ count.toNat)
    (complete : Complete words slots count) (packed : Packed words slots extent)
    (j : Nat) (d : SlotData) (atD : rows[j]? = some d) :
    ∃ s, slots[j]? = some s ∧ s.size = w d.size ∧
      s.offset.toNat % (wrapping_shl_u64 1 d.align_shift).toNat = 0 ∧
      s.offset.toNat + s.size.toNat ≤ extent.toNat ∧
      ∀ k < j, ∀ t, slots[k]? = some t → t.offset.toNat + t.size.toNat ≤ s.offset.toNat := by
  have inside := Nat.lt_of_lt_of_le (Array.getElem?_eq_some_iff.mp atD).choose
    (all_slots h kept fits enough complete)
  have atS := Array.getElem?_eq_getElem inside
  obtain ⟨_, size, _, aligned, bound, earlier⟩ := packed j _ atS
  rw [header_record h kept fits j d atD] at size aligned
  exact ⟨_, atS, size, aligned, bound, earlier⟩

open Resumption.Vesper.Scalar

def descriptor (d : Resumption.Vesper.SlotData) : SlotData :=
  ⟨d.size, d.align_shift⟩

def Placed (slots : Array FrameSlot) (extent : UInt64) (j : Nat) (ty : Resumption.Vesper.Ty) : Prop :=
  ∃ s, slots[j]? = some s ∧ s.size.toNat = (spillWidth ty).toNat ∧
    s.offset.toNat % spillWordBytes.toNat = 0 ∧ s.offset.toNat + s.size.toNat ≤ extent.toNat ∧
    (∀ k < j, ∀ t, slots[k]? = some t → t.offset.toNat + t.size.toNat ≤ s.offset.toNat) ∧
    ∀ base : UInt64, base.toNat + extent.toNat ≤ UInt64.size →
      base.toNat % spillWordBytes.toNat = 0 →
      (base + s.offset).toNat = base.toNat + s.offset.toNat ∧
      (base + s.offset).toNat % spillWordBytes.toNat = 0 ∧
      (base + s.offset).toNat + s.size.toNat ≤ base.toNat + extent.toNat

inductive Layout (words : Array UInt64) (count : UInt64) : Array FrameSlot → UInt64 → Prop where
  | x86 (n : Nat) (limit : UInt64) (out : FrameLayout)
      (bound : limit.toNat ≤ displacementLimit)
      (ok : openX (xSteps n) words count limit = some out) : Layout words count out.slots out.size
  | arm (n : Nat) (out : ArmLayout)
      (ok : openA (aSteps n) words count = some out) : Layout words count out.slots out.size

theorem native_frame {words : Array UInt64} {count extent : UInt64} {slots : Array FrameSlot}
    (layout : Layout words count slots extent) :
    Packed words slots extent ∧ Complete words slots count := by
  cases layout with
  | x86 n limit out bound ok =>
    have x := x86_frame n out bound ok
    exact ⟨x.1, x.2.1⟩
  | arm n out ok => exact arm_frame n out ok

theorem descriptor_placement {rows : Array SlotData} {header words : Array UInt64}
    {count extent : UInt64} {slots : Array FrameSlot} {j : Nat} {ty : Resumption.Vesper.Ty}
    (emittedRows : Header rows header rows.size) (kept : SlotPrefix header words)
    (fits : header.size ≤ UInt64.size) (enough : rows.size ≤ count.toNat)
    (layout : Layout words count slots extent)
    (row : rows[j]? = some (SlotData.mk (spillWidth ty) spillAlignShift)) :
    Placed slots extent j ty := by
  have frame := native_frame layout
  obtain ⟨s, atS, size, aligned, bound, earlier⟩ :=
    frame_slot emittedRows kept fits enough frame.2 frame.1 _ _ row
  have bytes : s.size.toNat = (spillWidth ty).toNat := by
    rw [size]
    unfold spillWidth
    split <;> rfl
  have live : 0 < s.size.toNat := by
    rw [bytes]
    unfold spillWidth
    split <;> decide
  have shift : (wrapping_shl_u64 1 spillAlignShift).toNat = spillWordBytes.toNat := by decide
  rw [shift] at aligned
  refine ⟨s, atS, bytes, aligned, bound, earlier, ?_⟩
  intro base cap baseAlign
  have whole : UInt64.size = 2^64 := rfl
  rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
  rw [Nat.add_mod, aligned, baseAlign]
  simp only [Nat.zero_add, Nat.zero_mod]
  exact ⟨trivial, trivial, by omega⟩

/-- Compose a fresh builder slot with the machine header and the
successful backend layout. Later slots may follow this one. -/
theorem spill_placement (b : Resumption.Vesper.SessionBuilder) (ty : Resumption.Vesper.Ty)
    (ready : Resumption.Vesper.«Builder::ok» b.raw = true)
    (space : b.raw.f.slots.size < Resumption.Vesper.invalid.toNat)
    (slot : Resumption.Vesper.Slot) (out : Resumption.Vesper.SessionBuilder)
    (alloc : Resumption.Vesper.create_stack_slot b (spillWidth ty) spillAlignShift = (slot, out))
    (extra : Array SlotData) (n : Nat) (m image : Machine) (words : Array UInt64)
    (count extent : UInt64) (slots : Array FrameSlot)
    (room : out.raw.f.slots.size + extra.size < UInt64.size)
    (head : m.words.size = headerWords)
    (emitted : openM (mSteps n) (out.raw.f.slots.map descriptor ++ extra) m = some image)
    (kept : SlotPrefix image.words words) (fits : image.words.size ≤ UInt64.size)
    (enough : out.raw.f.slots.size + extra.size ≤ count.toNat)
    (layout : Layout words count slots extent) :
    Placed slots extent slot.id.toNat ty := by
  have fresh := spill_allocation b ty ready space
  rw [alloc] at fresh
  obtain ⟨_, _, atD, _, _, _⟩ := fresh
  have emittedRows := header_complete n _ m image (by simpa using room) head emitted
  have row : (out.raw.f.slots.map descriptor ++ extra)[slot.id.toNat]? =
      some (SlotData.mk (spillWidth ty) spillAlignShift) := by
    rw [Array.getElem?_append_left (by rw [Array.size_map]; exact
      (Array.getElem?_eq_some_iff.mp atD).choose), Array.getElem?_map, atD]
    rfl
  exact descriptor_placement emittedRows kept fits (by simpa using enough) layout row

-- Every descriptor appended during graph_locals retains its index, even
-- when lowering emits further slots before serializing the machine header.
theorem graph_placement {b last : Resumption.Vesper.SessionBuilder} {budget : Nat}
    (growth : Resumption.Vesper.Session.SlotGrowth b budget last)
    (extra : Array SlotData) (n : Nat) (m image : Machine) (words : Array UInt64)
    (count extent : UInt64) (slots : Array FrameSlot)
    (room : last.raw.f.slots.size + extra.size < UInt64.size)
    (head : m.words.size = headerWords)
    (emitted : openM (mSteps n) (last.raw.f.slots.map descriptor ++ extra) m = some image)
    (kept : SlotPrefix image.words words) (fits : image.words.size ≤ UInt64.size)
    (enough : last.raw.f.slots.size + extra.size ≤ count.toNat)
    (layout : Layout words count slots extent) :
    ∃ types : Array Resumption.Vesper.Ty, types.size ≤ budget ∧
      last.raw.f.slots = b.raw.f.slots ++ types.map Resumption.Vesper.Session.localDescriptor ∧
      ∀ i ty, types[i]? = some ty → Placed slots extent (b.raw.f.slots.size+i) ty := by
  obtain ⟨types,bound,rows⟩ := growth
  refine ⟨types,bound,rows,?_⟩
  intro i ty atTy
  have header := header_complete n _ m image (by simpa using room) head emitted
  apply descriptor_placement header kept fits (by simpa using enough) layout
  have inside := (Array.getElem?_eq_some_iff.mp atTy).choose
  rw [Array.getElem?_append_left (by simp only [Array.size_map,rows,Array.size_append]; omega),
    Array.getElem?_map,rows,Array.getElem?_append_right (by omega),Nat.add_sub_cancel_left,
    Array.getElem?_map,atTy]
  rfl

end NativeFrames.Vesper
