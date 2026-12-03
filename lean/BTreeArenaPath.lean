import BTreeArenaLookup
import BTreeArenaRoutes
import BTreeArenaValidity

namespace Vesper.BTreeArenaPath

open BTreeArenaReach (Tree Addr)
open BTreeArenaRoutes (KeyFrame)
open BTreeArenaLookup (Layout physical entries nodeId)
open BTreeDescent (childSlot child_range Laws)
open BTreeArenaValidity (LeafArena InsertAt prefixLeaves suffixLeaves traversal)

variable {K : Type} {cmp : K → K → Ordering} {seps : Nat → List K}
    {row : Nat → List (K × Nat)} {key : K}

-- A single stack records each separator together with the sibling on its
-- side of the selected child. Both projections therefore use the same slot.
inductive Selected (cmp : K → K → Ordering) (seps : Nat → List K) (key : K) :
    Nat → Tree → List (KeyFrame K) → Nat → Prop where
  | leaf {id : Nat} : Selected cmp seps key 0 (.leaf id) [] id
  | step {f : KeyFrame K} (separators : seps f.id = f.before.map Prod.snd ++ f.after.map Prod.fst)
      (slot : childSlot cmp (seps f.id) key = f.before.length)
      (inside : Selected cmp seps key h child inner leafId) :
      Selected cmp seps key (h+1) (BTreeArenaReach.enclose f.physical child) (inner ++ [f]) leafId

theorem select_path (laws : Laws cmp) {h : Nat} {tree : Tree} (layout : Layout cmp seps row h tree)
    (key : K) : ∃ fs leaf, Selected cmp seps key h tree fs leaf := by
  induction h generalizing tree with
  | zero => cases layout; exact ⟨[], _, .leaf⟩
  | succ h ih =>
    cases layout with
    | @branch cs id _ arity ordered ranges sub =>
      let i := childSlot cmp (seps id) key
      have limit : i ≤ (seps id).length := (child_range cmp laws _ key ordered).1
      have inside : i < cs.length := by omega
      let f : KeyFrame K := ⟨id, (cs.take i).zip ((seps id).take i),
        ((seps id).drop i).zip (cs.drop (i+1))⟩
      have leftLengths : (cs.take i).length = ((seps id).take i).length := by simp; omega
      have rightLengths : ((seps id).drop i).length = (cs.drop (i+1)).length := by simp; omega
      have before : f.before.map Prod.fst = cs.take i := List.map_fst_zip (Nat.le_of_eq leftLengths)
      have after : f.after.map Prod.snd = cs.drop (i+1) := List.map_snd_zip (Nat.le_of_eq rightLengths.symm)
      have sepsLeft : f.before.map Prod.snd = (seps id).take i := List.map_snd_zip (Nat.le_of_eq leftLengths.symm)
      have sepsRight : f.after.map Prod.fst = (seps id).drop i := List.map_fst_zip (Nat.le_of_eq rightLengths)
      have num : f.before.length = i := by simpa [Nat.min_eq_left (Nat.le_of_lt inside)] using congrArg List.length before
      have shape : BTreeArenaReach.enclose f.physical cs[i] = .branch id cs := by
        simp [BTreeArenaReach.enclose, KeyFrame.physical, before, after, ← List.drop_eq_getElem_cons inside]
        rfl
      obtain ⟨fs,leaf,selected⟩ := ih (sub i inside)
      refine ⟨fs ++ [f], leaf, shape ▸ Selected.step (f := f) ?_ num.symm selected⟩
      rw [sepsLeft, sepsRight, List.take_append_drop]

private theorem plug_snoc (fs : List BTreeArenaReach.Frame) (f : BTreeArenaReach.Frame) (t : Tree) :
    BTreeArenaReach.plug (fs ++ [f]) t = BTreeArenaReach.enclose f (BTreeArenaReach.plug fs t) := by
  induction fs generalizing t with
  | nil => rfl
  | cons a fs ih => exact ih _

