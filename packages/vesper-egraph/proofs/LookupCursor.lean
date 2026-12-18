namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev finishIR := endIR tagNone

def readIR (b : Array UInt8) (pos : UInt64) (other : UInt8 × UInt64) :=
  sourceIR b pos other (packed b pos.toNat 8) (bom b)

/-- The outer loop reads a word only before EOF. A read must
agree with every sufficiently deep unfolding of the executable and with
the corresponding fuel companion. -/
def Observed (b : Array UInt8) (pos : UInt64) (other : UInt8 × UInt64)
    (value : Option (UInt64 × UInt8 × UInt64)) :=
  ∀ base : Reader,
    Settles (fun n => some (sourceIR b pos other
      (openW (openR (readLoop base n)) b pos 8)
      (openB (openW (openR (readLoop base n))) b))) value ∧
    Settles (fun n => do
      let header ← «shebang_offset$fuel» n b
      if pos ≥ b.size.toUInt64 then pure none else
        let x ← «word_at$fuel» n b pos 8
        pure (sourceIR b pos other x header)) value

theorem observed_exact (b : Array UInt8) (pos : UInt64) (other : UInt8 × UInt64)
    (value : Option (UInt64 × UInt8 × UInt64)) (fits : b.size < 2^32) :
    Observed b pos other value ↔ readIR b pos other = value := by
  have got : Observed b pos other (readIR b pos other) := by
    intro base
    obtain ⟨⟨a, actual⟩, ⟨h, header⟩⟩ := header_exact base b
    by_cases stop : pos ≥ b.size.toUInt64
    · refine ⟨⟨0, fun _ _ => ?_⟩, ⟨h, ?_⟩⟩
      · simp [readIR, sourceIR, stop]
      · intro n bound
        simp [header n bound, stop, readIR, sourceIR]
    have small : pos.toNat + 8 ≤ 2^64 := by
      change ¬ b.size.toUInt64 ≤ pos at stop
      rw [UInt64.le_iff_toNat_le] at stop
      have size : b.size.toUInt64.toNat = b.size := Nat.mod_eq_of_lt (by omega)
      omega
    obtain ⟨⟨j, word⟩, ⟨f, fuel⟩⟩ := read_eight base b pos small
    refine ⟨⟨max a j, ?_⟩, ⟨max h f, ?_⟩⟩
    · intro n bound
      have x := Option.some.inj (word n (by omega))
      have head := Option.some.inj (actual n (by omega))
      dsimp only
      rw [x, head]
      rfl
    · intro n bound
      simp [header n (by omega), fuel n (by omega), stop, readIR]
  constructor
  · intro accepted
    let base : Reader := fun _ _ _ _ _ => 0
    exact settles_unique _ (got base).1 (accepted base).1
  · rintro rfl
    exact got

/-- A successful finite execution with arbitrary results for non-punctuation
recognizers, identifier tables and observed diagnostic counts. The generated
write guard excludes both limit exits. -/
inductive Successful (b : Array UInt8) (profile : UInt8) (classify : Bool)
    (tokens diagnostics : UInt64) : Tokens → UInt64 → Tokens → Prop where
  | eof (t pos other) (stop : Observed b pos other none) :
      Successful b profile classify tokens diagnostics t pos (finishIR b t classify)
  | step (t pos other x pair d tag u q result)
      (read : Observed b pos other (some (x, pair)))
      (write : writeIR t pos x pair profile classify d tokens diagnostics tag = some (u,q))
      (rest : Successful b profile classify tokens diagnostics u q result) :
      Successful b profile classify tokens diagnostics t pos result

def Complete (b : Array UInt8) (profile : UInt8) (classify : Bool)
    (tokens diagnostics : UInt64) (result : Tokens) : Prop :=
  let entry := initIR b classify
  Successful b profile classify tokens diagnostics entry.1 entry.2 result

structure Columns (t : Tokens) (c : Bool) : Prop where
  offsets : t.start.size = t.kind.size
  symbols : t.sym.size = if c then t.kind.size else 0

