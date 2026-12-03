import BTreeRouting
import BTreeArenaBindings
import BTreeArenaReach

namespace Vesper.BTreeArenaValidity

open BTreePropagation BTreeDescent BTreeComposition BTreeArenaBindings

variable {K V : Type}

abbrev Slot := Nat
abbrev Leaf := Nat
abbrev Pair (K : Type) := K × Slot

structure LeafArena (K : Type) where
  row : Leaf → List (Pair K)
  forward : Leaf → Option Leaf
  backward : Leaf → Option Leaf

def traversal (arena : LeafArena K) (leaves : List Leaf) : List (Pair K) :=
  leaves.flatMap arena.row

structure LeafValid (cmp : K → K → Ordering) (arena : LeafArena K) (leaves : List Leaf) : Prop where
  distinct : leaves.Nodup
  forward : chain arena.forward leaves
  backward : chain arena.backward leaves.reverse
  fits : ∀ leaf ∈ leaves, (arena.row leaf).length ≤ rowCapacity
  ordered : Ordered cmp (traversal arena leaves)

def setRow (arena : LeafArena K) (leaf : Leaf) (row : List (Pair K)) : LeafArena K :=
  { arena with row := fun id => if id = leaf then row else arena.row id }

-- This is the two-way link edit performed by link_leaf_after. Existing
-- slots outside the two incident edges remain framed.
def splitLeaf (arena : LeafArena K) (leaf fresh : Leaf)
    (left right : List (Pair K)) : LeafArena K where
  row := fun id => if id = leaf then left else if id = fresh then right else arena.row id
  forward := fun id => if id = leaf then some fresh
    else if id = fresh then arena.forward leaf else arena.forward id
  backward := fun id => if id = fresh then some leaf
    else if arena.forward leaf = some id then some fresh else arena.backward id

private theorem old_link {next : Leaf → Option Leaf} {before after : List Leaf} {leaf : Leaf}
    (h : chain next (before ++ leaf :: after)) : next leaf = after.head? := by
  induction before with
  | nil => exact h.1
  | cons x xs ih => exact ih h.2

private theorem chain_frame {old new : Leaf → Option Leaf} {leaves : List Leaf}
    (h : chain old leaves) (same : ∀ l ∈ leaves, new l = old l) : chain new leaves := by
  induction leaves with
  | nil => trivial
  | cons x rest ih =>
    exact ⟨(same x (by simp)).trans h.1, ih h.2 (fun l hl => same l (by simp [hl]))⟩

private theorem split_fits {K : Type} (old : List (Pair K)) (pos : Nat) (entry : Pair K)
    (full : old.length = rowCapacity) :
    let carry := splitCarry old pos entry
    carry.left.length ≤ rowCapacity ∧ carry.right.length ≤ rowCapacity := by
  have spliceLength (items : List (Pair K)) (i : Nat) :
      (BTreeInsertion.splice items i entry).length = items.length + 1 := by
    simp [BTreeInsertion.splice]
    omega
  have l : (old.take splitPivot).length = splitPivot := by
    simp [full, rowCapacity, splitPivot]
  have r : (old.drop splitPivot).length = splitPivot := by
    simp [full, rowCapacity, splitPivot]
  by_cases h : pos ≤ splitPivot <;>
    simp only [splitCarry, h, ite_true, ite_false, spliceLength, l, r] <;> decide

