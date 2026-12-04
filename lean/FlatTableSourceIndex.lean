import FlatTableIndex
import FlatTableSlotOf

namespace Vesper.FlatTableSourceIndex

open Vesper.FlatTableDenseEdits hiding tombstoneWord decodeSlot
open Vesper.FlatTableIndex Vesper.FlatTableSlotOf

variable {Key : Type} {eq : Key → Key → Bool} {hash : Key → UInt64}

def occupiedWord (word : UInt64) : Bool :=
  word != 0 && word != tombstoneWord

def rawKey (laws : LawfulKeys eq hash) (keys : Nat → Option Key) (i : Nat) :=
  (keys i).map (keyClass laws)

def rawPath (laws : LawfulKeys eq hash) (capacity : Nat) : Paths (KeyClass laws) :=
  cyclePath (fun x => (classHash laws x).toNat % capacity) capacity

-- These are the checked accumulator and per-entry equations of
-- index_valid. Tail cells of slots and keys follow the bounds contracts
-- of at and try_get, so outside values are not additional caller choices.
structure RawChecked (laws : LawfulKeys eq hash) (slots : Nat → UInt64)
    (keys : Nat → Option Key) (hashes : Nat → Option UInt64)
    (capacity size tombs : Nat) : Prop where
  outsideSlots : ∀ a, capacity ≤ a → slots a = 0
  outsideKeys : ∀ i, size ≤ i → keys i = none
  encoded : ∀ a, a < capacity → occupiedWord (slots a) = true → (slots a).toNat ≤ size
  empty : ∃ a < capacity, slots a = 0
  occupied : ((List.range capacity).countP fun a => occupiedWord (slots a)) = size
  tombstones : ((List.range capacity).countP fun a => slots a == tombstoneWord) = tombs
  dense : ∀ i, i < size → ∃ k, keys i = some k ∧ hashes i = some (hash k) ∧
    (findRawSlot eq (hash k) k slots keys (fun j => (hashes j).getD 0)
      (rawPath laws capacity (keyClass laws k))).map (fun a => denseIndex (slots a)) = some i

variable {laws : LawfulKeys eq hash} {slots : Nat → UInt64}
  {keys : Nat → Option Key} {hashes : Nat → Option UInt64} {capacity size tombs : Nat}

theorem cache_consistent (c : RawChecked laws slots keys hashes capacity size tombs) :
    ∀ i k, keys i = some k → hashes i = some (hash k) := by
  intro i k hk
  have inside : i < size := by
    apply Nat.lt_of_not_ge
    intro notInside
    simp [c.outsideKeys i notInside] at hk
  obtain ⟨q, hq, hg, _⟩ := c.dense i inside
  have same : q = k := Option.some.inj (hq.symm.trans hk)
  exact same ▸ hg

private theorem partition_slot_words (slots : Nat → UInt64) (addresses : List Nat) :
    (addresses.countP fun a => occupiedWord (slots a)) +
    (addresses.countP fun a => slots a == tombstoneWord) +
    (addresses.countP fun a => slots a == 0) = addresses.length := by
  induction addresses with
  | nil => rfl
  | cons a rest ih =>
    unfold occupiedWord at ih
    have tombNonzero : tombstoneWord ≠ 0 := by decide
    have zeroNotTomb : (0 : UInt64) ≠ tombstoneWord := Ne.symm tombNonzero
    by_cases empty : slots a = 0
    · simp [empty, occupiedWord, zeroNotTomb]
      omega
    by_cases tomb : slots a = tombstoneWord
    · simp [tomb, occupiedWord, tombNonzero]
      omega
    · simp [empty, tomb, occupiedWord]
      omega

theorem space_before_insert (c : RawChecked laws slots keys hashes capacity size tombs) :
    size + tombs < capacity := by
  have count := partition_slot_words slots (List.range capacity)
  simp only [c.occupied, c.tombstones, List.length_range] at count
  obtain ⟨a, ha, empty⟩ := c.empty
  have someEmpty : 0 < (List.range capacity).countP (fun a => slots a == 0) :=
    List.countP_pos_iff.mpr ⟨a, List.mem_range.mpr ha, by simp [empty]⟩
  omega

