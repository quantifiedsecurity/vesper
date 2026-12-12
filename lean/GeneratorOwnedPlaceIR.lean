import Lean
import GeneratorIntake

/- A bounded big-step interpreter for admitted sequential PlaceIR CFGs.
   Fuel bounds recursive calls and jumps. Exhaustion gives no observation.
   A sink read removes the local. Inout calls write their final formal
   parameters back to the original places before the next instruction. -/
namespace Vesper.Generator.OwnedIR
open Lean

inductive Value where
  | word (n : UInt64)
  | unit
  | data (tag : String) (fields : List (String × Value))
  | pair (first second : Value)

abbrev Locals := List (String × Value)
abbrev Regs := List (Nat × Value)
abbrev Place := String × List String

inductive Pat where
  | bind (name : String)
  | data (tag : String) (fields : List (String × Pat))
  | pair (first second : Pat)

inductive Access where
  | sink
  | inArg
  | inoutArg
  deriving BEq, ToExpr

structure Arg where
  access : Access
  value : Nat
  place : Option Place
  deriving ToExpr

inductive ArithOp where
  | add | sub | mul
  deriving ToExpr

def ArithOp.eval [Add α] [Sub α] [Mul α] : ArithOp → α → α → α
  | .add, a, b => a + b
  | .sub, a, b => a - b
  | .mul, a, b => a * b

inductive WordOp where
  | wrap (operator : ArithOp)
  | saturate (operator : ArithOp)
  | saturateSigned (operator : ArithOp)
  | bitAnd
  deriving ToExpr

inductive WordWidth where
  | bits8 | bits16 | bits32 | bits64
  deriving ToExpr

def WordWidth.bits : WordWidth → Nat
  | .bits8 => 8
  | .bits16 => 16
  | .bits32 => 32
  | .bits64 => 64

def WordWidth.signedCast (source target : WordWidth) (value : UInt64) : UInt64 :=
  UInt64.ofNat ((BitVec.ofNat source.bits value.toNat).signExtend target.bits).toNat

def WordWidth.less (width : WordWidth) (signed : Bool) (left right : UInt64) : Bool :=
  let a := BitVec.ofNat width.bits left.toNat
  let b := BitVec.ofNat width.bits right.toNat
  if signed then decide (a.toInt < b.toInt) else decide (a.toNat < b.toNat)

private def WordWidth.wrap (width : WordWidth) (op : ArithOp) (a b : UInt64) : UInt64 :=
  match width with
  | .bits8 => (op.eval a.toUInt8 b.toUInt8).toUInt64
  | .bits16 => (op.eval a.toUInt16 b.toUInt16).toUInt64
  | .bits32 => (op.eval a.toUInt32 b.toUInt32).toUInt64
  | .bits64 => op.eval a b

def WordWidth.exact (width : WordWidth) (signed : Bool) (op : ArithOp) (a b : UInt64) : Int :=
  let left := BitVec.ofNat width.bits a.toNat
  let right := BitVec.ofNat width.bits b.toNat
  if signed then op.eval left.toInt right.toInt
  else op.eval (Int.ofNat left.toNat) (Int.ofNat right.toNat)

def WordWidth.checked (width : WordWidth) (signed : Bool) (op : ArithOp) (a b : UInt64) :
    Option UInt64 :=
  let value := width.exact signed op a b
  let limit : Int := if signed then 2 ^ (width.bits - 1) else 2 ^ width.bits
  let minimum : Int := if signed then -limit else 0
  if minimum ≤ value ∧ value < limit then
    some (UInt64.ofNat (BitVec.ofInt width.bits value).toNat)
  else none

theorem WordWidth.checked_overflow (width : WordWidth) (signed : Bool) (op : ArithOp)
    (a b : UInt64) :
    let value := width.exact signed op a b
    let limit : Int := if signed then 2 ^ (width.bits - 1) else 2 ^ width.bits
    let minimum : Int := if signed then -limit else 0
    width.checked signed op a b = none ↔ value < minimum ∨ limit ≤ value := by
  cases signed <;> simp [WordWidth.checked] <;> omega

def WordWidth.apply (width : WordWidth) (op : WordOp) (a b : UInt64) : UInt64 :=
  match op with
  | .wrap operator => width.wrap operator a b
  | .saturate operator =>
    let modulus := 2 ^ width.bits
    UInt64.ofNat (min (modulus - 1) (operator.eval (a.toNat % modulus) (b.toNat % modulus)))
  | .saturateSigned operator =>
    let half : Int := 2 ^ (width.bits - 1)
    let exact := width.exact true operator a b
    UInt64.ofNat (BitVec.ofInt width.bits (min (half - 1) (max (-half) exact))).toNat
  | .bitAnd =>
    if width.bits == WordWidth.bits .bits64 then a &&& b
    else UInt64.ofNat ((BitVec.ofNat width.bits a.toNat &&& BitVec.ofNat width.bits b.toNat).toNat)

