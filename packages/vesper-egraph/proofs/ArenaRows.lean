namespace Vesper.ArenaCorrespondence

def RowLe (a b : TypeRow) : Prop :=
  a.start < b.start ∨ a.start = b.start ∧ (a.end < b.end ∨ a.end = b.end ∧ a.code = b.code)

theorem ordered_row_exact (a b : TypeRow) (i : UInt64) (ne : i ≠ 0) :
    ordered_row b (some a) i = true ↔ RowLe a b := by
  simp [ordered_row, RowLe, Id.run, pure, ne]
  grind

def word (codes : Array UInt64) (atIdx : UInt64) : UInt64 := codes[atIdx.toNat]?.getD 0

def decodeRow (codes : Array UInt64) (i : UInt64) : TypeRow :=
  let atIdx := i * 3
  ⟨(word codes atIdx).toUInt32, (word codes (atIdx + 1)).toUInt32, (word codes (atIdx + 2)).toUInt8⟩

theorem append_type_exact (rows : Array TypeRow) (codes : Array UInt64) (ok : Bool) :
    let i := rows.size.toUInt64
    let atIdx := i * 3
    let row := decodeRow codes i
    let first := word codes atIdx
    let last := word codes (atIdx + 1)
    let code := word codes (atIdx + 2)
    append_type_row rows codes ok =
      (decide (ok = true ∧ i < codes.size.toUInt64 / 3 ∧ first ≤ last ∧
        row.start.toUInt64 = first ∧ row.end.toUInt64 = last ∧ row.code.toUInt64 = code ∧
        ordered_row row rows[(i - 1).toNat]? i = true), rows.push row) := by
  have narrow32 (x : UInt64) : UInt32.ofInt ↑x.toNat = x.toUInt32 := by
    simp [UInt32.ofInt, ← UInt32.toNat_inj]
    omega
  have narrow8 (x : UInt64) : UInt8.ofInt ↑x.toNat = x.toUInt8 := by
    simp [UInt8.ofInt, ← UInt8.toNat_inj]
    omega
  have round32 (x : UInt64) : UInt64.ofInt (↑x.toNat % 4294967296) = x % 4294967296 := by
    simp [UInt64.ofInt, ← UInt64.toNat_inj, UInt64.toNat_mod]
    omega
  have round8 (x : UInt64) : UInt64.ofInt (↑x.toNat % 256) = x % 256 := by
    simp [UInt64.ofInt, ← UInt64.toNat_inj, UInt64.toNat_mod]
    omega
  simp [append_type_row, Id.run, pure, decodeRow, word, unwrap_exact, narrow32, narrow8,
    round32, round8]
  repeat' split
  all_goals simp_all <;> grind

theorem type_rows_ready_exact (rows : Array TypeRow) (codes : Array UInt64) (ok : Bool) :
    type_rows_ready rows codes ok = true ↔
      ok = true ∧ rows.size.toUInt64 = codes.size.toUInt64 / 3 ∧ codes.size.toUInt64 % 3 = 0 := by
  simp [type_rows_ready, Id.run, pure]
  grind

def Encoded (codes : Array UInt64) (i : Nat) (r : TypeRow) : Prop :=
  codes[i * 3]? = some r.start.toUInt64 ∧ codes[i * 3 + 1]? = some r.end.toUInt64 ∧
  codes[i * 3 + 2]? = some r.code.toUInt64 ∧ r.start ≤ r.end

def Prefix (codes : Array UInt64) (rows : Array TypeRow) : Prop :=
  rows.size * 3 ≤ codes.size ∧
  (∀ (i : Nat) r, rows[i]? = some r → Encoded codes i r) ∧
  ∀ (i j : Nat) a b, i ≤ j → rows[i]? = some a → rows[j]? = some b → RowLe a b

private theorem row_refl (a : TypeRow) : RowLe a a :=
  Or.inr ⟨rfl, Or.inr ⟨rfl, rfl⟩⟩

