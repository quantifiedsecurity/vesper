# Native verifier corpus

The production measurement uses receipt-checked `vesper verify` across the standard library, compiler, CLIF and certificate package. The same 760 functions now have 951 verified postconditions. Lean replayed 878 model records and 6,606 refutations. All 268 mutation controls were refuted. These results concern the stated contracts, including conditional properties and guards. [Production coverage](native-verifier-coverage.md)

The [complete inventory](native-verifier-corpus-complete.json) verifies all 18 selected functions and both supporting functions. Run `aspect ci inventory-native-contracts -- --corpus-only --require-complete` to reproduce it. This selection is a subset of the 760-function production sample.

The frozen v7 inventory recorded verification of 11 of the original 18 functions and two supporting functions. For an arbitrary in-bounds index, the CLIF `set_u64` writer proves both readback and preservation of the entire sequence view. Deleting its store refutes the postcondition. [v7 source results](native-verifier-corpus-v7.json)

## The seven invalid functions in v7

In v7, ordinary `vesper verify` reported `invalid` for each function below. The table describes the proof gaps at that baseline. See the production coverage report for current results. Run `aspect ci inventory-native-contracts -- --refinements` to replay their source-linked results. The runner checks the public contract against the versioned corpus and records the source byte ranges, theorem names, axioms and typed-source checks. The combined run checked 211 distinct theorems, 15 extraction cases and 25 typed production tests. A source-linked proof contributes to the ordinary coverage count once the packaged verifier accepts its receipt. [Refinement replay](native-verifier-refinements-v5.json) · [Ordinary verification results](native-verifier-coverage-v1.json)

| Public body | What the source-linked proofs cover | Remaining correspondence |
| --- | --- | --- |
| FlatTable `insert` and `remove` | Both public control flows, the two loops of `index_valid`, masked probing, cached hashes, rebuilding, return values and lookup after mutation. Removal also preserves every inequivalent key. | Native admission of the extracted programs and table operations under the public key laws. |
| BTree `insert` | Comparator-directed descent, insertion through the four modeled branches, ordered cursor traversal and validity after insertion. Raw-heap proofs cover empty-root insertion, equal-key replacement, split-leaf links and creation of an internal root. | Compose the physical row edits and split propagation into the caller's final heap at every height, then certify the combined obligation. |
| `stable_sort` and `sort` | The public drivers, run intervals and alternating buffers for stable sort, and the quicksort, partition and heap paths for introsort. The models prove sortedness and a permutation. Stable sort also preserves origin order for equal keys. | Bind insertion, heapsort and median preparation to introsort, and insertion, merge and bulk-copy calls to the stable driver, then admit both combined proofs. |
| Parser `parse_build` | Checked HIR supplies the installed `syntax_run` handler and the EOF, progress and recovery branches of `parse_items`. Its normal loop return yields the grammar trace from per-call effects. The final extracted writes establish token count, EOF offset and nontrivia ownership. | Connect each concrete lexer and grammar callee to its trace and memory projections, then certify the source-level `handled_by` premise in ordinary receipts. |
| Checker `c_check` | The public call order and recursive validator equations establish declaration visits and comparisons. A live three-declaration fixture checks the decoded spans and accepted, rejected and skipped-validation outcomes. | Relate arbitrary decoded source and leaf-call completions to the ordered trace and express that trace in the native receipt. |

Ordinary verification currently takes a source string. Its receipt checker accepts a manifest, receipt bytes and pinned digests, and gives each supported claim a precise logical interpretation. Certifying these refinements requires binding the obligation to the actual typed package and its dependencies and checking the transition from the caller's initial state to its final state. The current claim language covers finite propositional, arithmetic, word, mixed and datatype queries. [CLI input](../../packages/vesper-cli-commands/src/verification_store.ves) · [Receipt claims](../../lean/KernelReceiptStream.lean) · [Byte checker](../../lean/KernelReceiptMain.lean)

## Collection representation proofs

FlatTable's insert proof starts from a valid physical index. It follows a probe through replacement or fresh insertion, including a rebuild into a different capacity, and establishes both the previous binding and lookup at every key. The generic package check follows insertion and lookup through the cached hash test and the key comparator. A separate typed replay checks probe and rebuild steps on `FlatTable[u64, u64]`. An independent executable oracle checks 432 histories covering collisions, wraparound, tombstones, replacement, and growth. Shifting the replacement index by one fails both the extracted proof and the executable readback check. [FlatTable model](../../lean/FlatTableDenseEdits.lean)

The refinement runner translates the generic `index_valid` method's guards, counter updates, dense-key match and hash mixer from checked HIR. Lean proves that the resulting Boolean is true exactly when the concrete table satisfies `FlatTableMutation.Valid`, for tables with representable array lengths and lawful keys. The first loop rejects oversized slot encodings and counts occupied slots and tombstones without overflow. Its empty-slot check guarantees that the second loop's masked probes terminate. Each dense row then has to match its cached mixed hash and physical lookup position. Inverting the occupied-count comparison rejects a valid empty table with one slot. [Index proof](../../lean/FlatTableIndexDecision.lean) · [HIR translation](../../.aspect/flat-table-invariant-source.axl)

