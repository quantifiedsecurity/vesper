namespace Vesper.ArenaCorrespondence
open _root_.Checked.Vesper
open _root_.Checked.Vesper.TableEquations

inductive StartPoint where
  | entry (rows : Array SpanRow) (start : UInt64)
  | init (rows : Array SpanRow) (start : UInt64)
  | test (lo hi : UInt64) (rows : Array SpanRow) (start : UInt64)
  | exit (lo : UInt64) (rows : Array SpanRow)
  | done (lo : UInt64) (rows : Array SpanRow)
  | more (lo hi : UInt64) (rows : Array SpanRow) (start : UInt64)
  | read (lo hi : UInt64) (rows : Array SpanRow) (start : UInt64)
  | next (lo hi : UInt64) (rows : Array SpanRow) (start : UInt64)
  | compare (lo mid : UInt64) (row : SpanRow) (hi : UInt64) (rows : Array SpanRow) (start : UInt64)
  | missing (lo : UInt64) (rows : Array SpanRow)
  | left (mid hi : UInt64) (rows : Array SpanRow) (start : UInt64)
  | right (lo mid : UInt64) (rows : Array SpanRow) (start : UInt64)
  | join (lo hi : UInt64) (rows : Array SpanRow) (start : UInt64)

def startBlock (s : StartPoint) (k : StartPoint → UInt64) : UInt64 :=
  match s with
  | .entry rows start => «open_first_row_from»
      (fun rows start => k (.init rows start)) rows start
  | .init rows start => «open_$block_first_row_from_0»
      (fun lo hi rows start => k (.test lo hi rows start)) rows start
  | .test lo hi rows start => «open_$block_first_row_from_1»
      (fun lo => k (.done lo rows))
      (fun lo hi rows start => k (.more lo hi rows start)) lo hi rows start
  | .exit lo _ => «open_$block_first_row_from_2» lo
  | .done lo rows => «open_$block_first_row_from_3»
      (fun lo => k (.exit lo rows)) lo
  | .more lo hi rows start => «open_$block_first_row_from_4»
      (fun lo hi rows start => k (.read lo hi rows start)) lo hi rows start
  | .read lo hi rows start => «open_$block_first_row_from_5»
      (fun lo mid row hi rows start => k (.compare lo mid row hi rows start))
      (fun lo => k (.missing lo rows)) lo hi rows start
  | .next lo hi rows start => «open_$block_first_row_from_7»
      (fun lo hi rows start => k (.test lo hi rows start)) lo hi rows start
  | .compare lo mid row hi rows start => «open_$block_first_row_from_8»
      (fun mid hi rows start => k (.left mid hi rows start))
      (fun lo mid rows start => k (.right lo mid rows start)) lo mid row hi rows start
  | .missing lo rows => «open_$block_first_row_from_9»
      (fun lo => k (.exit lo rows)) lo
  | .left mid hi rows start => «open_$block_first_row_from_10»
      (fun lo hi rows start => k (.join lo hi rows start)) mid hi rows start
  | .right lo mid rows start => «open_$block_first_row_from_11»
      (fun lo hi rows start => k (.join lo hi rows start)) lo mid rows start
  | .join lo hi rows start => «open_$block_first_row_from_12»
      (fun lo hi rows start => k (.next lo hi rows start)) lo hi rows start

noncomputable def startFuel (n : Nat) (s : StartPoint) : Option UInt64 :=
  match s with
  | .entry rows start => «first_row_from$fuel» n rows start
  | .init rows start => «$block_first_row_from_0$fuel» n rows start
  | .test lo hi rows start => «$block_first_row_from_1$fuel» n lo hi rows start
  | .exit lo rows => «$block_first_row_from_2$fuel» n lo rows
  | .done lo rows => «$block_first_row_from_3$fuel» n lo rows
  | .more lo hi rows start => «$block_first_row_from_4$fuel» n lo hi rows start
  | .read lo hi rows start => «$block_first_row_from_5$fuel» n lo hi rows start
  | .next lo hi rows start => «$block_first_row_from_7$fuel» n lo hi rows start
  | .compare lo mid row hi rows start => «$block_first_row_from_8$fuel» n lo mid row hi rows start
  | .missing lo rows => «$block_first_row_from_9$fuel» n lo rows
  | .left mid hi rows start => «$block_first_row_from_10$fuel» n mid hi rows start
  | .right lo mid rows start => «$block_first_row_from_11$fuel» n lo mid rows start
  | .join lo hi rows start => «$block_first_row_from_12$fuel» n lo hi rows start

