import Init.Data.List.Sort.Lemmas
import Init.Data.BitVec.Lemmas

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

noncomputable def insertRun (xs : List α) : List α :=
  xs.foldl (fun buf x => shiftInsert cmp x buf.reverse) []

theorem insert_run_spec (laws : Lawful cmp) (xs : List α) :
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

/-- Branching before the addition implements the clamped run boundary,
including when the unsigned subtraction wraps. -/
theorem run_end_word (start width limit : BitVec 64) :
    (if width ≤ limit - start then start + width else limit) =
      start + (if width < limit - start then width else limit - start) := by
  have finish : start + (limit - start) = limit := by
    rw [BitVec.add_comm, BitVec.sub_add_cancel]
  by_cases shorter : width < limit - start
  · simp [shorter, BitVec.le_of_lt shorter]
  · simp only [shorter, ite_false, finish]
    split
    · rename_i fits
      have same : width = limit - start := BitVec.le_antisymm fits (Nat.le_of_not_lt shorter)
      rw [same, finish]
    · rfl

/-- The caller's index-order invariant rules out wrapping and gives the
same exclusive boundary as the list-level split. -/
theorem run_end_word_toNat (start width limit : BitVec 64) (ordered : start ≤ limit) :
    (if width ≤ limit - start then start + width else limit).toNat =
      start.toNat + min width.toNat (limit.toNat - start.toNat) := by
  have distance := BitVec.toNat_sub_of_le ordered
  have startLe : start.toNat ≤ limit.toNat := ordered
  split
  · rename_i fits
    have widthLe : width.toNat ≤ limit.toNat - start.toNat := by
      rw [← distance]
      exact fits
    have limitFits := limit.isLt
    rw [Nat.min_eq_left widthLe, BitVec.toNat_add_of_lt (by omega)]
  · rename_i clipped
    have widthGe : limit.toNat - start.toNat ≤ width.toNat := by
      have tooWide : ¬ width.toNat ≤ (limit - start).toNat := clipped
      omega
    rw [Nat.min_eq_right widthGe]
    omega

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

-- Deterministic buffer operations for the public stable-sort scheduler. Each
-- call consumes the actual next interval; no execution derivation or choice
-- of run boundaries is required of callers of stableSort_contract.
noncomputable def initialBuffer (width : Nat) (positive : 0 < width)
    (xs : List α) : List α :=
  if xs.length ≤ width then insertRun cmp xs
  else insertRun cmp (xs.take width) ++ initialBuffer width positive (xs.drop width)
termination_by xs.length
decreasing_by simp; omega


-- Execute the extracted source interval and cursor update. Decline malformed
-- schedules so a skipped element or a stalled cursor cannot supply a run.
noncomputable def runInsertions (step : Nat → Nat → Option (Nat × Nat × Nat)) (n lo : Nat)
    (xs : List α) : Option (List α) :=
  match step lo n with
  | none => if lo = n then some xs else none
  | some (start, hi, next) =>
    if _h : start = lo ∧ hi = next ∧ lo < next ∧ next ≤ n then
      (runInsertions step n next (xs.drop (next - lo))).map
        (fun tail => insertRun cmp (xs.take (hi - lo)) ++ tail)
    else none
termination_by n - lo
decreasing_by omega

theorem runInsertions_eq (width : Nat) (positive : 0 < width)
    (step : Nat → Nat → Option (Nat × Nat × Nat))
    (interval : ∀ lo n, step lo n = if lo < n then
      let hi := lo + min width (n - lo)
      some (lo, hi, hi) else none)
    (n lo : Nat) (inRange : lo ≤ n) (xs : List α) (size : xs.length = n - lo) :
    runInsertions cmp step n lo xs = some (initialBuffer cmp width positive xs) := by
  rw [runInsertions, interval]
  by_cases more : lo < n
  · let count := min width (n - lo)
    have advances : lo < lo + count := by dsimp [count]; omega
    have fits : lo + count ≤ n := by dsimp [count]; omega
    have smaller : (xs.drop count).length = n - (lo + count) := by simp [size]; omega
    have tail := runInsertions_eq width positive step interval n (lo + count) fits _ smaller
    simp only [ite_eq_left more, Nat.add_sub_cancel_left, show min width (n - lo) = count from rfl, advances, fits, and_self, dite_true]
    change Option.map _ (runInsertions cmp step n (lo + count) (xs.drop count)) = _
    rw [tail]
    simp only [Option.map_some, Option.some.injEq]
    conv => rhs; rw [initialBuffer]
    split
    · rename_i short
      have allCount : count = xs.length := by dsimp [count]; omega
      simp [allCount, initialBuffer, insertRun]
    · rename_i long
      have full : count = width := by dsimp [count]; omega
      simp [full]
  · have endPos : lo = n := by omega
    have empty : xs = [] := List.length_eq_zero_iff.mp (by omega)
    simp [endPos, empty, initialBuffer, insertRun]
