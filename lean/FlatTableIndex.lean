import FlatTableDenseEdits

/- The two loops in FlatTable.index_valid. The slot at an address outside
   the array decodes to empty (the fallback of at). An occupied decoded
   slot carries its referenced dense key and its zero-based dense index. -/
namespace Vesper.FlatTableIndex

open Vesper.FlatTableDenseEdits
variable {K : Type} [DecidableEq K]

def live : Slot K → Bool
  | .occupied _ _ => true
  | _ => false

def dead : Slot K → Bool
  | .tombstone => true
  | _ => false

def tally (test : Slot K → Bool) (s : Slots K) (capacity : Nat) : Nat :=
  (List.range capacity).countP fun a => test (s a)

structure Checked (s : Slots K) (path : Paths K) (key : Nat → Option K)
    (capacity size tombs : Nat) : Prop where
  outside : ∀ a, capacity ≤ a → s a = .empty
  decoded : ∀ a k i, s a = .occupied k i → i < size ∧ key i = some k
  empty : ∃ a < capacity, s a = .empty
  occupied : tally live s capacity = size
  tombstones : tally dead s capacity = tombs
  dense : ∀ i, i < size → ∃ k, key i = some k ∧ scan s path k = some i

-- The empty address contributes to neither tally. All other cells can
-- increment at most one of them. This supplies the capacity decision's
-- live/tomb arithmetic premises, including for externally assembled tables.
theorem checked_room {s : Slots K} {path : Paths K} {key : Nat → Option K}
    {cap n t : Nat} (c : Checked s path key cap n t) : n + t < cap := by
  have counts (xs : List Nat) :
      xs.countP (fun a => live (s a)) + xs.countP (fun a => dead (s a)) ≤ xs.length := by
    induction xs with
    | nil => simp
    | cons x rest ih => cases cell : s x <;> simp [cell, live, dead] at * <;> omega
  obtain ⟨p, bound, vacant⟩ := c.empty
  have mem := List.mem_range.mpr bound
  have perm := List.perm_cons_erase mem
  have left := c.occupied
  have right := c.tombstones
  unfold tally at left right
  rw [perm.countP_eq] at left right
  simp [vacant, live, dead] at left right
  have sum := counts ((List.range cap).erase p)
  simp only [live, dead] at sum
  rw [left, right, List.length_erase_of_mem mem, List.length_range] at sum
  omega

private theorem scanned (s : Slots K) (xs : List Nat) (q : K) (i : Nat)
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

-- Every dense index has a physical witness. Removing one of two duplicate
-- witnesses would leave fewer than size addresses for all size indices.
theorem checked_bijection {s : Slots K} {path : Paths K} {key : Nat → Option K}
    {cap n t : Nat} (c : Checked s path key cap n t) :
    Reachable s path ∧ UniqueEntries s ∧
    ∀ i, i < n → ∃ k a, key i = some k ∧ s a = .occupied k i := by
  have witnesses (i : Nat) (hi : i < n) : ∃ k a, key i = some k ∧ s a = .occupied k i := by
    obtain ⟨k, hk, found⟩ := c.dense i hi
    obtain ⟨a, ha⟩ := scanned s (path k) k i found
    exact ⟨k, a, hk, ha⟩
  refine ⟨?_, ?_, witnesses⟩
  · intro a k i ha
    obtain ⟨bound, hk⟩ := c.decoded a k i ha
    obtain ⟨q, hq, found⟩ := c.dense i bound
    have eq : k = q := Option.some.inj (hk.symm.trans hq)
    exact eq ▸ found
  · intro a b k q i ha hb
    apply Classical.byContradiction
    intro diff
    let addresses := (List.range cap).filter fun p => live (s p)
    let entry (p : Nat) := match s p with
      | .occupied _ j => j
      | _ => 0
    have includes (p : Nat) (x : K) (j : Nat) (hp : s p = .occupied x j) : p ∈ addresses := by
      have inside : p < cap := by
        apply Nat.lt_of_not_ge
        intro h
        have := c.outside p h
        simp_all
      simp [addresses, inside, hp, live]
    have sameSize : addresses.length = n := by
      simpa only [tally, List.countP_eq_length_filter] using c.occupied
    have subset : List.range n ⊆ (addresses.erase a).map entry := by
      intro j hj
      have via (p : Nat) (x : K) (hit : s p = .occupied x j) (apart : p ≠ a) :
          j ∈ (addresses.erase a).map entry :=
        List.mem_map.mpr ⟨p, (List.mem_erase_of_ne apart).mpr (includes p x j hit), by simp [entry, hit]⟩
      by_cases same : j = i
      · subst j
        exact via b q hb (Ne.symm diff)
      · obtain ⟨x, p, _, hit⟩ := witnesses j (List.mem_range.mp hj)
        apply via p x hit
        intro eq
        subst p
        simp_all
    have impossible := (List.nodup_range (n := n)).length_le_of_subset subset
    simp [List.length_erase_of_mem (includes a k i ha), sameSize] at impossible
    have positive := (c.decoded a k i ha).1
    omega

