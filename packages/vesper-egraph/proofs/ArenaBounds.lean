namespace Vesper.ArenaCorrespondence
open _root_.Checked.Vesper
open _root_.Checked.Vesper.TableEquations

abbrev BoundarySearch := Array SpanRow → UInt64 → UInt64
abbrev Bounds := Option (UInt64 × UInt64 × UInt64)

def openBounds (find : BoundarySearch) (rs : Array SpanRow) (lo hi : UInt64) : Bounds :=
  let finish := «open_$block_optimizer_window_9» «open_$block_optimizer_window_10»
  let check := «open_$block_optimizer_window_7» «open_$block_optimizer_window_8» finish
  let sentinel := «open_$block_optimizer_window_5» check
  let upper := «open_$block_optimizer_window_6» find check
  let select := «open_$block_optimizer_window_3» find sentinel upper
  let start := «open_$block_optimizer_window_2» select
  «open_optimizer_window» («open_$block_optimizer_window_0» «open_$block_optimizer_window_1» start)
    rs lo hi

def boundsBy (find : BoundarySearch) (rs : Array SpanRow) (lo hi : UInt64) : Bounds :=
  if lo > hi then none else
    let first := find rs lo
    let last := if hi = 18446744073709551615 then rs.size.toUInt64 else find rs (hi + 1)
    if last < first then none else some (first, last, last - first)

theorem bounds_equations (find : BoundarySearch) (rs : Array SpanRow) (lo hi : UInt64) :
    openBounds find rs lo hi = boundsBy find rs lo hi := by
  by_cases top : hi = 18446744073709551615 <;>
    simp [openBounds, boundsBy, Id.run, pure, top, «open_optimizer_window»,
      «open_$block_optimizer_window_0», «open_$block_optimizer_window_1», «open_$block_optimizer_window_2», «open_$block_optimizer_window_3», «open_$block_optimizer_window_5», «open_$block_optimizer_window_6», «open_$block_optimizer_window_7», «open_$block_optimizer_window_8», «open_$block_optimizer_window_9», «open_$block_optimizer_window_10»]

def Searches (find : BoundarySearch) (rs : Array SpanRow) : Prop :=
  ∀ v, ∃ cost, cost ≤ 7 * 64 + 5 ∧ BlockRun startBlock (.entry rs v) cost (find rs v)

theorem searches_exist (rs : Array SpanRow) (fit : rs.size < 2^64) :
    ∃ find, Searches find rs := by
  have ex (v : UInt64) : ∃ b cost, cost ≤ 7 * 64 + 5 ∧
      BlockRun startBlock (.entry rs v) cost b := by
    obtain ⟨cost, b, limit, run, _⟩ := start_trace rs v fit
    exact ⟨b, cost, limit, run⟩
  exact ⟨fun _ v => Classical.choose (ex v), fun v => Classical.choose_spec (ex v)⟩

theorem bounds_fuel (find : BoundarySearch) (rs : Array SpanRow) (lo hi : UInt64)
    (calls : Searches find rs) (n : Nat) (enough : 7 * 64 + 5 ≤ n) :
    «optimizer_window$fuel» (m := Option) (n+8) rs lo hi = some (openBounds find rs lo hi) := by
  have search (v : UInt64) (k : Nat) (le : n ≤ k) :
      «first_row_from$fuel» (m := Option) k rs v = some (find rs v) := by
    obtain ⟨cost, limit, run⟩ := calls v
    exact (start_run_iff k (.entry rs v) _).mpr ⟨cost, by omega, run⟩
  rw [bounds_equations]
  by_cases top : hi = 18446744073709551615 <;>
    simp [boundsBy, «optimizer_window$fuel», «$block_optimizer_window_0$fuel», «$block_optimizer_window_1$fuel», «$block_optimizer_window_2$fuel», «$block_optimizer_window_3$fuel», «$block_optimizer_window_5$fuel», «$block_optimizer_window_6$fuel», «$block_optimizer_window_7$fuel», «$block_optimizer_window_8$fuel», «$block_optimizer_window_9$fuel», «$block_optimizer_window_10$fuel»,
      search _ (n+4) (by omega), search _ (n+3) (by omega), top, pure, bind] <;> split <;> first | rfl | split <;> rfl

