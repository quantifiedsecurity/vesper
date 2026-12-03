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

namespace Vesper.SortRunComposition

variable {α : Type} (cmp : α → α → Ordering)

theorem Run.size {xs out : List α} (h : Run cmp xs out) : out.length = xs.length := by
  induction h with
  | empty => rfl
  | leaf => rfl
  | merge _ _ ihLeft ihRight =>
    rw [List.length_merge, List.length_append, ihLeft, ihRight]

-- An input/output pair for the entire buffer at a pass boundary. Every
-- run before the last has width elements. The last can have fewer.
inductive Runs (width : Nat) : List α → List α → Prop
  | last {xs out} : xs.length ≤ width → Run cmp xs out → Runs width xs out
  | next {xs ys out tail} :
      xs.length = width → Run cmp xs out → Runs width ys tail →
      Runs width (xs ++ ys) (out ++ tail)

theorem Runs.size {width : Nat} {xs out : List α} (h : Runs cmp width xs out) :
    out.length = xs.length := by
  induction h with
  | last _ r => exact r.size cmp
  | next _ r _ ih => simp [r.size cmp, ih]

theorem Runs.one {width : Nat} {xs out : List α}
    (h : Runs cmp width xs out) (fits : xs.length ≤ width) : Run cmp xs out := by
  cases h with
  | last _ r => exact r
  | @next left right leftOut tail full r rest =>
    have noRight : right.length = 0 := by simp only [List.length_append, full] at fits; omega
    have noTail : tail.length = 0 := (rest.size cmp).trans noRight
    have nr := List.length_eq_zero_iff.mp noRight
    have nt := List.length_eq_zero_iff.mp noTail
    simpa [nr, nt] using r

private noncomputable def insertRun (xs : List α) : List α :=
  xs.foldl (fun buf x => shiftInsert cmp x buf.reverse) []

private theorem insert_run_spec (laws : Lawful cmp) (xs : List α) :
    Run cmp xs (insertRun cmp xs) := by
  simpa [insertRun] using insertion_run cmp laws xs (Run.empty (cmp := cmp))

-- Hole is an index into dst and rev is the predecessor sequence at that
-- point, read from right to left. The skipped destination is overwritten.
noncomputable def insertInto (x : α) (dst : List α) (hole : Nat) : List α → List α
  | [] => dst.set hole x
  | y :: rest =>
    if cmp x y = .lt then
      insertInto x (dst.set hole y) (hole - 1) rest
    else dst.set hole x

theorem insertion_frame (x hole : α) (rev pre post : List α) :
    insertInto cmp x (pre ++ rev.reverse ++ hole :: post) (pre.length + rev.length) rev =
      pre ++ shiftInsert cmp x rev ++ post := by
  induction rev generalizing post hole with
  | nil => simp [insertInto, shiftInsert]
  | cons y rest ih =>
    by_cases h : cmp x y = .lt
    · calc
        _ = insertInto cmp x (pre ++ rest.reverse ++ y :: y :: post)
              (pre.length + rest.length) rest := by
            simp [insertInto, h, List.append_assoc, ← List.length_append]
        _ = pre ++ shiftInsert cmp x rest ++ y :: post := ih y (y :: post)
        _ = _ := by simp [shiftInsert, h, List.append_assoc]
    · simp [insertInto, shiftInsert, h, List.append_assoc]

-- During the initial loop, run_end selects this bounded prefix. A
-- completed prefix stays in place while the loop advances to the tail.
inductive InitialRuns (width : Nat) : List α → List α → Prop
  | last {xs} : xs.length ≤ width → InitialRuns width xs (insertRun cmp xs)
  | next {xs ys out} :
      xs.length = width → InitialRuns width ys out →
      InitialRuns width (xs ++ ys) (insertRun cmp xs ++ out)

theorem InitialRuns.refines (laws : Lawful cmp) {width : Nat} {xs out : List α}
    (initial : InitialRuns cmp width xs out) : Runs cmp width xs out := by
  induction initial with
  | last fits => exact .last fits (insert_run_spec cmp laws _)
  | next full _ ih => exact .next full (insert_run_spec cmp laws _) ih

theorem InitialRuns.progress {width : Nat} (positive : 0 < width) (xs : List α) :
    ∃ out, InitialRuns cmp width xs out := by
  by_cases h : xs.length ≤ width
  · exact ⟨_, .last h⟩
  · have full : (xs.take width).length = width := by
      simp [Nat.min_eq_left (by omega : width ≤ xs.length)]
    have shorter : (xs.drop width).length < xs.length := by
      simp only [List.length_drop]
      omega
    obtain ⟨tail, ih⟩ := InitialRuns.progress positive (xs.drop width)
    have runs := InitialRuns.next full ih
    rw [List.take_append_drop] at runs
    exact ⟨_, runs⟩
