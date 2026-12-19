# @vesper/check-tensor-types

The tensor shape checker: shape kinds, symbolic dimensions, dtypes,
substitution, inference and the per-function obligations, and the lowering
of a tensor module to core syntax.

## Entry point

`check_tensor_types(in input: Str) -> ChunkSeq[u64]` takes one source file
plus the results of the wire layout check and returns a text report packed
with `@vesper/check-data::pack_text`. `src/lib.ves` documents the input
layout and the report format: `inactive` for a file with no tensor use, else
the diagnostics (code, span, message), the ADT kinds and every signature with
its generics, parameters, result, KV pool and obligations.

## Files

| File | Contents |
|---|---|
| `src/state.ves` | Hash-consed dimension and type ids, dtype words, diagnostics |
| `src/kinds.ves` | The `adt_kinds` fixed point, scope lookups, AST accessors |
| `src/subst.ves` | Association-list substitution with mark and undo, `unify`, `settle` |
| `src/infer.ves` | Signatures, bodies, tensor and pool operations, `analyze` |
| `src/ast_input.ves` | Binary `Ast` decoder |
| `src/codes.ves` | The named values the modules share (kinds, tags, codes, ASCII bytes) |
| `src/elaborate.ves` | The lowering printed as text |
| `src/elaborate_ast.ves` | The lowering as an `Ast`, behind the tensor prelude |
| `src/wire.ves` | The layout check for explicit-endian structs and the quantized block formats |
| `src/lib.ves` | Input decoder and report writer |

## Lowering and the checker chain

`src/elaborate_ast.ves` lowers a module that passed the shape pass to core
syntax as an `Ast`: tensor types erased, tensor-only generics dropped, a
hidden `$dim_N: u64` parameter per dimension, the dimensions passed at each
call, and the tensor prelude's declarations first. `elaborate.ves` prints the
same lowering as text. `src/wire.ves` is the part of the wire check the chain
needs: structs of explicit-endian integers, `ByteArray[N]` and `ZeroPad[N]`,
whose layout has no padding.

`elaborate_module` answers `TensorStage`: `NoTensors` for a module that does
not use tensor types, `TensorRefused` when it has a shape diagnostic, another
wire layout, or an item other than types and functions, else `TensorLowered`.
`@vesper/check-diagnostics` types the lowered module and points its
diagnostics at the source through `Elaborated`'s synthetic-span map, and
`@vesper/check-lower-input` runs the post-checks on it.
