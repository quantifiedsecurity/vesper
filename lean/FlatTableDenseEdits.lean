import Std
import Init.Data.Nat.Bitwise.Lemmas
import Init.Data.List.Perm
import Init.Data.List.Range

/-! The dense value and index edits of FlatTable, using mathematical indices.
Keys here are equivalence classes of the lawful key equality. A position
denotes the result of probing, with the missing sentinel represented by none. -/
noncomputable section

namespace Vesper.FlatTableDenseEdits

variable {K V : Type} [DecidableEq K]

structure Dense (K V : Type) where
  size : Nat
  position : K → Option Nat
  value : Nat → Option V

def lookup (t : Dense K V) (q : K) := (t.position q).bind t.value

def set (t : Dense K V) (k : K) (v : V) : Dense K V × Option V :=
  let old := t.position k
  let i := old.getD t.size
  (⟨if old.isSome then t.size else t.size + 1,
    fun q => if q = k then some i else t.position q,
    fun j => if j = i then some v else t.value j⟩, old.bind t.value)

theorem set_binding (t : Dense K V) (k : K) (v : V) :
    lookup (set t k v).1 k = some v ∧ (set t k v).2 = lookup t k := by
  simp [set, lookup]

-- Replace the removed key's position with the last entry, then pop the tail.
def erase (t : Dense K V) (k : K) : Dense K V × Option V :=
  match t.position k with
  | none => (t, none)
  | some hole =>
    let last := t.size - 1
    (⟨last,
      fun q => if q = k then none else (t.position q).map fun j => if j = last then hole else j,
      fun j => if j = last then none else if j = hole then t.value last else t.value j⟩,
      if hole = last then t.value last else t.value hole)

theorem erase_returns_binding (t : Dense K V) (k : K) :
    (erase t k).2 = lookup t k := by
  unfold erase lookup
  split
  · simp_all
  · rename_i i hi
    by_cases last : i = t.size - 1 <;> simp_all

theorem erase_absent (t : Dense K V) (k : K) : lookup (erase t k).1 k = none := by
  unfold erase lookup
  split <;> simp_all

-- Uniqueness follows from a one-to-one correspondence of occupied slots
-- with dense entries and lawful key equality. No equality on values is used.
theorem erase_preserves_other (t : Dense K V) (k q : K) (hne : q ≠ k)
    (unique : ∀ {a b i}, t.position a = some i → t.position b = some i → a = b) :
    lookup (erase t k).1 q = lookup t q := by
  unfold erase lookup
  split
  · rfl
  · rename_i hole hk
    cases hq : t.position q with
    | none => simp [hne, hq]
    | some j =>
      have apart : j ≠ hole := by
        intro eq
        apply hne
        exact unique (eq ▸ hq) hk
      by_cases isLast : j = t.size - 1
      · have other : hole ≠ t.size - 1 := by
          intro h
          exact apart (isLast.trans h.symm)
        simp [hne, hq, isLast, other]
      · simp [hne, hq, isLast, apart]

-- Scan one complete linear-probe cycle in cyclic order, stopping at the
-- first empty slot. Hashes must agree for equal keys as in the v4 clauses.
theorem next_probe (home distance power : Nat) :
    (((home + distance) % 2 ^ power + 1) &&& (2 ^ power - 1)) =
      (home + (distance + 1)) % 2 ^ power := by
  rw [Nat.and_two_pow_sub_one_eq_mod, Nat.mod_add_mod, Nat.add_assoc]

theorem probe_visits (home slot capacity : Nat) (hhome : home < capacity)
    (hslot : slot < capacity) : ∃ distance < capacity, (home + distance) % capacity = slot := by
  by_cases ahead : home ≤ slot
  · refine ⟨slot - home, by omega, ?_⟩
    have atSlot : home + (slot - home) = slot := by omega
    rw [atSlot, Nat.mod_eq_of_lt hslot]
  · refine ⟨capacity - home + slot, by omega, ?_⟩
    have wrapped : home + (capacity - home + slot) = slot + capacity := by omega
    rw [wrapped, Nat.add_mod_right, Nat.mod_eq_of_lt hslot]

inductive Slot (K : Type) where
  | empty
  | tombstone
  | occupied (key : K) (entry : Nat)

noncomputable def probe (q : K) : List (Slot K) → Option Nat
  | [] | .empty :: _ => none
  | .tombstone :: rest => probe q rest
  | .occupied k i :: rest => if k = q then some i else probe q rest

noncomputable def hasFree : List (Slot K) → Bool
  | [] => false
  | .empty :: _ | .tombstone :: _ => true
  | .occupied _ _ :: rest => hasFree rest

noncomputable def placeFirst (k : K) (i : Nat) : List (Slot K) → List (Slot K)
  | [] => []
  | .empty :: rest | .tombstone :: rest => .occupied k i :: rest
  | .occupied a j :: rest => .occupied a j :: placeFirst k i rest

theorem probe_placed (slots : List (Slot K)) (k : K) (i : Nat)
    (absent : probe k slots = none) (free : hasFree slots = true) :
    probe k (placeFirst k i slots) = some i := by
  induction slots with
  | nil => simp [hasFree] at free
  | cons s rest ih =>
    cases s with
    | empty | tombstone => simp [placeFirst, probe]
    | occupied a j =>
      by_cases equal : a = k
      · simp [probe, equal] at absent
      · simp only [probe, equal, ite_false] at absent
        simpa [placeFirst, probe, equal] using ih absent free

def eraseSlot (k : K) (hole last : Nat) : Slot K → Slot K
  | .occupied a i =>
    if a = k then .tombstone else .occupied a (if i = last then hole else i)
  | s => s

-- The occupied entry for k is unique in a valid table. Mapping this edit
-- across a probe cycle describes tombstoning it and relabelling the former
-- last entry, including when both edits would designate the same slot.
theorem probe_erased (slots : List (Slot K)) (k q : K) (hole last : Nat) :
    probe q (slots.map (eraseSlot k hole last)) =
      if q = k then none else (probe q slots).map fun i => if i = last then hole else i := by
  induction slots with
  | nil => simp [probe]
  | cons s rest ih =>
    cases s with
    | empty => simp [probe, eraseSlot]
    | tombstone => simpa [probe, eraseSlot] using ih
    | occupied a i =>
      by_cases ak : a = k <;> by_cases aq : a = q <;> by_cases qk : q = k <;>
        simp_all [probe, eraseSlot]

-- Different keys visit the same physical addresses in different orders.
-- A placement changes one address in every such view of the table.
abbrev Slots (K : Type) := Nat → Slot K
abbrev Paths (K : Type) := K → List Nat

def scan (s : Slots K) (path : Paths K) (q : K) := probe q ((path q).map s)

noncomputable def firstFree (s : Slots K) : List Nat → Option Nat
  | [] => none
  | a :: rest => match s a with
    | .empty | .tombstone => some a
    | .occupied _ _ => firstFree s rest

def store (s : Slots K) (p : Nat) (x : Slot K) : Slots K :=
  fun a => if a = p then x else s a

def Reachable (s : Slots K) (path : Paths K) : Prop :=
  ∀ a k i, s a = .occupied k i → scan s path k = some i

