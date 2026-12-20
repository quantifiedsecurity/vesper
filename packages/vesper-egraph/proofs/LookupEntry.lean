namespace Lookup.Vesper.InternerProof

abbrev ReportLimit := Array UInt8 → UInt64 → UInt64 → UInt64 → UInt64 → Unit × Array UInt8
abbrev ScanTokens := Diags → Bool → UInt8 → UInt64 → UInt64 → Tokens × Diags

def configurationKind : UInt64 := 4
def sourceBytesKind : UInt64 := 0
def limitCode : UInt8 := 3

structure LexFailure where
  kind : UInt64
  limit : UInt64
  observed : UInt64

def firstFailure (n bytes rows errors : UInt64) : Option LexFailure :=
  if bytes > hard_source_bytes then some ⟨configurationKind, hard_source_bytes, bytes⟩
  else if rows > hard_tokens ∨ rows < 1 then some ⟨configurationKind, hard_tokens, rows⟩
  else if errors > hard_diagnostics ∨ errors < 1 then some ⟨configurationKind, hard_diagnostics, errors⟩
  else if n > bytes then some ⟨sourceBytesKind, bytes, n⟩
  else none

def limitReport (report : ReportLimit) (m : Array UInt8) (f : LexFailure) :=
  (report m f.kind f.limit f.observed 0).2

theorem valid_limits (n bytes rows errors : UInt64) :
    firstFailure n bytes rows errors = none ↔
      n ≤ bytes ∧ bytes ≤ hard_source_bytes ∧ 1 ≤ rows ∧ rows ≤ hard_tokens ∧
        1 ≤ errors ∧ errors ≤ hard_diagnostics := by
  simp only [firstFailure, gt_iff_lt, apply_ite (fun f => f = none)]
  simp [UInt64.not_lt, and_assoc, and_left_comm, and_comm]
  simp only [UInt64.le_iff_toNat_le, ← UInt64.toNat_inj, UInt64.toNat_zero, UInt64.toNat_one]
  omega

theorem emitted_preflight (m : Array UInt8) (n bytes rows errors : UInt64) (report : ReportLimit) :
    lex_preflight m n bytes rows errors report =
      match firstFailure n bytes rows errors with
      | some f => (1, limitReport report m f)
      | none => (0, m) := by
  simp [lex_preflight, Id.run, pure, firstFailure, invoke_limit_message_observed]
  have either (p q : Prop) [Decidable p] [Decidable q] (x y : Option LexFailure) :
      (if p ∨ q then x else y) = if p then x else if q then x else y := by
    by_cases h : p <;> simp [h]
  simp only [either]
  repeat' first | rfl | split

def sourceProfile : UInt8 := 0
def sugarProfile : UInt8 := 1
def specProfile : UInt8 := 2

def rejection (d : Diags) (message : Array UInt8) : Tokens × Diags :=
  ({ tokens_new 0 with rejected := true },
    (record_diag { d with text := message } limitCode 0 0 d.text.size.toUInt64).2)

theorem rejection_facts (d : Diags) (message : Array UInt8) :
    let out := rejection d message
    out.1.rejected = true ∧ out.1.limited = false ∧ out.1.kind.size = 0 ∧
      out.1.start.size = 0 ∧ out.1.sym.size = 0 ∧
      out.2.code = d.code.push limitCode ∧ out.2.start = d.start.push 0 ∧
      out.2.end = d.end.push 0 ∧ out.2.text = message ∧
      out.2.at = d.at.push (narrow d.text.size.toUInt64) := by
  exact ⟨rfl,rfl,rfl,rfl,rfl,rfl,rfl,rfl,rfl,rfl⟩

theorem emitted_bounded (b : Array UInt8) (d : Diags) (c : Bool) (profile : UInt8)
    (bytes rows errors : UInt64) (scan : ScanTokens) (report : ReportLimit) :
    bounded_tokens b d c profile bytes rows errors scan report =
      match firstFailure b.size.toUInt64 bytes rows errors with
      | some f => rejection d (limitReport report d.text f)
      | none => scan d c profile rows errors := by
  simp [bounded_tokens, emitted_preflight, Id.run, pure]
  cases firstFailure b.size.toUInt64 bytes rows errors <;> rfl

