# Manuscript critique: remediation status

This is a partial response to the review of commit `dab991a3827711198436490c528e021ff3b64eb8`. The manuscript remains a draft, not a validated language standard or security specification. Warnings in the manuscript identify known gaps; they are not substitutes for the missing implementations or proofs.

## Owner review requested for Lean listing synchronization

Review the source citations, declaration signatures, and proof-scope wording in
`content.typ`, the verification instructions in `README.md`, this status record,
and the rebuilt publication receipts in `VALIDATION.md` and
`source-manifest.json`. The latest check replayed the 85 named theorems
in Appendix A.1. Review how the table describes their premises,
especially the O entries on effects and returned ownership.
The cited proofs cover the modeled transitions and
their stated assumptions. Hardware completion, physical execution timing, and
operating-system behavior require additional evidence where the models assume
those properties.

Appendix A.1 identifies the module for each theorem. Review the distinction
between the modular results and the unified runtime. For a typed state
with no exposed user effects, a closed graph of local control and guard
checks exists exactly when all runtime prefixes respect guard order.
The graph may be infinite. The compiler would still need to construct
evidence for accepted programs. Clocked execution charges one tick per
runtime reduction. The owned-frame model checks initialization. For
fresh, uniquely owned inputs, each modeled exchange on the left of a
split has an individual one-tick execution and preserves the right view.
The borrow theorem covers copy reads through older frames. The `sink`
and `out` results check the transferred values and ownership bounds.
Full place and slice typing and general source correspondence for
generative labels remain open.

Review the O entries for `MetatheoryOpen`. A control graph proves
progress even when the effect row permits user requests. Its absence for
a well-typed state has a finite witness, either a guard order violation
or a stuck request. This gives no bound on finding such a witness.
For a given terminal execution, the guard checker can replace the graph
premise. Exact exhaustion applies on abort or a discardable result.
A linear result can transfer an obligation and its guard to the caller.

Review the new contextual handler-entry rule in Appendix A. A pending
installation uses a fresh label under already allocated handlers and carries
the resource store, ghosts, and ordered guards into the installed state.
The context rules derive the typing of the installed term from the nested
`let` and handler frames. The ordered model additionally checks the guard
stack. A lexical generation step enables installation when the ready
template matches the signature and enclosing labels. General translation
of source bodies into matching templates remains open. For the affine
abort example, the lexical and runtime executions return unit to their
respective contexts. The runtime releases its new handle and preserves
the enclosing guards. The terminal-run result counts owners and guards
already held at installation alongside those acquired during the run.

The separate dispatch proof matches active handler labels, identifies the
nearest handler and derives discardability of its typed capture. It models
two affine clauses. One forwards a natural failure code and the other
supplies a fallback on cancellation. For two distinct ordered handles
allocated below the fresh counter, the proof relates the lexical answer
and runtime result to a typed place exchange and releases both owners
exactly once. The result leaves scheduler cancellation and general handler
clauses open.

The closed version starts with an empty store and mints both handles.
Review the 13-tick run and its safety theorem for every erased prefix.
A fixed nonempty trace cannot satisfy the original clock closure premise
because the delayed observation at index one requires zero ticks. The
new formulation charges a minimum budget and quantifies over spare
ticks. Thirteen ticks are necessary and sufficient for any terminal
observation of this program. The matrix also records the restriction
to nonpoisoned join inputs, the uncontended capsule premise and the
Chapter 39 reference for Z-Set compaction.

Chapter 11 states both round trips for the canonical command-line codec.
Review the canonical input domain and the separate host cleanup assumption.

Review the Chapter 9 distinction between the proposed WAL extraction and
the checked reference storage model. The independent checker excludes
opposite verdicts on the same supported query. The separate Lean wrapper
requires independently supplied Boolean formulas and labels. Insertion
uses four caller-supplied choices about comparison and payload movement.
The wrapper is outside the shipped checker. The mapping from production
source to those choices and obligations needs independent justification.
The independent source checker covers one three-Boolean guard and its
result equation. The four named clients also fix their signatures,
argument order and expected postconditions. The reverse unit propagation
application assumes decoded clauses and hints. The projection application
requires matching symbols and constructor classification, equal arities
and class equality evidence.
The proofs leave general source parsing and the surrounding functions open.
The binary reverse unit propagation proof takes the clauses from the
caller and the commands from the proof stream. The Lean model handles
sparse identifiers and deletion. It uses selected extracted helpers but
models the native loop and clause storage. Review this boundary and the
exclusion of mixed resolution asymmetric tautology proofs.
Chapter 10 separates bootstrap and verification
goals from the checked slot-IR and machine models.

## Owner review requested for guarded code-generation certificates

Appendix A records the framed and scoped prefix simulation, the displacement
bounds for calls, jumps and zero branches, and the guarded fallback in both compiler
implementations. Builds require a certificate by default. Full-width reads
of explicit failure payloads are selected according to the payload type.
Review the assumptions of the executable Lean model and the differential
tests of the two compiler implementations.
For AArch64 and x86-64, review the stack projection of finite balanced
calls. The proof decodes call, entry, store and return bytes under
displacement, frame-size and memory-layout assumptions. It takes other
control edges and the values to store from the source semantics. Its
offsets use compacted rows without extra inter-function abort stubs.
The image checker validates the contiguous bytes with supplied addresses
for external exits. For fixed rows, labels, ownership, target and external
addresses it accepts at most one byte sequence.
Separate proofs recover jump and zero-branch destinations from checked
AArch64 and x86-64 images. Review the requirements on label resolution,
slot placement, agreement after an omitted reload and x86-64 addressing.
The compacted scoped RV64 model also proves that finite balanced call traces
run from checked function-body bytes, including nested calls and caught
failures. Review the frame-layout, address, and scratch-result premises.
The RV64 extension in `CodegenImageExit` permits different results and
return rows for different scratch inputs. Each input still needs a source
trace satisfying the postcondition, and later steps must support every
permitted result. AArch64 and x86-64 retain the stack projection.
Uncaught failures reach the supplied exit address. Execution of the
external stub and the operating system remains outside these proofs.
For a failing arithmetic row on AArch64 or x86-64, the proof decodes
the physical branch using the abstract operation's inputs. It does not
derive the native flags by executing every preceding instruction.
The Rust probe checks one program on each of the three targets. General
correspondence with both compilers’ emitted images remains open.

