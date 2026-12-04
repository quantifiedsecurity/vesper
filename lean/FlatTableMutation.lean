import FlatTableSourceIndex

namespace Vesper.FlatTableMutation

open FlatTableSlotOf FlatTableSourceIndex

structure Table (K V : Type) where
  keys : Array K
  vals : Array V
  hashes : Array UInt64
  slots : Array UInt64
  mask : UInt64
  tombs : UInt64

variable {K V : Type} {eq : K → K → Bool} {hash : K → UInt64}

def rows (xs : Array α) (i : Nat) := xs[i]?
def words (xs : Array UInt64) (i : Nat) := xs[i]?.getD 0

structure Valid (laws : LawfulKeys eq hash) (s : Table K V) : Prop where
  representable : s.slots.size < UInt64.size
  power : s.slots.size.isPowerOfTwo
  mask : s.mask = UInt64.ofNat s.slots.size - 1
  values : s.vals.size = s.keys.size
  hashes : s.hashes.size = s.keys.size
  raw : RawChecked laws (words s.slots) (rows s.keys) (rows s.hashes)
    s.slots.size s.keys.size s.tombs.toNat

noncomputable def position (laws : LawfulKeys eq hash) (s : Table K V) :=
  rawPosition laws (words s.slots) (rows s.keys) (rows s.hashes) s.slots.size

noncomputable def lookup (laws : LawfulKeys eq hash) (s : Table K V) (q : K) :=
  (position laws s q).bind (rows s.vals)

-- keys and hashes move the last row before popping; the affine payload
-- moves out of pop before replacing the removed row.
def editRows (xs : Array α) (hole last : Nat) :=
  if hole = last then xs.pop else
    match xs[last]? with
    | none => xs.pop
    | some x => (xs.setIfInBounds hole x).pop

def editValues (xs : Array α) (hole last : Nat) :=
  if hole = last then xs.pop else
    match xs.back? with
    | none => xs.pop
    | some x => xs.pop.setIfInBounds hole x

theorem dense_edits (xs : Array α) (hole last : Nat)
    (bound : hole ≤ last) (count : xs.size = last + 1) :
    (editRows xs hole last).size = last ∧ (editValues xs hole last).size = last ∧
    rows (editRows xs hole last) = swapPop (rows xs) hole last ∧
    rows (editValues xs hole last) = swapPop (rows xs) hole last := by
  have fits : last < xs.size := by omega
  have get : xs[last]? = some xs[last] := by simp [fits]
  have back : xs.back? = some xs[last] := by rw [Array.back?_eq_getElem?, count]; exact get
  by_cases same : hole = last
  · subst hole
    simp only [editRows, editValues, ite_true, Array.size_pop, count, Nat.add_sub_cancel, true_and]
    apply And.intro <;> funext i <;> simp only [rows, swapPop, Array.getElem?_pop, count, Nat.add_sub_cancel]
      <;> split <;> simp_all
  · have before : hole < last := by omega
    simp only [editRows, editValues, same, ite_false, get, back, Array.size_pop,
      Array.size_setIfInBounds, count, Nat.add_sub_cancel, true_and]
    apply And.intro <;> funext i <;>
      simp only [rows, swapPop, Array.getElem?_pop, Array.getElem?_setIfInBounds,
        Array.size_pop, Array.size_setIfInBounds, count, Nat.add_sub_cancel] <;> grind

private theorem wordWrite (xs : Array UInt64) (a : Nat) (v : UInt64) (inside : a < xs.size) :
    words (xs.setIfInBounds a v) = fun j => if j = a then v else words xs j := by
  funext j
  by_cases same : j = a
  · subst j
    simp [words, Array.getElem?_setIfInBounds_self_of_lt inside]
  · simp [words, same, Array.getElem?_setIfInBounds_ne (Ne.symm same)]

def walk (capacity : Nat) (h : UInt64) :=
  (List.range capacity).map fun d => ((h.toNat % capacity) + d) % capacity

noncomputable def findWord (t : Table K V) (eq : K → K → Bool) (k : K) (h : UInt64) :=
  ((findRawSlot eq h k (words t.slots) (rows t.keys) (words t.hashes)
    (walk t.slots.size h)).map UInt64.ofNat).getD tombstoneWord

theorem find_word_absent (laws : LawfulKeys eq hash) (t : Table K V) (k : K)
    (miss : rawFind laws (words t.slots) (rows t.keys) (rows t.hashes) t.slots.size k = none) :
    findWord t eq k (hash k) = tombstoneWord := by
  change (Option.map _ (rawFind laws (words t.slots) (rows t.keys) (rows t.hashes) t.slots.size k)).getD _ = _
  rw [miss]
  rfl

