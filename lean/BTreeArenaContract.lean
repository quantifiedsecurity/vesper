import BTreeArenaValidity
import BTreeArenaLookup
import BTreeArenaRoutes
import BTreeArenaPath
import BTreeArenaFences
import BTreeArenaFenceUpdate
import BTreeArenaCursor

namespace Vesper.BTreeArenaContract

open BTreeArenaValidity BTreeArenaLookup BTreeDescent

variable {K V : Type}

-- A single graph interpretation serves the physical search and cursor.
structure RootValid (cmp : K → K → Ordering) (state : Snapshot K V)
    (children : BTreeArenaReach.Arena) (separators : Nat → List K)
    (height : Nat) (root : BTreeArenaReach.Tree) : Prop where
  physical : PhysicalValid cmp state children root
  layout : Layout cmp separators state.leaves.row height root

def Returned (cmp : K → K → Ordering) (before after : Snapshot K V)
    (oldOrder : List Nat) (kids : BTreeArenaReach.Arena) (separators : Nat → List K)
    (height : Nat) (root : BTreeArenaReach.Tree) (key : K) (value : V) (result : Option V) : Prop :=
  RootValid cmp after kids separators height root ∧
  result = bindings cmp before oldOrder key ∧ ∀ q,
    bindings cmp after (BTreeArenaReach.leaves root) q =
      if cmp key q = .eq then some value else bindings cmp before oldOrder q

