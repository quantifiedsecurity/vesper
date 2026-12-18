namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev InnerPostfix := P → Bool → Ex × P
abbrev PrefixArgs (α : Type) := InnerBinary → ConsumeFn → ReportError → InnerExpr → ReportLimit →
  UInt64 → P → Bool → InnerPostfix → OperatorRead → PlaceRead → α
abbrev Infix9 := UInt64 → UInt8 → PrefixArgs (Bool → Ex × P)
abbrev Infix10 := UInt64 → UInt8 → InfixArgs (Ex × P)
abbrev Infix11 := UInt64 → PrefixArgs (Ex × P)

def unaryPower : UInt64 := 24

def unaryFlag (k : UInt8) :=
  k == k_minus || k == k_bang || k == k_tilde || k == k_star

def unaryCheckCost := 3 * branchCost + 1

theorem prefix_decision (next : Infix9) (n : Nat) (min : UInt64) (pipe : Bool)
    (r : InfixInputs) (post : InnerPostfix) (p : P) :
  let cp := p.ev.size.toUInt64
  let k := kind p
  openz next p min pipe r.op r.place r.consume r.error r.recursive r.expr post r.report =
    next cp k
      r.recursive r.consume r.error r.expr r.report min p pipe post r.op r.place (unaryFlag k) ∧
  «parse_binary_inner$fuel» (m := Option) (n+unaryCheckCost) p min pipe r.op r.place r.consume r.error
    r.recursive r.expr post r.report =
    «$block_parse_binary_inner_9$fuel» n cp k
      r.recursive r.consume r.error r.expr r.report min p pipe post r.op r.place (unaryFlag k) := by
  simp only [openz, unaryCheckCost, branchCost, Nat.reduceMul, «parse_binary_inner$fuel»,
    «$block_parse_binary_inner_0$fuel», «$block_parse_binary_inner_1$fuel»,
    «$block_parse_binary_inner_2$fuel», «$block_parse_binary_inner_3$fuel»,
    «$block_parse_binary_inner_4$fuel», «$block_parse_binary_inner_5$fuel»,
    «$block_parse_binary_inner_6$fuel», «$block_parse_binary_inner_7$fuel»,
    «$block_parse_binary_inner_8$fuel», Id.run, pure, unaryFlag]
  cases kind p == k_minus <;> cases kind p == k_bang <;> cases kind p == k_tilde <;>
    exact ⟨rfl, rfl⟩

theorem prefix_split (unary : Infix10) (plain : Infix11) (n : Nat) (cp min : UInt64)
    (pipe : Bool) (r : InfixInputs) (post : InnerPostfix) (p : P) (k : UInt8) (flag : Bool) :
  openz9 unary plain cp k
    r.recursive r.consume r.error r.expr r.report min p pipe post r.op r.place flag =
    (if flag then unary cp k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place
     else plain cp r.recursive r.consume r.error r.expr r.report min p pipe post r.op r.place) ∧
  «$block_parse_binary_inner_9$fuel» (m := Option) (n+1) cp k
    r.recursive r.consume r.error r.expr r.report min p pipe post r.op r.place flag =
    (if flag then «$block_parse_binary_inner_10$fuel» n cp k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place
     else «$block_parse_binary_inner_11$fuel» n cp
       r.recursive r.consume r.error r.expr r.report min p pipe post r.op r.place) := by
  cases flag <;> simp only [openz9, «$block_parse_binary_inner_9$fuel», Bool.false_eq_true, ↓reduceIte,
    Id.run, pure] <;>
    exact ⟨True.intro, True.intro⟩

def postfixEntrance (labels : LabelPass) (skip : Skipping) (n : Nat) (next : InfixLoop) :=
  let halt := exhaustion labels skip n
  openz11 (openm (openn halt) (openp halt)) (openz12 next)

