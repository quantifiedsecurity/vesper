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
and the other backends are still compared. A build of one file declines
function objects that a package build compiles
([#10171](https://github.com/robot-head/vesper/issues/10171)), so when a native
or Wasm build declines a program the tool builds the same text as a package. The last line counts the programs, how
many had at least two answers, and the declines of each backend. A `run-crash`
or a `wasm-build` can also come from a checker or lowering gap, so read the
program before treating it as a wrong answer.

## What the programs hold

`src/gen.ves` covers `u64`, `u32`, `u8`, `i64` and `bool` arithmetic, `if` and
`match`, loops, `ChunkSeq`, `Box` and structs and enums that own one, closures
(also held in structs), lazy variants, sequences of packed options, effect
handlers with and without state, `Fail`, `Option` with `?`, fixed arrays and
128-bit vectors. It also writes sequences of boxes, generic functions that take
callbacks, `unbox` and `reuse_hole`, and closures that perform an effect stored
in struct fields.

- Half the seeds leave out every type that owns a `Box`.
- Some of the seeds with boxes also use destination holes, writes through
  `Box(inout x)` patterns and lazy variants that own a sequence or a box.
- Sequences of packed options sit behind structs.
- Closure bodies call no generic function. The native build does not infer the
  type of an unannotated closure that calls one.
- The program size is set by the constants at the top of `src/gen.ves`. Larger
  programs are declined more often.
- Some of the seeds with boxes keep boxed closures in a sequence. Those leave
  out `?`, which `vesper check` declines beside a boxed closure
  ([#10173](https://github.com/robot-head/vesper/issues/10173)).
- A stored closure of a loop element is called through a function that borrows
  the element, because `vesper check` refuses the direct call
  ([#10174](https://github.com/robot-head/vesper/issues/10174)).
- Many seeds report a Wasm failure that is already filed: a callback lent
  `inout` inside a handler does not build
  ([#10170](https://github.com/robot-head/vesper/issues/10170)), and a stored
  closure built inside a handler reaches that handler
  ([#10183](https://github.com/robot-head/vesper/issues/10183)).
- Some seeds report a wrong answer that is already filed. In a Wasm package
  build, a handler clause that resumes and then reads its argument sees the
  later value of the local passed to the operation
  ([#10228](https://github.com/robot-head/vesper/issues/10228)). A native build
  loses an operation's argument when a caller of the handler has a sequence with
  the same name as the parameter
  ([#10230](https://github.com/robot-head/vesper/issues/10230)).
