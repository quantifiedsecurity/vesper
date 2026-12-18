namespace Vesper.ArenaCorrespondence
open _root_.Checked.Vesper
open _root_.Checked.Vesper.TableEquations

structure Window where
  types : Types
  expressions : Array SpanRow
  skip : Array Bool
  first : UInt64
  count : UInt64
  lo : UInt64
  hi : UInt64
  u8Name : UInt32
  u32Name : UInt32

/-- The type table's canonical word name, after the two higher-priority
comparisons. This also covers malformed tables with aliased symbols. -/
def NamedWord (w : Window) (ty : UInt32) : Prop :=
  ∃ node, w.types.nodes[ty.toNat]? = some node ∧
    node.kind = 1 ∧ node.n = 0 ∧ node.name ≠ w.u8Name ∧
    node.name ≠ w.u32Name ∧ node.name = w.types.s_u64

theorem checker_word_iff (a : Window) (ty : UInt32) :
    code_of a.types ty a.u8Name a.u32Name = 3 ↔ NamedWord a ty := by
  have get : «Types::node» a.types ty =
      a.types.nodes[ty.toNat]?.getD ⟨5, 0, 0, 0, 0, 0, 0, 0⟩ := by
    simp [«Types::node», w, Id.run, pure, index_widen]
    cases a.types.nodes[ty.toNat]? <;> rfl
  simp [code_of, get, NamedWord, pure, Id.run]
  cases a.types.nodes[ty.toNat]? <;> simp
  repeat' split
  all_goals simp_all

abbrev CheckerAnswer := Bool × Array UInt64 × Array Bool

def emitOne (a : Window) (i : UInt64) (c : Array UInt64) (m : Array Bool) :=
  emit_checked_row c m a.types a.expressions a.skip a.first i a.lo a.hi a.u8Name a.u32Name

abbrev Kept (a : Window) (i : UInt64) (r : SpanRow) : Prop :=
  a.lo ≤ r.start ∧ r.end ≤ a.hi ∧ a.skip[i.toNat]?.getD false = false

def extendCodes (a : Window) (c : Array UInt64) (r : SpanRow) :=
  ((c.push (r.start - a.lo)).push (r.end - a.lo)).push
    (code_of a.types r.ty a.u8Name a.u32Name)

theorem emit_one_exact (a : Window) (i : UInt64) (c : Array UInt64) (m : Array Bool) :
    emitOne a i c m =
      match a.expressions[(a.first + i).toNat]? with
      | none => (false, c, m)
      | some r =>
        if Kept a i r then (true, extendCodes a c r, m.setIfInBounds i.toNat true)
        else (true, c, m) := by
  have un : ∀ x : Option Bool, Checked.Vesper.«Option::unwrap_or» x false = x.getD false :=
    fun x => by cases x <;> rfl
  simp [emitOne, emit_checked_row, Id.run, pure, un, Kept, extendCodes]
  repeat' split
  all_goals simp_all [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le] <;> omega

inductive CheckerPoint where
  | entry (a : Window) (c : Array UInt64) (m : Array Bool)
  | init (a : Window) (c : Array UInt64) (m : Array Bool)
  | test (a : Window) (i : UInt64) (c : Array UInt64) (m : Array Bool)
  | body (a : Window) (i : UInt64) (c : Array UInt64) (m : Array Bool)
  | done (c : Array UInt64) (m : Array Bool)
  | fail (c : Array UInt64) (m : Array Bool)
  | keep (a : Window) (i : UInt64) (c : Array UInt64) (m : Array Bool)
  | join (a : Window) (i : UInt64) (c : Array UInt64) (m : Array Bool)
  | next (a : Window) (i : UInt64) (c : Array UInt64) (m : Array Bool)

