# @vesper/backend-checks-input

This package supplies `@vesper/backend-checks` with SH7 function tables,
machine code and metadata (#6828).

| Module | Responsibility |
| --- | --- |
| `clif.ves` | one function's CLIF section (name, values, stack slots, blocks, instructions) from `@vesper/cranelift-native`'s `Func`, as `clif` of `tests/common/backend_checks_input.rs` does from a `cranelift_codegen::ir::Function` |
| `opcodes.ves` | the Cranelift opcode name, verifier code, properties and instruction format of each instruction shape |
| `ssa.ves` | Validate block layout, branch arguments, SSA dominance, operand shapes and call signatures before traversing a finished function. |
| `machine.ves` | Extract code words, unwind frame sizes and sorted libcall names for the stack verifier from the SH7 encoder. |
| `build.ves` | Assemble an emitted program, source functions and capability facts in a verifier context. |
| `capabilities.ves` | Derive source rows and verifier policies with the typed program and policy walker from `@vesper/check-effects`. |
| `source_wire.ves` | Transfer the verifier's source and policy tables across a front-end heap reset, including symbol spellings and the NaN canonicalization requirement. |
| `atomic.ves` | Check ISR reachability, guard balance, lock ordering and forbidden effects over the whole program. |
| `mmio.ves` | Resolve constant addresses and track read-modify-write dependencies through block parameters. Apply `@vesper/silicon`'s register rules. |
| `instrument.ves` | Add native coverage counters, comparison records, fuel checks and a stack limit to SH7 tables before machine lowering. |

## Verification

Start with `build::begin`. Before dropping the typed front end, pass the
checker context and its `@vesper/check-effects::prog::Prog` to
`capabilities::capture`. This copies function and parameter names, records
closure capabilities and specialization flags, and derives policies for
the capability mode. A DetFloat function or closure requires NaN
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

## Qualification

`crates/vesper-codegen-swap-test/tests/self_host_native_lib.rs` compares
opcode properties, encoded function tables and verifier verdicts against
Cranelift. The verdict test also removes the entry terminator on both
sides for each trace. The source test compares all source and policy
fields against the Rust verifier's encoder on the capability fixtures.
Package tests cover tight stack budgets, malformed SSA, MMIO, atomic
findings and coverage object emission.

The Stage 2 driver still needs to preserve the captured metadata across
its front-end heap reset, supply the lowered instance and ABI rows, and
apply the resulting policy before accepting an object. Keep the Rust
reference until corpus, target and runtime comparisons qualify the
entire path.
