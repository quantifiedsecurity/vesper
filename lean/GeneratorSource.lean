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

private def lex : List Char → List Char → List String → Bool → Except String (List String)
  | [], word, tokens, _ => pure (flushWord word tokens).reverse
  | c :: cs, _, tokens, true => lex cs [] tokens (c != '\n')
  | '/' :: '/' :: cs, word, tokens, false => lex cs [] (flushWord word tokens) true
  | '-' :: '>' :: cs, word, tokens, false => lex cs [] ("->" :: flushWord word tokens) false
  | '=' :: '=' :: cs, word, tokens, false => lex cs [] ("==" :: flushWord word tokens) false
  | ':' :: ':' :: cs, word, tokens, false => lex cs [] ("::" :: flushWord word tokens) false
  | c :: cs, word, tokens, false =>
    if c.isAlphanum || c == '_' then lex cs (c :: word) tokens false
    else if c.isWhitespace then lex cs [] (flushWord word tokens) false
    else if "(){}[]:;,=<-".toList.contains c then
      lex cs [] (String.singleton c :: flushWord word tokens) false
    else throw s!"unsupported source character '{c}'"

def tokenize (source : String) : Except String (List String) := lex source.toList [] [] false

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
private def expression : Nat → Parser YieldExpr
  | 0 => throw "expected a yield expression"
  | fuel + 1 => do
    if ← accept "low" then return .low
    if ← accept "high" then return .high
    if ← accept "wrapping_add" then
      expect "("
      let l ← expression fuel
      expect ","
      let r ← expression fuel
      expect ")"
      return .wrappingAdd l r
    return .literal (← signedLiteral)

-- Consume the closing brace as part of the body, including an empty body.
private def body : Nat → Parser YieldBody
  | 0 => throw "unterminated generator body"
  | fuel + 1 => do
    if ← accept "}" then return .done
    let stmt ← if ← accept "yield" then do
        let value ← expression fuel
        expect ";"
        pure (YieldBody.emit value)
      else if ← accept "{" then do
        let nested ← body fuel
        let _ ← accept ";"
        pure nested
      else do
        expect "if"
        expect "enabled"
        expect "{"
        let yes ← body fuel
        let no ← if ← accept "else" then do expect "{"; body fuel else pure .done
        let _ ← accept ";"
        pure (YieldBody.branch yes no)
    return .seq stmt (← body fuel)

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

def parse (source : String) : Except String Parsed := do
  let tokens ← tokenize source
  let (program, _) ← (declaration (tokens.length + 1)).run tokens
  return program

-- Concrete syntax for the ticket-transfer certificate. Each let runs its
-- expression exactly once, even if the result is shadowed or unused.
inductive TicketOp where
  | measure | check
  deriving Repr, DecidableEq

inductive TicketExpr where
  | variable (slot : Nat)
  | call (op : TicketOp) (argument : TicketExpr)
  | branch (slot equals : Nat) (yes no : TicketExpr)
  deriving Repr, DecidableEq

inductive TicketBody where
  | bind (value : TicketExpr) (rest : TicketBody)
  | transfer (value : TicketExpr)
  deriving Repr, DecidableEq

-- A transparent decimal reader lets the kernel replay the value of a
-- literal from the same characters that the lexer consumed.
private def ticketLiteral (text : String) : Option Nat := do
  let digits := text.toList
  guard (!digits.isEmpty)
  digits.foldlM (init := 0) fun n c => do
    guard ('0' ≤ c && c ≤ '9')
    return 10 * n + (c.toNat - '0'.toNat)

private def ticketExpr (names : List String) : Nat → Parser TicketExpr
  | 0 => throw "expected ticket expression"
  | fuel + 1 => do
    let name ← identifier
    if name == "if" then
      let tested ← identifier
      let some slot := names.idxOf? tested | throw s!"unbound ticket value {tested}"
      expect "=="
      let some literal := ticketLiteral (← token) | throw "expected a u64 branch literal"
      unless literal < 2^64 do throw "branch literal outside the unsigned u64 range"
      expect "{"
      let yes ← ticketExpr names fuel
      for t in ["}", "else", "{"] do expect t
      let no ← ticketExpr names fuel
      expect "}"
      return .branch slot literal yes no
    if ← accept "::" then
      let op ← match name, ← identifier with
        | "Measure", "read" => pure TicketOp.measure
        | "Check", "validate" => pure TicketOp.check
        | _, _ => throw "unknown ticket operation"
      expect "("
      let arg ← ticketExpr names fuel
      expect ")"
      return .call op arg
    let some slot := names.idxOf? name | throw s!"unbound ticket value {name}"
    return .variable slot

private def ticketBody (names : List String) : Nat → Parser TicketBody
  | 0 => throw "missing transfer of ticket"
  | fuel + 1 => do
    if ← accept "let" then
      let name ← identifier
      expect "="
      let value ← ticketExpr names fuel
      expect ";"
      return .bind value (← ticketBody (name :: names) fuel)
    for t in ["yield", "Ticket", "{", "value", ":"] do expect t
    let value ← ticketExpr names fuel
    for t in ["}", ";", "}"] do expect t
    return .transfer value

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
  let result ← ticketBody ["value"] fuel
  unless (← get).isEmpty do throw "unexpected declaration after ticket generator"
  return result

def parseTicketChars (chars : List Char) : Except String TicketBody := do
  let tokens ← lex chars [] [] false
  let (program, _) ← (ticketDeclaration (tokens.length + 1)).run tokens
  return program

def parseTicket (source : String) : Except String TicketBody :=
  parseTicketChars source.toList

theorem parseTicket_ofList (chars : List Char) :
    parseTicket (String.ofList chars) = parseTicketChars chars := by
  simp [parseTicket]

example : tokenize "x = = y : : z" = .ok ["x", "=", "=", "y", ":", ":", "z"] := by cbv
example : tokenize "x == y::z" = .ok ["x", "==", "y", "::", "z"] := by cbv

-- The local named in the update must be the same one that was yielded.
-- In particular a comment cannot supply a missing decrement or binding.
example : (parse "gen fn n(start:i64)->i64{let mut x=start;while 0<x{yield x;x=wrapping_add(x,-1);}}").toOption.map
    (fun p => match p.kind with | .counted l s => (l, s) | _ => (0, 0)) = some (0, -1) := by cbv

example : (parse "gen fn n(start:i64)->i64{let mut x=start;while 0<x{yield x;y=wrapping_add(x,-1);}}").isOk = false := by cbv
example : (parse "gen fn n(start:i64)->i64{let mut x=start;loop{yield x;// x=wrapping_add(x,1);\n}}").isOk = false := by cbv
example : (parse "gen fn n(enabled:bool,low:i64,high:i64)->i64{yield 1;} yield 2;").isOk = false := by cbv

end Vesper.Generator.Source