omit [DecidableEq K] in
private theorem firstFree_vacant (s : Slots K) (xs : List Nat) (p : Nat)
    (found : firstFree s xs = some p) : s p = .empty ∨ s p = .tombstone := by
  induction xs with
  | nil => simp [firstFree] at found
  | cons a rest ih =>
    cases h : s a with
    | empty | tombstone =>
      have same : a = p := by simpa [firstFree, h] using found
      subst p
      simp [h]
    | occupied _ _ => exact ih (by simpa [firstFree, h] using found)

private theorem probe_origin (s : Slots K) (xs : List Nat) (q : K) (i : Nat)
    (found : probe q (xs.map s) = some i) : ∃ a, s a = .occupied q i := by
  induction xs with
  | nil => simp [probe] at found
  | cons a rest ih =>
    cases h : s a with
    | empty => simp [h, probe] at found
    | tombstone => exact ih (by simpa [h, probe] using found)
    | occupied k j =>
      by_cases eq : k = q
      · subst k
        simp [h, probe] at found
        exact ⟨a, found ▸ h⟩
      · exact ih (by simpa [h, probe, eq] using found)

private theorem probe_place_here (s : Slots K) (xs : List Nat) (k : K) (i p : Nat)
    (found : firstFree s xs = some p) (absent : probe k (xs.map s) = none) :
    probe k (xs.map (store s p (.occupied k i))) = some i := by
  have vacant := firstFree_vacant s xs p found
  induction xs with
  | nil => simp [firstFree] at found
  | cons a rest ih =>
    cases h : s a with
    | empty | tombstone =>
      have same : a = p := by simpa [firstFree, h] using found
      simp [same, store, probe]
    | occupied x j =>
      have diff : a ≠ p := by rintro rfl; rcases vacant with hv | hv <;> simp_all
      have miss : x ≠ k := by intro he; simp [h, he, probe] at absent
      have tail := ih (by simpa [firstFree, h] using found) (by simpa [probe, h, miss] using absent)
      simpa [store, diff, h, probe, miss] using tail

private theorem probe_place_other_found (s : Slots K) (xs : List Nat)
    (k q : K) (i j p : Nat) (diff : k ≠ q) (vacant : s p = .empty ∨ s p = .tombstone)
    (found : probe q (xs.map s) = some j) :
    probe q (xs.map (store s p (.occupied k i))) = some j := by
  induction xs with
  | nil => simp [probe] at found
  | cons a rest ih =>
    by_cases here : a = p
    · subst a
      rcases vacant with hx | hx
      · simp [hx, probe] at found
      · have tail := ih (by simpa [hx, probe] using found)
        simpa [store, probe, diff] using tail
    · cases h : s a with
      | empty => simp [h, probe] at found
      | tombstone =>
        have tail := ih (by simpa [h, probe] using found)
        simpa [store, here, h, probe] using tail
      | occupied x ix =>
        by_cases hit : x = q
        · simpa [store, here, probe, h, hit] using found
        · have tail := ih (by simpa [h, probe, hit] using found)
          simpa [store, here, h, probe, hit] using tail

theorem physical_placement (s : Slots K) (path : Paths K) (k : K) (i p : Nat)
    (valid : Reachable s path) (absent : scan s path k = none)
    (found : firstFree s (path k) = some p) :
    let next := store s p (.occupied k i)
    Reachable next path ∧ ∀ q, scan next path q = if q = k then some i else scan s path q := by
  have inserted := probe_place_here s (path k) k i p found absent
  have vacant := firstFree_vacant s (path k) p found
  have scans (q : K) : scan (store s p (.occupied k i)) path q =
      if q = k then some i else scan s path q := by
    by_cases same : q = k
    · subst q
      simpa [scan] using inserted
    · simp only [same, ite_false]
      cases old : scan s path q with
      | some j => exact probe_place_other_found s (path q) k q i j p (Ne.symm same) vacant old
      | none =>
        cases new : scan (store s p (.occupied k i)) path q with
        | none => rfl
        | some j =>
          obtain ⟨a, hx⟩ := probe_origin _ (path q) q j new
          by_cases address : a = p
          · simp_all [store]
          · have was : s a = .occupied q j := by simpa [store, address] using hx
            have := valid a q j was
            simp_all
  refine ⟨?_, scans⟩
  intro a q j hx
  rw [scans]
  by_cases address : a = p
  · simp [store, address] at hx
    simp [hx]
  · have was : s a = .occupied q j := by simpa [store, address] using hx
    have before := valid a q j was
    have different : q ≠ k := by rintro rfl; simp_all
    simp [different, before]

-- Slot addresses are unique for each occupied dense index. Together with
-- reachability this also excludes a key occurring at two different indices.
def UniqueEntries (s : Slots K) : Prop :=
  ∀ a b k q i, s a = .occupied k i → s b = .occupied q i → a = b

def removeAt (s : Slots K) (removed tail : Nat) (moved : K) (hole last : Nat) : Slots K :=
  let dead := store s removed .tombstone
  if hole = last then dead else store dead tail (.occupied moved hole)

theorem physical_removal (s : Slots K) (path : Paths K) (k moved : K)
    (removed tail hole last : Nat) (valid : Reachable s path) (unique : UniqueEntries s)
    (old : s removed = .occupied k hole) (endSlot : s tail = .occupied moved last) :
    let next := removeAt s removed tail moved hole last
    Reachable next path ∧ ∀ q, scan next path q =
      if q = k then none else (scan s path q).map fun j => if j = last then hole else j := by
  have keyIndex := valid removed k hole old
  have coincide : (hole = last) ↔ (removed = tail) := by
    constructor
    · intro eq
      exact unique removed tail k moved last (eq ▸ old) endSlot
    · rintro rfl
      simp_all
  have sameKey (eq : moved = k) : last = hole := by
    have := valid tail moved last endSlot
    simp_all
  have point (a : Nat) : removeAt s removed tail moved hole last a =
      eraseSlot k hole last (s a) := by
    by_cases dead : a = removed
    · subst a
      by_cases endAt : hole = last
      · simp [removeAt, store, old, eraseSlot, endAt]
      · have other : removed ≠ tail := fun h => endAt (coincide.mpr h)
        simp [removeAt, store, old, eraseSlot, endAt, other]
    · by_cases relocated : a = tail
      · subst a
        have diff : hole ≠ last := fun h => dead (coincide.mp h).symm
        have diffKey : moved ≠ k := fun h => diff (sameKey h).symm
        simp [removeAt, store, eraseSlot, diffKey, diff, endSlot]
      · cases hx : s a with
        | empty | tombstone =>
          by_cases equal : hole = last <;> simp [removeAt, store, eraseSlot, equal, dead, relocated, hx]
        | occupied x j =>
          have otherKey : x ≠ k := by
            rintro rfl
            have hj := valid a x j hx
            have eq : j = hole := by simp_all
            exact dead (unique a removed x x hole (eq ▸ hx) old)
          have otherIndex : j ≠ last := by
            rintro rfl
            exact relocated (unique a tail x moved j hx endSlot)
          by_cases equal : hole = last <;>
            simp [removeAt, store, eraseSlot, equal, dead, relocated, hx, otherKey, otherIndex]
  have scans (q : K) : scan (removeAt s removed tail moved hole last) path q =
      if q = k then none else (scan s path q).map fun j => if j = last then hole else j := by
    have mapped : (path q).map (removeAt s removed tail moved hole last) =
        ((path q).map s).map (eraseSlot k hole last) := by
      rw [List.map_map]
      exact List.map_congr_left fun a _ => point a
    simpa only [scan, mapped] using probe_erased ((path q).map s) k q hole last
  refine ⟨?_, scans⟩
  intro a q j hx
  rw [point] at hx
  cases orig : s a with
  | empty | tombstone => simp [orig, eraseSlot] at hx
  | occupied x ix =>
    by_cases miss : x = k
    · simp [orig, eraseSlot, miss] at hx
    · simp [orig, eraseSlot, miss] at hx
      obtain ⟨rfl, rfl⟩ := hx
      simp [scans, miss, valid a x ix orig]

