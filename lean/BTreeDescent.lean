import Std

namespace Vesper.BTreeDescent

variable {K V : Type} (cmp : K → K → Ordering)

structure Laws : Prop where
  refl : ∀ x, cmp x x = .eq
  reverse : ∀ x y, cmp x y = .lt ↔ cmp y x = .gt
  trans : ∀ x y z, cmp x y ≠ .gt → cmp y z ≠ .gt → cmp x z ≠ .gt

private theorem le_total (laws : Laws cmp) (x y : K) : cmp x y ≠ .gt ∨ cmp y x ≠ .gt := by
  by_cases h : cmp x y = .gt
  · exact Or.inr (by rw [(laws.reverse y x).mpr h]; decide)
  · exact Or.inl h

private theorem strict_le (laws : Laws cmp) (x y z : K)
    (xy : cmp x y = .lt) (yz : cmp y z ≠ .gt) : cmp x z = .lt := by
  apply Classical.byContradiction
  intro no
  have zx : cmp z x ≠ .gt := fun h => no ((laws.reverse x z).mpr h)
  exact laws.trans y z x yz zx ((laws.reverse x y).mp xy)

private theorem le_strict (laws : Laws cmp) (x y z : K)
    (xy : cmp x y ≠ .gt) (yz : cmp y z = .lt) : cmp x z = .lt := by
  apply Classical.byContradiction
  intro no
  have zx : cmp z x ≠ .gt := fun h => no ((laws.reverse x z).mpr h)
  exact laws.trans z x y zx xy ((laws.reverse y z).mp yz)

private theorem eq_ge (laws : Laws cmp) {x y : K} (h : cmp x y = .eq) : cmp y x ≠ .gt :=
  fun gt => by have lt := (laws.reverse x y).mpr gt; simp [h] at lt

private theorem cmp_congr (laws : Laws cmp) {x y : K} (h : cmp x y = .eq) (z : K) :
    cmp x z = cmp y z := by
  have xy : cmp x y ≠ .gt := by simp [h]
  have yx := eq_ge cmp laws h
  have left : cmp x z = .lt ↔ cmp y z = .lt :=
    ⟨le_strict cmp laws y x z yx, le_strict cmp laws x y z xy⟩
  have right : cmp x z = .gt ↔ cmp y z = .gt := by
    rw [← (laws.reverse z x), ← (laws.reverse z y)]
    exact ⟨fun l => strict_le cmp laws z x y l xy, fun l => strict_le cmp laws z y x l yx⟩
  cases hx : cmp x z <;> cases hy : cmp y z <;> simp_all

-- child_slot scans until k < sep, advancing past equivalent separators.
-- leaf_pos advances while an occupied key is strictly below k.
noncomputable def first (stop : K → Bool) : List K → Nat
  | [] => 0
  | a :: rest => if stop a then 0 else first stop rest + 1

private theorem first_bounds (stop : K → Bool) (xs : List K) : first stop xs ≤ xs.length := by
  induction xs with
  | nil => simp [first]
  | cons a rest ih => simp [first]; split <;> omega

private theorem first_before (stop : K → Bool) (xs : List K) {i : Nat}
    (h : i < first stop xs) (bound : i < xs.length) : stop xs[i] = false := by
  induction xs generalizing i with
  | nil => simp at bound
  | cons a rest ih =>
    cases c : stop a with
    | true => simp [first, c] at h
    | false =>
      cases i with
      | zero => exact c
      | succ i => exact ih (by simpa [first, c] using h) (by simpa using bound)

private theorem first_at (stop : K → Bool) (xs : List K)
    (bound : first stop xs < xs.length) : stop xs[first stop xs] = true := by
  induction xs with
  | nil => simp [first] at bound
  | cons a rest ih =>
    cases c : stop a with
    | true => simp [first, c]
    | false =>
      have b : first stop rest < rest.length := by simpa [first, c] using bound
      simpa [first, c] using ih b

