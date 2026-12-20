namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev DecimalWriter := Array UInt8 → UInt64 → Unit × Array UInt8

/-- Unroll the extracted entry once per recursive call. -/
def decimalLoop (seed : DecimalWriter) : Nat → DecimalWriter
  | 0 => seed
  | n+1 => openDecimal (decimalLoop seed n)

def radix : Nat := 10
def asciiZero : Nat := 48

def digit (v : Nat) := UInt8.ofInt (Int.ofNat (v % radix + asciiZero))

def decimal (v : Nat) : Array UInt8 :=
  if radix ≤ v then (decimal (v / radix)).push (digit v)
  else #[digit v]
termination_by v
decreasing_by unfold radix at *; omega

theorem decimal_step (v : UInt64) :
    (v ≥ radix.toUInt64 ↔ radix ≤ v.toNat) ∧
      (v / radix.toUInt64).toNat = v.toNat / radix ∧
      UInt8.ofInt (Int.ofNat ((v % radix.toUInt64 + asciiZero.toUInt64).toNat)) = digit v.toNat := by
  refine ⟨Iff.rfl, ?_, ?_⟩
  · rw [UInt64.toNat_div]
    rfl
  · unfold digit
    rw [UInt64.toNat_add, UInt64.toNat_mod]
    congr 2
    change (v.toNat % radix + asciiZero) % UInt64.size = _
    apply Nat.mod_eq_of_lt
    unfold radix asciiZero UInt64.size
    omega

/-- One layer for each possible digit in a UInt64. -/
def decimalBudget := 20

theorem decimal_bound (v : UInt64) : v.toNat < radix ^ decimalBudget := by
  exact Nat.lt_of_lt_of_le v.toNat_lt (by decide)

theorem decimal_exact (seed : DecimalWriter) (buf : Array UInt8) (v : UInt64) (n : Nat)
    (positive : 0 < n) (fits : v.toNat < radix ^ n) :
    decimalLoop seed n buf v = ((), buf ++ decimal v.toNat) ∧
    «push_decimal$fuel» (m := Option) n buf v = some ((), buf ++ decimal v.toNat) := by
  induction n generalizing v with
  | zero => omega
  | succ n ih =>
    obtain ⟨compare, quotient, rest⟩ := decimal_step v
    rw [decimal]
    simp only [decimalLoop, openDecimal, «push_decimal$fuel», Id.run, pure, Bind.bind, Option.bind,
      decide_eq_true_eq]
    erw [rest]
    by_cases large : radix ≤ v.toNat
    · have smaller : (v / radix.toUInt64).toNat < radix ^ n := by
        rw [quotient, Nat.div_lt_iff_lt_mul (by decide)]
        exact Nat.pow_succ radix n ▸ fits
      have more : 0 < n := by
        cases n with
        | zero => rw [Nat.pow_one] at fits; omega
        | succ => omega
      obtain ⟨exec, fuel⟩ := ih _ more smaller
      simp only [large, ite_true, Array.append_push]
      erw [ite_eq_left (compare.mpr large), ite_eq_left (compare.mpr large), exec, fuel, quotient]
      exact ⟨rfl, rfl⟩
    · simp only [large, ite_false, Array.append_singleton]
      erw [ite_eq_right (mt compare.mp large), ite_eq_right (mt compare.mp large)]
      exact ⟨rfl, rfl⟩

/-- The bytes read back to the supplied number, are all ASCII digits,
and begin with zero exactly when the number is zero. -/
theorem decimal_ready (seed : DecimalWriter) (n : Nat) (ready : n ≥ decimalBudget)
    (buf : Array UInt8) (v : UInt64) :
    decimalLoop seed n buf v = ((), buf ++ decimal v.toNat) ∧
    «push_decimal$fuel» (m := Option) n buf v = some ((), buf ++ decimal v.toNat) := by
  apply decimal_exact _ _ _ n (by unfold decimalBudget at ready; omega)
  exact Nat.lt_of_lt_of_le (decimal_bound v) (Nat.pow_le_pow_right (by decide) ready)

