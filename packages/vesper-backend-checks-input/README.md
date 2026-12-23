# @vesper/backend-checks-input

This package builds the input of [`@vesper/backend-checks`](../vesper-backend-checks/README.md)
from the native backend's function tables, machine code and metadata, so the
verifiers need no Cranelift function. `@vesper/export-build` and
`@vesper/native-lib` use it to verify and instrument native builds.

| Module | Responsibility |
| --- | --- |
| `clif.ves` | One function's CLIF section (name, values, stack slots, blocks, instructions) from `@vesper/cranelift-native`'s `Func` |
| `opcodes.ves` | The Cranelift opcode name, verifier code, properties and instruction format of each instruction shape |
| `ssa.ves` | Validate block layout, branch arguments, SSA dominance, operand shapes and call signatures before traversing a finished function. |
| `machine.ves` | Extract code words, unwind frame sizes and sorted libcall names for the stack verifier from the native encoder. |
| `build.ves` | Assemble an emitted program, source functions and capability facts in a verifier context. |
| `capabilities.ves` | Derive source rows and verifier policies with the typed program and policy walker from `@vesper/check-effects`. |
| `source_wire.ves` | Transfer the verifier's source and policy tables across a front-end heap reset, including symbol spellings and the NaN canonicalization requirement. |
| `atomic.ves` | Check ISR reachability, guard balance, lock ordering and forbidden effects over the whole program. |
| `mmio.ves` | Resolve constant addresses and track read-modify-write dependencies through block parameters. Apply `@vesper/silicon`'s register rules. |
| `instrument.ves` | Add native coverage counters, comparison records, fuel checks and a stack limit to the function tables before machine lowering. |

## Verification

Start with `build::begin`. Before dropping the typed front end, pass the
checker context and its `@vesper/check-effects::prog::Prog` to
`capabilities::capture`. This copies function and parameter names, records
closure capabilities, specialization flags and each function's calls to
functions with effects, and derives policies for the capability mode. A
capability function with no code of its own, such as one that performs at
its caller's handler, is verified as part of that caller. The backend marks
the source locations of the instructions it emits for a `Realtime` function
inside another (`SRCLOC_REALTIME` in `@vesper/check-data::util`), so for a
caller that is a realtime root only because of that function, the realtime
verifier checks the calls and loops of those instructions alone, handler
clauses that run there included. The DetFloat and ConstTime verifiers treat
such a caller as a whole. A DetFloat function or closure requires NaN
canonicalization on the emission target.

For separate front-end and emission processes, use
`source_wire::from_typed` to produce the source section and the required
NaN flag. Preserve its bytes alongside the native request. In the
emission process call `source_wire::restore` on a fresh context. A
truncated section, mode mismatch or incompatible NaN flag fails the build.

Intern emitted names through `ctx.names`, set the explicit `ctx.policy`
and call `build::emit` for each completed function with the target and
the module's declarations. Discard the context if capture or emission
fails. Run `@vesper/backend-checks::verify::run` on the completed context
and check both `ctx.failed` and `ctx.report`.
The stack verifier reads the actual instruction bytes independently of
the frame size recovered from DWARF CFI or Windows UNWIND_INFO.

Silicon's `atomic::check_atomic` requires machine facts for all functions
so that it can include compiler-generated libcalls. Request `V_STACK` at
emission. A false return means the program was incomplete. A successful
analysis appends findings to `ctx.raw_findings`. The separate
`mmio::check_function` takes the finished function and register model
before that function is dropped.

## Coverage

The AOT rewrite preserves the location and order of comparisons, selects
and jump tables after lowering. Allocate one writable symbol per module
with `instrument::define_buffer`. Use `replace` for argument stubs and the
result sink, and `rewrite` for ordinary functions. Discard the build on
failure. The host initializes the linked buffer, including its fuel and
stack limit, before each run. The site words and buffer layout are those
consumed by `@vesper/backend-checks::coverage`.

## Tests

The modules' `test` blocks cover tight stack budgets, malformed SSA, MMIO,
atomic findings, policies, the source wire and coverage object emission:

```sh
vesper test packages/vesper-backend-checks-input
```
