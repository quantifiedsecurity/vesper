namespace Vesper.ArenaCorrespondence

/-- The six program points carry precisely the live variables of their
respective emitted blocks. The public entry has no initial row argument. -/
inductive TablePoint where
  | entry (codes : Array UInt64)
  | init (codes : Array UInt64)
  | test (i bound : UInt64) (rows : Array TypeRow) (valid : Bool) (codes : Array UInt64)
  | body (i bound : UInt64) (rows : Array TypeRow) (valid : Bool) (codes : Array UInt64)
  | next (i bound : UInt64) (rows : Array TypeRow) (valid : Bool) (codes : Array UInt64)
  | exit (rows : Array TypeRow) (valid : Bool) (codes : Array UInt64)

abbrev TableAnswer := Bool × Array TypeRow

open TableEquations

def tableBlock (s : TablePoint) (k : TablePoint → TableAnswer) : TableAnswer :=
  match s with
  | .entry c => open_checked_type_rows (fun codes => k (.init codes)) c
  | .init c => «open_$block_checked_type_rows_0»
      (fun i b rows ok codes => k (.test i b rows ok codes)) c
  | .test i b rs v c => «open_$block_checked_type_rows_1»
      (fun j lim rows ok codes => k (.body j lim rows ok codes))
      (fun rows ok codes => k (.exit rows ok codes)) i b rs v c
  | .body i b rs v c => «open_$block_checked_type_rows_2»
      (fun j lim rows ok codes => k (.next j lim rows ok codes)) i b rs v c
  | .next i b rs v c => «open_$block_checked_type_rows_4»
      (fun j lim rows ok codes => k (.test j lim rows ok codes)) i b rs v c
  | .exit rs v c => «open_$block_checked_type_rows_3» rs v c

noncomputable def tableFuel (n : Nat) (s : TablePoint) : Option TableAnswer :=
  match s with
  | .entry c => «checked_type_rows$fuel» n c
  | .init c => «$block_checked_type_rows_0$fuel» n c
  | .test i b rs v c => «$block_checked_type_rows_1$fuel» n i b rs v c
  | .body i b rs v c => «$block_checked_type_rows_2$fuel» n i b rs v c
  | .next i b rs v c => «$block_checked_type_rows_4$fuel» n i b rs v c
  | .exit rs v c => «$block_checked_type_rows_3$fuel» n rs v c

theorem table_step_fuel : FuelStep tableBlock tableFuel := by
  intro n s
  cases s with
  | entry codes => exact Or.inr ⟨.init codes, fun _ => rfl, rfl⟩
  | init codes =>
    exact Or.inr ⟨.test 0 (codes.size.toUInt64 / 3) #[] true codes, fun _ => rfl, rfl⟩
  | test i b rows ok codes =>
    by_cases h : i < b
    · refine Or.inr ⟨.body i b rows ok codes, ?_, ?_⟩
      · intro k
        simp [tableBlock, «open_$block_checked_type_rows_1», h, Id.run, pure]
      · simp [tableFuel, «$block_checked_type_rows_1$fuel», h]
    · refine Or.inr ⟨.exit rows ok codes, ?_, ?_⟩
      · intro k
        simp [tableBlock, «open_$block_checked_type_rows_1», h, Id.run, pure]
      · simp [tableFuel, «$block_checked_type_rows_1$fuel», h]
  | body i b rows ok codes =>
    let a := append_type_row rows codes ok
    exact Or.inr ⟨.next i b a.2 a.1 codes, fun _ => rfl, rfl⟩
  | next i b rows ok codes =>
    exact Or.inr ⟨.test (i + 1) b rows ok codes, fun _ => rfl, rfl⟩
  | exit rows ok codes =>
    exact Or.inl ⟨(type_rows_ready rows codes ok, rows), fun _ => rfl, rfl⟩

/-- Exact correspondence with the executable equation at any program point. -/
theorem table_run_iff (n : Nat) (s : TablePoint) (v : TableAnswer) :
    tableFuel n s = some v ↔ ∃ cost, cost ≤ n ∧ BlockRun tableBlock s cost v := by
  refine block_run_iff ?_ ?_ table_step_fuel n s v
  · rintro ⟨b, rows⟩
    exact ⟨(!b, rows), by cases b <;> simp⟩
  · intro s
    cases s <;> rfl

