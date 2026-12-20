namespace Lookup.Vesper.InternerProof
open LookupEquations

/- Continuations use the region labels of the open equations. The argument
order follows each generated parse_binary_inner block signature. -/
abbrev OperatorRead := P → UInt64 → UInt64 × UInt64
abbrev PlaceRead := P → UInt64 → UInt64 → Bool
abbrev WideRead := P → UInt64 → Bool
abbrev FitsRead := P → UInt64 → Bool → Bool
abbrev ConsumeFn := P → UInt64 → Unit × P
abbrev ReportError := P → String → Unit × P
abbrev InfixArgs (α : Type) := InnerBinary → ConsumeFn → ReportError → InnerExpr →
  ReportLimit → UInt64 → P → OperatorRead → PlaceRead → α
abbrev Infix41 := Ex → UInt64 → UInt64 → UInt8 → UInt64 → InfixArgs (Bool → Ex × P)
abbrev Infix50 := Ex → UInt64 → UInt64 → UInt8 → Bool → UInt64 → InfixArgs (Bool → Ex × P)
abbrev Infix53 := Ex → UInt64 → UInt64 → UInt8 → Bool → Bool → UInt64 → InfixArgs (UInt64 → Ex × P)
abbrev Infix62 := Ex → UInt64 → UInt64 → UInt8 → Bool → Bool → UInt64 → UInt64 → InfixArgs (Bool → Ex × P)
abbrev Infix65 := Ex → UInt64 → UInt64 → UInt8 → Bool → Bool → UInt64 → UInt64 → InfixArgs (Ex × P)

structure InfixInputs where
  recursive : InnerBinary
  consume : ConsumeFn
  error : ReportError
  wide : WideRead
  fits : FitsRead
  rangeMessage : P → UInt64 → String
  expr : InnerExpr
  report : ReportLimit
  op : OperatorRead
  place : PlaceRead

def InfixInputs.rangeError (r : InfixInputs) (p : P) (i : UInt64) :=
  r.error p (r.rangeMessage p i)

def optionFlag (k : UInt8) := k == k_coalesce || k == k_require_some

-- Short-circuit tests take one block for the branch and one for its successor.
def branchCost := 2

theorem select_option (next : Infix41) (n : Nat) (cp min : UInt64) (lhs : Ex) (r : InfixInputs) (p : P) :
  let custom := surface_operator p r.op
  let k := kind p
  openz37 next lhs cp r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    next lhs custom.1 custom.2 k cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place (optionFlag k) ∧
  «$block_parse_binary_inner_64$fuel» (m := Option) (n+branchCost) lhs cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    «$block_parse_binary_inner_68$fuel» n lhs custom.1 custom.2 k cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place (optionFlag k) := by
  simp only [openz37, branchCost, «$block_parse_binary_inner_64$fuel», «$block_parse_binary_inner_66$fuel»,
    «$block_parse_binary_inner_67$fuel», optionFlag, Id.run, pure]
  cases kind p == k_coalesce <;> exact ⟨rfl, rfl⟩

def castFlag (k : UInt8) :=
  k == k_cast_widen || k == k_cast_wrap || k == k_cast_check || k == k_cast_saturating

def castCost := 3 * branchCost

theorem select_cast (next : Infix50) (n : Nat) (cp min custom stop : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) (opt : Bool) :
  openz41 next lhs custom stop k cp r.recursive r.consume r.error r.expr r.report min p r.op r.place opt =
    next lhs custom stop k opt cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place (castFlag k) ∧
  «$block_parse_binary_inner_68$fuel» (m := Option) (n+castCost) lhs custom stop k cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place opt =
    «$block_parse_binary_inner_77$fuel» n lhs custom stop k opt cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place (castFlag k) := by
  simp only [openz41, castCost, branchCost, Nat.reduceMul,
    «$block_parse_binary_inner_68$fuel», «$block_parse_binary_inner_69$fuel»,
    «$block_parse_binary_inner_70$fuel», «$block_parse_binary_inner_71$fuel»,
    «$block_parse_binary_inner_72$fuel», «$block_parse_binary_inner_73$fuel»,
    «$block_parse_binary_inner_74$fuel», «$block_parse_binary_inner_75$fuel»,
    «$block_parse_binary_inner_76$fuel», castFlag, Id.run, pure]
  cases k == k_cast_widen <;> cases k == k_cast_wrap <;> cases k == k_cast_check <;> exact ⟨rfl, rfl⟩

