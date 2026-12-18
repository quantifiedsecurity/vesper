namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev InnerExpr := P → Ex × P
abbrev InnerBinary := P → UInt64 → Bool → Ex × P

/-- Keep the caller's argument list, including precedence and the
pipeline flag, alongside its actual imported operation. -/
inductive ExprEntry
  | expr (body : InnerExpr)
  | primary (body : InnerExpr)
  | postfix (pipe : Bool) (body : P → Bool → Ex × P)
  | binary (min : UInt64) (pipe : Bool) (body : InnerBinary)

def innerExpr (key : ExprEntry) (p : P) :=
  match key with
  | .expr body | .primary body => body p
  | .postfix pipe body => body p pipe
  | .binary min pipe body => body p min pipe

def exprCaller (labels : LabelPass) (skip : Skipping) (n : Nat)
    (p : P) (key : ExprEntry) (report : ReportLimit) :=
  let enter := openn (exhaustion labels skip n)
  let record := openp (exhaustion labels skip n)
  match key with
  | .expr body => openf enter record p body report
  | .primary body => openq enter record p body report
  | .postfix pipe body => openm enter record p pipe body report
  | .binary min pipe body => openk enter record p min pipe body report

noncomputable def exprFuel (n : Nat) (p : P) (key : ExprEntry)
    (report : ReportLimit) : Option (Ex × P) :=
  match key with
  | .expr body => «parse_expr$fuel» n p body report
  | .primary body => «parse_primary$fuel» n p body report
  | .postfix pipe body => «parse_postfix$fuel» n p pipe body report
  | .binary min pipe body => «parse_binary_operand$fuel» n p min pipe body report

def restoreDepth (p : P) (out : Ex × P) := { out.2 with depth := p.depth }

def wrapperCost := 4
def enterOffset := 2

theorem expr_caller (labels : LabelPass) (skip : Skipping) (n : Nat)
    (p : P) (key : ExprEntry) (report : ReportLimit) :
    let enter := openn (exhaustion labels skip n) p report
    let body := innerExpr key enter.2
    exprCaller labels skip n p key report =
      if !enter.1 then (placeholder enter.2, enter.2)
      else openp (exhaustion labels skip n) (restoreDepth p body) body.1 report := by
  cases key <;> rfl

theorem expr_fuel (n : Nat) (p : P) (key : ExprEntry) (report : ReportLimit) :
    exprFuel (n+wrapperCost) p key report = (do
      let enter ← «enter$fuel» (n+enterOffset) p report
      if !enter.1 then pure (placeholder enter.2, enter.2) else
        let body := innerExpr key enter.2
        let out ← «record$fuel» n (restoreDepth p body) body.1 report
        pure (out.1,out.2)) := by
  cases key <;> rfl

def GateRun (labels : LabelPass) (skip : Skipping) (p : P) (report : ReportLimit)
    (result : Bool × P) : Prop :=
  Settles (fun n => some (openn (exhaustion labels skip n) p report)) result ∧
  Settles (fun n => «enter$fuel» n p report) result

def WrapperRun (labels : LabelPass) (skip : Skipping) (p : P) (key : ExprEntry)
    (report : ReportLimit) (result : Ex × P) : Prop :=
  Settles (fun n => some (exprCaller labels skip n p key report)) result ∧
  Settles (fun n => exprFuel n p key report) result

theorem refused_call (labels : LabelPass) (skip : Skipping) (p q : P) (key : ExprEntry)
    (report : ReportLimit) (gate : GateRun labels skip p report (false,q)) :
    WrapperRun labels skip p key report (placeholder q,q) := by
  obtain ⟨⟨a, actual⟩, ⟨b, fuel⟩⟩ := gate
  refine ⟨⟨a,?_⟩,⟨b+wrapperCost,?_⟩⟩
  · intro n h
    have eq := Option.some.inj (actual n h)
    simp only [expr_caller labels skip n p key report, eq]
    rfl
  · intro n h
    obtain ⟨k,rfl⟩ : ∃ k, n = k+wrapperCost := ⟨n-wrapperCost,by omega⟩
    simp only [expr_fuel, fuel (k+enterOffset) (by omega)]
    rfl

