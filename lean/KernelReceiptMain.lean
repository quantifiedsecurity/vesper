import KernelReceiptStream
import Lean.Data.Json

/- Command line boundary for independently generated obligations and a raw
   Coma receipt stream. Treat the manifest as the requested claim. Parsing
   never fills missing query data from the accompanying receipt. -/
namespace Vesper.Kernel.CLI
open Lean Vesper.CertificateTheory Vesper.Kernel.Stream

private def manifestVersion := "vesper-kernel-obligations/1"
private def maxManifestBytes := 64 * 1024 * 1024

private def hexDigit (c : Char) : Option Nat :=
  if '0' ≤ c && c ≤ '9' then some (c.toNat - '0'.toNat)
  else if 'a' ≤ c && c ≤ 'f' then some (c.toNat - 'a'.toNat + 10)
  else none

def readKey (s : String) : Except String ByteArray := do
  let digits := s.toList.toArray
  unless digits.size == 2 * Frame.digestBytes do throw "expected a 32-byte lowercase hex key"
  let mut bytes := ByteArray.empty
  for i in [:Frame.digestBytes] do
    let some hi := hexDigit digits[2*i]! | throw "invalid key digit"
    let some lo := hexDigit digits[2*i+1]! | throw "invalid key digit"
    bytes := bytes.push (hi * 16 + lo).toUInt8
  return bytes

-- Reject overflow before conversion; two distinct external obligations must
-- never collapse to the same flat word array by modular truncation.
private def readWords (j : Json) (name : String) : Except String (Array UInt64) := do
  let ns ← j.getObjValAs? (Array Nat) name
  ns.mapM fun n =>
    if n < UInt64.size then pure n.toUInt64 else throw s!"word outside u64 in {name}"

private def exactFields (j : Json) (names : List String) : Except String Unit := do
  for (k, _) in (← j.getObj?).toList do
    unless names.contains k do throw s!"unexpected field {k}"

private def readRequest (j : Json) : Except String Expected := do
  let key ← readKey (← j.getObjValAs? String "key")
  let kind ← j.getObjValAs? String "kind"
  let claim ← match kind with
    | "goal" => do
      exactFields j ["key", "kind", "literals", "offsets", "tags", "a", "b", "root", "declared"]
      pure (.goal (← GoalInput.read j) (← readWords j "literals") (← readWords j "offsets"))
    | "refutation" => do
      exactFields j ["key", "kind", "literals", "offsets"]
      pure (.refutation (← readWords j "literals") (← readWords j "offsets"))
    | "model" => do
      exactFields j ["key", "kind", "literals", "offsets", "variables"]
      pure (.model (← j.getObjValAs? Nat "variables") (← readWords j "literals") (← readWords j "offsets"))
    | "word-refutation" | "word-model" => do
      exactFields j ["key", "kind", "inputs", "left", "right", "root", "reducedRoot", "variables", "literals", "offsets"]
      pure (.word (← WordAIG.fromJson j) (kind == "word-model"))
    | "integer" | "integer-model" => do
      exactFields j ["key", "kind", "columns", "rows"]
      let js ← j.getObjValAs? (List Json) "rows"
      let rows ← js.mapM fun r => do
        exactFields r ["coefficients", "bound"]
        return Row.mk (← r.getObjValAs? (List Int) "coefficients") (← r.getObjValAs? Int "bound")
      let columns ← j.getObjValAs? Nat "columns"
      pure (if kind == "integer-model" then .integerModel columns rows else .integer columns rows)
    | "mixed" => do
      exactFields j ["key", "kind", "nodes", "atoms", "clauses", "columns", "termColumns", "derived"]
      pure (.mixed (← Mixed.fromJson j))
    | "datatype" => do
      exactFields j ["key", "kind", "nodes", "atoms", "clauses"]
      pure (.datatype (← Datatype.fromJson j))
    | "datatype-model" => do
      exactFields j ["key", "kind", "nodes", "atoms", "clauses", "signatures"]
      pure (.datatypeModel (← Datatype.fromJson j) (← j.getObjValAs? (List Datatype.Signature) "signatures"))
    | _ => throw s!"unsupported obligation kind '{kind}'"
  return ⟨key, claim⟩

structure Manifest where
  obligations : List Expected
  sourceAxioms : List (Array UInt8)

def parseManifest (text : String) : Except String Manifest := do
  let j ← Json.parse text
  exactFields j ["schema", "obligations", "sourceAxioms"]
  unless (← j.getObjValAs? String "schema") == manifestVersion do
    throw "unsupported obligation manifest schema"
  let requests ← j.getObjValAs? (List Json) "obligations"
  let axioms ← match (← j.getObj?).get? "sourceAxioms" with
    | none => pure []
    | some a => (← Lean.fromJson? (α := List String) a).mapM fun s => (·.data) <$> readKey s
  return ⟨← requests.mapM readRequest, axioms⟩

