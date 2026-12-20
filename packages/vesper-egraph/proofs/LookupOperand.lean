namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev Infix99 := Ex → UInt64 → UInt64 → UInt8 → Bool → UInt64 → UInt64 → Bool → InfixArgs (Ex × P)
abbrev Infix102 := Ex → UInt64 → UInt8 → Bool → UInt64 → UInt64 → Bool → InfixArgs (Ex × P)
abbrev Infix105 := Ex → UInt64 → UInt8 → Bool → UInt64 → UInt64 → Bool → InfixArgs (Bool → Ex × P)
abbrev Infix108 := Ex → UInt64 → UInt8 → Bool → UInt64 → Bool → Bool → InfixArgs (Ex → Ex × P)

def wrappingMessage :=
  "a wrapping update needs a name or field path on the left, such as `x` or `self.count`"

def wrappingTest (custom : UInt64) (k : UInt8) := custom == 0 && wrapping_update_kind k

def checkedPlace (p : P) (r : InfixInputs) (lhs : Ex) (custom : UInt64) (k : UInt8) : Bool × P :=
  if wrappingTest custom k then
    if r.place p (idx p 0) (widened lhs.start) then (true, p)
    else (false,(r.error p wrappingMessage).2)
  else (false, p)

def placeCost := 4 * branchCost

theorem infix_place (next : Infix99) (n : Nat) (cp min custom stop prec : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) (opt : Bool) :
  let result := checkedPlace p r lhs custom k
  let q := result.2
  openz77 next lhs custom stop k opt prec cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    next lhs custom stop k opt prec cp result.1
      r.recursive r.consume r.error r.expr r.report min q r.op r.place ∧
  «$block_parse_binary_inner_104$fuel» (m := Option) (n+placeCost) lhs custom stop k opt prec cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    «$block_parse_binary_inner_126$fuel» n lhs custom stop k opt prec cp result.1
      r.recursive r.consume r.error r.expr r.report min q r.op r.place := by
  cases h : custom == 0 <;> cases w : wrapping_update_kind k <;>
    cases b : r.place p (idx p 0) (UInt64.ofInt (Int.ofNat lhs.start.toNat))
  all_goals
    simp only [openz77, placeCost, branchCost, Nat.reduceMul, «$block_parse_binary_inner_104$fuel»,
      «$block_parse_binary_inner_115$fuel», «$block_parse_binary_inner_116$fuel»,
      «$block_parse_binary_inner_117$fuel», «$block_parse_binary_inner_118$fuel»,
      «$block_parse_binary_inner_119$fuel», «$block_parse_binary_inner_120$fuel»,
    «$block_parse_binary_inner_121$fuel», «$block_parse_binary_inner_122$fuel»,
    «$block_parse_binary_inner_123$fuel», «$block_parse_binary_inner_124$fuel»,
    «$block_parse_binary_inner_125$fuel», Id.run, pure, checkedPlace, wrappingTest,
    invoke_wrapping_place_at, «$block_invoke_wrapping_place_at_0», widened, h, w, b,
      Bool.false_eq_true, Bool.not_true, Bool.not_false, ↓reduceIte, Bool.and_self, Bool.false_and, Bool.true_and]
    exact ⟨by first | rfl | trivial, by first | rfl | trivial⟩