The sequential extractor model now compares an independent continuation
translation with the PlaceIR interpreter at every program counter and
finite fuel budget. The scalar proofs cover checked, saturating and
wrapping addition, subtraction and multiplication at the admitted signed
and unsigned word widths. The measured tail recursion theorem relates
fuelled execution to well-founded execution under strict decrease on
each updated input. Review the distinction between this model and the
specific compiler outputs checked by the fixtures. General correspondence
with the emitted Lean text remains open.

The input proof starts with a quoted JSON tree. It checks the decoder
against a proposed PlaceIR program and compares its behavior with the
formal translation. Parsing the text, including the handling of duplicate
keys, remains outside the proof.
Additional checks cover selected callees, call modes, argument types,
whole mutable outputs, branch edges and nonnegative integer literals.
They leave dominance of definitions over uses and constructor field typing
open.

The arithmetic fixture compares fresh Stage 2 PlaceIR and Lean for
every operand pair in each of the eight admitted integer types. Review
the conversion of checked overflow to an absent result and the order of
the six mutable outputs for the total operations.
For a single block using one word type, the target composes operations
selected from 24 emitted checked primitives. The proof permits input
reads, literals and defined registers and requires positive fuel.
A separate comparison uses the
emitted body of the four-argument byte expression. Review the quantifiers
over lawful monads, overflow handlers and continuations.

Review the new Appendix A early-return fixture. The proof compares both
return paths in the freshly emitted PlaceIR and Lean outputs and checks the
order and values of both `inout` results.

Review the recursive `inout` fixture's PlaceIR intake and fuel accounting.
For an unsigned initial counter `n`, the PlaceIR evaluator needs fuel of at
least `2n + 3`.
The Lean companion with fuel `k` agrees with PlaceIR at fuel `2k + 1`,
including exhaustion and the final counter.

The measured-call model also allows work after a recursive return.
The list-length fixture checks the Stage 2 outputs at fuel `k` and
`2k + 1` respectively for Lean and PlaceIR. It agrees with the
well-founded model when `k` exceeds the list length. Review the distinction
between replay of the total `$fuel` companion and execution of a recursive
wrapper omitted from the proof projection.

## Owner review requested for cross-platform scripting

Sections 2.2 and 11.6–11.9 describe single-file launch, Loom manifests and locks, execution tiers, and process handling. Command literals, typed CLI derivation, implicit text borrowing for `OsStrView`, Windows long absolute paths, typed pipeline composition, explicit batch launch, and Windows launcher job cleanup are implemented. Linux and Windows AOT and JIT passed the scripting integration suite, including native pipelines. On Linux, checked pipelines reaped their stages after `SIGINT` and `SIGTERM` in both tiers. The Windows GUI launcher propagated the script's exit status. The sandbox supervisor passed typed argument, help, range-error, environment, and directory permission checks. A Linux CLI test build using the hybrid's gated WASI registration and component wrapper passed the sandbox launch and filesystem permission checks. The Linux AOT regression exercised caller-object reuse after a leaf body edit and invalidation after an interface change. Cross-compilation checked matching Apple Silicon Mach-O import and export symbols. Native macOS execution is covered by the automatic platform test suite. The full hybrid launcher path remains to be verified. The Lean process-safety model checks a canonical quoted Windows command line and conservation of child handles under successful cleanup. The codec uses a separate program-token rule and admits NUL-free arguments with no literal quote in the program token.

## Full-manuscript consistency and Appendix B extraction: 17 December 2026

This revision reconciles cross-chapter rules, package boundaries, diagnostic codes, and publication structure across Parts I–VIII:

- **Appendix B extraction and Section 11.4 consolidation:** Extracted the Disjoint Field-Tree Prism visual identity specification (former Sections B.1–B.6) to `website/brand/BRAND.md` with exact rational $\mathbb{Z}/3$ shoulder intersections (`178/3`, `278/3`, `590/3`) and mechanized `canonical_prism_rational_shoulders_colinear` / `canonical_refract_cone_fit` in `lean/BrandGeometrySafety.lean`. Moved the Terminal Build Visualizer (former Section B.7) into Section 11.4 (`<app-b-7>`) without speculative telemetry subsections, leaving Appendix A as the sole manuscript appendix under Part VIII (`Mechanized Metatheory`).
- **Transitional Rust listing retirement and code-fence hygiene:** Removed 37 retiring transitional `crates/vesper-*` Rust reference listings across Chapters 7–44 while preserving every `=== X.Y` heading and `<anchor>` destination with concise self-hosted Vesper architectural summaries, relabeled 20 mislabeled ```` ```rust ```` Vesper listings to ```` ```vesper ````, and synchronized Section 10.5 verbatim with `crates/vesper-codegen-verified/src/{lib,audit}.rs` (the intentionally diverse Rust DDC verifier).
- **Diagnostic code disambiguation:** Assigned distinct diagnostic codes for out-of-order `@ lifo` guard release (`E0315` in `packages/vesper-check-diagnostics`), continuation-fission quarantine budget overflow (`E0407` across `packages/vesper-check-diagnostics` and `tests/reject/continuation_fission/*.ves`), and refuted Coma source contracts (`E0711`–`E0713` in `packages/vesper-coma` and `packages/vesper-lsp-proof-run`), eliminating collisions with `E0301`–`E0304`, `E0402`, `E0406`, and `E0701`–`E0703`.
- **Calculus, runtime, and domain showcase repairs:** Aligned Chapter 2's LL(2) / `bracket_type_ahead` tensor-shape lookahead note, `[K-Adt]` explicit `@@ mode` floor restriction, `[T-CallProj]` / `[T-Handle]` premises, `[T-SugarApp]` pass-mode floor enforcement, Chapter 9 `VerifySourceVCSoundness` / `lean4lean` / `logos42` boundaries, Chapter 10 WASI 0.2 `stage2.wasm` + SH7 `@vesper/cranelift-native` + `vesper-native-machine` architecture, `[T-Let]` linear unwind examples (replacing live linear `Watermark` / `Responder` / `CloseDecision` / `ActiveKvSeq` across `?` in Chapters 13, 32, 36, 40, and 44), drained-transport Aether snapshot forking (Chapter 29), `draft-ietf-tls-ecdhe-mlkem` and `Alg::MAX_RECORDS_BEFORE_REKEY` AEAD bounds (Chapter 30), 28-byte AEAD reply header framing and arena scrubbing (Chapter 31), Arrow IPC 64-byte DMA alignment and `null_bitmap` forwarding (Chapter 33), authenticated QUIC 1-RTT RX and independent TX packet numbers (Chapter 35), fenced RDMA `WRITE_WITH_IMM` and term-checked Raft quorum tallies (Chapter 37), callback-scoped `with_page_bytes` borrows (Chapter 38), full three-term DBSP bilinear joins (Chapter 39), fence-gated GPU upload rings (Chapter 41), XPBD `$\tilde{\alpha}\lambda_i$` compliance terms (Chapter 42), linear single-producer `RtRetirementSink` pre-swap capacity checks (Chapter 43), and Appendix A.1 `MU`/`MO` module badges plus `lean/SpecificationCounterexample.lean`.
- **Remaining open items:** Rebuilding `website/vesper-specification.pdf` with `typst compile --ignore-system-fonts --root . docs/manuscript/main.typ website/vesper-specification.pdf` and running `aspect manuscript test`, `aspect website build`, and `aspect website check` refreshes `pdf_sha256`, `pdf_bytes`, page/bookmark/link counts in `source-manifest.json` and `VALIDATION.md`.

## Editorial revision: 16 November 2026

The revised introduction identifies the audience, prerequisites, and reading paths. Part summaries, chapter descriptions, and selected body passages now explain mechanisms more directly and distinguish proposed guarantees from demonstrated results. The grammar and metatheory summaries reflect the limitations already recorded below, and the continuation-fission comparison labels its claims as proposal requirements. Code listings, formal inference rules, document anchors, and external URLs are unchanged. This revision addresses presentation and consistency; it does not close the remaining implementation, proof, security, or bibliography findings.

## Owner review requested for generators and streaming

The December 3 revision adds the following implementation results for owner review.

- The scalar generator certificates now take literal Vesper source and the compiler's serialized PlaceIR. Lean decodes the instructions, constructor and edges and checks their connection to the graph used in the proof. The serialization and interpretation of the admitted instruction set define the artifact boundary.
- Open rows, tail-only rows and repeated labelled effects have executable extraction fixtures. The poll proofs quantify over the residual monad and handler dictionaries, including independent interpreters for a callback saved across two polls. A closure fixture checks two saved copy values under different poll handlers. For linear generators the certificates cover finite effectful ticket transfers and a delegating parent, including the child's exhaustion witness. General correspondence for all generator bodies remains open.
- Standalone Stage 2 preserves previously evaluated copy operands across suspension in tuple construction, negation, field reads and specialized calls. It can infer the capture type of a nested tuple returned by a generic function when the arguments determine the specialization.
- A generator can iterate over a fixed array or a `ChunkSeq` of copy elements in a nested field of a frame-owned record, including generic records. The iteration loan rejects overlapping writes and moves of the owner and permits updates to disjoint fields.
- Generic parents can delegate to named or temporary cursors produced by generic constructors. Linear delegation consumes the specialized child's exhaustion witness.
- A linear generator may retain an owner while calling helpers with closed rows of linear effects. Nested stateless handlers must cover the row and resume on every path. Tests exercise opposite handler orders for polling and draining and reject a clause that consumes an enclosing owner.
- The Rust and Vesper Wasm emitters and standalone Stage 2 exercise borrowed and boxed dynamic streams with two concrete implementations, early exit, resumption and writeback. A standalone probe imports the stream prelude and passes compiler-generated cursors through both representations. Lean extraction exercises an effectful generator that is polled under different handlers. The scalar correspondence tests include a periodic generator and a mutable countdown.

Submitted for owner review after `951a8cc0d`.

- Native and standalone generators can suspend in borrowed loops over a named, frame-owned `ChunkSeq` of Copy items. Tests cover the lifetime of the loan and use of the source after iteration.
- Standalone lowering preserves initialized affine and linear locals on the continuation edges where they are needed. Tests reject repeated consumption and exits with live linear locals. Owned delegation covers fresh and named cursors from known nongeneric generator functions, including empty children and children yielding linear items.
- Tests exercise linear captures at two concrete Copy type arguments, closed failure after discharge, and a live capture across directly handled linear effect operations. Stage 2 checks each handler path for exactly one resumption and rejects calls that can abandon a pending resumption.
- Standalone adapter specialization infers the remainder of an effect row, preserves an open tail, and checks that repeated uses of the same row parameter agree.