def cyclePath (home : K → Nat) (capacity : Nat) : Paths K :=
  fun k => (List.range capacity).map fun d => (home k + d) % capacity

omit [DecidableEq K] in
theorem cycle_covers (home : K → Nat) (capacity : Nat) (bounded : ∀ k, home k < capacity)
    (k : K) (a : Nat) (ha : a < capacity) : a ∈ cyclePath home capacity k := by
  obtain ⟨d, bound, hits⟩ := probe_visits (home k) a capacity (bounded k) ha
  exact List.mem_map.mpr ⟨d, List.mem_range.mpr bound, hits⟩

omit [DecidableEq K] in
private theorem firstFree_of_empty (s : Slots K) (xs : List Nat) (a : Nat) (mem : a ∈ xs)
    (vacant : s a = .empty) : ∃ p, firstFree s xs = some p := by
  induction xs with
  | nil => simp at mem
  | cons x rest ih =>
    cases h : s x with
    | empty | tombstone => exact ⟨x, by simp [firstFree, h]⟩
    | occupied k j =>
      have diff : a ≠ x := by rintro rfl; simp_all
      obtain ⟨p, hp⟩ := ih (by simpa [diff] using mem)
      exact ⟨p, by simpa [firstFree, h] using hp⟩

-- Whenever fewer addresses have been written than there are slots, a
-- complete probe cycle still contains an unwritten address.
private theorem spare_address (written : List Nat) (capacity : Nat) (room : written.length < capacity) :
    ∃ p < capacity, p ∉ written := by
  apply Classical.byContradiction
  intro no
  have subset : List.range capacity ⊆ written := by
    intro p hp
    exact Classical.byContradiction fun hn => no ⟨p, List.mem_range.mp hp, hn⟩
  have bound := (List.nodup_range (n := capacity)).length_le_of_subset subset
  simp at bound
  omega

noncomputable def rebuildSlots (path : Paths K) (s : Slots K) : List (K × Nat) → Option (Slots K)
  | [] => some s
  | (k, i) :: rest => (firstFree s (path k)).bind fun p =>
    rebuildSlots path (store s p (.occupied k i)) rest

noncomputable def indexAfter (base : K → Option Nat) : List (K × Nat) → K → Option Nat
  | [], q => base q
  | (k, i) :: rest, q => if q = k then some i else indexAfter base rest q

private theorem indexAfter_congr_at (base other : K → Option Nat) (rows : List (K × Nat))
    (q : K) (same : base q = other q) : indexAfter base rows q = indexAfter other rows q := by
  induction rows with
  | nil => exact same
  | cons entry rest ih => simp [indexAfter, ih]

private theorem indexAfter_absent (base : K → Option Nat) (rows : List (K × Nat))
    (q : K) (miss : q ∉ rows.map Prod.fst) : indexAfter base rows q = base q := by
  induction rows with
  | nil => rfl
  | cons entry rest ih =>
    simp only [List.map_cons, List.mem_cons, not_or] at miss
    simp [indexAfter, miss, ih miss.2]

private theorem rebuild_from (path : Paths K) (capacity : Nat)
    (covers : ∀ k p, p < capacity → p ∈ path k)
    (rows : List (K × Nat)) (s : Slots K) (written : List Nat)
    (room : written.length + rows.length < capacity)
    (untouched : ∀ p, p ∉ written → s p = .empty)
    (valid : Reachable s path) (fresh : ∀ k ∈ rows.map Prod.fst, scan s path k = none)
    (distinct : (rows.map Prod.fst).Nodup) :
    ∃ next, rebuildSlots path s rows = some next ∧ Reachable next path ∧
      (∃ p < capacity, next p = .empty) ∧
      ∀ q, scan next path q = indexAfter (scan s path) rows q := by
  induction rows generalizing s written with
  | nil =>
    obtain ⟨p, limit, mem⟩ := spare_address written capacity (by simpa using room)
    exact ⟨s, rfl, valid, ⟨p, limit, untouched p mem⟩, fun _ => rfl⟩
  | cons entry rest ih =>
    obtain ⟨k, i⟩ := entry
    obtain ⟨a, ha, unwritten⟩ := spare_address written capacity (by simp at room; omega)
    obtain ⟨p, hp⟩ := firstFree_of_empty s (path k) a (covers k a ha) (untouched a unwritten)
    let placed := store s p (.occupied k i)
    obtain ⟨placedValid, scans⟩ := physical_placement s path k i p valid (fresh k (by simp)) hp
    have unused (a : Nat) (ha : a ∉ p :: written) : placed a = .empty := by
      simp at ha
      simp [placed, store, ha, untouched a ha.2]
    simp only [List.map_cons, List.nodup_cons] at distinct
    have remaining (q : K) (mem : q ∈ rest.map Prod.fst) : scan placed path q = none := by
      have apart : q ≠ k := fun eq => distinct.1 (eq ▸ mem)
      exact (scans q).trans (by simp [apart, fresh q (by simp [mem])])
    obtain ⟨next, rebuilt, nextValid, empty, lookups⟩ := ih placed (p :: written)
      (by simp_all; omega) unused placedValid remaining distinct.2
    refine ⟨next, by simpa [rebuildSlots, hp, placed] using rebuilt, nextValid, empty, ?_⟩
    intro q
    rw [lookups, indexAfter]
    by_cases equal : q = k
    · subst q
      simpa [indexAfter_absent _ _ k distinct.1] using scans k
    · simp only [equal, ite_false]
      exact indexAfter_congr_at _ _ rest q (by simpa [equal] using scans q)

theorem physical_rebuild (home : K → Nat) (capacity : Nat) (rows : List (K × Nat))
    (bounded : ∀ k, home k < capacity) (room : rows.length < capacity)
    (distinct : (rows.map Prod.fst).Nodup) :
    let path := cyclePath home capacity
    ∃ next, rebuildSlots path (fun _ => .empty) rows = some next ∧ Reachable next path ∧
      (∃ p < capacity, next p = .empty) ∧ ∀ q, scan next path q = indexAfter (fun _ => none) rows q := by
  let path := cyclePath home capacity
  let empty : Slots K := fun _ => .empty
  have absent (q : K) : scan empty path q = none := by
    unfold scan
    cases path q <;> simp [empty, probe]
  have valid : Reachable empty path := by intro a k i hx; cases hx
  simpa only [show scan empty path = (fun _ => none) from funext absent] using
    rebuild_from path capacity (cycle_covers home capacity bounded) rows empty []
      (by simpa using room) (by intro _ _; rfl) valid (fun k _ => absent k) distinct