theorem infix_consume (next : Infix102) (read : P → UInt64 × P)
    (n : Nat) (cp min custom stop prec : UInt64)
    (lhs : Ex) (r : InfixInputs) (p u : P) (k : UInt8) (opt simple : Bool)
    (i : UInt64)
    (readAt : read p = (i, u))
    (fuel : «bump$fuel» (m := Option) n p = some (i, u)) :
  let q := if custom != 0 then (r.consume p stop).2 else u
  openz99 next read lhs custom stop k opt prec cp simple
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    next lhs custom k opt prec cp simple
      r.recursive r.consume r.error r.expr r.report min q r.op r.place ∧
  «$block_parse_binary_inner_126$fuel» (m := Option) (n+branchCost) lhs custom stop k opt prec cp simple
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    «$block_parse_binary_inner_129$fuel» n lhs custom k opt prec cp simple
      r.recursive r.consume r.error r.expr r.report min q r.op r.place := by
  simp only [openz99, branchCost, «$block_parse_binary_inner_126$fuel», «$block_parse_binary_inner_127$fuel»,
    «$block_parse_binary_inner_128$fuel», readAt, fuel, Id.run, pure, Bind.bind, Option.bind]
  cases custom != 0 <;> exact ⟨rfl, rfl⟩

def rightPower : UInt64 := 2
def pipePower : UInt64 := 3

def assignRight (custom prec : UInt64) := custom == 0 && prec == rightPower

theorem infix_direction (next : Infix105) (n : Nat) (cp min custom prec : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) (opt simple : Bool) :
  let right := assignRight custom prec
  openz102 next lhs custom k opt prec cp simple
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    next lhs custom k opt prec cp simple
      r.recursive r.consume r.error r.expr r.report min p r.op r.place right ∧
  «$block_parse_binary_inner_129$fuel» (m := Option) (n+branchCost) lhs custom k opt prec cp simple
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    «$block_parse_binary_inner_132$fuel» n lhs custom k opt prec cp simple
      r.recursive r.consume r.error r.expr r.report min p r.op r.place right := by
  simp only [openz102, branchCost, «$block_parse_binary_inner_129$fuel», «$block_parse_binary_inner_130$fuel»,
    «$block_parse_binary_inner_131$fuel», assignRight, Id.run, pure]
  cases custom == 0 <;> exact ⟨rfl, rfl⟩

def readInfix (skip : Skipping) (n : Nat) (next : Infix105) :=
  openz77 (openz99 (openz102 next) (openU (openV (skipLoop skip n))))

def readCost := branchCost + branchCost + placeCost

theorem infix_read (skip : Skipping) (next : Infix105) (n : Nat)
    (cp min custom stop prec : UInt64) (lhs : Ex) (r : InfixInputs) (p u : P) (k : UInt8)
    (opt : Bool) (i : UInt64)
    (readAt : openU (openV (skipLoop skip n)) (checkedPlace p r lhs custom k).2 = (i, u))
    (fuel : «bump$fuel» (m := Option) (n+branchCost) (checkedPlace p r lhs custom k).2 = some (i, u)) :
  let place := checkedPlace p r lhs custom k
  let q := if custom != 0 then (r.consume place.2 stop).2 else u
  let right := assignRight custom prec
  readInfix skip n next lhs custom stop k opt prec cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    next lhs custom k opt prec cp place.1
      r.recursive r.consume r.error r.expr r.report min q r.op r.place right ∧
  «$block_parse_binary_inner_104$fuel» (m := Option) (n+readCost) lhs custom stop k opt prec cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    «$block_parse_binary_inner_132$fuel» n lhs custom k opt prec cp place.1
      r.recursive r.consume r.error r.expr r.report min q r.op r.place right := by
  intro place q right
  have c := infix_direction next n cp min custom prec lhs r q k opt place.1
  have b := infix_consume (openz102 next) (openU (openV (skipLoop skip n)))
    (n+branchCost) cp min custom stop prec lhs r place.2 u k opt place.1 i readAt fuel
  have a := infix_place (openz99 (openz102 next) (openU (openV (skipLoop skip n))))
    (n+branchCost+branchCost) cp min custom stop prec lhs r p k opt
  exact ⟨a.1.trans (b.1.trans c.1), a.2.trans (b.2.trans c.2)⟩