omit [DecidableEq K] in
private theorem count_store (f : Slot K → Bool) (s : Slots K) (p : Nat) (x : Slot K)
    (cap : Nat) (inside : p < cap) :
    tally f (store s p x) cap + (if f (s p) then 1 else 0) =
      tally f s cap + (if f x then 1 else 0) := by
  let xs := (List.range cap).erase p
  have perm := List.perm_cons_erase (List.mem_range.mpr inside)
  have unchanged : xs.countP (fun a => f (store s p x a)) = xs.countP (fun a => f (s a)) := by
    apply List.countP_congr
    intro a ha
    have different := ((List.nodup_range (n := cap)).mem_erase_iff.mp ha).1
    simp [store, different]
  unfold tally
  rw [perm.countP_eq (p := fun a => f (store s p x a)), perm.countP_eq (p := fun a => f (s a))]
  dsimp only [xs] at unchanged
  simp only [List.countP_cons, store, ↓reduceIte] at *
  omega

omit [DecidableEq K] in
private theorem empty_of_room (s : Slots K) (cap : Nat)
    (room : tally live s cap + tally dead s cap < cap) :
    ∃ p < cap, s p = .empty := by
  apply Classical.byContradiction
  intro miss
  have full (xs : List Nat) (all : ∀ a ∈ xs, s a ≠ .empty) :
      xs.countP (fun a => live (s a)) + xs.countP (fun a => dead (s a)) = xs.length := by
    induction xs with
    | nil => simp
    | cons a rest ih =>
      have tail := ih (fun j hj => all j (by simp [hj]))
      have nonempty := all a (by simp)
      cases h : s a <;> simp_all [live, dead] <;> omega
  have bound := full (List.range cap) (fun a ha h => miss ⟨a, List.mem_range.mp ha, h⟩)
  unfold tally at room
  simp at bound
  omega

omit [DecidableEq K] in
private theorem free_slot (s : Slots K) (xs : List Nat) (a : Nat) (ha : a ∈ xs)
    (empty : s a = .empty) :
    ∃ p ∈ xs, firstFree s xs = some p ∧ (s p = .empty ∨ s p = .tombstone) := by
  induction xs with
  | nil => simp at ha
  | cons x rest ih =>
    cases hx : s x with
    | empty | tombstone => exact ⟨x, by simp, by simp [firstFree, hx], by simp [hx]⟩
    | occupied q i =>
      have diff : a ≠ x := by rintro rfl; simp_all
      obtain ⟨p, hp, found, vacant⟩ := ih (by simpa [diff] using ha)
      exact ⟨p, by simp [hp], by simpa [firstFree, hx] using found, vacant⟩

def appendKey (key : Nat → Option K) (n : Nat) (k : K) (j : Nat) :=
  if j = n then some k else key j

