# Native verifier corpus

The v4 native checker verifies 11 of 18 package functions. All 18 have written contracts. The latest added proof covers `c_find` against the complete Stage 1 checker unit. A successful lookup supplies the current declaration offset as a witness, and the recursive path forwards the same name and requested kind. [Current source results](native-verifier-corpus-v4.json)

All 18 selected functions have written contracts in v2. The native checker verifies nine of them, up from five in the original baseline. The four new proofs cover the length and contents of both ChunkSeq fill helpers, the value of the FlatTable hash mixer on zero, and the BTree slice fallback on an out-of-bounds read. [v1 baseline](native-verifier-corpus-v1.json) · [v2 results](native-verifier-corpus-v2.json)

Run `aspect ci inventory-native-contracts -- --corpus-only` to reproduce the measurement. Add `--require-complete` to require a verified proof for every member. The JSON records each declaration and clause as a half-open byte range in a named source blob.

For annotated members, the runner parses and formats the original module. It checks the selected declaration with its source-adjacent clauses, erases a successful proof, and compares the formatted executable module with the original. A verdict of `invalid` means the verifier did not accept the input. Ghost erasure requires an accepted proof.

In v3, the native checker verifies the original lexer progress clause. The lexer tests the candidate cursor before returning it, and a stalled active cursor raises a diagnostic. The executable comparison against the original lexer covers ordinary tokens, trivia and repeated EOF. [Lexer argument](native-verifier-lexer-progress.md) · [v3 results](native-verifier-corpus-v3.json)

Six contracts admit concrete counterexamples. Each inventory run compiles the witnesses against the package sources and checks their exported return values. The JSON preserves the native checker verdict and records each reproduced witness separately. The strict gate still requires a proof for every member.

| Contract | Execution that violates a written clause |
| --- | --- |
| FlatTable `insert` | A caller inserts key 1 and clears the public `vals` sequence. Inserting key 1 again leaves it without the supplied value. |
| FlatTable `remove` | A caller inserts two bindings, appends an extra value to `vals`, and removes the first key. The surviving key's value changes from 20 to 99. |
| BTree `insert` | A valid singleton receives a second distinct key. Under a compiler-accepted `Ord` model that compares distinct keys as `Greater` in both directions, the resulting traversal violates sortedness. |
| `sort`, `stable_sort` | The same comparator makes every permutation of two distinct keys violate the pairwise sortedness clause. |
| Parser `parse_build` | A legal `SyntaxMemory` handler discards writes and returns EOF for the first token. On empty source the parser returns a successful digest while the reported token count is zero. |

The v4 contracts retain the original postconditions and narrow the six domains. The FlatTable predicate checks that the probe slots, hashes, dense keys and values agree. Both operations require compatible key equality and hashing and must preserve the index invariant. Insert also bounds capacity so the load calculation fits in a word. BTree insertion and both sorts require reflexivity, reversal of strict comparisons, and transitivity of non-strict comparisons. The parser contract is scoped to `syntax_run`. The v4 report records the old executions under `replayed_v3_counterexample`. [Scoped results](native-verifier-corpus-v4.json)

The parser also requires coherent input accessors. `source_len` gives the length of one immutable byte stream and `source_byte` returns −1 outside that stream. The regression calls `parse_build` and inspects token count, EOF position and every nontrivia owner inside the production handler, before its region ends. It exercises empty input, trivia only, a function and multiple declarations with trailing trivia. Run `cargo test --test self_host_parse production_handler_preserves_parser_postconditions`. Proving the postcondition for every input still requires reasoning about writes from the recursive parser and reads from the sparse region. Lean extraction of the production entry stops at effectful iterative control flow. [In-handler check](../../tests/fixtures/self_host/parser_poststate.ves)

For `c_check`, the IR check explores both branches, follows the over-budget branch through error propagation, and checks the zero result and three ordered validator calls on every normal return. The Lean model establishes namespace uniqueness, visitation of every eligible declaration and the byte comparator's lexicographic order. Applying the two universal clauses to the package still requires connecting the decoded declaration list and validator call trace to the source execution. [IR check](../../tests/fixtures/self_host/validator_trace.rs) · [Declaration traversal proof](../../lean/CompilerDeclarationTraversal.lean)

Three sets of Lean lemmas cover parts of the remaining collection and sorting proofs.

| Package functions | Kernel-checked properties | Remaining source correspondence |
| --- | --- | --- |
| FlatTable `insert`, `remove` | Dense binding updates, removal and preservation of other bindings, masked probe progression, placement and tombstone updates. [Dense edits](../../lean/FlatTableDenseEdits.lean) | Relate resizing, rebuilding and updating the actual slot arrays to those operations. |
| BTree `insert` | Ordered fresh-key insertion, leaf splits and separator promotion preserving key and child sequences. [Insertion model](../../lean/BTreeInsertion.lean) | Relate arena writes, links, replacement and propagation through parent nodes to the model. |
| `stable_sort`, `sort` | Insertion and left-biased merging preserve original positions, order, and equal-key stability. [Run composition](../../lean/SortRunComposition.lean) | Establish the slice and scratch writes for stable sort and the partition and heap paths for introsort. |
