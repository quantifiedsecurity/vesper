
/- Appended by `.aspect/certificate-fuzz.axl` to a copy of
   `lean/KernelReceiptMain.lean` and compiled to native code. It answers one
   line per case of a batch file, `1` for accepted and `0` for rejected, and
   flushes each line so that a case that kills the process is identifiable.
   A batch is a run of cases, each three byte strings (manifest, receipt,
   pins) with a little-endian u64 length before each. -/

private def lengthBytes := 8

private def readPart (batch : ByteArray) (pos : Nat) : Option (ByteArray × Nat) := do
  let size ← Vesper.Kernel.Frame.readWord batch pos
  let start := pos + lengthBytes
  guard (start + size ≤ batch.size)
  return (batch.extract start (start + size), start + size)

def main (args : List String) : IO UInt32 := do
  let [path] := args | do IO.eprintln "usage: certificate-oracle BATCH"; return 2
  let batch ← IO.FS.readBinFile path
  let out ← IO.getStdout
  let mut pos := 0
  while pos < batch.size do
    let some (manifest, a) := readPart batch pos | return 2
    let some (receipt, b) := readPart batch a | return 2
    let some (pins, c) := readPart batch b | return 2
    pos := c
    let accepted := Vesper.Kernel.CLI.checkBytes manifest receipt pins
    out.putStrLn (if accepted then "1" else "0")
    out.flush
  return 0
