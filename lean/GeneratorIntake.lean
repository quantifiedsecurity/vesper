import Lean
import GeneratorSource
import GeneratorStateSafety

/- Decode the unmodified serde representation of the emitted PlaceIR program.
   Only the pure, scalar poll instructions modeled by GeneratorPollTrace are
   admitted. Unknown operations, places, constructor fields and branches fail. -/
namespace Vesper.Generator.Intake
open Lean PollTrace
abbrev R := Except String
-- A lossless integer-JSON tree, using association lists for transparent
-- kernel reduction. PlaceIR uses no fractional JSON numbers.
inductive J where
  | null | bool (b : Bool) | number (n : Int) | str (s : String)
  | array (xs : List J) | object (fields : List (String × J))
  deriving Inhabited
-- All values compared by the decoder are scalar tags, capture names, or
-- simple signature types, at most Option[i64]. Deeper terms fail closed.
private def shapeEqLayer (recur : J → J → Bool) : J → J → Bool
  | .null, .null => true
  | .bool a, .bool b => a == b
  | .str a, .str b => a == b
  | .number a, .number b => a == b
  | .array xs, .array ys =>
    xs.length == ys.length && (xs.zip ys).all (fun (x, y) => recur x y)
  | .object xs, .object ys =>
    xs.length == ys.length && (xs.zip ys).all (fun ((a, x), (b, y)) => a == b && recur x y)
  | _, _ => false

private def shapeEq (fuel : Nat) : J → J → Bool :=
  Nat.rec (motive := fun _ => J → J → Bool) (fun _ _ => false)
    (fun _ recur => shapeEqLayer recur) fuel
private def signatureDepth := 12
instance : BEq J := ⟨shapeEq signatureDepth⟩
def fields : J → R (List (String × J))
  | .object fs => .ok fs | _ => .error "expected object"
def obj (j : J) (k : String) : R J := do
  let some v := (← fields j).lookup k | throw s!"missing field {k}"
  return v
def str : J → R String | .str s => .ok s | _ => .error "expected string"
def nat : J → R Nat | .number (.ofNat n) => .ok n | _ => .error "expected natural"
private def int : J → R Int | .number n => .ok n | _ => .error "expected integer"
def arr : J → R (List J) | .array xs => .ok xs | _ => .error "expected array"
private def keys (j : J) : R (List String) := return (← fields j).map Prod.fst
private structure Nesting where
  inString : Bool := false
  escaped : Bool := false
  depth : Nat := 0
  peak : Nat := 0

private def Nesting.read (state : Nesting) (c : Char) : Nesting :=
  if state.escaped then { state with escaped := false }
  else if state.inString then
    if c == '"' then { state with inString := false }
    else { state with escaped := c == '\\' }
  else if c == '"' then { state with inString := true }
  else if c == '[' || c == '{' then
    let depth := state.depth + 1
    { state with depth, peak := max state.peak depth }
  else if c == ']' || c == '}' then { state with depth := state.depth - 1 }
  else state

-- Containers increase the depth by one. A scalar at the deepest level
-- still needs one step. Json.parse checks the syntax independently.
private def wireDepth (raw : String) : Nat :=
  (raw.foldl Nesting.read {}).peak + 1

private def wireLayer (recur : Json → R J) : Json → R J
  | .null => pure .null
  | .bool b => pure (.bool b)
  | .num n => return .number (← (Json.num n).getInt?)
  | .str s => pure (.str s)
  | .arr a => return .array (← a.toList.mapM recur)
  | .obj o => return .object (← o.toList.mapM fun (k,v) => return (k, ← recur v))

private def wireWithFuel (fuel : Nat) : Json → R J :=
  Nat.rec (motive := fun _ => Json → R J)
    (fun _ => .error "JSON exceeds its structural traversal bound")
    (fun _ recur => wireLayer recur) fuel

