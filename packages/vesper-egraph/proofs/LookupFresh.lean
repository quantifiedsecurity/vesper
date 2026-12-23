namespace Lookup.Vesper.InternerProof
open LookupEquations Vesper.GrammarNonMalleability.LL Vesper.GrammarNonMalleability.LL.Certificate

/-- Zero padding is unambiguous up to the width inspected by the name classifier. -/
def NoZeroPrefix (t : String) : Prop :=
  ∀ i < scanWidth.toNat, t.toUTF8.data[i]? ≠ some 0

def ShortName (t : String) : Prop :=
  t.toUTF8.data.size ≤ scanWidth.toNat ∧ NoZeroPrefix t

theorem targets_short (t : String) (member : t ∈ Casts.targets) : ShortName t := by
  have checked : Casts.targets.all (fun s => decide (s.toUTF8.data.size ≤ scanWidth.toNat) &&
      (List.range scanWidth.toNat).all fun i => s.toUTF8.data[i]? != some 0) := by decide
  simpa only [ShortName, NoZeroPrefix, Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true,
    List.mem_range, bne_iff_ne] using List.all_eq_true.mp checked t member

theorem short_lane (t : String) (valid : ShortName t) (i : Nat) (inside : i < 8) :
    octet (targetWord t) i ≠ 0 ↔ i < t.toUTF8.data.size := by
  rw [targetWord, packed_lane _ _ _ _ inside (by decide), ite_eq_left inside, Nat.zero_add]
  by_cases lt : i < t.toUTF8.data.size
  · rw [Array.getElem?_eq_getElem lt, Option.getD_some]
    refine iff_of_true (fun h => valid.2 i inside ?_) lt
    rw [Array.getElem?_eq_getElem lt]
    exact congrArg some (UInt8.toNat_inj.mp h)
  · rw [Array.getElem?_eq_none (Nat.le_of_not_lt lt), Option.getD_none]
    exact iff_of_false (fun h => h rfl) lt

theorem short_injective {s t : String} (hs : ShortName s) (ht : ShortName t)
    (same : targetWord s = targetWord t) : s = t := by
  have cmp (i : Nat) (inside : i < 8) : i < s.toUTF8.data.size ↔ i < t.toUTF8.data.size := by
    rw [← short_lane s hs _ inside, same, short_lane t ht _ inside]
  have size : s.toUTF8.data.size = t.toUTF8.data.size := by
    have a : s.toUTF8.data.size ≤ 8 := hs.1
    have b : t.toUTF8.data.size ≤ 8 := ht.1
    by_cases h : s.toUTF8.data.size = t.toUTF8.data.size
    · exact h
    have := cmp (min s.toUTF8.data.size t.toUTF8.data.size) (by omega)
    omega
  apply String.toByteArray_inj.mp
  apply ByteArray.ext
  change s.toUTF8.data = t.toUTF8.data
  apply Array.ext size
  intro i x y
  have inside : i < 8 := Nat.lt_of_lt_of_le x hs.1
  have eq := congrArg (fun z => octet z i) same
  simp only [targetWord, packed_lane _ _ _ _ inside (by decide : 8 ≤ 8), ite_eq_left inside,
    Nat.zero_add, Array.getElem?_eq_getElem x, Array.getElem?_eq_getElem y, Option.getD_some] at eq
  exact UInt8.toNat_inj.mp eq

theorem short_decision (t : String) (valid : ShortName t) :
    is_cast_target_word (lower_word_of (targetWord t)) false ↔ t ∈ Casts.targets := by
  refine ⟨fun h => ?_, target_complete t⟩
  obtain ⟨s, member, same⟩ := target_sound _ h
  exact short_injective (targets_short s member) valid same ▸ member

abbrev WordCompare := Array UInt8 → UInt64 → Array UInt8 → Bool

theorem lower_short (cmp : WordCompare) (b : Array UInt8) (p n w : UInt64) (fuel : Nat) (small : n ≤ 8) :
    openLower cmp b p n w = lower_word_of w ∧
    «lower_word$fuel» (m := Option) (fuel+1) b p n w = some (lower_word_of w) := by
  simp only [openLower, «lower_word$fuel», Id.run, pure, small, decide_true, ite_true]
  exact ⟨trivial, rfl⟩

theorem lower_long (cmp : WordCompare) (b : Array UInt8) (p n w : UInt64) (long : ¬n ≤ 8) :
    ¬is_cast_target_word (openLower cmp b p n w) false := by
  simp only [openLower, Id.run, pure, long, decide_false, Bool.false_eq_true, ite_false]
  repeat' first | decide | split

