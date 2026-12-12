# Certificate kernel trust inventory

The original target is **strictly fewer than 2,000 physical lines** of trusted kernel implementation. The reached native function bodies fit that budget. Declarations and dependencies outside those bodies require separate accounting. At the start of this audit (`7103395e8`), `packages/vesper-cert/src` contained 9,945 lines, including 2,644 lines of tests. Even the smaller set of functions reached during persisted receipt checking occupied 2,364 lines. Removing blank and comment-only lines from those functions left 2,348. This measurement predates the kernel self-verification changes.

At the merge of the independent receipt dispatcher (`639077d9e`), the package had 10,127 physical lines, of which 2,678 are tests and 7,449 are production. Receipt dispatch and its callees contribute 1,929 function-body lines. Checked preparation adds 526 more, for 2,455 lines across both. The remaining production code comprises 189 writer-only lines, 3,819 lines of other function bodies and 986 lines of declarations, types and surrounding text. The live command below reports changes to that snapshot.

The compact checker uses 1,546 lines for dispatch and replay, 375 more for validated query preparation, and 78 for candidate search. Counting all three gives **1,999 physical function-body lines**, 456 fewer than the 2,455-line baseline. Binary RUP and datatype replay consume records incrementally. Mixed replay retains checked clauses in receipt order. The word solver and checker share the same canonical Tseitin encoder. A proposed mixed-theory term pair must pass validation against the original term and atom tables before new rows can be admitted.

The current inventory counts 10,434 lines, including 2,743 test lines and 7,691 production lines. The 1,999-line measurement excludes declarations outside functions, source lowering, primitive operations and the independent Lean executable and its runtime. The strict whole-package check continues to fail.

## Reproduce the count

Run `aspect maintenance certificate-inventory` for the current checkout. It prints physical, test, production and reached function-body lines for every Vesper source module. Add `-- --functions` to see each counted checker function and its individual line count. Use `-- --check-reached-limit` to enforce the strict 2,000-line budget on the combined dispatch, preparation and candidate-search functions. BuildBuddy enforces this limit during verification acceptance. Add `-- --check-limit` to enforce the strict package budget. That mode returns a failing status while the production package has 2,000 or more lines. A reported excess in the reached bodies alone rules out meeting the target even after trimming unrelated package code.

The package total counts physical lines including comments and blank lines. Production excludes the entire formatted top-level `test { ... }` blocks. The task reports four disjoint parts of production.

- **Reached checker bodies** are function signatures, contracts and bodies on the first-order package-local call paths below, counted once even when multiple receipt families use them.
- **Writer-only bodies** are functions reached from datatype/mixed encoders and integer witness writers after excluding functions reached by checkers. An encoder can produce arbitrary bytes, so acceptance must still validate those bytes.
- **Other function bodies** include additional kernel surfaces such as text LRAT, live RAT replay, pseudo-Boolean, ring and quantified rules, and other projections and helpers outside these persisted entry points. These become trust dependencies for consumers that call them.
- **Other production lines** include data types, constants, imports, documentation and spacing outside functions. Data representation and constant meanings still need review.

The task follows named direct calls, resolves package-local imports and aliases, and discovers top-level functions in formatted Vesper sources. It flags new public functions in the acceptance module for classification. This source inventory is intentionally narrower than a compiler call graph or an end-to-end TCB size. New entry points outside that module, indirect calls, methods and new lowering paths require a boundary review.

## Receipt entry points

| Caller and receipt | Package code that can change acceptance |
| --- | --- |
| Coma Boolean or word refutation | `acceptance::check_cnf`, binary LRAT RUP decoder, clause identifiers, hint replay, propagation and final empty-clause check. The persisted binary path filters unsupported hint forms. |
| Coma Boolean or word counterexample | The model branch of `acceptance::check_cnf`, assignment-length and value checks, offsets, literal interpretation, and model lookup. This result witnesses satisfiability. |
| Exact or rounded integer contradiction and integer split | `acceptance::check_integer`, integer evidence decoding, reconstruction of branch inequalities and exact-integer Farkas/rounding rules. |
| Mixed EUF/integer contradiction | `acceptance::check_mixed`, mixed evidence decoding, arrangement reconstruction, congruence/equality rules, signed integer combination/rounding, then LRAT on the reconstructed clauses. Includes derived arrangements on that preparation path. |
| Datatype contradiction | `acceptance::check_datatype`, external arena validation, replay of equality, constructor, selector and acyclicity reasoning, reconstructed blocking clauses, then LRAT. |
| Word query preparation | `@vesper/sundance::word_proof::{constant_status,checked_query}` and `aig::{cone,encode}` invoke checked constant folding, AIG renaming/cone validation, Tseitin encoding checks and RUP for the optional constant unit. Their package-local checker bodies count once across these paths. |

## Independent decoder and rule audit

