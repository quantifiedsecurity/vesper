import ExtractorInput

/-! Validate the selected functions and their call and control-flow edges
    against the original PlaceIR type tables. This pass checks call closure
    and signatures, whole output places, entry and jump arguments, return
    types and word literals. It does not reconstruct SSA dominance or
    validate the layout of user-defined constructors. -/
namespace Vesper.Generator.OwnedIR.Validation
open Intake (J obj str arr)

private abbrev R := Except String

private def ensure (cond : Bool) (why : String) : R Unit :=
  unless cond do throw why

private def nonnegativeLimit (ty : J) : R Nat := do
  let .object [("Named", .array [.str name, .array []])] := ty | throw "non-word literal"
  let (width, signed) ← match name with
    | "u8" => pure (WordWidth.bits8, false)
    | "u16" => pure (WordWidth.bits16, false)
    | "u32" => pure (WordWidth.bits32, false)
    | "u64" => pure (WordWidth.bits64, false)
    | "i8" => pure (WordWidth.bits8, true)
    | "i16" => pure (WordWidth.bits16, true)
    | "i32" => pure (WordWidth.bits32, true)
    | "i64" => pure (WordWidth.bits64, true)
    | _ => throw "non-word literal"
  return 2 ^ (if signed then width.bits - 1 else width.bits)

private def valueType (table : J) (reg : Nat) : R J := obj table (toString reg)

private def validateCall (functions locals values : J) (program : Program)
    (callee : String) (args : List Arg) (ty : J) : R Unit := do
  let some body := program.lookup callee | throw "callee outside the selected program"
  let row ← obj functions callee
  let params ← obj row "params" >>= arr
  ensure ((← obj row "result") == ty) "wrong call result type"
  ensure ((← obj (← obj row "effects") "instances" >>= arr).isEmpty) "fallible callee"
  ensure (args.map Arg.access == body.params.map Prod.snd && args.length == params.length)
    "signature mismatch"
  for (arg, param) in args.zip params do
    let formal ← obj param "ty"
    ensure ((← valueType values arg.value) == formal) "wrong argument type"
    if arg.access == .inoutArg then
      let some (place, []) := arg.place | throw "missing whole mutable output place"
      ensure ((← obj locals place) == formal) "wrong output place type"

private def validateEdge (body : Function) (values : J) (target : Nat) (args : List Nat) :
    R Unit := do
  let some block := body.blocks[target]? | throw "unknown block"
  ensure (args.length == block.params.length) "edge arity"
  for (arg, param) in args.zip block.params do
    ensure ((← valueType values arg) == (← valueType values param)) "edge type"

private def validateFunction (functions : J) (program : Program) (body : Function) : R Unit := do
  let row ← obj functions body.name
  let values ← obj row "values"
  let locals ← obj row "locals"
  let params ← obj row "params" >>= arr
  for param in params do
    ensure ((← obj locals (← obj param "name" >>= str)) == (← obj param "ty")) "parameter type"
  validateEdge body values 0 []
  let blocks ← obj row "blocks" >>= arr
  ensure (blocks.length == body.blocks.length) "block count"
  for (block, wire) in body.blocks.zip blocks do
    let rows ← obj wire "instructions" >>= arr
    ensure (decide (block.code.length ≤ rows.length)) "missing instructions"
    for ((dest, inst), encoded) in block.code.zip rows do
      let ty ← valueType values dest
      ensure ((← obj encoded "ty") == ty) "destination type"
      match inst with
      | .word _ =>
        let literal ← obj (← obj encoded "op") "Constant"
        if let .ok (.number (.ofNat n)) := obj literal "Int" then
          ensure (decide (n < (← nonnegativeLimit ty))) "positive literal out of range"
      | .read _ (place, []) =>
        ensure ((← obj locals place) == ty) "read type"
      | .call callee args => validateCall functions locals values program callee args ty
      | _ => pure ()
    match block.exit with
    | .ret value => ensure ((← valueType values value) == (← obj row "result")) "return type"
    | .jump pc args => validateEdge body values pc args
    | .branch _ yes no =>
      validateEdge body values yes []
      validateEdge body values no []
    | .dispatch reg arms =>
      let _ ← valueType values reg
      ensure (!arms.isEmpty) "empty dispatch"
      for (_, target) in arms do validateEdge body values target []

def checkedInput (names : List String) (tree : J) : R Program := do
  ensure (!names.isEmpty && names.eraseDups.length == names.length) "empty or duplicate selector"
  let functions ← obj tree "functions"
  let program ← decodeProgram ticketPatternDepth names tree
  for (_, body) in program do validateFunction functions program body
  return program

theorem input_decoded {names : List String} {tree : J} {program : Program}
    (checked : checkedInput names tree = .ok program) :
    decodeProgram ticketPatternDepth names tree = .ok program := by
  simp only [checkedInput] at checked
  cases e : decodeProgram ticketPatternDepth names tree with
  | error _ =>
    simp only [e, Bind.bind, Except.bind] at checked
    split at checked <;> first | contradiction | split at checked <;> contradiction
  | ok actual =>
    simp only [e, Bind.bind, Except.bind, Pure.pure, Except.pure] at checked
    split at checked <;> try contradiction
    split at checked <;> try contradiction
    split at checked <;> try contradiction
    exact checked

/-- Every validated input inherits the model's simulation in both directions. -/
theorem checked_invocation_iff {names : List String} {tree : J} {program : Program}
    (checked : checkedInput names tree = .ok program) (fuel : Nat) (name : String)
    (args : List Value) (watch : String → String → Bool) (outcome : Option Result) :
    Vesper.ExtractorSoundness.invokeInput tree names fuel name args watch = .ok outcome ↔
      Vesper.ExtractorSoundness.invokeEmitted program fuel name args watch = outcome :=
  Vesper.ExtractorSoundness.invocation_checked_iff (input_decoded checked) fuel name args watch outcome

/- Negative controls use a complete one-instruction function. The positive
   boundary test keeps a malformed test harness from masking rejection. -/
private def byteFunction (op : J) : J :=
  let byte := J.object [("Named", .array [.str "u8", .array []])]
  let inst := J.object [("dest", .number 0), ("fallible", .bool false), ("op", op), ("ty", byte)]
  let block := J.object [("params", .array []), ("instructions", .array [inst]),
    ("terminator", .object [("Return", .number 0)])]
  let row := J.object [("name", .str "readByte"), ("params", .array []),
    ("effects", .object [("tail", .null), ("instances", .array [])]),
    ("values", .object [("0", byte)]), ("locals", .object []), ("result", byte),
    ("blocks", .array [block])]
  .object [("functions", .object [("readByte", row)])]

private def byteLiteral (n : Int) : J :=
  byteFunction (.object [("Constant", .object [("Int", .number n)])])

private def danglingCall : J :=
  byteFunction (.object [("Call", .object [("callee", .str "missing"), ("args", .array []),
    ("types", .array []), ("capability", .null)])])

theorem largest_byte_accepted :
    checkedInput ["readByte"] (byteLiteral 255) =
      .ok [("readByte", ⟨"readByte", [], [⟨[], [(0, .word 255)], .ret 0⟩]⟩)] := rfl

theorem oversized_byte_rejected :
    checkedInput ["readByte"] (byteLiteral 256) = .error "positive literal out of range" := rfl

theorem dangling_call_rejected :
    checkedInput ["readByte"] danglingCall = .error "callee outside the selected program" := rfl

#print axioms checked_invocation_iff
#print axioms largest_byte_accepted
#print axioms oversized_byte_rejected
#print axioms dangling_call_rejected

end Vesper.Generator.OwnedIR.Validation