theorem span_size {b : Array UInt8} {p stop : UInt64} {t : String} (span : NameSpan b p stop t) :
    (stop-p).toNat = t.toUTF8.data.size := by
  have := span.1
  rw [UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr (by omega))]
  omega

theorem lower_target (cmp : WordCompare) (b : Array UInt8) (p stop : UInt64) (t : String)
    (span : NameSpan b p stop t) (name : NoZeroPrefix t) :
    is_cast_target_word (openLower cmp b p (stop-p) (targetWord t)) false ↔ t ∈ Casts.targets := by
  have size := span_size span
  by_cases short : stop-p ≤ 8
  · rw [(lower_short cmp b p _ _ 0 short).1]
    exact short_decision t ⟨size ▸ UInt64.le_iff_toNat_le.mp short, name⟩
  · apply iff_of_false (lower_long cmp _ _ _ _ short)
    intro member
    exact short (UInt64.le_iff_toNat_le.mpr (size.symm ▸ (targets_short _ member).1))

def keyShift : UInt32 := 40

def freshTag (id h n : UInt64) (code : UInt8) :=
  id ||| shl (UInt64.ofInt (Int.ofNat code.toNat)) slotWordShift.toUInt32 ||| shl (tag_key h n) keyShift

theorem code_widen (code : UInt8) : (UInt64.ofInt (Int.ofNat code.toNat)).toNat = code.toNat := by
  rw [UInt64.ofInt, UInt64.toNat_ofNat',
    Int.toNat_emod (x := Int.ofNat code.toNat) (Int.natCast_nonneg _) (by decide)]
  change (code.toNat % 2^64) % 2^64 = code.toNat
  rw [Nat.mod_mod, Nat.mod_eq_of_lt (by have := code.toNat_lt; omega)]

theorem fresh_code (id h n : UInt64) (code : UInt8) (fits : id.toNat < 2^32) :
    slotCode (freshTag id h n code) = code := by
  have shift (x : UInt64) : shl x slotWordShift.toUInt32 = x <<< 32 := rfl
  have high (x : UInt64) : shl x keyShift = x <<< 40 := rfl
  apply UInt8.toNat_inj.mp
  apply Nat.eq_of_testBit_eq
  intro i
  have small := Nat.testBit_mod_two_pow id.toNat 32 (32+i)
  rw [Nat.mod_eq_of_lt fits] at small
  have byte := Nat.testBit_mod_two_pow code.toNat 8 i
  rw [Nat.mod_eq_of_lt code.toNat_lt] at byte
  simp only [slotCode, freshTag, shift, high, UInt64.toNat_toUInt8, UInt64.toNat_shiftRight,
    UInt64.toNat_or, UInt64.toNat_shiftLeft, code_widen, Nat.testBit_mod_two_pow, Nat.testBit_shiftRight,
    Nat.testBit_or, Nat.testBit_shiftLeft]
  by_cases lo : i < 8 <;> simp [lo, slotWordShift] <;> grind

abbrev GrowSlots := Tokens → Unit × Tokens

def freshTable (t : Tokens) (p stop h j tag w : UInt64) :=
  { t with sym_start := t.sym_start.push (narrow p), sym_end := t.sym_end.push (narrow stop),
           sym_hash := t.sym_hash.push h,
           slots := (t.slots.setIfInBounds j.toNat tag).setIfInBounds (inc j).toNat w }

def loadShift : UInt32 := 2

abbrev fullSlots (t : Tokens) := shl t.sym_start.size.toUInt64 loadShift > t.slots.size.toUInt64

def freshID (t : Tokens) := inc t.sym_start.size.toUInt64

def symCode (cmp : WordCompare) (b : Array UInt8) (p n w : UInt64) (kind : UInt8) :=
  if kind == k_lower then openLower cmp b p n w
  else if kind == k_upper then openUpper cmp b p n w else 0

def slotFields (t u : Tokens) : Tokens :=
  { t with slots := u.slots, slot_shift := u.slot_shift }

def growthFields (t u : Tokens) : Tokens :=
  { slotFields t u with sym_hash := u.sym_hash }

def freshFields (t : Tokens) (out : UInt64 × Tokens) : UInt64 × Tokens :=
  (out.1, { growthFields t out.2 with sym_start := out.2.sym_start, sym_end := out.2.sym_end })