/-- The executable CFG admits exactly one finite result and step count.
In particular, the trace exists for malformed tables and empty input too. -/
theorem executable_table_trace (codes : Array UInt64) (cost : Nat) (answer : TableAnswer) :
    BlockRun tableBlock (.entry codes) cost answer ↔
    cost = 3 * rowCount codes + 4 ∧
      answer = finished codes (appended codes (rowCount codes) true #[]) := by
  let bound := 3 * rowCount codes + 4
  let output := finished codes (appended codes (rowCount codes) true #[])
  have existsRun : tableFuel bound (.entry codes) = some output := by
    change «checked_type_rows$fuel» bound codes = some output
    rw [checked_type_rows_exact, ite_eq_left (by exact Nat.le_refl _)]
    rfl
  obtain ⟨n, enough, run⟩ := (table_run_iff ..).mp existsRun
  have shortest : bound ≤ n := by
    have ok := (table_run_iff n (.entry codes) output).mpr ⟨n, Nat.le_refl _, run⟩
    change «checked_type_rows$fuel» n codes = some output at ok
    rw [checked_type_rows_exact] at ok
    split at ok
    · assumption
    · contradiction
  have equal := Nat.le_antisymm enough shortest
  subst n
  constructor
  · intro r
    apply block_run_unique _ r run
    rintro ⟨b, rows⟩
    exact ⟨(!b, rows), by cases b <;> simp⟩
  · rintro ⟨rfl, rfl⟩
    exact run

theorem executable_table_iff (codes : Array UInt64) (size : codes.size < 2^64)
    (cost : Nat) (rows : Array TypeRow) :
    BlockRun tableBlock (.entry codes) cost (true, rows) ↔
      cost = codes.size + 4 ∧ Prefix codes rows ∧ codes.size = rows.size * 3 := by
  constructor
  · intro run
    have ok := (table_run_iff cost (.entry codes) (true, rows)).mpr ⟨cost, Nat.le_refl _, run⟩
    obtain ⟨_, pref, len⟩ := (checked_rows_iff codes size cost rows).mp ok
    have count := ((executable_table_trace ..).mp run).1
    rw [counted_rows codes size] at count
    exact ⟨by omega, pref, len⟩
  · rintro ⟨rfl, pref, len⟩
    have ok := (checked_rows_iff codes size (codes.size + 4) rows).mpr ⟨Nat.le_refl _, pref, len⟩
    obtain ⟨m, _, run⟩ := (table_run_iff (codes.size + 4) (.entry codes) (true, rows)).mp ok
    have count := ((executable_table_trace ..).mp run).1
    rw [counted_rows codes size] at count
    have eq : m = codes.size + 4 := by omega
    exact eq ▸ run

theorem executable_table_lookup (codes : Array UInt64) (size : codes.size < 2^64)
    (cost : Nat) (rows : Array TypeRow)
    (run : BlockRun tableBlock (.entry codes) cost (true, rows))
    (s e : UInt32) (v : UInt8) (tag : v ≠ 0) :
    type_code rows s e = v ↔ RawSpan codes s e v := by
  have ok := (table_run_iff cost (.entry codes) (true, rows)).mpr ⟨cost, Nat.le_refl _, run⟩
  exact checked_lookup_iff codes size cost rows ok s e v tag

theorem executable_operand {codes : Array UInt64} {rows : Array TypeRow} (cost : Nat)
    (size : codes.size < 2^64)
    (run : BlockRun tableBlock (.entry codes) cost (true, rows))
    (nodes : Array ExprNode) (values : Array Lit)
    (tags : ArenaSyntax) (offsets : Array UInt64) (text : Array UInt8)
    (count : UInt64) (id : UInt32) (unary litTag : UInt8) (word : UInt64)
    (opTag : unary ≠ 0) (exprTag : litTag ≠ 0) (integer : tags.integer_kind ≠ 0)
    (wordTag : tags.word_type ≠ 0)
    (read : arena_checked_word (node_at nodes) (value_at values) (type_code rows) tags
      offsets text count id unary litTag = some word) :
    ∃ operator operand,
      nodes[id.toNat]? = some operator ∧ nodes[operator.b.toNat]? = some operand ∧
      values[operand.a.toNat]? = some ⟨tags.integer_kind, false, word, 0⟩ ∧
      operator.kind = unary ∧ operand.kind = litTag ∧ operand.start = operand.end ∧
      Spells offsets text count operator.a "widen_u64".toUTF8.data ∧
      RawSpan codes operator.start operator.end tags.word_type := by
  obtain ⟨_, pref, len⟩ := (executable_table_iff codes size cost rows).mp run
  obtain ⟨ok, build, ready⟩ := (table_ready_iff size).mpr ⟨pref, len⟩
  exact typed_operand_source size build ready nodes values tags offsets text count id
    unary litTag word opTag exprTag integer wordTag read

end Vesper.ArenaCorrespondence