theorem resize_word_premises {cap n t : UInt64}
    (c : RawChecked laws slots keys hashes cap.toNat n.toNat t.toNat) :
    n < cap ∧ t < cap - n ∧
    (n + 1).toNat = n.toNat + 1 ∧
    (n + t + 1).toNat = n.toNat + t.toNat + 1 := by
  have room := space_before_insert c
  have live : n < cap := UInt64.lt_iff_toNat_lt.mpr (by omega)
  have subtract := UInt64.toNat_sub_of_le cap n (UInt64.le_of_lt live)
  have count : t < cap - n := UInt64.lt_iff_toNat_lt.mpr (by rw [subtract]; omega)
  have max := cap.toNat_lt
  refine ⟨live, count, (counted_increment n n cap (UInt64.le_of_eq rfl) live).1, ?_⟩
  simp only [UInt64.toNat_add, UInt64.toNat_one]
  rw [Nat.mod_eq_of_lt (by omega), Nat.mod_eq_of_lt (by omega)]

private theorem live_word
    (outside : ∀ a, capacity ≤ a → slots a = 0)
    (encoded : ∀ a, a < capacity → occupiedWord (slots a) = true → (slots a).toNat ≤ size)
    (complete : ∀ i, i < size → ∃ k, keys i = some k)
    (a : Nat) : live (decodeSlot laws keys (slots a)) = occupiedWord (slots a) := by
  by_cases empty : slots a = 0
  · simp [decodeSlot, live, occupiedWord, empty]
  by_cases tomb : slots a = tombstoneWord
  · have nonzero : tombstoneWord ≠ 0 := by decide
    simp [decodeSlot, live, occupiedWord, tomb, nonzero]
  have inside : a < capacity := by
    apply Nat.lt_of_not_ge
    intro notInside
    exact empty (outside a notInside)
  have liveWord : occupiedWord (slots a) = true := by simp [occupiedWord, empty, tomb]
  have bound := encoded a inside liveWord
  have positive : 0 < (slots a).toNat := Nat.pos_of_ne_zero (fun h => empty (UInt64.toNat_inj.mp h))
  obtain ⟨k, hk⟩ := complete (denseIndex (slots a)) (by unfold denseIndex; omega)
  simp [decodeSlot, live, empty, tomb, hk, liveWord]

private theorem dead_word
    (liveWords : ∀ a, live (decodeSlot laws keys (slots a)) = occupiedWord (slots a))
    (a : Nat) : dead (decodeSlot laws keys (slots a)) = (slots a == tombstoneWord) := by
  by_cases empty : slots a = 0
  · have diff : (0 : UInt64) ≠ tombstoneWord := by decide
    simp [decodeSlot, dead, empty, diff]
  by_cases tomb : slots a = tombstoneWord
  · have nonzero : tombstoneWord ≠ 0 := by decide
    simp [decodeSlot, dead, tomb, nonzero]
  have liveSlot := (liveWords a).trans (show occupiedWord (slots a) = true by
    simp [occupiedWord, empty, tomb])
  cases slot : decodeSlot laws keys (slots a) <;> simp_all [live, dead]

