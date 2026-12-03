import BTreeComposition

namespace Vesper.BTreeRouting

open BTreeDescent BTreePropagation

variable {K V : Type} (cmp : K → K → Ordering)

abbrev E (K V : Type) := K × V
abbrev Row (K V : Type) := List (E K V) × List (K × List (E K V))

def Below (hi : Option K) (key : K) : Prop :=
  ∀ bound ∈ hi, cmp key bound = .lt

def AtLeast (lo : Option K) (key : K) : Prop :=
  ∀ bound ∈ lo, cmp key bound ≠ .lt

def Above (lo : Option K) (key : K) : Prop :=
  ∀ bound ∈ lo, cmp bound key = .lt

def Within (lo hi : Option K) (entries : List (E K V)) : Prop :=
  ∀ e ∈ entries, AtLeast cmp lo e.1 ∧ Below cmp hi e.1

def Fence (lo hi : Option K) (separator : K) : Prop :=
  Above cmp lo separator ∧ Below cmp hi separator

private theorem lt_le (laws : Laws cmp) {a b c : K}
    (ab : cmp a b = .lt) (bc : cmp b c ≠ .gt) : cmp a c = .lt := by
  apply Classical.byContradiction
  intro no
  exact laws.trans b c a bc (fun h => no ((laws.reverse a c).mpr h)) ((laws.reverse a b).mp ab)

private theorem le_lt (laws : Laws cmp) {a b c : K}
    (ab : cmp a b ≠ .gt) (bc : cmp b c = .lt) : cmp a c = .lt := by
  apply Classical.byContradiction
  intro no
  exact laws.trans c a b (fun h => no ((laws.reverse a c).mpr h)) ab ((laws.reverse b c).mp bc)

private theorem neq_gt_of_lt {a b : K} (h : cmp a b = .lt) : cmp a b ≠ .gt := by simp [h]

def upperOf (hi : Option K) (edges : List (K × List (E K V))) : Option K :=
  match edges with
  | [] => hi
  | (key, _) :: _ => some key

-- Every child lies between its immediate neighboring separators. The
-- separator itself is strictly inside the enclosing node's fences.
inductive Routed (hi : Option K) :
    Option K → List (E K V) → List (K × List (E K V)) → Prop
  | last : Within cmp lo hi child → Routed hi lo child []
  | next : Within cmp lo (some sep) child → Fence cmp lo hi sep →
      Routed hi (some sep) right more → Routed hi lo child ((sep, right) :: more)

private theorem first_child_bounds {lo hi : Option K} {first : List (E K V)} {edges}
    (route : Routed cmp hi lo first edges) : Within cmp lo (upperOf hi edges) first := by
  cases route <;> assumption

theorem replace_first {lo hi : Option K} {old new : List (E K V)} {edges}
    (route : Routed cmp hi lo old edges)
    (bounds : Within cmp lo (upperOf hi edges) new) : Routed cmp hi lo new edges := by
  cases route with
  | last _ => exact .last bounds
  | next _ fence tail => exact .next bounds fence tail