theorem WordWidth.saturating_value (width : WordWidth) (op : ArithOp) (a b : UInt64) :
    let modulus := 2 ^ width.bits
    (width.apply (.saturate op) a b).toNat =
      min (modulus - 1) (op.eval (a.toNat % modulus) (b.toNat % modulus)) := by
  simp only [WordWidth.apply]
  apply Nat.mod_eq_of_lt
  exact Nat.lt_of_le_of_lt (Nat.min_le_left _ _) (by cases width <;> decide)

inductive Instr where
  | unit
  | word (n : Nat)
  | arithmetic (width : WordWidth) (op : WordOp) (left right : Nat)
  | checkedArithmetic (width : WordWidth) (signed : Bool) (op : ArithOp) (left right : Nat)
  | wordEqual (left right : Nat) (negate : Bool := false)
  | signedCast (source target : WordWidth) (value : Nat)
  | wordLess (width : WordWidth) (signed : Bool) (left right : Nat)
  | logicalShiftRight (value count : Nat)
  | pair (first second : Nat)
  | data (tag : String) (fields : List (String × Nat))
  | read (access : Access) (place : Place)
  | bind (pat : Pat) (value : Nat)
  | replace (place : Place) (newVal : Nat)
  | write (place : Place) (newVal : Nat)
  | call (callee : String) (args : List Arg)

inductive Exit where
  | ret (value : Nat)
  | jump (block : Nat) (args : List Nat)
  | dispatch (value : Nat) (arms : List (Pat × Nat))
  | branch (condition yes no : Nat)

structure Block where
  params : List Nat
  code : List (Nat × Instr)
  exit : Exit

structure Function where
  name : String
  params : List (String × Access)
  blocks : List Block

abbrev Program := List (String × Function)

structure State where
  locals : Locals
  regs : Regs
  -- Preserve observed child arguments even for calls returning Unit.
  calls : List (List Value) := []

structure Result where
  value : Value
  outputs : List Value
  calls : List (List Value)

abbrev Invoke := String → List Access → List Value → Option Result
abbrev EvalBlock := Nat → Invoke → List (Nat × Instr) → State → Option State
abbrev EvalReturn := List (String × Access) → Nat → State → Option (Value × List Value)

def field (value : Value) (path : List String) : Option Value :=
  path.foldlM (fun current key => match current with
    | .data _ fields => fields.lookup key
    | _ => none) value

private def replaceField (value : Value) (path : List String) (replacement : Value) : Option Value :=
  path.foldr (fun key replaceChild current => match current with
    | .data tag fields => do
      let updated ← replaceChild (← fields.lookup key)
      return .data tag ((key, updated) :: fields.filter (fun pair => pair.1 != key))
    | _ => none) (fun _ => some replacement) value

def put (locals : Locals) (p : Place) (v : Value) : Option Locals := do
  let updated ← replaceField (← locals.lookup p.1) p.2 v
  return (p.1, updated) :: locals.filter (fun row => row.1 != p.1)

private theorem lookup_filter_other (locals : Locals) (written observed : String)
    (apart : written ≠ observed) :
    (locals.filter (fun row => row.1 != written)).lookup observed = locals.lookup observed := by
  induction locals with
  | nil => rfl
  | cons pair tail ih =>
    rcases pair with ⟨name, value⟩
    by_cases same : name = written
    · subst name
      simp [List.lookup_cons, beq_eq_false_iff_ne.mpr (Ne.symm apart), ih]
    · simp [List.lookup_cons, same, ih]

/-- A successful update preserves any local with a different root. -/
theorem put_preserves_other (locals : Locals) (place : Place) (value : Value)
    (observed : String) (apart : place.1 ≠ observed)
    (stored : put locals place value = some updated) :
    updated.lookup observed = locals.lookup observed := by
  cases prior : locals.lookup place.1 with
  | none => simp [put, prior] at stored
  | some priorValue =>
    cases replacement : replaceField priorValue place.2 value with
    | none => simp [put, prior, replacement] at stored
    | some newValue =>
      simp [put, prior, replacement] at stored
      subst updated
      simp [List.lookup_cons, beq_eq_false_iff_ne.mpr (Ne.symm apart),
        lookup_filter_other locals _ _ apart]

