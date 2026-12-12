import KernelReceiptStream
import KernelReceipt.RUP
import Lean.Data.Json

/-! An independent bridge for the three-input Boolean guards used in
    vesper-cert. The executable body and the equality after @verify are
    parsed separately. The verifier uses truth tables and control-flow
    joins, so neither the node IDs nor the topology of either subgraph
    need coincide with the syntax tree. -/
namespace Vesper.ComaTranslation.GuardSource
open Kernel Kernel.Obligation

abbrev Tokens := List String

private def flush (word : List Char) (out : Tokens) :=
  if word.isEmpty then out else String.ofList word.reverse :: out

-- Scan adjacent punctuation as one token. Spaced half-operators and
-- unknown characters cannot be silently removed or joined.
private def scan (word : List Char) (out : Tokens) : List Char → Option Tokens
  | [] => some (flush word out).reverse
  | '-' :: '>' :: cs => scan [] ("->" :: flush word out) cs
  | '=' :: '=' :: cs => scan [] ("==" :: flush word out) cs
  | '&' :: '&' :: cs => scan [] ("&&" :: flush word out) cs
  | '|' :: '|' :: cs => scan [] ("||" :: flush word out) cs
  | c :: cs =>
    if c.isWhitespace then scan [] (flush word out) cs
    else if c.isAlphanum || c == '_' then scan (c :: word) out cs
    else if "(){}:,!".toList.contains c then scan [] (String.singleton c :: flush word out) cs
    else none

structure Sections where
  signature : Tokens
  assertion : Tokens
  body : Tokens
  deriving DecidableEq

private def marker := "// @verify "

-- Accept just one complete public function. Ordinary introductory
-- line comments are harmless. A directive before the header, executable
-- code on the annotation line or any trailing declaration is rejected.
def lex (text : String) : Option Sections := do
  let lines := (text.splitOn "\n").dropWhile fun s =>
    s.trimAscii.isEmpty || (s.startsWith "//" && !s.contains '@')
  let header := lines.takeWhile (fun s => !s.startsWith marker)
  let ann :: body := lines.drop header.length | none
  let sig ← scan [] [] (String.intercalate "\n" header).toList
  let post ← scan [] [] (ann.drop marker.length).toString.toList
  let code ← scan [] [] (String.intercalate "\n" body).toList
  return ⟨sig, post, code⟩

inductive Slot where
  | first | second | third
  deriving DecidableEq

def Slot.read (a b c : α) : Slot → α
  | .first => a
  | .second => b
  | .third => c

structure Signature where
  name : String
  first : String
  second : String
  third : String
  deriving DecidableEq

def Signature.atSlot (d : Signature) := Slot.read d.first d.second d.third

private def identifier (s : String) : Bool :=
  s.toList.head?.any Char.isLower && s.toList.all (fun c => c.isAlphanum || c == '_') &&
  !["fn", "pub", "bool", "true", "false", "if", "else", "result", "ensures",
    "let", "mut", "match", "in", "inout", "return", "mod", "for", "while", "loop",
    "with", "impl", "eff", "effect", "self", "state", "copy", "out", "affine",
    "linear", "handle", "struct", "sink", "enum"].contains s

def Signature.allowed (d : Signature) : Bool :=
  [d.name, d.first, d.second, d.third].all identifier &&
    d.first != d.second && d.first != d.third && d.second != d.third

def Signature.tokens (d : Signature) : Tokens :=
  ["pub", "fn", d.name, "(", d.first, ":", "bool", ",", d.second, ":", "bool", ",",
    d.third, ":", "bool", ")", "->", "bool"]

inductive Expr where
  | argument (index : Slot)
  | literal (value : Bool)
  | group (x : Expr)
  | neg (x : Expr)
  | both (x y : Expr)
  | either (x y : Expr)
  deriving DecidableEq

namespace Expr

def run (a b c : Bool) : Expr → Bool
  | .argument slot => slot.read a b c
  | .literal v => v
  | .group x => x.run a b c
  | .neg x => !(x.run a b c)
  | .both x y => if x.run a b c then y.run a b c else false
  | .either x y => if x.run a b c then true else y.run a b c

