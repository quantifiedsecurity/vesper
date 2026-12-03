import BTreeArenaPath

namespace Vesper.BTreeArenaFences

open BTreeArenaRoutes (KeyFrame)
open BTreeArenaReach (Tree)
open BTreeArenaPath (Selected)
open BTreeRouting (Within Fence AtLeast Below Prefix Routed Context Path upperOf)
open BTreeArenaLookup (Layout)

variable {K : Type} {cmp : K → K → Ordering}
  {row : Nat → List (K × Nat)} {seps : Nat → List K} {key : K}

-- A physical internal row alternates a child, a separator, and the
-- remaining children. The two neighboring separators delimit each child.
inductive Children (cmp : K → K → Ordering) (ok : Option K → Option K → Tree → Prop)
    (hi : Option K) : Option K → Tree → List (K × Tree) → Prop where
  | last : ok lo hi first → Children cmp ok hi lo first []
  | next : ok lo (some sep) first → Fence cmp lo hi sep →
      Children cmp ok hi (some sep) right rest →
      Children cmp ok hi lo first ((sep,right)::rest)

-- Each separator is strictly inside its inherited interval even when an
-- adjacent subtree is empty. Internal rows occupy at most rowCapacity slots.
noncomputable def Fenced (cmp : K → K → Ordering) (seps : Nat → List K) (row : Nat → List (K × Nat)) :
    Nat → Option K → Option K → Tree → Prop
  | 0, lo, hi, .leaf n => Within cmp lo hi (row n)
  | h+1, lo, hi, .branch n cs => ∃ first edges,
      cs = first :: edges.map Prod.snd ∧ seps n = edges.map Prod.fst ∧
      edges.length ≤ BTreePropagation.rowCapacity ∧
      Children cmp (fun a b t => Within cmp a b (BTreeArenaRoutes.entries row t) ∧
        Fenced cmp seps row h a b t) hi lo first edges
  | _, _, _, _ => False

private noncomputable def leftRows (row : Nat → List (K × Nat)) (xs : List (Tree × K)) :=
  xs.map fun (t,k) => (BTreeArenaRoutes.entries row t,k)

private noncomputable def rightRows (row : Nat → List (K × Nat)) (xs : List (K × Tree)) :=
  xs.map fun (k,t) => (k,BTreeArenaRoutes.entries row t)

private theorem routed {ok : Option K → Option K → Tree → Prop} {lo hi first edges}
    (w : Children cmp (fun a b t => Within cmp a b (BTreeArenaRoutes.entries row t) ∧ ok a b t)
        hi lo first edges) :
    Routed cmp hi lo (BTreeArenaRoutes.entries row first) (rightRows row edges) := by
  induction w with
  | last good => exact .last good.1
  | next good fence _ ih => exact .next good.1 fence ih

private theorem zip_inj {xs ys : List (K × Tree)}
    (k : xs.map Prod.fst = ys.map Prod.fst) (t : xs.map Prod.snd = ys.map Prod.snd) : xs = ys := by
  rw [List.zip_of_prod rfl rfl (xs := xs), List.zip_of_prod rfl rfl (xs := ys)]
  rw [k,t]