def tokensKind : UInt64 := 1

def limitName (kind : UInt64) : String :=
  if kind == sourceBytesKind then "SourceBytes" else
  if kind == tokensKind then "Tokens" else
  if kind == diagnosticKind then "Diagnostics" else
  if kind == depthKind then "Depth" else "Configuration"

def renderedLimit (buf : Array UInt8) (kind limit observed retained : UInt64) :=
  buf ++ (limitName kind).toUTF8.data ++ " limit ".toUTF8.data ++ decimal limit.toNat ++
    "; observed ".toUTF8.data ++ decimal observed.toNat ++
    "; retained ".toUTF8.data ++ decimal retained.toNat ++ " bytes".toUTF8.data

theorem render_exact (seed : DecimalWriter) (n : Nat) (ready : n ≥ decimalBudget)
    (buf : Array UInt8) (kind limit observed retained : UInt64) :
    let out := ((), renderedLimit buf kind limit observed retained)
    openMessage (decimalLoop seed n) buf kind limit observed retained = out ∧
      «print_limit_message_observed$fuel» (m := Option) (n+1) buf kind limit observed retained =
        some out := by
  have run := fun b v => (decimal_ready seed n ready b v).1
  have fuel := fun b v => (decimal_ready seed n ready b v).2
  simp only [openMessage, «print_limit_message_observed$fuel», Id.run, pure, Bind.bind, Option.bind,
    renderedLimit, limitName, sourceBytesKind, tokensKind, diagnosticKind, depthKind]
  repeat' split
  all_goals
    simp only [*, ite_true]
    exact ⟨rfl, rfl⟩

def limitHandler : ReportLimit := fun buf kind limit observed retained =>
  ((), renderedLimit buf kind limit observed retained)

def LimitRenderer (report : ReportLimit) :=
  ∀ (seed : DecimalWriter) (buf : Array UInt8) (kind limit observed retained : UInt64),
    let out := report buf kind limit observed retained
    Settles (fun n => some (openMessage (decimalLoop seed n) buf kind limit observed retained)) out ∧
    Settles (fun n => «print_limit_message_observed$fuel» n buf kind limit observed retained) out

theorem render_handler : LimitRenderer limitHandler := by
  intro seed buf kind limit observed retained
  refine ⟨⟨decimalBudget, fun n h =>
    congrArg some (render_exact seed n h buf kind limit observed retained).1⟩, ⟨decimalBudget+1, ?_⟩⟩
  intro n h
  obtain ⟨k, rfl⟩ : ∃ k, n = k+1 := ⟨n-1, by omega⟩
  exact (render_exact seed k (by omega) buf kind limit observed retained).2

theorem parser_limit (p : P) (kind limit : UInt64) (buf : Array UInt8) :
    parserMessage p kind limit limitHandler buf =
      renderedLimit buf kind limit (limit+1) p.src.size.toUInt64 := by
  rfl

theorem lexer_limit (buf : Array UInt8) (n bytes rows errors : UInt64) :
    lex_preflight buf n bytes rows errors limitHandler =
      match firstFailure n bytes rows errors with
      | some f => (1, renderedLimit buf f.kind f.limit f.observed 0)
      | none => (0, buf) := by
  rw [emitted_preflight]
  rfl

theorem digit_code (v : Nat) : (digit v).toNat = v % radix + asciiZero := by
  unfold digit UInt8.ofInt
  simp
  unfold radix asciiZero
  omega

def readDigit (n : Nat) (code : UInt8) := n * radix + (code.toNat - asciiZero)

