import FlatTableDenseEdits
import Init.Data.Nat.Power2.Bitwise

namespace Vesper.FlatTableSlotOf

open Vesper.FlatTableDenseEdits

variable {K : Type} [DecidableEq K]

-- The numeric slot search stops on empty as a fallback. For an existing
-- entry below, the requested identifier is met before that fallback.
noncomputable def slotOfId (s : Slots K) (id : Nat) : List Nat → Option Nat
  | [] => none
  | a :: rest => match s a with
    | .empty => some a
    | .tombstone => slotOfId s id rest
    | .occupied _ j => if j = id then some a else slotOfId s id rest

theorem slotOf_matches_scan (s : Slots K) (xs : List Nat) (q : K) (id p : Nat)
    (atSlot : s p = .occupied q id)
    (unique : ∀ a k, s a = .occupied k id → a = p)
    (found : probe q (xs.map s) = some id) :
    slotOfId s id xs = some p := by
  induction xs with
  | nil => simp [probe] at found
  | cons a tail ih =>
    cases cell : s a with
    | empty => simp [probe, cell] at found
    | tombstone => simpa [slotOfId, cell] using ih (by simpa [probe, cell] using found)
    | occupied k j =>
      by_cases same : k = q
      · have hj : j = id := by simpa [probe, cell, same] using found
        subst j
        simp [slotOfId, unique a k cell, atSlot]
      · have diff : j ≠ id := by
          intro h
          subst j
          have addr := unique a k cell
          have keyEq : k = q := by simp_all
          exact same keyEq
        simpa [slotOfId, cell, diff] using ih (by simpa [probe, cell, same] using found)

theorem probe_other_tombstone (s : Slots K) (xs : List Nat) (q removed : K) (p i : Nat)
    (different : removed ≠ q) (old : s p = .occupied removed i) :
    probe q (xs.map (store s p .tombstone)) = probe q (xs.map s) := by
  induction xs with
  | nil => simp
  | cons a tail ih =>
    by_cases same : a = p
    · subst a
      simpa [store, old, probe, different] using ih
    · cases hx : s a <;> simp [store, same, hx, probe, ih]

theorem slot_of_moved_tail (s : Slots K) (path : Paths K) (removed moved : K)
    (dead tail hole last : Nat) (valid : Reachable s path) (unique : UniqueEntries s)
    (deadSlot : s dead = .occupied removed hole) (tailSlot : s tail = .occupied moved last)
    (moves : hole ≠ last) :
    slotOfId (store s dead .tombstone) last (path moved) = some tail := by
  have diffAddress : tail ≠ dead := by
    intro eq; subst tail; simp_all
  have diffKey : removed ≠ moved := by
    intro eq; subst moved
    have h1 := valid dead removed hole deadSlot
    have h2 := valid tail removed last tailSlot
    simp_all
  apply slotOf_matches_scan _ _ moved
  · simp [store, diffAddress, tailSlot]
  · intro a k hv
    by_cases ha : a = dead
    · simp [store, ha] at hv
    · exact unique a tail k moved last (by simpa [store, ha] using hv) tailSlot
  · rw [probe_other_tombstone s _ moved removed dead hole diffKey deadSlot]
    exact valid tail moved last tailSlot

-- Every visit happens strictly below a bound representable as u64.
-- Thus the checked loop increment and each wrapping tally increment are
-- both natural increments when the tally is at most the visited count.
theorem counted_increment (count index limit : UInt64)
    (counted : count ≤ index) (more : index < limit) :
    (index + 1).toNat = index.toNat + 1 ∧
    (count + 1).toNat = count.toNat + 1 := by
  have hi := UInt64.lt_iff_toNat_lt.mp more
  have hc := UInt64.le_iff_toNat_le.mp counted
  have max := limit.toNat_lt
  simp only [UInt64.toNat_add, UInt64.toNat_one]
  rw [Nat.mod_eq_of_lt (by omega), Nat.mod_eq_of_lt (by omega)]
  trivial