theorem fresh_any (cmp : WordCompare) (grow : GrowSlots) (t : Tokens)
    (b : Array UInt8) (p stop w h j : UInt64) (kind : UInt8) :
    let tag := freshTag (freshID t) h (stop-p) (symCode cmp b p (stop-p) w kind)
    let table := freshTable t p stop h j tag w
    openFresh (openLower cmp) (openUpper cmp) grow t b p stop kind w h j =
      (tag, if fullSlots table then growthFields table (grow table).2 else table) := by
  cases a : (kind == k_lower) <;> cases z : (kind == k_upper) <;>
    simp only [symCode, openFresh, Id.run, pure, a, z, Bool.false_eq_true,
      ite_false, ite_true, decide_eq_true_eq, apply_ite (Prod.mk _)] <;> rfl

theorem fresh_fields (cmp : WordCompare) (grow : GrowSlots) (t : Tokens)
    (b : Array UInt8) (p stop w h j : UInt64) (kind : UInt8) :
    let out := openFresh (openLower cmp) (openUpper cmp) grow t b p stop kind w h j
    freshFields t out = out := by
  rw [fresh_any]
  dsimp only
  split <;> rfl

theorem fresh_call (cmp : WordCompare) (grow : GrowSlots) (t : Tokens)
    (b : Array UInt8) (p stop w h j : UInt64) :
    let tag := freshTag (freshID t) h (stop-p) (openLower cmp b p (stop-p) w)
    let table := freshTable t p stop h j tag w
    openFresh (openLower cmp) (openUpper cmp) grow t b p stop k_lower w h j =
      (tag, if fullSlots table then growthFields table (grow table).2 else table) := by
  exact fresh_any cmp grow t b p stop w h j k_lower

theorem fresh_fuel (t : Tokens) (b : Array UInt8) (p stop w h j : UInt64)
    (fuel : Nat) (code : UInt8)
    (lower : «lower_word$fuel» (m := Option) fuel b p (stop-p) w = some code) :
    let tag := freshTag (freshID t) h (stop-p) code
    let table := freshTable t p stop h j tag w
    «intern_new$fuel» (m := Option) (fuel+1) t b p stop k_lower w h j =
      if fullSlots table then (do
        let result ← «slots_grow$fuel» fuel table
        pure (tag, growthFields table result.2))
      else some (tag, table) := by
  intro tag table
  simp only [«intern_new$fuel», beq_self_eq_true, ite_true, lower, Option.bind_eq_bind,
    Option.bind_some, pure, decide_eq_true_eq]
  rfl

theorem fresh_target (cmp : WordCompare) (grow : GrowSlots) (t : Tokens)
    (b : Array UInt8) (p stop h j : UInt64) (name : String)
    (span : NameSpan b p stop name) (valid : NoZeroPrefix name)
    (fits : (freshID t).toNat < 2^32) :
    is_cast_target_word
      (slotCode (openFresh (openLower cmp) (openUpper cmp) grow t b p stop k_lower (targetWord name) h j).1)
      false ↔ name ∈ Casts.targets := by
  rw [fresh_call]
  exact (fresh_code _ h (stop-p) (openLower cmp b p (stop-p) (targetWord name)) fits).symm ▸
    lower_target cmp b p stop name span valid

def tagKey (tag : UInt64) := tag >>> keyShift.toUInt64

/-- A slot carries enough information to decide the cast predicate without reading the tail. -/
def SlotContext (tag w : UInt64) : Prop :=
  is_cast_target_word (slotCode tag) false ↔
    (tagKey tag &&& contextualMask).toNat ≤ 8 ∧ is_cast_target_word (lower_word_of w) false

theorem fresh_length (id h n : UInt64) (code : UInt8) (fits : id.toNat < 2^32) :
    (tagKey (freshTag id h n code) &&& contextualMask).toNat =
      (tag_key h n &&& contextualMask).toNat := by
  have shift (x : UInt64) : shl x slotWordShift.toUInt32 = x <<< 32 := rfl
  have high (x : UInt64) : shl x keyShift = x <<< 40 := rfl
  apply Nat.eq_of_testBit_eq
  intro i
  have small := Nat.testBit_mod_two_pow id.toNat 32 (40+i)
  rw [Nat.mod_eq_of_lt fits] at small
  have byte := Nat.testBit_mod_two_pow code.toNat 8 (8+i)
  rw [Nat.mod_eq_of_lt code.toNat_lt] at byte
  simp only [tagKey, freshTag, shift, high, UInt64.toNat_and, UInt64.toNat_shiftRight,
    UInt64.toNat_or, UInt64.toNat_shiftLeft, code_widen, show contextualMask.toNat = 2^8-1 by decide,
    Nat.and_two_pow_sub_one_eq_mod, Nat.testBit_mod_two_pow, Nat.testBit_shiftRight,
    Nat.testBit_or, Nat.testBit_shiftLeft]
  by_cases lo : i < 8 <;> simp [lo, keyShift] <;> grind

