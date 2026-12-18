namespace Lookup.Vesper.InternerProof
open LookupEquations Vesper.GrammarNonMalleability.LL Vesper.GrammarNonMalleability.LL.Certificate

def identifierSource (b : Array UInt8) (p : UInt64) (other : UInt8 × UInt64) :=
  castSource b p
    (if lowerByte (NextByte b p.toNat).toNat ∧
      ¬literalPrefix (NextByte b p.toNat) (NextByte b (p.toNat+1))
    then lower b p (packed b p.toNat 8) else other)

def identifierRun (r : LexerRun) : LexerRun :=
  { r with other := fun t p => identifierSource r.src p (r.other t p) }

theorem identifier_source (table : UInt8 → UInt64) (b : Array UInt8) (p : UInt64)
    (other : UInt8 × UInt64) (fits : b.size < 2^32) :
    identifierScan table b p other (packed b p.toNat 8) (bom b) =
      readIR b p (identifierSource b p other) := by
  have route := lower_route b p
  dsimp only at route
  rw [identifierScan, identifier_factor]
  simp only [route, fixed_byte b p.toNat 0 (by decide), fixed_byte b p.toNat 1 (by decide)]
  exact cast_source b p _ fits

theorem identifier_table (table : UInt8 → UInt64) (r : LexerRun) (base : Reader)
    (d : UInt64) (fits : r.src.size < 2^32) :
    let entry := initIR r.src r.classify
    let scan := identifierScan table
    ∃ out bound, (∀ n ≥ bound, ∀ depth > r.maxTok.toNat,
      lexTable (identifierRun r) d depth = some out ∧
      lexRows r (recognizerRead scan r base n) depth entry.1 entry.2 d = some out ∧
      lexRows r (recognizerFuel scan r n) depth entry.1 entry.2 d = some out) ∧
      Columns out r.classify ∧ out.kind.size ≤ r.maxTok.toNat + 1 ∧
      (out.limited = false ↔ Complete r.src r.profile r.classify r.maxTok r.maxDiag out) := by
  intro entry scan
  obtain ⟨out,run,cols,size,_,ok⟩ := lex_table_total (identifierRun r) d fits
  have agree (t : Tokens) (p : UInt64) :
      let choice := readIR r.src p ((identifierRun r).other t p)
      Settles (fun n => recognizerRead scan r base n p (r.other t p)) choice ∧
      Settles (fun n => recognizerFuel scan r n p (r.other t p)) choice := by
    dsimp only [identifierRun]
    rw [← identifier_source table _ _ _ fits]
    exact recognizer_observed scan r base p (r.other t p)
      (fun _ _ stop => by simp [scan, identifierScan, identifierIR, stop]) fits
  have eq := run (r.maxTok.toNat + 1) (Nat.lt_succ_self _)
  obtain ⟨a,exec⟩ := transport_rows r (identifierRun r).other (recognizerRead scan r base)
    (fun t p => (agree t p).1) _ _ _ _ out eq
  obtain ⟨b,fuel⟩ := transport_rows r (identifierRun r).other (recognizerFuel scan r)
    (fun t p => (agree t p).2) _ _ _ _ out eq
  exact ⟨out, max a b, fun n hn m hm =>
    ⟨run m hm, exec n (by omega) m hm, fuel n (by omega) m hm⟩, cols, size, ok⟩

/-- The exact prefix leading to a visit, retaining every cursor and diagnostic
    update, including a non-advancing result from another recognizer. -/
inductive Arrives (r : LexerRun) (before : Tokens) (start initial : UInt64) :
    Tokens → UInt64 → UInt64 → Prop where
  | here : Arrives r before start initial before start initial
  | step {t u : Tokens} {p d word q e : UInt64} {pair : UInt8 × UInt64}
      (prior : Arrives r before start initial t p d)
      (read : readIR r.src p (r.other t p) = some (word, pair))
      (write : attempt r t p d word pair = Sum.inr ((u,q),e)) :
      Arrives r before start initial u q e

structure RowExecution (r : LexerRun) (result : Tokens) (i : UInt64)
    (t : Tokens) (d : UInt64) : Prop where
  columns : Columns t r.classify
  index : i.toNat = t.kind.size
  space : t.kind.size.toUInt64 < r.maxTok
  earlier : KindPrefix t result
  step :
    let p := token_start result i
    ∃ (word : UInt64) (pair : UInt8 × UInt64) (u : Tokens) (e : UInt64),
      readIR r.src p (r.other t p) = some (word, pair) ∧
      attempt r t p d word pair = Sum.inr ((u, pair.2), e) ∧
      token_kind result i = profile_kind pair.1 r.profile word ∧
      Successful r.src r.profile r.classify r.maxTok r.maxDiag u pair.2 result