theorem prefix_postfix (labels : LabelPass) (skip : Skipping) (n : Nat) (next : InfixLoop)
    (cp min : UInt64) (pipe : Bool) (r : InfixInputs) (post : InnerPostfix) (p q : P)
    (lhs : Ex)
    (exec : exprCaller labels skip n p (.postfix pipe post) r.report = (lhs, q))
    (fuel : exprFuel (n+1) p (.postfix pipe post) r.report = some (lhs, q)) :
  postfixEntrance labels skip n next cp
    r.recursive r.consume r.error r.expr r.report min p pipe post r.op r.place =
    next cp lhs r.recursive r.consume r.error r.expr r.report min q r.op r.place ∧
  «$block_parse_binary_inner_11$fuel» (m := Option) (n+branchCost) cp
    r.recursive r.consume r.error r.expr r.report min p pipe post r.op r.place =
    «$block_parse_binary_inner_25$fuel» n cp lhs
      r.recursive r.consume r.error r.expr r.report min q r.op r.place := by
  simp only [exprCaller, exprFuel] at exec fuel
  simp only [postfixEntrance, openz11, openz12, branchCost, «$block_parse_binary_inner_11$fuel»,
    «$block_parse_binary_inner_12$fuel», exec, fuel,
    Id.run, pure, Bind.bind, Option.bind]
  exact ⟨True.intro, True.intro⟩

def unaryValue (p q : P) (k : UInt8) (v : Ex) : Ex :=
  let negated := k == k_minus && v.k == x_int
  let node := if negated then parse_ex x_int (parse_cur_start p) (last_end q) 0
              else parse_ex x_unary (parse_cur_start p) (last_end q) v.h
  { node with pure := k != k_star && (v.k == x_int || v.pure) }

def unaryReadCost (k : UInt8) :=
  if k != k_star then 4 * branchCost + 1 else 3 * branchCost + 1

def unaryEntrance (labels : LabelPass) (skip : Skipping) (n : Nat) (next : InfixLoop) :=
  let halt := exhaustion labels skip n
  openz10 (openU (openV (skipLoop skip n))) (openy (openk (openn halt) (openp halt))) (openz12 next)

theorem prefix_unary (labels : LabelPass) (skip : Skipping) (n : Nat) (next : InfixLoop)
    (cp min i : UInt64) (r : InfixInputs) (p u q : P) (k : UInt8) (v : Ex)
    (read : openU (openV (skipLoop skip n)) p = (i, u))
    (bump : «bump$fuel» (m := Option) (n+unaryReadCost k) p = some (i, u))
    (exec : let halt := exhaustion labels skip n
      openy (openk (openn halt) (openp halt)) u unaryPower r.recursive r.report = (v, q))
    (fuel : «parse_binary$fuel» (m := Option) (n+unaryReadCost k) u unaryPower
      r.recursive r.report = some (v, q)) :
  let lhs := unaryValue p q k v
  unaryEntrance labels skip n next cp k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    next cp lhs r.recursive r.consume r.error r.expr r.report min q r.op r.place ∧
  «$block_parse_binary_inner_10$fuel» (m := Option) (n+unaryReadCost k+1) cp k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    «$block_parse_binary_inner_25$fuel» n cp lhs
      r.recursive r.consume r.error r.expr r.report min q r.op r.place := by
  unfold unaryPower at exec fuel
  cases star : k != k_star <;> cases minus : k == k_minus <;> cases int : v.k == x_int
  all_goals
    simp only [unaryReadCost, branchCost, Nat.reduceMul, star, Bool.false_eq_true, ↓reduceIte]
      at bump fuel
    simp only [unaryEntrance, unaryValue, unaryReadCost, branchCost, Nat.reduceMul, openz10, openz12,
      «$block_parse_binary_inner_10$fuel», «$block_parse_binary_inner_12$fuel»,
      «$block_parse_binary_inner_13$fuel», «$block_parse_binary_inner_14$fuel»,
      «$block_parse_binary_inner_15$fuel», «$block_parse_binary_inner_16$fuel»,
      «$block_parse_binary_inner_17$fuel», «$block_parse_binary_inner_18$fuel»,
      «$block_parse_binary_inner_19$fuel», «$block_parse_binary_inner_20$fuel»,
      «$block_parse_binary_inner_21$fuel», «$block_parse_binary_inner_22$fuel»,
      «$block_parse_binary_inner_23$fuel», «$block_parse_binary_inner_24$fuel», Id.run, pure,
      read, bump, exec, fuel, Bind.bind, Option.bind, star, minus, int,
      Bool.false_and, Bool.true_and, Bool.false_or, Bool.true_or, Bool.false_eq_true, ↓reduceIte]
    exact ⟨True.intro, True.intro⟩