noncomputable def childSlot (seps : List K) (key : K) : Nat := first (fun sep => cmp key sep == .lt) seps
noncomputable def leafPos (keys : List K) (key : K) : Nat := first (fun x => cmp x key != .lt) keys

def ChildRange (seps : List K) (key : K) (slot : Nat) : Prop :=
  slot ≤ seps.length ∧ (∀ i (bound : i < seps.length), i < slot ↔ cmp key seps[i] ≠ .lt)

theorem child_range (laws : Laws cmp) (seps : List K) (key : K)
    (ordered : seps.Pairwise (fun x y => cmp x y = .lt)) : ChildRange cmp seps key (childSlot cmp seps key) := by
  refine ⟨first_bounds _ _, ?_⟩
  intro i ih
  constructor
  · intro before
    simpa using first_before (fun sep => cmp key sep == .lt) seps before ih
  · intro h
    apply Classical.byContradiction
    intro no
    have atFirst : childSlot cmp seps key < seps.length := by omega
    have firstLt : cmp key seps[childSlot cmp seps key] = .lt := by
      exact beq_iff_eq.mp (first_at (fun sep => cmp key sep == .lt) seps atFirst)
    by_cases eq : i = childSlot cmp seps key
    · subst i
      exact h firstLt
    have lt : childSlot cmp seps key < i := by omega
    have edge := List.pairwise_iff_getElem.mp ordered _ _ atFirst ih lt
    exact h (strict_le cmp laws _ _ _ firstLt (by simp [edge]))

theorem route_equivalent_key (laws : Laws cmp) {seps : List K} {key stored : K} {slot : Nat}
    (ordered : seps.Pairwise (fun x y => cmp x y = .lt))
    (range : ChildRange cmp seps stored slot) (same : cmp stored key = .eq) :
    childSlot cmp seps key = slot := by
  have routed := child_range cmp laws seps key ordered
  apply Classical.byContradiction
  intro ne
  by_cases h : childSlot cmp seps key < slot
  · have b : childSlot cmp seps key < seps.length := by have := range.1; omega
    have s := (range.2 _ b).mp h
    rw [cmp_congr cmp laws same] at s
    exact (Nat.lt_irrefl _) ((routed.2 _ b).mpr s)
  · have l : slot < childSlot cmp seps key := by omega
    have b : slot < seps.length := by have := routed.1; omega
    have s := (routed.2 _ b).mp l
    rw [← cmp_congr cmp laws same] at s
    exact (Nat.lt_irrefl _) ((range.2 _ b).mpr s)

theorem ordered_across_children (laws : Laws cmp) {seps : List K}
    {left right : Nat} {a b : K} (indices : left < right)
    (aRange : ChildRange cmp seps a left) (bRange : ChildRange cmp seps b right) :
    cmp a b = .lt := by
  have inside : left < seps.length := by have := bRange.1; omega
  have aSmaller : cmp a seps[left] = .lt := by
    apply Classical.byContradiction
    intro no
    exact (Nat.lt_irrefl _) ((aRange.2 _ inside).mpr no)
  have bNotLess := (bRange.2 left inside).mp indices
  exact strict_le cmp laws _ _ _ aSmaller (fun g => bNotLess ((laws.reverse _ _).mpr g))

theorem leaf_lookup (laws : Laws cmp) (keys : List K) (query : K) {i : Nat}
    (ordered : keys.Pairwise (fun x y => cmp x y = .lt))
    (h : i < keys.length) (eq : cmp keys[i] query = .eq) : leafPos cmp keys query = i := by
  have cmpSame (j : Nat) (bound : j < keys.length) (lt : j < i) : cmp keys[j] query = .lt :=
    strict_le cmp laws _ _ _ (List.pairwise_iff_getElem.mp ordered _ _ bound h lt) (by simp [eq])
  have notLater : leafPos cmp keys query ≤ i := by
    apply Classical.byContradiction
    intro notLe
    have b : i < leafPos cmp keys query := by omega
    have stops := first_before (fun x => cmp x query != .lt) keys b h
    simp [eq] at stops
  by_cases early : leafPos cmp keys query < i
  · have b : leafPos cmp keys query < keys.length := by omega
    have stops := first_at (fun x => cmp x query != .lt) keys b
    have lt := cmpSame _ b early
    change (cmp keys[leafPos cmp keys query] query != .lt) = true at stops
    simp [lt] at stops
  · omega

