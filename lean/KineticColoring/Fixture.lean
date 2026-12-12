import KineticColoring

/-!
Stdin driver for the executable Lean model using a batch of input lines.

Build and run (the Rust test `crates/vesper-kinetic/tests/lean_model.rs`
does this):

```sh
(cd lean && lean -o "$out/KineticColoring.olean" KineticColoring.lean)
LEAN_PATH="$out" lean --run lean/KineticColoring/Fixture.lean < cases
```

Each input line is space-separated decimal naturals: `0 x y z` prints
`interleave 10 x y z` and the three deinterleaved axes; `1 a1 b1 a2 b2 ...`
prints the colours `colorAll` assigns to the constraints `(a1, b1), (a2, b2),
...` in that order; `2 k b1 .. bk k' ...` prints the colours `colorAllSets`
assigns to the length-prefixed body lists in that order; `3 x y z` prints `interleave 21 x y z` (the LBVH's
63-bit code). After one header naming the model and its claim boundary,
each output line answers one input line. An unparseable line prints `error`.
-/

namespace Vesper.KineticColoring.Fixture
open Vesper.KineticColoring

def pairs (bodies : List Nat) : Option (List Constraint) :=
  let (pending, constraints) := bodies.foldl (fun (pending, constraints) body =>
    match pending with
    | none => (some body, constraints)
    | some first => (none, (first, body) :: constraints))
    ((none, []) : Option Nat × List Constraint)
  if pending.isNone then some constraints.reverse else none

/-- Length-prefixed body lists: `k b1 .. bk k' ...`. -/
def sets (bodies : List Nat) (fuel : Nat) : Option (List SetConstraint) :=
  Nat.rec (fun remaining => if remaining.isEmpty then some [] else none)
    (fun _ readTail remaining =>
      match remaining with
      | [] => some []
      | k :: rest =>
        if k = 0 || rest.length < k then none
        else (readTail (rest.drop k)).map ((rest.take k) :: ·))
    fuel bodies

def runCase : List Nat → Option String
  | [0, x, y, z] =>
    let m := interleave 10 x y z
    some s!"{m} {deinterleaveX 10 m} {deinterleaveY 10 m} {deinterleaveZ 10 m}"
  | [3, x, y, z] => some s!"{interleave 21 x y z}"
  | 1 :: rest => (pairs rest).map fun cs =>
    " ".intercalate ((colorAll cs).map (fun x => toString x.2))
  | 2 :: rest => (sets rest rest.length).map fun cs =>
    " ".intercalate ((colorAllSets cs).map (fun x => toString x.2))
  | _ => none

def loop (stdin : IO.FS.Stream) (stdout : IO.FS.Stream) : IO Unit := do
  for line in (← stdin.lines) do
    let fields := (line.trimAsciiEnd.toString.splitOn " ").filter (· ≠ "") |>.map String.toNat?
    let out :=
      if fields.all Option.isSome then
        (runCase (fields.filterMap id)).getD "error"
      else "error"
    stdout.putStrLn out

end Vesper.KineticColoring.Fixture

def main : IO Unit := do
  let stdout ← IO.getStdout
  stdout.putStrLn s!"{Vesper.KineticColoring.modelId} | {Vesper.KineticColoring.modelClaim}"
  Vesper.KineticColoring.Fixture.loop (← IO.getStdin) stdout