def startMid (lo hi : UInt64) := lo + (hi - lo) / 2

theorem start_step_fuel : FuelStep startBlock startFuel := by
  intro n s
  cases s with
  | entry rs v => exact Or.inr ⟨.init rs v, fun _ => rfl, rfl⟩
  | init rs v => exact Or.inr ⟨.test 0 rs.size.toUInt64 rs v, fun _ => rfl, rfl⟩
  | test l h rs v =>
    by_cases stop : h ≤ l
    · refine Or.inr ⟨.done l rs, ?_, ?_⟩
      · intro k
        simp [startBlock, «open_$block_first_row_from_1», Id.run, pure, stop]
      · simp [startFuel, «$block_first_row_from_1$fuel», stop]
    · refine Or.inr ⟨.more l h rs v, ?_, ?_⟩
      · intro k
        simp [startBlock, «open_$block_first_row_from_1», Id.run, pure, stop]
      · simp [startFuel, «$block_first_row_from_1$fuel», stop]
  | exit l rs => exact Or.inl ⟨l, fun _ => rfl, rfl⟩
  | done l rs => exact Or.inr ⟨.exit l rs, fun _ => rfl, rfl⟩
  | more l h rs v => exact Or.inr ⟨.read l h rs v, fun _ => rfl, rfl⟩
  | read l h rs v =>
    cases atMid : rs[(startMid l h).toNat]? with
    | none =>
      refine Or.inr ⟨.missing l rs, ?_, ?_⟩
      · intro k
        simp only [startBlock, «open_$block_first_row_from_5», Id.run, pure, show l + (h - l) / 2 = startMid l h by rfl, atMid]
      · simp only [startFuel, «$block_first_row_from_5$fuel», show l + (h - l) / 2 = startMid l h by rfl, atMid]
    | some r =>
      refine Or.inr ⟨.compare l (startMid l h) r h rs v, ?_, ?_⟩
      · intro k
        simp only [startBlock, «open_$block_first_row_from_5», Id.run, pure, show l + (h - l) / 2 = startMid l h by rfl, atMid]
      · simp only [startFuel, «$block_first_row_from_5$fuel», show l + (h - l) / 2 = startMid l h by rfl, atMid]
  | next l h rs v => exact Or.inr ⟨.test l h rs v, fun _ => rfl, rfl⟩
  | compare l mid row h rs v =>
    by_cases below : row.start < v
    · refine Or.inr ⟨.left mid h rs v, ?_, ?_⟩
      · intro k
        simp [startBlock, «open_$block_first_row_from_8», Id.run, pure, below]
      · simp [startFuel, «$block_first_row_from_8$fuel», below]
    · refine Or.inr ⟨.right l mid rs v, ?_, ?_⟩
      · intro k
        simp [startBlock, «open_$block_first_row_from_8», Id.run, pure, below]
      · simp [startFuel, «$block_first_row_from_8$fuel», below]
  | missing l rs => exact Or.inr ⟨.exit l rs, fun _ => rfl, rfl⟩
  | left mid h rs v => exact Or.inr ⟨.join (mid + 1) h rs v, fun _ => rfl, rfl⟩
  | right l mid rs v => exact Or.inr ⟨.join l mid rs v, fun _ => rfl, rfl⟩
  | join l h rs v => exact Or.inr ⟨.next l h rs v, fun _ => rfl, rfl⟩

private theorem start_alt (v : UInt64) : ∃ w, v ≠ w := by
  by_cases h : v = 0
  · exact ⟨1, by rw [h]; decide⟩
  · exact ⟨0, h⟩

theorem start_run_iff (n : Nat) (s : StartPoint) (v : UInt64) :
    startFuel n s = some v ↔ ∃ cost, cost ≤ n ∧ BlockRun startBlock s cost v := by
  refine block_run_iff start_alt ?_ start_step_fuel n s v
  intro s
  cases s <;> rfl