-- A reachable binding has a finite root-to-leaf witness. The separator rule
-- is stable under comparator equivalence, even if payloads differ.
structure Arena where
  seps : Nat → List K
  kid : Nat → Nat → Nat
  keys : Nat → List K
  values : Nat → Nat → V

inductive Reach (arena : Arena (K := K) (V := V)) (key : K) (value : V) :
    Nat → Nat → Prop
  | leaf : (inside : i < (arena.keys node).length) → (arena.keys node)[i] = key →
      arena.values node i = value → Reach arena key value node 0
  | internal : (arena.seps node).Pairwise (fun a b => cmp a b = .lt) →
      ChildRange cmp (arena.seps node) key slot →
      Reach arena key value (arena.kid node slot) h → Reach arena key value node (h + 1)

noncomputable def descend (arena : Arena (K := K) (V := V)) (query : K) (node : Nat) : Nat → Nat
  | 0 => node
  | h+1 => descend arena query (arena.kid node (childSlot cmp (arena.seps node) query)) h

noncomputable def position (arena : Arena (K := K) (V := V)) (query : K) (root height : Nat) : Option V :=
  let leaf := descend cmp arena query root height
  let keys := arena.keys leaf
  let i := leafPos cmp keys query
  match keys[i]? with
  | some stored => if cmp stored query = .eq then some (arena.values leaf i) else none
  | none => none

theorem physical_search (laws : Laws cmp) (arena : Arena (K := K) (V := V))
    (orderedLeaves : ∀ node, (arena.keys node).Pairwise (fun a b => cmp a b = .lt))
    {key query : K} {value : V} {root height : Nat}
    (same : cmp key query = .eq) (reachable : Reach cmp arena key value root height) :
    position cmp arena query root height = some value := by
  induction reachable with
  | @leaf i node inside stored found =>
    have eq : cmp (arena.keys node)[i] query = .eq := by rw [stored]; exact same
    have pos := leaf_lookup cmp laws (arena.keys node) query (orderedLeaves node) inside eq
    simp [position, descend, pos, List.getElem?_eq_getElem inside, eq, found]
  | @internal node slot h separators range _ ih =>
    have next := route_equivalent_key cmp laws separators range same
    simpa [position, descend, next] using ih

theorem physical_search_sound (laws : Laws cmp) (arena : Arena (K := K) (V := V))
    (orderedSeps : ∀ node, (arena.seps node).Pairwise (fun a b => cmp a b = .lt))
    {query : K} {value : V} {root height : Nat}
    (found : position cmp arena query root height = some value) :
    ∃ stored, cmp stored query = .eq ∧ Reach cmp arena stored value root height := by
  induction height generalizing root with
  | zero =>
    let i := leafPos cmp (arena.keys root) query
    change (match (arena.keys root)[i]? with
      | some stored => if cmp stored query = .eq then some (arena.values root i) else none
      | none => none) = some value at found
    have hi : i < (arena.keys root).length := by
      apply Classical.byContradiction
      intro hn
      simp [List.getElem?_eq_none (Nat.le_of_not_gt hn)] at found
    have eqv : cmp (arena.keys root)[i] query = .eq := by
      apply Classical.byContradiction
      intro notEq
      simp [List.getElem?_eq_getElem hi, notEq] at found
    simp [List.getElem?_eq_getElem hi, eqv] at found
    exact ⟨(arena.keys root)[i], eqv, .leaf hi rfl found⟩
  | succ h ih =>
    let slot := childSlot cmp (arena.seps root) query
    have result : position cmp arena query (arena.kid root slot) h = some value := found
    obtain ⟨stored, same, reach⟩ := ih result
    obtain ⟨inside, keys⟩ := child_range cmp laws (arena.seps root) query (orderedSeps root)
    have range : ChildRange cmp (arena.seps root) stored slot := ⟨inside, fun i hi => by
      rw [cmp_congr cmp laws same]; exact keys i hi⟩
    exact ⟨stored, same, .internal (orderedSeps root) range reach⟩