-- Every live dense position is in bounds and names just one equivalence class.
-- In particular the append index is outside the range of all old positions.
theorem set_preserves_other (t : Dense K V) (k q : K) (v : V) (apart : q ≠ k)
    (bound : ∀ a i, t.position a = some i → i < t.size)
    (unique : ∀ a b i, t.position a = some i → t.position b = some i → a = b) :
    lookup (set t k v).1 q = lookup t q := by
  cases hq : t.position q with
  | none => simp [lookup, set, apart, hq]
  | some j =>
    cases hk : t.position k with
    | none =>
      have ne := Nat.ne_of_lt (bound q j hq)
      simp [lookup, set, apart, hk, hq, ne]
    | some i =>
      have ne : j ≠ i := fun eq => apart (unique q k i (eq ▸ hq) hk)
      simp [lookup, set, apart, hk, hq, ne]


-- The production index stores a dense index plus one. Zero and the maximum
-- word are reserved. Decode the stored key from the actual parallel arrays.
structure RawIndex (K : Type) where
  keys : Array K
  hashes : Array UInt64
  slots : Array UInt64

def tombstoneWord : UInt64 := 18446744073709551615

def slotWord (t : RawIndex K) (p : Nat) := t.slots[p]?.getD 0

def decodeSlot (t : RawIndex K) (p : Nat) : Slot K :=
  let s := slotWord t p
  if s = 0 then .empty else if s = tombstoneWord then .tombstone else
    let i := (s - 1).toNat
    match t.keys[i]? with
    | some k => .occupied k i
    | none => .tombstone

-- find_slot checks the cached hash before comparing keys; position decodes
-- the word at the returned address. Keys denote the lawful Eq classes.
noncomputable def findRaw (hash : K → UInt64) (t : RawIndex K) (k : K) : List Nat → Option Nat
  | [] => none
  | p :: rest =>
    let s := slotWord t p
    if s = 0 then none else if s = tombstoneWord then findRaw hash t k rest else
      let i := (s - 1).toNat
      if t.hashes[i]?.getD 0 = hash k ∧ t.keys[i]? = some k then some p
      else findRaw hash t k rest

def position (t : RawIndex K) (found : Option Nat) :=
  found.map fun p => (slotWord t p - 1).toNat

theorem raw_probe (hash : K → UInt64) (t : RawIndex K) (q : K) (path : List Nat)
    (cached : ∀ (i : Nat) k, t.keys[i]? = some k → t.hashes[i]? = some (hash k)) :
    position t (findRaw hash t q path) = probe q (path.map (decodeSlot t)) := by
  induction path with
  | nil => rfl
  | cons p rest ih =>
    let s := slotWord t p
    by_cases empty : s = 0
    · change slotWord t p = 0 at empty
      simp [findRaw, decodeSlot, empty, probe, position]
    · by_cases tomb : s = tombstoneWord
      · simpa [findRaw, decodeSlot, ← show s = slotWord t p from rfl, tomb, tombstoneWord, probe] using ih
      · cases entry : t.keys[(s - 1).toNat]? with
        | none =>
          simpa [findRaw, decodeSlot, ← show s = slotWord t p from rfl, empty, tomb, entry, probe] using ih
        | some key =>
          by_cases equal : key = q
          · subst q
            simp [findRaw, decodeSlot, position, ← show s = slotWord t p from rfl, empty,
              tomb, entry, cached _ _ entry, probe]
          · simpa [findRaw, decodeSlot, ← show s = slotWord t p from rfl, empty,
              tomb, entry, equal, probe] using ih

-- This is the reachability condition enforced by the last loop of index_valid:
-- for each dense key at i, its cached hash is correct and position(key) = i.
def DenseValid (hash : K → UInt64) (path : Paths K) (t : RawIndex K) :=
  ∀ (i : Nat) k, t.keys[i]? = some k → t.hashes[i]? = some (hash k) ∧
    position t (findRaw hash t k (path k)) = some i

omit [DecidableEq K] in
private theorem decode_origin (t : RawIndex K) (p i : Nat) (k : K)
    (live : decodeSlot t p = .occupied k i) : t.keys[i]? = some k := by
  simp only [decodeSlot] at live
  split at live <;> try contradiction
  split at live <;> try contradiction
  split at live <;> simp_all

theorem index_valid_reachable (hash : K → UInt64) (path : Paths K) (t : RawIndex K)
    (valid : DenseValid hash path t) : Reachable (decodeSlot t) path := by
  intro p k i live
  rw [scan, ← raw_probe hash t k (path k) (fun j x h => (valid j x h).1)]
  exact (valid i k (decode_origin t p i k live)).2


def slotIndex (i : Nat) := i.toUInt64 + 1
def putRaw (t : RawIndex K) (p : Nat) (k : K) (h : UInt64) : RawIndex K :=
  ⟨t.keys.push k, t.hashes.push h, t.slots.setIfInBounds p (slotIndex t.keys.size)⟩

-- The production invariant rejects an occupied slot whose index is beyond
-- the dense array. Thus pushing a key cannot revive an old dangling slot.
def InRange (t : RawIndex K) := ∀ p, slotWord t p ≠ 0 → slotWord t p ≠ tombstoneWord →
  (slotWord t p - 1).toNat < t.keys.size

omit [DecidableEq K] in
private theorem decode_put (t : RawIndex K) (p : Nat) (k : K) (hash : UInt64)
    (inRange : InRange t) (valid : p < t.slots.size) (width : t.keys.size + 2 < UInt64.size) :
    decodeSlot (putRaw t p k hash) = store (decodeSlot t) p (.occupied k t.keys.size) := by
  have en : t.keys.size.toUInt64.toNat = t.keys.size := Nat.mod_eq_of_lt (by simpa [UInt64.size] using (show t.keys.size < UInt64.size by omega))
  have code : (slotIndex t.keys.size).toNat = t.keys.size + 1 := by
    simp [slotIndex, UInt64.toNat_add, en, Nat.mod_eq_of_lt (by omega : t.keys.size + 1 < UInt64.size)]
  have nz : slotIndex t.keys.size ≠ 0 := by intro eq; simp [eq] at code
  have live : slotIndex t.keys.size ≠ tombstoneWord := by
    intro eq; rw [eq] at code; simp [tombstoneWord, UInt64.size] at code width; omega
  funext a
  by_cases same : a = p
  · subst a
    have decoded : (slotIndex t.keys.size - 1).toNat = t.keys.size := by simp [slotIndex, en]
    simp [putRaw, slotWord, decodeSlot, Array.getElem?_setIfInBounds_self_of_lt valid,
      nz, live, store, decoded]
  · have word : slotWord (putRaw t p k hash) a = slotWord t a := by
      simp [slotWord, putRaw, Array.getElem?_setIfInBounds_ne (Ne.symm same)]
    simp only [store, same, ↓reduceIte, decodeSlot, word]
    by_cases empty : slotWord t a = 0
    · simp [empty]
    by_cases tomb : slotWord t a = tombstoneWord
    · simp [tomb]
    have before := inRange a empty tomb
    simp [empty, tomb, putRaw, Array.getElem?_push, Nat.ne_of_lt before]

