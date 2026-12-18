namespace Lookup.Vesper.InternerProof
open LookupEquations

/- The numeric suffix on a continuation is its generated basic block in
parse_binary_inner. The argument order follows that exact block signature. -/
abbrev OperatorRead := P → UInt64 → UInt64 × UInt64
abbrev PlaceRead := P → UInt64 → UInt64 → Bool
abbrev ConsumeFn := P → UInt64 → Unit × P
abbrev ReportError := P → String → Unit × P
abbrev InfixArgs (α : Type) := InnerBinary → ConsumeFn → ReportError → InnerExpr →
  ReportLimit → UInt64 → P → OperatorRead → PlaceRead → α
abbrev Infix29 := UInt64 → Ex → UInt64 → UInt64 → UInt8 → InfixArgs (Bool → Ex × P)
abbrev Infix38 := Bool → UInt64 → Ex → UInt64 → UInt64 → UInt8 → InfixArgs (Bool → Ex × P)
abbrev Infix41 := Bool → Bool → UInt64 → Ex → UInt64 → UInt64 → UInt8 → InfixArgs (UInt64 → Ex × P)
abbrev Infix50 := Bool → Bool → UInt64 → UInt64 → Ex → UInt64 → UInt64 → UInt8 → InfixArgs (Bool → Ex × P)
abbrev Infix53 := Bool → Bool → UInt64 → UInt64 → Ex → UInt64 → UInt64 → UInt8 → InfixArgs (Ex × P)

structure InfixInputs where
  recursive : InnerBinary
  consume : ConsumeFn
  error : ReportError
  expr : InnerExpr
  report : ReportLimit
  op : OperatorRead
  place : PlaceRead

def optionFlag (k : UInt8) := k == k_coalesce || k == k_require_some

-- Short-circuit tests take one block for the branch and one for its successor.
def branchCost := 2

theorem select_option (next : Infix29) (n : Nat) (cp min : UInt64) (lhs : Ex) (r : InfixInputs) (p : P) :
  let custom := surface_operator p r.op
  let k := kind p
  openz25 next cp lhs r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    next cp lhs custom.1 custom.2 k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place (optionFlag k) ∧
  «$block_parse_binary_inner_25$fuel» (m := Option) (n+branchCost) cp lhs
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    «$block_parse_binary_inner_29$fuel» n cp lhs custom.1 custom.2 k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place (optionFlag k) := by
  simp only [openz25, branchCost, «$block_parse_binary_inner_25$fuel», «$block_parse_binary_inner_27$fuel»,
    «$block_parse_binary_inner_28$fuel», optionFlag, Id.run, pure]
  cases kind p == k_coalesce <;> exact ⟨rfl, rfl⟩

def castFlag (k : UInt8) :=
  k == k_cast_widen || k == k_cast_wrap || k == k_cast_check || k == k_cast_saturating

def castCost := 3 * branchCost

theorem select_cast (next : Infix38) (n : Nat) (cp min custom stop : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) (opt : Bool) :
  openz29 next cp lhs custom stop k r.recursive r.consume r.error r.expr r.report min p r.op r.place opt =
    next opt cp lhs custom stop k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place (castFlag k) ∧
  «$block_parse_binary_inner_29$fuel» (m := Option) (n+castCost) cp lhs custom stop k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place opt =
    «$block_parse_binary_inner_38$fuel» n opt cp lhs custom stop k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place (castFlag k) := by
  simp only [openz29, castCost, branchCost, Nat.reduceMul,
    «$block_parse_binary_inner_29$fuel», «$block_parse_binary_inner_30$fuel»,
    «$block_parse_binary_inner_31$fuel», «$block_parse_binary_inner_32$fuel»,
    «$block_parse_binary_inner_33$fuel», «$block_parse_binary_inner_34$fuel»,
    «$block_parse_binary_inner_35$fuel», «$block_parse_binary_inner_36$fuel»,
    «$block_parse_binary_inner_37$fuel», castFlag, Id.run, pure]
  cases k == k_cast_widen <;> cases k == k_cast_wrap <;> cases k == k_cast_check <;> exact ⟨rfl, rfl⟩