/-- An ordered call writeback preserves a local excluded from every output
place, including when several outputs share some other root. -/
theorem writebacks_preserve_other (updates : List (Place × Value)) (locals : Locals)
    (observed : String) (apart : ∀ pair ∈ updates, pair.1.1 ≠ observed)
    (stored : updates.foldlM (fun state (place, value) => put state place value) locals =
      some updated) : updated.lookup observed = locals.lookup observed := by
  induction updates generalizing locals with
  | nil => cases stored; rfl
  | cons pair rest ih =>
    rcases pair with ⟨place, value⟩
    have head : place.1 ≠ observed := apart (place, value) (List.mem_cons_self ..)
    have tail : ∀ pair ∈ rest, pair.1.1 ≠ observed :=
      fun pair found => apart pair (List.mem_cons_of_mem _ found)
    cases writes : put locals place value with
    | none => simp [List.foldlM_cons, writes] at stored
    | some middle =>
      have run : rest.foldlM (fun state (place, value) => put state place value) middle =
          some updated := by
        simpa [List.foldlM_cons, writes] using stored
      exact (ih middle tail run).trans (put_preserves_other locals place value observed head writes)

def bindPat (depth : Nat) : Pat → Value → Option Locals :=
  Nat.rec (motive := fun _ => Pat → Value → Option Locals)
    (fun _ _ => none) (fun _ bindChild pattern value => do
      match pattern with
      | .bind name => return [(name, value)]
      | .pair first second =>
        let .pair left right := value | none
        return (← bindChild first left) ++ (← bindChild second right)
      | .data tag fields =>
        let .data actual actualFields := value | none
        guard (tag == actual)
        let bindings ← fields.mapM fun (key, child) => do bindChild child (← actualFields.lookup key)
        return bindings.flatten) depth

def blockStep (patternFuel : Nat) (invoke : Invoke)
    (s : State) (i : Nat × Instr) : Option State := do
  let ls := s.locals
  let regs := s.regs
  let (dst, inst) := i
  let save := fun (v : Value) (l : Locals) => some {s with locals := l, regs := (dst, v) :: regs}
  match inst with
  | .unit => save .unit ls
  | .word n => save (.word n.toUInt64) ls
  | .arithmetic width op left right =>
    let .word a ← regs.lookup left | none
    let .word b ← regs.lookup right | none
    save (.word (width.apply op a b)) ls
  | .checkedArithmetic width signed op left right =>
    let .word a ← regs.lookup left | none
    let .word b ← regs.lookup right | none
    let result ← width.checked signed op a b
    save (.word result) ls
  | .wordEqual left right negate =>
    let .word a ← regs.lookup left | none
    let .word b ← regs.lookup right | none
    save (.word (if (a == b) != negate then 1 else 0)) ls
  | .signedCast source target value =>
    let .word a ← regs.lookup value | none
    save (.word (source.signedCast target a)) ls
  | .wordLess width signed left right =>
    let .word a ← regs.lookup left | none
    let .word b ← regs.lookup right | none
    save (.word (if width.less signed a b then 1 else 0)) ls
  | .logicalShiftRight value count =>
    let .word a ← regs.lookup value | none
    let .word b ← regs.lookup count | none
    save (.word (a >>> (b % UInt64.ofNat (WordWidth.bits .bits64)))) ls
  | .pair first second =>
    save (.pair (← regs.lookup first) (← regs.lookup second)) ls
  | .data tag fs => save (.data tag (← fs.mapM fun (k, r) => do return (k, ← regs.lookup r))) ls
  | .read access (root, path) =>
    let v ← field (← ls.lookup root) path
    match access with
    | .inArg | .inoutArg => save v ls
    | .sink =>
      guard path.isEmpty
      save v (ls.filter (fun kv => kv.1 != root))
  | .bind p r => save .unit ((← bindPat patternFuel p (← regs.lookup r)) ++ ls)
  | .replace p newVal => save (← field (← ls.lookup p.1) p.2) (← put ls p (← regs.lookup newVal))
  | .write p newVal => save .unit (← put ls p (← regs.lookup newVal))
  | .call name args =>
    let result ← invoke name (args.map Arg.access) (← args.mapM fun a => regs.lookup a.value)
    let places ← (args.filter (fun a => a.access == .inoutArg)).mapM Arg.place
    guard (places.length == result.outputs.length)
    let written ← (places.zip result.outputs).foldlM (fun l (p,v) => put l p v) ls
    return { locals := written, regs := (dst,result.value) :: regs, calls := s.calls ++ result.calls }

/-- The call instruction updates only the roots named by its writebacks. -/
theorem call_preserves_other (fuel : Nat) (invoke : Invoke) (before after : State)
    (dest : Nat) (name : String) (args : List Arg) (places : List Place) (observed : String)
    (outputPlaces : (args.filter (fun arg => arg.access == .inoutArg)).mapM Arg.place = some places)
    (apart : ∀ place ∈ places, place.1 ≠ observed)
    (stepped : blockStep fuel invoke before (dest, .call name args) = some after) :
    after.locals.lookup observed = before.locals.lookup observed := by
  cases arguments : args.mapM (fun arg => before.regs.lookup arg.value) with
  | none => simp [blockStep, arguments] at stepped
  | some supplied =>
    cases called : invoke name (args.map Arg.access) supplied with
    | none => simp [blockStep, arguments, called] at stepped
    | some result =>
      by_cases arity : places.length = result.outputs.length
      · cases written : (places.zip result.outputs).foldlM
          (fun locals (place, value) => put locals place value) before.locals with
        | none =>
          simp [blockStep, arguments, called, outputPlaces, guard, arity, written] at stepped
        | some locals =>
          simp [blockStep, arguments, called, outputPlaces, guard, arity, written] at stepped
          subst after
          apply writebacks_preserve_other _ _ observed _ written
          rintro ⟨place, value⟩ found
          exact apart place (List.of_mem_zip found).1
      · simp [blockStep, arguments, called, outputPlaces, guard, arity] at stepped
        change (none : Option State) = some after at stepped
        cases stepped