def checkerBlock (s : CheckerPoint) (k : CheckerPoint → CheckerAnswer) : CheckerAnswer :=
  let edge := fun (target : Window → UInt64 → Array UInt64 → Array Bool → CheckerPoint)
      i bound codes expr first hi lo mine skip types u32 u8 =>
    k (target ⟨types, expr, skip, first, bound, lo, hi, u8, u32⟩ i codes mine)
  match s with
  | .entry a c m => open_emit_checked_rows
      (fun codes bound expr first hi lo mine skip types u32 u8 =>
        k (.init ⟨types, expr, skip, first, bound, lo, hi, u8, u32⟩ codes mine))
      c m a.types a.expressions a.skip a.first a.count a.lo a.hi a.u8Name a.u32Name
  | .init a c m => «open_$block_emit_checked_rows_0» (edge .test)
      c a.count a.expressions a.first a.hi a.lo m a.skip a.types a.u32Name a.u8Name
  | .test a i c m => «open_$block_emit_checked_rows_1» (edge .body) (fun c m => k (.done c m))
      i a.count c a.expressions a.first a.hi a.lo m a.skip a.types a.u32Name a.u8Name
  | .body a i c m => «open_$block_emit_checked_rows_2» (fun c m => k (.fail c m)) (edge .keep)
      i a.count c a.expressions a.first a.hi a.lo m a.skip a.types a.u32Name a.u8Name
  | .done c m => «open_$block_emit_checked_rows_3» c m
  | .fail c m => «open_$block_emit_checked_rows_4» c m
  | .keep a i c m => «open_$block_emit_checked_rows_5» (edge .join)
      i a.count c a.expressions a.first a.hi a.lo m a.skip a.types a.u32Name a.u8Name
  | .join a i c m => «open_$block_emit_checked_rows_6» (edge .next)
      i a.count c a.expressions a.first a.hi a.lo m a.skip a.types a.u32Name a.u8Name
  | .next a i c m => «open_$block_emit_checked_rows_8» (edge .test)
      i a.count c a.expressions a.first a.hi a.lo m a.skip a.types a.u32Name a.u8Name

noncomputable def checkerFuel (n : Nat) (s : CheckerPoint) : Option CheckerAnswer :=
  match s with
  | .entry a c m => «emit_checked_rows$fuel» n
      c m a.types a.expressions a.skip a.first a.count a.lo a.hi a.u8Name a.u32Name
  | .init a c m => «$block_emit_checked_rows_0$fuel» n
      c a.count a.expressions a.first a.hi a.lo m a.skip a.types a.u32Name a.u8Name
  | .test a i c m => «$block_emit_checked_rows_1$fuel» n
      i a.count c a.expressions a.first a.hi a.lo m a.skip a.types a.u32Name a.u8Name
  | .body a i c m => «$block_emit_checked_rows_2$fuel» n
      i a.count c a.expressions a.first a.hi a.lo m a.skip a.types a.u32Name a.u8Name
  | .done c m => «$block_emit_checked_rows_3$fuel» n c m
  | .fail c m => «$block_emit_checked_rows_4$fuel» n c m
  | .keep a i c m => «$block_emit_checked_rows_5$fuel» n
      i a.count c a.expressions a.first a.hi a.lo m a.skip a.types a.u32Name a.u8Name
  | .join a i c m => «$block_emit_checked_rows_6$fuel» n
      i a.count c a.expressions a.first a.hi a.lo m a.skip a.types a.u32Name a.u8Name
  | .next a i c m => «$block_emit_checked_rows_8$fuel» n
      i a.count c a.expressions a.first a.hi a.lo m a.skip a.types a.u32Name a.u8Name