-- The new-key branch, after the capacity decision. The capacity helper
-- supplies room here both for a retained index and for a rebuilt index.
theorem insert_index {s : Slots K} {path : Paths K} {key : Nat → Option K}
    {cap n t : Nat} (c : Checked s path key cap n t) (k : K) (absent : scan s path k = none)
    (room : n + t + 1 < cap) (cycle : ∀ a, a ∈ path k ↔ a < cap) :
    ∃ p, firstFree s (path k) = some p ∧
      Checked (store s p (.occupied k n)) path (appendKey key n k) cap (n + 1)
        (if dead (s p) then t - 1 else t) ∧
      ∀ q, scan (store s p (.occupied k n)) path q = if q = k then some n else scan s path q := by
  obtain ⟨a, ha, empty⟩ := c.empty
  obtain ⟨p, hp, found, vacant⟩ := free_slot s (path k) a ((cycle a).mpr ha) empty
  have inside := (cycle p).mp hp
  let next := store s p (.occupied k n)
  obtain ⟨_, scans⟩ := physical_placement s path k n p (checked_bijection c).1 absent found
  have liveCount : tally live next cap = n + 1 := by
    have h := count_store live s p (.occupied k n) cap inside
    rcases vacant with h0 | h0 <;> simpa [next, h0, live, c.occupied] using h
  have tombCount : tally dead next cap = if dead (s p) then t - 1 else t := by
    have h := count_store dead s p (.occupied k n) cap inside
    rcases vacant with h0 | h0 <;>
      simp [next, h0, dead, c.tombstones] at h ⊢ <;> omega
  refine ⟨p, found, ⟨?_, ?_, ?_, liveCount, tombCount, ?_⟩, scans⟩
  · intro x bound
    have diff : x ≠ p := by omega
    simp [store, diff, c.outside x bound]
  · intro x q j hx
    by_cases same : x = p
    · simp [store, same] at hx
      simp [appendKey, hx]
    · obtain ⟨bound, sameKey⟩ := c.decoded x q j (by simpa [store, same] using hx)
      have diff : j ≠ n := by omega
      exact ⟨by omega, by simp [appendKey, diff, sameKey]⟩
  · apply empty_of_room
    change tally live next cap + tally dead next cap < cap
    rw [liveCount, tombCount]
    split <;> omega
  · intro j hj
    by_cases same : j = n
    · subst j
      exact ⟨k, by simp [appendKey], by simpa using scans k⟩
    · obtain ⟨q, hq, old⟩ := c.dense j (by omega)
      have other : q ≠ k := by rintro rfl; simp_all
      exact ⟨q, by simp [appendKey, same, hq], by simpa [other, old] using scans q⟩

-- The same swap-with-last and pop performed on keys, hashes, and values.
def removeKey (key : Nat → Option K) (hole last j : Nat) : Option K :=
  if j < last then if j = hole then key last else key j else none