omit [DecidableEq K] in
private theorem cached_after_put (hash : K → UInt64) (t : RawIndex K) (p : Nat) (k : K)
    (sizes : t.hashes.size = t.keys.size)
    (cached : ∀ (i : Nat) x, t.keys[i]? = some x → t.hashes[i]? = some (hash x)) :
    ∀ (i : Nat) x, (putRaw t p k (hash k)).keys[i]? = some x →
       (putRaw t p k (hash k)).hashes[i]? = some (hash x) := by
  intro i x atKey
  by_cases appended : i = t.keys.size
  · subst i
    simp [putRaw] at atKey
    simp [putRaw, ← atKey, ← sizes]
  · simp only [putRaw, Array.getElem?_push, appended, ↓reduceIte] at atKey
    simpa [putRaw, Array.getElem?_push, sizes, appended] using cached i x atKey

def rawLookup (hash : K → UInt64) (path : Paths K) (t : RawIndex K) (vs : Array V) (q : K) :=
  (position t (findRaw hash t q (path q))).bind fun i => vs[i]?

-- Fresh branch of insert, on the current index (including after a rebuild).
theorem raw_fresh_readback (hash : K → UInt64) (path : Paths K) (t : RawIndex K)
    (vs : Array V) (k : K) (v : V) (p : Nat) (valid : DenseValid hash path t)
    (inRange : InRange t) (sizes : t.hashes.size = t.keys.size) (values : vs.size = t.keys.size)
    (width : t.keys.size + 2 < UInt64.size) (inside : p < t.slots.size)
    (free : firstFree (decodeSlot t) (path k) = some p)
    (absent : position t (findRaw hash t k (path k)) = none) :
    let next := putRaw t p k (hash k)
    DenseValid hash path next ∧ ∀ q, rawLookup hash path next (vs.push v) q =
      if q = k then some v else rawLookup hash path t vs q := by
  let cached := fun i x (h : t.keys[i]? = some x) => (valid i x h).1
  have old (q : K) := raw_probe hash t q (path q) cached
  have next (q : K) := raw_probe hash (putRaw t p k (hash k)) q (path q)
    (cached_after_put hash t p k sizes cached)
  obtain ⟨_, placed⟩ := physical_placement (decodeSlot t) path k t.keys.size p
    (index_valid_reachable hash path t valid) ((old k).symm.trans absent) free
  have positions (q : K) : position (putRaw t p k (hash k))
      (findRaw hash (putRaw t p k (hash k)) q (path q)) =
      if q = k then some t.keys.size else position t (findRaw hash t q (path q)) := by
    rw [next, decode_put t p k _ inRange inside width, old]
    exact placed q
  constructor
  · intro i x entry
    refine ⟨cached_after_put hash t p k sizes cached i x entry, ?_⟩
    rw [positions]
    by_cases atEnd : i = t.keys.size
    · subst i; simp [putRaw] at entry; simp [entry]
    · simp [putRaw, Array.getElem?_push, atEnd] at entry
      have prior := (valid i x entry).2
      have different : x ≠ k := by rintro rfl; simp [absent] at prior
      simp [different, prior]
  · intro q
    simp only [rawLookup, positions]
    split
    · simp [← values]
    · cases h : position t (findRaw hash t q (path q)) with
      | none => rfl
      | some i =>
        have origin := probe_origin (decodeSlot t) (path q) q i ((old q).symm.trans h)
        obtain ⟨a, cell⟩ := origin
        have key := decode_origin t a i q cell
        have bound := (Array.getElem?_eq_some_iff.mp key).1
        simp [Array.getElem?_push, values, Nat.ne_of_lt bound]


-- Production replace_binding returns the previous cell and overwrites only
-- that cell. On a miss, the driver retains or rebuilds the index before
-- appending. A rebuilt index has the same dense keys, values and positions.
-- The following theorem explicitly names the correspondence required of that
-- intermediate state; the hit branch does not execute a rebuild.
noncomputable def insertAt (hash : K → UInt64) (path nextPath : Paths K)
    (t ready : RawIndex K) (vs : Array V) (k : K) (v : V) (p : Nat) :=
  match position t (findRaw hash t k (path k)) with
  | some i => (t, path, vs.setIfInBounds i v, vs[i]?)
  | none => (putRaw ready p k (hash k), nextPath, vs.push v, none)

theorem raw_insert_readback (hash : K → UInt64) (path nextPath : Paths K)
    (t ready : RawIndex K) (vs : Array V) (k : K) (v : V) (p : Nat)
    (valid : DenseValid hash path t) (aligned : vs.size = t.keys.size)
    (onMiss : position t (findRaw hash t k (path k)) = none →
      DenseValid hash nextPath ready ∧ InRange ready ∧
      ready.hashes.size = ready.keys.size ∧ vs.size = ready.keys.size ∧
      ready.keys.size + 2 < UInt64.size ∧ p < ready.slots.size ∧
      firstFree (decodeSlot ready) (nextPath k) = some p ∧
      ∀ q, position ready (findRaw hash ready q (nextPath q)) = position t (findRaw hash t q (path q))) :
    let (out, walk, values, previous) := insertAt hash path nextPath t ready vs k v p
    DenseValid hash walk out ∧ previous = rawLookup hash path t vs k ∧
    ∀ q, rawLookup hash walk out values q =
      if q = k then some v else rawLookup hash path t vs q := by
  have orig (q : K) (j : Nat) (hit : position t (findRaw hash t q (path q)) = some j) :
      t.keys[j]? = some q := by
    have physical := (raw_probe hash t q (path q) (fun i x h => (valid i x h).1)).symm.trans hit
    obtain ⟨a, cell⟩ := probe_origin _ _ _ _ physical
    exact decode_origin t a j q cell
  cases hit : position t (findRaw hash t k (path k)) with
  | none =>
    obtain ⟨dense, bounds, counts, values, width, inside, chosen, same⟩ := onMiss hit
    obtain ⟨outValid, after⟩ := raw_fresh_readback hash nextPath ready vs k v p dense bounds
      counts values width inside chosen ((same k).trans hit)
    simpa [insertAt, hit, rawLookup, same] using
      (show DenseValid hash nextPath (putRaw ready p k (hash k)) ∧
        (none : Option V) = none ∧ _ from ⟨outValid, rfl, after⟩)
  | some i =>
    have key := orig k i hit
    have inside : i < vs.size := aligned ▸ (Array.getElem?_eq_some_iff.mp key).1
    simp only [insertAt, hit, rawLookup, Option.bind_some]
    refine ⟨valid, trivial, fun q => ?_⟩
    by_cases eq : q = k
    · subst q; simp [hit, inside]
    · cases other : position t (findRaw hash t q (path q)) with
      | none => simp [eq]
      | some j =>
        have distinct : i ≠ j := by
          rintro rfl
          have otherKey := orig _ _ other
          simp [key] at otherKey
          exact eq otherKey.symm
        simp [eq, Array.getElem?_setIfInBounds_ne distinct]


def writeIndex (t : RawIndex K) (p i : Nat) : RawIndex K :=
  { t with slots := t.slots.setIfInBounds p (slotIndex i) }