termination_by xs.length

-- One pass merges consecutive complete runs and handles an unpaired or
-- partially filled tail using the same width boundaries as Runs.
inductive ScheduledPass (width : Nat) : List α → List α → List α → Prop
  | tail {xs out} : xs.length ≤ width → Run cmp xs out → ScheduledPass width xs out out
  | finalPair {xs ys left right} :
      xs.length = width → ys.length ≤ width → Run cmp xs left → Run cmp ys right →
      ScheduledPass width (xs ++ ys) (left ++ right) (List.merge left right (leftFirst cmp))
  | pair {xs ys zs left right rest out} :
      xs.length = width → ys.length = width → Run cmp xs left → Run cmp ys right →
      ScheduledPass width zs rest out →
      ScheduledPass width (xs ++ ys ++ zs) (left ++ right ++ rest)
        (List.merge left right (leftFirst cmp) ++ out)

theorem ScheduledPass.refines {width : Nat} {xs src dst : List α}
    (pass : ScheduledPass cmp width xs src dst) : Runs cmp (2 * width) xs dst := by
  induction pass with
  | tail h r => exact .last (by omega) r
  | finalPair h1 h2 l r =>
    exact .last (by simp only [List.length_append, h1]; omega) (.merge l r)
  | pair h1 h2 l r _ ih =>
    exact .next (by simp only [List.length_append, h1, h2]; omega) (.merge l r) ih

theorem ScheduledPass.exists_of_runs {width : Nat} (positive : 0 < width) {xs src : List α}
    (runs : Runs cmp width xs src) : ∃ dst, ScheduledPass cmp width xs src dst := by
  match runs with
  | .last h r => exact ⟨_, .tail h r⟩
  | .next h1 l (.last h2 r) => exact ⟨_, .finalPair h1 h2 l r⟩
  | .next h1 l (.next h2 r rest) =>
    obtain ⟨dst, pass⟩ := ScheduledPass.exists_of_runs positive rest
    exact ⟨_, by simpa only [List.append_assoc] using ScheduledPass.pair h1 h2 l r pass⟩
termination_by xs.length
decreasing_by
  simp only [List.length_append]
  omega

-- The live buffer alternates between source and scratch. The stale buffer
-- contributes no elements: every pass covers the whole destination. At
-- return the designated live buffer is either already s or copied to s.
inductive MergeRuns (xs : List α) : Nat → List α → List α → Prop
  | done {width live} : xs.length ≤ width → MergeRuns xs width live live
  | step {width live next out} :
      0 < width → width < xs.length → ScheduledPass cmp width xs live next →
      MergeRuns xs (min (2 * width) xs.length) next out →
      MergeRuns xs width live out

theorem MergeRuns.refines {xs : List α} {width : Nat} {live out : List α}
    (runs : Runs cmp width xs live) (steps : MergeRuns cmp xs width live out) :
    Run cmp xs out := by
  induction steps with
  | done fits => exact runs.one cmp fits
  | @step width live next out _ _ pass _ ih =>
    have nextRuns := pass.refines cmp
    by_cases h : 2 * width ≤ xs.length
    · rw [Nat.min_eq_left h] at ih
      exact ih nextRuns
    · rw [Nat.min_eq_right (by omega)] at ih
      exact ih (.last (Nat.le_refl _) (nextRuns.one cmp (by omega)))

theorem MergeRuns.progress {xs : List α} {width : Nat} {live : List α}
    (positive : 0 < width) (runs : Runs cmp width xs live) :
    ∃ out, MergeRuns cmp xs width live out := by
  by_cases h : xs.length ≤ width
  · exact ⟨live, .done h⟩
  · obtain ⟨next, pass⟩ := ScheduledPass.exists_of_runs cmp positive runs
    have nextRuns := pass.refines cmp
    by_cases cap : xs.length ≤ 2 * width
    · refine ⟨next, .step positive (by omega) pass (.done ?_)⟩
      simp [Nat.min_eq_right cap]
    · have changed : Runs cmp (min (2 * width) xs.length) xs next := by
        simpa only [Nat.min_eq_left (by omega : 2 * width ≤ xs.length)] using nextRuns
      obtain ⟨out, rest⟩ := MergeRuns.progress (by omega) changed
      exact ⟨out, .step positive (by omega) pass rest⟩
termination_by xs.length - width
decreasing_by omega

theorem stable_sort_refines (laws : Lawful cmp) {width : Nat} {xs initial out : List α}
    (insertions : InitialRuns cmp width xs initial)
    (merges : MergeRuns cmp xs width initial out) :
    Run cmp xs out :=
  merges.refines cmp (insertions.refines cmp laws)

