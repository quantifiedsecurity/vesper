# @vesper/place-ir-lower

Place IR lowering: it reads a checked world through
[`@vesper/check-data`](../vesper-check-data/README.md), lowers every function
body (including loops), threads the effect tokens, and writes the program as
[`@vesper/place-ir`](../vesper-place-ir) tables. The driver
(`@vesper/driver-front`) and the backends' input packages
(`@vesper/check-lower-input`, `@vesper/run-input`, `@vesper/export-build`,
`@vesper/lean-extract`, ...) use it.

| File | Contents |
|---|---|
| `src/ast.ves` | `Ast`: the function table, effect operation signatures, and every body as post-order rows of expressions and patterns (`read_ast`) |
| `src/ops.ves` | Pure resolvers for sequence, tiled sequence, vector, string and `Box` payload operations |
| `src/effect_args.ves` | Type arguments of effect operation calls written without them, taken from the checker's inference |
| `src/lower.ves` | `L`, the lowering state (working blocks and instructions over one scratch operand pool, the name scopes as an undo trail), `expr`, `flush`, `lower_all` and token threading |
| `src/specialize.ves` | For a native build, copies of the functions that receive a closure they cannot expand, with the closure built in |
| `src/handler_copies.ves` | For a native build, copies of the recursive functions under a handler whose clauses resume last or never resume, with each clause made a function |
| `src/recursive_state.ves`, `src/recursive_summary.ves` | Summaries of recursive state updates over bit-level word maps |
| `src/scalar_abort.ves` | Closed scalar catches expanded to proof CFG edges |
| `src/lib.ves` | The entries `ir_lower_words`, `ir_lower_native_words` and `ir_lower_read` |

## Input

The input is check-data's names, types and world, then the lowering section
(`src/ast.ves` documents the format). Rows are in post-order, so a row's
children have smaller ids. Expression types and the partial and overflowing
operations come from check-data's world. Sequence, tiled, vector and `Box`
operations, closures and handlers are written in full and resolved by the
lowering. Each call of a plain name carries an intrinsic class word for the
wrapping, bitwise, conversion, rotation and float intrinsics.

## Output

`ir_lower_words` returns the program as `put_program` words (names, types,
the program section) followed by two words: the number of functions lowered
and the number skipped.