theorem split_backward (arena : LeafArena K) (before after : List Leaf) (leaf fresh : Leaf)
    (left right : List (Pair K))
    (head : arena.forward leaf = after.head?)
    (unique : (before ++ leaf :: after).Nodup)
    (unused : fresh ∉ before ++ leaf :: after)
    (old : chain arena.backward (before ++ leaf :: after).reverse) :
    chain (splitLeaf arena leaf fresh left right).backward (before ++ leaf :: fresh :: after).reverse := by
  rw [List.reverse_append, List.reverse_cons] at old
  rw [List.reverse_append, List.reverse_cons, List.reverse_cons]
  simp only [List.append_assoc, List.singleton_append] at old ⊢
  cases after with
  | nil =>
    refine ⟨by simp [splitLeaf], chain_frame old ?_⟩
    intro id hid
    have different : id ≠ fresh := by
      intro eq
      subst id
      exact unused (by simpa [or_comm] using hid)
    simp [splitLeaf, different, head]
  | cons nr rest =>
    rw [List.reverse_cons, List.append_assoc, List.singleton_append] at old ⊢
    have nrMembers : nr ∉ rest.reverse ++ leaf :: before.reverse := by
      have nrUnique := List.nodup_cons.mp (List.nodup_append.mp unique).2.1
      have notTail := (List.nodup_cons.mp nrUnique.2).1
      have notLeaf : nr ≠ leaf := fun h => nrUnique.1 (by simp [h])
      have notBefore : nr ∉ before := by
        intro h
        exact (List.nodup_append.mp unique).2.2 nr h nr (by simp) rfl
      simp [notTail, notLeaf, notBefore]
    have other : fresh ≠ nr ∧ fresh ≠ leaf := by
      constructor <;> intro eq <;> exact unused (by simp [eq])
    apply cursor_chain_split arena.backward (splitLeaf arena leaf fresh left right).backward
      rest.reverse (leaf :: before.reverse) nr fresh old
    · intro id present
      have nEq : id ≠ nr := fun eq => nrMembers (eq ▸ present)
      have fEq : id ≠ fresh := by
        intro eq
        subst id
        apply unused
        simp only [List.mem_append, List.mem_reverse, List.mem_cons] at present ⊢
        rcases present with h | h | h
        · exact Or.inr (Or.inr (Or.inr h))
        · exact Or.inr (Or.inl h)
        · exact Or.inl h
      simp [splitLeaf, Ne.symm nEq, fEq, head]
    · simp [splitLeaf, Ne.symm other.1, head]
    · have edge := old_link old
      simpa [splitLeaf] using edge.symm

private theorem leaf_not_neighbors {before after : List Leaf} {leaf : Leaf}
    (distinct : (before ++ leaf :: after).Nodup) : leaf ∉ before ++ after := by
  intro seen
  rcases List.mem_append.mp seen with inBefore | inAfter
  · exact (List.nodup_append.mp distinct).2.2 leaf inBefore leaf (by simp) rfl
  · exact (List.nodup_cons.mp (List.nodup_append.mp distinct).2.1).1 inAfter

private theorem split_distinct {before after : List Leaf} {leaf fresh : Leaf}
    (distinct : (before ++ leaf :: after).Nodup)
    (new : fresh ∉ before ++ leaf :: after) :
    (before ++ leaf :: fresh :: after).Nodup := by
  have middle : (before ++ leaf :: fresh :: after).Perm (fresh :: (before ++ leaf :: after)) := by
    simpa using (List.perm_middle (a := fresh) (l₁ := before ++ [leaf]) (l₂ := after))
  exact middle.symm.nodup (List.nodup_cons.mpr ⟨new, distinct⟩)

private theorem flatMap_frame {old new : Leaf → List (Pair K)} (leaves : List Leaf)
    (unchanged : ∀ l ∈ leaves, new l = old l) :
    leaves.flatMap new = leaves.flatMap old := by
  induction leaves with
  | nil => rfl
  | cons l rest ih =>
    simp only [List.flatMap_cons, unchanged l (by simp)]
    rw [ih (fun a ha => unchanged a (List.mem_cons_of_mem _ ha))]

structure InsertAt (cmp : K → K → Ordering) (key : K)
    (old : LeafArena K) (before after : List Leaf) (leaf : Leaf) where
  arena : BTreeDescent.Arena (K := K) (V := Slot)
  rows : Nat → Nat → List (Pair K)
  root : Nat
  height : Nat
  frames : List (RowFrame K Slot)
  descend : DescentPath cmp arena rows key root height leaf frames
  leaves : rows root height = traversal old (before ++ leaf :: after)
  leafRow : rows leaf 0 = old.row leaf
  keys : arena.keys leaf = (old.row leaf).map Prod.fst
  frame : ∀ replacement, plug leafOnly frames replacement =
    traversal old before ++ replacement ++ traversal old after