def ByStart (rows : Array SpanRow) : Prop :=
  ∀ (i j : Nat) (r s : SpanRow), i ≤ j → rows[i]? = some r → rows[j]? = some s → r.start ≤ s.start

def CutAt (rows : Array SpanRow) (v b : UInt64) : Prop :=
  b.toNat ≤ rows.size ∧ ∀ (i : Nat) (r : SpanRow), rows[i]? = some r → (i < b.toNat ↔ r.start < v)

theorem start_halves (lo hi : UInt64) (n : Nat)
    (lt : lo < hi) (width : hi.toNat - lo.toNat < 2^(n+1)) :
    lo.toNat ≤ (startMid lo hi).toNat ∧ (startMid lo hi).toNat < hi.toNat ∧
    (startMid lo hi + 1).toNat = (startMid lo hi).toNat + 1 ∧
    hi.toNat - (startMid lo hi + 1).toNat < 2^n ∧
    (startMid lo hi).toNat - lo.toNat < 2^n := by
  have small := UInt64.lt_iff_toNat_lt.mp lt
  have top := hi.toNat_lt
  rw [Nat.pow_succ] at width
  have eq : (startMid lo hi).toNat = lo.toNat + (hi.toNat - lo.toNat) / 2 := by
    rw [startMid, UInt64.toNat_add, UInt64.toNat_div, UInt64.toNat_sub_of_le _ _
      (UInt64.le_iff_toNat_le.mpr (by omega))]
    change (_ + _ / 2) % 2^64 = _
    rw [Nat.mod_eq_of_lt (by omega)]
  rw [UInt64.toNat_add, eq, show (1 : UInt64).toNat = 1 by rfl, Nat.mod_eq_of_lt (by omega)]
  omega

