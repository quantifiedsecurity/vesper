namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev Infix120 := Ex → UInt64 → Bool → UInt64 → Bool → Bool → Ex → Bool → InfixArgs (UInt8 → Ex × P)
abbrev Infix126 := Ex → UInt64 → Bool → UInt64 → Bool → Ex → UInt8 → InfixArgs (UInt32 → Ex × P)
abbrev Infix138 := UInt64 → UInt64 → Ex → InfixArgs (Bool → Ex × P)
abbrev Infix141 := UInt64 → Ex → InfixArgs (Ex × P)
abbrev InfixLoop := Ex → UInt64 → InfixArgs (Ex × P)

def checkedWrite (right : Bool) (k : UInt8) (lhs : Ex) :=
  right && k == k_eq && lhs.k == x_checked_index

def resultKind (checked right : Bool) :=
  if checked then x_match else if right then x_assign else x_binary

def resultCost (checked : Bool) :=
  if checked then 3 * branchCost else 4 * branchCost

theorem infix_result_kind (next : Infix120) (n : Nat) (cp min custom : UInt64)
    (lhs rhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) (opt simple right : Bool) :
  let checked := checkedWrite right k lhs
  let node := resultKind checked right
  openz108 next lhs custom k opt cp simple right
    r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
    next lhs custom opt cp simple right rhs checked
      r.recursive r.consume r.error r.expr r.report min p r.op r.place node ∧
  «$block_parse_binary_inner_135$fuel» (m := Option) (n+resultCost checked) lhs custom k opt cp simple right
    r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
    «$block_parse_binary_inner_147$fuel» n lhs custom opt cp simple right rhs checked
      r.recursive r.consume r.error r.expr r.report min p r.op r.place node := by
  cases right <;> cases tag : k == k_eq <;> cases kind : lhs.k == x_checked_index
  all_goals
    simp only [openz108, resultCost, branchCost, Nat.reduceMul, «$block_parse_binary_inner_135$fuel»,
      «$block_parse_binary_inner_139$fuel», «$block_parse_binary_inner_140$fuel»,
      «$block_parse_binary_inner_141$fuel», «$block_parse_binary_inner_142$fuel»,
      «$block_parse_binary_inner_143$fuel», «$block_parse_binary_inner_144$fuel»,
      «$block_parse_binary_inner_145$fuel», «$block_parse_binary_inner_146$fuel»,
      «$block_parse_binary_inner_148$fuel», «$block_parse_binary_inner_149$fuel»,
      «$block_parse_binary_inner_150$fuel», checkedWrite, resultKind, Id.run, pure,
      tag, kind, Bool.false_and, Bool.true_and, Bool.false_eq_true, ↓reduceIte]
    exact ⟨True.intro, True.intro⟩

def checkedHeight : UInt32 := 2

def operandHeight (checked simple : Bool) (lhs rhs : Ex) :=
  if checked then rhs.h + checkedHeight
  else if simple then hmax lhs.h rhs.h + 1
  else rhs.h

def heightCost (checked : Bool) := if checked then branchCost else 2 * branchCost

theorem infix_height_value (next : Infix126) (n : Nat) (cp min custom : UInt64)
    (lhs rhs : Ex) (r : InfixInputs) (p : P) (node : UInt8) (opt simple right checked : Bool) :
  let h := operandHeight checked simple lhs rhs
  openz120 next lhs custom opt cp simple right rhs checked
    r.recursive r.consume r.error r.expr r.report min p r.op r.place node =
    next lhs custom opt cp right rhs node
      r.recursive r.consume r.error r.expr r.report min p r.op r.place h ∧
  «$block_parse_binary_inner_147$fuel» (m := Option) (n+heightCost checked) lhs custom opt cp simple right rhs checked
    r.recursive r.consume r.error r.expr r.report min p r.op r.place node =
    «$block_parse_binary_inner_153$fuel» n lhs custom opt cp right rhs node
      r.recursive r.consume r.error r.expr r.report min p r.op r.place h := by
  cases checked <;> cases simple
  all_goals
    simp only [openz120, heightCost, branchCost, Nat.reduceMul, «$block_parse_binary_inner_147$fuel»,
      «$block_parse_binary_inner_151$fuel», «$block_parse_binary_inner_152$fuel»,
      «$block_parse_binary_inner_154$fuel»,
      «$block_parse_binary_inner_155$fuel», «$block_parse_binary_inner_156$fuel», operandHeight,
      checkedHeight, Id.run, pure, Bool.false_eq_true, ↓reduceIte]
    exact ⟨True.intro, True.intro⟩