The manifest supplies the claim and original tables. The receipt supplies a key, tag and payload. [Frame.read_sound and Frame.check_trace](../../lean/KernelReceiptFrame.lean) check key matching, byte ranges, record order and exact consumption. [Stream.accepts_sound](../../lean/KernelReceiptStream.lean) dispatches each claim. The exported [CLI.checkBytes_sound](../../lean/KernelReceiptMain.lean) also checks declared source-axiom pins against the caller’s list. The following table maps each persisted tag to the independent proof.

| Tag and caller | Decoder and rule coverage |
| --- | --- |
| 1, model | [ReceiptModel.acceptModel_sound](../../lean/ReceiptModel.lean) checks binary entries, variable bounds and clause intervals. [Acceptance.model_evaluates](../../lean/KernelAcceptance.lean) converts one-based model variables to the zero-based assignment used by LRAT, including the exact same literal and offset arrays. |
| 2, refutation or Boolean goal | [KernelReceipt.decodeActions_iff](../../lean/KernelReceipt/Decode.lean) characterizes canonical fields and record boundaries. [RUP.replay_sound](../../lean/KernelReceipt/RUP.lean) proves ordered unit propagation through the final contradiction. [LRAT.accepts_sound](../../lean/KernelLRAT.lean) binds replay to the external CNF. [GoalInput.check_sound](../../lean/KernelGoalInput.lean) checks the entire negated DAG and declared roots for goal requests. The separate general RAT path uses `LRAT.acceptsMixed_sound`. |
| 1 or 2, word | [WordAIG.check_sound](../../lean/KernelWordAIG.lean) checks the original graph, any root simplification, cone renaming, three clauses per retained gate, root unit and optional known-false unit. The proof establishes the original root’s truth on a model or its falsity on every input. |
| 3, mixed | [Mixed.read_signed_exact](../../lean/KernelMixedWire.lean) connects signed payload words to two’s-complement conversion. [Mixed.orderedRules and Mixed.linkRules](../../lean/KernelMixedRules.lean) reconstruct equality, congruence, arithmetic and shared-column clauses. [Mixed.check_sound](../../lean/KernelMixedReceipt.lean) preserves original assignments through arrangement extension and discharges the LRAT suffix. |
| 4, 5 or 7, integer contradiction | [Stream.accepts_sound](../../lean/KernelReceiptStream.lean) checks the decimal vectors and split column. [CertificateTheory.checkInteger_sound and checkSplit_sound](../../lean/CertificateTheory.lean) prove nonnegative combination, exact coefficient division, rounded bounds and exhaustion of the two integer branches. |
| 6, datatype contradiction | [Datatype.check_sound](../../lean/KernelDatatypeReceipt.lean) checks merge, projection and clash evidence. [EqProof.sound, Descends.sound and checkedRule_sound](../../lean/CertificateTheory.lean) justify congruence, constructor disjointness, injectivity, disequality clashes and strict descent. The blocking clauses enter the same LRAT checker. |
| 8, integer witness | [Stream.accepts_sound](../../lean/KernelReceiptStream.lean) evaluates each external row at the point decoded from the model payload. |
| 9, datatype witness | [Datatype.InhabitedQuery.model](../../lean/KernelDatatypeReceipt.lean) expands the finite shared table into typed constructor values. Topological order and unique rows make the expansion injective. The resulting interpretation satisfies every original clause in the same theory used by tag 6. |

[Acceptance.component_verdicts_disjoint](../../lean/KernelAcceptance.lean) rules out simultaneous acceptance of model and refutation records for the same flat CNF, word query, integer matrix or datatype query. The two parsed manifests may use different keys, pins and surrounding records. This result concerns the exact queries in those manifests.

Run `aspect ci test-certificate-replay` with the pinned compiler to test native and Lean replay on identical wire inputs and reject mutated obligations. [KernelSourceBounds](../../lean/KernelSourceBounds.lean) uses freshly emitted definitions from the production framing guard and six certificate helpers. It proves the bounded varint recurrence with the extracted overflow and digit operations, the clause-ID and signed-magnitude rules, the lookup fallback, and the soundness of the source-order RUP loop with the extracted occurrence test.

[NativeRUP.check_trace and check_sound](../../lean/KernelRupDriver.lean) model the binary RUP fast path from raw bytes to refutation of the caller’s flat CNF. The proofs cover canonical record boundaries, sparse IDs, deletion and the final empty clause. `lookup_live` checks a resolved ID against its live slot. `erase_spec` rules out restoring a deleted slot during a deletion run. `append_rup_exact` relates flat storage extension to a dense clause push when offsets are bounded, the last equals the old literal count and the new count fits in 64 bits. Eight byte examples reduce in Lean’s kernel. The driver models the Vesper loops with arrays, lists and unbounded indices. Its refinement to the full Vesper implementation, including `ChunkSeq` operations and native code generation, remains open. The differential tests compare specific byte streams and independently reject mutations of the extracted helpers.

For an initial clause count below `UInt64.size`, `check_history` and
`history_at_prefix` give aligned identifiers, bounds and strict ordering
through successful replay. With this invariant, `lookup_exact` characterizes
success of binary search in terms of the encoded sign, identifier and live
slot. `lookup_miss` excludes a live match for a nonnegative hint.
`erase_accepts` proves that deletion succeeds exactly when every code
resolves in the starting state and no code repeats. `erase_exact` determines
the surviving flags. The examples include an odd code and a repeated
deletion, and show how duplicate identifiers can hide a live entry without
the ordering invariant.

