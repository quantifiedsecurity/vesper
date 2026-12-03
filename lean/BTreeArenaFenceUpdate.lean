import BTreeArenaFences

namespace Vesper.BTreeArenaFenceUpdate

open BTreeArenaReach (Tree)
open BTreeArenaRoutes (KeyFrame NodeRow prefixRow entries)
open BTreeArenaFences (Children Fenced)

variable {K : Type} {cmp : K → K → Ordering}

-- The logical routing proof supplies the strict separators and bounds for
-- entries. Slots additionally records the recursive fence for the physical
-- child at *each* adjacent pair of separators, including an empty child.
inductive Slots (ok : Option K → Option K → Tree → Prop) (hi : Option K) :
    Option K → Tree → List (K × Tree) → Prop where
  | last : ok lo hi t → Slots ok hi lo t []
  | next : ok lo (some sep) t → Slots ok hi (some sep) r es → Slots ok hi lo t ((sep,r)::es)

def upper (hi : Option K) : List (K × Tree) → Option K
  | [] => hi | (k,_)::_ => some k

def lower (lo : Option K) (front : List (Tree × K)) :=
  front.foldl (fun _ p => some p.2) lo

inductive Lead (ok : Option K → Option K → Tree → Prop) : Option K → List (Tree × K) → Prop where
  | done : Lead ok lo []
  | next : ok lo (some sep) t → Lead ok (some sep) rest → Lead ok lo ((t,sep)::rest)

def Tail (ok : Option K → Option K → Tree → Prop) (hi : Option K) : List (K × Tree) → Prop
  | [] => True
  | (k,r)::es => Slots ok hi (some k) r es

private theorem suffix (back : List (K × Tree)) (good : ok lo (upper hi back) t)
    (tail : Tail ok hi back) : Slots ok hi lo t back := by
  cases back with
  | nil => exact .last good
  | cons p rest => cases p; exact .next good tail

private theorem prepend (lead : Lead ok lo front) (tail : Slots ok hi (lower lo front) t es)
    (id : Nat) :
    Slots ok hi lo (prefixRow id front t es).first (prefixRow id front t es).edges := by
  induction lead with
  | done => exact tail
  | next child _ ih => exact .next child (ih tail)

private theorem cut_slots {pivot : Nat} (s : Slots ok hi lo t edges)
    (cut : edges.drop pivot = (k,r)::tail) :
    Slots ok (some k) lo t (edges.take pivot) ∧ Slots ok hi (some k) r tail := by
  induction pivot generalizing lo t edges with
  | zero =>
    simp only [List.drop_zero] at cut
    subst edges
    cases s with | next good tail => exact ⟨.last good,tail⟩
  | succ i ih =>
    cases s with
    | last => simp at cut
    | next good rest =>
      obtain ⟨left,right⟩ := ih rest (by simpa using cut)
      exact ⟨.next good left,right⟩

private theorem combine (row : Nat → List (K × Nat)) (ok : Option K → Option K → Tree → Prop)
    {lo hi first edges} (s : Slots ok hi lo first edges)
    (r : BTreeRouting.Routed cmp hi lo (entries row first) (edges.map fun (k,t) => (k,entries row t))) :
    Children cmp (fun a b t => BTreeRouting.Within cmp a b (entries row t) ∧ ok a b t) hi lo first edges := by
  induction s with
  | last good => cases r with | last b => exact .last ⟨b,good⟩
  | next good _ ih =>
    cases r with | next b fence tail => exact .next ⟨b,good⟩ fence (ih tail)

private theorem write_node {seps : Nat → List K} {row : Nat → List (K × Nat)} {h lo hi}
    (w : NodeRow K) (read : seps w.id = w.seps) (capacity : w.edges.length ≤ BTreePropagation.rowCapacity)
    (routed : BTreeRouting.Routed cmp hi lo (entries row w.first) (w.logical row).2)
    (slots : Slots (Fenced cmp seps row h) hi lo w.first w.edges) :
    Fenced cmp seps row (h+1) lo hi (.branch w.id w.kids) :=
  ⟨w.first,w.edges,rfl,read,capacity,combine row _ slots routed⟩