theorem remove_index {s : Slots K} {path : Paths K} {key : Nat → Option K}
    {cap last t : Nat} (c : Checked s path key cap (last + 1) t)
    (k moved : K) (removed tail hole : Nat)
    (old : s removed = .occupied k hole) (endSlot : s tail = .occupied moved last) :
    let next := removeAt s removed tail moved hole last
    Checked next path (removeKey key hole last) cap last (t + 1) ∧
      ∀ q, scan next path q =
        if q = k then none else (scan s path q).map fun j => if j = last then hole else j := by
  obtain ⟨valid, unique, _⟩ := checked_bijection c
  obtain ⟨_, scans⟩ := physical_removal s path k moved removed tail hole last valid unique old endSlot
  obtain ⟨holeBound, _⟩ := c.decoded removed k hole old
  have tailKey := (c.decoded tail moved last endSlot).2
  have removedScan := valid removed k hole old
  have tailScan := valid tail moved last endSlot
  have inside (a : Nat) (x : K) (i : Nat) (h : s a = .occupied x i) : a < cap := by
    apply Nat.lt_of_not_ge
    intro out
    have := c.outside a out
    simp_all
  have same : hole = last ↔ removed = tail := by
    constructor
    · intro eq
      exact unique removed tail k moved last (eq ▸ old) endSlot
    · rintro rfl
      simp_all
  let killed := store s removed .tombstone
  have dropLive := count_store live s removed .tombstone cap (inside removed k hole old)
  have addTomb := count_store dead s removed .tombstone cap (inside removed k hole old)
  have afterLive : tally live killed cap = last := by simp [old, live, c.occupied] at dropLive; exact dropLive
  have afterTomb : tally dead killed cap = t + 1 := by simpa [old, dead, c.tombstones] using addTomb
  have counts : tally live (removeAt s removed tail moved hole last) cap = last ∧
      tally dead (removeAt s removed tail moved hole last) cap = t + 1 := by
    by_cases eq : hole = last
    · simpa [removeAt, eq] using And.intro afterLive afterTomb
    · have diff : tail ≠ removed := fun h => eq (same.mpr h.symm)
      have still : killed tail = .occupied moved last := by simp [killed, store, diff, endSlot]
      have unchangedLive := count_store live killed tail (.occupied moved hole) cap (inside tail moved last endSlot)
      have unchangedTomb := count_store dead killed tail (.occupied moved hole) cap (inside tail moved last endSlot)
      simp [still, live, afterLive] at unchangedLive
      simp [still, dead, afterTomb] at unchangedTomb
      exact ⟨by simpa [removeAt, eq] using unchangedLive, by simpa [removeAt, eq] using unchangedTomb⟩
  refine ⟨⟨?_, ?_, ?_, counts.1, counts.2, ?_⟩, scans⟩
  · intro a outside
    have diffR : a ≠ removed := by have := inside removed k hole old; omega
    have diffT : a ≠ tail := by have := inside tail moved last endSlot; omega
    by_cases eq : hole = last <;> simp [removeAt, eq, store, diffR, diffT, c.outside a outside]
  · intro a q j new
    by_cases addr : a = removed
    · subst a
      by_cases eq : hole = last
      · simp [removeAt, eq, store] at new
      · have diff : removed ≠ tail := fun h => eq (same.mpr h)
        simp [removeAt, eq, store, diff] at new
    · by_cases movedAt : a = tail
      · subst a
        have diff : hole ≠ last := fun h => addr (same.mp h).symm
        simp [removeAt, diff, store] at new
        obtain ⟨rfl, rfl⟩ := new
        have lt : hole < last := by omega
        exact ⟨lt, by simp [removeKey, lt, tailKey]⟩
      · have original : s a = .occupied q j := by
          by_cases eq : hole = last <;> simpa [removeAt, eq, store, addr, movedAt] using new
        obtain ⟨bound, hq⟩ := c.decoded a q j original
        have notHole : j ≠ hole := by
          intro eq
          exact addr (unique a removed q k hole (eq ▸ original) old)
        have notLast : j ≠ last := by
          intro eq
          exact movedAt (unique a tail q moved last (eq ▸ original) endSlot)
        have lt : j < last := by omega
        exact ⟨lt, by simp [removeKey, lt, notHole, hq]⟩
  · obtain ⟨a, bound, emp⟩ := c.empty
    have otherR : a ≠ removed := by rintro rfl; simp_all
    have otherT : a ≠ tail := by rintro rfl; simp_all
    refine ⟨a, bound, ?_⟩
    by_cases eq : hole = last <;> simp [removeAt, store, eq, otherR, otherT, emp]
  · intro j bound
    by_cases eq : j = hole
    · subst j
      have different : moved ≠ k := by rintro rfl; simp_all
      exact ⟨moved, by simp [removeKey, bound, tailKey], by simpa [different, tailScan] using scans moved⟩
    · obtain ⟨q, hq, seen⟩ := c.dense j (by omega)
      have other : q ≠ k := by rintro rfl; simp_all
      have notLast : j ≠ last := by omega
      exact ⟨q, by simp [removeKey, bound, eq, hq], by simpa [other, seen, notLast] using scans q⟩

-- Rebuild places dense entries in increasing index order. On a checked
-- table key i exists throughout the range traversed by the loop.
noncomputable def denseRows (key : Nat → Option K) : Nat → List (K × Nat)
  | 0 => []
  | n + 1 => denseRows key n ++ (key n).toList.map fun k => (k, n)

omit [DecidableEq K] in
private theorem rebuild_append (path : Paths K) (s : Slots K) (first second : List (K × Nat)) :
    rebuildSlots path s (first ++ second) =
      (rebuildSlots path s first).bind fun mid => rebuildSlots path mid second := by
  induction first generalizing s with
  | nil => rfl
  | cons row rest ih =>
    obtain ⟨k, i⟩ := row
    simp only [List.cons_append, rebuildSlots]
    cases hit : firstFree s (path k) <;> simp [ih]