private theorem start_range (rs : Array SpanRow) (v : UInt64) (n : Nat) (l h : UInt64)
    (ord : l.toNat ≤ h.toNat) (fit : h.toNat ≤ rs.size)
    (width : h.toNat - l.toNat < 2^n)
    (before : ByStart rs → ∀ (j : Nat) (r : SpanRow), j < l.toNat → rs[j]? = some r → r.start < v)
    (after : ByStart rs → ∀ (j : Nat) (r : SpanRow), h.toNat ≤ j → rs[j]? = some r → v ≤ r.start) :
    ∃ cost b, cost ≤ 7 * n + 3 ∧ BlockRun startBlock (.test l h rs v) cost b ∧
      b.toNat ≤ rs.size ∧ (ByStart rs → CutAt rs v b) := by
    by_cases stop : h ≤ l
    · have eq := UInt64.le_iff_toNat_le.mp stop
      refine ⟨3, l, by omega, .jump (t := .done l rs) ?_
        (.jump (t := .exit l rs) (fun _ => rfl) (.done (fun _ => rfl))),
        by omega, fun sorted => ⟨by omega, ?_⟩⟩
      · intro k
        simp [startBlock, «open_$block_first_row_from_1», stop, Id.run, pure]
      · intro i r read
        refine ⟨fun lt => before sorted i r lt read, ?_⟩
        intro rowLt
        by_cases earlier : i < l.toNat
        · exact earlier
        · have later := UInt64.le_iff_toNat_le.mp (after sorted i r (by omega) read)
          have := UInt64.lt_iff_toNat_lt.mp rowLt
          omega
    have lt := mt UInt64.le_iff_toNat_le.mpr stop
    cases n with
    | zero => simp at width; omega
    | succ n =>
      obtain ⟨lower, upper, inc, wleft, wright⟩ :=
        start_halves l h n (UInt64.lt_iff_toNat_lt.mpr (by omega)) width
      let mid := startMid l h
      let row := rs[mid.toNat]'(by unfold mid; omega)
      have get : rs[mid.toNat]? = some row := Array.getElem?_eq_getElem _
      have go : ∀ k, startBlock (.test l h rs v) k = k (.more l h rs v) := by
        intro k
        simp [startBlock, «open_$block_first_row_from_1», stop, Id.run, pure]
      have read : ∀ k, startBlock (.read l h rs v) k = k (.compare l mid row h rs v) := by
        intro k
        simp only [startBlock, «open_$block_first_row_from_5», Id.run, pure,
          show l + (h - l) / 2 = mid by rfl, get]
      by_cases smaller : row.start < v
      · have next : ByStart rs → ∀ (j : Nat) (r : SpanRow), j < (mid + 1).toNat →
            rs[j]? = some r → r.start < v := by
          intro sorted j r ltj lookup
          have le := sorted j mid.toNat r row (by unfold mid at *; omega) lookup get
          exact UInt64.lt_iff_toNat_lt.mpr
            (Nat.lt_of_le_of_lt (UInt64.le_iff_toNat_le.mp le) (UInt64.lt_iff_toNat_lt.mp smaller))
        obtain ⟨n', b, bound, run, top, cut⟩ :=
          start_range rs v n (mid + 1) h (by unfold mid; omega) fit wleft next after
        refine ⟨n' + 7, b, by omega, .jump go (.jump (fun _ => rfl) (.jump read
          (.jump (t := .left mid h rs v) ?_ (.jump (t := .join (mid + 1) h rs v)
          (fun _ => rfl) (.jump (t := .next (mid + 1) h rs v) (fun _ => rfl)
          (.jump (fun _ => rfl) run)))))), top, cut⟩
        intro k
        simp [startBlock, «open_$block_first_row_from_8», Id.run, pure, smaller]
      · have next : ByStart rs → ∀ (j : Nat) (r : SpanRow), mid.toNat ≤ j →
            rs[j]? = some r → v ≤ r.start := by
          intro sorted j r ge lookup
          have le := UInt64.le_iff_toNat_le.mp (sorted mid.toNat j row r ge get lookup)
          have h := mt UInt64.lt_iff_toNat_lt.mpr smaller
          exact UInt64.le_iff_toNat_le.mpr (by omega)
        obtain ⟨n', b, bound, run, top, cut⟩ :=
          start_range rs v n l mid lower (by unfold mid; omega) wright before next
        refine ⟨n' + 7, b, by omega, .jump go (.jump (fun _ => rfl) (.jump read
          (.jump (t := .right l mid rs v) ?_ (.jump (t := .join l mid rs v)
          (fun _ => rfl) (.jump (t := .next l mid rs v) (fun _ => rfl)
          (.jump (fun _ => rfl) run)))))), top, cut⟩
        intro k
        simp [startBlock, «open_$block_first_row_from_8», Id.run, pure, smaller]
termination_by n

theorem start_trace (rs : Array SpanRow) (v : UInt64) (fits : rs.size < 2^64) :
    ∃ cost b, cost ≤ 7 * 64 + 5 ∧ BlockRun startBlock (.entry rs v) cost b ∧
      b.toNat ≤ rs.size ∧ (ByStart rs → CutAt rs v b) := by
  have size : rs.size.toUInt64.toNat = rs.size := Nat.mod_eq_of_lt fits
  obtain ⟨n, b, bound, run, top, cut⟩ :=
    start_range rs v 64 0 rs.size.toUInt64 (by simp) (by omega)
      (by omega) (by simp) (by
        intro _ i r upper lookup
        have := (Array.getElem?_eq_some_iff.mp lookup).1
        omega)
  exact ⟨n + 2, b, by omega, .jump (t := .init rs v) (fun _ => rfl)
    (.jump (fun _ => rfl) run), top, cut⟩

theorem start_cut (rs : Array SpanRow) (v : UInt64) (fits : rs.size < 2^64)
    (sorted : ByStart rs) {cost : Nat} {b : UInt64}
    (run : BlockRun startBlock (.entry rs v) cost b) :
    cost ≤ 7 * 64 + 5 ∧ CutAt rs v b := by
  obtain ⟨n, out, bound, found, _, cut⟩ := start_trace rs v fits
  obtain ⟨rfl, rfl⟩ := block_run_unique start_alt run found
  exact ⟨bound, cut sorted⟩