theorem fresh_context (cmp : WordCompare) (b : Array UInt8) (p id h n w : UInt64)
    (fits : id.toNat < 2^32) :
    SlotContext (freshTag id h n (openLower cmp b p n w)) w := by
  rw [SlotContext, fresh_length _ _ _ _ fits, fresh_code _ _ _ _ fits, key_length,
    show contextualMask.toNat = 255 by decide]
  by_cases short : n ≤ 8
  · have size : n.toNat ≤ 8 := UInt64.le_iff_toNat_le.mp short
    rw [(lower_short cmp _ _ _ _ 0 short).1]
    exact (and_iff_right (by omega)).symm
  · have size : ¬n.toNat ≤ 8 := fun h => short (UInt64.le_iff_toNat_le.mpr h)
    exact iff_of_false (lower_long cmp b p n w short) (fun h => by have := h.1; omega)

theorem reused_target (tag : UInt64) (b : Array UInt8) (p stop h : UInt64) (name : String)
    (span : NameSpan b p stop name) (valid : NoZeroPrefix name)
    (key : tagKey tag = tag_key h (stop-p)) (context : SlotContext tag (targetWord name)) :
    is_cast_target_word (slotCode tag) false ↔ name ∈ Casts.targets := by
  have len := span_size span
  unfold SlotContext at context
  rw [context, key, key_length, len, show contextualMask.toNat = 255 by decide]
  exact ⟨fun h => (short_decision name ⟨by change _ ≤ 8; have := h.1; omega, valid⟩).mp h.2,
    fun mem => ⟨by have : name.toUTF8.data.size ≤ 8 := (targets_short _ mem).1; omega, target_complete _ mem⟩⟩

abbrev SymbolPass := UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → Array UInt8 → UInt64 →
  UInt8 → UInt64 → Tokens → UInt64 → UInt64 × Tokens
abbrev SymbolEqual := Tokens → Array UInt8 → UInt64 → UInt64 → UInt64 → Bool
abbrev SymbolHash := Array UInt8 → UInt64 → UInt64 → UInt64 → UInt64

/-- The result below is independent of hash collisions, the fallback after depth zero,
the result of growth, and all byte comparisons made on long names. -/
structure SymbolCalls where
  cmp : WordCompare
  grow : GrowSlots
  same : SymbolEqual
  hash : SymbolHash
  base : SymbolPass

def symbolProbe (r : SymbolCalls) : Nat → SymbolPass
  | 0 => r.base
  | n+1 => openProbe4 (openFresh (openLower r.cmp) (openUpper r.cmp) r.grow) (symbolProbe r n) r.same

def slotOffset (i : UInt64) := shl i 1

def slotTag (t : Tokens) (i : UInt64) := u64_at t.slots (slotOffset i)

def slotPrefix (t : Tokens) (i : UInt64) := u64_at t.slots (inc (slotOffset i))

def SlotMatch (r : SymbolCalls) (t : Tokens) (b : Array UInt8)
    (key i p n w : UInt64) : Prop :=
  tagKey (slotTag t i) = key ∧ slotPrefix t i = w ∧
    (n ≤ 8 ∨ r.same t b (slotTag t i) p n)

theorem symbol_step (r : SymbolCalls) (k : Nat) (t : Tokens) (b : Array UInt8)
    (p stop h w key mask i n : UInt64) (kind : UInt8) :
    let tag := slotTag t i
    let hit := SlotMatch r t b key i p n w
    let result := symbolProbe r (k+1) h key mask i n b stop kind p t w
    (tag = 0 → result = openFresh (openLower r.cmp) (openUpper r.cmp) r.grow t b p stop kind w h (slotOffset i)) ∧
    (tag ≠ 0 → hit → result = (tag,t)) ∧
    (tag ≠ 0 → ¬hit → result = symbolProbe r k h key mask ((i+1) &&& mask) n b stop kind p t w) := by
  simp only [symbolProbe, openProbe4, SlotMatch, slotTag, slotPrefix, slotOffset, tagKey,
    show UInt64.ofInt (Int.ofNat (UInt32.toNat 40) % 64) = keyShift.toUInt64 by decide,
    Id.run, pure, beq_iff_eq, decide_eq_true_eq]
  rw [show inc i = i+1 by rfl]
  split
  · exact ⟨fun _ => fresh_fields r.cmp r.grow t b p stop w h (slotOffset i) kind, fun h => False.elim (h (by assumption)),
      fun h => False.elim (h (by assumption))⟩
  · grind

