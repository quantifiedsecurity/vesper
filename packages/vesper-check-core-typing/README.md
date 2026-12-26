# @vesper/check-core-typing

The core typing pass of the Vesper checker: type relations, patterns and
exhaustiveness, expression typing, effect handlers, regions, and the integer
facts that decide which operations may fail. It is built on the tables of
[`@vesper/check-data`](../vesper-check-data/README.md) and only computes over
its input (capability ceiling `Fail`, `Alloc`). `@vesper/stage2`,
`@vesper/check-diagnostics`, `@vesper/check-lower-input` and
`@vesper/place-ir-lower` use it.

| File | Contents |
|---|---|
| `src/ints.ves` | Integer literal values (a sign and a 128-bit magnitude) and the `fits` / default-kind rules |
| `src/relations.ves` | `compatible`, `effects_include`, `refine_annotation`, `unresolved`, `union_rows`, `join_types` and `infer` |
| `src/patterns.ves` | `is_uninhabited`, `matrix_covered`, `irrefutable` and match coverage (E0212) |
| `src/exprs.ves` | Expression typing over a pre-order expression table (`Ck`, `check_exprs`) |
| `src/methods.ves` | String literals, the primitive `String`/`Str` and sequence methods, string comparisons, receiver types |
| `src/handlers.ves`, `src/handler_groups.ves` | The handler rule: handled body, return and operation clauses, continuation rows and outgoing effects |
| `src/regions.ves` | Region types, region operations `r.op(args)` and region annotations |
| `src/floats.ves` | Float intrinsics: math, conversions and bit reinterpretation |
| `src/intrinsics.ves` | Integer and place intrinsics (`wrapping_*`, rotations, `swap`, `replace`) |
| `src/vectors.ves` | The reserved `Vec::`, `Mask::` and `Isa::` intrinsics |
| `src/tiled.ves` | `TiledSeq`: constructors, operations, tile loads and the signature rule (E1504) |
| `src/fact_domain.ves` | The integer fact domain shared with `@vesper/stage2`'s fact walk |
| `src/opfacts.ves` | Operations that may raise `Fail[RuntimeError]` or `Fail[ArithOverflow]` |
| `src/callfacts.ves` | Result ranges of calls, which bound a call's value for `opfacts.ves` |
| `src/moves.ves` | The places closures and handlers move, for the Place IR lowering input |
| `src/str_results.ves` | Functions returning `Str` must return static text (E1530) |
| `src/unhandled.ves` | Marks effect requirements whose diagnostics core typing does not produce |
| `src/report.ves` | Diagnostics as text rows |
| `src/lib.ves` | The entries (`core_typing_relations`, `core_typing_patterns`, `core_typing_exprs`) |

Types are ids of the check-data arena, so copying a type is a word copy and
`==` is one compare. Patterns are rows of one flat table; pattern 0 is the
wildcard that specialization fills missing payloads with.

## Limitations

The expression checker reports a function it cannot type as skipped, and
`unhandled.ves` marks functions whose effect diagnostics (E0400, E0401,
E0406) may be incomplete, so consumers know where its results stop. The
`Isa[P]` requirements of vector intrinsics and the region flow rule (E0796)
are checked elsewhere.
