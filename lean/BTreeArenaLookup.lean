import BTreeArenaBindings
import BTreeArenaReach

namespace Vesper.BTreeArenaLookup

open BTreeArenaReach (Tree Addr records leaves root)
open BTreeDescent (Laws ChildRange Reach)

variable {K V : Type}

def nodeId : Addr → Nat
  | .leaf i | .branch i => i

noncomputable def entries (row : Nat → List (K × Nat)) (t : Tree) :=
  (leaves t).flatMap row

-- Only the numeric child at the selected slot is read by find_leaf.
-- The tag is fixed by the remaining height. Defaults describe unallocated
-- addresses; an in-range child or leaf lookup below never consumes them.
def physical (kids : BTreeArenaReach.Arena) (seps : Nat → List K)
    (row : Nat → List (K × Nat)) : BTreeDescent.Arena (K := K) (V := Nat) where
  seps := seps
  kid := fun node slot => ((kids node)[slot]?.map nodeId).getD 0
  keys := fun leaf => (row leaf).map Prod.fst
  values := fun leaf slot => ((row leaf)[slot]?.map Prod.snd).getD 0

inductive Layout (cmp : K → K → Ordering) (seps : Nat → List K) (row : Nat → List (K × Nat)) :
    Nat → Tree → Prop where
  | leaf {id : Nat} : Layout cmp seps row 0 (.leaf id)
  | branch {cs : List Tree} {id h : Nat} (arity : cs.length = (seps id).length + 1)
      (ordered : (seps id).Pairwise (fun a b => cmp a b = .lt))
      (ranges : ∀ i (hi : i < cs.length) e, e ∈ entries row cs[i] → ChildRange cmp (seps id) e.1 i)
      (sub : ∀ i (hi : i < cs.length), Layout cmp seps row h cs[i]) :
      Layout cmp seps row (h+1) (.branch id cs)

theorem leaf_entries (row : Nat → List (K × Nat)) (leaf : Nat) :
    entries row (.leaf leaf) = row leaf := by
  simp [entries, leaves, BTreeArenaReach.nodes, records]

theorem branch_entries (row : Nat → List (K × Nat)) (id : Nat) (cs : List Tree) :
    entries row (.branch id cs) = cs.flatMap (entries row) := by
  simp only [entries, leaves, BTreeArenaReach.nodes, records, BTreeArenaReach.forest_flat,
    List.map_cons, List.filterMap_cons_none]
  induction cs with
  | nil => rfl
  | cons t ts ih => simp_all [entries, leaves, BTreeArenaReach.nodes]

def Exact (kids : BTreeArenaReach.Arena) (t : Tree) : Prop :=
  ∀ r ∈ records t, BTreeArenaReach.children kids r.1 = r.2

theorem sub_exact {kids : BTreeArenaReach.Arena} {id : Nat} {cs : List Tree}
    (exactRows : Exact kids (.branch id cs)) (i : Nat) (bound : i < cs.length) : Exact kids cs[i] := by
  intro rec mem
  apply exactRows rec
  apply List.mem_cons_of_mem
  rw [BTreeArenaReach.forest_flat]
  exact List.mem_flatMap.mpr ⟨cs[i], List.getElem_mem bound, mem⟩

theorem reads_child {kids : BTreeArenaReach.Arena} {id : Nat} {cs : List Tree}
    (seps : Nat → List K) (row : Nat → List (K × Nat))
    (exactRows : Exact kids (.branch id cs)) (i : Nat) (bound : i < cs.length) :
    (physical kids seps row).kid id i = nodeId (root cs[i]) := by
  have read : kids id = cs.map root := exactRows (.branch id, cs.map root) (by simp [records])
  simp [physical, read, List.getElem?_eq_getElem bound]