theorem start_companion (rs : Array SpanRow) (v : UInt64) (fits : rs.size < 2^64) :
    ∃ b, startFuel (7 * 64 + 5) (.entry rs v) = some b ∧
      b.toNat ≤ rs.size ∧ (ByStart rs → CutAt rs v b) := by
  obtain ⟨n, out, bound, found, top, cut⟩ := start_trace rs v fits
  exact ⟨out, (start_run_iff ..).mpr ⟨n, bound, found⟩, top, cut⟩

/-- Inputs to optimizer_rows_spelling's scan. The two bounds are supplied by
the actual first_row_from executable; the upper sentinel bypasses the second
search. This predicate is the caller-side composition, not an assumption
about the correctness, coverage or sortedness of either result. -/
def WindowRuns (a : Window) : Prop :=
  (∃ n, BlockRun startBlock (.entry a.expressions a.lo) n a.first) ∧
  ∃ last, a.count = last - a.first ∧
    if a.hi = 18446744073709551615 then last = a.expressions.size.toUInt64
    else ∃ n, BlockRun startBlock (.entry a.expressions (a.hi + 1)) n last

theorem window_exists (a : Window) (fit : a.expressions.size < 2^64) :
    ∃ first count, WindowRuns {a with first := first, count := count} := by
  obtain ⟨n, first, _, lower, _, _⟩ := start_trace a.expressions a.lo fit
  by_cases limit : a.hi = 18446744073709551615
  · refine ⟨first, a.expressions.size.toUInt64 - first, ⟨n, lower⟩,
      a.expressions.size.toUInt64, rfl, ?_⟩
    simp [limit]
  · obtain ⟨k, last, _, upper, _, _⟩ := start_trace a.expressions (a.hi + 1) fit
    refine ⟨first, last - first, ⟨n, lower⟩, last, rfl, ?_⟩
    exact (ite_eq_right limit).symm ▸ (show ∃ k, BlockRun startBlock
      (.entry a.expressions (a.hi + 1)) k last from ⟨k, upper⟩)

theorem window_exact (a : Window) (fit : a.expressions.size < 2^64)
    (order : a.lo ≤ a.hi) (sorted : ByStart a.expressions) (runs : WindowRuns a) :
    a.first.toNat + a.count.toNat ≤ a.expressions.size ∧
    ∀ (j : Nat) (r : SpanRow), a.expressions[j]? = some r →
      (a.first.toNat ≤ j ∧ j < a.first.toNat + a.count.toNat ↔
       a.lo ≤ r.start ∧ r.start ≤ a.hi) := by
  obtain ⟨⟨_, low⟩, last, dist, high⟩ := runs
  have lower := (start_cut _ _ fit sorted low).2
  have upper : last.toNat ≤ a.expressions.size ∧
      ∀ (j : Nat) (r : SpanRow), a.expressions[j]? = some r →
        (j < last.toNat ↔ r.start ≤ a.hi) := by
    split at high
    · rename_i lim
      rw [high, show a.expressions.size.toUInt64.toNat = a.expressions.size from Nat.mod_eq_of_lt fit]
      refine ⟨Nat.le_refl _, ?_⟩
      intro j r get
      have bound := (Array.getElem?_eq_some_iff.mp get).1
      have top := r.start.toNat_lt
      rw [lim, UInt64.le_iff_toNat_le]
      change j < a.expressions.size ↔ r.start.toNat ≤ 18446744073709551615
      omega
    · rename_i lim
      obtain ⟨_, upper⟩ := high
      have cut := (start_cut _ _ fit sorted upper).2
      refine ⟨cut.1, ?_⟩
      intro j r get
      have top := a.hi.toNat_lt
      have ne := mt UInt64.toNat_inj.mp lim
      change a.hi.toNat ≠ 18446744073709551615 at ne
      rw [cut.2 j r get, UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le, UInt64.toNat_add,
        show (1 : UInt64).toNat = 1 by rfl, Nat.mod_eq_of_lt (by omega)]
      omega
  have ordered : a.first.toNat ≤ last.toNat := by
    by_cases gt : last.toNat < a.first.toNat
    · have bound := Nat.lt_of_lt_of_le gt lower.1
      have get := Array.getElem?_eq_getElem (xs := a.expressions) bound
      have below := (lower.2 _ _ get).mp gt
      have above := mt (upper.2 _ _ get).mpr (Nat.lt_irrefl _)
      simp only [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le] at below above order
      omega
    · omega
  have count : a.first.toNat + a.count.toNat = last.toNat := by
    rw [dist, UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr ordered)]
    omega
  rw [count]
  refine ⟨upper.1, ?_⟩
  intro j r get
  rw [upper.2 _ _ get]
  have start := lower.2 _ _ get
  simp only [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le] at start ⊢
  omega