structure Appended (t u : Tokens) (k : UInt8) (p : UInt64) (c : Bool) : Prop where
  kinds : u.kind = t.kind.push k
  starts : u.start = t.start.push (narrow p)
  tags : ∃ tag, (named_kind k = false → tag = 0) ∧
    u.sym = if c then t.sym.push tag else t.sym

theorem entered (b : Array UInt8) (c : Bool) :
    let start := initIR b c
    Columns start.1 c ∧ start.1.kind.size = 0 ∧ start.2 = 0 := by
  cases c
  · exact ⟨⟨rfl, rfl⟩, rfl, rfl⟩
  · by_cases h : b.size.toUInt64 < 1024 <;>
      simp only [initIR, ite_true, tokens_new, «$block_tokens_new_0», h, decide_true, decide_false] <;>
      exact ⟨⟨rfl, rfl⟩, rfl, trivial⟩

theorem cursor_stop (b : Array UInt8) (p : UInt64) (other : UInt8 × UInt64) :
    readIR b p other = none ↔ p ≥ b.size.toUInt64 := by
  by_cases stop : p ≥ b.size.toUInt64
  · simp [readIR, sourceIR, stop]
  · simp only [readIR, sourceIR, stop, ite_false]
    repeat' first | split | simp

theorem cursor_eof (b : Array UInt8) (t : Tokens) (c : Bool) :
    Appended t (finishIR b t c) k_eof b.size.toUInt64 c := by
  cases c <;> exact ⟨rfl, rfl, 0, fun _ => rfl, rfl⟩

def committed (t : Tokens) (p : UInt64) (k : UInt8) (c : Bool) (tag : UInt32 × Tokens) : Tokens :=
  let write := push_scanned t k p c
  if write.1 then storeSymbol write.2 tag else write.2

theorem cursor_frame (t : Tokens) (p : UInt64) (k : UInt8) (c : Bool) (tag : UInt32 × Tokens) :
    Appended t (committed t p k c tag) k p c := by
  rw [committed, symbol_write]
  cases c
  · exact ⟨rfl, rfl, 0, fun _ => rfl, rfl⟩
  · cases named : named_kind k
    · exact ⟨rfl, rfl, 0, fun _ => rfl, rfl⟩
    · exact ⟨rfl, rfl, tag.1, fun h => False.elim (by simp [named] at h), rfl⟩

theorem cursor_guards (t : Tokens) (p x : UInt64) (pair : UInt8 × UInt64)
    (profile : UInt8) (classify : Bool) (d tokens diagnostics : UInt64)
    (tag : UInt32 × Tokens) (u : Tokens) (q : UInt64) :
    let k := profile_kind pair.1 profile x
    writeIR t p x pair profile classify d tokens diagnostics tag = some (u,q) ↔
      t.kind.size.toUInt64 < tokens ∧ (k = k_error → d < diagnostics) ∧
      committed t p k classify tag = u ∧ pair.2 = q := by
  intro k
  unfold writeIR
  let ready := push_scanned t k p classify
  change (if t.kind.size.toUInt64 ≥ tokens then (if classify then none else none)
    else if k == k_error then (if d ≥ diagnostics then (if classify then none else none)
       else if ready.1 then some (storeSymbol ready.2 tag, pair.2) else some (ready.2, pair.2))
    else if ready.1 then some (storeSymbol ready.2 tag, pair.2) else some (ready.2, pair.2)) = some (u,q) ↔ _
  have yes : ∀ a b : UInt64, a < b ↔ ¬a ≥ b := by
    intro a b
    change a < b ↔ ¬b ≤ a
    simp only [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le, Nat.not_le]
  have result : committed t p k classify tag = if ready.1 then storeSymbol ready.2 tag else ready.2 := rfl
  rw [result]
  by_cases hit : k = k_error <;> by_cases full : t.kind.size.toUInt64 ≥ tokens <;>
      by_cases exhausted : d ≥ diagnostics <;> cases ready.1 <;>
        simp [hit, full, exhausted, yes]