theorem recorded_position {r : LexerRun} {t result u : Tokens} {i p word : UInt64}
    {pair : UInt8 × UInt64} (fits : r.src.size < 2^32) (atRow : i.toNat = t.kind.size)
    (cols : Columns t r.classify) (read : readIR r.src p (r.other t p) = some (word, pair))
    (row : Appended t u (profile_kind pair.1 r.profile word) p r.classify)
    (rest : Successful r.src r.profile r.classify r.maxTok r.maxDiag u pair.2 result) :
    token_start result i = p ∧ token_kind result i = profile_kind pair.1 r.profile word := by
  have live : p < r.src.size.toUInt64 := by
    apply UInt64.not_le.mp
    intro h
    have endAt := (cursor_stop r.src p (r.other t p)).mpr h
    rw [read] at endAt
    contradiction
  rw [UInt64.lt_iff_toNat_lt, show r.src.size.toUInt64.toNat = r.src.size by
    exact Nat.mod_eq_of_lt (by omega)] at live
  obtain ⟨aligned, length⟩ := columns_step cols row
  have last : i.toNat < u.kind.size := by omega
  have offset := (cursor_trace fits rest aligned).1 _ last
  rw [row.starts, Array.getElem?_push, cols.offsets, ite_eq_left atRow] at offset
  constructor
  · change w32 result.start i = p
    rw [(at_exact ..).2, offset, Option.getD_some, narrow_back _ (by omega)]
  · rw [(kind_suffix rest).2 i last, member_kind, row.kinds, Array.getElem?_push, ite_eq_left atRow]
    rfl

theorem row_execution (r : LexerRun) (fits : r.src.size < 2^32) (initial : UInt64)
    (result : Tokens) (ok : result.limited = false) (i : UInt64)
    (inside : i.toNat + 1 < result.kind.size)
    (fuel : Nat) (t : Tokens) (p d : UInt64)
    (prior : Arrives r (initIR r.src r.classify).1 0 initial t p d)
    (cols : Columns t r.classify) (cap : t.kind.size ≤ r.maxTok.toNat)
    (enough : r.maxTok.toNat < fuel + t.kind.size) (earlier : t.kind.size ≤ i.toNat)
    (run : lexRows r (directRead r) fuel t p d = some result) :
    ∃ v e, Arrives r (initIR r.src r.classify).1 0 initial v (token_start result i) e ∧
      RowExecution r result i v e := by
  induction fuel generalizing t p d with
  | zero => omega
  | succ n ih =>
    simp only [lexRows, directRead] at run
    cases read : readIR r.src p (r.other t p) with
    | none =>
      rw [read] at run
      have endAt : finishIR r.src t r.classify = result := Option.some.inj run
      have length := (columns_step cols (cursor_eof r.src t r.classify)).2
      rw [endAt] at length
      omega
    | some value =>
      obtain ⟨word,pair⟩ := value
      rw [read] at run
      cases step : attempt r t p d word pair with
      | inl u =>
        simp only [step] at run
        have endAt : finishIR r.src u r.classify = result := Option.some.inj run
        obtain ⟨flag, aligned, bounded⟩ := rejection_columns r t p d word pair u step cols cap
        have limited := (finish_rows r u aligned bounded).2.2
        rw [endAt, flag, ok] at limited
        contradiction
      | inr next =>
        obtain ⟨⟨u,q⟩,e⟩ := next
        simp only [step] at run
        have write := attempt_write r t p d word pair u q e step
        obtain ⟨space, _, same, rfl⟩ := (cursor_guards ..).mp write
        have row := cursor_frame t p (profile_kind pair.1 r.profile word) r.classify (r.symbol t p word pair)
        rw [same] at row
        obtain ⟨aligned, length⟩ := columns_step cols row
        have bounded : u.kind.size ≤ r.maxTok.toNat := by
          have fit := r.maxTok.toNat_lt
          rw [UInt64.lt_iff_toNat_lt, show t.kind.size.toUInt64.toNat = t.kind.size by
            exact Nat.mod_eq_of_lt (by omega)] at space
          omega
        by_cases present : i.toNat = t.kind.size
        · obtain ⟨out, settled, facts⟩ :=
            lex_rows_total r fits n u pair.2 e aligned bounded (by omega)
          have eq := Option.some.inj ((settled n (Nat.le_refl _)).symm.trans run)
          subst out
          have rest := facts.success ok
          obtain ⟨offset, kind⟩ := recorded_position fits present cols read row rest
          rw [← offset] at read step prior
          exact ⟨t, d, prior, cols, present, space, kind_trans (kind_prefix row) (kind_suffix rest),
            word, pair, u, e, read, step, kind, rest⟩
        exact ih u pair.2 e (.step prior read step) aligned bounded (by omega) (by omega) run