theorem window_complete (a : Window) (fit : a.expressions.size < 2^64)
    (order : a.lo ≤ a.hi) (sorted : ByStart a.expressions) (runs : WindowRuns a)
    (m : Array Bool) (fuel : Nat) :
    (∃ c t, checkerFuel fuel (.entry a #[] m) = some (true, c, t)) ↔
      5 * a.count.toNat + 4 ≤ fuel := by
  have bound := (window_exact a fit order sorted runs).1
  have present : Present a 0 := by
    intro j _ lt
    have := UInt64.lt_iff_toNat_lt.mp lt
    rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
    exact ⟨_, Array.getElem?_eq_getElem (by omega)⟩
  rw [checker_completion, and_iff_right present]

def WorldWord (a : Window) (s e : UInt32) : Prop :=
  ∃ (i : Nat) (r : SpanRow), a.expressions[i]? = some r ∧
    r.start.toNat = a.lo.toNat + s.toNat ∧ r.end.toNat = a.lo.toNat + e.toNat ∧
    r.end ≤ a.hi ∧ a.skip[i - a.first.toNat]?.getD false = false ∧ NamedWord a r.ty

theorem window_word (a : Window) (fit : a.expressions.size < 2^64)
    (order : a.lo ≤ a.hi) (sorted : ByStart a.expressions) (runs : WindowRuns a)
    (s e : UInt32) (well : s ≤ e) (limit : a.lo.toNat + e.toNat < 2^64) :
    Seen a 0 s e ↔ WorldWord a s e := by
  obtain ⟨bound, rows⟩ := window_exact a fit order sorted runs
  rw [checker_absolute a s e (by omega) limit]
  constructor
  · rintro ⟨j, _, r, get, ⟨_, ok, kept⟩, first, last, word⟩
    refine ⟨_, r, get, first, last, ok, ?_, word⟩
    simpa using kept
  · rintro ⟨i, r, get, first, last, ok, kept, word⟩
    have left : a.lo ≤ r.start := UInt64.le_iff_toNat_le.mpr (by omega)
    have right : r.start ≤ a.hi := by
      have := UInt64.le_iff_toNat_le.mp ok
      have := UInt32.le_iff_toNat_le.mp well
      exact UInt64.le_iff_toNat_le.mpr (by omega)
    obtain ⟨lower, upper⟩ := (rows _ _ get).mpr ⟨left, right⟩
    let j := (i - a.first.toNat).toUInt64
    have eq : j.toNat = i - a.first.toNat := Nat.mod_eq_of_lt (by omega)
    refine ⟨j, UInt64.lt_iff_toNat_lt.mpr (by omega), r, ?_, ⟨left, ok, ?_⟩, first, last, word⟩
    · rw [show a.first.toNat + j.toNat = i by omega]
      exact get
    · rw [eq]
      exact kept

theorem world_lookup_word (a : Window) (fit : a.expressions.size < 2^64)
    (order : a.lo ≤ a.hi) (sorted : ByStart a.expressions) (runs : WindowRuns a)
    (m : Array Bool) (n : Nat) {c : Array UInt64} {t : Array Bool}
    (checked : BlockRun checkerBlock (.entry a #[] m) n (true, c, t))
    (size : c.size < 2^64) (cost : Nat) (rows : Array TypeRow)
    (run : BlockRun tableBlock (.entry c) cost (true, rows)) (s e : UInt32)
    (well : s ≤ e) (limit : a.lo.toNat + e.toNat < 2^64) :
    type_code rows s e = 3 ↔ WorldWord a s e :=
  (checked_lookup_word a m n checked size cost rows run s e).trans
    (window_word a fit order sorted runs s e well limit)

end Vesper.ArenaCorrespondence