def tokens (d : Signature) : Expr → Tokens
  | .argument slot => [d.atSlot slot]
  | .literal v => [if v then "true" else "false"]
  | .group x => ["("] ++ x.tokens d ++ [")"]
  | .neg x => "!" :: x.tokens d
  | .both x y => x.tokens d ++ ["&&"] ++ y.tokens d
  | .either x y => x.tokens d ++ ["||"] ++ y.tokens d

-- Check the grammar independently of the parser. Otherwise a printed
-- token list alone would not rule out changing precedence or grouping.
private def disjunction := 0
private def conjunction := 1
private def prefixOp := 2

def legal (minPrec : Nat) : Expr → Bool
  | .argument _ | .literal _ => true
  | .group x => x.legal disjunction
  | .neg x => x.legal prefixOp
  | .both x y => minPrec ≤ conjunction && x.legal conjunction && y.legal prefixOp
  | .either x y => minPrec ≤ disjunction && x.legal disjunction && y.legal conjunction

private def leaf (d : Signature) (t : String) : Option Expr :=
  if t == d.first then some (.argument .first)
  else if t == d.second then some (.argument .second)
  else if t == d.third then some (.argument .third)
  else if t == "true" then some (.literal true)
  else if t == "false" then some (.literal false)
  else none

-- The rightmost top-level operator produces a left-associative tree.
private def lastOperator (op : String) (ts : Tokens) : Option Nat := Id.run do
  let mut depth := 0
  let mut last := none
  for t in ts, i in [:ts.length] do
    if t == "(" then depth := depth + 1
    else if t == ")" then depth := depth - 1
    else if t == op && depth == 0 then last := some i
  return last

private def parse (d : Signature) : Nat → Tokens → Option Expr
  | 0, _ => none
  | fuel + 1, ts => do
    if let some i := lastOperator "||" ts then
      return .either (← parse d fuel (ts.take i)) (← parse d fuel (ts.drop (i+1)))
    if let some i := lastOperator "&&" ts then
      return .both (← parse d fuel (ts.take i)) (← parse d fuel (ts.drop (i+1)))
    match ts with
    | [t] => leaf d t
    | "!" :: rest => return .neg (← parse d fuel rest)
    | "(" :: rest => return .group (← parse d fuel rest.dropLast)
    | _ => none

def read (d : Signature) (ts : Tokens) : Option Expr := parse d ts.length ts

end Expr

structure Declaration where
  signature : Signature
  expected : Expr
  condition : Expr
  yes : Expr
  no : Expr

def Declaration.result (d : Declaration) (a b c : Bool) : Bool :=
  if d.condition.run a b c then d.yes.run a b c else d.no.run a b c

def Declaration.contract (d : Declaration) : Prop :=
  ∀ a b c, d.result a b c = d.expected.run a b c

def Declaration.sections (d : Declaration) : Sections :=
  let showExpr := Expr.tokens d.signature
  ⟨d.signature.tokens, ["ensures", "result", "=="] ++ showExpr d.expected,
    ["{", "if"] ++ showExpr d.condition ++ ["{"] ++ showExpr d.yes ++
      ["}", "else", "{"] ++ showExpr d.no ++ ["}", "}"]⟩

def Declaration.legal (d : Declaration) : Bool :=
  -- The RHS of result == ... must bind more tightly than equality.
  -- A bare conjunction here would change the outermost operator.
  d.signature.allowed && d.expected.legal Expr.prefixOp &&
    [d.condition, d.yes, d.no].all (Expr.legal Expr.disjunction)

-- Build a candidate, then check ALL consumed tokens against the grammar.
-- Header and separator positions used here are never trusted on their own.
private def candidate (s : Sections) : Option Declaration := do
  let ["pub", "fn", name, "(", a, ":", "bool", ",", b, ":", "bool", ",",
       c, ":", "bool", ")", "->", "bool"] := s.signature | none
  let d : Signature := ⟨name, a, b, c⟩
  let "ensures" :: "result" :: "==" :: post := s.assertion | none
  let "{" :: "if" :: code := s.body | none
  let cond := code.takeWhile (· != "{")
  let "{" :: branches := code.drop cond.length | none
  let yes := branches.takeWhile (· != "}")
  let "}" :: "else" :: "{" :: rest := branches.drop yes.length | none
  let no := rest.takeWhile (· != "}")
  return ⟨d, ← Expr.read d post, ← Expr.read d cond, ← Expr.read d yes, ← Expr.read d no⟩