BTree's proof follows comparator-directed search through an arbitrary number of ancestor rows. Leaf entries store dense value IDs. Under the tree's allocation and reverse-key invariants, inserting a fresh key or replacing an equivalent key returns the previous binding, and every other lookup retains its value. Production extraction covers row search, allocation, overlapping leaf shifts, split copies, parent splicing, internal row writes, and the value arena. The generic package checks follow the insertion and lookup drivers through each branch and loop backedge. The recursive row-copy workers use extracted fuel companions with explicit sufficient fuel. An independent oracle checks all 81 four-write histories over three keys and a 160-key trace crossing both leaf and internal splits. Writing the leaf slot as the value ID fails the extracted arena theorem and the executable oracle. [BTree model](../../lean/BTreeInsertion.lean) · [Source refinement replay](native-verifier-collection-refinements-v3.json)

The current inventory checks both `insert` declarations with their helper definitions, generic laws and representation invariants. The bounded checks remain separate evidence.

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

## Concrete collection and parser proofs

The third refinement report records the production byte spans, audited theorems and typed-source checks for each obligation. The package contracts and the native verifier results are identical to corpus v6. Replay this evidence with `aspect ci inventory-native-contracts -- --refinements` using the repository Rust toolchain and Lean 4.35.0. [Refinement report](native-verifier-refinements-v3.json) · [Native outcomes](native-verifier-corpus-v7.json)

| Obligation | What the replay checks |
| --- | --- |
| FlatTable index preservation | The two loops in `index_valid` establish a bijection between occupied slots and dense entries. The proofs follow the actual slot encoding, cached hashes and masked probe order through replacement, tombstone reuse, rebuild and swap-removal. Removal preserves the binding of every inequivalent query key. |
| BTree descent | Under the tree's ordering and child-range invariants, physical descent finds exactly the reachable comparator-equivalent binding. The recorded path leads to the selected leaf. The paired key and value-ID shifts implement ordered insertion at its lower bound. |
| BTree split propagation | The leaf split promotes the first key of the right leaf. The typed replay checks the contents of both rows, the leaf-chain writes, and every legal parent row occupancy and insertion position. Lean proves the ordered traversal splice, correct separator routing and equal leaf depth after propagation through any number of parents. The height grows by at most one. |
| Parser EOF offset | The scanner certificate discharges 306 conditions from 33 checked scanner and recovery functions, including trivia and escape paths. The stream induction places the final EOF token at the immutable input's byte length on normal completion. Grammar operations preserve the token spans. |
| Parser token ownership | A successful `parse_build` assigns every nontrivia token before EOF an owner greater than 1. The grammar check tracks balanced opens and closes and cursor advancement. For the malformed input `;`, recovery closes an empty item and consumes the unexpected token under owner 1. The diagnostic makes the return negative. |

The collection IR checks run on the typed instantiations in the package fixtures. The Lean theorems quantify over keys satisfying the stated equality, hashing or ordering laws. These results cover the listed obligations. Whole-function native admission and the full BTree arena validity postcondition remain separate proof obligations.

## BTree arena representation

The fourth refinement report follows one physical BTree through insertion. It records the production declarations, typed checks and kernel-audited theorems for each obligation. The package defines separate leaf and internal row IDs. Each allocated key or value-ID row reserves 16 cells and each internal child row reserves 17. The model uses those padded lengths, the allocation counts, and the package convention that a reachable value ID indexes both its payload and its key in the dense arenas. [Refinement report](native-verifier-refinements-v4.json) · [Package layout](../../packages/vesper-std/collections/src/btree.ves)

| Observation | Checked result |
| --- | --- |
| Allocation and row writes | The allocator returns the previous count. Appending padding preserves every old cell. For representable lengths on normal return, the word offset reaches the intended row and slot. Writing one cell preserves every other coordinate. |
| Reachable nodes | Split propagation preserves the old reachable addresses and introduces the new leaf and a contiguous interval of internal IDs. Every reachable node has one occurrence. No nonempty path from a reachable node returns to that node. Previously allocated rows outside the edited path retain their contents. |
| Cursor and key lookup | Starting at the physical root, following child zero and settling past empty leaves enumerates the linked rows in order. Each advance reads the key and value ID from the same slot. Key lookup returns the binding observed in that traversal, including for comparator-equivalent keys. |
| Dense values | Replacement returns the previous payload. Fresh insertion appends one payload and one key. Traversal contains every dense value ID exactly once and lookup at any inequivalent key preserves its old value. |

The aggregate theorem `normal_insert_contract` covers an empty root, replacement, insertion into a leaf with room, and insertion into a full leaf. Every well-formed input with a lawful comparator selects a modeled branch. Each normal return preserves the same arena invariant, including inherited separator bounds for empty subtrees. Another insertion can therefore use the theorem on the resulting tree. The typed checks replay the production allocator, search, cursor and mutation code. Direct native admission of this combined proof remains open. [Insertion contract](../../lean/BTreeArenaContract.lean)

The FlatTable capacity extraction now includes the production `MAX_LOAD_TEST_CAPACITY` declaration. The certificate checks its value and uses it to justify the word arithmetic in the resize decision. The native replay still gives 11 verified whole-function contracts out of 18. [Native outcomes](native-verifier-corpus-v7.json)