theorem arena_offset (row stride slot size : UInt64)
    (inArena : row.toNat * stride.toNat + slot.toNat < size.toNat) :
    (row * stride + slot).toNat = row.toNat * stride.toNat + slot.toNat ∧
    (row * stride + slot).toNat < size.toNat := by
  have room := Nat.lt_trans inArena size.toNat_lt
  have mulRoom := Nat.lt_of_le_of_lt (Nat.le_add_right (row.toNat * stride.toNat) slot.toNat) room
  rw [UInt64.toNat_add, UInt64.toNat_mul, Nat.mod_eq_of_lt mulRoom, Nat.mod_eq_of_lt room]
  exact ⟨rfl, inArena⟩

-- The physical shift walks right to left, copying both arena columns
-- together. Reads at a predecessor are unaffected by earlier writes.
def writeAt {E : Type} (cells : Nat → E) (i : Nat) (e : E) : Nat → E :=
  fun j => if j = i then e else cells j

noncomputable def shiftDown {E : Type} (pos : Nat) : (i : Nat) → (Nat → E) → (Nat → E)
  | 0, cells => cells
  | i + 1, cells =>
    if pos < i + 1 then shiftDown pos i (writeAt cells (i + 1) (cells i))
    else cells

theorem shift_frame {E : Type} (pos n j : Nat) (cells : Nat → E) :
    shiftDown pos n cells j = if pos < j ∧ j ≤ n then cells (j - 1) else cells j := by
  induction n generalizing cells with
  | zero => simp [shiftDown]; omega
  | succ n ih =>
    rw [shiftDown]
    by_cases live : pos < n + 1
    · simp only [live, ite_true]
      rw [ih]
      by_cases shifted : pos < j ∧ j ≤ n
      · have bound : pos < j ∧ j ≤ n + 1 := by omega
        have before : j - 1 ≠ n + 1 := by omega
        simp [shifted, bound, writeAt, before]
      · by_cases boundary : j = n + 1
        · subst j
          simp [live, writeAt]
        · have outside : ¬ (pos < j ∧ j ≤ n + 1) := by omega
          simp [shifted, outside, writeAt, boundary]
    · have outside : ¬ (pos < j ∧ j ≤ n + 1) := by omega
      simp [live, outside]

theorem leaf_write_frame {E : Type} (pos n j : Nat) (cells : Nat → E) (entry : E) :
    writeAt (shiftDown pos n cells) pos entry j =
    if j = pos then entry else if pos < j ∧ j ≤ n then cells (j - 1) else cells j := by
  simp [writeAt, shift_frame]

theorem leaf_splice_physical {E : Type} (entries : List E) (pos j : Nat) (entry : E)
    (hp : pos ≤ entries.length) :
    writeAt (shiftDown pos entries.length (fun i => entries[i]?)) pos (some entry) j =
      (entries.take pos ++ entry :: entries.drop pos)[j]? := by
  rw [leaf_write_frame]
  have takeLen := List.length_take_of_le hp
  by_cases before : j < pos
  · have b : j < (entries.take pos).length := by omega
    rw [List.getElem?_append_left b, List.getElem?_take_of_lt before]
    simp [show j ≠ pos by omega, show ¬ pos < j by omega]
  have after : (entries.take pos).length ≤ j := by omega
  rw [List.getElem?_append_right after, takeLen]
  by_cases equal : j = pos
  · simp [equal]
  have hsub : j - pos = (j - pos - 1) + 1 := by omega
  have addr : pos + (j - pos - 1) = j - 1 := by omega
  conv => rhs; rw [hsub, List.getElem?_cons_succ, List.getElem?_drop, addr]
  by_cases within : j ≤ entries.length
  · simp [equal, show pos < j by omega, within]
  · simp [equal, within, List.getElem?_eq_none (show entries.length ≤ j by omega),
      List.getElem?_eq_none (show entries.length ≤ j - 1 by omega)]

