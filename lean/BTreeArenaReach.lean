import Std

namespace Vesper.BTreeArenaReach

inductive Addr where
  | leaf (id : Nat)
  | branch (id : Nat)
  deriving DecidableEq

inductive Tree where
  | leaf (id : Nat)
  | branch (id : Nat) (children : List Tree)

def root : Tree → Addr
  | .leaf i => .leaf i
  | .branch i _ => .branch i

-- A record is the physical node address and its ordered child addresses.
-- A leaf owns no child pointer. Leaf and internal IDs use distinct arenas.
abbrev Record := Addr × List Addr

mutual
noncomputable def records : Tree → List Record
  | .leaf id => [(.leaf id, [])]
  | .branch id cs => (.branch id, cs.map root) :: forestRecords cs
noncomputable def forestRecords : List Tree → List Record
  | [] => []
  | t :: ts => records t ++ forestRecords ts
end

noncomputable def nodes (t : Tree) := (records t).map Prod.fst
noncomputable def leaves (t : Tree) := (nodes t).filterMap fun
  | .leaf id => some id
  | .branch _ => none

abbrev Arena := Nat → List Addr
def children (a : Arena) : Addr → List Addr
  | .leaf _ => []
  | .branch i => a i

structure Rep (a : Arena) (t : Tree) : Prop where
  exactRows : ∀ r ∈ records t, children a r.1 = r.2
  unique : (nodes t).Nodup

theorem singleton (a : Arena) (id : Nat) : Rep a (.leaf id) := by
  constructor <;> simp [records, nodes, children]

theorem forest_append (xs ys : List Tree) :
    forestRecords (xs ++ ys) = forestRecords xs ++ forestRecords ys := by
  induction xs <;> simp_all [forestRecords, List.append_assoc]

theorem forest_flat (xs : List Tree) : forestRecords xs = xs.flatMap records := by
  induction xs <;> simp_all [forestRecords]

theorem root_mem (t : Tree) : root t ∈ nodes t := by
  cases t <;> simp [root, nodes, records]

structure Frame where
  id : Nat
  before : List Tree
  after : List Tree

def enclose (f : Frame) (t : Tree) : Tree := .branch f.id (f.before ++ t :: f.after)

noncomputable def plug : List Frame → Tree → Tree
  | [], t => t
  | f :: fs, t => plug fs (enclose f t)

def capacity : Nat := 16
def leftFanout : Nat := 9

-- An internal allocation consumes the current length of icount. The leaf
-- split consumes a length in a separate arena, even when the numbers agree.
structure Done where
  tree : Tree
  writes : List (Nat × List Addr)
  limit : Nat

noncomputable def grow : List Frame → Tree → Tree → Nat → Done
  | [], left, right, fresh =>
    ⟨.branch fresh [left,right], [(fresh,[root left, root right])], fresh+1⟩
  | f :: fs, left, right, fresh =>
    let cs := f.before ++ left :: right :: f.after
    if cs.length ≤ capacity+1 then
      ⟨plug fs (.branch f.id cs), [(f.id,cs.map root)], fresh⟩
    else
      let l := cs.take leftFanout
      let r := cs.drop leftFanout
      let up := grow fs (.branch f.id l) (.branch fresh r) (fresh+1)
      ⟨up.tree,(f.id,l.map root) :: (fresh,r.map root) :: up.writes,up.limit⟩

def write (a : Arena) (r : Nat × List Addr) : Arena :=
  fun i => if i = r.1 then r.2 else a i

def install (a : Arena) (edits : List (Nat × List Addr)) : Arena := edits.foldl write a

-- The zipper's other rows only depend on the selected subtree's root ID.
-- Changing the contents of a child at that ID leaves each ancestor's row
-- and the records of all unselected siblings byte-for-byte unchanged.
noncomputable def context : List Frame → Addr → List Record × List Record
  | [], _ => ([], [])
  | f :: fs, addr =>
    let (front,back) := context fs (.branch f.id)
    (front ++ [(.branch f.id,f.before.map root ++ addr :: f.after.map root)] ++
      forestRecords f.before, forestRecords f.after ++ back)