private theorem splice_order {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : LeafArena K} {before after : List Leaf} {leaf : Leaf} {key : K} (id : Slot)
    (was : LeafValid cmp old (before ++ leaf :: after))
    (chosen : InsertAt cmp key old before after leaf)
    (fresh : ∀ e ∈ old.row leaf, cmp e.1 key ≠ .eq) :
    let pos := leafPos cmp (chosen.arena.keys leaf) key
    Ordered cmp (traversal old before ++ BTreeInsertion.splice (old.row leaf) pos (key, id) ++
      traversal old after) := by
  dsimp only
  have fstOrder : Ordered cmp (chosen.rows chosen.root chosen.height) := chosen.leaves ▸ was.ordered
  let row := BTreeInsertion.splice (old.row leaf) (leafPos cmp (chosen.arena.keys leaf) key) (key, id)
  have localOrder (valid : Ordered cmp (chosen.rows leaf 0)) : Ordered cmp row := by
    have h : Ordered cmp (old.row leaf) := chosen.leafRow ▸ valid
    dsimp only [row]
    rw [chosen.keys]
    exact ordered_leaf_insertion cmp laws (old.row leaf) key id h fresh
  have origin : ∀ e ∈ row, e ∈ chosen.rows leaf 0 ∨ e = (key, id) := by
    intro e found
    rw [chosen.leafRow]
    simp only [row, BTreeInsertion.splice, List.mem_append, List.mem_cons] at found
    rcases found with h | rfl | h
    · exact Or.inl (List.mem_of_mem_take h)
    · exact Or.inr rfl
    · exact Or.inl (List.mem_of_mem_drop h)
  simpa only [chosen.frame] using (ordered_path_update cmp laws chosen.descend fstOrder localOrder origin).1

theorem nonfull_leaf_insert {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : LeafArena K} {before after : List Leaf} {leaf : Leaf} {key : K} (id : Slot)
    (was : LeafValid cmp old (before ++ leaf :: after))
    (chosen : InsertAt cmp key old before after leaf)
    (fresh : ∀ e ∈ old.row leaf, cmp e.1 key ≠ .eq) (room : (old.row leaf).length < rowCapacity) :
    let pos := leafPos cmp (chosen.arena.keys leaf) key
    let row := BTreeInsertion.splice (old.row leaf) pos (key, id)
    let out := setRow old leaf row
    LeafValid cmp out (before ++ leaf :: after) ∧
      traversal out (before ++ leaf :: after) = traversal old before ++ row ++ traversal old after := by
  dsimp only
  let row := BTreeInsertion.splice (old.row leaf) (leafPos cmp (chosen.arena.keys leaf) key) (key, id)
  let out := setRow old leaf row
  have neighbors := leaf_not_neighbors was.distinct
  have frame (ls : List Leaf) (survive : ∀ x ∈ ls, x ∈ before ++ after) :
      ls.flatMap out.row = ls.flatMap old.row := by
    apply flatMap_frame
    intro l h
    have ne : l ≠ leaf := fun eq => neighbors (eq ▸ survive l h)
    simp [out, setRow, ne]
  have unchanged : traversal out (before ++ leaf :: after) = traversal old before ++ row ++ traversal old after := by
    simp only [traversal, List.flatMap_append, List.flatMap_cons,
      frame before (fun _ h => List.mem_append_left _ h), frame after (fun _ h => List.mem_append_right _ h)]
    simp [out, setRow, List.append_assoc]
  refine ⟨⟨was.distinct, was.forward, was.backward, ?_, ?_⟩, unchanged⟩
  · intro l hl
    by_cases eq : l = leaf
    · subst l
      have cells : row.length = (old.row leaf).length + 1 := by
        simp [row, BTreeInsertion.splice]
        omega
      have atLeaf : out.row leaf = row := by simp [out, setRow]
      rw [atLeaf, cells]
      exact Nat.succ_le_of_lt room
    · simpa [out, setRow, eq] using was.fits l hl
  · rw [unchanged]
    exact splice_order laws id was chosen fresh