def wire (json : Json) : R J := wireWithFuel (wireDepth json.compress) json

def parseWire (raw : String) : R J := Json.parse raw >>= wireWithFuel (wireDepth raw)
private def need (ok : Bool) (msg : String) : R Unit := unless ok do throw msg
private def singleton (j : J) : R (String × J) := do
  let [(k,v)] ← fields j | throw "invalid serde enum"
  return (k,v)
private def typeName (name : String) (args : List J := []) : J :=
  .object [("Named", .array [.str name, .array args])]
private def fieldStr (j : J) (k : String) : R String := obj j k >>= str
private def fieldNat (j : J) (k : String) : R Nat := obj j k >>= nat
private def fieldList (j : J) (k : String) : R (List J) := obj j k >>= arr
private def opTag (inst : J) : R (String × J) := do
  need ((← obj inst "fallible") == J.bool false) "fallible operation"
  let op ← obj inst "op"
  if let .str s := op then return (s, J.null)
  singleton op
private def savedField := "$generator_slot_0"
private def stateField := "$generator_state"
private def noneCtor := "Option::None"
private def someCtor := "Option::Some"

private def localIdx (locals : List String) (name : String) : R Nat := do
  let some n := locals.idxOf? name | throw s!"unknown local {name}"
  return n

private def savedBinder (kind : J) : R String := do
  let [optional] ← fieldList kind "Tuple" | throw "invalid saved tuple pattern"
  let ctor ← obj (← obj optional "kind") "Constructor"
  need ((← fieldStr ctor "name") == someCtor && (← obj ctor "named") == J.bool false)
    "expected Some saved slot"
  let [f] ← fieldList ctor "fields" | throw "invalid saved slot"
  let [k,p] ← arr f | throw "invalid saved field"
  need ((← str k) == "0") "invalid positional field"
  fieldStr (← obj p "kind") "Bind"

private def readOp (receiver : String) (locals captures : List String) (v : J) : R Op := do
  let root ← fieldStr v "root"
  need ((← fieldList v "projections").isEmpty && (← fieldStr v "pass") == "Sink")
    "unsupported read mode"
  let path ← (← fieldList v "path").mapM str
  if root != receiver then
    need path.isEmpty "projected local read"
    return .readLocal (← localIdx locals root)
  let [k] := path | throw "invalid frame read"
  if k == stateField then return .readResume
  if k == savedField then return .readSaved
  need (captures.contains k) "unknown frame capture"
  if k == "enabled" then return .readFlag
  if k == "low" || k == "start" then return .readPayload .low
  if k == "high" then return .readPayload .high
  throw "unknown scalar capture"

private def decodeOp (receiver : String) (locals captures : List String) (values inst : J) : R Op := do
  let (tag,v) ← opTag inst
  let ty ← obj inst "ty"
  let dest ← fieldNat inst "dest"
  need ((← obj values (toString dest)) == ty) "inconsistent destination type"
  match tag with
  | "Read" => readOp receiver locals captures v
  | "Bind" =>
    let k ← obj (← obj v "pattern") "kind"
    let value ← fieldNat v "value"
    if k == J.str "Wild" then return .literal .unit
    if let .ok n := fieldStr k "Bind" then return .writeLocal (← localIdx locals n) value
    if let .ok n := (obj k "Literal" >>= (obj · "Int") >>= int) then return .requireLabel value n
    return .restoreSaved (← localIdx locals (← savedBinder k)) value
  | "Write" =>
    need ((← fieldStr v "op") == "=") "unsupported assignment"
    let k ← fieldStr v "place"
    let x ← fieldNat v "value"
    if k == receiver ++ "." ++ stateField then return .writeResume x
    if k == receiver ++ "." ++ savedField then return .writeSaved x
    return .assignLocal (← localIdx locals k) x
  | "Constant" => return .literal (.label (← int (← obj v "Int")))
  | "Binary" =>
    let [k,x,y] ← arr v | throw "bad binary operation"
    let x ← nat x
    let y ← nat y
    let i64 := typeName "i64"
    need ((← obj values (toString x)) == i64 && (← obj values (toString y)) == i64) "non-i64 operands"
    match ← str k with
    | "wrapping_add" => need (ty == i64) "invalid addition type"; return .wrappingAdd x y
    | "<" => need (ty == typeName "bool") "invalid comparison type"; return .signedLess x y
    | _ => throw "unsupported binary operator"
  | "Tuple" =>
    let [x] ← arr v | throw "unsupported tuple"
    return .wrapSaved (← nat x)
  | "Data" =>
    let [k,fs] ← arr v | throw "invalid data"
    let fs ← arr fs
    if (← str k) == noneCtor && fs.isEmpty then return .literal (.item none)
    need ((← str k) == someCtor) "unsupported constructor"
    let [f] := fs | throw "invalid Some"
    let [key,x] ← arr f | throw "invalid Some field"
    need ((← str key) == "0") "invalid Some payload field"
    return .someItem (← nat x)
  | "Unit" => return .literal .unit
  | "Loop" => return .loopHeader
  | _ => throw s!"unsupported poll operation {tag}"

