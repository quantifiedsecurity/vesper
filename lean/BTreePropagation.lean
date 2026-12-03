import Std

namespace Vesper.BTreePropagation

-- Each child value is its ordered traversal. With emit = fun _ => [], only
-- leaf entries are observable. Emitting a token for each separator also
-- observes every separator and its position between the two child ranges.
structure Frame (K E : Type) where
  before : List (List E × K)
  after : List (K × List E)

structure Carry (K E : Type) where
  left : List E
  separator : K
  right : List E

def visits (emit : K → List E) (edges : List (K × List E)) : List E :=
  edges.flatMap fun (key, child) => emit key ++ child

def expand (emit : K → List E) (carry : Carry K E) : List E :=
  carry.left ++ emit carry.separator ++ carry.right

def enclose (emit : K → List E) (frame : Frame K E) (child : List E) : List E :=
  frame.before.flatMap (fun (xs, key) => xs ++ emit key) ++ child ++ visits emit frame.after

noncomputable def plug (emit : K → List E) : List (Frame K E) → List E → List E
  | [], child => child
  | frame :: ancestors, child => plug emit ancestors (enclose emit frame child)

-- zip the two physical arrays into the leftmost child followed by
-- (separator, right child) edges. The chosen child has already split.
noncomputable def prepend : List (List E × K) → List E → List (K × List E) → List E × List (K × List E)
  | [], first, edges => (first, edges)
  | (child, key) :: rest, first, edges =>
    let (next, tail) := prepend rest first edges
    (child, (key, next) :: tail)

noncomputable def assembled (frame : Frame K E) (carry : Carry K E) :=
  prepend frame.before carry.left ((carry.separator, carry.right) :: frame.after)

private theorem prepend_visits (emit : K → List E) (front : List (List E × K))
    (first : List E) (edges : List (K × List E)) :
    let (head, tail) := prepend front first edges
    head ++ visits emit tail =
      front.flatMap (fun (xs, key) => xs ++ emit key) ++ first ++ visits emit edges := by
  induction front with
  | nil => simp [prepend]
  | cons p rest ih =>
    obtain ⟨child, key⟩ := p
    cases row : prepend rest first edges with
    | mk next tail =>
      simp [row] at ih
      simpa [prepend, row, visits, List.append_assoc] using
        congrArg (fun xs => child ++ emit key ++ xs) ih

private theorem assembled_visits (emit : K → List E) (frame : Frame K E) (carry : Carry K E) :
    let (first, edges) := assembled frame carry
    first ++ visits emit edges = enclose emit frame (expand emit carry) := by
  simpa [assembled, visits, enclose, expand, List.append_assoc] using
    prepend_visits emit frame.before carry.left ((carry.separator, carry.right) :: frame.after)

def rowCapacity : Nat := 16
def splitPivot : Nat := 8

-- The full physical row writes eight separators on the left, promotes the
-- ninth, and writes the remainder on the right. On a non-full row the
-- caller stores the whole row and exits. The empty path installs a new root.
noncomputable def propagate (emit : K → List E) : List (Frame K E) → Carry K E → List E
  | [], carry => expand emit carry
  | frame :: ancestors, carry =>
    let (first, edges) := assembled frame carry
    if edges.length ≤ rowCapacity then plug emit ancestors (first ++ visits emit edges)
    else
      match edges.drop splitPivot with
      | [] => []
      | (key, next) :: rest =>
        propagate emit ancestors ⟨first ++ visits emit (edges.take splitPivot), key,
          next ++ visits emit rest⟩

-- Induct on the actual number of remaining parent frames. No height or
-- split-count bound is needed. The result preserves the exact traversal,
-- including every separator when the observation includes them.
theorem parent_propagation (emit : K → List E) (ancestors : List (Frame K E))
    (carry : Carry K E) :
    propagate emit ancestors carry = plug emit ancestors (expand emit carry) := by
  induction ancestors generalizing carry with
  | nil => rfl
  | cons frame rest ih =>
    generalize row : assembled frame carry = result
    obtain ⟨first, edges⟩ := result
    have eqn := assembled_visits emit frame carry
    simp only [row] at eqn
    simp only [propagate, row, plug]
    split
    · rw [eqn]
    · rename_i full
      cases cut : edges.drop splitPivot with
      | nil =>
        have empty := congrArg List.length cut
        simp [rowCapacity, splitPivot] at full empty
        omega
      | cons edge tail =>
        obtain ⟨key, next⟩ := edge
        dsimp only
        rw [ih, ← eqn]
        congr 1
        have partition := List.take_append_drop splitPivot edges
        have halves := congrArg (visits emit) partition
        simp [visits, cut] at halves
        simp [expand, visits, ← halves, List.append_assoc]