def castPower : UInt64 := 23
def optionPower : UInt64 := 3

def operatorPower (custom : UInt64) (k : UInt8) (opt cast : Bool) : UInt64 :=
  if custom != 0 then custom else if cast then castPower else if opt then optionPower
  else shl (precedence k) 1

def powerCost (custom : UInt64) (cast : Bool) : Nat :=
  if custom != 0 then branchCost else if cast then 2 * branchCost else 3 * branchCost

theorem select_power (next : Infix41) (n : Nat) (cp min custom stop : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) (opt cast : Bool) :
  let prec := operatorPower custom k opt cast
  openz38 next opt cp lhs custom stop k r.recursive r.consume r.error r.expr r.report min p r.op r.place cast =
    next opt cast cp lhs custom stop k r.recursive r.consume r.error r.expr r.report min p r.op r.place prec ∧
  «$block_parse_binary_inner_38$fuel» (m := Option) (n+powerCost custom cast) opt cp lhs custom stop k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place cast =
    «$block_parse_binary_inner_41$fuel» n opt cast cp lhs custom stop k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place prec := by
  unfold powerCost operatorPower
  cases h : custom != 0 <;> cases cast <;> cases opt <;>
    simp only [openz38, castPower, optionPower,
    «$block_parse_binary_inner_38$fuel», «$block_parse_binary_inner_39$fuel»,
    «$block_parse_binary_inner_40$fuel», «$block_parse_binary_inner_42$fuel»,
    «$block_parse_binary_inner_43$fuel», «$block_parse_binary_inner_44$fuel»,
    «$block_parse_binary_inner_45$fuel», «$block_parse_binary_inner_46$fuel»,
    «$block_parse_binary_inner_47$fuel», h, branchCost,
    Nat.reduceMul, Bool.false_eq_true, ↓reduceIte, Id.run, pure] <;>
    exact ⟨True.intro, True.intro⟩

def belowPower (prec min : UInt64) := prec == 0 || decide (prec < min)

theorem select_guard (next : Infix50) (n : Nat) (cp min custom stop prec : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) (opt cast : Bool) :
  openz41 next opt cast cp lhs custom stop k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place prec =
    next opt cast prec cp lhs custom stop k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place (belowPower prec min) ∧
  «$block_parse_binary_inner_41$fuel» (m := Option) (n+branchCost) opt cast cp lhs custom stop k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place prec =
    «$block_parse_binary_inner_50$fuel» n opt cast prec cp lhs custom stop k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place (belowPower prec min) := by
  simp only [openz41, branchCost, «$block_parse_binary_inner_41$fuel», «$block_parse_binary_inner_48$fuel»,
    «$block_parse_binary_inner_49$fuel», belowPower, Id.run, pure]
  cases prec == 0 <;> exact ⟨rfl, rfl⟩

def stopCost := branchCost + 1

theorem guard_split (next : Infix53) (n : Nat) (cp min custom stop prec : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) (opt cast done : Bool) :
  openz50 openz26 next opt cast prec cp lhs custom stop k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place done =
    (if done then (lhs,p) else next opt cast prec cp lhs custom stop k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) ∧
  «$block_parse_binary_inner_50$fuel» (m := Option) (n+(if done then stopCost else branchCost))
    opt cast prec cp lhs custom stop k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place done =
    (if done then some (lhs,p) else «$block_parse_binary_inner_53$fuel» n opt cast prec cp lhs custom stop k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) := by
  cases done <;>
    simp only [openz50, openz26, stopCost, branchCost,
    «$block_parse_binary_inner_50$fuel», «$block_parse_binary_inner_51$fuel»,
    «$block_parse_binary_inner_52$fuel», «$block_parse_binary_inner_26$fuel»,
    Id.run, pure,
      Bool.false_eq_true, ↓reduceIte] <;> exact ⟨True.intro, True.intro⟩

