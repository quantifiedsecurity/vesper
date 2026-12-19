# @vesper/backend-checks

The checks that run on emitted code: the native verifiers over the Cranelift
functions that native lowering emits, and the host side of native coverage.
The package only computes over its input (capability ceiling `Fail`,
`Alloc`). [`@vesper/backend-checks-input`](../vesper-backend-checks-input/README.md)
builds that input from the native backend's tables.

| Module | Contents |
| --- | --- |
| `input.ves` | Decoder of the verifier input: the emitted functions as CLIF tables, world and capability facts, the policy and the source |
| `ops.ves` | The Cranelift opcodes and instruction formats the verifiers tell apart |
| `consttime.ves` | Vault's constant-time taint verifier |
| `stack.ves` | The stack verifier's prologue measurement and call graph |
| `stack_bound.ves` | The shared worst-case stack analysis and its rendering |
| `realtime.ves` | Resonance's CLIF call graph; the confinement check itself is in `@vesper/resonance` |
| `detfloat.ves` | Kinetic's DetFloat audit |
| `verify.ves` | `verify_emitted`, the capability policies, and the verification step of native builds |
| `coverage.ves` | The host side of native coverage: argument checks, run outcome, result and feeds |
| `report.ves`, `util.ves` | Report text and rows, sequence access and output helpers |
| `lib.ves` | `render` and the entries |

## Input

Everything Cranelift computes is input: the CLIF tables (values, blocks,
instructions with opcode properties), the machine code compiled with the
object ISA, and `verify_function`'s verdict. The verifiers' logic is not.
`input.ves` documents the word layout.

## Entries

- `backend_verify(in input: Str) -> ChunkSeq[u64]`: the report dump packed
  by `pack_text` (`render`'s text, `--`, then one line per report field), or
  `error <message>`.
- `backend_verify_count(in input: Str) -> u64`: findings plus notes, for
  timing.
- `backend_verify_decode(in input: Str) -> u64`: decoding only, the timing
  baseline.
- `backend_coverage_feed(in input: Str) -> ChunkSeq[u64]`: one coverage run's
  dump packed by `pack_text`: the outcome, the result, fuel left,
  comparisons executed and both feeds, or `error <message>`. The input
  layout is in the header of `coverage.ves`.

## Reusing the stack analysis

`stack_bound.ves` works on words so other checks can wrap it: build a `StackGraph` (`graph_new`) and a `StackPol` (`pol_new`),
call `analyze_stack(in names, in graph, in policy, inout report)`, and read
`report.sr` / `report.sf` (layout in the module header), or print them with
`render`.