theorem checker_step_fuel : FuelStep checkerBlock checkerFuel := by
  intro n s
  cases s with
  | entry a c m => exact Or.inr ⟨.init a c m, fun _ => rfl, rfl⟩
  | init a c m => exact Or.inr ⟨.test a 0 c m, fun _ => rfl, rfl⟩
  | test a i c m =>
    by_cases h : i < a.count
    · refine Or.inr ⟨.body a i c m, ?_, ?_⟩
      · intro k
        simp [checkerBlock, «open_$block_emit_checked_rows_1», h, Id.run, pure]
      · simp [checkerFuel, «$block_emit_checked_rows_1$fuel», h]
    · refine Or.inr ⟨.done c m, ?_, ?_⟩
      · intro k
        simp [checkerBlock, «open_$block_emit_checked_rows_1», h, Id.run, pure]
      · simp [checkerFuel, «$block_emit_checked_rows_1$fuel», h]
  | body a i c m =>
    obtain ⟨ok, c', m', h⟩ := show ∃ ok c' m', emitOne a i c m = (ok, c', m') from
      ⟨_, _, _, rfl⟩
    unfold emitOne at h
    cases ok
    · refine Or.inr ⟨.fail c' m', ?_, ?_⟩
      · intro k
        simp [checkerBlock, «open_$block_emit_checked_rows_2», h, Id.run, pure]
      · simp [checkerFuel, «$block_emit_checked_rows_2$fuel», h]
    · refine Or.inr ⟨.keep a i c' m', ?_, ?_⟩
      · intro k
        simp [checkerBlock, «open_$block_emit_checked_rows_2», h, Id.run, pure]
      · simp [checkerFuel, «$block_emit_checked_rows_2$fuel», h]
  | done c m => exact Or.inl ⟨(true, c, m), fun _ => rfl, rfl⟩
  | fail c m => exact Or.inl ⟨(false, c, m), fun _ => rfl, rfl⟩
  | keep a i c m => exact Or.inr ⟨.join a i c m, fun _ => rfl, rfl⟩
  | join a i c m => exact Or.inr ⟨.next a i c m, fun _ => rfl, rfl⟩
  | next a i c m => exact Or.inr ⟨.test a (i + 1) c m, fun _ => rfl, rfl⟩

private theorem checker_alt (v : CheckerAnswer) : ∃ w, v ≠ w :=
  ⟨(!v.1, v.2), by cases v with | mk b p => cases b <;> simp⟩

theorem checker_run_iff (n : Nat) (s : CheckerPoint) (v : CheckerAnswer) :
    checkerFuel n s = some v ↔ ∃ cost, cost ≤ n ∧ BlockRun checkerBlock s cost v := by
  refine block_run_iff checker_alt ?_ checker_step_fuel n s v
  intro s
  cases s <;> rfl

abbrev Aligned (c : Array UInt64) : Prop := c.size % 3 = 0

def Carries (a : Window) (i : UInt64) (s e : UInt32) : Prop :=
  ∃ r, a.expressions[(a.first + i).toNat]? = some r ∧ Kept a i r ∧
    r.start - a.lo = s.toUInt64 ∧ r.end - a.lo = e.toUInt64 ∧ NamedWord a r.ty

def Seen (a : Window) (i : UInt64) (s e : UInt32) : Prop :=
  ∃ j, i ≤ j ∧ j < a.count ∧ Carries a j s e

def Present (a : Window) (i : UInt64) : Prop :=
  ∀ j, i ≤ j → j < a.count → ∃ r, a.expressions[(a.first + j).toNat]? = some r

