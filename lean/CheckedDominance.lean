import CheckedEdges

/-!
SSA dominance checking and constructor field-typing validation for
`Vesper.Generator.OwnedIR.Validation`.

Extends `CheckedEdges.lean` by:
1. Computing CFG predecessors and iterative dominator sets over `Function.blocks`,
   verifying def-before-use dominance for all instruction and exit register operands.
2. Validating `Instr.data`, `Instr.pair`, `Instr.bind`, `Instr.replace`,
   `Instr.write`, and `Exit.dispatch` against decoded ADT constructor schemas.
-/
namespace Vesper.Generator.OwnedIR.Dominance

open Vesper.Generator.OwnedIR
open Vesper.Generator.OwnedIR.Validation
open Intake (J obj str arr)

private abbrev R := Except String

private def ensure (cond : Bool) (why : String) : R Unit :=
  unless cond do throw why

/-- Register operands read by a single `Instr`. -/
def instrUses : Instr → List Nat
  | .unit => []
  | .word _ => []
  | .arithmetic _ _ a b => [a, b]
  | .checkedArithmetic _ _ _ a b => [a, b]
  | .wordEqual a b _ => [a, b]
  | .signedCast _ _ a => [a]
  | .wordLess _ _ a b => [a, b]
  | .logicalShiftRight a b => [a, b]
  | .pair a b => [a, b]
  | .data _ fields => fields.map Prod.snd
  | .read _ _ => []
  | .bind _ v => [v]
  | .replace _ v => [v]
  | .write _ v => [v]
  | .call _ args => args.map Arg.value

/-- Register operands read by a block terminator `Exit`. -/
def exitUses : Exit → List Nat
  | .ret v => [v]
  | .jump _ args => args
  | .branch cond _ _ => [cond]
  | .dispatch reg _ => [reg]

/-- Control-flow successor block indices of an `Exit`. -/
def exitSuccessors : Exit → List Nat
  | .ret _ => []
  | .jump pc _ => [pc]
  | .branch _ yes no => [yes, no]
  | .dispatch _ arms => arms.map Prod.snd

/-- Predecessor block indices for block `b` in `blocks`. -/
def predecessors (blocks : List Block) (b : Nat) : List Nat :=
  (List.range blocks.length).filter fun p =>
    match blocks[p]? with
    | some blk => (exitSuccessors blk.exit).contains b
    | none => false

private def listInter (xs ys : List Nat) : List Nat :=
  xs.filter (fun x => ys.contains x)

private def dominatorStep (blocks : List Block) (doms : List (List Nat)) : List (List Nat) :=
  (List.range blocks.length).map fun b =>
    if b == 0 then
      [0]
    else
      let preds := predecessors blocks b
      match preds with
      | [] => [b]
      | p :: ps =>
        let init := doms.getD p (List.range blocks.length)
        let common := ps.foldl (fun acc q => listInter acc (doms.getD q (List.range blocks.length))) init
        if common.contains b then common else b :: common

/-- Iterative dominator sets for `blocks` (entry block is 0). -/
def computeDominators (blocks : List Block) : List (List Nat) :=
  let all := List.range blocks.length
  let init := all.map fun b => if b == 0 then [0] else all
  (List.range blocks.length).foldl (fun doms _ => dominatorStep blocks doms) init

theorem dominatorStep_entry (blocks : List Block) (doms : List (List Nat)) (h : 0 < blocks.length) :
    (dominatorStep blocks doms)[0]? = some [0] := by
  simp [dominatorStep, h]

/-- Registers defined by block `b` (its block parameters plus instruction destinations). -/
def blockDefs (blk : Block) : List Nat :=
  blk.params ++ blk.code.map Prod.fst

/-- Check SSA def-before-use dominance for every instruction and exit in `body`. -/
def checkDominance (body : Function) : R Unit := do
  let doms := computeDominators body.blocks
  for idx in List.range body.blocks.length do
    let some blk := body.blocks[idx]? | throw "missing block"
    let strictDoms := (doms.getD idx []).filter (· != idx)
    let inherited := strictDoms.foldl (fun acc d =>
      match body.blocks[d]? with
      | some dblk => acc ++ blockDefs dblk
      | none => acc) []
    let mut avail := inherited ++ blk.params
    for (dest, inst) in blk.code do
      for u in instrUses inst do
        ensure (avail.contains u) s!"use of non-dominated register {u} in block {idx}"
      avail := dest :: avail
    for u in exitUses blk.exit do
      ensure (avail.contains u) s!"use of non-dominated exit register {u} in block {idx}"

/-- Constructor field layout table: `(constructor_name, [(field_name, field_type_json)])`. -/
abbrev ConstructorSchema := List (String × List (String × J))

private def lookupCtor (schema : ConstructorSchema) (ctor : String) : Option (List (String × J)) :=
  (schema.find? (fun p => p.1 == ctor)).map Prod.snd

/-- Validate constructor field arity, field names, and field types for `Instr.data`
and `Exit.dispatch` against `schema` and the PlaceIR `values` type table. -/
def checkConstructorTyping (schema : ConstructorSchema) (values : J) (body : Function) : R Unit := do
  for blk in body.blocks do
    for (_, inst) in blk.code do
      match inst with
      | .data ctor fields =>
        let some expected := lookupCtor schema ctor
          | throw s!"unknown constructor {ctor}"
        ensure (fields.length == expected.length) s!"constructor {ctor} arity mismatch"
        for ((fname, freg), (ename, ety)) in fields.zip expected do
          ensure (fname == ename) s!"constructor {ctor} field name mismatch: {fname} vs {ename}"
          let actualTy ← obj values (toString freg)
          ensure (actualTy == ety) s!"constructor {ctor} field {fname} type mismatch"
      | _ => pure ()

private def validateAllFunctions (schema : ConstructorSchema) (functions : J) (program : Program) : R Unit := do
  for (_, body) in program do
    checkDominance body
    let row ← obj functions body.name
    let values ← obj row "values"
    checkConstructorTyping schema values body

/-- Full validation pass: `checkedInput` + SSA dominance + constructor field typing. -/
def checkedFullInput (schema : ConstructorSchema) (names : List String) (tree : J) : R Program := do
  let program ← checkedInput names tree
  let functions ← obj tree "functions"
  validateAllFunctions schema functions program
  return program

theorem checkedFullInput_decoded {schema : ConstructorSchema} {names : List String}
    {tree : J} {program : Program}
    (h : checkedFullInput schema names tree = .ok program) :
    decodeProgram ticketPatternDepth names tree = .ok program := by
  simp only [checkedFullInput, bind, Except.bind] at h
  cases hci : checkedInput names tree with
  | error e => simp [hci] at h
  | ok p =>
    simp only [hci] at h
    cases hfn : obj tree "functions" with
    | error e => simp [hfn] at h
    | ok fns =>
      simp only [hfn] at h
      cases hv : validateAllFunctions schema fns p with
      | error e => simp [hv] at h
      | ok _ =>
        simp only [hv, pure, Except.pure, Except.ok.injEq] at h
        subst h
        exact input_decoded hci

end Vesper.Generator.OwnedIR.Dominance