def slotMask (t : Tokens) := (t.slots.size.toUInt64 >>> 1) - 1

def slotHome (t : Tokens) (h : UInt64) := wrapping_shr_u64 h (narrow t.slot_shift)

def symbolFactor : UInt64 := 11400714819323198485

def symbolHash (r : SymbolCalls) (b : Array UInt8) (p stop w : UInt64) :=
  if stop-p ≤ 8 then (w ^^^ (stop-p)) * symbolFactor else r.hash b p stop w

def symbolIntern (r : SymbolCalls) (k : Nat) : SymbolIntern := openProbe (symbolProbe r k) r.hash

theorem symbol_probe (r : SymbolCalls) (k : Nat) (t : Tokens) (b : Array UInt8)
    (p stop w : UInt64) (kind : UInt8) :
    let h := symbolHash r b p stop w
    symbolIntern r k t b p stop kind w =
      symbolProbe r k h (tag_key h (stop-p)) (slotMask t) (slotHome t h) (stop-p) b stop kind p t w := by
  simp only [symbolIntern, openProbe, symbolHash, Id.run, pure, decide_eq_true_eq]
  split <;> rfl

def SlotContexts (t : Tokens) : Prop :=
  ∀ i, slotTag t i ≠ 0 → SlotContext (slotTag t i) (slotPrefix t i)

def SlotRoom (t : Tokens) : Prop :=
  ∃ bits, t.slots.size < 2^64 ∧ t.slots.size = 2 * 2^bits ∧
    ∃ i, i.toNat < 2^bits ∧ slotTag t i = 0

theorem symbol_free (t : Tokens) (room : SlotRoom t) (home : UInt64) :
    ∃ k < t.slots.size/2, slotTag t (visit (slotMask t) home k) = 0 := by
  obtain ⟨bits, bound, size, i, inside, free⟩ := room
  -- The coverage lemma uses only the cardinality of the logical slot array.
  let cols := Array.replicate (2^bits) (0 : UInt32)
  have width : cols.size = 2^bits := Array.size_replicate
  have length : t.slots.size.toUInt64.toNat = t.slots.size := by
    exact Nat.mod_eq_of_lt bound
  have cap : Capacity cols (slotMask t) := by
    have limit : bits ≤ 63 := by
      by_cases lt : bits ≤ 63
      · exact lt
      have := Nat.pow_le_pow_right (n := 2) (by decide) (show 63 ≤ bits by omega)
      omega
    refine ⟨bits, limit, width, ?_⟩
    have shi : (t.slots.size.toUInt64 >>> 1).toNat = 2^bits := by
      rw [UInt64.toNat_shiftRight, length, Nat.shiftRight_eq_div_pow, size]
      exact Nat.mul_div_cancel_left _ (by decide)
    have pos := Nat.two_pow_pos bits
    rw [slotMask, UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr (by
      rw [shi]; exact pos)), shi, width]
    rfl
  obtain ⟨k, lt, eq⟩ := visit_covers cap home i.toNat (width.symm ▸ inside)
  exact ⟨k, by omega, by rw [UInt64.toNat_inj.mp eq, free]⟩