theorem mask_check (capacity : UInt64) :
    (capacity ≠ 0 ∧ capacity &&& (capacity - 1) = 0) ↔
      capacity.toNat.isPowerOfTwo := by
  rw [← Nat.ne_zero_and_sub_one_eq_zero_iff_isPowerOfTwo]
  constructor
  · rintro ⟨nonzero, h⟩
    have hz : capacity.toNat ≠ 0 := by
      intro e; exact nonzero (UInt64.toNat_inj.mp e)
    have one : (1 : UInt64) ≤ capacity := UInt64.le_iff_toNat_le.mpr
      (Nat.succ_le_of_lt (Nat.pos_of_ne_zero hz))
    have sub := UInt64.toNat_sub_of_le capacity 1 one
    have hn := congrArg UInt64.toNat h
    simp only [UInt64.toNat_and, sub, UInt64.toNat_one, UInt64.toNat_zero] at hn
    exact ⟨hz, hn⟩
  · rintro ⟨nonzero, h⟩
    have pos : 0 < capacity.toNat := Nat.pos_of_ne_zero nonzero
    have one : (1 : UInt64) ≤ capacity := UInt64.le_iff_toNat_le.mpr (Nat.succ_le_of_lt pos)
    have sub := UInt64.toNat_sub_of_le capacity 1 one
    refine ⟨fun e => nonzero (by simp [e]), UInt64.toNat_inj.mp ?_⟩
    simpa only [UInt64.toNat_and, sub, UInt64.toNat_one, UInt64.toNat_zero] using h

theorem masked_home (hash capacity : UInt64) (power : Nat)
    (asPower : capacity.toNat = 2 ^ power) :
    (hash &&& (capacity - 1)).toNat = hash.toNat % capacity.toNat := by
  have pos : 0 < capacity.toNat := asPower ▸ Nat.two_pow_pos power
  have one : (1 : UInt64) ≤ capacity := UInt64.le_iff_toNat_le.mpr (Nat.succ_le_of_lt pos)
  rw [UInt64.toNat_and, UInt64.toNat_sub_of_le capacity 1 one, UInt64.toNat_one]
  simp [asPower]

theorem masked_step (i capacity : UInt64) (power : Nat) (inside : i < capacity)
    (asPower : capacity.toNat = 2 ^ power) :
    ((i + 1) &&& (capacity - 1)).toNat = (i.toNat + 1) % capacity.toNat := by
  rw [masked_home _ _ power asPower, (counted_increment i i capacity (UInt64.le_of_eq rfl) inside).1]