termination_by n - lo
decreasing_by omega

private theorem initialBuffer_steps (width : Nat) (positive : 0 < width) (xs : List α) :
    InitialRuns cmp width xs (initialBuffer cmp width positive xs) := by
  rw [initialBuffer]
  split
  · exact .last ‹_›
  · have full : (xs.take width).length = width := by simp; omega
    simpa using InitialRuns.next full (initialBuffer_steps width positive (xs.drop width))
termination_by xs.length
decreasing_by simp; omega

-- Each merge starts at the first unwritten destination cell. merge_frame
-- establishes that the following destination interval survives its writes.
private noncomputable def passBuffer (width : Nat) (positive : 0 < width)
    (src dst : List α) : List α :=
  if src.length = 0 then []
  else
    let left := src.take width
    let tail := src.drop width
    let right := tail.take width
    let count := left.length + right.length
    mergeInto cmp (dst.take count) 0 left right ++
      passBuffer width positive (tail.drop width) (dst.drop count)
termination_by src.length
decreasing_by simp_wf; omega

private theorem passBuffer_empty {width : Nat} (positive : 0 < width) (dst : List α) :
    passBuffer cmp width positive [] dst = [] := by rw [passBuffer]; simp

private theorem passBuffer_pair {width : Nat} (positive : 0 < width)
    (left right tail dst : List α) (hleft : left.length = width)
    (hright : right.length = width ∨ right.length ≤ width ∧ tail = [])
    (size : dst.length = (left ++ right ++ tail).length) :
    passBuffer cmp width positive (left ++ right ++ tail) dst =
    List.merge left right (leftFirst cmp) ++
      passBuffer cmp width positive tail (dst.drop (left.length + right.length)) := by
  have nonempty : (left ++ right ++ tail).length ≠ 0 := by intro h; simp_all
  have first : (left ++ (right ++ tail)).take width = left := by simp [← hleft]
  have rem : (left ++ (right ++ tail)).drop width = right ++ tail := by simp [← hleft]
  have second : (right ++ tail).take width = right ∧ (right ++ tail).drop width = tail := by
    rcases hright with h | ⟨short, rfl⟩
    · simp [← h]
    · simp [List.take_of_length_le short, List.drop_eq_nil_of_le short]
  have fits : left.length + right.length ≤ dst.length := by simp_all
  have frame := merge_frame cmp left right [] (dst.take (left.length + right.length)) []
    (by simp [Nat.min_eq_left fits])
  simp only [List.nil_append, List.append_nil, List.length_nil] at frame
  rw [passBuffer, ite_eq_right nonempty]
  simp only [List.append_assoc, first, rem, second.1, second.2, frame]