private def decodeExit (j : J) : R Exit := do
  if j == J.str "Unreachable" then return .unreachable
  let (k,v) ← singleton j
  match k with
  | "Return" => return .ret (← nat v)
  | "Jump" => return .jump (← fieldNat v "block") (← (← fieldList v "args").mapM nat)
  | "Branch" => return .branch (← fieldNat v "condition") (← fieldNat v "yes") (← fieldNat v "no")
  | "Match" =>
    let arms ← (← fieldList v "arms").mapM fun arm => do
      let [p,to] ← arr arm | throw "invalid arm"
      let k ← obj p "kind"
      let gd : Guard ← if k == J.str "Wild" then pure .any
        else if let .ok i := obj k "Literal" >>= (obj · "Int") >>= int then pure (.label i)
        else do let _ ← savedBinder k; pure .hasSaved
      return (gd, ← nat to)
    return .dispatch (← fieldNat v "value") arms
  | _ => throw "unsupported terminator"

private def pureSig (f : J) : R Unit := do
  let eff ← obj f "effects"
  need ((← fieldList eff "instances").isEmpty && (← obj eff "tail") == J.null &&
    (← fieldList f "external_captures").isEmpty && (← keys (← obj f "bounds")).isEmpty)
    "unsupported effects, bounds or external captures"
  for k in ["fip_call_slots", "fip_join_slots", "box_drops_before_inst",
              "box_drops_after_inst", "box_drops_before_term"] do
    need ((obj f k).isOk == false) "unsupported resource actions"

def pollGraph (frame : String) (captures : List String) (f : J) : R Graph := do
  pureSig f
  let [p] ← fieldList f "params" | throw "invalid poll parameters"
  need ((← fieldStr f "name") == frame ++ "::next" && (← obj p "ty") == typeName frame &&
        (← fieldStr p "pass") == "Inout" && (← fieldList p "projections").isEmpty &&
        (← obj f "result") == typeName "Option" [typeName "i64"]) "invalid poll signature"
  let receiver ← fieldStr p "name"
  let declarations ← fields (← obj f "locals")
  need (declarations.lookup receiver == some (typeName frame)) "missing receiver local"
  -- The receiver is modeled by Machine.frame. Never allow the local
  -- instruction interpreter to shadow, overwrite, or move the whole frame.
  let ordinary := declarations.filter fun (k,_) => k != receiver
  need (ordinary.all fun (_,ty) => ty == typeName "i64" || ty == typeName "bool")
    "non-scalar poll local"
  let locals := ordinary.map Prod.fst
  let values ← obj f "values"
  (← fieldList f "blocks").mapM fun b => do
    let code ← (← fieldList b "instructions").mapM fun i => do
      return (← fieldNat i "dest", ← decodeOp receiver locals captures values i)
    return ⟨← (← fieldList b "params").mapM nat, code, ← decodeExit (← obj b "terminator")⟩

