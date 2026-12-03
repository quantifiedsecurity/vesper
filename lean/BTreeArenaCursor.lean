import BTreePropagation
import BTreeArenaLookup

namespace Vesper.BTreeArenaCursor

abbrev Cursor := Option (Nat × Nat)

-- Finite observations of the physical settle loop. The end sentinel and a
-- live cursor are distinct; skipping an exhausted leaf reads its next link.
inductive Settle (row : Nat → List E) (next : Nat → Option Nat) :
    Option Nat → Nat → Cursor → Prop where
  | stop : Settle row next none pos none
  | live : pos < (row leaf).length → Settle row next (some leaf) pos (some (leaf,pos))
  | skip : (row leaf).length ≤ pos → Settle row next (next leaf) 0 result →
      Settle row next (some leaf) pos result

theorem settle_unique (left : Settle row next leaf pos x) (right : Settle row next leaf pos y) :
    x = y := by
  induction left with
  | stop => cases right; rfl
  | live inside =>
    cases right with
    | live => rfl
    | skip past _ => omega
  | skip past _ ih =>
    cases right with
    | live inside => omega
    | skip _ h => exact ih h

-- Each cons reads the occupied key/ID pair at the current physical slot.
-- Its successor starts at the same leaf and exactly one slot farther on.
inductive Walk (row : Nat → List E) (next : Nat → Option Nat) : Cursor → List E → Prop where
  | endCursor : Walk row next none []
  | entry : (row leaf)[pos]? = some e →
      Settle row next (some leaf) (pos + 1) result → Walk row next result rest →
      Walk row next (some (leaf,pos)) (e :: rest)

theorem walk_unique (left : Walk row next cursor a) (right : Walk row next cursor b) :
    a = b := by
  induction left generalizing b with
  | endCursor => cases right; rfl
  | entry read settled _ ih =>
    cases right with
    | entry other advanced tail =>
      cases settle_unique settled advanced
      have same := Option.some.inj (read.symm.trans other)
      rw [same, ih tail]

theorem read_chain (row : Nat → List E) (next : Nat → Option Nat) (leaves : List Nat)
    (linked : BTreePropagation.chain next leaves) :
    ∃ first, Settle row next leaves.head? 0 first ∧ Walk row next first (leaves.flatMap row) := by
  induction leaves with
  | nil => exact ⟨none, .stop, .endCursor⟩
  | cons leaf after ih =>
    obtain ⟨tail, skipTail, readTail⟩ := ih linked.2
    have exhausted (pos : Nat) (done_ : (row leaf).length ≤ pos) :
        Settle row next (some leaf) pos tail :=
      .skip done_ (linked.1 ▸ skipTail)
    have suffix (left pos : Nat) (remaining : pos + left = (row leaf).length) :
        ∃ first, Settle row next (some leaf) pos first ∧
          Walk row next first ((row leaf).drop pos ++ after.flatMap row) := by
      induction left generalizing pos with
      | zero =>
        have past : (row leaf).length ≤ pos := by omega
        exact ⟨tail, exhausted pos past, by simpa [List.drop_eq_nil_of_le past] using readTail⟩
      | succ n ih =>
        have inside : pos < (row leaf).length := by omega
        obtain ⟨following, advanced, rest⟩ := ih (pos + 1) (by omega)
        refine ⟨some (leaf,pos), .live inside, ?_⟩
        rw [List.drop_eq_getElem_cons inside, List.cons_append]
        exact .entry (List.getElem?_eq_getElem inside) advanced rest
    simpa using suffix (row leaf).length 0 (by simp)

open BTreeArenaReach BTreeArenaLookup

noncomputable def firstLeaf (kid : Nat → Nat → Nat) (node : Nat) : Nat → Nat
  | 0 => node
  | h + 1 => firstLeaf kid (kid node 0) h

private theorem branch_leaves (node : Nat) (cs : List Tree) :
    leaves (.branch node cs) = cs.flatMap leaves := by
  simp only [leaves, nodes, records, forest_flat, List.map_cons, List.filterMap_cons_none]
  induction cs <;> simp_all [leaves, nodes]

theorem first_leaf (layout : Layout cmp seps row height tree) (exactRows : Exact kids tree) :
    (leaves tree).head? =
      some (firstLeaf (physical kids seps row).kid (nodeId (root tree)) height) := by
  induction height generalizing tree with
  | zero => cases layout; rfl
  | succ height ih =>
    cases layout with
    | @branch cs node _ arity _ _ sub =>
      cases cs with
      | nil => simp at arity
      | cons t ts =>
        have bound : 0 < (t :: ts).length := by simp
        have first := ih (sub 0 bound) (sub_exact exactRows 0 bound)
        have address := reads_child seps row exactRows 0 bound
        rw [branch_leaves, List.flatMap_cons, List.head?_append]
        simp_all [root, nodeId, firstLeaf]

-- This is cursor_first followed by repeated entry_position and advance.
-- Empty rows anywhere in the physical chain are skipped by Settle.
theorem cursor_first_to_end (layout : Layout cmp seps row height tree)
    (physicalRows : Rep kids tree) (linked : BTreePropagation.chain next (leaves tree)) :
    let id := firstLeaf (physical kids seps row).kid (nodeId (root tree)) height
    ∃ first, Settle row next (some id) 0 first ∧
      Walk row next first (entries row tree) ∧
      ∀ observed, Walk row next first observed → observed = entries row tree := by
  obtain ⟨first, start, walked⟩ := read_chain row next _ linked
  rw [first_leaf layout physicalRows.exactRows] at start
  exact ⟨first, start, walked, fun _ other => walk_unique other walked⟩

end Vesper.BTreeArenaCursor
