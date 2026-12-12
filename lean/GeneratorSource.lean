-- Independent concrete syntax for the scalar generator certificates. The
-- certificate supplies the original source file, including the signature.
import GeneratorPollTrace

namespace Vesper.Generator.Source
open Vesper.Generator.PollTrace

inductive Form where
  | finite (body : YieldBody)
  | periodic (body : YieldBody)
  | counted (threshold stride : Int)
  | tally (stride : Int)
  | bounded (threshold stride : Int)

structure Parsed where
  name : String
  kind : Form

private def flushWord (word : List Char) (tokens : List String) :=
  if word.isEmpty then tokens else String.ofList word.reverse :: tokens

private structure LexState where
  word : List Char := []
  tokens : List String := []
  pending : Option Char := none
  inComment : Bool := false

private def scanChar (state : LexState) (c : Char) : Except String LexState :=
  if c == '/' || c == '-' || c == '=' || c == ':' then
    pure { tokens := flushWord state.word state.tokens, pending := some c }
  else if c.isAlphanum || c == '_' then
    pure { state with word := c :: state.word }
  else if c.isWhitespace then
    pure { tokens := flushWord state.word state.tokens }
  else if "(){}[];,<".toList.contains c then
    pure { tokens := String.singleton c :: flushWord state.word state.tokens }
  else throw s!"unsupported source character '{c}'"

private def scanPair (state : LexState) (first second : Char) : Except String LexState :=
  match first, second with
  | '/', '/' => pure { tokens := state.tokens, inComment := true }
  | '-', '>' => pure { tokens := "->" :: state.tokens }
  | '=', '=' => pure { tokens := "==" :: state.tokens }
  | ':', ':' => pure { tokens := "::" :: state.tokens }
  | '/', _ => throw "unsupported source character '/'"
  | _, _ => scanChar { tokens := String.singleton first :: state.tokens } second

def tokenizeChars (chars : List Char) : Except String (List String) := do
  let state ← chars.foldlM (init := { word := [] : LexState }) fun state c =>
    if state.inComment then pure { state with inComment := c != '\n' }
    else match state.pending with
      | none => scanChar state c
      | some first => scanPair state first c
  match state.pending with
  | none => pure (flushWord state.word state.tokens).reverse
  | some '/' => throw "unsupported source character '/'"
  | some first => pure (String.singleton first :: state.tokens).reverse

def tokenize (source : String) : Except String (List String) := tokenizeChars source.toList

private abbrev Parser := StateT (List String) (Except String)

private def token : Parser String := do
  match ← get with
  | [] => throw "unexpected end of generator source"
  | t :: ts => set ts; return t

private def accept (s : String) : Parser Bool := do
  match ← get with
  | t :: ts => if t == s then set ts; return true else return false
  | [] => return false

private def expect (s : String) : Parser Unit := do
  let t ← token
  unless t == s do throw s!"expected '{s}', found '{t}'"

private def identifier : Parser String := do
  let t ← token
  unless t.toList.head?.any (fun c => c.isAlpha || c == '_') do
    throw s!"expected an identifier, found '{t}'"
  return t

private def signedLiteral : Parser Int := do
  let negative ← accept "-"
  let t ← token
  let some n := t.toNat? | throw s!"expected a decimal integer, found '{t}'"
  let value : Int := if negative then -(n : Int) else n
  unless -(2^63) ≤ value && value < 2^63 do throw "integer outside the signed i64 range"
  return value

-- Every nested expression, branch, or following statement consumes a token.
-- Token-count fuel keeps the decoder reducible in the Lean kernel.
private def expression (fuel : Nat) : Parser YieldExpr :=
  Nat.rec (motive := fun _ => Parser YieldExpr)
    (throw "expected a yield expression")
    (fun _ recur => do
      if ← accept "low" then return .low
      if ← accept "high" then return .high
      if ← accept "wrapping_add" then
        expect "("
        let l ← recur
        expect ","
        let r ← recur
        expect ")"
        return .wrappingAdd l r
      return .literal (← signedLiteral)) fuel

-- Consume the closing brace as part of the body, including an empty body.
private def body (fuel : Nat) : Parser YieldBody :=
  Nat.rec (motive := fun _ => Parser YieldBody)
    (throw "unterminated generator body")
    (fun depth recur => do
      if ← accept "}" then return .done
      let stmt ← if ← accept "yield" then do
          let value ← expression depth
          expect ";"
          pure (YieldBody.emit value)
        else if ← accept "{" then do
          let nested ← recur
          let _ ← accept ";"
          pure nested
        else do
          expect "if"
          expect "enabled"
          expect "{"
          let yes ← recur
          let no ← if ← accept "else" then do expect "{"; recur else pure .done
          let _ ← accept ";"
          pure (YieldBody.branch yes no)
      return .seq stmt (← recur)) fuel

private def mutableBody : Parser Form := do
  expect "let"
  expect "mut"
  let localName ← identifier
  if ← accept ":" then expect "i64"
  for t in ["=", "start", ";"] do expect t
  let loopForm : Int → Form ← if ← accept "loop" then pure Form.tally else do
    expect "while"
    if ← accept localName then
      expect "<"
      let upper ← signedLiteral
      pure (Form.bounded upper)
    else
      let lower ← signedLiteral
      expect "<"
      expect localName
      pure (Form.counted lower)
  for t in ["{", "yield", localName, ";", localName, "=", "wrapping_add", "(", localName, ","] do
    expect t
  let stride ← signedLiteral
  for t in [")", ";", "}", "}"] do expect t
  return loopForm stride