theorem rebuild_index {old : Slots K} {oldPath : Paths K} {key : Nat → Option K}
    {oldCap n t : Nat} (c : Checked old oldPath key oldCap n t) (cap : Nat) (path : Paths K)
    (room : n < cap) (cycle : ∀ k a, a ∈ path k ↔ a < cap) :
    ∃ next, rebuildSlots path (fun _ => .empty) (denseRows key n) = some next ∧
      Checked next path key cap n 0 ∧ ∀ q, scan next path q = scan old oldPath q := by
  have prefixes (m : Nat) (hm : m ≤ n) :
      ∃ next, rebuildSlots path (fun _ => .empty) (denseRows key m) = some next ∧
        Checked next path key cap m 0 := by
    induction m with
    | zero =>
      refine ⟨fun _ => .empty, rfl, ⟨fun _ _ => rfl, ?_, ⟨0, by omega, rfl⟩, ?_, ?_, ?_⟩⟩
      · intro _ _ _ h
        cases h
      · simp [tally, live]
      · simp [tally, dead]
      · omega
    | succ m ih =>
      obtain ⟨mid, pre, checked⟩ := ih (by omega)
      obtain ⟨k, hk, oldAt⟩ := c.dense m (by omega)
      have absent : scan mid path k = none := by
        cases e : scan mid path k with
        | none => rfl
        | some j =>
          obtain ⟨p, hp⟩ := scanned mid (path k) k j e
          obtain ⟨bound, denseKey⟩ := checked.decoded p k j hp
          obtain ⟨q, hq, oldIndex⟩ := c.dense j (by omega)
          have eq : q = k := Option.some.inj (hq.symm.trans denseKey)
          subst q
          simp_all
      obtain ⟨p, found, after, _⟩ :=
        insert_index checked k absent (by omega) (cycle k)
      have stable : appendKey key m k = key := by
        funext j
        by_cases eq : j = m <;> simp [appendKey, eq, hk]
      refine ⟨store mid p (.occupied k m), ?_, ?_⟩
      · simp [denseRows, hk, rebuild_append, pre, rebuildSlots, found]
      · simpa [stable] using after
  obtain ⟨next, ran, checked⟩ := prefixes n (Nat.le_refl _)
  refine ⟨next, ran, checked, ?_⟩
  intro q
  have transfer {s d : Slots K} {p h : Paths K} {a b t u : Nat}
      (src : Checked s p key a n t) (dst : Checked d h key b n u) (i : Nat)
      (got : scan s p q = some i) : scan d h q = some i := by
    obtain ⟨x, hx⟩ := scanned s (p q) q i got
    obtain ⟨bound, hq⟩ := src.decoded x q i hx
    obtain ⟨k, hk, hit⟩ := dst.dense i bound
    have eq : k = q := Option.some.inj (hk.symm.trans hq)
    exact eq ▸ hit
  cases before : scan old oldPath q with
  | some i => exact transfer c checked i before
  | none =>
    cases after : scan next path q with
    | none => rfl
    | some i => have := transfer checked c i after; simp_all

-- The insert driver chooses the update branch before it evaluates the
-- capacity decision. A zero decision retains the old slots and tomb count.
noncomputable def preInsert (s : Slots K) (pathFor : Nat → Paths K) (key : Nat → Option K)
    (cap size tombs target : Nat) : Option (Slots K × Nat × Nat) :=
  if target = 0 then some (s, cap, tombs) else
    (rebuildSlots (pathFor target) (fun _ => .empty) (denseRows key size)).map
      fun rebuilt => (rebuilt, target, 0)

variable {V : Type}