Under the same initial size bound, `replay_available` characterizes lookup
using the original clause count and the preceding records. An ID must have
been present initially or introduced by an earlier addition. It must
still be live. `WireStream.unique` establishes unique parsing, and
`check_scoped` applies that criterion at every record boundary in an
accepted stream. `reject_unavailable` and `reject_deleted` rule out
unavailable hints and repeated deletions across arbitrary intervening
records. The kernel checks a sparse example in `sparse_reuse_control`.
Reintroducing the same clause at a higher ID leaves the old ID unusable.

## Checking production guard declarations

Run `aspect ci verify-guard-receipts -- STAGE2_COMPILER` to regenerate
the model and goal for each of `can_project`, `lrat_addition_allowed`,
`refutation_step_allowed` and `rup_occurrence_allowed`. The ordinary
receipt checker validates both records. [GuardSource](../../lean/GuardSource.lean)
also reads the original file, including its annotation. It parses a restricted
three-Boolean grammar and checks the precondition, reachability, returned
value and claimed expression at the corresponding nodes of the decoded
goal for all eight assignments. The proof of `checkBytes_sound` uses the
accepted goal to establish the resulting source equation. The runner also
uses `checkFor` with the expected function name, parameter order and
contract for each file. Theorems about addition, RUP, terminal refutation
and projection instantiate those equations in the decoded rule models.

The negative controls keep the original obligations and change the body,
the body and claim together, the declaration structure or the supplied
source. Another substitutes the receipt from a different guard. Each valid
source and receipt pair must also fail when checked for another rule. This
translation check applies to the admitted grammar and these inputs. The
rest of the language and the callers of the guards require separate
correspondence arguments.

[ComaActivation](../../lean/ComaActivation.lean) proves that every input
of an accepted production guard can independently change the result.
For each input, `Production.checked_independence` finds two assignments
that differ only at that input and change both the result and assertion
nodes of the checked graph. For pure Boolean programs, `live_exact`
decides whether each clause has an input where its precondition and
guard hold after accounting for the returned value. `checked` combines
this decision with receipt replay, and `rejects_flip` excludes every
replacement receipt for a negated active consequent. This additional
activation check is a Lean model. The native coverage report measures
the written contracts and does not require this test for every clause.

## Dependencies outside the line count

| Boundary | Requirement for soundness |
| --- | --- |
| Source verification and Coma | The trusted statement is the original obligation with its admitted axioms. Parsing, typing, contract and effect lowering, instantiation, and VC construction must preserve that meaning. `@vesper/coma::negate_to_cnf` must encode the requested root. The word, mixed, integer and datatype paths must supply the correct external formula, terms, rows, sorts and constructors. [CNF construction](../../packages/vesper-coma/src/lib.ves) · [Word preparation](../../packages/vesper-sundance/src/word_proof.ves) |
| Admission and cache framing | `@vesper/verify-source::trusted::admit` binds the declaration span, truth tables and arity to its pin. Coma's receipt key, framing and dispatch bind the request and its trust policy to the payload. Passing the correct external obligation to a checker, distinguishing model from refutation and replaying accepted bytes are soundness obligations at this boundary. A matching lookup key only selects candidate bytes. [Declaration admission](../../packages/vesper-verify-source/src/trusted.ves) · [Key construction](../../packages/vesper-coma/src/receipt_key.ves) · [Receipt dispatch](../../packages/vesper-coma/src/receipt_stream.ves) |
| Primitive semantics | Runtime execution must implement the checker source, checked integer arithmetic, division, shifts, byte order, array bounds, collection indexing and mutation faithfully. Exact-integer rules also depend on `@vesper-std/verify::Int` arithmetic, comparison and division. Pin and identity checks rely on the digest implementation and its collision resistance. [Exact arithmetic](../../packages/vesper-std/verify/src/lib.ves) · [Digest](../../packages/vesper-std/hash/src/blake3.ves) |
| Proof checking and refinement | The independent checker replays binary LRAT with a soundness proof for ordered RUP propagation, and uses Lean’s `Std.Tactic.BVDecide.LRAT.Checker` for general RAT proofs. The compiled obligation and its declared axiom roots must be supplied independently of the receipt. Lean's kernel, the foundational axioms used by the checked theorem and faithful execution of the independent checker belong to this boundary. Applying its theorem to another executable requires correspondence on the accepted inputs. Source contracts for clause IDs, signed decode, RUP occurrence and model lookup address specific Vesper functions. The inventory counts those functions even after a proof passes. |

Search, heuristic choice, witness production, trace storage and cache transport may propose arbitrary evidence. Their output must cross the checked boundary each time it influences a verdict. Producing the wrong *obligation* is a separate risk from producing a bad proof for a correctly supplied obligation. The inventory therefore counts the package-local validation paths and names the external semantic dependencies separately.