theorem columns_step {t u : Tokens} {k : UInt8} {p : UInt64} {c : Bool}
    (aligned : Columns t c) (row : Appended t u k p c) :
    Columns u c ∧ u.kind.size = t.kind.size + 1 := by
  obtain ⟨tag, _, symbol⟩ := row.tags
  refine ⟨⟨?_, ?_⟩, ?_⟩
  · rw [row.kinds, row.starts, Array.size_push, Array.size_push, aligned.offsets]
  · cases c <;> simp [row.kinds, symbol, aligned.symbols]
  · rw [row.kinds, Array.size_push]

structure OperatorAt (b : Array UInt8) (p : UInt64) (k : UInt8) : Prop where
  inside : p.toNat + 2 ≤ b.size
  width : b.size < 2^32
  plain : named_kind k = false
  read : ∀ other, readIR b p other = some (packed b p.toNat 8, k, p+2)
  profile : ∀ profile, profile_kind k profile (packed b p.toNat 8) = k

theorem operator_at (before word after : String) (p : UInt64) (k : UInt8)
    (start : p.toNat = before.toUTF8.data.size)
    (operator : ArithmeticToken word after k)
    (fits : (before ++ word ++ after).toUTF8.data.size < 2^32) :
    OperatorAt (before ++ word ++ after).toUTF8.data p k := by
  let b := (before ++ word ++ after).toUTF8.data
  let x := packed b p.toNat 8
  have read := packed_window (before ++ word ++ after) p
  have lead : byte_of x 0 = 43 ∨ byte_of x 0 = 60 := by
    rcases operator with ⟨rfl, _⟩ | ⟨rfl, _⟩
    · exact .inr (le_bytes before after p _ start read).1
    · exact .inl (add_bytes before after p _ start read).1
  obtain ⟨classTag, named, length, scan⟩ :=
    arithmetic_scan before word after p x k start read operator
  have inside : p.toNat + 2 ≤ b.size := by
    unfold b
    rw [text_append, text_append, Array.size_append, Array.size_append]
    omega
  have size : b.size.toUInt64.toNat = b.size :=
    Nat.mod_eq_of_lt (Nat.lt_trans fits (by decide))
  have small : ¬ p ≥ b.size.toUInt64 := by
    change ¬ b.size.toUInt64 ≤ p
    rw [UInt64.le_iff_toNat_le]
    omega
  refine ⟨inside, fits, named, ?_, fun profile => (operator_profile _ _ _ profile _ operator).1⟩
  intro other
  change readIR b p other = some (x, k, p+2)
  have route := route_operators b p lead classTag
  change scan_route p x (byte_info x) (bom b) = punctuationRoute at route
  unfold x at route scan ⊢
  simp only [readIR, sourceIR, small, ite_false, route, scan]
  rfl

theorem narrow_back (p : UInt64) (fits : p.toNat < 2^32) : w (narrow p) = p := by
  rw [← UInt64.toNat_inj, wide_exact]
  change (UInt32.ofInt (Int.ofNat p.toNat)).toNat = _
  rw [UInt32.ofInt, UInt32.toNat_ofNat',
    Int.toNat_emod (x := Int.ofNat p.toNat) (Int.natCast_nonneg _) (by decide)]
  change p.toNat % 2^32 % 2^32 = _
  rw [Nat.mod_mod, Nat.mod_eq_of_lt fits]

/-- Every recorded start at the operator offset determines its kind and extent.
For the last open row the cursor itself is its as-yet unwritten end. -/
def Holds (t : Tokens) (cursor p : UInt64) (k : UInt8) : Prop :=
  ∀ i, i < t.kind.size → t.start[i]? = some (narrow p) →
    t.kind[i]? = some k ∧ t.sym[i]?.getD 0 = 0 ∧
    (if i+1 = t.kind.size then cursor = p+2 else t.start[i+1]? = some (narrow (p+2)))

