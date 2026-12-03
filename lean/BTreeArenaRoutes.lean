import BTreeRouting
import BTreeArenaReach
import BTreeArenaLookup

namespace Vesper.BTreeArenaRoutes

open BTreeArenaReach (Tree)
open BTreePropagation (Carry)

variable {K : Type}

noncomputable def entries (row : Nat → List (K × Nat)) (t : Tree) :=
  (BTreeArenaReach.leaves t).flatMap row

structure KeyFrame (K : Type) where
  id : Nat
  before : List (Tree × K)
  after : List (K × Tree)

def KeyFrame.physical (f : KeyFrame K) : BTreeArenaReach.Frame :=
  ⟨f.id, f.before.map Prod.fst, f.after.map Prod.snd⟩

noncomputable def KeyFrame.logical (row : Nat → List (K × Nat)) (f : KeyFrame K) :
    BTreePropagation.Frame K (K × Nat) :=
  ⟨f.before.map (fun (t,k) => (entries row t,k)), f.after.map (fun (k,t) => (k,entries row t))⟩

-- One actual internal-node write, retaining its address, separators and
-- children. A physical child pointer is the root address of that child.
structure NodeRow (K : Type) where
  id : Nat
  first : Tree
  edges : List (K × Tree)

def NodeRow.kids (w : NodeRow K) := w.first :: w.edges.map Prod.snd
def NodeRow.seps (w : NodeRow K) := w.edges.map Prod.fst
def NodeRow.physical (w : NodeRow K) := (w.id,w.kids.map BTreeArenaReach.root)
noncomputable def NodeRow.logical (row : Nat → List (K × Nat)) (w : NodeRow K) : BTreeRouting.Row K Nat :=
  (entries row w.first,w.edges.map fun (k,t) => (k,entries row t))

noncomputable def prefixRow (id : Nat) : List (Tree × K) → Tree → List (K × Tree) → NodeRow K
  | [], first, edges => ⟨id,first,edges⟩
  | (t,k)::ts, first, edges =>
    let r := prefixRow id ts first edges
    ⟨id,t,(k,r.first)::r.edges⟩

theorem prefix_id (id : Nat) (xs : List (Tree × K)) (t : Tree) (es : List (K × Tree)) :
    (prefixRow id xs t es).id = id := by cases xs <;> rfl

theorem prefix_kids (id : Nat) (xs : List (Tree × K)) (t : Tree) (es : List (K × Tree)) :
    (prefixRow id xs t es).kids = xs.map Prod.fst ++ t :: es.map Prod.snd := by
  induction xs with
  | nil => rfl
  | cons p xs ih => obtain ⟨c,k⟩ := p; simpa [prefixRow,NodeRow.kids] using congrArg (List.cons c) ih

theorem prefix_logical (row : Nat → List (K × Nat)) (id : Nat) (xs : List (Tree × K))
    (t : Tree) (es : List (K × Tree)) :
    (prefixRow id xs t es).logical row = BTreePropagation.prepend
      (xs.map fun (c,k) => (entries row c,k)) (entries row t)
      (es.map fun (k,c) => (k,entries row c)) := by
  induction xs with
  | nil => rfl
  | cons p xs ih =>
    obtain ⟨c,k⟩ := p
    simp [NodeRow.logical,prefixRow,BTreePropagation.prepend,← ih]

noncomputable def build (f : KeyFrame K) (l r : Tree) (sep : K) :=
  prefixRow f.id f.before l ((sep,r) :: f.after)

-- Recursion follows the actual separator and pointer split. The promoted
-- separator starts the right half's range but is absent from both rows.
noncomputable def edits : List (KeyFrame K) → Tree → K → Tree → Nat → List (NodeRow K)
  | [], l, k, r, fresh => [⟨fresh,l,[(k,r)]⟩]
  | f::fs, l,k,r,fresh =>
    let w := build f l r k
    if w.edges.length ≤ BTreePropagation.rowCapacity then [w]
    else match w.edges.drop BTreePropagation.splitPivot with
      | [] => []
      | (sep,right)::tail =>
        let a : NodeRow K := ⟨f.id,w.first,w.edges.take BTreePropagation.splitPivot⟩
        let b : NodeRow K := ⟨fresh,right,tail⟩
        a :: b :: edits fs (.branch f.id a.kids) sep (.branch fresh b.kids) (fresh+1)

private theorem branch_entries (row : Nat → List (K × Nat)) (id : Nat) (cs : List Tree) :
    entries row (.branch id cs) = cs.flatMap (entries row) := by
  simp [entries,BTreeArenaReach.leaves,BTreeArenaReach.nodes,BTreeArenaReach.records,
    BTreeArenaReach.forest_flat,List.map_flatMap,List.filterMap_flatMap,List.flatMap_assoc,
    Function.comp_def]
  apply congrArg (fun g => cs.flatMap g)
  funext t
  simp [entries,BTreeArenaReach.leaves,BTreeArenaReach.nodes,List.filterMap_map,Function.comp_def]