private theorem split_children {ok : Option K → Option K → Tree → Prop} {first edges lo hi}
    (w : Children cmp (fun a b t => Within cmp a b (BTreeArenaRoutes.entries row t) ∧ ok a b t)
        hi lo first edges)
    (front : List (Tree × K)) (child : Tree) (back : List (K × Tree))
    (ks : edges.map Prod.fst = front.map Prod.snd ++ back.map Prod.fst)
    (ts : first :: edges.map Prod.snd = front.map Prod.fst ++ child :: back.map Prod.snd)
    (oldKey : AtLeast cmp lo key ∧ Below cmp hi key)
    (advanced : ∀ p ∈ front, cmp key p.2 ≠ .lt)
    (stopped : ∀ p ∈ back, cmp key p.1 = .lt) :
    ∃ focus, Prefix cmp hi lo (leftRows row front) focus ∧
      Routed cmp hi focus [] (rightRows row back) ∧
      ok focus (upperOf hi (rightRows row back)) child ∧
      AtLeast cmp focus key ∧ Below cmp (upperOf hi (rightRows row back)) key := by
  induction front generalizing lo first edges with
  | nil =>
    simp only [List.map_nil,List.nil_append,List.cons.injEq] at ks ts
    obtain ⟨rfl, sides⟩ := ts
    obtain rfl := zip_inj ks sides
    cases w with
    | last good => exact ⟨_, .done, .last (by simp [Within]), good.2, oldKey⟩
    | @next _ sep _ next tail good fence sub =>
      refine ⟨_, .done, .next (by simp [Within]) fence (routed sub), good.2, oldKey.1, ?_⟩
      intro k hk
      have eq : sep = k := by simpa [upperOf,rightRows] using hk
      exact eq ▸ stopped (sep,next) (by simp)
  | cons head front ih =>
    obtain ⟨l,k⟩ := head
    cases w with
    | last _ => simp at ks
    | @next _ sep _ next rest good fence sub =>
      simp only [List.map_cons,List.cons_append,List.cons.injEq] at ks ts
      obtain ⟨rfl, ks⟩ := ks
      obtain ⟨rfl, ts⟩ := ts
      have low : AtLeast cmp (some sep) key := by
        intro a ha
        obtain rfl : sep = a := by simpa using ha
        exact advanced (first,sep) (by simp)
      obtain ⟨focus, lead, suffix, okChild, bounds⟩ :=
        ih sub ks ts ⟨low,oldKey.2⟩ (fun p hp => advanced p (List.mem_cons_of_mem _ hp))
      exact ⟨focus,.next good.1 fence lead,suffix,okChild,bounds⟩

private theorem path_bounds (laws : BTreeDescent.Laws cmp) {h t fs l}
    (p : Selected cmp seps key h t fs l)
    (layout : Layout cmp seps row h t) {lo hi}
    (valid : Fenced cmp seps row h lo hi t) (bounds : AtLeast cmp lo key ∧ Below cmp hi key)
    (outer : List (BTreePropagation.Frame K (K × Nat))) (ancestors : Path cmp lo hi outer) :
    ∃ a b, Path cmp a b (fs.map (KeyFrame.logical row) ++ outer) ∧
      Within cmp a b (row l) ∧ AtLeast cmp a key ∧ Below cmp b key := by
  induction p generalizing lo hi outer with
  | leaf => exact ⟨lo,hi,ancestors,valid,bounds⟩
  | @step h child inner leaf f separators slot sub ih =>
    let cs := f.before.map Prod.fst ++ child :: f.after.map Prod.snd
    change Layout cmp seps row (h+1) (.branch f.id cs) at layout
    cases layout with
    | branch arity ordered ranges below =>
      have mid : f.before.length < cs.length := by simp [cs]
      have atMid : cs[f.before.length] = child := by simp [cs,List.getElem_append_right]
      have childLayout := below f.before.length mid
      rw [atMid] at childLayout
      obtain ⟨first,edges,csEq,ksEq,capacity,parts⟩ := valid
      have ks := ksEq.symm.trans separators
      have cut := BTreeDescent.child_range cmp laws (seps f.id) key ordered
      rw [slot] at cut
      have advanced : ∀ p ∈ f.before, cmp key p.2 ≠ .lt := by
        intro p hp
        obtain ⟨i,hi,rfl⟩ := List.mem_iff_getElem.mp hp
        have bound : i < (seps f.id).length := by rw [separators]; simp; omega
        have indexed : (seps f.id)[i] = f.before[i].2 := by
          simp [separators,List.getElem_append_left (show i < (f.before.map Prod.snd).length by simpa)]
        rw [← indexed]
        exact (cut.2 i bound).mp hi
      have stopped : ∀ p ∈ f.after, cmp key p.1 = .lt := by
        intro p hp
        obtain ⟨i,hi,rfl⟩ := List.mem_iff_getElem.mp hp
        have bound : f.before.length+i < (seps f.id).length := by rw [separators]; simp; omega
        have indexed : (seps f.id)[f.before.length+i] = f.after[i].1 := by
          simp [separators,List.getElem_append_right]
        apply Classical.byContradiction
        intro notLess
        have early := (cut.2 _ bound).mpr (indexed ▸ notLess)
        omega
      obtain ⟨focus, leading, suffix, lower, keyBounds⟩ := split_children parts f.before child f.after
        ks csEq.symm bounds advanced stopped
      have cap : f.before.length + f.after.length ≤ BTreePropagation.rowCapacity := by
        have := congrArg List.length ks
        simp at this
        omega
      have ctx : Context cmp lo hi focus (f.logical row) :=
        ⟨leading, suffix, by simpa [KeyFrame.logical] using cap⟩
      obtain ⟨a,b,path,old,fresh⟩ := ih childLayout lower keyBounds
        (f.logical row :: outer) (.parent ctx ancestors)
      exact ⟨a,b,by simpa using path,old,fresh⟩