inductive LexEntry
  | source | spec | sugar | rawSugar

def entryProfile : LexEntry → UInt8
  | .source => sourceProfile
  | .spec => specProfile
  | .sugar | .rawSugar => sugarProfile

def entryClassified : LexEntry → Bool
  | .rawSugar => false
  | _ => true

def entryFunction : LexEntry → Array UInt8 → Diags → UInt64 → UInt64 → UInt64 →
    ScanTokens → ReportLimit → Tokens × Diags
  | .source => lex_with_limits
  | .spec => lex_spec_with_limits
  | .sugar => lex_sugar_with_limits
  | .rawSugar => lex_sugar_raw_with_limits

theorem entry_arguments (key : LexEntry) (b : Array UInt8) (d : Diags)
    (bytes rows errors : UInt64) (scan : ScanTokens) (report : ReportLimit) :
    entryFunction key b d bytes rows errors scan report =
      bounded_tokens b d (entryClassified key) (entryProfile key) bytes rows errors scan report := by
  cases key <;> rfl

theorem default_arguments (b : Array UInt8) (d : Diags) (scan : ScanTokens) :
    lex b d scan = scan d true sourceProfile max_tokens max_diagnostics ∧
    lex_raw b d scan = scan d false sourceProfile max_tokens max_diagnostics := ⟨rfl,rfl⟩

abbrev ScanDiagnostics := Diags → Bool → UInt8 → UInt64 → UInt64 → Diags

def configure (r : LexerRun) (c : Bool) (profile : UInt8) (rows errors : UInt64) :=
  { r with classify := c, profile := profile, maxTok := rows, maxDiag := errors }

theorem scan_present (r : LexerRun) (d : Diags) (fits : r.src.size < 2^32) :
    (lexTable r d.code.size.toUInt64 (r.maxTok.toNat + 1)).isSome = true := by
  obtain ⟨_,run,_⟩ := lex_table_total r d.code.size.toUInt64 fits
  rw [run _ (by omega)]
  rfl

/-- Specialize the imported scanner to the actual source and emitted loop.
The loop’s recognizer inputs and the final diagnostic payload stay abstract. -/
def projectedScan (r : LexerRun) (fits : r.src.size < 2^32) (post : ScanDiagnostics) :
    ScanTokens := fun d c profile rows errors =>
  let cfg := configure r c profile rows errors
  ((lexTable cfg d.code.size.toUInt64 (rows.toNat+1)).get (scan_present cfg d fits),
   post d c profile rows errors)

structure ScannedTable (r : LexerRun) (d : Diags) (t : Tokens) : Prop where
  run : ∀ fuel > r.maxTok.toNat, lexTable r d.code.size.toUInt64 fuel = some t
  columns : Columns t r.classify
  size : t.kind.size ≤ r.maxTok.toNat + 1
  complete : t.limited = false ↔ Complete r.src r.profile r.classify r.maxTok r.maxDiag t

theorem projected_table (r : LexerRun) (fits : r.src.size < 2^32) (post : ScanDiagnostics)
    (d : Diags) (c : Bool) (profile : UInt8) (rows errors : UInt64) :
    ScannedTable (configure r c profile rows errors) d
      (projectedScan r fits post d c profile rows errors).1 := by
  let cfg := configure r c profile rows errors
  obtain ⟨t, run, cols, size, _, ok⟩ := lex_table_total cfg d.code.size.toUInt64 fits
  have same : (projectedScan r fits post d c profile rows errors).1 = t := by
    apply Option.some.inj
    rw [← run (rows.toNat+1) (by exact Nat.lt_succ_self _)]
    exact Option.some_get _
  rw [same]
  exact ⟨run, cols, size, ok⟩