theorem logical_edits (row : Nat → List (K × Nat)) (fs : List (KeyFrame K))
    (l r : Tree) (key : K) (fresh : Nat) :
    (edits fs l key r fresh).map (NodeRow.logical row) =
      BTreeRouting.writtenRows (fs.map (KeyFrame.logical row)) ⟨entries row l,key,entries row r⟩ := by
  induction fs generalizing l r key fresh with
  | nil => rfl
  | cons f fs ih =>
    let w := build f l r key
    have shape : BTreePropagation.assembled (f.logical row) ⟨entries row l,key,entries row r⟩ =
        w.logical row := by
      exact (prefix_logical row f.id f.before l ((key,r)::f.after)).symm
    simp only [edits,List.map_cons,BTreeRouting.writtenRows,shape]
    rw [show build f l r key = w from rfl]
    simp only [NodeRow.logical,List.length_map]
    by_cases fits : w.edges.length ≤ BTreePropagation.rowCapacity
    · simp [fits,NodeRow.logical]
    · cases cut : w.edges.drop BTreePropagation.splitPivot with
      | nil => simp [fits,← List.map_drop,cut]
      | cons e tail =>
        obtain ⟨sep,next⟩ := e
        simp [fits, ← List.map_drop, cut, NodeRow.logical, ih, NodeRow.kids,branch_entries,
          BTreePropagation.visits,BTreeComposition.leafOnly,← List.map_take,
          List.flatMap_map]