def decode (text : String) : Option Declaration := do
  let s ← lex text
  let d ← candidate s
  if d.legal && decide (s = d.sections) then return d else none

theorem decode_sound {text : String} {d : Declaration} (ok : decode text = some d) :
    lex text = some d.sections ∧ d.legal = true := by
  unfold decode at ok
  obtain ⟨s, hs, next⟩ := Option.bind_eq_some_iff.mp ok
  obtain ⟨parsed, _, result⟩ := Option.bind_eq_some_iff.mp next
  split at result
  · rename_i exactTokens
    simp only [Bool.and_eq_true, decide_eq_true_eq] at exactTokens
    have same : parsed = d := Option.some.inj result
    subst d
    exact ⟨hs.trans (congrArg some exactTokens.2), exactTokens.1⟩
  · contradiction

-- The three input nodes have declaration order, without any chosen
-- label mapping supplied by the producer. Every valuation extends to
-- a kernel assignment. No independent truth assumption is needed for
-- auxiliary atoms, since the checker establishes both guards on it.
private def assignment (a b c : Bool) : Assignment
  | 0 => a
  | 1 => b
  | 2 => c
  | _ => false

-- Evaluate shared graphs once per node instead of expanding a tree.
private def lookup (vs : Array Bool) (i : Nat) := vs[i]?.getD false

private def evaluatePrefix (q : Goal) (σ : Assignment) : Nat → Array Bool
  | 0 => #[]
  | n + 1 =>
    let vs := evaluatePrefix q σ n
    vs.push ((q.nodes[n]?.getD .atom).value n σ (lookup vs))

private theorem prefix_size (q : Goal) (σ : Assignment) (n : Nat) :
    (evaluatePrefix q σ n).size = n := by
  induction n <;> simp_all [evaluatePrefix]

private theorem prefix_correct (q : Goal) (σ : Assignment) (n : Nat) :
    lookup (evaluatePrefix q σ n) = fun i => if i < n then evaluate q σ i else false := by
  induction n with
  | zero => funext i; simp [lookup, evaluatePrefix]
  | succ n ih =>
    funext i
    have prior := congrFun ih i
    simp only [lookup] at prior
    rw [evaluatePrefix]
    simp only [lookup, Array.getElem?_push, prefix_size]
    by_cases eq : i = n
    · subst i
      simp only [Option.getD_some, Nat.lt_succ_self, ↓reduceIte]
      rw [evaluate, ih]
      simp only [dite_eq_ite]
    · rw [ite_eq_right eq, prior]
      simp only [show (i < n + 1) = (i < n) by apply propext; omega]

private theorem evaluate_all (q : Goal) (σ : Assignment) {i : Nat} (h : i < q.nodes.size) :
    lookup (evaluatePrefix q σ q.nodes.size) i = evaluate q σ i := by
  simp only [prefix_correct, h, ↓reduceIte]

-- The Vesper Boolean route emits pre => (reach => result == post).
-- Extract both directions of equality. A dangling edge, reverse-edge
-- substitution or an additional declared assumption is not admissible.
structure Links where
  pre : Nat
  consequence : Nat
  reach : Nat
  same : Nat
  forward : Nat
  reverse : Nat
  result : Nat
  post : Nat

private def findLinks (q : Goal) : Option Links := do
  let some (.implies pre body) := q.nodes[q.root]? | none
  let some (.implies reach eq) := q.nodes[body]? | none
  let some (.conj f r) := q.nodes[eq]? | none
  let some (.implies out post) := q.nodes[f]? | none
  return ⟨pre, body, reach, eq, f, r, out, post⟩

def Links.shape (l : Links) (q : Goal) : Prop :=
  valid q = true ∧ q.declared = [] ∧
  q.nodes[0]? = some .atom ∧ q.nodes[1]? = some .atom ∧ q.nodes[2]? = some .atom ∧
  q.nodes[q.root]? = some (.implies l.pre l.consequence) ∧
  q.nodes[l.consequence]? = some (.implies l.reach l.same) ∧
  q.nodes[l.same]? = some (.conj l.forward l.reverse) ∧
  q.nodes[l.forward]? = some (.implies l.result l.post) ∧
  q.nodes[l.reverse]? = some (.implies l.post l.result)