private theorem change_lower {lo lo' hi : Option K} {child : List (E K V)} {edges}
    (route : Routed cmp hi lo child edges)
    (keys : ∀ k, AtLeast cmp lo k → AtLeast cmp lo' k)
    (seps : ∀ k, Above cmp lo k → Above cmp lo' k) : Routed cmp hi lo' child edges := by
  cases route with
  | last b => exact .last (fun e h => ⟨keys _ (b e h).1, (b e h).2⟩)
  | next b fence tail =>
    exact .next (fun e h => ⟨keys _ (b e h).1, (b e h).2⟩) ⟨seps _ fence.1, fence.2⟩ tail

private theorem frame_lower (laws : Laws cmp) {lo hi : Option K} {sep : K}
    {child : List (E K V)} {edges} (fence : Above cmp lo sep)
    (route : Routed cmp hi (some sep) child edges) : Routed cmp hi lo child edges := by
  apply change_lower cmp route
  · intro k key bound member
    have loSep := fence bound member
    have sepK : cmp sep k ≠ .gt := fun gt => key sep (by simp) ((laws.reverse k sep).mpr gt)
    have lt := lt_le cmp laws loSep sepK
    have gt := (laws.reverse _ _).mp lt
    simp [gt]
  · intro k key bound member
    exact lt_le cmp laws (fence bound member) (neq_gt_of_lt cmp (key sep (by simp)))

private theorem upper_trans (laws : Laws cmp) {hi : Option K} {sep key : K}
    (fence : Below cmp hi sep) (lt : cmp key sep = .lt) : Below cmp hi key :=
  fun b hb => lt_le cmp laws lt (neq_gt_of_lt cmp (fence b hb))

private theorem drop_upper {lo hi : Option K} {child : List (E K V)} {edges}
    (r : Routed cmp hi lo child edges) : Routed cmp none lo child edges := by
  induction r with
  | last b => exact .last (fun e he => ⟨(b e he).1, by simp [Below]⟩)
  | next b f _ ih => exact .next b ⟨f.1, by simp [Below]⟩ ih

private theorem drop_bounds {lo hi : Option K} {child : List (E K V)} {edges}
    (r : Routed cmp hi lo child edges) : Routed cmp none none child edges := by
  exact change_lower cmp (drop_upper cmp r) (by simp [AtLeast]) (by simp [Above])

def Whole (lo hi : Option K) (carry : Carry K (E K V)) : Prop :=
  Within cmp lo (some carry.separator) carry.left ∧
  Within cmp (some carry.separator) hi carry.right ∧ Fence cmp lo hi carry.separator

-- The leading represents unmodified children before the split child. It
-- fixes the left fence of the child consumed by this parent.
inductive Prefix (hi : Option K) : Option K → List (List (E K V) × K) → Option K → Prop
  | done : Prefix hi lo [] lo
  | next : Within cmp lo (some sep) child → Fence cmp lo hi sep →
      Prefix hi (some sep) rest focus → Prefix hi lo ((child, sep) :: rest) focus

structure Context (lo hi focus : Option K) (frame : Frame K (E K V)) : Prop where
  leading : Prefix cmp hi lo frame.before focus
  suffix : Routed cmp hi focus [] frame.after
  capacity : frame.before.length + frame.after.length ≤ rowCapacity

theorem prepend_routed {hi lo focus : Option K} {front : List (List (E K V) × K)}
    {child : List (E K V)} {edges} (leading : Prefix cmp hi lo front focus)
    (tail : Routed cmp hi focus child edges) :
    Routed cmp hi lo (prepend front child edges).1 (prepend front child edges).2 := by
  induction leading with
  | done => exact tail
  | next bounds fence _ ih =>
    rw [prepend]
    split
    rename_i result _ equation
    rw [equation] at ih
    exact .next bounds fence (ih tail)

theorem insert_parent_routed (laws : Laws cmp) {lo hi focus : Option K}
    (frame : Frame K (E K V)) (carry : Carry K (E K V))
    (ctx : Context cmp lo hi focus frame)
    (child : Whole cmp focus (upperOf hi frame.after) carry) :
    Routed cmp hi lo (assembled frame carry).1 (assembled frame carry).2 := by
  obtain ⟨front, back⟩ := frame
  obtain ⟨lead, suffix, _⟩ := ctx
  unfold assembled
  apply prepend_routed cmp lead
  obtain ⟨left, right, lower, upper⟩ := child
  have over : Below cmp hi carry.separator := by
    cases suffix with
    | last _ => exact upper
    | next _ fence _ =>
      exact upper_trans cmp laws fence.2 (upper _ (by simp [upperOf]))
  refine .next left ⟨lower, over⟩ ?_
  cases suffix with
  | last _ => exact .last right
  | @next _ sep _ _ _ _ fence suffix =>
    refine .next right ⟨?_, fence.2⟩ suffix
    intro k hk
    have eq : carry.separator = k := by simpa using hk
    subst k
    exact upper sep (by simp [upperOf])

private theorem prepend_length (front : List (List (E K V) × K))
    (child : List (E K V)) (edges : List (K × List (E K V))) :
    (prepend front child edges).2.length = front.length + edges.length := by
  induction front with
  | nil => simp [prepend]
  | cons first front ih =>
    obtain ⟨es, sep⟩ := first
    cases h : prepend front child edges with
    | mk row tail =>
      simp [h] at ih
      simp [prepend, h]
      omega

theorem full_parent_shape {lo hi focus : Option K} {frame : Frame K (E K V)}
    (ctx : Context cmp lo hi focus frame) (carry : Carry K (E K V))
    (overflow : rowCapacity < (assembled frame carry).2.length) :
    (assembled frame carry).2.length = rowCapacity + 1 := by
  have count := prepend_length frame.before carry.left ((carry.separator, carry.right) :: frame.after)
  change (assembled frame carry).2.length = _ at count
  simp only [List.length_cons] at count
  have cap := ctx.capacity
  omega

theorem full_parent_split_widths {lo hi focus : Option K} {frame : Frame K (E K V)}
    (ctx : Context cmp lo hi focus frame) (carry : Carry K (E K V))
    (overflow : rowCapacity < (assembled frame carry).2.length)
    {promoted : K × List (E K V)} {right : List (K × List (E K V))}
    (cut : (assembled frame carry).2.drop splitPivot = promoted :: right) :
    ((assembled frame carry).2.take splitPivot).length = splitPivot ∧
      right.length = splitPivot := by
  have full := full_parent_shape cmp ctx carry overflow
  have suffix := congrArg List.length cut
  simp only [List.length_take, List.length_drop, List.length_cons, full, rowCapacity,
    splitPivot] at suffix ⊢
  omega

theorem split_parent_routed (laws : Laws cmp) {lo hi : Option K}
    {first : List (E K V)} {edges : List (K × List (E K V))}
    {pivot : Nat} {sep : K} {right : List (E K V)} {tail : List (K × List (E K V))}
    (route : Routed cmp hi lo first edges) (cut : edges.drop pivot = (sep, right) :: tail) :
    Routed cmp (some sep) lo first (edges.take pivot) ∧
      Fence cmp lo hi sep ∧ Routed cmp hi (some sep) right tail := by
  induction pivot generalizing lo first edges with
  | zero =>
    simp only [List.drop_zero] at cut
    subst edges
    cases route with
    | next bounds fence tail => exact ⟨.last bounds, fence, tail⟩
  | succ pivot ih =>
    cases route with
    | last b => simp at cut
    | @next _ k _ _ rest b f t =>
      have drop : rest.drop pivot = (sep, right) :: tail := by simpa using cut
      obtain ⟨lhs, promote, rhs⟩ := ih t drop
      have keySep := promote.1 k (by simp)
      have fToSep : Fence cmp lo (some sep) k := ⟨f.1, fun bound member => by
        have eq : sep = bound := by simpa using member
        simpa [eq] using keySep⟩
      have promoted : Fence cmp lo hi sep := ⟨fun bound member =>
        lt_le cmp laws (f.1 bound member) (neq_gt_of_lt cmp keySep), promote.2⟩
      exact ⟨.next b fToSep lhs, promoted, rhs⟩

theorem flatten_bounds (laws : Laws cmp) {lo hi : Option K} {first : List (E K V)} {edges}
    (route : Routed cmp hi lo first edges) :
    Within cmp lo hi (first ++ visits BTreeComposition.leafOnly edges) := by
  induction route with
  | last b => simpa [visits] using b
  | @next low sep child right rest b f t ih =>
    intro e he
    simp only [visits, List.flatMap_cons, BTreeComposition.leafOnly, List.nil_append, List.mem_append] at he
    rcases he with h | (h | h)
    · exact ⟨(b e h).1, upper_trans cmp laws f.2 ((b e h).2 sep (by simp))⟩
    · have hr := ih e (List.mem_append_left _ h)
      have broad := first_child_bounds cmp (frame_lower cmp laws f.1 t)
      exact ⟨(broad e h).1, hr.2⟩
    · have hr := ih e (List.mem_append_right _ (by simpa [visits, BTreeComposition.leafOnly] using h))
      refine ⟨?_, hr.2⟩
      intro k hk
      have sepKey : cmp sep e.1 ≠ .gt := fun gt => hr.1 sep (by simp) ((laws.reverse _ _).mpr gt)
      have lt := lt_le cmp laws (f.1 k hk) sepKey
      simp [(laws.reverse _ _).mp lt]

inductive Path : Option K → Option K → List (Frame K (E K V)) → Prop
  | root : Path none none []
  | parent : Context cmp lo hi focus frame → Path lo hi ancestors →
      Path focus (upperOf hi frame.after) (frame :: ancestors)

-- Exactly the rows written in the propagation loop. A full row writes
-- both halves and continues. A non-full row writes once. Exhausting the
-- stack writes a new root with the promoted separator between its children.
noncomputable def writtenRows : List (Frame K (E K V)) → Carry K (E K V) → List (Row K V)
  | [], carry => [(carry.left, [(carry.separator, carry.right)])]
  | frame :: ancestors, carry =>
    let (first, edges) := assembled frame carry
    if edges.length ≤ rowCapacity then [(first, edges)]
    else
      match edges.drop splitPivot with
      | [] => []
      | (sep, right) :: tail =>
        (first, edges.take splitPivot) :: (right, tail) ::
          writtenRows ancestors ⟨first ++ visits BTreeComposition.leafOnly (edges.take splitPivot),
            sep, right ++ visits BTreeComposition.leafOnly tail⟩

theorem routed_writes (laws : Laws cmp) {lo hi : Option K} {frames : List (Frame K (E K V))}
    (path : Path cmp lo hi frames) (carry : Carry K (E K V)) (child : Whole cmp lo hi carry) :
    ∀ row ∈ writtenRows frames carry, Routed cmp none none row.1 row.2 := by
  induction path generalizing carry with
  | root =>
    intro row found
    simp only [writtenRows, List.mem_singleton] at found
    subst row
    exact .next child.1 child.2.2 (.last child.2.1)
  | @parent lo hi focus frame ancestors ctx path ih =>
    have next := insert_parent_routed cmp laws frame carry ctx child
    generalize e : assembled frame carry = row at next
    obtain ⟨first, edges⟩ := row
    simp only [writtenRows, e]
    split
    · intro row found
      simp only [List.mem_singleton] at found
      subst row
      exact drop_bounds cmp next
    · rename_i full
      cases cut : edges.drop splitPivot with
      | nil =>
        have zero := congrArg List.length cut
        simp [rowCapacity, splitPivot] at full zero
        omega
      | cons pair tail =>
        obtain ⟨sep, right⟩ := pair
        have ⟨leftValid, fence, rightValid⟩ := split_parent_routed cmp laws next cut
        have nextValid : Whole cmp lo hi
            ⟨first ++ visits BTreeComposition.leafOnly (edges.take splitPivot),
              sep, right ++ visits BTreeComposition.leafOnly tail⟩ :=
          ⟨flatten_bounds cmp laws leftValid, flatten_bounds cmp laws rightValid, fence⟩
        intro row inside
        simp only [List.mem_cons] at inside
        rcases inside with rfl | rfl | tailRow
        · exact drop_bounds cmp leftValid
        · exact drop_bounds cmp rightValid
        · exact ih _ nextValid row tailRow

private theorem above_separator_list (laws : Laws cmp) {lo hi : Option K}
    {first : List (E K V)} {edges} (r : Routed cmp hi lo first edges) :
    ∀ k ∈ edges.map Prod.fst, Above cmp lo k := by
  induction r with
  | last _ => simp
  | @next low sep child right rest b fence tail ih =>
    intro k hk
    rcases List.mem_cons.mp hk with rfl | hk
    · exact fence.1
    · intro x hx
      exact lt_le cmp laws (fence.1 x hx) (neq_gt_of_lt cmp (ih k hk sep (by simp)))

theorem separators_ordered (laws : Laws cmp) {lo hi : Option K}
    {first : List (E K V)} {edges} (r : Routed cmp hi lo first edges) :
    (edges.map Prod.fst).Pairwise (fun a b => cmp a b = .lt) := by
  induction r with
  | last _ => simp
  | @next low sep child right rest b fence tail ih =>
    exact List.pairwise_cons.mpr
      ⟨fun k hk => above_separator_list cmp laws tail k hk sep (by simp), ih⟩

private theorem child_lower_list (laws : Laws cmp) {lo hi : Option K}
    {first : List (E K V)} {edges} (r : Routed cmp hi lo first edges) :
    ∀ child ∈ first :: edges.map Prod.snd, ∀ e ∈ child, AtLeast cmp lo e.1 := by
  induction r with
  | last b =>
    intro child h e he
    simp only [List.map_nil, List.mem_singleton] at h
    subst child
    exact (b e he).1
  | @next low sep first right rest b fence tail ih =>
    intro child found e he
    rcases List.mem_cons.mp found with rfl | hr
    · exact (b e he).1
    · intro k hk
      have sepKey : cmp sep e.1 ≠ .gt := fun gt =>
        ih child hr e he sep (by simp) ((laws.reverse _ _).mpr gt)
      have lt := lt_le cmp laws (fence.1 k hk) sepKey
      simp [(laws.reverse _ _).mp lt]

theorem routed_child (laws : Laws cmp) {lo hi : Option K}
    {first : List (E K V)} {edges} (r : Routed cmp hi lo first edges)
    (i : Nat) (bound : i < (first :: edges.map Prod.snd).length)
    (entry : E K V) (found : entry ∈ (first :: edges.map Prod.snd)[i]) :
    ChildRange cmp (edges.map Prod.fst) entry.1 i := by
  induction r generalizing i with
  | last b =>
    have eq : i = 0 := by simpa using bound
    subst i
    simp [ChildRange]
  | @next low sep first right rest b fence tail ih =>
    cases i with
    | zero =>
      have lowKey := (b entry found).2 sep (by simp)
      refine ⟨Nat.zero_le _, ?_⟩
      intro j hj
      have below : cmp entry.1 (((sep, right) :: rest).map Prod.fst)[j] = .lt := by
        cases j with
        | zero => exact lowKey
        | succ j =>
          have inner : j < (rest.map Prod.fst).length := by simpa using hj
          have later := above_separator_list cmp laws tail (rest.map Prod.fst)[j] (List.getElem_mem inner) sep (by simp)
          exact lt_le cmp laws lowKey (neq_gt_of_lt cmp later)
      exact ⟨fun hj => False.elim (Nat.not_lt_zero _ hj), fun hn => False.elim (hn below)⟩
    | succ i =>
      have ri : i < (right :: rest.map Prod.snd).length := by simpa using bound
      have has : entry ∈ (right :: rest.map Prod.snd)[i] := found
      have childFact := ih i ri has
      refine ⟨by simpa using Nat.succ_le_succ childFact.1, ?_⟩
      intro j hj
      cases j with
      | zero =>
        have lower := child_lower_list cmp laws tail _ (List.getElem_mem ri) entry has sep (by simp)
        simp [lower]
      | succ j =>
        have inner : j < (rest.map Prod.fst).length := by simpa using hj
        simpa using childFact.2 j inner

theorem written_row_search (laws : Laws cmp) {lo hi : Option K} {frames : List (Frame K (E K V))}
    (path : Path cmp lo hi frames) (carry : Carry K (E K V)) (child : Whole cmp lo hi carry)
    (row : Row K V) (written : row ∈ writtenRows frames carry)
    (i : Nat) (inside : i < (row.1 :: row.2.map Prod.snd).length)
    (stored : E K V) (member : stored ∈ (row.1 :: row.2.map Prod.snd)[i])
    (query : K) (same : cmp stored.1 query = .eq) :
    childSlot cmp (row.2.map Prod.fst) query = i := by
  have route := routed_writes cmp laws path carry child row written
  exact route_equivalent_key cmp laws (separators_ordered cmp laws route)
    (routed_child cmp laws route i inside stored member) same

theorem leaf_split_routed (laws : Laws cmp) {lo hi : Option K}
    (entries : List (E K V)) (pos : Nat) (entry : E K V)
    (full : entries.length = rowCapacity)
    (oldBounds : Within cmp lo hi entries) (newBounds : AtLeast cmp lo entry.1 ∧ Below cmp hi entry.1)
    (ordered : BTreeComposition.Ordered cmp (BTreeInsertion.splice entries pos entry)) :
    Whole cmp lo hi (BTreeComposition.splitCarry entries pos entry) := by
  let carry := BTreeComposition.splitCarry entries pos entry
  obtain ⟨⟨first, tail, right, sep⟩, smaller, larger⟩ :=
    BTreeComposition.leaf_separator_correct cmp laws entries pos entry full ordered
  change carry.right = first :: tail at right
  change carry.separator = first.1 at sep
  have split : carry.left ++ carry.right = BTreeInsertion.splice entries pos entry := by
    simpa [carry, expand, BTreeComposition.leafOnly] using
      BTreeComposition.leaf_split_expands entries pos entry full
  have inherits : Within cmp lo hi (carry.left ++ carry.right) := by
    rw [split]
    intro e he
    simp only [BTreeInsertion.splice, List.mem_append, List.mem_cons] at he
    rcases he with front | rfl | back
    · exact oldBounds e (List.mem_of_mem_take front)
    · exact newBounds
    · exact oldBounds e (List.mem_of_mem_drop back)
  have live : carry.left ≠ [] := by
    by_cases goesLeft : pos ≤ splitPivot
    · simp [carry, BTreeComposition.splitCarry, goesLeft, BTreeInsertion.splice]
    · intro empty
      change (if pos ≤ splitPivot then BTreeInsertion.splice (entries.take splitPivot) pos entry
        else entries.take splitPivot) = [] at empty
      rw [ite_eq_right goesLeft] at empty
      have len := congrArg List.length empty
      simp only [List.length_take, List.length_nil, full, rowCapacity, splitPivot] at len
      omega
  obtain ⟨last, hlast⟩ := List.exists_mem_of_ne_nil carry.left live
  refine ⟨?_, ?_, ?_, ?_⟩
  · intro e he
    exact ⟨(inherits e (List.mem_append_left _ he)).1, fun k hk => by
      have eq : carry.separator = k := by simpa using hk
      simpa only [← eq] using smaller e he⟩
  · intro e he
    refine ⟨?_, (inherits e (List.mem_append_right _ he)).2⟩
    intro k hk h
    have eq : carry.separator = k := by simpa using hk
    exact larger e he ((laws.reverse _ _).mp (by simpa only [← eq] using h))
  · intro k hk
    have loKey : cmp k last.1 ≠ .gt := fun gt =>
      (inherits last (List.mem_append_left _ hlast)).1 k hk ((laws.reverse _ _).mpr gt)
    exact le_lt cmp laws loKey (smaller last hlast)
  · rw [sep]
    exact (inherits first (List.mem_append_right _ (by simp [right]))).2

private theorem selected_leaf_order {Id : Type} {arena : Arena (K := K) (V := Id)}
    {rows : Nat → Nat → List (E K V)} {key root height leaf frames}
    (descent : BTreeComposition.DescentPath cmp arena rows key root height leaf frames)
    (ordered : BTreeComposition.Ordered cmp (rows root height)) :
    BTreeComposition.Ordered cmp (rows leaf 0) := by
  induction descent with
  | leaf => exact ordered
  | step _ _ _ _ _ _ _ traversal _ ih =>
    unfold BTreeComposition.Ordered at ordered
    rw [traversal, enclose, List.append_assoc] at ordered
    exact ih (List.pairwise_append.mp (List.pairwise_append.mp ordered).2.1).1

-- Supply the old parent contexts along the same recorded stack as the
-- descent model, and the selected leaf's inherited interval. Both the
-- logical traversal update and every rewritten parent's physical routing
-- are then checked over the carry computed from that leaf.
theorem split_insert_routes (laws : Laws cmp) {Id : Type}
    {arena : Arena (K := K) (V := Id)} {rows : Nat → Nat → List (E K V)}
    {key : K} {root height leaf : Nat} {frames : List (Frame K (E K V))}
    {lo hi : Option K} (value : V)
    (descent : BTreeComposition.DescentPath cmp arena rows key root height leaf frames)
    (path : Path cmp lo hi frames) (ordered : BTreeComposition.Ordered cmp (rows root height))
    (full : (rows leaf 0).length = rowCapacity)
    (fresh : ∀ e ∈ rows leaf 0, cmp e.1 key ≠ .eq)
    (physicalKeys : arena.keys leaf = (rows leaf 0).map Prod.fst)
    (oldBounds : Within cmp lo hi (rows leaf 0)) (newBounds : AtLeast cmp lo key ∧ Below cmp hi key) :
    let pos := leafPos cmp (arena.keys leaf) key
    let carry := BTreeComposition.splitCarry (rows leaf 0) pos (key, value)
    BTreeComposition.Ordered cmp (propagate BTreeComposition.leafOnly frames carry) ∧
    ∀ row ∈ writtenRows frames carry,
      (row.2.map Prod.fst).Pairwise (fun a b => cmp a b = .lt) ∧
      ∀ (i : Nat) (inside : i < (row.1 :: row.2.map Prod.snd).length),
        ∀ e ∈ (row.1 :: row.2.map Prod.snd)[i], ∀ query,
          cmp e.1 query = .eq → childSlot cmp (row.2.map Prod.fst) query = i := by
  dsimp only
  have composition := BTreeComposition.split_insert_composition cmp laws value descent ordered full fresh physicalKeys
  refine ⟨composition.2.1, ?_⟩
  have leafSorted : BTreeComposition.Ordered cmp
      (BTreeInsertion.splice (rows leaf 0) (leafPos cmp (arena.keys leaf) key) (key, value)) := by
    rw [physicalKeys]
    exact ordered_leaf_insertion cmp laws _ key value (selected_leaf_order cmp descent ordered) fresh
  have whole := leaf_split_routed cmp laws (rows leaf 0) _ (key, value) full oldBounds newBounds leafSorted
  intro row hr
  have routed := routed_writes cmp laws path _ whole row hr
  exact ⟨separators_ordered cmp laws routed, fun i inside e he query comparable =>
    written_row_search cmp laws path _ whole row hr i inside e he query comparable⟩

end Vesper.BTreeRouting