-- Cursor iteration follows these links to the end sentinel (represented
-- by none). Empty leaves are allowed and contribute an empty entry list.
noncomputable def chain (next : I → Option I) : List I → Prop
  | [] => True
  | leaf :: rest => next leaf = rest.head? ∧ chain next rest

private theorem untouched_chain (old new : I → Option I) (leaves : List I)
    (same : ∀ leaf ∈ leaves, new leaf = old leaf) (h : chain old leaves) :
    chain new leaves := by
  induction leaves with
  | nil => trivial
  | cons leaf rest ih =>
    exact ⟨(same leaf (by simp)).trans h.1, ih (fun x hx => same x (by simp [hx])) h.2⟩

theorem cursor_chain_split (old new : I → Option I) (before after : List I)
    (leaf right : I) (was : chain old (before ++ leaf :: after))
    (frame : ∀ x ∈ before ++ after, new x = old x)
    (inserted : new leaf = some right) (resume : new right = old leaf) :
    chain new (before ++ leaf :: right :: after) := by
  induction before with
  | nil =>
    exact ⟨inserted, resume.trans was.1,
      untouched_chain old new after (by simpa using frame) was.2⟩
  | cons first rest ih =>
    refine ⟨?_, ih was.2 (fun x hx => frame x (by simp [hx]))⟩
    rw [frame first (by simp), was.1]
    cases rest <;> rfl

-- Reading every occupied row through the linked list yields the old
-- prefix and suffix surrounding exactly the two replacement rows.
theorem cursor_split_entries (old new : I → List E) (before after : List I)
    (leaf right : I) (frame : ∀ x ∈ before ++ after, new x = old x) :
    (before ++ leaf :: right :: after).flatMap new =
      before.flatMap old ++ new leaf ++ new right ++ after.flatMap old := by
  have same (xs : List I) (h : ∀ x ∈ xs, new x = old x) :
      xs.flatMap new = xs.flatMap old := by
    induction xs with
    | nil => rfl
    | cons x tail ih => simp [h x (by simp), ih (fun y hy => h y (by simp [hy]))]
  simp [same before (fun x hx => frame x (by simp [hx])),
    same after (fun x hx => frame x (by simp [hx])), List.append_assoc]

-- The remainder observed by a cursor consist of the unvisited part of
-- its current row and all following rows. The three equations give the
-- exit, advance and empty-leaf loop steps of settle on a finite chain.
def remaining (rows : List (List E)) (pos : Nat) : List E :=
  match rows with
  | [] => []
  | row :: rest => row.drop pos ++ rest.flatten

theorem cursor_traversal (row : List E) (rest : List (List E)) (pos : Nat) :
    remaining (row :: rest) 0 = (row :: rest).flatten ∧
    (∀ valid : pos < row.length,
      remaining (row :: rest) pos = row[pos] :: remaining (row :: rest) (pos + 1)) ∧
    (row.length ≤ pos → remaining (row :: rest) pos = remaining rest 0) := by
  refine ⟨by simp [remaining], ?_, ?_⟩
  · intro valid
    simp [remaining, ← List.cons_append, List.getElem_cons_drop valid]
  · intro done
    cases rest <;> simp [remaining, List.drop_of_length_le done]

-- Tree shape retains the actual grouping of children, which cannot be
-- recovered from the flattened traversal. A branch with k separators has
-- k+1 children. Each child must have the same certified height.
inductive Shape where
  | leaf (slots : Nat)
  | branch (children : List Shape)

inductive Balanced : Nat → Shape → Prop where
  | leaf (slots : Nat) (fits : slots ≤ rowCapacity) : Balanced 0 (.leaf slots)
  | branch (children : List Shape) (fanout : 2 ≤ children.length ∧ children.length ≤ rowCapacity + 1)
      (levels : ∀ c ∈ children, Balanced h c) : Balanced (h+1) (.branch children)