/-- Even a malformed cursor has a finite trivia walk and a determined bump result. -/
theorem bump_ready (skip : Skipping) (p : P) :
  ∃ cursor : P, ToOperator cursor.pos p cursor ∧ cursor.t = p.t ∧ cursor.ntok = p.ntok ∧
    (cursor.pos ≥ p.ntok ∨ trivia_kind (token_kind cursor.t cursor.pos) = false) ∧
    Settles (fun n => some (openU (openV (skipLoop skip n)) p)) (cursor.pos, afterBump cursor) ∧
    Settles (fun n => «bump$fuel» n p) (cursor.pos, afterBump cursor) := by
  obtain ⟨q, path, same, count, _, _, ends, actual, ⟨f, run⟩⟩ := trivia_walk skip p
  refine ⟨q, path, same, count, ends, bump_after skip p q actual ?_⟩
  refine ⟨f+drainEntry, fun n ge => ?_⟩
  obtain ⟨j, rfl⟩ : ∃ j, n = j+drainEntry := ⟨n-drainEntry, by omega⟩
  exact run j (by omega)

theorem infix_read_total (skip : Skipping) (custom stop : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (k : UInt8) :
  let place := checkedPlace p r lhs custom k
  ∃ q bound, ToOperator q.pos place.2 q ∧ q.t = place.2.t ∧ q.ntok = place.2.ntok ∧
    (q.pos ≥ place.2.ntok ∨ trivia_kind (token_kind q.t q.pos) = false) ∧
    Settles (fun n => «bump$fuel» n place.2) (q.pos,afterBump q) ∧
    ∀ n ≥ bound, ∀ (next : Infix105) (cp min prec : UInt64) (opt : Bool),
    let u := if custom != 0 then (r.consume place.2 stop).2 else afterBump q
    let right := assignRight custom prec
    readInfix skip n next lhs custom stop k opt prec cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      next lhs custom k opt prec cp place.1
        r.recursive r.consume r.error r.expr r.report min u r.op r.place right ∧
    «$block_parse_binary_inner_104$fuel» (m := Option) (n+readCost) lhs custom stop k opt prec cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      «$block_parse_binary_inner_132$fuel» n lhs custom k opt prec cp place.1
        r.recursive r.consume r.error r.expr r.report min u r.op r.place right := by
  intro place
  obtain ⟨q, path, same, count, ends, ⟨a, left⟩, ⟨b, right⟩⟩ := bump_ready skip place.2
  refine ⟨q, max a b, path, same, count, ends, ⟨b, right⟩,?_⟩
  intro n enough next cp min prec opt
  exact infix_read skip next n cp min custom stop prec lhs r p (afterBump q) k opt q.pos
    (Option.some.inj (left n (by omega))) (right _ (by omega))

def operandKey (r : InfixInputs) (prec custom : UInt64) (right opt : Bool) : ExprEntry :=
  if right then .expr r.expr
  else if opt then .binary prec false r.recursive
  else .binary (inc prec) (custom == pipePower) r.recursive

def operandCaller (labels : LabelPass) (skip : Skipping) (n : Nat) (next : Infix108) :=
  let halt := exhaustion labels skip n
  let enter := openn halt
  let record := openp halt
  let operand := openk enter record
  openz105 (openf enter record) next (openy operand) operand

def operandCost (right : Bool) := if right then branchCost else 2 * branchCost

def operandFuel (n : Nat) (right opt : Bool) := if right || opt then n else n+1

theorem infix_operand (labels : LabelPass) (skip : Skipping) (next : Infix108) (n : Nat)
    (cp min custom prec : UInt64) (lhs rhs : Ex) (r : InfixInputs) (p q : P) (k : UInt8)
    (opt simple right : Bool)
    (readAt : exprCaller labels skip n p (operandKey r prec custom right opt) r.report = (rhs, q))
    (fuel : exprFuel (operandFuel n right opt) p (operandKey r prec custom right opt) r.report = some (rhs, q)) :
  operandCaller labels skip n next lhs custom k opt prec cp simple
    r.recursive r.consume r.error r.expr r.report min p r.op r.place right =
    next lhs custom k opt cp simple right
      r.recursive r.consume r.error r.expr r.report min q r.op r.place rhs ∧
  «$block_parse_binary_inner_132$fuel» (m := Option) (n+operandCost right) lhs custom k opt prec cp simple
    r.recursive r.consume r.error r.expr r.report min p r.op r.place right =
    «$block_parse_binary_inner_135$fuel» n lhs custom k opt cp simple right
      r.recursive r.consume r.error r.expr r.report min q r.op r.place rhs := by
  cases right <;> cases opt
  all_goals
    simp only [exprCaller, operandKey, operandFuel, exprFuel, Bool.false_eq_true, ↓reduceIte, pipePower,
      Bool.true_or, Bool.false_or] at readAt fuel
    simp only [operandCaller, openz105, openy, operandCost, branchCost, Nat.reduceMul,
      «$block_parse_binary_inner_132$fuel», «$block_parse_binary_inner_133$fuel»,
      «$block_parse_binary_inner_134$fuel»,
      «$block_parse_binary_inner_136$fuel», «$block_parse_binary_inner_137$fuel»,
      «$block_parse_binary_inner_138$fuel», «parse_binary$fuel», Bool.false_eq_true, ↓reduceIte, Id.run,
      pure,
      readAt, fuel, Bind.bind, Option.bind]
    exact ⟨by first | rfl | trivial, by first | rfl | trivial⟩

theorem infix_operand_total (labels : LabelPass) (skip : Skipping)
    (custom prec : UInt64) (r : InfixInputs) (p : P) (opt right : Bool) :
  ∃ (rhs : Ex) (q : P) (bound : Nat),
    WrapperResult p (operandKey r prec custom right opt) r.report (rhs, q) ∧
    q.depth = p.depth ∧
    ∀ n ≥ bound, ∀ (next : Infix108) (cp min : UInt64) (lhs : Ex) (k : UInt8) (simple : Bool),
    operandCaller labels skip n next lhs custom k opt prec cp simple
      r.recursive r.consume r.error r.expr r.report min p r.op r.place right =
      next lhs custom k opt cp simple right
        r.recursive r.consume r.error r.expr r.report min q r.op r.place rhs ∧
    «$block_parse_binary_inner_132$fuel» (m := Option) (n+operandCost right) lhs custom k opt prec cp simple
      r.recursive r.consume r.error r.expr r.report min p r.op r.place right =
      «$block_parse_binary_inner_135$fuel» n lhs custom k opt cp simple right
        r.recursive r.consume r.error r.expr r.report min q r.op r.place rhs := by
  obtain ⟨⟨rhs, q⟩, ⟨⟨a, act⟩, ⟨b, run⟩⟩, result⟩ :=
    wrapper_total labels skip p (operandKey r prec custom right opt) r.report
  refine ⟨rhs, q, max a b, result,(wrapper_depth result).1,?_⟩
  intro n enough next cp min lhs k simple
  exact infix_operand labels skip next n cp min custom prec lhs rhs r p q k opt simple right
    (Option.some.inj (act n (by omega))) (run _ (by unfold operandFuel; split <;> omega))

theorem lower_flags (k min : UInt8) (custom : UInt64) :
    binary_step k custom min = «$block_binary_step_12» (optionFlag k) custom k min (castFlag k) := by
  simp only [binary_step, «$block_binary_step_0», «$block_binary_step_1», «$block_binary_step_2»,
    «$block_binary_step_3», «$block_binary_step_4», «$block_binary_step_5», «$block_binary_step_6»,
    «$block_binary_step_7», «$block_binary_step_8», «$block_binary_step_9», «$block_binary_step_10»,
    «$block_binary_step_11», Id.run, pure,
    optionFlag, castFlag]
  cases k == k_coalesce <;> cases k == k_cast_widen <;> cases k == k_cast_wrap <;>
    cases k == k_cast_check <;> rfl

def bindingScale : UInt64 := 2

def lowerPower (core : UInt8) (custom : UInt64) (opt cast : Bool) : UInt8 :=
  if custom != 0 then UInt8.ofInt (Int.ofNat custom.toNat)
  else if cast then castPower.toUInt8
  else if opt then optionPower.toUInt8
  else UInt8.ofInt (Int.ofNat (UInt64.ofInt (Int.ofNat core.toNat) * bindingScale).toNat)

theorem lower_power (k min : UInt8) (custom : UInt64) (opt cast : Bool) :
    «$block_binary_step_12» opt custom k min cast =
      «$block_binary_step_15» cast (lower_precedence k).2 opt custom k min
        (lowerPower (lower_precedence k).1 custom opt cast) := by
  simp only [«$block_binary_step_12», «$block_binary_step_13», «$block_binary_step_14»,
    «$block_binary_step_16», «$block_binary_step_17», «$block_binary_step_18», «$block_binary_step_19»,
    «$block_binary_step_20», «$block_binary_step_21», lowerPower, Id.run, pure]
  cases custom != 0 <;> cases cast <;> cases opt <;> rfl

def exprAssignTag : UInt8 := 12
def exprBinaryTag : UInt8 := 11

def lowerDecision (k min prec : UInt8) (custom : UInt64) (opt cast right : Bool) : BinaryStep :=
  ⟨prec != 0 && decide (prec ≥ min), cast, opt, custom == 0 && wrapping_update_kind k,
   custom == 0 && k == k_eq, right && custom == 0,
   if opt then prec else prec+1, if right then exprAssignTag else exprBinaryTag⟩

theorem lower_decision (k min prec : UInt8) (custom : UInt64) (opt cast right : Bool) :
    «$block_binary_step_15» cast right opt custom k min prec = lowerDecision k min prec custom opt cast right := by
  simp only [«$block_binary_step_15», «$block_binary_step_22», «$block_binary_step_23»,
    «$block_binary_step_24», «$block_binary_step_25», «$block_binary_step_26», «$block_binary_step_27»,
    «$block_binary_step_28», «$block_binary_step_29», «$block_binary_step_30», «$block_binary_step_31»,
    «$block_binary_step_32», «$block_binary_step_33», «$block_binary_step_34», «$block_binary_step_35»,
    «$block_binary_step_36», «$block_binary_step_37», «$block_binary_step_38», «$block_binary_step_39»,
    Id.run, pure, lowerDecision]
  cases prec != 0 <;> cases custom == 0 <;> cases right <;> cases opt <;> rfl

def corePower (k : UInt8) := operatorPower 0 k (optionFlag k) (castFlag k)

def floorPower (k : UInt8) :=
  lowerPower (lower_precedence k).1 0 (optionFlag k) (castFlag k)

-- Enumerate the byte domain once, independently of the minimum and parser state.
theorem power_slots :
    ∀ i : Fin UInt8.size,
    let k := i.val.toUInt8
    (floorPower k).toUInt64 = corePower k ∧
      (floorPower k).toNat < UInt8.size - 1 ∧
      (lower_precedence k).2 = assignRight 0 (corePower k) := by
  decide +kernel

def precedenceSlots : Nat := 128

theorem unknown_operator :
    ∀ i : Fin UInt8.size,
      precedenceSlots ≤ i.val →
      let k := i.val.toUInt8
      precedence k = 0 ∧ corePower k = 0 ∧ lower_precedence k = (0, false) := by
  decide +kernel

theorem floor_power (k : UInt8) :
    (floorPower k).toUInt64 = corePower k ∧
    (floorPower k).toNat < UInt8.size - 1 ∧
    (lower_precedence k).2 = assignRight 0 (corePower k) := by
  simpa using power_slots ⟨k.toNat, k.toNat_lt⟩

theorem power_guard (power min : UInt8) :
    (power != 0 && decide (power ≥ min)) =
      !belowPower power.toUInt64 min.toUInt64 := by
  by_cases zero : power = 0
  · subst power; rfl
  have ne : (power.toUInt64 == 0) = false := by
    rw [beq_eq_false_iff_ne, Ne, ← UInt64.toNat_inj, UInt8.toNat_toUInt64]
    exact fun h => zero (UInt8.toNat_inj.mp h)
  simp only [bne_iff_ne.mpr zero, belowPower, ne, Bool.false_or, Bool.true_and,
    UInt64.lt_iff_toNat_lt, UInt8.toNat_toUInt64, ge_iff_le, UInt8.le_iff_toNat_le]
  by_cases lt : power.toNat < min.toNat
  · simp [lt, Nat.not_le_of_lt lt]
  · simp [lt, Nat.le_of_not_lt lt]

theorem binary_core (k min : UInt8) :
  let prec := corePower k
  let opt := optionFlag k
  let right := assignRight 0 prec
  let step := binary_step k 0 min
  step.enabled = !belowPower prec min.toUInt64 ∧
    step.option_operator = opt ∧ step.cast = castFlag k ∧
    step.right_expr = right ∧ step.assignment = (k == k_eq) ∧
    step.wrapping = wrappingTest 0 k ∧
    step.next_min.toUInt64 = (if opt then prec else inc prec) ∧
    step.node_kind = (if right then exprAssignTag else exprBinaryTag) := by
  obtain ⟨power, limit, right⟩ := floor_power k
  have successor : ((floorPower k) + 1).toUInt64 = inc (corePower k) := by
    rw [← power]
    change ((floorPower k) + 1).toUInt64 = (floorPower k).toUInt64 + 1
    rw [← UInt64.toNat_inj, UInt8.toNat_toUInt64, UInt8.toNat_add, UInt64.toNat_add,
      UInt8.toNat_toUInt64]
    simp only [UInt8.toNat_one, UInt64.toNat_one]
    unfold UInt8.size at limit
    omega
  have eq : binary_step k 0 min = lowerDecision k min (floorPower k) 0 (optionFlag k)
      (castFlag k) (assignRight 0 (corePower k)) := by
    rw [lower_flags, lower_power, lower_decision, right]
    rfl
  simp only [eq, lowerDecision, power_guard, power, wrappingTest, Bool.and_true,
    Bool.true_and, beq_self_eq_true, true_and, and_true]
  cases optionFlag k <;> first | exact power | exact successor | rfl

def rhsEntry (r : InfixInputs) (step : BinaryStep) : ExprEntry :=
  if step.right_expr then .expr r.expr else .binary step.next_min.toUInt64 false r.recursive

theorem rhs_entry (k floor : UInt8) (r : InfixInputs) :
    operandKey r (corePower k) 0 (assignRight 0 (corePower k)) (optionFlag k) =
      rhsEntry r (binary_step k 0 floor) := by
  obtain ⟨_, _, _, right, _, _, floorEq, _⟩ := binary_core k floor
  rw [rhsEntry, right, floorEq]
  unfold operandKey
  cases assignRight 0 (corePower k) <;> cases optionFlag k <;> rfl

/-- The actual front-end loop and the AST lowerer agree at every core token and shared
precedence floor. Failure returns immediately without invoking any continuation. -/
theorem core_dispatch (next : Infix65) (n : Nat) (cp : UInt64)
    (lhs : Ex) (r : InfixInputs) (p : P) (floor : UInt8)
    (core : p.surface = false) :
  let k := kind p
  let step := binary_step k 0 floor
  let prec := corePower k
  let min := floor.toUInt64
  let done := !step.enabled
  infixDispatch next lhs cp r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if done then (lhs, p) else next lhs 0 0 k step.option_operator step.cast prec cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) ∧
  «$block_parse_binary_inner_64$fuel» (m := Option) (n+dispatchCost 0 step.cast done) lhs cp
    r.recursive r.consume r.error r.expr r.report min p r.op r.place =
    (if done then some (lhs, p) else «$block_parse_binary_inner_92$fuel» n lhs 0 0 k step.option_operator step.cast prec cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place) := by
  have action := infix_dispatch next n cp floor.toUInt64 lhs r p
  obtain ⟨enabled, opt, cast, _⟩ := binary_core (kind p) floor
  simp only [core_operator p r.op core] at action
  simp only [enabled, opt, cast, Bool.not_not]
  exact action