private theorem membership {kids : BTreeArenaReach.Arena} {cmp : K → K → Ordering} {seps row}
    {height : Nat} {t : Tree} (layout : Layout cmp seps row height t) (exactRows : Exact kids t)
    (k : K) (i : Nat) :
    (k,i) ∈ entries row t ↔ Reach cmp (physical kids seps row) k i (nodeId (root t)) height := by
  induction height generalizing t with
  | zero =>
    cases layout with
    | @leaf leaf =>
      rw [leaf_entries]
      constructor
      · intro member
        obtain ⟨pos, bound, read⟩ := List.mem_iff_getElem.mp member
        refine Reach.leaf (i := pos) ?_ ?_ ?_
        · simpa [physical, root, nodeId] using bound
        · simp [physical, root, nodeId, read]
        · simp [physical, root, nodeId, List.getElem?_eq_getElem bound, read]
      · intro found
        cases found with
        | @leaf pos _ bound atKey atValue =>
          have inside : pos < (row leaf).length := by simpa [physical, root, nodeId] using bound
          have a : (row leaf)[pos].1 = k := by simpa [physical, root, nodeId] using atKey
          have b : (row leaf)[pos].2 = i := by
            simpa [physical, root, nodeId, List.getElem?_eq_getElem inside] using atValue
          exact List.mem_iff_getElem.mpr ⟨pos, inside, Prod.ext a b⟩
  | succ h ih =>
    cases layout with
    | @branch cs id _ arity ordered ranges sub =>
      rw [branch_entries]
      constructor
      · intro member
        obtain ⟨child, mem, inside⟩ := List.mem_flatMap.mp member
        obtain ⟨slot, bound, rfl⟩ := List.mem_iff_getElem.mp mem
        have childFound := (ih (sub slot bound) (sub_exact exactRows slot bound)).mp inside
        have address := reads_child seps row exactRows slot bound
        exact Reach.internal ordered (ranges slot bound (k,i) inside) (address ▸ childFound)
      · intro found
        cases found with
        | @internal _ slot _ _ design childFound =>
          have bound : slot < cs.length := by
            change ChildRange cmp (seps id) k slot at design
            have := design.1
            omega
          have address := reads_child seps row exactRows slot bound
          change Reach cmp (physical kids seps row) k i ((physical kids seps row).kid id slot) h at childFound
          rw [address] at childFound
          exact List.mem_flatMap.mpr ⟨cs[slot], List.getElem_mem bound,
            (ih (sub slot bound) (sub_exact exactRows slot bound)).mpr childFound⟩

-- No correspondence between leaf traversal and physical lookup is assumed.
-- It follows by following each concrete child address in the common tree.
theorem traversal_reach {kids : BTreeArenaReach.Arena} {cmp : K → K → Ordering} {seps row}
    {height : Nat} {t : Tree} (repr : BTreeArenaReach.Rep kids t)
    (layout : Layout cmp seps row height t) (k : K) (i : Nat) :
    (k,i) ∈ entries row t ↔ Reach cmp (physical kids seps row) k i (nodeId (root t)) height :=
  membership layout repr.exactRows k i

-- Only rows actually reached from the root must be sorted. In particular
-- this proof never requires unused or unallocated records to be ordered.
private theorem search {kids : BTreeArenaReach.Arena} {cmp : K → K → Ordering} {seps row}
    (laws : Laws cmp) {height : Nat} {t : Tree} (layout : Layout cmp seps row height t)
    (exactRows : Exact kids t) (ordered : BTreeComposition.Ordered cmp (entries row t)) (q : K) (i : Nat) :
    BTreeDescent.position cmp (physical kids seps row) q (nodeId (root t)) height = some i ↔
      ∃ k, (k,i) ∈ entries row t ∧ cmp k q = .eq := by
  induction height generalizing t with
  | zero =>
    cases layout with
    | @leaf leaf =>
      rw [leaf_entries] at ordered ⊢
      let keys := (row leaf).map Prod.fst
      let p := BTreeDescent.leafPos cmp keys q
      change (match keys[p]? with
        | some k => if cmp k q = .eq then some (((row leaf)[p]?.map Prod.snd).getD 0) else none
        | none => none) = some i ↔ _
      constructor
      · intro hit
        cases value : (row leaf)[p]? with
        | none => simp [keys, value] at hit
        | some pair =>
          obtain ⟨k,id⟩ := pair
          by_cases same : cmp k q = .eq
          · simp [keys, value, same] at hit
            subst id
            exact ⟨k, List.mem_of_getElem? value, same⟩
          · simp [keys, value, same] at hit
      · rintro ⟨k, member, same⟩
        obtain ⟨j, bound, read⟩ := List.mem_iff_getElem.mp member
        have sorted : keys.Pairwise (fun a b => cmp a b = .lt) := List.pairwise_map.mpr ordered
        have within : j < keys.length := by simpa [keys] using bound
        have atIndex : cmp keys[j] q = .eq := by simpa [keys, read] using same
        have loc : p = j := BTreeDescent.leaf_lookup cmp laws keys q sorted within atIndex
        simp [loc, keys, List.getElem?_eq_getElem bound, read, same]
  | succ h ih =>
    cases layout with
    | @branch cs id _ arity sepOrder ranges sub =>
      rw [branch_entries] at ordered ⊢
      let slot := BTreeDescent.childSlot cmp (seps id) q
      have within : slot < cs.length := by
        have := (BTreeDescent.child_range cmp laws (seps id) q sepOrder).1
        rw [arity]
        exact Nat.lt_succ_of_le this
      have ord := (List.pairwise_flatMap.mp ordered).1 cs[slot] (List.getElem_mem within)
      change BTreeDescent.position cmp (physical kids seps row) q
        ((physical kids seps row).kid id slot) h = some i ↔ _
      rw [reads_child seps row exactRows slot within, ih (sub slot within) (sub_exact exactRows slot within) ord]
      constructor
      · rintro ⟨k, entry, same⟩
        exact ⟨k, List.mem_flatMap.mpr ⟨cs[slot], List.getElem_mem within, entry⟩, same⟩
      · rintro ⟨k, mem, same⟩
        obtain ⟨child, member, entry⟩ := List.mem_flatMap.mp mem
        obtain ⟨j, hj, rfl⟩ := List.mem_iff_getElem.mp member
        have eq : slot = j := BTreeDescent.route_equivalent_key cmp laws sepOrder (ranges j hj (k,i) entry) same
        subst j
        exact ⟨k, entry, same⟩