def castPower : UInt64 := 23
def optionPower : UInt64 := 3

def operatorPower (custom : UInt64) (k : UInt8) (opt cast : Bool) : UInt64 :=
  if custom != 0 then custom else if cast then castPower else if opt then optionPower
  else shl (precedence k) 1

def powerCost (custom : UInt64) (cast : Bool) : Nat :=
  if custom != 0 then branchCost else if cast then 2 * branchCost else 3 * branchCost

theorem select_power (next : Infix53) (n : Nat) (cp min custom stop : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) (opt cast : Bool) :
  let prec := operatorPower custom k opt cast
  openz50 next lhs custom stop k opt cp r.recursive r.consume r.error r.expr r.report min p r.op r.place cast =
    next lhs custom stop k opt cast cp r.recursive r.consume r.error r.expr r.report min p r.op r.place prec ∧
  «$block_parse_binary_inner_77$fuel» (m := Option) (n+powerCost custom cast) lhs custom stop k opt cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place cast =
    «$block_parse_binary_inner_80$fuel» n lhs custom stop k opt cast cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place prec := by
  unfold powerCost operatorPower
  cases h : custom != 0 <;> cases cast <;> cases opt <;>
    simp only [openz50, castPower, optionPower,
    «$block_parse_binary_inner_77$fuel», «$block_parse_binary_inner_78$fuel»,
    «$block_parse_binary_inner_79$fuel», «$block_parse_binary_inner_81$fuel»,
    «$block_parse_binary_inner_82$fuel», «$block_parse_binary_inner_83$fuel»,
    «$block_parse_binary_inner_84$fuel», «$block_parse_binary_inner_85$fuel»,
    «$block_parse_binary_inner_86$fuel», h, branchCost,
    Nat.reduceMul, Bool.false_eq_true, ↓reduceIte, Id.run, pure] <;>
    exact ⟨True.intro, True.intro⟩

def belowPower (prec min : UInt64) := prec == 0 || decide (prec < min)

theorem select_guard (next : Infix62) (n : Nat) (cp min custom stop prec : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) (opt cast : Bool) :
  openz53 next lhs custom stop k opt cast cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place prec =
    next lhs custom stop k opt cast prec cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place (belowPower prec min) ∧
  «$block_parse_binary_inner_80$fuel» (m := Option) (n+branchCost) lhs custom stop k opt cast cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place prec =
    «$block_parse_binary_inner_89$fuel» n lhs custom stop k opt cast prec cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place (belowPower prec min) := by
  simp only [openz53, branchCost, «$block_parse_binary_inner_80$fuel», «$block_parse_binary_inner_87$fuel»,
    «$block_parse_binary_inner_88$fuel», belowPower, Id.run, pure]
  cases prec == 0 <;> exact ⟨rfl, rfl⟩

def stopCost := branchCost + 1

theorem guard_split (next : Infix65) (n : Nat) (cp min custom stop prec : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) (opt cast done : Bool) :
  openz62 openz38 next lhs custom stop k opt cast prec cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place done =
    (if done then (lhs,p) else next lhs custom stop k opt cast prec cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) ∧
  «$block_parse_binary_inner_89$fuel» (m := Option) (n+(if done then stopCost else branchCost))
    lhs custom stop k opt cast prec cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place done =
    (if done then some (lhs,p) else «$block_parse_binary_inner_92$fuel» n lhs custom stop k opt cast prec cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) := by
  cases done <;>
    simp only [openz62, openz38, stopCost, branchCost,
    «$block_parse_binary_inner_89$fuel», «$block_parse_binary_inner_90$fuel»,
    «$block_parse_binary_inner_91$fuel», «$block_parse_binary_inner_65$fuel»,
    Id.run, pure,
      Bool.false_eq_true, ↓reduceIte] <;> exact ⟨True.intro, True.intro⟩

def infixDispatch (next : Infix65) :=
  openz37 (openz41 (openz50 (openz53 (openz62 openz38 next))))

