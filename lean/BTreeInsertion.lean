/- Sequence obligations of CacheBTree.insert and insert_parent in btree_edit.ves.
   Entries may include both keys and value-slot identifiers. This model starts
   from the contents of the occupied rows. Showing that the flat arena reads
   and writes implement these list operations is a separate obligation. -/
import Std

noncomputable section

namespace Vesper.BTreeInsertion

def splice (xs : List α) (pos : Nat) (entry : α) : List α :=
  xs.take pos ++ entry :: xs.drop pos

-- A full leaf is split into two rows before insertion. The boundary itself
-- belongs to the left branch, exactly as in the pos <= 8 case of insert.
def insertSplit (left right : List α) (pos : Nat) (entry : α) : List α :=
  if pos ≤ left.length then splice left pos entry ++ right
  else left ++ splice right (pos - left.length) entry

theorem leaf_split_preserves_bindings (left right : List α) (pos : Nat) (entry : α) :
    insertSplit left right pos entry = splice (left ++ right) pos entry := by
  by_cases h : pos ≤ left.length
  · simp [insertSplit, h, splice, List.take_append_of_le_length h,
      List.drop_append_of_le_length h, List.append_assoc]
  · have g : left.length ≤ pos := by omega
    simp [insertSplit, h, splice, List.take_append, List.drop_append,
      List.take_of_length_le g, List.drop_of_length_le g, List.append_assoc]

-- At the first non-less position, a new key goes strictly between the prefix
-- and the suffix. The value slot travels with its key in the entry type.
theorem ordered_insert {lt : α → α → Prop} (pre post : List α) (entry : α)
    (ordered : (pre ++ post).Pairwise lt)
    (before : ∀ x ∈ pre, lt x entry) (after : ∀ x ∈ post, lt entry x) :
    (pre ++ entry :: post).Pairwise lt := by
  obtain ⟨p, q, cross⟩ := List.pairwise_append.mp ordered
  refine List.pairwise_append.mpr ⟨p, List.pairwise_cons.mpr ⟨after, q⟩, ?_⟩
  intro a ha b hb
  rcases List.mem_cons.mp hb with rfl | hb
  · exact before a ha
  · exact cross a ha b hb

-- leaf_pos scans while the candidate compares Less. In the fresh-binding
-- branch every existing key compares strictly on one side of the new key.
noncomputable def leafPos (lt : α → α → Prop) [DecidableRel lt] (key : α) : List α → Nat
  | [] => 0
  | a :: rest => if lt a key then leafPos lt key rest + 1 else 0

theorem leaf_pos_partitions (lt : α → α → Prop) [DecidableRel lt]
    (trans : ∀ a b c, lt a b → lt b c → lt a c) (key : α) (xs : List α)
    (ordered : xs.Pairwise lt) (fresh : ∀ x ∈ xs, lt x key ∨ lt key x) :
    (∀ x ∈ xs.take (leafPos lt key xs), lt x key) ∧
    (∀ x ∈ xs.drop (leafPos lt key xs), lt key x) := by
  induction xs with
  | nil => simp
  | cons a rest ih =>
    obtain ⟨first, tail⟩ := List.pairwise_cons.mp ordered
    by_cases h : lt a key
    · obtain ⟨before, after⟩ := ih tail (fun x hx => fresh x (List.mem_cons_of_mem _ hx))
      simpa [leafPos, h] using And.intro (And.intro h before) after
    · have ka : lt key a := (fresh a (by simp)).resolve_left h
      simpa [leafPos, h] using
        And.intro ka (fun x hx => trans key a x ka (first x hx))

theorem split_at_leaf_pos_stays_ordered (lt : α → α → Prop) [DecidableRel lt]
    (trans : ∀ a b c, lt a b → lt b c → lt a c) (left right : List α) (key : α)
    (ordered : (left ++ right).Pairwise lt)
    (fresh : ∀ x ∈ left ++ right, lt x key ∨ lt key x) :
    (insertSplit left right (leafPos lt key (left ++ right)) key).Pairwise lt := by
  obtain ⟨before, after⟩ := leaf_pos_partitions lt trans key _ ordered fresh
  rw [leaf_split_preserves_bindings, splice]
  exact ordered_insert _ _ _ (by simpa using ordered) before after

-- These hypotheses are the three quantified K laws on CacheBTree.insert.
-- Strict comparison is transitive even when different representatives compare
-- Equal. Only the fresh-binding branch needs to exclude those representatives.
structure OrderLaws (cmp : K → K → Ordering) : Prop where
  refl : ∀ a, cmp a a = .eq
  reverse : ∀ a b, cmp a b = .lt ↔ cmp b a = .gt
  trans : ∀ a b c, cmp a b ≠ .gt → cmp b c ≠ .gt → cmp a c ≠ .gt

theorem OrderLaws.strict_trans {cmp : K → K → Ordering} (laws : OrderLaws cmp)
    (a b c : K) (ab : cmp a b = .lt) (bc : cmp b c = .lt) : cmp a c = .lt := by
  have cb := (laws.reverse b c).mp bc
  apply Classical.byContradiction
  intro n
  have ca : cmp c a ≠ .gt := fun ca => n ((laws.reverse a c).mpr ca)
  exact laws.trans c a b ca (by simp [ab]) cb

