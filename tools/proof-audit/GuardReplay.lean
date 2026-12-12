import GuardSource
open Vesper.ComaTranslation.GuardSource

/-! Source agreement for the standalone Boolean certificate guards.
    Keep file I/O failures distinct from a well-formed rejection. -/
def main (args : List String) : IO UInt32 := do
  let source :: manifest :: receipt :: names := args
    | IO.eprintln "usage: GuardReplay.lean SOURCE MANIFEST RECEIPT [EXPECTED_FUNCTION]"
      return 2
  let input ← IO.FS.readBinFile source
  let requests ← IO.FS.readBinFile manifest
  let records ← IO.FS.readBinFile receipt
  let accepted ← match names with
    | [] => pure (checkProduction input requests records)
    | [name] => do
      let rules := [Rule.projection, .addition, .terminal, .occurrence]
      let some r := rules.find? (fun r => r.signature.name == name)
        | IO.eprintln "unknown guard function"
          return 2
      pure (checkFor r input requests records)
    | _ =>
      IO.eprintln "expected at most one function name"
      return 2
  if accepted then
    IO.println "accepted"
    return 0
  IO.println "rejected"
  return 1