def infixDispatch (next : Infix53) :=
  openz25 (openz29 (openz38 (openz41 (openz50 openz26 next))))

def dispatchCost (custom : UInt64) (cast done : Bool) :=
  (if done then stopCost else branchCost) + branchCost + powerCost custom cast +
    castCost + branchCost

/-- Exact initial decision of the emitted precedence loop. For every parser state and every
operator extension, either return the left operand and the unchanged parser or pass all
operator metadata to the height check. No assumption about a valid token table is needed. -/
theorem infix_dispatch (next : Infix53) (n : Nat) (cp min : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) :
  let custom := surface_operator p r.op
  let k := kind p
  let opt := optionFlag k
  let cast := castFlag k
  let prec := operatorPower custom.1 k opt cast
  let done := belowPower prec min
  infixDispatch next cp lhs r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if done then (lhs,p) else next opt cast prec cp lhs custom.1 custom.2 k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) ∧
  «$block_parse_binary_inner_25$fuel» (m := Option) (n+dispatchCost custom.1 cast done) cp lhs
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if done then some (lhs,p) else «$block_parse_binary_inner_53$fuel» n opt cast prec cp lhs custom.1 custom.2 k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) := by
  intro custom k opt cast prec done
  let guardFuel := n + (if done then stopCost else branchCost)
  let powerFuel := guardFuel + branchCost
  let castFuel := powerFuel + powerCost custom.1 cast
  have a := guard_split next n cp min custom.1 custom.2 prec lhs r p k opt cast done
  have b := select_guard (openz50 openz26 next) guardFuel cp min custom.1 custom.2 prec lhs r p k opt cast
  have c := select_power (openz41 (openz50 openz26 next)) powerFuel cp min custom.1 custom.2 lhs r p k opt cast
  have d := select_cast (openz38 (openz41 (openz50 openz26 next))) castFuel cp min custom.1 custom.2 lhs r p k opt
  have e := select_option (openz29 (openz38 (openz41 (openz50 openz26 next))))
    (castFuel + castCost) cp min lhs r p
  simp only [dispatchCost, ← Nat.add_assoc]
  exact ⟨e.1.trans (d.1.trans (c.1.trans (b.1.trans a.1))),
    e.2.trans (d.2.trans (c.2.trans (b.2.trans a.2)))⟩

theorem core_operator (p : P) (op : OperatorRead) (core : p.surface = false) :
    surface_operator p op = (0,0) := by
  simp only [surface_operator, «$block_surface_operator_0», core]
  rfl

theorem arithmetic_guard (word after : String) (k min : UInt8)
    (operator : ArithmeticToken word after k) :
    optionFlag k = false ∧ castFlag k = false ∧
    operatorPower 0 k false false = (level k).toUInt64 ∧
    belowPower (level k).toUInt64 min.toUInt64 = !(binary_step k 0 min).enabled := by
  rw [(parser_operator word after k min operator).2.2.2]
  have nonzero : ((level k).toUInt64 == 0) = false := by
    unfold level
    split <;> rfl
  have same : belowPower (level k).toUInt64 min.toUInt64 = !(leftBinary (level k) min).enabled := by
    simp only [belowPower, nonzero, Bool.false_or, leftBinary, UInt64.lt_iff_toNat_lt,
      UInt8.toNat_toUInt64, UInt8.le_iff_toNat_le]
    by_cases lt : (level k).toNat < min.toNat
    · simp [lt, Nat.not_le_of_lt lt]
    · simp [lt, Nat.le_of_not_lt lt]
  rcases operator with ⟨_, rfl⟩ | ⟨_, rfl, _⟩
  all_goals exact ⟨rfl, rfl, rfl, same⟩