theorem tree_hit {kids : BTreeArenaReach.Arena} {cmp : K → K → Ordering} {seps row}
    (laws : Laws cmp) {height : Nat} {t : Tree} (repr : BTreeArenaReach.Rep kids t)
    (layout : Layout cmp seps row height t) (ordered : BTreeComposition.Ordered cmp (entries row t))
    (q : K) (i : Nat) :
    BTreeDescent.position cmp (physical kids seps row) q (nodeId (root t)) height = some i ↔
      ∃ k, (k,i) ∈ entries row t ∧ cmp k q = .eq :=
  search laws layout repr.exactRows ordered q i

-- The production position(key) and entry_position(cursor) now use one
-- routed physical tree and its reachable leaf order. On a missing key
-- this also gives the global freshness premise of indexed_leaf_binding.
theorem tree_binding {kids : BTreeArenaReach.Arena} {cmp : K → K → Ordering} {seps row}
    (laws : Laws cmp) {height : Nat} {t : Tree} (repr : BTreeArenaReach.Rep kids t)
    (layout : Layout cmp seps row height t) (ordered : BTreeComposition.Ordered cmp (entries row t))
    (vals : Array V) (q : K) :
    let pos := BTreeDescent.position cmp (physical kids seps row) q (nodeId (root t)) height
    pos = BTreeArenaBindings.idAt cmp (entries row t) q ∧
    pos.bind (fun i => vals[i]?) = BTreeArenaBindings.binding cmp (entries row t) vals q ∧
    (pos = none ↔ ∀ e ∈ entries row t, cmp e.1 q ≠ .eq) := by
  let pos := BTreeDescent.position cmp (physical kids seps row) q (nodeId (root t)) height
  let rows := entries row t
  have matched (i : Nat) : pos = some i ↔ ∃ k, (k,i) ∈ rows ∧ cmp k q = .eq :=
    tree_hit laws repr layout ordered q i
  have agreement : pos = BTreeArenaBindings.idAt cmp rows q := by
    cases result : rows.find? (fun e => cmp e.1 q == .eq) with
    | none =>
      have miss := List.find?_eq_none.mp result
      cases actual : pos with
      | none => simp [BTreeArenaBindings.idAt, result]
      | some i =>
        obtain ⟨k, member, same⟩ := (matched i).mp actual
        have := miss (k,i) member
        simp [same] at this
    | some pair =>
      obtain ⟨k,i⟩ := pair
      have hit := (matched i).mpr ⟨k, List.mem_of_find?_eq_some result, by simpa using List.find?_some result⟩
      simp [BTreeArenaBindings.idAt, result, hit]
  refine ⟨agreement, by change pos.bind _ = _; rw [agreement]; rfl, ?_⟩
  change pos = none ↔ _
  constructor
  · intro miss e mem same
    obtain ⟨k,i⟩ := e
    have found := (matched i).mpr ⟨k, mem, same⟩
    exact Option.some_ne_none i (found.symm.trans miss)
  · intro fresh
    cases actual : pos with
    | none => rfl
    | some i =>
      obtain ⟨k, inside, same⟩ := (matched i).mp actual
      exact False.elim (fresh (k,i) inside same)

end Vesper.BTreeArenaLookup
