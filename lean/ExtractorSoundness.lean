import GeneratorOwnedPlaceIR

/-! Sequential extraction boundary for checked PlaceIR block instructions.
    A failed primitive carries the state at its entry. A successful return
    observes the current parameter values in declaration order. -/
namespace Vesper.ExtractorSoundness
open Vesper.Generator.OwnedIR

abbrev Instruction := Nat × Instr
abbrev EffM (α : Type) := State → State × Option α

def bind (action : EffM α) (next : α → EffM β) : EffM β := fun state =>
  match action state with
  | (updated, some value) => next value updated
  | (updated, none) => (updated, none)

private def saveRegister (dest : Nat) (value : Value) : EffM Unit := fun state =>
  ({state with regs := (dest, value) :: state.regs}, some ())

/-- A read emits an observation followed by the appropriate local update.
Borrowed reads keep the root. A sink removes the whole root. -/
def emitRead (dest : Nat) (access : Access) (place : Place) : EffM Unit := fun state =>
  match state.locals.lookup place.1 >>= fun value => field value place.2 with
  | none => (state, none)
  | some value =>
    match access with
    | .inArg | .inoutArg => saveRegister dest value state
    | .sink =>
      if place.2.isEmpty then
        saveRegister dest value {state with locals := state.locals.filter (fun row => row.1 != place.1)}
      else (state, none)

private def emitValue (dest : Nat) (value : State → Option (State × Value)) : EffM Unit := fun state =>
  match value state with
  | none => (state, none)
  | some (updated, result) => saveRegister dest result updated

namespace Scalar

/-- The signed template checks both endpoints. The unsigned template tests
subtraction by comparing the operands before truncated subtraction. -/
def inRange {bits : Nat} (signed : Bool) (op : ArithOp) (left right : BitVec bits) : Bool :=
  if signed then
    let half : Int := 2 ^ (bits - 1)
    let value := op.eval left.toInt right.toInt
    decide (-half ≤ value ∧ value ≤ half - 1)
  else
    match op with
    | .sub => decide (right.toNat ≤ left.toNat)
    | .add => decide (left.toNat + right.toNat ≤ 2 ^ bits - 1)
    | .mul => decide (left.toNat * right.toNat ≤ 2 ^ bits - 1)

/-- The generated arithmetic guard precedes a machine operation. -/
def checked {bits : Nat} (signed : Bool) (op : ArithOp) (left right : BitVec bits) :
    Option (BitVec bits) :=
  if inRange signed op left right then some (op.eval left right) else none

def encode (value : BitVec bits) : UInt64 := UInt64.ofNat value.toNat

def narrow (width : WordWidth) (value : UInt64) : BitVec width.bits :=
  BitVec.ofNat width.bits value.toNat

theorem narrow_encode (width : WordWidth) (value : BitVec width.bits) :
    narrow width (encode value) = value := by
  have fits : value.toNat < 2 ^ 64 := Nat.lt_of_lt_of_le value.isLt (by cases width <;> decide)
  rw [narrow, encode, UInt64.toNat_ofNat', Nat.mod_eq_of_lt fits,
      BitVec.ofNat_toNat, BitVec.setWidth_eq]

private def asInt (signed : Bool) (value : BitVec bits) : Int :=
  if signed then value.toInt else Int.ofNat value.toNat

private theorem recover (signed : Bool) (value : BitVec bits) :
    BitVec.ofInt bits (asInt signed value) = value := by
  cases signed <;> simp [asInt]

private theorem machine_op (signed : Bool) (op : ArithOp) (left right : BitVec bits) :
    op.eval left right =
      BitVec.ofInt bits (op.eval (asInt signed left) (asInt signed right)) := by
  cases op <;> simp only [ArithOp.eval, Int.sub_eq_add_neg, BitVec.sub_eq_add_neg,
    BitVec.ofInt_add, BitVec.ofInt_neg, BitVec.ofInt_mul, recover]

private theorem guard_spec (signed : Bool) (op : ArithOp) (left right : BitVec bits) :
    let limit : Int := if signed then 2 ^ (bits - 1) else 2 ^ bits
    let value := op.eval (asInt signed left) (asInt signed right)
    inRange signed op left right = true ↔ (if signed then -limit else 0) ≤ value ∧ value < limit := by
  cases signed with
  | true => simp [inRange, asInt]; omega
  | false =>
    have pos : 0 < 2 ^ bits := Nat.two_pow_pos _
    have leftSmall := left.isLt
    have cast : ((2 ^ bits : Nat) : Int) = 2 ^ bits := by simp
    have product : 0 ≤ (left.toNat : Int) * right.toNat := Int.mul_nonneg (by omega) (by omega)
    cases op <;> simp [inRange, asInt, ArithOp.eval] <;> omega

theorem checked_agrees (width : WordWidth) (signed : Bool) (op : ArithOp) (a b : UInt64) :
    (checked signed op (narrow width a) (narrow width b)).map encode =
      width.checked signed op a b := by
  have exactValue : op.eval (asInt signed (narrow width a)) (asInt signed (narrow width b)) =
      width.exact signed op a b := by cases signed <;> rfl
  simp only [checked, guard_spec, machine_op signed op (narrow width a) (narrow width b),
    exactValue, WordWidth.checked]
  rw [apply_ite (Option.map encode)]
  rfl

theorem wrapping_agrees (width : WordWidth) (op : ArithOp) (a b : UInt64) :
    UInt64.ofNat (op.eval (BitVec.ofNat width.bits a.toNat) (BitVec.ofNat width.bits b.toNat)).toNat =
    width.apply (.wrap op) a b := by
  have fits : (op.eval (BitVec.ofNat width.bits a.toNat) (BitVec.ofNat width.bits b.toNat)).toNat
      < 2 ^ 64 := Nat.lt_of_lt_of_le (BitVec.isLt _) (by cases width <;> decide)
  apply UInt64.toNat_inj.mp
  rw [UInt64.toNat_ofNat', Nat.mod_eq_of_lt fits, ← UInt64.toNat_toBitVec a, ← UInt64.toNat_toBitVec b,
    BitVec.ofNat_toNat, BitVec.ofNat_toNat]
  cases width
  · change _ = (op.eval a.toUInt8 b.toUInt8).toUInt64.toNat
    rw [UInt8.toNat_toUInt64, ← UInt8.toNat_toBitVec]
    cases op <;> simp only [ArithOp.eval, UInt8.toBitVec_sub, UInt8.toBitVec_add, UInt8.toBitVec_mul,
      UInt64.toBitVec_toUInt8, WordWidth.bits] <;> rfl
  · change _ = (op.eval a.toUInt16 b.toUInt16).toUInt64.toNat
    rw [UInt16.toNat_toUInt64, ← UInt16.toNat_toBitVec]
    cases op <;> simp only [ArithOp.eval, UInt16.toBitVec_sub, UInt16.toBitVec_add, UInt16.toBitVec_mul,
      UInt64.toBitVec_toUInt16, WordWidth.bits] <;> rfl
  · change _ = (op.eval a.toUInt32 b.toUInt32).toUInt64.toNat
    rw [UInt32.toNat_toUInt64, ← UInt32.toNat_toBitVec]
    cases op <;> simp only [ArithOp.eval, UInt32.toBitVec_sub, UInt32.toBitVec_add, UInt32.toBitVec_mul,
      UInt64.toBitVec_toUInt32, WordWidth.bits] <;> rfl
  · change _ = (op.eval a b).toNat
    rw [← UInt64.toNat_toBitVec]
    cases op <;> simp only [ArithOp.eval, UInt64.toBitVec_sub, UInt64.toBitVec_add, UInt64.toBitVec_mul,
      WordWidth.bits, BitVec.setWidth_eq] <;> rfl

/-- Both printers clamp an exact integer between the source width's
inclusive endpoints before narrowing the result. -/
def saturating (signed : Bool) (op : ArithOp) (left right : BitVec bits) : BitVec bits :=
  let value := op.eval (asInt signed left) (asInt signed right)
  let floor : Int := if signed then -(2 ^ (bits - 1)) else 0
  let ceiling : Int := if signed then 2 ^ (bits - 1) - 1 else 2 ^ bits - 1
  BitVec.ofInt bits (max floor (min value ceiling))

private theorem unsigned_clamp (op : ArithOp) (a b : Nat) :
    max (0 : Int) (min (op.eval (Int.ofNat a) (Int.ofNat b)) (2 ^ bits - 1)) =
      ((min (2 ^ bits - 1) (op.eval a b) : Nat) : Int) := by
  have pos : 0 < 2 ^ bits := Nat.two_pow_pos _
  have cast : ((2 ^ bits : Nat) : Int) = 2 ^ bits := by simp
  have product : 0 ≤ (a : Int) * b := Int.mul_nonneg (by omega) (by omega)
  cases op <;> simp [ArithOp.eval] <;> omega

theorem saturating_agrees (width : WordWidth) (signed : Bool) (op : ArithOp) (a b : UInt64) :
    encode (saturating signed op (narrow width a) (narrow width b)) =
      width.apply (if signed then .saturateSigned op else .saturate op) a b := by
  cases signed with
  | false =>
    simp only [encode, saturating, asInt, Bool.false_eq_true, ↓reduceIte, unsigned_clamp,
      narrow, BitVec.toNat_ofNat, WordWidth.apply]
    rw [BitVec.toNat_ofInt]
    have pos := Nat.two_pow_pos width.bits
    have small : min (2 ^ width.bits - 1)
        (op.eval (a.toNat % 2 ^ width.bits) (b.toNat % 2 ^ width.bits)) < 2 ^ width.bits :=
      Nat.lt_of_le_of_lt (Nat.min_le_left _ _) (by omega)
    rw [Int.emod_eq_of_lt (by omega) (by omega), Int.toNat_natCast]
  | true =>
    have pos : (0 : Int) < 2 ^ (width.bits - 1) := Int.pow_pos (by decide)
    have swap : ∀ value : Int,
        max (-(2 ^ (width.bits - 1))) (min value (2 ^ (width.bits - 1) - 1)) =
          min (2 ^ (width.bits - 1) - 1) (max (-(2 ^ (width.bits - 1))) value) := by
      intro value
      omega
    simp only [saturating, ↓reduceIte, swap]
    rfl

def arithmetic (width : WordWidth) (op : WordOp) (a b : UInt64) : UInt64 :=
  let left := narrow width a
  let right := narrow width b
  encode (match op with
    | .wrap operator => operator.eval left right
    | .saturate operator => saturating false operator left right
    | .saturateSigned operator => saturating true operator left right
    | .bitAnd => left &&& right)

theorem arithmetic_agrees (width : WordWidth) (op : WordOp) (a b : UInt64) :
    arithmetic width op a b = width.apply op a b := by
  cases op with
  | wrap operator => exact wrapping_agrees width operator a b
  | saturate operator => exact saturating_agrees width false operator a b
  | saturateSigned operator => exact saturating_agrees width true operator a b
  | bitAnd =>
    cases width
    · rfl
    · rfl
    · rfl
    change UInt64.ofNat ((BitVec.ofNat 64 a.toNat) &&& (BitVec.ofNat 64 b.toNat)).toNat = a &&& b
    rw [← UInt64.toNat_toBitVec a, ← UInt64.toNat_toBitVec b, BitVec.ofNat_toNat,
      BitVec.ofNat_toNat, BitVec.setWidth_eq, BitVec.setWidth_eq, ← UInt64.toBitVec_and,
      UInt64.toNat_toBitVec, UInt64.ofNat_toNat]

end Scalar