theorem bounds_order (find : BoundarySearch) (rs : Array SpanRow)
    (fit : rs.size < 2^64) (sorted : ByStart rs) (calls : Searches find rs)
    (lo hi : UInt64) (order : lo ≤ hi) :
    find rs lo ≤ (if hi = 18446744073709551615 then rs.size.toUInt64 else find rs (hi + 1)) := by
  obtain ⟨_, _, run⟩ := calls lo
  have low := (start_cut _ _ fit sorted run).2
  rw [UInt64.le_iff_toNat_le]
  split
  · rw [show rs.size.toUInt64.toNat = rs.size from Nat.mod_eq_of_lt fit]
    exact low.1
  · rename_i lim
    obtain ⟨_, _, upper⟩ := calls (hi + 1)
    have high := (start_cut _ _ fit sorted upper).2
    by_cases gt : (find rs (hi + 1)).toNat < (find rs lo).toNat
    · have get := Array.getElem?_eq_getElem (xs := rs) (Nat.lt_of_lt_of_le gt low.1)
      have below := (low.2 _ _ get).mp gt
      have above := mt (high.2 _ _ get).mpr (Nat.lt_irrefl _)
      have ne := mt UInt64.toNat_inj.mp lim
      change hi.toNat ≠ 18446744073709551615 at ne
      have top := hi.toNat_lt
      rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_add, show (1 : UInt64).toNat = 1 by rfl,
        Nat.mod_eq_of_lt (by omega)] at above
      rw [UInt64.lt_iff_toNat_lt] at below
      rw [UInt64.le_iff_toNat_le] at order
      omega
    · omega

theorem bounds_checked (a : Window) (fit : a.expressions.size < 2^64)
    (sorted : ByStart a.expressions) (find : BoundarySearch) (calls : Searches find a.expressions)
    (n : Nat) (enough : 7 * 64 + 5 ≤ n) :
    let run := «optimizer_window$fuel» (m := Option) (n+8) a.expressions a.lo a.hi
    (a.lo > a.hi → run = some none) ∧
    (a.lo ≤ a.hi → ∃ first last count, run = some (some (first, last, count)) ∧
      first.toNat + count.toNat = last.toNat ∧
      WindowRuns {a with first := first, count := count}) := by
  dsimp only
  rw [bounds_fuel find _ _ _ calls n enough, bounds_equations]
  constructor
  · intro bad
    simp [boundsBy, bad]
  intro order
  have le := bounds_order find _ fit sorted calls _ _ order
  have reject (x y : UInt64) (h : x ≤ y) : ¬ y < x := by
    rw [UInt64.lt_iff_toNat_lt]
    exact Nat.not_lt_of_ge (UInt64.le_iff_toNat_le.mp h)
  have good : ¬ a.lo > a.hi := reject _ _ order
  rw [boundsBy, ite_eq_right good]
  dsimp only
  rw [ite_eq_right (reject _ _ le)]
  refine ⟨_, _, _, rfl, ?_, ?_⟩
  · rw [UInt64.toNat_sub_of_le _ _ le]
    have := UInt64.le_iff_toNat_le.mp le
    omega
  obtain ⟨cost, _, lower⟩ := calls a.lo
  refine ⟨⟨cost, lower⟩, _, rfl, ?_⟩
  dsimp only
  split
  · rfl
  · obtain ⟨steps, _, high⟩ := calls (a.hi + 1)
    exact ⟨steps, high⟩

theorem emitted_bounds (a : Window) (fit : a.expressions.size < 2^64)
    (sorted : ByStart a.expressions) (n : Nat) (enough : 7 * 64 + 5 ≤ n) :
    let run := «optimizer_window$fuel» (m := Option) (n+8) a.expressions a.lo a.hi
    (a.lo > a.hi → run = some none) ∧
    (a.lo ≤ a.hi → ∃ first last count, run = some (some (first, last, count)) ∧
      first.toNat + count.toNat = last.toNat ∧ last.toNat ≤ a.expressions.size ∧
      WindowRuns {a with first := first, count := count} ∧
      ∀ (j : Nat) (r : SpanRow), a.expressions[j]? = some r →
        (first.toNat ≤ j ∧ j < last.toNat ↔ a.lo ≤ r.start ∧ r.start ≤ a.hi)) := by
  obtain ⟨find, searches⟩ := searches_exist a.expressions fit
  obtain ⟨reject, accept⟩ := bounds_checked a fit sorted find searches n enough
  refine ⟨reject, ?_⟩
  intro order
  obtain ⟨first, last, count, result, size, runs⟩ := accept order
  have exactRows := window_exact {a with first := first, count := count} fit order sorted runs
  dsimp only at exactRows
  rw [size] at exactRows
  exact ⟨first, last, count, result, size, exactRows.1, runs, exactRows.2⟩

end Vesper.ArenaCorrespondence