theorem source_index_refines (c : RawChecked laws slots keys hashes capacity size tombs) :
    Checked (fun a => decodeSlot laws keys (slots a)) (rawPath laws capacity)
      (rawKey laws keys) capacity size tombs := by
  have complete (i : Nat) (hi : i < size) : ∃ k, keys i = some k := by
    obtain ⟨k, hk, _, _⟩ := c.dense i hi
    exact ⟨k, hk⟩
  have liveWords := live_word (laws := laws) c.outsideSlots c.encoded complete
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · intro a ha
    simp [decodeSlot, c.outsideSlots a ha]
  · intro a k i hd
    by_cases zero : slots a = 0
    · simp [decodeSlot, zero] at hd
    by_cases tomb : slots a = tombstoneWord
    · have nonzero : tombstoneWord ≠ 0 := by decide
      simp [decodeSlot, tomb, nonzero] at hd
    cases decoded : keys (denseIndex (slots a)) with
    | none => simp [decodeSlot, zero, tomb, decoded] at hd
    | some value =>
      have inside : a < capacity := by
        apply Nat.lt_of_not_ge
        intro notInside
        exact zero (c.outsideSlots a notInside)
      have liveWord : occupiedWord (slots a) = true := by simp [occupiedWord, zero, tomb]
      have bound := c.encoded a inside liveWord
      have positive : 0 < (slots a).toNat := Nat.pos_of_ne_zero
        (fun h => zero (UInt64.toNat_inj.mp h))
      simp only [decodeSlot, zero, tomb, ite_false, decoded, Slot.occupied.injEq] at hd
      rcases hd with ⟨rfl, rfl⟩
      exact ⟨by unfold denseIndex; omega, by simp [rawKey, decoded]⟩
  · obtain ⟨a, ha, hz⟩ := c.empty
    exact ⟨a, ha, by simp [decodeSlot, hz]⟩
  · simpa only [tally, liveWords] using c.occupied
  · simpa only [tally, dead_word liveWords] using c.tombstones
  · intro i hi
    obtain ⟨k, hk, _, position⟩ := c.dense i hi
    refine ⟨keyClass laws k, by simp [rawKey, hk], ?_⟩
    have hashRead (j : Nat) (v : Key) (hv : keys j = some v) :
        (hashes j).getD 0 = hash v := by simp [cache_consistent c j v hv]
    have bridge := raw_position_refines laws keys slots (fun j => (hashes j).getD 0)
      k (rawPath laws capacity (keyClass laws k)) hashRead
    rw [position] at bridge
    simpa only [decodedProbe, scan] using bridge.symm

-- The reverse direction checks the actual counters and the actual probing
-- code. Bounds and cache coherence are the only extra representation-data
-- premises needed after an edit has established the abstract invariant.
theorem source_index_accepts
    (c : Checked (fun a => decodeSlot laws keys (slots a)) (rawPath laws capacity)
      (rawKey laws keys) capacity size tombs)
    (outsideSlots : ∀ a, capacity ≤ a → slots a = 0)
    (outsideKeys : ∀ i, size ≤ i → keys i = none)
    (encoded : ∀ a, a < capacity → occupiedWord (slots a) = true → (slots a).toNat ≤ size)
    (cachedHash : ∀ i k, keys i = some k → hashes i = some (hash k)) :
    RawChecked laws slots keys hashes capacity size tombs := by
  have complete (i : Nat) (hi : i < size) : ∃ k, keys i = some k := by
    obtain ⟨k, hk, _⟩ := c.dense i hi
    cases row : keys i with
    | none => simp [rawKey, row] at hk
    | some value => exact ⟨value, rfl⟩
  have liveWords := live_word (laws := laws) outsideSlots encoded complete
  refine ⟨outsideSlots, outsideKeys, encoded, ?_, ?_, ?_, ?_⟩
  · obtain ⟨a, ha, hz⟩ := c.empty
    refine ⟨a, ha, ?_⟩
    by_cases zero : slots a = 0
    · exact zero
    by_cases tomb : slots a = tombstoneWord
    · have nonzero : tombstoneWord ≠ 0 := by decide
      simp [decodeSlot, tomb, nonzero] at hz
    cases row : keys (denseIndex (slots a)) <;> simp [decodeSlot, zero, tomb, row] at hz
  · simpa only [tally, liveWords] using c.occupied
  · simpa only [tally, dead_word liveWords] using c.tombstones
  · intro i hi
    obtain ⟨q, hq, found⟩ := c.dense i hi
    obtain ⟨k, hk⟩ := complete i hi
    have keyEq : keyClass laws k = q := by simpa [rawKey, hk] using hq
    subst q
    refine ⟨k, hk, cachedHash i k hk, ?_⟩
    have hashRead (j : Nat) (v : Key) (hv : keys j = some v) :
        (hashes j).getD 0 = hash v := by simp [cachedHash j v hv]
    have bridge := raw_position_refines laws keys slots (fun j => (hashes j).getD 0)
      k (rawPath laws capacity (keyClass laws k)) hashRead
    exact bridge.trans (by simpa only [decodedProbe, scan] using found)