/-- A return observes the current values of the `inout` parameters in declaration order. -/
def returnValues (params : List (String × Access)) (value : Nat) (state : State) :
    Option (Value × List Value) := do
  let outputs ← (params.filter (fun param => param.2 == .inoutArg)).mapM fun param =>
    state.locals.lookup param.1
  return (← state.regs.lookup value, outputs)

/-- Evaluate one block. Calls and control transfers use the smaller budget
and a return observes the current frame. -/
def runStep (evalBlock : EvalBlock) (evalReturn : EvalReturn) (program : Program)
    (watch : String → String → Bool)
    (previous : Nat) (runSmaller : Function → Nat → State → Option Result)
    (f : Function) (pc : Nat) (s : State) : Option Result := do
  let b ← f.blocks[pc]?
  let invoke := fun name modes values => do
    let target ← program.lookup name
    guard (target.params.length == values.length && target.params.map Prod.snd == modes)
    let calls := if watch f.name name then [values] else []
    runSmaller target 0 ⟨(target.params.map Prod.fst).zip values, [], calls⟩
  let state ← evalBlock (previous + 1) invoke b.code s
  let rs := state.regs
  match b.exit with
  | .ret r =>
    let (value, outputs) ← evalReturn f.params r state
    return ⟨value, outputs, state.calls⟩
  | .jump next args =>
    let target ← f.blocks[next]?
    guard (target.params.length == args.length)
    let values ← args.mapM (fun a => rs.lookup a)
    runSmaller f next { state with regs := target.params.zip values ++ rs }
  | .dispatch r arms =>
    let v ← rs.lookup r
    let (_, next) ← arms.find? (fun (p, _) => (bindPat (previous + 1) p v).isSome)
    runSmaller f next state
  | .branch condition yes no =>
    let .word v ← rs.lookup condition | none
    if v == 1 then runSmaller f yes state
    else if v == 0 then runSmaller f no state else none

def run (evalBlock : EvalBlock) (evalReturn : EvalReturn) (program : Program)
    (watch : String → String → Bool)
    (fuel : Nat) : Function → Nat → State → Option Result :=
  Nat.rec (motive := fun _ => Function → Nat → State → Option Result)
    (fun _ _ _ => none) (runStep evalBlock evalReturn program watch) fuel

theorem run_succ (evalBlock evalReturn program watch fuel f pc state) :
    run evalBlock evalReturn program watch (fuel + 1) f pc state =
      runStep evalBlock evalReturn program watch fuel
        (run evalBlock evalReturn program watch fuel) f pc state := rfl

def invokeWithSemantics (evalBlock : EvalBlock) (evalReturn : EvalReturn)
    (program : Program) (fuel : Nat) (name : String) (args : List Value)
    (watch : String → String → Bool := fun _ _ => false) := do
  let f ← program.lookup name
  guard (args.length == f.params.length)
  run evalBlock evalReturn program watch fuel f 0 ⟨(f.params.map Prod.fst).zip args, [], []⟩

def invokeWith (evalBlock : EvalBlock) (program : Program) (fuel : Nat) (name : String) (args : List Value)
    (watch : String → String → Bool := fun _ _ => false) :=
  invokeWithSemantics evalBlock returnValues program fuel name args watch

def evalSourceBlock : EvalBlock :=
  fun fuel call rows state => rows.foldlM (blockStep fuel call) state

def invoke (program : Program) (fuel : Nat) (name : String) (args : List Value)
    (watch : String → String → Bool := fun _ _ => false) :=
  invokeWith evalSourceBlock program fuel name args watch

private abbrev R := Except String
private abbrev J := Intake.J
private abbrev get := Intake.obj
private abbrev str := Intake.str
private abbrev nat := Intake.nat
private abbrev arr := Intake.arr
private def list (j : J) (k : String) := get j k >>= arr
private def need (ok : Bool) (why : String) : R Unit := unless ok do throw why
private def boolType : J := .object [("Named", .array [.str "bool", .array []])]
private def unitType : J := .object [("Tuple", .array [])]
private def wordType : J → R (WordWidth × Bool)
  | .object [("Named", .array [.str name, .array []])] =>
    match name with
    | "u8" => pure (.bits8, false)
    | "u16" => pure (.bits16, false)
    | "u32" => pure (.bits32, false)
    | "u64" => pure (.bits64, false)
    | "i8" => pure (.bits8, true)
    | "i16" => pure (.bits16, true)
    | "i32" => pure (.bits32, true)
    | "i64" => pure (.bits64, true)
    | _ => throw "unsupported word width"
  | _ => throw "expected a machine word type"