theorem plug_records (fs : List Frame) (t : Tree) :
    records (plug fs t) = (context fs (root t)).1 ++ records t ++ (context fs (root t)).2 := by
  induction fs generalizing t with
  | nil => simp [plug,context]
  | cons f fs ih =>
    simp [plug, context, ih, enclose, root, records, forest_append, forestRecords, List.append_assoc]

structure Valid (a : Arena) (limit : Nat) (rows : List Record) : Prop where
  exactRows : ∀ r ∈ rows, children a r.1 = r.2
  unique : (rows.map Prod.fst).Nodup
  bounded : ∀ i, .branch i ∈ rows.map Prod.fst → i < limit

private theorem perm_valid {rs ss : List Record} (perm : rs.Perm ss)
    (v : Valid a lim rs) : Valid a lim ss :=
  ⟨fun r hr => v.exactRows r (perm.mem_iff.mpr hr),
   (perm.map Prod.fst).nodup v.unique,
   fun i hi => v.bounded i ((perm.map Prod.fst).mem_iff.mpr hi)⟩

private theorem edit (v : Valid a lim ((.branch i,old) :: rest)) (kids : List Addr) :
    Valid (write a (i,kids)) lim ((.branch i,kids) :: rest) := by
  have apart : Addr.branch i ∉ rest.map Prod.fst := (List.nodup_cons.mp v.unique).1
  refine ⟨?_, v.unique, v.bounded⟩
  intro r hr
  rcases List.mem_cons.mp hr with rfl | hr
  · simp [children, write]
  · have neq : r.1 ≠ .branch i := fun eq => apart (by rw [← eq]; exact List.mem_map_of_mem hr)
    have h := v.exactRows r (.tail _ hr)
    obtain ⟨id,cs⟩ := r
    cases id with
    | leaf => exact h
    | branch j =>
      have ne : j ≠ i := by intro eq; subst j; exact neq rfl
      simpa [children,write,ne] using h

private theorem allocate (v : Valid a lim rest) (kids : List Addr) :
    Valid (write a (lim,kids)) (lim+1) ((.branch lim,kids) :: rest) := by
  have absent : Addr.branch lim ∉ rest.map Prod.fst := fun h => Nat.lt_irrefl _ (v.bounded _ h)
  refine ⟨?_, List.nodup_cons.mpr ⟨absent, v.unique⟩, ?_⟩
  · intro r hr
    rcases List.mem_cons.mp hr with rfl | hr
    · simp [children,write]
    · have neq : r.1 ≠ .branch lim := fun eq => absent (by rw [← eq]; exact List.mem_map_of_mem hr)
      have h := v.exactRows r hr
      obtain ⟨id,cs⟩ := r
      cases id with
      | leaf => exact h
      | branch j =>
        have ne : j ≠ lim := by intro eq; subst j; exact neq rfl
        simpa [children,write,ne] using h
  · intro i hi
    simp only [List.map_cons,List.mem_cons,Addr.branch.injEq] at hi
    rcases hi with rfl | hi
    · omega
    · exact Nat.lt_succ_of_lt (v.bounded i hi)

private theorem frame_perm (fs : List Frame) (f : Frame) (l r : Tree) :
    (records (plug (f :: fs) l) ++ records r).Perm
      ((Addr.branch f.id,(f.before ++ l :: f.after).map root) ::
        ((context fs (.branch f.id)).1 ++ forestRecords (f.before ++ l :: r :: f.after) ++
          (context fs (.branch f.id)).2)) := by
  apply List.perm_iff_count.mpr
  intro key
  simp [plug, enclose, plug_records, records, root, forest_append, forestRecords,
    List.count_append, List.count_cons, Nat.add_comm, Nat.add_left_comm, Nat.add_assoc]