theorem decimal_read (v : Nat) :
    (decimal v).foldl readDigit 0 = v ∧
      (∀ d ∈ decimal v, asciiZero ≤ d.toNat ∧ d.toNat < asciiZero + radix) ∧
      ((decimal v)[0]? = some (digit 0) ↔ v = 0) := by
  induction v using Nat.strongRecOn with
  | ind v ih =>
    rw [decimal]
    have code := digit_code v
    have range : asciiZero ≤ (digit v).toNat ∧ (digit v).toNat < asciiZero + radix := by
      unfold radix asciiZero at *
      omega
    split
    next large =>
      obtain ⟨read, values, first⟩ := ih (v / radix) (by unfold radix at *; omega)
      refine ⟨?_, ?_, ?_⟩
      · rw [Array.foldl_push, read, readDigit, code]
        unfold radix asciiZero
        omega
      · intro d mem
        rcases Array.mem_push.mp mem with earlier | rfl
        · exact values d earlier
        · exact range
      · have size : (decimal (v / radix)).size > 0 := by
          rw [decimal]
          split <;> simp
        rw [Array.getElem?_push_lt size, ← Array.getElem?_eq_getElem size, first]
        unfold radix at *
        omega
    next small =>
      refine ⟨?_, ?_, ?_⟩
      · change readDigit 0 (digit v) = _
        rw [readDigit, code]
        unfold radix asciiZero at *
        omega
      · simpa using range
      · simp only [Array.getElem?_singleton, ite_true, Option.some.injEq, ← UInt8.toNat_inj, digit_code]
        unfold radix asciiZero at *
        omega

private theorem render_append (buf : Array UInt8) (kind limit observed retained : UInt64) :
    renderedLimit (buf ++ #[]) kind limit observed retained =
      buf ++ renderedLimit #[] kind limit observed retained := by
  simp only [renderedLimit, Array.append_assoc, Array.empty_append]

theorem emitted_diagnostic {p q : P} {kind limit : UInt64}
    (stop : Exhausted p kind limit limitHandler q) (live : p.halted = false) :
    ∃ u, RetainedDiagnostics p.d p.max_diag u ∧
      q.d.code = u.code.push limitCode ∧
      q.d.start = u.start.push (narrow (parse_cur_start p)) ∧
      q.d.«end» = u.«end».push (narrow (parse_cur_start p)) ∧
      q.d.at = u.at.push (narrow u.text.size.toUInt64) ∧
      q.d.text = u.text ++ renderedLimit #[] kind limit (limit+1) p.src.size.toUInt64 ∧
      q.d.labels = u.labels ∧ q.d.label_text = u.label_text := by
  simp only [Exhausted, live, Bool.false_eq_true, ite_false, reported, parser_limit] at stop
  obtain ⟨u, keep, path⟩ := stop
  refine ⟨u, keep, ?_⟩
  rw [drain_frame path]
  refine ⟨rfl, rfl, rfl, rfl, ?_, rfl, rfl⟩
  exact render_append u.text kind limit (limit+1) p.src.size.toUInt64

/-- Supply both diagnostic callbacks to every iteration of the binary loop. -/
theorem binary_diagnostics (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (p : P) (floor : UInt8) (pipe : Bool) (r : InfixInputs) (post : InnerPostfix)
    (expr : ∀ p, CoreRoom p → CoreRoom (r.expr p).2)
    (binary : ∀ p min pipe, CoreRoom p → CoreRoom (r.recursive p min pipe).2)
    (suffixes : PostfixRoom post) (room : CoreRoom p) :
    LimitRenderer limitHandler ∧ ∃ handler, ErrorHandler limitHandler handler ∧
      let actual := { r with error := handler, report := limitHandler }
      ∃ out, CoreBinaryResult labels skip base p floor pipe actual post out ∧ CoreRoom out.2 ∧
        CoreBinaryRuns labels skip base p floor pipe actual post out := by
  exact ⟨render_handler, binary_with_errors labels skip base p floor pipe
    { r with report := limitHandler } post expr binary suffixes room⟩

end Lookup.Vesper.InternerProof