theorem accepted_call (labels : LabelPass) (skip : Skipping) (p u : P) (key : ExprEntry)
    (report : ReportLimit) (gate : GateRun labels skip p report (true,u)) :
    let body := innerExpr key u
    let after := restoreDepth p body
    ∃ q, Exhausted after depthKind after.max_depth report q ∧
      WrapperRun labels skip p key report (recordedDepth after q body.1) := by
  intro body after
  obtain ⟨q,path,_,_,⟨a,actual⟩,⟨b,fuel⟩⟩ := depth_exact labels skip after report body.1
  obtain ⟨⟨c,enter⟩,⟨d,enterFuel⟩⟩ := gate
  refine ⟨q,path,⟨max a c,?_⟩,⟨max b d+wrapperCost,?_⟩⟩
  · intro n h
    have eq := Option.some.inj (enter n (by omega))
    simp only [expr_caller labels skip n p key report, eq, Bool.not_true, Bool.false_eq_true, ite_false]
    exact actual n (by omega)
  · intro n h
    obtain ⟨k,rfl⟩ : ∃ k, n = k+wrapperCost := ⟨n-wrapperCost,by omega⟩
    simp only [expr_fuel, enterFuel (k+enterOffset) (by omega), Bind.bind, Option.bind]
    change Option.bind («record$fuel» k after body.1 report) (fun z => some (z.1,z.2)) = _
    simp only [fuel k (by omega)]
    rfl

def bodyState (p : P) := { p with depth := inc p.depth }

def WrapperResult (p : P) (key : ExprEntry) (report : ReportLimit) (out : Ex × P) : Prop :=
  if p.halted then out = (placeholder p,p)
  else if p.depth ≥ p.max_depth then
    ∃ q, Exhausted p depthKind p.max_depth report q ∧ out = (placeholder q,q)
  else
    let body := innerExpr key (bodyState p)
    let after := restoreDepth p body
    if after.halted then out = (placeholder after, after)
    else if widened body.1.h > after.max_depth then
      ∃ q, Exhausted after depthKind after.max_depth report q ∧ out = (placeholder q,q)
    else out = (body.1,after)

theorem wrapper_total (labels : LabelPass) (skip : Skipping) (p : P)
    (key : ExprEntry) (report : ReportLimit) :
    ∃ out, WrapperRun labels skip p key report out ∧ WrapperResult p key report out := by
  obtain ⟨q,path,act,check,_⟩ := depth_exact labels skip p report (placeholder p)
  have gate : GateRun labels skip p report (enteredDepth p q) := ⟨act,check⟩
  unfold WrapperResult
  unfold enteredDepth at gate
  split
  next h =>
    rw [ite_eq_left h] at gate
    exact ⟨_, refused_call labels skip p p key report gate, rfl⟩
  next h =>
    rw [ite_eq_right h] at gate
    split
    next full =>
      rw [ite_eq_left full] at gate
      exact ⟨_, refused_call labels skip p q key report gate, q,path,rfl⟩
    next room =>
      rw [ite_eq_right room] at gate
      obtain ⟨u,halt,run⟩ := accepted_call labels skip p (bodyState p) key report gate
      refine ⟨_,run,?_⟩
      unfold recordedDepth
      dsimp only
      split
      · rfl
      split
      · exact ⟨u,halt,rfl⟩
      · rfl

theorem halt_depth {p q : P} {kind limit : UInt64} {report : ReportLimit}
    (halt : Exhausted p kind limit report q) : q.depth = p.depth ∧ q.halted = true := by
  unfold Exhausted at halt
  split at halt
  next h =>
    rw [halt]
    exact ⟨rfl,h⟩
  obtain ⟨_,_,path⟩ := halt
  rw [drain_frame path]
  exact ⟨rfl,rfl⟩

theorem wrapper_depth {p : P} {key : ExprEntry} {report : ReportLimit} {out : Ex × P}
    (result : WrapperResult p key report out) :
    out.2.depth = p.depth ∧
    (out.2.halted = false → p.halted = false ∧ p.depth < p.max_depth ∧
      let body := innerExpr key (bodyState p)
      widened body.1.h ≤ body.2.max_depth ∧ out = (body.1,restoreDepth p body)) := by
  unfold WrapperResult at result
  split at result
  next h =>
    rw [result]
    exact ⟨rfl, fun live => False.elim (Bool.noConfusion (h.symm.trans live))⟩
  next h =>
    split at result
    · obtain ⟨q,stop,rfl⟩ := result
      obtain ⟨depth,halted⟩ := halt_depth stop
      exact ⟨depth,fun live => False.elim (Bool.noConfusion (halted.symm.trans live))⟩
    next room =>
      dsimp only at result
      split at result
      next stopped =>
        rw [result]
        exact ⟨rfl, fun live => False.elim (Bool.noConfusion (stopped.symm.trans live))⟩
      split at result
      · obtain ⟨q,stop,rfl⟩ := result
        obtain ⟨depth,halted⟩ := halt_depth stop
        exact ⟨depth,fun live => False.elim (Bool.noConfusion (halted.symm.trans live))⟩
      next short =>
        rw [result]
        exact ⟨rfl, fun _ => ⟨Bool.eq_false_iff.mpr h, UInt64.not_le.mp room,
          UInt64.not_lt.mp short,rfl⟩⟩