private theorem parent_valid (fs : List Frame) (l r : Tree) (fresh : Nat)
    (v : Valid a fresh (records (plug fs l) ++ records r)) :
    let result := grow fs l r fresh
    Valid (install a result.writes) result.limit (records result.tree) := by
  induction fs generalizing l r fresh a with
  | nil =>
    simpa [grow,plug,records,forestRecords, install] using
      allocate (by simpa [plug] using v : Valid a fresh (records l ++ records r)) [root l,root r]
  | cons f fs ih =>
    let cs := f.before ++ l :: r :: f.after

    have old := perm_valid (frame_perm fs f l r) v
    by_cases fits : cs.length ≤ capacity+1
    all_goals dsimp only [cs] at fits
    · have next := edit old (cs.map root)
      simp only [grow, fits, ↓reduceIte, install, List.foldl_cons,
        List.foldl_nil, plug_records, root, records]
      apply perm_valid _ next
      apply List.perm_iff_count.mpr
      intro key
      simp [cs, List.count_append, List.count_cons, Nat.add_comm, Nat.add_left_comm]
    · let before := cs.take leftFanout
      let after := cs.drop leftFanout
      let left := Tree.branch f.id before
      let right := Tree.branch fresh after
      have modified := edit old (before.map root)
      have added := allocate modified (after.map root)
      have parts : forestRecords before ++ forestRecords after = forestRecords cs := by
        rw [← forest_append, List.take_append_drop]
      have next : Valid (write (write a (f.id,before.map root)) (fresh,after.map root)) (fresh+1) (records (plug fs left) ++ records right) := by
        apply perm_valid _ added
        apply List.perm_iff_count.mpr
        intro key
        have eq := congrArg (List.count key) parts
        simp only [List.count_append] at eq
        simp [left,right,plug_records,records,root,
          List.count_append, List.count_cons]
        dsimp only [cs] at eq
        omega
      simp only [grow, fits, ↓reduceIte]
      exact
        ih left right (fresh+1) next

def leafIds (rs : List Record) := rs.filterMap fun r =>
  match r.1 with
  | .leaf i => some i
  | .branch _ => none

private theorem leaf_ids (t : Tree) : leaves t = leafIds (records t) := by
  simp [leaves, nodes, leafIds, List.filterMap_map, Function.comp_def]

theorem split_rep (a : Arena) (fs : List Frame) (leaf freshLeaf freshInternal : Nat)
    (old : Rep a (plug fs (.leaf leaf)))
    (allocated : ∀ i, Addr.branch i ∈ nodes (plug fs (.leaf leaf)) → i < freshInternal)
    (allocatedLeaves : ∀ i, Addr.leaf i ∈ nodes (plug fs (.leaf leaf)) → i < freshLeaf) :
    let result := grow fs (.leaf leaf) (.leaf freshLeaf) freshInternal
    Rep (install a result.writes) result.tree := by
  have outside : Addr.leaf freshLeaf ∉ nodes (plug fs (.leaf leaf)) :=
    fun h => Nat.lt_irrefl _ (allocatedLeaves _ h)
  have initial : Valid a freshInternal
        (records (plug fs (.leaf leaf)) ++ records (.leaf freshLeaf)) := by
    refine ⟨?_, ?_, ?_⟩
    · intro r hr
      rcases List.mem_append.mp hr with hr | hr
      · exact old.exactRows _ hr
      · simpa [records] using (singleton a freshLeaf).exactRows _ hr
    · rw [List.map_append]
      change (nodes (plug fs (.leaf leaf)) ++ [Addr.leaf freshLeaf]).Nodup
      simpa [List.nodup_append] using And.intro old.unique (fun x hx => fun eq : x = Addr.leaf freshLeaf => outside (eq ▸ hx))
    · intro i hi
      apply allocated
      simpa [records, List.map_append, nodes] using hi
  have final := parent_valid fs (.leaf leaf) (.leaf freshLeaf) freshInternal initial
  exact ⟨final.exactRows, final.unique⟩