theorem prior_row {t u : Tokens} {kind k : UInt8} {c : Bool} {pos q p : UInt64}
    (columns : Columns t c) (row : Appended t u kind pos c)
    (holds : Holds t pos p k) (i : Nat) (index : i < t.kind.size)
    (same : u.start[i]? = some (narrow p)) :
    u.kind[i]? = some k ∧ u.sym[i]?.getD 0 = 0 ∧
    (if i+1 = u.kind.size then q = p+2 else u.start[i+1]? = some (narrow (p+2))) := by
  rw [row.starts, Array.getElem?_push, columns.offsets, ite_eq_right (by omega)] at same
  obtain ⟨code, blank, next⟩ := holds i index same
  obtain ⟨tag, _, tags⟩ := row.tags
  rw [row.kinds, Array.getElem?_push, ite_eq_right (by omega), Array.size_push, ite_eq_right (by omega)]
  refine ⟨code, ?_, ?_⟩
  · rw [tags]
    cases c
    · exact blank
    · have sizes : t.sym.size = t.kind.size := columns.symbols
      rw [ite_eq_left rfl, Array.getElem?_push, sizes, ite_eq_right (by omega)]
      exact blank
  · rw [row.starts, Array.getElem?_push, columns.offsets]
    split <;> rename_i h
    · rw [ite_eq_left h] at next
      rw [next]
    · rw [ite_eq_right h] at next
      exact next

theorem cursor_step {b : Array UInt8} {p : UInt64} {k : UInt8}
    (op : OperatorAt b p k) {t u : Tokens} {c : Bool} {pos q x : UInt64}
    {pair other : UInt8 × UInt64} {profile : UInt8}
    (read : readIR b pos other = some (x,pair)) (endPos : pair.2 = q)
    (row : Appended t u (profile_kind pair.1 profile x) pos c)
    (columns : Columns t c) (holds : Holds t pos p k) :
    Holds u q p k := by
  intro i index same
  rcases Nat.lt_or_ge i t.kind.size with early | current
  · exact prior_row columns row holds i early same
  have size := (columns_step columns row).2
  have last : i = t.kind.size := by omega
  rw [row.starts, Array.getElem?_push, columns.offsets, ite_eq_left last] at same
  have inside : pos.toNat < 2^32 := by
    have continuing : ¬pos ≥ b.size.toUInt64 := by
      rw [← cursor_stop _ _ other, read]
      simp
    change ¬ b.size.toUInt64 ≤ pos at continuing
    rw [UInt64.le_iff_toNat_le] at continuing
    have fit := op.width
    have length : b.size.toUInt64.toNat = b.size := Nat.mod_eq_of_lt (by omega)
    omega
  have offset : pos = p := by
    have eq := congrArg w (Option.some.inj same)
    rw [narrow_back _ inside, narrow_back _ (by have := op.inside; have := op.width; omega)] at eq
    exact eq
  subst pos
  rw [op.read] at read
  obtain ⟨rfl, rfl⟩ := Prod.mk.inj (Option.some.inj read)
  rw [op.profile] at row
  obtain ⟨tag, plain, tags⟩ := row.tags
  rw [size, ite_eq_left (by omega), row.kinds, Array.getElem?_push, ite_eq_left last, tags, plain op.plain]
  refine ⟨rfl, ?_, endPos.symm⟩
  cases c
  · change t.sym[i]?.getD 0 = _
    rw [Array.getElem?_eq_none (by have : t.sym.size = 0 := columns.symbols; omega)]
    rfl
  · have sizes : t.sym.size = t.kind.size := columns.symbols
    rw [ite_eq_left rfl, Array.getElem?_push, sizes, ite_eq_left last]
    rfl