theorem selected_bounds (laws : BTreeDescent.Laws cmp) {h t fs l}
    (p : Selected cmp seps key h t fs l)
    (layout : Layout cmp seps row h t) (valid : Fenced cmp seps row h none none t) :
    ∃ lo hi, Path cmp lo hi (fs.map (KeyFrame.logical row)) ∧
      Within cmp lo hi (row l) ∧ AtLeast cmp lo key ∧ Below cmp hi key := by
  simpa using path_bounds laws p layout valid (by simp [AtLeast,Below]) [] .root

private theorem sibling_layouts {h t fs l} (p : Selected cmp seps key h t fs l)
    (layout : Layout cmp seps row h t)
    {outer : List (KeyFrame K)} (ancestors : BTreeArenaRoutes.Siblings cmp seps row h outer) :
    BTreeArenaRoutes.Siblings cmp seps row 0 (fs ++ outer) := by
  induction p generalizing outer with
  | leaf => exact ancestors
  | @step h child inner l f separators slot sub ih =>
    let cs := f.before.map Prod.fst ++ child :: f.after.map Prod.snd
    change Layout cmp seps row (h+1) (.branch f.id cs) at layout
    cases layout with
    | branch arity ordered ranges below =>
      have each (t : Tree) (mem : t ∈ cs) : Layout cmp seps row h t := by
        obtain ⟨i,hi,rfl⟩ := List.mem_iff_getElem.mp mem
        exact below i hi
      have siblings : ∀ t ∈ f.before.map Prod.fst ++ f.after.map Prod.snd, Layout cmp seps row h t := by
        intro t mem
        apply each
        rcases List.mem_append.mp mem with head | tail
        · exact List.mem_append_left _ head
        · exact List.mem_append_right _ (List.mem_cons_of_mem _ tail)
      simpa using ih (each child (by simp [cs])) (.parent siblings ancestors)

theorem selected_siblings {h t fs l} (p : Selected cmp seps key h t fs l)
    (layout : Layout cmp seps row h t) : BTreeArenaRoutes.Siblings cmp seps row 0 fs := by
  simpa using sibling_layouts p layout (.root (h := h))

theorem selected_reads {h t fs l} (p : Selected cmp seps key h t fs l) :
    ∀ f ∈ fs, seps f.id = f.seps := by
  induction p with
  | leaf => simp
  | step keys _ _ ih =>
    intro f mem
    rcases List.mem_append.mp mem with inner | last
    · exact ih f inner
    · obtain rfl := List.mem_singleton.mp last
      exact keys

theorem logical_frame (fs : List (KeyFrame K)) {pre post : Nat → List (K × Nat)}
    (same : ∀ t ∈ BTreeArenaRoutes.siblingTrees fs, ∀ i,
      .leaf i ∈ BTreeArenaReach.nodes t → post i = pre i) :
    fs.map (KeyFrame.logical post) = fs.map (KeyFrame.logical pre) := by
  have rows (t : Tree) (ht : t ∈ BTreeArenaRoutes.siblingTrees fs) :
      BTreeArenaRoutes.entries post t = BTreeArenaRoutes.entries pre t := by
    apply congrArg List.flatten
    apply List.map_congr_left
    intro i hi
    obtain ⟨a,mem,h⟩ := List.mem_filterMap.mp hi
    cases a with
    | branch => contradiction
    | leaf j => exact Option.some.inj h ▸ same t ht j mem
  apply List.map_congr_left
  intro f hf
  have member (t : Tree) (inFrame : t ∈ f.before.map Prod.fst ++ f.after.map Prod.snd) :
      t ∈ BTreeArenaRoutes.siblingTrees fs := List.mem_flatMap.mpr ⟨f,hf,inFrame⟩
  unfold KeyFrame.logical
  congr 1
  · apply List.map_congr_left
    rintro ⟨t,k⟩ ht
    dsimp only
    rw [rows t (member t (List.mem_append_left _ (List.mem_map_of_mem ht)))]
  · apply List.map_congr_left
    rintro ⟨k,t⟩ ht
    dsimp only
    rw [rows t (member t (List.mem_append_right _ (List.mem_map_of_mem ht)))]