theorem full_leaf_insert {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : LeafArena K} {before after : List Leaf} {leaf : Leaf} {key : K} (id : Slot) (rightLeaf : Leaf)
    (was : LeafValid cmp old (before ++ leaf :: after))
    (chosen : InsertAt cmp key old before after leaf)
    (fresh : ∀ e ∈ old.row leaf, cmp e.1 key ≠ .eq)
    (unused : rightLeaf ∉ before ++ leaf :: after) (full : (old.row leaf).length = rowCapacity) :
    let pos := leafPos cmp (chosen.arena.keys leaf) key
    let carry := splitCarry (old.row leaf) pos (key, id)
    let out := splitLeaf old leaf rightLeaf carry.left carry.right
    let leaves := before ++ leaf :: rightLeaf :: after
    LeafValid cmp out leaves ∧
      traversal out leaves = traversal old before ++ BTreeInsertion.splice (old.row leaf) pos (key, id) ++
        traversal old after := by
  dsimp only
  let pos := leafPos cmp (chosen.arena.keys leaf) key
  let carry := splitCarry (old.row leaf) pos (key, id)
  let out := splitLeaf old leaf rightLeaf carry.left carry.right
  have neighbors := leaf_not_neighbors was.distinct
  have ne : rightLeaf ≠ leaf := fun eq => unused (by simp [eq])
  have unchanged : ∀ x ∈ before ++ after, out.row x = old.row x := by
    intro l hl
    have notOld : l ≠ leaf := fun eq => neighbors (eq ▸ hl)
    have notFresh : l ≠ rightLeaf := by
      intro eq
      subst l
      apply unused
      rcases List.mem_append.mp hl with h | h
      · exact List.mem_append_left _ h
      · exact List.mem_append_right _ (List.mem_cons_of_mem _ h)
    simp [out, splitLeaf, notOld, notFresh]
  have left : out.row leaf = carry.left := by simp [out, splitLeaf]
  have right : out.row rightLeaf = carry.right := by simp [out, splitLeaf, ne]
  have joined : carry.left ++ carry.right = BTreeInsertion.splice (old.row leaf) pos (key, id) := by
    simpa [carry, expand, leafOnly] using leaf_split_expands (old.row leaf) pos (key, id) full
  have observed : traversal out (before ++ leaf :: rightLeaf :: after) =
      traversal old before ++ BTreeInsertion.splice (old.row leaf) pos (key, id) ++ traversal old after := by
    rw [← joined, traversal, List.flatMap_append, List.flatMap_cons, List.flatMap_cons, left, right]
    rw [flatMap_frame before (fun _ h => unchanged _ (List.mem_append_left _ h)),
      flatMap_frame after (fun _ h => unchanged _ (List.mem_append_right _ h))]
    simp [traversal, List.append_assoc]
  have forward := cursor_chain_split old.forward out.forward before after leaf rightLeaf was.forward (by
    intro x hx
    have notOld : x ≠ leaf := fun eq => neighbors (eq ▸ hx)
    have notFresh : x ≠ rightLeaf := by
      intro eq
      subst x
      apply unused
      rcases List.mem_append.mp hx with h | h
      · exact List.mem_append_left _ h
      · exact List.mem_append_right _ (List.mem_cons_of_mem _ h)
    simp [out, splitLeaf, notOld, notFresh]) (by simp [out, splitLeaf]) (by simp [out, splitLeaf, ne])
  have backward := split_backward old before after leaf rightLeaf carry.left carry.right
    (old_link was.forward) was.distinct unused was.backward
  refine ⟨⟨split_distinct was.distinct unused, forward, backward, ?_, ?_⟩, observed⟩
  · intro x h
    have fits := split_fits (old.row leaf) pos (key, id) full
    by_cases oldLeaf : x = leaf
    · subst x
      rw [left]
      exact fits.1
    by_cases newLeaf : x = rightLeaf
    · subst x
      rw [right]
      exact fits.2
    have other : x ∈ before ++ after := by
      simpa [oldLeaf, newLeaf] using h
    rw [unchanged x other]
    apply was.fits
    rcases List.mem_append.mp other with h | h
    · exact List.mem_append_left _ h
    · exact List.mem_append_right _ (List.mem_cons_of_mem _ h)
  · rw [observed]
    exact splice_order laws id was chosen fresh

