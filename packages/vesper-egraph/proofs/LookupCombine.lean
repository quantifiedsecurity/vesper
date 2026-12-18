namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev Infix108 := Bool → Bool → Bool → UInt64 → Ex → Bool → Ex → UInt64 → InfixArgs (UInt8 → Ex × P)
abbrev Infix114 := Bool → Bool → UInt64 → Ex → UInt8 → Ex → UInt64 → InfixArgs (UInt32 → Ex × P)
abbrev Infix126 := UInt64 → Ex → UInt64 → InfixArgs (Bool → Ex × P)
abbrev InfixLoop := UInt64 → Ex → InfixArgs (Ex × P)

def checkedWrite (right : Bool) (k : UInt8) (lhs : Ex) :=
  right && k == k_eq && lhs.k == x_checked_index

def resultKind (checked right : Bool) :=
  if checked then x_match else if right then x_assign else x_binary

def resultCost (checked : Bool) :=
  if checked then 3 * branchCost else 4 * branchCost

theorem infix_result_kind (next : Infix108) (n : Nat) (cp min custom : UInt64)
    (lhs rhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) (opt simple right : Bool) :
  let checked := checkedWrite right k lhs
  let node := resultKind checked right
  openz96 next opt simple right cp lhs custom k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
    next opt simple right cp rhs checked lhs custom
      r.recursive r.consume r.error r.expr r.report min p r.op r.place node ∧
  «$block_parse_binary_inner_96$fuel» (m := Option) (n+resultCost checked) opt simple right cp lhs custom k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
    «$block_parse_binary_inner_108$fuel» n opt simple right cp rhs checked lhs custom
      r.recursive r.consume r.error r.expr r.report min p r.op r.place node := by
  cases right <;> cases tag : k == k_eq <;> cases kind : lhs.k == x_checked_index
  all_goals
    simp only [openz96, resultCost, branchCost, Nat.reduceMul, «$block_parse_binary_inner_96$fuel»,
      «$block_parse_binary_inner_100$fuel», «$block_parse_binary_inner_101$fuel»,
      «$block_parse_binary_inner_102$fuel», «$block_parse_binary_inner_103$fuel»,
      «$block_parse_binary_inner_104$fuel», «$block_parse_binary_inner_105$fuel»,
      «$block_parse_binary_inner_106$fuel», «$block_parse_binary_inner_107$fuel»,
      «$block_parse_binary_inner_109$fuel», «$block_parse_binary_inner_110$fuel»,
      «$block_parse_binary_inner_111$fuel», checkedWrite, resultKind, Id.run, pure,
      tag, kind, Bool.false_and, Bool.true_and, Bool.false_eq_true, ↓reduceIte]
    exact ⟨True.intro, True.intro⟩

def checkedHeight : UInt32 := 2

def operandHeight (checked simple : Bool) (lhs rhs : Ex) :=
  if checked then rhs.h + checkedHeight
  else if simple then hmax lhs.h rhs.h + 1
  else rhs.h

def heightCost (checked : Bool) := if checked then branchCost else 2 * branchCost

theorem infix_height_value (next : Infix114) (n : Nat) (cp min custom : UInt64)
    (lhs rhs : Ex) (r : InfixInputs) (p : P) (node : UInt8) (opt simple right checked : Bool) :
  let h := operandHeight checked simple lhs rhs
  openz108 next opt simple right cp rhs checked lhs custom
    r.recursive r.consume r.error r.expr r.report min p r.op r.place node =
    next opt right cp rhs node lhs custom
      r.recursive r.consume r.error r.expr r.report min p r.op r.place h ∧
  «$block_parse_binary_inner_108$fuel» (m := Option) (n+heightCost checked) opt simple right cp rhs checked lhs custom
    r.recursive r.consume r.error r.expr r.report min p r.op r.place node =
    «$block_parse_binary_inner_114$fuel» n opt right cp rhs node lhs custom
      r.recursive r.consume r.error r.expr r.report min p r.op r.place h := by
  cases checked <;> cases simple
  all_goals
    simp only [openz108, heightCost, branchCost, Nat.reduceMul, «$block_parse_binary_inner_108$fuel»,
      «$block_parse_binary_inner_112$fuel», «$block_parse_binary_inner_113$fuel»,
      «$block_parse_binary_inner_115$fuel»,
      «$block_parse_binary_inner_116$fuel», «$block_parse_binary_inner_117$fuel», operandHeight,
      checkedHeight, Id.run, pure, Bool.false_eq_true, ↓reduceIte]
    exact ⟨True.intro, True.intro⟩

def joinedExpr (lhs rhs : Ex) (node : UInt8) (h : UInt32) :=
  parse_ex node (widened lhs.start) (widened rhs.end) (hmax lhs.h h)