/-- Translate a source instruction to a state action. Constructor and pattern
operations manipulate the frame. A call writes back the returned inout tuple
in parameter order before making the return value available to its caller. -/
def instruction (fuel : Nat) (invoke : Invoke) (row : Instruction) : EffM Unit :=
  let (dest, op) := row
  match op with
  | .unit => saveRegister dest .unit
  | .word value => saveRegister dest (.word value.toUInt64)
  | .arithmetic width op left right => emitValue dest fun state => do
    let .word a ← state.regs.lookup left | none
    let .word b ← state.regs.lookup right | none
    return (state, .word (Scalar.arithmetic width op a b))
  | .checkedArithmetic width signed op left right => emitValue dest fun state => do
    let .word a ← state.regs.lookup left | none
    let .word b ← state.regs.lookup right | none
    let value ← (Scalar.checked signed op (Scalar.narrow width a) (Scalar.narrow width b)).map Scalar.encode
    return (state, .word value)
  | .wordEqual left right negate => emitValue dest fun state => do
    let .word a ← state.regs.lookup left | none
    let .word b ← state.regs.lookup right | none
    return (state, .word (if (a == b) != negate then 1 else 0))
  | .signedCast source target value => emitValue dest fun state => do
    let .word a ← state.regs.lookup value | none
    return (state, .word (source.signedCast target a))
  | .wordLess width signed left right => emitValue dest fun state => do
    let .word a ← state.regs.lookup left | none
    let .word b ← state.regs.lookup right | none
    return (state, .word (if width.less signed a b then 1 else 0))
  | .logicalShiftRight value count => emitValue dest fun state => do
    let .word a ← state.regs.lookup value | none
    let .word b ← state.regs.lookup count | none
    return (state, .word (a >>> (b % UInt64.ofNat (WordWidth.bits .bits64))))
  | .pair first second => emitValue dest fun state => do
    return (state, .pair (← state.regs.lookup first) (← state.regs.lookup second))
  | .read access place => emitRead dest access place
  | .data tag fields => emitValue dest fun state => do
    let values ← fields.mapM fun (key, reg) => do return (key, ← state.regs.lookup reg)
    return (state, .data tag values)
  | .bind pattern reg => emitValue dest fun state => do
    let bindings ← bindPat fuel pattern (← state.regs.lookup reg)
    return ({state with locals := bindings ++ state.locals}, .unit)
  | .replace place reg => emitValue dest fun state => do
    let previous ← field (← state.locals.lookup place.1) place.2
    let updated ← put state.locals place (← state.regs.lookup reg)
    return ({state with locals := updated}, previous)
  | .write place reg => emitValue dest fun state => do
    let updated ← put state.locals place (← state.regs.lookup reg)
    return ({state with locals := updated}, .unit)
  | .call callee args => emitValue dest fun state => do
    let result ← invoke callee (args.map Arg.access) (← args.mapM fun a => state.regs.lookup a.value)
    let places ← (args.filter (fun a => a.access == .inoutArg)).mapM Arg.place
    guard (places.length == result.outputs.length)
    let updated ← (places.zip result.outputs).foldlM (fun locals (p, v) => put locals p v) state.locals
    return ({state with locals := updated, calls := state.calls ++ result.calls}, result.value)

/-- The extracted sequence binds each instruction before proceeding. -/
def block (fuel : Nat) (invoke : Invoke) (rows : List Instruction) : EffM Unit :=
  rows.foldr (fun row rest => bind (instruction fuel invoke row) (fun _ => rest))
    (fun state => (state, some ()))

def complete (outcome : State × Option Unit) : Option State :=
  outcome.2.map (fun _ => outcome.1)

private theorem emit_read_agrees (fuel : Nat) (invoke : Invoke) (state : State)
    (dest : Nat) (access : Access) (root : String) (path : List String) :
    complete (emitRead dest access (root, path) state) =
      blockStep fuel invoke state (dest, .read access (root, path)) := by
  unfold complete emitRead blockStep
  dsimp only
  cases registered : state.locals.lookup root with
  | none => simp
  | some value =>
    simp only [Option.bind_apply, Option.bind]
    cases observed : field value path <;> cases access <;> simp [saveRegister]
    by_cases empty : path = [] <;> simp [empty, guard] <;> rfl

private theorem complete_emitValue (dest : Nat) (value : State → Option (State × Value)) (state : State) :
    complete (emitValue dest value state) = (value state).map (fun (updated, result) =>
      {updated with regs := (dest, result) :: updated.regs}) := by
  rcases evaluated : value state with _ | ⟨updated, result⟩ <;>
    simp [complete, emitValue, evaluated, saveRegister]

private theorem binary_word_pure (dest left right : Nat) (state : State)
    (f : UInt64 → UInt64 → UInt64) :
    Option.map (fun (updated, result) =>
      {updated with regs := (dest, result) :: updated.regs})
      (do
        let .word a ← state.regs.lookup left | none
        let .word b ← state.regs.lookup right | none
        some (state, Value.word (f a b))) =
    (do
      let .word a ← state.regs.lookup left | none
      let .word b ← state.regs.lookup right | none
      some {state with regs := (dest, Value.word (f a b)) :: state.regs}) := by
  cases state.regs.lookup left with
  | none => rfl
  | some a =>
    cases a <;> try rfl
    cases state.regs.lookup right with
    | none => rfl
    | some b => cases b <;> rfl

private theorem binary_word_opt (dest left right : Nat) (state : State)
    (f : UInt64 → UInt64 → Option UInt64) :
    Option.map (fun (updated, result) =>
      {updated with regs := (dest, result) :: updated.regs})
      (do
        let .word a ← state.regs.lookup left | none
        let .word b ← state.regs.lookup right | none
        let v ← f a b
        some (state, Value.word v)) =
    (do
      let .word a ← state.regs.lookup left | none
      let .word b ← state.regs.lookup right | none
      let v ← f a b
      some {state with regs := (dest, Value.word v) :: state.regs}) := by
  cases state.regs.lookup left with
  | none => rfl
  | some a =>
    cases a <;> try rfl
    cases state.regs.lookup right with
    | none => rfl
    | some b =>
      cases b <;> try rfl
      rename_i a b
      cases hf : f a b <;> simp [hf]

private theorem unary_word_pure (dest operand : Nat) (state : State) (f : UInt64 → UInt64) :
    Option.map (fun (updated, result) =>
      {updated with regs := (dest, result) :: updated.regs})
      (do
        let .word a ← state.regs.lookup operand | none
        some (state, Value.word (f a))) =
    (do
      let .word a ← state.regs.lookup operand | none
      some {state with regs := (dest, Value.word (f a)) :: state.regs}) := by
  cases state.regs.lookup operand with
  | none => rfl
  | some a => cases a <;> rfl

theorem instruction_correspondence (fuel : Nat) (invoke : Invoke) (row : Instruction) (state : State) :
    complete (instruction fuel invoke row state) = blockStep fuel invoke state row := by
  rcases row with ⟨dest, op⟩
  cases op with
  | unit => rfl
  | word _ => rfl
  | read access place => exact emit_read_agrees fuel invoke state dest access place.1 place.2
  | arithmetic width arithOp left right =>
    simp only [instruction, complete_emitValue, blockStep, Scalar.arithmetic_agrees]
    exact binary_word_pure dest left right state (width.apply arithOp)
  | checkedArithmetic width signed arithOp left right =>
    simp only [instruction, complete_emitValue, blockStep, Scalar.checked_agrees]
    exact binary_word_opt dest left right state (width.checked signed arithOp)
  | wordEqual left right negate =>
    simp only [instruction, complete_emitValue, blockStep]
    exact binary_word_pure dest left right state (fun a b => if (a == b) != negate then 1 else 0)
  | wordLess width signed left right =>
    simp only [instruction, complete_emitValue, blockStep]
    exact binary_word_pure dest left right state (fun a b => if width.less signed a b then 1 else 0)
  | logicalShiftRight left right =>
    simp only [instruction, complete_emitValue, blockStep]
    exact binary_word_pure dest left right state
      (fun a b => a >>> (b % UInt64.ofNat (WordWidth.bits .bits64)))
  | signedCast source target operand =>
    simp only [instruction, complete_emitValue, blockStep]
    exact unary_word_pure dest operand state (source.signedCast target)
  | pair | data | bind | replace | write | call =>
    simp [instruction, complete_emitValue, blockStep, Option.map_bind, Function.comp_def]

/-- The emitted state action preserves caller locals outside the call's
ordered output places. -/
theorem emitted_call_preserves_other (fuel : Nat) (invoke : Invoke) (before : State)
    (dest : Nat) (name : String) (args : List Arg) (places : List Place) (observed : String)
    (outputPlaces : (args.filter (fun arg => arg.access == .inoutArg)).mapM Arg.place = some places)
    (apart : ∀ place ∈ places, place.1 ≠ observed)
    (ran : (instruction fuel invoke (dest, .call name args) before).2 = some ()) :
    (instruction fuel invoke (dest, .call name args) before).1.locals.lookup observed =
      before.locals.lookup observed := by
  apply call_preserves_other fuel invoke before _ dest name args places observed outputPlaces apart
  rw [← instruction_correspondence]
  simp [complete, ran]

theorem overflow_preserves_frame (fuel : Nat) (invoke : Invoke) (state : State)
    (width : WordWidth) (signed : Bool) (op : ArithOp) (dest left right : Nat)
    (a b : UInt64) (first : state.regs.lookup left = some (.word a))
    (second : state.regs.lookup right = some (.word b))
    (overflow : width.checked signed op a b = none) :
    instruction fuel invoke (dest, .checkedArithmetic width signed op left right) state =
      (state, none) := by
  simp [instruction, emitValue, first, second, Scalar.checked_agrees, overflow]

theorem block_correspondence (fuel : Nat) (invoke : Invoke) (rows : List Instruction) (state : State) :
    complete (block fuel invoke rows state) = rows.foldlM (blockStep fuel invoke) state := by
  induction rows generalizing state with
  | nil => rfl
  | cons row rest ih =>
    rw [List.foldlM_cons, ← instruction_correspondence]
    cases effect : instruction fuel invoke row state with
    | mk updated result =>
      cases result with
      | none => simp [block, bind, complete, effect]
      | some value => cases value; simpa [block, bind, complete, effect] using ih updated

/-- Sequencing preserves the state at the first failure, even when the
successful prefix has already modified caller-visible places. -/
theorem block_append (fuel : Nat) (invoke : Invoke) (earlier suffix : List Instruction)
    (state : State) :
    block fuel invoke (earlier ++ suffix) state =
      bind (block fuel invoke earlier) (fun _ => block fuel invoke suffix) state := by
  induction earlier generalizing state with
  | nil => rfl
  | cons row rest ih =>
    simp only [List.cons_append, block, List.foldr_cons, bind]
    cases instruction fuel invoke row state with
    | mk updated result =>
      cases result with
      | none => rfl
      | some value => exact ih updated

theorem overflow_after_prefix (fuel : Nat) (invoke : Invoke) (earlier suffix : List Instruction)
    (initial current : State) (ran : block fuel invoke earlier initial = (current, some ()))
    (width : WordWidth) (signed : Bool) (op : ArithOp) (dest left right : Nat)
    (a b : UInt64) (first : current.regs.lookup left = some (.word a))
    (second : current.regs.lookup right = some (.word b))
    (overflow : width.checked signed op a b = none) :
    block fuel invoke (earlier ++ (dest, .checkedArithmetic width signed op left right) :: suffix)
      initial = (current, none) := by
  rw [block_append, bind, ran]
  simp [block, bind, overflow_preserves_frame fuel invoke current width signed op dest left right
    a b first second overflow]

private theorem emitValue_failure (dest : Nat) (op : State → Option (State × Value))
    (state : State) (failed : (emitValue dest op state).2 = none) :
    emitValue dest op state = (state, none) := by
  cases run : op state with
  | none => simp [emitValue, run]
  | some result => simp [emitValue, run, saveRegister] at failed

theorem instruction_failure_preserves_frame (fuel : Nat) (invoke : Invoke)
    (row : Instruction) (state : State)
    (failed : (instruction fuel invoke row state).2 = none) :
    instruction fuel invoke row state = (state, none) := by
  rcases row with ⟨dest, op⟩
  cases op with
  | unit | word => simp [instruction, saveRegister] at failed
  | arithmetic | checkedArithmetic | wordEqual | signedCast | wordLess | logicalShiftRight
  | pair | data | bind
  | replace | write | call =>
    exact emitValue_failure _ _ _ failed
  | read access place =>
    cases readValue : state.locals.lookup place.1 >>= (fun value => field value place.2) with
    | none => simp [instruction, emitRead, readValue]
    | some _ =>
      cases access with
      | inArg | inoutArg => simp [instruction, emitRead, readValue, saveRegister] at failed
      | sink =>
        by_cases whole : place.2.isEmpty = true
        · simp [instruction, emitRead, readValue, whole, saveRegister] at failed
        · simp [instruction, emitRead, readValue, whole]

