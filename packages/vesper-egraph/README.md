# @vesper/egraph

An e-graph for the compiler's equality saturation passes: pure integer
expressions in [`@vesper/optimize`](../vesper-optimize/README.md) and memory
observations in [`@vesper/ir-opt`](../vesper-ir-opt/README.md). Both rule sets
are small, so this package implements the parts of egg and egglog they use,
not a general egglog. It also holds the arena fusion rules that
`@vesper/optimize` applies to arena requests.

| File | Contents |
|---|---|
| `src/graph.ves` | Hash-consed e-nodes in flat tables, union-find, `add`, `union`, `rebuild` |
| `src/rules.ves` | Patterns, the e-matching compiler, guards, the relation table |
| `src/run.ves` | Search and apply, the bounded runner, and egglog-style `(run n)` |
| `src/extract.ves` | `AstSize` extraction and the best expression |
| `src/arena.ves`, `src/tail_arena.ves` | Arena requests and the tail-arena fusion, one equality class per statically known request |
| `src/util.ves` | Total reads of the flat tables |
| `src/lib.ves` | The math language and its rules, the memory terms and rules, and the entries `egraph_math` and `egraph_memory` |

The Lean proofs of the arena and lookup rules are in [`proofs/`](proofs).

## Data

An e-node is an operator, one `i64` of data (a constant, a variable number,
a place) and up to two children. An operator's arity is fixed by the
language table a graph is made with. The memory terms `(Write S i64 V)`,
`(Barrier S i64)` and `(Read S i64)` keep their `i64` as data, so one
e-node shape covers both passes. Ids are `u32`; every table is a
`ChunkSeq` of scalars indexed by id.

## Algorithm

The graph follows egg's algorithm in every detail that decides a result:

- An id is made only for a new class, and `r_*` holds each id's original
  e-node, append-only, so a certificate can replay it.
- A union makes the class with more parents the root (ties keep the first
  argument); parent lists keep their order (the shorter list is appended)
  and a union pushes the absorbed class's parents onto the pending stack.
- The hash-cons keeps stale keys, so its size is egg's `total_size()`, which
  the node limit reads.
- A rebuild sorts and deduplicates each class's canonical e-nodes (operator
  in variant order, data, children), so e-matching yields substitutions in a
  fixed order.
- The runner checks limits, runs the hook, searches every rule, applies rule
  by rule and rebuilds, with a match cap and record and id caps.
- Extraction takes the first least-cost e-node in sorted order and replaces
  it only with a strictly cheaper one.

Classes are visited in ascending id order when a rule is searched and when
the extractor passes over them. egg visits them in its hash map's order,
which differs between platforms, so this package can extract a different
term of equal cost than egg would; its own results are the same on every
platform.