theorem OrderLaws.strict_of_ne {cmp : K → K → Ordering} (laws : OrderLaws cmp)
    (x key : K) (neq : cmp x key ≠ .eq) : cmp x key = .lt ∨ cmp key x = .lt := by
  cases h : cmp x key with
  | lt => exact Or.inl rfl
  | eq => exact False.elim (neq h)
  | gt => exact Or.inr ((laws.reverse key x).mpr h)

theorem fresh_binding_stays_ordered (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    (left right : List K) (key : K)
    (ordered : (left ++ right).Pairwise (fun a b => cmp a b = .lt))
    (fresh : ∀ x ∈ left ++ right, cmp x key ≠ .eq) :
    (insertSplit left right (leafPos (fun a b => cmp a b = .lt) key (left ++ right))
      key).Pairwise (fun a b => cmp a b = .lt) := by
  exact split_at_leaf_pos_stays_ordered _ laws.strict_trans left right key ordered
    (fun x hx => laws.strict_of_ne x key (fresh x hx))

-- Search scans the occupied row with the same comparator as insertion.
-- Every strictly smaller key in the prefix is skipped, then reflexivity
-- stops the scan on the newly inserted entry.
theorem leaf_pos_of_inserted (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    (pre post : List K) (key : K) (before : ∀ x ∈ pre, cmp x key = .lt) :
    leafPos (fun x y => cmp x y = .lt) key (pre ++ key :: post) = pre.length := by
  induction pre with
  | nil => simp [leafPos, laws.refl]
  | cons a rest ih =>
    have head := before a (by simp)
    have tail := ih (fun x hx => before x (by simp [hx]))
    simpa [leafPos, head] using tail

theorem search_after_split_insert (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    (left right : List K) (key : K)
    (ordered : (left ++ right).Pairwise (fun a b => cmp a b = .lt))
    (fresh : ∀ x ∈ left ++ right, cmp x key ≠ .eq) :
    let pos := leafPos (fun a b => cmp a b = .lt) key (left ++ right)
    let rows := insertSplit left right pos key
    rows[leafPos (fun a b => cmp a b = .lt) key rows]? = some key := by
  dsimp only
  let lt := fun a b => cmp a b = .lt
  obtain ⟨before, _⟩ := leaf_pos_partitions lt laws.strict_trans key _ ordered
    (fun x hx => laws.strict_of_ne x key (fresh x hx))
  rw [leaf_split_preserves_bindings, splice, leaf_pos_of_inserted cmp laws _ _ key before,
    List.getElem?_append_right (Nat.le_refl _)]
  simp

-- Splitting an internal row with a promoted separator leaves every separator
-- and every child exactly once and in its original order. The left row has
-- one more child than keys and the promoted separator has no owned child.
theorem internal_split_preserves_rows (keys : List K) (children : List C)
    (pivot : Nat) (inside : pivot < keys.length) :
    keys.take pivot ++ keys[pivot] :: keys.drop (pivot + 1) = keys ∧
    children.take (pivot + 1) ++ children.drop (pivot + 1) = children := by
  constructor
  · rw [List.getElem_cons_drop inside, List.take_append_drop]
  · exact List.take_append_drop _ _

-- An occupied internal row has one leftmost child and one right child per
-- separator. This is child_slot's scan: equality continues into the right
-- child. The child can itself be a lookup on an arbitrarily deep subtree.
noncomputable def route (cmp : K → K → Ordering) (q : K) (first : C) : List (K × C) → C
  | [] => first
  | (sep, child) :: rest =>
    if cmp q sep = .lt then first else route cmp q child rest

-- Before a pivot in a sorted internal row, a query not below the pivot is
-- not below any earlier separator (including comparator-equal representatives).
theorem promote_preserves_route (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    (q : K) (first : C) (left : List (K × C)) (pivot : K) (right : C)
    (rest : List (K × C)) (ordered : ∀ p ∈ left, cmp p.1 pivot = .lt) :
    route cmp q first (left ++ (pivot, right) :: rest) =
      if cmp q pivot = .lt then route cmp q first left else route cmp q right rest := by
  induction left generalizing first with
  | nil => simp [route]
  | cons p ps ih =>
    obtain ⟨sep, child⟩ := p
    have tail := ih child (fun x hx => ordered x (List.mem_cons_of_mem _ hx))
    have before := ordered (sep, child) (by simp)
    by_cases less : cmp q sep = .lt
    · have ltPivot := laws.strict_trans q sep pivot less before
      simp [route, less, ltPivot]
    · simpa [route, less] using tail

abbrev Lookup (K V : Type) := K → Option V

-- A frame is the parent row with the recorded child slot removed. Each
-- preceding child owns the interval below its following separator.
structure SearchFrame (K V : Type) where
  before : List (Lookup K V × K)
  after : List (K × Lookup K V)

noncomputable def routeBefore (cmp : K → K → Ordering) (q : K) (focused : Option V) :
    List (Lookup K V × K) → Option V
  | [] => focused
  | (child, sep) :: rest => if cmp q sep = .lt then child q else routeBefore cmp q focused rest

def SearchFrame.lookup (frame : SearchFrame K V) (cmp : K → K → Ordering)
    (inside : Lookup K V) (q : K) : Option V :=
  routeBefore cmp q ((route cmp q inside frame.after) q) frame.before

-- Check the actual decisions of child_slot up to and including its recorded
-- slot. Equality at the upper boundary routes away from the focused child.
def SearchFrame.reached (frame : SearchFrame K V) (cmp : K → K → Ordering) (q : K) : Bool :=
  frame.before.all (fun p => decide (cmp q p.2 ≠ .lt)) &&
    match frame.after with
    | [] => true
    | (sep, _) :: _ => decide (cmp q sep = .lt)

private theorem route_before_controls (cmp : K → K → Ordering) (q : K)
    (row : List (Lookup K V × K)) (x y : Option V) :
    routeBefore cmp q x row =
      if row.all (fun p => decide (cmp q p.2 ≠ .lt)) then x else routeBefore cmp q y row := by
  induction row with
  | nil => simp [routeBefore]
  | cons p ps ih =>
    rcases p with ⟨child, sep⟩
    by_cases less : cmp q sep = .lt
    · simp [routeBefore, less]
    · change (if cmp q sep = .lt then child q else routeBefore cmp q x ps) =
        if (decide (cmp q sep ≠ .lt) && ps.all (fun p => decide (cmp q p.2 ≠ .lt))) then x
        else (if cmp q sep = .lt then child q else routeBefore cmp q y ps)
      rw [show decide (cmp q sep ≠ .lt) = true from decide_eq_true less, Bool.true_and]
      simpa [less] using ih

theorem SearchFrame.lookup_edit (frame : SearchFrame K V) (cmp : K → K → Ordering)
    (old new : Lookup K V) (q : K) :
    frame.lookup cmp new q =
      if frame.reached cmp q then new q else frame.lookup cmp old q := by
  obtain ⟨before, afterRow⟩ := frame
  cases afterRow with
  | nil =>
    change routeBefore cmp q (new q) before =
      if before.all (fun p => decide (cmp q p.2 ≠ .lt)) && true then new q
      else routeBefore cmp q (old q) before
    simpa only [Bool.and_true] using
      route_before_controls cmp q before (new q) (old q)
  | cons p rest =>
    obtain ⟨sep, child⟩ := p
    change routeBefore cmp q ((if cmp q sep = .lt then new else route cmp q child rest) q) before =
      if before.all (fun p => decide (cmp q p.2 ≠ .lt)) && decide (cmp q sep = .lt) then new q
      else routeBefore cmp q ((if cmp q sep = .lt then old else route cmp q child rest) q) before
    by_cases less : cmp q sep = .lt
    · rw [show decide (cmp q sep = .lt) = true from decide_eq_true less, Bool.and_true]
      simpa [less] using
        route_before_controls cmp q before (new q) (old q)
    · simp [less]

-- Frames are top-down, as recorded by insert. Rebuilding them from the
-- bottom applies lookup at each ancestor to the rebuilt child.
noncomputable def stackLookup (cmp : K → K → Ordering) (frames : List (SearchFrame K V))
    (focus : Lookup K V) : Lookup K V :=
  frames.foldr (fun f child => f.lookup cmp child) focus

theorem search_after_stack_edit (cmp : K → K → Ordering)
    (frames : List (SearchFrame K V)) (old new : Lookup K V) (q : K) :
    stackLookup cmp frames new q =
      if frames.all (fun f => f.reached cmp q) then new q else stackLookup cmp frames old q := by
  induction frames with
  | nil => simp [stackLookup]
  | cons frame parents ih =>
    change frame.lookup cmp (stackLookup cmp parents new) q = _
    rw [frame.lookup_edit cmp (stackLookup cmp parents old)]
    by_cases reached : frame.reached cmp q
    · rw [ite_eq_left reached, ih]
      by_cases rest : parents.all (fun f => f.reached cmp q)
      · simp [reached, rest]
      · have := frame.lookup_edit cmp (stackLookup cmp parents old) (stackLookup cmp parents old) q
        simpa [stackLookup, reached, rest] using this.symm
    · simp [stackLookup, reached]

-- An internal split inserted at any depth routes every query exactly as the
-- previously unbroken row. The right lookup starts at the promoted child.
theorem promote_under_ancestors (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    (frames : List (SearchFrame K V)) (first : Lookup K V)
    (left : List (K × Lookup K V)) (pivot : K) (right : Lookup K V)
    (rest : List (K × Lookup K V)) (ordered : ∀ p ∈ left, cmp p.1 pivot = .lt) :
    stackLookup cmp frames (fun q => (route cmp q first (left ++ (pivot, right) :: rest)) q) =
      stackLookup cmp frames (fun q =>
        if cmp q pivot = .lt then (route cmp q first left) q else (route cmp q right rest) q) := by
  congr 1
  funext q
  rw [promote_preserves_route cmp laws q first left pivot right rest ordered]
  split <;> rfl

-- Compose routing at arbitrary height with the occupied-leaf insertion /
-- readback theorem. Queries reaching the inserted key find its representative.
theorem search_insert_through_ancestors (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    (frames : List (SearchFrame K K)) (left right : List K) (key : K)
    (ordered : (left ++ right).Pairwise (fun a b => cmp a b = .lt))
    (fresh : ∀ x ∈ left ++ right, cmp x key ≠ .eq)
    (path : frames.all (fun f => f.reached cmp key)) :
    let pos := leafPos (fun x y => cmp x y = .lt) key (left ++ right)
    let rows := insertSplit left right pos key
    stackLookup cmp frames (fun q => rows[leafPos (fun x y => cmp x y = .lt) q rows]?) key =
      some key := by
  dsimp only
  rw [search_after_stack_edit cmp frames (fun _ => none), ite_eq_left path]
  exact search_after_split_insert cmp laws left right key ordered fresh


-- Follow the very same separator comparisons to construct the path, retaining
-- concrete node identifiers for descent and lookup functions for the siblings.
noncomputable def selectFrame (cmp : K → K → Ordering) (key : K) (search : C → Lookup K V)
    (first : C) : List (K × C) → C × SearchFrame K V
  | [] => (first, ⟨[], []⟩)
  | (sep, child) :: rest =>
    if cmp key sep = .lt then
      (first, ⟨[], (sep, search child) :: rest.map (fun p => (p.1, search p.2))⟩)
    else
      let (focus, f) := selectFrame cmp key search child rest
      (focus, ⟨(search first, sep) :: f.before, f.after⟩)

theorem selectFrame_follows_route (cmp : K → K → Ordering) (key : K)
    (search : C → Lookup K V) (first : C) (row : List (K × C)) :
    (selectFrame cmp key search first row).1 = route cmp key first row ∧
    (selectFrame cmp key search first row).2.reached cmp key = true := by
  induction row generalizing first with
  | nil => exact ⟨rfl, rfl⟩
  | cons p rest ih =>
    obtain ⟨sep, child⟩ := p
    by_cases less : cmp key sep = .lt
    · simp [selectFrame, route, less, SearchFrame.reached]
    · obtain ⟨chosen, follows⟩ := ih child
      let selected := selectFrame cmp key search child rest
      have eq : selectFrame cmp key search child rest = selected := rfl
      obtain ⟨focus, before, afterRow⟩ := selected
      rw [eq] at chosen follows
      simp only [selectFrame, less, ↓reduceIte, eq, route]
      refine ⟨chosen, ?_⟩
      simp only [SearchFrame.reached, List.all_cons] at follows ⊢
      rw [show decide (cmp key sep ≠ .lt) = true from decide_eq_true less, Bool.true_and]
      exact follows

-- An arena supplies a node's first child and the occupied separator/child
-- pairs. At height zero find_leaf stops and position searches the leaf.
noncomputable def findNode (cmp : K → K → Ordering) (row : C → C × List (K × C))
    (key : K) : Nat → C → C
  | 0, node => node
  | h + 1, node =>
    let (first, children) := row node
    findNode cmp row key h (route cmp key first children)

noncomputable def ancestorStack (cmp : K → K → Ordering) (row : C → C × List (K × C))
    (leaf : C → Lookup K V) (key : K) : Nat → C → List (SearchFrame K V)
  | 0, _ => []
  | h + 1, node =>
    let (first, children) := row node
    let (child, frame) := selectFrame cmp key
      (fun c q => leaf (findNode cmp row q h c) q) first children
    frame :: ancestorStack cmp row leaf key h child

theorem search_reaches_recorded_stack (cmp : K → K → Ordering) (row : C → C × List (K × C))
    (leaf : C → Lookup K V) (key : K) (height : Nat) (root : C) :
    (ancestorStack cmp row leaf key height root).all (fun f => f.reached cmp key) = true := by
  induction height generalizing root with
  | zero => rfl
  | succ height ih =>
    rcases hr : row root with ⟨first, children⟩
    let look := fun (c : C) (q : K) => leaf (findNode cmp row q height c) q
    rcases hs : selectFrame cmp key look first children with ⟨child, f⟩
    have reached := (selectFrame_follows_route cmp key look first children).2
    rw [hs] at reached
    simp only [ancestorStack, hr]
    change ((selectFrame cmp key look first children).2.reached cmp key &&
      (ancestorStack cmp row leaf key height (selectFrame cmp key look first children).1).all
        (fun f => f.reached cmp key)) = true
    rw [hs]
    simp [reached, ih]

theorem find_after_recorded_insert (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    (row : C → C × List (K × C)) (leaf : C → Lookup K K) (height : Nat) (root : C)
    (occupied : C → List K × List K) (key : K)
    (left right : List K) (selected : occupied (findNode cmp row key height root) = (left, right))
    (ordered : (left ++ right).Pairwise (fun a b => cmp a b = .lt))
    (fresh : ∀ x ∈ left ++ right, cmp x key ≠ .eq) :
    let old := occupied (findNode cmp row key height root)
    let pos := leafPos (fun x y => cmp x y = .lt) key (old.1 ++ old.2)
    let updated := insertSplit old.1 old.2 pos key
    stackLookup cmp (ancestorStack cmp row leaf key height root)
      (fun q => updated[leafPos (fun x y => cmp x y = .lt) q updated]?) key = some key := by
  simp only [selected]
  exact search_insert_through_ancestors cmp laws _ left right key ordered fresh
    (search_reaches_recorded_stack cmp row leaf key height root)


private theorem route_map_children (cmp : K → K → Ordering) (q : K) (f : C → D)
    (first : C) (row : List (K × C)) :
    route cmp q (f first) (row.map (fun p => (p.1, f p.2))) = f (route cmp q first row) := by
  induction row generalizing first with
  | nil => rfl
  | cons p rest ih =>
    obtain ⟨sep, child⟩ := p
    by_cases h : cmp q sep = .lt <;> simp [route, h, ih]

-- Reassembling a selected frame with its original child gives the original
-- search for every query, including queries in either untouched sibling range.
theorem selectFrame_lookup (cmp : K → K → Ordering) (key q : K) (search : C → Lookup K V)
    (first : C) (row : List (K × C)) :
    let selected := selectFrame cmp key search first row
    selected.2.lookup cmp (search selected.1) q = search (route cmp q first row) q := by
  induction row generalizing first with
  | nil => rfl
  | cons p rest ih =>
    obtain ⟨sep, child⟩ := p
    by_cases hit : cmp key sep = .lt
    · by_cases less : cmp q sep = .lt
      · simp [selectFrame, SearchFrame.lookup, routeBefore, route, hit, less]
      · simp [selectFrame, SearchFrame.lookup, routeBefore, route, hit, less, route_map_children]
    · rcases hs : selectFrame cmp key search child rest with ⟨focus, frame⟩
      have tail := ih child
      simp only [hs] at tail
      by_cases less : cmp q sep = .lt
      · simp [selectFrame, SearchFrame.lookup, routeBefore, route, hit, less, hs]
      · simpa [selectFrame, SearchFrame.lookup, routeBefore, route, hit, less, hs] using tail

theorem original_stack_lookup (cmp : K → K → Ordering) (row : C → C × List (K × C))
    (leaf : C → Lookup K V) (key q : K) (height : Nat) (root : C) :
    stackLookup cmp (ancestorStack cmp row leaf key height root)
      (leaf (findNode cmp row key height root)) q = leaf (findNode cmp row q height root) q := by
  induction height generalizing root q with
  | zero => rfl
  | succ h ih =>
    rcases hr : row root with ⟨first, children⟩
    let search := fun (c : C) (query : K) => leaf (findNode cmp row query h c) query
    rcases hs : selectFrame cmp key search first children with ⟨focus, frame⟩
    have routed := (selectFrame_follows_route cmp key search first children).1
    rw [hs] at routed
    change focus = route cmp key first children at routed
    have rebuild := selectFrame_lookup cmp key q search first children
    simp only [hs] at rebuild
    simp only [ancestorStack, findNode, hr]
    change (selectFrame cmp key search first children).2.lookup cmp
      (stackLookup cmp (ancestorStack cmp row leaf key h (selectFrame cmp key search first children).1)
        (leaf (findNode cmp row key h (route cmp key first children)))) q =
      search (route cmp q first children) q
    rw [hs, ← routed]
    have pathLookup : stackLookup cmp (ancestorStack cmp row leaf key h focus)
        (leaf (findNode cmp row key h focus)) = search focus := funext (fun x => ih x focus)
    rw [pathLookup]
    exact rebuild

-- The edit's frame condition now relates an updated path to the original
-- find_leaf search, rather than assuming that unrelated leaves are equal.
theorem untouched_search (cmp : K → K → Ordering) (row : C → C × List (K × C))
    (leaf : C → Lookup K V) (key q : K) (height : Nat) (root : C) (updated : Lookup K V)
    (outside : (ancestorStack cmp row leaf key height root).all (fun f => f.reached cmp q) = false) :
    stackLookup cmp (ancestorStack cmp row leaf key height root) updated q =
      leaf (findNode cmp row q height root) q := by
  rw [search_after_stack_edit cmp _ (leaf (findNode cmp row key height root))]
  simp only [outside, Bool.false_eq_true, ↓reduceIte]
  exact original_stack_lookup cmp row leaf key q height root

-- As in position, search stops at the first occupied key that is not less
-- than the query. At that position only comparator equality observes a value.
noncomputable def leafLookup (cmp : K → K → Ordering) (q : K) : List (K × V) → Option V
  | [] => none
  | (head, value) :: tail =>
    match cmp head q with
    | .lt => leafLookup cmp q tail
    | .eq => some value
    | .gt => none

noncomputable def editBinding (cmp : K → K → Ordering) (key : K) (value : V) :
    List (K × V) → List (K × V)
  | [] => [(key, value)]
  | (head, previous) :: tail =>
    match cmp head key with
    | .lt => (head, previous) :: editBinding cmp key value tail
    | .eq => (head, value) :: tail
    | .gt => (key, value) :: (head, previous) :: tail

theorem OrderLaws.eq_reverse {cmp : K → K → Ordering} (laws : OrderLaws cmp)
    {a b : K} (ab : cmp a b = .eq) : cmp b a = .eq := by
  cases h : cmp b a with
  | eq => rfl
  | lt => have := (laws.reverse b a).mp h; simp_all
  | gt => have := (laws.reverse a b).mpr h; simp_all

theorem OrderLaws.equal_left {cmp : K → K → Ordering} (laws : OrderLaws cmp)
    {a b : K} (ab : cmp a b = .eq) (q : K) : cmp a q = cmp b q := by
  have ba := laws.eq_reverse ab
  have nonGt : cmp a q ≠ .gt ↔ cmp b q ≠ .gt :=
    ⟨laws.trans b a q (by simp [ba]), laws.trans a b q (by simp [ab])⟩
  have nonGtRev : cmp q a ≠ .gt ↔ cmp q b ≠ .gt :=
    ⟨fun h => laws.trans q a b h (by simp [ab]), fun h => laws.trans q b a h (by simp [ba])⟩
  have reverseA := laws.reverse a q
  have reverseB := laws.reverse b q
  cases h : cmp a q <;> cases j : cmp b q <;> simp_all

theorem leaf_lookup_after_edit (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    (key q : K) (value : V) (xs : List (K × V)) :
    leafLookup cmp q (editBinding cmp key value xs) =
      if cmp key q = .eq then some value else leafLookup cmp q xs := by
  induction xs with
  | nil => cases h : cmp key q <;> simp [editBinding, leafLookup, h]
  | cons entry tail ih =>
    obtain ⟨a, old⟩ := entry
    cases h : cmp a key with
    | eq =>
      have same := laws.equal_left h q
      cases j : cmp key q <;> simp [editBinding, h, leafLookup, same, j]
    | lt =>
      cases j : cmp a q with
      | lt => simp [editBinding, h, leafLookup, j, ih]
      | eq =>
        have nq : cmp key q ≠ .eq := by
          intro hit
          have := laws.equal_left (laws.eq_reverse hit) a
          have aq := (laws.reverse a key).mp h
          have qa := laws.eq_reverse j
          simp_all
        simp [editBinding, h, leafLookup, j, nq]
      | gt =>
        have nq : cmp key q ≠ .eq := by
          intro hit
          have := laws.equal_left (laws.eq_reverse hit) a
          have qa := (laws.reverse q a).mpr j
          have ka := (laws.reverse a key).mp h
          simp_all
        simp [editBinding, h, leafLookup, j, nq]
    | gt =>
      cases j : cmp key q with
      | lt => simp [editBinding, h, leafLookup, j]
      | eq => simp [editBinding, h, leafLookup, j]
      | gt =>
        have qa := laws.strict_trans q key a ((laws.reverse q key).mpr j) ((laws.reverse key a).mpr h)
        have aq := (laws.reverse q a).mp qa
        simp [editBinding, h, leafLookup, j, aq]


theorem SearchFrame.reached_equiv (frame : SearchFrame K V) (cmp : K → K → Ordering)
    (laws : OrderLaws cmp) {key q : K} (eq : cmp key q = .eq) :
    frame.reached cmp key = frame.reached cmp q := by
  have same : cmp key = cmp q := funext (laws.equal_left eq)
  unfold SearchFrame.reached
  rw [same]

-- The abstract binding map of a tree is an actual comparator-directed search
-- through its rows and then its occupied leaf. An edit affects exactly one
-- comparator class, over all keys, values, heights and arities.
theorem find_value_after_insert (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    (row : C → C × List (K × C)) (occupied : C → List (K × V))
    (root : C) (height : Nat) (key q : K) (value : V) :
    let leaf := fun c k => leafLookup cmp k (occupied c)
    let focus := findNode cmp row key height root
    let frames := ancestorStack cmp row leaf key height root
    stackLookup cmp frames (fun k => leafLookup cmp k (editBinding cmp key value (occupied focus))) q =
      if cmp key q = .eq then some value else leaf (findNode cmp row q height root) q := by
  let leaf := fun c k => leafLookup cmp k (occupied c)
  let focus := findNode cmp row key height root
  let frames := ancestorStack cmp row leaf key height root
  change stackLookup cmp frames _ q = if cmp key q = .eq then some value else leaf _ q
  have original := original_stack_lookup cmp row leaf key q height root
  change stackLookup cmp frames (leaf focus) q = _ at original
  rw [search_after_stack_edit cmp frames (leaf focus)]
  by_cases reached : frames.all (fun f => f.reached cmp q)
  · rw [ite_eq_left reached, leaf_lookup_after_edit cmp laws]
    have focused := search_after_stack_edit cmp frames (leaf focus) (leaf focus) q
    rw [ite_eq_left reached] at focused
    have old : leafLookup cmp q (occupied focus) = leaf (findNode cmp row q height root) q :=
      focused.symm.trans original
    rw [old]
  · have neq : cmp key q ≠ .eq := by
      intro eq
      have fnEq : (fun f : SearchFrame K V => f.reached cmp q) =
          (fun f => f.reached cmp key) := funext (fun f => (f.reached_equiv cmp laws eq).symm)
      apply reached
      rw [fnEq]
      exact search_reaches_recorded_stack cmp row leaf key height root
    simp [reached, neq, original]


-- For a fresh key this edit is the splice at the production leaf_pos. The
-- existing leaf_split_preserves_bindings theorem therefore applies to its
-- (key, value) entries, including the value travelling through a split.
theorem fresh_edit_is_splice (cmp : K → K → Ordering) (key : K) (value : V)
    (xs : List (K × V)) (fresh : ∀ entry ∈ xs, cmp entry.1 key ≠ .eq) :
    editBinding cmp key value xs =
      splice xs (leafPos (fun a b => cmp a b = .lt) key (xs.map Prod.fst)) (key, value) := by
  induction xs with
  | nil => rfl
  | cons p rest ih =>
    obtain ⟨a, old⟩ := p
    have tail := ih (fun x hx => fresh x (List.mem_cons_of_mem _ hx))
    have head := fresh (a, old) (by simp)
    cases h : cmp a key with
    | eq => exact False.elim (head h)
    | gt => simp [editBinding, leafPos, splice, h]
    | lt => simpa [editBinding, leafPos, splice, h] using congrArg ((a, old) :: ·) tail

theorem split_entries_implement_edit (cmp : K → K → Ordering) (key : K) (value : V)
    (left right : List (K × V)) (fresh : ∀ entry ∈ left ++ right, cmp entry.1 key ≠ .eq) :
    insertSplit left right
        (leafPos (fun a b => cmp a b = .lt) key ((left ++ right).map Prod.fst)) (key, value) =
      editBinding cmp key value (left ++ right) := by
  rw [leaf_split_preserves_bindings, fresh_edit_is_splice cmp key value _ fresh]


private theorem leaf_skip_prefix (cmp : K → K → Ordering) (q : K)
    (left right : List (K × V)) (skip : ∀ p ∈ left, cmp p.1 q = .lt) :
    leafLookup cmp q (left ++ right) = leafLookup cmp q right := by
  induction left with
  | nil => rfl
  | cons p ps ih =>
    obtain ⟨a, v⟩ := p
    have h := skip (a, v) (by simp)
    simpa [leafLookup, h] using ih (fun x hx => skip x (List.mem_cons_of_mem _ hx))

private theorem leaf_absent_suffix (cmp : K → K → Ordering) (q : K)
    (left right : List (K × V)) (miss : leafLookup cmp q right = none) :
    leafLookup cmp q (left ++ right) = leafLookup cmp q left := by
  induction left with
  | nil => exact miss
  | cons p ps ih =>
    obtain ⟨a, v⟩ := p
    cases h : cmp a q <;> simp [leafLookup, h, ih]

-- When insert_parent propagates the first key of the new right leaf, search
-- uses child_slot on that separator, so it reads exactly one physical leaf.
-- Its result agrees with searching the concatenated (key, value) entries.
theorem leaf_separator_routes_lookup (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    (left : List (K × V)) (pivot : K) (v : V) (rest : List (K × V)) (q : K)
    (ordered : (left ++ (pivot, v) :: rest).Pairwise (fun a b => cmp a.1 b.1 = .lt)) :
    leafLookup cmp q (left ++ (pivot, v) :: rest) =
      if cmp q pivot = .lt then leafLookup cmp q left else leafLookup cmp q ((pivot, v) :: rest) := by
  have boundary : ∀ p ∈ left, cmp p.1 pivot = .lt :=
    fun p hp => (List.pairwise_append.mp ordered).2.2 p hp (pivot, v) (by simp)
  cases h : cmp q pivot with
  | lt =>
    have greater := (laws.reverse q pivot).mp h
    simpa only [h, ite_true] using leaf_absent_suffix cmp q left ((pivot, v) :: rest)
      (by simp [leafLookup, greater])
  | eq =>
    have skip (p : K × V) (hp : p ∈ left) : cmp p.1 q = .lt := by
      have before := (laws.reverse p.1 pivot).mp (boundary p hp)
      exact (laws.reverse p.1 q).mpr ((laws.equal_left h p.1).trans before)
    simpa [h] using leaf_skip_prefix cmp q left ((pivot, v) :: rest) skip
  | gt =>
    have afterPivot := (laws.reverse pivot q).mpr h
    simpa [h] using leaf_skip_prefix cmp q left ((pivot, v) :: rest)
      (fun p hp => laws.strict_trans p.1 pivot q (boundary p hp) afterPivot)

-- The physical scans in BTreeSearch.leaf_slot and BTreeSearch.child_slot
-- return these first indices. Equality stops a leaf scan and continues a
-- separator scan, including for distinct comparator-equivalent keys.
theorem leaf_slot_is_leaf_pos (cmp : K → K → Ordering) (q : K) (row : List K) :
    row.findIdx (fun x => !decide (cmp x q = .lt)) =
      leafPos (fun a b => cmp a b = .lt) q row := by
  induction row with
  | nil => rfl
  | cons x xs ih =>
    by_cases less : cmp x q = .lt <;> simp [List.findIdx_cons, leafPos, less, ih]

theorem child_slot_selects_route (cmp : K → K → Ordering) (q : K) (first : C)
    (row : List (K × C)) :
    (first :: row.map Prod.snd)[(row.map Prod.fst).findIdx (fun sep => decide (cmp q sep = .lt))]?
      = some (route cmp q first row) := by
  induction row generalizing first with
  | nil => rfl
  | cons p xs ih =>
    obtain ⟨sep, next⟩ := p
    by_cases less : cmp q sep = .lt
    · simp [route, List.findIdx_cons, less]
    · simpa [route, List.findIdx_cons, less] using ih next


-- The flat storage uses a dense identifier in each occupied leaf entry.
-- Resolving that identifier is the final step of get, including for affine
-- values that have neither a comparator nor an equality operation.
private def readId (values : Array V) (id : Option UInt64) : Option V :=
  id.bind (fun slot => values[slot.toNat]?)

private theorem equal_right (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    {a b : K} (equiv : cmp a b = .eq) (x : K) : cmp x a = cmp x b := by
  have lx := laws.equal_left equiv x
  have ax := laws.reverse a x
  have bx := laws.reverse b x
  have xa := laws.reverse x a
  have xb := laws.reverse x b
  cases ha : cmp x a <;> cases hb : cmp x b <;> simp_all

private theorem route_equiv (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    {a b : K} (equiv : cmp a b = .eq) (first : C) (children : List (K × C)) :
    route cmp a first children = route cmp b first children := by
  induction children generalizing first with
  | nil => rfl
  | cons p rest ih =>
    rcases p with ⟨sep, next⟩
    simp [route, laws.equal_left equiv sep, ih]

private theorem node_equiv (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    {a b : K} (equiv : cmp a b = .eq) (row : C → C × List (K × C)) (height : Nat) (root : C) :
    findNode cmp row a height root = findNode cmp row b height root := by
  induction height generalizing root with
  | zero => rfl
  | succ h ih => simp only [findNode, route_equiv cmp laws equiv, ih]

private theorem lookup_equiv (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    {a b : K} (equiv : cmp a b = .eq) (entries : List (K × V)) :
    leafLookup cmp a entries = leafLookup cmp b entries := by
  induction entries with
  | nil => rfl
  | cons p tail ih =>
    rcases p with ⟨key, val⟩
    simp only [leafLookup, equal_right cmp laws equiv key, ih]

noncomputable def findId (cmp : K → K → Ordering) (row : C → C × List (K × C))
    (occupied : C → List (K × UInt64)) (root : C) (height : Nat) (q : K) :=
  leafLookup cmp q (occupied (findNode cmp row q height root))

-- A replacement reuses the value slot the key search found. A fresh insert
-- stores the old arena length in the leaf before looking through the grown
-- arena. Both updates use the same physical operations as the extracted
-- replace_value and push_value workers.
noncomputable def denseInsert (cmp : K → K → Ordering) (row : C → C × List (K × C))
    (occupied : C → List (K × UInt64)) (root : C) (height : Nat)
    (values : Array V) (key : K) (val : V) : Option V × Lookup K V :=
  let search := findId cmp row occupied root height
  match search key with
  | some id =>
    (values[id.toNat]?, fun q => readId (values.setIfInBounds id.toNat val) (search q))
  | none =>
    let leaf := fun c q => leafLookup cmp q (occupied c)
    let focus := findNode cmp row key height root
    let frames := ancestorStack cmp row leaf key height root
    let edited := editBinding cmp key values.size.toUInt64 (occupied focus)
    (none, fun q => readId (values.push val) (stackLookup cmp frames (fun x => leafLookup cmp x edited) q))

theorem dense_insert_readback (cmp : K → K → Ordering) (laws : OrderLaws cmp)
    (row : C → C × List (K × C)) (occupied : C → List (K × UInt64))
    (root : C) (height : Nat) (key q : K) (values : Array V) (reverseKeys : Array K)
    (val : V) (room : values.size < UInt64.size)
    (valid : ∀ k slot, findId cmp row occupied root height k = some slot →
      slot.toNat < values.size ∧ ∃ representative, reverseKeys[slot.toNat]? = some representative ∧
        cmp representative k = .eq) :
    let old := fun k => readId values (findId cmp row occupied root height k)
    let (prev, get) := denseInsert cmp row occupied root height values key val
    prev = old key ∧ get q = if cmp key q = .eq then some val else old q := by
  let search := findId cmp row occupied root height
  change (denseInsert cmp row occupied root height values key val).1 = readId values (search key) ∧ _
  cases hit : search key with
  | none =>
    have edit := find_value_after_insert cmp laws row occupied root height key q values.size.toUInt64
    have word : values.size.toUInt64.toNat = values.size := Nat.mod_eq_of_lt room
    simp only [search] at hit
    simp only [denseInsert, hit, readId, Option.bind_none, edit, true_and]
    by_cases same : cmp key q = .eq
    · simp [same, word]
    · cases found : findId cmp row occupied root height q with
      | none => simp_all [findId]
      | some id =>
        have allocated := (valid q id found).1
        simp [findId] at found
        simp [same, found, Array.getElem?_push, Nat.ne_of_lt allocated]
  | some slot =>
    have ⟨bound, representative, paired, keyEq⟩ := valid key slot hit
    simp only [search] at hit
    simp only [denseInsert, hit, readId, Option.bind_some, true_and]
    by_cases equiv : cmp key q = .eq
    · have route := node_equiv cmp laws equiv row height root
      have same : findId cmp row occupied root height key = findId cmp row occupied root height q := by
        simp only [findId, route, lookup_equiv cmp laws equiv]
      simp [equiv, ← same, hit, Array.getElem?_setIfInBounds_self_of_lt bound]
    · simp only [equiv, ↓reduceIte]
      cases found : findId cmp row occupied root height q with
      | none => rfl
      | some other =>
        have distinct : slot ≠ other := by
          intro eq
          subst other
          obtain ⟨_, rep, sameSlot, related⟩ := valid q slot found
          rw [paired] at sameSlot
          cases sameSlot
          exact equiv ((laws.equal_left (laws.eq_reverse keyEq) q).trans related)
        exact Array.getElem?_setIfInBounds_ne (fun same => distinct (UInt64.toNat_inj.mp same))

end Vesper.BTreeInsertion