Submitted for owner review after `3db12332e`:

- Native field projection transfers the selected field out of a temporary and releases the other owned fields. A generator can resume evaluation of an affine temporary before projecting its field. The ownership check rejects a projection that would abandon a linear obligation. Native tests check allocation counts across repeated calls.
- Standalone Stage 2 can resume arithmetic, comparisons, short-circuit conditions and arguments to known functions when it can establish the saved operand types. Match arms can retain copy bindings from tuples, `Option` and `Result`. Range bounds are evaluated once, and an inclusive range ending at the largest integer of its type terminates without wrapping. Tests also cover loops over a fresh affine generator and freshly produced `ChunkSeq` values, and inline copy captures inferred from literals and lexical aliases.
- A pure linear generator can transfer statically known linear records and tuples through polling and owned iteration. Tests consume nested owners and sequence fields, carry multiple sink-owned captures across suspension, and reject leaks, repeated consumption, and exits with live obligations. The private exhaustion operation closes the cursor after its last item.
- Standalone owned iteration resolves multiple stream bounds and propagates the caller's effect row through nested adapters and generic helpers. Tests cover heterogeneous `zip`, `chain`, two effect-row specializations of the same receiver, and a pure adapter that handles its child's effect locally. An adapter that lets the effect escape must declare it.
- Lean checks the projected countdown generator for every signed `i64` start and every finite number of polls. A positive start yields each integer down to one and then stays exhausted. A nonpositive start stays exhausted from its first poll. The certificate trusts the translation from PlaceIR to the Lean graph.

Submitted for owner review after `3b54b1e88`:

- A generator can resume evaluation of a temporary `Copy` record before reading its field. Chained reads preserve the declared field types and evaluate the selected receiver once. The compiler checks each field recursively and rejects affine and linear temporaries on this path.
- Stage 2 owned loops can compose nested `take` and `chunks` adapters. Polling uses the caller's selected implementation through each adapter. Resolution rejects cyclic evidence and incompatible item types or effects.
- Wasm components can pass and return `f32` values in scalar, record and variant signatures. Tests exercise the canonical ABI when different variant arms share an argument slot.
- Both Lean extractors clamp saturating integer casts to the target range. For the countdown generator, Lean proves the source model yields every integer from a nonnegative `i64` start down to one. For compiler-emitted IR, it checks the initial guard for every signed start, the final step from one, and the complete trace from three followed by any number of exhausted polls.

