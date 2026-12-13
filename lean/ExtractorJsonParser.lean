import ExtractorInput

/-!
Pure, total, kernel-reducible JSON text parser for `Intake.J`.

Lifts `ExtractorInput.invokeInput` from pre-decoded `Intake.J` trees to raw
JSON `String` inputs so that JSON text parsing is inside the Lean kernel
rather than delegated to external `Lean.Json.parse`.
-/
namespace Vesper.ExtractorSoundness.JsonParser

open Vesper.Generator Vesper.Generator.OwnedIR

private def isWs (c : Char) : Bool :=
  c == ' ' || c == '\n' || c == '\r' || c == '\t'

private def skipWs : List Char → List Char
  | c :: cs => if isWs c then skipWs cs else c :: cs
  | [] => []

private def parseStringChars : Nat → List Char → List Char → Except String (String × List Char)
  | 0, _, _ => .error "unterminated string (fuel exhausted)"
  | _ + 1, [], _ => .error "unterminated string"
  | _ + 1, '"' :: rest, acc => .ok (String.ofList acc.reverse, rest)
  | f + 1, '\\' :: c :: rest, acc =>
    let escaped := match c with
      | '"' => '"'
      | '\\' => '\\'
      | '/' => '/'
      | 'n' => '\n'
      | 'r' => '\r'
      | 't' => '\t'
      | other => other
    parseStringChars f rest (escaped :: acc)
  | _ + 1, ['\\'], _ => .error "dangling escape in string"
  | f + 1, c :: rest, acc => parseStringChars f rest (c :: acc)

private def isDigit (c : Char) : Bool :=
  '0' ≤ c && c ≤ '9'

private def parseDigits (cs : List Char) (acc : Nat) : Nat × List Char :=
  match cs with
  | c :: rest =>
    if isDigit c then
      parseDigits rest (acc * 10 + (c.toNat - '0'.toNat))
    else
      (acc, c :: rest)
  | [] => (acc, [])

private def parseInt (cs : List Char) : Except String (Int × List Char) :=
  match cs with
  | '-' :: c :: rest =>
    if isDigit c then
      let (n, rem) := parseDigits (c :: rest) 0
      .ok (-(Int.ofNat n), rem)
    else
      .error "expected digit after '-'"
  | c :: rest =>
    if isDigit c then
      let (n, rem) := parseDigits (c :: rest) 0
      .ok (Int.ofNat n, rem)
    else
      .error "expected integer"
  | [] => .error "unexpected end of input in integer"

mutual
private def parseValue : Nat → List Char → Except String (Intake.J × List Char)
  | 0, _ => .error "json nesting/fuel exhausted"
  | f + 1, cs =>
    match skipWs cs with
    | 'n' :: 'u' :: 'l' :: 'l' :: rest => .ok (.null, rest)
    | 't' :: 'r' :: 'u' :: 'e' :: rest => .ok (.bool true, rest)
    | 'f' :: 'a' :: 'l' :: 's' :: 'e' :: rest => .ok (.bool false, rest)
    | '"' :: rest => do
      let (s, rem) ← parseStringChars (f + 1) rest []
      .ok (.str s, rem)
    | '[' :: rest =>
      match skipWs rest with
      | ']' :: rem => .ok (.array [], rem)
      | other => do
        let (xs, rem) ← parseArray f other []
        .ok (.array xs.reverse, rem)
    | '{' :: rest =>
      match skipWs rest with
      | '}' :: rem => .ok (.object [], rem)
      | other => do
        let (kvs, rem) ← parseObject f other []
        .ok (.object kvs.reverse, rem)
    | other => do
      let (n, rem) ← parseInt other
      .ok (.number n, rem)

private def parseArray : Nat → List Char → List Intake.J → Except String (List Intake.J × List Char)
  | 0, _, _ => .error "json array fuel exhausted"
  | f + 1, cs, acc => do
    let (v, rem) ← parseValue f cs
    match skipWs rem with
    | ',' :: rest => parseArray f rest (v :: acc)
    | ']' :: rest => .ok (v :: acc, rest)
    | _ => .error "expected ',' or ']' in array"

private def parseObject : Nat → List Char → List (String × Intake.J) → Except String (List (String × Intake.J) × List Char)
  | 0, _, _ => .error "json object fuel exhausted"
  | f + 1, cs, acc =>
    match skipWs cs with
    | '"' :: rest => do
      let (k, rem1) ← parseStringChars (f + 1) rest []
      match skipWs rem1 with
      | ':' :: rem2 => do
        let (v, rem3) ← parseValue f rem2
        match skipWs rem3 with
        | ',' :: rem4 => parseObject f rem4 ((k, v) :: acc)
        | '}' :: rem4 => .ok ((k, v) :: acc, rem4)
        | _ => .error "expected ',' or '}' in object"
      | _ => .error "expected ':' after object key"
    | _ => .error "expected string key in object"
end

/-- Pure, kernel-reducible integer-JSON text parser. -/
def parseJsonText (text : String) : Except String Intake.J := do
  let chars := text.toList
  let (value, rest) ← parseValue (chars.length + 2) chars
  match skipWs rest with
  | [] => .ok value
  | _ => .error "trailing characters after JSON value"

/-- Invoke a PlaceIR program directly from raw JSON text inside the Lean kernel. -/
def invokeJsonText (text : String) (names : List String) (fuel : Nat)
    (name : String) (args : List Value) (watch : String → String → Bool := fun _ _ => false) :
    Except String (Option Result) := do
  let tree ← parseJsonText text
  invokeInput tree names fuel name args watch

theorem invocation_text_checked {text : String} {tree : Intake.J} {names : List String} {program : Program}
    (parsed : parseJsonText text = .ok tree)
    (decoded : decodeProgram ticketPatternDepth names tree = .ok program)
    (fuel : Nat) (name : String) (args : List Value) (watch : String → String → Bool) :
    invokeJsonText text names fuel name args watch =
      .ok (invokeEmitted program fuel name args watch) := by
  simp only [invokeJsonText, parsed]
  exact invocation_checked decoded fuel name args watch

theorem invocation_text_checked_iff {text : String} {tree : Intake.J} {names : List String} {program : Program}
    (parsed : parseJsonText text = .ok tree)
    (decoded : decodeProgram ticketPatternDepth names tree = .ok program)
    (fuel : Nat) (name : String) (args : List Value) (watch : String → String → Bool)
    (outcome : Option Result) :
    invokeJsonText text names fuel name args watch = .ok outcome ↔
      invokeEmitted program fuel name args watch = outcome := by
  rw [invocation_text_checked parsed decoded, Except.ok.injEq]

theorem parseJsonText_empty_object :
    parseJsonText "{}" = .ok (.object []) := rfl

theorem parseJsonText_null :
    parseJsonText "null" = .ok .null := rfl

end Vesper.ExtractorSoundness.JsonParser