private theorem passBuffer_steps {width : Nat} (positive : 0 < width)
    {xs src : List α} (runs : Runs cmp width xs src) (dst : List α)
    (size : dst.length = src.length) :
    ScheduledPass cmp width xs src (passBuffer cmp width positive src dst) := by
  match runs with
  | .last fits run =>
    have short : src.length ≤ width := (run.size cmp) ▸ fits
    by_cases empty : src = []
    · subst src
      rw [passBuffer_empty]
      exact .tail fits run
    · have frame := merge_frame cmp src [] [] dst [] (by simp [size])
      simp at frame
      rw [passBuffer, ite_eq_right (by simpa using empty)]
      simp only [List.take_of_length_le short, List.drop_eq_nil_of_le short]
      simp [passBuffer_empty, List.take_of_length_le (Nat.le_of_eq size), frame]
      exact .tail fits run
  | .next full l (.last fits r) =>
    rename_i a b left right
    have lsize := (l.size cmp).trans full
    have rsize := Nat.le_trans (Nat.le_of_eq (r.size cmp)) fits
    have eqn := passBuffer_pair cmp positive left right [] dst lsize (.inr ⟨rsize, rfl⟩)
      (by simpa using size)
    simp only [List.append_nil, passBuffer_empty] at eqn
    rw [eqn]
    exact .finalPair full fits l r
  | .next full l (.next full' r rest) =>
    rename_i a left b c right remaining
    have lsize := (l.size cmp).trans full
    have rsize := (r.size cmp).trans full'
    have eqn := passBuffer_pair cmp positive left right remaining dst lsize (.inl rsize)
      (by simpa [List.append_assoc] using size)
    have tailSize : (dst.drop (left.length + right.length)).length = remaining.length := by
      simp_all; omega
    have ih := passBuffer_steps positive rest _ tailSize
    rw [List.append_assoc] at eqn
    rw [eqn]
    simpa [List.append_assoc] using ScheduledPass.pair full full' l r ih
termination_by xs.length
decreasing_by simp_all; omega

-- Swapping live and stale is the two branches of in_scratch. Its final
-- value chooses an already-live slice or a whole-scratch copy into it.
noncomputable def mergeBuffers (n width : Nat) (positive : 0 < width)
    (live stale : List α) : List α :=
  if h : width < n then
    mergeBuffers n (min (2 * width) n) (by omega)
      (passBuffer cmp width positive live stale) live
  else live
termination_by n - width
decreasing_by omega

private theorem mergeBuffers_steps {xs live : List α} {width : Nat} (positive : 0 < width)
    (runs : Runs cmp width xs live) (stale : List α) (size : stale.length = live.length) :
    MergeRuns cmp xs width live (mergeBuffers cmp xs.length width positive live stale) := by
  rw [mergeBuffers]
  split
  · rename_i narrow
    have pass := passBuffer_steps cmp positive runs stale size
    have nextRuns := pass.refines cmp
    have nextSize := nextRuns.size cmp
    have currentSize := runs.size cmp
    have bounded : Runs cmp (min (2 * width) xs.length) xs
        (passBuffer cmp width positive live stale) := by
      by_cases fits : 2 * width ≤ xs.length
      · simpa [Nat.min_eq_left fits] using nextRuns
      · rw [Nat.min_eq_right (by omega)]
        exact .last (Nat.le_refl _) (nextRuns.one cmp (by omega))
    exact .step positive narrow pass
      (mergeBuffers_steps (by omega) bounded live (currentSize.trans nextSize.symm))
  · exact .done (by omega)
termination_by xs.length - width
decreasing_by omega

noncomputable def stableSort (width : Nat) (positive : 0 < width) (xs : List α) : List α :=
  if xs.length < 2 then xs
  else
    let initial := initialBuffer cmp width positive xs
    if xs.length ≤ width then initial
    else match initial.head? with
      | none => initial
      | some first => mergeBuffers cmp xs.length width positive initial
          (List.replicate xs.length first)

-- This theorem consumes just a lawful comparator and the input payloads.
-- In particular the pass schedule, scratch contents and permutation witness
-- are all derived, including the early returns in the public entry point.
theorem stableSort_contract (laws : Lawful cmp) (width : Nat) (positive : 0 < width)
    (xs : List α) : StableResult cmp xs (stableSort cmp width positive xs) := by
  apply StableExecution.contract cmp laws (width := width)
  rw [stableSort]
  split
  · exact .trivial ‹_›
  · have initial := initialBuffer_steps cmp width positive xs
    have runs := initial.refines cmp laws
    have size := runs.size cmp
    split
    · exact .small ‹_› initial
    · dsimp only; split
      · rename_i empty
        have := List.head?_eq_none_iff.mp empty
        simp_all; omega
      · exact .large (by omega) initial (mergeBuffers_steps cmp positive runs _ (by simp [size]))

end Vesper.SortRunComposition

#print axioms Vesper.SortRunComposition.run_end_word
#print axioms Vesper.SortRunComposition.run_end_word_toNat