private def capturesFor : Source.Form → List String
  | .finite _ | .periodic _ => ["enabled", "low", "high"]
  | _ => ["start"]

private def constructorEntry (name frame : String) (captures : List String) (f : J) : R Int := do
  pureSig f
  need ((← fieldStr f "name") == name && (← obj f "result") == typeName frame) "bad constructor"
  let ps ← fieldList f "params"
  need ((← ps.mapM (fieldStr · "name")) == captures) "capture signature mismatch"
  for p in ps do
    let k ← fieldStr p "name"
    need ((← obj p "ty") == typeName (if k == "enabled" then "bool" else "i64") &&
      (← fieldStr p "pass") == "In" && (← fieldList p "projections").isEmpty) "capture signature mismatch"
  let [b] ← fieldList f "blocks" | throw "constructor has control flow"
  need (← (·.isEmpty) <$> fieldList b "params") "constructor has block arguments"
  let ret ← nat (← obj (← obj b "terminator") "Return")
  let mut known : List (Nat × J) := []
  let mut record : Option Int := none
  for i in ← fieldList b "instructions" do
    let dest ← fieldNat i "dest"
    let (op,v) ← opTag i
    need (record.isNone && (known.lookup dest).isNone) "extra constructor operation"
    if op == "Constant" then known := (dest, J.number (← int (← obj v "Int"))) :: known
    else if op == "Read" then
      let k ← fieldStr v "root"
      need (captures.contains k && (← fieldList v "projections").isEmpty &&
        (← fieldList v "path").isEmpty && (← fieldStr v "pass") == "Sink") "invalid capture"
      known := (dest, J.str k) :: known
    else if op == "Data" then
      let [k,fs] ← arr v | throw "invalid constructor data"
      if (← str k) == noneCtor && (← arr fs).isEmpty then known := (dest, J.null) :: known
      else
        need ((← str k) == frame && ret == dest) "unexpected data in constructor"
        let fields ← (← arr fs).mapM fun fld => do
          let [key,operand] ← arr fld | throw "malformed frame field"
          let some value := known.lookup (← nat operand) | throw "unbound constructor operand"
          return (← str key, value)
        let expect := stateField :: (captures ++ (if captures == ["start"] then [savedField] else []))
        need (fields.length == expect.length && expect.all (fun field => (fields.lookup field).isSome))
          "unexpected frame layout"
        for capture in captures do
          need (fields.lookup capture == some (J.str capture)) "wrong initial capture"
        if captures == ["start"] then need (fields.lookup savedField == some J.null) "live initial spill"
        let some state := fields.lookup stateField | throw "no initial resume label"
        record := some (← int state)
    else throw "unexpected operation in constructor"
  let some state := record | throw "missing frame construction"
  return state

def decodeProgram (source : String) (program : J) : R (Source.Parsed × Int × Graph) := do
  let s ← Source.parse source
  let fs ← obj program "functions"
  let frame := "_generator_frame_" ++ s.name
  let caps := capturesFor s.kind
  let entry ← constructorEntry s.name frame caps (← obj fs s.name)
  let graph ← pollGraph frame caps (← obj fs (frame ++ "::next"))
  return (s, entry, graph)

def decode (source raw : String) : R (Source.Parsed × Int × Graph) := do
  decodeProgram source (← parseWire raw)

noncomputable def sourceTraceFor (form : Source.Form) (flag : Bool) (low high : Int64) (count : Nat) :
    List (Option Int64) :=
  match form with
  | .finite body => sourceYieldTrace low high count (body.items flag)
  | .periodic body => whileTrace flag (body.items true) low high count
  | _ => []