theorem cursor_pass {b : Array UInt8} {p : UInt64} {k : UInt8}
    (op : OperatorAt b p k) {t result : Tokens} {pos : UInt64} {c : Bool}
    {profile : UInt8} {tokens diagnostics : UInt64}
    (run : Successful b profile c tokens diagnostics t pos result)
    (columns : Columns t c) (bound : t.kind.size ≤ tokens.toNat)
    (holds : Holds t pos p k) :
    Columns result c ∧ result.kind.size ≤ tokens.toNat + 1 ∧
      ∀ i, i+1 < result.kind.size → result.start[i]? = some (narrow p) →
        result.kind[i]? = some k ∧ result.sym[i]?.getD 0 = 0 ∧
        result.start[i+1]? = some (narrow (p+2)) := by
  induction run with
  | eof t pos other stop =>
    have row := cursor_eof b t c
    obtain ⟨aligned, size⟩ := columns_step columns row
    refine ⟨aligned, by omega, ?_⟩
    intro i index same
    rw [observed_exact _ _ _ _ op.width] at stop
    have stopped := (cursor_stop _ _ _).mp stop
    have atEnd : Holds t b.size.toUInt64 p k := by
      intro j live start
      obtain ⟨code, symbol, next⟩ := holds j live start
      refine ⟨code, symbol, ?_⟩
      split <;> rename_i h
      · rw [ite_eq_left h] at next
        have ok := op.inside
        have small := op.width
        have fits : b.size.toUInt64.toNat = b.size := Nat.mod_eq_of_lt (by omega)
        have plus : (p+2).toNat = p.toNat + 2 := by
          rw [UInt64.toNat_add]
          exact Nat.mod_eq_of_lt (show p.toNat + 2 < 2^64 by omega)
        change b.size.toUInt64 ≤ pos at stopped
        rw [UInt64.le_iff_toNat_le, next] at stopped
        rw [← UInt64.toNat_inj]
        omega
      · rw [ite_eq_right h] at next
        exact next
    have got := prior_row (q := pos) columns row atEnd i (by omega) same
    rw [ite_eq_right (by omega)] at got
    exact got
  | step t pos other x pair d tag u q result read write rest ih =>
    obtain ⟨limit, _, value, atQ⟩ := (cursor_guards ..).mp write
    have row := cursor_frame t pos (profile_kind pair.1 profile x) c tag
    rw [value] at row
    obtain ⟨aligned, size⟩ := columns_step columns row
    have fits : t.kind.size.toUInt64.toNat = t.kind.size :=
      Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt bound tokens.toNat_lt)
    rw [UInt64.lt_iff_toNat_lt] at limit
    apply ih aligned (by omega)
    rw [observed_exact _ _ _ _ op.width] at read
    exact cursor_step op read atQ row columns holds

/-- A visited cursor is witnessed by a finite prefix from the entry, a
non-EOF read/write at that position and a successful remaining execution. -/
inductive Visits (b : Array UInt8) (profile : UInt8) (c : Bool) (tokens diagnostics : UInt64)
    (i : Nat) (atByte : UInt64) : Tokens → UInt64 → Tokens → Prop where
  | here (t other x pair d tag u q result)
      (index : t.kind.size = i)
      (read : Observed b atByte other (some (x,pair)))
      (write : writeIR t atByte x pair profile c d tokens diagnostics tag = some (u,q))
      (rest : Successful b profile c tokens diagnostics u q result) :
      Visits b profile c tokens diagnostics i atByte t atByte result
  | later (t pos other x pair d tag u q result)
      (read : Observed b pos other (some (x,pair)))
      (write : writeIR t pos x pair profile c d tokens diagnostics tag = some (u,q))
      (rest : Visits b profile c tokens diagnostics i atByte u q result) :
      Visits b profile c tokens diagnostics i atByte t pos result