private theorem row_trans (a b c : TypeRow) (ab : RowLe a b) (bc : RowLe b c) : RowLe a c := by
  simp only [RowLe, UInt32.lt_iff_toNat_lt, ← UInt32.toNat_inj, ← UInt8.toNat_inj] at *
  omega

private theorem extend_prefix {codes : Array UInt64} {rows : Array TypeRow} {r : TypeRow}
    (before : Prefix codes rows) (bound : (rows.size + 1) * 3 ≤ codes.size)
    (enc : Encoded codes rows.size r)
    (prev : ∀ p, rows[rows.size - 1]? = some p → RowLe p r) :
    Prefix codes (rows.push r) := by
  refine ⟨by simpa using bound, ?_, ?_⟩
  · intro i x h
    by_cases lt : i < rows.size
    · exact before.2.1 i x (by simpa [Array.getElem?_push, Nat.ne_of_lt lt] using h)
    have ib := (Array.getElem?_eq_some_iff.mp h).1
    simp [Array.size_push] at ib
    have eq : i = rows.size := by omega
    subst i
    have hx : r = x := by simpa using h
    exact hx ▸ enc
  · intro i j x y ij h g
    have ib := (Array.getElem?_eq_some_iff.mp h).1
    have jb := (Array.getElem?_eq_some_iff.mp g).1
    simp [Array.size_push] at ib jb
    by_cases il : i < rows.size
    · have hx : rows[i]? = some x := by simpa [Array.getElem?_push, Nat.ne_of_lt il] using h
      by_cases jl : j < rows.size
      · exact before.2.2 i j x y ij hx (by simpa [Array.getElem?_push, Nat.ne_of_lt jl] using g)
      have eq : j = rows.size := by omega
      subst j
      have hy : r = y := by simpa using g
      subst y
      have lt : rows.size - 1 < rows.size := by omega
      have p := Array.getElem?_eq_getElem lt (xs := rows)
      exact row_trans _ _ _ (before.2.2 i _ x _ (by omega) hx p) (prev _ p)
    · have eq : i = j := by omega
      subst i
      rw [h] at g
      exact Option.some.inj g ▸ row_refl x

private theorem room (x y : Nat) (hx : x < 2^64) (hy : y < 2^64)
    (h : x.toUInt64 < y.toUInt64 / 3) : (x + 1) * 3 ≤ y := by
  simp [UInt64.lt_iff_toNat_lt, UInt64.toNat_div, Nat.mod_eq_of_lt hx, Nat.mod_eq_of_lt hy] at h
  omega

private theorem read_word {codes : Array UInt64} {i : UInt64} {v : UInt64} {n : Nat}
    (ix : i.toNat = n) (lt : n < codes.size) (eq : v = word codes i) : codes[n]? = some v := by
  simp [eq, word, ix, lt]

theorem append_checked (codes : Array UInt64) (rows : Array TypeRow) (ok : Bool)
    (size : codes.size < 2^64) (before : ok = true → Prefix codes rows)
    (accepted : (append_type_row rows codes ok).1 = true) :
    Prefix codes (append_type_row rows codes ok).2 := by
  rw [append_type_exact] at accepted ⊢
  dsimp only at accepted ⊢
  rw [decide_eq_true_eq] at accepted
  obtain ⟨valid, inside, le, fst, snd, code, order⟩ := accepted
  have prior := before valid
  have n := prior.1
  have fit : rows.size < 2^64 := by omega
  have bound := room rows.size codes.size fit size inside
  refine extend_prefix prior bound ?_ ?_
  · refine ⟨read_word ?_ (by omega) fst, read_word ?_ (by omega) snd,
      read_word ?_ (by omega) code, ?_⟩
    · simp [Nat.mod_eq_of_lt (show rows.size * 3 < 2^64 by omega)]
    · simp [Nat.mod_eq_of_lt (show rows.size * 3 + 1 < 2^64 by omega)]
    · simp [Nat.mod_eq_of_lt (show rows.size * 3 + 2 < 2^64 by omega)]
    · rw [← fst, ← snd] at le
      simpa [UInt32.le_iff_toNat_le, UInt64.le_iff_toNat_le] using le
  · intro p hp
    have present := (Array.getElem?_eq_some_iff.mp hp).1
    have pos : 1 ≤ rows.size.toUInt64 := by
      simp [UInt64.le_iff_toNat_le, Nat.mod_eq_of_lt fit]
      omega
    rw [UInt64.toNat_sub_of_le _ _ pos] at order
    have len : rows.size.toUInt64.toNat = rows.size := by simp [Nat.mod_eq_of_lt fit]
    rw [len, UInt64.toNat_one, hp] at order
    exact (ordered_row_exact p _ _ (by intro h; simp [h] at pos)).mp order