def joinedExpr (lhs rhs : Ex) (node : UInt8) (h : UInt32) :=
  parse_ex node (widened lhs.start) (widened rhs.end) (hmax lhs.h h)

def resultPure (right opt : Bool) (lhs rhs : Ex) := !right && !opt && lhs.pure && rhs.pure

def purityCost := 3 * branchCost

theorem infix_purity (next : Infix138) (n : Nat) (cp min custom : UInt64)
    (lhs rhs : Ex) (r : InfixInputs) (p : P) (node : UInt8) (opt right : Bool) (h : UInt32) :
  let value := joinedExpr lhs rhs node h
  let flag := resultPure right opt lhs rhs
  openz126 next lhs custom opt cp right rhs node
    r.recursive r.consume r.error r.expr r.report min p r.op r.place h =
    next custom cp value r.recursive r.consume r.error r.expr r.report min p r.op r.place flag ∧
  «$block_parse_binary_inner_153$fuel» (m := Option) (n+purityCost) lhs custom opt cp right rhs node
    r.recursive r.consume r.error r.expr r.report min p r.op r.place h =
    «$block_parse_binary_inner_165$fuel» n custom cp value
      r.recursive r.consume r.error r.expr r.report min p r.op r.place flag := by
  simp only [openz126, purityCost, branchCost, Nat.reduceMul, «$block_parse_binary_inner_153$fuel»,
    «$block_parse_binary_inner_157$fuel», «$block_parse_binary_inner_158$fuel»,
    «$block_parse_binary_inner_159$fuel», «$block_parse_binary_inner_160$fuel»,
    «$block_parse_binary_inner_161$fuel», «$block_parse_binary_inner_162$fuel»,
    «$block_parse_binary_inner_163$fuel», «$block_parse_binary_inner_164$fuel», joinedExpr, widened,
    resultPure, Id.run, pure]
  cases right <;> cases opt <;> cases lhs.pure <;> exact ⟨rfl, rfl⟩

def pipeEvent : UInt32 := 221
def dottedEvent : UInt32 := 222

def insertionKind (custom : UInt64) : UInt32 :=
  if custom == pipePower then pipeEvent else dottedEvent

def insertCost (custom : UInt64) := if custom != 0 then 2 * branchCost else branchCost

def leftResult (lhs rhs : Ex) (right opt simple : Bool) (k : UInt8) : Ex :=
  let checked := checkedWrite right k lhs
  let node := resultKind checked right
  let h := operandHeight checked simple lhs rhs
  { joinedExpr lhs rhs node h with pure := resultPure right opt lhs rhs }

def assembled (base : Shifter) (n : Nat) (next : Infix141) :=
  openz108 (openz120 (openz126 (openz138 (openr (shiftLoop base n)) next)))

def assembleCost (custom : UInt64) (checked : Bool) :=
  insertCost custom + purityCost + heightCost checked + resultCost checked

private theorem shift_frame (n : Nat) (i cp : UInt64) (kind : UInt32) (p q : P)
    (run : «$block_start_node_at_1$fuel» (m := Option) n i cp kind p = some ((), q)) :
    {p with ev := q.ev} = q := by
  match n with
  | 0 => contradiction
  | 1 | 2 =>
    rw [«$block_start_node_at_1$fuel»] at run
    split at run <;> contradiction
  | n+3 =>
    rw [«$block_start_node_at_1$fuel»] at run
    split at run
    · have eq := congrArg Prod.snd (Option.some.inj run)
      change replaceEvent p cp (nodeEvent + kind) = q at eq
      rw [← eq]
      rfl
    · exact shift_frame n (i-1) cp kind
        (replaceEvent p i (u32_at p.ev (i-1))) q run