structure ShapeFrame where
  before : List Shape
  after : List Shape

noncomputable def validPath : Nat → List ShapeFrame → Prop
  | _, [] => True
  | h, f :: rest =>
    1 ≤ f.before.length + f.after.length ∧ f.before.length + f.after.length ≤ rowCapacity ∧
    (∀ c ∈ f.before ++ f.after, Balanced h c) ∧ validPath (h+1) rest

noncomputable def plugShape : List ShapeFrame → Shape → Shape
  | [], child => child
  | f :: rest, child => plugShape rest (.branch (f.before ++ child :: f.after))

noncomputable def growShape : List ShapeFrame → Shape → Shape → Shape
  | [], left, right => .branch [left, right]
  | f :: rest, left, right =>
    let cs := f.before ++ left :: right :: f.after
    if cs.length ≤ rowCapacity + 1 then plugShape rest (.branch cs)
    else growShape rest (.branch (cs.take (splitPivot + 1))) (.branch (cs.drop (splitPivot + 1)))

private theorem plug_balanced (path : List ShapeFrame) (good : validPath h path)
    (child : Shape) (balanced : Balanced h child) :
    Balanced (h + path.length) (plugShape path child) := by
  induction path generalizing h child with
  | nil => exact balanced
  | cons f rest ih =>
    obtain ⟨min, max, others, tail⟩ := good
    have node : Balanced (h+1) (.branch (f.before ++ child :: f.after)) := by
      apply Balanced.branch
      · simp; omega
      · intro c hc
        simp only [List.mem_append, List.mem_cons] at hc
        rcases hc with hc | rfl | hc
        · exact others c (by simp [hc])
        · exact balanced
        · exact others c (by simp [hc])
    simpa [plugShape, Nat.add_assoc, Nat.add_comm 1] using ih tail _ node

-- Every split that reaches the top creates exactly one new level. Stopping
-- in an existing parent leaves the height unchanged. All nodes of the
-- constructed tree satisfy the row capacity and child-count conditions.
theorem balanced_parent_propagation (path : List ShapeFrame) (good : validPath h path)
    (left right : Shape) (hl : Balanced h left) (hr : Balanced h right) :
    let root := growShape path left right
    Balanced (h + path.length) root ∨ Balanced (h + path.length + 1) root := by
  induction path generalizing h left right with
  | nil =>
    apply Or.inr
    apply Balanced.branch
    · simp [rowCapacity]
    · simpa using And.intro hl hr
  | cons f rest ih =>
    obtain ⟨_, max, others, tail⟩ := good
    let cs := f.before ++ left :: right :: f.after
    have len : cs.length = f.before.length + f.after.length + 2 := by simp [cs]; omega
    have levels : ∀ c ∈ cs, Balanced h c := by
      intro c hc
      simp only [cs, List.mem_append, List.mem_cons] at hc
      rcases hc with hc | rfl | rfl | hc
      · exact others c (by simp [hc])
      · exact hl
      · exact hr
      · exact others c (by simp [hc])
    change Balanced _ (if cs.length ≤ rowCapacity + 1 then _ else _) ∨
      Balanced _ (if cs.length ≤ rowCapacity + 1 then _ else _)
    by_cases fits : cs.length ≤ rowCapacity + 1
    · simp only [fits, ↓reduceIte]
      have balanced := plug_balanced rest tail _ (Balanced.branch cs ⟨by omega, fits⟩ levels)
      apply Or.inl
      simpa [cs, Nat.add_assoc, Nat.add_comm 1] using balanced
    · simp only [fits, ↓reduceIte]
      have full : cs.length = rowCapacity + 2 := by omega
      have leftNode : Balanced (h+1) (.branch (cs.take (splitPivot+1))) := by
        apply Balanced.branch
        · simp [splitPivot, full, rowCapacity]
        · exact fun c hc => levels c (List.mem_of_mem_take hc)
      have rightNode : Balanced (h+1) (.branch (cs.drop (splitPivot+1))) := by
        apply Balanced.branch
        · simp [splitPivot, full, rowCapacity]
        · exact fun c hc => levels c (List.mem_of_mem_drop hc)
      simpa [cs, Nat.add_assoc, Nat.add_comm 1] using ih tail _ _ leftNode rightNode

end Vesper.BTreePropagation