theorem extend_word_iff (a : Window) (c : Array UInt64) (r : SpanRow)
    (aligned : Aligned c) (s e : UInt32) :
    RawSpan (extendCodes a c r) s e 3 ↔ RawSpan c s e 3 ∨
      (r.start - a.lo = s.toUInt64 ∧ r.end - a.lo = e.toUInt64 ∧ NamedWord a r.ty) := by
  unfold Aligned at aligned
  have step (i : Nat) :
      ((extendCodes a c r)[i * 3]? = some s.toUInt64 ∧
       (extendCodes a c r)[i * 3 + 1]? = some e.toUInt64 ∧
       (extendCodes a c r)[i * 3 + 2]? = some (3 : UInt8).toUInt64) ↔
      ((c[i * 3]? = some s.toUInt64 ∧ c[i * 3 + 1]? = some e.toUInt64 ∧
        c[i * 3 + 2]? = some (3 : UInt8).toUInt64) ∨
      (i * 3 = c.size ∧ r.start - a.lo = s.toUInt64 ∧ r.end - a.lo = e.toUInt64 ∧
        NamedWord a r.ty)) := by
    by_cases h : i * 3 = c.size
    · have eq : (3 : UInt8).toUInt64 = 3 := rfl
      simp only [extendCodes, Array.getElem?_push, Array.size_push, h, eq]
      simp [show c.size ≠ c.size + 1 + 1 by omega, checker_word_iff]
    · simp only [extendCodes, Array.getElem?_push, Array.size_push,
        ite_eq_right (show i * 3 ≠ c.size + 2 by omega), ite_eq_right (show i * 3 ≠ c.size + 1 by omega),
        ↓reduceIte, ite_eq_right (show i * 3 + 1 ≠ c.size + 2 by omega),
        ite_eq_right (show i * 3 + 1 ≠ c.size + 1 by omega), ite_eq_right (show i * 3 + 1 ≠ c.size by omega),
        ite_eq_right (show i * 3 + 2 ≠ c.size + 2 by omega), ite_eq_right (show i * 3 + 2 ≠ c.size + 1 by omega),
        ite_eq_right (show i * 3 + 2 ≠ c.size by omega), h, false_and, or_false]
  unfold RawSpan
  simp only [step, exists_or]
  exact or_congr Iff.rfl ⟨fun ⟨_, _, p⟩ => p, fun p => ⟨c.size / 3, by omega, p⟩⟩