private theorem insert_frame {n : Nat} {cp : UInt64} {kind : UInt32} {p q : P}
    (run : «start_node_at$fuel» (m := Option) n p cp kind = some ((), q)) :
    {p with ev := q.ev} = q := by
  match n with
  | 0 | 1 => contradiction
  | n+2 => exact shift_frame n p.ev.size.toUInt64 cp kind {p with ev := p.ev.push 0} q run

theorem infix_insert (next : Infix141) (base : Shifter) (n : Nat)
    (cp min custom : UInt64) (e : Ex) (r : InfixInputs) (p q : P) (flag : Bool)
    (insert : custom ≠ 0 →
      openr (shiftLoop base n) p cp (insertionKind custom) = ((), q))
    (fuel : custom ≠ 0 →
      «start_node_at$fuel» (m := Option) n p cp (insertionKind custom) = some ((), q)) :
  let u := if custom != 0 then (finish_node q).2 else p
  let value := { e with pure := flag }
  openz138 (openr (shiftLoop base n)) next custom cp e
    r.recursive r.consume r.error r.expr r.report min p r.op r.place flag =
    next cp value r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
  «$block_parse_binary_inner_165$fuel» (m := Option) (n+insertCost custom) custom cp e
    r.recursive r.consume r.error r.expr r.report min p r.op r.place flag =
    «$block_parse_binary_inner_168$fuel» n cp value
      r.recursive r.consume r.error r.expr r.report min u r.op r.place := by
  by_cases zero : custom = 0
  · subst custom
    simp only [openz138, insertCost, branchCost, «$block_parse_binary_inner_165$fuel»,
      «$block_parse_binary_inner_167$fuel», Id.run, pure, bne_self_eq_false,
      Bool.false_eq_true, ↓reduceIte]
    exact ⟨True.intro, True.intro⟩
  have read := insert zero
  have run := fuel zero
  have frame := insert_frame run
  have closed : {p with ev := (finish_node q).2.ev} = (finish_node q).2 :=
    congrArg (fun state => (finish_node state).2) frame
  unfold insertionKind pipeEvent dottedEvent at read run
  cases h : custom == pipePower
  all_goals
    unfold pipePower at h read run
    simp only [h, Bool.false_eq_true, ↓reduceIte] at read run
    simp only [openz138, insertCost, branchCost, Nat.reduceMul, «$block_parse_binary_inner_165$fuel»,
      «$block_parse_binary_inner_166$fuel», «$block_parse_binary_inner_169$fuel»,
      «$block_parse_binary_inner_170$fuel», «$block_parse_binary_inner_171$fuel»,
      Id.run, pure, bne_iff_ne.mpr zero, h, Bool.false_eq_true, ↓reduceIte,
      read, run, Bind.bind, Option.bind, frame, closed]
    exact ⟨True.intro, True.intro⟩

theorem infix_assemble (next : Infix141) (base : Shifter) (n : Nat)
    (cp min custom : UInt64) (lhs rhs : Ex) (r : InfixInputs) (p q : P) (k : UInt8) (opt simple right : Bool)
    (insert : custom ≠ 0 → openr (shiftLoop base n) p cp (insertionKind custom) = ((), q))
    (fuel : custom ≠ 0 → «start_node_at$fuel» (m := Option) n p cp (insertionKind custom) = some ((), q)) :
  let u := if custom != 0 then (finish_node q).2 else p
  let value := leftResult lhs rhs right opt simple k
  let checked := checkedWrite right k lhs
  assembled base n next lhs custom k opt cp simple right
    r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
    next cp value r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
  «$block_parse_binary_inner_135$fuel» (m := Option) (n+assembleCost custom checked) lhs custom k opt cp simple right
    r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
    «$block_parse_binary_inner_168$fuel» n cp value
      r.recursive r.consume r.error r.expr r.report min u r.op r.place := by
  intro u value checked
  let node := resultKind checked right
  let h := operandHeight checked simple lhs rhs
  let finish := openz138 (openr (shiftLoop base n)) next
  have d := infix_insert next base n cp min custom (joinedExpr lhs rhs node h) r p q
    (resultPure right opt lhs rhs) insert fuel
  have c := infix_purity finish (n+insertCost custom) cp min custom lhs rhs r p node opt right h
  have b := infix_height_value (openz126 finish) (n+insertCost custom+purityCost)
    cp min custom lhs rhs r p node opt simple right checked
  have a := infix_result_kind (openz120 (openz126 finish))
    (n+insertCost custom+purityCost+heightCost checked) cp min custom lhs rhs r p k opt simple right
  simp only [assembleCost, ← Nat.add_assoc]
  exact ⟨a.1.trans (b.1.trans (c.1.trans d.1)), a.2.trans (b.2.trans (c.2.trans d.2))⟩

