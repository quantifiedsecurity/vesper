import Lean

/-! Read the elaborated propositions from the production scanner generator.
Only the total mathematical-integer operations and classical propositional
connectives below have Vesper translations. Unknown terms fail the entire
translation of that declaration. No proof terms are inspected. -/
namespace Vesper.ScannerVCExport
open Lean Meta Elab Command

-- The scanner's symbolic Boolean observations are Lean Prop variables.
-- A Vesper bool quantifier covers precisely their two truth values.
theorem boolean_observations (P : Prop → Prop) :
    (∀ p : Prop, P p) ↔ (∀ b : Bool, P (b = true)) := by
  constructor
  · intro h b
    exact h _
  · intro h p
    by_cases hp : p
    · simpa [hp] using h true
    · simpa [hp] using h false

-- Lean defaults an equation between two unsigned literals to Nat when
-- neither side has an Int variable. Both literals embed exactly into Int.
theorem literal_equality (a b : Nat) : (a = b) ↔ ((a : Int) = (b : Int)) := by omega

private abbrev Names := List (FVarId × String)
private inductive Precedence where
  | implication | disjunction | conjunction | comparison | arithmetic | prefix | atom
  deriving Ord, BEq

private structure Term where
  text : String
  precedence : Precedence

private abbrev Translation := Except String Term
private def atom (s : String) : Term := ⟨s, .atom⟩
private def group (parent : Precedence) (allowEqual : Bool) (t : Term) :=
  match compare t.precedence parent with
  | .gt => t.text
  | .eq => if allowEqual then t.text else "(" ++ t.text ++ ")"
  | .lt => "(" ++ t.text ++ ")"
private def unary (op : String) (x : Term) : Term := ⟨op ++ group .prefix false x, .prefix⟩
private def binary (op : String) (left right : Term) : Term :=
  let prec : Precedence := match op with
    | "==>" => .implication | "||" => .disjunction | "&&" => .conjunction
    | "+" | "-" => .arithmetic | _ => .comparison
  let leftAssociative := prec != .implication && prec != .comparison
  ⟨group prec leftAssociative left ++ " " ++ op ++ " " ++ group prec false right, prec⟩

-- The goal is in an elaborated, fixed-type signature. Reject implicit
-- instances other than the ordinary Int ones at every overloaded operation.
private def translateLayer (names : Names) (recur : Expr → MetaM Translation)
    (value : Expr) : MetaM Translation := do
  let e := value.consumeMData
  if let .fvar id := e then
    return (names.lookup id).elim (.error "untranslated proof or variable") (Except.ok ∘ atom)
  if e.isConstOf ``True then return .ok (atom "true")
  if e.isConstOf ``False then return .ok (atom "false")
  if let .forallE _ a b _ := e then
    if b.hasLooseBVars || !(← isProp a) then return .error "dependent or higher-order quantifier"
    return binary "==>" <$> (← recur a) <*> (← recur b)
  let name := e.getAppFn.constName?.getD .anonymous
  let args := e.getAppArgs
  let int := mkConst ``Int
  if name == ``OfNat.ofNat && args.size == 3 && args[0]! == int then
    let some n := args[1]!.rawNatLit? | return .error "nonliteral integer"
    let expected := mkIntLit n
    if !(← isDefEq e expected) then return .error "nonstandard integer literal"
    return .ok (atom (toString n))
  if name == ``Not && args.size == 1 then
    return unary "!" <$> (← recur args[0]!)
  if name == ``Neg.neg && args.size == 3 && args[0]! == int then
    let expected ← mkAppM ``Neg.neg #[args[2]!]
    if !(← isDefEq expected e) then return .error "nonstandard negation"
    return unary "-" <$> (← recur args[2]!)
  let ops := [(``And, "&&"), (``Or, "||"), (``Eq, "=="), (``Ne, "!="), (``LT.lt, "<"),
              (``LE.le, "<="), (``GT.gt, ">"), (``GE.ge, ">="), (``HAdd.hAdd, "+"), (``HSub.hSub, "-")]
  let some op := ops.lookup name | return .error s!"unsupported constant {name}"
  if args.size < 2 then return .error "partial application"
  let a := args[args.size - 2]!
  let b := args[args.size - 1]!
  let expected ← mkAppM name #[a, b]
  if !(← isDefEq expected e) then return .error s!"nonstandard instance for {name}"
  if (name == ``Eq || name == ``Ne) && (← inferType a) == mkConst ``Nat then
    let some na ← getNatValue? a | return .error "nonliteral Nat comparison"
    let some nb ← getNatValue? b | return .error "nonliteral Nat comparison"
    unless (← isDefEq a (mkNatLit na)) && (← isDefEq b (mkNatLit nb)) do
      return .error "nonstandard Nat literals"
    return .ok (binary op (atom (toString na)) (atom (toString nb)))
  if name == ``And || name == ``Or then
    unless (← isProp a) && (← isProp b) do return .error "non-propositional operand"
  else
    unless (← isDefEq (← inferType a) int) && (← isDefEq (← inferType b) int) do
      return .error s!"non-Int operand of {name}"
  return binary op <$> (← recur a) <*> (← recur b)

private def term (names : Names) (value : Expr) : MetaM Translation :=
  Nat.rec (motive := fun _ => Expr → MetaM Translation)
    (fun _ => pure (.error "expression exceeds its structural traversal bound"))
    (fun _ recur => translateLayer names recur) value.sizeWithoutSharing value

private def exportType (name : String) (ty : Expr) : MetaM Json := do
  forallTelescope ty fun xs goal => do
    let mut names : Names := []
    let mut params := #[]
    let mut premises := #[]
    for x in xs do
      let domain ← inferType x
      if domain == mkConst ``Int || domain == mkSort .zero then
        let localName := "x" ++ toString params.size
        names := (x.fvarId!, localName) :: names
        params := params.push (localName ++ ":" ++ (if domain == mkConst ``Int then "Int" else "bool"))
      else if ← isProp domain then
        match ← term names domain with
        | .ok p => premises := premises.push p.text
        | .error err => return Json.mkObj [("name", toJson name), ("unsupported", toJson err)]
      else return Json.mkObj [("name", toJson name), ("unsupported", toJson "unsupported parameter type")]
    match ← term names goal with
    | .error err => return Json.mkObj [("name", toJson name), ("unsupported", toJson err)]
    | .ok g => return Json.mkObj [("name", toJson name), ("parameters", toJson params),
        ("requires", toJson premises), ("ensures", toJson g.text)]

elab "#export_scanner_vc " id:ident : command => do
  let decl ← resolveGlobalConstNoOverload id
  let info ← getConstInfo decl
  let row ← liftTermElabM <| exportType id.getId.toString info.type
  IO.println row.compress

end Vesper.ScannerVCExport