inductive UnitEntry
  | pattern | typeArgs

def unitCaller (labels : LabelPass) (skip : Skipping) (n : Nat) (p : P) (key : UnitEntry)
    (body : Skipping) (report : ReportLimit) :=
  let enter := openn (exhaustion labels skip n)
  match key with
  | .pattern => opent enter p body report
  | .typeArgs => openu enter p body report

noncomputable def unitFuel (n : Nat) (p : P) (key : UnitEntry) (body : Skipping)
    (report : ReportLimit) : Option (Unit × P) :=
  match key with
  | .pattern => «parse_pattern$fuel» n p body report
  | .typeArgs => «parse_type_args$fuel» n p body report

def unitResult (p : P) (gate : Bool × P) (body : Skipping) :=
  if !gate.1 then ((),gate.2) else ((),{ (body gate.2).2 with depth := p.depth })

theorem unit_caller (labels : LabelPass) (skip : Skipping) (n : Nat) (p : P) (key : UnitEntry)
    (body : Skipping) (report : ReportLimit) :
    unitCaller labels skip n p key body report =
      unitResult p (openn (exhaustion labels skip n) p report) body := by
  cases key <;> rfl

theorem unit_fuel (n : Nat) (p : P) (key : UnitEntry) (body : Skipping) (report : ReportLimit) :
    unitFuel (n+wrapperCost) p key body report = (do
      let entry ← «enter$fuel» (n+enterOffset) p report
      if !entry.1 then pure ((),entry.2)
      else pure ((),{ (body entry.2).2 with depth := p.depth })) := by
  cases key <;> rfl

theorem unit_total (labels : LabelPass) (skip : Skipping) (p : P)
    (key : UnitEntry) (body : Skipping) (report : ReportLimit) :
    ∃ q, Exhausted p depthKind p.max_depth report q ∧
      let out := unitResult p (enteredDepth p q) body
      Settles (fun n => some (unitCaller labels skip n p key body report)) out ∧
      Settles (fun n => unitFuel n p key body report) out ∧ out.2.depth = p.depth := by
  obtain ⟨q,path,⟨a,exec⟩,⟨b,fuel⟩,_⟩ := depth_exact labels skip p report (placeholder p)
  refine ⟨q,path,⟨a,?_⟩,⟨b+wrapperCost,?_⟩,?_⟩
  · intro n h
    have eq := Option.some.inj (exec n h)
    simp only [unit_caller, eq]
  · intro n h
    obtain ⟨k,rfl⟩ : ∃ k, n = k+wrapperCost := ⟨n-wrapperCost, by omega⟩
    simp only [unit_fuel, fuel (k+enterOffset) (by omega), Bind.bind, Option.bind]
    unfold unitResult
    split <;> rfl
  · unfold enteredDepth
    split
    · rfl
    split
    · exact (halt_depth path).1
    · rfl

inductive HeaderMode
  | restricted | delimited

def headerInput (mode : HeaderMode) (p : P) :=
  match mode with
  | .restricted => { p with no_struct := true }
  | .delimited => if p.surface then { p with no_struct := false } else p

def exitHeader (p : P) (out : Ex × P) := (out.1,{ out.2 with no_struct := p.no_struct })

def headerCaller (mode : HeaderMode) (labels : LabelPass) (skip : Skipping) (n : Nat)
    (p : P) (body : InnerExpr) (report : ReportLimit) :=
  let expr := openf (openn (exhaustion labels skip n)) (openp (exhaustion labels skip n))
  match mode with
  | .restricted => openw expr p body report
  | .delimited => openx expr p body report

noncomputable def headerFuel (mode : HeaderMode) (n : Nat) (p : P)
    (body : InnerExpr) (report : ReportLimit) : Option (Ex × P) :=
  match mode with
  | .restricted => «parse_restricted$fuel» n p body report
  | .delimited => «parse_dexpr$fuel» n p body report

theorem header_caller (mode : HeaderMode) (labels : LabelPass) (skip : Skipping) (n : Nat)
    (p : P) (body : InnerExpr) (report : ReportLimit) :
    headerCaller mode labels skip n p body report =
      exitHeader p (exprCaller labels skip n (headerInput mode p) (.expr body) report) := by
  cases mode
  · rfl
  · simp only [headerCaller, openx, headerInput, Id.run, pure]
    split <;> rfl