def verify (manifest : Manifest) (allowed : List (Array UInt8)) (bytes : ByteArray) : Bool :=
  manifest.sourceAxioms.all (fun key => allowed.contains key) && check manifest.obligations bytes

theorem verify_sound {m : Manifest} {allowed : List (Array UInt8)} {bytes : ByteArray}
    (h : verify m allowed bytes = true) :
    (∀ digest ∈ m.sourceAxioms, digest ∈ allowed) ∧ (∀ q ∈ m.obligations, q.claim.Valid) := by
  simp only [verify, Bool.and_eq_true_iff, List.all_eq_true] at h
  exact ⟨fun k hk => List.contains_iff_mem.mp (h.1 k hk), check_sound h.2⟩

def pinsFromBytes (pins : ByteArray) : List (Array UInt8) := Id.run do
  let mut allowed := []
  for i in [:pins.size / Frame.digestBytes] do
    let atByte := i * Frame.digestBytes
    allowed := (pins.extract atByte (atByte + Frame.digestBytes)).data :: allowed
  return allowed

-- Component entry point. Decode only the pins supplied by the caller.
@[export vesper_check_receipt]
def checkBytes (manifest receipt pins : ByteArray) : Bool :=
  if manifest.size > maxManifestBytes || receipt.size > Frame.maxBytes ||
      pins.size % Frame.digestBytes != 0 then false
  else match String.fromUTF8? manifest with
    | none => false
    | some text => match parseManifest text with
      | .error _ => false
      | .ok input => verify input (pinsFromBytes pins) receipt

theorem checkBytes_sound {manifest receipt pins : ByteArray}
    (h : checkBytes manifest receipt pins = true) :
    ∃ text m, String.fromUTF8? manifest = some text ∧ parseManifest text = .ok m ∧
      (∀ digest ∈ m.sourceAxioms, digest ∈ pinsFromBytes pins) ∧
      (∀ q ∈ m.obligations, q.claim.Valid) := by
  unfold checkBytes at h
  split at h <;> try contradiction
  split at h <;> try contradiction
  split at h <;> try contradiction
  exact ⟨_, _, by assumption, by assumption, verify_sound h⟩

def readPins : List String → Except String (List (Array UInt8))
  | [] => pure []
  | "--allow-trusted" :: digest :: rest => do return (← readKey digest).data :: (← readPins rest)
  | _ => throw "expected --allow-trusted DIGEST"

def run (manifest receipt : System.FilePath) (allowed : List (Array UInt8))
    (echoSizes : Option (Nat × Nat) := none) : IO UInt32 := do
  if (← manifest.metadata).byteSize.toNat > maxManifestBytes ||
      (← receipt.metadata).byteSize.toNat > Frame.maxBytes then
    IO.eprintln "input exceeds certificate checker limit"
    return 1
  let expected ← IO.FS.readBinFile manifest
  let records ← IO.FS.readBinFile receipt
  if expected.size > maxManifestBytes || records.size > Frame.maxBytes then return 1
  let some text := String.fromUTF8? expected | return 1
  match parseManifest text with
  | .error msg => IO.eprintln s!"invalid obligation manifest: {msg}"; return 1
  | .ok m =>
    unless verify m allowed records do
      IO.eprintln "receipt rejected against the expected obligations"
      return 1
    match echoSizes with
    | none => IO.println s!"checked {m.obligations.length} receipt record(s)"
    | some sizes =>
      unless (expected.size, records.size) == sizes do return 1
      let stdout ← IO.getStdout
      stdout.write expected
      stdout.write records
      stdout.flush
    return 0

end Vesper.Kernel.CLI

def main : List String → IO UInt32
  | "--echo-accepted" :: manifestSize :: receiptSize :: manifest :: receipt :: args => do
    let some a := manifestSize.toNat? | return 2
    let some b := receiptSize.toNat? | return 2
    let .ok pins := Vesper.Kernel.CLI.readPins args | return 2
    Vesper.Kernel.CLI.run manifest receipt pins (some (a, b))
  | manifest :: receipt :: args => do
    match Vesper.Kernel.CLI.readPins args with
    | .error msg => IO.eprintln msg; return 2
    | .ok allowed => Vesper.Kernel.CLI.run manifest receipt allowed
  | _ => do IO.eprintln "usage: replay-certificate OBLIGATIONS.json RECEIPT.bin [--allow-trusted DIGEST ...]"; return 2