def dispatchCost (custom : UInt64) (cast done : Bool) :=
  (if done then stopCost else branchCost) + branchCost + powerCost custom cast +
    castCost + branchCost

/-- Exact initial decision of the emitted precedence loop. For every parser state and every
operator extension, either return the left operand and the unchanged parser or pass all
operator metadata to the height check. No assumption about a valid token table is needed. -/
theorem infix_dispatch (next : Infix65) (n : Nat) (cp min : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) :
  let custom := surface_operator p r.op
  let k := kind p
  let opt := optionFlag k
  let cast := castFlag k
  let prec := operatorPower custom.1 k opt cast
  let done := belowPower prec min
  infixDispatch next lhs cp r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if done then (lhs,p) else next lhs custom.1 custom.2 k opt cast prec cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) ∧
  «$block_parse_binary_inner_64$fuel» (m := Option) (n+dispatchCost custom.1 cast done) lhs cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if done then some (lhs,p) else «$block_parse_binary_inner_92$fuel» n lhs custom.1 custom.2 k opt cast prec cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) := by
  intro custom k opt cast prec done
  let guardFuel := n + (if done then stopCost else branchCost)
  let powerFuel := guardFuel + branchCost
  let castFuel := powerFuel + powerCost custom.1 cast
  have a := guard_split next n cp min custom.1 custom.2 prec lhs r p k opt cast done
  have b := select_guard (openz62 openz38 next) guardFuel cp min custom.1 custom.2 prec lhs r p k opt cast
  have c := select_power (openz53 (openz62 openz38 next)) powerFuel cp min custom.1 custom.2 lhs r p k opt cast
  have d := select_cast (openz50 (openz53 (openz62 openz38 next))) castFuel cp min custom.1 custom.2 lhs r p k opt
  have e := select_option (openz41 (openz50 (openz53 (openz62 openz38 next))))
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
theorem arithmetic_dispatch (next : Infix65) (n : Nat) (cp : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (word after : String) (k floor : UInt8)
    (core : p.surface = false) (present : kind p = k) (operator : ArithmeticToken word after k) :
  let prec := (level k).toUInt64
  let min := floor.toUInt64
  let done := !(binary_step k 0 floor).enabled
  infixDispatch next lhs cp r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if done then (lhs,p) else next lhs 0 0 k false false prec cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) ∧
  «$block_parse_binary_inner_64$fuel» (m := Option) (n+dispatchCost 0 false done) lhs cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if done then some (lhs,p) else «$block_parse_binary_inner_92$fuel» n lhs 0 0 k false false prec cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) := by
  have action := infix_dispatch next n cp floor.toUInt64 lhs r p
  obtain ⟨opt,cast,power,guard⟩ := arithmetic_guard word after k floor operator
  simp only [core_operator p r.op core, present, opt, cast, power, guard] at action
  exact action

def gateCost := 2 * branchCost

def infixGate (labels : LabelPass) (skip : Skipping) (n : Nat) (next : Infix65) :=
  let halt := exhaustion labels skip n
  openz65 halt openz38 (openz69 (openn halt) openz38 next)

