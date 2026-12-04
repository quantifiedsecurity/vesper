
namespace Vesper.CheckerLiveTrace

open CompilerDeclarationTraversal CompilerDeclarationTraversal.CheckerInput CheckerCalleeExecution

-- Concrete observations from c_decl and c_next include named fields of the
-- declaration and token. The last two bits record actual validator returns.
structure Row where
  start : Nat
  stop : Nat
  body : Nat
  afterBody : Nat
  nameStart : Nat
  nameEnd : Nat
  mode : Int
  nameKind : Int
  kind : DeclKind
  reserved : Bool
  validated : Bool
  deriving DecidableEq

structure Subject where
  bytes : List Nat
  first : Row
  rest : List Row
  budget : Bool
  digest : Bool

namespace Subject

private def rows (c : Subject) := c.first :: c.rest

private noncomputable def readRows (cursor : Int) (initial : Nat) : List Row → Option (Option Row)
  | [] => if cursor = initial then some none else none
  | r :: rs =>
    if cursor = initial ∨ cursor = r.start then some (some r)
    else readRows cursor r.stop rs

private def wordOffsets := 2 ^ 64

private noncomputable def input (c : Subject) : CheckerInput Row :=
  { read := fun i => readRows i 0 c.rows
    start := fun r => r.start
    stop := fun r => r.stop
    decode := fun i => (c.rows.find? (fun r => i == (r.start : Int))).getD c.first
    kind := Row.kind
    afterBody := fun r => r.afterBody
    initial := fun _ => false
    bytes := fun i => ((c.bytes[i]?).map (· + 1)).getD 0
    maxIndex := wordOffsets - 1
    nameStart := fun r => ⟨r.nameStart % wordOffsets, by exact Nat.mod_lt _ (by decide)⟩
    nameEnd := fun r => ⟨r.nameEnd % wordOffsets, by exact Nat.mod_lt _ (by decide)⟩ }

private def leaves (c : Subject) : Leaves Row where
  budget := c.budget
  digest := c.digest
  reserved := Row.reserved
  function := fun r => decide (r.kind = .function) && r.validated
  fields := fun off named r => decide (r.kind = .structureDecl) && named && (off == (r.afterBody : Int)) && r.validated
  variants := fun off r => decide (r.kind = .enumeration) && (off == (r.afterBody : Int)) && r.validated

-- Every member of the observed projection is compared, including the
-- declaration, field-validation arguments and the three ordered root passes.
inductive Seen where
  | reserved (r : Row) | function (r : Row) | fields (off : Int) (named : Bool) (r : Row)
  | variants (off : Int) (r : Row) | declPass | adtPass | fnPass
  deriving DecidableEq

private def seen : Completion Row → Seen
  | .declPass => .declPass
  | .adtPass => .adtPass
  | .fnPass => .fnPass
  | .call (.reserved r) => .reserved r
  | .call (.function r) => .function r
  | .call (.fields off named r) => .fields off named r
  | .call (.variants off r) => .variants off r

noncomputable def observed (c : Subject) (driver : Driver) : Option (Int × List Seen) := do
  let (result, trace) ← run c.input c.leaves (c.bytes.length+1) driver false
  return (result, trace.map seen)

end Subject
end Vesper.CheckerLiveTrace
