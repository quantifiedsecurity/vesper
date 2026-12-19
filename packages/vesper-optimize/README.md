# @vesper/optimize

The AST arithmetic optimizer. It proposes rewrites of pure integer
expressions by equality saturation on [`@vesper/egraph`](../vesper-egraph/README.md),
records a certificate for each rewrite, and checks every certificate before
the rewrite is accepted. The driver (`@vesper/driver-front`,
`optimize_checked`), `@vesper/stage2` and the CLI use it.

| File | Contents |
|---|---|
| `src/ast_pass.ves` | The module walk. Checked expression types and source capacities stay attached to their original spans and nodes |
| `src/search.ves` | The bounded proof producer: the source's shallow terms, the proof-carrying union forest (`Builder`), constant folding of the prefix, the budgeted saturation search, extraction, and the replay of recorded applications into proofs |
| `src/witness.ves` | The certificate checker: `bind_source`, `validate_terms`, `compare_input`, `compare_output`, `build_candidate`, `check_rule`, `verify` |
| `src/budget.ves` | `Budget` (`work`, `metadata`, `names`, `reserve`) and a capacity counter beside each sequence |
| `src/input.ves` | `Tree` (an `@vesper/ast` `Ast` plus two capacity columns), `TypeRow`, `Cert` (`TermRow`, `ProofRow`) and their decoders |
| `src/arena_match.ves`, `src/arena_storage.ves`, `src/tail_arena.ves` | Arena request matching and the closed tail-arena byte allocator, selected only in the typed AST |
| `src/lib.ves` | The entries (`optimize_checked`, `optimize_module_bytes`, `optimize_propose`, `optimize_verify`, `optimize_decode`, `optimize_sizes`) |

## Budgets

The certificate checker is a resource-bounded gate. Every check, limit and
charge runs in a fixed order, and a result reports the error position and all
three spent counters. `metadata` is charged for every vector growth by the
capacity a growth would request (`max(required, 2 * capacity, 1)`), so
`budget::reserve` takes the length of the sequence and a `cap` counter that
models the capacity. Element sizes are the `S_*` constants in `witness.ves`,
their values on 64-bit targets.

The input carries what an AST does not keep: the capacities of the
candidate's strings and vectors and of the certificate's two vectors.