def encodeSlot {K : Type} : Slot K → UInt64
  | .empty => 0
  | .tombstone => tombstoneWord
  | .occupied _ i => UInt64.ofNat (i + 1)

-- Store and rebuild write only these words. For an occupied mathematical
-- slot, use the actual dense representative when recovering its class.
theorem decode_encoding (keys : Nat → Option Key) (slot : Slot (KeyClass laws))
    (fits : ∀ k i, slot = .occupied k i → i + 1 < UInt64.size - 1)
    (aligned : ∀ k i, slot = .occupied k i → rawKey laws keys i = some k) :
    decodeSlot laws keys (encodeSlot slot) = slot := by
  cases slot with
  | empty => simp [decodeSlot, encodeSlot]
  | tombstone =>
    have diff : tombstoneWord ≠ 0 := by decide
    simp [decodeSlot, encodeSlot, diff]
  | occupied k i =>
    have bound := fits k i rfl
    have word : (UInt64.ofNat (i + 1)).toNat = i + 1 :=
      UInt64.toNat_ofNat_of_lt' (by omega)
    have notZero : UInt64.ofNat (i + 1) ≠ 0 := by
      intro eq
      rw [eq, UInt64.toNat_zero] at word
      omega
    have notTomb : UInt64.ofNat (i + 1) ≠ tombstoneWord := by
      intro eq
      rw [eq, tombstoneWord, UInt64.toNat_ofNat_of_lt' (by decide : UInt64.size - 1 < UInt64.size)] at word
      omega
    have index : denseIndex (UInt64.ofNat (i + 1)) = i := by
      simp only [denseIndex, word, Nat.add_sub_cancel]
    have row := aligned k i rfl
    cases h : keys i with
    | none => simp [rawKey, h] at row
    | some value =>
      simp [rawKey, h] at row
      simp only [decodeSlot, encodeSlot, notZero, notTomb, ite_false, index, h, row]

-- Conversely the accepted source state never loses a word when it is
-- interpreted as mathematical slots.
theorem encode_checked_slots (c : RawChecked laws slots keys hashes capacity size tombs)
    (a : Nat) :
    encodeSlot (decodeSlot laws keys (slots a)) = slots a := by
  by_cases empty : slots a = 0
  · simp [decodeSlot, encodeSlot, empty]
  by_cases tomb : slots a = tombstoneWord
  · have nonzero : tombstoneWord ≠ 0 := by decide
    simp [decodeSlot, encodeSlot, tomb, nonzero]
  have inside : a < capacity := by
    apply Nat.lt_of_not_ge
    intro notInside
    exact empty (c.outsideSlots a notInside)
  have liveWord : occupiedWord (slots a) = true := by simp [occupiedWord, empty, tomb]
  have bound := c.encoded a inside liveWord
  have positive : 0 < (slots a).toNat := Nat.pos_of_ne_zero
    (fun h => empty (UInt64.toNat_inj.mp h))
  obtain ⟨k, hk, _, _⟩ := c.dense (denseIndex (slots a)) (by unfold denseIndex; omega)
  have index : denseIndex (slots a) + 1 = (slots a).toNat := by unfold denseIndex; omega
  simp [decodeSlot, encodeSlot, empty, tomb, hk, index]

theorem encoded_index_accepts {s : Slots (KeyClass laws)}
    (c : Checked s (rawPath laws capacity) (rawKey laws keys) capacity size tombs)
    (outsideKeys : ∀ i, size ≤ i → keys i = none)
    (fits : size < UInt64.size - 1)
    (cachedHash : ∀ i k, keys i = some k → hashes i = some (hash k)) :
    RawChecked laws (fun a => encodeSlot (s a)) keys hashes capacity size tombs := by
  have decode : (fun a => decodeSlot laws keys (encodeSlot (s a))) = s := by
    funext a
    apply decode_encoding
    · intro k i hx
      have h := (c.decoded a k i hx).1
      omega
    · intro k i hx
      exact (c.decoded a k i hx).2
  apply source_index_accepts (decode.symm ▸ c) _ outsideKeys _ cachedHash
  · intro a ha
    simp [c.outside a ha, encodeSlot]
  · intro a _ live
    cases hs : s a with
    | empty => simp [hs, encodeSlot, occupiedWord] at live
    | tombstone => simp [hs, encodeSlot, occupiedWord] at live
    | occupied k i =>
      have bound := (c.decoded a k i hs).1
      have word : (UInt64.ofNat (i + 1)).toNat = i + 1 :=
        UInt64.toNat_ofNat_of_lt' (by omega)
      rw [encodeSlot, word]
      omega

-- A physical update commutes with encoding. Repeated application also
-- connects rebuild's sequence of writes to the encoded slot model.
theorem encode_store {K : Type} (s : Slots K) (p : Nat) (x : Slot K) (a : Nat) :
    encodeSlot (store s p x a) =
      if a = p then encodeSlot x else encodeSlot (s a) := by
  by_cases eq : a = p <;> simp [store, eq]

noncomputable def rawFind (laws : LawfulKeys eq hash) (slots : Nat → UInt64)
    (keys : Nat → Option Key) (hashes : Nat → Option UInt64) (capacity : Nat) (k : Key) :=
  findRawSlot eq (hash k) k slots keys (fun j => (hashes j).getD 0)
    (rawPath laws capacity (keyClass laws k))

noncomputable def rawPosition (laws : LawfulKeys eq hash) (slots : Nat → UInt64)
    (keys : Nat → Option Key) (hashes : Nat → Option UInt64) (capacity : Nat) (k : Key) :=
  (rawFind laws slots keys hashes capacity k).map (fun a => denseIndex (slots a))

theorem source_position_refines (c : RawChecked laws slots keys hashes capacity size tombs) (k : Key) :
    rawPosition laws slots keys hashes capacity k =
      scan (fun a => decodeSlot laws keys (slots a)) (rawPath laws capacity) (keyClass laws k) := by
  have cached (i : Nat) (q : Key) (hq : keys i = some q) :
      (hashes i).getD 0 = hash q := by simp [cache_consistent c i q hq]
  exact raw_position_refines laws keys slots (fun j => (hashes j).getD 0) k _ cached

-- The slot_of loop in remove reads only raw words. In particular it must
-- continue across the tombstone written by the preceding try_set.
noncomputable def slotOfWord (slots : Nat → UInt64) (wanted : UInt64) : List Nat → Option Nat
  | [] => none
  | a :: rest =>
    if slots a = wanted ∨ slots a = 0 then some a else slotOfWord slots wanted rest

private theorem slotOfWord_encoding {K : Type} (s : Slots K) (id : Nat)
    (fits : id + 1 < UInt64.size - 1)
    (bounds : ∀ a k i, s a = .occupied k i → i + 1 < UInt64.size - 1)
    (walk : List Nat) :
    slotOfWord (fun a => encodeSlot (s a)) (UInt64.ofNat (id + 1)) walk =
      slotOfId s id walk := by
  have target : (UInt64.ofNat (id + 1)).toNat = id + 1 :=
    UInt64.toNat_ofNat_of_lt' (by omega)
  have notTomb : tombstoneWord ≠ UInt64.ofNat (id + 1) := by
    intro h
    rw [← h, tombstoneWord, UInt64.toNat_ofNat_of_lt' (by decide : UInt64.size - 1 < UInt64.size)] at target
    omega
  induction walk with
  | nil => rfl
  | cons a rest ih =>
    cases hs : s a with
    | empty => simp [slotOfWord, slotOfId, hs, encodeSlot]
    | tombstone =>
      have nonzero : tombstoneWord ≠ 0 := by decide
      rw [slotOfWord, slotOfId, hs, ih]
      change (if tombstoneWord = UInt64.ofNat (id + 1) ∨ tombstoneWord = 0 then _ else _) = _
      simp only [notTomb, nonzero, or_self, ite_false]
    | occupied k i =>
      have bounded := bounds a k i hs
      have word : (UInt64.ofNat (i + 1)).toNat = i + 1 := UInt64.toNat_ofNat_of_lt' (by omega)
      have nonzero : UInt64.ofNat (i + 1) ≠ 0 := by
        intro h
        rw [h, UInt64.toNat_zero] at word
        omega
      have same : UInt64.ofNat (i + 1) = UInt64.ofNat (id + 1) ↔ i = id := by
        rw [← UInt64.toNat_inj, word, target]
        omega
      rw [slotOfWord, slotOfId, hs, ih]
      change (if UInt64.ofNat (i + 1) = UInt64.ofNat (id + 1) ∨ UInt64.ofNat (i + 1) = 0 then _ else _) = _
      simp only [same, nonzero, or_false]

def removalWords (slots : Nat → UInt64) (removed tail hole last a : Nat) : UInt64 :=
  let cleared := if a = removed then tombstoneWord else slots a
  if hole = last then cleared else if a = tail then UInt64.ofNat (hole + 1) else cleared

-- Compose the physical index proof with actual key equivalence, cache
-- values, the old lookup, and the post-edit UInt64 encoding.
theorem source_remove_contract {V : Type} (c : RawChecked laws slots keys hashes capacity size tombs)
    (capacityFits : capacity < UInt64.size) (values : Nat → Option V) (k : Key) :
    match rawFind laws slots keys hashes capacity k with
    | none => rawPosition laws slots keys hashes capacity k = none ∧
        none = (rawPosition laws slots keys hashes capacity k).bind values
    | some removed =>
      let hole := denseIndex (slots removed)
      let last := size - 1
      ∃ tail moved,
        (hashes last).getD 0 = classHash laws moved ∧
        (hole ≠ last →
          slotOfWord (fun a => if a = removed then tombstoneWord else slots a)
            (UInt64.ofNat (last + 1)) (rawPath laws capacity moved) = some tail) ∧
        let next := removalWords slots removed tail hole last
        let newKeys := swapPop keys hole last
        let newHashes := swapPop hashes hole last
        RawChecked laws next newKeys newHashes capacity last (tombs + 1) ∧
        rawPosition laws next newKeys newHashes capacity k = none ∧
        values hole = (rawPosition laws slots keys hashes capacity k).bind values ∧
        ∀ q, eq q k = false →
          (rawPosition laws next newKeys newHashes capacity q).bind (swapPop values hole last) =
          (rawPosition laws slots keys hashes capacity q).bind values := by
  cases found : rawFind laws slots keys hashes capacity k with
  | none => simp [rawPosition, found]
  | some removed =>
    dsimp only
    have room := space_before_insert c
    have fits : size < UInt64.size - 1 := by omega
    let hole := denseIndex (slots removed)
    let last := size - 1
    let s := fun a => decodeSlot laws keys (slots a)
    have oldPosition : rawPosition laws slots keys hashes capacity k = some hole := by
      simp [rawPosition, found, hole]
    have initial : scan s (rawPath laws capacity) (keyClass laws k) = some hole := by
      rw [← source_position_refines c k, oldPosition]
    obtain ⟨_, atRemoved⟩ := raw_slot_refines laws keys slots
      (fun j => (hashes j).getD 0) k _ removed found
    have checked := source_index_refines c
    have bijection := checked_bijection checked
    have edit := remove_contract s (rawPath laws capacity) (rawKey laws keys)
      capacity size tombs values (keyClass laws k) checked
    simp only [initial] at edit
    obtain ⟨chosen, tail, moved, src, atTail, post, removedKey, oldValue, other⟩ := edit
    have exactSlot := bijection.2.1 removed chosen (keyClass laws k) (keyClass laws k) hole atRemoved src
    subst chosen
    let next := removeAt s removed tail moved hole last
    let newKeys := swapPop keys hole last
    let newHashes := swapPop hashes hole last
    have keysAgree : rawKey laws newKeys = removeKey (rawKey laws keys) hole last := by
      funext j
      exact classify_swap_pop laws keys hole last j
    have newChecked : Checked next (rawPath laws capacity) (rawKey laws newKeys)
        capacity last (tombs + 1) := by
      rw [keysAgree]
      exact post
    have lastFits : last < UInt64.size - 1 := Nat.lt_of_le_of_lt (Nat.sub_le size 1) fits
    have newRaw := encoded_index_accepts newChecked
      (fun i hi => by simp [newKeys, swapPop, Nat.not_lt_of_ge hi])
      lastFits
      (swap_pop_cache keys hashes hole last (cache_consistent c))
    have reflect (q : Key) :
        rawPosition laws (fun a => encodeSlot (next a)) newKeys newHashes capacity q =
          scan next (rawPath laws capacity) (keyClass laws q) := by
      have decode : (fun a => decodeSlot laws newKeys (encodeSlot (next a))) = next := by
        funext a
        apply decode_encoding
        · intro x i hx
          have bound := (newChecked.decoded a x i hx).1
          omega
        · intro x i hx
          exact (newChecked.decoded a x i hx).2
      rw [source_position_refines newRaw, decode]
    have written : removalWords slots removed tail hole last = fun a => encodeSlot (next a) := by
      funext a
      have oldWord : encodeSlot (s a) = slots a := encode_checked_slots c a
      by_cases isLast : hole = last
      · simp only [removalWords, next, removeAt, isLast, ite_true, encode_store, oldWord]
        rfl
      · simp only [removalWords, next, removeAt, isLast, ite_false, encode_store, oldWord]
        rfl
    refine ⟨tail, moved, ?_, ?_, written ▸ newRaw, ?_, ?_, ?_⟩
    · have klass := (checked.decoded tail moved last atTail).2
      obtain ⟨q, hq, hh, _⟩ := c.dense last (checked.decoded tail moved last atTail).1
      have same : keyClass laws q = moved := by simpa [rawKey, hq] using klass
      change (hashes last).getD 0 = FlatTableSlotOf.classHash laws moved
      rw [← same, hh]
      rfl
    · intro different
      let cleared := store s removed .tombstone
      have rawCleared : (fun a => if a = removed then tombstoneWord else slots a) =
          fun a => encodeSlot (cleared a) := by
        funext a
        rw [encode_store]
        rw [show encodeSlot (s a) = slots a from encode_checked_slots c a]
        rfl
      rw [rawCleared, slotOfWord_encoding]
      · exact slot_of_moved_tail s (rawPath laws capacity) (keyClass laws k) moved
          removed tail hole last bijection.1 bijection.2.1 atRemoved atTail different
      · have h := (checked.decoded tail moved last atTail).1
        omega
      · intro a q i hs
        by_cases same : a = removed
        · simp [cleared, store, same] at hs
        · have h := (checked.decoded a q i (by simpa [cleared, store, same] using hs)).1
          omega
    · rw [written]
      exact (reflect k).trans removedKey
    · change values hole = (rawPosition laws slots keys hashes capacity k).bind values
      rw [oldPosition]
      rfl
    · intro q hq
      rw [written]
      have equal := other (keyClass laws q) (unequal_query laws q k hq)
      change (rawPosition laws (fun a => encodeSlot (next a)) newKeys newHashes capacity q).bind
        (removeKey values hole last) = (rawPosition laws slots keys hashes capacity q).bind values
      rw [reflect q, source_position_refines c q]
      exact equal

theorem path_covers (laws : LawfulKeys eq hash) (n : Nat) (positive : 0 < n)
    (k : KeyClass laws) (a : Nat) : a ∈ rawPath laws n k ↔ a < n := by
  constructor
  · intro mem
    obtain ⟨d, _, rfl⟩ := List.mem_map.mp mem
    exact Nat.mod_lt _ positive
  · exact cycle_covers (fun q => (classHash laws q).toNat % n) n
      (fun _ => Nat.mod_lt _ positive) k a

theorem source_insert_contract {V : Type} (c : RawChecked laws slots keys hashes capacity size tombs)
    (capacityBound : capacity < UInt64.size - 1)
    (values : Array V) (valueCount : values.size = size)
    (k : Key) (v : V) (target : Nat)
    (retained : target = 0 → size + tombs + 1 < capacity)
    (resized : target ≠ 0 → size + 1 < target) :
    match rawPosition laws slots keys hashes capacity k with
    | some i =>
      RawChecked laws slots keys hashes capacity (values.setIfInBounds i v).size tombs ∧
      (values.setIfInBounds i v)[i]? = some v ∧
      values[i]? = (rawPosition laws slots keys hashes capacity k).bind (fun j => values[j]?)
    | none =>
      let old := fun a => decodeSlot laws keys (slots a)
      ∃ mid n t p,
        preInsert old (rawPath laws) (rawKey laws keys) capacity size tombs target = some (mid, n, t) ∧
        firstFree mid (rawPath laws n (keyClass laws k)) = some p ∧
        let next := fun a => encodeSlot (store mid p (.occupied (keyClass laws k) size) a)
        let newKeys := appendRow keys size k
        let newHashes := appendRow hashes size (hash k)
        RawChecked laws next newKeys newHashes n (values.push v).size
          (if dead (mid p) then t - 1 else t) ∧
        (rawPosition laws next newKeys newHashes n k).bind (fun j => (values.push v)[j]?) = some v ∧
        none = (rawPosition laws slots keys hashes capacity k).bind (fun j => values[j]?) := by
  subst size
  have room := space_before_insert c
  have fits : values.size + 1 < UInt64.size - 1 := by
    omega
  let old := fun a => decodeSlot laws keys (slots a)
  have checked := source_index_refines c
  have model := insert_contract old (rawPath laws) (rawKey laws keys)
    capacity tombs target values (keyClass laws k) v checked retained resized (path_covers laws)
  have bridge := source_position_refines c k
  cases run : rawPosition laws slots keys hashes capacity k with
  | some i =>
    have initial : scan old (rawPath laws capacity) (keyClass laws k) = some i := bridge.symm.trans run
    simp only [initial] at model
    exact ⟨by simpa using c, model.2.1, model.2.2⟩
  | none =>
    have initial : scan old (rawPath laws capacity) (keyClass laws k) = none := bridge.symm.trans run
    simp only [initial] at model
    obtain ⟨mid, n, t, p, pre, found, post, binding, prior⟩ := model
    dsimp only
    let next := store mid p (.occupied (keyClass laws k) values.size)
    let newKeys := appendRow keys values.size k
    let newHashes := appendRow hashes values.size (hash k)
    have keysAgree : rawKey laws newKeys = appendKey (rawKey laws keys) values.size (keyClass laws k) := by
      funext j
      exact classify_append laws keys values.size k j
    have newChecked : Checked next (rawPath laws n) (rawKey laws newKeys) n (values.push v).size
        (if dead (mid p) then t - 1 else t) := by
      rw [keysAgree]
      exact post
    have newSize : (values.push v).size < UInt64.size - 1 := by
      simpa using fits
    have newRaw := encoded_index_accepts newChecked
      (fun i hi => by
        have limit : values.size + 1 ≤ i := by simpa using hi
        have distinct : i ≠ values.size := by omega
        simp [newKeys, appendRow, distinct, c.outsideKeys i (by omega)])
      newSize (append_cache keys hashes values.size k (cache_consistent c))
    have decode : (fun a => decodeSlot laws newKeys (encodeSlot (next a))) = next := by
      funext a
      apply decode_encoding
      · intro q j hx
        have bound := (newChecked.decoded a q j hx).1
        omega
      · intro q j hx
        exact (newChecked.decoded a q j hx).2
    have lookup := source_position_refines newRaw k
    rw [decode] at lookup
    refine ⟨mid, n, t, p, pre, found, newRaw, ?_, ?_⟩
    · change (rawPosition laws (fun a => encodeSlot (next a)) newKeys newHashes n k).bind
        (fun j => (values.push v)[j]?) = some v
      rw [lookup]
      exact binding
    · exact prior

end Vesper.FlatTableSourceIndex