theorem emit_word_iff (a : Window) (i : UInt64) (c d : Array UInt64)
    (m n : Array Bool) (aligned : Aligned c)
    (emit : emitOne a i c m = (true, d, n)) :
    Aligned d ∧ ∀ s e, RawSpan d s e 3 ↔ RawSpan c s e 3 ∨ Carries a i s e := by
  rw [emit_one_exact] at emit
  cases lookup : a.expressions[(a.first + i).toNat]? with
  | none => rw [lookup] at emit; simp at emit
  | some r =>
    by_cases keep : Kept a i r
    · rw [lookup] at emit
      dsimp only at emit
      rw [ite_eq_left keep] at emit
      simp at emit
      rw [← emit.1]
      refine ⟨?_, ?_⟩
      · simp [Aligned, extendCodes] at *
        omega
      · intro s e
        rw [extend_word_iff a c r aligned]
        simp only [Carries, lookup, Option.some.injEq, exists_eq_left']
        exact or_congr Iff.rfl ⟨fun h => ⟨keep, h⟩, And.right⟩
    · rw [lookup] at emit
      simp [keep] at emit
      rw [← emit.1]
      refine ⟨aligned, ?_⟩
      intro s e
      simp only [Carries, lookup, Option.some.injEq, exists_eq_left', keep, false_and, or_false]

private theorem checked_range (a : Window) (remaining : Nat) (i : UInt64)
    (stop : i.toNat + remaining = a.count.toNat)
    (c : Array UInt64) (m : Array Bool) (aligned : Aligned c) :
    ∃ n ok d t, BlockRun checkerBlock (.test a i c m) n (ok, d, t) ∧
      (ok = true ↔ Present a i) ∧
      (ok = true → n = 5 * remaining + 2 ∧
        ∀ s e, RawSpan d s e 3 ↔ RawSpan c s e 3 ∨ Seen a i s e) := by
  induction remaining generalizing i c m with
  | zero =>
    have eq : i = a.count := UInt64.toNat_inj.mp stop
    subst i
    refine ⟨2, true, c, m, .jump (t := .done c m) ?_ (.done (fun _ => rfl)), ?_, ?_⟩
    · intro k
      simp [checkerBlock, «open_$block_emit_checked_rows_1», Id.run, pure]
    · exact iff_of_true rfl (fun j h h' => (Nat.not_lt_of_ge (UInt64.le_iff_toNat_le.mp h) (UInt64.lt_iff_toNat_lt.mp h')).elim)
    · refine fun _ => ⟨rfl, fun s e => ⟨Or.inl, ?_⟩⟩
      rintro (x | ⟨j, h, h', _⟩)
      · exact x
      · exact (Nat.not_lt_of_ge (UInt64.le_iff_toNat_le.mp h) (UInt64.lt_iff_toNat_lt.mp h')).elim
  | succ remaining ih =>
    have lt : i < a.count := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have step : (i + 1).toNat = i.toNat + 1 := by
      have bound := a.count.toNat_lt
      simp
      omega
    have advance : ∀ j : UInt64, i ≤ j ↔ i = j ∨ i + 1 ≤ j := by
      intro j
      simp only [UInt64.le_iff_toNat_le, ← UInt64.toNat_inj, step]
      omega
    have go : ∀ k, checkerBlock (.test a i c m) k = k (.body a i c m) := by
      intro k
      simp [checkerBlock, «open_$block_emit_checked_rows_1», Id.run, pure, lt]
    obtain ⟨ok, d, t, emit⟩ := show ∃ ok d t, emitOne a i c m = (ok, d, t) from
      ⟨_, _, _, rfl⟩
    have call := emit
    unfold emitOne at call
    have existsRow : ok = true ↔ ∃ r, a.expressions[(a.first + i).toNat]? = some r := by
      rw [emit_one_exact] at emit
      cases h : a.expressions[(a.first + i).toNat]? with
      | none => rw [h] at emit; simp at emit; simp [← emit.1]
      | some r =>
        rw [h] at emit
        dsimp only at emit
        split at emit <;> simp at emit <;> simp [← emit.1]
    cases ok
    · refine ⟨3, false, d, t, .jump go (.jump (t := .fail d t) ?_ (.done (fun _ => rfl))),
          ⟨by simp, fun all => existsRow.mpr (all i (UInt64.le_refl i) lt)⟩, by simp⟩
      intro k
      simp [checkerBlock, «open_$block_emit_checked_rows_2», Id.run, pure, call]
    obtain ⟨newAligned, more⟩ := emit_word_iff a i c d m t aligned emit
    obtain ⟨n, ok, out, mask, run, present, finish⟩ :=
      ih (i + 1) (by omega) d t newAligned
    refine ⟨n + 5, ok, out, mask, .jump go (.jump (t := .keep a i d t) ?_
      (.jump (t := .join a i d t) (fun _ => rfl)
      (.jump (t := .next a i d t) (fun _ => rfl) (.jump (fun _ => rfl) run)))), ?_, ?_⟩
    · intro k
      simp [checkerBlock, «open_$block_emit_checked_rows_2», Id.run, pure, call]
    · rw [present]
      constructor
      · intro all j ij bound
        rcases (advance j).mp ij with rfl | later
        · exact existsRow.mp rfl
        · exact all j later bound
      · intro all j later bound
        exact all j ((advance j).mpr (.inr later)) bound
    · intro success
      obtain ⟨cost, spans⟩ := finish success
      refine ⟨by omega, ?_⟩
      intro s e
      rw [spans, more, or_assoc]
      apply or_congr Iff.rfl
      constructor
      · rintro (here | ⟨j, later, bound, carry⟩)
        · exact ⟨i, UInt64.le_refl i, lt, here⟩
        · exact ⟨j, (advance j).mpr (.inr later), bound, carry⟩
      · rintro ⟨j, ij, bound, carry⟩
        rcases (advance j).mp ij with rfl | later
        · exact Or.inl carry
        · exact Or.inr ⟨j, later, bound, carry⟩

theorem checker_trace (a : Window) (m : Array Bool) :
    ∃ n ok c t, BlockRun checkerBlock (.entry a #[] m) n (ok, c, t) ∧
      (ok = true ↔ Present a 0) ∧
      (ok = true → n = 5 * a.count.toNat + 4 ∧
        ∀ s e, RawSpan c s e 3 ↔ Seen a 0 s e) := by
  obtain ⟨n, ok, c, t, run, present, finish⟩ :=
    checked_range a a.count.toNat 0 (by simp) #[] m (by decide)
  refine ⟨n + 2, ok, c, t,
    .jump (t := .init a #[] m) (fun _ => rfl) (.jump (fun _ => rfl) run),
    present, ?_⟩
  intro success
  obtain ⟨cost, spans⟩ := finish success
  refine ⟨by omega, ?_⟩
  intro s e
  rw [spans]
  have empty : ¬ RawSpan #[] s e 3 := by simp [RawSpan]
  simp [empty]

theorem checker_completion (a : Window) (m : Array Bool) (fuel : Nat) :
    (∃ c t, checkerFuel fuel (.entry a #[] m) = some (true, c, t)) ↔
      Present a 0 ∧ 5 * a.count.toNat + 4 ≤ fuel := by
  obtain ⟨n, ok, c, t, run, present, finish⟩ := checker_trace a m
  constructor
  · rintro ⟨d, mask, h⟩
    obtain ⟨k, bound, other⟩ := (checker_run_iff ..).mp h
    obtain ⟨eq, out⟩ := block_run_unique checker_alt run other
    have success := congrArg Prod.fst out
    exact ⟨present.mp success, by rw [← (finish success).1, eq]; exact bound⟩
  · rintro ⟨valid, bound⟩
    have success := present.mpr valid
    have cost := (finish success).1
    subst ok
    exact ⟨c, t, (checker_run_iff ..).mpr ⟨n, by omega, run⟩⟩

theorem checker_provenance (a : Window) (m : Array Bool) (n : Nat)
    {c : Array UInt64} {t : Array Bool}
    (checked : BlockRun checkerBlock (.entry a #[] m) n (true, c, t)) :
    Present a 0 ∧ n = 5 * a.count.toNat + 4 ∧
      ∀ s e, RawSpan c s e 3 ↔ Seen a 0 s e := by
  obtain ⟨k, ok, d, mask, run, present, finish⟩ := checker_trace a m
  obtain ⟨rfl, out⟩ := block_run_unique checker_alt run checked
  simp only [Prod.mk.injEq] at out
  obtain ⟨rfl, rfl, rfl⟩ := out
  exact ⟨present.mp rfl, finish rfl⟩

theorem checked_lookup_word (a : Window) (m : Array Bool) (n : Nat)
    {c : Array UInt64} {t : Array Bool}
    (checked : BlockRun checkerBlock (.entry a #[] m) n (true, c, t))
    (size : c.size < 2^64) (cost : Nat) (rows : Array TypeRow)
    (run : BlockRun tableBlock (.entry c) cost (true, rows)) (s e : UInt32) :
    type_code rows s e = 3 ↔ Seen a 0 s e :=
  (executable_table_lookup c size cost rows run s e 3 (by decide)).trans
    ((checker_provenance a m n checked).2.2 s e)

theorem checked_operand_source (a : Window) (m : Array Bool) (n : Nat)
    {c : Array UInt64} {t : Array Bool}
    (checked : BlockRun checkerBlock (.entry a #[] m) n (true, c, t))
    (size : c.size < 2^64) (cost : Nat) (rows : Array TypeRow)
    (run : BlockRun tableBlock (.entry c) cost (true, rows))
    (nodes : Array ExprNode) (values : Array Lit)
    (tags : ArenaSyntax) (offsets : Array UInt64) (text : Array UInt8)
    (count : UInt64) (id : UInt32) (unary litTag : UInt8) (word : UInt64)
    (opTag : unary ≠ 0) (exprTag : litTag ≠ 0) (integer : tags.integer_kind ≠ 0)
    (wordTag : tags.word_type = 3)
    (read : arena_checked_word (node_at nodes) (value_at values) (type_code rows) tags
      offsets text count id unary litTag = some word) :
    ∃ operator operand,
      nodes[id.toNat]? = some operator ∧ nodes[operator.b.toNat]? = some operand ∧
      values[operand.a.toNat]? = some ⟨tags.integer_kind, false, word, 0⟩ ∧
      operator.kind = unary ∧ operand.kind = litTag ∧ operand.start = operand.end ∧
      Spells offsets text count operator.a "widen_u64".toUTF8.data ∧
      Seen a 0 operator.start operator.end := by
  obtain ⟨operator, operand, op, arg, value, kind, literal, width, spelling, raw⟩ :=
    executable_operand cost size run nodes values tags offsets text count id unary litTag
      word opTag exprTag integer (by rw [wordTag]; decide) read
  rw [wordTag] at raw
  exact ⟨operator, operand, op, arg, value, kind, literal, width, spelling,
    ((checker_provenance a m n checked).2.2 ..).mp raw⟩

/-- When the checked window and the queried end offset fit, the machine
word equations identify actual (unwrapped) world indices and byte offsets.
No ordering, uniqueness or distinct-name assumption on the world is used. -/
theorem checker_absolute (a : Window) (s e : UInt32)
    (bounds : a.first.toNat + a.count.toNat ≤ 2^64)
    (limit : a.lo.toNat + e.toNat < 2^64) :
    Seen a 0 s e ↔ ∃ j : UInt64, j < a.count ∧ ∃ r,
      a.expressions[a.first.toNat + j.toNat]? = some r ∧ Kept a j r ∧
      r.start.toNat = a.lo.toNat + s.toNat ∧ r.end.toNat = a.lo.toNat + e.toNat ∧
      NamedWord a r.ty := by
  have row (j : UInt64) (lt : j < a.count) :
      (a.first + j).toNat = a.first.toNat + j.toNat := by
    rw [UInt64.toNat_add, Nat.mod_eq_of_lt]
    have h := UInt64.lt_iff_toNat_lt.mp lt
    omega
  have offsets (j : UInt64) (r : SpanRow) (kept : Kept a j r) :
      (r.start - a.lo = s.toUInt64 ∧ r.end - a.lo = e.toUInt64 ∧ NamedWord a r.ty) ↔
      (r.start.toNat = a.lo.toNat + s.toNat ∧ r.end.toNat = a.lo.toNat + e.toNat ∧
        NamedWord a r.ty) := by
    have lower := UInt64.le_iff_toNat_le.mp kept.1
    have high := a.lo.toNat_lt
    have top := r.end.toNat_lt
    rw [← UInt64.toNat_inj, UInt64.toNat_sub_of_le _ _ kept.1, UInt32.toNat_toUInt64,
      ← UInt64.toNat_inj (a := r.end - a.lo), UInt32.toNat_toUInt64]
    apply and_congr (by omega)
    apply and_congr _ Iff.rfl
    by_cases good : a.lo ≤ r.end
    · rw [UInt64.toNat_sub_of_le _ _ good]
      have := UInt64.le_iff_toNat_le.mp good
      omega
    · have := mt UInt64.le_iff_toNat_le.mpr good
      rw [UInt64.toNat_sub, Nat.mod_eq_of_lt (by omega)]
      omega
  constructor
  · rintro ⟨j, _, bound, r, find, kept, rest⟩
    rw [row j bound] at find
    exact ⟨j, bound, r, find, kept, (offsets j r kept).mp rest⟩
  · rintro ⟨j, bound, r, find, kept, rest⟩
    rw [← row j bound] at find
    exact ⟨j, by simp, bound, r, find, kept, (offsets j r kept).mpr rest⟩

theorem reject_aliased_words (a : Window) (ty : UInt32)
    (alias : a.types.s_u64 = a.u8Name ∨ a.types.s_u64 = a.u32Name) :
    code_of a.types ty a.u8Name a.u32Name ≠ 3 := by
  intro word
  obtain ⟨_, _, _, _, small, medium, name⟩ := (checker_word_iff a ty).mp word
  exact alias.elim (fun h => small (name.trans h)) (fun h => medium (name.trans h))

theorem reject_missing_type (a : Window) (ty : UInt32)
    (missing : a.types.nodes.size ≤ ty.toNat) :
    code_of a.types ty a.u8Name a.u32Name ≠ 3 := by
  intro word
  obtain ⟨_, get, _⟩ := (checker_word_iff a ty).mp word
  rw [Array.getElem?_eq_none missing] at get
  contradiction

def CheckedExpr (a : Window) (tree : Ast) (id : UInt32) : Prop :=
  let node := node_at tree.exprs.items id
  Seen a 0 node.start node.end

/-- All four typed reads of an accepted proposal have checker provenance:
the call itself, initial cursor, allocation amount and exhaustion limit. -/
theorem selected_checker_words (a : Window) (m : Array Bool) (n : Nat)
    {c : Array UInt64} {t : Array Bool}
    (checked : BlockRun checkerBlock (.entry a #[] m) n (true, c, t))
    (size : c.size < 2^64) (cost : Nat) (rows : Array TypeRow)
    (run : BlockRun tableBlock (.entry c) cost (true, rows))
    (tree : Ast) (k : MatchKinds) (syn : ArenaSyntax) (keys : ArenaTags)
    (id : UInt32) (r : ArenaRequest) (wordTag : syn.word_type = 3)
    (selected : interner_request tree k rows syn keys id = some r) :
    let node := node_at tree.exprs.items
    CheckedExpr a tree (node (node id).d).b ∧
    ∃ e call op sites limit,
      ast_handler tree keys.handle keys.bind syn.absent id = some e ∧
      ast_call tree k rows syn id = (call, true) ∧
      tree.clauses.items[call.operation.toNat]? = some op ∧
      ast_sites tree k keys.bind (sourceRow syn keys e call op) = (sites, true) ∧
      ast_read tree sites = ⟨true, limit⟩ ∧
      CheckedExpr a tree call.cursor ∧ CheckedExpr a tree call.amount ∧ CheckedExpr a tree limit := by
  have lookup := checked_lookup_word a m n checked size cost rows run
  have operand (i : UInt32) (v : UInt64)
      (read : ast_word tree tree.names.text.toUTF8.data rows syn k i = some v) :
      CheckedExpr a tree i := by
    change arena_checked_word (node_at tree.exprs.items) (value_at tree.lits.items) (type_code rows)
      syn tree.names.starts tree.names.text.toUTF8.data («Interner::len» tree.names)
      i k.unary k.integer = some v at read
    exact (lookup ..).mp (((checked_word_exact ..).mp read).2.1.trans wordTag)
  rw [interner_request_exact, ast_request_exact] at selected
  obtain ⟨_, e, call, op, _, _, _, handler, chosen, row, _, cursor, bound, amount, _⟩ :=
    (select_exact ..).mp selected
  obtain ⟨sites, limit, shape, accepted, read⟩ := (clause_limit_exact ..).mp bound
  have callShape := ((call_exact ..).mp (congrArg Prod.snd chosen)).1
  obtain ⟨_, _, _, _, _, _, _, _, _, _, typed, _⟩ := callShape
  refine ⟨(lookup ..).mp (typed.trans wordTag), e, call, op, sites, limit, ?_, ?_, row, ?_, ?_,
    operand _ _ cursor, operand _ _ amount, operand _ _ read⟩
  · rw [ast_handler_exact]
    exact handler
  · rw [ast_call_exact]
    exact chosen
  · rw [ast_sites_exact]
    exact shape
  · rw [ast_read_exact]
    exact accepted

end Vesper.ArenaCorrespondence