private theorem leaf_append (xs ys : List Record) :
    leafIds (xs ++ ys) = leafIds xs ++ leafIds ys := by simp [leafIds]
private theorem leaf_branch (id : Nat) (kids : List Addr) (rs : List Record) :
    leafIds ((.branch id,kids) :: rs) = leafIds rs := by simp [leafIds]

theorem grow_leaves (fs : List Frame) (l r : Tree) (fresh : Nat) :
    leaves (grow fs l r fresh).tree =
      leafIds (context fs (root l)).1 ++ leaves l ++ leaves r ++ leafIds (context fs (root l)).2 := by
  induction fs generalizing l r fresh with
  | nil => simp [grow,context,leaf_ids,records,forestRecords,leafIds]
  | cons f fs ih =>
    let cs := f.before ++ l :: r :: f.after
    by_cases fits : (f.before ++ l :: r :: f.after).length ≤ capacity+1
    · simp only [grow, fits, ↓reduceIte, leaf_ids, plug_records, root, context, records,
        forest_append,forestRecords,leaf_append,leaf_branch,List.append_assoc]
      simp [leafIds]
    · simp only [grow, fits, ↓reduceIte, ih, root, context,leaf_ids,records,leaf_append,leaf_branch]
      have partition := congrArg (fun ts => leafIds (forestRecords ts)) (List.take_append_drop leftFanout cs)
      simp only [forest_append, leaf_append] at partition
      simp only [cs,forest_append,forestRecords,leaf_append] at partition
      simp [leafIds, ← List.append_assoc] at partition ⊢
      grind [List.append_assoc]

theorem split_leaves (fs : List Frame) (leaf freshLeaf freshInternal : Nat) :
    let before := leafIds (context fs (.leaf leaf)).1
    let after := leafIds (context fs (.leaf leaf)).2
    leaves (plug fs (.leaf leaf)) = before ++ leaf :: after ∧
    leaves (grow fs (.leaf leaf) (.leaf freshLeaf) freshInternal).tree =
      before ++ leaf :: freshLeaf :: after := by
  constructor
  · simp [leaf_ids,plug_records,root,records,leafIds]
  · rw [grow_leaves]; simp [root,leaf_ids,records,leafIds]

private theorem stop_members (fs : List Frame) (f : Frame) (l r : Tree) (x : Addr) :
    x ∈ nodes (plug fs (.branch f.id (f.before ++ l :: r :: f.after))) ↔
      x ∈ nodes (plug (f :: fs) l) ∨ x ∈ nodes r := by
  simp only [plug, enclose, nodes, plug_records, records, root, forest_append, forestRecords,
    List.map_append, List.map_cons, List.mem_cons, List.mem_append]
  grind

private theorem split_members (fs : List Frame) (f : Frame) (l r : Tree) (fresh : Nat) (x : Addr) :
    let cs := f.before ++ l :: r :: f.after
    (x ∈ nodes (plug fs (.branch f.id (cs.take leftFanout))) ∨
      x ∈ nodes (.branch fresh (cs.drop leftFanout))) ↔
      x ∈ nodes (plug (f :: fs) l) ∨ x ∈ nodes r ∨ x = .branch fresh := by
  let cs := f.before ++ l :: r :: f.after
  have partition := congrArg (fun ts => x ∈ (forestRecords ts).map Prod.fst)
    (List.take_append_drop leftFanout cs)
  simp only [forest_append, List.map_append, List.mem_append] at partition
  simp only [cs, forest_append, forestRecords, List.map_append, List.mem_append] at partition
  simp only [plug, enclose, nodes, plug_records, records, root, forest_append, forestRecords,
    List.map_append, List.map_cons, List.mem_cons, List.mem_append]
  grind