/-- One actual call to append_type_row per transition. The proof below
does not assume a trip count, nor that any transition has succeeded. -/
inductive TableBuild (codes : Array UInt64) : Bool → Array TypeRow → Prop where
  | begin : TableBuild codes true #[]
  | next {ok rows} (before : TableBuild codes ok rows) :
      TableBuild codes (append_type_row rows codes ok).1 (append_type_row rows codes ok).2

theorem table_prefix {codes : Array UInt64} {rows : Array TypeRow} {ok : Bool}
    (size : codes.size < 2^64) (build : TableBuild codes ok rows)
    (valid : ok = true) : Prefix codes rows := by
  induction build with
  | begin => simp [Prefix]
  | next _ ih => exact append_checked _ _ _ size ih valid

theorem complete_table {codes : Array UInt64} {rows : Array TypeRow} {ok : Bool}
    (size : codes.size < 2^64) (build : TableBuild codes ok rows)
    (ready : type_rows_ready rows codes ok = true) :
    Prefix codes rows ∧ codes.size = rows.size * 3 := by
  obtain ⟨valid, len, whole⟩ := (type_rows_ready_exact ..).mp ready
  have pref := table_prefix size build valid
  have lim := pref.1
  have fit : rows.size < 2^64 := by omega
  refine ⟨pref, ?_⟩
  simp [← UInt64.toNat_inj, UInt64.toNat_mod, UInt64.toNat_div, Nat.mod_eq_of_lt fit,
    Nat.mod_eq_of_lt size] at len whole
  omega

private theorem accept_push {codes : Array UInt64} {rows : Array TypeRow} {r : TypeRow}
    (size : codes.size < 2^64) (pref : Prefix codes (rows.push r)) :
    append_type_row rows codes true = (true, rows.push r) := by
  have bound := pref.1
  simp [Array.size_push] at bound
  have fit : rows.size < 2^64 := by omega
  obtain ⟨x,y,z,ord⟩ := pref.2.1 rows.size r (by simp)
  have fst : word codes (rows.size.toUInt64 * 3) = r.start.toUInt64 := by
    simp [word, Nat.mod_eq_of_lt (show rows.size * 3 < 2^64 by omega), x]
  have snd : word codes (rows.size.toUInt64 * 3 + 1) = r.end.toUInt64 := by
    simp [word, Nat.mod_eq_of_lt (show rows.size * 3 + 1 < 2^64 by omega), y]
  have last : word codes (rows.size.toUInt64 * 3 + 2) = r.code.toUInt64 := by
    simp [word, Nat.mod_eq_of_lt (show rows.size * 3 + 2 < 2^64 by omega), z]
  have dec : decodeRow codes rows.size.toUInt64 = r := by
    simp [decodeRow, fst, snd, last]
  have inside : rows.size.toUInt64 < codes.size.toUInt64 / 3 := by
    simp [UInt64.lt_iff_toNat_lt, UInt64.toNat_div, Nat.mod_eq_of_lt size, Nat.mod_eq_of_lt fit]
    omega
  have ok : ordered_row r rows[(rows.size.toUInt64 - 1).toNat]? rows.size.toUInt64 = true := by
    by_cases zero : rows.size = 0
    · simp [ordered_row, zero, Id.run, pure]
    have pos : 1 ≤ rows.size.toUInt64 := by
      simp [UInt64.le_iff_toNat_le, Nat.mod_eq_of_lt fit]
      omega
    rw [UInt64.toNat_sub_of_le _ _ pos, UInt64.toNat_one]
    have len : rows.size.toUInt64.toNat = rows.size := by simp [Nat.mod_eq_of_lt fit]
    have lt : rows.size - 1 < rows.size := by omega
    rw [len, Array.getElem?_eq_getElem lt]
    apply (ordered_row_exact _ _ _ (by intro h; simp [h] at pos)).mpr
    exact pref.2.2 (rows.size - 1) rows.size _ r (Nat.le_of_lt lt)
      (by simp [Array.getElem?_push, lt, Nat.ne_of_lt lt]) (by simp)
  rw [append_type_exact]
  simp [fst, snd, last, dec, inside, ok, UInt64.le_iff_toNat_le, ← UInt32.le_iff_toNat_le, ord]