def prefixCost (k : UInt8) :=
  (if unaryFlag k then unaryReadCost k + 1 else branchCost) + 1 + unaryCheckCost

def initialParser (labels : LabelPass) (skip : Skipping) (n : Nat) (next : InfixLoop) :=
  openz (openz9 (unaryEntrance labels skip n next) (postfixEntrance labels skip n next))

def UnaryPath (p : P) (r : InfixInputs) (lhs : Ex) (q : P) : Prop :=
  ∃ (cursor : P) (value : Ex), ToOperator cursor.pos p cursor ∧ cursor.t = p.t ∧
    Settles (fun n => «bump$fuel» n p) (cursor.pos,afterBump cursor) ∧
    WrapperResult (afterBump cursor) (.binary unaryPower false r.recursive) r.report (value, q) ∧
    lhs = unaryValue p q (kind p) value

def FirstOperand (p : P) (pipe : Bool) (r : InfixInputs) (post : InnerPostfix)
    (lhs : Ex) (q : P) : Prop :=
  if unaryFlag (kind p) then UnaryPath p r lhs q
  else WrapperResult p (.postfix pipe post) r.report (lhs, q)

theorem prefix_exact (labels : LabelPass) (skip : Skipping) (p : P) (pipe : Bool)
    (r : InfixInputs) (post : InnerPostfix) :
  ∃ (lhs : Ex) (q : P) (budget : Nat),
    FirstOperand p pipe r post lhs q ∧
    ∀ n ≥ budget, ∀ (next : InfixLoop) (min : UInt64),
    let cp := p.ev.size.toUInt64
    initialParser labels skip n next p min pipe r.op r.place r.consume r.error
      r.recursive r.expr post r.report =
      next cp lhs r.recursive r.consume r.error r.expr r.report min q r.op r.place ∧
    «parse_binary_inner$fuel» (m := Option) (n+prefixCost (kind p)) p min pipe r.op r.place r.consume r.error
      r.recursive r.expr post r.report =
      «$block_parse_binary_inner_25$fuel» n cp lhs
        r.recursive r.consume r.error r.expr r.report min q r.op r.place := by
  let cp := p.ev.size.toUInt64
  let k := kind p
  have select := fun (n extra : Nat) (next : InfixLoop) (min : UInt64) =>
    prefix_decision (openz9 (unaryEntrance labels skip n next)
      (postfixEntrance labels skip n next)) (n+extra+1) min pipe r post p
  have choose := fun (n extra : Nat) (next : InfixLoop) (min : UInt64) =>
    prefix_split (unaryEntrance labels skip n next) (postfixEntrance labels skip n next)
      (n+extra) cp min pipe r post p k (unaryFlag k)
  cases flag : unaryFlag (kind p)
  · obtain ⟨⟨lhs, q⟩, ⟨⟨a, read⟩, ⟨b, exec⟩⟩, result⟩ := wrapper_total labels skip p (.postfix pipe post) r.report
    refine ⟨lhs, q, max a b,?_,?_⟩
    · simp only [FirstOperand, flag, Bool.false_eq_true,↓reduceIte]
      exact result
    intro n enough next min
    have path := prefix_postfix labels skip n next cp min pipe r post p q lhs
      (Option.some.inj (read n (by omega))) (exec _ (by omega))
    have head := select n branchCost next min
    have fork := choose n branchCost next min
    unfold k at fork
    simp only [flag, Bool.false_eq_true,↓reduceIte] at fork head
    simp only [prefixCost, flag, Bool.false_eq_true,↓reduceIte,← Nat.add_assoc]
    exact ⟨head.1.trans (fork.1.trans path.1), head.2.trans (fork.2.trans path.2)⟩
  · obtain ⟨cursor, walk, same, _, _, ⟨a, read⟩, ⟨b, bump⟩⟩ := bump_ready skip p
    obtain ⟨⟨v, q⟩, result, ⟨c, exec⟩, ⟨d, fuel⟩, _⟩ :=
      binary_entry labels skip (afterBump cursor) unaryPower r.recursive r.report
    refine ⟨unaryValue p q k v, q, max (max a b) (max c d),?_,?_⟩
    · simp only [FirstOperand, flag,↓reduceIte]
      exact ⟨cursor, v, walk, same, ⟨b, bump⟩, result, rfl⟩
    intro n enough next min
    have path := prefix_unary labels skip n next cp min cursor.pos r p (afterBump cursor) q k v
      (Option.some.inj (read n (by omega))) (bump _ (by omega))
      (Option.some.inj (exec n (by omega))) (fuel _ (by omega))
    have head := select n (unaryReadCost k+1) next min
    have fork := choose n (unaryReadCost k+1) next min
    unfold k at fork
    simp only [flag,↓reduceIte] at fork head
    simp only [prefixCost, flag,↓reduceIte,← Nat.add_assoc]
    exact ⟨head.1.trans (fork.1.trans path.1), head.2.trans (fork.2.trans path.2)⟩

