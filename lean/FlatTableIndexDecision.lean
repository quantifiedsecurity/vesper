import FlatTableMutation

namespace Vesper.FlatTableIndexDecision

open FlatTableSlotOf FlatTableSourceIndex FlatTableMutation

variable {K V : Type} {eq : K → K → Bool} {hash : K → UInt64}

-- The slot loop has two wrapping word counters, a sticky empty flag, and
-- an early false return for a live encoding past the dense array.
noncomputable def slotLoop (read : Nat → UInt64) (size tombs : UInt64) :
    List Nat → Bool → UInt64 → UInt64 → Bool
  | [], empty, live, dead => empty && live == size && dead == tombs
  | a :: rest, empty, live, dead =>
    let word := read a
    if word == 0 then slotLoop read size tombs rest true live dead
    else if word == tombstoneWord then slotLoop read size tombs rest empty live (dead + 1)
    else if word > size then false
    else slotLoop read size tombs rest empty (live + 1) dead

private theorem slotLoop_iff (read : Nat → UInt64) (size tombs : UInt64)
    (xs : List Nat) (e : Bool) (l d : UInt64) :
    slotLoop read size tombs xs e l d = true ↔
      (∀ a ∈ xs, occupiedWord (read a) = true → read a ≤ size) ∧
      (e = true ∨ ∃ a ∈ xs, read a = 0) ∧
      l + UInt64.ofNat (xs.countP fun a => occupiedWord (read a)) = size ∧
      d + UInt64.ofNat (xs.countP fun a => read a == tombstoneWord) = tombs := by
  induction xs generalizing e l d with
  | nil => simp [slotLoop, and_assoc]
  | cons a xs ih =>
    have zero : (0 : UInt64) ≠ tombstoneWord := by decide
    by_cases empty : read a = 0
    · simp [slotLoop, empty, zero, ih, occupiedWord]
    by_cases tomb : read a = tombstoneWord
    · simp [slotLoop, tomb, Ne.symm zero, ih, occupiedWord, UInt64.add_assoc, UInt64.add_comm]
    by_cases large : size < read a
    · simp [slotLoop, empty, tomb, large, occupiedWord, UInt64.not_le.mpr large]
    · have le : read a ≤ size := UInt64.le_iff_toNat_le.mpr (by
        rw [UInt64.lt_iff_toNat_lt] at large
        omega)
      simp [slotLoop, empty, tomb, large, le, ih, occupiedWord, UInt64.add_assoc, UInt64.add_comm]

def header (cap size vals hashes mask : UInt64) :=
  !(cap == 0 || (cap &&& (cap - 1)) != 0 || mask != cap - 1 || vals != size || hashes != size)

-- The production position uses the all-ones word for absence. A successful
-- address names a live slot, whose encoded index is one greater than its row.
noncomputable def positionWord (laws : LawfulKeys eq hash) (s : Table K V) (k : K) : UInt64 :=
  ((position laws s k).map UInt64.ofNat).getD tombstoneWord

noncomputable def address (mask h : UInt64) : Nat → UInt64
  | 0 => h &&& mask
  | d + 1 => (address mask h d + 1) &&& mask

private theorem address_eq (cap h : UInt64) (power : Nat) (hc : cap.toNat = 2 ^ power)
    (d : Nat) :
    (address (cap - 1) h d).toNat = (h.toNat % cap.toNat + d) % cap.toNat := by
  induction d with
  | zero => simp [address, masked_home _ _ _ hc]
  | succ d ih =>
    have pos : 0 < cap.toNat := hc ▸ Nat.two_pow_pos power
    have bound : address (cap - 1) h d < cap := UInt64.lt_iff_toNat_lt.mpr (ih ▸ Nat.mod_lt _ pos)
    rw [address, masked_step _ _ _ bound hc, ih, Nat.mod_add_mod]
    simp only [Nat.add_assoc]

noncomputable def physicalPath (s : Table K V) (h : UInt64) :=
  (List.range s.slots.size).map fun d => (address s.mask h d).toNat

theorem physical_path_eq (laws : LawfulKeys eq hash) (s : Table K V) (k : K)
    (cap : s.slots.size < UInt64.size) (power : s.slots.size.isPowerOfTwo)
    (mask : s.mask = UInt64.ofNat s.slots.size - 1) :
    physicalPath s (hash k) = rawPath laws s.slots.size (keyClass laws k) := by
  obtain ⟨p, hp⟩ := power
  have cast := UInt64.toNat_ofNat_of_lt' cap
  have hc : (UInt64.ofNat s.slots.size).toNat = 2^p := cast.trans hp
  simp [physicalPath, rawPath, FlatTableDenseEdits.cyclePath, mask,
    address_eq _ _ p hc, cast, classHash, keyClass]
  intros; rfl