theorem cursor_trace {b : Array UInt8} {profile : UInt8} {c : Bool}
    {tokens diagnostics : UInt64} {t result : Tokens} {pos : UInt64}
    (fits : b.size < 2^32)
    (run : Successful b profile c tokens diagnostics t pos result)
    (aligned : Columns t c) :
    (∀ i, i < t.kind.size → result.start[i]? = t.start[i]?) ∧
    ∀ i, t.kind.size ≤ i → i + 1 < result.kind.size →
      ∃ p, p.toNat < b.size ∧ result.start[i]? = some (narrow p) ∧
        Visits b profile c tokens diagnostics i p t pos result := by
  induction run with
  | eof t pos other stop =>
    have row := cursor_eof b t c
    have size := (columns_step aligned row).2
    constructor
    · intro i early
      rw [row.starts, Array.getElem?_push, aligned.offsets, ite_eq_right (by omega)]
    · intro i live last
      omega
  | step t pos other x pair d tag u q result read write rest ih =>
    obtain ⟨_, _, value, _⟩ := (cursor_guards ..).mp write
    have row := cursor_frame t pos (profile_kind pair.1 profile x) c tag
    rw [value] at row
    obtain ⟨cols, size⟩ := columns_step aligned row
    obtain ⟨keep, witness⟩ := ih cols
    constructor
    · intro i early
      rw [keep i (by omega), row.starts, Array.getElem?_push, aligned.offsets, ite_eq_right (by omega)]
    intro i live last
    by_cases eq : t.kind.size = i
    · have active : ¬pos ≥ b.size.toUInt64 := by
        rw [← cursor_stop _ _ other, (observed_exact _ _ _ _ fits).mp read]
        simp
      change ¬ b.size.toUInt64 ≤ pos at active
      rw [UInt64.le_iff_toNat_le] at active
      have length : b.size.toUInt64.toNat = b.size := Nat.mod_eq_of_lt (by omega)
      refine ⟨pos, by omega, ?_, .here _ _ _ _ _ _ _ _ _ eq read write rest⟩
      rw [keep i (by omega), row.starts, Array.getElem?_push, aligned.offsets, ite_eq_left eq.symm]
    obtain ⟨p, bound, start, visited⟩ := witness i (by omega) last
    exact ⟨p, bound, start, .later _ _ _ _ _ _ _ _ _ _ read write visited⟩

theorem cursor_reached {b : Array UInt8} {profile : UInt8} {c : Bool}
    {tokens diagnostics : UInt64} {result : Tokens}
    (fits : b.size < 2^32) (run : Complete b profile c tokens diagnostics result)
    (i : UInt64) (index : i.toNat + 1 < result.kind.size) :
    let p := token_start result i
    let initial := initIR b c
    p.toNat < b.size ∧ Visits b profile c tokens diagnostics i.toNat p initial.1 0 result := by
  intro p initial
  obtain ⟨aligned, empty, start⟩ := entered b c
  obtain ⟨q, bound, row, path⟩ := (cursor_trace fits run aligned).2 i.toNat (by omega) index
  have pos : p = q := by
    change w32 result.start i = q
    rw [(at_exact ..).2, row]
    exact narrow_back q (by omega)
  rw [pos]
  rw [start] at path
  exact ⟨bound, path⟩

theorem completed_row {b : Array UInt8} {p : UInt64} {k : UInt8}
    (op : OperatorAt b p k) {result : Tokens} {c : Bool}
    {profile : UInt8} {tokens diagnostics : UInt64}
    (run : Complete b profile c tokens diagnostics result)
    (map : Array UInt32) (i : UInt64) (index : i.toNat + 1 < result.kind.size)
    (offset : token_start result i = p) :
    token_kind result i = k ∧ token_name result map i = TokenName.TokenSourceRange p (p+2) := by
  obtain ⟨aligned, initial, _⟩ := entered b c
  obtain ⟨cols, bound, get⟩ := cursor_pass op run aligned (by omega)
    (fun j live _ => False.elim (by omega))
  have start : result.start[i.toNat]? = some (narrow p) := by
    have fits : i.toNat < result.start.size := by rw [cols.offsets]; omega
    have atI := Array.getElem?_eq_getElem fits
    change w32 result.start i = p at offset
    rw [(at_exact ..).2, atI] at offset
    change w result.start[i.toNat] = p at offset
    rw [atI]
    apply congrArg some
    apply UInt32.toNat_inj.mp
    rw [← wide_exact, ← wide_exact (narrow p), offset]
    rw [narrow_back _ (by have := op.width; have := op.inside; omega)]
  obtain ⟨code, plain, next⟩ := get i.toNat index start
  constructor
  · change «Option::unwrap_or» result.kind[i.toNat]? k_eof = k
    rw [code]
    rfl
  have width := op.width
  have inside := op.inside
  have add : (p+2).toNat = p.toNat + 2 := by
    rw [UInt64.toNat_add]
    exact Nat.mod_eq_of_lt (show p.toNat + 2 < 2^64 by omega)
  rw [range_exact result map i (by have := tokens.toNat_lt; omega) plain _ _ start next,
    narrow_back _ (by omega), narrow_back _ (by omega)]