theorem result_fields (lhs rhs : Ex) (right opt simple : Bool) (k : UInt8) :
    let value := leftResult lhs rhs right opt simple k
    let checked := checkedWrite right k lhs
    let h := operandHeight checked simple lhs rhs
    value.k = resultKind checked right ∧ value.start = lhs.start ∧ value.end = rhs.end ∧
      value.h = hmax lhs.h h + 1 ∧ value.pure = resultPure right opt lhs rhs := by
  exact ⟨rfl, narrow_wide lhs.start, narrow_wide rhs.end, rfl, rfl⟩

def recordResult (labels : LabelPass) (skip : Skipping) (n : Nat) (next : InfixLoop) :=
  openz141 (openp (exhaustion labels skip n)) next

theorem infix_record (labels : LabelPass) (skip : Skipping) (n : Nat)
    (next : InfixLoop) (cp min : UInt64) (e : Ex) (r : InfixInputs) (p : P) (out : Ex × P)
    (record : openp (exhaustion labels skip n) p e r.report = out)
    (fuel : «record$fuel» (m := Option) n p e r.report = some out) :
  let u := out.2
  recordResult labels skip n next cp e
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    next out.1 cp r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
  «$block_parse_binary_inner_168$fuel» (m := Option) (n+1) cp e
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    «$block_parse_binary_inner_64$fuel» n out.1 cp
      r.recursive r.consume r.error r.expr r.report min u r.op r.place := by
  cases out
  simp only [recordResult, openz141, «$block_parse_binary_inner_168$fuel», record, fuel, Id.run, pure,
    Bind.bind, Option.bind]
  exact ⟨True.intro, True.intro⟩

theorem record_exact (labels : LabelPass) (skip : Skipping) (p : P) (e : Ex) (r : InfixInputs) :
  ∃ (halted : P) (budget : Nat), Exhausted p depthKind p.max_depth r.report halted ∧
    ∀ n ≥ budget, ∀ (next : InfixLoop) (cp min : UInt64),
    let out := recordedDepth p halted e
    let u := out.2
    recordResult labels skip n next cp e
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      next out.1 cp r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
    «$block_parse_binary_inner_168$fuel» (m := Option) (n+1) cp e
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      «$block_parse_binary_inner_64$fuel» n out.1 cp
        r.recursive r.consume r.error r.expr r.report min u r.op r.place := by
  obtain ⟨halted, path, _, _, ⟨a, record⟩, ⟨b, fuel⟩⟩ := depth_exact labels skip p r.report e
  refine ⟨halted, max a b, path,?_⟩
  intro n enough next cp min
  exact infix_record labels skip n next cp min e r p (recordedDepth p halted e)
    (Option.some.inj (record n (by omega))) (fuel n (by omega))

theorem record_order {p halted : P} {r : InfixInputs} (e : Ex)
    (halt : Exhausted p depthKind p.max_depth r.report halted)
    (order : InOrder p) (fits : p.ntok.toNat ≤ 2^31) :
    let q := (recordedDepth p halted e).2
    InOrder q ∧ q.t = p.t ∧ q.ntok = p.ntok ∧ q.depth = p.depth := by
  unfold recordedDepth
  split
  · exact ⟨order, rfl, rfl, rfl⟩
  split
  · obtain ⟨ordered, table, count⟩ := halt_order halt order fits
    exact ⟨ordered, table, count,(halt_depth halt).1⟩
  · exact ⟨order, rfl, rfl, rfl⟩