-- A miss in find_slot stops at zero before the bounded physical walk runs
-- out. Thus the finite list interpretation covers the production loop.
theorem physical_walk_contains_empty (laws : LawfulKeys eq hash) (s : Table K V) (k : K)
    (cap : s.slots.size < UInt64.size) (power : s.slots.size.isPowerOfTwo)
    (mask : s.mask = UInt64.ofNat s.slots.size - 1)
    (empty : ∃ a < s.slots.size, words s.slots a = 0) :
    ∃ a ∈ physicalPath s (hash k), words s.slots a = 0 := by
  obtain ⟨a, ha, zero⟩ := empty
  rw [physical_path_eq laws s k cap power mask]
  exact ⟨a, (path_covers laws _ (by omega) _ a).mpr ha, zero⟩

-- Natural exhaustion cannot stand in for divergence: after a physical zero
-- is in the prefix, *every* continuation of the search gives the same answer.
private theorem find_stops_at_empty (h : UInt64) (q : K) (slots : Nat → UInt64)
    (keys : Nat → Option K) (cached : Nat → UInt64) (xs more : List Nat)
    (empty : ∃ a ∈ xs, slots a = 0) :
    findRawSlot eq h q slots keys cached (xs ++ more) = findRawSlot eq h q slots keys cached xs := by
  induction xs with
  | nil => simp at empty
  | cons x xs ih =>
    simp only [List.cons_append, findRawSlot]
    by_cases zero : slots x = 0
    · simp [zero]
    obtain ⟨a, ha, hz⟩ := empty
    have tail : a ∈ xs := (List.mem_cons.mp ha).resolve_left (fun same => zero (same ▸ hz))
    rw [ih ⟨a, tail, hz⟩]

theorem physical_search_stops (laws : LawfulKeys eq hash) (s : Table K V) (k : K) (more : List Nat)
    (cap : s.slots.size < UInt64.size) (power : s.slots.size.isPowerOfTwo)
    (mask : s.mask = UInt64.ofNat s.slots.size - 1) (empty : ∃ a < s.slots.size, words s.slots a = 0) :
    findRawSlot eq (hash k) k (words s.slots) (rows s.keys) (words s.hashes)
        (physicalPath s (hash k) ++ more) =
      findRawSlot eq (hash k) k (words s.slots) (rows s.keys) (words s.hashes) (physicalPath s (hash k)) :=
  find_stops_at_empty _ _ _ _ _ _ _ (physical_walk_contains_empty laws s k cap power mask empty)

private theorem find_hit (h : UInt64) (q : K) (slots : Nat → UInt64)
    (keys : Nat → Option K) (cached : Nat → UInt64) (xs : List Nat) (a : Nat)
    (found : findRawSlot eq h q slots keys cached xs = some a) : a ∈ xs ∧ slots a ≠ 0 := by
  induction xs with
  | nil => simp [findRawSlot] at found
  | cons x xs ih =>
    simp only [findRawSlot] at found
    split at found
    · contradiction
    · rename_i nonempty
      have rest (hit : findRawSlot eq h q slots keys cached xs = some a) :
          a ∈ x :: xs ∧ slots a ≠ 0 := ⟨List.mem_cons_of_mem _ (ih hit).1, (ih hit).2⟩
      split at found
      · exact rest found
      · split at found
        · split at found
          · cases found; exact ⟨List.mem_cons_self, nonempty⟩
          · exact rest found
        · exact rest found

noncomputable def physicalPosition (s : Table K V) (eq : K → K → Bool) (hash : K → UInt64)
    (k : K) : UInt64 :=
  let hit := findRawSlot eq (hash k) k (words s.slots) (rows s.keys)
      (fun j => (rows s.hashes j).getD 0) (physicalPath s (hash k))
  let slot := (hit.map UInt64.ofNat).getD tombstoneWord
  if slot == tombstoneWord then tombstoneWord else (s.slots[slot.toNat]?).getD 1 - 1

