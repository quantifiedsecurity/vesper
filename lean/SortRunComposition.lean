import Init.Data.List.Sort.Lemmas

/-! List-level obligations for the runs in `@vesper-std/sort`. A leaf carries
one input element. Nodes merge contiguous runs, including appending a
singleton to an insertion-sorted prefix. The tree can have any shape.
The implementation's slice writes, bounds, and production of these runs
are separate refinement obligations. -/
namespace Vesper.SortRunComposition

variable {α : Type} (cmp : α → α → Ordering)

structure Lawful : Prop where
  refl : ∀ a, cmp a a = .eq
  reverse : ∀ a b, cmp a b = .lt ↔ cmp b a = .gt
  trans : ∀ a b c, cmp a b ≠ .gt → cmp b c ≠ .gt → cmp a c ≠ .gt

-- stable.ves takes the left head unless the right head is strictly less.
def leftFirst (a b : α) : Bool := decide (cmp b a ≠ .lt)

-- View of an in-bounds try_copy_from. The source slice is immutable.
private def copyAt (dst : List α) (pos : Nat) (src : List α) : List α :=
  dst.take pos ++ src ++ dst.drop (pos + src.length)

-- left/right are the unread source intervals. Each nonterminal step
-- applies write_next's proven store and advances the destination cursor.
noncomputable def mergeInto (dst : List α) (pos : Nat) : List α → List α → List α
  | [], right => copyAt dst pos right
  | left, [] => copyAt dst pos left
  | a :: left, b :: right =>
    if leftFirst cmp a b then
      mergeInto (dst.set pos a) (pos + 1) left (b :: right)
    else mergeInto (dst.set pos b) (pos + 1) (a :: left) right
termination_by left right => left.length + right.length

private theorem copy_frame (pre old post src : List α) (h : old.length = src.length) :
    copyAt (pre ++ old ++ post) pre.length src = pre ++ src ++ post := by
  simp [copyAt, List.append_assoc, ← h]

-- The complete destination is specified, including its untouched frame.
-- No initial destination contents or comparison laws are needed here.
theorem merge_frame (left right pre old post : List α)
    (hlen : old.length = left.length + right.length) :
    mergeInto cmp (pre ++ old ++ post) pre.length left right =
      pre ++ List.merge left right (leftFirst cmp) ++ post := by
  match left, right with
  | [], right => simpa [mergeInto] using copy_frame pre old post right (by simpa using hlen)
  | a :: left, [] =>
    simpa [mergeInto] using copy_frame pre old post (a :: left) (by simpa using hlen)
  | a :: left, b :: right =>
    cases old with
    | nil => simp at hlen
    | cons _ tail =>
      by_cases h : leftFirst cmp a b = true
      · have step := merge_frame left (b :: right) (pre ++ [a]) tail post (by simp_all; omega)
        simpa [mergeInto, h, List.append_assoc] using step
      · have step := merge_frame (a :: left) right (pre ++ [b]) tail post (by simp_all; omega)
        simpa [mergeInto, h, List.append_assoc] using step
termination_by left.length + right.length

theorem leftFirst_iff (laws : Lawful cmp) (a b : α) :
    leftFirst cmp a b ↔ cmp a b ≠ .gt := by
  simp only [leftFirst, decide_eq_true_eq]
  exact not_congr (laws.reverse b a)

theorem leftFirst_trans (laws : Lawful cmp) (a b c : α) :
    leftFirst cmp a b → leftFirst cmp b c → leftFirst cmp a c := by
  simpa only [leftFirst_iff cmp laws] using laws.trans a b c

theorem leftFirst_total (laws : Lawful cmp) (a b : α) :
    leftFirst cmp a b || leftFirst cmp b a := by
  simp only [Bool.or_eq_true, leftFirst_iff cmp laws]
  by_cases h : cmp a b = .gt
  · right
    rw [(laws.reverse b a).mpr h]
    decide
  · exact Or.inl h

inductive Run : List α → List α → Prop
  | empty : Run [] []
  | leaf (x : α) : Run [x] [x]
  | merge {xs ys left right} :
      Run xs left → Run ys right →
      Run (xs ++ ys) (List.merge left right (leftFirst cmp))

-- The insertion loop reads the sorted prefix from right to left. Each
-- successful strict comparison shifts its last element to the right.
-- The result is written in forward order, including the final hole write.
noncomputable def shiftInsert (x : α) : List α → List α
  | [] => [x]
  | y :: rest => if cmp x y = .lt then shiftInsert x rest ++ [y]
    else (y :: rest).reverse ++ [x]