theorem encoded_entry (i capacity : UInt64) (within : i.toNat + 1 < capacity.toNat) :
    (i + 1).toNat = i.toNat + 1 ∧ i + 1 ≠ 0 ∧ i + 1 ≠ UInt64.ofNat (UInt64.size - 1) := by
  have inside : i < capacity := UInt64.lt_iff_toNat_lt.mpr (by omega)
  have value := (counted_increment i i capacity (UInt64.le_of_eq rfl) inside).1
  refine ⟨value, ?_, ?_⟩
  · intro eq
    rw [eq, UInt64.toNat_zero] at value
    omega
  · intro eq
    have cap := capacity.toNat_lt
    change capacity.toNat < UInt64.size at cap
    rw [eq, UInt64.toNat_ofNat_of_lt' (by decide : UInt64.size - 1 < UInt64.size)] at value
    omega

section KeyClasses

variable {Key : Type} {eq : Key → Key → Bool} {hash : Key → UInt64}

-- Hash is the word after mix. The source Hash compatibility clause also
-- implies compatibility after applying the same deterministic mix.
structure LawfulKeys (eq : Key → Key → Bool) (hash : Key → UInt64) : Prop where
  reflexive : ∀ k, eq k k = true
  symmetric : ∀ {k q}, eq k q = true → eq q k = true
  transitive : ∀ {k q r}, eq k q = true → eq q r = true → eq k r = true
  compatible : ∀ {k q}, eq k q = true → hash k = hash q

def keyRelation (laws : LawfulKeys eq hash) : Setoid Key where
  r k q := eq k q = true
  iseqv := ⟨laws.reflexive, laws.symmetric, laws.transitive⟩

instance keyRelationDecidable (laws : LawfulKeys eq hash) :
    DecidableRel (keyRelation laws).r :=
  fun k q => inferInstanceAs (Decidable (eq k q = true))

abbrev KeyClass (laws : LawfulKeys eq hash) := Quotient (keyRelation laws)

def keyClass (laws : LawfulKeys eq hash) (k : Key) : KeyClass laws :=
  Quotient.mk (keyRelation laws) k

def classHash (laws : LawfulKeys eq hash) : KeyClass laws → UInt64 :=
  Quotient.lift hash (fun _ _ equal => laws.compatible equal)

theorem keys_equal (laws : LawfulKeys eq hash) (k q : Key) :
    eq k q = true ↔ keyClass laws k = keyClass laws q :=
  ⟨@Quotient.sound Key (keyRelation laws) k q, @Quotient.exact Key (keyRelation laws) k q⟩

theorem unequal_query (laws : LawfulKeys eq hash) (q k : Key)
    (different : eq q k = false) : keyClass laws q ≠ keyClass laws k := by
  intro equal
  have equalKey := (keys_equal laws q k).mpr equal
  simp [different] at equalKey

def tombstoneWord : UInt64 := UInt64.ofNat (UInt64.size - 1)

def denseIndex (word : UInt64) : Nat := word.toNat - 1

-- When valid, each non-sentinel word names one key in the dense arena.
-- A malformed out-of-range word cannot match any query either, so its
-- decoded state has the same lookup behaviour as a tombstone.
def decodeSlot (laws : LawfulKeys eq hash) (keys : Nat → Option Key)
    (word : UInt64) : Slot (KeyClass laws) :=
  if word = 0 then .empty
  else if word = tombstoneWord then .tombstone
  else match keys (denseIndex word) with
    | none => .tombstone
    | some k => .occupied (keyClass laws k) (denseIndex word)

-- These are the conditions in the production find_slot body. The lean
-- index is natural because slot_of/position decode non-sentinel words.
noncomputable def findRawSlot (eq : Key → Key → Bool) (h : UInt64) (q : Key)
    (slots : Nat → UInt64) (keys : Nat → Option Key) (cached : Nat → UInt64) :
    List Nat → Option Nat
  | [] => none
  | a :: tail =>
    let word := slots a
    if word = 0 then none
    else if word = tombstoneWord || cached (denseIndex word) != h then
      findRawSlot eq h q slots keys cached tail
    else match keys (denseIndex word) with
      | some k => if eq k q then some a else findRawSlot eq h q slots keys cached tail
      | none => findRawSlot eq h q slots keys cached tail

noncomputable def decodedProbe (laws : LawfulKeys eq hash)
    (keys : Nat → Option Key) (slots : Nat → UInt64) (q : Key) (xs : List Nat) : Option Nat :=
  probe (keyClass laws q) (xs.map (fun a => decodeSlot laws keys (slots a)))

theorem raw_position_refines (laws : LawfulKeys eq hash)
    (keys : Nat → Option Key) (slots : Nat → UInt64) (cached : Nat → UInt64)
    (q : Key) (xs : List Nat)
    (indexHash : ∀ i k, keys i = some k → cached i = hash k) :
    (findRawSlot eq (hash q) q slots keys cached xs).map (fun a => denseIndex (slots a)) =
      decodedProbe laws keys slots q xs := by
  classical
  unfold decodedProbe
  induction xs with
  | nil => rfl
  | cons a xs ih =>
    by_cases empty : slots a = 0
    · simp [empty, findRawSlot, decodeSlot, probe]
    by_cases tomb : slots a = tombstoneWord
    · have nonzero : tombstoneWord ≠ 0 := by decide
      simp [nonzero, tomb, findRawSlot, decodeSlot, probe, ih]
    cases cell : keys (denseIndex (slots a)) with
    | none => by_cases h : cached (denseIndex (slots a)) = hash q <;>
        simp [empty, tomb, cell, h, findRawSlot, decodeSlot, probe, ih]
    | some k =>
      have cachedHash := indexHash _ k cell
      by_cases equal : eq k q = true
      · have sameClass := (keys_equal laws k q).mp equal
        have sameHash := laws.compatible equal
        simp [empty, tomb, cell, cachedHash, sameHash, equal, sameClass, findRawSlot, decodeSlot, probe]
      · have otherClass : keyClass laws k ≠ keyClass laws q := fun h => equal ((keys_equal laws k q).mpr h)
        by_cases h : cached (denseIndex (slots a)) = hash q <;>
          simp [empty, tomb, cell, equal, otherClass, h, findRawSlot, decodeSlot, probe, ih]

theorem raw_slot_refines (laws : LawfulKeys eq hash)
    (keys : Nat → Option Key) (slots : Nat → UInt64) (cached : Nat → UInt64)
    (q : Key) (xs : List Nat) (atSlot : Nat)
    (found : findRawSlot eq (hash q) q slots keys cached xs = some atSlot) :
    atSlot ∈ xs ∧ decodeSlot laws keys (slots atSlot) =
      .occupied (keyClass laws q) (denseIndex (slots atSlot)) := by
  induction xs with
  | nil => simp [findRawSlot] at found
  | cons a xs ih =>
    by_cases empty : slots a = 0
    · simp [empty, findRawSlot] at found
    by_cases tomb : slots a = tombstoneWord
    · have nonzero : tombstoneWord ≠ 0 := by decide
      have tail := ih (by simpa [nonzero, tomb, findRawSlot] using found)
      exact ⟨List.mem_cons_of_mem a tail.1, tail.2⟩
    by_cases fresh : cached (denseIndex (slots a)) = hash q
    · cases cell : keys (denseIndex (slots a)) with
      | none =>
        have tail := ih (by simpa [empty, tomb, fresh, cell, findRawSlot] using found)
        exact ⟨List.mem_cons_of_mem a tail.1, tail.2⟩
      | some k =>
        by_cases equal : eq k q = true
        · have chosen : a = atSlot := by simpa [empty, tomb, fresh, cell, equal, findRawSlot] using found
          subst atSlot
          simp [empty, tomb, cell, decodeSlot, (keys_equal laws k q).mp equal]
        · have tail := ih (by simpa [empty, tomb, fresh, cell, equal, findRawSlot] using found)
          exact ⟨List.mem_cons_of_mem a tail.1, tail.2⟩
    · have tail := ih (by simpa [empty, tomb, fresh, findRawSlot] using found)
      exact ⟨List.mem_cons_of_mem a tail.1, tail.2⟩

def appendRow {α : Type} (rows : Nat → Option α) (size : Nat) (value : α) (index : Nat) :=
  if index = size then some value else rows index

def swapPop {α : Type} (rows : Nat → Option α) (hole last index : Nat) :=
  if index < last then if index = hole then rows last else rows index else none

-- Cache consistency is closed under adding the same key and cached word
-- and under moving both stored rows together on deletion.
theorem append_cache (keys : Nat → Option Key) (cached : Nat → Option UInt64)
    (size : Nat) (k : Key) (consistent : ∀ j x, keys j = some x → cached j = some (hash x)) :
    ∀ j x, appendRow keys size k j = some x →
      appendRow cached size (hash k) j = some (hash x) := by
  intro j x hx
  by_cases same : j = size
  · simp [appendRow, same] at hx
    simp [appendRow, same, hx]
  · exact by simpa [appendRow, same] using consistent j x (by simpa [appendRow, same] using hx)

theorem swap_pop_cache (keys : Nat → Option Key) (cached : Nat → Option UInt64)
    (hole last : Nat) (consistent : ∀ j x, keys j = some x → cached j = some (hash x)) :
    ∀ j x, swapPop keys hole last j = some x → swapPop cached hole last j = some (hash x) := by
  intro j x hx
  by_cases bound : j < last
  · by_cases move : j = hole
    · subst j
      simpa [swapPop, bound] using consistent last x (by simpa [swapPop, bound] using hx)
    · simpa [swapPop, bound, move] using consistent j x (by simpa [swapPop, bound, move] using hx)
  · simp [swapPop, bound] at hx

theorem classify_append (laws : LawfulKeys eq hash) (keys : Nat → Option Key)
    (size : Nat) (k : Key) (j : Nat) :
    (appendRow keys size k j).map (keyClass laws) =
      appendRow (fun i => (keys i).map (keyClass laws)) size (keyClass laws k) j := by
  by_cases h : j = size <;> simp [appendRow, h]

theorem classify_swap_pop (laws : LawfulKeys eq hash) (keys : Nat → Option Key)
    (hole last j : Nat) :
    (swapPop keys hole last j).map (keyClass laws) =
      swapPop (fun i => (keys i).map (keyClass laws)) hole last j := by
  by_cases m : j = hole
  · subst j
    by_cases h : hole < last <;> simp [swapPop, h]
  · by_cases h : j < last <;> simp [swapPop, h, m]

end KeyClasses

end Vesper.FlatTableSlotOf