theorem selected_root {h t fs l} (p : Selected cmp seps key h t fs l) :
    BTreeArenaReach.plug (fs.map KeyFrame.physical) (.leaf l) = t := by
  induction p with
  | leaf => rfl
  | step sep slot sub ih => simp [plug_snoc, ih]

-- Read the physical child rows, interpreting the same numeric ID as a leaf
-- or an internal node according to the remaining height.
noncomputable def readRows (kids : BTreeArenaReach.Arena) (row : Nat → List (K × Nat)) :
    Nat → Nat → List (K × Nat)
  | n, 0 => row n
  | n, h+1 => (kids n).flatMap fun a => readRows kids row (nodeId a) h

theorem read_entries {kids : BTreeArenaReach.Arena} {h t}
    (layout : Layout cmp seps row h t) (exactRows : BTreeArenaLookup.Exact kids t) :
    readRows kids row (nodeId (BTreeArenaReach.root t)) h = entries row t := by
  induction h generalizing t with
  | zero => cases layout; exact (BTreeArenaLookup.leaf_entries _ _).symm
  | succ h ih =>
    cases layout with
    | @branch cs id _ arity ordered ranges sub =>
      have read : kids id = cs.map BTreeArenaReach.root :=
        exactRows (.branch id,cs.map BTreeArenaReach.root) (by simp [BTreeArenaReach.records])
      rw [BTreeArenaLookup.branch_entries]
      change (kids id).flatMap _ = _
      rw [read, List.flatMap_map]
      apply congrArg List.flatten
      apply List.map_congr_left
      intro t mem
      obtain ⟨i, bound, rfl⟩ := List.mem_iff_getElem.mp mem
      exact ih (sub i bound) (BTreeArenaLookup.sub_exact exactRows i bound)

private theorem branch_path {kids : BTreeArenaReach.Arena} {h : Nat}
    (f : KeyFrame K) {child : Tree} {leafId : Nat} {frames : List (BTreeComposition.RowFrame K Nat)}
    (keys : seps f.id = f.before.map Prod.snd ++ f.after.map Prod.fst)
    (slot : childSlot cmp (seps f.id) key = f.before.length)
    (layout : Layout cmp seps row (h+1) (BTreeArenaReach.enclose f.physical child))
    (exactRows : BTreeArenaLookup.Exact kids (BTreeArenaReach.enclose f.physical child))
    (step : BTreeComposition.DescentPath cmp (physical kids seps row) (readRows kids row) key
      (nodeId (BTreeArenaReach.root child)) h leafId frames) :
    BTreeComposition.DescentPath cmp (physical kids seps row) (readRows kids row) key f.id (h+1)
      leafId (frames ++ [f.logical row]) := by
  let cs := f.before.map Prod.fst ++ child :: f.after.map Prod.snd
  change Layout cmp seps row (h+1) (.branch f.id cs) at layout
  cases layout with
  | branch arity ordered ranges sub =>
    change BTreeArenaLookup.Exact kids (.branch f.id cs) at exactRows
    have atChild (i : Nat) (hi : i < cs.length) :=
      BTreeArenaLookup.reads_child seps row exactRows i hi
    have atRows (i : Nat) (hi : i < cs.length) :
        readRows kids row ((physical kids seps row).kid f.id i) h = entries row cs[i] := by
      rw [atChild i hi]
      exact read_entries (sub i hi) (BTreeArenaLookup.sub_exact exactRows i hi)
    have mid : f.before.length < cs.length := by simp [cs]
    have midTree : cs[f.before.length] = child := by simp [cs,List.getElem_append_right]
    have before (i : Nat) (hi : i < f.before.length) :
        cs[i]'(by simp [cs]; omega) = f.before[i].1 := by
      simp [cs,List.getElem_append_left (show i < (f.before.map Prod.fst).length by simpa)]
    have after (i : Nat) (hi : i < f.after.length) :
        cs[f.before.length+i+1]'(by simp [cs]; omega) = f.after[i].2 := by
      rw [List.getElem_append_right (by simp; omega)]
      simp [show f.before.length + i + 1 - f.before.length = i+1 by omega]
    have same := atChild f.before.length mid
    rw [midTree] at same
    have physicalSlot : (f.logical row).before.length = f.before.length := by simp [KeyFrame.logical]
    apply BTreeComposition.DescentPath.step (frame := f.logical row)
    · simpa [physical, KeyFrame.logical, List.map_map,Function.comp_def] using keys
    · exact ordered
    · exact slot.trans physicalSlot.symm
    · intro i hi
      have b : i < f.before.length := by simpa [physicalSlot] using hi
      simpa [KeyFrame.logical, before i b,BTreeArenaRoutes.entries,BTreeArenaLookup.entries] using (atRows i (by simp [cs]; omega)).symm
    · intro i hi
      have b : i < f.after.length := by simpa [KeyFrame.logical] using hi
      simpa [KeyFrame.logical, after i b,BTreeArenaRoutes.entries,BTreeArenaLookup.entries] using (atRows (f.before.length+i+1) (by simp [cs]; omega)).symm
    · intro i hi e he
      have b : i < f.before.length := by simpa [physicalSlot] using hi
      apply ranges i (by simp [cs]; omega)
      simpa [before i b,KeyFrame.logical,BTreeArenaRoutes.entries,BTreeArenaLookup.entries] using he
    · intro i hi e he
      have b : i < f.after.length := by simpa [KeyFrame.logical] using hi
      rw [physicalSlot]
      apply ranges (f.before.length+i+1) (by simp [cs]; omega)
      simpa [after i b,KeyFrame.logical,BTreeArenaRoutes.entries,BTreeArenaLookup.entries] using he
    · rw [physicalSlot,atRows _ mid,midTree]
      have all := read_entries (Layout.branch arity ordered ranges sub) exactRows
      change readRows kids row f.id (h+1) = _ at all
      rw [all, BTreeArenaLookup.branch_entries]
      simp [cs, BTreePropagation.enclose,BTreePropagation.visits,BTreeComposition.leafOnly,
        KeyFrame.logical,BTreeArenaRoutes.entries,BTreeArenaLookup.entries,List.flatMap_map]
    · simpa [physicalSlot,same] using step