structure Snapshot (K V : Type) where
  leaves : LeafArena K
  vals : Array V
  vkeys : Array K
  count : Nat

noncomputable def bindings (cmp : K → K → Ordering) (s : Snapshot K V) (order : List Leaf) : K → Option V :=
  binding cmp (traversal s.leaves order) s.vals

structure Valid (cmp : K → K → Ordering) (s : Snapshot K V) (order : List Leaf) : Prop where
  reachableLeaves : LeafValid cmp s.leaves order
  dense : DenseValid cmp (traversal s.leaves order) s.vals s.vkeys
  count : s.count = s.vals.size

def Appended (old : Snapshot K V) (out : LeafArena K) (key : K) (value : V) : Snapshot K V :=
  ⟨out, old.vals.push value, old.vkeys.push key, old.count + 1⟩

def InsertPost (cmp : K → K → Ordering) (old out : Snapshot K V)
    (order nextOrd : List Leaf) (key : K) (value : V) (returned : Option V) : Prop :=
  Valid cmp out nextOrd ∧ returned = bindings cmp old order key ∧
  ∀ q, bindings cmp out nextOrd q =
    if cmp key q = .eq then some value else bindings cmp old order q

theorem fresh_insert_return {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : Snapshot K V} {before after : List Leaf} {leaf : Leaf} {key : K}
    (value : V) (rightLeaf : Leaf) (was : Valid cmp old (before ++ leaf :: after))
    (chosen : InsertAt cmp key old.leaves before after leaf)
    (miss : ∀ e ∈ traversal old.leaves (before ++ leaf :: after), cmp e.1 key ≠ .eq)
    (allocation : (old.leaves.row leaf).length = rowCapacity → rightLeaf ∉ before ++ leaf :: after) :
    let pos := leafPos cmp (chosen.arena.keys leaf) key
    let entry := (key, old.vals.size)
    let row := old.leaves.row leaf
    let carry := splitCarry row pos entry
    let sourceResult :=
      if row.length < rowCapacity then
        (setRow old.leaves leaf (BTreeInsertion.splice row pos entry), before ++ leaf :: after)
      else (splitLeaf old.leaves leaf rightLeaf carry.left carry.right, before ++ leaf :: rightLeaf :: after)
    InsertPost cmp old (Appended old sourceResult.1 key value) (before ++ leaf :: after)
      sourceResult.2 key value none := by
  dsimp only
  have oldTraversal : traversal old.leaves (before ++ leaf :: after) =
      traversal old.leaves before ++ old.leaves.row leaf ++ traversal old.leaves after := by
    simp [traversal, List.append_assoc]
  have leafFresh : ∀ e ∈ old.leaves.row leaf, cmp e.1 key ≠ .eq := by
    intro e h
    exact miss e (by rw [oldTraversal]; simp [h])
  have finish (out : LeafArena K) (nextOrder : List Leaf)
      (leafValid : LeafValid cmp out nextOrder)
      (seen : traversal out nextOrder = traversal old.leaves before ++
        BTreeInsertion.splice (old.leaves.row leaf) (leafPos cmp (chosen.arena.keys leaf) key)
          (key, old.vals.size) ++ traversal old.leaves after) :
      InsertPost cmp old (Appended old out key value) (before ++ leaf :: after) nextOrder key value none := by
    have edit := indexed_leaf_binding cmp laws (traversal old.leaves before) (old.leaves.row leaf)
      (traversal old.leaves after) (leafPos cmp (chosen.arena.keys leaf) key) old.vals old.vkeys key
      value (oldTraversal ▸ was.dense) (oldTraversal ▸ miss)
    dsimp only at edit
    rw [← seen, ← oldTraversal] at edit
    exact ⟨⟨leafValid, edit.1, by simp [Appended, was.count]⟩, edit.2.1, edit.2.2⟩
  split
  · rename_i room
    have step := nonfull_leaf_insert laws old.vals.size was.reachableLeaves chosen leafFresh room
    exact finish _ _ step.1 step.2
  · rename_i noRoom
    have oldFits := was.reachableLeaves.fits leaf (by simp)
    have full : (old.leaves.row leaf).length = rowCapacity := by omega
    have step := full_leaf_insert laws old.vals.size rightLeaf was.reachableLeaves chosen leafFresh
      (allocation full) full
    exact finish _ _ step.1 step.2