theorem probe_target (r : SymbolCalls) (t : Tokens) (b : Array UInt8)
    (p stop h : UInt64) (name : String) (span : NameSpan b p stop name)
    (valid : NoZeroPrefix name)
    (fits : (freshID t).toNat < 2^32) (slots : SlotContexts t)
    (home : UInt64) (k fuel : Nat) (room : k < fuel)
    (free : slotTag t (visit (slotMask t) home k) = 0) :
    is_cast_target_word (slotCode (symbolProbe r fuel h (tag_key h (stop-p)) (slotMask t)
      (visit (slotMask t) home 0) (stop-p) b stop k_lower p t (targetWord name)).1)
      false ↔ name ∈ Casts.targets := by
  suffices run : ∀ i j n, i+j = k → j < n →
      (is_cast_target_word (slotCode (symbolProbe r n h (tag_key h (stop-p)) (slotMask t)
        (visit (slotMask t) home i) (stop-p) b stop k_lower p t (targetWord name)).1)
        false ↔ name ∈ Casts.targets) from run 0 k fuel (by omega) room
  intro i j n
  induction n generalizing i j with
  | zero => omega
  | succ n ih =>
    intro splitK inside
    let pos := visit (slotMask t) home i
    have step := symbol_step r n t b p stop h (targetWord name) (tag_key h (stop-p))
      (slotMask t) pos (stop-p) k_lower
    by_cases empty : slotTag t pos = 0
    · rw [step.1 empty]
      exact fresh_target _ _ _ _ _ _ _ _ _ span valid fits
    by_cases hit : SlotMatch r t b (tag_key h (stop-p)) pos p (stop-p) (targetWord name)
    · rw [step.2.1 empty hit]
      exact reused_target _ _ _ _ _ _ span valid hit.1 (hit.2.1 ▸ slots pos empty)
    have remain : 0 < j := by
      have neq : i ≠ k := fun eq => empty (by unfold pos; rw [eq, free])
      omega
    rw [step.2.2 empty hit]
    exact ih (i+1) (j-1) (by omega) (by omega)

theorem intern_target (r : SymbolCalls) (t : Tokens) (b : Array UInt8)
    (p stop : UInt64) (name : String) (span : NameSpan b p stop name)
    (valid : NoZeroPrefix name)
    (fits : (freshID t).toNat < 2^32) (slots : SlotContexts t)
    (room : SlotRoom t) (fuel : Nat) (enough : t.slots.size/2 ≤ fuel) :
    is_cast_target_word (slotCode (symbolIntern r (fuel+1) t b p stop k_lower (targetWord name)).1)
      false ↔ name ∈ Casts.targets := by
  let h := symbolHash r b p stop (targetWord name)
  let pos := slotHome t h
  rw [symbol_probe]
  have step := symbol_step r fuel t b p stop h (targetWord name) (tag_key h (stop-p))
    (slotMask t) pos (stop-p) k_lower
  by_cases empty : slotTag t pos = 0
  · rw [step.1 empty]
    exact fresh_target _ _ _ _ _ _ _ _ _ span valid fits
  by_cases hit : SlotMatch r t b (tag_key h (stop-p)) pos p (stop-p) (targetWord name)
  · rw [step.2.1 empty hit]
    exact reused_target _ _ _ _ _ _ span valid hit.1 (hit.2.1 ▸ slots pos empty)
  rw [step.2.2 empty hit]
  obtain ⟨k, lt, free⟩ := symbol_free t room (pos+1)
  exact probe_target r t b p stop h name span valid fits slots (pos+1) k fuel (by omega) free

theorem source_target (g : Grammar String String) (decisions : Decisions String String)
    (checked : Casts.checks g decisions) (op : Casts.Op)
    (r : LexerRun) (reader : SymbolReader) (calls : SymbolCalls) (fuel : Nat)
    (t : Tokens) (p stop d : UInt64) (classify : r.classify = true)
    (space : t.kind.size.toUInt64 < r.maxTok) (target : String)
    (spelling : NameSpan r.src p stop target)
    (plain : escapedName k_lower p stop (packed r.src p.toNat 8) = false)
    (valid : NoZeroPrefix target)
    (fits : (freshID t).toNat < 2^32) (slots : SlotContexts t)
    (room : SlotRoom t) (enough : t.slots.size/2 ≤ fuel)
    (u : Tokens) (write : attempt (symbolsRun r reader (symbolIntern calls (fuel+1))) t p d
      (packed r.src p.toNat 8) (k_lower, stop) = Sum.inr ((u, stop), d))
    (q : P) (rest : Successful r.src r.profile r.classify r.maxTok r.maxDiag u stop q.t)
    (atSlot : (idx q 0).toNat = t.sym.size) :
    CastDecision g decisions op q ↔ target ∈ Casts.targets := by
  have stored := target_read g decisions checked op r reader _ t p stop d classify space target
    spelling plain u write q rest atSlot
  apply Iff.trans stored.symm
  exact intern_target calls (push_token t k_lower p).2 r.src p stop target spelling valid fits
    slots room fuel enough

end Lookup.Vesper.InternerProof