theorem physical_position_eq (laws : LawfulKeys eq hash) (s : Table K V) (k : K)
    (cap : s.slots.size < UInt64.size) (power : s.slots.size.isPowerOfTwo)
    (mask : s.mask = UInt64.ofNat s.slots.size - 1) :
    physicalPosition s eq hash k = positionWord laws s k := by
  unfold physicalPosition positionWord position rawPosition rawFind
  rw [physical_path_eq laws s k cap power mask]
  cases found : findRawSlot eq (hash k) k (words s.slots) (rows s.keys)
      (fun j => (rows s.hashes j).getD 0) (rawPath laws s.slots.size (keyClass laws k)) with
  | none => simp
  | some a =>
    have hit := find_hit _ _ _ _ _ _ _ found
    obtain ⟨p, hp⟩ := power
    have pos : 0 < s.slots.size := hp ▸ Nat.two_pow_pos p
    have inside := (path_covers laws _ pos _ a).mp hit.1
    have cast := UInt64.toNat_ofNat_of_lt' (show a < UInt64.size by omega)
    have notTomb : UInt64.ofNat a ≠ tombstoneWord := by
      intro same
      have := congrArg UInt64.toNat same
      rw [cast, tombstoneWord, UInt64.toNat_ofNat_of_lt' (by decide)] at this
      omega
    have nonzero := hit.2
    simp [words, inside] at nonzero
    have positive : 0 < s.slots[a].toNat := Nat.pos_of_ne_zero (fun hz => nonzero (UInt64.toNat_inj.mp hz))
    have sub := UInt64.toNat_sub_of_le s.slots[a] 1 (UInt64.le_iff_toNat_le.mpr positive)
    simp [notTomb, cast, inside, denseIndex, words]
    simp only [UInt64.toNat_one] at sub
    rw [← sub, UInt64.ofNat_toNat]

noncomputable def denseOK (laws : LawfulKeys eq hash) (s : Table K V) (i : Nat) : Bool :=
  match s.keys[i]? with
  | none => false
  | some k => s.hashes[i]? == some (hash k) && positionWord laws s k == UInt64.ofNat i

noncomputable def indexValid (laws : LawfulKeys eq hash) (s : Table K V) : Bool :=
  let cap := UInt64.ofNat s.slots.size
  let size := UInt64.ofNat s.keys.size
  header cap size (UInt64.ofNat s.vals.size) (UInt64.ofNat s.hashes.size) s.mask &&
    slotLoop (words s.slots) size s.tombs (List.range s.slots.size) false 0 0 &&
    (List.range s.keys.size).all (denseOK laws s)

private theorem cast_eq {a b : Nat} (ha : a < UInt64.size) (hb : b < UInt64.size) :
    UInt64.ofNat a = UInt64.ofNat b ↔ a = b := by
  rw [← UInt64.toNat_inj, UInt64.toNat_ofNat_of_lt' ha, UInt64.toNat_ofNat_of_lt' hb]

private theorem dense_word_iff (laws : LawfulKeys eq hash) (s : Table K V) (k : K) (i : Nat)
    (bound : i < UInt64.size - 1) :
    positionWord laws s k = UInt64.ofNat i ↔ position laws s k = some i := by
  unfold positionWord position rawPosition
  cases found : rawFind laws (words s.slots) (rows s.keys) (rows s.hashes) s.slots.size k with
  | none =>
    constructor
    · intro same
      have equal := (cast_eq (by decide : UInt64.size - 1 < UInt64.size) (by omega : i < UInt64.size)).mp same
      omega
    · intro impossible; cases impossible
  | some a =>
    have fits : denseIndex (words s.slots a) < UInt64.size := by
      have := (words s.slots a).toNat_lt
      unfold denseIndex
      change _ < 18446744073709551616
      omega
    simp [cast_eq fits (by omega : i < UInt64.size)]

private theorem dense_loop_iff (laws : LawfulKeys eq hash) (s : Table K V)
    (size : s.keys.size < UInt64.size) :
    (List.range s.keys.size).all (denseOK laws s) = true ↔
      ∀ i, i < s.keys.size → ∃ k, rows s.keys i = some k ∧ rows s.hashes i = some (hash k) ∧
        position laws s k = some i := by
  simp only [List.all_eq_true, List.mem_range]
  apply forall_congr'; intro i
  apply forall_congr'; intro hi
  cases key : s.keys[i]? with
  | none => simp [denseOK, rows, key]
  | some k => simp [denseOK, rows, key, dense_word_iff laws s k i (by omega)]

-- Allocation lengths are represented by the runtime's u64. No invariant
-- on table *contents*, key uniqueness, or hash cache is a premise here.
theorem index_valid_iff (laws : LawfulKeys eq hash) (s : Table K V)
    (cap : s.slots.size < UInt64.size) (keys : s.keys.size < UInt64.size)
    (vals : s.vals.size < UInt64.size) (hashes : s.hashes.size < UInt64.size) :
    indexValid laws s = true ↔ Valid laws s := by
  have word : (UInt64.ofNat s.slots.size).toNat = s.slots.size := UInt64.toNat_ofNat_of_lt' cap
  have power := (mask_check (UInt64.ofNat s.slots.size))
  rw [word] at power
  have encodeSize (x : UInt64) : x ≤ UInt64.ofNat s.keys.size ↔ x.toNat ≤ s.keys.size := by
    rw [UInt64.le_iff_toNat_le, UInt64.toNat_ofNat_of_lt' keys]
  have bounded (p : Nat → Bool) : (List.range s.slots.size).countP p < UInt64.size := by
    have h := List.countP_le_length (p := p) (l := List.range s.slots.size)
    simp only [List.length_range] at h
    omega
  have live := cast_eq (bounded fun a => occupiedWord (words s.slots a)) keys
  have dead (n : Nat) (h : n < UInt64.size) :
      UInt64.ofNat n = s.tombs ↔ n = s.tombs.toNat := by
    rw [← UInt64.toNat_inj, UInt64.toNat_ofNat_of_lt' h]
  simp only [indexValid, Bool.and_eq_true, header, Bool.not_eq_true', Bool.or_eq_false_iff,
    beq_eq_false_iff_ne, bne_eq_false_iff_eq, slotLoop_iff, List.mem_range,
    Bool.false_eq_true, false_or, UInt64.zero_add, encodeSize, live,
    dead _ (bounded _), cast_eq vals keys, cast_eq hashes keys, dense_loop_iff laws s keys]
  constructor
  · rintro ⟨⟨⟨⟨⟨⟨nonzero, bit⟩, mask⟩, values⟩, lengths⟩, encoded, empty, count, tombs⟩, dense⟩
    refine ⟨cap, power.mp ⟨nonzero, bit⟩, mask, values, lengths, ?_⟩
    refine ⟨?_, ?_, encoded, empty, count, tombs, dense⟩
    · intro a ha; simp [words, Array.getElem?_eq_none ha]
    · intro i hi; exact Array.getElem?_eq_none hi
  · intro valid
    obtain ⟨nonzero, bit⟩ := power.mpr valid.power
    exact ⟨⟨⟨⟨⟨⟨nonzero, bit⟩, valid.mask⟩, valid.values⟩, valid.hashes⟩,
      valid.raw.encoded, valid.raw.empty, valid.raw.occupied, valid.raw.tombstones⟩, valid.raw.dense⟩

noncomputable def physicalDenseOK (s : Table K V) (eq : K → K → Bool)
    (hash : K → UInt64) (i : Nat) : Bool :=
  match s.keys[i]? with
  | none => false
  | some k => s.hashes[i]? == some (hash k) && physicalPosition s eq hash k == UInt64.ofNat i

noncomputable def physicalCheck (s : Table K V) (eq : K → K → Bool) (hash : K → UInt64) : Bool :=
  let cap := UInt64.ofNat s.slots.size
  let size := UInt64.ofNat s.keys.size
  header cap size (UInt64.ofNat s.vals.size) (UInt64.ofNat s.hashes.size) s.mask &&
    slotLoop (words s.slots) size s.tombs (List.range cap.toNat) false 0 0 &&
    (List.range size.toNat).all (physicalDenseOK s eq hash)

theorem physical_check_iff (laws : LawfulKeys eq hash) (s : Table K V)
    (cap : s.slots.size < UInt64.size) (keys : s.keys.size < UInt64.size)
    (vals : s.vals.size < UInt64.size) (hashes : s.hashes.size < UInt64.size) :
    physicalCheck s eq hash = true ↔ Valid laws s := by
  rw [← index_valid_iff laws s cap keys vals hashes]
  simp only [physicalCheck, indexValid, UInt64.toNat_ofNat_of_lt' cap, UInt64.toNat_ofNat_of_lt' keys]
  generalize guard : header _ _ _ _ _ = ok
  cases ok with
  | false => simp
  | true =>
    simp only [header, Bool.not_eq_true', Bool.or_eq_false_iff, beq_eq_false_iff_ne, bne_eq_false_iff_eq] at guard
    have pow := (mask_check _).mp guard.1.1.1
    rw [UInt64.toNat_ofNat_of_lt' cap] at pow
    have agree : physicalDenseOK s eq hash = denseOK laws s := by
      funext i
      unfold physicalDenseOK denseOK
      cases s.keys[i]? <;> simp [physical_position_eq laws s _ cap pow guard.1.1.2]
    rw [agree]

end Vesper.FlatTableIndexDecision