instance (l : Links) (q : Goal) : Decidable (l.shape q) := by unfold Links.shape; infer_instance

private theorem node_equation {q : Goal} {n : Node} {i : Nat} (good : valid q = true)
    (gate : q.nodes[i]? = some n) (σ : Assignment) :
    n.prior i = true ∧ i < q.nodes.size ∧ evaluate q σ i = n.value i σ (evaluate q σ) := by
  obtain ⟨bound, _⟩ := Array.getElem?_eq_some_iff.mp gate
  simp only [valid, Bool.and_eq_true, List.all_eq_true] at good
  have prior := good.2 i (List.mem_range.mpr bound)
  simp only [gate, Option.getD_some] at prior
  refine ⟨prior, bound, ?_⟩
  rw [evaluate, gate]
  cases n <;> simp_all [Node.value, Node.prior]

private def checkRow (q : Goal) (l : Links) (d : Declaration) (a b c : Bool) : Bool :=
  let values := evaluatePrefix q (assignment a b c) q.nodes.size
  lookup values l.pre && lookup values l.reach &&
    (lookup values l.result == d.result a b c) &&
    (lookup values l.post == d.expected.run a b c)

private def bothValues (p : Bool → Bool) := p false && p true

private theorem bothValues_sound {p : Bool → Bool} (h : bothValues p = true) (x : Bool) :
    p x = true := by
  cases x
  · exact (Bool.and_eq_true_iff.mp h).1
  · exact (Bool.and_eq_true_iff.mp h).2

-- These are independent checks of the two translations. In particular,
-- checkRow never compares the source body with its postcondition. The
-- missing implication is supplied solely by the accepted kernel goal.
def corresponds (d : Declaration) (q : Goal) : Bool :=
  match findLinks q with
  | none => false
  | some l => decide (l.shape q) &&
    bothValues (fun a => bothValues (fun b => bothValues (checkRow q l d a b)))

-- State the two value correspondences and both reachability obligations
-- separately, without assuming kernel validity. This prevents a never
-- entered precondition or unreachable return from discharging the check.
structure Alignment (d : Declaration) (q : Goal) (l : Links) : Prop where
  shape : l.shape q
  inputs : ∀ a b c,
    let read := evaluate q (assignment a b c)
    read l.pre = true ∧ read l.reach = true ∧
    read l.result = d.result a b c ∧ read l.post = d.expected.run a b c

theorem corresponds_total {q : Goal} {d : Declaration} (matched : corresponds d q = true) :
    ∃ l, Alignment d q l := by
  unfold corresponds at matched
  split at matched
  · contradiction
  rename_i links _
  obtain ⟨shape, rows⟩ := Bool.and_eq_true_iff.mp matched
  have aligned := of_decide_eq_true shape
  refine ⟨links, aligned, ?_⟩
  obtain ⟨validQ, _, _, _, _, root, body, _, forward, _⟩ := aligned
  intro a b c
  let σ := assignment a b c
  have row := bothValues_sound (bothValues_sound (bothValues_sound rows a) b) c
  obtain ⟨topPrior, topBound, _⟩ := node_equation validQ root σ
  obtain ⟨bodyPrior, bodyBound, _⟩ := node_equation validQ body σ
  obtain ⟨pairPrior, pairBound, _⟩ := node_equation validQ forward σ
  simp only [Node.prior, Bool.and_eq_true, decide_eq_true_eq] at topPrior bodyPrior pairPrior
  have hp := Nat.lt_trans topPrior.1 topBound
  have hr := Nat.lt_trans bodyPrior.1 bodyBound
  have hout := Nat.lt_trans pairPrior.1 pairBound
  have hpost := Nat.lt_trans pairPrior.2 pairBound
  simp only [checkRow, Bool.and_eq_true, beq_iff_eq, evaluate_all q _ hp,
    evaluate_all q _ hr, evaluate_all q _ hout, evaluate_all q _ hpost] at row
  exact ⟨row.1.1.1, row.1.1.2, row.1.2, row.2⟩

