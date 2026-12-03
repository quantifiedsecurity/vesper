import Lean
import GeneratorIntake

/- A bounded big-step interpreter for checked constructor/transfer CFGs.
   Fuel bounds recursive calls and jumps. Exhaustion gives no observation.
   A sink read removes the local. Inout calls write their final formal
   parameters back to the original places before the next instruction. -/
namespace Vesper.Generator.OwnedIR
open Lean

inductive Value where
  | word (n : UInt64)
  | unit
  | data (tag : String) (fields : List (String × Value))

abbrev Locals := List (String × Value)
abbrev Regs := List (Nat × Value)
abbrev Place := String × List String

inductive Pat where
  | bind (name : String)
  | data (tag : String) (fields : List (String × Pat))
  deriving Repr

inductive Access where
  | sink
  | inoutArg
  deriving Repr, BEq

structure Arg where
  access : Access
  value : Nat
  place : Option Place
  deriving Repr

inductive Instr where
  | unit
  | word (n : Nat)
  | data (tag : String) (fields : List (String × Nat))
  | read (access : Access) (place : Place)
  | bind (pat : Pat) (value : Nat)
  | replace (place : Place) (newVal : Nat)
  | call (callee : String) (args : List Arg)
  deriving Repr

inductive Exit where
  | ret (value : Nat)
  | jump (block : Nat) (args : List Nat)
  | dispatch (value : Nat) (arms : List (Pat × Nat))
  deriving Repr

structure Block where
  params : List Nat
  code : List (Nat × Instr)
  exit : Exit
  deriving Repr

structure Function where
  name : String
  params : List (String × Access)
  blocks : List Block
  deriving Repr

abbrev Program := List (String × Function)

-- Record arguments at a selected call edge so consuming a child's
-- exhaustion witness remains observable even when its result is Unit.
private abbrev Calls := List (List Value)
private structure State where
  locals : Locals
  regs : Regs
  calls : Calls := []

structure Result where
  value : Value
  outputs : List Value
  calls : List (List Value)

private def field : Value → List String → Option Value
  | value, [] => some value
  | .data _ fs, k :: path => do field (← fs.lookup k) path
  | _, _ => none

private def replaceField : Value → List String → Value → Option Value
  | _, [], v => some v
  | .data tag fs, k :: path, v => do
    let updated ← replaceField (← fs.lookup k) path v
    return .data tag ((k, updated) :: fs.filter (fun p => p.1 != k))
  | _, _, _ => none

private def put (locals : Locals) (p : Place) (v : Value) : Option Locals := do
  let updated ← replaceField (← locals.lookup p.1) p.2 v
  return (p.1, updated) :: locals.filter (fun row => row.1 != p.1)

private def bindPat (depth : Nat) (p : Pat) (v : Value) : Option Locals := do
  match depth, p with
  | 0, _ => none
  | _, .bind x => return [(x,v)]
  | d+1, .data tag fs =>
    let .data actual fields := v | none
    guard (tag == actual)
    let bindings ← fs.mapM fun (k, child) => do bindPat d child (← fields.lookup k)
    return bindings.flatten

private def blockStep (patternFuel : Nat)
    (invoke : String → List Access → List Value → Option Result)
    (s : State) (i : Nat × Instr) : Option State := do
  let ls := s.locals
  let regs := s.regs
  let (dst, inst) := i
  let save := fun (v : Value) (l : Locals) => some {s with locals := l, regs := (dst, v) :: regs}
  match inst with
  | .unit => save .unit ls
  | .word n => save (.word n.toUInt64) ls
  | .data tag fs => save (.data tag (← fs.mapM fun (k, r) => do return (k, ← regs.lookup r))) ls
  | .read access (root, path) =>
    let v ← field (← ls.lookup root) path
    match access with
    | .inoutArg => save v ls
    | .sink =>
      guard path.isEmpty
      save v (ls.filter (fun kv => kv.1 != root))
  | .bind p r => save .unit ((← bindPat patternFuel p (← regs.lookup r)) ++ ls)
  | .replace p newVal => save (← field (← ls.lookup p.1) p.2) (← put ls p (← regs.lookup newVal))
  | .call name args =>
    let result ← invoke name (args.map Arg.access) (← args.mapM fun a => regs.lookup a.value)
    let places ← (args.filter (fun a => a.access == .inoutArg)).mapM Arg.place
    guard (places.length == result.outputs.length)
    let written ← (places.zip result.outputs).foldlM (fun l (p,v) => put l p v) ls
    return { locals := written, regs := (dst,result.value) :: regs, calls := s.calls ++ result.calls }

private def run (program : Program) (watch : String → String → Bool) :
    Nat → Function → Nat → State → Option Result
  | 0, _, _, _ => none
  | fuel+1, f, pc, s => do
    let b ← f.blocks[pc]?
    let invoke := fun name modes values => do
      let target ← program.lookup name
      guard (target.params.length == values.length && target.params.map Prod.snd == modes)
      let calls := if watch f.name name then [values] else []
      run program watch fuel target 0 ⟨(target.params.map Prod.fst).zip values, [], calls⟩
    let state ← b.code.foldlM (blockStep (fuel + 1) invoke) s
    let ls := state.locals
    let rs := state.regs
    match b.exit with
    | .ret r =>
      let outputs ← (f.params.filter (fun p => p.2 == .inoutArg)).mapM fun p => ls.lookup p.1
      return ⟨← rs.lookup r, outputs, state.calls⟩
    | .jump next args =>
      let target ← f.blocks[next]?
      guard (target.params.length == args.length)
      let values ← args.mapM (fun a => rs.lookup a)
      run program watch fuel f next { state with regs := target.params.zip values ++ rs }
    | .dispatch r arms =>
      let v ← rs.lookup r
      let (_, next) ← arms.find? (fun (p, _) => (bindPat (fuel + 1) p v).isSome)
      run program watch fuel f next state