theorem selected_descent {kids : BTreeArenaReach.Arena} {h t fs l}
    (p : Selected cmp seps key h t fs l)
    (layout : Layout cmp seps row h t) (exactRows : BTreeArenaLookup.Exact kids t) :
    BTreeComposition.DescentPath cmp (physical kids seps row) (readRows kids row) key
      (nodeId (BTreeArenaReach.root t)) h l (fs.map (KeyFrame.logical row)) := by
  induction p with
  | leaf => exact .leaf
  | @step h child inner leafId f separators slot sub ih =>
    let cs := f.before.map Prod.fst ++ child :: f.after.map Prod.snd
    change Layout cmp seps row (h+1) (.branch f.id cs) at layout
    change BTreeArenaLookup.Exact kids (.branch f.id cs) at exactRows
    have mid : f.before.length < cs.length := by simp [cs]
    have midTree : cs[f.before.length] = child := by simp [cs,List.getElem_append_right]
    have childLayout : Layout cmp seps row h child := by
      cases layout with
      | branch arity ordered ranges below => exact midTree ▸ below _ mid
    have childExact := BTreeArenaLookup.sub_exact exactRows _ mid
    rw [midTree] at childExact
    simpa only [List.map_append,List.map_cons,List.map_nil,BTreeArenaReach.enclose,
      BTreeArenaReach.root,BTreeArenaRoutes.KeyFrame.physical,nodeId] using
      branch_path f separators slot layout exactRows (ih childLayout childExact)

private theorem forest_leaves (ts : List Tree) :
    BTreeArenaReach.leafIds (BTreeArenaReach.forestRecords ts) = ts.flatMap BTreeArenaReach.leaves := by
  induction ts with
  | nil => rfl
  | cons t ts ih =>
    simp [BTreeArenaReach.forestRecords,BTreeArenaReach.leafIds,BTreeArenaReach.leaves,BTreeArenaReach.nodes,
      List.filterMap_map,Function.comp_def] at ih ⊢
    exact ih