def readOperand (labels : LabelPass) (skip : Skipping) (n : Nat) (right : Bool) (next : Infix108) :=
  readInfix skip (n+operandCost right) (operandCaller labels skip n next)

/-- Execute a non-cast core operator, including place validation, trivia, cursor movement
and the recursive call through its parser wrapper. The intervening parser and recursive
result are independent of the continuation, caller checkpoint and incoming minimum. -/
theorem core_operand (labels : LabelPass) (skip : Skipping)
    (lhs : Ex) (r : InfixInputs) (p : P) (k floor : UInt8) :
  let step := binary_step k 0 floor
  let place := checkedPlace p r lhs 0 k
  let prec := corePower k
  ∃ (cursor : P) (rhs : Ex) (q : P) (budget : Nat),
    ToOperator cursor.pos place.2 cursor ∧ cursor.t = place.2.t ∧ cursor.ntok = place.2.ntok ∧
    (cursor.pos ≥ place.2.ntok ∨ trivia_kind (token_kind cursor.t cursor.pos) = false) ∧
    Settles (fun n => «bump$fuel» n place.2) (cursor.pos,afterBump cursor) ∧
    WrapperResult (afterBump cursor) (rhsEntry r step) r.report (rhs, q) ∧
    q.depth = (afterBump cursor).depth ∧
    ∀ n ≥ budget, ∀ (next : Infix108) (cp min : UInt64),
    readOperand labels skip n step.right_expr next lhs 0 0 k step.option_operator prec cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      next lhs 0 k step.option_operator cp place.1 step.right_expr
        r.recursive r.consume r.error r.expr r.report min q r.op r.place rhs ∧
    «$block_parse_binary_inner_104$fuel» (m := Option) (n+operandCost step.right_expr+readCost)
      lhs 0 0 k step.option_operator prec cp
        r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      «$block_parse_binary_inner_135$fuel» n lhs 0 k step.option_operator cp place.1 step.right_expr
        r.recursive r.consume r.error r.expr r.report min q r.op r.place rhs := by
  intro step place prec
  let right := assignRight 0 prec
  obtain ⟨cursor, a, path, same, count, ends, bump, read⟩ := infix_read_total skip 0 0 lhs r p k
  obtain ⟨rhs, q, b, result, depth, operand⟩ :=
    infix_operand_total labels skip 0 prec r (afterBump cursor) (optionFlag k) right
  obtain ⟨_, opt, _, direction, _⟩ := binary_core k floor
  rw [← rhs_entry k floor r]
  refine ⟨cursor, rhs, q, max a b, path, same, count, ends, bump, result, depth,?_⟩
  intro n enough next cp min
  unfold step
  rw [direction, opt]
  have u := read (n+operandCost right) (by omega) (operandCaller labels skip n next) cp min prec (optionFlag k)
  have v := operand n (by omega) next cp min lhs k place.1
  exact ⟨u.1.trans v.1, u.2.trans v.2⟩