-- With the same separators, updating leaf data can only change the
-- interval checks on entries. The physical Layout of the new rows supplies
-- each of those checks by the actual child index.
private theorem refresh_children {pre post : Nat → List (K × Nat)}
    {old new : Option K → Option K → Tree → Prop} {lo hi first edges}
    (before : Children cmp (fun a b t => Within cmp a b (BTreeArenaRoutes.entries pre t) ∧ old a b t)
      hi lo first edges)
    (step : ∀ t ∈ first :: edges.map Prod.snd, ∀ a b,
      old a b t → Within cmp a b (BTreeArenaRoutes.entries post t) → new a b t)
    (within : ∀ t ∈ first :: edges.map Prod.snd, Within cmp lo hi (BTreeArenaRoutes.entries post t))
    (range : ∀ i (bound : i < (first :: edges.map Prod.snd).length) e,
      e ∈ BTreeArenaRoutes.entries post (first :: edges.map Prod.snd)[i] →
        BTreeDescent.ChildRange cmp (edges.map Prod.fst) e.1 i) :
    Children cmp (fun a b t => Within cmp a b (BTreeArenaRoutes.entries post t) ∧ new a b t)
      hi lo first edges := by
  induction before with
  | @last lo first good =>
    have fits := within first (by simp)
    exact .last ⟨fits,step first (by simp) lo hi good.2 fits⟩
  | @next lo sep first right rest good fence tail ih =>
    have beforeKey : Within cmp lo (some sep) (BTreeArenaRoutes.entries post first) := by
      intro e he
      refine ⟨(within first (by simp) e he).1,?_⟩
      intro a ha
      obtain rfl : sep = a := by simpa using ha
      apply Classical.byContradiction
      intro notLess
      have result := (range 0 (by simp) e he).2 0 (by simp)
      exact Nat.lt_irrefl 0 (result.mpr notLess)
    refine .next ⟨beforeKey,step first (by simp) lo (some sep) good.2 beforeKey⟩ fence ?_
    apply ih (fun t ht => step t (List.mem_cons_of_mem _ ht))
    · intro t ht e he
      obtain ⟨i,hi,rfl⟩ := List.mem_iff_getElem.mp ht
      refine ⟨?_,(within _ (List.mem_cons_of_mem _ (List.getElem_mem hi)) e he).2⟩
      intro a ha
      obtain rfl : sep = a := by simpa using ha
      exact ((range (i+1) (by simpa using hi) e he).2 0 (by simp)).mp (Nat.zero_lt_succ i)
    · intro i hi e he
      have routed := range (i+1) (by simpa using hi) e he
      refine ⟨by simpa using routed.1,?_⟩
      intro j hj
      simpa using routed.2 (j+1) (by simpa using hj)

theorem fenced_after_leaf_edit {pre post : Nat → List (K × Nat)} {h t lo hi}
    (before : Fenced cmp seps pre h lo hi t) (afterLayout : Layout cmp seps post h t)
    (within : Within cmp lo hi (BTreeArenaRoutes.entries post t)) :
    Fenced cmp seps post h lo hi t := by
  induction h generalizing t lo hi with
  | zero =>
    cases afterLayout with
    | leaf => simpa [Fenced,BTreeArenaRoutes.entries,BTreeArenaReach.leaves,BTreeArenaReach.nodes,
        BTreeArenaReach.records] using within
  | succ h ih =>
    cases afterLayout with
    | @branch cs id _ arity ordered range sub =>
      obtain ⟨first,edges,rfl,keys,cap,parts⟩ := before
      refine ⟨first,edges,rfl,keys,cap,refresh_children parts ?_ ?_ ?_⟩
      · intro t ht a b old bound
        obtain ⟨i,hi,rfl⟩ := List.mem_iff_getElem.mp ht
        exact ih old (sub i hi) bound
      · intro t ht e he
        apply within
        change e ∈ BTreeArenaLookup.entries post (.branch id _)
        rw [BTreeArenaLookup.branch_entries]
        exact List.mem_flatMap.mpr ⟨t,ht,he⟩
      · intro i hi e he
        rw [← keys]
        exact range i hi e he

end Vesper.BTreeArenaFences