def resultPure (right opt : Bool) (lhs rhs : Ex) := !right && !opt && lhs.pure && rhs.pure

def purityCost := 3 * branchCost

theorem infix_purity (next : Infix126) (n : Nat) (cp min custom : UInt64)
    (lhs rhs : Ex) (r : InfixInputs) (p : P) (node : UInt8) (opt right : Bool) (h : UInt32) :
  let value := joinedExpr lhs rhs node h
  let flag := resultPure right opt lhs rhs
  openz114 next opt right cp rhs node lhs custom
    r.recursive r.consume r.error r.expr r.report min p r.op r.place h =
    next cp value custom r.recursive r.consume r.error r.expr r.report min p r.op r.place flag ∧
  «$block_parse_binary_inner_114$fuel» (m := Option) (n+purityCost) opt right cp rhs node lhs custom
    r.recursive r.consume r.error r.expr r.report min p r.op r.place h =
    «$block_parse_binary_inner_126$fuel» n cp value custom
      r.recursive r.consume r.error r.expr r.report min p r.op r.place flag := by
  simp only [openz114, purityCost, branchCost, Nat.reduceMul, «$block_parse_binary_inner_114$fuel»,
    «$block_parse_binary_inner_118$fuel», «$block_parse_binary_inner_119$fuel»,
    «$block_parse_binary_inner_120$fuel», «$block_parse_binary_inner_121$fuel»,
    «$block_parse_binary_inner_122$fuel», «$block_parse_binary_inner_123$fuel»,
    «$block_parse_binary_inner_124$fuel», «$block_parse_binary_inner_125$fuel», joinedExpr, widened,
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

def assembled (base : Shifter) (n : Nat) (next : InfixLoop) :=
  openz96 (openz108 (openz114 (openz126 (openr (shiftLoop base n)) next)))

def assembleCost (custom : UInt64) (checked : Bool) :=
  insertCost custom + purityCost + heightCost checked + resultCost checked

theorem infix_insert (next : InfixLoop) (base : Shifter) (n : Nat)
    (cp min custom : UInt64) (e : Ex) (r : InfixInputs) (p q : P) (flag : Bool)
    (insert : custom ≠ 0 →
      openr (shiftLoop base n) p cp (insertionKind custom) = ((), q))
    (fuel : custom ≠ 0 →
      «start_node_at$fuel» (m := Option) n p cp (insertionKind custom) = some ((), q)) :
  let u := if custom != 0 then (finish_node q).2 else p
  let value := { e with pure := flag }
  openz126 (openr (shiftLoop base n)) next cp e custom
    r.recursive r.consume r.error r.expr r.report min p r.op r.place flag =
    next cp value r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
  «$block_parse_binary_inner_126$fuel» (m := Option) (n+insertCost custom) cp e custom
    r.recursive r.consume r.error r.expr r.report min p r.op r.place flag =
    «$block_parse_binary_inner_129$fuel» n cp value
      r.recursive r.consume r.error r.expr r.report min u r.op r.place := by
  by_cases zero : custom = 0
  · subst custom
    simp only [openz126, insertCost, branchCost, «$block_parse_binary_inner_126$fuel»,
      «$block_parse_binary_inner_128$fuel», Id.run, pure, bne_self_eq_false,
      Bool.false_eq_true, ↓reduceIte]
    exact ⟨True.intro, True.intro⟩
  have read := insert zero
  have run := fuel zero
  unfold insertionKind pipeEvent dottedEvent at read run
  cases h : custom == pipePower
  all_goals
    unfold pipePower at h read run
    simp only [h, Bool.false_eq_true, ↓reduceIte] at read run
    simp only [openz126, insertCost, branchCost, Nat.reduceMul, «$block_parse_binary_inner_126$fuel»,
      «$block_parse_binary_inner_127$fuel», «$block_parse_binary_inner_130$fuel»,
      «$block_parse_binary_inner_131$fuel», «$block_parse_binary_inner_132$fuel»,
      Id.run, pure, bne_iff_ne.mpr zero, h, Bool.false_eq_true, ↓reduceIte,
      read, run, Bind.bind, Option.bind]
    exact ⟨True.intro, True.intro⟩

theorem infix_assemble (next : InfixLoop) (base : Shifter) (n : Nat)
    (cp min custom : UInt64) (lhs rhs : Ex) (r : InfixInputs) (p q : P) (k : UInt8) (opt simple right : Bool)
    (insert : custom ≠ 0 → openr (shiftLoop base n) p cp (insertionKind custom) = ((), q))
    (fuel : custom ≠ 0 → «start_node_at$fuel» (m := Option) n p cp (insertionKind custom) = some ((), q)) :
  let u := if custom != 0 then (finish_node q).2 else p
  let value := leftResult lhs rhs right opt simple k
  let checked := checkedWrite right k lhs
  assembled base n next opt simple right cp lhs custom k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
    next cp value r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
  «$block_parse_binary_inner_96$fuel» (m := Option) (n+assembleCost custom checked) opt simple right cp lhs custom k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
    «$block_parse_binary_inner_129$fuel» n cp value
      r.recursive r.consume r.error r.expr r.report min u r.op r.place := by
  intro u value checked
  let node := resultKind checked right
  let h := operandHeight checked simple lhs rhs
  let finish := openz126 (openr (shiftLoop base n)) next
  have d := infix_insert next base n cp min custom (joinedExpr lhs rhs node h) r p q
    (resultPure right opt lhs rhs) insert fuel
  have c := infix_purity finish (n+insertCost custom) cp min custom lhs rhs r p node opt right h
  have b := infix_height_value (openz114 finish) (n+insertCost custom+purityCost)
    cp min custom lhs rhs r p node opt simple right checked
  have a := infix_result_kind (openz108 (openz114 finish))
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
  openz129 (openp (exhaustion labels skip n)) next

theorem infix_record (labels : LabelPass) (skip : Skipping) (n : Nat)
    (next : InfixLoop) (cp min : UInt64) (e : Ex) (r : InfixInputs) (p : P) (out : Ex × P)
    (record : openp (exhaustion labels skip n) p e r.report = out)
    (fuel : «record$fuel» (m := Option) n p e r.report = some out) :
  let u := out.2
  recordResult labels skip n next cp e
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    next cp out.1 r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
  «$block_parse_binary_inner_129$fuel» (m := Option) (n+1) cp e
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    «$block_parse_binary_inner_25$fuel» n cp out.1
      r.recursive r.consume r.error r.expr r.report min u r.op r.place := by
  cases out
  simp only [recordResult, openz129, «$block_parse_binary_inner_129$fuel», record, fuel, Id.run, pure,
    Bind.bind, Option.bind]
  exact ⟨True.intro, True.intro⟩

theorem record_exact (labels : LabelPass) (skip : Skipping) (p : P) (e : Ex) (r : InfixInputs) :
  ∃ (halted : P) (budget : Nat), Exhausted p depthKind p.max_depth r.report halted ∧
    ∀ n ≥ budget, ∀ (next : InfixLoop) (cp min : UInt64),
    let out := recordedDepth p halted e
    let u := out.2
    recordResult labels skip n next cp e
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      next cp out.1 r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
    «$block_parse_binary_inner_129$fuel» (m := Option) (n+1) cp e
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      «$block_parse_binary_inner_25$fuel» n cp out.1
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
    returnOperand labels skip base n next opt simple right cp lhs 0 k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
      next cp out.1 r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
    «$block_parse_binary_inner_96$fuel» (m := Option) (n+1+assembleCost 0 checked) opt simple right cp lhs 0 k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
      «$block_parse_binary_inner_25$fuel» n cp out.1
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
  openz63 (openU (openV (skipLoop skip n))) (openp (exhaustion labels skip n)) next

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
  castLoop labels skip n next cp lhs k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    next cp out.1 r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
  «$block_parse_binary_inner_63$fuel» (m := Option) (n+castReadCost valid+1) cp lhs k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    «$block_parse_binary_inner_25$fuel» n cp out.1
      r.recursive r.consume r.error r.expr r.report min u r.op r.place := by
  unfold castTarget at test
  unfold targetResult castValue widened at record write
  cases out
  cases valid
  all_goals
    simp only [targetParser, castMessage, castReadCost, castAdvanceCost, branchCost,
      Bool.false_eq_true, ↓reduceIte, Bool.true_or, Bool.false_or, Nat.reduceMul]
      at second advance record write read
    simp only [castLoop, openz63, castReadCost, branchCost, Nat.reduceMul,
      «$block_parse_binary_inner_63$fuel», «$block_parse_binary_inner_66$fuel»,
      «$block_parse_binary_inner_67$fuel», «$block_parse_binary_inner_68$fuel»,
      «$block_parse_binary_inner_69$fuel», «$block_parse_binary_inner_70$fuel»,
      «$block_parse_binary_inner_71$fuel», «$block_parse_binary_inner_72$fuel»,
      «$block_parse_binary_inner_73$fuel», «$block_parse_binary_inner_74$fuel», Id.run, pure, first, read,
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
    castLoop labels skip n next cp lhs k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      next cp out.1 r.recursive r.consume r.error r.expr r.report min u r.op r.place ∧
    «$block_parse_binary_inner_63$fuel» (m := Option) (n+castReadCost valid+1) cp lhs k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      «$block_parse_binary_inner_25$fuel» n cp out.1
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