theorem corresponds_sound {q : Goal} {d : Declaration}
    (matched : corresponds d q = true) (proved : GoalInput.Valid q) :
    d.contract := by
  obtain ⟨l, shape, inputs⟩ := corresponds_total matched
  obtain ⟨validQ, noAssumptions, _, _, _, root, body, eq, forward, reverse⟩ := shape
  intro a b c
  let σ := assignment a b c
  obtain ⟨pre, reach, out, post⟩ := inputs a b c
  have ok := proved σ (by simp [noAssumptions])
  rw [(node_equation validQ root σ).2.2] at ok
  simp only [Node.value, (node_equation validQ body σ).2.2,
    (node_equation validQ eq σ).2.2, (node_equation validQ forward σ).2.2,
    (node_equation validQ reverse σ).2.2] at ok
  simp only [σ, pre, reach, out, post, Bool.not_true, Bool.false_or] at ok
  cases h : d.result a b c <;> cases k : d.expected.run a b c <;> simp_all

-- No change of source text can silently alter the executable decision
-- and the written postcondition together while reusing the same graph.
theorem corresponds_unique {d e : Declaration} {q : Goal}
    (left : corresponds d q = true) (right : corresponds e q = true) (a b c : Bool) :
    d.result a b c = e.result a b c ∧ d.expected.run a b c = e.expected.run a b c := by
  unfold corresponds at left right
  cases h : findLinks q with
  | none => simp [h] at left
  | some l =>
    rw [h] at left right
    have getRow (z : Declaration)
        (all : bothValues (fun x => bothValues (fun y => bothValues (checkRow q l z x y))) = true) :=
      bothValues_sound (bothValues_sound (bothValues_sound all a) b) c
    have lrow := getRow d (Bool.and_eq_true_iff.mp left).2
    have rrow := getRow e (Bool.and_eq_true_iff.mp right).2
    simp only [checkRow, Bool.and_eq_true, beq_iff_eq] at lrow rrow
    exact ⟨lrow.1.2.symm.trans rrow.1.2, lrow.2.symm.trans rrow.2⟩

-- This client only consumes the two ordinary records for a single
-- postcondition without preconditions or extra marked declarations.
-- Decode exactly the model and the goal, including their independent
-- keys and CNFs. The kernel validates each against its own receipt.
structure Requests where
  modelKey : ByteArray
  variables : Nat
  modelLiterals : Array UInt64
  modelOffsets : Array UInt64
  goalKey : ByteArray
  graph : Goal
  goalLiterals : Array UInt64
  goalOffsets : Array UInt64

def Requests.stream (r : Requests) : List Stream.Expected :=
  [⟨r.modelKey, .model r.variables r.modelLiterals r.modelOffsets⟩,
   ⟨r.goalKey, .goal r.graph r.goalLiterals r.goalOffsets⟩]

private def manifestVersion := "vesper-kernel-obligations/1"
private def maxManifestBytes := 64 * 1024 * 1024
private def hexBase := 16
private def decimalDigits := 10

private def nibble (c : Char) : Option Nat :=
  if '0' ≤ c && c ≤ '9' then some (c.toNat - '0'.toNat)
  else if 'a' ≤ c && c ≤ 'f' then some (c.toNat - 'a'.toNat + decimalDigits)
  else none

private def readKey (j : Lean.Json) : Option ByteArray := do
  let hex ← (j.getObjValAs? String "key").toOption
  let digits := hex.toList.toArray
  guard (digits.size == 2 * Frame.digestBytes)
  let mut key := ByteArray.empty
  for i in [:Frame.digestBytes] do
    let hi ← nibble (← digits[2*i]?)
    let lo ← nibble (← digits[2*i+1]?)
    key := key.push (hi * hexBase + lo).toUInt8
  return key

private def words (j : Lean.Json) (field : String) : Option (Array UInt64) := do
  let xs ← (j.getObjValAs? (Array Nat) field).toOption
  xs.mapM (fun x => if x < UInt64.size then some x.toUInt64 else none)

private def only (j : Lean.Json) (fields : List String) : Bool :=
  j.getObj?.toOption.any fun o => o.toList.all fun pair => fields.contains pair.1