private def declaration (fuel : Nat) : Parser Parsed := do
  expect "gen"
  expect "fn"
  let name ← identifier
  expect "("
  let kind ← if ← accept "start" then do
    for t in [":", "i64", ")", "->", "i64", "{"] do expect t
    mutableBody
  else do
    for t in ["enabled", ":", "bool", ",", "low", ":", "i64", ",", "high", ":", "i64",
              ")", "->", "i64", "{"] do expect t
    if ← accept "while" then
      expect "enabled"
      expect "{"
      let period ← body fuel
      expect "}"
      pure (Form.periodic period)
    else
      pure (Form.finite (← body fuel))
  unless (← get).isEmpty do throw "unexpected source after generator declaration"
  return ⟨name, kind⟩

-- `cbv` evaluates the lexer far more slowly than the kernel does, so a
-- certificate checks a source's token list with `decide` and rewrites `parse`
-- to `parseTokens` with `parse_of_tokens` before evaluating the parser.
def parseTokens (tokens : List String) : Except String Parsed := do
  let (program, _) ← (declaration (tokens.length + 1)).run tokens
  return program

def parse (source : String) : Except String Parsed := do
  parseTokens (← tokenize source)

theorem parse_of_tokens {source : String} {tokens : List String}
    (lexed : (tokenize source).toOption = some tokens) : parse source = parseTokens tokens := by
  unfold parse
  cases h : tokenize source with
  | error => simp [h, Except.toOption] at lexed
  | ok actual =>
    simp only [h, Except.toOption, Option.some.injEq] at lexed
    subst lexed
    rfl


-- Concrete syntax for the ticket-transfer certificate. Each let runs its
-- expression exactly once, even if the result is shadowed or unused.
inductive TicketOp where
  | measure | check
  deriving Repr, DecidableEq

inductive TicketExpr where
  | variable (slot : Nat)
  | call (op : TicketOp) (argument : TicketExpr)
  | branch (slot equals : Nat) (yes no : TicketExpr)

inductive TicketBody where
  | bind (value : TicketExpr) (rest : TicketBody)
  | transfer (value : TicketExpr)

-- A transparent decimal reader lets the kernel replay the value of a
-- literal from the same characters that the lexer consumed.
def ticketLiteral (text : String) : Option Nat := do
  let digits := text.toList
  guard (!digits.isEmpty)
  digits.foldlM (init := 0) fun n c => do
    guard ('0' ≤ c && c ≤ '9')
    return 10 * n + (c.toNat - '0'.toNat)

private def ticketExpr (fuel : Nat) (names : List String) : Parser TicketExpr :=
  Nat.rec (motive := fun _ => List String → Parser TicketExpr)
    (fun _ => throw "expected ticket expression")
    (fun _ recur names => do
      let name ← identifier
      if name == "if" then
        let tested ← identifier
        let some slot := names.idxOf? tested | throw s!"unbound ticket value {tested}"
        expect "=="
        let some literal := ticketLiteral (← token) | throw "expected a u64 branch literal"
        unless literal < 2^64 do throw "branch literal outside the unsigned u64 range"
        expect "{"
        let yes ← recur names
        for t in ["}", "else", "{"] do expect t
        let no ← recur names
        expect "}"
        return .branch slot literal yes no
      if ← accept "::" then
        let op ← match name, ← identifier with
          | "Measure", "read" => pure TicketOp.measure
          | "Check", "validate" => pure TicketOp.check
          | _, _ => throw "unknown ticket operation"
        expect "("
        let arg ← recur names
        expect ")"
        return .call op arg
      let some slot := names.idxOf? name | throw s!"unbound ticket value {name}"
      return .variable slot) fuel names

private def ticketBody (fuel : Nat) (names : List String) : Parser TicketBody :=
  Nat.rec (motive := fun _ => List String → Parser TicketBody)
    (fun _ => throw "missing transfer of ticket")
    (fun depth recur names => do
      if ← accept "let" then
        let name ← identifier
        expect "="
        let value ← ticketExpr depth names
        expect ";"
        return .bind value (← recur (name :: names))
      for t in ["yield", "Ticket", "{", "value", ":"] do expect t
      let value ← ticketExpr depth names
      for t in ["}", ";", "}"] do expect t
      return .transfer value) fuel names

private def ticketDeclaration (fuel : Nat) : Parser TicketBody := do
  for t in ["linear", "struct", "Ticket", "{", "value", ":", "u64", "}"] do expect t
  for (effect, operation) in [("Measure", "read"), ("Check", "validate")] do
    for t in ["effect", effect, "{", "fn", operation, "(", "sink"] do expect t
    let _ ← identifier
    for t in [":", "u64", ")", "->", "u64", ";", "}"] do expect t
  for t in ["linear", "gen", "fn", "observed", "(", "sink"] do expect t
  let owner ← identifier
  for t in [":", "Ticket", ")", "->", "Ticket", "eff", "[", "Measure", ",", "Check", "]",
            "{", "let", "Ticket", "{", "value", "}", "=", owner, ";"] do expect t
  let result ← ticketBody fuel ["value"]
  unless (← get).isEmpty do throw "unexpected declaration after ticket generator"
  return result

def parseTicketTokens (tokens : List String) : Except String TicketBody := do
  let (program, _) ← (ticketDeclaration (tokens.length + 1)).run tokens
  return program

def parseTicketChars (chars : List Char) : Except String TicketBody :=
  tokenizeChars chars >>= parseTicketTokens

def parseTicket (source : String) : Except String TicketBody :=
  parseTicketChars source.toList

theorem parseTicket_ofList (chars : List Char) :
    parseTicket (String.ofList chars) = parseTicketChars chars := by
  simp [parseTicket]

end Vesper.Generator.Source