theorem allocation_limit (fs : List Frame) (l r : Tree) (fresh : Nat) :
    fresh ≤ (grow fs l r fresh).limit := by
  induction fs generalizing l r fresh with
  | nil => simp [grow]
  | cons f fs ih =>
    simp only [grow]
    split
    · exact Nat.le_refl _
    · exact Nat.le_trans (Nat.le_succ _) (ih _ _ _)

-- Retain every formerly reachable row and exactly the freshly allocated
-- internal ID interval. No old row is orphaned by promotion.
theorem owned_addresses (fs : List Frame) (l r : Tree) (fresh : Nat) (x : Addr) :
    let out := grow fs l r fresh
    x ∈ nodes out.tree ↔ x ∈ nodes (plug fs l) ∨ x ∈ nodes r ∨
      ∃ i, x = .branch i ∧ fresh ≤ i ∧ i < out.limit := by
  induction fs generalizing l r fresh with
  | nil =>
    simp only [grow,plug,nodes,records,forestRecords,List.map_cons,List.map_append,
      List.map_nil,List.append_nil,List.mem_cons,List.mem_append]
    grind
  | cons f fs ih =>
    simp only [grow]
    split
    · rw [stop_members]
      grind
    · dsimp only at ih
      rw [ih]
      have ready := split_members fs f l r fresh x
      have lim := allocation_limit fs (.branch f.id ((f.before ++ l :: r :: f.after).take leftFanout))
        (.branch fresh ((f.before ++ l :: r :: f.after).drop leftFanout)) (fresh+1)
      dsimp only at ready
      rw [← or_assoc, ready, or_assoc, or_assoc]
      apply or_congr_right
      apply or_congr_right
      constructor
      · rintro (eq | ⟨i,eq,lo,hi⟩)
        · exact ⟨fresh,eq,Nat.le_refl _,lim⟩
        · exact ⟨i,eq,by omega,hi⟩
      · rintro ⟨i,eq,lo,hi⟩
        by_cases same : i = fresh
        · exact Or.inl (same ▸ eq)
        · exact Or.inr ⟨i,eq,by omega,hi⟩

theorem off_path (fs : List Frame) (l r : Tree) (fresh i : Nat)
    (old : i < fresh) (off : ∀ f ∈ fs, i ≠ f.id) :
    install a (grow fs l r fresh).writes i = a i := by
  induction fs generalizing l r fresh a with
  | nil => simp [grow,install,write,Nat.ne_of_lt old]
  | cons f fs ih =>
    have different := off f (by simp)
    have others : ∀ g ∈ fs, i ≠ g.id := fun g hg => off g (by simp [hg])
    simp only [grow]
    split
    · simp [install,write,different]
    · change install (write (write a _) _) (grow fs _ _ (fresh+1)).writes i = _
      rw [ih _ _ _ (by omega) others]
      simp [write,Nat.ne_of_lt old,different]

-- All reads in an unvisited subtree still resolve to precisely the
-- original child lists, including their order and row addresses.
theorem subtree_frame (fs : List Frame) (l r t : Tree) (fresh : Nat) (rep : Rep a t)
    (allocated : ∀ i, Addr.branch i ∈ nodes t → i < fresh)
    (off : ∀ i, Addr.branch i ∈ nodes t → ∀ f ∈ fs, i ≠ f.id) :
    Rep (install a (grow fs l r fresh).writes) t := by
  refine ⟨?_, rep.unique⟩
  rintro ⟨addr,kids⟩ member
  have exactRow := rep.exactRows _ member
  cases addr with
  | leaf => exact exactRow
  | branch i =>
    have owned : Addr.branch i ∈ nodes t := List.mem_map_of_mem member
    change install a (grow fs l r fresh).writes i = kids
    rw [off_path fs l r fresh i (allocated i owned) (off i owned)]
    exact exactRow