def requests (manifest : ByteArray) : Option Requests := do
  guard (manifest.size ≤ maxManifestBytes)
  let raw ← String.fromUTF8? manifest
  let obj ← (Lean.Json.parse raw).toOption
  guard (only obj ["schema", "obligations", "sourceAxioms"])
  guard ((obj.getObjValAs? String "schema").toOption == some manifestVersion)
  if let some pins := (← obj.getObj?.toOption).get? "sourceAxioms" then
    guard (pins.getArr?.toOption.any (·.isEmpty))
  let [m, g] ← (obj.getObjValAs? (List Lean.Json) "obligations").toOption | none
  let fields := ["kind", "key", "literals", "offsets"]
  guard (only m ("variables" :: fields) && only g (fields ++ ["tags", "a", "b", "root", "declared"]))
  guard ((m.getObjValAs? String "kind").toOption == some "model")
  guard ((g.getObjValAs? String "kind").toOption == some "goal")
  let variables ← (m.getObjValAs? Nat "variables").toOption
  let graph ← (GoalInput.read g).toOption
  return ⟨← readKey m, variables, ← words m "literals", ← words m "offsets",
    ← readKey g, graph, ← words g "literals", ← words g "offsets"⟩

def sourceDecl (source : ByteArray) := (String.fromUTF8? source).bind decode

def checkBytes (source manifest receipt : ByteArray) : Bool :=
  match sourceDecl source, requests manifest with
  | some d, some r => Stream.check r.stream receipt && corresponds d r.graph
  | _, _ => false

theorem checked_requests {source manifest receipt : ByteArray}
    (ok : checkBytes source manifest receipt = true) :
    ∃ d r, sourceDecl source = some d ∧ requests manifest = some r ∧
      Stream.check r.stream receipt = true ∧ corresponds d r.graph = true := by
  unfold checkBytes at ok
  split at ok
  · exact ⟨_, _, by assumption, by assumption, Bool.and_eq_true_iff.mp ok⟩
  · contradiction

-- The conclusion binds one complete source, the admitted grammar, the
-- exact requested stream and all input triples. No term supplied by the
-- caller can choose the operation, assignment, output edge or hypothesis.
theorem checkBytes_sound {source manifest receipt : ByteArray}
    (ok : checkBytes source manifest receipt = true) :
    ∃ text d r, String.fromUTF8? source = some text ∧ decode text = some d ∧
      lex text = some d.sections ∧ d.legal = true ∧
      requests manifest = some r ∧ Stream.check r.stream receipt = true ∧
      corresponds d r.graph = true ∧ d.contract := by
  obtain ⟨d, r, read, asked, accepted, matched⟩ := checked_requests ok
  obtain ⟨text, utf8, parsed⟩ := Option.bind_eq_some_iff.mp read
  obtain ⟨tokens, legal⟩ := decode_sound parsed
  have goal : GoalInput.Valid r.graph :=
    Stream.check_sound accepted ⟨r.goalKey, .goal r.graph r.goalLiterals r.goalOffsets⟩
      (List.Mem.tail _ (List.Mem.head _))
  exact ⟨text, d, r, utf8, parsed, tokens, legal, asked, accepted, matched,
    corresponds_sound matched goal⟩

theorem rejects_counterexample {source : ByteArray} {d : Declaration}
    (parsed : sourceDecl source = some d)
    (a b c : Bool) (bad : d.result a b c ≠ d.expected.run a b c)
    (manifest receipt : ByteArray) : checkBytes source manifest receipt = false := by
  apply Bool.eq_false_iff.mpr
  intro accepted
  obtain ⟨text, e, _, utf8, decodeText, _, _, _, _, _, contract⟩ := checkBytes_sound accepted
  have aligned := Option.some.inj (parsed.symm.trans
    (show sourceDecl source = some e by simp [sourceDecl, utf8, decodeText]))
  exact bad (aligned ▸ contract a b c)

theorem rejects_changed_meaning {source alternate manifest receipt : ByteArray} {d e : Declaration}
    (original : sourceDecl source = some d) (changed : sourceDecl alternate = some e)
    (accepted : checkBytes source manifest receipt = true)
    (a b c : Bool) (difference : d.result a b c ≠ e.result a b c ∨
      d.expected.run a b c ≠ e.expected.run a b c) (other : ByteArray) :
    checkBytes alternate manifest other = false := by
  apply Bool.eq_false_iff.mpr
  intro ok
  obtain ⟨x, r, hx, hr, _, left⟩ := checked_requests accepted
  obtain ⟨y, s, hy, hs, _, right⟩ := checked_requests ok
  obtain rfl := Option.some.inj (hx.symm.trans original)
  obtain rfl := Option.some.inj (hy.symm.trans changed)
  obtain rfl := Option.some.inj (hr.symm.trans hs)
  obtain ⟨body, post⟩ := corresponds_unique left right a b c
  exact difference.elim (· body) (· post)