private def pair (j : J) : R (J × J) := do
  let [a,b] ← arr j | throw "expected a pair"
  return (a,b)
private def tag (j : J) : R (String × J) := do
  if let .str s := j then return (s, .null)
  let [x] ← Intake.fields j | throw "invalid tag"
  return x
private def access (j : J) : R Access := do
  match ← get j "pass" >>= str with
  | "Sink" => return .sink
  | "In" => return .inArg
  | "Inout" => return .inoutArg
  | _ => throw "unsupported ownership mode"
private def place (j : J) : R Place := do
  return (← get j "root" >>= str, ← (← list j "path").mapM str)
private def arg (j : J) : R Arg := do
  let p ← get j "place"
  return ⟨← access j, ← get j "value" >>= nat, ← if p == .null then pure none else some <$> place p⟩

private def pat (fuel : Nat) : J → R Pat :=
  Nat.rec (motive := fun _ => J → R Pat)
    (fun _ => throw "pattern nesting exceeds certificate budget") (fun _ parse j => do
    let (k, v) ← tag (← get j "kind")
    match k with
    | "Bind" => return .bind (← str v)
    | "Tuple" =>
      let [first, second] ← arr v | throw "expected a pair pattern"
      return .pair (← parse first) (← parse second)
    | "Constructor" =>
      let fs ← (← list v "fields").mapM fun fld => do
        let (key, pattern) ← pair fld
        return (← str key, ← parse pattern)
      return .data (← get v "name" >>= str) fs
    | _ => throw s!"unsupported ownership pattern {k}") fuel