private theorem prefix_lower (p : BTreeRouting.Prefix cmp hi lo
    (front.map fun (t,k) => (entries row t,k)) focus) : focus = lower lo front := by
  induction front generalizing lo with
  | nil => cases p; rfl
  | cons e es ih => cases e; cases p with | next _ _ rest => exact ih rest

private theorem upper_eq (hi : Option K) (back : List (K × Tree)) (row : Nat → List (K × Nat)) :
    BTreeRouting.upperOf hi (back.map fun (k,t) => (k,entries row t)) = upper hi back := by
  cases back <;> rfl

-- Source path frames, from focus toward the root. Store only the fences of
-- unvisited siblings; the selected child is supplied by the edit.
inductive Trail (seps : Nat → List K) (row : Nat → List (K × Nat)) :
    Nat → Option K → Option K → List (KeyFrame K) → Prop where
  | root : Trail seps row h none none []
  | parent : Lead (Fenced cmp seps row h) lo f.before → Tail (Fenced cmp seps row h) hi f.after →
      Trail seps row (h+1) lo hi fs →
      Trail seps row h (lower lo f.before) (upper hi f.after) (f::fs)

private theorem path_bounds (p : BTreeRouting.Path cmp lo hi (fs.map (KeyFrame.logical row)))
    (tr : Trail (cmp := cmp) seps row h a b fs) : a = lo ∧ b = hi := by
  induction fs generalizing h lo hi a b with
  | nil => cases p; cases tr; exact ⟨rfl,rfl⟩
  | cons f fs ih =>
    cases p with | parent ctx anc =>
      cases tr with | parent _ _ rest =>
        obtain ⟨rfl,rfl⟩ := ih anc rest
        exact ⟨(prefix_lower ctx.leading).symm,(upper_eq _ _ _).symm⟩