/-- Any non-EOF start in the final stream at the given UTF-8 byte boundary
identifies the operator's two-byte spelling. No assumption on the cursor or
columns at the point of scanning, or on later non-operator recognizers. -/
theorem completed_registration {t : Interner} {history : List String} (reg : Registered t history)
    (before word after : String) (p : UInt64) (k : UInt8)
    (start : p.toNat = before.toUTF8.data.size)
    (operator : ArithmeticToken word after k)
    (fits : (before ++ word ++ after).toUTF8.data.size < 2^32)
    {result : Tokens} {c : Bool} {profile : UInt8} {tokens diagnostics : UInt64}
    (run : Complete (before ++ word ++ after).toUTF8.data profile c tokens diagnostics result)
    (map : Array UInt32) (i : UInt64) (index : i.toNat + 1 < result.kind.size)
    (offset : token_start result i = p)
    (count : t.hashes.size + 1 < 2^32)
    (width : t.text.toUTF8.data.size + 2 < 2^64) :
    Visits (before ++ word ++ after).toUTF8.data profile c tokens diagnostics i.toNat p
      (initIR (before ++ word ++ after).toUTF8.data c).1 0 result ∧
    token_kind result i = k ∧
    token_name result map i = TokenName.TokenSourceRange p (p+2) ∧
    (∀ (address first last : UInt64) (read : UInt64 → UInt8),
      SourceMemory (before ++ word ++ after) address read →
      let view := sliceResult (before ++ word ++ after) address p (p+2) read first last
      view.1 = 0 ∧ view.2.1.toNat = word.utf8ByteSize ∧ view.2.2.1 = 0 ∧
        SourceMemory word view.2.2.2 read) ∧
    ∃ id u, SourceCall (before ++ word ++ after) result map i t id u ∧
      Added t [word] u ∧ Registered u (history ++ [word]) ∧ Named u word.toUTF8.data id := by
  have op := operator_at before word after p k start operator fits
  obtain ⟨code, location⟩ := completed_row op run map i index offset
  have inside := op.inside
  have length : word.toUTF8.data.size = 2 := by
    rcases operator with ⟨rfl, _⟩ | ⟨rfl, _⟩ <;> rfl
  have stop : (p + 2).toNat = p.toNat + 2 := by
    rw [UInt64.toNat_add]
    exact Nat.mod_eq_of_lt (show p.toNat + 2 < 2^64 by omega)
  have small : word.toUTF8.data.size + 8 < 2^64 := by omega
  obtain ⟨id, u, put, _, present, _⟩ := intern_exact t word reg.1 count small (by omega)
  have slice := slice_exact before word after p (p+2) start (by omega)
  have visited := (cursor_reached fits run i index).2
  rw [offset] at visited
  exact ⟨visited, code, location, fun _ first last _ mem => memory_view mem p (p+2) first last slice,
    id, u, ⟨p, p+2, word, location, slice, register_text_exact put⟩,
    .step count small (by omega) put (.done _), (registered_step reg count small (by omega) put).1,
    present⟩

end Lookup.Vesper.InternerProof
