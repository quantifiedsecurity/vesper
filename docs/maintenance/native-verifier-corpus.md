# Native verifier corpus

All 18 selected functions have written contracts in v2. The native checker verifies nine of them, up from five in the original baseline. The four new proofs cover the length and contents of both ChunkSeq fill helpers, the value of the FlatTable hash mixer on zero, and the BTree slice fallback on an out-of-bounds read. [v1 baseline](native-verifier-corpus-v1.json) · [v2 results](native-verifier-corpus-v2.json)

Run `aspect ci inventory-native-contracts -- --corpus-only` to reproduce the measurement. Add `--require-complete` to require a verified proof for every member. The JSON records each declaration and clause as a half-open byte range in a named source blob.

For annotated members, the runner parses and formats the original module. It checks the selected declaration with its source-adjacent clauses, erases a successful proof, and compares the formatted executable module with the original. A verdict of `invalid` means the verifier did not accept the input. Ghost erasure requires an accepted proof.

| Open proof | What remains to establish |
| --- | --- |
| FlatTable `insert`, `remove` | Relate probe slots and tombstones to dense key/value storage, including moved affine values and preservation of other bindings. |
| BTree `insert` | Show that leaf and internal-node splits preserve the abstract bindings and ordered traversal. |
| Sort `sort`, `stable_sort` | Track a permutation of original positions through generic comparisons, swaps and merges. Stable sort also needs the relative order of equal-key payloads. |
| Lexer `lex_step` | Connect the record result to the progress of each scanner called by `lex_at`. A source-level induction covers the normal-return branches. [Lexer argument](native-verifier-lexer-progress.md) |
| Parser `parse_build` | Connect successful parsing to EOF and ownership of every nontrivia input token in the final syntax tree. |
| Resolver `c_find` | Connect the returned offset to the name and kind of a declaration read from the input across recursive search. |
| Checker `c_check` | Prove that successful validation traverses every relevant declaration and function and propagates each failure. |