/-- At the two witnessed arithmetic operators the actual front-end branch is enabled
exactly when the extracted AST lowerer is enabled, for every shared precedence floor. -/
theorem arithmetic_dispatch (next : Infix53) (n : Nat) (cp : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (word after : String) (k floor : UInt8)
    (core : p.surface = false) (present : kind p = k) (operator : ArithmeticToken word after k) :
  let prec := (level k).toUInt64
  let min := floor.toUInt64
  let done := !(binary_step k 0 floor).enabled
  infixDispatch next cp lhs r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if done then (lhs,p) else next false false prec cp lhs 0 0 k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) ∧
  «$block_parse_binary_inner_25$fuel» (m := Option) (n+dispatchCost 0 false done) cp lhs
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if done then some (lhs,p) else «$block_parse_binary_inner_53$fuel» n false false prec cp lhs 0 0 k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) := by
  have action := infix_dispatch next n cp floor.toUInt64 lhs r p
  obtain ⟨opt,cast,power,guard⟩ := arithmetic_guard word after k floor operator
  simp only [core_operator p r.op core, present, opt, cast, power, guard] at action
  exact action

def gateCost := 2 * branchCost

def infixGate (labels : LabelPass) (skip : Skipping) (n : Nat) (next : Infix53) :=
  let halt := exhaustion labels skip n
  openz53 halt openz26 (openz57 (openn halt) openz26 next)

/-- The separate left-spine and recursion bounds both apply before consuming the operator.
An over-height left operand emits exhaustion even when no further recursion would be needed. -/
theorem infix_height (labels : LabelPass) (skip : Skipping) (n : Nat)
    (next : Infix53) (cp min custom stop prec : UInt64)
    (lhs : Ex) (r : InfixInputs) (p q : P) (k : UInt8) (opt cast : Bool)
    (halt : exhaustion labels skip n p depthKind p.max_depth r.report = ((),q))
    (haltFuel : «exhaust$fuel» (m := Option) (n+1+branchCost) p depthKind p.max_depth r.report = some ((),q))
    (enter : openn (exhaustion labels skip n) p r.report = enteredDepth p q)
    (enterFuel : «enter$fuel» (m := Option) (n+1+1) p r.report = some (enteredDepth p q)) :
  let gate := enteredDepth p q
  infixGate labels skip n next opt cast prec cp lhs custom stop k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if widened lhs.h ≥ p.max_depth then (lhs,q)
     else if !gate.1 then (lhs,gate.2)
     else next opt cast prec cp lhs custom stop k
       r.recursive r.consume r.error r.expr r.report min gate.2 r.op r.place) ∧
  «$block_parse_binary_inner_53$fuel» (m := Option) (n+1+gateCost) opt cast prec cp lhs custom stop k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if widened lhs.h ≥ p.max_depth then some (lhs,q)
     else if !gate.1 then some (lhs,gate.2)
     else «$block_parse_binary_inner_61$fuel» (n+1) opt cast prec cp lhs custom stop k
       r.recursive r.consume r.error r.expr r.report min gate.2 r.op r.place) := by
  intro gate
  unfold branchCost at haltFuel
  unfold depthKind at halt haltFuel
  simp only [infixGate, gateCost, branchCost, Nat.reduceMul, openz53, openz57, openz26,
    «$block_parse_binary_inner_53$fuel», «$block_parse_binary_inner_55$fuel»,
    «$block_parse_binary_inner_56$fuel», «$block_parse_binary_inner_57$fuel»,
    «$block_parse_binary_inner_59$fuel», «$block_parse_binary_inner_60$fuel»,
    «$block_parse_binary_inner_26$fuel», Id.run, pure, halt, haltFuel, enter, enterFuel, widened,
    decide_eq_true_eq, Bind.bind, Option.bind, gate]
  cases enteredDepth p q with
  | mk allow u => cases allow <;> exact ⟨True.intro, True.intro⟩