/-- A failed block stops at an instruction whose entry state is the state
returned to the caller. Its successful prefix witnesses that state. -/
theorem block_failure_prefix (fuel : Nat) (invoke : Invoke) (rows : List Instruction)
    (initial current : State) (failed : block fuel invoke rows initial = (current, none)) :
    ∃ earlier row later, rows = earlier ++ row :: later ∧
      block fuel invoke earlier initial = (current, some ()) ∧
      instruction fuel invoke row current = (current, none) := by
  induction rows generalizing initial with
  | nil => simp [block] at failed
  | cons head rest ih =>
    rw [show head :: rest = [head] ++ rest by rfl, block_append, bind] at failed
    have one : block fuel invoke [head] initial = instruction fuel invoke head initial := by
      unfold block
      simp only [List.foldr_cons, List.foldr_nil, bind]
      cases instruction fuel invoke head initial with
      | mk state result =>
        cases result with
        | none => rfl
        | some value => cases value; rfl
    rw [one] at failed
    cases instrResult : instruction fuel invoke head initial with
    | mk updated result =>
      rw [instrResult] at failed
      cases result with
      | none =>
        have atEntry := instruction_failure_preserves_frame fuel invoke head initial
          (by rw [instrResult])
        rw [atEntry] at instrResult
        have initial_eq : initial = current := (congrArg Prod.fst instrResult).trans
          (congrArg Prod.fst failed)
        subst current
        exact ⟨[], head, rest, rfl, rfl, atEntry⟩
      | some value =>
        obtain ⟨earlier, row, later, steps, ran, stopped⟩ := ih updated failed
        refine ⟨head :: earlier, row, later, congrArg (head :: ·) steps, ?_, stopped⟩
        rw [show head :: earlier = [head] ++ earlier by rfl, block_append, bind, one, instrResult]
        exact ran

theorem block_failure_iff (fuel : Nat) (invoke : Invoke) (rows : List Instruction)
    (initial current : State) :
    block fuel invoke rows initial = (current, none) ↔
      ∃ earlier row later, rows = earlier ++ row :: later ∧
        block fuel invoke earlier initial = (current, some ()) ∧
        instruction fuel invoke row current = (current, none) := by
  constructor
  · exact block_failure_prefix fuel invoke rows initial current
  · rintro ⟨earlier, row, later, rfl, ran, stopped⟩
    rw [block_append, bind, ran]
    simp [block, bind, stopped]

/-- The failed target state is the source state after a successful prefix.
The next source instruction fails in that state. -/
theorem source_block_failure_iff (fuel : Nat) (invoke : Invoke) (rows : List Instruction)
    (initial current : State) :
    block fuel invoke rows initial = (current, none) ↔
      ∃ earlier row later, rows = earlier ++ row :: later ∧
        earlier.foldlM (blockStep fuel invoke) initial = some current ∧
        blockStep fuel invoke current row = none := by
  rw [block_failure_iff]
  simp only [← block_correspondence, ← instruction_correspondence]
  have success (outcome : State × Option Unit) :
      complete outcome = some current ↔ outcome = (current, some ()) := by
    rcases outcome with ⟨updated, status⟩
    rcases status with _ | ⟨⟩ <;> simp [complete]
  have failure (row : Instruction) :
      complete (instruction fuel invoke row current) = none ↔
        instruction fuel invoke row current = (current, none) := by
    constructor
    · intro stopped
      apply instruction_failure_preserves_frame
      cases status : (instruction fuel invoke row current).2 with
      | none => rfl
      | some value => simp [complete, status] at stopped
    · intro stopped
      simp [stopped, complete]
  simp only [success, failure]

theorem checked_add_stops_before_following_write :
    let initial : State := ⟨[("x", .word 5)], [(0, .word 255), (1, .word 1)], []⟩
    let rows : List Instruction :=
      [(2, .replace ("x", []) 1), (3, .checkedArithmetic .bits8 false .add 0 1),
        (4, .replace ("x", []) 0)]
    let stopped := block 1 (fun _ _ _ => none) rows initial
    stopped.2 = none ∧ stopped.1.locals.lookup "x" = some (.word 1) ∧
      stopped.1.regs.lookup 3 = none ∧ stopped.1.regs.lookup 4 = none := by
  exact ⟨rfl, rfl, rfl, rfl⟩

/-- Evaluate the emitted tuple fields in parameter order, through the current
frame. The list represents the fields following the ordinary result. -/
def emitStateFields (params : List (String × Access)) (locals : Locals) : Option (List Value) :=
  params.foldr (fun param tail => match param.2 with
    | .sink | .inArg => tail
    | .inoutArg => do
      let current ← locals.lookup param.1
      return current :: (← tail)) (some [])

theorem emitted_state_fields_agree (params : List (String × Access)) (locals : Locals) :
    emitStateFields params locals =
      (params.filter (fun param => param.2 == .inoutArg)).mapM (fun param => locals.lookup param.1) := by
  induction params with
  | nil => rfl
  | cons param rest ih =>
    rcases param with ⟨name, access⟩
    cases access with
    | sink | inArg => exact ih
    | inoutArg =>
      simp only [List.filter_cons, show (Access.inoutArg == .inoutArg) = true by rfl,
        ite_true, List.mapM_cons]
      change (do
        let current ← locals.lookup name
        return current :: (← emitStateFields rest locals)) = _
      rw [ih]

def emitReturn (params : List (String × Access)) (value : Nat) : EffM (Value × List Value) :=
  fun state => (state, do
    let result ← state.regs.lookup value
    let fields ← emitStateFields params state.locals
    return (result, fields))

theorem emit_return_agrees (params : List (String × Access)) (value : Nat) (state : State) :
    emitReturn params value state = (state, returnValues params value state) := by
  unfold emitReturn returnValues
  rw [emitted_state_fields_agree]
  cases state.regs.lookup value <;>
    cases (params.filter (fun param => param.2 == .inoutArg)).mapM (fun param => state.locals.lookup param.1) <;> rfl

theorem returned_values_iff (fuel : Nat) (invoke : Invoke) (rows : List Instruction) (state final : State)
    (params : List (String × Access)) (value : Nat) (result : Value × List Value) :
    bind (block fuel invoke rows) (fun _ => emitReturn params value) state = (final, some result) ↔
      rows.foldlM (blockStep fuel invoke) state = some final ∧ returnValues params value final = some result := by
  have correspondence := block_correspondence fuel invoke rows state
  cases outcome : block fuel invoke rows state with
  | mk updated status =>
    cases status with
    | none => simp [outcome, bind, complete] at correspondence ⊢; simp [← correspondence]
    | some status =>
      cases status
      simp only [outcome, complete, Option.map_some] at correspondence
      simp [bind, outcome, emit_return_agrees, ← correspondence]
      exact fun same => same ▸ Iff.rfl

/-- Failure either stops at a source instruction or occurs when assembling
the return tuple after every instruction has succeeded. -/
theorem return_failure_iff (fuel : Nat) (invoke : Invoke) (rows : List Instruction)
    (initial current : State) (params : List (String × Access)) (value : Nat) :
    bind (block fuel invoke rows) (fun _ => emitReturn params value) initial = (current, none) ↔
      (∃ earlier row later, rows = earlier ++ row :: later ∧
        earlier.foldlM (blockStep fuel invoke) initial = some current ∧
        blockStep fuel invoke current row = none) ∨
      (rows.foldlM (blockStep fuel invoke) initial = some current ∧
        returnValues params value current = none) := by
  rw [← source_block_failure_iff, ← block_correspondence]
  cases ran : block fuel invoke rows initial with
  | mk updated status =>
    rcases status with _ | ⟨⟩
    · simp [bind, ran, complete]
    · simp [bind, ran, complete, emit_return_agrees]
      exact fun same => same ▸ Iff.rfl

def evalEmittedBlock : EvalBlock := fun fuel invoke rows state => complete (block fuel invoke rows state)

theorem block_evaluators_agree : evalEmittedBlock = evalSourceBlock :=
  funext fun fuel => funext fun invoke => funext fun rows => funext fun state =>
    block_correspondence fuel invoke rows state

def evalEmittedReturn : EvalReturn := fun params value state => (emitReturn params value state).2

theorem return_evaluators_agree : evalEmittedReturn = returnValues := by
  funext params value state
  rw [evalEmittedReturn, emit_return_agrees]

/-- A block is emitted as a Lean action closed over its successor actions.
The pair contains the ordinary value and the ordered mutable results. -/
abbrev Continuation := Function → Nat → EffM (Value × List Value)

def observe (outcome : State × Option (Value × List Value)) : Option Result :=
  outcome.2.map fun (value, fields) => ⟨value, fields, outcome.1.calls⟩

private def abort : EffM α := fun state => (state, none)

private def arguments (regs : Regs) (args : List Nat) : Option (List Value) :=
  args.foldr (fun reg rest => do return (← regs.lookup reg) :: (← rest)) (some [])

private theorem arguments_agree (regs : Regs) (args : List Nat) :
    arguments regs args = args.mapM (fun reg => regs.lookup reg) := by
  induction args with
  | nil => rfl
  | cons arg rest ih =>
    simp only [arguments] at ih ⊢
    rw [List.foldr_cons, ih, List.mapM_cons]

private def transfer (callee : Continuation) (f : Function) (conditions : Option (Nat × State))
    (state : State) :=
  match conditions with
  | some (next, frame) => callee f next frame
  | none => abort (α := Value × List Value) state

/-- A jump passes evaluated arguments in parallel. Only zero and one are
admitted as Boolean branch values. A return never executes a successor. -/
def emitExit (depth : Nat) (callee : Continuation) (f : Function) (exit : Exit) :
    EffM (Value × List Value) :=
  match exit with
  | .ret reg => emitReturn f.params reg
  | .jump next args => fun state => transfer callee f (do
      let values ← arguments state.regs args
      let target ← f.blocks[next]?
      guard (target.params.length == args.length)
      return (next, {state with regs := target.params.zip values ++ state.regs})) state
  | .dispatch reg arms => fun state => transfer callee f (do
      let value ← state.regs.lookup reg
      let arm ← arms.find? fun arm => (bindPat depth arm.1 value).isSome
      return (arm.2, state)) state
  | .branch condition yes no => fun state =>
      match state.regs.lookup condition with
      | some (.word value) =>
        if value == 1 then callee f yes state
        else if value == 0 then callee f no state
        else abort state
      | _ => abort state

private def emitCall (program : Program) (watch : String → String → Bool)
    (callee : Continuation) (caller : Function) : Invoke := fun name modes values => do
  let target ← program.lookup name
  guard (target.params.length == values.length)
  guard (target.params.map Prod.snd == modes)
  let frame := (target.params.map Prod.fst).zip values
  let calls := if watch caller.name name then [values] else []
  observe (callee target 0 ⟨frame, [], calls⟩)

/-- Specialize block continuations by structural recursion on the remaining
budget. A failed instruction retains the current block's successful prefix. -/
def emitCFG (program : Program) (watch : String → String → Bool) (fuel : Nat) : Continuation :=
  Nat.rec (motive := fun _ => Continuation)
    (fun _ _ => abort)
    (fun previous callee f pc =>
      match f.blocks[pc]? with
      | none => abort
      | some body =>
        bind (block (previous + 1) (emitCall program watch callee f) body.code)
          (fun _ => emitExit (previous + 1) callee f body.exit)) fuel

private theorem observe_bind (prefixAction : EffM Unit) (next : EffM (Value × List Value))
    (initial : State) :
    observe (bind prefixAction (fun _ => next) initial) =
      (complete (prefixAction initial)).bind (fun state => observe (next state)) := by
  rcases runAction : prefixAction initial with ⟨updated, _ | ⟨⟩⟩ <;>
    simp [bind, complete, observe, runAction]