omit [DecidableEq K] in
private theorem decode_index_write (t : RawIndex K) (p i : Nat) (k : K)
    (inside : p < t.slots.size) (key : t.keys[i]? = some k) (width : i + 2 < UInt64.size) :
    decodeSlot (writeIndex t p i) = store (decodeSlot t) p (.occupied k i) := by
  have en : i.toUInt64.toNat = i := Nat.mod_eq_of_lt (by simpa [UInt64.size] using
    (show i < UInt64.size by omega))
  have code : (slotIndex i).toNat = i + 1 := by
    simp [slotIndex, UInt64.toNat_add, en, Nat.mod_eq_of_lt (by omega : i + 1 < UInt64.size)]
  have nz : slotIndex i ≠ 0 := by intro h; simp [h] at code
  have live : slotIndex i ≠ tombstoneWord := by
    intro h; rw [h] at code; simp [tombstoneWord, UInt64.size] at code width; omega
  have decoded : (slotIndex i - 1).toNat = i := by simp [slotIndex, en]
  funext a
  by_cases same : a = p
  · subst a
    simp [writeIndex, slotWord, decodeSlot, Array.getElem?_setIfInBounds_self_of_lt inside,
      nz, live, store, decoded, key]
  · have word : slotWord (writeIndex t p i) a = slotWord t a := by
      simp [writeIndex, slotWord, Array.getElem?_setIfInBounds_ne (Ne.symm same)]
    simp only [store, same, ↓reduceIte, decodeSlot, word]
    rfl

-- Unlike decodeSlot, the free-slot loop only looks at the stored word.
noncomputable def vacantRaw (t : RawIndex K) : List Nat → Option Nat
  | [] => none
  | p :: rest => if slotWord t p = 0 ∨ slotWord t p = tombstoneWord then some p else vacantRaw t rest

omit [DecidableEq K] in
private theorem vacant_decodes (t : RawIndex K) (bounds : InRange t) (path : List Nat) :
    vacantRaw t path = firstFree (decodeSlot t) path := by
  induction path with
  | nil => rfl
  | cons a rest ih =>
    by_cases empty : slotWord t a = 0
    · simp [vacantRaw, decodeSlot, empty, firstFree]
    by_cases tomb : slotWord t a = tombstoneWord
    · simp [vacantRaw, decodeSlot, tomb, tombstoneWord, firstFree]
    have present := Array.getElem?_eq_getElem (xs := t.keys) (bounds _ empty tomb)
    simpa [vacantRaw, decodeSlot, empty, tomb, firstFree, present] using ih

omit [DecidableEq K] in
private theorem vacant_inside (t : RawIndex K) (path : List Nat) (p : Nat)
    (found : vacantRaw t path = some p) : p ∈ path := by
  induction path with
  | nil => contradiction
  | cons a rest ih =>
    simp only [vacantRaw] at found
    split at found
    · simp_all
    · exact List.mem_cons_of_mem _ (ih found)

omit [DecidableEq K] in
private theorem range_index_write (t : RawIndex K) (p i : Nat) (old : InRange t)
    (entry : i < t.keys.size) (width : i < UInt64.size) (inside : p < t.slots.size) :
    InRange (writeIndex t p i) := by
  intro a nz live
  by_cases same : a = p
  · subst a
    have en : i.toUInt64.toNat = i := Nat.mod_eq_of_lt (by simpa [UInt64.size] using width)
    simpa [writeIndex, slotWord, Array.getElem?_setIfInBounds_self_of_lt inside,
      slotIndex, en] using entry
  · have word : slotWord (writeIndex t p i) a = slotWord t a := by
      simp [writeIndex, slotWord, Array.getElem?_setIfInBounds_ne (Ne.symm same)]
    rw [word]
    exact old a (word ▸ nz) (word ▸ live)

-- The source reuses the existing dense arrays and reinserts each dense
-- entry's cached hash. Only the slots change during this loop.
noncomputable def rebuildRaw (path : Paths K) (t : RawIndex K) : List (K × Nat) → Option (RawIndex K)
  | [] => some t
  | (k,i) :: rest => do
    let p ← vacantRaw t (path k)
    rebuildRaw path (writeIndex t p i) rest

omit [DecidableEq K] in
private theorem rebuild_refines (path : Paths K) (entries : List (K × Nat))
    (t : RawIndex K) (out : Slots K)
    (bounded : ∀ q a, a ∈ path q → a < t.slots.size)
    (keys : ∀ e ∈ entries, t.keys[e.2]? = some e.1)
    (width : t.keys.size + 2 < UInt64.size) (bounds : InRange t)
    (run : rebuildSlots path (decodeSlot t) entries = some out) :
    ∃ final, rebuildRaw path t entries = some final ∧ decodeSlot final = out ∧
      final.keys = t.keys ∧ final.hashes = t.hashes ∧ final.slots.size = t.slots.size ∧ InRange final := by
  induction entries generalizing t with
  | nil => simp [rebuildSlots] at run; exact ⟨t, rfl, run, rfl, rfl, rfl, bounds⟩
  | cons e rest ih =>
    obtain ⟨k,i⟩ := e
    cases free : vacantRaw t (path k) with
    | none => simp [rebuildSlots, ← vacant_decodes t bounds, free] at run
    | some p =>
      have inside := bounded k p (vacant_inside t _ p free)
      have key := keys (k,i) (List.mem_cons_self ..)
      have small := (Array.getElem?_eq_some_iff.mp key).1
      have cell := decode_index_write t p i k inside key (by omega)
      have step : rebuildSlots path (decodeSlot (writeIndex t p i)) rest = some out := by
        simpa [rebuildSlots, ← vacant_decodes t bounds, free, cell] using run
      obtain ⟨final, done, repr, kEq, hEq, capEq, valid⟩ := ih (writeIndex t p i)
        (fun q a h => by simpa [writeIndex] using bounded q a h)
        (fun e he => keys e (List.mem_cons_of_mem _ he)) width
        (range_index_write t p i bounds small (by omega) inside) step
      exact ⟨final, by simpa [rebuildRaw, free] using done, repr, kEq, hEq, by simpa [writeIndex] using capEq, valid⟩

private theorem indexAfter_member (base : K → Option Nat) (rows : List (K × Nat))
    (q : K) (i : Nat) (mem : (q,i) ∈ rows) (unique : ∀ j, (q,j) ∈ rows → j = i) :
    indexAfter base rows q = some i := by
  induction rows with
  | nil => simp at mem
  | cons row rest ih =>
    rcases row with ⟨k,j⟩
    by_cases same : q = k
    · subst k
      simp [indexAfter, unique j (List.mem_cons_self ..)]
    · have tail : (q,i) ∈ rest := (List.mem_cons.mp mem).resolve_left (by simp [same])
      simpa [indexAfter, same] using (ih tail (fun j h => unique j (List.mem_cons_of_mem _ h)))

def cleared (t : RawIndex K) (cap : Nat) : RawIndex K :=
  {t with slots := Array.replicate cap 0}