private def instr (fuel : Nat) (overflow : Bool) (functionRow row : J) : R (Nat × Instr) := do
  let .bool fallible ← get row "fallible" | throw "expected fallibility flag"
  let dest ← get row "dest" >>= nat
  let (k, v) ← tag (← get row "op")
  need (!fallible || (overflow && k == "Binary")) "unmodeled fallible operation"
  let op : Instr ← match k with
  | "Read" => do
    need (← list v "projections").isEmpty "unmodeled projection"
    let p ← place v
    let mode ← access v
    -- Copying a whole machine word observes the slot without moving it.
    let ty ← get row "ty"
    let readMode := if p.2.isEmpty && ((wordType ty).isOk || ty == boolType) then .inoutArg else mode
    pure <| .read readMode p
  | "Bind" => do pure <| .bind (← pat fuel (← get v "pattern")) (← get v "value" >>= nat)
  | "Data" => do
    let (name, args) ← pair v
    let fs ← (← arr args).mapM fun fld => do
      let (key, value) ← pair fld
      return (← str key, ← nat value)
    pure <| .data (← str name) fs
  | "Seq" => do
    need ((← get v "op") == .str "Replace") "unsupported sequence operation"
    let [old, newVal] ← (← list v "args").mapM arg | throw "invalid replacement"
    need (old.access == .inoutArg && newVal.access == .sink) "unexpected replacement modes"
    let some p := old.place | throw "replacement needs a place"
    pure <| .replace p newVal.value
  | "Write" => do
    need ((← get v "op") == .str "=" && (← get row "ty") == unitType) "unsupported assignment"
    let name ← get v "place" >>= str
    let value ← get v "value" >>= nat
    let operand ← get (← get functionRow "values") (toString value)
    let target ← get (← get functionRow "locals") name
    let _ ← wordType target
    need (operand == target) "assignment changes the declared word type"
    pure <| .write (name, []) value
  | "Call" => do
    need ((← get v "capability") == .null && (← list v "types").isEmpty) "unmodeled call"
    pure <| .call (← get v "callee" >>= str) (← (← list v "args").mapM arg)
  | "Constant" => do
    if let .ok (.bool flag) := get v "Bool" then
      need ((← get row "ty") == boolType) "invalid Boolean literal"
      return (dest, .word (if flag then 1 else 0))
    let .number value ← get v "Int" | throw "expected integer"
    match value with
    | .ofNat n => pure (.word n)
    | .negSucc _ =>
      let (width, signed) ← get row "ty" >>= wordType
      let half : Int := 2 ^ (width.bits - 1)
      need (signed && decide (-half ≤ value)) "signed literal is out of range"
      pure (.word (BitVec.ofInt width.bits value).toNat)
  | "Unary" => do
    let [operator, value] ← arr v | throw "invalid signed cast"
    let value ← nat value
    let symbol ← str operator
    let values ← get functionRow "values"
    let ty ← get row "ty"
    let (source, sourceSigned) ← get values (toString value) >>= wordType
    let (target, targetSigned) ← wordType ty
    let admits := match source, target with
      | .bits8, .bits64 | .bits16, .bits64 | .bits32, .bits64 => symbol == "widen_i64"
      | .bits64, .bits8 => symbol == "wrapping_i8"
      | .bits64, .bits16 => symbol == "wrapping_i16"
      | .bits64, .bits32 => symbol == "wrapping_i32"
      | _, _ => false
    let signReinterpretation := match source, target with
      | .bits64, .bits64 =>
        (sourceSigned && !targetSigned && symbol == "wrapping_u64") ||
          (!sourceSigned && targetSigned && symbol == "wrapping_i64")
      | _, _ => false
    need (!fallible && (signReinterpretation || (sourceSigned && targetSigned && admits)) &&
      (← get values (toString dest)) == ty)
      "unsupported signed cast"
    pure (.signedCast source target value)
  | "Binary" => do
    let [operator, left, right] ← arr v | throw "invalid word operation"
    let left ← nat left
    let right ← nat right
    let values ← get functionRow "values"
    let ty ← get row "ty"
    let symbol ← str operator
    if symbol == "==" || symbol == "!=" || symbol == "<" || symbol == ">" then
      let leftType ← get values (toString left)
      need (!fallible && ty == boolType && (← get values (toString dest)) == boolType &&
        (← get values (toString right)) == leftType) "invalid word comparison"
      if symbol == "==" || symbol == "!=" then
        need (leftType == boolType || (wordType leftType).isOk) "invalid equality operand"
        return (dest, .wordEqual left right (symbol == "!="))
      let (width, signed) ← wordType leftType
      return (dest, if symbol == "<" then .wordLess width signed left right
        else .wordLess width signed right left)
    need ((← get values (toString dest)) == ty &&
      (← get values (toString left)) == ty) "expected matching word result and left operand"
    let (width, signed) ← wordType ty
    let rightType ← get values (toString right)
    if symbol == ">>" then
      let .bits64 := width | throw "unsupported shift width"
      let (.bits32, false) ← wordType rightType | throw "expected u32 shift count"
      need (!fallible && !signed) "unsupported logical shift"
      return (dest, .logicalShiftRight left right)
    need (rightType == ty) "expected homogeneous word operands"
    if fallible then
      let checked ← match symbol with
        | "+" => pure ArithOp.add
        | "-" => pure ArithOp.sub
        | "*" => pure ArithOp.mul
        | _ => throw "unsupported checked word operation"
      return (dest, .checkedArithmetic width signed checked left right)
    let saturate := if signed then WordOp.saturateSigned else WordOp.saturate
    let operator ← match symbol with
      | "wrapping_add" => pure (.wrap .add)
      | "wrapping_sub" => pure (.wrap .sub)
      | "wrapping_mul" => pure (.wrap .mul)
      | "&" => pure .bitAnd
      | "+|" => pure (saturate .add)
      | "-|" => pure (saturate .sub)
      | "*|" => pure (saturate .mul)
      | _ => throw "unsupported word operation"
    pure <| .arithmetic width operator left right
  | "Tuple" => do
    match ← arr v with
    | [] => pure .unit
    | [first, second] => pure (.pair (← nat first) (← nat second))
    | _ => throw "unsupported tuple arity"
  | "Unit" | "Loop" => pure .unit
  | _ => throw s!"unsupported ownership instruction {k}"
  return (dest, op)

private def block (fuel : Nat) (overflow : Bool) (functionRow j : J) : R Block := do
  let (k,v) ← tag (← get j "terminator")
  let rows ← list j "instructions"
  let (code, stop) ← match k with
  | "Return" => pure (rows, Exit.ret (← nat v))
  | "Jump" => pure (rows, Exit.jump (← get v "block" >>= nat) (← (← list v "args").mapM nat))
  | "Match" => do
    let arms ← (← list v "arms").mapM fun a => do
      let (p,target) ← pair a
      return (← pat fuel p, ← nat target)
    pure (rows, Exit.dispatch (← get v "value" >>= nat) arms)
  | "Branch" => do
    let condition ← get v "condition" >>= nat
    need ((← get (← get functionRow "values") (toString condition)) == boolType)
      "branch requires a Boolean register"
    pure (rows, Exit.branch condition (← get v "yes" >>= nat) (← get v "no" >>= nat))
  | "Unreachable" => do
      -- Explicit returns are emitted as the last instruction of this block.
      -- A return owned by a different function is outside this fragment.
      let some last := rows.getLast? | throw "unreachable block lacks a return"
      let (op, exit) ← tag (← get last "op")
      need (op == "Exit" && (← get last "fallible") == .bool false) "unexpected unreachable block"
      need ((← get exit "owner") == (← get functionRow "name")) "return belongs to a different function"
      pure (rows.dropLast, Exit.ret (← get exit "value" >>= nat))
  | _ => throw s!"unsupported ownership terminator {k}"
  return ⟨← (← list j "params").mapM nat,
    ← code.mapM (instr fuel overflow functionRow), stop⟩