private theorem observe_exit (depth : Nat) (callee : Continuation) (f : Function)
    (exit : Exit) (state : State) :
    observe (emitExit depth callee f exit state) =
      (match exit with
      | .ret reg => do
        let (value, outputs) ← returnValues f.params reg state
        return ⟨value, outputs, state.calls⟩
      | .jump next args => do
        let target ← f.blocks[next]?
        guard (target.params.length == args.length)
        let values ← args.mapM (fun arg => state.regs.lookup arg)
        observe (callee f next {state with regs := target.params.zip values ++ state.regs})
      | .dispatch reg arms => do
        let value ← state.regs.lookup reg
        let (_, next) ← arms.find? fun (p, _) => (bindPat depth p value).isSome
        observe (callee f next state)
      | .branch condition yes no => do
        let .word value ← state.regs.lookup condition | none
        if value == 1 then observe (callee f yes state)
        else if value == 0 then observe (callee f no state) else none) := by
  cases exit with
  | ret reg =>
    simp only [emitExit, emit_return_agrees, observe]
    cases returnValues f.params reg state <;> rfl
  | jump next args =>
    simp only [emitExit, arguments_agree]
    cases f.blocks[next]? with
    | none =>
      cases args.mapM (fun arg => state.regs.lookup arg) <;> rfl
    | some target =>
      cases args.mapM (fun arg => state.regs.lookup arg) <;>
        by_cases arity : target.params.length = args.length <;>
        simp [transfer, arity, guard, abort, observe] <;> rfl
  | dispatch reg arms =>
    cases regValue : state.regs.lookup reg with
    | none => simp [emitExit, regValue, transfer, abort, observe]
    | some value =>
      cases chosen : arms.find? (fun arm => (bindPat depth arm.1 value).isSome) <;>
        simp [emitExit, regValue, chosen, transfer, abort, observe] <;> rfl
  | branch condition yes no =>
    rcases cond : state.regs.lookup condition with _ | value
    · simp [emitExit, cond, abort, observe]
    cases value <;> simp [emitExit, cond, abort, observe]
    rename_i value
    by_cases yesValue : value = 1 <;> by_cases noValue : value = 0 <;> simp [yesValue, noValue]

private theorem call_step (program : Program) (watch : String → String → Bool)
    (callee : Continuation) (source : Function → Nat → State → Option Result)
    (agree : ∀ f pc state, observe (callee f pc state) = source f pc state)
    (caller : Function) :
    emitCall program watch callee caller =
      (fun name modes values => do
        let target ← program.lookup name
        guard (target.params.length == values.length && target.params.map Prod.snd == modes)
        let calls := if watch caller.name name then [values] else []
        source target 0 ⟨(target.params.map Prod.fst).zip values, [], calls⟩) := by
  funext name modes values
  cases found : program.lookup name with
  | none => simp [emitCall, found]
  | some target =>
    by_cases arity : target.params.length = values.length <;>
      cases access : target.params.map Prod.snd == modes <;>
      simp [emitCall, found, arity, access, guard, agree] <;> rfl

/-- At every program counter, evaluating the bound target action agrees
with the source CFG. This includes recursive calls and exhausted budgets. -/
theorem cfg_correspondence (program : Program) (watch : String → String → Bool)
    (fuel : Nat) (f : Function) (pc : Nat) (initial : State) :
    observe (emitCFG program watch fuel f pc initial) =
      run evalSourceBlock returnValues program watch fuel f pc initial := by
  induction fuel generalizing f pc initial with
  | zero => rfl
  | succ previous ih =>
    rw [run_succ, runStep]
    change observe ((match f.blocks[pc]? with
      | none => abort
      | some body =>
        bind (block (previous + 1) (emitCall program watch (emitCFG program watch previous) f)
          body.code) (fun _ => emitExit (previous + 1) (emitCFG program watch previous) f body.exit))
        initial) = _
    cases f.blocks[pc]? with
    | none => rfl
    | some body =>
      simp only [observe_bind, block_correspondence, call_step program watch _ _ ih,
        observe_exit, ih, evalSourceBlock, Option.bind_apply, Option.bind] <;> rfl

def invokeEmitted (program : Program) (fuel : Nat) (name : String) (args : List Value)
    (watch : String → String → Bool := fun _ _ => false) : Option Result := do
  let f ← program.lookup name
  guard (args.length == f.params.length)
  let initial : State := ⟨(f.params.map Prod.fst).zip args, [], []⟩
  observe (emitCFG program watch fuel f 0 initial)

theorem invocation_correspondence (program : Program) (fuel : Nat) (name : String) (args : List Value)
    (watch : String → String → Bool) :
    invokeEmitted program fuel name args watch = invoke program fuel name args watch := by
  simp only [invokeEmitted, cfg_correspondence, invoke, invokeWith, invokeWithSemantics]

/-- The comparison is bidirectional and includes failure and budget exhaustion.
The result carries the ordered mutable fields and the observed call trace. -/
theorem invocation_iff (program : Program) (fuel : Nat) (name : String) (args : List Value)
    (watch : String → String → Bool) (outcome : Option Result) :
    invokeEmitted program fuel name args watch = outcome ↔
      invoke program fuel name args watch = outcome := by
  rw [invocation_correspondence]

private def replaceAndReturn : List Instruction :=
  [(0, .word 42), (1, .replace ("x", []) 0)]

theorem replace_return_tuple (before replacement : UInt64) :
    let emitted : UInt64 × UInt64 := Id.run do
      let old := before
      let current := replacement
      pure (old, current)
    (bind (block 1 (fun _ _ _ => none) [(1, .replace ("x", []) 0)])
      (fun _ => emitReturn [("x", .inoutArg), ("ignored", .sink)] 1)
      ⟨[("x", .word before)], [(0, .word replacement)], []⟩).2 =
      some (.word emitted.1, [.word emitted.2]) := by rfl

private def earlyReturnProgram : Program :=
  [("update", {
    name := "update"
    params := [("x", .inoutArg)]
    blocks := [⟨[], replaceAndReturn, .ret 1⟩,
      ⟨[], [(0, .word 0), (1, .replace ("x", []) 0)], .ret 1⟩]
  })]

example : (invokeEmitted earlyReturnProgram 2 "update" [.word 5]).map
    (fun result => (result.value, result.outputs)) = some (.word 5, [.word 42]) := by rfl

example (untouched : Value) :
    let state : State :=
      ⟨[("left", .word 1), ("retained", untouched), ("right", .word 2)], [(0, .unit)], []⟩
    let arguments : List Arg :=
      [⟨.inoutArg, 0, some ("left", [])⟩, ⟨.sink, 0, none⟩,
        ⟨.inoutArg, 0, some ("right", [])⟩]
    let call : Invoke := fun _ _ _ => some ⟨.unit, [.word 7, .word 11], []⟩
    (complete (instruction 1 call (1, .call "update" arguments) state)).map
      (fun updated =>
        (updated.locals.lookup "left", updated.locals.lookup "retained",
          updated.locals.lookup "right")) =
      some (some (.word 7), some untouched, some (.word 11)) := by rfl

namespace MeasuredTail

variable {α β : Type}

