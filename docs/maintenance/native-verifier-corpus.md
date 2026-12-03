# Native verifier corpus

The v7 native checker verifies 11 of the original 18 functions and two supporting functions. For an arbitrary in-bounds index, the CLIF `set_u64` writer proves both readback and preservation of the entire sequence view. Deleting its store refutes the postcondition. [v7 source results](native-verifier-corpus-v7.json)

FlatTable's insert proof starts from a valid physical index. It follows a probe through replacement or fresh insertion, including a rebuild into a different capacity, and establishes both the previous binding and lookup at every key. The generic package check follows insertion and lookup through the cached hash test and the key comparator. A separate typed replay checks probe and rebuild steps on `FlatTable[u64, u64]`. An independent executable oracle checks 432 histories covering collisions, wraparound, tombstones, replacement, and growth. Shifting the replacement index by one fails both the extracted proof and the executable readback check. [FlatTable model](../../lean/FlatTableDenseEdits.lean)

BTree's proof follows comparator-directed search through an arbitrary number of ancestor rows. Leaf entries store dense value IDs. Under the tree's allocation and reverse-key invariants, inserting a fresh key or replacing an equivalent key returns the previous binding, and every other lookup retains its value. Production extraction covers row search, allocation, overlapping leaf shifts, split copies, parent splicing, internal row writes, and the value arena. The generic package checks follow the insertion and lookup drivers through each branch and loop backedge. The recursive row-copy workers use extracted fuel companions with explicit sufficient fuel. An independent oracle checks all 81 four-write histories over three keys and a 160-key trace crossing both leaf and internal splits. Writing the leaf slot as the value ID fails the extracted arena theorem and the executable oracle. [BTree model](../../lean/BTreeInsertion.lean) · [Source refinement replay](native-verifier-collection-refinements-v3.json)

These map results use the source refinement runner. Standalone native verification of the two public `insert` declarations still returns `invalid`. Their full contracts also include representation-validity obligations beyond lookup. The inventory records those verdicts alongside the bounded checks.

The v5 native checker verifies 11 of the original 18 package functions. All 18 have written contracts. Stable sort's `write_next` also passes parsing, checking, formatting and ghost erasure. Its contract specifies the destination's entire post-write view and the next output index. The report lists it under `supporting_members` so the original denominator stays comparable across versions. [v5 source results](native-verifier-corpus-v5.json)

In v4 the checker verified `c_find` against the complete Stage 1 checker unit. A successful lookup supplies the current declaration offset as a witness, and the recursive path forwards the same name and requested kind. [v4 results](native-verifier-corpus-v4.json)

All 18 selected functions have written contracts in v2. The native checker verifies nine of them, up from five in the original baseline. The four new proofs cover the length and contents of both ChunkSeq fill helpers, the value of the FlatTable hash mixer on zero, and the BTree slice fallback on an out-of-bounds read. [v1 baseline](native-verifier-corpus-v1.json) · [v2 results](native-verifier-corpus-v2.json)

Run `aspect ci inventory-native-contracts -- --corpus-only` to reproduce the measurement. Add `--require-complete` to require a verified proof for every member. The JSON records each declaration and clause as a half-open byte range in a named source blob.

For annotated members, the runner parses and formats the original module. It checks the selected declaration with its source-adjacent clauses, erases a successful proof, and compares the formatted executable module with the original. A verdict of `invalid` means the verifier did not accept the input. Ghost erasure requires an accepted proof.

In v3, the native checker verifies the original lexer progress clause. The lexer tests the candidate cursor before returning it, and a stalled active cursor raises a diagnostic. The executable comparison against the original lexer covers ordinary tokens, trivia and repeated EOF. [Lexer argument](native-verifier-lexer-progress.md) · [v3 results](native-verifier-corpus-v3.json)

Six of the earlier contracts admit concrete counterexamples. Each inventory run compiles the witnesses against the package sources and checks their exported return values. The JSON preserves the native checker verdict and records each reproduced witness separately. The strict gate still requires a proof for every member.

| Contract | Execution that violates a written clause |
| --- | --- |
| FlatTable `insert` | A caller inserts key 1 and clears the public `vals` sequence. Inserting key 1 again leaves it without the supplied value. |
| FlatTable `remove` | A caller inserts two bindings, appends an extra value to `vals`, and removes the first key. The surviving key's value changes from 20 to 99. |
| BTree `insert` | A valid singleton receives a second distinct key. Under a compiler-accepted `Ord` model that compares distinct keys as `Greater` in both directions, the resulting traversal violates sortedness. |
| `sort`, `stable_sort` | The same comparator makes every permutation of two distinct keys violate the pairwise sortedness clause. |
| Parser `parse_build` | A legal `SyntaxMemory` handler discards writes and returns EOF for the first token. On empty source the parser returns a successful digest while the reported token count is zero. |