Sections 2.2, 5.6, 7.3, 7.8, 8.6, 19.2, 21.2, and 39.1 incorporate the supplied streaming proposal. The approved changes cover suspension ownership, linear exhaustion and unwind, and the assignment of `E0222` to out-of-context `yield`. The compiler uses `E0221` for type alias errors. [Issue #5189](https://github.com/robot-head/vesper/issues/5189)

The owner approved the updated implementation account on 1 December 2026.

On 2 December 2026 the owner approved the generator and streaming manuscript changes through commit `3b54b1e88`, including the implementation results below.

- A generator can suspend while evaluating a read from a homogeneous fixed array of copy values. The base is evaluated before the index. A dynamic bounds failure occurs on the resumed poll and leaves the cursor exhausted.
- Stage 2 owned loops can poll `Take` and `Chunks` when the adapter needs one additional pure stream conformance from its source. Tests cover `RepeatN` as the source and reject incompatible item types, extra effects, and recursively bounded adapters.
- Wasm generator steps can keep `f32` values live across suspension. Backend comparisons exercise binary32 rounding, signed zero, remainder, and conversions.
- Both Lean extractors model total widening and wrapping between one-word integers. For a cyclic counter, Lean also checks the sequence of yielded `i64` values and the saved mutable frame after any finite number of polls, including signed wraparound. The proof uses the scoped PlaceIR projection.

- The Rust front end preserves evaluation order and operand widths for suspending `f32` and `f64` arithmetic and comparisons. Negation, complement, and postfix numeric conversions can resume after a yield. An overflowing checked cast or signed negation raises on the resumed poll and leaves the generator exhausted. An immutable fixed-array loop can resume, destructure copy elements, and reuse the array after the loop.
- Standalone Stage 2 specializes static `IntoStream` and `Stream` methods from the receiver and checks their mode bounds. Owned loops in generic functions can use caller-selected evidence for `Stream[u64]` or forward a type parameter in `Stream[T]`. Tests cover `once[u64]`, `repeat_n[u64]`, scoped models, effectful conversion and polling, and rejection of a mismatched item type or effect.
- Wasm generator frames and component signatures support `i8`, `i16`, `i32`, and `u16`. Component calls exercise signed lower bounds and the unsigned upper bound through scalar results, records, and distinct variant payloads.
- Both Lean extractors model checked integer addition, subtraction, multiplication, signed negation, and narrowing between machine integers in generator steps with a closed `Fail[ArithOverflow]` effect. The narrowing check compares both target bounds before conversion. For one cyclic generator alternating two captured values, Lean proves that the projected PlaceIR and the source model agree on the yielded values and final resume state for any finite number of polls. Mutation tests distinguish an incorrect resume label from a swapped capture. That revision trusted the Rust projection of PlaceIR. The December 3 certificate above replaces it.
- The `Chunks` adapter implements `Stream[ChunkSeq[T]]`. Generic consumers can collect full chunks and the final partial chunk. Pact assigns an owned sequence the join of affine mode and its element mode.

Standalone Stage 2 lowers affine inline generators, including nested bodies, and snapshots typed copy captures by value. Mutable captures become private locals. A nested constructor forwards captures through enclosing inline generators, and inner declarations shadow enclosing bindings. Inherent generator methods support nongeneric copy receivers. Inferred and non-copy inline captures, generic enclosing scopes, and generic receivers still need lowering support. Captures from exclusive loans are rejected.

Standalone named generators can store a preceding non-generic copy ADT with scalar or tuple fields in a parameter or local slot. The lowering checks the individual fields and rejects second-class views. Owned `ChunkSeq` parameters and locals with copy elements move into and out of affine frames across resumption. Borrowed sequence parameters are rejected. Delegation supports known, earlier same-module nongeneric affine generator constructors, including direct `Fail` propagation and owned sequence items, and polling a mutable parent-owned local cursor with a fresh loan for each step.

Standalone owned loops track named affine moves and check the concrete effect rows of implicit polling and conversion. The ownership check covers affine sources declared in handler bodies and keeps conservative capture checks for sources declared outside them. Pure linear generators with copy values support consuming `drain` and owned iteration through a private exhaustion method. This path rejects implicit discard, early exit from an owned loop, and potentially aborting operations while the loop owns a linear cursor. Dynamic trait iteration and general linear captures and items remain open in standalone Stage 2.

Standalone suspension can initialize a typed copy local through nested blocks, conditionals, and match arms with no pattern bindings. Each branch writes the result before the generator resumes using that local.

The Rust front end supports suspension while constructing and iterating a fresh `ChunkSeq`, with copy elements read before the loop body can suspend. Evaluations that produce a known owned stream or a source with an inherent `into_stream` can suspend before polling begins, and a parenthesized operand can suspend before postfix `?` is applied. Rust and Vesper Wasm both execute the owned copy-element sequence generator and trap before an oversized sequence capacity overflows. These implementations remain in the generator and streaming owner-review scope.

The Rust front end supports borrowed and owned stream loops and makes the streaming traits and `Emit` available on demand. Explicit imports from `@vesper-std/stream` share these declarations when the package is loaded. Named generators, inline generators, and inherent generator methods support suspension in blocks, conditionals, matches, basic loops, integer ranges, and borrowed or owned stream loops with known item types. Blocks, conditionals and matches can suspend while initializing locals whose types are declared or can be inferred from the branches. The review includes the private idle-state check and the restriction of zero-argument drain to items that permit implicit drop. Tests cover owned affine and linear captures, linear items transferred through a linear generator, operand evaluation order, exhaustion of delegated linear generators, automatic stream conformances, fused completion and rejection of aborts with live linear owners. The Rust and Vesper Wasm backends emit identical modules for the tested cyclic generator cases. The self-hosted CST parser and the two formatters agree on the focused generator syntax cases. Standalone Stage 2 loads the streaming prelude on demand. Wasmtime tests cover item inference, specialization for concrete copy types, shadowed copy bindings, resumption and exhaustion of affine generators across blocks, Boolean conditionals, basic loops, and matches with no pattern bindings, and stateful handling of `Emit` with captured locals. Standalone affine generators derive canonical pure, effectful, and fallible stream conformances, including when the canonical traits are explicitly imported. Full type inference, suspension in other expression positions, general iterator loops, and standalone Stage 2 parity remain open.

The Lean extractors preserve `inout` state on pure early return. Scoped extraction tests cover linear item transfer and exhaustion, and cyclic generator steps that publish the fused frame before a direct `Fail`, postfix `?` on a matching `Result`, or polling an owned child with the same closed `Fail` effect. Lean proves that one emitted linear generator refines the continuation model for arbitrary copy payloads. A separate certificate checks the projected PlaceIR of a cyclic affine generator and rejects deletion of its fuse store. The certificate proves the phase invariants for the projected graph. At the time of that review, effect-row coverage, trust in the Rust projection, alias safety, and general compiler correspondence were open. The December 3 entry records the current boundary.

The stream package tests exercise sources, adapters, terminal folds, sinks, and push transducers. Standalone prelude tests exercise the generated `Stream`, `EffStream`, and `TryStream` conformances and call implicit `IntoStream` and `Sink` methods. Core comprehension tests cover `count` and `collect` over sequence and stream sources. Formatter and Chroma tests check contextual generator syntax. The TextMate grammar recognizes contextual generator headers, `yield` with an operand, and `yield from`. Bare `yield;` in TextMate remains open.

Flux's ingestion tests cover bounded pull batches, a preserved source tail, producer and batch rejection before consolidation, successful push consolidation, and explicit frontier retirement. A native acceptance test feeds pull and push updates to the public Z-set equijoin and checks the joined row and its signed weight. The owner approved the pull consumption and push resumption rules.

## Corrected in the manuscript

- REPO-01: Use `.ves` for source modules and identify `.vsys` bindings.
- REPO-03 and REPO-04: Remove the stale fixed workspace manifest and proposed CLI inventory; point to Cargo metadata and the actual CLI help. Other illustrative code and crate references still require an implementation-by-implementation audit.
- TYPE-01 and TYPE-02: Correct the displayed ADT field-mode join and restrict contraction of exclusive loans; bind destructured fields at their intrinsic kinds after consuming the aggregate. `lean/MetatheoryAppendix.lean` now joins effective field floors and proves their preservation, including the scalar `@@ linear` counterexample. `lean/VesperUnifiedTypeTheory.lean` proves that exclusive permissions cannot be duplicated by its place-splitting relation while shared linear views can split. The host checker, parser, four-axis helper, generic `mode_cross` kinding, LSP kind calculation, and self-hosted checker now distinguish omitted annotations from explicit floors. These changes do not constitute a complete language soundness proof.
- TYPE-03: `lean/StrongUpdate.lean` proves Hoare soundness for assignment, sequencing, and branches over scalar stores and aliased integer heap fields. The finite heap command language also proves evaluation existence and total correctness. The computed postcondition describes exactly the reachable post-states, with snapshots applied to path facts and dependent sibling predicates together. Alias regression theorems reject stale facts under another name for the same location. `lean/RefinementPlaces.lean` proves that this contract coincides with and is preserved by the effect extractor model's lawful lens `patch`, including composed projections. The new `TypedPlaceRefinements` bridge also connects typed linear-payload updates to the actual mutable-place calculus, preserving borrow invariants and resource balance when the old payload is retained. Its simultaneous-update proof requires physical disjointness, connects to the actual swap transition, and preserves every handle identity and freshness without external replacement resources. Allocation, pointer-valued heap fields, dependent source typing, and a production extraction-refinement proof remain open.
- TYPE-05: The upstream ghost-context helper now demotes runtime bindings to shared observations without changing modes, excludes uninitialized outputs, checks presence on owned consumption and closure capture, rejects ghost effects through its use API, and refuses erasure with live ghost obligations. Permission splitting and LIFO admission agree with the other context helper. This does not establish source-level total purity, observation lifetimes, or full erasure.
- TYPE-06 and TYPE-07: The projected-call schema now carries declared result presence/mode and a normal-return state transition; the displayed ungraded handler rule includes state-frame and lexical-escape premises. The perform rule also preserves declared argument/result modes. `HandlerGrades.lean` now proves a bounded additive one-shot handler budget and its correspondence to the existing CPS encoding; checked Rust arithmetic implements the budget formula. Full dependent-heap calls, source grade inference, and integration with linear handler state remain open.
- TYPE-08: The core clock helper now rejects linear delayed payloads, ghost forcing without clock quantification, noncopy recursive captures, and nonempty/open effect rows. Quotient declaration admission requires exactly one status for every independently inventoried export and rejects duplicate or unrelated proofs. `ClockQuotientSafety.lean` proves the clock-indexed logical forcing rule and quotient observation/update lifting with actual congruence certificates. Caller-supplied Rust flags remain bookkeeping; source elaboration and binding certificates to implementation bodies remain open.
- TYPE-09 (contention): Replaced syntactic conjunct stripping with a universal interference rule. The heap model proves both retention obligations (`Stabilize`) and a sound automatic weakening (`ForgetMutable`), including their maximal/minimal characterizations, immutable facts, alias safety, and the disjunction counterexample. The ordered-context helper now rejects LIFO owners in ordinary contexts and LIFO fields in aggregates; shared linear views remain discardable/contractible, exclusive views do not. `OrderedContexts.lean` proves guard-trace checker equivalence, prefix typing, conservation and exhaustion. Full source event emission, solver integration, and combined operational soundness remain open.
- TYPE-09 (grades/solvers): The upstream grade helper distinguishes sequential peak stack usage from nested frame addition. `ResourceGrades.lean` proves stack-bound soundness and exact-time non-interference for a finite call-tree fragment. SemVer DTOs now distinguish upper bounds from exact costs, rejecting changes, removal, or weakening of exact contracts. The manuscript confines Bitwuzla to supported bit-vector logic and describes bounded inference separately; no implemented general refinement solver is claimed.
- TYPE-10: The displayed function rule now requires unchanged passing modes and includes effect subsumption. Source compatibility is explicitly separate from layout-sensitive and binary compatibility; complete ABI contracts and model-brand transport remain open.
- TYPE-04: Rust and Lean capsule admission now require unique ownership, unordered obligations, and explicit evidence of no external aliases, free outer capabilities, or thread-affine handles. Lean proves rejection for each isolation violation and ordered ownership; exhaustive Rust tests cover all 24 modes and invalid evidence. Deriving those facts from a real heap graph remains open.
- SYS-05 (channel binding): The wire header carries only a prefix, but the actual policy checks the full authenticated 48-byte binding. The listing now reflects this boundary; the other attestation and constant-time findings remain open.
- SYS-06 (Nexus listing): `end_borrow_raw` checks the owning tenant when ending a borrow. The manuscript listing cites the checked Lean model.
- ECO-01: Preserve the original argument count and dynamically growing allocation in the proposed lint rewrite; remove the claim that the current lint verifies it.
- Publication hierarchy: Nest chapters and appendices under Parts in the outline, avoid forced separate Part opener pages, and detect sparse body pages excluding headers and footers.
- Selected bibliography: Correct author, title, and canonical links for Affect, PacSolve, SMTpip, Cargo Sherlock, reproducible builds, FIP, and other sources; remove an unverified DOI.
- Theorem and proof-path claims: Retain the stated scope of soundness theorems and check proof-path references during owner review. Manuscript verification checks the cited Lean signatures and standard axioms. Source-to-model correspondence remains open where the proof scope identifies a gap.

## Operational proof coverage

The one-binding, recursion-free `MetatheoryAppendix` fragment now proves evaluation existence, result preservation, per-resource identity conservation, and fresh IDs with exactly-once consumption for closed copy-result programs (`closed_exact_once`). Evaluation is a conclusion rather than an assumed premise. The canonical-value relation rejects a scalar masquerading as a linear handle, which previously allowed a stuck `consume(var)` despite an allegedly typed environment. This proof still covers only the fragment's variables, literals, mint, consume, fail, and let operations; it does not cover the surface language's higher-order functions, ADTs, heap, borrowing, handlers, recursion, or ghost erasure.

The conservative annotated extension in `lean/GhostErasure.lean` proves bidirectional big-step erasure equivalence and ghost-environment non-interference while preserving runtime resource traces. Closed ghost resource computations must terminate and discharge their own tokens before erasure; rejected examples cover leaks, failures, and runtime observation of ghost values. This does not implement ghost syntax in the compiler or prove small-step bisimulation for the whole language.

`lean/OperationalGhostBridge.lean` now connects closed, terminating ghost resource proofs to the actual polymorphic runtime calculus. It proves trace equivalence, progress/preservation, no infinite ghost-only stuttering, and per-kind runtime resource exhaustion, including worked recursion and stateful-handler traces. This closes a limited composition gap; its instrumentation is not a source elaboration, and captured ghost tokens and dependent heap typing remain outside it.

The larger existing calculi have now also been checked: `MetatheoryFull`, `Metatheory/Closures`, `Metatheory/Polymorphism`, and `MetatheoryPlaces`. Their progress/preservation and resource proofs cover closures, stateful handlers, polymorphism, recursion safety, and mutable borrowing in their respective models. The first three contained the same meet-absorption defect; they now join field floors, carry the field well-formedness inequalities through value preservation, and reject scalar linear wrappers at copy mode. Generic example types now use their actual field bounds rather than the former neutral `linear` cap. These calculi are separate, not one proof of all features together or a proof of the native runtime.

`lean/PlacePolymorphismBridge.lean` connects initialized place values, typed paths, and frame updates to the actual polymorphic calculus. It preserves kinds and exact ownership, constructs the exchange typing derivation, and invokes the existing preservation theorem for exchange both directly and under evaluation contexts. The displaced owner is returned. Checked examples reject duplicate handles and uninitialized inputs. This does not merge heap-stored closures, captured borrows, allocation, or source elaboration into either calculus.

The proof-admission boundary now rejects compiler-trust axioms consistently in extraction, standalone auditing, and publication, including Lean 4.35's generated `_native` axioms. Extraction cache hits are compared against a fresh compilation before replay, closing substitution of a valid unrelated artifact under the current source key. Chapter 8 now describes these actual gates and removes its permissive illustrative audit implementation. Explicit extraction contract requests now require complete coverage and exact replayed signatures with no extra hypotheses. The gate rejects unrelated proofs and hidden section-instance assumptions. Explicit contract admission now also requires an exact closed proof of the generated existential input precondition for every contract and permits only standard Lean axioms. This closes the contradictory-precondition admission gap. Termination, extraction correctness, publication integration, and native executable correspondence still require separate justification.

The pinned Logos checker replays the models and extraction fixtures from the sealed `tools/logos42` root. The earlier 158-module replay found reduction-depth limits in the RV64 and AArch64 decoding proofs. The modular bit-field proofs now pass under the zero-decline policy, and the coverage control rejects an incomplete inventory. The replay checks the declarations imported from the audited artifacts.

`lean/CodegenComposition.lean` composes the existing direct-backend instruction-selection theorem over finite straight-line row streams. It preserves source/target results and aborts and excludes abstract hardware faults under explicit reachable-row operand preconditions. Worked examples cover normal addition, overflow short-circuiting, and rejection of an ill-typed continuation. `lean/CodegenControlFlow.lean` extends this to abstract branches, jumps, halts, finite prefixes, and preservation/reflection of divergence under an explicit inductive invariant. It interprets control instructions in the actual selected blocks and includes a counterexample showing why Boolean operand bounds cannot be dropped. These models do not prove Rust lowering, discharge the invariant for compiler output, or establish calls, frame layout, physical control addresses, byte encodings, or hardware semantics.

The executable range and guarded checkers establish operand facts at reachable rows. `CodegenFlowValidation` and `CodegenFailScope` prove frame-aware prefix simulation, including caught failures. `CodegenCallEncoding` connects selected calls, jumps, and zero branches to concrete encodings and displacement bounds in row order. For RV64 zero branches, the full-text proof loads the certified Boolean from its modeled frame slot, then fetches the BNE and, on the zero path, the JAL. It reaches the same successor as the source row and preserves the frame header. The decoded RV64 far-call pair reaches the callee address and saves the continuation address under the modeled address bounds and alignment assumptions. The full-text proof fetches both call instructions and establishes the guarded invariant for the source stack after pushing the caller frame. The decoded RV64 entry sequences save both header words on the immediate and register-sized allocation paths, assuming stack alignment and sufficient space. The full-text far-call and entry proof establishes in one instruction trace that both allocation paths save the certified caller continuation address. The decoded RV64 return sequence restores the stack and frame pointers and jumps to the continuation given the saved frame words. A body trace preserves those words when its instructions leave the stack and frame pointers alone and each store resolves to a valid frame or heap location. The emitted RV64 frame and heap store proofs establish header preservation for short and wide offsets under the modeled address premises. Successful certified data rows now preserve the header through instruction selection and RV64 execution under the frame-fit and heap-index premises. The proof composes across consecutive successful data rows and retains the certificate at the end of the prefix. When the next row is a return, that certificate and the preserved header suffice for the decoded epilogue to reach the caller continuation. The joined trace fetches the prefix and epilogue from consecutive locations in the same text image. The full-layout theorem derives that span from the row table, resolves row labels to their assigned offsets, and uses supplied addresses for external labels. An RV64 JAL within its displacement bounds fetches from the full modeled text and preserves the state and certificate at the target row. The finite same-frame trace theorem composes successful data rows, labels, jumps, and zero branches, including back edges. When that trace reaches a certified return, the decoded epilogue consumes its preserved header in the same text and reaches the caller continuation. A full-text call, entry, finite same-frame body, and return compose under the initial memory and layout premises. After return, the machine agrees with the resumed caller at every valid modeled location. The caller's outgoing words reflect the callee's incoming words, both frames see the same updated heap, and the caller's local and incoming words stay intact. The same trace reestablishes the active caller frame relation at the certified continuation, preserves both saved header words, and preserves addresses at or above the caller stack pointer outside its valid modeled locations. The successful RV64 trace theorem now composes local control flow and completed calls to arbitrary finite depth. The proof requires modeled frame layouts, address bounds, and a resumed caller result that agrees for each initial callee scratch store. After a successful prefix, a certified terminal data-row failure reaches the corresponding RV64 trap address while the source semantics discard their pending continuations. The scoped RV64 layout resolves explicit caught overflow and division-by-zero traps to their lexical handlers. The full-text proof fetches the decoded jump, preserves the frame and pending source continuations, and carries the guarded certificate to the handler. The checked data-row proof covers caught arithmetic overflow and division by zero at both forward and backward lexical handlers. The modeled instruction trace preserves all memory and both frame registers at the handler. A forward overflow probe reached its handler after the failing row and left the result slot unchanged. The mixed same-frame theorem combines successful data rows, labels, bounded jumps, and caught data-row failures in one scoped text. It preserves the pending source continuations and reestablishes the frame relation and certificate at the endpoint. Both outcomes of a scoped zero branch use the same decoded branch proof as the unscoped text. A mixed scoped trace extends through the decoded epilogue to restore the caller at its certified continuation, including after a caught failure. A scoped far call and either frame-allocation path save the caller continuation in the same text as the callee handlers. The combined call, callee trace, and return reestablish the caller frame relation and memory at the certified continuation. The nested scoped trace theorem composes completed calls at any finite depth, with catches and resumption in each active frame. It requires frame-layout and displacement evidence and a caller result that agrees across initial callee scratch stores. A resolved-text check derives the normal jump, conditional-branch, and far-call displacement premises. A checked scoped trace has the same execution when fetching and decoding the words produced by the modeled encoder. The byte-fetch proof reconstructs each 32-bit word from the little-endian text and preserves and reflects decoded execution. An executable image check transfers the scoped trace theorem to any supplied text image that matches the model. The adjacent frame-slot reload optimization preserves the abstract machine result for an entire selected instruction sequence. A 52-byte Rust-compiled function body matches the compacted Lean encoding. The compacted layout keeps each row’s retained operations and resolves normal and scoped labels against their compacted offsets. A Rust fixture with 89 rows, a nested call, and a forward overflow handler matched all 692 function-body bytes. Lean execution of the supplied bytes entered the handler and returned 42, and the image check rejected a one-byte mutation. Consecutive successful compacted data rows now carry the slot-store agreement required by the next omitted reload. A label breaks reload adjacency without changing the byte address, and a checked compacted image preserves and reflects the modeled trace. Compacted failing rows preserve memory and frame registers and resume after their lexical handler label. A mixed trace of successful data prefixes and caught failures executes from an accepted compacted image. Compacted jumps and both zero-branch outcomes compose with data rows and caught failures in checked byte images. A branch uses either the retained load or the value already in the condition register, and taken edges resume after a label. The optimized far-call proof reaches the callee label and saves the compacted continuation through either frame-allocation path. An optimized callee trace with caught failures can execute the decoded return and restore the saved caller frame at that address. The joined optimized call, label, entry, callee trace, and return proof preserves caller-private words, reflects updates to shared arguments and heap, and reestablishes the caller certificate and reload agreement at its continuation. The compacted image theorem composes balanced calls to arbitrary finite depth. Its premises include modeled frame layouts, representable addresses and displacements, and the same caller-visible callee result for every initial scratch store. Self-hosted image checks and extraction of those trace premises remain open. Rust and self-hosted Vesper generate and check guarded certificates when a range-only attempt fails. Differential tests compare the generated certificates and rejection reasons. `Options::require_certificate` rejects failed certificates by default. Heap-bound verification and correspondence for the full lowering and native execution pipeline remain open.

## Still open or only cautioned

- REPO-02: The source checker validates cited declaration signatures and replays cited proof artifacts. Prose claims still require owner review.
- GRAM-01–06: Design and implement a complete unambiguous grammar and parser tests for manuscript examples. The draft now acknowledges its ambiguity; it is not a normative grammar.
- TYPE-03–10: Integrate the heap-field havoc/lens, capsule admission, ghost, handler, and place results into a single calculus with dependent heap updates, graded effects, guarded proof recursion, quotients, ordered contexts, solver limits, and SemVer/ABI/model-brand rules. Existing stateful-handler and borrowing safety proofs cover their separate operational models; explanatory cautions do not establish the combined system.
- COMP-01–05: Rework phase ordering and extraction; build and audit a complete proof-admission gate; substantiate DDC, rewrite witnesses, macro provenance, FFI authority, and operational proofs. A zero-`sorryAx` count alone is insufficient.
- SYS-01–06: Implement and verify DMA cancellation and stack lifetime handling, region escape and rewind safety, native-code isolation, snapshot transport teardown, attestation and constant-time protections, and the remaining hardware, alignment, SIMD, SMP, and eBPF requirements. The added warnings do not implement these controls.
- ECO-02–04: Design and test RDMA revocation and partition behavior, GPU backend fallbacks, deterministic floating point, UI targets, database latching and bounded stream state, migration alias handling, and the other domain-specific constraints.
- PUB-01: Split the publication scope and fix code tags. The strengthened publication checks do not validate technical claims.
- Bibliography and standards: Complete the review's source-by-source corrections and independently validate the links and claims. The Lean macro paper and SafeFFI links have been corrected.

The checked-in PDF was rebuilt from the revised draft. `VALIDATION.md` describes publication checks only; it does not resolve the open technical issues above.

## Continuation-fission chapter

Chapter 6 in Part I proposes continuation fission. `lean/ContinuationFission.lean` proves preservation of escrow custody through detachment and matched completion and shows when the selected ticket reaches a terminal state. The model assumes installed loans and a correct terminal acknowledgement from the I/O boundary. The grammar, production lowering, hardware completion guarantees, detachment timing, and quarantine admission bounds remain open.