inductive Reach (a : Arena) : Addr → Addr → Prop where
  | here : Reach a x x
  | step : y ∈ children a x → Reach a y z → Reach a x z

private theorem child_records (t : Tree) (cs : List Tree) (member : t ∈ cs) :
    (records t).Sublist (forestRecords cs) := by
  induction cs with
  | nil => simp at member
  | cons c cs ih =>
    rcases List.mem_cons.mp member with rfl | h
    · exact List.sublist_append_left ..
    · exact List.sublist_append_of_sublist_right (ih h)

private theorem child_rep (rep : Rep a (.branch i cs)) (mem : t ∈ cs) : Rep a t := by
  have sub : (records t).Sublist (records (.branch i cs)) :=
    (child_records t cs mem).cons _
  exact ⟨fun r hr => rep.exactRows r (sub.subset hr), (sub.map Prod.fst).nodup rep.unique⟩

private theorem children_exact (rep : Rep a (.branch i cs)) :
    children a (.branch i) = cs.map root :=
  rep.exactRows (.branch i,cs.map root) (by simp [records])

private theorem branch_nodes (i : Nat) (cs : List Tree) (x : Addr) :
    x ∈ nodes (.branch i cs) ↔ x = .branch i ∨ ∃ c ∈ cs, x ∈ nodes c := by
  simp only [nodes,records,List.map_cons,List.mem_cons,forest_flat,List.map_flatMap,
    List.mem_flatMap]

theorem reached_iff_owned (t : Tree) (rep : Rep a t) (x : Addr) :
    Reach a (root t) x ↔ x ∈ nodes t := by
  cases t with
  | leaf i =>
    constructor
    · intro h
      cases h with
      | here => exact root_mem _
      | step edge _ => simp [root,children] at edge
    · intro h
      have eq : x = .leaf i := by simpa [nodes,records] using h
      subst x; exact .here
  | branch i cs =>
    have nested (c : Tree) (hc : c ∈ cs) (z : Addr) : Reach a (root c) z ↔ z ∈ nodes c :=
      reached_iff_owned c (child_rep rep hc) z
    rw [branch_nodes]
    constructor
    · intro h
      cases h with
      | here => exact Or.inl rfl
      | step edge tail =>
        rw [show root (.branch i cs) = .branch i from rfl, children_exact rep] at edge
        obtain ⟨c,hc,rfl⟩ := List.mem_map.mp edge
        exact Or.inr ⟨c,hc,(nested c hc x).mp tail⟩
    · rintro (rfl | ⟨c,hc,hx⟩)
      · exact .here
      · refine .step ?_ ((nested c hc x).mpr hx)
        rw [show root (.branch i cs) = .branch i from rfl, children_exact rep]
        exact List.mem_map_of_mem hc
termination_by sizeOf t
decreasing_by all_goals have := List.sizeOf_lt_of_mem hc; simp_all +zetaDelta; omega

theorem no_owned_cycle (t : Tree) (rep : Rep a t) (x : Addr) (owned : x ∈ nodes t)
    (y : Addr) (edge : y ∈ children a x) : ¬Reach a y x := by
  cases t with
  | leaf i =>
    have eq : x = .leaf i := by simpa [nodes,records] using owned
    simp [eq,children] at edge
  | branch i cs =>
    rcases (branch_nodes i cs x).mp owned with rfl | ⟨c,hc,hx⟩
    · rw [children_exact rep] at edge
      obtain ⟨c,hc,rfl⟩ := List.mem_map.mp edge
      intro back
      have inChild := (reached_iff_owned c (child_rep rep hc) _).mp back
      have apart := (List.nodup_cons.mp rep.unique).1
      exact apart (((child_records c cs hc).map Prod.fst).subset inChild)
    · exact no_owned_cycle c (child_rep rep hc) x hx y edge
termination_by sizeOf t
decreasing_by have := List.sizeOf_lt_of_mem hc; simp_all +zetaDelta; omega

end Vesper.BTreeArenaReach