-- The results of setIfInBounds and push are the concrete dense-array
-- operations in the extracted replace helper and in the insertion driver.
theorem insert_contract (s : Slots K) (pathFor : Nat → Paths K) (key : Nat → Option K)
    (cap tombs target : Nat) (values : Array V) (k : K) (v : V)
    (c : Checked s (pathFor cap) key cap values.size tombs)
    (retained : target = 0 → values.size + tombs + 1 < cap)
    (resized : target ≠ 0 → values.size + 1 < target)
    (cycles : ∀ n, 0 < n → ∀ x a, a ∈ pathFor n x ↔ a < n) :
    let initial := scan s (pathFor cap) k
    match initial with
    | some i =>
      Checked s (pathFor cap) key cap (values.setIfInBounds i v).size tombs ∧
      initial.bind (fun j => (values.setIfInBounds i v)[j]?) = some v ∧
      values[i]? = initial.bind (fun j => values[j]?)
    | none =>
      ∃ mid slots tomb p, preInsert s pathFor key cap values.size tombs target = some (mid, slots, tomb) ∧
        firstFree mid (pathFor slots k) = some p ∧
        let next := store mid p (.occupied k values.size)
        Checked next (pathFor slots) (appendKey key values.size k) slots (values.push v).size
          (if dead (mid p) then tomb - 1 else tomb) ∧
        (scan next (pathFor slots) k).bind (fun j => (values.push v)[j]?) = some v ∧
        none = initial.bind (fun j => values[j]?) := by
  dsimp only
  cases orig : scan s (pathFor cap) k with
  | some i =>
    obtain ⟨a, ha⟩ := scanned s (pathFor cap k) k i orig
    have bound := (c.decoded a k i ha).1
    simp [bound, Array.getElem?_setIfInBounds, c]
  | none =>
    have ready : ∃ mid n t, preInsert s pathFor key cap values.size tombs target = some (mid, n, t) ∧
        Checked mid (pathFor n) key n values.size t ∧ scan mid (pathFor n) k = none ∧
        values.size + t + 1 < n := by
      by_cases keep : target = 0
      · exact ⟨s, cap, tombs, by simp [preInsert, keep], c, orig, retained keep⟩
      · have room := resized keep
        obtain ⟨mid, ran, valid, lookup⟩ :=
          rebuild_index c target (pathFor target) (by omega) (cycles target (by omega))
        exact ⟨mid, target, 0, by simp [preInsert, keep, ran], valid, (lookup k).trans orig, by omega⟩
    obtain ⟨mid, n, t, result, valid, miss, room⟩ := ready
    obtain ⟨p, atSlot, checked, lookup⟩ :=
      insert_index valid k miss room (cycles n (by omega) k)
    exact ⟨mid, n, t, p, result, atSlot, by simpa using checked,
      by simp [lookup], rfl⟩

-- On a hit remove_binding_exact supplies the old return and the swap-pop
-- array pointwise. No value equality instance is needed for any of these
-- identities. The miss branch returns none with the original state.
theorem remove_contract (s : Slots K) (path : Paths K) (key : Nat → Option K)
    (cap n t : Nat) (values : Nat → Option V) (k : K) (c : Checked s path key cap n t) :
    let initial := scan s path k
    match initial with
    | none => Checked s path key cap n t ∧ initial = none ∧ none = initial.bind values ∧
        ∀ q, q ≠ k → (scan s path q).bind values = (scan s path q).bind values
    | some hole =>
      let last := n - 1
      ∃ removed tail moved, s removed = .occupied k hole ∧ s tail = .occupied moved last ∧
        let next := removeAt s removed tail moved hole last
        Checked next path (removeKey key hole last) cap last (t + 1) ∧ scan next path k = none ∧
        values hole = initial.bind values ∧
        ∀ q, q ≠ k → (scan next path q).bind (removeKey values hole last) = (scan s path q).bind values := by
  dsimp only
  cases orig : scan s path k with
  | none => simp [c]
  | some hole =>
    obtain ⟨removed, target⟩ := scanned s (path k) k hole orig
    have bound := (c.decoded removed k hole target).1
    let last := n - 1
    have size : n = last + 1 := by dsimp [last]; omega
    obtain ⟨moved, tail, _, endSlot⟩ := (checked_bijection c).2.2 last (by omega)
    have valid : Checked s path key cap (last + 1) t := size ▸ c
    obtain ⟨checked, scans⟩ := remove_index valid k moved removed tail hole target endSlot
    refine ⟨removed, tail, moved, target, endSlot, checked, by simpa using scans k, rfl, ?_⟩
    intro q other
    rw [scans]
    simp only [other, ite_false]
    cases hit : scan s path q with
    | none => rfl
    | some j =>
      obtain ⟨a, cell⟩ := scanned s (path q) q j hit
      obtain ⟨limit, qKey⟩ := c.decoded a q j cell
      have diff : j ≠ hole := by
        rintro rfl
        have kKey := (c.decoded removed k j target).2
        exact other (Option.some.inj (qKey.symm.trans kKey))
      by_cases moved : j = last
      · subst j
        have holeBound : hole < last := by omega
        change (Option.map (fun j => if j = last then hole else j) (some last)).bind
          (removeKey values hole last) = (some last).bind values
        simp [removeKey, holeBound]
      · have lt : j < last := by omega
        change (Option.map (fun j => if j = last then hole else j) (some j)).bind
          (removeKey values hole last) = (some j).bind values
        simp [removeKey, moved, lt, diff]

end Vesper.FlatTableIndex
