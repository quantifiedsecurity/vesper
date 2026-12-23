# Native verifier corpus

The corpus is a fixed cohort of 18 production functions with written
contracts (FlatTable `insert` and `remove`, BTree `insert`, `stable_sort` and
`sort`, the parser's `parse_build`, the checker's `c_check`, and smaller
helpers), plus two supporting functions. They are part of the wider
760-function sample measured in [production proof coverage](native-verifier-coverage.md).

## Commands

```sh
aspect ci inventory-native-contracts -- --corpus-only
aspect ci inventory-native-contracts -- --corpus-only --require-complete
aspect ci inventory-native-contracts -- --refinements
```

Each command takes an optional Stage 2 compiler (`.wasm` or `.cwasm`) as its
last argument. `--corpus-only` checks the corpus with ordinary receipt-checked
`vesper verify`, and `--require-complete` fails unless every member verifies.
The JSON records each declaration and clause as a half-open byte range in a
named source blob.

`--refinements` replays the source-linked Lean proofs for the whole-function
obligations. It selects the listed declarations from their package blobs,
extracts them with their dependencies, runs `vesper verify --extract` on each
unit, audits the named theorems and their axioms, and runs the typed-source
checks. It records byte ranges, model hashes, theorem names, axioms and any
omitted executable definitions.

The typed-source checks are Rust tests that run in a worktree of the
`rust-compiler-final` tag. The replay stops at them when a source they read in
the checkout differs from the tag's copy.

## Data files

| File | Contents |
| --- | --- |
| [native-verifier-corpus-complete.json](native-verifier-corpus-complete.json) | The corpus with every member verified |
| [native-verifier-corpus-v3.json](native-verifier-corpus-v3.json) | Counterexamples that `.aspect/native-verifier-inventory.axl` replays |
| [native-verifier-corpus-v7.json](native-verifier-corpus-v7.json) | The public contracts and baseline that `.aspect/native-verifier-refinements.axl` and `.aspect/expanded-verifier-coverage.axl` read |
| `native-verifier-corpus-v1.json` to `-v6.json`, `native-verifier-refinements-v1.json` to `-v5.json`, `native-verifier-collection-refinements-v3.json` | Earlier recorded runs, kept as data |

## What the whole-function proofs cover

| Function | Source-linked proofs |
| --- | --- |
| FlatTable `insert`, `remove` | Both control flows, the two loops of `index_valid`, masked probing, cached hashes, rebuilding, return values and lookup after mutation. Removal also preserves every inequivalent key. |
| BTree `insert` | Comparator-directed descent, insertion through the four modeled branches, ordered cursor traversal and validity after insertion. Raw-heap proofs cover empty-root insertion, equal-key replacement, split-leaf links and creation of an internal root. |
| `stable_sort`, `sort` | The drivers, run intervals and alternating buffers for stable sort, and the quicksort, partition and heap paths for introsort. The models prove sortedness and a permutation; stable sort also preserves the order of equal keys. |
| Parser `parse_build` | The installed `syntax_run` handler and the EOF, progress and recovery branches of `parse_items`; token count, EOF offset and nontrivia ownership. |
| Checker `c_check` | The call order and recursive validator equations, which establish declaration visits and comparisons. |

The Lean models are in `lean/` (for example `FlatTableGrowth.lean`,
`BTreeDescent.lean`, `IntrosortPartition.lean`, `SortRunComposition.lean`,
`ParserBuild.lean` and `CompilerDeclarationTraversal.lean`). The source rules
that connect the production code to these models are in
`packages/vesper-verify-source/src`.

The proof that `lex_step` makes progress is written out in
[lexer progress](native-verifier-lexer-progress.md).