private theorem children_map (s : Children cmp ok hi lo first edges)
    (convert : ∀ t ∈ first :: edges.map Prod.snd, ∀ a b, ok a b t → ok' a b t) :
    Children cmp ok' hi lo first edges := by
  induction s with
  | last good => exact .last (convert _ (.head _) _ _ good)
  | next good fence _ ih =>
    exact .next (convert _ (.head _) _ _ good) fence
      (ih (fun t ht => convert t (.tail _ ht)))

private theorem entries_same {pre post : Nat → List (K × Nat)} {t : Tree}
    (agree : ∀ i, .leaf i ∈ BTreeArenaReach.nodes t → post i = pre i) :
    entries post t = entries pre t := by
  have same {xs : List Nat} (eq : ∀ x ∈ xs, post x = pre x) : xs.flatMap post = xs.flatMap pre := by
    induction xs with
    | nil => rfl
    | cons x xs ih => simp [eq x (.head _),ih (fun y hy => eq y (.tail _ hy))]
  apply same
  intro i hi
  obtain ⟨addr,had,eq⟩ := List.mem_filterMap.mp hi
  cases addr <;> simp_all

theorem fenced_frame {old new : Nat → List K} {pre post : Nat → List (K × Nat)} {h t lo hi}
    (was : Fenced cmp old pre h lo hi t)
    (keys : ∀ i, .branch i ∈ BTreeArenaReach.nodes t → new i = old i)
    (rows : ∀ i, .leaf i ∈ BTreeArenaReach.nodes t → post i = pre i) :
    Fenced cmp new post h lo hi t := by
  induction h generalizing t lo hi with
  | zero =>
    cases t with
    | leaf i => simpa [Fenced,rows i (BTreeArenaReach.root_mem (.leaf i))] using was
    | branch => exact False.elim was
  | succ h ih =>
    cases t with
    | leaf => exact False.elim was
    | branch id cs =>
      obtain ⟨t,es,rfl,read,cap,cs⟩ := was
      refine ⟨t,es,rfl,(keys _ (BTreeArenaReach.root_mem _)).trans read,cap,children_map cs ?_⟩
      intro child hc low high good
      have kr := fun i hi => keys i (BTreeArenaRoutes.child_nodes id _ hc hi)
      have lr := fun i hi => rows i (BTreeArenaRoutes.child_nodes id _ hc hi)
      exact ⟨entries_same lr ▸ good.1,ih good.2 kr lr⟩

private theorem slots_map (s : Slots ok hi lo first edges)
    (convert : ∀ t ∈ first :: edges.map Prod.snd, ∀ a b, ok a b t → ok' a b t) :
    Slots ok' hi lo first edges := by
  induction s with
  | last good => exact .last (convert _ (.head _) _ _ good)
  | next good _ ih =>
    exact .next (convert _ (.head _) _ _ good)
      (ih (fun t ht => convert t (.tail _ ht)))

private theorem lead_map (s : Lead ok lo front)
    (convert : ∀ t ∈ front.map Prod.fst, ∀ a b, ok a b t → ok' a b t) :
    Lead ok' lo front := by
  induction s with
  | done => exact .done
  | next good _ ih =>
    exact .next (convert _ (.head _) _ _ good)
      (ih (fun t ht => convert t (.tail _ ht)))

private theorem tail_map (xs : List (K × Tree)) (s : Tail ok hi xs)
    (convert : ∀ t ∈ xs.map Prod.snd, ∀ a b, ok a b t → ok' a b t) :
    Tail ok' hi xs := by
  cases xs with
  | nil => trivial
  | cons p ts => cases p; exact slots_map s convert

theorem trail_frame {old new : Nat → List K} {pre post : Nat → List (K × Nat)} {h fs lo hi}
    (tr : Trail (cmp := cmp) old pre h lo hi fs)
    (keys : ∀ t ∈ BTreeArenaRoutes.siblingTrees fs, ∀ i, .branch i ∈ BTreeArenaReach.nodes t → new i = old i)
    (rows : ∀ t ∈ BTreeArenaRoutes.siblingTrees fs, ∀ i, .leaf i ∈ BTreeArenaReach.nodes t → post i = pre i) :
    Trail (cmp := cmp) new post h lo hi fs := by
  induction tr with
  | root => exact .root
  | parent lead tail _ ih =>
    refine .parent (lead_map lead ?_) (tail_map _ tail ?_)
      (ih (fun t ht => keys t (List.mem_append_right _ ht)) (fun t ht => rows t (List.mem_append_right _ ht)))
    · intro t mem a b ok
      apply fenced_frame ok <;> first | exact keys t (List.mem_append_left _ (List.mem_append_left _ mem)) | exact rows t (List.mem_append_left _ (List.mem_append_left _ mem))
    · intro t mem a b ok
      apply fenced_frame ok <;> first | exact keys t (List.mem_append_left _ (List.mem_append_right _ mem)) | exact rows t (List.mem_append_left _ (List.mem_append_right _ mem))

private theorem strip {W ok : Option K → Option K → Tree → Prop} (w : Children cmp (fun a b t => W a b t ∧ ok a b t) hi lo t edges) :
    Slots ok hi lo t edges := by
  induction w with
  | last good => exact .last good.2
  | next good _ _ ih => exact .next good.2 ih

private theorem hole (w : Slots ok hi lo first edges)
    (front : List (Tree × K)) (child : Tree) (back : List (K × Tree))
    (ks : edges.map Prod.fst = front.map Prod.snd ++ back.map Prod.fst)
    (ts : first :: edges.map Prod.snd = front.map Prod.fst ++ child :: back.map Prod.snd) :
    Lead ok lo front ∧ ok (lower lo front) (upper hi back) child ∧ Tail ok hi back := by
  induction front generalizing lo first edges with
  | nil =>
    simp only [List.map_nil,List.nil_append,List.cons.injEq] at ks ts
    obtain ⟨rfl,vs⟩ := ts
    have eq : edges = back := by
      rw [List.zip_of_prod rfl rfl (xs := edges),List.zip_of_prod rfl rfl (xs := back),ks,vs]
    subst edges
    cases w with
    | last good => exact ⟨.done,good,trivial⟩
    | next good rest => exact ⟨.done,good,rest⟩
  | cons p front ih =>
    obtain ⟨c,k⟩ := p
    cases w with
    | last => simp at ks
    | next good rest =>
      simp only [List.map_cons,List.cons_append,List.cons.injEq] at ks ts
      obtain ⟨rfl,ks⟩ := ks
      obtain ⟨rfl,ts⟩ := ts
      obtain ⟨lead,child,tail⟩ := ih rest ks ts
      exact ⟨.next good lead,child,tail⟩

private theorem extract {seps : Nat → List K} {row : Nat → List (K × Nat)} {h t fs leaf lo hi}
    (selected : BTreeArenaPath.Selected cmp seps key h t fs leaf)
    (was : Fenced cmp seps row h lo hi t) {outer}
    (up : Trail (cmp := cmp) seps row h lo hi outer) :
    ∃ low high, Trail (cmp := cmp) seps row 0 low high (fs ++ outer) := by
  induction selected generalizing lo hi outer with
  | leaf => exact ⟨_,_,up⟩
  | @step h child inner leaf f sep _ _ ih =>
    obtain ⟨first,edges,cs,ks,_,good⟩ := was
    obtain ⟨lead,focus,tail⟩ := hole (strip good) f.before child f.after (ks.symm.trans sep) cs.symm
    obtain ⟨low,high,tr⟩ := ih focus (.parent lead tail up)
    exact ⟨_,_,by simpa using tr⟩

theorem selected_trail {seps : Nat → List K} {row : Nat → List (K × Nat)} {h t fs leaf}
    (selected : BTreeArenaPath.Selected cmp seps key h t fs leaf)
    (was : Fenced cmp seps row h none none t) :
    ∃ low high, Trail (cmp := cmp) seps row 0 low high fs := by
  simpa using extract selected was (.root (h := h))

private theorem plug_fenced (laws : BTreeDescent.Laws cmp) {seps : Nat → List K}
    {row : Nat → List (K × Nat)} (fs : List (KeyFrame K)) {h t lo hi}
    (path : BTreeRouting.Path cmp lo hi (fs.map (KeyFrame.logical row)))
    (read : ∀ f ∈ fs, seps f.id = f.seps)
    (trail : Trail (cmp := cmp) seps row h lo hi fs)
    (focus : Fenced cmp seps row h lo hi t)
    (bounds : BTreeRouting.Within cmp lo hi (entries row t)) :
    Fenced cmp seps row (h+fs.length) none none (BTreeArenaReach.plug (fs.map KeyFrame.physical) t) := by
  induction fs generalizing h t lo hi with
  | nil => cases path; exact focus
  | cons f fs ih =>
    cases path with | @parent low high lo' _ _ ctx anc =>
      generalize L : lo = x at trail
      generalize H : BTreeRouting.upperOf high (f.logical row).after = y at trail
      cases trail with | parent lead tail rest =>
        obtain ⟨rfl,rfl⟩ := path_bounds anc rest
        subst lo
        let w := prefixRow f.id f.before t f.after
        have id : w.id = f.id := BTreeArenaRoutes.prefix_id _ _ _ _
        have kids : w.kids = f.before.map Prod.fst ++ t :: f.after.map Prod.snd :=
          BTreeArenaRoutes.prefix_kids _ _ _ _
        have route := BTreeRouting.prepend_routed cmp ctx.leading
          (BTreeRouting.replace_first cmp ctx.suffix bounds)
        rw [show BTreePropagation.prepend (f.logical row).before (entries row t) (f.logical row).after =
          w.logical row from (BTreeArenaRoutes.prefix_logical row f.id f.before t f.after).symm] at route
        have size := ctx.capacity
        have edgeNum := congrArg List.length kids
        simp [NodeRow.kids] at edgeNum
        simp [KeyFrame.logical] at size
        have fit : w.edges.length ≤ BTreePropagation.rowCapacity := by omega
        have slot := prepend lead (suffix f.after (H ▸ focus) tail) f.id
        have node := write_node w (by rw [id,read f (.head _),BTreeArenaRoutes.prefix_seps]; rfl) fit route slot
        have result := ih anc (fun g hg => read g (.tail _ hg)) rest node
          (BTreeArenaRoutes.node_bounds cmp laws row w route)
        simpa [BTreeArenaReach.plug,BTreeArenaReach.enclose,kids,id,KeyFrame.physical,
          Nat.add_assoc,Nat.add_left_comm,Nat.add_comm] using result

theorem grow_fenced (laws : BTreeDescent.Laws cmp) {seps : Nat → List K}
    {row : Nat → List (K × Nat)} (fs : List (KeyFrame K)) (l r : Tree) (key : K) (fresh : Nat) {h lo hi}
    (path : BTreeRouting.Path cmp lo hi (fs.map (KeyFrame.logical row)))
    (bounds : BTreeRouting.Whole cmp lo hi ⟨entries row l,key,entries row r⟩)
    (unique : (fs.map KeyFrame.id).Nodup) (allocated : ∀ f ∈ fs, f.id < fresh)
    (read : ∀ w ∈ BTreeArenaRoutes.edits fs l key r fresh, seps w.id = w.seps)
    (unchanged : ∀ f ∈ fs, (∀ w ∈ BTreeArenaRoutes.edits fs l key r fresh, w.id ≠ f.id) → seps f.id = f.seps)
    (trail : Trail (cmp := cmp) seps row h lo hi fs)
    (left : Fenced cmp seps row h lo (some key) l)
    (right : Fenced cmp seps row h (some key) hi r) :
    Fenced cmp seps row (h+fs.length+BTreeArenaRoutes.raised fs) none none
      (BTreeArenaReach.grow (fs.map KeyFrame.physical) l r fresh).tree := by
  induction fs generalizing h lo hi l r key fresh with
  | nil =>
    cases path
    let w : NodeRow K := ⟨fresh,l,[(key,r)]⟩
    have mem : w ∈ BTreeArenaRoutes.edits [] l key r fresh := by simp [BTreeArenaRoutes.edits,w]
    exact write_node w (read w mem) (by change 1 ≤ 16; decide)
      (BTreeArenaRoutes.addressed_routes cmp laws row [] l r key fresh .root bounds w mem)
      (.next left (.last right))
  | cons f fs ih =>
    cases path with | @parent low high lo' _ _ ctx anc =>
      generalize L : lo = x at trail
      generalize H : BTreeRouting.upperOf high (f.logical row).after = y at trail
      cases trail with | parent lead tail rest =>
        obtain ⟨rfl,rfl⟩ := path_bounds anc rest
        subst lo
        let w := BTreeArenaRoutes.build f l r key
        have kids : w.kids = f.before.map Prod.fst ++ l :: r :: f.after.map Prod.snd :=
          BTreeArenaRoutes.prefix_kids f.id f.before l ((key,r)::f.after)
        have id : w.id = f.id := BTreeArenaRoutes.prefix_id _ _ _ _
        have size : w.edges.length = f.before.length+f.after.length+1 := by
          have lengths := congrArg List.length kids; simp [NodeRow.kids] at lengths; omega
        have shape : w.logical row = BTreePropagation.assembled (f.logical row) ⟨entries row l,key,entries row r⟩ :=
          BTreeArenaRoutes.prefix_logical row f.id f.before l ((key,r)::f.after)
        have route := BTreeRouting.insert_parent_routed cmp laws _ _ ctx bounds
        rw [←shape] at route
        have slots : Slots (Fenced cmp seps row h) _ _ w.first w.edges :=
          prepend lead (.next left (suffix f.after (H ▸ right) tail)) f.id
        have distinct := List.nodup_cons.mp (show (f.id::fs.map KeyFrame.id).Nodup from unique)
        have apart : ∀ g ∈ fs, f.id ≠ g.id := fun g hg eq => distinct.1 (eq ▸ List.mem_map_of_mem hg)
        have room := fun g hg => allocated g (.tail _ hg)
        have num : w.kids.length = w.edges.length+1 := by simp [NodeRow.kids]
        by_cases fits : w.edges.length ≤ BTreePropagation.rowCapacity
        · have writes : BTreeArenaRoutes.edits (f::fs) l key r fresh = [w] := by
            simp only [BTreeArenaRoutes.edits]; exact ite_eq_left fits
          have old : ∀ g ∈ fs, seps g.id = g.seps := by
            intro g hg
            apply unchanged g (.tail _ hg)
            rw [writes]
            simpa [id] using apart g hg
          have node := write_node w (read w (writes ▸ .head _)) fits route slots
          have result := plug_fenced laws fs anc old rest node (BTreeArenaRoutes.node_bounds cmp laws row w route)
          have fit' : w.kids.length ≤ BTreeArenaReach.capacity+1 := by
            simpa [num,BTreeArenaReach.capacity,BTreePropagation.rowCapacity] using fits
          have stays : BTreeArenaRoutes.raised (f::fs) = 0 := by simp [BTreeArenaRoutes.raised,←size,fits]
          simpa [BTreeArenaReach.grow,KeyFrame.physical,←kids,fit',stays,id,
            Nat.add_assoc,Nat.add_comm,Nat.add_left_comm] using result
        · cases cut : w.edges.drop BTreePropagation.splitPivot with
          | nil =>
            have short := List.drop_eq_nil_iff.mp cut
            simp [BTreePropagation.rowCapacity,BTreePropagation.splitPivot] at *; omega
          | cons p es =>
            obtain ⟨up,next⟩ := p
            let a : NodeRow K := ⟨f.id,w.first,w.edges.take BTreePropagation.splitPivot⟩
            let b : NodeRow K := ⟨fresh,next,es⟩
            let l' := Tree.branch f.id a.kids
            let r' := Tree.branch fresh b.kids
            have lk : w.kids.take BTreeArenaReach.leftFanout = a.kids := by
              simp [a,NodeRow.kids,BTreeArenaReach.leftFanout,BTreePropagation.splitPivot,List.map_take]
            have rk : w.kids.drop BTreeArenaReach.leftFanout = b.kids := by
              simpa [b,NodeRow.kids,BTreeArenaReach.leftFanout,BTreePropagation.splitPivot,List.map_drop] using
                congrArg (List.map Prod.snd) cut
            have writes : BTreeArenaRoutes.edits (f::fs) l key r fresh =
                a :: b :: BTreeArenaRoutes.edits fs l' up r' (fresh+1) := by
              simp only [BTreeArenaRoutes.edits,show BTreeArenaRoutes.build f l r key = w from rfl,ite_eq_right fits,cut]; rfl
            have scut : (w.logical row).2.drop BTreePropagation.splitPivot =
                (up,entries row next)::es.map (fun (k,t) => (k,entries row t)) := by
              simp [NodeRow.logical,←List.map_drop,cut]
            obtain ⟨lr,fence,rr⟩ := BTreeRouting.split_parent_routed cmp laws route scut
            rw [show (w.logical row).2.take BTreePropagation.splitPivot = (a.logical row).2 by
                simp [a,NodeRow.logical,List.map_take]] at lr
            obtain ⟨leftSlots,rightSlots⟩ := cut_slots slots cut
            have cap := ctx.capacity
            simp [KeyFrame.logical] at cap
            have lens := congrArg List.length cut
            simp [BTreePropagation.splitPivot] at lens
            have capL : a.edges.length ≤ BTreePropagation.rowCapacity := by
              simp [a,BTreePropagation.splitPivot,BTreePropagation.rowCapacity]; omega
            have capR : b.edges.length ≤ BTreePropagation.rowCapacity := by
              change es.length ≤ BTreePropagation.rowCapacity
              simp [BTreePropagation.rowCapacity] at cap ⊢; omega
            have nodeL := write_node a (read a (writes ▸ .head _)) capL lr leftSlots
            have nodeR := write_node b (read b (writes ▸ .tail _ (.head _))) capR rr rightSlots
            have bound' := And.intro (BTreeArenaRoutes.node_bounds cmp laws row a lr)
              (And.intro (BTreeArenaRoutes.node_bounds cmp laws row b rr) fence)
            have old : ∀ g ∈ fs, (∀ v ∈ BTreeArenaRoutes.edits fs l' up r' (fresh+1),v.id ≠ g.id) →
                seps g.id = g.seps := by
              intro g hg off
              apply unchanged g (.tail _ hg)
              intro v hv
              rw [writes] at hv
              rcases List.mem_cons.mp hv with rfl|hv
              · exact apart g hg
              · rcases List.mem_cons.mp hv with rfl|hv
                · exact (Nat.ne_of_lt (room g hg)).symm
                · exact off v hv
            have result := ih l' r' up (fresh+1) anc bound' distinct.2
              (fun g hg => Nat.lt_succ_of_lt (room g hg))
              (fun v hv => read v (writes ▸ .tail _ (.tail _ hv))) old rest nodeL nodeR
            have full : ¬ w.kids.length ≤ BTreeArenaReach.capacity+1 := by
              simpa [num,BTreeArenaReach.capacity,BTreePropagation.rowCapacity] using fits
            have continues : BTreeArenaRoutes.raised (f::fs) = BTreeArenaRoutes.raised fs :=
              by simp [BTreeArenaRoutes.raised,←size,fits]
            simpa [BTreeArenaReach.grow,KeyFrame.physical,←kids,full,lk,rk,l',r',continues,
              Nat.add_assoc,Nat.add_left_comm,Nat.add_comm] using result

-- Close the invariant under another insertion. The recursive sibling
-- fences and slot intervals come from the old reachable tree. The only
-- changed leaf rows are the two halves, whose bounds are the split lemma.
theorem split_fenced (laws : BTreeDescent.Laws cmp)
    (old : Nat → List K) (pre post : Nat → List (K × Nat))
    (fs : List (KeyFrame K)) (leaf right : Nat) (key : K) (fresh : Nat)
    (selected : BTreeArenaPath.Selected cmp old query height t fs leaf)
    (was : Fenced cmp old pre height none none t)
    (valid : BTreeArenaReach.Valid kids fresh (BTreeArenaReach.records t))
    (unused : right ∉ BTreeArenaReach.leaves t)
    (path : BTreeRouting.Path cmp lo hi (fs.map (KeyFrame.logical post)))
    (bounds : BTreeRouting.Whole cmp lo hi ⟨entries post (.leaf leaf),key,entries post (.leaf right)⟩)
    (read : ∀ f ∈ fs, old f.id = f.seps)
    (rowFrame : ∀ i, i ≠ leaf → i ≠ right → post i = pre i) :
    let ws := BTreeArenaRoutes.edits fs (.leaf leaf) key (.leaf right) fresh
    Fenced cmp (BTreeArenaRoutes.install old ws) post (fs.length + BTreeArenaRoutes.raised fs) none none
      (BTreeArenaReach.grow (fs.map KeyFrame.physical) (.leaf leaf) (.leaf right) fresh).tree := by
  let ws := BTreeArenaRoutes.edits fs (.leaf leaf) key (.leaf right) fresh
  have root := BTreeArenaPath.selected_root selected
  obtain ⟨unique,allocated,off,outside⟩ := BTreeArenaRoutes.old_path_frame fs leaf fresh right
    (root ▸ valid) (root ▸ unused)
  obtain ⟨a,b,tr⟩ := selected_trail selected was
  have framed := trail_frame (new := BTreeArenaRoutes.install old ws) (post := post) tr
    (fun t ht i hi => BTreeArenaRoutes.install_away ws old i (by
      intro w hw eq
      obtain ⟨lt,absent⟩ := off t ht i hi
      rcases BTreeArenaRoutes.edit_addresses fs _ _ _ _ w hw with seen | newer
      · exact absent (eq ▸ seen)
      · omega))
    (fun t ht i hi => rowFrame i (outside t ht i hi).1 (outside t ht i hi).2)
  obtain ⟨first,last⟩ := path_bounds path framed
  subst a
  subst b
  have left : Fenced cmp (BTreeArenaRoutes.install old ws) post 0 lo (some key) (.leaf leaf) := by
    simpa [Fenced,entries,BTreeArenaReach.leaves,BTreeArenaReach.nodes,BTreeArenaReach.records] using bounds.1
  have right' : Fenced cmp (BTreeArenaRoutes.install old ws) post 0 (some key) hi (.leaf right) := by
    simpa [Fenced,entries,BTreeArenaReach.leaves,BTreeArenaReach.nodes,BTreeArenaReach.records] using bounds.2.1
  simpa using grow_fenced laws fs (.leaf leaf) (.leaf right) key fresh path bounds unique allocated
    (BTreeArenaRoutes.install_read ws old (BTreeArenaRoutes.edits_unique fs _ _ _ _ unique allocated))
    (fun f hf unchanged => (BTreeArenaRoutes.install_away ws old f.id unchanged).trans (read f hf))
    framed left right'

end Vesper.BTreeArenaFenceUpdate