-- Plugging any replacement traversal into the logical frames has exactly
-- the untouched prefix and suffix from the same physical child-address path.
theorem frame_traversal (row : Nat → List (K × Nat)) (fs : List (KeyFrame K)) (a : Addr)
    (xs : List (K × Nat)) :
    BTreePropagation.plug BTreeComposition.leafOnly (fs.map (KeyFrame.logical row)) xs =
      (BTreeArenaReach.leafIds (BTreeArenaReach.context (fs.map KeyFrame.physical) a).1).flatMap row ++
      xs ++ (BTreeArenaReach.leafIds (BTreeArenaReach.context (fs.map KeyFrame.physical) a).2).flatMap row := by
  induction fs generalizing a xs with
  | nil => simp [BTreePropagation.plug,BTreeArenaReach.context,BTreeArenaReach.leafIds]
  | cons f fs ih =>
    simp only [List.map_cons,BTreePropagation.plug,ih (.branch f.id),BTreeArenaReach.context]
    have skip (rs : List BTreeArenaReach.Record) (cs : List Addr) :
        BTreeArenaReach.leafIds ((.branch f.id,cs)::rs) = BTreeArenaReach.leafIds rs := by rfl
    have append (rs ss : List BTreeArenaReach.Record) :
        BTreeArenaReach.leafIds (rs ++ ss) = BTreeArenaReach.leafIds rs ++ BTreeArenaReach.leafIds ss := by
      simp [BTreeArenaReach.leafIds]
    simp [append,skip,forest_leaves,BTreeArenaRoutes.KeyFrame.physical,BTreeArenaRoutes.KeyFrame.logical,
      BTreePropagation.enclose,BTreePropagation.visits,BTreeComposition.leafOnly,BTreeArenaRoutes.entries,
      List.flatMap_map, List.flatMap_assoc, Function.comp_def, List.append_assoc]

noncomputable def selected_insert_at {kids : BTreeArenaReach.Arena} (old : LeafArena K) {h t fs l}
    (p : Selected cmp seps key h t fs l)
    (layout : Layout cmp seps old.row h t) (exactRows : BTreeArenaLookup.Exact kids t) :
    InsertAt cmp key old (prefixLeaves (fs.map KeyFrame.physical) l) (suffixLeaves (fs.map KeyFrame.physical) l) l where
  arena := physical kids seps old.row
  rows := readRows kids old.row
  root := nodeId (BTreeArenaReach.root t)
  height := h
  frames := fs.map (KeyFrame.logical old.row)
  descend := selected_descent p layout exactRows
  leaves := by
    rw [read_entries layout exactRows]
    change (BTreeArenaReach.leaves t).flatMap old.row = _
    rw [← selected_root p,(BTreeArenaReach.split_leaves _ l 0 0).1]
    rfl
  leafRow := rfl
  keys := rfl
  frame := frame_traversal old.row fs (.leaf l)

-- The source descent supplies the insertion witness. Its arena, frame
-- stack and root are fixed by the original child and separator rows.
theorem physical_insert_path {kids : BTreeArenaReach.Arena} (old : LeafArena K)
    {h t} (laws : Laws cmp) (layout : Layout cmp seps old.row h t)
    (repr : BTreeArenaReach.Rep kids t) (key : K) :
    ∃ fs leaf, Selected cmp seps key h t fs leaf ∧
      BTreeArenaReach.plug (fs.map KeyFrame.physical) (.leaf leaf) = t ∧
      ∃ chosen : InsertAt cmp key old (prefixLeaves (fs.map KeyFrame.physical) leaf)
          (suffixLeaves (fs.map KeyFrame.physical) leaf) leaf,
        chosen.arena = physical kids seps old.row ∧
        chosen.root = nodeId (BTreeArenaReach.root t) ∧ chosen.height = h ∧
        chosen.frames = fs.map (KeyFrame.logical old.row) := by
  obtain ⟨fs, leaf, path⟩ := select_path laws layout key
  exact ⟨fs, leaf, path, selected_root path,
    selected_insert_at old path layout repr.exactRows, rfl, rfl, rfl, rfl⟩

end Vesper.BTreeArenaPath