private def function (fuel : Nat) (j : J) : R Function := do
  let eff ← get j "effects"
  need ((← get eff "tail") == .null) "unmodeled open effect row"
  let overflow ← match ← list eff "instances" with
    | [] => pure false
    | [effect] => do
      let payload : J := .object [("Named", .array [.str "ArithOverflow", .array []])]
      need ((← get effect "label") == .null && (← get effect "name") == .str "Fail" &&
        (← get effect "args") == .array [payload]) "unmodeled CFG effect"
      pure true
    | _ => throw "unmodeled CFG effects"
  for key in ["box_drops_before_inst", "box_drops_after_inst", "box_drops_before_term",
              "fip_call_slots", "fip_join_slots"] do
    need (!(get j key).isOk) "unmodeled resource operation"
  let params ← (← list j "params").mapM fun p => do
    need (← list p "projections").isEmpty "unmodeled parameter projection"
    let mode ← if (← get p "pass") == .str "In" then
      -- A machine scalar is copied into the callee's frame.
      let ty ← get p "ty"
      if (wordType ty).isOk || ty == boolType then pure Access.inArg else throw "unmodeled borrowed parameter"
    else access p
    return (← get p "name" >>= str, mode)
  return ⟨← get j "name" >>= str, params, ← (← list j "blocks").mapM (block fuel overflow j)⟩

-- Decode the selected functions from the unmodified compiler artifact.
-- A call to any absent function fails during symbolic execution.
def decodeProgram (fuel : Nat) (keep : List String) (raw : Intake.J) : R Program := do
  let fns ← get raw "functions"
  keep.mapM fun name => do
    let body ← get fns name
    need ((← get body "name") == .str name) "mismatched function name"
    return (name, ← function fuel body)

-- The ticket fragment binds fields of a single outer constructor. Reserve
-- one level for that constructor and one for each immediate binder.
def ticketPatternDepth : Nat := 2

private def quotePairs (left right : Expr) (items : List (Expr × Expr)) : MetaM Expr := do
  let ty ← Meta.mkAppM ``Prod #[left, right]
  let quoted ← items.mapM fun (a, b) => Meta.mkAppM ``Prod.mk #[a, b]
  Meta.mkListLit ty quoted

private def quotePat (depth : Nat) : Pat → MetaM Expr :=
  Nat.rec (motive := fun _ => Pat → MetaM Expr)
    (fun _ => throwError "pattern exceeds the checked intake depth") (fun _ quote pattern => do
    match pattern with
    | .bind name => pure (mkApp (mkConst ``Pat.bind) (toExpr name))
    | .pair first second => pure (mkApp2 (mkConst ``Pat.pair) (← quote first) (← quote second))
    | .data tag fields =>
      let pairs ← fields.mapM fun (key, child) => do return (toExpr key, ← quote child)
      return mkApp2 (mkConst ``Pat.data) (toExpr tag) (← quotePairs (mkConst ``String) (mkConst ``Pat) pairs)) depth

private def quoteInstr (depth : Nat) : Instr → MetaM Expr
  | .unit => pure (mkConst ``Instr.unit)
  | .word n => pure (mkApp (mkConst ``Instr.word) (toExpr n))
  | .arithmetic width op left right =>
    pure (mkApp4 (mkConst ``Instr.arithmetic) (toExpr width) (toExpr op) (toExpr left) (toExpr right))
  | .checkedArithmetic width signed op left right =>
    pure (mkApp5 (mkConst ``Instr.checkedArithmetic) (toExpr width) (toExpr signed)
      (toExpr op) (toExpr left) (toExpr right))
  | .wordEqual left right negate =>
    pure (mkApp3 (mkConst ``Instr.wordEqual) (toExpr left) (toExpr right) (toExpr negate))
  | .signedCast source target value =>
    pure (mkApp3 (mkConst ``Instr.signedCast) (toExpr source) (toExpr target) (toExpr value))
  | .wordLess width signed left right =>
    pure (mkApp4 (mkConst ``Instr.wordLess) (toExpr width) (toExpr signed) (toExpr left) (toExpr right))
  | .logicalShiftRight value count =>
    pure (mkApp2 (mkConst ``Instr.logicalShiftRight) (toExpr value) (toExpr count))
  | .pair first second => pure (mkApp2 (mkConst ``Instr.pair) (toExpr first) (toExpr second))
  | .data tag fields => pure (mkApp2 (mkConst ``Instr.data) (toExpr tag) (toExpr fields))
  | .read access place => pure (mkApp2 (mkConst ``Instr.read) (toExpr access) (toExpr place))
  | .bind pattern value => do return mkApp2 (mkConst ``Instr.bind) (← quotePat depth pattern) (toExpr value)
  | .replace place value => pure (mkApp2 (mkConst ``Instr.replace) (toExpr place) (toExpr value))
  | .write place value => pure (mkApp2 (mkConst ``Instr.write) (toExpr place) (toExpr value))
  | .call callee args => pure (mkApp2 (mkConst ``Instr.call) (toExpr callee) (toExpr args))