def gateIndex (rest : Nat) (cast : Bool) := if cast then rest else rest+1

def continueStep {α : Type} (ret : Ex × P → α) (step : BinaryStep) (p halted : P) (lhs : Ex)
    (coerce combine : α) :=
  if !step.enabled then ret (lhs, p)
  else if widened lhs.h ≥ p.max_depth then ret (lhs, halted)
  else if !(enteredDepth p halted).1 then ret (lhs,(enteredDepth p halted).2)
  else if step.cast then coerce else combine

/-- From the head of the generated loop through the ordinary recursive operand, or to the
exact cast entry. All continuations are quantified after the sufficient fuel bound. -/
theorem core_iteration (labels : LabelPass) (skip : Skipping)
    (lhs : Ex) (r : InfixInputs) (p : P) (floor : UInt8)
    (core : p.surface = false) :
  let k := kind p
  let step := binary_step k 0 floor
  let min := floor.toUInt64
  ∃ (halted cursor : P) (rhs : Ex) (q : P) (budget : Nat),
    let enter := (enteredDepth p halted).2
    let place := checkedPlace enter r lhs 0 k
    Exhausted p depthKind p.max_depth r.report halted ∧
    ToOperator cursor.pos place.2 cursor ∧ cursor.t = place.2.t ∧
    Settles (fun n => «bump$fuel» n place.2) (cursor.pos,afterBump cursor) ∧
    WrapperResult (afterBump cursor) (rhsEntry r step) r.report (rhs, q) ∧
    q.depth = (afterBump cursor).depth ∧
    ∀ n ≥ budget, ∀ (cast : Infix75) (next : Infix108) (cp : UInt64),
    let rest := n+operandCost step.right_expr+readCost
    let gate := gateIndex rest step.cast
    let read := readOperand labels skip n step.right_expr next
    let start := gate+1+gateCost+dispatchCost 0 step.cast (!step.enabled)
    infixDispatch (infixGate labels skip gate (openz73 cast read)) lhs cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      continueStep id step p halted lhs
        (cast lhs k cp r.recursive r.consume r.error r.expr r.report min enter r.op r.place)
        (next lhs 0 k step.option_operator cp place.1 step.right_expr
          r.recursive r.consume r.error r.expr r.report min q r.op r.place rhs) ∧
    «$block_parse_binary_inner_64$fuel» (m := Option) start lhs cp
      r.recursive r.consume r.error r.expr r.report min p r.op r.place =
      continueStep some step p halted lhs
        («$block_parse_binary_inner_102$fuel» rest lhs k cp
          r.recursive r.consume r.error r.expr r.report min enter r.op r.place)
        («$block_parse_binary_inner_135$fuel» n lhs 0 k step.option_operator cp place.1 step.right_expr
          r.recursive r.consume r.error r.expr r.report min q r.op r.place rhs) := by
  intro k step min
  obtain ⟨halted, a, full, action⟩ := infix_gate_exact labels skip r p
  let enter := (enteredDepth p halted).2
  obtain ⟨cursor, rhs, q, b, path, same, _, _, bump, result, depth, ordinary⟩ :=
    core_operand labels skip lhs r enter k floor
  refine ⟨halted, cursor, rhs, q, max a b,?_⟩
  dsimp only
  refine ⟨full, path, same, bump, result, depth,?_⟩
  intro n enough cast next cp
  let rest := n+operandCost step.right_expr+readCost
  let gate := gateIndex rest step.cast
  let read := readOperand labels skip n step.right_expr next
  have head := core_dispatch (infixGate labels skip gate (openz73 cast read))
    (gate+1+gateCost) cp lhs r p floor core
  have ready : gate ≥ a := by unfold gate gateIndex rest; split <;> omega
  have height := action gate ready (openz73 cast read) cp min 0 0 (corePower k)
    lhs k step.option_operator step.cast
  have split := infix_kind cast read rest cp min 0 0 (corePower k)
    lhs r enter k step.option_operator step.cast
  have operand := ordinary n (by omega) next cp min
  have costs : rest + (if step.cast then 1 else branchCost) = gate + 1 := by
    unfold gate gateIndex branchCost
    split <;> rfl
  rw [costs] at split
  constructor
  · rw [head.1, height.1, split.1]
    unfold read
    rw [operand.1]
    rfl
  · rw [head.2, height.2, split.2, operand.2]
    rfl

end Lookup.Vesper.InternerProof