theorem table_accepts {codes : Array UInt64} {rows : Array TypeRow}
    (size : codes.size < 2^64) (pref : Prefix codes rows) :
    TableBuild codes true rows := by
  by_cases zero : rows.size = 0
  · rw [Array.eq_empty_of_size_eq_zero zero]
    exact .begin
  · obtain ⟨rows, r, rfl⟩ := Array.eq_push_of_size_ne_zero zero
    have old (i : Nat) (x : TypeRow) (h : rows[i]? = some x) :
        (rows.push r)[i]? = some x := by
      have lt := (Array.getElem?_eq_some_iff.mp h).1
      simpa [Array.getElem?_push, Nat.ne_of_lt lt] using h
    have before : Prefix codes rows := by
      have h := pref.1
      simp [Array.size_push] at h
      exact ⟨by omega, fun i x hi => pref.2.1 i x (old i x hi),
        fun i j a b le x y => pref.2.2 i j a b le (old i a x) (old j b y)⟩
    have next := TableBuild.next (table_accepts size before)
    rw [accept_push size pref] at next
    exact next
termination_by rows.size
decreasing_by simp_all

/-- A complete table can reach the guard exactly when its original
words encode every sorted row without loss, reversal or conflict. -/
theorem table_ready_iff {codes : Array UInt64} {rows : Array TypeRow}
    (size : codes.size < 2^64) :
    (∃ ok, TableBuild codes ok rows ∧ type_rows_ready rows codes ok = true) ↔
    Prefix codes rows ∧ codes.size = rows.size * 3 := by
  constructor
  · rintro ⟨ok, build, ready⟩
    exact complete_table size build ready
  · rintro ⟨pref, len⟩
    refine ⟨true, table_accepts size pref, (type_rows_ready_exact ..).mpr ⟨rfl, ?_, ?_⟩⟩
    all_goals
      simp [← UInt64.toNat_inj, UInt64.toNat_mod, UInt64.toNat_div, Nat.mod_eq_of_lt size,
        Nat.mod_eq_of_lt (show rows.size < 2^64 by omega)]
      omega

def RawSpan (codes : Array UInt64) (s e : UInt32) (v : UInt8) : Prop :=
  ∃ i : Nat, codes[i * 3]? = some s.toUInt64 ∧ codes[i * 3 + 1]? = some e.toUInt64 ∧
    codes[i * 3 + 2]? = some v.toUInt64