/-- The separate left-spine and recursion bounds both apply before consuming the operator.
An over-height left operand emits exhaustion even when no further recursion would be needed. -/
theorem infix_height (labels : LabelPass) (skip : Skipping) (n : Nat)
    (next : Infix65) (cp min custom stop prec : UInt64)
    (lhs : Ex) (r : InfixInputs) (p q : P) (k : UInt8) (opt cast : Bool)
    (halt : exhaustion labels skip n p depthKind p.max_depth r.report = ((),q))
    (haltFuel : «exhaust$fuel» (m := Option) (n+1+branchCost) p depthKind p.max_depth r.report = some ((),q))
    (enter : openn (exhaustion labels skip n) p r.report = enteredDepth p q)
    (enterFuel : «enter$fuel» (m := Option) (n+1+1) p r.report = some (enteredDepth p q)) :
  let gate := enteredDepth p q
  infixGate labels skip n next lhs custom stop k opt cast prec cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if widened lhs.h ≥ p.max_depth then (lhs,q)
     else if !gate.1 then (lhs,gate.2)
     else next lhs custom stop k opt cast prec cp
       r.recursive r.consume r.error r.expr r.report min gate.2 r.op r.place) ∧
  «$block_parse_binary_inner_92$fuel» (m := Option) (n+1+gateCost) lhs custom stop k opt cast prec cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if widened lhs.h ≥ p.max_depth then some (lhs,q)
     else if !gate.1 then some (lhs,gate.2)
     else «$block_parse_binary_inner_100$fuel» (n+1) lhs custom stop k opt cast prec cp
       r.recursive r.consume r.error r.expr r.report min gate.2 r.op r.place) := by
  intro gate
  unfold branchCost at haltFuel
  unfold depthKind at halt haltFuel
  simp only [infixGate, gateCost, branchCost, Nat.reduceMul, openz65, openz69, openz38,
    «$block_parse_binary_inner_92$fuel», «$block_parse_binary_inner_94$fuel»,
    «$block_parse_binary_inner_95$fuel», «$block_parse_binary_inner_96$fuel»,
    «$block_parse_binary_inner_98$fuel», «$block_parse_binary_inner_99$fuel»,
    «$block_parse_binary_inner_65$fuel», Id.run, pure, halt, haltFuel, enter, enterFuel, widened,
    decide_eq_true_eq, Bind.bind, Option.bind, gate]
  cases enteredDepth p q with
  | mk allow u => cases allow <;> exact ⟨True.intro, True.intro⟩

abbrev Infix75 := Ex → UInt8 → UInt64 → InfixArgs (Ex × P)
abbrev Infix77 := Ex → UInt64 → UInt64 → UInt8 → Bool → UInt64 → UInt64 → InfixArgs (Ex × P)

theorem infix_kind (coerce : Infix75) (ordinary : Infix77) (n : Nat)
    (cp min custom stop prec : UInt64) (lhs : Ex) (r : InfixInputs) (p : P)
    (k : UInt8) (opt cast : Bool) :
  openz73 coerce ordinary lhs custom stop k opt cast prec cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if cast then coerce lhs k cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place
     else ordinary lhs custom stop k opt prec cp
       r.recursive r.consume r.error r.expr r.report min p r.op r.place) ∧
  «$block_parse_binary_inner_100$fuel» (m := Option) (n+(if cast then 1 else branchCost))
    lhs custom stop k opt cast prec cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if cast then «$block_parse_binary_inner_102$fuel» n lhs k cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place
     else «$block_parse_binary_inner_104$fuel» n lhs custom stop k opt prec cp
       r.recursive r.consume r.error r.expr r.report min p r.op r.place) := by
  cases cast <;>
    simp only [openz73, branchCost, «$block_parse_binary_inner_100$fuel», «$block_parse_binary_inner_103$fuel»,
    Id.run, pure, Bool.false_eq_true, ↓reduceIte] <;>
    exact ⟨True.intro, True.intro⟩

/-- Discharge both calls in the height test by executing the actual diagnostic and trivia
loops. This gives a sufficient budget uniform in the left operand and continuation. -/
theorem infix_gate_exact (labels : LabelPass) (skip : Skipping) (r : InfixInputs) (p : P) :
  ∃ q bound, Exhausted p depthKind p.max_depth r.report q ∧
  ∀ n ≥ bound, ∀ (next : Infix65) (cp min custom stop prec : UInt64)
    (lhs : Ex) (k : UInt8) (opt cast : Bool),
  let gate := enteredDepth p q
  infixGate labels skip n next lhs custom stop k opt cast prec cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if widened lhs.h ≥ p.max_depth then (lhs,q)
     else if !gate.1 then (lhs,gate.2)
     else next lhs custom stop k opt cast prec cp
       r.recursive r.consume r.error r.expr r.report min gate.2 r.op r.place) ∧
  «$block_parse_binary_inner_92$fuel» (m := Option) (n+1+gateCost) lhs custom stop k opt cast prec cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if widened lhs.h ≥ p.max_depth then some (lhs,q)
     else if !gate.1 then some (lhs,gate.2)
     else «$block_parse_binary_inner_100$fuel» (n+1) lhs custom stop k opt cast prec cp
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
