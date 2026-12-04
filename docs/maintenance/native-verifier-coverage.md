# Production proof coverage

Run `aspect ci measure-verifier-coverage` with Lean 4.35.0 and the pinned Wasmtime. The task builds the Stage 2 inventory, the packaged CLI and the source receipt exporter. To use local builds, pass `-- STAGE2_COMPILER PACKAGED_CLI`. The JSON records a Git blob ID for each input artifact and each measured source file.

## Measured results

In the standard library, compiler and CLIF samples, ordinary verification certified **20 of 27 annotated functions (74.1%)**. Those functions account for **27 of 49 written postconditions (55.1%)** and 96 independently checked model or refutation queries. The remaining 578 functions in these samples have no postcondition. These figures leave the plan's greater-than-90% VC goal unestablished. [Versioned results](native-verifier-coverage-v1.json)

| Population | Functions | With postconditions | Verified | Postconditions in verified functions / written | Checked queries |
| --- | ---: | ---: | ---: | ---: | ---: |
| Standard library | 125 | 17 | 12 | 19 / 34 | 34 |
| Compiler | 379 | 9 | 7 | 7 / 14 | 60 |
| CLIF | 101 | 1 | 1 | 1 / 1 | 2 |
| Certificate package | 155 | 9 | 9 | 11 / 11 | 25 |
| **All** | **760** | **36** | **29** | **38 / 60** | **121** |

On the original 18 functions, the ordinary CLI returned 11 verified and 7 invalid. BTree's out-of-bounds fallback read now has a checked model and goal. FlatTable's total read has a checked model and goal for each arm and rejects a changed in-bounds result. The graph fill helpers `filled32` and `filled_bool`, the stable sort's `write_next`, the lexer's `lex_step` and name resolution's `c_find` now record a checked goal for each postcondition, so they verify instead of returning `uncertified`. For `lex_step` and `c_find` the goal covers each evaluation edge; the match between the source and those edges is still checked syntactically. FlatTable's `mix` now verifies with a checked refutation. Its products by dense 64-bit constants have more gate variables than the search budget, so the root refutation derives one root unit at a time, and the independent checker builds a model's wire table once instead of on every read. All six newly specified graph and lexer helpers verify. Across all 760 functions the report records 29 verified, 7 invalid and 724 missing contracts.

## Sampling frame

The original 18 functions remain a fixed cohort. The expansion includes private functions, public functions and methods in every source module named by the v7 corpus or its supporting set. It also includes the compiler's `check_blocks.ves`, which implements lexical scopes and ownership environments, and the top-level public functions throughout `vesper-cert/src`. Each declaration appears once. This selection includes functions with no written contract and the zero-argument functions the compiler uses as named constants. The two v7 supporting functions belong to the expansion. [v7 corpus](native-verifier-corpus-v7.json)

The task enumerates formatted function headers outside top-level test blocks. For every selected header, it checks the name and starting byte against the Vesper lexer's declaration range. It lifts the production postconditions and submits the executable body to ordinary `vesper verify --json`. A certified CLIF `set_u64` must return a postcondition counterexample when its store is removed.

This sample adds contracts for all three graph default-read helpers (`get32`, `get64`, `get_bool`) and the lexer's three primitive identifier classifiers (`is_digit`, `is_upper`, `is_lower_start`). Each read specifies both the in-bounds value and the out-of-bounds fallback. The classifiers specify the digit, uppercase, and lowercase-or-underscore character sets. Their verification units include the production byte-boundary helpers. Each newly certified read or classifier must also reject a constant-return replacement with a postcondition counterexample.

## Reading the measures

- **Function coverage** divides verified functions by every function selected, including functions missing a postcondition. Contract acceptance among annotated functions uses the smaller `with_postcondition` denominator.
- **Postcondition coverage** divides the number of written `ensures` and `try_ensures` clauses in verified functions by all such clauses. A clause can generate several obligations. A function that stops during lowering or proof search receives no credit for individually unchecked clauses.
- **Receipt queries** count the records in a regenerated complete manifest for each accepted function. The task independently replays each stream against that manifest in Lean. Kinds reported separately include satisfiable-model checks and refutations. A failed lowering can prevent the remaining obligations from being generated. Until the compiler enumerates those obligations even on failure, the total number of intended VCs and the percentage solved across the whole sample are unknown.

The phase 3 target concerns VCs from the standard library and compiler passes. Certificate-package rows are a separate comparison cohort. The JSON preserves paths, individual verdicts and query kinds so those populations can be reported separately. [Receipt acceptance](certificate-replay.md)

A separate measurement enumerates 306 generated verification conditions from 33 scanner and recovery functions. Lean checked all 306. The packaged verifier certified 261 as `verified` and returned `vacuous` for 45 whose hypotheses contradict each other. The scanner measurement gives a VC denominator for this part of the compiler. [Results and reproduction](native-scanner-vcs.md)
