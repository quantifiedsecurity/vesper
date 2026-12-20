import GrammarCertificate

/-! Differential replay of the production, table and decision rows exported by
vesper-oracles. Symbols and tokens remain distinct even when spelled alike. -/

namespace Vesper.GrammarNonMalleability.LL.Certificate

private def rejectChanges : IO Unit := do
  -- Keep the empty successful trace distinct from both failure tags.
  let traces : List Wire.Record :=
    [.trace 0 (.ok #[]) [], .trace 0 (.error .exhausted) [], .trace 0 (.error .rejected) []]
  let some [.trace 0 (.ok empty) [], .trace 0 (.error .exhausted) [], .trace 0 (.error .rejected) []] :=
      Wire.readRecords (Wire.render traces)
    | throw (IO.userError "trace encoding lost a terminal outcome")
  unless empty.isEmpty do throw (IO.userError "empty trace changed")
  for bad in ["grammar\t02\tS\tEOF\n", "rule\tS\txa\n", "first\tS\ta\r\n",
      "pick\tS\t0\ta", "trace\t1\t1,\n"] do
    if (Wire.readRecords bad).isSome then throw (IO.userError "accepted a malformed grammar row")
  let pick := Wire.Record.pick "S" 0 ["a"]
  if (Wire.load [pick, pick] {}).isSome then throw (IO.userError "accepted a repeated decision")

def replay (path : System.FilePath) : IO Unit := do
  rejectChanges
  let some records := Wire.readRecords (← IO.FS.readFile path)
    | throw (IO.userError "invalid grammar certificate encoding")
  let .header k start eof :: body := records
    | throw (IO.userError "missing grammar header")
  let some data := Wire.load body {}
    | throw (IO.userError "duplicate header or decision")
  if data.rows.isEmpty || data.decisions.isEmpty || data.cases.isEmpty then
    throw (IO.userError "incomplete grammar certificate")
  unless Wire.validates start eof k data do
    throw (IO.userError "grammar certificate or trace rejected")
  let rules := data.rows.toList
  let f := Wire.facts data.first
  let h := Wire.facts data.follow
  let decisions := data.decisions
  let pick := choose decisions
  let g := fromRows start eof rules
  unless k == Casts.width && Casts.checks g decisions do
    throw (IO.userError "cast decision family disagrees with scanner and parser")
  let castRow := decisions.getD Casts.tail {}
  let wrap := Casts.spelling .wrap
  let absent := castRow.erase [wrap, "u8"]
  let float := castRow.insert [wrap, "f64"] (Casts.index .wrap)
  if Casts.checks g (decisions.insert Casts.tail absent) ||
      Casts.checks g (decisions.insert Casts.tail float) then
    throw (IO.userError "accepted an altered cast decision")
  unless k == PassModes.width && PassModes.checks g decisions do
    throw (IO.userError "pass mode decision family disagrees with scanner and parser")
  let passRow := decisions.getD PassModes.nonterminal {}
  let escrowAbsent := passRow.erase [PassModes.spelling .escrowMode, PassModes.sampleFollow]
  let bogusMode := passRow.insert ["bogus_mode", PassModes.sampleFollow] (PassModes.index .inMode)
  if PassModes.checks g (decisions.insert PassModes.nonterminal escrowAbsent) ||
      PassModes.checks g (decisions.insert PassModes.nonterminal bogusMode) then
    throw (IO.userError "accepted an altered pass mode decision")
  unless k == Brackets.width && Brackets.checks g decisions do
    throw (IO.userError "bracket postfix decision family disagrees with scanner and parser")
  let bracketRow := decisions.getD Brackets.nonterminal {}
  let checkedAbsent := bracketRow.erase ["?", "IntLit"]
  let wireWrong := bracketRow.insert ["u16be", "]"] Brackets.checkedIndex
  if Brackets.checks g (decisions.insert Brackets.nonterminal checkedAbsent) ||
      Brackets.checks g (decisions.insert Brackets.nonterminal wireWrong) then
    throw (IO.userError "accepted an altered bracket postfix decision")
  -- Independent negative checks for missing facts and wrong decision indices.
  if check start eof rules k (fun _ => []) h pick ||
      check start eof rules k f (fun _ => []) pick ||
      check start eof rules k f h (fun _ _ => none) ||
      check start eof rules k f h (fun name word => (pick name word).map Nat.succ) then
    throw (IO.userError "accepted an altered grammar certificate")
  let extra := decisions.insert start ((decisions.getD start {}).insert (List.replicate (k + 1) eof) 0)
  if exactKeys g k f h extra then throw (IO.userError "accepted an extra decision")
  IO.println s!"Checked {data.rows.size} rules, {data.count} decisions and {data.cases.size} traces"

end Vesper.GrammarNonMalleability.LL.Certificate

def main (args : List String) : IO Unit := do
  let [path] := args | throw (IO.userError "expected a grammar certificate")
  Vesper.GrammarNonMalleability.LL.Certificate.replay path