theorem table_sorted {codes : Array UInt64} {rows : Array TypeRow} (pref : Prefix codes rows) :
    SortedSpans rows := by
  intro i j a b ij x y
  have h := pref.2.2 i j a b ij x y
  simp only [RowLe, UInt32.lt_iff_toNat_lt, UInt32.le_iff_toNat_le, ← UInt32.toNat_inj] at *
  omega

theorem table_consistent {codes : Array UInt64} {rows : Array TypeRow} (pref : Prefix codes rows)
    (s e : UInt32) (a b : UInt8) (x : SpanRows rows s e a) (y : SpanRows rows s e b) : a = b := by
  obtain ⟨i, h⟩ := x
  obtain ⟨j, g⟩ := y
  rcases Nat.le_total i j with ij | ji
  · simpa [RowLe] using pref.2.2 _ _ _ _ ij h g
  · exact (show b = a by simpa [RowLe] using pref.2.2 _ _ _ _ ji g h).symm

theorem row_raw_iff {codes : Array UInt64} {rows : Array TypeRow}
    (pref : Prefix codes rows) (len : codes.size = rows.size * 3) (s e : UInt32) (v : UInt8) :
    SpanRows rows s e v ↔ RawSpan codes s e v := by
  constructor
  · rintro ⟨i, h⟩
    obtain ⟨a, b, c, _⟩ := pref.2.1 i _ h
    exact ⟨i, a, b, c⟩
  · rintro ⟨i, a, b, c⟩
    have bound := (Array.getElem?_eq_some_iff.mp c).1
    have lt : i < rows.size := by omega
    have atRow := Array.getElem?_eq_getElem lt (xs := rows)
    obtain ⟨x, y, z, _⟩ := pref.2.1 i _ atRow
    rw [a] at x
    rw [b] at y
    rw [c] at z
    simp [← UInt64.toNat_inj, UInt32.toNat_inj, UInt8.toNat_inj] at x y z
    refine ⟨i, ?_⟩
    rw [x, y, z]
    exact atRow

theorem type_code_source {codes : Array UInt64} {rows : Array TypeRow} {ok : Bool}
    (size : codes.size < 2^64) (build : TableBuild codes ok rows)
    (ready : type_rows_ready rows codes ok = true)
    (s e : UInt32) (v : UInt8) (tag : v ≠ 0) :
    type_code rows s e = v ↔ RawSpan codes s e v := by
  obtain ⟨pref, len⟩ := complete_table size build ready
  exact (stored_type_exact rows s e v tag (by omega) (table_sorted pref)
    (table_consistent pref s e)).trans (row_raw_iff pref len s e v)

/-- The exact 64-bit words read by the optimizer account for the
accepted type tag at the parser-generated operand's source coordinates. -/
theorem typed_operand_source {codes : Array UInt64} {rows : Array TypeRow} {ok : Bool}
    (size : codes.size < 2^64) (build : TableBuild codes ok rows)
    (ready : type_rows_ready rows codes ok = true)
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
  obtain ⟨operator, operand, first, second, third, op, expr, width, spelling, typed⟩ :=
    typed_operand nodes values rows tags offsets text count id unary litTag word
      opTag exprTag integer wordTag read
  obtain ⟨pref, len⟩ := complete_table size build ready
  exact ⟨operator, operand, first, second, third, op, expr, width, spelling,
    (row_raw_iff pref len ..).mp typed⟩

/-- Execute exactly the given number of append operations, in source order. -/
def appended (codes : Array UInt64) : Nat → Bool → Array TypeRow → Bool × Array TypeRow
  | 0, valid, rows => (valid, rows)
  | steps + 1, valid, rows =>
      let next := append_type_row rows codes valid
      appended codes steps next.1 next.2

def finished (codes : Array UInt64) (s : Bool × Array TypeRow) : Bool × Array TypeRow :=
  (type_rows_ready s.2 codes s.1, s.2)

