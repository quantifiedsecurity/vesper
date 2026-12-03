import KernelReceipt.Decode
import KernelReceiptStream
import Lean.Data.Json

/-! Test runner for the identical hostile-byte corpus evaluated by the
    production Vesper checker. The goal comes from an external fixture, and
    the shared input file supplies only receipt/proof bytes. -/
namespace Vesper.Kernel.WireDifferential
open Lean

private def query (text : String) : Except String Stream.Expected := do
  let j ← Json.parse text
  let key ← j.getObjValAs? (Array Nat) "key"
  let ls ← j.getObjValAs? (Array Nat) "literals"
  let os ← j.getObjValAs? (Array Nat) "offsets"
  unless key.size == Frame.digestBytes && key.all (· < 256) do throw "invalid external key"
  unless ls.all (· < UInt64.size) && os.all (· < UInt64.size) do throw "invalid u64 word"
  return ⟨⟨key.map Nat.toUInt8⟩, .refutation (ls.map Nat.toUInt64) (os.map Nat.toUInt64)⟩

private def run (expected : Stream.Expected) (input : ByteArray) : Except String String := do
  let mut pos := 0
  let mut verdicts := ByteArray.empty
  -- Each input is prefixed by a family byte and an eight-byte LE length.
  for _ in [:input.size] do
    if pos == input.size then break
    let kind := input[pos]!
    let some (len, start) := Vesper.KernelReceipt.readLE64 input (pos + 1)
      | throw "truncated fixture length"
    pos := start + len
    if pos > input.size then throw "truncated fixture data"
    let bytes := input.extract start pos
    let accepted ← match kind with
      | 0 => pure (LRAT.accepts #[2,4,3,5] #[0,2,3,4] bytes)
      | 1 => pure (Stream.check [expected] bytes)
      | _ => throw "unknown fixture family"
    verdicts := verdicts.push (if accepted then '1'.toUInt8 else '0'.toUInt8)
  return String.fromUTF8! verdicts

def compare (goal corpus : System.FilePath) : IO Unit := do
  let q ← IO.ofExcept (query (← IO.FS.readFile goal))
  IO.println (← IO.ofExcept (run q (← IO.FS.readBinFile corpus)))
end Vesper.Kernel.WireDifferential

def main (args : List String) : IO Unit := do
  let [goal, corpus] := args | throw (IO.userError "expected goal.json wire-cases.bin")
  Vesper.Kernel.WireDifferential.compare goal corpus