theorem default_tables (r : LexerRun) (fits : r.src.size < 2^32) (d : Diags)
    (post : ScanDiagnostics) :
    let scan := projectedScan r fits post
    ScannedTable (configure r true sourceProfile max_tokens max_diagnostics) d
        (lex r.src d scan).1 ∧
      ScannedTable (configure r false sourceProfile max_tokens max_diagnostics) d
        (lex_raw r.src d scan).1 := by
  intro scan
  obtain ⟨plain, raw⟩ := default_arguments r.src d scan
  rw [plain, raw]
  exact ⟨projected_table .., projected_table ..⟩

theorem entry_tables (key : LexEntry) (r : LexerRun) (fits : r.src.size < 2^32)
    (d : Diags) (bytes rows errors : UInt64) (post : ScanDiagnostics) (report : ReportLimit) :
    let out := entryFunction key r.src d bytes rows errors (projectedScan r fits post) report
    match firstFailure r.src.size.toUInt64 bytes rows errors with
    | some f => out = rejection d (limitReport report d.text f)
    | none => ScannedTable (configure r (entryClassified key) (entryProfile key) rows errors) d out.1 := by
  dsimp only
  rw [entry_arguments, emitted_bounded]
  cases firstFailure r.src.size.toUInt64 bytes rows errors with
  | some f => rfl
  | none => exact projected_table ..

theorem entry_read (key : LexEntry) (r : LexerRun) (fits : r.src.size < 2^32)
    (d : Diags) (bytes rows errors : UInt64) (post : ScanDiagnostics) (report : ReportLimit)
    (valid : r.src.size.toUInt64 ≤ bytes ∧ bytes ≤ hard_source_bytes ∧ 1 ≤ rows ∧
      rows ≤ hard_tokens ∧ 1 ≤ errors ∧ errors ≤ hard_diagnostics) :
    let t := (entryFunction key r.src d bytes rows errors (projectedScan r fits post) report).1
    t.limited = false → ∀ (map : Array UInt32) (i : UInt64), i.toNat+1 < t.kind.size →
      let p := token_start t i
      p.toNat < r.src.size ∧
      Visits r.src (entryProfile key) (entryClassified key) rows errors i.toNat p
        (initIR r.src (entryClassified key)).1 0 t ∧
      ∀ k, OperatorAt r.src p k → token_kind t i = k ∧
        token_name t map i = TokenName.TokenSourceRange p (p+2) := by
  intro t ok map i index
  have facts := entry_tables key r fits d bytes rows errors post report
  rw [(valid_limits ..).mpr valid] at facts
  change ScannedTable (configure r (entryClassified key) (entryProfile key) rows errors) d t at facts
  let cfg := configure r (entryClassified key) (entryProfile key) rows errors
  have deep := Nat.lt_succ_self cfg.maxTok.toNat
  exact lex_table_read cfg _ fits deep (facts.run _ deep) ok map i index

theorem attempt_preserves_rejection (r : LexerRun) (t : Tokens) (p d x : UInt64) (v : UInt8 × UInt64) :
    (match attempt r t p d x v with
      | .inl u => u.rejected
      | .inr ((u,_),_) => u.rejected) = t.rejected := by
  have same : ∀ k tag, (committed t p k r.classify tag).rejected = t.rejected := by
    intro k tag
    rw [committed, symbol_write]
    cases r.classify <;> cases named_kind k <;> rfl
  rw [attempt_exact]
  by_cases full : t.kind.size.toUInt64 ≥ r.maxTok
  · rw [ite_eq_left full]
    rfl
  rw [ite_eq_right full]
  by_cases bad : profile_kind v.1 r.profile x == k_error
  · rw [ite_eq_left bad]
    by_cases over : d ≥ r.maxDiag
    · rw [ite_eq_left over]
      cases r.classify <;> rfl
    · rw [ite_eq_right over]
      exact same _ _
  · rw [ite_eq_right bad]
    exact same _ _