The v4 contracts retain the original postconditions and narrow the six domains. The FlatTable predicate checks that the probe slots, hashes, dense keys and values agree. Both operations require compatible key equality and hashing and must preserve the index invariant. Insert also bounds capacity so the load calculation fits in a word. BTree insertion and both sorts require reflexivity, reversal of strict comparisons, and transitivity of non-strict comparisons. The parser contract is scoped to `syntax_run`. The v4 report records the old executions under `replayed_v3_counterexample`. [Scoped results](native-verifier-corpus-v4.json)

The parser also requires coherent input accessors. `source_len` gives the length of one immutable byte stream and `source_byte` returns −1 outside that stream. The regression calls `parse_build` and inspects token count, EOF position and every nontrivia owner inside the production handler, before its region ends. It exercises four valid inputs and four malformed inputs. Recovery cases require both a negative result and a recorded diagnostic. Run `cargo test --test self_host_parse production_handler_preserves_parser_postconditions`. Proving the postcondition for every input still requires reasoning about writes from the recursive parser and reads from the sparse region. Lean extraction of the production entry stops at effectful iterative control flow. [In-handler check](../../tests/fixtures/self_host/parser_poststate.ves)

In v4 the `c_check` IR check covered both branches, followed the over-budget branch through error propagation, and checked the zero result and three ordered validator calls on every normal return. The Lean model established namespace uniqueness, visitation of every eligible declaration and the byte comparator's lexicographic order. [IR check](../../tests/fixtures/self_host/validator_trace.rs) · [Declaration traversal proof](../../lean/CompilerDeclarationTraversal.lean)

The v4 collection and sorting models established the following properties.

| Package functions | Kernel-checked properties | Remaining source correspondence |
| --- | --- | --- |
| FlatTable `insert`, `remove` | Dense binding updates, removal and preservation of other bindings, masked probe progression, placement and tombstone updates. [Dense edits](../../lean/FlatTableDenseEdits.lean) | Relate resizing, rebuilding and updating the actual slot arrays to those operations. |
| BTree `insert` | Ordered fresh-key insertion, leaf splits and separator promotion preserving key and child sequences. [Insertion model](../../lean/BTreeInsertion.lean) | Relate arena writes, links, replacement and propagation through parent nodes to the model. |
| `stable_sort`, `sort` | Insertion and left-biased merging preserve original positions, order, and equal-key stability. [Run composition](../../lean/SortRunComposition.lean) | Establish the slice and scratch writes for stable sort and the partition and heap paths for introsort. |

## Equality in datatype proofs

Ordinary functions can return a nominal constructor, select a field, or return the value of a nested match. The verifier typechecks the executable signature and body with their datatype declarations. Each return expression supplies the value of `result` for that path's postcondition. Erasure removes the contract clauses and retains the body. These checks cover single-expression bodies with exhaustive matches over the supported datatypes.

Use `=~=` to compare snapshots of values with an abstract type parameter. For example, `@proof fn identity[T](in x:T) ensures x =~= x {}` holds for every instantiation. The same operator applies to an enclosing record or enum, including recursive types. Record field projection and match-arm captures preserve the field's declared type.

The datatype verifier accepts runtime `==` and `!=` for `bool`, `u64`, and supported concrete datatypes built from them. It checks every reachable constructor payload before applying structural equality. A `T: mod copy` parameter can hold a floating-point NaN, for which `x == x` is false. Runtime comparisons that depend on such a parameter receive `invalid`. A counterexample to a parametric snapshot claim uses an actual Boolean instantiation of its type parameters.

## Replay against package declarations

Run `aspect ci inventory-native-contracts -- --refinements` with Lean 4.35.0 and the repository Rust toolchain. The runner selects the listed declarations from their package blobs, extracts them together with their dependencies, and invokes `vesper verify --extract` on each unit. The runner also checks the traversal and merge models and invokes the named Rust tests against the production checker and sort units. The report records the byte ranges, model hash, theorem names, axioms and any omitted executable definitions. [Extraction results](native-verifier-refinements-v1.json)