def PostfixRoom (post : InnerPostfix) :=
  ∀ p pipe, CoreRoom p → CoreRoom (post p pipe).2

theorem prefix_room {p q : P} {pipe : Bool} {r : InfixInputs} {post : InnerPostfix}
    {lhs : Ex} (calls : PreservesRoom r) (suffixes : PostfixRoom post)
    (room : CoreRoom p) (path : FirstOperand p pipe r post lhs q) : CoreRoom q := by
  unfold FirstOperand at path
  split at path
  · obtain ⟨cursor, v, walk, _, _, result, _⟩ := path
    have ready := room_skip walk room
    exact room_wrapper (key := .binary unaryPower false r.recursive) ready
      (calls.binary (bodyState (afterBump cursor)) unaryPower false ready) result
  · exact room_wrapper (key := .postfix pipe post) room (suffixes (bodyState p) pipe room) path

theorem trace_room {labels : LabelPass} {skip : Skipping} {base : Shifter}
    {p : P} {lhs : Ex} {r : InfixInputs} {floor : UInt8} {out : Ex × P}
    (calls : PreservesRoom r) (room : CoreRoom p)
    (trace : InfixTrace labels skip base r floor p lhs out) : CoreRoom out.2 := by
  induction trace with
  | @done p lhs out step _ =>
    obtain ⟨halted, cast, ordinary, halt, _, _, branch⟩ := step
    have stopped := room_halt halt room
    unfold continueStep at branch
    split at branch
    · rw [LoopAction.done.inj branch]; exact room
    split at branch
    · rw [LoopAction.done.inj branch]; exact stopped
    split at branch
    · rw [LoopAction.done.inj branch]
      unfold enteredDepth
      split
      · exact room
      split
      · exact stopped
      · exact room
    split at branch <;> contradiction
  | more step _ _ ih => exact ih (iteration_progress calls room step).1

