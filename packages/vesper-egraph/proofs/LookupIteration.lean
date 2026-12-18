namespace Lookup.Vesper.InternerProof
open LookupEquations

inductive LoopAction
  | done (value : Ex × P)
  | again (value : Ex × P)

def loopReply {α : Type} (stop more : Ex × P → α) : LoopAction → α
  | .done x => stop x
  | .again x => more x

theorem loop_reply {α : Type} (stop more : Ex × P → α) (step : BinaryStep)
    (p halted : P) (lhs : Ex) (cast ordinary : Ex × P) (a b : α)
    (castPath : step.cast = true → a = more cast)
    (ordinaryPath : step.cast = false → b = more ordinary) :
  continueStep stop step p halted lhs a b =
    loopReply stop more (continueStep LoopAction.done step p halted lhs
      (.again cast) (.again ordinary)) := by
  unfold continueStep
  split
  · rfl
  split
  · rfl
  split
  · rfl
  split
  · exact castPath (by assumption)
  · exact ordinaryPath (by simp_all)

def castAfter (r : InfixInputs) (k : UInt8) (first second : P) :=
  let q := afterBump first
  targetResult r q (afterBump second) (castTarget q k)

def CastPath (p : P) (lhs : Ex) (r : InfixInputs) (k : UInt8) (out : Ex × P) : Prop :=
  ∃ first second halted : P,
    let q := afterBump first
    let target := targetParser r q (castTarget q k)
    let after := castAfter r k first second
    ToOperator first.pos p first ∧ first.t = p.t ∧
    ToOperator second.pos target second ∧ second.t = target.t ∧
    Settles (fun n => «bump$fuel» n p) (first.pos,q) ∧
    Settles (fun n => «bump$fuel» n target) (second.pos,afterBump second) ∧
    Exhausted after depthKind after.max_depth r.report halted ∧
    out = recordedDepth after halted (castValue lhs after)

def OrdinaryPath (p : P) (lhs : Ex) (r : InfixInputs) (k : UInt8) (step : BinaryStep)
    (out : Ex × P) : Prop :=
  ∃ (cursor : P) (rhs : Ex) (q halted : P),
    let place := checkedPlace p r lhs 0 k
    let value := leftResult lhs rhs step.right_expr step.option_operator place.1 k
    ToOperator cursor.pos place.2 cursor ∧ cursor.t = place.2.t ∧
    Settles (fun n => «bump$fuel» n place.2) (cursor.pos,afterBump cursor) ∧
    WrapperResult (afterBump cursor) (rhsEntry r step) r.report (rhs, q) ∧
    q.depth = (afterBump cursor).depth ∧
    Exhausted q depthKind q.max_depth r.report halted ∧
    out = recordedDepth q halted value

def Iteration (p : P) (lhs : Ex) (r : InfixInputs) (floor : UInt8) (action : LoopAction) : Prop :=
  let k := kind p
  let step := binary_step k 0 floor
  ∃ (halted : P) (cast ordinary : Ex × P),
    let enter := (enteredDepth p halted).2
    Exhausted p depthKind p.max_depth r.report halted ∧
    CastPath enter lhs r k cast ∧ OrdinaryPath enter lhs r k step ordinary ∧
    action = continueStep LoopAction.done step p halted lhs (.again cast) (.again ordinary)