private theorem merge_last (le : α → α → Bool) (y x : α) (h : le y x = false)
    (xs : List α) :
    List.merge (xs ++ [y]) [x] le = List.merge xs [x] le ++ [y] := by
  induction xs with
  | nil => simp [h]
  | cons z zs ih =>
    by_cases hz : le z x = true
    · simp [hz, ih]
    · simp [hz]

theorem shiftInsert_eq_merge (laws : Lawful cmp) (x : α) (revPrefix : List α)
    (sorted : revPrefix.reverse.Pairwise (fun a b => leftFirst cmp a b = true)) :
    shiftInsert cmp x revPrefix = List.merge revPrefix.reverse [x] (leftFirst cmp) := by
  induction revPrefix with
  | nil => simp [shiftInsert]
  | cons y rest ih =>
    rw [List.reverse_cons, List.pairwise_append] at sorted
    by_cases h : cmp x y = .lt
    · rw [shiftInsert, ite_eq_left h, List.reverse_cons, merge_last, ih sorted.1]
      simp [leftFirst, h]
    · rw [shiftInsert, ite_eq_right h, List.reverse_cons]
      symm
      apply List.merge_of_le
      intro a b ha hb
      have hbx : b = x := by simpa using hb
      subst b
      have hy : leftFirst cmp y x := by simp [leftFirst, h]
      rcases List.mem_append.mp ha with hr | hs
      · exact leftFirst_trans cmp laws a y x (sorted.2.2 a hr y (by simp)) hy
      · have hay : a = y := by simpa using hs
        simpa [hay] using hy

theorem sorted (laws : Lawful cmp) {xs out : List α} (run : Run cmp xs out) :
    out.Pairwise (fun a b => leftFirst cmp a b = true) := by
  induction run with
  | empty => simp
  | leaf => simp
  | merge _ _ ihLeft ihRight =>
    exact List.pairwise_merge (leftFirst_trans cmp laws) (leftFirst_total cmp laws)
      _ _ ihLeft ihRight

-- Each outer iteration of insertion takes the next item off the unread
-- suffix and inserts it into the prefix processed so far.
theorem insertion_run (laws : Lawful cmp) (remaining : List α) {xs acc : List α}
    (processed : Run cmp xs acc) :
    Run cmp (xs ++ remaining)
      (remaining.foldl (fun buf x => shiftInsert cmp x buf.reverse) acc) := by
  induction remaining generalizing xs acc with
  | nil => simpa using processed
  | cons x rest ih =>
    simp only [List.foldl_cons]
    have hs := sorted cmp laws processed
    have hm : shiftInsert cmp x acc.reverse = List.merge acc [x] (leftFirst cmp) := by
      simpa using shiftInsert_eq_merge cmp laws x acc.reverse (by simpa using hs)
    rw [hm]
    simpa [List.append_assoc] using ih (Run.merge processed (Run.leaf x))

-- A witness retains the full payload and the original position even
-- when cmp identifies distinct values as equal.
theorem origin_witness (laws : Lawful cmp) {xs out : List α} (run : Run cmp xs out)
    (start : Nat) : ∃ tagged : List (α × Nat),
      tagged.Perm (xs.zipIdx start) ∧ tagged.map Prod.fst = out ∧
      tagged.Pairwise (fun a b => List.zipIdxLE (leftFirst cmp) a b = true) := by
  induction run generalizing start with
  | empty => exact ⟨[], by simp, rfl, by simp⟩
  | leaf x => exact ⟨[(x, start)], by simp, rfl, by simp⟩
  | @merge xs ys left right _ _ ihLeft ihRight =>
    obtain ⟨l, lp, lm, ls⟩ := ihLeft start
    obtain ⟨r, rp, rm, rs⟩ := ihRight (start + xs.length)
    refine ⟨List.merge l r (List.zipIdxLE (leftFirst cmp)), ?_, ?_, ?_⟩
    · rw [List.zipIdx_append]
      exact (List.merge_perm_append _).trans (by simpa [Nat.add_comm] using lp.append rp)
    · rw [List.merge_stable, lm, rm]
      intro x y hx hy
      have hl := List.mem_zipIdx (lp.mem_iff.mp hx)
      have hr := List.mem_zipIdx (rp.mem_iff.mp hy)
      omega
    · exact List.pairwise_merge (List.zipIdxLE_trans (leftFirst_trans cmp laws))
        (List.zipIdxLE_total (leftFirst_total cmp laws)) _ _ ls rs

end Vesper.SortRunComposition