/-- For each complete triple the emitted CFG visits the test, body and
increment blocks. Two final blocks test the bound and return the table. -/
theorem table_loop_exact (m : Type → Type) [Monad m] [VesperDiverge m]
    (codes : Array UInt64) (n : Nat) (i bound : UInt64) (remaining : i.toNat + n = bound.toNat)
    (valid : Bool) (rows : Array TypeRow) (fuel : Nat) :
    «$block_checked_type_rows_1$fuel» (m := m) fuel i bound rows valid codes =
      if 3 * n + 2 ≤ fuel then pure (finished codes (appended codes n valid rows))
      else VesperDiverge.diverge := by
  induction n generalizing i valid rows fuel with
  | zero =>
    have eq : i = bound := by simpa [UInt64.toNat_inj] using remaining
    subst i
    match fuel with
    | 0 => rfl
    | 1 => simp [«$block_checked_type_rows_1$fuel», «$block_checked_type_rows_3$fuel»]
    | f + 2 => simp [«$block_checked_type_rows_1$fuel», «$block_checked_type_rows_3$fuel»,
        finished, appended]
  | succ n ih =>
    have lt : i < bound := by rw [UInt64.lt_iff_toNat_lt]; omega
    match fuel with
    | 0 => simp [«$block_checked_type_rows_1$fuel»]
    | 1 => simp [«$block_checked_type_rows_1$fuel», «$block_checked_type_rows_2$fuel», lt]
    | 2 =>
      simp only [«$block_checked_type_rows_1$fuel», «$block_checked_type_rows_2$fuel»,
        «$block_checked_type_rows_4$fuel», lt, decide_true, ↓reduceIte]
      rw [ite_eq_right (by omega)]
    | f + 3 =>
      have next : (i + 1).toNat + n = bound.toNat := by
        have upper := bound.toNat_lt
        rw [UInt64.toNat_add, Nat.mod_eq_of_lt]
        all_goals simp; omega
      have check : 3 * (n + 1) + 2 ≤ f + 3 ↔ 3 * n + 2 ≤ f := by omega
      simp only [«$block_checked_type_rows_1$fuel», «$block_checked_type_rows_2$fuel»,
        «$block_checked_type_rows_4$fuel», lt, decide_true, ↓reduceIte, check, appended]
      exact ih _ next _ _ _

def rowCount (codes : Array UInt64) := (codes.size.toUInt64 / 3).toNat

