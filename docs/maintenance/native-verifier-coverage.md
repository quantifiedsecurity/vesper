# Production proof coverage

Run `aspect ci measure-verifier-coverage` with Lean 4.35.0 and the pinned
Wasmtime. The task builds the Stage 2 inventory, the packaged CLI and the
source receipt exporter. To use local builds, pass
`-- STAGE2_COMPILER PACKAGED_CLI`. The JSON records a Git blob ID for each
input artifact and each measured source file. The task writes the report
before it checks that certified coverage exceeds 90% for both functions and
written postconditions.

## Sample

The sample is every function, public or private, in the source modules of the
[corpus](native-verifier-corpus.md) and its supporting set, the compiler's
`check_blocks.ves`, and the top-level public functions of `vesper-cert/src`.
Each declaration appears once, including functions with no written contract
and the zero-argument functions the compiler uses as named constants.

The task enumerates formatted function headers outside top-level test blocks
and checks each name and starting byte against the Vesper lexer's declaration
range. It lifts the production postconditions and submits the executable body
to ordinary `vesper verify --json`. Each function's receipt stream is then
replayed independently in Lean. Mutation controls change one function each
(for example, removing CLIF `set_u64`'s store, or making a classifier return
a constant) and must produce a postcondition counterexample.

## Recorded results

[native-verifier-coverage-v1.json](native-verifier-coverage-v1.json) holds the
recorded run. Ordinary verification certified all 760 sampled functions and
all 951 written postconditions. Lean independently checked 7,484 receipt
queries, and all 268 mutation controls produced counterexamples.

| Population | Functions | With postconditions | Verified | Postconditions in verified functions / written | Checked models | Checked refutations |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Standard library | 125 | 125 | 125 | 224 / 224 | 158 | 394 |
| Compiler | 379 | 379 | 379 | 417 / 417 | 399 | 5,713 |
| CLIF | 101 | 101 | 101 | 142 / 142 | 160 | 270 |
| Certificate package | 155 | 155 | 155 | 168 / 168 | 161 | 229 |
| **All** | **760** | **760** | **760** | **951 / 951** | **878** | **6,606** |

The verifier enumerated 882 word goals across 283 functions, 70 integer
proposition goals across 69 functions, 392 collection goals across 282
functions, four Boolean goals across four functions and 159 compiler
structural goals across 122 functions.

The source rules that admit each kind of function are in
`packages/vesper-verify-source/src` (for example `sort_steps.ves`,
`edit_length.ves`, `declaration_traversal.ves`, `checker_status.ves` and
`integer_proposition.ves`). The Lean models they rely on are in `lean/` and in
the extraction proofs under `tests/fixtures/lean_extract/`.

## Scope of conditional contracts

The two CLIF readers have separate postconditions. `read_list` reports the appended count narrowed to 32 bits. The proof for `read_func` checks that the new function's edit buffer remains empty through its mutable helper calls. It leaves decoded table contents unspecified.

The compiler's resolution contracts track the parameter passing mode, the start of a declaration, the end of a signature's effect row, the tag of a function type and the fallback to type equality on nonfunction inputs. For checker diagnostics, an oversized input takes the limit path and a limit error uses the same offset for both ends of its span. Cursor and lexer clauses include prefix tests, progress, digest signs and results at the end of a scan.

The collection helper proofs cover changes to the dense key and value arrays, clearing a table, probe bounds, missing entries, leaf and internal-node allocation, and the order of copies and writes. Individual frame clauses, such as preservation of an arena's length, constrain only the named observation. The public insertion proofs also check lookup and representation invariants.

Twenty sampled functions specify stronger properties. The lexer specifies the exact depth limit as well as positivity. A change from 120 to 121 still satisfies positivity and violates the new clause. [BTree descent](../../lean/BTreeDescent.lean) models both outcomes of the generic read, child addressing and a successful lookup's matching key and value. The [FlatTable proof](../../lean/FlatTableGrowth.lean) covers the full 64-bit mixer and its inverse.

The [adjacent-pair proof](../../lean/SortAdjacencyReceipt.lean) relates the Boolean query for `is_sorted` to the scan over a representable input. The measurement compares the emitted nodes, root and declared premises with the Lean query. Acceptance of that request proves the scan equivalence and rules out reversing the comparison. Under the stated comparator laws and range bounds, the [subrange proofs](../../lean/IntrosortPartition.lean) establish ordering and permutation for modeled insertion, heap and quicksort runs. The [origin-index proofs](../../lean/SortPartitionSource.lean) track unchanged positions outside the range. The translation from production loops to these execution models still relies on source recognition.