theorem empty_insert {cmp : K → K → Ordering} (laws : Laws cmp)
    (old : Snapshot K V) (kids : BTreeArenaReach.Arena) (separators : Nat → List K)
    (leaf : Nat) (key : K) (value : V)
    (noValues : old.vals = #[]) (noKeys : old.vkeys = #[]) (zero : old.count = 0) :
    let out := Appended old (emptyLeaf old.leaves leaf key) key value
    Returned cmp old out [] kids separators 0 (.leaf leaf) key value none := by
  have edit := empty_arena_insert_return laws kids old leaf key value noValues noKeys zero
  have leaves : BTreeArenaReach.leaves (.leaf leaf) = [leaf] := by
    simp [BTreeArenaReach.leaves, BTreeArenaReach.nodes, BTreeArenaReach.records]
  refine ⟨⟨edit.1, .leaf⟩, edit.2.1, ?_⟩
  intro q
  rw [leaves]
  exact edit.2.2 q

theorem replace_insert {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : Snapshot K V} {kids : BTreeArenaReach.Arena} {separators : Nat → List K}
    {height : Nat} {root : BTreeArenaReach.Tree}
    (was : RootValid cmp old kids separators height root)
    (stored key : K) (slot : Slot) (value : V)
    (found : (stored, slot) ∈ traversal old.leaves (BTreeArenaReach.leaves root))
    (same : cmp stored key = .eq) :
    let out := { old with vals := old.vals.setIfInBounds slot value }
    Returned cmp old out (BTreeArenaReach.leaves root) kids separators height root
      key value (old.vals[slot]?) := by
  have replacement := replace_arena_insert_return laws was.physical stored key slot value found same
  exact ⟨⟨replacement.1, was.layout⟩, replacement.2⟩

noncomputable def physicalPosition (cmp : K → K → Ordering)
    (state : Snapshot K V) (kids : BTreeArenaReach.Arena) (seps : Nat → List K)
    (height : Nat) (tree : BTreeArenaReach.Tree) (q : K) : Option Slot :=
  position cmp (physical kids seps state.leaves.row) q (nodeId (BTreeArenaReach.root tree)) height

noncomputable def physicalBinding (cmp : K → K → Ordering)
    (state : Snapshot K V) (kids : BTreeArenaReach.Arena) (seps : Nat → List K)
    (height : Nat) (tree : BTreeArenaReach.Tree) (q : K) : Option V :=
  (physicalPosition cmp state kids seps height tree q).bind fun slot => state.vals[slot]?

theorem root_lookup_agrees {cmp : K → K → Ordering} (laws : Laws cmp)
    {s : Snapshot K V} {kids : BTreeArenaReach.Arena} {seps : Nat → List K}
    {height : Nat} {tree : BTreeArenaReach.Tree}
    (ready : RootValid cmp s kids seps height tree) (q : K) :
    physicalBinding cmp s kids seps height tree q = bindings cmp s (BTreeArenaReach.leaves tree) q ∧
    (physicalPosition cmp s kids seps height tree q = none ↔
      ∀ e ∈ traversal s.leaves (BTreeArenaReach.leaves tree), cmp e.1 q ≠ .eq) := by
  have h := tree_binding laws ready.physical.1 ready.layout ready.physical.2.reachableLeaves.ordered s.vals q
  exact h.2

theorem root_cursor_agrees {cmp : K → K → Ordering}
    {s : Snapshot K V} {kids : BTreeArenaReach.Arena} {seps : Nat → List K}
    {height : Nat} {tree : BTreeArenaReach.Tree}
    (ready : RootValid cmp s kids seps height tree) :
    let id := BTreeArenaCursor.firstLeaf (physical kids seps s.leaves.row).kid
      (nodeId (BTreeArenaReach.root tree)) height
    ∃ first, BTreeArenaCursor.Settle s.leaves.row s.leaves.forward (some id) 0 first ∧
      BTreeArenaCursor.Walk s.leaves.row s.leaves.forward first (traversal s.leaves (BTreeArenaReach.leaves tree)) ∧
      ∀ observed, BTreeArenaCursor.Walk s.leaves.row s.leaves.forward first observed →
        observed = traversal s.leaves (BTreeArenaReach.leaves tree) :=
  BTreeArenaCursor.cursor_first_to_end ready.layout ready.physical.1 ready.physical.2.reachableLeaves.forward

theorem replace_found {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : Snapshot K V} {kids : BTreeArenaReach.Arena} {seps : Nat → List K}
    {height : Nat} {tree : BTreeArenaReach.Tree}
    (was : RootValid cmp old kids seps height tree) (key : K) (value : V) (slot : Slot)
    (found : physicalPosition cmp old kids seps height tree key = some slot) :
    let out := { old with vals := old.vals.setIfInBounds slot value }
    Returned cmp old out (BTreeArenaReach.leaves tree) kids seps height tree
      key value (old.vals[slot]?) := by
  obtain ⟨stored, member, same⟩ := (tree_hit laws was.physical.1 was.layout
    was.physical.2.reachableLeaves.ordered key slot).mp found
  exact replace_insert laws was stored key slot value member same

theorem returned_lookup {cmp : K → K → Ordering} (laws : Laws cmp)
    {before after : Snapshot K V} {oldOrd : List Nat}
    {kids : BTreeArenaReach.Arena} {seps : Nat → List K}
    {height : Nat} {tree : BTreeArenaReach.Tree} {key : K} {value : V} {result : Option V}
    (ret : Returned cmp before after oldOrd kids seps height tree key value result) :
    ∀ q, physicalBinding cmp after kids seps height tree q =
      if cmp key q = .eq then some value else bindings cmp before oldOrd q := by
  intro q
  exact (root_lookup_agrees laws ret.1 q).1.trans (ret.2.2 q)

theorem physical_return {cmp : K → K → Ordering} (laws : Laws cmp)
    {before after : Snapshot K V}
    {oldKids newKids : BTreeArenaReach.Arena} {oldSeps newSeps : Nat → List K}
    {oldHeight newHeight : Nat} {oldTree newTree : BTreeArenaReach.Tree}
    {key : K} {value : V} {result : Option V}
    (old : RootValid cmp before oldKids oldSeps oldHeight oldTree)
    (ret : Returned cmp before after (BTreeArenaReach.leaves oldTree) newKids newSeps newHeight newTree
      key value result) :
    result = physicalBinding cmp before oldKids oldSeps oldHeight oldTree key ∧
    ∀ q, physicalBinding cmp after newKids newSeps newHeight newTree q =
      if cmp key q = .eq then some value else physicalBinding cmp before oldKids oldSeps oldHeight oldTree q := by
  refine ⟨ret.2.1.trans (root_lookup_agrees laws old key).1.symm, fun q => ?_⟩
  rw [(root_lookup_agrees laws old q).1]
  exact returned_lookup laws ret q

open BTreeArenaReach (Tree Addr root records leaves nodes forestRecords)

-- Limits are the allocated lengths of the two count arenas. Old IDs
-- survive growth, while fresh internal IDs fill exactly the new suffix.
structure Limited (tree : Tree) (leafLimit branchLimit : Nat) : Prop where
  leaf : ∀ i, Addr.leaf i ∈ nodes tree → i < leafLimit
  branch : ∀ i, Addr.branch i ∈ nodes tree → i < branchLimit

theorem growth_limits (path : PhysicalPath) (leaf freshLeaf freshBranch : Nat)
    (old : Limited (BTreeArenaReach.plug path (.leaf leaf)) freshLeaf freshBranch) :
    let result := BTreeArenaReach.grow path (.leaf leaf) (.leaf freshLeaf) freshBranch
    Limited result.tree (freshLeaf + 1) result.limit := by
  dsimp only
  constructor
  · intro i owned
    rcases (BTreeArenaReach.owned_addresses path (.leaf leaf) (.leaf freshLeaf) freshBranch (.leaf i)).mp owned with
        oldOwned | newLeaf | ⟨j, eq, _, _⟩
    · exact Nat.lt_succ_of_lt (old.leaf i oldOwned)
    · have eq : i = freshLeaf := by simpa [nodes, records] using newLeaf
      omega
    · cases eq
  · intro i owned
    rcases (BTreeArenaReach.owned_addresses path (.leaf leaf) (.leaf freshLeaf) freshBranch (.branch i)).mp owned with
        oldOwned | newLeaf | ⟨j, eq, _, bound⟩
    · exact Nat.lt_of_lt_of_le (old.branch i oldOwned) (BTreeArenaReach.allocation_limit _ _ _ _)
    · simp [nodes, records] at newLeaf
    · cases eq
      exact bound

theorem singleton_limit (leaf branchLimit : Nat) : Limited (.leaf leaf) (leaf + 1) branchLimit := by
  constructor
  · intro i h
    have eq : i = leaf := by simpa [nodes, records] using h
    omega
  · intro i h
    simp [nodes, records] at h

structure AllocatedRoot (cmp : K → K → Ordering) (state : Snapshot K V)
    (children : BTreeArenaReach.Arena) (seps : Nat → List K) (height : Nat)
    (tree : Tree) (leafLimit branchLimit : Nat) : Prop where
  valid : RootValid cmp state children seps height tree
  fences : BTreeArenaFences.Fenced cmp seps state.leaves.row height none none tree
  allocation : Limited tree leafLimit branchLimit

theorem retain_bounds {cmp : K → K → Ordering}
    {before after : Snapshot K V} {kids : BTreeArenaReach.Arena} {seps : Nat → List K}
    {height : Nat} {tree : Tree} {leafLimit branchLimit : Nat} {key : K} {value : V} {result : Option V}
    (old : AllocatedRoot cmp before kids seps height tree leafLimit branchLimit)
    (ret : Returned cmp before after (leaves tree) kids seps height tree key value result) :
    AllocatedRoot cmp after kids seps height tree leafLimit branchLimit :=
  ⟨ret.1, BTreeArenaFences.fenced_after_leaf_edit old.fences ret.1.layout
    (by simp [BTreeRouting.Within, BTreeRouting.AtLeast, BTreeRouting.Below]), old.allocation⟩

theorem empty_allocated_insert {cmp : K → K → Ordering} (laws : Laws cmp)
    (old : Snapshot K V) (kids : BTreeArenaReach.Arena) (seps : Nat → List K)
    (leaf branchLimit : Nat) (key : K) (value : V)
    (noValues : old.vals = #[]) (noKeys : old.vkeys = #[]) (zero : old.count = 0) :
    let out := Appended old (emptyLeaf old.leaves leaf key) key value
    AllocatedRoot cmp out kids seps 0 (.leaf leaf) (leaf + 1) branchLimit ∧
    Returned cmp old out [] kids seps 0 (.leaf leaf) key value none := by
  have ret := empty_insert laws old kids seps leaf key value noValues noKeys zero
  exact ⟨⟨ret.1, by simp [BTreeArenaFences.Fenced, BTreeRouting.Within, BTreeRouting.AtLeast,
    BTreeRouting.Below], singleton_limit leaf branchLimit⟩, ret⟩

private theorem branch_nodes (id : Nat) (cs : List Tree) :
    nodes (.branch id cs) = .branch id :: cs.flatMap nodes := by
  simp [nodes, records, BTreeArenaReach.forest_flat, List.map_flatMap]
  rfl

private theorem leaf_in_nodes {id : Nat} {tree : Tree} (found : id ∈ leaves tree) :
    Addr.leaf id ∈ nodes tree := by
  obtain ⟨addr, occurs, same⟩ := List.mem_filterMap.mp found
  cases addr with
  | branch i => contradiction
  | leaf i => exact (Option.some.inj same) ▸ occurs

private theorem leaf_in_leaves {id : Nat} {tree : Tree} (found : Addr.leaf id ∈ nodes tree) :
    id ∈ leaves tree :=
  List.mem_filterMap.mpr ⟨.leaf id, found, rfl⟩

private theorem sub_rep {kids : BTreeArenaReach.Arena} {id : Nat} {cs : List Tree}
    (rep : BTreeArenaReach.Rep kids (.branch id cs)) (i : Nat) (bound : i < cs.length) :
    BTreeArenaReach.Rep kids cs[i] := by
  have write : ∀ r ∈ records cs[i], r ∈ records (.branch id cs) := by
    intro r hr
    simp only [records, BTreeArenaReach.forest_flat, List.mem_cons]
    exact Or.inr (List.mem_flatMap.mpr ⟨cs[i], List.getElem_mem bound, hr⟩)
  refine ⟨fun r hr => rep.exactRows r (write r hr), ?_⟩
  have h := rep.unique
  rw [branch_nodes] at h
  exact (List.pairwise_flatMap.mp (List.nodup_cons.mp h).2).1 _ (List.getElem_mem bound)

private theorem separate_children {kids : BTreeArenaReach.Arena} {id : Nat} {cs : List Tree}
    (rep : BTreeArenaReach.Rep kids (.branch id cs))
    {i j : Nat} (hi : i < cs.length) (hj : j < cs.length) (different : i ≠ j) (leaf : Nat)
    (found : leaf ∈ leaves cs[i]) : leaf ∉ leaves cs[j] := by
  intro same
  have h := rep.unique
  rw [branch_nodes] at h
  have pairs := (List.pairwise_flatMap.mp (List.nodup_cons.mp h).2).2
  by_cases order : i < j
  · exact (List.pairwise_iff_getElem.mp pairs i j hi hj order) (.leaf leaf)
      (leaf_in_nodes found) (.leaf leaf) (leaf_in_nodes same) rfl
  · have reverse : j < i := by omega
    exact (List.pairwise_iff_getElem.mp pairs j i hj hi reverse) (.leaf leaf)
      (leaf_in_nodes same) (.leaf leaf) (leaf_in_nodes found) rfl

private theorem child_descend {kids : BTreeArenaReach.Arena} {id : Nat} {cs : List Tree}
    (rep : BTreeArenaReach.Rep kids (.branch id cs))
    (seps : Nat → List K) (row : Nat → List (Pair K)) (i : Nat) (hi : i < cs.length) :
    (physical kids seps row).kid id i = nodeId (root cs[i]) := by
  have fields : kids id = cs.map root := rep.exactRows (.branch id, cs.map root) (by simp [records])
  simp [physical, fields, List.getElem?_eq_getElem hi]

private theorem leaf_members (id : Nat) (cs : List Tree) (l : Leaf) :
    l ∈ leaves (.branch id cs) ↔ ∃ i : Nat, ∃ bound : i < cs.length, l ∈ leaves cs[i] := by
  constructor
  · intro found
    have owned := leaf_in_nodes found
    rw [branch_nodes] at owned
    simp only [List.mem_cons, reduceCtorEq, false_or] at owned
    obtain ⟨child, hc, hm⟩ := List.mem_flatMap.mp owned
    obtain ⟨i, hi, rfl⟩ := List.mem_iff_getElem.mp hc
    exact ⟨i, hi, leaf_in_leaves hm⟩
  · rintro ⟨i, bound, found⟩
    apply leaf_in_leaves
    rw [branch_nodes]
    exact List.mem_cons_of_mem _ (List.mem_flatMap.mpr ⟨cs[i], List.getElem_mem bound, leaf_in_nodes found⟩)

private theorem rows_congr {cmp : K → K → Ordering} {seps : Nat → List K}
    {old new : Nat → List (Pair K)} {height : Nat} {tree : Tree}
    (layout : Layout cmp seps old height tree) (same : ∀ l ∈ leaves tree, new l = old l) :
    Layout cmp seps new height tree := by
  induction height generalizing tree with
  | zero => cases layout; exact .leaf
  | succ h ih =>
    cases layout with
    | @branch cs id _ arity order ranges sub =>
      have childSame (i : Nat) (hi : i < cs.length) : ∀ l ∈ leaves cs[i], new l = old l :=
        fun l hl => same l ((leaf_members id cs l).mpr ⟨i, hi, hl⟩)
      refine .branch arity order ?_ (fun i hi => ih (sub i hi) (childSame i hi))
      intro i hi e member
      have observation : entries new cs[i] = entries old cs[i] := by
        unfold entries
        have equalViews (ls : List Leaf) (agree : ∀ l ∈ ls, new l = old l) :
            ls.flatMap new = ls.flatMap old := by
          induction ls with
          | nil => rfl
          | cons l rest ih => simp [agree l (by simp), ih (fun y hy => agree y (by simp [hy]))]
        exact equalViews _ (childSame i hi)
      rw [observation] at member
      exact ranges i hi e member

private theorem member_after_splice (old : LeafArena K) (leaf : Leaf) (entry : Pair K)
    (pos : Nat) (tree : Tree) (resident : Pair K)
    (found : resident ∈ entries (setRow old leaf (BTreeInsertion.splice (old.row leaf) pos entry)).row tree) :
    resident ∈ entries old.row tree ∨ (resident = entry ∧ leaf ∈ leaves tree) := by
  obtain ⟨l, hl, inside⟩ := List.mem_flatMap.mp found
  by_cases eq : l = leaf
  · subst l
    simp only [setRow, ite_true, BTreeInsertion.splice, List.mem_append, List.mem_cons] at inside
    rcases inside with left | eq | right
    · exact Or.inl (List.mem_flatMap.mpr ⟨leaf, hl, List.mem_of_mem_take left⟩)
    · exact Or.inr ⟨eq, hl⟩
    · exact Or.inl (List.mem_flatMap.mpr ⟨leaf, hl, List.mem_of_mem_drop right⟩)
  · exact Or.inl (List.mem_flatMap.mpr ⟨l, hl, by simpa [setRow, eq] using inside⟩)

-- A no-split insertion rewrites only the descended leaf. The new key
-- stays within every unchanged ancestor slot used by physical descent.
theorem unsplit_layout {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : LeafArena K} {kids : BTreeArenaReach.Arena} {seps : Nat → List K}
    {height : Nat} {tree : Tree}
    (rep : BTreeArenaReach.Rep kids tree) (layout : Layout cmp seps old.row height tree)
    (leaf : Leaf) (entry : Pair K) (pos : Nat)
    (chosen : descend cmp (physical kids seps old.row) entry.1 (nodeId (root tree)) height = leaf) :
    leaf ∈ leaves tree ∧
    Layout cmp seps (setRow old leaf (BTreeInsertion.splice (old.row leaf) pos entry)).row height tree := by
  induction height generalizing tree with
  | zero =>
    cases layout with
    | @leaf l =>
      have eq : l = leaf := chosen
      subst l
      exact ⟨leaf_in_leaves (BTreeArenaReach.root_mem (.leaf leaf)), .leaf⟩
  | succ h ih =>
    cases layout with
    | @branch cs id _ arity sepOrder ranges sub =>
      let slot := childSlot cmp (seps id) entry.1
      have matchesRange := child_range cmp laws (seps id) entry.1 sepOrder
      have fits : slot < cs.length := by rw [arity]; exact Nat.lt_succ_of_le matchesRange.1
      have newRoot : (physical kids seps old.row).kid id slot = nodeId (root cs[slot]) :=
        child_descend rep seps old.row slot fits
      change descend cmp (physical kids seps old.row) entry.1 ((physical kids seps old.row).kid id slot) h = leaf at chosen
      rw [newRoot] at chosen
      obtain ⟨picked, changed⟩ := ih (sub_rep rep slot fits) (sub slot fits) chosen
      refine ⟨(leaf_members id cs leaf).mpr ⟨slot, fits, picked⟩, .branch arity sepOrder ?_ ?_⟩
      · intro i hi e resident
        rcases member_after_splice old leaf entry pos cs[i] e resident with oldMember | ⟨eq, wrote⟩
        · exact ranges i hi e oldMember
        · subst e
          have same : slot = i := by
            apply Classical.byContradiction
            intro different
            exact separate_children rep fits hi different leaf picked wrote
          simpa only [← same] using matchesRange
      · intro i hi
        by_cases equal : i = slot
        · subst i
          exact changed
        · have other := separate_children rep fits hi (Ne.symm equal) leaf picked
          apply rows_congr (sub i hi)
          intro l hl
          have different : l ≠ leaf := fun eq => other (eq ▸ hl)
          simp [setRow, different]

theorem unsplit_insert {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : Snapshot K V} {kids : BTreeArenaReach.Arena} {seps : Nat → List K}
    {height : Nat} (path : PhysicalPath) (leaf : Leaf) (key : K) (value : V)
    (was : RootValid cmp old kids seps height (BTreeArenaReach.plug path (.leaf leaf)))
    (chosen : InsertAt cmp key old.leaves (prefixLeaves path leaf) (suffixLeaves path leaf) leaf)
    (sameArena : chosen.arena = physical kids seps old.leaves.row)
    (sameRoot : chosen.root = nodeId (root (BTreeArenaReach.plug path (.leaf leaf))))
    (sameHeight : chosen.height = height)
    (room : (old.leaves.row leaf).length < BTreePropagation.rowCapacity)
    (miss : physicalPosition cmp old kids seps height
      (BTreeArenaReach.plug path (.leaf leaf)) key = none) :
    let pos := leafPos cmp (chosen.arena.keys leaf) key
    let row := BTreeInsertion.splice (old.leaves.row leaf) pos (key, old.vals.size)
    let out := Appended old (setRow old.leaves leaf row) key value
    Returned cmp old out (leaves (BTreeArenaReach.plug path (.leaf leaf))) kids seps height
      (BTreeArenaReach.plug path (.leaf leaf)) key value none := by
  have absent := (root_lookup_agrees laws was key).2.mp miss
  have edit := unsplit_arena_insert_return laws path leaf key value was.physical chosen room absent
  have selected := (BTreeComposition.path_matches_descent cmp chosen.descend).1
  rw [sameArena, sameRoot, sameHeight] at selected
  have newLayout := (unsplit_layout laws was.physical.1 was.layout leaf (key, old.vals.size)
    (leafPos cmp (chosen.arena.keys leaf) key) selected).2
  exact ⟨⟨edit.1, newLayout⟩, edit.2⟩

theorem unsplit_selected {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : Snapshot K V} {kids : BTreeArenaReach.Arena} {seps : Nat → List K}
    {height : Nat} {tree : Tree} (key : K) (value : V)
    (was : RootValid cmp old kids seps height tree)
    (miss : physicalPosition cmp old kids seps height tree key = none)
    (room : (old.leaves.row (descend cmp (physical kids seps old.leaves.row) key
      (nodeId (root tree)) height)).length < BTreePropagation.rowCapacity) :
    let search := physical kids seps old.leaves.row
    let leaf := descend cmp search key (nodeId (root tree)) height
    let pos := leafPos cmp (search.keys leaf) key
    let row := BTreeInsertion.splice (old.leaves.row leaf) pos (key, old.vals.size)
    let out := Appended old (setRow old.leaves leaf row) key value
    Returned cmp old out (leaves tree) kids seps height tree key value none := by
  obtain ⟨frames, leaf, _, reconstruct, chosen, actual, oldRoot, sameHeight, _⟩ :=
    BTreeArenaPath.physical_insert_path old.leaves laws was.layout was.physical.1 key
  have selected := (BTreeComposition.path_matches_descent cmp chosen.descend).1
  rw [actual, oldRoot, sameHeight] at selected
  rw [selected] at room
  have edit := unsplit_insert laws (frames.map BTreeArenaRoutes.KeyFrame.physical) leaf key value
    (reconstruct.symm ▸ was) chosen actual (by rw [reconstruct]; exact oldRoot)
    sameHeight room (reconstruct.symm ▸ miss)
  dsimp only
  rw [selected]
  simpa only [reconstruct, actual] using edit

theorem unsplit_allocated_insert {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : Snapshot K V} {kids : BTreeArenaReach.Arena} {seps : Nat → List K}
    {height : Nat} {tree : Tree} {leafLimit branchLimit : Nat} (key : K) (value : V)
    (was : AllocatedRoot cmp old kids seps height tree leafLimit branchLimit)
    (miss : physicalPosition cmp old kids seps height tree key = none)
    (room : (old.leaves.row (descend cmp (physical kids seps old.leaves.row) key
      (nodeId (root tree)) height)).length < BTreePropagation.rowCapacity) :
    let search := physical kids seps old.leaves.row
    let leaf := descend cmp search key (nodeId (root tree)) height
    let pos := leafPos cmp (search.keys leaf) key
    let row := BTreeInsertion.splice (old.leaves.row leaf) pos (key, old.vals.size)
    let out := Appended old (setRow old.leaves leaf row) key value
    AllocatedRoot cmp out kids seps height tree leafLimit branchLimit ∧
    Returned cmp old out (leaves tree) kids seps height tree key value none := by
  have ret := unsplit_selected laws key value was.valid miss room
  exact ⟨retain_bounds was ret, ret⟩

theorem replace_allocated_insert {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : Snapshot K V} {kids : BTreeArenaReach.Arena} {seps : Nat → List K}
    {height : Nat} {tree : Tree} {leafLimit branchLimit : Nat} (key : K) (value : V) (slot : Slot)
    (was : AllocatedRoot cmp old kids seps height tree leafLimit branchLimit)
    (found : physicalPosition cmp old kids seps height tree key = some slot) :
    let out := { old with vals := old.vals.setIfInBounds slot value }
    AllocatedRoot cmp out kids seps height tree leafLimit branchLimit ∧
    Returned cmp old out (leaves tree) kids seps height tree key value old.vals[slot]? := by
  have ret := replace_found laws was.valid key value slot found
  exact ⟨retain_bounds was ret, ret⟩

open BTreeArenaRoutes (KeyFrame)

-- The separator poststate comes from the same addressed edits as the
-- physical child writes. Untouched siblings retain their old layouts.
theorem split_insert {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : Snapshot K V} {kids : BTreeArenaReach.Arena} {seps : Nat → List K}
    {height : Nat} (frames : List (KeyFrame K)) (leaf freshLeaf freshInternal : Leaf)
    (key : K) (value : V) {lo hi : Option K}
    (was : RootValid cmp old kids seps height (BTreeArenaReach.plug (frames.map KeyFrame.physical) (.leaf leaf)))
    (chosen : InsertAt cmp key old.leaves
      (prefixLeaves (frames.map KeyFrame.physical) leaf) (suffixLeaves (frames.map KeyFrame.physical) leaf) leaf)
    (full : (old.leaves.row leaf).length = BTreePropagation.rowCapacity)
    (allocatedBranches : ∀ i,
      Addr.branch i ∈ nodes (BTreeArenaReach.plug (frames.map KeyFrame.physical) (.leaf leaf)) →
        i < freshInternal)
    (allocatedLeaves : ∀ i,
      Addr.leaf i ∈ nodes (BTreeArenaReach.plug (frames.map KeyFrame.physical) (.leaf leaf)) →
        i < freshLeaf)
    (miss : physicalPosition cmp old kids seps height
      (BTreeArenaReach.plug (frames.map KeyFrame.physical) (.leaf leaf)) key = none)
    (unique : (frames.map KeyFrame.id).Nodup) (allocated : ∀ f ∈ frames, f.id < freshInternal)
    (oldBounds : BTreeRouting.Within cmp lo hi (old.leaves.row leaf))
    (newBounds : BTreeRouting.AtLeast cmp lo key ∧ BTreeRouting.Below cmp hi key)
    (read : ∀ f ∈ frames, seps f.id = f.seps)
    (siblings : BTreeArenaRoutes.Siblings cmp seps old.leaves.row 0 frames)
    (unvisited : ∀ t ∈ BTreeArenaRoutes.siblingTrees frames, ∀ i, .branch i ∈ nodes t →
      i < freshInternal ∧ i ∉ frames.map KeyFrame.id)
    (otherLeaf : ∀ t ∈ BTreeArenaRoutes.siblingTrees frames, ∀ i, .leaf i ∈ nodes t →
      i ≠ leaf ∧ i ≠ freshLeaf) :
    let pos := leafPos cmp (chosen.arena.keys leaf) key
    let carry := BTreeComposition.splitCarry (old.leaves.row leaf) pos (key, old.vals.size)
    let updated := splitLeaf old.leaves leaf freshLeaf carry.left carry.right
    let parent := BTreeArenaReach.grow (frames.map KeyFrame.physical) (.leaf leaf) (.leaf freshLeaf) freshInternal
    let newSeps := BTreeArenaRoutes.install seps
      (BTreeArenaRoutes.edits frames (.leaf leaf) carry.separator (.leaf freshLeaf) freshInternal)
    BTreeRouting.Path cmp lo hi (frames.map (KeyFrame.logical updated.row)) →
    Returned cmp old (Appended old updated key value)
      (leaves (BTreeArenaReach.plug (frames.map KeyFrame.physical) (.leaf leaf)))
      (BTreeArenaReach.install kids parent.writes) newSeps
      (frames.length + BTreeArenaRoutes.raised frames) parent.tree key value none ∧
    BTreeRouting.Whole cmp lo hi
      ⟨BTreeArenaRoutes.entries updated.row (.leaf leaf), carry.separator,
        BTreeArenaRoutes.entries updated.row (.leaf freshLeaf)⟩ := by
  dsimp only
  intro routed
  let path := frames.map KeyFrame.physical
  have absent := (root_lookup_agrees laws was key).2.mp miss
  have change := split_arena_insert_return laws path leaf freshLeaf freshInternal key value was.physical
    chosen full allocatedBranches allocatedLeaves absent
  let pos := leafPos cmp (chosen.arena.keys leaf) key
  let carry := BTreeComposition.splitCarry (old.leaves.row leaf) pos (key, old.vals.size)
  let updated := splitLeaf old.leaves leaf freshLeaf carry.left carry.right
  have leavesDifferent : freshLeaf ≠ leaf := by
    intro eq
    have there : leaf ∈ leaves (BTreeArenaReach.plug path (.leaf leaf)) := by
      rw [(BTreeArenaReach.split_leaves path leaf freshLeaf freshInternal).1]
      simp
    have bound := allocatedLeaves leaf (leaf_in_nodes there)
    exact (Nat.ne_of_gt bound) eq
  have leftRow : BTreeArenaRoutes.entries updated.row (.leaf leaf) = carry.left := by
    simp [BTreeArenaRoutes.entries, leaves, nodes, records, updated, splitLeaf]
  have rightRow : BTreeArenaRoutes.entries updated.row (.leaf freshLeaf) = carry.right := by
    simp [BTreeArenaRoutes.entries, leaves, nodes, records, updated, splitLeaf, leavesDifferent]
  have sourceOrder : BTreeComposition.Ordered cmp (old.leaves.row leaf) := by
    have global := was.physical.2.reachableLeaves.ordered
    rw [(BTreeArenaReach.split_leaves path leaf freshLeaf freshInternal).1] at global
    unfold BTreeComposition.Ordered traversal at global
    rw [List.flatMap_append, List.flatMap_cons] at global
    exact (List.pairwise_append.mp (List.pairwise_append.mp global).2.1).1
  have rowFresh : ∀ e ∈ old.leaves.row leaf, cmp e.1 key ≠ .eq := by
    intro e he
    exact absent e (by rw [(BTreeArenaReach.split_leaves path leaf freshLeaf freshInternal).1]
                       simp [traversal, he])
  have localOrder : BTreeComposition.Ordered cmp (BTreeInsertion.splice (old.leaves.row leaf) pos (key, old.vals.size)) := by
    dsimp only [pos]
    rw [chosen.keys]
    exact ordered_leaf_insertion cmp laws _ key old.vals.size sourceOrder rowFresh
  have bounds := BTreeRouting.leaf_split_routed cmp laws (old.leaves.row leaf) pos (key, old.vals.size)
    full oldBounds newBounds localOrder
  have physicalBounds : BTreeRouting.Whole cmp lo hi
      ⟨BTreeArenaRoutes.entries updated.row (.leaf leaf), carry.separator,
        BTreeArenaRoutes.entries updated.row (.leaf freshLeaf)⟩ := by
    simpa only [leftRow, rightRow] using bounds
  have layout := BTreeArenaRoutes.split_layout cmp laws seps old.leaves.row updated.row frames leaf freshLeaf
    carry.separator freshInternal routed physicalBounds
    unique allocated read siblings unvisited (by
      intro t ht i hi
      obtain ⟨notLeaf, notFresh⟩ := otherLeaf t ht i hi
      simp [updated, splitLeaf, notLeaf, notFresh])
  exact ⟨⟨⟨change.1, by simpa only [Appended] using layout⟩, change.2⟩, physicalBounds⟩

-- Neither the selection nor the routed separator writes are supplied as
-- postconditions. Select from the original physical arena and use one
-- addressed parent cascade for separators, child pointers, and limits.
theorem split_selected {cmp : K → K → Ordering} (laws : Laws cmp)
    {old : Snapshot K V} {kids : BTreeArenaReach.Arena} {seps : Nat → List K}
    {height : Nat} {tree : Tree} {leafLimit branchLimit : Nat} (key : K) (value : V)
    (was : RootValid cmp old kids seps height tree) (limits : Limited tree leafLimit branchLimit)
    (fences : BTreeArenaFences.Fenced cmp seps old.leaves.row height none none tree)
    (frames : List (KeyFrame K)) (leaf : Leaf)
    (chosenPath : BTreeArenaPath.Selected cmp seps key height tree frames leaf)
    (miss : physicalPosition cmp old kids seps height tree key = none)
    (full : (old.leaves.row (descend cmp (physical kids seps old.leaves.row) key
      (nodeId (root tree)) height)).length = BTreePropagation.rowCapacity) :
    leaf = descend cmp (physical kids seps old.leaves.row) key (nodeId (root tree)) height ∧
      let pos := leafPos cmp ((physical kids seps old.leaves.row).keys leaf) key
      let carry := BTreeComposition.splitCarry (old.leaves.row leaf) pos (key, old.vals.size)
      let updated := splitLeaf old.leaves leaf leafLimit carry.left carry.right
      let graph := BTreeArenaReach.grow (frames.map KeyFrame.physical) (.leaf leaf) (.leaf leafLimit) branchLimit
      let newSeps := BTreeArenaRoutes.install seps
        (BTreeArenaRoutes.edits frames (.leaf leaf) carry.separator (.leaf leafLimit) branchLimit)
      AllocatedRoot cmp (Appended old updated key value)
        (BTreeArenaReach.install kids graph.writes) newSeps
        (frames.length + BTreeArenaRoutes.raised frames) graph.tree (leafLimit + 1) graph.limit ∧
      Returned cmp old (Appended old updated key value) (leaves tree)
        (BTreeArenaReach.install kids graph.writes) newSeps
        (frames.length + BTreeArenaRoutes.raised frames) graph.tree key value none := by
  have original := BTreeArenaPath.selected_root chosenPath
  let chosen := BTreeArenaPath.selected_insert_at old.leaves chosenPath was.layout was.physical.1.exactRows
  let path := frames.map KeyFrame.physical
  have inputTree : BTreeArenaReach.plug path (.leaf leaf) = tree := original
  have exactLeaf : descend cmp (physical kids seps old.leaves.row) key (nodeId (root tree)) height = leaf :=
    (BTreeComposition.path_matches_descent cmp chosen.descend).1
  refine ⟨exactLeaf.symm, ?_⟩
  rw [exactLeaf] at full
  have pre : RootValid cmp old kids seps height (BTreeArenaReach.plug path (.leaf leaf)) :=
    inputTree.symm ▸ was
  have preLimits : Limited (BTreeArenaReach.plug path (.leaf leaf)) leafLimit branchLimit :=
    inputTree.symm ▸ limits
  have noAlias : leafLimit ∉ leaves (BTreeArenaReach.plug path (.leaf leaf)) := by
    intro present
    exact Nat.lt_irrefl _ (preLimits.leaf leafLimit (leaf_in_nodes present))
  obtain ⟨distinct, fit, unvisited, freshSides⟩ := BTreeArenaRoutes.old_path_frame frames leaf branchLimit
    leafLimit ⟨pre.physical.1.exactRows, pre.physical.1.unique, preLimits.branch⟩ noAlias
  obtain ⟨lo, hi, route, oldBounds, newBounds⟩ :=
    BTreeArenaFences.selected_bounds laws chosenPath was.layout fences
  let carry := BTreeComposition.splitCarry (old.leaves.row leaf)
    (leafPos cmp ((physical kids seps old.leaves.row).keys leaf) key) (key, old.vals.size)
  let out := splitLeaf old.leaves leaf leafLimit carry.left carry.right
  have same : frames.map (KeyFrame.logical out.row) = frames.map (KeyFrame.logical old.leaves.row) := by
    apply BTreeArenaFences.logical_frame frames
    intro t ht i hi
    obtain ⟨fl, fr⟩ := freshSides t ht i hi
    simp [out, splitLeaf, fl, fr]
  have pending := split_insert laws frames leaf leafLimit branchLimit key value pre chosen full
    preLimits.branch preLimits.leaf (inputTree.symm ▸ miss) distinct fit oldBounds newBounds
    (BTreeArenaFences.selected_reads chosenPath) (BTreeArenaFences.selected_siblings chosenPath was.layout)
    unvisited freshSides
  have postRoute : BTreeRouting.Path cmp lo hi (frames.map (KeyFrame.logical out.row)) := by
    rw [same]
    exact route
  have done := pending postRoute
  have arena : chosen.arena = physical kids seps old.leaves.row := rfl
  have separatorBounds := BTreeArenaFenceUpdate.split_fenced laws seps old.leaves.row out.row
    frames leaf leafLimit carry.separator branchLimit chosenPath fences
    ⟨was.physical.1.exactRows, was.physical.1.unique, limits.branch⟩ (inputTree ▸ noAlias)
    postRoute done.2 (BTreeArenaFences.selected_reads chosenPath)
    (fun i oldDifferent newDifferent => by simp [out, splitLeaf, oldDifferent, newDifferent])
  refine ⟨⟨?_, separatorBounds, growth_limits path leaf leafLimit branchLimit preLimits⟩, ?_⟩
  · simpa only [arena] using done.1.1
  · simpa only [arena, original] using done.1

structure ArenaState (K V : Type) where
  data : Snapshot K V
  kids : BTreeArenaReach.Arena
  seps : Nat → List K
  tree : Option Tree
  height : Nat
  leafLimit : Nat
  branchLimit : Nat

def WellFormed (cmp : K → K → Ordering) (s : ArenaState K V) : Prop :=
  match s.tree with
  | none => s.data.vals = #[] ∧ s.data.vkeys = #[] ∧ s.data.count = 0
  | some t => AllocatedRoot cmp s.data s.kids s.seps s.height t s.leafLimit s.branchLimit

noncomputable def get (cmp : K → K → Ordering) (s : ArenaState K V) (q : K) : Option V :=
  match s.tree with
  | none => none
  | some t => physicalBinding cmp s.data s.kids s.seps s.height t q

def freshRoot (s : ArenaState K V) (key : K) (value : V) : ArenaState K V :=
  { s with
    data := Appended s.data (emptyLeaf s.data.leaves s.leafLimit key) key value
    tree := some (.leaf s.leafLimit)
    height := 0
    leafLimit := s.leafLimit + 1 }

noncomputable def foundSlot (cmp : K → K → Ordering)
    (s : ArenaState K V) (t : Tree) (key : K) : Option Slot :=
  physicalPosition cmp s.data s.kids s.seps s.height t key

noncomputable def pickedLeaf (cmp : K → K → Ordering)
    (s : ArenaState K V) (t : Tree) (key : K) : Leaf :=
  descend cmp (physical s.kids s.seps s.data.leaves.row) key (nodeId (root t)) s.height

noncomputable def insertSlot (cmp : K → K → Ordering)
    (s : ArenaState K V) (leaf : Leaf) (key : K) : Nat :=
  leafPos cmp ((physical s.kids s.seps s.data.leaves.row).keys leaf) key

noncomputable def insertLeaf (cmp : K → K → Ordering) (s : ArenaState K V)
    (t : Tree) (key : K) (value : V) : ArenaState K V :=
  let leaf := pickedLeaf cmp s t key
  let row := BTreeInsertion.splice (s.data.leaves.row leaf) (insertSlot cmp s leaf key)
    (key, s.data.vals.size)
  { s with data := Appended s.data (setRow s.data.leaves leaf row) key value }

noncomputable def insertCascade (cmp : K → K → Ordering) (s : ArenaState K V)
    (fs : List (KeyFrame K)) (leaf : Leaf) (key : K) (value : V) : ArenaState K V :=
  let carry := BTreeComposition.splitCarry (s.data.leaves.row leaf) (insertSlot cmp s leaf key)
    (key, s.data.vals.size)
  let newLeaf := .leaf s.leafLimit
  let graph := BTreeArenaReach.grow (fs.map KeyFrame.physical) (.leaf leaf) newLeaf s.branchLimit
  { data := Appended s.data (splitLeaf s.data.leaves leaf s.leafLimit carry.left carry.right) key value
    kids := BTreeArenaReach.install s.kids graph.writes
    seps := BTreeArenaRoutes.install s.seps
      (BTreeArenaRoutes.edits fs (.leaf leaf) carry.separator newLeaf s.branchLimit)
    tree := some graph.tree
    height := fs.length + BTreeArenaRoutes.raised fs
    leafLimit := s.leafLimit + 1
    branchLimit := graph.limit }

-- The four normal returns use the old sentinel, actual physical lookup,
-- and occupied row length. The split uses the stack recorded by descent.
inductive InsertReturn (cmp : K → K → Ordering) (s : ArenaState K V) (key : K) (value : V) :
    ArenaState K V → Option V → Prop
  | empty : s.tree = none → InsertReturn cmp s key value (freshRoot s key value) none
  | found : s.tree = some t → foundSlot cmp s t key = some slot →
      InsertReturn cmp s key value
        { s with data := { s.data with vals := s.data.vals.setIfInBounds slot value } } s.data.vals[slot]?
  | short : s.tree = some t → foundSlot cmp s t key = none →
      (s.data.leaves.row (pickedLeaf cmp s t key)).length < BTreePropagation.rowCapacity →
      InsertReturn cmp s key value (insertLeaf cmp s t key value) none
  | full : s.tree = some t → foundSlot cmp s t key = none →
      (s.data.leaves.row (pickedLeaf cmp s t key)).length = BTreePropagation.rowCapacity →
      BTreeArenaPath.Selected cmp s.seps key s.height t fs leaf →
      InsertReturn cmp s key value (insertCascade cmp s fs leaf key value) none

private theorem active_return {cmp : K → K → Ordering} (laws : Laws cmp)
    {before after : ArenaState K V} {old new : Tree} {key : K} {value : V} {result : Option V}
    (start : before.tree = some old) (finish : after.tree = some new)
    (was : RootValid cmp before.data before.kids before.seps before.height old)
    (now : AllocatedRoot cmp after.data after.kids after.seps after.height new after.leafLimit after.branchLimit)
    (ret : Returned cmp before.data after.data (leaves old) after.kids after.seps after.height new
      key value result) :
    WellFormed cmp after ∧ result = get cmp before key ∧
    ∀ q, get cmp after q = if cmp key q = .eq then some value else get cmp before q := by
  simp only [WellFormed, get, start, finish]
  exact ⟨now, physical_return laws was ret⟩

theorem normal_insert_return {cmp : K → K → Ordering} (laws : Laws cmp)
    {before after : ArenaState K V} {key : K} {value : V} {result : Option V}
    (was : WellFormed cmp before) (run : InsertReturn cmp before key value after result) :
    WellFormed cmp after ∧ result = get cmp before key ∧
    ∀ q, get cmp after q = if cmp key q = .eq then some value else get cmp before q := by
  cases run with
  | empty h =>
    simp only [WellFormed, h] at was
    have ed := empty_allocated_insert laws before.data before.kids before.seps before.leafLimit
      before.branchLimit key value was.1 was.2.1 was.2.2
    refine ⟨ed.1, by simp [get, h], ?_⟩
    intro q
    simpa [get, freshRoot, h, bindings, traversal, BTreeArenaBindings.binding, BTreeArenaBindings.idAt] using
      returned_lookup laws ed.2 q
  | @found t slot h acquired =>
    have old : AllocatedRoot cmp before.data before.kids before.seps before.height t
        before.leafLimit before.branchLimit := by simpa [WellFormed, h] using was
    have ret := replace_allocated_insert laws key value slot old acquired
    exact active_return laws h h old.valid ret.1 ret.2
  | @short t h miss room =>
    have old : AllocatedRoot cmp before.data before.kids before.seps before.height t
        before.leafLimit before.branchLimit := by simpa [WellFormed, h] using was
    have ret := unsplit_allocated_insert laws key value old miss room
    exact active_return laws h h old.valid ret.1 ret.2
  | @full t fs leaf h miss full p =>
    have old : AllocatedRoot cmp before.data before.kids before.seps before.height t
        before.leafLimit before.branchLimit := by simpa [WellFormed, h] using was
    have edit := split_selected laws key value old.valid old.allocation old.fences fs leaf p miss full
    exact active_return laws h rfl old.valid edit.2.1 edit.2.2

theorem normal_insert_counts {cmp : K → K → Ordering} (laws : Laws cmp)
    {before after : ArenaState K V} {key : K} {value : V} {result : Option V}
    (was : WellFormed cmp before) (run : InsertReturn cmp before key value after result) :
    let inserted := if (get cmp before key).isSome then 0 else 1
    after.data.count = before.data.count + inserted ∧
    after.data.vals.size = before.data.vals.size + inserted ∧
    after.data.vkeys.size = before.data.vkeys.size + inserted := by
  cases run with
  | empty h => simp [freshRoot, Appended, get, h]
  | @found t slot h acquired =>
    have old : AllocatedRoot cmp before.data before.kids before.seps before.height t
        before.leafLimit before.branchLimit := by simpa [WellFormed, h] using was
    have search := (tree_hit laws old.valid.physical.1 old.valid.layout
      old.valid.physical.2.reachableLeaves.ordered key slot).mp acquired
    obtain ⟨stored, found, _⟩ := search
    have member := List.mem_map_of_mem (f := Prod.snd) found
    have within := List.mem_range.mp (old.valid.physical.2.dense.ids.mem_iff.mp member)
    have observed : get cmp before key = before.data.vals[slot]? := by
      simp only [get, h, physicalBinding]
      change (foundSlot cmp before t key).bind _ = _
      rw [acquired]
      rfl
    simp [observed, Array.getElem?_eq_getElem within]
  | @short t h miss room =>
    have absent : get cmp before key = none := by
      simp only [get, h, physicalBinding]
      change (foundSlot cmp before t key).bind _ = _
      rw [miss]
      rfl
    simp [insertLeaf, Appended, absent]
  | @full t fs leaf h miss full p =>
    have absent : get cmp before key = none := by
      simp only [get, h, physicalBinding]
      change (foundSlot cmp before t key).bind _ = _
      rw [miss]
      rfl
    simp [insertCascade, Appended, absent]

-- At the leaf the production driver reads the key and value ID from the
-- same occupied slot. Use the row selected by this descent, including the
-- past-end and unequal-key cases, before choosing replacement or growth.
noncomputable def occupiedSlot (cmp : K → K → Ordering) (s : ArenaState K V)
    (leaf : Leaf) (key : K) : Option Slot :=
  let a := physical s.kids s.seps s.data.leaves.row
  let pos := insertSlot cmp s leaf key
  match (a.keys leaf)[pos]? with
  | some stored => if cmp stored key = .eq then some (a.values leaf pos) else none
  | none => none

-- Run all four branches on the arena representation. An absent route is
-- possible on malformed inputs, so the dispatcher returns an outer Option.
noncomputable def executeInsert (cmp : K → K → Ordering) (s : ArenaState K V)
    (key : K) (value : V) : Option (ArenaState K V × Option V) :=
  match s.tree with
  | none => some (freshRoot s key value, none)
  | some t => do
    let (fs, leaf) ← BTreeArenaPath.route cmp s.seps key s.height t
    match occupiedSlot cmp s leaf key with
    | some slot => return ({ s with data := { s.data with vals := s.data.vals.setIfInBounds slot value } },
        s.data.vals[slot]?)
    | none =>
      if (s.data.leaves.row leaf).length < BTreePropagation.rowCapacity then
        return (insertLeaf cmp s t key value, none)
      else
        return (insertCascade cmp s fs leaf key value, none)

theorem execute_insert_return {cmp : K → K → Ordering} (laws : Laws cmp)
    (before : ArenaState K V) (key : K) (value : V) (was : WellFormed cmp before) :
    ∃ after returned, executeInsert cmp before key value = some (after, returned) ∧
      InsertReturn cmp before key value after returned := by
  cases top : before.tree with
  | none => exact ⟨_, _, by simp [executeInsert, top], .empty top⟩
  | some t =>
    have old : AllocatedRoot cmp before.data before.kids before.seps before.height t
        before.leafLimit before.branchLimit := by simpa [WellFormed, top] using was
    obtain ⟨fs, leaf, routed, path⟩ := BTreeArenaPath.descend_for_insert laws old.valid.layout key
    have picked : pickedLeaf cmp before t key = leaf :=
      (BTreeComposition.path_matches_descent cmp
        (BTreeArenaPath.selected_descent path old.valid.layout old.valid.physical.1.exactRows)).1
    have position : occupiedSlot cmp before leaf key = foundSlot cmp before t key := by
      rw [← picked]
      rfl
    cases query : foundSlot cmp before t key with
    | some slot =>
      exact ⟨_, _, by simp [executeInsert, top, routed, position, query], .found top query⟩
    | none =>
      by_cases room : (before.data.leaves.row leaf).length < BTreePropagation.rowCapacity
      · exact ⟨_, _, by simp [executeInsert, top, routed, position, query, room],
          .short top query (picked.symm ▸ room)⟩
      · have located : pickedLeaf cmp before t key ∈ leaves t :=
          (unsplit_layout laws old.valid.physical.1 old.valid.layout (pickedLeaf cmp before t key)
            (key, before.data.vals.size) 0 rfl).1
        have cap := old.valid.physical.2.reachableLeaves.fits _ located
        have full : (before.data.leaves.row (pickedLeaf cmp before t key)).length =
            BTreePropagation.rowCapacity := by rw [picked] at cap ⊢; omega
        exact ⟨_, _, by simp [executeInsert, top, routed, position, query, room],
          .full top query full path⟩

theorem classify_insert {cmp : K → K → Ordering} (laws : Laws cmp)
    (before : ArenaState K V) (key : K) (value : V) (was : WellFormed cmp before) :
    ∃ after returned, InsertReturn cmp before key value after returned := by
  obtain ⟨after, returned, _, run⟩ := execute_insert_return laws before key value was
  exact ⟨after, returned, run⟩

theorem insert_observations_agree {cmp : K → K → Ordering} (laws : Laws cmp)
    {before a b : ArenaState K V} {key : K} {value : V} {x y : Option V}
    (was : WellFormed cmp before)
    (left : InsertReturn cmp before key value a x) (right : InsertReturn cmp before key value b y) :
    x = y ∧ a.data.count = b.data.count ∧ ∀ q, get cmp a q = get cmp b q := by
  have one := normal_insert_return laws was left
  have two := normal_insert_return laws was right
  have lenL := (normal_insert_counts laws was left).1
  have lenR := (normal_insert_counts laws was right).1
  exact ⟨one.2.1.trans two.2.1.symm, lenL.trans lenR.symm, fun q => (one.2.2 q).trans (two.2.2 q).symm⟩

-- The returned arena satisfies the same validity predicate as the old
-- arena, so a later insertion can use this theorem again.
theorem normal_insert_contract {cmp : K → K → Ordering} (laws : Laws cmp)
    {before after : ArenaState K V} {key : K} {value : V} {result : Option V}
    (was : WellFormed cmp before) (run : InsertReturn cmp before key value after result) :
    let inserted := if (get cmp before key).isSome then 0 else 1
    WellFormed cmp after ∧ result = get cmp before key ∧
    (∀ q, get cmp after q = if cmp key q = .eq then some value else get cmp before q) ∧
    after.data.count = before.data.count + inserted ∧
    after.data.vals.size = before.data.vals.size + inserted ∧
    after.data.vkeys.size = before.data.vkeys.size + inserted := by
  obtain ⟨valid, previous, all⟩ := normal_insert_return laws was run
  exact ⟨valid, previous, all, normal_insert_counts laws was run⟩

-- The public clauses observe keys by walking from cursor_first to the end.
def CursorEntries (s : ArenaState K V) (observed : List (Pair K)) : Prop :=
  match s.tree with
  | none => observed = []
  | some t =>
    let first := BTreeArenaCursor.firstLeaf (physical s.kids s.seps s.data.leaves.row).kid
      (nodeId (root t)) s.height
    ∃ cursor, BTreeArenaCursor.Settle s.data.leaves.row s.data.leaves.forward (some first) 0 cursor ∧
      BTreeArenaCursor.Walk s.data.leaves.row s.data.leaves.forward cursor observed

theorem execute_insert_contract {cmp : K → K → Ordering} (laws : Laws cmp)
    (before : ArenaState K V) (key : K) (value : V) (was : WellFormed cmp before) :
    ∃ after returned, executeInsert cmp before key value = some (after, returned) ∧
      WellFormed cmp after ∧ returned = get cmp before key ∧
      (∀ q, get cmp after q = if cmp key q = .eq then some value else get cmp before q) ∧
      (∃ observed, CursorEntries after observed) ∧
      ∀ observed, CursorEntries after observed → BTreeComposition.Ordered cmp observed := by
  obtain ⟨after, returned, exec, run⟩ := execute_insert_return laws before key value was
  obtain ⟨valid, previous, bindings, _⟩ := normal_insert_contract laws was run
  refine ⟨after, returned, exec, valid, previous, bindings, ?_⟩
  cases top : after.tree with
  | none => simp [CursorEntries, top, BTreeComposition.Ordered]
  | some t =>
    have ready : AllocatedRoot cmp after.data after.kids after.seps after.height t
        after.leafLimit after.branchLimit := by simpa [WellFormed, top] using valid
    obtain ⟨cursor, settled, walk, unique⟩ := root_cursor_agrees ready.valid
    simp only [CursorEntries, top]
    refine ⟨⟨_, cursor, settled, walk⟩, ?_⟩
    intro observed ⟨start, first, walks⟩
    have same := BTreeArenaCursor.settle_unique first settled
    subst start
    rw [unique observed walks]
    exact ready.valid.physical.2.reachableLeaves.ordered

-- The parent loop updates two flat arrays with different strides. A
-- normal store copies the occupied prefix and leaves the remaining cells
-- unobserved. Apply this concrete readback equation to every write in a
-- cascade, including allocation of siblings and the new root.
namespace ParentCells

open BTreeArenaRoutes (NodeRow edits)
open BTreePropagation (rowCapacity splitPivot)

structure Heap (K : Type) where
  counts : Nat → UInt64
  keys : Nat → Option K
  kids : Nat → Option UInt64

def childrenPerRow := rowCapacity + 1

def copyRow (cells : Nat → Option α) (stride id : Nat) (source : List α) (atCell : Nat) :=
  if stride * id ≤ atCell ∧ atCell < stride * id + source.length then
    source[atCell - stride * id]?
  else cells atCell

def kidWords (xs : List Addr) : List UInt64 := xs.map fun a => (nodeId a).toUInt64

def write (heap : Heap K) (w : NodeRow K) : Heap K :=
  ⟨fun i => if i = w.id then w.seps.length.toUInt64 else heap.counts i,
   copyRow heap.keys rowCapacity w.id w.seps,
   copyRow heap.kids childrenPerRow w.id (kidWords w.physical.2)⟩

-- No hypothesis on unoccupied padding bytes. Child words store the node
-- ID alone; the current height determines which arena is addressed.
structure Represents (heap : Heap K) (seps : Nat → List K)
    (kids : BTreeArenaReach.Arena) : Prop where
  counts : ∀ i, heap.counts i = (seps i).length.toUInt64
  keys : ∀ i j, j < (seps i).length → j < rowCapacity →
    heap.keys (rowCapacity * i + j) = (seps i)[j]?
  children : ∀ i j, j < (kids i).length → j < childrenPerRow →
    heap.kids (childrenPerRow * i + j) = (kidWords (kids i))[j]?

theorem copy_readback (cells : Nat → Option α) (stride id : Nat) (source : List α)
    (fits : source.length ≤ stride) (i j : Nat) (slot : j < stride)
    (written : i = id → j < source.length) :
    copyRow cells stride id source (stride * i + j) =
      if i = id then source[j]? else cells (stride * i + j) := by
  unfold copyRow
  rcases Nat.lt_trichotomy i id with before | same | after
  · have stop := Nat.mul_le_mul_left stride before
    rw [Nat.mul_succ] at stop
    rw [ite_eq_right (by omega), ite_eq_right (by omega)]
  · subst i
    simp [written]
  · have stop := Nat.mul_le_mul_left stride after
    rw [Nat.mul_succ] at stop
    rw [ite_eq_right (by omega), ite_eq_right (by omega)]

theorem write_represents (heap : Heap K) (seps : Nat → List K) (kids : BTreeArenaReach.Arena)
    (w : NodeRow K) (was : Represents heap seps kids) (fits : w.edges.length ≤ rowCapacity) :
    Represents (write heap w) (fun i => if i = w.id then w.seps else seps i)
      (BTreeArenaReach.write kids w.physical) := by
  have keys : w.seps.length ≤ rowCapacity := by simpa [NodeRow.seps] using fits
  have children : (kidWords w.physical.2).length ≤ childrenPerRow := by
    simpa [kidWords, NodeRow.physical, NodeRow.kids, childrenPerRow] using fits
  constructor
  · intro i
    by_cases h : i = w.id <;> simp [write, h, was.counts]
  · intro i j occupied slot
    change copyRow _ _ _ _ _ = _
    rw [copy_readback _ _ _ _ keys i j slot (by intro h; simpa [h] using occupied)]
    by_cases h : i = w.id
    · simp [h]
    · simp only [ite_eq_right h] at occupied ⊢
      exact was.keys _ _ occupied slot
  · intro i j occupied slot
    change copyRow _ _ _ _ _ = _
    rw [copy_readback _ _ _ _ children i j slot (by
      intro h; simpa [h, kidWords, BTreeArenaReach.write, NodeRow.physical] using occupied)]
    by_cases h : i = w.id
    · simp [h, BTreeArenaReach.write, NodeRow.physical]
    · simp [BTreeArenaReach.write, NodeRow.physical, h] at occupied ⊢
      exact was.children _ _ occupied slot

theorem writes_represent (heap : Heap K) (seps : Nat → List K) (kids : BTreeArenaReach.Arena)
    (ws : List (NodeRow K)) (was : Represents heap seps kids)
    (fits : ∀ w ∈ ws, w.edges.length ≤ rowCapacity) :
    Represents (ws.foldl write heap) (BTreeArenaRoutes.install seps ws)
      (BTreeArenaReach.install kids (ws.map NodeRow.physical)) := by
  induction ws generalizing heap seps kids with
  | nil => exact was
  | cons w ws ih =>
    exact ih _ _ _ (write_represents heap seps kids w was (fits w (.head _)))
      (fun v hv => fits v (.tail _ hv))

private theorem edits_fit {cmp : K → K → Ordering}
    (row : Nat → List (K × Nat)) (fs : List (KeyFrame K))
    (left right : Tree) (sep : K) (fresh : Nat) {lo hi}
    (path : BTreeRouting.Path cmp lo hi (fs.map (KeyFrame.logical row))) :
    ∀ w ∈ edits fs left sep right fresh, w.edges.length ≤ rowCapacity := by
  induction fs generalizing left right sep fresh lo hi with
  | nil => simp [edits, rowCapacity]
  | cons f fs ih =>
    cases path with
    | parent ctx rest =>
      let w := BTreeArenaRoutes.build f left right sep
      have bound : w.edges.length ≤ rowCapacity + 1 := by
        have cap : f.before.length + f.after.length ≤ rowCapacity := by
          simpa [KeyFrame.logical] using ctx.capacity
        have count := congrArg List.length
          (BTreeArenaRoutes.prefix_seps f.id f.before left ((sep, right) :: f.after))
        change w.seps.length = _ at count
        simp [NodeRow.seps] at count
        omega
      rw [edits]
      rw [show BTreeArenaRoutes.build f left right sep = w from rfl]
      split
      · intro v mem
        obtain rfl := List.mem_singleton.mp mem
        assumption
      · cases cut : w.edges.drop splitPivot with
        | nil => simp
        | cons pair tail =>
          obtain ⟨up, next⟩ := pair
          intro v mem
          rcases List.mem_cons.mp mem with rfl | mem
          · simp [rowCapacity, splitPivot]; omega
          rcases List.mem_cons.mp mem with rfl | mem
          · have size := congrArg List.length cut
            simp [rowCapacity, splitPivot] at bound size ⊢
            omega
          · exact ih _ _ _ (fresh+1) rest _ mem

noncomputable def propagate (heap : Heap K) (cmp : K → K → Ordering)
    (before : ArenaState K V) (fs : List (KeyFrame K)) (leaf : Nat) (key : K) :=
  let carry := BTreeComposition.splitCarry (before.data.leaves.row leaf)
    (insertSlot cmp before leaf key) (key, before.data.vals.size)
  (edits fs (.leaf leaf) carry.separator (.leaf before.leafLimit) before.branchLimit).foldl write heap

-- No per-ancestor premise about a successful write. A full selected row
-- produces two bounded copies before the carry passes to its parent.
theorem cascade_represents {cmp : K → K → Ordering} (laws : Laws cmp)
    (before : ArenaState K V) (heap : Heap K) (key : K) (value : V)
    (valid : WellFormed cmp before) (rep : Represents heap before.seps before.kids)
    {t fs leaf} (tree : before.tree = some t)
    (path : BTreeArenaPath.Selected cmp before.seps key before.height t fs leaf) :
    let next := insertCascade cmp before fs leaf key value
    Represents (propagate heap cmp before fs leaf key) next.seps next.kids := by
  have old : AllocatedRoot cmp before.data before.kids before.seps before.height t
      before.leafLimit before.branchLimit := by simpa [WellFormed, tree] using valid
  obtain ⟨lo, hi, route, _⟩ := BTreeArenaFences.selected_bounds laws path old.valid.layout old.fences
  let carry := BTreeComposition.splitCarry (before.data.leaves.row leaf)
    (insertSlot cmp before leaf key) (key, before.data.vals.size)
  have result := writes_represent heap before.seps before.kids _ rep
    (edits_fit _ _ (.leaf leaf) (.leaf before.leafLimit) carry.separator before.branchLimit route)
  rw [BTreeArenaRoutes.physical_edits] at result
  exact result

-- The companion leaf arrays also use flat addresses. The cursor follows
-- next/prev, and each occupied ID selects an entry in the value arena.
structure LeafCells (K : Type) where
  counts : Nat → UInt64
  keys : Nat → Option K
  ids : Nat → Option UInt64
  next : Nat → Option Nat
  prev : Nat → Option Nat

structure LeafRep (heap : LeafCells K) (arena : LeafArena K) : Prop where
  counts : ∀ i, heap.counts i = (arena.row i).length.toUInt64
  keys : ∀ i j, j < (arena.row i).length → j < rowCapacity →
    heap.keys (rowCapacity * i + j) = ((arena.row i)[j]?).map Prod.fst
  ids : ∀ i j, j < (arena.row i).length → j < rowCapacity →
    heap.ids (rowCapacity * i + j) = ((arena.row i)[j]?).map (fun e => e.2.toUInt64)
  next : heap.next = arena.forward
  prev : heap.prev = arena.backward

def writeLeaf (heap : LeafCells K) (id : Nat) (entries : List (Pair K)) : LeafCells K :=
  { heap with
    counts := fun i => if i = id then entries.length.toUInt64 else heap.counts i
    keys := copyRow heap.keys rowCapacity id (entries.map Prod.fst)
    ids := copyRow heap.ids rowCapacity id (entries.map fun e => e.2.toUInt64) }

theorem leaf_write_represents (heap : LeafCells K) (arena : LeafArena K)
    (id : Nat) (entries : List (Pair K)) (was : LeafRep heap arena)
    (fit : entries.length ≤ rowCapacity) :
    LeafRep (writeLeaf heap id entries) (setRow arena id entries) := by
  refine ⟨?_, ?_, ?_, was.next, was.prev⟩
  · intro i
    by_cases h : i = id <;> simp [writeLeaf, setRow, h, was.counts]
  · intro i j occupied slot
    change copyRow _ _ _ _ _ = _
    rw [copy_readback _ _ _ _ (by simpa using fit) i j slot (by
      intro h; simpa [setRow, h] using occupied)]
    by_cases h : i = id
    · simp [setRow, h]
    · simp [setRow, h] at occupied ⊢
      exact was.keys _ _ occupied slot
  · intro i j occupied slot
    change copyRow _ _ _ _ _ = _
    rw [copy_readback _ _ _ _ (by simpa using fit) i j slot (by
      intro h; simpa [setRow, h] using occupied)]
    by_cases h : i = id
    · simp [setRow, h]
    · simp [setRow, h] at occupied ⊢
      exact was.ids _ _ occupied slot

def linkAfter (heap : LeafCells K) (id fresh : Nat) : LeafCells K :=
  { heap with
    next := fun i => if i = id then some fresh else if i = fresh then heap.next id else heap.next i
    prev := fun i => if i = fresh then some id else if heap.next id = some i then some fresh else heap.prev i }

theorem split_represents (heap : LeafCells K) (arena : LeafArena K)
    (id fresh : Nat) (left right : List (Pair K)) (was : LeafRep heap arena)
    (l : left.length ≤ rowCapacity) (r : right.length ≤ rowCapacity) :
    LeafRep (linkAfter (writeLeaf (writeLeaf heap fresh right) id left) id fresh)
      (splitLeaf arena id fresh left right) := by
  have ready := leaf_write_represents _ _ id left (leaf_write_represents _ _ fresh right was r) l
  exact ⟨ready.counts, ready.keys, ready.ids,
    by simp [linkAfter, writeLeaf, splitLeaf, was.next],
    by simp [linkAfter, writeLeaf, splitLeaf, was.next, was.prev]⟩

-- On ordinary returns both flattened parent and leaf writes implement
-- the same addressed traversal that supplies the public observations.
inductive Stores (cmp : K → K → Ordering) (before : ArenaState K V) (key : K)
    (leaves : LeafCells K) (parents : Heap K) : LeafCells K → Heap K → Prop
  | empty : Stores cmp before key leaves parents
      (let s := writeLeaf leaves before.leafLimit [(key, 0)]
      {s with next := fun i => if i = before.leafLimit then none else s.next i
              prev := fun i => if i = before.leafLimit then none else s.prev i}) parents
  | replace : Stores cmp before key leaves parents leaves parents
  | short (leaf : Nat) :
    Stores cmp before key leaves parents
      (writeLeaf leaves leaf (BTreeInsertion.splice (before.data.leaves.row leaf)
        (insertSlot cmp before leaf key) (key, before.data.vals.size))) parents
  | full (fs : List (KeyFrame K)) (leaf : Nat) : Stores cmp before key leaves parents
      (let carry := BTreeComposition.splitCarry (before.data.leaves.row leaf)
         (insertSlot cmp before leaf key) (key, before.data.vals.size)
       linkAfter (writeLeaf (writeLeaf leaves before.leafLimit carry.right) leaf carry.left)
        leaf before.leafLimit)
      (propagate parents cmp before fs leaf key)

theorem normal_stores {cmp : K → K → Ordering} (laws : Laws cmp)
    {before after : ArenaState K V} {key : K} {value : V} {result : Option V}
    (leaves : LeafCells K) (parents : Heap K)
    (valid : WellFormed cmp before) (lrep : LeafRep leaves before.data.leaves)
    (prep : Represents parents before.seps before.kids)
    (run : InsertReturn cmp before key value after result) :
    ∃ ls ps, Stores cmp before key leaves parents ls ps ∧
      LeafRep ls after.data.leaves ∧ Represents ps after.seps after.kids := by
  cases run with
  | empty _ =>
    have written := leaf_write_represents _ _ before.leafLimit [(key, 0)] lrep (by simp [rowCapacity])
    refine ⟨_, _, .empty, ⟨written.counts, written.keys, written.ids, ?_, ?_⟩, prep⟩
    · simp [freshRoot, Appended, emptyLeaf, writeLeaf, lrep.next]
    · simp [freshRoot, Appended, emptyLeaf, writeLeaf, lrep.prev]
  | found _ _ => exact ⟨_, _, .replace, lrep, prep⟩
  | @short t _ _ room =>
    refine ⟨_, _, .short (pickedLeaf cmp before t key), ?_, prep⟩
    apply leaf_write_represents _ _ _ _ lrep
    simp [BTreeInsertion.splice]
    omega
  | @full t fs leaf tree _ full path =>
    have old : AllocatedRoot cmp before.data before.kids before.seps before.height t
        before.leafLimit before.branchLimit := by simpa [WellFormed, tree] using valid
    have picked : pickedLeaf cmp before t key = leaf :=
      (BTreeComposition.path_matches_descent cmp
        (BTreeArenaPath.selected_descent path old.valid.layout old.valid.physical.1.exactRows)).1
    rw [picked] at full
    refine ⟨_, _, .full fs leaf, ?_, cascade_represents laws before parents key value valid prep tree path⟩
    apply split_represents _ _ _ _ _ _ lrep <;>
      simp only [BTreeComposition.splitCarry] <;> split <;>
      simp [BTreeInsertion.splice, full, rowCapacity, splitPivot] <;> omega

theorem execute_insert_stores {cmp : K → K → Ordering} (laws : Laws cmp)
    (before : ArenaState K V) (key : K) (value : V)
    (leaves : LeafCells K) (parents : Heap K)
    (was : WellFormed cmp before) (lrep : LeafRep leaves before.data.leaves)
    (prep : Represents parents before.seps before.kids) :
    ∃ after returned ls ps, executeInsert cmp before key value = some (after, returned) ∧
      Stores cmp before key leaves parents ls ps ∧ LeafRep ls after.data.leaves ∧
      Represents ps after.seps after.kids ∧ WellFormed cmp after ∧
      returned = get cmp before key ∧
      (∀ q, get cmp after q = if cmp key q = .eq then some value else get cmp before q) ∧
      (∃ observed, CursorEntries after observed) ∧
      ∀ observed, CursorEntries after observed → BTreeComposition.Ordered cmp observed := by
  obtain ⟨after, result, ran, run⟩ := execute_insert_return laws before key value was
  obtain ⟨ls, ps, stores, newLeaves, newParents⟩ := normal_stores laws leaves parents was lrep prep run
  obtain ⟨other, previous, ready, post⟩ := execute_insert_contract laws before key value was
  rw [ran] at ready
  cases ready
  exact ⟨_, _, _, _, ran, stores, newLeaves, newParents, post⟩

end ParentCells

end Vesper.BTreeArenaContract