/-- The public function consumes one entry and one initialization block.
The bound holds for every fuel value including zero and the last short run. -/
theorem checked_type_rows_exact (m : Type → Type) [Monad m] [VesperDiverge m]
    (codes : Array UInt64) (fuel : Nat) :
    «checked_type_rows$fuel» (m := m) fuel codes =
      if 3 * rowCount codes + 4 ≤ fuel
      then pure (finished codes (appended codes (rowCount codes) true #[]))
      else VesperDiverge.diverge := by
  match fuel with
  | 0 | 1 => simp [«checked_type_rows$fuel», «$block_checked_type_rows_0$fuel»]
  | f + 2 =>
    have eq : 3 * rowCount codes + 4 ≤ f + 2 ↔ 3 * rowCount codes + 2 ≤ f := by omega
    simp only [eq]
    exact table_loop_exact m codes (rowCount codes) 0 (codes.size.toUInt64 / 3)
      (by simp [rowCount]) true #[] f

private theorem append_last (codes : Array UInt64) (n : Nat) (valid : Bool) (rows : Array TypeRow) :
    let s := appended codes n valid rows
    appended codes (n + 1) valid rows = append_type_row s.2 codes s.1 := by
  induction n generalizing valid rows with
  | zero => rfl
  | succ n ih =>
    rw [appended]
    exact ih _ _

theorem table_build_exact (codes : Array UInt64) (valid : Bool) (rows : Array TypeRow) :
    TableBuild codes valid rows ↔ appended codes rows.size true #[] = (valid, rows) := by
  constructor
  · intro build
    induction build with
    | begin => rfl
    | next prior ih =>
      have step (rs : Array TypeRow) (ok : Bool) :
          (append_type_row rs codes ok).2.size = rs.size + 1 := by
        rw [append_type_exact]
        exact Array.size_push _
      rw [step, append_last]
      rw [ih]
  · suffices ∀ n, appended codes n true #[] = (valid, rows) → TableBuild codes valid rows by
      exact this _
    intro n
    induction n generalizing valid rows with
    | zero =>
      intro eq
      simp [appended] at eq
      rw [eq.1, eq.2]
      exact .begin
    | succ n ih =>
      rw [append_last]
      intro eq
      have next := TableBuild.next (ih _ _ rfl)
      rw [eq] at next
      exact next

theorem appended_size (codes : Array UInt64) (n : Nat) :
    (appended codes n true #[]).2.size = n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    rw [append_last]
    rw [append_type_exact]
    simpa using ih

theorem counted_rows (codes : Array UInt64) (size : codes.size < 2^64) :
    rowCount codes = codes.size / 3 := by
  simp [rowCount, UInt64.toNat_div, Nat.mod_eq_of_lt size]

/-- Every terminating traversal produces precisely one row per complete
triple, even for a truncated, unsorted or out-of-range table. -/
theorem checked_rows_count (codes : Array UInt64) (size : codes.size < 2^64) (fuel : Nat)
    (accepted : Bool) (rows : Array TypeRow)
    (run : «checked_type_rows$fuel» (m := Option) fuel codes = some (accepted, rows)) :
    rows.size = codes.size / 3 := by
  rw [checked_type_rows_exact] at run
  split at run
  · obtain ⟨_, eq⟩ := Prod.mk.inj (Option.some.inj run)
    rw [← eq, appended_size, counted_rows codes size]
  · contradiction

/-- Finite coverage including the exact failure threshold. There is no
assumed loop invariant, transition trace or readiness premise. -/
theorem checked_rows_iff (codes : Array UInt64) (size : codes.size < 2^64)
    (fuel : Nat) (rows : Array TypeRow) :
    «checked_type_rows$fuel» (m := Option) fuel codes = some (true, rows) ↔
    codes.size + 4 ≤ fuel ∧ Prefix codes rows ∧ codes.size = rows.size * 3 := by
  rw [checked_type_rows_exact, counted_rows codes size]
  constructor
  · intro run
    split at run
    · rename_i enough
      let s := appended codes (codes.size / 3) true #[]
      have eq : finished codes s = (true, rows) := Option.some.inj run
      have count : s.2.size = codes.size / 3 := appended_size codes _
      have build : TableBuild codes s.1 s.2 :=
        (table_build_exact ..).mpr (by rw [count])
      obtain ⟨ready, out⟩ := Prod.mk.inj eq
      obtain ⟨pref, len⟩ := complete_table size build ready
      rw [← out]
      exact ⟨by omega, pref, len⟩
    · contradiction
  · rintro ⟨enough, pref, len⟩
    have count : codes.size / 3 = rows.size := by omega
    obtain ⟨ok, build, ready⟩ := (table_ready_iff size).mpr ⟨pref, len⟩
    rw [ite_eq_left (by omega), count, (table_build_exact ..).mp build]
    simp [finished, ready]

theorem checked_lookup_iff (codes : Array UInt64) (size : codes.size < 2^64)
    (fuel : Nat) (rows : Array TypeRow)
    (run : «checked_type_rows$fuel» (m := Option) fuel codes = some (true, rows))
    (s e : UInt32) (v : UInt8) (tag : v ≠ 0) :
    type_code rows s e = v ↔ RawSpan codes s e v := by
  obtain ⟨ok, build, ready⟩ :=
    (table_ready_iff size).mpr ((checked_rows_iff codes size fuel rows).mp run).2
  exact type_code_source size build ready s e v tag

end Vesper.ArenaCorrespondence
