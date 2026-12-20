import CrucibleShrink

/-! Differential fixture: reads lines `a1,a2,...;b1,b2,...` (either side may
be empty) and prints `smallerB a b` for each, after a header line. The check-crucible-lean-models
task compares the answers with the `(length, sum)` order of `ShrinkKey`. -/

open CrucibleShrink

def parseList (s : String) : Option (List Nat) :=
  if s.isEmpty then some [] else (s.splitOn ",").mapM String.toNat?

def loop (stdin : IO.FS.Stream) : IO Unit := do
  for line in (← stdin.lines) do
    let line := line.trimAsciiEnd.toString
    match line.splitOn ";" with
    | [a, b] =>
      match parseList a, parseList b with
      | some xs, some ys => IO.println (if smallerB xs ys then "true" else "false")
      | _, _ => IO.println "parse-error"
    | _ => IO.println "parse-error"

def main : IO Unit := do
  IO.println s!"{modelId} | {modelClaim}"
  loop (← IO.getStdin)
