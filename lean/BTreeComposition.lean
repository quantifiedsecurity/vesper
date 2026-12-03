import BTreeDescent
import BTreeInsertion
import BTreePropagation

namespace Vesper.BTreeComposition

open BTreeDescent BTreePropagation

variable {K V Id : Type}

abbrev Entry (K V : Type) := K × V
abbrev RowFrame (K V : Type) := Frame K (Entry K V)

def leafOnly (_ : K) : List (Entry K V) := []

private def before (f : RowFrame K V) : List (Entry K V) := f.before.flatMap Prod.fst
private def after (f : RowFrame K V) : List (Entry K V) := f.after.flatMap Prod.snd

private theorem enclose_leaf (f : RowFrame K V) (child : List (Entry K V)) :
    enclose leafOnly f child = before f ++ child ++ after f := by
  simp [enclose, visits, leafOnly, before, after]

private theorem plug_snoc (frames : List (RowFrame K V)) (f : RowFrame K V)
    (child : List (Entry K V)) :
    plug leafOnly (frames ++ [f]) child = enclose leafOnly f (plug leafOnly frames child) := by
  induction frames generalizing child with
  | nil => simp [plug]
  | cons frame _ ih => simp [plug, ih]

variable (cmp : K → K → Ordering)

def Ordered (entries : List (Entry K V)) : Prop :=
  entries.Pairwise (fun a b => cmp a.1 b.1 = .lt)

-- These equations identify the zipper consumed by insert_parent with the
-- path recorded by the physical search. They describe the input tree.
inductive DescentPath (arena : Arena (K := K) (V := Id))
    (rows : Nat → Nat → List (Entry K V)) (key : K) :
    Nat → Nat → Nat → List (RowFrame K V) → Prop
  | leaf : DescentPath arena rows key node 0 node []
  | step {node height leaf : Nat} {inner : List (RowFrame K V)} {frame : RowFrame K V}
      (separators : arena.seps node = frame.before.map Prod.snd ++ frame.after.map Prod.fst)
      (sepOrder : (arena.seps node).Pairwise (fun a b => cmp a b = .lt))
      (slot : childSlot cmp (arena.seps node) key = frame.before.length)
      (beforeRows : ∀ i (h : i < frame.before.length),
        frame.before[i].1 = rows (arena.kid node i) height)
      (afterRows : ∀ i (h : i < frame.after.length),
        frame.after[i].2 = rows (arena.kid node (frame.before.length + i + 1)) height)
      (beforeRanges : ∀ i (h : i < frame.before.length) e, e ∈ frame.before[i].1 →
        ChildRange cmp (arena.seps node) e.1 i)
      (afterRanges : ∀ i (h : i < frame.after.length) e, e ∈ frame.after[i].2 →
        ChildRange cmp (arena.seps node) e.1 (frame.before.length + i + 1))
      (visited : rows node (height + 1) =
        enclose leafOnly frame (rows (arena.kid node frame.before.length) height))
      (next : DescentPath arena rows key (arena.kid node frame.before.length) height leaf inner) :
      DescentPath arena rows key node (height + 1) leaf (inner ++ [frame])

theorem path_matches_descent {arena : Arena (K := K) (V := Id)}
    {rows : Nat → Nat → List (Entry K V)} {key root height leaf frames}
    (path : DescentPath cmp arena rows key root height leaf frames) :
    descend cmp arena key root height = leaf ∧
    rows root height = plug leafOnly frames (rows leaf 0) := by
  induction path with
  | leaf => simp [descend, plug]
  | step _ _ slot _ _ _ _ visits _ ih =>
    exact ⟨by simpa [descend, slot] using ih.1, by rw [visits, plug_snoc, ih.2]⟩

private theorem enclose_order {f : RowFrame K V} {old new : List (Entry K V)}
    {entry : Entry K V}
    (oldOrdered : Ordered cmp (enclose leafOnly f old)) (newOrdered : Ordered cmp new)
    (origin : ∀ e ∈ new, e ∈ old ∨ e = entry)
    (low : ∀ e ∈ before f, cmp e.1 entry.1 = .lt)
    (high : ∀ e ∈ after f, cmp entry.1 e.1 = .lt) :
    Ordered cmp (enclose leafOnly f new) := by
  unfold Ordered at *
  rw [enclose_leaf, List.append_assoc, List.pairwise_append] at oldOrdered ⊢
  rcases oldOrdered with ⟨pre, oldPost, cross⟩
  obtain ⟨_, post, upper⟩ := List.pairwise_append.mp oldPost
  refine ⟨pre, List.pairwise_append.mpr ⟨newOrdered, post, ?_⟩, ?_⟩
  · intro x hx y hy
    rcases origin x hx with hx | rfl
    · exact upper x hx y hy
    · exact high y hy
  · intro x hx y hy
    rcases List.mem_append.mp hy with hy | hy
    · rcases origin y hy with hy | rfl
      · exact cross x hx y (List.mem_append_left _ hy)
      · exact low x hx
    · exact cross x hx y (List.mem_append_right _ hy)

