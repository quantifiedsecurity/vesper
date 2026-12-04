import FlatTableMutation

namespace Vesper.FlatTableGrowth

open FlatTableDenseEdits hiding decodeSlot tombstoneWord position lookup
open FlatTableIndex FlatTableSourceIndex FlatTableSlotOf FlatTableMutation

variable {K V : Type} {eq : K → K → Bool} {hash : K → UInt64}

-- Both branches of place are observable: a tombstone consumes one tomb
-- and an empty slot leaves the count alone.
noncomputable def placeWord (slots : Array UInt64) (h : UInt64) (entry : Nat) := do
  let p ← slotOfWord (words slots) tombstoneWord (walk slots.size h)
  pure (slots.setIfInBounds p (UInt64.ofNat (entry + 1)), words slots p == tombstoneWord)

noncomputable def rebuildWords (capacity : Nat) (hashes : Array UInt64) :
    Nat → Option (Array UInt64)
  | 0 => some (Array.replicate capacity 0)
  | n + 1 => do
    let slots ← rebuildWords capacity hashes n
    let (updated, _) ← placeWord slots (words hashes n) n
    pure updated

private def Encoded {C : Type} (slots : Array UInt64) (s : Slots C) :=
  (∀ a, words slots a = encodeSlot (s a)) ∧
  ∀ a k i, s a = .occupied k i → i + 1 < UInt64.size - 1