inductive StableExecution (width : Nat) : List α → List α → Prop
  | trivial {xs} : xs.length < 2 → StableExecution width xs xs
  | small {xs out} :
      xs.length ≤ width → InitialRuns cmp width xs out → StableExecution width xs out
  | large {xs initial out} :
      width < xs.length → InitialRuns cmp width xs initial →
      MergeRuns cmp xs width initial out → StableExecution width xs out

theorem StableExecution.refines (laws : Lawful cmp) {width : Nat} {xs out : List α}
    (run : StableExecution cmp width xs out) : Run cmp xs out := by
  cases run with
  | trivial short =>
    match xs with
    | [] => exact .empty
    | [x] => exact .leaf x
    | _ :: _ :: _ => simp at short; omega
  | small fits initial => exact (initial.refines cmp laws).one cmp fits
  | large _ initial merges => exact stable_sort_refines cmp laws initial merges

private theorem original_positions (xs : List α) :
    (xs.zipIdx.map Prod.snd).Nodup := by
  rw [List.nodup_iff_pairwise_ne, List.pairwise_iff_getElem]
  intro i j hi hj h
  simp [Nat.ne_of_lt h]

-- The two Vesper postconditions in indexed form. The witness lists the
-- input position of the full payload at each output position.
def StableResult (xs out : List α) : Prop :=
    (∀ (i j : Nat) (hi : i < out.length) (hj : j < out.length),
      i < j → cmp out[i] out[j] ≠ .gt) ∧
    ∃ (p : List Nat) (_ : p.length = xs.length) (_ : p.length = out.length), p.Nodup ∧
      (∀ (i : Nat) (hi : i < p.length), ∃ k : p[i] < xs.length,
        out[i]'(by omega) = xs[p[i]]) ∧
      (∀ (i j : Nat) (hi : i < p.length) (hj : j < p.length),
        i < j → cmp (out[i]'(by omega)) (out[j]'(by omega)) = .eq → p[i] < p[j])

theorem stable_contract (laws : Lawful cmp) {xs out : List α} (run : Run cmp xs out) :
    StableResult cmp xs out := by
  constructor
  · intro i j hi hj hij
    exact (leftFirst_iff cmp laws _ _).mp
      ((sorted cmp laws run).rel_getElem_of_lt hi hj hij)
  obtain ⟨tagged, perm, projected, ordered⟩ := origin_witness cmp laws run 0
  have len : tagged.length = out.length := by
    have h := congrArg List.length projected
    simpa using h
  have outLen := run.size cmp
  have payload (i : Nat) (hi : i < tagged.length) :
      out[i]'(len ▸ hi) = tagged[i].1 :=
    (List.getElem_of_eq projected (by simpa using hi)).symm.trans (List.getElem_map _)
  have unique := (perm.map Prod.snd).nodup_iff.mpr (original_positions xs)
  refine ⟨tagged.map Prod.snd, by simpa [len] using outLen, by simpa, unique, ?_, ?_⟩
  · intro i hi
    have htag : i < tagged.length := by simpa using hi
    have mem := perm.mem_iff.mp (List.getElem_mem (l := tagged) htag)
    have hm := List.mk_mem_zipIdx_iff_getElem?.mp mem
    obtain ⟨index, hx⟩ := List.getElem?_eq_some_iff.mp hm
    have hp : (tagged.map Prod.snd)[i] = tagged[i].2 := List.getElem_map _
    have ho := payload i htag
    exact ⟨hp ▸ index, by simpa only [hp, ho, List.get_eq_getElem] using hx.symm⟩
  · intro i j hi hj hij tie
    have hit : i < tagged.length := by simpa using hi
    have hjt : j < tagged.length := by simpa using hj
    have o := ordered.rel_getElem_of_lt hit hjt hij
    have hoi := payload i hit
    have hoj := payload j hjt
    rw [hoi, hoj] at tie
    have reverseTie : cmp tagged[j].1 tagged[i].1 ≠ .lt := by
      intro h
      have forced := (laws.reverse _ _).mp h
      simp [tie] at forced
    have nonstrict : tagged[i].2 ≤ tagged[j].2 := by
      simpa [List.zipIdxLE, leftFirst, tie, reverseTie] using o
    have distinct := (List.nodup_iff_pairwise_ne.mp unique).rel_getElem_of_lt hi hj hij
    exact Nat.lt_of_le_of_ne (by simpa using nonstrict) distinct

theorem StableExecution.contract (laws : Lawful cmp) {width : Nat} {xs out : List α}
    (exec : StableExecution cmp width xs out) : StableResult cmp xs out :=
  stable_contract cmp laws (exec.refines cmp laws)

end Vesper.SortRunComposition