theorem table_execution (r : LexerRun) (fits : r.src.size < 2^32) (initial : UInt64)
    (result : Tokens) (ok : result.limited = false) (i : UInt64)
    (inside : i.toNat + 1 < result.kind.size) (fuel : Nat)
    (enough : r.maxTok.toNat < fuel) (run : lexTable r initial fuel = some result) :
    ∃ v e, Arrives r (initIR r.src r.classify).1 0 initial v (token_start result i) e ∧
      RowExecution r result i v e := by
  obtain ⟨aligned, empty, start⟩ := entered r.src r.classify
  exact row_execution r fits initial result ok i inside fuel _ (initIR r.src r.classify).2 initial
    (by rw [start]; exact .here) aligned (by omega) (by omega) (by omega) run

theorem emitted_cast (r : LexerRun) (result : Tokens) (i : UInt64)
    (fits : r.src.size < 2^32) (op : Casts.Op)
    (hit : castAt r.src (token_start result i) = some op)
    (v : Tokens) (d : UInt64) (row : RowExecution (identifierRun r) result i v d) :
    token_kind result i = castKind op := by
  let p := token_start result i
  obtain ⟨word, pair, u, e, read, _, code, _⟩ := row.step
  change readIR r.src p (identifierSource r.src p (r.other v p)) = some (word,pair) at read
  unfold identifierSource at read
  rw [← cast_source _ _ _ fits, (cast_scan _ _ _ _ fits hit).1] at read
  obtain ⟨rfl, rfl⟩ := Prod.mk.inj (Option.some.inj read)
  have plain := (cast_flags op).2.2.2.2.2
  rw [code]
  simp [profile_kind, plain, Id.run, pure]

theorem profile_lower (kind profile : UInt8) (word : UInt64) :
    profile_kind kind profile word = k_lower ↔ kind = k_lower := by
  have tick : k_backtick ≠ k_lower := by decide
  have spec : k_spec_hash ≠ k_lower := by decide
  have invalid : k_error ≠ k_lower := by decide
  by_cases bad : kind = k_error
  · subst kind
    have distribute (c : Prop) [Decidable c] (a z : UInt8) :
        ((if c then a else z) = k_lower) ↔ (if c then a = k_lower else z = k_lower) := by
      split <;> rfl
    simp [profile_kind, distribute, invalid, tick, spec, Id.run, pure]
  simp [profile_kind, bad, Id.run, pure]

theorem lower_count (r : LexerRun) (t u : Tokens) (p d word stop e : UInt64)
    (write : attempt r t p d word (k_lower, stop) = Sum.inr ((u, stop), e)) : e = d := by
  have valid : k_lower ≠ k_error := by decide
  have plain : profile_kind k_lower r.profile word = k_lower := by
    simp [profile_kind, valid, Id.run, pure]
  simp only [attempt_exact, plain, beq_iff_eq, valid, ite_false] at write
  split at write
  · contradiction
  · exact (Prod.mk.inj (Sum.inr.inj write)).2.symm

def TriviaBetween (t : Tokens) (start finish : UInt64) : Prop :=
  ∀ j, start.toNat ≤ j → j < finish.toNat → trivia_kind (token_kind t j.toUInt64) = true

theorem preceding_cast {t result : Tokens} {i j pos : UInt64} {op : Casts.Op}
    (kept : KindPrefix t result) (endAt : j.toNat = t.kind.size)
    (code : token_kind result i = castKind op)
    (start : pos.toNat ≤ i.toNat) (order : i.toNat < j.toNat)
    (leading : TriviaBetween result pos i) (gap : TriviaBetween result (i+1) j) :
    AtOperator t pos i ∧ token_kind t i = castKind op ∧ UntilEnd t (i+1) := by
  have live : i.toNat < t.kind.size := by omega
  have present := (kept.2 i live).symm.trans code
  have trivia (n : Nat) (lt : n < t.kind.size) :
      token_kind t n.toUInt64 = token_kind result n.toUInt64 := by
    have fits := j.toNat_lt
    apply Eq.symm
    exact kept.2 _ (by rw [show n.toUInt64.toNat = n by exact Nat.mod_eq_of_lt (by omega)]; omega)
  refine ⟨⟨start, live, ?_, ?_⟩, present, ?_⟩
  · intro n fromHead before
    rw [trivia n (by omega), leading n fromHead before]
  · rw [present]
    exact (cast_flags op).2.2.2.2.1
  intro n fromCast before
  rw [trivia n before, gap n fromCast (by omega)]