private theorem firstVacant {C : Type} (slots : Array UInt64) (s : Slots C)
    (encoded : Encoded slots s) (xs : List Nat) :
    slotOfWord (words slots) tombstoneWord xs = firstFree s xs := by
  induction xs with
  | nil => rfl
  | cons a xs ih =>
    rw [slotOfWord, firstFree, encoded.1, ih]
    cases cell : s a with
    | empty => simp [encodeSlot]
    | tombstone => simp [encodeSlot]
    | occupied k i =>
      have bound := encoded.2 a k i cell
      have word := UInt64.toNat_ofNat_of_lt' (show i + 1 < UInt64.size by omega)
      have nonzero : UInt64.ofNat (i+1) ≠ 0 := by
        intro h; rw [h, UInt64.toNat_zero] at word; omega
      have nonTomb : UInt64.ofNat (i+1) ≠ tombstoneWord := by
        intro h
        rw [h, tombstoneWord, UInt64.toNat_ofNat_of_lt' (by decide : UInt64.size - 1 < UInt64.size)] at word
        omega
      change (if UInt64.ofNat (i+1) = tombstoneWord ∨ UInt64.ofNat (i+1) = 0 then _ else _) = _
      simp only [nonTomb, nonzero, or_self, ite_false]

private theorem firstFree_mem {C : Type} (s : Slots C) (xs : List Nat) (p : Nat)
    (h : firstFree s xs = some p) : p ∈ xs := by
  induction xs with
  | nil => simp [firstFree] at h
  | cons a xs ih =>
    cases cell : s a <;> simp [firstFree, cell] at h <;> simp_all

private theorem placed (laws : LawfulKeys eq hash) (slots : Array UInt64) (s : Slots (KeyClass laws))
    (encoded : Encoded slots s) (q : KeyClass laws) (i p : Nat)
    (width : i + 1 < UInt64.size - 1) (positive : 0 < slots.size)
    (free : firstFree s (rawPath laws slots.size q) = some p) :
    ∃ out, placeWord slots (FlatTableSlotOf.classHash laws q) i = some (out, dead (s p)) ∧
      out.size = slots.size ∧ Encoded out (store s p (.occupied q i)) := by
  have inside := (path_covers laws _ positive q p).mp (firstFree_mem s _ p free)
  have ran := (firstVacant slots s encoded _).trans free
  let updated := slots.setIfInBounds p (UInt64.ofNat (i + 1))
  refine ⟨updated, ?_, by simp [updated], ?_, ?_⟩
  · unfold placeWord
    change slotOfWord (words slots) tombstoneWord (walk slots.size (FlatTableSlotOf.classHash laws q)) = some p at ran
    rw [ran]
    change some (updated, words slots p == tombstoneWord) = some (updated, dead (s p))
    simp only [Option.some.injEq, Prod.mk.injEq, true_and]
    rw [encoded.1]
    cases hs : s p with
    | empty =>
      have nonzero : tombstoneWord ≠ 0 := by decide
      exact beq_eq_false_iff_ne.mpr (Ne.symm nonzero)
    | tombstone => exact beq_self_eq_true _
    | occupied k j =>
      have bound := encoded.2 p k j hs
      have h : UInt64.ofNat (j + 1) ≠ tombstoneWord := by
        intro h
        have val := UInt64.toNat_ofNat_of_lt' (show j + 1 < UInt64.size by omega)
        rw [h, tombstoneWord, UInt64.toNat_ofNat_of_lt' (by decide : UInt64.size - 1 < UInt64.size)] at val
        omega
      exact beq_eq_false_iff_ne.mpr h
  · intro a
    by_cases same : a = p
    · subst a
      simp [updated, words, Array.getElem?_setIfInBounds_self_of_lt inside, store, encodeSlot]
    · rw [encode_store]
      simpa [updated, words, same, Array.getElem?_setIfInBounds_ne (Ne.symm same)] using encoded.1 a
  · intro a k j hs
    by_cases same : a = p
    · simp [store, same] at hs
      exact hs.2 ▸ width
    · exact encoded.2 a k j (by simpa [store, same] using hs)

private theorem rebuild_snoc {C : Type} (path : Paths C) (s : Slots C) (entries : List (C × Nat))
    (q : C) (i : Nat) :
    rebuildSlots path s (entries ++ [(q, i)]) =
      (rebuildSlots path s entries).bind fun mid =>
        (firstFree mid (path q)).map fun p => store mid p (.occupied q i) := by
  induction entries generalizing s with
  | nil => cases run : firstFree s (path q) <;> simp [rebuildSlots, run]
  | cons entry rest ih =>
    obtain ⟨k, j⟩ := entry
    simp [rebuildSlots, ih, Option.bind_assoc]

private theorem noRebuiltTombs {C : Type} (path : Paths C) (start built : Slots C)
    (entries : List (C × Nat)) (clean : ∀ a, start a ≠ .tombstone)
    (run : rebuildSlots path start entries = some built) : ∀ a, built a ≠ .tombstone := by
  induction entries generalizing start with
  | nil => simp [rebuildSlots] at run; simpa [← run] using clean
  | cons entry rest ih =>
    obtain ⟨x, i⟩ := entry
    simp only [rebuildSlots, Option.bind_eq_some_iff] at run
    obtain ⟨p, _, after⟩ := run
    apply ih _ _ after
    intro a
    by_cases same : a = p <;> simp [store, same, clean]

private theorem rebuilt (laws : LawfulKeys eq hash) (t : Table K V) (valid : Valid laws t)
    (capacity : Nat) (positive : 0 < capacity) (count : Nat) (inside : count ≤ t.keys.size)
    (width : t.keys.size + 1 < UInt64.size - 1)
    (s : Slots (KeyClass laws))
    (run : rebuildSlots (rawPath laws capacity) (fun _ => .empty)
      (denseRows (rawKey laws (rows t.keys)) count) = some s) :
    ∃ out, rebuildWords capacity t.hashes count = some out ∧ out.size = capacity ∧ Encoded out s := by
  induction count generalizing s with
  | zero =>
    simp [denseRows, rebuildSlots] at run
    subst s
    refine ⟨_, rfl, by simp, ?_, by simp⟩
    intro a
    by_cases inRange : a < capacity <;> simp [words, encodeSlot, inRange]
  | succ n ih =>
    obtain ⟨k, key, cached, _⟩ := valid.raw.dense n (by omega)
    simp only [denseRows, rawKey, key, Option.map_some, Option.toList_some,
      List.map_cons, List.map_nil] at run
    rw [rebuild_snoc] at run
    cases midRan : rebuildSlots (rawPath laws capacity) (fun _ => .empty)
        (denseRows (rawKey laws (rows t.keys)) n) with
    | none => simp [midRan] at run
    | some mid =>
      obtain ⟨arr, result, size, encoding⟩ := ih (by omega) mid midRan
      have freeExists : ∃ p, firstFree mid (rawPath laws capacity (keyClass laws k)) = some p ∧
          store mid p (.occupied (keyClass laws k) n) = s := by
        simpa only [midRan, Option.bind_some, Option.map_eq_some_iff] using run
      obtain ⟨p, free, rfl⟩ := freeExists
      obtain ⟨out, put, outSize, encoded⟩ := placed laws arr mid encoding (keyClass laws k) n p
        (by omega) (by omega) (by simpa [size] using free)
      have h : words t.hashes n = FlatTableSlotOf.classHash laws (keyClass laws k) := by
        change ((rows t.hashes n).getD 0) = hash k
        rw [cached]; rfl
      exact ⟨out, by simp [rebuildWords, result, h, put], outSize.trans size, encoded⟩

-- Constants of the extracted rebuild_capacity and its checked word limit.
def loadParts := 8
def occupiedParts := 7
def growthFactor := 2
def maxLoadCapacity : Nat := 2 ^ 60

def targetCapacity (capacity size tombs : Nat) :=
  if (size + tombs + 1) * loadParts > capacity * occupiedParts then
    if (size + 1) * growthFactor > capacity then capacity * growthFactor else capacity
  else 0

private theorem capacityDecision (capacity size tombs : Nat) (room : size + tombs < capacity)
    (power : capacity.isPowerOfTwo) (limit : capacity ≤ maxLoadCapacity) :
    let target := targetCapacity capacity size tombs
    (target = 0 → size + tombs + 1 < capacity) ∧
    (target ≠ 0 → size + 1 < target ∧ target.isPowerOfTwo ∧ target < UInt64.size) := by
  have max : capacity ≤ 1152921504606846976 := limit
  unfold targetCapacity loadParts occupiedParts growthFactor
  split <;> (try split) <;> simp_all [Nat.isPowerOfTwo_mul_two_of_isPowerOfTwo,
    show UInt64.size = 18446744073709551616 from rfl] <;> omega

noncomputable def prepare (t : Table K V) (target : Nat) :
    Option (Array UInt64 × UInt64 × UInt64) :=
  if target = 0 then some (t.slots, t.tombs, t.mask) else
    (rebuildWords target t.hashes t.keys.size).map fun xs => (xs, 0, UInt64.ofNat target - 1)

noncomputable def insertWith (capacityFor : Nat → Nat → Nat → Nat)
    (laws : LawfulKeys eq hash) (t : Table K V) (k : K) (v : V) :
    Option (Table K V × Option V) := do
  match position laws t k with
  | some i =>
    return ({ t with vals := t.vals.setIfInBounds i v }, t.vals[i]?)
  | none =>
    let target := capacityFor (t.mask+1).toNat t.keys.size t.tombs.toNat
    let (slots, tombs, mask) ← prepare t target
    let (out, consumed) ← placeWord slots (hash k) t.keys.size
    return (⟨t.keys.push k, t.vals.push v, t.hashes.push (hash k), out, mask,
      if consumed then tombs - 1 else tombs⟩, none)

noncomputable abbrev insert := @insertWith K V eq hash targetCapacity

private theorem appendRows (xs : Array α) (x : α) :
    rows (xs.push x) = appendRow (rows xs) xs.size x := by
  funext i
  by_cases same : i = xs.size <;> simp [rows, appendRow, Array.getElem?_push, same]

theorem insert_contract (laws : LawfulKeys eq hash) (t : Table K V) (k : K) (v : V)
    (valid : Valid laws t) (limit : t.slots.size ≤ maxLoadCapacity) :
    ∃ next result, insert laws t k v = some (next, result) ∧ Valid laws next ∧
      lookup laws next k = some v ∧ result = lookup laws t k := by
  have room := space_before_insert valid.raw
  have max : t.slots.size ≤ 1152921504606846976 := limit
  have capFits : t.slots.size < UInt64.size - 1 := by change _ < 18446744073709551615; omega
  have sizeFits : t.keys.size + 1 < UInt64.size - 1 := by omega
  have pos : 0 < t.slots.size := by omega
  have mask : (t.mask + 1).toNat = t.slots.size := by
    rw [valid.mask, UInt64.sub_add_cancel, UInt64.toNat_ofNat_of_lt' valid.representable]
  let target := targetCapacity t.slots.size t.keys.size t.tombs.toNat
  have policy := capacityDecision _ _ _ room valid.power limit
  have model := source_insert_contract valid.raw capFits t.vals valid.values k v target
    policy.1 (fun nonzero => (policy.2 nonzero).1)
  cases found : position laws t k with
  | some i =>
    unfold position at found
    simp only [found] at model
    let next := { t with vals := t.vals.setIfInBounds i v }
    refine ⟨next, t.vals[i]?, by simp [insert, insertWith, position, found, next], ?_, ?_, by simp [lookup, position, found, rows]⟩
    · exact { valid with values := by simpa [next] using valid.values }
    · change (rawPosition laws _ _ _ _ k).bind _ = some v
      rw [found]
      exact model.2.1
  | none =>
    unfold position at found
    simp only [found] at model
    obtain ⟨mid, n, tomb, p, ready, free, index, binding, previous⟩ := model
    have prepared : ∃ (arr : Array UInt64) (tombs mask : UInt64), prepare t target = some (arr, tombs, mask) ∧
        arr.size = n ∧ tombs.toNat = tomb ∧ mask = UInt64.ofNat n - 1 ∧
        n.isPowerOfTwo ∧ n < UInt64.size ∧ 0 < n ∧ Encoded arr mid := by
      by_cases keep : target = 0
      · simp only [preInsert, keep, ite_true, Option.some.injEq, Prod.mk.injEq] at ready
        obtain ⟨rfl, rfl, rfl⟩ := ready
        refine ⟨_, _, _, by simp [prepare, keep], rfl, rfl, valid.mask, valid.power,
          valid.representable, pos, fun a => (encode_checked_slots valid.raw a).symm, ?_⟩
        intro a q j cell
        have h := ((source_index_refines valid.raw).decoded a q j cell).1
        omega
      · have ⟨spare, pow, fit⟩ := policy.2 keep
        simp only [preInsert, keep, ite_false, Option.map_eq_some_iff] at ready
        obtain ⟨built, run, state⟩ := ready
        simp only [Prod.mk.injEq] at state
        obtain ⟨rfl, rfl, rfl⟩ := state
        obtain ⟨arr, done_, width, encoding⟩ := rebuilt laws t valid target (by omega)
          t.keys.size (by omega) sizeFits built run
        exact ⟨_, 0, _, by simp [prepare, keep, done_], width, rfl, rfl, pow, fit, by omega, encoding⟩
    obtain ⟨arr, tombs, maskWord, prepared, width, tombCount, maskEq, power, nFits, nPos, encoding⟩ := prepared
    obtain ⟨out, put, outSize, encoded⟩ := placed laws arr mid encoding (keyClass laws k) t.keys.size p
      sizeFits (by omega) (by simpa [width] using free)
    let consumed := dead (mid p)
    let count := if consumed then tombs - 1 else tombs
    let next : Table K V := ⟨t.keys.push k, t.vals.push v, t.hashes.push (hash k), out, maskWord, count⟩
    have placedWord : placeWord arr (hash k) t.keys.size = some (out, consumed) := put
    have slotSize : out.size = n := outSize.trans width
    have written := funext encoded.1
    have countEq : count.toNat = if consumed then tomb - 1 else tomb := by
      cases deadCell : consumed with
      | false => simp [count, deadCell, tombCount]
      | true =>
        have deadReal : mid p = .tombstone := by
          cases h : mid p <;> simp_all [consumed, dead]
        have tombPositive : 0 < tomb := by
          by_cases keep : target = 0
          · simp only [preInsert, keep, ite_true, Option.some.injEq, Prod.mk.injEq] at ready
            obtain ⟨rfl, rfl, rfl⟩ := ready
            have w := encode_checked_slots valid.raw p
            change decodeSlot laws (rows t.keys) (words t.slots p) = .tombstone at deadReal
            rw [deadReal] at w
            have inRange : p < t.slots.size :=
              (path_covers laws _ pos (keyClass laws k) p).mp (firstFree_mem _ _ p free)
            rw [← valid.raw.tombstones]
            exact List.countP_pos_iff.mpr ⟨p, List.mem_range.mpr inRange, by simp [← w, encodeSlot]⟩
          · -- A freshly rebuilt index contains only empty and occupied slots.
            simp only [preInsert, keep, ite_false, Option.map_eq_some_iff] at ready
            obtain ⟨built, run, state⟩ := ready
            have fresh := noRebuiltTombs _ _ _ _ (by simp) run
            simp only [Prod.mk.injEq] at state
            rw [state.1] at fresh
            exact False.elim (fresh p deadReal)
        have atLeast : 1 ≤ tombs := UInt64.le_iff_toNat_le.mpr (by change 1 ≤ tombs.toNat; omega)
        simp [count, deadCell, UInt64.toNat_sub_of_le _ _ atLeast, tombCount]
    have ak := appendRows t.keys k
    have ah := appendRows t.hashes (hash k)
    rw [valid.hashes] at ah
    refine ⟨next, none, ?_, ?_, ?_, by simp [lookup, position, found]⟩
    · simp only [insert, insertWith, position, found, mask]
      rw [prepared]
      change (do let (out_, dead_) ← placeWord arr (hash k) t.keys.size
                 pure (_, _)) = _
      rw [placedWord]
      rfl
    · refine ⟨slotSize ▸ nFits, slotSize ▸ power, slotSize ▸ maskEq,
        by simp [next, valid.values], by simp [next, valid.hashes], ?_⟩
      simpa only [next, written, ak, ah, slotSize, countEq, Array.size_push, valid.values] using index
    · unfold lookup position
      change (rawPosition laws (words out) (rows (t.keys.push k)) (rows (t.hashes.push (hash k))) out.size k).bind
        (fun j => (t.vals.push v)[j]?) = some v
      rw [written, ak, ah, slotSize]
      exact binding

end Vesper.FlatTableGrowth