abbrev Infix63 := UInt64 → Ex → UInt8 → InfixArgs (Ex × P)
abbrev Infix65 := Bool → UInt64 → UInt64 → Ex → UInt64 → UInt64 → UInt8 → InfixArgs (Ex × P)

theorem infix_kind (coerce : Infix63) (ordinary : Infix65) (n : Nat)
    (cp min custom stop prec : UInt64) (lhs : Ex) (r : InfixInputs) (p : P)
    (k : UInt8) (opt cast : Bool) :
  openz61 coerce ordinary opt cast prec cp lhs custom stop k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if cast then coerce cp lhs k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place
     else ordinary opt prec cp lhs custom stop k
       r.recursive r.consume r.error r.expr r.report min p r.op r.place) ∧
  «$block_parse_binary_inner_61$fuel» (m := Option) (n+(if cast then 1 else branchCost))
    opt cast prec cp lhs custom stop k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if cast then «$block_parse_binary_inner_63$fuel» n cp lhs k
      r.recursive r.consume r.error r.expr r.report min p r.op r.place
     else «$block_parse_binary_inner_65$fuel» n opt prec cp lhs custom stop k
       r.recursive r.consume r.error r.expr r.report min p r.op r.place) := by
  cases cast <;>
    simp only [openz61, branchCost, «$block_parse_binary_inner_61$fuel», «$block_parse_binary_inner_64$fuel»,
    Id.run, pure, Bool.false_eq_true, ↓reduceIte] <;>
    exact ⟨True.intro, True.intro⟩

/-- Discharge both calls in the height test by executing the actual diagnostic and trivia
loops. This gives a sufficient budget uniform in the left operand and continuation. -/
theorem infix_gate_exact (labels : LabelPass) (skip : Skipping) (r : InfixInputs) (p : P) :
  ∃ q bound, Exhausted p depthKind p.max_depth r.report q ∧
  ∀ n ≥ bound, ∀ (next : Infix53) (cp min custom stop prec : UInt64)
    (lhs : Ex) (k : UInt8) (opt cast : Bool),
  let gate := enteredDepth p q
  infixGate labels skip n next opt cast prec cp lhs custom stop k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if widened lhs.h ≥ p.max_depth then (lhs,q)
     else if !gate.1 then (lhs,gate.2)
     else next opt cast prec cp lhs custom stop k
       r.recursive r.consume r.error r.expr r.report min gate.2 r.op r.place) ∧
  «$block_parse_binary_inner_53$fuel» (m := Option) (n+1+gateCost) opt cast prec cp lhs custom stop k
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if widened lhs.h ≥ p.max_depth then some (lhs,q)
     else if !gate.1 then some (lhs,gate.2)
     else «$block_parse_binary_inner_61$fuel» (n+1) opt cast prec cp lhs custom stop k
       r.recursive r.consume r.error r.expr r.report min gate.2 r.op r.place) := by
  obtain ⟨q,halted,⟨a,exec⟩,⟨b,fuel⟩⟩ := exhaust_exact labels skip p depthKind p.max_depth r.report
  let start := max a b
  have depth := fun n (h : n ≥ start) =>
    depth_call labels skip n p q r.report (placeholder p) (Option.some.inj (exec n (by unfold start at h; omega)))
      (fuel (n+1) (by unfold start at h; omega))
  refine ⟨q,start+depthCallCost,halted,?_⟩
  intro n enough next cp min custom stop prec lhs k opt cast
  have ready := (depth (n+1-depthCallCost) (by omega)).2.1
  rw [show n+1-depthCallCost+1+depthCallCost = n+1+1 by omega] at ready
  exact infix_height labels skip n next cp min custom stop prec lhs r p q k opt cast
    (Option.some.inj (exec n (by unfold start at enough; omega)))
    (fuel _ (by unfold start at enough; omega)) (depth n (by omega)).1 ready

end Lookup.Vesper.InternerProof