/-- A recursive transition carries the strict decrease on the complete
updated input, which can include the function's `inout` state. -/
abbrev Step (rank : α → Nat) (β : Type) :=
  (input : α) → Sum β { next : α // rank next < rank input }

noncomputable def run (rank : α → Nat) (step : Step rank β) (input : α) : β :=
  match step input with
  | .inl result => result
  | .inr next => run rank step next.val
termination_by rank input
decreasing_by exact next.property

def runFuel (rank : α → Nat) (step : Step rank β) (fuel : Nat) : α → Option β :=
  Nat.rec (fun _ => none) (fun _ recur input =>
    match step input with
    | .inl result => some result
    | .inr next => recur next.val) fuel

theorem runFuel_succ (rank : α → Nat) (step : Step rank β) (fuel : Nat) (input : α) :
    runFuel rank step (fuel + 1) input =
      match step input with
      | .inl result => some result
      | .inr next => runFuel rank step fuel next.val := rfl

theorem runFuel_agrees (rank : α → Nat) (step : Step rank β) (fuel : Nat) (input : α)
    (enough : rank input < fuel) : runFuel rank step fuel input = some (run rank step input) := by
  induction fuel generalizing input with
  | zero => omega
  | succ fuel ih =>
    rw [runFuel_succ, run]
    cases step input with
    | inl result => rfl
    | inr next =>
      have smaller := next.property
      exact ih next.val (by omega)

/-- A trace counts transition attempts, including the final return. -/
inductive Returns (rank : α → Nat) (step : Step rank β) : α → Nat → β → Prop where
  | done {input result} (returned : step input = .inl result) : Returns rank step input 1 result
  | next {input cost result} {target : { next : α // rank next < rank input }}
      (advanced : step input = .inr target) (rest : Returns rank step target.val cost result) :
      Returns rank step input (cost + 1) result

theorem runFuel_returns_iff (rank : α → Nat) (step : Step rank β) (fuel : Nat)
    (input : α) (result : β) :
    runFuel rank step fuel input = some result ↔
      ∃ cost ≤ fuel, Returns rank step input cost result := by
  induction fuel generalizing input with
  | zero =>
    change none = some result ↔ _
    constructor
    · simp
    · rintro ⟨cost, bound, trace⟩
      cases trace <;> omega
  | succ fuel ih =>
    rw [runFuel_succ]
    cases edge : step input with
    | inl returned =>
      constructor
      · intro equal
        have same := Option.some.inj equal
        exact ⟨1, by omega, .done (same ▸ edge)⟩
      · rintro ⟨cost, _, trace⟩
        cases trace with
        | done finished => exact congrArg some (Sum.inl.inj (edge.symm.trans finished))
        | next advanced _ => cases edge.symm.trans advanced
    | inr target =>
      rw [ih]
      constructor
      · rintro ⟨cost, bound, trace⟩
        exact ⟨cost + 1, by omega, .next edge trace⟩
      · rintro ⟨cost, bound, trace⟩
        cases trace with
        | done finished => cases edge.symm.trans finished
        | next advanced rest =>
          cases Sum.inr.inj (edge.symm.trans advanced)
          exact ⟨_, by omega, rest⟩

theorem trace_agrees_with_measured (trace : Returns rank step input cost result) :
    run rank step input = result := by
  induction trace with
  | done returned => rw [run, returned]
  | next advanced _ ih =>
    rw [run, advanced]
    exact ih

/-- Whenever the independent fuelled run returns, its complete result tuple
agrees with the measured recursion, even below the sufficient rank bound. -/
theorem runFuel_result_unique (successful : runFuel rank step fuel input = some result) :
    run rank step input = result := by
  obtain ⟨_, _, trace⟩ := (runFuel_returns_iff rank step fuel input result).mp successful
  exact trace_agrees_with_measured trace

end MeasuredTail

namespace MeasuredCalls

variable {α β : Type}

/-- A function activation can issue several calls. Each call supplies the
updated argument tuple and its strict decrease. Its continuation consumes
the complete result tuple, including all mutable outputs. -/
inductive Body (rank : α → Nat) (β : Type) (input : α) where
  | done (result : β)
  | failed
  | call (next : α) (smaller : rank next < rank input)
      (resume : β → Body rank β input)

abbrev ProgramBody (rank : α → Nat) (β : Type) := (input : α) → Body rank β input

variable {rank : α → Nat} {input : α}

abbrev Children (rank : α → Nat) (input : α) (β : Type) :=
  (next : α) → rank next < rank input → Option β

/-- A child failure aborts the remainder of this activation. -/
noncomputable def execute (body : Body rank β input) (child : Children rank input β) : Option β :=
  Body.rec (motive := fun _ => Option β) some none
    (fun next smaller _ continuation => (child next smaller).bind continuation) body

noncomputable def run (program : ProgramBody rank β) (input : α) : Option β :=
  execute (program input) (fun next _ => run program next)
termination_by rank input
decreasing_by assumption

noncomputable def runFuel (program : ProgramBody rank β) (fuel : Nat) : α → Option β :=
  Nat.rec (motive := fun _ => α → Option β)
    (fun _ => none)
    (fun _ recur input => execute (program input) (fun next _ => recur next)) fuel

theorem runFuel_succ (program : ProgramBody rank β) (fuel : Nat) (input : α) :
    runFuel program (fuel + 1) input =
      execute (program input) (fun next _ => runFuel program fuel next) := rfl

/-- The budget counts call depth, so siblings can reuse the remaining
budget. Equality includes both failure and normal return. -/
theorem runFuel_agrees (program : ProgramBody rank β) (fuel : Nat) (input : α)
    (enough : rank input < fuel) : runFuel program fuel input = run program input := by
  induction fuel generalizing input with
  | zero => omega
  | succ fuel ih =>
    rw [runFuel_succ, run]
    apply congrArg (execute (program input))
    funext next smaller
    exact ih next (by omega)

private theorem execute_refines (body : Body rank β input) (left right : Children rank input β)
    (step : ∀ next smaller result, left next smaller = some result → right next smaller = some result)
    (result : β) (success : execute body left = some result) :
    execute body right = some result := by
  induction body with
  | done => exact success
  | failed => cases success
  | call next smaller resume ih =>
    change (left next smaller).bind (fun value => execute (resume value) left) = _ at success
    change (right next smaller).bind (fun value => execute (resume value) right) = _
    cases called : left next smaller with
    | none => rw [called] at success; cases success
    | some value =>
      rw [step next smaller value called]
      rw [called] at success
      exact ih value success

/-- Any successful companion execution agrees with the measured result,
including runs that finish before the sufficient rank bound. -/
theorem runFuel_result_unique (program : ProgramBody rank β) (fuel : Nat) (input : α)
    (result : β) (success : runFuel program fuel input = some result) :
    run program input = some result := by
  induction fuel generalizing input result with
  | zero => cases success
  | succ fuel ih =>
    rw [runFuel_succ] at success
    rw [run]
    exact execute_refines _ _ _ (fun next _ value => ih next value) result success

theorem returns_iff (program : ProgramBody rank β) (input : α) (result : β) :
    run program input = some result ↔ ∃ fuel, runFuel program fuel input = some result := by
  constructor
  · intro success
    exact ⟨rank input + 1, (runFuel_agrees program _ input (Nat.lt_succ_self _)).trans success⟩
  · rintro ⟨fuel, success⟩
    exact runFuel_result_unique program fuel input result success

end MeasuredCalls

private theorem decrement_toNat {value : UInt64} (positive : value ≠ 0) :
    (value - 1).toNat = value.toNat - 1 := by
  have nonzero : value.toNat ≠ 0 := fun zero => positive (UInt64.toNat_inj.mp zero)
  have oneLe : (1 : UInt64) ≤ value := by
    apply UInt64.le_iff_toNat_le.mpr
    change 1 ≤ value.toNat
    omega
  exact UInt64.toNat_sub_of_le value 1 oneLe

private theorem decrement_measure {value : UInt64} (positive : value ≠ 0) :
    (value - 1).toNat < value.toNat := by
  have nonzero : value.toNat ≠ 0 := fun zero => positive (UInt64.toNat_inj.mp zero)
  rw [decrement_toNat positive]
  omega

private def drainStep : MeasuredTail.Step UInt64.toNat (UInt64 × UInt64) := fun value =>
  if isZero : value = 0 then .inl (0, value)
  else .inr ⟨value - 1, decrement_measure isZero⟩

/-- The `inout` countdown with the unsigned value as its `decreases` measure. -/
noncomputable def drainMeasured : UInt64 → UInt64 × UInt64 :=
  MeasuredTail.run UInt64.toNat drainStep

/-- The `Option` specialization of the countdown's fuelled extraction. -/
def drainFuel (fuel : Nat) : UInt64 → Option (UInt64 × UInt64) :=
  MeasuredTail.runFuel UInt64.toNat drainStep fuel

private theorem drainFuel_zero (value : UInt64) : drainFuel 0 value = none := rfl

private theorem drainFuel_succ (fuel : Nat) (value : UInt64) :
    drainFuel (fuel + 1) value =
      if value = 0 then some (0, value) else drainFuel fuel (value - 1) := by
  unfold drainFuel
  rw [MeasuredTail.runFuel_succ]
  by_cases zero : value = 0 <;> simp [drainStep, zero]

theorem measured_drain_matches_fuel (fuel : Nat) (value : UInt64) (enough : value.toNat < fuel) :
    drainFuel fuel value = some (drainMeasured value) :=
  MeasuredTail.runFuel_agrees UInt64.toNat drainStep fuel value enough

theorem drain_fuel_succeeds_iff (fuel : Nat) (value : UInt64) :
    (drainFuel fuel value).isSome = true ↔ value.toNat < fuel := by
  induction fuel generalizing value with
  | zero => simp [drainFuel_zero]
  | succ fuel ih =>
    by_cases zero : value = 0
    · simp [drainFuel_succ, zero]
    · have step := decrement_toNat zero
      have positive : value.toNat ≠ 0 := fun same => zero (UInt64.toNat_inj.mp same)
      have bound : (value - 1).toNat < fuel ↔ value.toNat < fuel + 1 := by omega
      rw [← bound, ← ih, drainFuel_succ, ite_eq_right zero]

inductive Op where
  | add | sub | mul

def exact : Op → Int → Int → Int
  | .add => (· + ·)
  | .sub => (· - ·)
  | .mul => (· * ·)

def wrapping : Op → BitVec width → BitVec width → BitVec width
  | .add => (· + ·)
  | .sub => (· - ·)
  | .mul => (· * ·)

namespace UnsignedArithmetic

def fits (width : Nat) (value : Int) : Prop := 0 ≤ value ∧ value < (2 ^ width : Nat)

instance (width : Nat) (value : Int) : Decidable (fits width value) := by
  unfold fits
  infer_instance

def checkedResult (width : Nat) (value : Int) : Option (BitVec width) :=
  if fits width value then some (BitVec.ofInt width value) else none

def clamp (width : Nat) (value : Int) : Int :=
  min ((2 ^ width : Nat) - 1) (max 0 value)

def saturatingResult (width : Nat) (value : Int) : BitVec width :=
  BitVec.ofInt width (clamp width value)

private theorem representable (bounds : fits width value) :
    ((BitVec.ofInt width value).toNat : Int) = value := by
  rw [BitVec.toNat_ofInt, Int.emod_eq_of_lt bounds.1 bounds.2, Int.toNat_of_nonneg bounds.1]

theorem wrapping_value (op : Op) (left right : BitVec width) :
    (wrapping op left right).toNat = ((exact op left.toNat right.toNat) % (2 ^ width : Nat)).toNat := by
  have leftBits : BitVec.ofInt width left.toNat = left := by simp
  have rightBits : BitVec.ofInt width right.toNat = right := by simp
  rw [← BitVec.toNat_ofInt]
  cases op with
  | add => simp only [wrapping, exact, BitVec.ofInt_add, leftBits, rightBits]
  | sub => simp only [wrapping, exact, Int.sub_eq_add_neg, BitVec.sub_eq_add_neg, BitVec.ofInt_add,
      BitVec.ofInt_neg, leftBits, rightBits]
  | mul => simp only [wrapping, exact, BitVec.ofInt_mul, leftBits, rightBits]

theorem checked_result_value (value : Int) :
    (checkedResult width value).map (fun word => (word.toNat : Int)) =
      if fits width value then some value else none := by
  by_cases bounds : fits width value
  · simp only [checkedResult, ite_eq_left bounds, Option.map_some, representable bounds]
  · simp [checkedResult, bounds]

theorem saturating_result_value (value : Int) :
    ((saturatingResult width value).toNat : Int) = clamp width value := by
  unfold saturatingResult
  apply representable
  unfold fits clamp
  have positive : 0 < (2 ^ width : Nat) := Nat.two_pow_pos width
  exact ⟨Int.le_min.mpr ⟨by omega, Int.le_max_left _ _⟩,
    Int.lt_of_le_of_lt (Int.min_le_left _ _) (by omega)⟩

private theorem carry_clamps_sum (modulus a b : Nat) (aFits : a < modulus)
    (bFits : b < modulus) :
    (if (a + b) % modulus < a then modulus - 1 else (a + b) % modulus) =
      min (a + b) (modulus - 1) := by
  by_cases fits : a + b < modulus
  · rw [Nat.mod_eq_of_lt fits, ite_eq_right (by omega), Nat.min_eq_left (by omega)]
  · have reduced : (a + b) % modulus = a + b - modulus := by
      rw [Nat.mod_eq_sub_mod (by omega), Nat.mod_eq_of_lt (by omega)]
    rw [reduced, ite_eq_left (by omega), Nat.min_eq_right (by omega)]

/-- The standard library can detect unsigned addition overflow using a
comparison at the original width. The result is the exact sum clamped to
the largest representable value. -/
theorem add_with_carry_saturates (left right : BitVec width) :
    (if (left + right).toNat < left.toNat then 2 ^ width - 1 else (left + right).toNat) =
      min (left.toNat + right.toNat) (2 ^ width - 1) := by
  simpa only [BitVec.toNat_add] using
    carry_clamps_sum (2 ^ width) left.toNat right.toNat left.isLt right.isLt

private theorem widened_product_exact {width carrier : Nat} (left right : BitVec width)
    (wide : width + width ≤ carrier) :
    (left.setWidth carrier * right.setWidth carrier).toNat = left.toNat * right.toNat := by
  have widens : width ≤ carrier := by omega
  rw [BitVec.toNat_mul, BitVec.toNat_setWidth_of_le widens,
    BitVec.toNat_setWidth_of_le widens]
  apply Nat.mod_eq_of_lt
  have product := Nat.mul_lt_mul_of_lt_of_lt left.isLt right.isLt
  rw [← Nat.pow_add] at product
  exact Nat.lt_of_lt_of_le product (Nat.pow_le_pow_right (by decide) wide)

/-- The narrow unsigned helpers multiply in a carrier wide enough for the
exact product before testing the narrow upper bound. -/
theorem widened_product_saturates {width carrier : Nat} (left right : BitVec width)
    (wide : width + width ≤ carrier) :
    let product := (left.setWidth carrier * right.setWidth carrier).toNat
    (if 2 ^ width - 1 < product then 2 ^ width - 1 else product) =
      min (left.toNat * right.toNat) (2 ^ width - 1) := by
  dsimp only
  rw [widened_product_exact left right wide]
  split
  · rename_i above
    exact (Nat.min_eq_right (Nat.le_of_lt above)).symm
  · rename_i below
    exact (Nat.min_eq_left (Nat.le_of_not_gt below)).symm

/-- For a wide multiply, the high word is the product divided by the narrow
radix. Its nonzero branch saturates, and its zero branch keeps the low word. -/
theorem split_product_saturates (left right : BitVec width) :
    let product := left.toNat * right.toNat
    let radix := 2 ^ width
    (if product / radix ≠ 0 then radix - 1 else product % radix) =
      min product (radix - 1) := by
  dsimp only
  have positive := Nat.two_pow_pos width
  by_cases fits : left.toNat * right.toNat < 2 ^ width
  · rw [Nat.div_eq_of_lt fits, ite_eq_right (by simp), Nat.mod_eq_of_lt fits,
      Nat.min_eq_left (by omega)]
  · have divided : 1 ≤ left.toNat * right.toNat / 2 ^ width :=
      (Nat.le_div_iff_mul_le positive).mpr (by omega)
    rw [ite_eq_left (by omega), Nat.min_eq_right (by omega)]

private def limbRadix : Nat := 2 ^ 32
private def wordRadix : Nat := 2 ^ 64

private theorem productByLimbs (a b : Nat) :
    a * b = (a % limbRadix) * (b % limbRadix) +
      limbRadix * ((a % limbRadix) * (b / limbRadix)) +
      limbRadix * ((a / limbRadix) * (b % limbRadix)) +
      limbRadix * limbRadix * ((a / limbRadix) * (b / limbRadix)) := by
  calc
    a * b = (a % limbRadix + limbRadix * (a / limbRadix)) * (b % limbRadix + limbRadix * (b / limbRadix)) := by
      rw [Nat.mod_add_div, Nat.mod_add_div]
    _ = _ := by
      simp only [Nat.add_mul, Nat.mul_add]
      ac_rfl

private theorem carryHighWord (p00 p01 p10 p11 : Nat) :
    let mid := p00 / limbRadix + p01 % limbRadix + p10 % limbRadix
    let hi := p11 + p01 / limbRadix + p10 / limbRadix + mid / limbRadix
    (p00 + limbRadix * p01 + limbRadix * p10 + limbRadix * limbRadix * p11) / wordRadix = hi := by
  dsimp only
  unfold limbRadix wordRadix
  omega

private theorem wideProduct_high (a b : Nat) :
    let a0 := a % limbRadix
    let a1 := a / limbRadix
    let b0 := b % limbRadix
    let b1 := b / limbRadix
    let p00 := a0 * b0
    let p01 := a0 * b1
    let p10 := a1 * b0
    let p11 := a1 * b1
    let mid := p00 / limbRadix + p01 % limbRadix + p10 % limbRadix
    (a * b) / wordRadix = p11 + p01 / limbRadix + p10 / limbRadix + mid / limbRadix := by
  dsimp only
  calc
    (a * b) / wordRadix = _ := congrArg (· / wordRadix) (productByLimbs a b)
    _ = _ := carryHighWord _ _ _ _

private def limbMask : UInt64 := 4294967295
private def limbShift : UInt64 := 32
private def lowLimb (x : UInt64) : UInt64 := x &&& limbMask
private def highLimb (x : UInt64) : UInt64 := x >>> limbShift

private def highWord (a b : UInt64) : UInt64 :=
  let p00 := lowLimb a * lowLimb b
  let p01 := lowLimb a * highLimb b
  let p10 := highLimb a * lowLimb b
  let p11 := highLimb a * highLimb b
  let mid := highLimb p00 + lowLimb p01 + lowLimb p10
  p11 + highLimb p01 + highLimb p10 + highLimb mid

private theorem lowLimb_nat (x : UInt64) : (lowLimb x).toNat = x.toNat % limbRadix := by
  rw [lowLimb, UInt64.toNat_and]
  exact Nat.and_two_pow_sub_one_eq_mod x.toNat 32

private theorem highLimb_nat (x : UInt64) : (highLimb x).toNat = x.toNat / limbRadix := by
  rw [highLimb, UInt64.toNat_shiftRight, Nat.shiftRight_eq_div_pow]
  rfl

private theorem lowLimb_small (x : UInt64) : (lowLimb x).toNat < limbRadix := by
  rw [lowLimb_nat]
  exact Nat.mod_lt _ (by decide)

private theorem highLimb_small (x : UInt64) : (highLimb x).toNat < limbRadix := by
  rw [highLimb_nat]
  have fits := x.toNat_lt
  unfold limbRadix at *
  omega

private theorem limb_product (x y : UInt64) (hx : x.toNat < limbRadix) (hy : y.toNat < limbRadix) :
    (x * y).toNat = x.toNat * y.toNat := by
  have product : x.toNat * y.toNat < limbRadix * limbRadix := Nat.mul_lt_mul_of_lt_of_lt hx hy
  rw [UInt64.toNat_mul]
  exact Nat.mod_eq_of_lt product

private theorem highWord_nat (a b : UInt64) : (highWord a b).toNat = a.toNat * b.toNat / wordRadix := by
  let p00 := lowLimb a * lowLimb b
  let p01 := lowLimb a * highLimb b
  let p10 := highLimb a * lowLimb b
  let p11 := highLimb a * highLimb b
  let mid := highLimb p00 + lowLimb p01 + lowLimb p10
  have p00_nat := limb_product (lowLimb a) (lowLimb b) (lowLimb_small a) (lowLimb_small b)
  have p01_nat := limb_product (lowLimb a) (highLimb b) (lowLimb_small a) (highLimb_small b)
  have p10_nat := limb_product (highLimb a) (lowLimb b) (highLimb_small a) (lowLimb_small b)
  have p11_nat := limb_product (highLimb a) (highLimb b) (highLimb_small a) (highLimb_small b)
  have mid_nat : mid.toNat = p00.toNat / limbRadix + p01.toNat % limbRadix + p10.toNat % limbRadix := by
    have a0 := highLimb_small p00
    have a1 := lowLimb_small p01
    have a2 := lowLimb_small p10
    simp only [mid, UInt64.toNat_add, highLimb_nat, lowLimb_nat, Nat.mod_add_mod]
    rw [highLimb_nat] at a0
    rw [lowLimb_nat] at a1 a2
    apply Nat.mod_eq_of_lt
    unfold limbRadix at *
    omega
  have fitsProduct := Nat.mul_lt_mul_of_lt_of_lt a.toNat_lt b.toNat_lt
  have highFits : a.toNat * b.toNat / wordRadix < wordRadix := by
    apply (Nat.div_lt_iff_lt_mul (show 0 < wordRadix by decide)).mpr
    exact fitsProduct
  change (p11 + highLimb p01 + highLimb p10 + highLimb mid).toNat = _
  simp only [UInt64.toNat_add, highLimb_nat, Nat.mod_add_mod]
  rw [mid_nat]
  change (p11.toNat + p01.toNat / limbRadix + p10.toNat / limbRadix +
    (p00.toNat / limbRadix + p01.toNat % limbRadix + p10.toNat % limbRadix) / limbRadix) % wordRadix = _
  simp only [p00, p01, p10, p11, p00_nat, p01_nat, p10_nat, p11_nat, lowLimb_nat, highLimb_nat]
  rw [← wideProduct_high a.toNat b.toNat, Nat.mod_eq_of_lt highFits]


/-- The word algorithm used by `mul_wide`, with 32-bit partial products. -/
def wideMultiply64 (a b : UInt64) : UInt64 × UInt64 :=
  (a * b, highWord a b)

theorem wideMultiply64_words (a b : UInt64) :
    let (low, high) := wideMultiply64 a b
    low.toNat = (a.toNat * b.toNat) % 2 ^ 64 ∧
    high.toNat = (a.toNat * b.toNat) / 2 ^ 64 :=
  ⟨UInt64.toNat_mul a b, highWord_nat a b⟩

/-- The standard library clamps just when the high product word is nonzero. -/
def saturatingProduct64 (a b : UInt64) : UInt64 :=
  let (low, high) := wideMultiply64 a b
  if high ≠ 0 then UInt64.ofNat (2 ^ 64 - 1) else low

theorem saturatingProduct64_value (a b : UInt64) :
    (saturatingProduct64 a b).toNat = min (a.toNat * b.toNat) (2 ^ 64 - 1) := by
  have split := split_product_saturates a.toBitVec b.toBitVec
  have highZero : highWord a b = 0 ↔ a.toNat * b.toNat / 2 ^ 64 = 0 := by
    rw [← UInt64.toNat_inj, highWord_nat]
    rfl
  change (if highWord a b ≠ 0 then UInt64.ofNat (2 ^ 64 - 1) else a * b).toNat = _
  by_cases above : highWord a b = 0
  · have below : ¬ (a.toNat * b.toNat / 2 ^ 64 ≠ 0) := fun nonzero => nonzero (highZero.mp above)
    rw [ite_eq_right (fun nonzero => nonzero above), UInt64.toNat_mul]
    simpa only [UInt64.toNat_toBitVec, ite_eq_right below] using split
  · rw [ite_eq_left above, UInt64.toNat_ofNat_of_lt' (by decide)]
    simpa only [UInt64.toNat_toBitVec, ite_eq_left (fun eq => above (highZero.mpr eq))] using split

theorem arithmetic_value (op : Op) (left right : BitVec width) :
    let value := exact op left.toNat right.toNat
    (wrapping op left right).toNat = (value % (2 ^ width : Nat)).toNat ∧
    (checkedResult width value).map (fun word => (word.toNat : Int)) =
      (if fits width value then some value else none) ∧
    ((saturatingResult width value).toNat : Int) = clamp width value :=
  ⟨wrapping_value op left right, checked_result_value _, saturating_result_value _⟩

/-- Unsigned quotient comparisons can use an exact, unbounded cutoff. -/
theorem unsigned_division_cutoffs (word divisor : BitVec width) (bound : Nat)
    (positive : 0 < divisor.toNat) :
    ((word / divisor).toNat < bound ↔ word.toNat < bound * divisor.toNat) ∧
    ((word / divisor).toNat ≤ bound ↔ word.toNat < (bound + 1) * divisor.toNat) := by
  rw [BitVec.toNat_udiv]
  exact ⟨Nat.div_lt_iff_lt_mul positive,
    (Nat.le_iff_lt_add_one).trans (Nat.div_lt_iff_lt_mul positive)⟩

end UnsignedArithmetic


namespace SignedArithmetic

/-- The sign masks used by the signed saturation helpers test overflow
of the exact sum or difference at the result's width. -/
theorem add_overflow_mask (left right : BitVec width) :
    (((left ^^^ (left + right)) &&& (right ^^^ (left + right))).msb) =
      BitVec.saddOverflow left right := by
  simp only [BitVec.msb_and, BitVec.msb_xor, BitVec.saddOverflow_eq]
  cases left.msb <;> cases right.msb <;> cases (left + right).msb <;> rfl

theorem sub_overflow_mask (left right : BitVec width) :
    (((left ^^^ right) &&& (left ^^^ (left - right))).msb) =
      BitVec.ssubOverflow left right := by
  simp only [BitVec.msb_and, BitVec.msb_xor, BitVec.ssubOverflow_eq]
  cases left.msb <;> cases right.msb <;> cases (left - right).msb <;> rfl

def minimum (width : Nat) : Int := -(2 ^ (width - 1))
def maximum (width : Nat) : Int := 2 ^ (width - 1) - 1

def fits (width : Nat) (value : Int) : Prop :=
  minimum width ≤ value ∧ value ≤ maximum width

instance (width : Nat) (value : Int) : Decidable (fits width value) := by
  unfold fits
  infer_instance

def checkedResult (width : Nat) (value : Int) : Option (BitVec width) :=
  if fits width value then some (BitVec.ofInt width value) else none

def clamp (width : Nat) (value : Int) : Int :=
  min (maximum width) (max (minimum width) value)

def saturatingResult (width : Nat) (value : Int) : BitVec width :=
  BitVec.ofInt width (clamp width value)

private theorem representable (positive : 0 < width) (bounds : fits width value) :
    (BitVec.ofInt width value).toInt = value := by
  unfold fits minimum maximum at bounds
  exact BitVec.toInt_ofInt_eq_self positive bounds.1 (by omega)

theorem checked_result_value (positive : 0 < width) (value : Int) :
    (checkedResult width value).map BitVec.toInt =
      if fits width value then some value else none := by
  by_cases bounds : fits width value
  · simp [checkedResult, bounds, representable positive bounds]
  · simp [checkedResult, bounds]

theorem saturating_result_value (positive : 0 < width) (value : Int) :
    (saturatingResult width value).toInt = clamp width value := by
  unfold saturatingResult clamp
  apply representable positive
  have ordered : minimum width ≤ maximum width := by
    unfold minimum maximum
    have powPositive : 0 < (2 : Int) ^ (width - 1) := Int.pow_pos (by decide)
    omega
  exact ⟨Int.le_min.mpr ⟨ordered, Int.le_max_left _ _⟩, Int.min_le_left _ _⟩

/-- The signed product fits whenever both operands are extended to at least
twice their input width. This includes the widened products before clamping
in the narrow signed saturating multipliers. -/
theorem widened_signed_product (a b : BitVec width) (positive : 0 < width)
    (wideEnough : 2 * width ≤ wide) :
    (a.signExtend wide * b.signExtend wide).toInt = a.toInt * b.toInt := by
  have widening : width ≤ wide := by omega
  have bound : (2 : Int) ^ (width * 2 - 2) < (2 : Int) ^ (wide - 1) := by
    exact_mod_cast (Nat.pow_lt_pow_right (by decide : 1 < (2 : Nat))
      (by omega : width * 2 - 2 < wide - 1))
  have lower := BitVec.le_toInt_mul_toInt (x := a) (y := b)
  have upper := BitVec.toInt_mul_toInt_le (x := a) (y := b)
  rw [BitVec.toInt_mul, BitVec.toInt_signExtend_of_le widening,
    BitVec.toInt_signExtend_of_le widening]
  simpa only [BitVec.toInt_ofInt] using
    (BitVec.toInt_ofInt_eq_self (w := wide) (by omega) (by omega) (by omega) :
      (BitVec.ofInt wide (a.toInt * b.toInt)).toInt = a.toInt * b.toInt)

/-- The verifier can multiply at twice the original width and extend the
product's sign wires instead of building the full widened multiplier. -/
theorem widened_signed_product_bits (a b : BitVec width) (positive : 0 < width)
    (wideEnough : 2 * width ≤ wide) :
    (a.signExtend wide * b.signExtend wide) =
      (a.signExtend (2 * width) * b.signExtend (2 * width)).signExtend wide := by
  apply BitVec.eq_of_toInt_eq
  rw [widened_signed_product a b positive wideEnough,
    BitVec.toInt_signExtend_of_le wideEnough,
    widened_signed_product a b positive (Nat.le_refl _)]

private def signedCorrectionRadix : Int := 2 ^ 32

/-- A zero-extended product needs one high-word correction for each
negative operand. The term involving both signs wraps to zero. -/
theorem signed_product_corrections (a b : BitVec 32) :
    a.signExtend 64 * b.signExtend 64 =
      BitVec.ofInt 64
        ((a.toNat : Int) * (b.toNat : Int) -
          (if b.msb then a.toNat else 0 : Int) * signedCorrectionRadix -
          (if a.msb then b.toNat else 0 : Int) * signedCorrectionRadix) := by
  rw [BitVec.signExtend, BitVec.signExtend, ← BitVec.ofInt_mul]
  rw [BitVec.toInt_eq_msb_cond, BitVec.toInt_eq_msb_cond]
  cases ha : a.msb <;> cases hb : b.msb <;>
    simp only [Bool.false_eq_true, ite_false, ite_true, Int.zero_mul, Int.sub_zero]
  · congr 1
    rw [Int.mul_sub]
    rfl
  · congr 1
    change ((a.toNat : Int) - signedCorrectionRadix) * (b.toNat : Int) = _
    rw [Int.sub_mul, Int.mul_comm signedCorrectionRadix]
  · have expand :
        ((a.toNat : Int) - signedCorrectionRadix) * ((b.toNat : Int) - signedCorrectionRadix) =
          (a.toNat : Int) * (b.toNat : Int) -
            (a.toNat : Int) * signedCorrectionRadix - (b.toNat : Int) * signedCorrectionRadix + signedCorrectionRadix * signedCorrectionRadix := by
      rw [Int.sub_mul, Int.mul_sub, Int.mul_sub, Int.mul_comm signedCorrectionRadix (b.toNat : Int)]
      omega
    change BitVec.ofInt 64 (((a.toNat : Int) - signedCorrectionRadix) * ((b.toNat : Int) - signedCorrectionRadix)) = _
    rw [expand, BitVec.ofInt_add]
    have wrapped : BitVec.ofInt 64 (signedCorrectionRadix * signedCorrectionRadix) = 0 := by decide
    rw [wrapped]
    exact BitVec.add_zero _

/-- Applying both corrections to the high word leaves the low word intact. -/
theorem signed_product_high_word (x a b : Int) :
    ((x / signedCorrectionRadix - a - b) % signedCorrectionRadix) * signedCorrectionRadix + x % signedCorrectionRadix =
      (x - a * signedCorrectionRadix - b * signedCorrectionRadix) % (signedCorrectionRadix * signedCorrectionRadix) := by
  unfold signedCorrectionRadix
  omega

/-- The signed helpers clamp the exact product before converting it back
to the input width. -/
theorem widened_signed_product_saturates (a b : BitVec width) (positive : 0 < width)
    (wideEnough : 2 * width ≤ wide) :
    (saturatingResult width (a.signExtend wide * b.signExtend wide).toInt).toInt =
      clamp width (a.toInt * b.toInt) := by
  rw [widened_signed_product a b positive wideEnough]
  exact saturating_result_value positive _

/-- The CFG register stores all the bits of the signed result. Decoding at
the declared width recovers the exact bounded integer used by the emitter. -/
theorem place_ir_saturation (width : WordWidth) (op : ArithOp) (a b : UInt64) :
    let result := width.apply (.saturateSigned op) a b
    let exact := op.eval (BitVec.ofNat width.bits a.toNat).toInt
      (BitVec.ofNat width.bits b.toNat).toInt
    (BitVec.ofNat width.bits result.toNat).toInt = clamp width.bits exact := by
  intro result exact
  have positive : 0 < width.bits := by cases width <;> decide
  have bound : 2 ^ width.bits ≤ 2 ^ 64 := by cases width <;> decide
  have fitsRaw : (saturatingResult width.bits exact).toNat < 2 ^ 64 :=
    Nat.lt_of_lt_of_le (saturatingResult width.bits exact).isLt bound
  change (BitVec.ofNat width.bits ((saturatingResult width.bits exact).toNat % 2 ^ 64)).toInt = _
  rw [Nat.mod_eq_of_lt fitsRaw, BitVec.ofNat_toNat, BitVec.setWidth_eq]
  exact saturating_result_value positive exact

/-- The signed PlaceIR multiplication result agrees with extending the input
words, multiplying, and clamping before narrowing back to the source width. -/
theorem place_ir_widened_product (width : WordWidth) (a b : UInt64)
    (wideEnough : 2 * width.bits ≤ wide) :
    let left := BitVec.ofNat width.bits a.toNat
    let right := BitVec.ofNat width.bits b.toNat
    let widened := left.signExtend wide * right.signExtend wide
    (BitVec.ofNat width.bits (width.apply (.saturateSigned .mul) a b).toNat).toInt =
      (saturatingResult width.bits widened.toInt).toInt := by
  have positive : 0 < width.bits := by cases width <;> decide
  exact (place_ir_saturation width .mul a b).trans
    (widened_signed_product_saturates _ _ positive wideEnough).symm

private theorem select_clamp (half total first wrapped : Int) (positive : 0 < half)
    (belowSign : total < -half → first < 0) (aboveSign : half ≤ total → ¬first < 0)
    (fitsValue : -half ≤ total → total < half → wrapped = total) :
    (if decide (half ≤ total ∨ total < -half) then if first < 0 then -half else half - 1 else wrapped) =
      min (half - 1) (max (-half) total) := by
  by_cases below : total < -half
  · simp [below, belowSign below, Int.max_eq_left (by omega : total ≤ -half),
      Int.min_eq_right (by omega : -half ≤ half - 1)]
  · by_cases above : half ≤ total
    · simp [above, aboveSign above, Int.max_eq_right (by omega : -half ≤ total),
        Int.min_eq_left (by omega : half - 1 ≤ total)]
    · simp [below, above, fitsValue (by omega) (by omega),
        Int.max_eq_right (by omega : -half ≤ total), Int.min_eq_right (by omega : total ≤ half - 1)]

private theorem signed_modulus_eq (width : Nat) : ((2 ^ (width + 1) : Nat) : Int) = 2 * (2 : Int) ^ width := by
  simp [Nat.pow_succ, Int.mul_comm]

/-- Subtracting a nonnegative signed word either fits or crosses the lower
bound once. The resulting cases use the same bounds as the word verifier. -/
theorem wrapping_sub_nonnegative (left right : BitVec (width + 1)) (nonnegative : 0 ≤ right.toInt) :
    let difference := left.toInt - right.toInt
    (left - right).toInt =
      if -(2 : Int) ^ width ≤ difference then difference
      else difference + (2 ^ (width + 1) : Nat) := by
  dsimp only
  have leftLow : -(2 : Int) ^ width ≤ left.toInt := by simpa using BitVec.le_toInt left
  have leftHigh : left.toInt < (2 : Int) ^ width := by simpa using BitVec.toInt_lt (x := left)
  have rightHigh : right.toInt < (2 : Int) ^ width := by simpa using BitVec.toInt_lt (x := right)
  rw [BitVec.toInt_sub]
  by_cases fits : -(2 : Int) ^ width ≤ left.toInt - right.toInt
  · rw [ite_eq_left fits]
    apply Int.bmod_eq_of_le_mul_two <;> rw [signed_modulus_eq] <;> omega
  · rw [ite_eq_right fits, ← Int.add_bmod_right]
    apply Int.bmod_eq_of_le_mul_two <;> rw [signed_modulus_eq] <;> omega

theorem saturating_add_value (left right : BitVec (width + 1)) :
    let half : Int := 2 ^ width
    let sum := left + right
    (if (((left ^^^ sum) &&& (right ^^^ sum)).msb) then
      if left.toInt < 0 then -half else half - 1
    else sum.toInt) = min (half - 1) (max (-half) (left.toInt + right.toInt)) := by
  dsimp only
  have upper : right.toInt < (2 : Int) ^ width := by simpa using BitVec.toInt_lt (x := right)
  have lower : -(2 : Int) ^ width ≤ right.toInt := by simpa using BitVec.le_toInt right
  rw [add_overflow_mask]
  simp only [BitVec.saddOverflow, Nat.add_sub_cancel, ← Bool.decide_or]
  apply select_clamp _ _ _ _ (Int.pow_pos (by decide)) (by omega) (by omega)
  intro lowerBound upperBound
  rw [BitVec.toInt_add]
  apply Int.bmod_eq_of_le_mul_two <;> rw [signed_modulus_eq] <;> omega

theorem saturating_sub_value (left right : BitVec (width + 1)) :
    let half : Int := 2 ^ width
    let difference := left - right
    (if (((left ^^^ right) &&& (left ^^^ difference)).msb) then
      if left.toInt < 0 then -half else half - 1
    else difference.toInt) = min (half - 1) (max (-half) (left.toInt - right.toInt)) := by
  dsimp only
  have upper : right.toInt < (2 : Int) ^ width := by simpa using BitVec.toInt_lt (x := right)
  have lower : -(2 : Int) ^ width ≤ right.toInt := by simpa using BitVec.le_toInt right
  rw [sub_overflow_mask]
  simp only [BitVec.ssubOverflow, Nat.add_sub_cancel, ← Bool.decide_or]
  apply select_clamp _ _ _ _ (Int.pow_pos (by decide)) (by omega) (by omega)
  intro lowerBound upperBound
  rw [BitVec.toInt_sub]
  apply Int.bmod_eq_of_le_mul_two <;> rw [signed_modulus_eq] <;> omega

/-- Checked and saturating conversion of an exact integer result and the
machine-width wrapping operation agree with their signed integer semantics. -/
theorem arithmetic_value (positive : 0 < width) (op : Op) (left right : BitVec width) :
    let value := exact op left.toInt right.toInt
    (wrapping op left right).toInt = value.bmod (2 ^ width) ∧
    (checkedResult width value).map BitVec.toInt =
      (if fits width value then some value else none) ∧
    (saturatingResult width value).toInt = clamp width value := by
  refine ⟨?_, checked_result_value positive _, saturating_result_value positive _⟩
  cases op
  · exact BitVec.toInt_add left right
  · exact BitVec.toInt_sub
  · exact BitVec.toInt_mul left right

/-- The width-64 specialization is the bound emitted by the extractor's
`inI64` prelude helper on an unbounded Lean integer. -/
theorem fits_i64 (value : Int) :
    decide (fits 64 value) = decide (-9223372036854775808 ≤ value ∧ value ≤ 9223372036854775807) :=
  rfl

end SignedArithmetic

namespace ShiftArithmetic

inductive Direction where
  | left | rightUnsigned | rightSigned

def shift (direction : Direction) (value : BitVec width) (count : Nat) : BitVec width :=
  match direction with
  | .left => value <<< count
  | .rightUnsigned => value >>> count
  | .rightSigned => value.sshiftRight count

def checked (direction : Direction) (value : BitVec width) (count : Int) :
    Option (BitVec width) :=
  if 0 ≤ count ∧ count < (width : Int) then
    some (shift direction value count.toNat)
  else none

def wrapping (direction : Direction) (value : BitVec width) (count : Int) : BitVec width :=
  shift direction value (count % (width : Int)).toNat

theorem checked_failure_iff (direction : Direction) (value : BitVec width) (count : Int) :
    checked direction value count = none ↔ count < 0 ∨ (width : Int) ≤ count := by
  by_cases admissible : 0 ≤ count ∧ count < (width : Int)
  · simp only [checked, ite_eq_left admissible, reduceCtorEq, false_iff]
    omega
  · simp only [checked, ite_eq_right admissible, true_iff]
    omega

theorem checked_agrees_with_wrapping (direction : Direction) (value : BitVec width)
    {count : Int} (lower : 0 ≤ count) (upper : count < (width : Int)) :
    checked direction value count = some (wrapping direction value count) := by
  simp only [checked, wrapping, ite_eq_left (And.intro lower upper), Int.emod_eq_of_lt lower upper]

/-- If a count is first encoded as a word, its wrapping shift amount is
unchanged whenever the word modulus is a multiple of the shift width. -/
theorem encoded_wrapping_count (count : Int) {width modulus : Int}
    (divides : width ∣ modulus) : (count % modulus) % width = count % width :=
  Int.emod_emod_of_dvd count divides

/-- A checked count must retain its original sign and range. Sending the
first inadmissible positive count to a wrapping shift would return a value. -/
theorem checked_and_wrapping_at_width (direction : Direction) (value : BitVec (width + 1)) :
    checked direction value (width + 1 : Nat) = none ∧
      wrapping direction value (width + 1 : Nat) = value := by
  constructor
  · exact (checked_failure_iff direction value _).mpr (Or.inr (Int.le_refl _))
  · simp only [wrapping, Int.emod_self, Int.toNat_zero]
    cases direction <;> simp [shift]

private def count64 (count : Int) : UInt64 := UInt64.ofNat (count % 64).toNat

private theorem count64_bound (count : Int) : (count % 64).toNat < 64 := by
  have below := Int.emod_lt_of_pos count (show (0 : Int) < 64 by decide)
  have above := Int.emod_nonneg count (show (64 : Int) ≠ 0 by decide)
  omega

private theorem count64_nat (count : Int) : (count64 count).toNat = (count % 64).toNat :=
  UInt64.toNat_ofNat_of_lt' (Nat.lt_trans (count64_bound count) (by decide))

private theorem unsigned_count64 (count : Int) : UInt64.ofInt (count % 64) = count64 count := by
  unfold UInt64.ofInt count64
  have nonneg := Int.emod_nonneg count (show (64 : Int) ≠ 0 by decide)
  have fits := Int.lt_trans (Int.emod_lt_of_pos count (show (0 : Int) < 64 by decide))
    (show (64 : Int) < 2 ^ 64 by decide)
  rw [Int.emod_eq_of_lt nonneg fits]

private theorem signed_count64 (count : Int) :
    Int64.ofInt (count % 64) = ⟨count64 count⟩ := by
  apply Int64.toBitVec_inj.mp
  apply BitVec.eq_of_toNat_eq
  change (BitVec.ofInt 64 (count % 64)).toNat = (count64 count).toNat
  rw [BitVec.toNat_ofInt, count64_nat]
  have nonneg := Int.emod_nonneg count (show (64 : Int) ≠ 0 by decide)
  have fits := Int.lt_trans (Int.emod_lt_of_pos count (show (0 : Int) < 64 by decide))
    (show (64 : Int) < (↑(2 ^ 64 : Nat) : Int) by decide)
  rw [Int.emod_eq_of_lt nonneg fits]

private theorem count64_bits (count : Int) :
    ((count64 count) % 64).toBitVec.toNat = (count % 64).toNat := by
  rw [UInt64.toNat_toBitVec, UInt64.toNat_mod, count64_nat]
  exact Nat.mod_eq_of_lt (count64_bound count)

/-- The Lean word operations accept a count at the value's width. Normalize
the original integer first so this representation also handles mixed widths. -/
theorem unsigned_right_emission (value : UInt64) (count : Int) :
    (value >>> UInt64.ofInt (count % 64)).toBitVec = wrapping .rightUnsigned value.toBitVec count := by
  rw [unsigned_count64]
  change value.toBitVec >>> ((count64 count) % 64).toBitVec = _
  rw [BitVec.ushiftRight_eq', count64_bits]
  rfl

theorem unsigned_left_emission (value : UInt64) (count : Int) :
    (value <<< UInt64.ofInt (count % 64)).toBitVec = wrapping .left value.toBitVec count := by
  rw [unsigned_count64]
  change value.toBitVec <<< ((count64 count) % 64).toBitVec = _
  rw [BitVec.shiftLeft_eq', count64_bits]
  rfl

private theorem signed_count64_bits (count : Int) :
    ((count64 count).toBitVec.smod (64 : BitVec 64)).toNat = (count % 64).toNat := by
  have msb : (count64 count).toBitVec.msb = false := by
    rw [BitVec.msb_eq_decide, UInt64.toNat_toBitVec, count64_nat]
    exact decide_eq_false (Nat.not_le.mpr (Nat.lt_trans (count64_bound count) (by decide)))
  rw [BitVec.toNat_smod, msb, show (64 : BitVec 64).msb = false from rfl]
  change ((count64 count).toBitVec % (64 : BitVec 64)).toNat = _
  rw [BitVec.toNat_umod, UInt64.toNat_toBitVec, count64_nat]
  exact Nat.mod_eq_of_lt (count64_bound count)

theorem signed_right_emission (value : Int64) (count : Int) :
    (value >>> Int64.ofInt (count % 64)).toBitVec =
      wrapping .rightSigned value.toBitVec count := by
  rw [signed_count64]
  change value.toBitVec.sshiftRight' ((count64 count).toBitVec.smod (64 : BitVec 64)) = _
  rw [BitVec.sshiftRight_eq', signed_count64_bits]
  rfl

theorem signed_left_emission (value : Int64) (count : Int) :
    (value <<< Int64.ofInt (count % 64)).toBitVec =
      wrapping .left value.toBitVec count := by
  rw [signed_count64]
  change value.toBitVec <<< ((count64 count).toBitVec.smod (64 : BitVec 64)) = _
  rw [BitVec.shiftLeft_eq', signed_count64_bits]
  rfl

/-- The emitted mixed-width guard checks the original unsigned count before
encoding it at the width of the shifted value. -/
theorem checked_unsigned_left_emission (value : UInt16) (count : UInt64) :
    (if (count.toNat : Int) < 16 then
      some ((value <<< UInt16.ofInt ((count.toNat : Int) % 16)).toBitVec)
    else none) = checked .left value.toBitVec count.toNat := by
  have lower : (0 : Int) ≤ (count.toNat : Int) := Int.natCast_nonneg _
  by_cases upper : (count.toNat : Int) < 16
  · have admissible : 0 ≤ (count.toNat : Int) ∧ (count.toNat : Int) < ((16 : Nat) : Int) :=
      ⟨lower, upper⟩
    simp only [ite_eq_left upper, checked, ite_eq_left admissible,
      Int.emod_eq_of_lt lower upper, Int.toNat_natCast, Option.some.injEq]
    have below : count.toNat < 16 := by omega
    have fits : count.toNat < UInt16.size := Nat.lt_trans below (by decide)
    have encoded : UInt16.ofInt (count.toNat : Int) = UInt16.ofNat count.toNat := by
      unfold UInt16.ofInt
      rw [Int.emod_eq_of_lt lower (show (count.toNat : Int) < 2 ^ 16 by
        exact_mod_cast fits),
        Int.toNat_natCast]
    rw [encoded]
    change value.toBitVec <<< ((UInt16.ofNat count.toNat) % 16).toBitVec =
      shift .left value.toBitVec count.toNat
    rw [BitVec.shiftLeft_eq', UInt16.toNat_toBitVec, UInt16.toNat_mod,
      UInt16.toNat_ofNat_of_lt' fits]
    change value.toBitVec <<< (count.toNat % 16) = shift .left value.toBitVec count.toNat
    rw [Nat.mod_eq_of_lt below]
    rfl
  · simp [checked, upper]

/-- The signed guard rejects a negative count before the emitted normalization
can turn it into an admissible shift amount. -/
theorem checked_signed_right_emission (value : Int64) (count : Int8) :
    (if 0 ≤ count.toInt ∧ count.toInt < 64 then
      some ((value >>> Int64.ofInt (count.toInt % 64)).toBitVec)
    else none) = checked .rightSigned value.toBitVec count.toInt := by
  by_cases admissible : 0 ≤ count.toInt ∧ count.toInt < 64
  · rw [ite_eq_left admissible, signed_right_emission,
      checked_agrees_with_wrapping .rightSigned value.toBitVec admissible.1 admissible.2]
  · simp [checked, admissible]

end ShiftArithmetic

end Vesper.ExtractorSoundness

#print axioms Vesper.ExtractorSoundness.instruction_correspondence
#print axioms Vesper.ExtractorSoundness.emitted_call_preserves_other
#print axioms Vesper.ExtractorSoundness.block_correspondence
#print axioms Vesper.ExtractorSoundness.source_block_failure_iff
#print axioms Vesper.ExtractorSoundness.returned_values_iff
#print axioms Vesper.ExtractorSoundness.return_failure_iff
#print axioms Vesper.ExtractorSoundness.Scalar.checked_agrees
#print axioms Vesper.ExtractorSoundness.Scalar.arithmetic_agrees
#print axioms Vesper.ExtractorSoundness.cfg_correspondence
#print axioms Vesper.ExtractorSoundness.invocation_iff
#print axioms Vesper.ExtractorSoundness.invocation_correspondence
#print axioms Vesper.ExtractorSoundness.replace_return_tuple
#print axioms Vesper.ExtractorSoundness.MeasuredCalls.runFuel_agrees
#print axioms Vesper.ExtractorSoundness.MeasuredCalls.runFuel_result_unique
#print axioms Vesper.ExtractorSoundness.MeasuredCalls.returns_iff
#print axioms Vesper.ExtractorSoundness.MeasuredTail.runFuel_agrees
#print axioms Vesper.ExtractorSoundness.MeasuredTail.runFuel_returns_iff
#print axioms Vesper.ExtractorSoundness.MeasuredTail.runFuel_result_unique
#print axioms Vesper.ExtractorSoundness.measured_drain_matches_fuel
#print axioms Vesper.ExtractorSoundness.drain_fuel_succeeds_iff
#print axioms Vesper.ExtractorSoundness.UnsignedArithmetic.add_with_carry_saturates
#print axioms Vesper.ExtractorSoundness.UnsignedArithmetic.widened_product_saturates
#print axioms Vesper.ExtractorSoundness.UnsignedArithmetic.split_product_saturates
#print axioms Vesper.ExtractorSoundness.SignedArithmetic.widened_signed_product_saturates
#print axioms Vesper.ExtractorSoundness.SignedArithmetic.widened_signed_product_bits
#print axioms Vesper.ExtractorSoundness.SignedArithmetic.signed_product_corrections
#print axioms Vesper.ExtractorSoundness.SignedArithmetic.signed_product_high_word
#print axioms Vesper.ExtractorSoundness.SignedArithmetic.place_ir_widened_product
#print axioms Vesper.ExtractorSoundness.UnsignedArithmetic.arithmetic_value
#print axioms Vesper.ExtractorSoundness.SignedArithmetic.add_overflow_mask
#print axioms Vesper.ExtractorSoundness.SignedArithmetic.sub_overflow_mask
#print axioms Vesper.ExtractorSoundness.SignedArithmetic.fits_i64
#print axioms Vesper.ExtractorSoundness.SignedArithmetic.arithmetic_value

#print axioms Vesper.ExtractorSoundness.SignedArithmetic.saturating_add_value
#print axioms Vesper.ExtractorSoundness.SignedArithmetic.saturating_sub_value