theorem rows_preserve_rejection (r : LexerRun) (get : ScanInput) (fuel : Nat) (t : Tokens) (p d : UInt64)
    (out : Tokens) (run : lexRows r get fuel t p d = some out) :
    out.rejected = t.rejected := by
  have done : ∀ u, (finishIR r.src u r.classify).rejected = u.rejected := by
    intro u
    cases r.classify <;> rfl
  induction fuel generalizing t p d with
  | zero => simp [lexRows] at run
  | succ fuel ih =>
    rw [lexRows] at run
    split at run
    · contradiction
    · cases run
      exact done t
    next x v _ =>
      have flag := attempt_preserves_rejection r t p d x v
      split at run
      next u h =>
        cases run
        rw [h] at flag
        exact (done u).trans flag
      next u q e h =>
        rw [h] at flag
        exact (ih u q e run).trans flag

theorem entry_accepted_iff (key : LexEntry) (r : LexerRun) (fits : r.src.size < 2^32)
    (d : Diags) (bytes rows errors : UInt64) (post : ScanDiagnostics) (report : ReportLimit) :
    let out := entryFunction key r.src d bytes rows errors (projectedScan r fits post) report
    out.1.rejected = false ↔ r.src.size.toUInt64 ≤ bytes ∧ bytes ≤ hard_source_bytes ∧
      1 ≤ rows ∧ rows ≤ hard_tokens ∧ 1 ≤ errors ∧ errors ≤ hard_diagnostics := by
  intro out
  rw [← valid_limits]
  have facts := entry_tables key r fits d bytes rows errors post report
  cases test : firstFailure r.src.size.toUInt64 bytes rows errors with
  | some f =>
    rw [test] at facts
    change out = rejection d (limitReport report d.text f) at facts
    rw [facts, (rejection_facts ..).1]
    simp
  | none =>
    rw [test] at facts
    let cfg := configure r (entryClassified key) (entryProfile key) rows errors
    change ScannedTable cfg d out.1 at facts
    have run := facts.run _ (Nat.lt_succ_self _)
    have flag := rows_preserve_rejection cfg (directRead cfg) _ _ _ _ out.1 run
    rw [flag]
    simp only [iff_true]
    cases cfg.classify
    · rfl
    · simp only [initIR, ite_true, tokens_new, «$block_tokens_new_0»]
      split <;> rename_i h
      · rw [h]
        rfl
      · rw [Bool.eq_false_iff.mpr h]
        rfl

theorem entry_execution (key : LexEntry) (r : LexerRun) (fits : r.src.size < 2^32)
    (d : Diags) (bytes rows errors : UInt64) (post : ScanDiagnostics) (report : ReportLimit)
    (base : Reader) :
    let t := (entryFunction key r.src d bytes rows errors (projectedScan r fits post) report).1
    let cfg := configure r (entryClassified key) (entryProfile key) rows errors
    let entry := initIR cfg.src cfg.classify
    t.rejected = false → ∃ bound, ∀ n ≥ bound, ∀ fuel > rows.toNat,
      lexRows cfg (asRead cfg base n) fuel entry.1 entry.2 d.code.size.toUInt64 = some t ∧
      lexRows cfg (fuelRead cfg n) fuel entry.1 entry.2 d.code.size.toUInt64 = some t := by
  intro t cfg entry accepted
  have valid := (entry_accepted_iff key r fits d bytes rows errors post report).mp accepted
  have facts := entry_tables key r fits d bytes rows errors post report
  rw [(valid_limits ..).mpr valid] at facts
  change ScannedTable cfg d t at facts
  obtain ⟨out, bound, run, _⟩ := lex_table_exact cfg base d.code.size.toUInt64 fits
  have deep := Nat.lt_succ_self cfg.maxTok.toNat
  have same := Option.some.inj ((run bound (Nat.le_refl _) _ deep).1.symm.trans (facts.run _ deep))
  rw [← same]
  exact ⟨bound, fun n hn m hm => (run n hn m hm).2⟩

end Lookup.Vesper.InternerProof
