namespace Lookup.Vesper.InternerProof
open LookupEquations

def diagnosticKind : UInt64 := 2
def syntaxCode : UInt8 := 2

def syntaxError (p : P) (msg : String) : P :=
  let i := idx p 0
  { p with d := { p.d with
      code := p.d.code.push syntaxCode
      start := p.d.start.push (narrow (parse_tstart p i))
      «end» := p.d.«end».push (narrow (parse_tend p i))
      «at» := p.d.at.push (narrow p.d.text.size.toUInt64)
      text := p.d.text.append msg.toUTF8.data } }

def errorResult (p q : P) (msg : String) :=
  if p.halted then p else
    if p.d.code.size.toUInt64 ≥ p.max_diag then q else syntaxError p msg

def errorReplay (labels : LabelPass) (skip : Skipping) (n : Nat) :=
  openError (openErrOpen (openDiag (exhaustion labels skip n)))

def errorCallCost := 7

theorem error_call (labels : LabelPass) (skip : Skipping) (n : Nat)
    (p q : P) (report : ReportLimit) (msg : String)
    (exec : exhaustion labels skip n p diagnosticKind p.max_diag report = ((), q))
    (fuel : «exhaust$fuel» (m := Option) (n+1) p diagnosticKind p.max_diag report = some ((), q)) :
    errorReplay labels skip n p msg report = ((), errorResult p q msg) ∧
    «parse_err$fuel» (m := Option) (n+1+errorCallCost) p msg report = some ((), errorResult p q msg) := by
  unfold diagnosticKind at exec fuel
  cases halted : p.halted <;> by_cases full : p.d.code.size.toUInt64 ≥ p.max_diag <;>
    simp only [errorReplay, openDiag, openErrOpen, openError, errorCallCost,
      «parse_err$fuel», «parse_err_open$fuel», «parse_diag_open$fuel»,
      «$block_parse_diag_open_0$fuel», «$block_parse_diag_open_1$fuel»,
      «$block_parse_diag_open_2$fuel», «$block_parse_diag_open_3$fuel»,
      «$block_parse_diag_open_5$fuel», «$block_parse_diag_open_6$fuel»,
      «$block_parse_diag_open_7$fuel», Id.run, pure, Bind.bind, Option.bind, errorResult,
      exec, fuel, syntaxError, syntaxCode, halted, decide_eq_true_eq, full, ite_true, ite_false,
      Bool.false_eq_true, and_self]

theorem error_exact (labels : LabelPass) (skip : Skipping) (p : P)
    (report : ReportLimit) (msg : String) :
    ∃ q, Exhausted p diagnosticKind p.max_diag report q ∧
      Settles (fun n => some (errorReplay labels skip n p msg report)) ((), errorResult p q msg) ∧
      Settles (fun n => «parse_err$fuel» n p msg report) ((), errorResult p q msg) := by
  obtain ⟨q, done, ⟨a, exec⟩, ⟨b, fuel⟩⟩ :=
    exhaust_exact labels skip p diagnosticKind p.max_diag report
  let bound := max a b
  have runs := fun n (h : n ≥ bound) =>
    error_call labels skip n p q report msg (Option.some.inj (exec n (by unfold bound at h; omega)))
      (fuel (n+1) (by unfold bound at h; omega))
  refine ⟨q, done, ⟨bound, fun n h => congrArg some (runs n h).1⟩, ⟨bound+1+errorCallCost, ?_⟩⟩
  intro n h
  obtain ⟨k, rfl⟩ : ∃ k, n = k+1+errorCallCost := ⟨n-(1+errorCallCost), by omega⟩
  exact (runs k (by omega)).2

theorem error_room {p q : P} {report : ReportLimit} (msg : String)
    (proof : Exhausted p diagnosticKind p.max_diag report q) (room : CoreRoom p) :
    CoreRoom (errorResult p q msg) := by
  unfold errorResult
  split
  · exact room
  split
  · exact room_halt proof room
  · exact room