theorem header_fuel (mode : HeaderMode) (n : Nat) (p : P)
    (body : InnerExpr) (report : ReportLimit) :
    headerFuel mode (n+1) p body report = (do
      let out ← exprFuel n (headerInput mode p) (.expr body) report
      pure (exitHeader p out)) := by
  cases mode
  · rfl
  · simp only [headerFuel, «parse_dexpr$fuel», headerInput]
    split <;> rfl

theorem header_total (mode : HeaderMode) (labels : LabelPass) (skip : Skipping)
    (p : P) (body : InnerExpr) (report : ReportLimit) :
    ∃ parsed, WrapperResult (headerInput mode p) (.expr body) report parsed ∧
      let out := exitHeader p parsed
      Settles (fun n => some (headerCaller mode labels skip n p body report)) out ∧
      Settles (fun n => headerFuel mode n p body report) out ∧
      out.2.no_struct = p.no_struct ∧ out.2.depth = p.depth := by
  obtain ⟨parsed,⟨⟨a,exec⟩,⟨b,fuel⟩⟩,result⟩ :=
    wrapper_total labels skip (headerInput mode p) (.expr body) report
  refine ⟨parsed,result,⟨a,?_⟩,⟨b+1,?_⟩,rfl,?_⟩
  · intro n h
    have eq := Option.some.inj (exec n h)
    simp only [header_caller, eq]
  · rintro (_|n) h
    · omega
    · simp only [header_fuel, fuel n (by omega)]
      rfl
  · change parsed.2.depth = p.depth
    rw [(wrapper_depth result).1]
    cases mode
    · rfl
    · simp only [headerInput]
      split <;> rfl

theorem binary_entry (labels : LabelPass) (skip : Skipping) (p : P) (min : UInt64)
    (body : InnerBinary) (report : ReportLimit) :
    ∃ out, WrapperResult p (.binary min false body) report out ∧
      Settles (fun n => some (openy (openk (openn (exhaustion labels skip n))
        (openp (exhaustion labels skip n))) p min body report)) out ∧
      Settles (fun n => «parse_binary$fuel» n p min body report) out ∧
      out.2.depth = p.depth := by
  obtain ⟨out,⟨exec,⟨b,fuel⟩⟩,result⟩ := wrapper_total labels skip p (.binary min false body) report
  refine ⟨out,result,exec,⟨b+1,?_⟩,(wrapper_depth result).1⟩
  rintro (_|n) h
  · omega
  · have step := fuel n (by omega)
    change «parse_binary_operand$fuel» n p min false body report = some out at step
    simp only [«parse_binary$fuel», step]
    rfl

theorem halt_order {p q : P} {kind limit : UInt64} {report : ReportLimit}
    (stop : Exhausted p kind limit report q) (order : InOrder p) (fits : p.ntok.toNat ≤ 2^31) :
    InOrder q ∧ q.t = p.t ∧ q.ntok = p.ntok := by
  unfold Exhausted at stop
  split at stop
  · rw [stop]
    exact ⟨order,rfl,rfl⟩
  obtain ⟨_,_,path⟩ := stop
  refine ⟨drain_order path order fits, ?_⟩
  rw [drain_frame path]
  exact ⟨rfl,rfl⟩

theorem wrapper_order {p : P} {key : ExprEntry} {report : ReportLimit} {out : Ex × P}
    (result : WrapperResult p key report out) (order : InOrder p) (fits : p.ntok.toNat ≤ 2^31)
    (preserves : p.halted = false → p.depth < p.max_depth →
      let body := (innerExpr key (bodyState p)).2
      InOrder body ∧ body.t = p.t ∧ body.ntok = p.ntok) :
    InOrder out.2 ∧ out.2.t = p.t ∧ out.2.ntok = p.ntok := by
  unfold WrapperResult at result
  split at result
  · rw [result]
    exact ⟨order,rfl,rfl⟩
  next live =>
    split at result
    · obtain ⟨q,stop,rfl⟩ := result
      exact halt_order stop order fits
    next room =>
      obtain ⟨entered,same,size⟩ := preserves (Bool.eq_false_iff.mpr live) (UInt64.not_le.mp room)
      dsimp only at result
      split at result
      · rw [result]
        exact ⟨entered,same,size⟩
      split at result
      · obtain ⟨q,stop,rfl⟩ := result
        obtain ⟨ordered,t,ntok⟩ := halt_order stop entered (by
          change (innerExpr key (bodyState p)).2.ntok.toNat ≤ _
          rw [size]
          exact fits)
        exact ⟨ordered,t.trans same,ntok.trans size⟩
      · rw [result]
        exact ⟨entered,same,size⟩

end Lookup.Vesper.InternerProof
