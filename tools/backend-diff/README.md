# backend-diff

Writes random valid Vesper programs and compares what `vesper run`, the native
executable and the Wasm component answer. It is run by hand and is not a CI job.

A program's `main` returns a `u64`. `vesper run` and Wasmtime give the whole
value and an executable gives its low byte as the exit status.

## Run it

Build the tool with a native `vesper`, then pass absolute paths:

```text
vesper build tools/backend-diff -o /tmp/backend-diff
/tmp/backend-diff run /path/to/vesper /path/to/wasmtime /tmp/out 1 500 /usr/bin/valgrind
```

`run VESPER WASMTIME OUT FIRST COUNT [VALGRIND]` checks the seeds `FIRST` to
`FIRST + COUNT - 1`, using `OUT` for its files. With `VALGRIND`, each native
executable runs under it, and an invalid access or a leak is a finding. One
process uses one core; run several with different `OUT` directories and seed
ranges to use more.

`print SEED` writes the program of a seed to standard output. A seed always
gives the same program for the same build of the tool.

## Findings

Each finding prints `seed N KIND: ...` and saves the program as
`OUT/fail-N-KIND.ves`.

| Kind | Meaning |
| --- | --- |
| `differ` | two backends answered different numbers |
| `run-crash` | `vesper run` failed |
| `native-build`, `wasm-build` | a build failed without saying it declines the program |
| `native-crash` | the executable died on a signal |
| `native-memory` | Valgrind reported an invalid access or a leak |
| `wasm-trap` | the component trapped |

A backend that declines a program as not yet supported is counted, not reported,
and the other backends are still compared. The last line counts the programs, how
many had at least two answers, and the declines of each backend. A `run-crash`
or a `wasm-build` can also come from a checker or lowering gap, so read the
program before treating it as a wrong answer.

## What the programs hold

`src/gen.ves` covers `u64`, `u32`, `u8`, `i64` and `bool` arithmetic, `if` and
`match`, loops, `ChunkSeq`, `Box` and structs and enums that own one, closures
(also held in structs), lazy variants, sequences of packed options, effect
handlers with and without state, `Fail`, `Option` with `?`, fixed arrays and
128-bit vectors.

- Half the seeds leave out every type that owns a `Box`.
- Some of the seeds with boxes also use destination holes, writes through
  `Box(inout x)` patterns and lazy variants that own a sequence or a box. The
  native build does not build holes yet ([#9646](https://github.com/robot-head/vesper/issues/9646)),
  so each such program is a `native-build` finding that names `fill_ctor`.
- Sequences of packed options sit behind structs, because `vesper check`
  declines a shift or conversion in a function that holds one
  ([#9922](https://github.com/robot-head/vesper/issues/9922)).
- A struct literal in a generated program goes through a function, so that it
  can stand in an `if` condition ([#9924](https://github.com/robot-head/vesper/issues/9924)).
- The function behind the `Isa` dispatch is not named `body`
  ([#9923](https://github.com/robot-head/vesper/issues/9923)).
- Closure bodies call no generic function. The native build does not infer the
  type of an unannotated closure that calls one.
- The program size is set by the constants at the top of `src/gen.ves`. Larger
  programs are declined more often.
