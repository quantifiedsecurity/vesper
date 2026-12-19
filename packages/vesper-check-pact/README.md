# @vesper/check-pact

Trait resolution of the Vesper checker, on the tables of
[`@vesper/check-data`](../vesper-check-data/README.md). Types are `u32` ids
of one hash-consed arena, names are interned symbols, and declarations are
flat tables with list ranges into shared pools. Coherence and solving are
done by `@vesper/pact` (`crates/vesper-pact/vesper`).

| File | Contents |
|---|---|
| `src/decl.ves` | Traits, conformances (canonical `impl`s and named `model`s), `use model` declarations, bounds, and the ADT and effect items whose signatures may not mention projections, as flat tables, with their decoder |
| `src/tyops.ves` | Type operations: projection encodings, `contains_projection`, `mentions`, `conform_type`, `compatible`, the impl-key encoding and `row_arg` |
| `src/frontend.ves` | The declaration pass: collecting local declarations, validating traits and conformances, comparing signatures, collecting bounds, associated-type cycles |
| `src/deps.ves` | Dependency loading and cross-package trait reference checks |
| `src/session.ves` | The coherence-gated Pact session: lowers checked declarations to `@vesper/pact`, checks modal well-formedness, answers queries bound to a revision |
| `src/session_input.ves`, `src/session_tables.ves` | The session's codecs, identity tables, mode schemes and diagnostic formatting |
| `src/sha256.ves` | SHA-256, for the session's content revisions |
| `src/resolve.ves` | Call resolution and projection normalization |
| `src/mono_plan.ves` | Monomorphization: instance planning and evidence resolution |
| `src/mono_check.ves` | Monomorphization: bound closure and obligation checks |
| `src/builtin_traits.ves` | Derivation of the builtin `Eq`, `Ord` and `Hash` traits |
| `src/modes.ves` | Constructor mode-scheme derivation |
| `src/refinement.ves` | Finite Boolean contracts over argument valuations |
| `src/lib.ves` | The entries (`check_pact_declarations`, `check_pact_session`, `check_pact_resolve`, `check_pact_mono_plan`, ...) and the session accessors |

Diagnostics are text lines `CODE START END MESSAGE`. The trait example in
[`examples/traits`](../../examples/traits/README.md) shows the language
features this package checks.