noncomputable def validForm (form : Source.Form) (g : Graph) (entry fused : Int) : Bool :=
  match form with
  | .finite body => validatesYields g true fused (body.items true) entry &&
      validatesYields g false fused (body.items false) entry
  | .periodic body =>
    let p := body.items true
    match scanPeriod g p entry with
    | some loop => !p.isEmpty && scanPeriod g p loop == some loop && validatesYields g false fused [] entry
    | none => false
  | _ => false

theorem checkedTrace (form : Source.Form) (g : Graph) (entry fused : Int)
    (ok : validForm form g entry fused = true) (flag : Bool) (low high : Int64) (n : Nat) :
    (trace (poll g flag low high) n entry).map Prod.fst = some (sourceTraceFor form flag low high n) := by
  cases form with
  | finite b =>
    simp only [validForm, Bool.and_eq_true] at ok
    exact finite_generator_correspondence b g entry fused ok.1 ok.2 flag low high n
  | periodic b =>
    simp only [validForm] at ok
    split at ok <;> try contradiction
    rename_i loop first
    simp only [Bool.and_eq_true, Bool.not_eq_true', beq_iff_eq] at ok
    exact while_generator_correspondence g _ entry loop fused (by
      intro h; simp [h] at ok) first ok.1.2 ok.2 flag low high n
  | _ => contradiction

-- Observe the decoded machine and the independently parsed source directly.
-- A fixture instantiates the two parsing equations with proofs by evaluation;
-- readers of the resulting theorem need no candidate graph or source syntax.
noncomputable def observeProgram (source : String) (raw : J) (flag : Bool) (low high : Int64) (n : Nat) :=
  (decodeProgram source raw).toOption.bind fun (_,pc,g) =>
    (trace (poll g flag low high) n pc).map Prod.fst

noncomputable def observeSource (source : String) (flag : Bool) (low high : Int64) (n : Nat) :=
  (Source.parse source).toOption.map fun s => sourceTraceFor s.kind flag low high n

theorem checkedInputTrace (source : String) (raw : J) (s : Source.Parsed) (pc fused : Int)
    (g : Graph) (parsed : Source.parse source = .ok s)
    (decoded : decodeProgram source raw = .ok (s,pc,g)) (valid : validForm s.kind g pc fused = true)
    (flag : Bool) (low high : Int64) (n : Nat) :
    observeProgram source raw flag low high n = observeSource source flag low high n := by
  unfold observeProgram observeSource
  rw [decoded, parsed]
  exact checkedTrace s.kind g pc fused valid flag low high n

private def phaseAction (code : List (Nat × Op)) : Op → Option PollCfg.Action
  | .readResume => some .readResume
  | .writeResume n => do
    let .literal (.label k) ← code.lookup n | none
    if k == -1 then return .fuse
    guard (k ≥ 0)
    return .publish k.toNat
  | .readFlag | .readPayload _ | .readSaved | .writeSaved _ | .signedLess .. | .wrappingAdd .. | .assignLocal .. =>
    some .work
  | _ => some .administrative

private def returnPhase (block : Block) (result : Nat) : Option PollCfg.Exit := do
  match ← block.code.lookup result with
  | .someItem _ => return .yielded
  | .literal (.item none) => return .finished
  | _ => none

private def phaseExit (g : Graph) (b : Block) (isDispatcher : Bool) : Option PollCfg.Exit := do
  match b.exit with
  | .ret n => returnPhase b n
  | .unreachable => none
  | .branch _ y n => return .branch [y,n]
  | .jump target args =>
    let some dest := g[target]? | none
    if let .ret out := dest.exit then
      if dest.code.isEmpty && dest.params == [out] then
        let [x] := args | none
        return ← returnPhase b x
    return .branch [target]
  | .dispatch _ arms =>
    if !isDispatcher then return .branch (arms.map Prod.snd)
    let (.any,idle) :: explicit := arms.reverse | none
    let choices ← explicit.reverse.mapM fun arm => do
      let (.label i,target) := arm | none
      guard (i ≥ 0)
      return (i.toNat,target)
    return .dispatch choices idle

-- Identify the dispatcher through the captured resume value, then connect
-- each actual edge to the phase checker. A missing row fails any incoming
-- edge; the sole-argument return continuation is folded into its predecessor.
def phaseCfg (g : Graph) : Option PollCfg.Cfg := do
  let entry ← g[0]?
  let .jump header [] := entry.exit | none
  let (source,.readResume) :: (_, .writeLocal selector value) :: rest := entry.code | none
  guard (source == value && rest.all fun (_,op) => match op with
    | .literal (.label _) | .writeResume _ => true | _ => false)
  let dispatcher ← g[header]?
  let [(_, .loopHeader), (value, .readLocal slot)] := dispatcher.code | none
  let .dispatch tested _ := dispatcher.exit | none
  guard (slot == selector && tested == value && dispatcher.params.isEmpty)
  let rows := g.zipIdx.map fun (b,i) => do
    let acts ← b.code.mapM (fun inst => phaseAction b.code inst.2)
    let exit ← phaseExit g b (i == header)
    return (⟨if i == 0 then .entry else .fused, acts, exit⟩ : PollCfg.Block)
  return ⟨rows,header⟩

-- Quote JSON as data, without serializing any semantic projection. Building
-- constructor expressions directly avoids elaborating thousands of generic
-- numeric literals and TreeMap insertions in the ordinary json% notation.
private def quoteWireLayer (recur : J → MetaM Expr) (j : J) : MetaM Expr := do
  let jt := mkConst ``J
  match j with
  | .null => return mkConst ``J.null
  | .bool b => return mkApp (mkConst ``J.bool) (toExpr b)
  | .str s => return mkApp (mkConst ``J.str) (toExpr s)
  | .number n => return mkApp (mkConst ``J.number) (toExpr n)
  | .array xs =>
    return mkApp (mkConst ``J.array) (← Meta.mkListLit jt (← xs.mapM recur))
  | .object fs =>
    let pt := mkApp2 (mkConst ``Prod [.zero,.zero]) (mkConst ``String) jt
    let items ← fs.mapM fun (k,v) => do
      return mkApp4 (mkConst ``Prod.mk [.zero,.zero]) (mkConst ``String) jt (toExpr k) (← recur v)
    return mkApp (mkConst ``J.object) (← Meta.mkListLit pt items)

open Elab Term in
elab "placeIRJSON% " raw:str : term => do
  let json ← ofExcept (parseWire raw.getString)
  Nat.rec (motive := fun _ => J → MetaM Expr)
    (fun _ => throwError "wire data exceeds its structural traversal bound")
    (fun _ recur => quoteWireLayer recur) (wireDepth raw.getString) json

private def quotePayload : Payload → Expr
  | .low => mkConst ``Payload.low
  | .high => mkConst ``Payload.high

private def quoteGuard : Guard → Expr
  | .any => mkConst ``Guard.any
  | .label value => mkAppN (mkConst ``Guard.label) #[toExpr value]
  | .hasSaved => mkConst ``Guard.hasSaved

private def quoteScalar (fuel : Nat) : Scalar → MetaM Expr :=
  Nat.rec (motive := fun _ => Scalar → MetaM Expr)
    (fun _ => throwError "decoded scalar exceeds its JSON depth")
    (fun _ recur value => match value with
      | .literal number => pure (mkApp (mkConst ``Scalar.literal) (toExpr number))
      | .captured payload => pure (mkApp (mkConst ``Scalar.captured) (quotePayload payload))
      | .initialSaved => pure (mkConst ``Scalar.initialSaved)
      | .wrappingAdd left right => do
        return mkApp2 (mkConst ``Scalar.wrappingAdd) (← recur left) (← recur right)) fuel

private def quoteOptionalScalar (quote : Scalar → MetaM Expr) : Option Scalar → MetaM Expr
  | none => Meta.mkNone (mkConst ``Scalar)
  | some value => do Meta.mkSome (mkConst ``Scalar) (← quote value)

private def quoteValue (quote : Scalar → MetaM Expr) : Value → MetaM Expr
  | .label n => pure (mkApp (mkConst ``Value.label) (toExpr n))
  | .flag b => pure (mkApp (mkConst ``Value.flag) (toExpr b))
  | .comparison l r => do return mkApp2 (mkConst ``Value.comparison) (← quote l) (← quote r)
  | .payload value => do return mkApp (mkConst ``Value.payload) (← quote value)
  | .item value => do return mkApp (mkConst ``Value.item) (← quoteOptionalScalar quote value)
  | .savedTuple value => do return mkApp (mkConst ``Value.savedTuple) (← quoteOptionalScalar quote value)
  | .unit => pure (mkConst ``Value.unit)

private def quoteOp (quoteValue : Value → MetaM Expr) : Op → MetaM Expr
  | .literal value => do return mkAppN (mkConst ``Op.literal) #[← quoteValue value]
  | .readResume => pure <| mkConst ``Op.readResume
  | .readFlag => pure <| mkConst ``Op.readFlag
  | .readPayload payload => pure <| mkAppN (mkConst ``Op.readPayload) #[quotePayload payload]
  | .readSaved => pure <| mkConst ``Op.readSaved
  | .readLocal slot => pure <| mkAppN (mkConst ``Op.readLocal) #[toExpr slot]
  | .writeLocal slot value => pure <| mkAppN (mkConst ``Op.writeLocal) #[toExpr slot, toExpr value]
  | .assignLocal slot value => pure <| mkAppN (mkConst ``Op.assignLocal) #[toExpr slot, toExpr value]
  | .loopHeader => pure <| mkConst ``Op.loopHeader
  | .writeResume value => pure <| mkAppN (mkConst ``Op.writeResume) #[toExpr value]
  | .writeSaved value => pure <| mkAppN (mkConst ``Op.writeSaved) #[toExpr value]
  | .requireLabel operand label => pure <| mkAppN (mkConst ``Op.requireLabel) #[toExpr operand, toExpr label]
  | .someItem payload => pure <| mkAppN (mkConst ``Op.someItem) #[toExpr payload]
  | .wrapSaved operand => pure <| mkAppN (mkConst ``Op.wrapSaved) #[toExpr operand]
  | .restoreSaved slot operand => pure <| mkAppN (mkConst ``Op.restoreSaved) #[toExpr slot, toExpr operand]
  | .wrappingAdd left right => pure <| mkAppN (mkConst ``Op.wrappingAdd) #[toExpr left, toExpr right]
  | .signedLess left right => pure <| mkAppN (mkConst ``Op.signedLess) #[toExpr left, toExpr right]

private def quoteExit : Exit → MetaM Expr
  | .ret value => pure (mkApp (mkConst ``Exit.ret) (toExpr value))
  | .jump target args => pure (mkApp2 (mkConst ``Exit.jump) (toExpr target) (toExpr args))
  | .branch condition yes no =>
    pure (mkApp3 (mkConst ``Exit.branch) (toExpr condition) (toExpr yes) (toExpr no))
  | .dispatch value arms => do
    let ty := mkApp2 (mkConst ``Prod [.zero, .zero]) (mkConst ``Guard) (mkConst ``Nat)
    let arms ← arms.mapM fun (guard, target) => Meta.mkAppM ``Prod.mk #[quoteGuard guard, toExpr target]
    return mkApp2 (mkConst ``Exit.dispatch) (toExpr value) (← Meta.mkListLit ty arms)
  | .unreachable => pure (mkConst ``Exit.unreachable)

private def quoteGraph (scalarDepth : Nat) (graph : Graph) : MetaM Expr := do
  let ty := mkApp2 (mkConst ``Prod [.zero, .zero]) (mkConst ``Nat) (mkConst ``Op)
  let quote := quoteOp (quoteValue (quoteScalar scalarDepth))
  let blocks ← graph.mapM fun block => do
    let code ← block.code.mapM fun (dest, op) => do
      Meta.mkAppM ``Prod.mk #[toExpr dest, ← quote op]
    return mkApp3 (mkConst ``Block.mk) (toExpr block.params) (← Meta.mkListLit ty code)
      (← quoteExit block.exit)
  Meta.mkListLit (mkConst ``Block) blocks

private def quoteYieldExpr (fuel : Nat) : YieldExpr → MetaM Expr :=
  Nat.rec (motive := fun _ => YieldExpr → MetaM Expr)
    (fun _ => throwError "decoded yield expression exceeds its source length")
    (fun _ recur value => match value with
      | .literal number => pure (mkApp (mkConst ``YieldExpr.literal) (toExpr number))
      | .low => pure (mkConst ``YieldExpr.low)
      | .high => pure (mkConst ``YieldExpr.high)
      | .wrappingAdd left right => do
        return mkApp2 (mkConst ``YieldExpr.wrappingAdd) (← recur left) (← recur right)) fuel

private def quoteYieldBody (fuel : Nat) : YieldBody → MetaM Expr :=
  let quote := quoteYieldExpr fuel
  Nat.rec (motive := fun _ => YieldBody → MetaM Expr)
    (fun _ => throwError "decoded yield body exceeds its source length")
    (fun _ recur value => match value with
      | .done => pure (mkConst ``YieldBody.done)
      | .emit expr => do return mkApp (mkConst ``YieldBody.emit) (← quote expr)
      | .seq first rest => do return mkApp2 (mkConst ``YieldBody.seq) (← recur first) (← recur rest)
      | .branch yes no => do return mkApp2 (mkConst ``YieldBody.branch) (← recur yes) (← recur no)) fuel

private def quoteForm (fuel : Nat) : Source.Form → MetaM Expr
  | .finite body => do return mkApp (mkConst ``Source.Form.finite) (← quoteYieldBody fuel body)
  | .periodic body => do return mkApp (mkConst ``Source.Form.periodic) (← quoteYieldBody fuel body)
  | .counted threshold stride =>
    pure (mkApp2 (mkConst ``Source.Form.counted) (toExpr threshold) (toExpr stride))
  | .tally stride => pure (mkApp (mkConst ``Source.Form.tally) (toExpr stride))
  | .bounded threshold stride =>
    pure (mkApp2 (mkConst ``Source.Form.bounded) (toExpr threshold) (toExpr stride))

-- Quote decoded values directly as typed constructor terms.
open Elab Term in
elab "generatorInput% " source:str raw:str : term => do
  let (parsed, pc, graph) ← match decode source.getString raw.getString with
    | .ok v => pure v
    | .error e => throwError "invalid generator certificate input: {e}"
  let form ← quoteForm (source.getString.length + 1) parsed.kind
  let sourceTerm := mkApp2 (mkConst ``Source.Parsed.mk) (toExpr parsed.name) form
  let graphTerm ← quoteGraph (wireDepth raw.getString) graph
  let target ← Meta.mkAppM ``Prod.mk #[toExpr pc, graphTerm]
  Meta.mkAppM ``Prod.mk #[sourceTerm, target]

-- The source's token list, computed while elaborating. Proofs check it against
-- `Source.tokenize` in the kernel (`decide`); see `Source.parse_of_tokens`.
open Elab Term in
elab "sourceTokens% " source:str : term => do
  match Source.tokenize source.getString with
  | .ok tokens => return toExpr tokens
  | .error e => throwError "invalid generator source: {e}"


end Vesper.Generator.Intake