-- Normalise the source driver's sentinel comparison, its fallback-1 slot
-- read, and both wrapping decrements. The surrounding phases use the
-- natural-index view of these same values.
theorem find_word_hit (laws : LawfulKeys eq hash) (t : Table K V) (k : K) (p : Nat)
    (valid : Valid laws t)
    (hit : rawFind laws (words t.slots) (rows t.keys) (rows t.hashes) t.slots.size k = some p) :
    let word := findWord t eq k (hash k)
    word ≠ tombstoneWord ∧ word.toNat = p ∧
      ((t.slots[word.toNat]?.getD 1) - 1).toNat = denseIndex (words t.slots p) ∧
      (UInt64.ofNat t.keys.size - 1).toNat = t.keys.size - 1 := by
  obtain ⟨mem, cell⟩ := raw_slot_refines laws (rows t.keys) (words t.slots) (words t.hashes) k _ p hit
  have room := space_before_insert valid.raw
  have cap := valid.representable
  have inside := (path_covers laws _ (by omega) (keyClass laws k) p).mp mem
  have address := UInt64.toNat_ofNat_of_lt' (show p < UInt64.size by omega)
  have wordEq : findWord t eq k (hash k) = UInt64.ofNat p := by
    change (Option.map _ (rawFind laws (words t.slots) (rows t.keys) (rows t.hashes) t.slots.size k)).getD _ = _
    rw [hit]; rfl
  dsimp only; rw [wordEq, address]
  have live : denseIndex (words t.slots p) < t.keys.size := ((source_index_refines valid.raw).decoded _ _ _ cell).1
  have nonzero : words t.slots p ≠ 0 := by
    intro h
    simp [decodeSlot, h] at cell
  have lower : 1 ≤ words t.slots p := UInt64.le_iff_toNat_le.mpr (by
    change 0 < (words t.slots p).toNat
    exact Nat.pos_of_ne_zero (fun h => nonzero (UInt64.toNat_inj.mp h)))
  have size := UInt64.toNat_ofNat_of_lt' (show t.keys.size < UInt64.size by omega)
  refine ⟨?_, rfl, ?_, ?_⟩
  · intro h
    rw [h, tombstoneWord, UInt64.toNat_ofNat_of_lt' (by decide : UInt64.size - 1 < UInt64.size)] at address
    omega
  · have same : (t.slots[p]?.getD 1) = words t.slots p := by simp [words, inside]
    rw [same, UInt64.toNat_sub_of_le _ _ lower]
    rfl
  · rw [UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr (by rw [size]; change 1 ≤ t.keys.size; omega)), size]
    rfl

private theorem slotOfWord_mem (slots : Nat → UInt64) (wanted : UInt64) (xs : List Nat) (p : Nat)
    (found : slotOfWord slots wanted xs = some p) : p ∈ xs := by
  induction xs with
  | nil => simp [slotOfWord] at found
  | cons a rest ih =>
    unfold slotOfWord at found
    split at found
    · simp_all
    · exact List.mem_cons_of_mem _ (ih found)

-- None on the outer option represents exhausting a bounded probe.
-- The theorem below derives that this is unreachable on valid inputs.
noncomputable def editedSlots (s : Table K V) (removed hole last : Nat) := do
  let marked := s.slots.setIfInBounds removed tombstoneWord
  if hole = last then some marked else
    let tail ← slotOfWord (words marked) (UInt64.ofNat (last + 1)) (walk s.slots.size (words s.hashes last))
    pure (marked.setIfInBounds tail (UInt64.ofNat (hole + 1)))

noncomputable def removeWith (editSlots : Table K V → Nat → Nat → Nat → Option (Array UInt64))
    (laws : LawfulKeys eq hash) (s : Table K V) (k : K) :
    Option (Table K V × Option V) := do
  let some removed := rawFind laws (words s.slots) (rows s.keys) (rows s.hashes) s.slots.size k
    | return (s, none)
  let hole := denseIndex (words s.slots removed)
  let last := s.keys.size - 1
  let nextSlots ← editSlots s removed hole last
  return ({ s with keys := editRows s.keys hole last, hashes := editRows s.hashes hole last,
                   vals := editValues s.vals hole last, slots := nextSlots, tombs := s.tombs + 1 },
          s.vals[hole]?)

noncomputable abbrev remove := @removeWith K V eq hash editedSlots

