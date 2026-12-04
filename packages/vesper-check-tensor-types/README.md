# @vesper/check-tensor-types

The checker half of `src/tensor_types` in Vesper (self-hosting wave SH2,
lane 14, #1186): shape kinds, symbolic dimensions, dtypes, substitution,
inference and the per-function obligations. Rust stays the default checker;
nothing here replaces Rust code.

## Entry point

`check_tensor_types(in input: Str) -> ChunkSeq[u64]` takes one source file
plus the results of the Rust wire layout checker (`src/tensor_types/wire.rs`
stays in Rust) and returns a text report packed with
`@vesper/check-data::pack_text`. The input layout and the report format are
written down in `src/lib.ves`. The report matches `tensor_types::analyze`
line for line: `inactive` for a file with no tensor use, else the
diagnostics (code, span, message), the ADT kinds and every signature with
its generics, parameters, result, KV pool and obligations.

## Files

| File | Rust | Vesper |
|---|---|---|
| `src/state.ves` | `dim.rs`, `types.rs` (`Dim`, `DType`, `Ty`, `Display`) | hash-consed dimension and type ids, dtype words, diagnostics |
| `src/kinds.ves` | `infer.rs` kind collection, `mentions_tensors`, scopes | `adt_kinds` fixed point, scope lookups, AST accessors |
| `src/subst.ves` | `infer.rs` `Subst`, `unify`, `settle` | association-list substitution with mark/undo instead of clone |
| `src/infer.ves` | `infer.rs` signatures, bodies, tensor and pool ops, `analyze` | the same arms in the same order |
| `src/lib.ves` | | input decoder and report writer |
| `src/codes.ves` | `codes`, `dim::MAX_DIM` | the named values the modules share (kinds, tags, codes, ASCII bytes) |
| `src/elaborate.ves` | `elaborate.rs` | the lowering printed as text, for the differential |
| `src/elaborate_ast.ves` | `elaborate.rs` | the lowering as an `Ast`, behind the tensor prelude |
| `src/wire.ves` | `wire.rs` | the layout check for explicit-endian structs and the quantized block formats |

## Tests

`tests/self_host_check_tensor_types.rs` compares the port with Rust over the
fixtures, the checker's own test sources, seeded mutants (set
`TENSOR_MUTANTS` per fixture, default 40) and the repository corpus.
`abba_against_rust` (ignored; `CHECK_HARNESS_SPEED=1`) times both.

**Function budget.** The port was written when the native JIT refused a
package with more than 1,024 monomorphized functions. This package plus
`@vesper/ast` lowering came to 1,054, so small one-line helpers are written
inline at their call sites (999 functions). #1231 raised the limit to 4,096.

## Lowering and the checker chain (#5781)

`src/elaborate_ast.ves` lowers a module that passed the shape pass to core
syntax as an `Ast` (`elaborate.rs`): tensor types erased, tensor-only generics
dropped, a hidden `$dim_N: u64` parameter per dimension, the dimensions passed at
each call, and the tensor prelude's declarations first. `elaborate.ves` prints the
same lowering as text for the differential. `src/wire.ves` is the part of
`wire::check` the chain needs: structs of explicit-endian integers, `ByteArray[N]`
and `ZeroPad[N]`, whose layout has no padding.

`elaborate_module` answers `TensorStage`: `NoTensors` for a module that does not use
tensor types, `TensorRefused` when it has a shape diagnostic, another wire layout or
an item other than types and functions (Rust keeps those), else
`TensorLowered`. `@vesper/check-diagnostics` types the lowered module and points
its diagnostics at the source through `Elaborated`'s synthetic-span map, and
`@vesper/check-lower-input` runs the post-checks on it.