def loopStep (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (n entry : Nat) (step : BinaryStep) (next : InfixLoop) :=
  let rest := entry+operandCost step.right_expr+readCost
  let gate := gateIndex rest step.cast
  let cast := castLoop labels skip n next
  let ordinary := readOperand labels skip entry step.right_expr (returnOperand labels skip base n next)
  infixDispatch (infixGate labels skip gate (openz61 cast ordinary))

def RunsIteration (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (p : P) (lhs : Ex) (r : InfixInputs) (floor : UInt8) (action : LoopAction) : Prop :=
  let min := floor.toUInt64
  let step := binary_step (kind p) 0 floor
  ∃ (budget cost : Nat) (entry : Nat → Nat), 0 < cost ∧
    ∀ n ≥ budget, ∀ (next : InfixLoop) (cp : UInt64),
    loopStep labels skip base n (entry n) step next cp lhs
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      loopReply id (fun out => let q := out.2; next cp out.1
        r.recursive r.consume r.error r.expr r.report min q r.op r.place) action ∧
    «$block_parse_binary_inner_25$fuel» (m := Option) (n+cost) cp lhs
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      loopReply some (fun out => let q := out.2; «$block_parse_binary_inner_25$fuel» n cp out.1
        r.recursive r.consume r.error r.expr r.report min q r.op r.place) action

def operandWork (step : BinaryStep) := operandCost step.right_expr + readCost

def tierWork (step : BinaryStep) (valid checked : Bool) :=
  if step.cast then castReadCost valid + 1 else 1 + assembleCost 0 checked + operandWork step + 1

def loopCost (step : BinaryStep) (valid checked : Bool) :=
  tierWork step valid checked + 1 + gateCost + dispatchCost 0 step.cast (!step.enabled)

def loopIndex (step : BinaryStep) (valid checked : Bool) (n : Nat) :=
  if step.cast then n + castReadCost valid + 1 - operandWork step
  else n + 1 + assembleCost 0 checked

theorem loop_cost (step : BinaryStep) (valid checked : Bool) (n : Nat)
    (enough : operandWork step ≤ n) :
  let entry := loopIndex step valid checked n
  let rest := entry+operandCost step.right_expr+readCost
  let gate := gateIndex rest step.cast
  0 < loopCost step valid checked ∧
    gate+1+gateCost+dispatchCost 0 step.cast (!step.enabled) = n + loopCost step valid checked ∧
    (step.cast = true → rest = n + castReadCost valid + 1) ∧
    (step.cast = false → entry = n + 1 + assembleCost 0 checked) := by
  simp only [loopIndex, loopCost, gateIndex, tierWork, operandWork] at *
  cases step.cast <;> simp <;> omega

/-- One complete back edge of the emitted parser for a core expression. The bound is
uniform in the continuation. Both forms of the generated parser use the same actual
callback results, and take exactly the same branch and return to the same loop block. -/
theorem core_step (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (p : P) (lhs : Ex) (r : InfixInputs) (floor : UInt8) (core : p.surface = false) :
    ∃ action, Iteration p lhs r floor action ∧
      RunsIteration labels skip base p lhs r floor action := by
  let k := kind p
  let step := binary_step k 0 floor
  let min := floor.toUInt64
  obtain ⟨halted, cursor, rhs, q, a, gate, path, table, bump, result, depth, head⟩ :=
    core_iteration labels skip lhs r p floor core
  let enter := (enteredDepth p halted).2
  let place := checkedPlace enter r lhs 0 k
  obtain ⟨first, second, rejected, b, one, two, three, four, firstRun, secondRun, stop, cast⟩ :=
    cast_total labels skip enter k lhs r
  let valid := castTarget (afterBump first) k
  let after := castAfter r k first second
  let coerced := recordedDepth after rejected (castValue lhs after)
  have castPath : CastPath enter lhs r k coerced :=
    ⟨first, second, rejected, one, two, three, four, firstRun, secondRun, stop, rfl⟩
  obtain ⟨exhausted, c, done, ordinary⟩ :=
    infix_return labels skip base lhs rhs r q k step.option_operator place.1 step.right_expr
  let value := leftResult lhs rhs step.right_expr step.option_operator place.1 k
  let applied := recordedDepth q exhausted value
  have ordinaryPath : OrdinaryPath enter lhs r k step applied :=
    ⟨cursor, rhs, q, exhausted, path, table, bump, result, depth, done, rfl⟩
  let checked := checkedWrite step.right_expr k lhs
  let action := continueStep LoopAction.done step p halted lhs (.again coerced) (.again applied)
  have positive := (loop_cost step valid checked (operandWork step) (Nat.le_refl _)).1
  refine ⟨action, ⟨halted, coerced, applied, gate, castPath, ordinaryPath, rfl⟩,
    max (a+operandWork step) (max b c), loopCost step valid checked,
    loopIndex step valid checked, positive,?_⟩
  intro n enough next cp
  let entry := loopIndex step valid checked n
  have ready : entry ≥ a := by unfold entry loopIndex; split <;> omega
  have h := head entry ready (castLoop labels skip n next) (returnOperand labels skip base n next) cp
  have x := cast n (by omega) next cp min
  have y := ordinary n (by omega) next cp min
  obtain ⟨_, cost, coerce, assemble⟩ := loop_cost step valid checked n (by omega)
  constructor
  · apply h.1.trans
    exact loop_reply id _ step p halted lhs coerced applied _ _ (fun _ => x.1) (fun _ => y.1)
  · rw [← cost]
    apply h.2.trans
    apply loop_reply some _ step p halted lhs coerced applied
    · intro isCast
      rw [coerce isCast]
      exact x.2
    · intro normal
      unfold entry
      rw [assemble normal]
      exact y.2

def markedResult (p : P) (left right : List UInt32) (custom : UInt64) :=
  (finish_node (opened p left right (insertionKind custom))).2

theorem marker_frame (p : P) (left right : List UInt32) (custom : UInt64)
    (events : p.ev.toList = left ++ right) (order : InOrder p) :
    let q := markedResult p left right custom
    q.ev.toList = left ++ (nodeEvent + insertionKind custom) :: right ++ [endMarker] ∧
    q.depth = p.depth ∧ q.t = p.t ∧ q.ntok = p.ntok ∧ q.pos = p.pos ∧ InOrder q := by
  have small : (insertionKind custom).toNat < 2^31 - 1 := by
    unfold insertionKind
    split <;> decide
  have ordered := checkpoint_order p left right (insertionKind custom) events small order
  refine ⟨?_, rfl, rfl, rfl, rfl,(emitted_order _ _ small ordered).2⟩
  unfold markedResult
  rw [(marker_words _ (insertionKind custom)).2]
  simp [opened]

theorem surface_assemble (base : Shifter) (cp custom : UInt64) (lhs rhs : Ex)
    (r : InfixInputs) (p : P) (k : UInt8) (opt simple right : Bool)
    (live : custom ≠ 0) (before after : List UInt32)
    (events : p.ev.toList = before ++ after) (pos : cp.toNat = before.length)
    (width : p.ev.size < 2^64) :
  let value := leftResult lhs rhs right opt simple k
  let checked := checkedWrite right k lhs
  let q := markedResult p before after custom
  ∃ budget, ∀ n ≥ budget, ∀ (next : InfixLoop) (min : UInt64),
    assembled base n next opt simple right cp lhs custom k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
      next cp value r.recursive r.consume r.error r.expr r.report min q r.op r.place ∧
    «$block_parse_binary_inner_96$fuel» (m := Option) (n+assembleCost custom checked) opt simple right cp lhs custom k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place rhs =
      «$block_parse_binary_inner_129$fuel» n cp value
        r.recursive r.consume r.error r.expr r.report min q r.op r.place := by
  obtain ⟨⟨a, exec⟩, ⟨b, fuel⟩⟩ := checkpoint_exact base p cp (insertionKind custom)
    before after events pos width
  refine ⟨max a b,?_⟩
  intro n enough next min
  have join := infix_assemble next base n cp min custom lhs rhs r p
    (opened p before after (insertionKind custom)) k opt simple right
    (fun _ => Option.some.inj (exec n (by omega))) (fun _ => fuel n (by omega))
  simp only [bne_iff_ne.mpr live, ↓reduceIte] at join
  exact join

end Lookup.Vesper.InternerProof