theorem saved_entry (base : Indexing) (source : Array UInt8) (t : Tokens)
    (d : Diags) (syms diagnostics depth : UInt64) :
    let p := parseInput source t d syms diagnostics depth
    SavedIndex (indexResult p) p t ∧
    Settles (fun n => some (openA (openQ (indexLoop base n)) source t d syms diagnostics depth))
      (indexResult p) ∧
    Settles (fun n => «parse_tokens_new$fuel» n source t d syms diagnostics depth)
      (indexResult p) := by
  intro p
  obtain ⟨entry, run⟩ := parser_input base source t d syms diagnostics depth
  have rows := ranked_rows entry p.ntok.toNat
  exact ⟨⟨entry, rows.tokens, rows.count, rfl, rfl⟩, run⟩

theorem saved_transition {initial v : P} {t : Tokens} (saved : SavedIndex v initial t)
    {i : UInt64} {u : P} (path : ToOperator i v u) : SavedIndex (advance u) initial t := by
  induction path with
  | here _ => exact ⟨saved.entry, saved.tokens, saved.count, saved.ranks, saved.rows⟩
  | next _ _ _ ih => exact ih ⟨saved.entry, saved.tokens, saved.count, saved.ranks, saved.rows⟩

/-- Read the cast and target from the same completed table. Only the
    interner state reached by the actual prefix is required, and neither
    scanner call, emitted kind, symbol id nor parser index is supplied. -/
theorem table_cast (g : Grammar String String) (decisions : Decisions String String)
    (checked : Casts.checks g decisions) (op : Casts.Op)
    (r : LexerRun) (reader : SymbolReader) (calls : SymbolCalls) (base : MoveBase)
    (classify : r.classify = true) (size : r.src.size < 2^32)
    (initial : UInt64) (fuel : Nat) (enough : r.maxTok.toNat < fuel)
    (result : Tokens) (ok : result.limited = false) (room : result.kind.size < 2^32)
    (run : lexTable (identifierRun (symbolsRun r reader (liveIntern calls base))) initial fuel =
      some result)
    (v entry : P) (saved : SavedIndex v entry result) (skip : Skipping) (i j : UInt64)
    (start : v.pos.toNat ≤ i.toNat) (order : i.toNat < j.toNat)
    (inside : j.toNat + 1 < result.kind.size)
    (leading : TriviaBetween result v.pos i) (gap : TriviaBetween result (i+1) j)
    (hit : castAt r.src (token_start result i) = some op)
    (target : String) (spelling : NameSpan r.src (token_start result j)
      (identifierEnd r.src (token_start result j)) target) :
    let lexer := identifierRun (symbolsRun r reader (liveIntern calls base))
    let p := token_start result j
    token_kind result i = castKind op ∧ idx v 0 = i ∧ kind v = castKind op ∧
    ∃ t d, Arrives lexer (initIR r.src r.classify).1 0 initial t p d ∧ j.toNat = t.kind.size ∧
      ∀ bits, SlotReady t bits → bits+1 < 63 → (freshID t).toNat < 2^32 →
        (ordinaryAt r.src p ∧ token_kind result j = k_lower ∧
          (∃ q, Bumped skip v i q ∧ castTarget q (kind v)) ↔ target ∈ Casts.targets) := by
  intro lexer p
  let source := symbolsRun r reader (liveIntern calls base)
  obtain ⟨a, count, _, operator⟩ :=
    table_execution lexer size initial result ok i (by omega) fuel enough run
  have code := emitted_cast source result i size op hit a count operator
  obtain ⟨t, d, prior, row⟩ := table_execution lexer size initial result ok j inside fuel enough run
  obtain ⟨atCast, present, blanks⟩ :=
    preceding_cast row.earlier row.index code start order leading gap
  have current : idx v 0 = i := saved_lookup saved room _ _ (earlier_index row.earlier atCast)
  have parserKind : kind v = castKind op := by
    change tk v (idx v 0) = _
    rw [current, tk_exact, saved.tokens, code]
  refine ⟨code, current, parserKind, t, d, prior, row.index, ?_⟩
  intro bits ready small fits
  obtain ⟨word, pair, u, e, read, write, kindAt, rest⟩ := row.step
  change readIR r.src p (identifierSource r.src p (r.other t p)) = some (word, pair) at read
  let table := fun byte : UInt8 => byte_info byte.toUInt64
  rw [← identifier_source table _ _ _ size] at read
  rw [kindAt, profile_lower]
  by_cases lower : pair.1 = k_lower
  · have countEq : e = d := by
      have w := write
      conv at w => lhs; rw [show pair = (k_lower, pair.2) by rw [← lower]]
      exact lower_count lexer t u p d word pair.2 e w
    subst e
    exact cast_context g decisions checked op r reader calls base t p d classify row.columns row.space
      target size spelling bits ready small fits table (r.other t p) pair word read u write result rest
      room v entry saved i atCast present blanks skip
  constructor
  · exact fun h => False.elim (lower h.2.1)
  · intro member
    exact False.elim (lower (grammar_kind _ _ _ _ _ size _ read _ spelling member))

end Lookup.Vesper.InternerProof