The sort helpers reuse the checked comparator, loops, stores and standard control definitions from the two public sort proofs. The boundary cases include merging two empty runs, a pass with no elements, a merge width already covering the input and sorting a singleton range. `median3` preserves values outside its three positions. On a normal return from `partition_at`, a valid returned index holds the pivot. The [Lean model](../../lean/SortPartitionSource.lean) checks the unsigned entry tests, conditional exchanges and final pivot store.

The cursor proofs distinguish steps that consume a token from steps that leave the cursor unchanged. Thirteen contracts constrain the resulting position to the old position, the current token's end, or one of those two values. The source rule checks the relevant helper bodies, including the failure path. Five additional lexer contracts specify the result when an initial guard fires.

The checker proves that normal returns from `c_block`, `c_statements`, `c_if`, `c_match` and `c_match_arms` have no assignable place. The `c_join_type` contract specifies which type is returned when the two input types compare equal.

Six CLIF contracts cover out-of-range value identifiers or empty argument pools. For example, `resolve` returns the original identifier when it is outside the value table. This leaves the result of following a valid chain unspecified.

In the certificate package, the bit-vector checks specify necessary conditions for successful validation. Where a helper propagates an absent value through `?`, the source verifier uses the compiler's Option transformation before type checking and lowering. These contracts do not establish that every accepted circuit computes its intended operation.

The parser's item loop returns the incoming cursor unchanged when it is already at EOF. Both parser entry points map a host length beyond the source limit to the encoded limit diagnostic at offset zero. The transport proof requires the specified memory handler. The length proof ranges over arbitrary oversized inputs. It uses the excess above the limit as its arithmetic variable, so an excess of one supplies a concrete witness.

The database helper contracts track input validation, clause and literal counts, and changes to the offset array. The binary word writer appends eight bytes, and the reader advances only on success. The LRAT clauses cover initial state, event counts, rejection of zero identifiers, parallel table lengths and input size limits.

Arithmetic and mixed-theory clauses cover matrix shapes, offset checks, propagation of failed subchecks and other necessary conditions for success. Datatype and acceptance proofs leave calls to external validators unconstrained where the result follows from a local rejection guard. For example, ruling out an unrecognized evidence tag requires no claim about how another validator treats a recognized tag. The [offset scan proofs](../../lean/CertificateSequenceScans.lean) establish the scan invariant for arbitrary suffix results.

## Reading the measures

- **Function coverage** divides verified functions by every function selected, including functions missing a postcondition. Contract acceptance among annotated functions uses the `with_postcondition` denominator. In the recorded run both denominators are 760.
- **Postcondition coverage** divides the number of written `ensures` and `try_ensures` clauses in verified functions by all such clauses. A clause can generate several obligations. A function that stops during lowering or proof search receives no credit for individually unchecked clauses.
- **Enumerated word goals** count the executable word verifier's generated postcondition, safety and bounds goals before premise satisfiability and goal search. The coverage task runs the counter on the same lifted declaration it submits to the packaged verifier and groups counts by that verifier's verdict. An absent count means the word goal list was unavailable. This includes declarations handled by a different verifier, word declarations with scoped assertions, and declarations that fail lowering. The counter does not grant verification credit.
- **Enumerated integer proposition goals** count postconditions after the executable classifier verifier has lowered the body and contract to propositions over integers and Booleans. One goal can lead to several refutations when the search splits over proposition alternatives. The counter stops before premise satisfiability and goal search. It omits a count when the proposition representation exceeds its case limit.
- **Enumerated collection goals** count the checks for admitted reads, fills and writes after the verifier matches the contract to the lowered body. A total read has one goal per claimed arm. A chained read has one goal for a successful read and one for each guard that can fail. A fill checks length and element value together. A write checks the updated view and readback together and adds a goal when it returns an offset.
- **Enumerated Boolean goals** count the selected postconditions after whole-function lowering and before the Boolean relation checker runs. One relation can require several solver queries. **Compiler structural goals** count the obligations for supported record transitions, recursive lookups, checker traversals and parser state observations after the checker validates the executable body and its supporting declarations.
- **Receipt queries** count the records in a regenerated complete manifest for each accepted function. The task independently replays each stream against that manifest in Lean and aggregates models and refutations separately in each population. A model can establish that a premise is satisfiable. A refutation establishes that a generated query has no model. One source clause can generate several refutations. The totals measure the obligations generated for the written properties. They do not cover unspecified behavior or establish completeness of the source translation.

The JSON preserves paths, individual verdicts and query kinds, so the standard library, compiler, CLIF and certificate-package populations can be reported separately. [Receipt acceptance](certificate-replay.md)

A separate measurement enumerates 306 generated verification conditions from 33 scanner and recovery functions. Lean checked all 306. The packaged verifier certified 261 as `verified` and returned `vacuous` for 45 whose hypotheses contradict each other. The scanner measurement gives a VC denominator for this part of the compiler. [Results and reproduction](native-scanner-vcs.md)