def returnOperand (labels : LabelPass) (skip : Skipping) (base : Shifter) (n : Nat) (next : InfixLoop) :=
  assembled base (n+1) (recordResult labels skip n next)

theorem infix_return (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (lhs rhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) (opt simple right : Bool) :
  let value := leftResult lhs rhs right opt simple k
  let checked := checkedWrite right k lhs
  ∃ (halted : P) (budget : Nat), Exhausted p depthKind p.max_depth r.report halted ∧
    ∀ n ≥ budget, ∀ (next : InfixLoop) (cp min : UInt64),
    let out := recordedDepth p halted value
    let u := out.2
    returnOperand labels skip base n next lhs 0 k opt cp simple right
      r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
      next out.1 cp r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
    «$block_parse_binary_inner_135$fuel» (m := Option) (n+1+assembleCost 0 checked) lhs 0 k opt cp simple right
      r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
      «$block_parse_binary_inner_64$fuel» n out.1 cp
        r.recursive r.consume r.error r.expr r.report min u r.op r.place := by
  intro value checked
  obtain ⟨halted, b, path, record⟩ := record_exact labels skip p value r
  refine ⟨halted, b, path,?_⟩
  intro n enough next cp min
  have assembly := infix_assemble (recordResult labels skip n next) base (n+1)
    cp min 0 lhs rhs r p p k opt simple right (fun ne => absurd rfl ne) (fun ne => absurd rfl ne)
  have endState := record n enough next cp min
  exact ⟨assembly.1.trans endState.1, assembly.2.trans endState.2⟩

def castTarget (q : P) (k : UInt8) :=
  is_cast_target_word (tword q (idx q 0)) (k == k_cast_widen)

def castMessage := "expected a numeric cast target type"

def targetParser (r : InfixInputs) (q : P) (valid : Bool) :=
  if valid then q else (r.error q castMessage).2

def targetResult (r : InfixInputs) (q v : P) (valid : Bool) :=
  let u := targetParser r q valid
  if valid || «at» u k_lower || «at» u k_upper then v else u

def castValue (lhs : Ex) (p : P) :=
  { parse_ex x_unary (widened lhs.start) (last_end p) lhs.h with pure := lhs.pure }

def castLoop (labels : LabelPass) (skip : Skipping) (n : Nat) (next : InfixLoop) :=
  openz75 (openU (openV (skipLoop skip n))) (openp (exhaustion labels skip n)) next

def castReadCost (valid : Bool) := if valid then branchCost else 3 * branchCost

def castAdvanceCost (valid : Bool) := if valid then 1 else branchCost

theorem cast_step (labels : LabelPass) (skip : Skipping) (n : Nat) (next : InfixLoop)
    (cp min i j : UInt64) (lhs : Ex) (r : InfixInputs) (p q v : P) (k : UInt8)
    (valid : Bool) (test : castTarget q k = valid) (out : Ex × P)
    (first : openU (openV (skipLoop skip n)) p = (i, q))
    (read : «bump$fuel» (m := Option) (n+castReadCost valid) p = some (i, q))
    (second : openU (openV (skipLoop skip n)) (targetParser r q valid) = (j, v))
    (advance : «bump$fuel» (m := Option) (n+castAdvanceCost valid)
      (targetParser r q valid) = some (j, v))
    (record : let u := targetResult r q v valid
      openp (exhaustion labels skip n) u (castValue lhs u) r.report = out)
    (write : let u := targetResult r q v valid
      «record$fuel» (m := Option) n u (castValue lhs u) r.report = some out) :
  let u := out.2
  castLoop labels skip n next lhs k cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    next out.1 cp r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
  «$block_parse_binary_inner_102$fuel» (m := Option) (n+castReadCost valid+1) lhs k cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    «$block_parse_binary_inner_64$fuel» n out.1 cp
      r.recursive r.consume r.error r.expr r.report min u r.op r.place := by
  unfold castTarget at test
  unfold targetResult castValue widened at record write
  cases out
  cases valid
  all_goals
    simp only [targetParser, castMessage, castReadCost, castAdvanceCost, branchCost,
      Bool.false_eq_true, ↓reduceIte, Bool.true_or, Bool.false_or, Nat.reduceMul]
      at second advance record write read
    simp only [castLoop, openz75, castReadCost, branchCost, Nat.reduceMul,
      «$block_parse_binary_inner_102$fuel», «$block_parse_binary_inner_105$fuel»,
      «$block_parse_binary_inner_106$fuel», «$block_parse_binary_inner_107$fuel»,
      «$block_parse_binary_inner_108$fuel», «$block_parse_binary_inner_109$fuel»,
      «$block_parse_binary_inner_110$fuel», «$block_parse_binary_inner_111$fuel»,
      «$block_parse_binary_inner_112$fuel», «$block_parse_binary_inner_113$fuel», Id.run, pure, first, read,
      test, Bool.false_eq_true, ↓reduceIte, Bind.bind, Option.bind,
      invoke_err, «$block_invoke_err_0», second, advance, record, write]
  · cases l : «at» (r.error q castMessage).2 k_lower <;>
      cases u : «at» (r.error q castMessage).2 k_upper
    all_goals
      unfold castMessage at l u
      simp only [l, u, Bool.false_or, Bool.true_or, Bool.false_eq_true,↓reduceIte] at record write
      simp only [Bool.false_eq_true,↓reduceIte, l, u, record, write]
      exact ⟨True.intro, True.intro⟩
  · exact ⟨True.intro, True.intro⟩

/-- Exact cast recovery. On a nonnumeric word the error handler runs before consuming it.
Recovery leaves a non-word token for the next iteration. -/
theorem cast_total (labels : LabelPass) (skip : Skipping) (p : P) (k : UInt8)
    (lhs : Ex) (r : InfixInputs) :
  ∃ (first second halted : P) (budget : Nat),
    let q := afterBump first
    let valid := castTarget q k
    let target := targetParser r q valid
    let after := targetResult r q (afterBump second) valid
    let out := recordedDepth after halted (castValue lhs after)
    let u := out.2
    ToOperator first.pos p first ∧ first.t = p.t ∧
    ToOperator second.pos target second ∧ second.t = target.t ∧
    Settles (fun n => «bump$fuel» n p) (first.pos,q) ∧
    Settles (fun n => «bump$fuel» n target) (second.pos,afterBump second) ∧
    Exhausted after depthKind after.max_depth r.report halted ∧
    ∀ n ≥ budget, ∀ (next : InfixLoop) (cp min : UInt64),
    castLoop labels skip n next lhs k cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      next out.1 cp r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
    «$block_parse_binary_inner_102$fuel» (m := Option) (n+castReadCost valid+1) lhs k cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      «$block_parse_binary_inner_64$fuel» n out.1 cp
        r.recursive r.consume r.error r.expr r.report min u r.op r.place := by
  obtain ⟨first, one, t, _, _, ⟨a, read⟩, ⟨b, fuel⟩⟩ := bump_ready skip p
  let q := afterBump first
  let valid := castTarget q k
  let target := targetParser r q valid
  obtain ⟨second, two, s, _, _, ⟨c, advance⟩, ⟨d, step⟩⟩ := bump_ready skip target
  let v := afterBump second
  let after := targetResult r q v valid
  let value := castValue lhs after
  obtain ⟨halted, path, _, _, ⟨e, record⟩, ⟨f, write⟩⟩ := depth_exact labels skip after r.report value
  refine ⟨first, second, halted, max (max a b) (max (max c d) (max e f)),?_⟩
  dsimp only
  refine ⟨one, t, two, s, ⟨b, fuel⟩, ⟨d, step⟩, path,?_⟩
  intro n enough next cp min
  exact cast_step labels skip n next cp min first.pos second.pos lhs r p q v k valid rfl
    (recordedDepth after halted value) (Option.some.inj (read n (by omega))) (fuel _ (by omega))
    (Option.some.inj (advance n (by omega))) (step _ (by omega))
    (Option.some.inj (record n (by omega))) (write n (by omega))

end Lookup.Vesper.InternerProof