theorem ordered_path_update (laws : Laws cmp) {arena : Arena (K := K) (V := Id)}
    {rows : Nat → Nat → List (Entry K V)} {entry : Entry K V} {root height leaf frames}
    (path : DescentPath cmp arena rows entry.1 root height leaf frames)
    {new : List (Entry K V)}
    (ordered : Ordered cmp (rows root height))
    (localOrder : Ordered cmp (rows leaf 0) → Ordered cmp new)
    (origin : ∀ e ∈ new, e ∈ rows leaf 0 ∨ e = entry) :
    Ordered cmp (plug leafOnly frames new) ∧
      ∀ e ∈ plug leafOnly frames new, e ∈ rows root height ∨ e = entry := by
  induction path with
  | leaf => exact ⟨localOrder ordered, origin⟩
  | @step node height leaf inner frame _ sepOrder slot _ _ leftRanges rightRanges visits next ih =>
    rw [visits, enclose_leaf] at ordered
    have chosen := (child_range cmp laws (arena.seps node) entry.1 sepOrder)
    rw [slot] at chosen
    have lo : ∀ e ∈ before frame, cmp e.1 entry.1 = .lt := by
      intro x hx
      obtain ⟨pair, hp, hmem⟩ := List.mem_flatMap.mp hx
      obtain ⟨i, hi, eq⟩ := List.mem_iff_getElem.mp hp
      have routed := leftRanges i hi x (by simpa [eq] using hmem)
      exact ordered_across_children cmp laws hi routed chosen
    have hi : ∀ e ∈ after frame, cmp entry.1 e.1 = .lt := by
      intro x hx
      obtain ⟨pair, hp, hmem⟩ := List.mem_flatMap.mp hx
      obtain ⟨i, hi, eq⟩ := List.mem_iff_getElem.mp hp
      have routed := rightRanges i hi x (by simpa [eq] using hmem)
      exact ordered_across_children cmp laws (by omega) chosen routed
    have childOrder := (List.pairwise_append.mp (List.pairwise_append.mp ordered).1).2.1
    obtain ⟨restOrder, provenance⟩ := ih childOrder localOrder origin
    rw [plug_snoc]
    refine ⟨enclose_order cmp (by simpa only [enclose_leaf] using ordered) restOrder provenance lo hi, ?_⟩
    intro e he
    rw [enclose_leaf] at he
    rw [visits, enclose_leaf]
    simp only [List.mem_append] at he ⊢
    rcases he with (he | he) | he
    · exact Or.inl (Or.inl (Or.inl he))
    · rcases provenance e he with hx | hx
      · exact Or.inl (Or.inl (Or.inr hx))
      · exact Or.inr hx
    · exact Or.inl (Or.inr he)

noncomputable def splitCarry (entries : List (Entry K V)) (pos : Nat) (entry : Entry K V) :
    Carry K (Entry K V) :=
  let left := entries.take splitPivot
  let right := entries.drop splitPivot
  let left' := if pos ≤ splitPivot then BTreeInsertion.splice left pos entry else left
  let right' := if pos ≤ splitPivot then right else BTreeInsertion.splice right (pos - splitPivot) entry
  ⟨left', (right'.head?.getD entry).1, right'⟩

theorem leaf_split_expands (entries : List (Entry K V)) (pos : Nat) (entry : Entry K V)
    (full : entries.length = rowCapacity) :
    expand leafOnly (splitCarry entries pos entry) = BTreeInsertion.splice entries pos entry := by
  have leftLen : (entries.take splitPivot).length = splitPivot := by
    rw [List.length_take_of_le (show splitPivot ≤ entries.length by simp [full, splitPivot, rowCapacity])]
  have splice := BTreeInsertion.leaf_split_preserves_bindings
    (entries.take splitPivot) (entries.drop splitPivot) pos entry
  rw [List.take_append_drop] at splice
  by_cases h : pos ≤ splitPivot <;>
    simpa [splitCarry, expand, leafOnly, BTreeInsertion.insertSplit, leftLen, h] using splice