private def quoteExit (depth : Nat) : Exit → MetaM Expr
  | .ret value => pure (mkApp (mkConst ``Exit.ret) (toExpr value))
  | .jump target args => pure (mkApp2 (mkConst ``Exit.jump) (toExpr target) (toExpr args))
  | .branch condition yes no =>
    pure (mkApp3 (mkConst ``Exit.branch) (toExpr condition) (toExpr yes) (toExpr no))
  | .dispatch value arms => do
    let pairs ← arms.mapM fun (pattern, target) => do return (← quotePat depth pattern, toExpr target)
    return mkApp2 (mkConst ``Exit.dispatch) (toExpr value) (← quotePairs (mkConst ``Pat) (mkConst ``Nat) pairs)

private def quoteBlock (depth : Nat) (block : Block) : MetaM Expr := do
  let pairs ← block.code.mapM fun (dest, instr) => do return (toExpr dest, ← quoteInstr depth instr)
  return mkApp3 (mkConst ``Block.mk) (toExpr block.params)
    (← quotePairs (mkConst ``Nat) (mkConst ``Instr) pairs) (← quoteExit depth block.exit)

private def quoteProgram (depth : Nat) (program : Program) : MetaM Expr := do
  let entries ← program.mapM fun (name, body) => do
    let blocks ← body.blocks.mapM (quoteBlock depth)
    let quoted := mkApp3 (mkConst ``Function.mk) (toExpr body.name) (toExpr body.params)
      (← Meta.mkListLit (mkConst ``Block) blocks)
    return (toExpr name, quoted)
  quotePairs (mkConst ``String) (mkConst ``Function) entries

open Elab Term in
elab "ownedPlaceIR% " raw:str "[" keep:str,* "]" : term => do
  let tree ← ofExcept (Intake.parseWire raw.getString)
  let p ← ofExcept (decodeProgram ticketPatternDepth (keep.getElems.toList.map (·.getString)) tree)
  quoteProgram ticketPatternDepth p

-- Consume each fresh item in source order, stopping before the captured
-- ticket is transferred. The enclosing decoder checks the remaining source.
private def ticketYields (tokens : List String) : R (List UInt64 × List String) :=
  Nat.rec (motive := fun _ => List String → R (List UInt64 × List String))
    (fun _ => throw "ticket scan exhausted its token bound")
    (fun _ scan remaining => match remaining with
      | "yield" :: "Ticket" :: "{" :: "amount" :: ":" :: word :: "}" :: ";" :: rest => do
        let some n := Source.ticketLiteral word | throw "expected ticket literal"
        need (n < UInt64.size) "ticket literal out of range"
        let (later, tail) ← scan rest
        return (n.toUInt64 :: later, tail)
      | tail => pure ([], tail)) (tokens.length + 1) tokens

def decodeDelegation (tokens : List String) : R (List UInt64) := do
  let header := ["linear", "struct", "Ticket", "{", "amount", ":", "u64", "}",
    "fn", "consume", "(", "sink", "ticket", ":", "Ticket", ")", "->", "u64", "{",
    "let", "Ticket", "{", "amount", "}", "=", "ticket", ";", "amount", "}",
    "linear", "gen", "fn", "tickets", "(", "sink", "last", ":", "Ticket", ")", "->",
    "Ticket", "{"]
  let tail := ["yield", "last", ";", "}",
    "linear", "gen", "fn", "delegated", "(", "sink", "last", ":", "Ticket", ")", "->",
    "Ticket", "{", "yield", "from", "tickets", "(", "sink", "last", ")", ";", "}"]
  need (tokens.take header.length == header) "unexpected owned child declaration"
  let (values, rest) ← ticketYields (tokens.drop header.length)
  need (rest == tail) "unexpected owned yields or delegation"
  return values

open Elab Term in
elab "ownedSourceChars% " raw:str : term => return toExpr raw.getString.toList

open Elab Term in
elab "ownedTicket% " raw:str : term => do
  let ns ← ofExcept <| Source.tokenize raw.getString >>= decodeDelegation
  return ← Lean.Meta.mkListLit (mkConst ``UInt64)
    (ns.map (fun n => mkApp (mkConst ``UInt64.ofNat) (mkNatLit n.toNat)))

end Vesper.Generator.OwnedIR