-- Clearing the old index and reinserting the dense rows changes the probe
-- addresses but preserves every dense position, including absent lookups.
theorem raw_rebuild_positions (hash : K → UInt64) (path : Paths K) (t : RawIndex K)
    (home : K → Nat) (cap : Nat) (valid : DenseValid hash path t)
    (bounded : ∀ q, home q < cap) (room : t.keys.size < cap)
    (width : t.keys.size + 2 < UInt64.size) :
    let walk := cyclePath home cap
    ∃ final, rebuildRaw walk (cleared t cap) t.keys.toList.zipIdx = some final ∧
      final.keys = t.keys ∧ final.hashes = t.hashes ∧ final.slots.size = cap ∧ InRange final ∧
      DenseValid hash walk final ∧ (∃ p < cap, decodeSlot final p = .empty) ∧
      ∀ q, position final (findRaw hash final q (walk q)) = position t (findRaw hash t q (path q)) := by
  let walk := cyclePath home cap
  let rows := t.keys.toList.zipIdx
  have get (i : Nat) (q : K) : (q,i) ∈ rows ↔ t.keys[i]? = some q := by
    simp [rows, List.mk_mem_zipIdx_iff_getElem?]
  have distinct : t.keys.toList.Nodup := by
    apply List.nodup_iff_eq_of_getElem_eq.mpr
    intro i j hi hj eq
    have ai : t.keys[i]? = some t.keys.toList[i] := by simp [Array.getElem?_eq_getElem (by simpa using hi)]
    have aj : t.keys[j]? = some t.keys.toList[i] := by rw [eq]; simp [Array.getElem?_eq_getElem (by simpa using hj)]
    exact Option.some.inj ((valid i _ ai).2.symm.trans (valid j _ aj).2)
  have unique : (rows.map Prod.fst).Nodup := by simpa [rows, List.zipIdx_map_fst] using distinct
  obtain ⟨out, rebuilt, _, spare, lookups⟩ := physical_rebuild home cap rows bounded
    (by simpa [rows] using room) unique
  have zero (a : Nat) : slotWord (cleared t cap) a = 0 := by
    simp only [slotWord, cleared, Array.getElem?_replicate]
    split <;> rfl
  have clear : decodeSlot (cleared t cap) = fun _ => .empty := by funext a; simp [decodeSlot, zero]
  have initial : InRange (cleared t cap) := by intro a nz; exact (nz (zero a)).elim
  have capPos : 0 < cap := by omega
  have walkBound (q a) (h : a ∈ walk q) : a < cap := by
    obtain ⟨d, _, rfl⟩ := List.mem_map.mp h
    exact Nat.mod_lt _ capPos
  obtain ⟨final, done, repr, keys, hashes, sz, bounds⟩ := rebuild_refines walk rows (cleared t cap) out
    (fun q a h => by simpa [cleared] using walkBound q a h)
    (fun e he => (get e.2 e.1).mp he) width initial (by simpa [clear, walk] using rebuilt)
  change final.keys = t.keys at keys
  change final.hashes = t.hashes at hashes
  have pos (q : K) : position final (findRaw hash final q (walk q)) =
      position t (findRaw hash t q (path q)) := by
    rw [raw_probe hash final q (walk q) (by rw [keys, hashes]; exact fun i x h => (valid i x h).1)]
    change scan (decodeSlot final) walk q = _
    rw [repr, lookups]
    cases old : position t (findRaw hash t q (path q)) with
    | none =>
      apply indexAfter_absent
      intro member
      rw [List.mem_map] at member
      obtain ⟨⟨x,i⟩, he, rfl⟩ := member
      have atKey := (valid i x ((get i x).mp he)).2
      simp [old] at atKey
    | some i =>
      obtain ⟨a, cell⟩ := probe_origin _ _ _ _ ((raw_probe hash t q (path q)
        (fun j x h => (valid j x h).1)).symm.trans old)
      apply indexAfter_member _ _ _ _ ((get i q).mpr (decode_origin t a i q cell))
      intro j mem
      exact Option.some.inj ((valid j q ((get j q).mp mem)).2.symm.trans old)
  refine ⟨final, done, keys, hashes, by simpa [cleared] using sz, bounds, ?_, ?_, pos⟩
  · intro i k atKey
    rw [keys] at atKey
    exact ⟨hashes ▸ (valid i k atKey).1, (pos k).trans (valid i k atKey).2⟩
  · simpa [repr] using spare

-- Growth and same-capacity tombstone cleanup both construct a cleared ring.
-- The successful free-slot choice and correspondence of all old lookups
-- follow from the rebuild itself, before the driver appends the new entry.
theorem raw_growth_insert_readback (hash : K → UInt64) (path : Paths K) (t : RawIndex K)
    (vs : Array V) (k : K) (v : V) (home : K → Nat) (cap : Nat)
    (valid : DenseValid hash path t) (aligned : vs.size = t.keys.size)
    (hashes : t.hashes.size = t.keys.size) (width : t.keys.size + 2 < UInt64.size)
    (bounded : ∀ q, home q < cap) (room : t.keys.size < cap)
    (absent : position t (findRaw hash t k (path k)) = none) :
    let walk := cyclePath home cap
    ∃ ready p, rebuildRaw walk (cleared t cap) t.keys.toList.zipIdx = some ready ∧
      vacantRaw ready (walk k) = some p ∧
      let (out, next, values, previous) := insertAt hash path walk t ready vs k v p
      DenseValid hash next out ∧ previous = none ∧
        ∀ q, rawLookup hash next out values q = if q = k then some v else rawLookup hash path t vs q := by
  let walk := cyclePath home cap
  obtain ⟨ready, done, keys, hs, sz, bounds, dense, ⟨a, ha, empty⟩, positions⟩ :=
    raw_rebuild_positions hash path t home cap valid bounded room width
  obtain ⟨p, found⟩ := firstFree_of_empty (decodeSlot ready) (walk k) a
    (cycle_covers home cap bounded k a ha) empty
  have free := (vacant_decodes ready bounds (walk k)).trans found
  have mem := vacant_inside ready (walk k) p free
  obtain ⟨d, _, hp⟩ := List.mem_map.mp mem
  have inside : p < ready.slots.size := by rw [← hp, sz]; exact Nat.mod_lt _ (by omega)
  have result := raw_insert_readback hash path walk t ready vs k v p valid aligned
    (fun _ => ⟨dense, bounds, by simpa [hs, keys] using hashes, by simpa [keys] using aligned,
      by simpa [keys] using width, inside, found, positions⟩)
  exact ⟨ready, p, done, free, by simpa only [rawLookup, absent, Option.bind_none] using result⟩

-- The caller's capacity decision is none to retain the current index, or
-- some c to rebuild c slots (also when c is the same size, to clear tombstones).
-- A hit returns before consulting that decision, exactly as the driver does.
noncomputable def insertRaw (hash : K → UInt64) (home : Nat → K → Nat)
    (t : RawIndex K) (vs : Array V) (k : K) (v : V) (rebuild : Option Nat) :
    Option (RawIndex K × Array V × Option V) :=
  let path := cyclePath (home t.slots.size) t.slots.size
  match position t (findRaw hash t k (path k)) with
  | some i => some (t, vs.setIfInBounds i v, vs[i]?)
  | none => do
    let ready ← match rebuild with
      | none => some t
      | some cap => rebuildRaw (cyclePath (home cap) cap) (cleared t cap) t.keys.toList.zipIdx
    let p ← vacantRaw ready (cyclePath (home ready.slots.size) ready.slots.size k)
    return (putRaw ready p k (hash k), vs.push v, none)