| Whole-function obligation | Source-linked result in v5 | Still open |
| --- | --- | --- |
| FlatTable `insert`, `remove` | The resize decision leaves room for insertion. Moving the last dense key into a hole preserves each other surviving key position. | Relate probe updates and rebuilding to lookup, and model replacement through an affine mutable value slot. |
| BTree `insert` | Appending a binding returns its old arena length and preserves earlier bindings. Writing a leaf entry changes exactly one allocated key and value-index slot. | Connect descent, duplicate replacement, row shifts and split propagation to the ordered traversal. |
| `stable_sort` | Clamped run endpoints advance and agree with unbounded arithmetic over the full `u64` domain. The merge-step IR check covers both strict-comparison outcomes and the surviving run. The Lean frame theorem preserves the destination outside the merged range. | Compose the bulk-copy operation, insertion runs and alternating scratch passes into the final stable permutation. |
| `sort` | Replay of the lowered IR checks swap permutation preservation, including aliases and out-of-bounds indices. It checks heap helpers' permutation preservation and median selection across ties. | Prove ordering and partition invariants and compose the insertion, partition and heap paths. |
| Parser `parse_build` | The fuel-bounded attachment helper writes each token's owner under a read-after-write cell interpretation. For nonnegative diagnostic codes and offsets, every normal return from the production recovery encoder is negative. | Connect the sparse region to that interpretation and establish EOF consumption and ownership across the complete parse. |
| Type checking `c_check` | Typed-source checks cover token origins and replay steps of the comparators and recursive validators. The Lean traversal theorem relates successful reservation and visitation to the required per-declaration calls and namespace uniqueness. | Connect the complete execution trace to that theorem in the package verifier. |

Run `cargo test --test std_sort` for the sort IR checks and `cargo test --test self_host_check validator_trace::` for checker traversal. These checks use the production compiler units. [Merge step](../../tests/fixtures/sort/merge_step.rs) · [Heap and pivot checks](../../tests/fixtures/sort/swap_permutation.rs) · [Validator steps](../../tests/fixtures/self_host/validator_steps.rs)

## Corpus v6

Five v5 value-equality clauses were refuted by IEEE NaNs under the scoped contracts. The table witnesses use valid tables and lawful keys. The sort witnesses use the production total-order float model. Each witness observes the original payload bits and a false executable equality comparison. The revised clauses use ghost value identity `=~=`, including for values inside an `Option`. The report replays all five new witnesses and the six earlier witnesses against the packages. [Native inventory](native-verifier-corpus-v6.json)

The refinement runner audits named Lean theorems after compilation and records their axioms. It replays the typed-source checks and records the package source blobs. [Refinement results](native-verifier-refinements-v2.json)

| Contract | Source-linked results |
| --- | --- |
| `stable_sort` | The IR check follows insertion, paired merge passes, width growth and final scratch copy. The Lean theorem proves sortedness, permutation and stable origins for the resulting execution model. |
| `sort` | The IR check follows both recursive paths, partition, insertion and the heap fallback. Lean proves partition termination, the ordered frame and permutation of heapsort, and the recursive composition. Source replay covers the two package instantiations used by the test. |
| `c_check` | Cursor-indexed normal returns derive the reservation and visitor traces. The Lean theorem gives zero, ordered validators, a completed validation for every declaration and a false name comparison for every eligible same-namespace pair. |
| FlatTable `insert`, `remove` | Extracted value helpers prove replacement and dense removal. Typed IR replay checks both mutation drivers, lookup, placement and rebuild. The probe model proves placement and removal preserve reachability and the lookup results of other keys, with dense indices remapped on removal. |
| BTree `insert` | Extraction proves replacement through the value arena and the exact forward and backward leaf-link writes. Typed replay connects the equal-key branch to the matching value ID. |
| `parse_build` | The sparse storage recurrence gives read-after-write and preserves every other address. The lexer budget proof establishes a nonempty stream ending in an EOF token, and typed-source replay checks that the grammar preserves the token count, kinds and spans. |

The native gate verifies 11 of 18 contracts and the stable-sort write helper. All 18 parse and format. The linked sort and checker results rely on the audited Lean models and the typed-source checks. The native verifier still lacks admission for those combined proofs. FlatTable still needs the bridge from its concrete index invariant to the probe model. BTree still needs descent and split propagation at arbitrary height. The parser still needs the EOF byte offset and nontrivia ownership proofs across the complete parse.