theorem physical_edits (fs : List (KeyFrame K)) (l r : Tree) (key : K) (fresh : Nat) :
    (edits fs l key r fresh).map NodeRow.physical =
      (BTreeArenaReach.grow (fs.map KeyFrame.physical) l r fresh).writes := by
  induction fs generalizing l r key fresh with
  | nil => rfl
  | cons f fs ih =>
    let w := build f l r key
    have kids : w.kids = f.before.map Prod.fst ++ l :: r :: f.after.map Prod.snd :=
      prefix_kids f.id f.before l ((key,r)::f.after)
    have id : w.id = f.id := prefix_id _ _ _ _
    have num : w.kids.length = w.edges.length + 1 := by simp [NodeRow.kids]
    simp only [edits,List.map_cons,BTreeArenaReach.grow,KeyFrame.physical,← kids]
    rw [show build f l r key = w from rfl]
    by_cases fits : w.edges.length ≤ BTreePropagation.rowCapacity
    · have fits' : w.kids.length ≤ BTreeArenaReach.capacity + 1 := by simpa [num,BTreeArenaReach.capacity,BTreePropagation.rowCapacity] using fits
      simp [fits,fits',NodeRow.physical,id]
    · have full : ¬ w.kids.length ≤ BTreeArenaReach.capacity + 1 := by simpa [num,BTreeArenaReach.capacity,BTreePropagation.rowCapacity] using fits
      simp only [ite_eq_right full, ite_eq_right fits]
      cases cut : w.edges.drop BTreePropagation.splitPivot with
      | nil =>
        have short := List.drop_eq_nil_iff.mp cut
        simp [BTreePropagation.rowCapacity,BTreePropagation.splitPivot] at *; omega
      | cons e tail =>
        obtain ⟨sep,next⟩ := e
        have left : w.kids.take BTreeArenaReach.leftFanout =
            w.first :: (w.edges.take BTreePropagation.splitPivot).map Prod.snd := by
          simp [NodeRow.kids,BTreeArenaReach.leftFanout,BTreePropagation.splitPivot,List.map_take]
        have right : w.kids.drop BTreeArenaReach.leftFanout = next :: tail.map Prod.snd := by
          simpa [NodeRow.kids,BTreeArenaReach.leftFanout,BTreePropagation.splitPivot,List.map_drop] using
            congrArg (List.map Prod.snd) cut
        rw [left,right]
        simp [ih,NodeRow.physical,NodeRow.kids]

variable (cmp : K → K → Ordering)

theorem addressed_routes (laws : BTreeDescent.Laws cmp) (row : Nat → List (K × Nat))
    (fs : List (KeyFrame K)) (l r : Tree) (key : K) (fresh : Nat)
    (path : BTreeRouting.Path cmp lo hi (fs.map (KeyFrame.logical row)))
    (child : BTreeRouting.Whole cmp lo hi ⟨entries row l,key,entries row r⟩)
    (w : NodeRow K) (mem : w ∈ edits fs l key r fresh) :
    BTreeRouting.Routed cmp none none (entries row w.first) (w.logical row).2 := by
  apply BTreeRouting.routed_writes cmp laws path _ child (w.logical row)
  rw [← logical_edits row fs l r key fresh]
  exact List.mem_map_of_mem mem

-- Turn the addressed write into the actual lookup predicate: separator
-- count, separator order, routing at every occupied child and child height.
theorem node_layout (laws : BTreeDescent.Laws cmp) (row : Nat → List (K × Nat))
    (seps : Nat → List K) (w : NodeRow K) {h}
    (read : seps w.id = w.seps)
    (routed : BTreeRouting.Routed cmp hi lo (entries row w.first) (w.logical row).2)
    (sub : ∀ t ∈ w.kids, BTreeArenaLookup.Layout cmp seps row h t) :
    BTreeArenaLookup.Layout cmp seps row (h+1) (.branch w.id w.kids) := by
  apply BTreeArenaLookup.Layout.branch
  · simp [read,NodeRow.kids,NodeRow.seps]
  · simpa [read,NodeRow.seps,NodeRow.logical,List.map_map,Function.comp_def] using
      BTreeRouting.separators_ordered cmp laws routed
  · intro i ht e member
    have kids : (entries row w.first :: (w.logical row).2.map Prod.snd) =
        w.kids.map (entries row) := by
      simp [NodeRow.logical,NodeRow.kids,List.map_map,Function.comp_def]
    have inside : i < (entries row w.first :: (w.logical row).2.map Prod.snd).length :=
      by simpa [kids] using ht
    have hit : e ∈ (entries row w.first :: (w.logical row).2.map Prod.snd)[i] := by
      simp only [kids,List.getElem_map]; exact member
    simpa [read,NodeRow.seps,NodeRow.logical,List.map_map,Function.comp_def] using
      BTreeRouting.routed_child cmp laws routed i inside e hit
  · exact fun i bound => sub _ (List.getElem_mem bound)

def KeyFrame.seps (f : KeyFrame K) := f.before.map Prod.snd ++ f.after.map Prod.fst

theorem prefix_seps (id : Nat) (xs : List (Tree × K)) (t : Tree) (es : List (K × Tree)) :
    (prefixRow id xs t es).seps = xs.map Prod.snd ++ es.map Prod.fst := by
  induction xs with
  | nil => rfl
  | cons p xs ih => obtain ⟨c,k⟩ := p; simpa [prefixRow,NodeRow.seps] using congrArg (List.cons k) ih

theorem node_bounds (laws : BTreeDescent.Laws cmp) (row : Nat → List (K × Nat))
    (w : NodeRow K) (route : BTreeRouting.Routed cmp hi lo (entries row w.first) (w.logical row).2) :
    BTreeRouting.Within cmp lo hi (entries row (.branch w.id w.kids)) := by
  simpa [branch_entries,NodeRow.kids,NodeRow.logical,BTreePropagation.visits,
    BTreeComposition.leafOnly,List.flatMap_map] using BTreeRouting.flatten_bounds cmp laws route

-- Each path frame supplies only unmodified sibling subtrees, the stored
-- separators around its selected slot, and the child's entry height.
inductive Siblings (seps : Nat → List K) (row : Nat → List (K × Nat)) :
    Nat → List (KeyFrame K) → Prop
  | root : Siblings seps row h []
  | parent : (∀ t ∈ f.before.map Prod.fst ++ f.after.map Prod.snd,
        BTreeArenaLookup.Layout cmp seps row h t) →
      Siblings seps row (h+1) fs → Siblings seps row h (f :: fs)

theorem plug_layout (laws : BTreeDescent.Laws cmp) (row : Nat → List (K × Nat))
    (seps : Nat → List K) (fs : List (KeyFrame K)) {t h}
    (path : BTreeRouting.Path cmp lo hi (fs.map (KeyFrame.logical row)))
    (old : ∀ f ∈ fs, seps f.id = f.seps)
    (siblings : Siblings cmp seps row h fs)
    (layout : BTreeArenaLookup.Layout cmp seps row h t)
    (bounds : BTreeRouting.Within cmp lo hi (entries row t)) :
    BTreeArenaLookup.Layout cmp seps row (h+fs.length)
      (BTreeArenaReach.plug (fs.map KeyFrame.physical) t) := by
  induction fs generalizing lo hi t h with
  | nil => exact layout
  | cons f fs ih =>
    cases path with
    | parent ctx rest =>
      cases siblings with
      | parent sides anc =>
        let w := prefixRow f.id f.before t f.after
        have id : w.id = f.id := prefix_id _ _ _ _
        have kids : w.kids = f.before.map Prod.fst ++ t :: f.after.map Prod.snd :=
          prefix_kids _ _ _ _
        have eq : w.logical row = _ := prefix_logical row f.id f.before t f.after
        have route := BTreeRouting.prepend_routed cmp ctx.leading
          (BTreeRouting.replace_first cmp ctx.suffix bounds)
        change BTreeRouting.Routed cmp _ _ _ _ at route
        rw [show BTreePropagation.prepend (KeyFrame.logical row f).before (entries row t)
            (KeyFrame.logical row f).after = w.logical row from eq.symm] at route
        have nested := node_layout cmp laws row seps w (by rw [id,old f (.head _),prefix_seps]; rfl)
          route (by
            intro c hc
            rw [kids] at hc
            rcases List.mem_append.mp hc with left | tail
            · exact sides c (List.mem_append_left _ left)
            · rcases List.mem_cons.mp tail with rfl | right
              · exact layout
              · exact sides c (List.mem_append_right _ right))
        have deeper := ih rest (fun g hg => old g (.tail _ hg)) anc nested (node_bounds cmp laws row w route)
        simpa [BTreeArenaReach.plug,BTreeArenaReach.enclose,KeyFrame.physical,kids,id,
          Nat.add_assoc,Nat.add_comm,Nat.add_left_comm] using deeper

noncomputable def raised : List (KeyFrame K) → Nat
  | [] => 1
  | f :: fs => if f.before.length + f.after.length + 1 ≤ BTreePropagation.rowCapacity then 0 else raised fs

theorem grow_layout (laws : BTreeDescent.Laws cmp) (row : Nat → List (K × Nat))
    (seps : Nat → List K) (fs : List (KeyFrame K)) (l r : Tree) (key : K) (fresh : Nat) {h}
    (path : BTreeRouting.Path cmp lo hi (fs.map (KeyFrame.logical row)))
    (bounds : BTreeRouting.Whole cmp lo hi ⟨entries row l,key,entries row r⟩)
    (unique : (fs.map KeyFrame.id).Nodup) (allocated : ∀ f ∈ fs, f.id < fresh)
    (read : ∀ w ∈ edits fs l key r fresh, seps w.id = w.seps)
    (unchanged : ∀ f ∈ fs, (∀ w ∈ edits fs l key r fresh, w.id ≠ f.id) → seps f.id = f.seps)
    (siblings : Siblings cmp seps row h fs)
    (left : BTreeArenaLookup.Layout cmp seps row h l) (right : BTreeArenaLookup.Layout cmp seps row h r) :
    BTreeArenaLookup.Layout cmp seps row (h + fs.length + raised fs)
      (BTreeArenaReach.grow (fs.map KeyFrame.physical) l r fresh).tree := by
  induction fs generalizing h lo hi l r key fresh with
  | nil =>
    cases path with
    | root =>
      let w : NodeRow K := ⟨fresh,l,[(key,r)]⟩
      have mem : w ∈ edits [] l key r fresh := by simp [edits,w]
      apply node_layout cmp laws row seps w (read w mem)
        (addressed_routes cmp laws row [] l r key fresh .root bounds w mem)
      intro t ht
      simp [w,NodeRow.kids] at ht
      rcases ht with rfl|rfl <;> assumption
  | cons f fs ih =>
    cases path with
    | @parent low high focus _ _ cx anc =>
      cases siblings with
      | parent sides siblings =>
        let w := build f l r key
        have kids : w.kids = f.before.map Prod.fst ++ l :: r :: f.after.map Prod.snd :=
          prefix_kids f.id f.before l ((key,r)::f.after)
        have id : w.id = f.id := prefix_id _ _ _ _
        have size : w.edges.length = f.before.length + f.after.length + 1 := by
          have eq := congrArg List.length kids
          simp [NodeRow.kids] at eq; omega
        have shape : w.logical row = BTreePropagation.assembled (f.logical row) ⟨entries row l,key,entries row r⟩ :=
          prefix_logical row f.id f.before l ((key,r)::f.after)
        have route := BTreeRouting.insert_parent_routed cmp laws (f.logical row) _ cx bounds
        rw [←shape] at route
        have sub : ∀ t ∈ w.kids, BTreeArenaLookup.Layout cmp seps row h t := by
          intro t ht
          rw [kids] at ht
          simp only [List.mem_append,List.mem_cons] at ht
          rcases ht with before | rfl | rfl | after
          · exact sides _ (List.mem_append_left _ before)
          · exact left
          · exact right
          · exact sides _ (List.mem_append_right _ after)
        have nuniq := List.nodup_cons.mp (show (f.id :: fs.map KeyFrame.id).Nodup from unique)
        have apart : ∀ g ∈ fs, f.id ≠ g.id := fun g hg eq =>
          nuniq.1 (eq ▸ List.mem_map_of_mem hg)
        have room : ∀ g ∈ fs, g.id < fresh := fun g hg => allocated g (.tail _ hg)
        have num : w.kids.length = w.edges.length+1 := by simp [NodeRow.kids]
        by_cases fits : w.edges.length ≤ BTreePropagation.rowCapacity
        · have writes : edits (f::fs) l key r fresh = [w] := by
            simp only [edits]; exact ite_eq_left fits
          have wread := read w (writes ▸ List.mem_singleton_self _)
          have old : ∀ g ∈ fs, seps g.id = g.seps := by
            intro g hg
            apply unchanged g (.tail _ hg)
            rw [writes]
            simpa [id] using apart g hg
          have layout := plug_layout cmp laws row seps fs anc old siblings
            (node_layout cmp laws row seps w wread route sub) (node_bounds cmp laws row w route)
          have bound : w.kids.length ≤ BTreeArenaReach.capacity + 1 := by
            simpa [num,BTreeArenaReach.capacity,BTreePropagation.rowCapacity] using fits
          have stays : raised (f::fs) = 0 := by simp [raised,←size,fits]
          simpa [BTreeArenaReach.grow,KeyFrame.physical,←kids,bound,stays,id,
            Nat.add_assoc,Nat.add_left_comm,Nat.add_comm] using layout
        · cases cut : w.edges.drop BTreePropagation.splitPivot with
          | nil =>
            have short := List.drop_eq_nil_iff.mp cut
            simp [BTreePropagation.rowCapacity,BTreePropagation.splitPivot] at *; omega
          | cons e tail =>
            obtain ⟨up,next⟩ := e
            let a : NodeRow K := ⟨f.id,w.first,w.edges.take BTreePropagation.splitPivot⟩
            let b : NodeRow K := ⟨fresh,next,tail⟩
            let l' := Tree.branch f.id a.kids
            let r' := Tree.branch fresh b.kids
            have lk : w.kids.take BTreeArenaReach.leftFanout = a.kids := by
              simp [a,NodeRow.kids,BTreeArenaReach.leftFanout,BTreePropagation.splitPivot,List.map_take]
            have rk : w.kids.drop BTreeArenaReach.leftFanout = b.kids := by
              simpa [b,NodeRow.kids,BTreeArenaReach.leftFanout,BTreePropagation.splitPivot,List.map_drop] using
                congrArg (List.map Prod.snd) cut
            have split : edits (f::fs) l key r fresh = a :: b :: edits fs l' up r' (fresh+1) := by
              simp only [edits,show build f l r key = w from rfl,ite_eq_right fits,cut]; rfl
            have scut : (w.logical row).2.drop BTreePropagation.splitPivot =
                (up,entries row next)::tail.map (fun (k,t) => (k,entries row t)) := by
              simp [NodeRow.logical,←List.map_drop,cut]
            obtain ⟨lr,fence,rr⟩ := BTreeRouting.split_parent_routed cmp laws route scut
            have lr' : BTreeRouting.Routed cmp (some up) low (entries row a.first) (a.logical row).2 := by
              simpa [a,NodeRow.logical,List.map_take] using lr
            have aLayout := node_layout cmp laws row seps a (read a (split ▸ .head _))
              lr' (fun t ht => sub t (List.mem_of_mem_take (lk ▸ ht)))
            have bLayout := node_layout cmp laws row seps b (read b (split ▸ .tail _ (.head _)))
              rr (fun t ht => sub t (List.mem_of_mem_drop (rk ▸ ht)))
            have bound' : BTreeRouting.Whole cmp low high ⟨entries row l',up,entries row r'⟩ :=
              ⟨node_bounds cmp laws row a lr',node_bounds cmp laws row b rr,fence⟩
            have old' : ∀ g ∈ fs, (∀ v ∈ edits fs l' up r' (fresh+1), v.id ≠ g.id) →
                seps g.id = g.seps := by
              intro g hg away
              apply unchanged g (.tail _ hg)
              intro v hv
              rw [split] at hv
              rcases List.mem_cons.mp hv with rfl | hv
              · exact apart _ hg
              · rcases List.mem_cons.mp hv with rfl | hv
                · exact (Nat.ne_of_lt (room g hg)).symm
                · exact away v hv
            have nested := ih l' r' up (fresh+1) anc bound' nuniq.2
              (fun g hg => Nat.lt_succ_of_lt (room g hg))
              (fun v hv => read v (split ▸ .tail _ (.tail _ hv))) old' siblings aLayout bLayout
            have full : ¬ w.kids.length ≤ BTreeArenaReach.capacity+1 := by
              simpa [num,BTreeArenaReach.capacity,BTreePropagation.rowCapacity] using fits
            have continues : raised (f::fs) = raised fs := by simp [raised,←size,fits]
            simpa [BTreeArenaReach.grow,KeyFrame.physical,←kids,full,lk,rk,l',r',continues,
              Nat.add_assoc,Nat.add_left_comm,Nat.add_comm] using nested

def install (old : Nat → List K) (ws : List (NodeRow K)) : Nat → List K :=
  ws.foldl (fun a w i => if i = w.id then w.seps else a i) old

theorem install_away (ws : List (NodeRow K)) (old : Nat → List K) (i : Nat)
    (off : ∀ w ∈ ws, w.id ≠ i) : install old ws i = old i := by
  induction ws generalizing old with
  | nil => rfl
  | cons w ws ih =>
    unfold install
    rw [List.foldl_cons]
    change install _ ws i = _
    rw [ih _ (fun v hv => off v (.tail _ hv))]
    simp [(off w (.head _)).symm]

theorem install_read (ws : List (NodeRow K)) (old : Nat → List K)
    (unique : (ws.map NodeRow.id).Nodup) (w : NodeRow K) (mem : w ∈ ws) :
    install old ws w.id = w.seps := by
  induction ws generalizing old with
  | nil => contradiction
  | cons v vs ih =>
    obtain ⟨absent,tail⟩ := List.nodup_cons.mp unique
    change install _ vs w.id = _
    rcases List.mem_cons.mp mem with rfl | rest
    · rw [install_away vs _ w.id (fun t ht eq => absent (eq ▸ List.mem_map_of_mem ht))]
      simp
    · exact ih _ tail rest

theorem edit_addresses (fs : List (KeyFrame K)) (l r : Tree) (k : K) (fresh : Nat)
    (v : NodeRow K) (mem : v ∈ edits fs l k r fresh) :
    v.id ∈ fs.map KeyFrame.id ∨ fresh ≤ v.id := by
  induction fs generalizing l r k fresh with
  | nil => simp [edits] at mem; subst v; simp
  | cons f fs ih =>
    simp only [edits] at mem
    split at mem
    · simp only [List.mem_singleton] at mem
      subst v
      exact Or.inl (by simp [build,prefix_id])
    · split at mem
      · contradiction
      · rcases List.mem_cons.mp mem with rfl | mem
        · exact Or.inl (.head _)
        · rcases List.mem_cons.mp mem with rfl | mem
          · exact Or.inr (Nat.le_refl _)
          · rcases ih _ _ _ _ mem with old | newer
            · exact Or.inl (.tail _ old)
            · exact Or.inr (by omega)

theorem edits_unique (fs : List (KeyFrame K)) (l r : Tree) (k : K) (fresh : Nat)
    (unique : (fs.map KeyFrame.id).Nodup) (allocated : ∀ f ∈ fs, f.id < fresh) :
    ((edits fs l k r fresh).map NodeRow.id).Nodup := by
  induction fs generalizing l r k fresh with
  | nil => simp [edits]
  | cons f fs ih =>
    obtain ⟨off,un⟩ := List.nodup_cons.mp unique
    have old := allocated f (.head _)
    have rest := fun g hg => allocated g (.tail _ hg)
    simp only [edits]
    split
    · simp
    · split
      · simp
      · rename_i key child tail _
        simp only [List.map_cons,List.nodup_cons,List.mem_cons,not_or]
        have away (l' r' : Tree) (k' : K) (i : Nat) (below : i ≤ fresh)
            (absent : i ∉ fs.map KeyFrame.id) :
            i ∉ (edits fs l' k' r' (fresh+1)).map NodeRow.id := by
          rintro mem
          obtain ⟨v,hv,eq⟩ := List.mem_map.mp mem
          rcases edit_addresses fs _ _ _ _ v hv with h | h
          · exact absent (eq ▸ h)
          · omega
        have noFresh : fresh ∉ fs.map KeyFrame.id := by
          intro mem
          obtain ⟨g, hg, eq⟩ := List.mem_map.mp mem
          have lt := rest g hg; omega
        exact ⟨⟨Nat.ne_of_lt old, away _ _ _ _ (Nat.le_of_lt old) off⟩, away _ _ _ _ (Nat.le_refl _) noFresh,
          ih _ _ _ _ un (fun g hg => Nat.lt_succ_of_lt (rest g hg))⟩

theorem child_nodes (id : Nat) (cs : List Tree) {t : Tree} (mem : t ∈ cs)
    {n : BTreeArenaReach.Addr} (h : n ∈ BTreeArenaReach.nodes t) :
    n ∈ BTreeArenaReach.nodes (.branch id cs) := by
  obtain ⟨x,hx,rfl⟩ := List.mem_map.mp h
  apply List.mem_map_of_mem
  rw [BTreeArenaReach.records]
  exact .tail _ (BTreeArenaReach.forest_flat cs ▸ List.mem_flatMap.mpr ⟨t,mem,hx⟩)

theorem layout_frame {old new : Nat → List K} {pre post : Nat → List (K × Nat)} {h t}
    (layout : BTreeArenaLookup.Layout cmp old pre h t)
    (keyFrame : ∀ i, .branch i ∈ BTreeArenaReach.nodes t → new i = old i)
    (leafFrame : ∀ i, .leaf i ∈ BTreeArenaReach.nodes t → post i = pre i) :
    BTreeArenaLookup.Layout cmp new post h t := by
  induction layout with
  | leaf => exact .leaf
  | @branch cs id h arity order ranges _ ih =>
    have read := keyFrame id (BTreeArenaReach.root_mem (.branch id cs))
    refine .branch (by simpa [read] using arity) (by simpa [read] using order) ?_ ?_
    · intro j hj e he
      have same : BTreeArenaLookup.entries post cs[j] = BTreeArenaLookup.entries pre cs[j] := by
        have congr {xs : List Nat} (eq : ∀ x ∈ xs, post x = pre x) : xs.flatMap post = xs.flatMap pre := by
          induction xs with
          | nil => rfl
          | cons x xs ih => simp [eq x (.head _),ih (fun y hy => eq y (.tail _ hy))]
        apply congr
        intro i hi
        have leaf : BTreeArenaReach.Addr.leaf i ∈ BTreeArenaReach.nodes cs[j] := by
          obtain ⟨addr,had,eq⟩ := List.mem_filterMap.mp hi
          cases addr <;> simp_all
        exact leafFrame i (child_nodes id cs (List.getElem_mem hj) leaf)
      rw [same] at he
      simpa [read] using ranges j hj e he
    · intro j hj
      exact ih j hj (fun i hi => keyFrame i (child_nodes id cs (List.getElem_mem hj) hi))
        (fun i hi => leafFrame i (child_nodes id cs (List.getElem_mem hj) hi))

def siblingTrees (fs : List (KeyFrame K)) :=
  fs.flatMap fun f => f.before.map Prod.fst ++ f.after.map Prod.snd

theorem siblings_frame {old new : Nat → List K} {pre post : Nat → List (K × Nat)} {h fs}
    (input : Siblings cmp old pre h fs)
    (keys : ∀ t ∈ siblingTrees fs, ∀ i, .branch i ∈ BTreeArenaReach.nodes t → new i = old i)
    (rows : ∀ t ∈ siblingTrees fs, ∀ i, .leaf i ∈ BTreeArenaReach.nodes t → post i = pre i) :
    Siblings cmp new post h fs := by
  induction input with
  | root => exact .root
  | parent local_ _ ih =>
    apply Siblings.parent
    · intro t mem
      exact layout_frame cmp (local_ t mem) (keys _ (List.mem_append_left _ mem))
        (rows _ (List.mem_append_left _ mem))
    · exact ih (fun t ht => keys t (List.mem_append_right _ ht))
        (fun t ht => rows t (List.mem_append_right _ ht))

-- All separator reads below are from the actual fold of addressed edits.
-- The only subtree Layout assumptions concern the old, unselected siblings.
-- The focused leaves are constructed afresh at height zero.
theorem split_layout (laws : BTreeDescent.Laws cmp)
    (old : Nat → List K) (pre post : Nat → List (K × Nat))
    (fs : List (KeyFrame K)) (leaf right : Nat) (key : K) (fresh : Nat)
    (path : BTreeRouting.Path cmp lo hi (fs.map (KeyFrame.logical post)))
    (bounds : BTreeRouting.Whole cmp lo hi
      ⟨entries post (.leaf leaf),key,entries post (.leaf right)⟩)
    (unique : (fs.map KeyFrame.id).Nodup) (allocated : ∀ f ∈ fs, f.id < fresh)
    (read : ∀ f ∈ fs, old f.id = f.seps)
    (siblings : Siblings cmp old pre 0 fs)
    (unvisited : ∀ t ∈ siblingTrees fs, ∀ i, .branch i ∈ BTreeArenaReach.nodes t →
      i < fresh ∧ i ∉ fs.map KeyFrame.id)
    (rows : ∀ t ∈ siblingTrees fs, ∀ i, .leaf i ∈ BTreeArenaReach.nodes t → post i = pre i) :
    BTreeArenaLookup.Layout cmp (install old (edits fs (.leaf leaf) key (.leaf right) fresh)) post
      (fs.length + raised fs) (BTreeArenaReach.grow (fs.map KeyFrame.physical) (.leaf leaf) (.leaf right) fresh).tree := by
  let ws := edits fs (.leaf leaf) key (.leaf right) fresh
  have keyFrame : ∀ t ∈ siblingTrees fs, ∀ i, .branch i ∈ BTreeArenaReach.nodes t →
      install old ws i = old i := by
    intro t ht i hi
    obtain ⟨lt,off⟩ := unvisited t ht i hi
    apply install_away
    intro w hw eq
    rcases edit_addresses fs _ _ _ _ w hw with seen | newer
    · exact off (eq ▸ seen)
    · omega
  simpa using grow_layout cmp laws post (install old ws) fs (.leaf leaf) (.leaf right) key fresh path
    bounds unique allocated (install_read ws old (edits_unique fs _ _ _ _ unique allocated))
    (fun f hf untouched => (install_away ws old f.id untouched).trans (read f hf))
    (siblings_frame cmp siblings keyFrame rows) BTreeArenaLookup.Layout.leaf BTreeArenaLookup.Layout.leaf

private theorem branch_nodes (id : Nat) (cs : List Tree) :
    BTreeArenaReach.nodes (.branch id cs) =
      .branch id :: cs.flatMap BTreeArenaReach.nodes := by
  simp [BTreeArenaReach.nodes,BTreeArenaReach.records,BTreeArenaReach.forest_flat,List.map_flatMap]
  apply congrArg (fun g => cs.flatMap g)
  rfl

theorem path_partition (fs : List (KeyFrame K)) (t : Tree) :
    (BTreeArenaReach.nodes (BTreeArenaReach.plug (fs.map KeyFrame.physical) t)).Perm
      ((fs.map fun f => BTreeArenaReach.Addr.branch f.id) ++
        (siblingTrees fs).flatMap BTreeArenaReach.nodes ++ BTreeArenaReach.nodes t) := by
  apply List.perm_iff_count.mpr
  intro a
  induction fs generalizing t with
  | nil => simp [BTreeArenaReach.plug,siblingTrees]
  | cons f fs ih =>
    simp only [List.map_cons,BTreeArenaReach.plug,ih,BTreeArenaReach.enclose,branch_nodes,
      KeyFrame.physical,siblingTrees,List.flatMap_cons,List.flatMap_append,List.count_append,
      List.count_cons]
    omega

-- A single Nodup premise about the old reachable tree discharges *all*
-- alias checks between the selected leaf, ancestor addresses, and sibling
-- records. Leaf and internal arenas may use the same numeric address.
theorem old_path_frame (fs : List (KeyFrame K)) (leaf freshInternal freshLeaf : Nat)
    (old : BTreeArenaReach.Valid a freshInternal
      (BTreeArenaReach.records (BTreeArenaReach.plug (fs.map KeyFrame.physical) (.leaf leaf))))
    (unused : freshLeaf ∉ BTreeArenaReach.leaves
      (BTreeArenaReach.plug (fs.map KeyFrame.physical) (.leaf leaf))) :
    (fs.map KeyFrame.id).Nodup ∧ (∀ f ∈ fs, f.id < freshInternal) ∧
    (∀ t ∈ siblingTrees fs, ∀ i, .branch i ∈ BTreeArenaReach.nodes t →
      i < freshInternal ∧ i ∉ fs.map KeyFrame.id) ∧
    (∀ t ∈ siblingTrees fs, ∀ i, .leaf i ∈ BTreeArenaReach.nodes t → i ≠ leaf ∧ i ≠ freshLeaf) := by
  let ids := fs.map fun f => BTreeArenaReach.Addr.branch f.id
  let rest := (siblingTrees fs).flatMap BTreeArenaReach.nodes
  have part : (BTreeArenaReach.nodes (BTreeArenaReach.plug (fs.map KeyFrame.physical) (.leaf leaf))).Perm
      ((ids ++ rest) ++ [.leaf leaf]) := path_partition fs (.leaf leaf)
  have nodup := part.nodup old.unique
  obtain ⟨ir,_,noLeaf⟩ := List.nodup_append.mp nodup
  obtain ⟨nd,_,disjoint⟩ := List.nodup_append.mp ir
  have parent {i} (hi : i ∈ fs.map KeyFrame.id) : BTreeArenaReach.Addr.branch i ∈ ids := by
    obtain ⟨f,hf,rfl⟩ := List.mem_map.mp hi
    exact List.mem_map_of_mem hf
  have bound {i} (mem : BTreeArenaReach.Addr.branch i ∈ ids ++ rest) :=
    old.bounded i (part.mem_iff.mpr (List.mem_append_left _ mem))
  refine ⟨?_, fun f hf => bound (List.mem_append_left _ (parent (List.mem_map_of_mem hf))), ?_, ?_⟩
  · have eq : ids = (fs.map KeyFrame.id).map BTreeArenaReach.Addr.branch := by simp [ids,List.map_map,Function.comp_def]
    rw [eq] at nd
    exact List.Pairwise.of_map BTreeArenaReach.Addr.branch (fun _ _ ne eq => ne (congrArg _ eq)) nd
  · intro t ht i hi
    have elt : BTreeArenaReach.Addr.branch i ∈ rest := List.mem_flatMap.mpr ⟨t,ht,hi⟩
    exact ⟨bound (List.mem_append_right _ elt), fun mem => disjoint _ (parent mem) _ elt rfl⟩
  · intro t ht i hi
    have elt : BTreeArenaReach.Addr.leaf i ∈ ids ++ rest :=
      List.mem_append_right _ (List.mem_flatMap.mpr ⟨t,ht,hi⟩)
    refine ⟨fun eq => noLeaf _ elt _ (.head _) (congrArg _ eq), ?_⟩
    intro eq
    subst i
    apply unused
    apply List.mem_filterMap.mpr
    exact ⟨.leaf freshLeaf,part.mem_iff.mpr (List.mem_append_left _ elt),rfl⟩

end Vesper.BTreeArenaRoutes