-- Pin the names, argument order and written contract expected by each
-- client of the guard. The body is still decoded from the supplied file.
-- A valid proof of an unrelated or weakened contract cannot pass this gate.
inductive Rule where
  | projection | addition | terminal | occurrence

def Rule.signature : Rule → Signature
  | .projection => ⟨"can_project", "is_constructor", "equal_instances", "field_present"⟩
  | .addition => ⟨"lrat_addition_allowed", "complete", "fresh", "capacity"⟩
  | .terminal => ⟨"refutation_step_allowed", "derived", "terminal", "empty"⟩
  | .occurrence => ⟨"rup_occurrence_allowed", "satisfied", "falsified", "competing"⟩

def Rule.postcondition (rule : Rule) : Expr :=
  let a := Expr.argument .first
  let b := Expr.argument .second
  let c := Expr.argument .third
  match rule with
  | .projection => .group (.both (.both a b) c)
  | .addition => .group (.both (.both (.neg a) b) c)
  | .terminal => .group (.both a (.group (.either (.neg b) c)))
  | .occurrence => .group (.both (.neg a) (.group (.either b (.neg c))))

def Rule.meaning (rule : Rule) (a b c : Bool) : Bool :=
  match rule with
  | .projection => a && b && c
  | .addition => !a && b && c
  | .terminal => a && (!b || c)
  | .occurrence => !a && (b || !c)

private theorem Rule.meaning_eq (r : Rule) (a b c : Bool) :
    r.postcondition.run a b c = r.meaning a b c := by
  cases r <;> cases a <;> cases b <;> cases c <;> rfl

def matchesRule (r : Rule) (source : ByteArray) : Bool :=
  (sourceDecl source).any (fun d =>
    decide (d.signature = r.signature ∧ d.expected = r.postcondition))

def checkFor (r : Rule) (source manifest receipt : ByteArray) : Bool :=
  checkBytes source manifest receipt && matchesRule r source

def checkProduction (source manifest receipt : ByteArray) : Bool :=
  checkBytes source manifest receipt &&
    [Rule.projection, .addition, .terminal, .occurrence].any (fun r => matchesRule r source)

theorem checkProduction_sound {source manifest receipt : ByteArray}
    (ok : checkProduction source manifest receipt = true) :
    ∃ rule, checkFor rule source manifest receipt = true := by
  obtain ⟨checked, listed⟩ := Bool.and_eq_true_iff.mp ok
  obtain ⟨r, _, matched⟩ := List.any_eq_true.mp listed
  exact ⟨r, Bool.and_eq_true_iff.mpr ⟨checked, matched⟩⟩

def execute (source : ByteArray) (a b c : Bool) : Bool :=
  (sourceDecl source).any fun d => d.result a b c

theorem checkFor_sound {r : Rule} {source manifest receipt : ByteArray}
    (ok : checkFor r source manifest receipt = true) (a b c : Bool) :
    execute source a b c = r.meaning a b c := by
  obtain ⟨checked, matched⟩ := Bool.and_eq_true_iff.mp ok
  obtain ⟨text, d, _, utf8, parsed, _, _, _, _, _, valid⟩ := checkBytes_sound checked
  have aligned : sourceDecl source = some d := by simp [sourceDecl, utf8, parsed]
  simp only [matchesRule, aligned, Option.any_some, decide_eq_true_eq] at matched
  simp only [execute, aligned, Option.any_some, valid a b c, matched.2, Rule.meaning_eq]

-- After literal and slot decoding, instantiate the actual single-pass
-- RUP hint scanner with the executable guard from the checked file.
theorem checked_rup_sound {source manifest receipt : ByteArray}
    (guardOK : checkFor .occurrence source manifest receipt = true)
    {db : Array RUP.Clause} {candidate : RUP.Clause} {slots : List Nat}
    (ok : RUP.sourceCheck (execute source) db candidate slots = true)
    (a : Assignment) (model : ∀ d ∈ db, RUP.holds a d) : RUP.holds a candidate :=
  RUP.sourceCheck_sound (checkFor_sound guardOK) ok a model