theorem error_frame {p q : P} {report : ReportLimit} (msg : String)
    (proof : Exhausted p diagnosticKind p.max_diag report q)
    (order : InOrder p) (fits : p.ntok.toNat ≤ 2^31) :
    let out := errorResult p q msg
    InOrder out ∧ out.t = p.t ∧ out.ntok = p.ntok ∧ out.depth = p.depth ∧
      (out.halted = true ↔ p.halted = true ∨ p.d.code.size.toUInt64 ≥ p.max_diag) := by
  obtain ⟨keep, t, count⟩ := halt_order proof order fits
  obtain ⟨depth, stopped⟩ := halt_depth proof
  cases live : p.halted <;> by_cases full : p.d.code.size.toUInt64 ≥ p.max_diag <;>
    simp only [errorResult, live, full, Bool.false_eq_true, ite_false, ite_true, stopped,
      keep, t, count, depth, order, or_true, or_false, iff_self, and_self]
  exact ⟨order, rfl, rfl, rfl, by simp only [syntaxError, live, Bool.false_eq_true]⟩

/-- Both generated interfaces settle on this same error function for every
parser state and every message, independently of the two loop seeds. -/
def ErrorHandler (report : ReportLimit) (handler : ReportError) :=
  ∀ (labels : LabelPass) (skip : Skipping) (p : P) (msg : String),
    Settles (fun n => some (errorReplay labels skip n p msg report)) (handler p msg) ∧
    Settles (fun n => «parse_err$fuel» n p msg report) (handler p msg)

theorem error_handler (labels : LabelPass) (skip : Skipping) (report : ReportLimit) :
    ∃ handler, ErrorHandler report handler := by
  let stop := fun p msg => Classical.choose (error_exact labels skip p report msg)
  refine ⟨fun p msg => ((), errorResult p (stop p msg) msg), ?_⟩
  intro other rest p msg
  have own := (Classical.choose_spec (error_exact labels skip p report msg)).2.2
  obtain ⟨q, _, exec, fuel⟩ := error_exact other rest p report msg
  have same : ((), errorResult p (stop p msg) msg) = ((), errorResult p q msg) :=
    settles_unique _ own fuel
  dsimp only
  rw [same]
  exact ⟨exec, fuel⟩

theorem error_bound {report : ReportLimit} {handler : ReportError}
    (labels : LabelPass) (skip : Skipping) (bound : ErrorHandler report handler)
    (p : P) (msg : String) :
    ∃ q, Exhausted p diagnosticKind p.max_diag report q ∧ handler p msg = ((), errorResult p q msg) := by
  obtain ⟨q, halted, _, fuel⟩ := error_exact labels skip p report msg
  exact ⟨q, halted, settles_unique _ (bound labels skip p msg).2 fuel⟩

theorem binary_with_errors (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (p : P) (floor : UInt8) (pipe : Bool) (r : InfixInputs) (post : InnerPostfix)
    (expr : ∀ p, CoreRoom p → CoreRoom (r.expr p).2)
    (binary : ∀ p min pipe, CoreRoom p → CoreRoom (r.recursive p min pipe).2)
    (suffixes : PostfixRoom post) (room : CoreRoom p) :
    ∃ handler, ErrorHandler r.report handler ∧
      let actual := { r with error := handler }
      ∃ out, CoreBinaryResult labels skip base p floor pipe actual post out ∧ CoreRoom out.2 ∧
        CoreBinaryRuns labels skip base p floor pipe actual post out := by
  obtain ⟨handler, bound⟩ := error_handler labels skip r.report
  refine ⟨handler, bound, binary_inner_total labels skip base p floor pipe _ post
    ⟨?_, expr, binary⟩ suffixes room⟩
  intro s msg ready
  obtain ⟨q, proof, same⟩ := error_bound labels skip bound s msg
  change CoreRoom (handler s msg).2
  rw [same]
  exact error_room msg proof ready

end Lookup.Vesper.InternerProof