theorem ordered_leaf_insertion (laws : Laws cmp) (entries : List (K × V)) (key : K) (value : V)
    (ordered : entries.Pairwise (fun a b => cmp a.1 b.1 = .lt))
    (fresh : ∀ e ∈ entries, cmp e.1 key ≠ .eq) :
    let pos := leafPos cmp (entries.map Prod.fst) key
    (entries.take pos ++ (key, value) :: entries.drop pos).Pairwise (fun a b => cmp a.1 b.1 = .lt) := by
  dsimp only
  let keys := entries.map Prod.fst
  let pos := leafPos cmp keys key
  change (entries.take pos ++ (key, value) :: entries.drop pos).Pairwise (fun a b => cmp a.1 b.1 = .lt)
  have before : ∀ e ∈ entries.take pos, cmp e.1 key = .lt := by
    intro e he
    obtain ⟨i, h, eq⟩ := List.mem_iff_getElem.mp he
    have h' := List.length_take (i := pos) (l := entries)
    have iPos : i < pos := by omega
    have iEntries : i < entries.length := by omega
    have iKeys : i < keys.length := by simpa [keys]
    have stop := first_before (fun x => cmp x key != .lt) keys iPos iKeys
    change (cmp keys[i] key != .lt) = false at stop
    have eKey : keys[i] = e.1 := by
      have eq' : entries[i] = e := List.getElem_take.symm.trans eq
      simp [keys, eq']
    simpa [eKey] using stop
  have after : ∀ e ∈ entries.drop pos, cmp key e.1 = .lt := by
    intro e he
    obtain ⟨j, h, eq⟩ := List.mem_iff_getElem.mp he
    have bound : pos < entries.length := by have h' := List.length_drop (i := pos) (l := entries); omega
    have bKeys : pos < keys.length := by simpa [keys]
    have has := first_at (fun x => cmp x key != .lt) keys bKeys
    change (cmp keys[pos] key != .lt) = true at has
    simp only [bne_iff_ne] at has
    have hEq := fresh entries[pos] (List.getElem_mem _)
    have gt : cmp entries[pos].1 key = .gt := by
      have notLt : cmp entries[pos].1 key ≠ .lt := by simpa [keys] using has
      cases h : cmp entries[pos].1 key <;> simp_all
    have firstLt := (laws.reverse key entries[pos].1).mpr gt
    have ePos : pos + j < entries.length := by have h' := List.length_drop (i := pos) (l := entries); omega
    have eq' : entries[pos+j] = e := List.getElem_drop.symm.trans eq
    cases j with
    | zero =>
      have ex : entries[pos] = e := eq'
      simpa only [ex] using firstLt
    | succ j =>
      have edge := List.pairwise_iff_getElem.mp ordered _ _ bound ePos (by omega)
      rw [← eq']
      exact strict_le cmp laws _ _ _ firstLt (by simp [edge])
  have ⟨front, tail, cross⟩ := List.pairwise_append.mp
    (show (entries.take pos ++ entries.drop pos).Pairwise (fun a b => cmp a.1 b.1 = .lt) by simpa using ordered)
  exact List.pairwise_append.mpr ⟨front, List.pairwise_cons.mpr ⟨after, tail⟩, fun a ha b hb => by
    rcases List.mem_cons.mp hb with rfl | rest
    · exact before a ha
    · exact cross a ha b rest⟩

end Vesper.BTreeDescent