-- A step of live.add_rup needs a fresh identifier and space for another
-- clause before checking hints. Here the database is the active projection
-- and used counts all identifiers, including those no longer active.
theorem checked_addition {addition occurrence am ar om orc : ByteArray}
    (admitStep : checkFor .addition addition am ar = true)
    (admitLiteral : checkFor .occurrence occurrence om orc = true)
    {complete : Bool} {previous id used capacity : Nat}
    (allowed : execute addition complete (decide (previous < id)) (decide (used < capacity)) = true)
    {db : Array RUP.Clause} {candidate : RUP.Clause} {slots : List Nat}
    (derived : RUP.sourceCheck (execute occurrence) db candidate slots = true) :
    complete = false ∧ previous < id ∧ used < capacity ∧
    ∀ a, (∀ d ∈ db, RUP.holds a d) → RUP.holds a candidate := by
  rw [checkFor_sound admitStep] at allowed
  simp only [Rule.meaning, Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq] at allowed
  exact ⟨allowed.1.1, allowed.1.2, allowed.2, checked_rup_sound admitLiteral derived⟩

-- The RUP-only refutation interface has no deletions, RAT or theory
-- lemmas. Candidates and hint slices below are already decoded.
structure Step where
  candidate : RUP.Clause
  hints : List Nat

noncomputable def replay (occurrence terminal : ByteArray) (db : Array RUP.Clause) :
    List Step → Bool
  | [] => false
  | step :: rest =>
    let derived := RUP.sourceCheck (execute occurrence) db step.candidate step.hints
    execute terminal derived rest.isEmpty step.candidate.isEmpty &&
      (rest.isEmpty || replay occurrence terminal (db.push step.candidate) rest)

theorem checked_refutation_sound {occurrence terminal om orc tm tr : ByteArray}
    (admitLiteral : checkFor .occurrence occurrence om orc = true)
    (admitEnd : checkFor .terminal terminal tm tr = true)
    {db : Array RUP.Clause} {steps : List Step}
    (ok : replay occurrence terminal db steps = true) (a : Assignment) :
    ¬ (∀ d ∈ db, RUP.holds a d) := by
  intro model
  induction steps generalizing db with
  | nil => contradiction
  | cons step rest ih =>
    rw [replay, checkFor_sound admitEnd] at ok
    simp only [Rule.meaning, Bool.and_eq_true] at ok
    have proof := checked_rup_sound admitLiteral ok.1.1 a model
    by_cases last : rest = []
    · have empty : step.candidate = [] := by simpa [last] using ok.1.2
      simp [RUP.holds, empty] at proof
    · apply ih (by simpa [last] using ok.2)
      intro d h
      rcases Array.mem_push.mp h with old | rfl
      · exact model d old
      · exact proof

-- At a well-formed symbol the two instances have a common constructor
-- bit and arity. The class table carries equality evidence for equal
-- representatives. The decoded guard now supplies all other premises.
theorem checked_projection {source manifest receipt : ByteArray}
    (guardOK : checkFor .projection source manifest receipt = true)
    {q : CertificateTheory.Query} {clause : List CertificateTheory.Literal}
    {x y symbol field : Nat} {constructor : Bool} {left right : List Nat}
    (lhs : q.node x = some ⟨constructor, symbol, left⟩)
    (rhs : q.node y = some ⟨constructor, symbol, right⟩)
    (arity : left.length = right.length)
    (classes : Nat → Nat)
    (evidence : ∀ i j, classes i = classes j → CertificateTheory.EqProof q clause i j)
    (approved : execute source constructor (classes x == classes y) (decide (field < left.length)) = true) :
    ∃ a b, left[field]? = some a ∧ right[field]? = some b ∧
      CertificateTheory.EqProof q clause a b := by
  rw [checkFor_sound guardOK] at approved
  simp only [Rule.meaning, Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq] at approved
  obtain ⟨⟨rfl, equal⟩, bound⟩ := approved
  have ix := List.getElem?_eq_getElem bound
  have iy := List.getElem?_eq_getElem (show field < right.length from arity ▸ bound)
  exact ⟨_, _, ix, iy, .project lhs rhs ix iy (evidence x y equal)⟩

end Vesper.ComaTranslation.GuardSource
