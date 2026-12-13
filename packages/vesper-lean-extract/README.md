# @vesper/lean-extract

Lean extraction (`src/lean.rs`, `src/lean_ir.rs`, `src/lean_nodes.rs`) in
Vesper, self-hosting wave SH5 lane 18 (#1341). Stage 2 uses this package
for Lean output and verification reports. The native Rust CLI and
differential tests retain the reference implementation.

Part 1 ports the head of the module `lean::extract_report` builds, which is
everything before the first source function:

| Rust (`src/lean.rs`) | Vesper |
|---|---|
| `prelude`, `arithmetic_simp_bundle`, `model_simp_bundle`, `divergence`, `fail_models` | `src/prelude.ves` |
| `adt_groups`, `lean_nodes::recursive_structs` (petgraph `tarjan_scc` over a `DiGraphMap`), the getters, the effect classes and lifts | `src/head.ves` |
| `lean_nodes::ty_with_fip` (no ambient monad) | `src/ty.ves` |
| `lean_nodes::{ident, source_name, source_ref, global}`, `Ident::new` | `src/build.ves` |
| the module wrapper (`import Std`, the option, `namespace Vesper`) | `src/lib.ves` |

The extractor writes the word stream that the `@vesper/lean-syntax` printer
reads (tags in `crates/vesper-lean-syntax/src/port.rs`) directly, instead of
building a tree and encoding it. Every text is a symbol of the
`@vesper/check-data` names table, so the table's bytes are the printer's
text pool. Errors keep Rust's order: types are checked in Rust's evaluation
order before they are written (`ty_error`), and the first error wins.

Part 2 ports the CFG extractor (`src/lean_ir.rs`), which the module uses
for eligible pure functions without fallible operations. Constructor folds
and guarded `u64` counters take the structured path to retain the pattern
or guard on the recursive edge. The measure can occur in any parameter
position and must agree on both edges of a two-function cycle.

| Rust (`src/lean_ir.rs`) | Vesper |
|---|---|
| `extract_function_nodes`' gate, `uses_defs`, `arm_bindings`, `liveness` | `src/cfg.ves` |
| `extract_closures`, `Emitter` (blocks, instructions, patterns, terminators), `project`, `lean_nodes::{update_place_typed, arith_term, tiled_op_term, typed_literal}` | `src/emit.ves` |
| `world.functions`, `world.calls`, the lifted closures | `src/fn_input.ves` |

The function reads the lowered program through `@vesper/place-ir`. Live
sets are bitsets whose bit order is Rust's `BTreeSet<Local>` order, so
block parameters come out in the same order.

Part 3a ports the structured extractor (`Generator::function` in
`src/lean.rs`) over the `Id` monad, for the functions the CFG gate refuses
that use no effects:

| Rust (`src/lean.rs`, `src/seq/lean.rs`) | Vesper |
|---|---|
| the function bodies (`Expr`, `Pattern`) and their types | `src/ast.ves` |
| the term builders of `lean_nodes` | `src/tm.ves` |
| `Generator` (scope, names, places, patterns, every expression form, sequence and tiled calls, closures) | `src/gen.ves` |

Part 3b ports the effects part of `Generator`: functions polymorphic in
their monad `m`, effect operations, handlers (`HandlerCPS` layers, lifts,
evidence, resumptions), effectful closures and calls. Nothing comes out as
`skip` any more.

Part 3c ports the rest of `extract_report`, so the port builds the whole
module:

| Rust (`src/lean.rs`) | Vesper |
|---|---|
| `order_definitions` (petgraph `tarjan_scc` over `Term::free_references`), `recursive_reach`, `omitted_executable_definitions` | `src/module.ves` |
| the `$fuel` companions (`Generator` with `fuel`), `Totality` | `src/gen.ves`, `src/lib.ves` |
| `termination_kind`, structural folds and checked `termination_by` definitions | `src/gen.ves`, `src/module.ves`, `@vesper/lean-syntax` |
| `contracts`, `contract` (`$contract` and `$admissible` propositions) | `src/contract.ves` |
| the proof module | `src/lib.ves` |

`@vesper/lean-syntax` gains `free_references_at`, `term_end` and
`binders_end`, so the ordering reads references straight out of the word
stream.

## Input

The `@vesper/check-data` harness input (names, types, the world's ADTs),
then the effect section (`src/input.ves`): per effect, its name, generic
names, and per operation its name, parameters and result. The entry
`extract_head` returns the head's text, or `error: <message>`, packed by
`pack_text`.

The entry `extract_cfg_functions` reads the harness input, then the
@vesper/place-ir program section of the lowered program, then the
function sections (`src/fn_input.ves`): signatures, call types and
lifted closures. The encoder (`cfg_input` in the test) lifts each closure
the way `extract_closures` does (it lowers the world extended with the
lifted function) and adds the lifted function to the program, so Vesper
needs no lowering of its own. It returns, per source function, `none`, the
error, or the definitions as a module.

The entry `extract_structured_functions` reads the same input followed by
the AST section (`src/ast.ves`, with the handlers and the effect
declarations). It runs the CFG extractor as the gate and returns, per
source function, `none` (CFG path), the error, or the definition as a
module.

The entry `extract_module` reads the same input followed by the contract
section: per contract the function, its `requires_` predicate (or none)
and its `ensures_` predicate, then per function its generics (name, bound,
row). It returns the module, then `-- proof` and the proof module, then
`-- omitted`, `-- totality` and `-- contracts` lines, or `error: <message>`.

The original hybrid `lean_extract` swap used `extract_text`, which takes the
same input as bytes and returns only the module or `error: <message>`.
The Stage 2 driver now passes checked lowering directly to
`extract_text_bytes_from_lowering` for `vesper emit --emit lean` and
`extract_report_bytes_from_lowering` for `vesper verify --extract`.
The [proof report](../../docs/parallel-results/lean-extractor-proofs.md)
describes measured definitions, the fuel projection and combined contracts.

## Test

`tests/self_host_lean_extract.rs` compares the text with
`lean::extract` of each corpus world with its functions removed, byte for
byte, and checks that this head is a prefix of the full module's
declarations wherever the full extraction succeeds. Mutants cover the
refusals (128-bit fields, rows, effectful function fields, names Lean
cannot spell).

The corpus test checks the head, CFG declarations, structured functions,
lifted closures, signatures and both complete module reports in a single
pass. It also runs the unoptimized JIT for the head and CFG on every
seventh world. All comparisons require exact bytes, including line
endings. A structured `skip` does not receive credit for the reference
implementation's output.

The separate `cfg_functions_match_rust_on_test_sources` and
`structured_functions_match_rust_on_test_sources` tests use the Vesper
programs in `tests/lean*.rs` and `tests/tiled.rs`, tiled-sequence programs
and mutants with names Lean cannot spell.

For part 3c, `modules_match_rust_on_the_corpus` streams the same checked
world through `extract_module` and `extract_module_from_lowering`.
Each must reproduce the rendered `lean::extract_report`, including the
executable module, proof projection, omissions, totality, contracts or
first refusal. An input that cannot be encoded fails the comparison.
The two test-source checks cover the same encodings on programs and
mutants. The combined contract test also compares a projected `inout`
write to a generic record with two labeled failures, a handled state
effect and recursion.

Run `aspect ci flip-gate -- lean-extract --portable` for the full gate.
The timing workload runs each ABBA pair on a checked world before
releasing it. The Vesper side includes lifting and encoding. Timing
does not establish semantic agreement.