theorem leaf_separator_correct (laws : Laws cmp) (entries : List (Entry K V))
    (pos : Nat) (entry : Entry K V)
    (full : entries.length = rowCapacity)
    (ordered : Ordered cmp (BTreeInsertion.splice entries pos entry)) :
    let carry := splitCarry entries pos entry
    (∃ first tail, carry.right = first :: tail ∧ carry.separator = first.1) ∧
    (∀ e ∈ carry.left, cmp e.1 carry.separator = .lt) ∧
    (∀ e ∈ carry.right, cmp carry.separator e.1 ≠ .gt) := by
  dsimp only
  let carry := splitCarry entries pos entry
  have rightNonempty : carry.right ≠ [] := by
    by_cases left : pos ≤ splitPivot
    · intro h
      change (if pos ≤ splitPivot then entries.drop splitPivot else
        BTreeInsertion.splice (entries.drop splitPivot) (pos - splitPivot) entry) = [] at h
      rw [ite_eq_left left] at h
      have hl := congrArg List.length h
      simp only [List.length_drop, List.length_nil, full, rowCapacity, splitPivot] at hl
      omega
    · simp [carry, splitCarry, left, BTreeInsertion.splice]
  cases hs : carry.right with
  | nil => contradiction
  | cons first tail =>
    have sep : carry.separator = first.1 := by
      change ((carry.right.head?).getD entry).1 = first.1
      simp [hs]
    have both : Ordered cmp (carry.left ++ carry.right) := by
      have eqn : carry.left ++ carry.right = BTreeInsertion.splice entries pos entry := by
        simpa [expand, leafOnly, carry] using leaf_split_expands entries pos entry full
      exact eqn ▸ ordered
    obtain ⟨_, rightOrder, cross⟩ := List.pairwise_append.mp both
    rw [hs] at rightOrder
    refine ⟨⟨first, tail, rfl, sep⟩, ?_, ?_⟩
    · intro e he
      rw [sep]
      exact cross e he first (by simp [hs])
    · intro e he
      rw [sep]
      rcases List.mem_cons.mp he with rfl | ht
      · simp [laws.refl]
      · have strict := (List.pairwise_cons.mp rightOrder).1 e ht
        simp [strict]

private theorem plug_frame (frames : List (RowFrame K V)) :
    ∃ pre post, ∀ child, plug leafOnly frames child = pre ++ child ++ post := by
  induction frames with
  | nil => exact ⟨[], [], fun _ => by simp [plug]⟩
  | cons f rest ih =>
    obtain ⟨pre, post, frame⟩ := ih
    exact ⟨pre ++ before f, after f ++ post, fun child => by
      simp [plug, frame, enclose_leaf, List.append_assoc]⟩

-- The carry is built from the leaf selected by the same physical descent
-- that supplied the ancestor stack. Ordered siblings and existing separator
-- ranges are preconditions; the new ordered traversal is derived.
theorem split_insert_composition (laws : Laws cmp) {arena : Arena (K := K) (V := Id)}
    {rows : Nat → Nat → List (Entry K V)} {key root height leaf frames} (value : V)
    (path : DescentPath cmp arena rows key root height leaf frames)
    (ordered : Ordered cmp (rows root height))
    (full : (rows leaf 0).length = rowCapacity)
    (fresh : ∀ e ∈ rows leaf 0, cmp e.1 key ≠ .eq)
    (physicalKeys : arena.keys leaf = (rows leaf 0).map Prod.fst) :
    let pos := leafPos cmp (arena.keys leaf) key
    let carry := splitCarry (rows leaf 0) pos (key, value)
    descend cmp arena key root height = leaf ∧
    Ordered cmp (propagate leafOnly frames carry) ∧
    ∃ pre post, rows root height = pre ++ rows leaf 0 ++ post ∧
      propagate leafOnly frames carry = pre ++ BTreeInsertion.splice (rows leaf 0) pos (key, value) ++ post := by
  dsimp only
  rw [parent_propagation, leaf_split_expands _ _ _ full]
  obtain ⟨atLeaf, original⟩ := path_matches_descent cmp path
  have localOrdering (h : Ordered cmp (rows leaf 0)) :
      Ordered cmp (BTreeInsertion.splice (rows leaf 0) (leafPos cmp (arena.keys leaf) key) (key, value)) := by
    rw [physicalKeys]
    exact ordered_leaf_insertion cmp laws _ key value h fresh
  have origins : ∀ e ∈ BTreeInsertion.splice (rows leaf 0) (leafPos cmp (arena.keys leaf) key) (key, value),
      e ∈ rows leaf 0 ∨ e = (key, value) := by
    intro e he
    simp only [BTreeInsertion.splice, List.mem_append, List.mem_cons] at he
    rcases he with h | (rfl | h)
    · exact Or.inl (List.mem_of_mem_take h)
    · exact Or.inr rfl
    · exact Or.inl (List.mem_of_mem_drop h)
  have oldToNew := ordered_path_update cmp laws path ordered localOrdering origins
  obtain ⟨pre, post, frame⟩ := plug_frame frames
  exact ⟨atLeaf, oldToNew.1, pre, post, original.trans (frame _), frame _⟩

end Vesper.BTreeComposition