def CoreBinaryResult (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (p : P) (floor : UInt8) (pipe : Bool) (r : InfixInputs) (post : InnerPostfix)
    (out : Ex × P) : Prop :=
  ∃ lhs q, FirstOperand p pipe r post lhs q ∧ InfixTrace labels skip base r floor q lhs out

def compiledInner (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (r : InfixInputs) (post : InnerPostfix) (n : Nat) (plan : List LoopLayer) (seed : InfixLoop) :
    InnerBinary :=
  fun p min pipe =>
    initialParser labels skip n (replayLoop labels skip base seed plan) p min pipe r.op r.place r.consume r.error
      r.recursive r.expr post r.report

def CoreBinaryRuns (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (p : P) (floor : UInt8) (pipe : Bool) (r : InfixInputs) (post : InnerPostfix)
    (out : Ex × P) : Prop :=
  let min := floor.toUInt64
  ∃ (budget : Nat) (plan : Nat → List LoopLayer),
    ∀ n ≥ budget, ∀ seed : InfixLoop,
      compiledInner labels skip base r post n (plan n) seed p min pipe = out ∧
      «parse_binary_inner$fuel» (m := Option) (n+prefixCost (kind p)) p min pipe r.op r.place r.consume r.error
        r.recursive r.expr post r.report = some out

/-- From the actual opening token, including all unary and postfix paths, through the
last core infix iteration. Only recursive imports and explicit readers remain open. -/
theorem binary_inner_total (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (p : P) (floor : UInt8) (pipe : Bool) (r : InfixInputs) (post : InnerPostfix)
    (calls : PreservesRoom r) (suffixes : PostfixRoom post) (room : CoreRoom p) :
  ∃ out, CoreBinaryResult labels skip base p floor pipe r post out ∧ CoreRoom out.2 ∧
    CoreBinaryRuns labels skip base p floor pipe r post out := by
  obtain ⟨lhs, q, a, first, head⟩ := prefix_exact labels skip p pipe r post
  have ready := prefix_room calls suffixes room first
  obtain ⟨out, path, ⟨b, plan, tail⟩, _⟩ := loop_total labels skip base q lhs r floor calls ready
  refine ⟨out, ⟨lhs, q, first, path⟩, trace_room calls ready path, max a b, plan,?_⟩
  intro n enough seed
  have start := head n (by omega) (replayLoop labels skip base seed (plan n)) floor.toUInt64
  have endState := tail n (by omega) seed p.ev.size.toUInt64
  exact ⟨start.1.trans endState.1, start.2.trans endState.2⟩

def binaryReturn (p : P) (gate : Bool × P) (body : Ex × P) (halted : P) :=
  if !gate.1 then (placeholder gate.2, gate.2)
  else recordedDepth (restoreDepth p body) halted body.1

theorem binary_return_depth {p stopped halted : P} {body : Ex × P} {report : ReportLimit}
    (start : Exhausted p depthKind p.max_depth report stopped)
    (finish : let u := restoreDepth p body
      Exhausted u depthKind u.max_depth report halted) :
    (binaryReturn p (enteredDepth p stopped) body halted).2.depth = p.depth := by
  have onEntry : (enteredDepth p stopped).2.depth = p.depth ∨
      (enteredDepth p stopped).1 = true := by
    unfold enteredDepth
    split
    · exact .inl rfl
    split
    · exact .inl (halt_depth start).1
    · exact .inr rfl
  unfold binaryReturn
  split
  next denied =>
    rcases onEntry with eq | live
    · exact eq
    · simp [live] at denied
  unfold recordedDepth
  split
  · rfl
  split
  · exact (halt_depth finish).1
  · rfl

/-- Substitute the generated inner program at the actual operand wrapper. The body is
evaluated at the state returned by the depth gate. The wrapper short-circuits on refusal. -/
theorem binary_operand_total (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (p : P) (floor : UInt8) (pipe : Bool) (r : InfixInputs) (post : InnerPostfix)
    (calls : PreservesRoom r) (suffixes : PostfixRoom post) (room : CoreRoom p) :
  let min := floor.toUInt64
  ∃ (stopped halted : P) (body : Ex × P) (budget : Nat) (plan : Nat → List LoopLayer),
    let gate := enteredDepth p stopped
    let restored := restoreDepth p body
    let out := binaryReturn p gate body halted
    Exhausted p depthKind p.max_depth r.report stopped ∧
    CoreBinaryResult labels skip base gate.2 floor pipe r post body ∧
    Exhausted restored depthKind restored.max_depth r.report halted ∧
    out.2.depth = p.depth ∧
    ∀ n ≥ budget, ∀ seed : InfixLoop,
      let inner := compiledInner labels skip base r post n (plan n) seed
      let halt := exhaustion labels skip n
      openk (openn halt) (openp halt) p min pipe inner r.report = out ∧
      «parse_binary_operand$fuel» (m := Option) (n+wrapperCost) p min pipe inner r.report = some out ∧
      «parse_binary_inner$fuel» (m := Option) (n+prefixCost (kind gate.2))
        gate.2 min pipe r.op r.place r.consume r.error
          r.recursive r.expr post r.report = some body := by
  intro min
  obtain ⟨stopped, start, ⟨a, enter⟩, ⟨b, enterFuel⟩, _⟩ :=
    depth_exact labels skip p r.report (placeholder p)
  let gate := enteredDepth p stopped
  have gateRoom : CoreRoom gate.2 := by
    unfold gate enteredDepth
    split
    · exact room
    split
    · exact room_halt start room
    · exact room
  obtain ⟨body, path, _, ⟨c, plan, runs⟩⟩ :=
    binary_inner_total labels skip base gate.2 floor pipe r post calls suffixes gateRoom
  let restored := restoreDepth p body
  obtain ⟨halted, finish, _, _, ⟨d, write⟩, ⟨e, writeFuel⟩⟩ :=
    depth_exact labels skip restored r.report body.1
  refine ⟨stopped, halted, body, max (max a b) (max c (max d e)), plan, start, path, finish,
    binary_return_depth start finish,?_⟩
  intro n enough seed
  let inner := compiledInner labels skip base r post n (plan n) seed
  let key := ExprEntry.binary min pipe inner
  have bodyRun := runs n (by omega) seed
  have head := expr_caller labels skip n p key r.report
  have fuel := expr_fuel n p key r.report
  have read : innerExpr key gate.2 = body := bodyRun.1
  have actual : openn (exhaustion labels skip n) p r.report = gate :=
    Option.some.inj (enter n (by omega))
  have checked : «enter$fuel» (m := Option) (n+enterOffset) p r.report = some gate :=
    enterFuel _ (by omega)
  have record : openp (exhaustion labels skip n) (restoreDepth p body) body.1 r.report =
      recordedDepth (restoreDepth p body) halted body.1 :=
    Option.some.inj (write n (by omega))
  have recordFuel : «record$fuel» (m := Option) n (restoreDepth p body) body.1 r.report =
      some (recordedDepth (restoreDepth p body) halted body.1) := writeFuel n (by omega)
  simp only [actual, read, record] at head
  refine ⟨head,?_, bodyRun.2⟩
  apply fuel.trans
  simp only [checked, read, recordFuel, Bind.bind, Option.bind, pure]
  change _ = some (binaryReturn p gate body halted)
  unfold binaryReturn
  cases gate.1 <;> rfl

theorem start_shape (p q : P) (k : UInt8) (value : Ex) :
  let first := unaryValue p q k value
  let literal := k == k_minus && value.k == x_int
  first.k = (if literal then x_int else x_unary) ∧
    first.h = (if literal then 1 else value.h + 1) ∧
    first.start = narrow (parse_cur_start p) ∧ first.end = narrow (last_end q) ∧
    first.pure = (k != k_star && (value.k == x_int || value.pure)) := by
  unfold unaryValue
  cases (k == k_minus && value.k == x_int) <;> exact ⟨rfl, rfl, rfl, rfl, rfl⟩

/-- Different choices of the ultimately unused base procedures cannot change the
answer. The same full generated program must return both at a common fuel. -/
theorem inner_unique {labels labels' : LabelPass} {skip skip' : Skipping}
    {base base' : Shifter} {p : P} {floor : UInt8} {pipe : Bool} {r : InfixInputs}
    {post : InnerPostfix} {one two : Ex × P}
    (first : CoreBinaryRuns labels skip base p floor pipe r post one)
    (second : CoreBinaryRuns labels' skip' base' p floor pipe r post two) : one = two := by
  obtain ⟨a, _, left⟩ := first
  obtain ⟨b, _, right⟩ := second
  let seed : InfixLoop := fun _ e _ _ _ _ _ _ q _ _ => (e, q)
  exact Option.some.inj ((left (max a b) (by omega) seed).2.symm.trans
    (right (max a b) (by omega) seed).2)

end Lookup.Vesper.InternerProof