-- No post-rebuild index, selected slot, or preservation hypothesis is an
-- input. Capacity room on the rebuild branch is the arithmetic obligation
-- checked against rebuild_capacity; the unchanged-capacity branch uses
-- the empty address required by index_valid.
theorem raw_insert_complete (hash : K → UInt64) (home : Nat → K → Nat)
    (t : RawIndex K) (vs : Array V) (k : K) (v : V) (rebuild : Option Nat)
    (bounded : ∀ c q, 0 < c → home c q < c)
    (valid : DenseValid hash (cyclePath (home t.slots.size) t.slots.size) t)
    (range : InRange t) (empty : ∃ a < t.slots.size, decodeSlot t a = .empty)
    (aligned : vs.size = t.keys.size) (hashes : t.hashes.size = t.keys.size)
    (width : t.keys.size + 2 < UInt64.size)
    (growthRoom : ∀ c, rebuild = some c → t.keys.size < c) :
    let oldPath := cyclePath (home t.slots.size) t.slots.size
    ∃ out values previous, insertRaw hash home t vs k v rebuild = some (out, values, previous) ∧
      let path := cyclePath (home out.slots.size) out.slots.size
      DenseValid hash path out ∧ previous = rawLookup hash oldPath t vs k ∧
        ∀ q, rawLookup hash path out values q =
          if q = k then some v else rawLookup hash oldPath t vs q := by
  let oldPath := cyclePath (home t.slots.size) t.slots.size
  cases hit : position t (findRaw hash t k (oldPath k)) with
  | some i =>
    have after := raw_insert_readback hash oldPath oldPath t t vs k v 0 valid aligned
      (by intro miss; simp [hit] at miss)
    have hitAt := hit
    dsimp only [oldPath] at hitAt
    refine ⟨t, vs.setIfInBounds i v, vs[i]?, by simp only [insertRaw, hitAt], ?_⟩
    simpa only [insertAt, hit] using after
  | none =>
    let cap := rebuild.getD t.slots.size
    let walk := cyclePath (home cap) cap
    have readyState : ∃ ready,
        (match rebuild with
         | none => some t
         | some c => rebuildRaw (cyclePath (home c) c) (cleared t c) t.keys.toList.zipIdx)
          = some ready ∧
        ready.keys = t.keys ∧ ready.hashes = t.hashes ∧ ready.slots.size = cap ∧ InRange ready ∧
        DenseValid hash walk ready ∧ (∃ a < cap, decodeSlot ready a = .empty) ∧
        ∀ q, position ready (findRaw hash ready q (walk q)) =
          position t (findRaw hash t q (oldPath q)) := by
      cases decision : rebuild with
      | none =>
        refine ⟨t, rfl, rfl, rfl, by simp [cap, decision], range, ?_, ?_, ?_⟩
        · simpa [walk, cap, decision] using valid
        · simpa [cap, decision] using empty
        · intro q; simp [walk, cap, decision, oldPath]
      | some c =>
        have fits := growthRoom c decision
        simpa only [walk, cap, decision, Option.getD_some] using
          raw_rebuild_positions hash oldPath t (home c) c valid
            (fun q => bounded c q (by omega)) fits width
    obtain ⟨ready, prepare, keys, hs, size, inRange, dense, ⟨a, ha, spare⟩, positions⟩ := readyState
    have posCap : 0 < cap := by omega
    obtain ⟨p, found⟩ := firstFree_of_empty (decodeSlot ready) (walk k) a
      (cycle_covers _ cap (fun q => bounded cap q posCap) k a ha) spare
    have free := (vacant_decodes ready inRange (walk k)).trans found
    obtain ⟨d, _, hp⟩ := List.mem_map.mp (vacant_inside ready (walk k) p free)
    have inside : p < ready.slots.size := by rw [← hp, size]; exact Nat.mod_lt _ posCap
    have after := raw_insert_readback hash oldPath walk t ready vs k v p valid aligned
      (fun _ => ⟨dense, inRange, by simpa [hs, keys] using hashes, by simpa [keys] using aligned,
        by simpa [keys] using width, inside, found, positions⟩)
    refine ⟨putRaw ready p k (hash k), vs.push v, none, ?_, ?_⟩
    · dsimp only [oldPath] at hit
      dsimp only [walk] at free
      cases decision : rebuild with
      | none =>
        simp [decision] at prepare
        subst ready
        simp [cap, decision] at free
        simp [insertRaw, hit, free]
      | some c =>
        simp [decision] at prepare
        simp [cap, decision] at size free
        simp [insertRaw, hit, prepare, size, free]
    · have finalSize : (putRaw ready p k (hash k)).slots.size = cap := by simp [putRaw, size]
      simpa only [finalSize, insertAt, hit] using after

-- Relate the actual key representatives passed to Eq/Hash to the equivalence
-- classes used by the dense proof. Keys that compare equal may be distinct
-- records. The cached-hash and address arrays retain their concrete values.
section LawfulKeys

variable {A : Type} (s : Setoid A) (eqKey : A → A → Bool) (hashKey : A → UInt64)

noncomputable def classIndex (t : RawIndex A) : RawIndex (Quotient s) :=
  ⟨t.keys.map (Quotient.mk s), t.hashes, t.slots⟩

noncomputable def classHash (consistent : ∀ a b, s.r a b → hashKey a = hashKey b) :
    Quotient s → UInt64 := Quotient.lift hashKey consistent

-- Replay the package's cached hash test followed by its Eq comparison.
private noncomputable def representativeProbe (t : RawIndex A) (q : A) : List Nat → Option Nat
  | [] => none
  | p :: rest =>
    let word := slotWord t p
    if word = 0 then none else if word = tombstoneWord then representativeProbe t q rest else
      let i := (word - 1).toNat
      if t.hashes[i]?.getD 0 = hashKey q ∧ (t.keys[i]?.any fun key => eqKey key q)
      then some p else representativeProbe t q rest

theorem lawful_key_probe (laws : ∀ a b, eqKey a b = true ↔ s.r a b)
    (consistent : ∀ a b, s.r a b → hashKey a = hashKey b)
    (t : RawIndex A) (q : A) (path : List Nat) :
    representativeProbe eqKey hashKey t q path =
      @findRaw (Quotient s) (Classical.typeDecidableEq _) (classHash s hashKey consistent)
        (classIndex s t) (Quotient.mk s q) path := by
  classical
  induction path with
  | nil => rfl
  | cons p rest ih =>
    let i := (slotWord t p - 1).toNat
    have agrees : (t.keys[i]?.any fun key => eqKey key q) = true ↔
        (t.keys.map (Quotient.mk s))[i]? = some (Quotient.mk s q) := by
      rw [Array.getElem?_map]
      cases entry : t.keys[i]? with
      | none => simp
      | some a =>
        simpa [laws] using (show s.r a q ↔ Quotient.mk s a = Quotient.mk s q from
          ⟨Quotient.sound, Quotient.exact⟩)
    have word : slotWord (classIndex s t) p = slotWord t p := rfl
    have hq : classHash s hashKey consistent (Quotient.mk s q) = hashKey q := rfl
    simp only [representativeProbe, findRaw, word, hq, ← ih]
    by_cases stop : slotWord t p = 0
    · simp [stop]
    by_cases dead : slotWord t p = tombstoneWord
    · simp [dead]
    simp only [stop, dead, ↓reduceIte]
    by_cases keyEq : (t.keys[i]?.any fun key => eqKey key q) = true
    · have eq := agrees.mp keyEq
      simp only [classIndex, show (slotWord t p - 1).toNat = i from rfl, eq, keyEq]
    · have ne := mt agrees.mpr keyEq
      simp only [classIndex, show (slotWord t p - 1).toNat = i from rfl, ne, keyEq]
      simp

end LawfulKeys

end Vesper.FlatTableDenseEdits