theorem replace_insert_return {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : Snapshot K V} {order : List Leaf} (was : Valid cmp old order)
    (stored key : K) (id : Slot) (value : V)
    (body : (stored, id) ∈ traversal old.leaves order) (equiv : cmp stored key = .eq) :
    let out := { old with vals := old.vals.setIfInBounds id value }
    InsertPost cmp old out order order key value (old.vals[id]?) := by
  have edit := replace_binding cmp laws (traversal old.leaves order) old.vals old.vkeys was.dense
    was.reachableLeaves.ordered stored key id value body equiv
  exact ⟨⟨was.reachableLeaves, edit.1, by simp [was.count]⟩, edit.2.1, edit.2.2⟩

def emptyLeaf (old : LeafArena K) (leaf : Leaf) (key : K) : LeafArena K where
  row := (setRow old leaf [(key, 0)]).row
  forward := fun l => if l = leaf then none else old.forward l
  backward := fun l => if l = leaf then none else old.backward l

theorem empty_insert_return {cmp : K → K → Ordering} (laws : Laws cmp)
    (old : Snapshot K V) (leaf : Leaf) (key : K) (value : V)
    (emptyVals : old.vals = #[]) (emptyKeys : old.vkeys = #[]) (emptyCount : old.count = 0) :
    InsertPost cmp old (Appended old (emptyLeaf old.leaves leaf key) key value) [] [leaf] key value none := by
  have read : traversal (emptyLeaf old.leaves leaf key) [leaf] = [(key, 0)] := by
    simp [traversal, emptyLeaf, setRow]
  have edit := empty_binding cmp laws key value
  have leafValid : LeafValid cmp (emptyLeaf old.leaves leaf key) [leaf] := by
    constructor
    · simp
    · simp [chain, emptyLeaf]
    · simp [chain, emptyLeaf]
    · simp [emptyLeaf, setRow, rowCapacity]
    · simp [read, Ordered]
  refine ⟨⟨leafValid, ?_, ?_⟩, ?_, ?_⟩
  · simpa [Appended, read, emptyVals, emptyKeys] using edit.1
  · simp [Appended, emptyVals, emptyCount]
  · simpa [bindings, traversal, emptyVals] using edit.2.1
  · simp only [bindings, Appended, read, emptyVals]
    simpa [traversal, binding, idAt] using edit.2.2

abbrev PhysicalPath := List BTreeArenaReach.Frame

noncomputable def prefixLeaves (path : PhysicalPath) (leaf : Leaf) : List Leaf :=
  BTreeArenaReach.leafIds (BTreeArenaReach.context path (.leaf leaf)).1

noncomputable def suffixLeaves (path : PhysicalPath) (leaf : Leaf) : List Leaf :=
  BTreeArenaReach.leafIds (BTreeArenaReach.context path (.leaf leaf)).2

-- Rep reads the actual branch child-address rows and excludes every
-- repeated node in the reachable tree, hence every reachable cycle.
def PhysicalValid (cmp : K → K → Ordering) (state : Snapshot K V)
    (children : BTreeArenaReach.Arena) (tree : BTreeArenaReach.Tree) : Prop :=
  BTreeArenaReach.Rep children tree ∧ Valid cmp state (BTreeArenaReach.leaves tree)

theorem split_arena_insert_return {cmp : K → K → Ordering} (laws : Laws cmp)
    {children : BTreeArenaReach.Arena} {old : Snapshot K V}
    (path : PhysicalPath) (leaf freshLeaf nextInternal : Nat) (key : K) (value : V)
    (was : PhysicalValid cmp old children (BTreeArenaReach.plug path (.leaf leaf)))
    (chosen : InsertAt cmp key old.leaves (prefixLeaves path leaf) (suffixLeaves path leaf) leaf)
    (full : (old.leaves.row leaf).length = rowCapacity)
    (allocatedBranches : ∀ i,
      BTreeArenaReach.Addr.branch i ∈ BTreeArenaReach.nodes (BTreeArenaReach.plug path (.leaf leaf)) →
        i < nextInternal)
    (allocatedLeaves : ∀ i,
      BTreeArenaReach.Addr.leaf i ∈ BTreeArenaReach.nodes (BTreeArenaReach.plug path (.leaf leaf)) →
        i < freshLeaf)
    (miss : ∀ e ∈ traversal old.leaves (BTreeArenaReach.leaves (BTreeArenaReach.plug path (.leaf leaf))),
      cmp e.1 key ≠ .eq) :
    let graph := BTreeArenaReach.grow path (.leaf leaf) (.leaf freshLeaf) nextInternal
    let pos := leafPos cmp (chosen.arena.keys leaf) key
    let carry := splitCarry (old.leaves.row leaf) pos (key, old.vals.size)
    let out := Appended old (splitLeaf old.leaves leaf freshLeaf carry.left carry.right) key value
    PhysicalValid cmp out (BTreeArenaReach.install children graph.writes) graph.tree ∧
    none = bindings cmp old (BTreeArenaReach.leaves (BTreeArenaReach.plug path (.leaf leaf))) key ∧
    ∀ q, bindings cmp out (BTreeArenaReach.leaves graph.tree) q =
      if cmp key q = .eq then some value else
        bindings cmp old (BTreeArenaReach.leaves (BTreeArenaReach.plug path (.leaf leaf))) q := by
  dsimp only
  obtain ⟨input, output⟩ := BTreeArenaReach.split_leaves path leaf freshLeaf nextInternal
  have noAlias : freshLeaf ∉ BTreeArenaReach.leaves (BTreeArenaReach.plug path (.leaf leaf)) := by
    intro appears
    obtain ⟨addr, counted, same⟩ := List.mem_filterMap.mp appears
    cases addr with
    | branch i => cases same
    | leaf i =>
      have eq : i = freshLeaf := Option.some.inj same
      subst i
      exact (Nat.lt_irrefl _ (allocatedLeaves _ counted))
  have edit := fresh_insert_return laws value freshLeaf (input ▸ was.2) chosen
    (input ▸ miss) (fun _ => input ▸ noAlias)
  have noRoom : ¬ (old.leaves.row leaf).length < rowCapacity := by omega
  simp only [noRoom, ite_false, InsertPost] at edit
  have graph := BTreeArenaReach.split_rep children path leaf freshLeaf nextInternal
    was.1 allocatedBranches allocatedLeaves
  have oldLeaves : BTreeArenaReach.leaves (BTreeArenaReach.plug path (.leaf leaf)) =
      prefixLeaves path leaf ++ leaf :: suffixLeaves path leaf := input
  have newLeaves : BTreeArenaReach.leaves (BTreeArenaReach.grow path (.leaf leaf) (.leaf freshLeaf) nextInternal).tree =
      prefixLeaves path leaf ++ leaf :: freshLeaf :: suffixLeaves path leaf := output
  unfold PhysicalValid
  rw [oldLeaves, newLeaves]
  exact ⟨⟨graph, edit.1⟩, edit.2.1, edit.2.2⟩

theorem unsplit_arena_insert_return {cmp : K → K → Ordering} (laws : Laws cmp)
    {children : BTreeArenaReach.Arena} {old : Snapshot K V}
    (path : PhysicalPath) (leaf : Leaf) (key : K) (value : V)
    (was : PhysicalValid cmp old children (BTreeArenaReach.plug path (.leaf leaf)))
    (chosen : InsertAt cmp key old.leaves (prefixLeaves path leaf) (suffixLeaves path leaf) leaf)
    (room : (old.leaves.row leaf).length < rowCapacity)
    (miss : ∀ e ∈ traversal old.leaves (BTreeArenaReach.leaves (BTreeArenaReach.plug path (.leaf leaf))),
      cmp e.1 key ≠ .eq) :
    let pos := leafPos cmp (chosen.arena.keys leaf) key
    let row := BTreeInsertion.splice (old.leaves.row leaf) pos (key, old.vals.size)
    let out := Appended old (setRow old.leaves leaf row) key value
    PhysicalValid cmp out children (BTreeArenaReach.plug path (.leaf leaf)) ∧
    none = bindings cmp old (BTreeArenaReach.leaves (BTreeArenaReach.plug path (.leaf leaf))) key ∧
    ∀ q, bindings cmp out (BTreeArenaReach.leaves (BTreeArenaReach.plug path (.leaf leaf))) q =
      if cmp key q = .eq then some value else
        bindings cmp old (BTreeArenaReach.leaves (BTreeArenaReach.plug path (.leaf leaf))) q := by
  dsimp only
  obtain ⟨input, _⟩ := BTreeArenaReach.split_leaves path leaf 0 0
  have edit := fresh_insert_return laws value 0 (input ▸ was.2) chosen
    (input ▸ miss) (fun full => False.elim ((Nat.ne_of_lt room) full))
  simp only [room, ite_true, InsertPost] at edit
  exact ⟨⟨was.1, input.symm ▸ edit.1⟩, input.symm ▸ edit.2.1, input.symm ▸ edit.2.2⟩

theorem replace_arena_insert_return {cmp : K → K → Ordering} (laws : Laws cmp)
    {children : BTreeArenaReach.Arena} {tree : BTreeArenaReach.Tree} {old : Snapshot K V}
    (was : PhysicalValid cmp old children tree) (stored key : K) (id : Slot) (value : V)
    (body : (stored, id) ∈ traversal old.leaves (BTreeArenaReach.leaves tree))
    (equiv : cmp stored key = .eq) :
    let out := { old with vals := old.vals.setIfInBounds id value }
    PhysicalValid cmp out children tree ∧
    old.vals[id]? = bindings cmp old (BTreeArenaReach.leaves tree) key ∧
    ∀ q, bindings cmp out (BTreeArenaReach.leaves tree) q =
      if cmp key q = .eq then some value else bindings cmp old (BTreeArenaReach.leaves tree) q := by
  have edit := replace_insert_return laws was.2 stored key id value body equiv
  exact ⟨⟨was.1, edit.1⟩, edit.2.1, edit.2.2⟩

theorem empty_arena_insert_return {cmp : K → K → Ordering} (laws : Laws cmp)
    (children : BTreeArenaReach.Arena) (old : Snapshot K V) (leaf : Leaf) (key : K) (value : V)
    (emptyVals : old.vals = #[]) (emptyKeys : old.vkeys = #[]) (emptyCount : old.count = 0) :
    let out := Appended old (emptyLeaf old.leaves leaf key) key value
    PhysicalValid cmp out children (.leaf leaf) ∧
    none = bindings cmp old [] key ∧
    ∀ q, bindings cmp out [leaf] q = if cmp key q = .eq then some value else bindings cmp old [] q := by
  have edit := empty_insert_return laws old leaf key value emptyVals emptyKeys emptyCount
  have singleton : BTreeArenaReach.leaves (.leaf leaf) = [leaf] := by
    simp [BTreeArenaReach.leaves, BTreeArenaReach.nodes, BTreeArenaReach.records]
  exact ⟨⟨BTreeArenaReach.singleton children leaf, singleton.symm ▸ edit.1⟩, edit.2.1, edit.2.2⟩

end Vesper.BTreeArenaValidity