theorem remove_contract (laws : LawfulKeys eq hash) (s : Table K V) (k : K) (valid : Valid laws s) :
    ∃ next result, remove laws s k = some (next, result) ∧ Valid laws next ∧
      position laws next k = none ∧ result = lookup laws s k ∧
      ∀ q, eq q k = false → lookup laws next q = lookup laws s q := by
  let find := rawFind laws (words s.slots) (rows s.keys) (rows s.hashes) s.slots.size k
  have model := source_remove_contract valid.raw valid.representable (rows s.vals) k
  cases found : find with
  | none =>
    unfold find at found
    simp only [found] at model
    exact ⟨s, none, by simp [remove, removeWith, found], valid, model.1, model.2, fun _ _ => rfl⟩
  | some removed =>
    unfold find at found
    simp only [found] at model
    obtain ⟨tail, moved, cached, search, index, absent, previous, others⟩ := model
    let last := s.keys.size - 1
    let hole := denseIndex (words s.slots removed)
    let marked := s.slots.setIfInBounds removed tombstoneWord
    let slots := if hole = last then marked else marked.setIfInBounds tail (UInt64.ofNat (hole + 1))
    let next : Table K V := { s with keys := editRows s.keys hole last, hashes := editRows s.hashes hole last,
                                     vals := editValues s.vals hole last, slots := slots, tombs := s.tombs + 1 }
    obtain ⟨mem, cell⟩ := raw_slot_refines laws (rows s.keys) (words s.slots)
      (fun j => ((rows s.hashes) j).getD 0) k _ removed found
    have room := space_before_insert valid.raw
    have pos : 0 < s.slots.size := by omega
    have inside := (path_covers laws _ pos (keyClass laws k) removed).mp mem
    have live : hole < s.keys.size := ((source_index_refines valid.raw).decoded _ _ _ cell).1
    have count : s.keys.size = last + 1 := by dsimp [last]; omega
    have bound : hole ≤ last := by omega
    have readMarked := wordWrite s.slots removed tombstoneWord inside
    have cachedPath : walk s.slots.size (words s.hashes last) = rawPath laws s.slots.size moved := by
      change walk s.slots.size (((rows s.hashes) last).getD 0) = _
      rw [cached]
      rfl
    have ran (distinct : hole ≠ last) :
        slotOfWord (words marked) (UInt64.ofNat (last + 1)) (walk s.slots.size (words s.hashes last)) = some tail := by
      rw [cachedPath]
      change slotOfWord (words (s.slots.setIfInBounds removed tombstoneWord)) _ _ = _
      rw [readMarked]
      exact search distinct
    have written : words slots = removalWords (words s.slots) removed tail hole last := by
      by_cases same : hole = last
      · funext a
        simpa only [slots, same, ite_true, removalWords] using congrFun readMarked a
      · have inWalk := slotOfWord_mem _ _ _ tail (ran same)
        rw [cachedPath] at inWalk
        have tailBound := (path_covers laws _ pos moved tail).mp inWalk
        have after := wordWrite marked tail (UInt64.ofNat (hole + 1)) (by simpa [marked] using tailBound)
        funext a
        simpa only [slots, same, ite_false, removalWords, marked, readMarked] using congrFun after a
    have keyEdit := dense_edits s.keys hole last bound count
    have hashEdit := dense_edits s.hashes hole last bound (valid.hashes.trans count)
    have valEdit := dense_edits s.vals hole last bound (valid.values.trans count)
    have width : slots.size = s.slots.size := by unfold slots; split <;> simp [marked]
    have tombCount : (s.tombs + 1).toNat = s.tombs.toNat + 1 := by
      have cap := valid.representable
      have positiveSize : 0 < s.keys.size := by omega
      rw [UInt64.toNat_add, UInt64.toNat_one]
      exact Nat.mod_eq_of_lt (show s.tombs.toNat + 1 < UInt64.size by omega)
    refine ⟨next, s.vals[hole]?, ?_, ?_, ?_, previous, ?_⟩
    · have slotEdit : editedSlots s removed hole last = some slots := by
        by_cases same : hole = last
        · simp [editedSlots, slots, same, marked]
        · simp only [editedSlots, same, ite_false, slots]
          rw [show slotOfWord _ _ _ = some tail from ran same]
          rfl
      simp only [remove, removeWith, found]
      rw [slotEdit]
      rfl
    · refine ⟨width ▸ valid.representable, width ▸ valid.power, width ▸ valid.mask,
        valEdit.2.1.trans keyEdit.1.symm, hashEdit.1.trans keyEdit.1.symm, ?_⟩
      simpa only [next, written, keyEdit.2.2.1, hashEdit.2.2.1, width, keyEdit.1, tombCount] using
        (show RawChecked laws (removalWords (words s.slots) removed tail hole last)
          (swapPop (rows s.keys) hole last) (swapPop (rows s.hashes) hole last) s.slots.size last
          (s.tombs.toNat + 1) from index)
    · simpa only [position, next, written, keyEdit.2.2.1, hashEdit.2.2.1, width] using absent
    · intro q different
      simpa only [lookup, position, next, written, keyEdit.2.2.1, hashEdit.2.2.1, valEdit.2.2.2, width] using others q different

end Vesper.FlatTableMutation