def invoke (program : Program) (fuel : Nat) (name : String) (args : List Value)
    (watch : String → String → Bool := fun _ _ => false) := do
  let f ← program.lookup name
  guard (args.length == f.params.length)
  run program watch fuel f 0 ⟨(f.params.map Prod.fst).zip args, [], []⟩

private abbrev R := Except String
private abbrev J := Intake.J
private abbrev get := Intake.obj
private abbrev str := Intake.str
private abbrev nat := Intake.nat
private abbrev arr := Intake.arr
private def list (j : J) (k : String) := get j k >>= arr
private def need (ok : Bool) (why : String) : R Unit := unless ok do throw why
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
  | "Inout" => return .inoutArg
  | _ => throw "unsupported ownership mode"
private def place (j : J) : R Place := do
  return (← get j "root" >>= str, ← (← list j "path").mapM str)
private def arg (j : J) : R Arg := do
  let p ← get j "place"
  return ⟨← access j, ← get j "value" >>= nat, ← if p == .null then pure none else some <$> place p⟩

private def pat : Nat → J → R Pat
  | 0, _ => throw "pattern nesting exceeds certificate budget"
  | fuel + 1, j => do
    let (k, v) ← tag (← get j "kind")
    match k with
    | "Bind" => return .bind (← str v)
    | "Constructor" =>
      let fs ← (← list v "fields").mapM fun fld => do
        let (key, pattern) ← pair fld
        return (← str key, ← pat fuel pattern)
      return .data (← get v "name" >>= str) fs
    | _ => throw s!"unsupported ownership pattern {k}"

private def instr (fuel : Nat) (row : J) : R (Nat × Instr) := do
  need ((← get row "fallible") == .bool false) "unmodeled fallible operation"
  let (k, v) ← tag (← get row "op")
  let op : Instr ← match k with
  | "Read" => do
    need (← list v "projections").isEmpty "unmodeled projection"
    pure <| .read (← access v) (← place v)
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
  | "Call" => do
    need ((← get v "capability") == .null && (← list v "types").isEmpty) "unmodeled call"
    pure <| .call (← get v "callee" >>= str) (← (← list v "args").mapM arg)
  | "Constant" => do pure <| .word (← get v "Int" >>= nat)
  | "Tuple" => do need (← arr v).isEmpty "nonempty tuple"; pure <| .unit
  | "Unit" | "Loop" => pure .unit
  | _ => throw s!"unsupported ownership instruction {k}"
  return (← get row "dest" >>= nat, op)

private def block (fuel : Nat) (j : J) : R Block := do
  let (k,v) ← tag (← get j "terminator")
  let stop : Exit ← match k with
  | "Return" => do pure <| .ret (← nat v)
  | "Jump" => do pure <| .jump (← get v "block" >>= nat) (← (← list v "args").mapM nat)
  | "Match" => do
    let arms ← (← list v "arms").mapM fun a => do
      let (p,target) ← pair a
      return (← pat fuel p, ← nat target)
    pure <| .dispatch (← get v "value" >>= nat) arms
  | _ => throw s!"unsupported ownership terminator {k}"
  return ⟨← (← list j "params").mapM nat, ← (← list j "instructions").mapM (instr fuel), stop⟩

private def function (fuel : Nat) (j : J) : R Function := do
  let eff ← get j "effects"
  need ((← list eff "instances").isEmpty && (← get eff "tail") == .null) "expected a pure CFG"
  for key in ["box_drops_before_inst", "box_drops_after_inst", "box_drops_before_term",
              "fip_call_slots", "fip_join_slots"] do
    need (!(get j key).isOk) "unmodeled resource operation"
  let params ← (← list j "params").mapM fun p => do
    need (← list p "projections").isEmpty "unmodeled parameter projection"
    return (← get p "name" >>= str, ← access p)
  return ⟨← get j "name" >>= str, params, ← (← list j "blocks").mapM (block fuel)⟩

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

open Elab Term in
elab "ownedPlaceIR% " raw:str "[" keep:str,* "]" : term => do
  let tree ← ofExcept (Json.parse raw.getString >>= Intake.wire)
  let p ← ofExcept (decodeProgram ticketPatternDepth (keep.getElems.toList.map (·.getString)) tree)
  let term ← ofExcept <| Parser.runParserCategory (← getEnv) `term (reprStr p)
  elabTerm term (some (mkConst ``Program))

-- Consume each fresh item in source order, stopping before the captured
-- ticket is transferred. The enclosing decoder checks the remaining source.
private def ticketYields : List String → R (List UInt64 × List String)
  | "yield" :: "Ticket" :: "{" :: "amount" :: ":" :: word :: "}" :: ";" :: rest => do
    let some n := Source.ticketLiteral word | throw "expected ticket literal"
    need (n < UInt64.size) "ticket literal out of range"
    let (later, tail) ← ticketYields rest
    return (n.toUInt64 :: later, tail)
  | tail => pure ([], tail)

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
