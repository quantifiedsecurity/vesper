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

end Vesper.FlatTableDenseEdits
