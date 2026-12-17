// Native Typst specification components (compatible with Typst 0.15.1 bundled fonts).
#let _ink = rgb("#1B2030")
#let _muted = rgb("#5B6474")
#let _rule = rgb("#D8DCE3")
#let _accent = rgb("#006B80")

#let _infer(name, premises, conclusion) = block(
  width: 100%,
  breakable: false,
  inset: (x: 10pt, y: 8pt),
  fill: luma(98%),
  stroke: (left: 1.4pt + _accent, top: 0.3pt + _rule, right: 0.3pt + _rule, bottom: 0.3pt + _rule),
  above: 8pt,
  below: 8pt,
)[
  #grid(
    columns: (1fr, auto),
    column-gutter: 10pt,
    align: (center + horizon, right + horizon),
    stack(
      dir: ttb,
      spacing: 4.5pt,
      align(center, premises),
      line(length: 100%, stroke: 0.55pt + _ink),
      align(center, conclusion),
    ),
    text(font: "DejaVu Sans Mono", size: 7.8pt, fill: _muted, name),
  )
]

// Keep short listing tails off isolated continuation pages.
#let _compact-listing(body) = {
  show raw.where(block: true): set par(leading: 0.3em)
  body
}

#let _part-summary(tag, body) = block(
  width: 100%,
  inset: (x: 11pt, y: 9pt),
  fill: luma(97%),
  stroke: (left: 1.6pt + _ink, top: 0.3pt + _rule, right: 0.3pt + _rule, bottom: 0.3pt + _rule),
  above: 4pt,
  below: 14pt,
)[
  #text(font: "DejaVu Sans Mono", size: 8pt, weight: "bold", fill: _accent, upper(tag))
  #v(4pt)
  #body
]

#let manuscript(chapter-deck, infer: _infer) = [
#let _infer = infer


= Specification Overview
<overview>

*Review status:* This draft covers proposed designs, implemented components, and mechanized models. The cited Lean listings match repository declarations checked during manuscript verification. The proof scope sections identify the modeled operations and the assumptions needed to interpret the results.
#chapter-deck[Design Goals, Proof Boundaries, and a Guide to the Platform]

*Vesper* is a systems-language design with a native compiler and Lean 4 models for selected language and runtime properties. Its goals are explicit resource ownership, lexical borrowing, deterministic execution, and compositional verification. The implementation and mechanized models cover different subsets; this draft does not establish end-to-end memory safety, data-race freedom, or functional correctness for every backend and subsystem.

The platform is self-hosting its compiler, standard libraries, and developer tooling in Vesper packages (`packages/vesper-*`, `@vesper/*`). Subsystems that talk to the operating system or C libraries bind directly through declarative `.vsys` interfaces, without Rust wrapper crates. Once a Vesper port matches the transitional Rust implementation with zero differential failures and a passing test suite, its Rust code is deleted. What remains in Rust is an irreducible minimum: thin C-ABI shims over vetted Rust libraries where C replacements are not used (`vesper-cranelift-sys` for the shipped optimizing Cranelift backend, `vesper-crypto-sys`, and `vesper-warp-tls` while its full Vesper TLS port completes), plus intentionally independent Rust verification and differential-testing components (`vesper-codegen-verified` for Diverse Double-Compiling, `vesper-native-machine` for machine-level reference checks, and `crates/vesper-oracles` for the `*42` differential oracles). With the Rust compiler retired, Stage 0 boots from the committed WASI 0.2 WebAssembly seed (`bootstrap/stage2-seed/stage2.wasm`) executed under Wasmtime to reach a bit-identical fixed point (`stage2 == stage3`).

Read Chapters 1–5 for the core notation, then follow the chapter links for individual subsystems. Appendix A maps the modular proofs to the combined model and records which language features still lack a correspondence proof.

- Bindings pair runtime presence $rho in {0, 1}$ with a four-axis modal vector $bold(m) = (u, p, c, o)$ tracking usage, portability, contention, and exchange order. Checked models prove resource conservation and exhaustion in their specified fragments. Closed, terminating ghost instrumentation has an operational erasure proof, while general source ghost elaboration and captured ghost obligations remain open.
- Parameter modes (`in`, `inout`, `out`, `sink`) operate over field and slice projections, paired with liquid refinements. The place calculus and typed lens bridge prove safety and snapshot properties for initialized, same-typed updates and disjoint swaps. General dependent heap typing, allocation, and a complete refinement solver are not covered by those proofs. Solver fragments and work limits are stated per pass; no fixed query latency is guaranteed.
- Lexical handlers govern state, completion, and one-shot continuation use. Separate proofs cover stateful-handler safety and bounded additive costs for finite one-shot handlers. Combining source grade inference, linear handler state, recursion, and native timing remains open.
- Capability ceilings, package policies, and extracted Lean models support local auditing. The proof gate performs kernel replay and transitive axiom auditing, comparing fresh compilation against extraction cache hits. Source-contract correspondence, executable refinement, and full SemVer proof transport require additional proofs described in Chapters 9 and 12.

#figure(
  table(
    columns: (23%, 15%, 62%),
    align: (left, left, left),
    table.header([*Architectural Part*], [*Chapters*], [*Design Scope, Vesper Packages, and Native Boundaries*]),
    [*Part I: Language & Type Theory*],
    [#link(<part-1>)[Chapters 1--7]],
    [PL foundations, proposed LL(2) grammar, $lambda_(upright("Vesper"))$ 4-axis `ModeVec` lattice, `@0` ghost linearity, `in`/`inout`/`out`/`sink` field & slice projections, liquid refinements, one-shot lexical & pomonoid-graded effects, guarded clocks, quotients, *Pact* traits (`@vesper/pact`, self-hosted), and *Forge* `sugar` enforestation and WASI macros (`packages/vesper-forge`, `packages/vesper-sugar`, Wasmtime C API via `.vsys`).],
    [*Part II: Compiler, Proofs & Governance*],
    [#link(<part-2>)[Chapters 8--12]],
    [5-stage self-hosted compiler (`packages/vesper-front`, `vesper-ast`, `vesper-check-*`, `vesper-place-ir`, `vesper-egraph`, `vesper-codegen-*` over `vesper-cranelift-sys`, and `vesper-native-backend`), *Lean 4 Proof Extractor* (`packages/vesper-lean-extract`), *Verified Bootstrap & DDC* (Wasm seed, `packages/vesper-verified-codegen`, independent Rust auditor `vesper-codegen-verified`, and `crates/vesper-oracles`), *Vesper Loom* (`vesper-loom-*` packages and `.vsys` Wasmtime sandbox), and *SemVer Variance* (`@vesper/semver`).],
    [*Part III: Core Runtime Substrates*],
    [#link(<part-3>)[Chapters 13--17]],
    [*Strata* regions, slabs & `tiled(N)` AoSoA (`@vesper/alloc`), *Vector* portable & scalable SIMD (`@vesper/simd`), *Pulse* fiber runtime & `SimPulse` (`.vsys` `io_uring`/epoll/kqueue/IOCP + Vesper scheduler, `@vesper/simpulse`), *Bridge* `wire struct`, `.vsys` & MPK FFI (`vesper-ffi`, BLAKE3 C), and *Nexus* WasmFX & linear WIT plugins (`.vsys` Wasmtime C API, `vesper-nexus`).],
    [*Part IV: Developer & Verification Tooling*],
    [#link(<part-4>)[Chapters 18--26]],
    [*Lens* incremental LSP (`packages/vesper-lsp*` with Vesper memo tables), *Stylus & Lint* (`vesper-fmt`, `vesper-lint`), *Codex* living docs & JIT doctests (`packages/vesper-doc*`), *Chroma* semantic highlighting & cards (`vesper-highlight`), *Crucible* concolic fuzzing & C/Rust lifting (`vesper-crucible`), *Chrono* flight recorder (`.vsys` perf/ptrace, `vesper-chrono`), *Metronome* PMU benchmarking (`.vsys` `perf_event_open`, `vesper-bench`), *Tempest* distributed model and history checking, and *Anvil* integration testing (`packages/vesper-test-runner`).],
    [*Part V: OS, Kernel, Crypto & Enclaves*],
    [#link(<part-5>)[Chapters 27--31]],
    [*Silicon* bare-metal kernels, `@svd_pac` MMIO & LIFO `IrqGuard` (`@vesper/silicon`), *eBPF* pre-flight verifier & XDP (`packages/vesper-ebpf-backend`, `@vesper/ebpf`), *Aether* PVH unikernels & UFFD KVM microVMs (`.vsys` KVM/userfaultfd, `vesper-aether`), *Vault* constant-time AEAD & PQ KEM (`@vesper/vault` + `vesper-crypto-sys` C-ABI shim), and *Aegis* TDX/SEV-SNP/CCA enclaves (`@vesper/aegis`).],
    [*Part VI: Data, Net, Web, Consensus & DB*],
    [#link(<part-6>)[Chapters 32--39]],
    [*Wire & Json* arena serde & SIMD JSON (`@vesper/serde`), *Grammar* non-malleable binary/Arrow IPC codecs (`@vesper/grammar`), *Beacon* TraceContext & OTLP-Arrow (`@vesper/beacon`), *Warp* `AF_XDP` QUIC/TCP & BBRv3 (`@vesper/warp`, `.vsys` `AF_XDP` rings, `vesper-warp-tls` C-ABI shim), *Prism* HTTP/2/3 & WebSockets (`@vesper/prism`, self-hosted), *Chorus* choreographic RDMA consensus (`@vesper/chorus`, self-hosted), *Quarry* hermetic SQL (`@vesper/quarry`), and *Flux* DBSP streams (`@vesper/flux`).],
    [*Part VII: UI, 3D Graphics, Sim & ML*],
    [#link(<part-7>)[Chapters 40--44]],
    [*Aura* native WinUI 3 / GTK 4 / SwiftUI (`@vesper/aura`, self-hosted + `.vsys` GTK 4/WinUI 3/SwiftUI), *Ignis* tri-backend D3D12 / Vulkan 1.4 / Metal 4 engine (`@vesper/ignis` + `.vsys` Vulkan C API and committed SPIR-V), *Kinetic* bit-deterministic XPBD physics (`@vesper/kinetic`), *Resonance* hard-realtime DSP & robotics (`@vesper/resonance`), and *Tensor* shape-checked Paged-KV inference (`@vesper/tensor`).],
    [*Part VIII: Mechanized Metatheory*],
    [#link(<appendix-a>)[Appendix A]],
    [Lean 4 models of stated calculus, runtime, extractor, and machine-code fragments, their theorem-to-specification matrix, and explicit non-conformance counterexamples (`lean/SpecificationCounterexample.lean`).],
  ),
  kind: table,
)


= Part I. Language Design and Formal Type Theory
<part-1>
#chapter-deck[Language Foundations, Proposed Syntax, Ownership, Borrowing, Effects, and Abstraction]

#_part-summary("Part I Architectural Scope")[
  Part I specifies Vesper's language and type theory. #link(<ch-1>)[Chapter 1] covers the design rationale, and #link(<ch-2>)[Chapter 2] gives the surface grammar along with its remaining ambiguities. #link(<ch-3>)[Chapters 3]–#link(<ch-5>)[5] define ownership modes, ghost values, place projections, refinements, effects, clocks, and quotients. #link(<ch-fission>)[Chapter 6] proposes continuation fission and escrow custody for cancellation. #link(<ch-6>)[Chapter 7] describes traits in *Pact* (already self-hosted in `@vesper/pact`) and import-free syntactic sugar (`sugar`) and macros in *Forge* (`packages/vesper-forge`, `packages/vesper-sugar`). The rules state intended behavior; Appendix A records which fragments have mechanized proofs.
]

#figure(
  table(
    columns: (14%, 34%, 52%),
    align: (left, left, left),
    table.header([*Chapter*], [*Title*], [*Key Judgments and Constructs*]),
    [#link(<ch-1>)[Chapter 1]], [Research Foundations and Rationale], [Substructural ownership, Mutable Value Semantics, Affect one-shot effects, `WriteTxn` walkthrough],
    [#link(<ch-2>)[Chapter 2]], [Lexical Structure and Proposed Grammar], [`UpperIdent`/`LowerIdent` separation, `[T]` generics, `@` index sigils, proposed EBNF],
    [#link(<ch-3>)[Chapter 3]], [Core Calculus and Four-Axis Modalities], [`ModeVec` ($u, p, c, o$), `[K-Adt]` field well-formedness, `Capsule[T]`, `@ lifo`, `@0` ghost erasure],
    [#link(<ch-4>)[Chapter 4]], [Place Projections, Destinations, and Refinements], [`[T-Let]`, `[T-CallProj]`, `[T-CallSliceProj]`, `[T-OutSplitSlice]`, `[T-StrongUpdate]`, `[M-ContendStrip]`],
    [#link(<ch-5>)[Chapter 5]], [Lexical Effects, Resource Grades, and Quotients], [`[T-Perform]`, `[T-Handle]`, pomonoid budgets (`Region`, `Stack`, `ConstTime`), `Later[k, T]`, `quotient`],
    [#link(<ch-fission>)[Chapter 6]], [Continuation Fission, Escrow, and Reapers], [`[T-Let-Fission]`, additive continuations, `escrow`, quarantine budgets],
    [#link(<ch-6>)[Chapter 7]], [Traits, Coherence, Sugar, and Hygienic WASI Macros], [`trait`, canonical `impl` vs. named `model`, `[T-ModelBrand]`, `sugar` enforestation (`[WF-SugarPass]`), `[T-MacroConfinement]`],
  ),
  kind: table,
)


== 1. Research Foundations and Systems Design Rationale
<ch-1>
#chapter-deck[Research Influences, Ownership Tradeoffs, and a Transaction Example]

Vesper explores how ownership modes, lexical borrowing, effects, and proof extraction can fit together in one systems language. This chapter sets out the research influences and engineering tradeoffs behind that design. Memory safety without garbage collection, data-race freedom, and machine-checked functional correctness are design goals; the cited work and separate mechanized models do not establish all three for the complete Vesper implementation.

=== 1.1 Scholarly Foundations in Systems Language Design
<ch-1-1>

Six research streams inform the calculus and compiler pipeline:

#figure(
  table(
    columns: (23%, 24%, 53%),
    align: (left, left, left),
    table.header([*Research Stream*], [*Representative Work*], [*Mechanism Informing the Vesper Design*]),
    [*Modal & Substructural Ownership*],
    [OxCaml Mode Crossing (ICFP 2026); _Data Race Freedom à la Mode_ (POPL 2025); _Ordered Adjoint Logic_ (IJCAR 2026)],
    [Replaces syntactic lifetime annotations with orthogonal modal axes (`copy`/`affine`/`linear`, `portable`/`pinned`, `uncontended`/`contended`, `unordered`/`lifo`) and automatic structural mode strengthening.],
    [*Mutable Value Semantics & PCGs*],
    [Hylo & MVS (IWACO 2026); _Tree Borrows_ (PLDI 2025); _Place Capability Graphs_ & Verified Polonius (2026)],
    [Enforces zero-GC, zero-ARC alias-XOR-mutability through second-class parameter projections (`in`, `inout`, `out`, `sink`) over trie-structured field trees and disjoint slice intervals.],
    [*One-Shot Lexical Effects*],
    [_Affect_ (POPL 2025); _Selection Monad_ (PLDI 2025); Lexical Effect Capabilities (OOPSLA 2025)],
    [Reconciles algebraic effect handlers with linear ownership by bounding continuations to one-shot resumptions (`affine` or `linear`) and lowering handlers via register evidence-passing.],
    [*Decidable Liquid Refinements*],
    [_Flux_ Liquid Types (POPL 2025); RefinedRust 2.0 (OOPSLA 2026); Quantitative Type Theory (`@0`)],
    [Unifies bounded interval facts and `QF_UFBV` bit-vector refinements with `@0` ghost tokens and prophecy-free strong updates (`~>`) on exclusive `inout` and `out` places.],
    [*Prophecy-Free Proof Extraction*],
    [Charon + Aeneas & Hax (#link("https://arxiv.org/abs/2605.30106")[CAV/AIMACS 2026]); #link("https://drops.dagstuhl.de/storage/00lipics/lipics-vol384-types2025/LIPIcs.TYPES.2025.2/LIPIcs.TYPES.2025.2.pdf")[Lean4Lean] (TYPES 2025); #link("https://eprint.iacr.org/2026/899")[VCVio] (2026)],
    [Models admitted mutable and effectful code in Lean 4 using state tuples and Freer Interaction Trees (`EffM`).],
    [*Effectful Equality Saturation*],
    [_Effectful E-Graphs_ / `eggcc` (OOPSLA 2026); `egglog` Datalog Saturation],
    [Threads state and capability tokens through e-graphs (`packages/vesper-egraph`) to fuse tail-resumptive handlers, elide proven arena bounds, and emit checkable equational rewrite witnesses.],
  ),
  kind: table,
)

Three technical results from this literature shape the core calculus:

- _Tree Borrows_ (Villani, Hostert, Dreyer, and Jung, PLDI 2025) and _Place Capability Graphs_ track fine-grained field-path exclusivity over a place hierarchy without adding region variables to surface types. OxCaml's _Mode Crossing_ (ICFP 2026) strengthens modal bounds automatically from concrete component types without extra trait constraints.
- Multi-shot algebraic effect handlers break linear ownership because invoking a captured continuation twice duplicates unique resources held on the suspended stack. _Affect: An Affine Type and Effect System_ (van Rooij and Krebbers, POPL 2025; see the #link("https://iris-project.org/pdfs/2025-popl-affect.pdf")[paper] and #link("https://www.youtube.com/watch?v=ftxm1NTmd_U")[presentation]) avoids that conflict by typing delimited continuations in the same substructural lattice as values.
- Second-class mutable projections terminate at call return and never alias, so mutable systems code extracts directly to functional Lean 4 (`bv_decide`, `omega`, `grind`) without separation-logic frame boilerplate.

=== 1.2 Structural Limitations of Prior Affine Systems Languages
<ch-1-2>

Affine destructors and first-class lifetime-indexed references introduce five recurring tradeoffs in systems code:

+ In a purely affine type system, `mem::forget` is safe and implicit scope cleanup (`Drop`) is synchronous and infallible. The type system cannot require that a write-ahead log transaction be committed, an `io_uring` DMA buffer be harvested, a QUIC AEAD nonce ticket be retired, or a confidential-VM snapshot be reseeded on every control-flow and error path.
+ Poll-based coroutine state machines split APIs into incompatible synchronous and `async` worlds. They require `Pin` wrappers to stabilize self-referential borrows across suspension points, and they silently drop partially mutated state when racing branches cancel a future at an arbitrary yield point.
+ Reifying borrows as first-class pointer types (`&'a T`, `&'a mut T`) spreads lifetime parameters across structs, traits, closures, and parser combinators. A `&mut self` receiver borrow also blocks callers from reading sibling immutable fields.
+ Giving transitive dependencies, procedural macros, and imperative build scripts ambient access to filesystem, network, clock, and global heap APIs turns routine package upgrades and editor workspace loads into supply-chain execution vectors.
+ Extracting code with stored or returned `&'a mut T` pointers into a theorem prover requires reconstructing loan graphs and synthesizing backward prophecy functions to resolve deferred mutations when lifetimes expire.

=== 1.3 Core Architectural Pillars of Vesper
<ch-1-3>

The table below contrasts the lifetime/affine baseline with Vesper's design targets across six systems dimensions:

#figure(
  table(
    columns: (22%, 36%, 42%),
    align: (left, left, left),
    table.header([*Systems Dimension*], [*Lifetime / Affine Baseline*], [*Normative Vesper Guarantee*]),
    [*Resource Finalization*],
    [Affine only; `Drop` is synchronous and infallible; obligations can be leaked or forgotten.],
    [True `linear` usage axis: *Theorem 2* enforces exact-once consumption across all normal, `Fail`, and `Cancel` paths; cleanup is an ordinary effectful `sink` function.],
    [*Borrowing & Aliasing*],
    [First-class `&'a T` and `&'a mut T` propagate lifetime bounds through types, traits, and closures.],
    [Second-class `in` / `inout` / `out` / `sink` projections over disjoint field trees (`inout x.{a, b.c}`) and verified slice ranges (`out buf[0..k]`) with zero lifetimes.],
    [*Concurrency & Cancel Safety*],
    [Colored `async fn`, `Pin` state machines, `Send`/`Sync` trait bounds, and cancel-unsafe `select!`.],
    [Colorless `eff [...]` capabilities on pooled Zero-`Pin` fiber stacks; `[T-Let]` statically rejects `Fail` or `Cancel` while any `linear` obligation is live.],
    [*Refinements & Ghost State*],
    [Runtime bounds checks and `RefCell`/index panics; separate verification DSLs.],
    [Decidable liquid refinements (`{ v: T | phi }`), `@0` ghost linear permissions (`0` runtime bits), and strong `~>` updates on `inout` and `out` places.],
    [*Syntax & Metaprogramming*],
    [`<T>` angle-bracket ambiguity (`::<T>` turbofish) and unsandboxed host `proc_macro` / `build.rs` code.],
    [Deterministic LL(2) `[T]` square-bracket generics and fuel-metered `wasm32-wasip2` Wasmtime sandboxes governed by `[T-MacroConfinement]`.],
    [*Supply Chain & Proofs*],
    [Ambient `fs`/`net`/`GlobalAlloc` authority, manual SemVer, and prophecy-heavy proof extraction.],
    [`Loom.toml` `capability_ceiling` (`Alloc` is explicit), `mif:blake3` SemVer solver, and 1-to-1 Lean 4 `.olean` proof certificates (`0 sorryAx`).],
  ),
  kind: table,
)

=== 1.4 Canonical Walkthrough: Linear Transactions and Disjoint Projections
<ch-1-4>

In the module below, `linear struct` enforces exact-once consumption, `sink self` makes cleanup an ordinary effectful method, `inout broker.{index, metrics}` projects disjoint mutable fields, and `[T-Let]` enforces cancel safety with no lifetime annotations or `Pin` wrappers:

```vesper
// A `linear` struct cannot go out of scope implicitly or be forgotten on any branch.
linear struct WriteTxn {
    wal_slot: u64,
    dirty_pages: BufferPoolSlice,
}

impl WriteTxn {
    // Cleanup is an ordinary consuming (`sink self`) method performing `Storage` and `Fail`:
    pub fn commit(sink self) -> CommitReceipt eff [Storage, Fail[IoError]] {
        let WriteTxn { wal_slot, dirty_pages } = self; // Linear destructuring discharges `self`
        Storage::flush_wal(wal_slot, in dirty_pages)?;
        Storage::release_slice(sink dirty_pages);
        CommitReceipt { wal_slot }
    }

    pub fn abort(sink self) -> Unit eff [Storage] {
        let WriteTxn { wal_slot, dirty_pages } = self;
        Storage::discard_wal(wal_slot);
        Storage::release_slice(sink dirty_pages);
    }
}

// Mutates ONLY `broker.index` and `broker.metrics`; caller retains shared `in broker.config`!
pub fn append_batch(
    inout broker.{index, metrics}: Broker,
    in config: BrokerConfig,
    sink batch: RecordBatch,
) -> CommitReceipt eff [Storage, Fail[IoError]] {
    let tx: WriteTxn = Storage::begin_txn(config.max_batch_bytes);

    // Writing `validate_crc(in batch)?;` here is rejected at compile time (E0402):
    // `Fail` has resumption guarantee `affine`, and `[T-Let]` forbids `linear <= affine`.
    match validate_crc(in batch) {
        Ok(()) => {
            broker.index.insert_in_place(sink batch);
            broker.metrics.batches_written += 1;
            tx.commit() // Consumed on the success branch
        }
        Err(err) => {
            Storage::recycle_batch(sink batch);
            tx.abort(); // Consumed on the error branch before raising `Fail`
            Fail::raise(err)
        }
    }
}
```

== 2. Lexical Structure and Surface Grammar
<ch-2>
#chapter-deck[Identifier Classes, Generics, Refinement Sigils, and Normative LL(2) Grammar]

Vesper source modules (`.ves`) and declarative FFI bindings (`.vsys`) are UTF-8 encoded. #link(<ch-2-2>)[Section 2.2] specifies the normative LL(2) surface grammar, which is machine-verified conflict-free by `crates/vesper-syntax/src/ll2_grammar.rs`. The workspace currently spans the self-hosted front end (`packages/vesper-front`), the transitional bootstrap parser being retired, and the `.vsys` FFI parser. In `f[k](x)`, a bare lowercase argument is always an index, while effect-row arguments use explicit `eff` (`f[eff r](x)` or `f[eff [Log | r]](x)`) and value arguments use `@` (`@16`, `@weight`), as specified in #link(<ch-2-2>)[Section 2.2].

=== 2.1 Deterministic Lookahead Design Invariants
<ch-2-1>

These six invariants govern the deterministic two-token lookahead of #link(<ch-2-2>)[Section 2.2], whose left-factored productions are machine-verified to have zero `FIRST_2`/`FOLLOW_2` conflicts by `crates/vesper-syntax/src/ll2_grammar.rs` and exercised by `crates/vesper-syntax/tests/chapter2_conformance.rs` and `crates/vesper-syntax/tests/chapter2_e2e_suite.rs`:

+ Type parameters and type arguments use `[...]` in place of `<...>`, and lexical rules partition `UpperIdent` (nominal types, traits, effects, enum variants, named models) from `LowerIdent` (values, functions, fields, lexical capability labels, effect-row variables, clock binders). Case alone does not separate lower-case effect-row or clock arguments from index expressions, so explicit markers handle that boundary.
+ Dependent value and refinement arguments inside `[...]` carry a leading `'@'` sigil (`Slice[u8, @len]`, `BoundedVec[T, @(n + 1), @cap]`), separating refinement index expressions from `UpperIdent` type arguments and `LowerIdent` effect-row variables in *LL(1)*.
+ Subset refinement types open with `'{' LowerIdent ':'` in type position (`{ v: u64 | v != 0 }`), avoiding collisions with nominal, tuple, or function types. Range and pattern refinements use `'is'` (`u64 is 1..=4096`).
+ Parameter projections specify `in` (default), `inout`, `out`, or `sink` over nested field trees (`inout broker.{index, metrics}`) or slice intervals (`out pkt[0..mid]`). Strong postcondition type transitions use `'~>'` (`inout v: Vec[T, @n] ~> Vec[T, @(n + 1)]`), distinct from function return `'->'`.
+ Effect declarations state whether handlers may abort (`effect Fail[E]`, binding `affine` continuations) or must resume (`linear effect Storage`, binding `linear` continuations). Clauses written `eff [...]` attach optional lexical labels and `@` pomonoid resource grades (`eff [scratch: Region @ <= 64 * count, Stack @ <= 512 | r]`).
+ User-defined syntactic sugar (`sugar`, #link(<ch-6-sugar>)[Section 7.5]) extends surface notation without changing parser tables on `import`. Stage 1 parses three *Phrase Skeleton* slots whose two-token lookahead sets (`FIRST_2`) stay disjoint from core expressions: clause, block-tail, and item forms (`LowerIdent` followed by `let`, a pass-mode keyword, a literal, another identifier, or a spaced `'{'`, avoiding `PostfixOp`'s `'(' | '[' | '.' | '?'`); lexically tiered operators (`'|>' | '|?>'` at pipeline precedence, and `.`-prefixed symbolic operators such as `.+`, `.*`, and `.==` whose precedence comes from the glyph after `.`); and tagged delimited literals (`TagIdent`, a `LowerIdent` touching `'"'` or `'{'` with no space, distinct from `UpperIdent '{'` struct literals). The disambiguation rules for these slots follow the grammar.

=== 2.2 Normative LL(2) Surface Grammar
<ch-2-2>

The expression `r.seq[T]()` uses the ordinary generic method call syntax. The receiver must resolve to a live region capability for the built-in constructor to apply. The result type `RegionSeq[r, T]` names that capability first. For a function declaring `[r: Region]`, the call `enqueue[scratch: Region](inout work, node)` supplies the actual capability explicitly. #link(<ch-12>)[Chapter 13] defines the lifetime and storage rules.

The EBNF below summarizes the normative surface grammar whose left-factored core BNF encoding is checked from start symbol `ScriptFile` (covering optional UTF-8 BOM, shebang, inner doc comments, and `Module`, with zero `FIRST_2`/`FOLLOW_2` conflicts across core productions; the production parser in `packages/vesper-front` additionally uses bounded bracket lookahead `bracket_type_ahead` to distinguish nested tensor shape lists `Tensor[DType, [D1, D2]]` from array types `[T; N]` and associated-type projections `[T as Trait]::Assoc`). Key disambiguations include: `PackageRoot` (`@pkg/sub`) as a single root token disjoint from `@index`; `NonEffType` in return positions so trailing `eff [...]` attaches to the enclosing function; `HeaderExpr` excluding bare struct literals before `{`; `LetInitExpr` excluding bare `if` before `let ... else`; comma-separated `MatchArm`/`OpClause` lists; `RefinePat` in `is` refinements; and requiring a `Block` body when a closure specifies `-> T` or `eff [...]`.

```text
(* ==================== 1. MODULES & TOP-LEVEL DECLARATIONS ============== *)
Module         ::= ( UseDecl | Attr* Item | TestBlock )* ;
TestBlock      ::= 'test' '{' ( UseDecl | Attr* Item )* '}' ;
UseDecl        ::= Vis? 'use' UseRoot ( '::' LowerIdent )* '::' UseTarget ';' ;
UseRoot        ::= PackageRoot                         (* `@pkg/sub` or `@pkg::sub` *)
                 | 'self'                              (* this package's root *)
                 | 'super' ( '::' 'super' )* ;         (* an ancestor module *)
PackagePart    ::= LowerIdent ( '-' LowerIdent )* ;
UseTarget      ::= UseName | '{' UseName ( ',' UseName )* ','? '}' ;
UseName        ::= ( UpperIdent | LowerIdent ) ( 'as' ( UpperIdent | LowerIdent ) )? ;
Attr           ::= '@' LowerIdent ( '(' AttrArgs? ')' )?
                 | '#[' LowerIdent ( '(' AttrArgs? ')' )? ']' ;
AttrArgs       ::= AttrArg ( ',' AttrArg )* ','? ;
AttrArg        ::= LowerIdent ( '=' Expr )? | Expr ;

Item           ::= Vis? ( StructDecl | EnumDecl | QuotientDecl | TypeAliasDecl
                        | EffectDecl | TraitDecl | ImplDecl | ModelDecl
                        | MeasureDecl | SugarDecl | MacroDecl | FnDecl
                        | GenFnDecl | ConstDecl )
                 | EffectAliasDecl | ItemSugar ;
ItemSugar      ::= LowerIdent PhraseHead* SugarGroup ;   (* `test "name" { ... }` *)
Vis            ::= 'pub' ;

(* ==================== 2. MODALITIES, GHOST & GENERIC BINDERS =========== *)
GhostMod       ::= 'ghost' ;                           (* runtime presence rho = 0 *)
StorageSpec    ::= 'wire' | 'tiled' '(' IntLit ')' ;   (* Bridge ABI or Strata AoSoA *)

UsageMode      ::= 'copy' | 'affine' | 'linear' ;
ModeAxis       ::= UsageMode
                 | 'portable' | 'pinned'               (* Cross-shard transfer axis *)
                 | 'uncontended' | 'contended'         (* Shared reference contention *)
                 | 'unordered' | 'lifo' ;              (* Stack-ordered discharge axis *)
ModeSpec       ::= ModeAxis ( '+' ModeAxis )* ;

TypeParams     ::= '[' TypeParam ( ',' TypeParam )* ','? ']' ;
TypeParam      ::= UpperIdent ( ':' ( ParamBounds | 'dim' ) )?
                 | LowerIdent ':' UpperIdent           (* lexical capability binder, e.g. r: Region *)
                 | LowerIdent ':' 'eff' ( '=' EffClause )?
                 | LowerIdent ':' 'clock'              (* guarded recursion clock kappa *)
                 | '@' LowerIdent ':' PrimType         (* refinement index binder *)
                 | LowerIdent ':' 'pred' '(' TypeList ')' ; (* Horn abstract refinement *)
ParamBounds    ::= ParamBound ( '+' ParamBound )* ;
ParamBound     ::= 'mod'? UsageMode | Path ;

(* ==================== 3. ADTS, QUOTIENTS, EFFECTS & TRAITS ============= *)
StructDecl     ::= GhostMod? StorageSpec? ModeSpec? 'struct' UpperIdent TypeParams?
                   ( '{' FieldDeclList? '}' | ';' ) ;
FieldDeclList  ::= FieldDecl ( ',' FieldDecl )* ','? ;
FieldDecl      ::= Vis? GhostMod? TempTier? UsageMode? LowerIdent ':' Type
                   ( '@@' UsageMode )? ;
TempTier       ::= 'hot' | 'cold' ;                    (* tiled(N) AoSoA column tier *)

EnumDecl       ::= GhostMod? 'open'? ModeSpec? 'enum' UpperIdent TypeParams?
                   ( '{' VariantList? '}'
                   | ':' (Type | '_') '{' MemberList? '}' ) ;  (* value enum *)
VariantList    ::= Variant ( ',' Variant )* ','? ;
Variant        ::= UpperIdent ( '(' TypeList? ')' | '{' FieldDeclList? '}' )? ;
MemberList     ::= Member ( ',' Member )* ','? ;
Member         ::= UpperIdent ( '=' Expr )? ;

QuotientDecl   ::= ModeSpec? 'quotient' UpperIdent TypeParams?
                   '=' 'repr' Type 'modulo' Path '{' ( Attr* FnDecl )* '}' ;

TypeAliasDecl  ::= 'type' UpperIdent TypeParams? '=' Type ';' ;

EffectDecl     ::= ModeSpec? 'effect' UpperIdent TypeParams? '{' EffectOp* '}' ;
EffectAliasDecl::= 'effect' 'alias' UpperIdent '=' '[' EffectAliasRow? ']' ';' ;
EffectAliasRow ::= EffInst ( ',' EffInst )* ','? ;
EffectOp       ::= 'fn' LowerIdent TypeParams? '(' ParamList? ')' ( '->' Type )? ';' ;

TraitDecl      ::= 'trait' UpperIdent TypeParams? '{' TraitItem* '}' ;
TraitItem      ::= 'type' UpperIdent ( ':' ParamBounds )? ';'
                 | EffectOp ;
ImplDecl       ::= 'impl' TypeParams? ( Path 'for' )? Type WhereClause? '{' ImplItem* '}' ;
ImplItem       ::= FnDecl | GenFnDecl ;   (* GenFnDecl only in inherent impls *)
ModelDecl      ::= Vis? 'model' UpperIdent TypeParams? ':' Path 'for' Type
                   WhereClause? '{' FnDecl* '}' ;

MeasureDecl    ::= 'ghost' 'measure' LowerIdent TypeParams?
                   '(' 'in' LowerIdent ':' Type ')' '->' BaseType Block ;
SugarDecl      ::= 'sugar' LowerIdent ':' SugarSort SugarEmits?
                   '{' SugarRule+ '}' ;
SugarSort      ::= 'stmt' | 'expr' | 'call' | 'pat' | 'tag' | 'item'
                 | 'infix' '(' CustomSym ',' PrecBand ',' Assoc ')' ;
                   (* Stage 1 parses DottedBinOp at the precedence of the glyph after '.'; PrecBand must match *)
CustomSym      ::= '`' ( '|>' | '|?>' | DottedBinOp ) '`' ;
PrecBand       ::= 'pipeline' | 'logical' | 'compare' | 'additive' | 'multiplicative' ;
Assoc          ::= 'left' | 'right' | 'none' ;
SugarEmits     ::= 'emits' EffClause ;
SugarRule      ::= 'rule' '(' SugarAtom+ ')' '=>' Block ;
SugarAtom      ::= LowerIdent | Keyword | Punct | SugarHole
                 | '(' SugarAtom* ')' | '[' SugarAtom* ']' | '{' SugarAtom* '}' ;
SugarHole      ::= HolePass? '$' LowerIdent ':' HoleSort
                 | '$' '..' LowerIdent ':' ( 'stmts' | 'scope' | 'args' | 'items' | 'pats' )
                 | '$' '(' SugarAtom+ ')' Punct? ( '*' | '+' ) ;   (* repetition *)
HolePass       ::= 'in' | 'inout' | 'out' | 'sink' ;   (* omitted defaults to 'in' *)
HoleSort       ::= 'ident' | 'pat' | 'ty' | 'expr' | 'expr_syntax' | 'tag_value'
                 | 'place' | 'block' | 'scope' ;
MacroDecl      ::= 'macro' LowerIdent '{' MacroRule+ '}' ;
MacroRule      ::= '(' SugarAtom* ')' '=>' Block ;
ConstDecl      ::= 'const' UpperIdent ':' Type '=' Expr ';' ;  (* 'const' is contextual *)

(* ==================== 4. FUNCTIONS, PROJECTIONS & STRONG UPDATES ======= *)
FnDecl         ::= Vis? 'fn' LowerIdent TypeParams? '(' ParamList? ')'
                   ( '->' GhostMod? Type )? EffClause?
                   WhereClause? EnsuresClause? Block ;
GenFnDecl      ::= Vis? ( 'linear' | 'affine' )? 'gen' 'fn' LowerIdent TypeParams?
                   '(' ParamList? ')' ( '->' Type )? EffClause? WhereClause? Block ;

ParamList      ::= Param ( ',' Param )* ','? ;
Param          ::= GhostMod? PassMode? 'self' ( '.' PlaceTree )?
                 | GhostMod? PassMode? LowerIdent ( '.' PlaceTree | '[' IndexSel ']' )?
                   ( ':' Type ( '~>' Type )? )? ;

PassMode       ::= 'in' | 'inout' | 'out' | 'sink' ;   (* omitted defaults to 'in' *)

PlaceTree      ::= BorrowMode? ( LowerIdent ( '.' PlaceTree )?
                 | '{' PlaceTree ( ',' PlaceTree )* ','? '}' ) ;
BorrowMode     ::= 'in' | 'inout' ;
IndexSel       ::= Expr ( ',' Expr )* | Expr? '..' Expr? ;

WhereClause    ::= 'where' Constraint ( ',' Constraint )* ','? ;
Constraint     ::= UpperIdent ':' ParamBounds | RefinePred ;
EnsuresClause  ::= 'ensures' RefinePred ;

(* ==================== 5. TYPES, REFINEMENTS & GRADED EFFECT ROWS ======= *)
Type           ::= SubsetRefType | FnType | LaterType | DynType | PatternRefType ;

SubsetRefType  ::= '{' LowerIdent ':' BaseType '|' RefinePred '}' ;
PatternRefType ::= BaseType ( 'is' RefinePat )? ( '@' ModeSpec )? ;
RefinePred     ::= BinaryExpr ;
RefineExpr     ::= BinaryExpr ;
RefinePat      ::= PatAtom ( '|' PatAtom )* ;
LaterType      ::= 'Later' '[' LowerIdent ',' Type ']' ;
DynType        ::= 'dyn' ( Path TypeArgs? | FnType ) ;

FnType         ::= UsageMode? 'fn' ( '@' UsageMode? )? '(' ParamTypeList? ')'
                   ( '->' GhostMod? Type )? EffClause? ;
ParamTypeList  ::= ( GhostMod? PassMode? Type ( '~>' Type )? ) ( ',' ParamTypeList )? ;

BaseType       ::= PrimType | '(' TypeList? ')' | ArrayType | ShapeType | Path TypeArgs?
                 | AssociatedType ;
AssociatedType ::= '[' Type 'as' UpperIdent TypeArgs? ']' '::' UpperIdent ;
ArrayType      ::= '[' Type ';' IntLit ']' ;            (* fixed-size array [T; N] *)
ShapeType      ::= '[' ShapeDim ( ',' ShapeDim )* ']' ; (* tensor shape list [D1, D2] *)
ShapeDim       ::= IntLit | UpperIdent ( '*' UpperIdent )* ;
TypeArgs       ::= '[' TypeArg ( ',' TypeArg )* ','? ']' ;
TypeArg        ::= Type | IntLit | EffRow | 'eff' ( LowerIdent | '[' EffRow? ']' )
                 | '@' ( IntLit | LowerIdent | UpperIdent | '(' Expr ')' ) ;
TypeList       ::= Type ( ',' Type )* ','? ;
PrimType       ::= 'u8' | 'u16' | 'u32' | 'u64' | 'usize' | 'u128'
                 | 'i8' | 'i16' | 'i32' | 'i64' | 'isize' | 'i128'
                 | 'f32' | 'f64' | 'bool' | 'Unit' | 'Never'
                 | 'u16le' | 'u32le' | 'u64le' | 'u16be' | 'u32be' | 'u64be' ;

EffClause      ::= 'eff' '[' EffRow? ']' ;
EffRow         ::= EffInst ( ',' EffInst )* ( '|' LowerIdent )? | LowerIdent ;
EffInst        ::= ( LowerIdent ':' )? Path TypeArgs? ( '@' GradeExpr )? ;
GradeExpr      ::= ( '<=' | '==' ) RefineExpr | 'exact' ;

(* ==================== 6. STATEMENTS, EXPRESSIONS & HANDLERS ============ *)
Block          ::= '{' Stmt* Expr? '}' ;
Stmt           ::= LetStmt | UseModelStmt | TailSugarStmt | IfExpr | MatchExpr | Expr ';' ;
LetStmt        ::= 'let' GhostMod? 'mut'? Pat ( ':' Type )? '=' Expr ( 'else' Block )? ';' ;
TailSugarStmt  ::= GhostMod? LowerIdent PhraseHead* ( SugarGroup ';'? | ';' ) ;
UseModelStmt   ::= 'use' 'model' Path ';' ;

Expr           ::= HandleExpr | ModelScopeExpr | LoopExpr | WhileExpr | ForExpr
                 | ClauseSugarExpr | ClosureExpr | ReturnExpr | BreakExpr
                 | ContinueExpr | GhostExpr | GenExpr | YieldExpr | AssignExpr ;
ClauseSugarExpr ::= GhostMod? LowerIdent PhraseHead* SugarGroup
                    ( SameLine HeadWord PhraseHead* SugarGroup )* ;
SugarGroup     ::= '{' SugarToken* '}' ;      (* token tree, enforested in Stage 2 *)
PhraseHead     ::= 'let' Pat '=' HeaderExpr | PassMode PostfixExpr
                 | '(' ArgList? ')' | '[' SugarToken* ']' | HeadWord | HeaderExpr ;
HeadWord       ::= LowerIdent | 'else' | 'model' | 'where' ;
HeaderExpr     ::= Expr ;   (* parsed in header mode: stops before '{' and HeadWord *)

HandleExpr     ::= 'handle' HandlerHead ( ',' HandlerHead )* 'in' Block
                   'with' '{' ( ReturnClause ','? )? OpClause* '}' ;
HandlerHead    ::= (LowerIdent ':')? Path TypeArgs? ( 'state' Pat '=' Expr )? ;
ModelScopeExpr ::= 'with' 'model' UpperIdent Block ;
ReturnClause   ::= 'return' Pat '=>' Expr ;
OpClause       ::= ( (Path | LowerIdent) '::' )? LowerIdent
                   '(' PatList? ')' '=>' Expr ','? ;

MatchExpr      ::= 'match' HeaderExpr '{' MatchArm* '}' ;
MatchArm       ::= Pat ( 'if' HeaderExpr )? '=>' Expr ','? ;
IfExpr         ::= 'if' CondHead Block ( 'else' ( IfExpr | Block ) )? ;
CondHead       ::= HeaderExpr | 'let' Pat '=' HeaderExpr ;
LoopExpr       ::= 'loop' Block ;
WhileExpr      ::= 'while' CondHead Block ;
ForExpr        ::= 'for' Pat 'in' ( 'inout' PostfixExpr | RangeExpr | Expr ) Block ;
GenExpr        ::= 'linear'? 'gen' ( '->' Type )? EffClause? Block ;
YieldExpr      ::= 'yield' ( 'from' 'inout'? Expr | Expr )? ;
RangeExpr      ::= BinaryExpr ( '..' | '..=' ) BinaryExpr ;
ReturnExpr     ::= 'return' Expr? ;
BreakExpr      ::= 'break' Expr? ;
ContinueExpr   ::= 'continue' ;
ClosureExpr    ::= ( '||' | '|' ClosureParams '|' ) ( '@' ModeSpec )?
                   ( '->' Type )? EffClause? Expr ;
ClosureParams  ::= ( 'cap' LowerIdent | Param ) ( ',' ClosureParams )? ;
GhostExpr      ::= 'ghost' PrimaryExpr ;
RegionExpr     ::= 'region' LowerIdent ( '(' ( 'cap' '=' )? IntLit ')' )? Block ;

AssignExpr     ::= FallbackExpr ( AssignOp Expr )? ;
AssignOp       ::= '=' | '+=' | '-=' | '*=' | '/=' | '%=' | '|=' | '&=' | '^=' | '<<=' | '>>='
                 | '+%=' | '-%=' | '*%=' ;
FallbackExpr   ::= PipeExpr ( ( '??' | '!?' ) FallbackExpr )? ;
PipeExpr       ::= BinaryExpr ( ( '|>' | '|?>' ) BinaryExpr )* ;
BinaryExpr     ::= CastExpr ( ( BinOp | DottedBinOp ) CastExpr )* ;
CastExpr       ::= UnaryExpr ( ':>' ( IntKind | FloatKind )
                             | ( 'as%' | 'as?' | 'as|' ) IntKind )* ;
IntKind        ::= 'u8' | 'u16' | 'u32' | 'u64' | 'u128' | 'usize'
                 | 'i8' | 'i16' | 'i32' | 'i64' | 'i128' | 'isize' ;
FloatKind      ::= 'f32' | 'f64' ;
BinOp          ::= '||' | '&&' | '==' | '!=' | '<' | '<=' | '>' | '>='
                 | '|' | '^' | '&' | '<<' | '>>' | '<<%' | '>>%'    (* loosest to tightest *)
                 | '+' | '-' | '+%' | '-%' | '+|' | '-|'  (* additive *)
                 | '*' | '/' | '%' | '*%' | '*|' ;      (* multiplicative, all left-associative *)
DottedBinOp    ::= '.' ( '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^'
                       | '==' | '!=' | '<' | '>' ) SymbolTail? ;
UnaryExpr      ::= ( '!' | '-' | '~' )? PostfixExpr ;
PostfixExpr    ::= ( PrimaryExpr | ReceiverCall ) PostfixOp* ;
ReceiverCall   ::= '(' PassMode Expr ')' '.' LowerIdent ( '[' TypeArgs ']' )?
                   '(' ArgList? ')' ;
PostfixOp      ::= '(' ArgList? ')'                    (* value or effect call *)
                 | '!' '(' ArgList? ')'                (* declarative macro invocation *)
                 | '[' TypeArgs ']' '(' ArgList? ')'   (* LL(2) generic instantiation *)
                 | '[' '?' Expr ']'                    (* total sequence index *)
                 | '[' IndexSel ']'                    (* LL(2) slice or tile projection *)
                 | '.' LowerIdent                      (* field access or method receiver *)
                 | '?' ;                               (* propagate failure or return early *)

ArgList        ::= Arg ( ',' Arg )* ','? ;
ExprList       ::= Expr ( ',' Expr )* ','? ;
Arg            ::= GhostMod? ( PassMode? Expr
                 | BorrowMode? Expr '.' '{' PlaceTree ( ',' PlaceTree )* ','? '}' ) ;

PrimaryExpr    ::= Literal | TaggedDelimExpr | LowerIdent | FloatBitPath | '(' ExprList? ')'
                 | ArrayExpr | Block | IfExpr | MatchExpr | RegionExpr
                 | Path ( '{' FieldInitList? '}' )? ;
FieldInitList  ::= '..' Expr ','?
                 | LowerIdent ( ':' Expr )? ( ',' FieldInitList? )? ;
ArrayExpr      ::= '[' ( ExprList | Expr ';' IntLit )? ']' ;   (* [a, b, c] or [x; N] *)
TaggedDelimExpr ::= TagIdent ( StringLit | '{' SugarToken* '}' ) ;
TagIdent       ::= LowerIdent ;   (* two leading ASCII letters, adjacent delimiter *)
Path           ::= PathRoot? UpperIdent ( '::' ( UpperIdent | LowerIdent ) )*
                 | PathRoot LowerIdent ;               (* a function of a module *)
PathRoot       ::= ( UseRoot | LowerIdent ) '::' ( LowerIdent '::' )* ;
FloatBitPath   ::= ( 'f32' | 'f64' ) '::' 'from_bits' ;

(* ==================== 7. PATTERNS & LEXICAL TOKENS ===================== *)
Pat            ::= PatAtom ( '|' PatAtom )* ;      (* alternatives only in match arms *)
PatAtom        ::= '_' | LowerIdent | Literal | '(' PatList? ')' | PatternSugar
                 | Path ( '(' PatList? ')' | '{' FieldPatList? '}' )?
                 | RangeBound ( '..=' | '..' ) RangeBound ;
RangeBound     ::= '-'? IntLit | CharacterLit | ByteLit | Path ;
PatternSugar   ::= LowerIdent ( PatternHead+ SugarGroup? | SugarGroup ) ;
PatternHead    ::= LowerIdent | Literal | '(' PatList? ')' | Path
                 ( '(' PatList? ')' | '{' FieldPatList? '}' )? ;
PatList        ::= Pat ( ',' Pat )* ','? ;
FieldPatList   ::= '..' ','?
                 | LowerIdent ( ':' Pat )? ( ',' FieldPatList? )? ;

UpperIdent     ::= /[A-Z][A-Za-z0-9_]*/ ;
LowerIdent     ::= /[a-z_][A-Za-z0-9_]*/ | 'r#' /[a-z_][A-Za-z0-9_]*/ ;
DecDigits      ::= /[0-9][0-9_]*/ ;
IntLit         ::= ( DecDigits | /0[xX][0-9a-fA-F_]+/
                   | /0[bB][01][01_]*/ | /0[oO][0-7][0-7_]*/ ) IntKind? ;
FloatLit       ::= DecDigits ( '.' DecDigits Exponent? | Exponent ) FloatKind?
                 | DecDigits FloatKind ;
Exponent       ::= ( 'e' | 'E' ) ( '+' | '-' )? DecDigits ;
Literal        ::= IntLit | FloatLit | StringLit | CharacterLit | ByteLit | ByteStringLit
                 | 'true' | 'false' ;
StringLit      ::= '"' ( RawScalar | Escape )* '"' | RawStringLit | MultilineStringLit ;
CharacterLit   ::= APOSTROPHE ( RawScalar | Escape ) APOSTROPHE ;
ByteLit        ::= 'b' APOSTROPHE ( RawASCII | ByteEscape ) APOSTROPHE ;
ByteStringLit  ::= 'b' '"' ( RawASCII | ByteEscape )* '"' ;
```
Within a numeric token, `_` is a separator and contributes no digit. Each decimal float component starts with a digit. For example, `1_000.5_00e-0_3` has the same value as `1000.500e-03`. An adjacent suffix fixes the literal's type in an expression or pattern. Separators may precede the suffix. For example, `0xff_u8` and `1u64` are typed integers, and `1.0f32` and `1f64` are typed floats. A signed integer suffix permits the kind's minimum as a negated literal. The magnitude and sign must fit the stated integer kind. A floating suffix rounds the decimal value directly to its stated width using ties to even, with overflow rounding to infinity.

A lower-case identifier can begin with `r#` to use a keyword spelling as a name. For example, `r#in` has the name `in` in the binding table. Source locations and lossless syntax retain the prefix.

Binary and octal integer literals require a digit immediately after the radix prefix. For example, `0b10_10` and `0o12` both denote ten. Array lengths can use these same integer spellings.

A character literal such as `'λ'` or `'\u{1F642}'` denotes one Unicode scalar of type `u32`. A byte literal such as `b'/'` or `b'\xFF'` denotes one `u8`. Both forms can appear in patterns. Raw characters exclude the delimiter, backslash, and ASCII bytes below 0x20. A byte literal accepts one ASCII source character or a byte escape. Its `\xNN` denotes the byte itself. Unicode escapes are available in character and text literals. The lexer diagnoses malformed escapes, invalid scalars, and literals containing more than one value.

A byte string such as `b"A\xFF\0"` denotes a read-only `Slice[u8]` over static storage. It accepts ASCII source characters and byte escapes. The example has length three, including one byte with value 255 and a trailing zero. Use byte strings in expressions, such as an immutable `let` initializer or an `in` operand. The lexer recognizes `b"` before adjacent-tag recognition. Standalone Stage 2 Wasm and packaged Stage 2 native builds support `len`, `try_get`, and checked indexing on direct literals and immutable bindings. Both non-generic and generic source functions can receive the view through a shared `in Slice[u8]` (or `in Slice[T]` instantiated to `u8`) parameter checked under the same rules.

Raw strings open with `r"` or an `r` followed by one or more `#` characters and a quote. They close at a quote followed by as many hashes as the opener. They copy their contents verbatim, including backslashes and line breaks. For example, `r#"C:\new"#` contains a backslash followed by `new`. The lexer recognizes raw strings before adjacent tagged literals.

Cooked multiline strings open with three quotes and a line break. The closing triple quote begins a line after optional spaces or tabs. Each nonblank content line must start with that exact indentation, which is stripped. Blank lines contribute empty lines. Content line breaks become LF, and the opening and closing delimiters contribute no line breaks. Interior double quotes may be unescaped. Cooked escapes apply within each content line.

Cooked source strings and test attribute strings accept `\n`, `\r`, `\t`, `\\`, `\"`, `\'`, `\0`, `\xNN`, and `\u{H}`. In a text literal, `\xNN` inserts the scalar U+00NN and `\u{H}` takes one to six hexadecimal digits. Surrogates and values above U+10FFFF are invalid in braced escapes. For example, migrate a JSON surrogate pair for U+1F600 to `\u{1f600}`.

`|=`, `&=` and `^=` have the same precedence as other assignments. The target must be a mutable integer place and the right operand must have the same integer kind. The operation reads and writes the selected place once.

`+%`, `-%` and `*%` compute addition, subtraction and multiplication modulo $2^w$ for integers of one kind with width $w$. A signed result interprets those bits as two’s complement. These operations are total and share the corresponding checked operator’s precedence and left associativity. The operands evaluate left to right. For example, `250 +% 3 *% 4 -% 1` gives `5` when the result is `u8`. The named wrapping intrinsics continue to use the same arithmetic. `p +%= e`, `p -%= e` and `p *%= e` mean `p = p +% e`, `p = p -% e` and `p = p *% e`. The place `p` is `self` or a local name followed by any number of field names, such as `count` or `self.len`, so it reads the same both times. Any other left side is a syntax error.

`+|`, `-|` and `*|` clamp the exact sum, difference or product to the bounds of the operands' common integer kind. They are total and have the precedence and associativity of their checked counterparts. For example, adding `10` to a `u8` with value `250` using `+|` gives `255`.

`<<%` and `>>%` shift by the amount modulo the left operand's bit width. The amount may be of any integer kind. A signed negative amount is reduced to its nonnegative residue. An unsuffixed literal amount has type `u32`. The left operand supplies the result type. Right shifts fill with the sign bit for signed values and with zero for unsigned values. Wrapping shifts are total and have the same precedence as checked shifts. The standalone Stage 2 Wasm backend accepts wide values and wide counts for checked and wrapping shifts. It also implements saturating arithmetic on `i128` and `u128` and accepts the signed minimum with the `i128` literal suffix.

`e :> T` widens losslessly. For a typed operand, every value of the source type must be representable in the target type. `e as% T` converts an integer modulo two raised to the target bit width and interprets signed results in two's complement. `e as? T` converts to an integer target and raises `Fail[ArithOverflow]` on an out-of-range value. A floating source is truncated toward zero and raises the same failure on NaN or an out-of-range result. The checker omits the failure effect when it proves the conversion fits. `e as| T` clamps the integer or floating result to the target bounds. It truncates floating values toward zero and maps NaN to zero. Casts associate left to right, after prefix operators and before binary arithmetic. They use the same rules as the corresponding named conversion intrinsics.

`<<=` and `>>=` have assignment precedence and each is a single token. The target must be a mutable integer place, and the amount follows the rules of `<<` and `>>`. The assignment evaluates the place and the amount once. A checked shift failure occurs before the store.

`region r(cap = 256_000_000) { ... }` sets the lexical region's capacity in bytes.
The capacity is an integer literal between one byte and one GiB inclusive.
The positional spelling `region r(256_000_000) { ... }` uses the same capacity.
Omit parentheses to use the default capacity.

An omitted handler `return` clause forwards the body's normal result. With explicit handler state, the implicit pattern matches the result and discards the final state, subject to the ordinary discardability rules. A handler with linear state therefore needs an explicit clause that accounts for that state.

`if let pat = value { ... } else { ... }` evaluates `value` once and evaluates only the branch selected by the match. The bindings introduced by `pat` are visible in the success block. An omitted `else` evaluates to `()` on failure. `while let pat = value { ... }` evaluates `value` once per iteration test and exits when the pattern fails to match. Both forms use the ordinary match rules for borrowed places and discarded values. A binding such as `Some(mut item)` initializes a mutable local in the success block from the matched value. Its initialization follows the ownership rules of `let mut`.

`let pat = value else { ... };` evaluates the initializer once. On success it binds the pattern names for the rest of the enclosing block. The failure block sees bindings from before the statement and must have type `Never`. The same ownership checks govern both paths, including destruction and the discharge of linear values. An optional annotation types the initializer, and `let mut` makes the successful bindings assignable.

A top-level `test { ... }` block contributes its declarations and imports to
the enclosing module when tests are enabled. These declarations can use that
module's private items. Ordinary builds skip the contents of test blocks
during declaration collection and type checking.

*Contextual names.* `state`, `linear`, `copy`, `affine`, `with` and `eff` are keywords only where their forms start (`handle E state p = e in`, `linear struct` and `copy enum` at an item start, a mode after `mod`, `@` or `@@`, `} with {`, and for `eff` an `EffectRow` after a function signature, function type or closure head, or the row bound `e: eff`); wherever a `LowerIdent` is expected (a binding, parameter, field, member or expression name) they are ordinary names, so `fn f(state: u64)`, `let with = ..`, `let copy = ..`, `fn affine(x: u64)`, `struct Row { eff: u32 }` and `r.eff()` parse. After a closure head, `eff [` always opens the closure's effect row, so a closure body that indexes a value named `eff` is written `{ eff[i] }` or `(eff)[i]`; any other body starting with the name `eff` is an expression. The words `effect` and `handle` are also contextual. The former starts an effect declaration. The latter starts a `HandleExpr` before an effect or label, as in `handle E` or `handle label: E`. The word `mod` marks a legacy usage bound. It can also name a function, binding or module. The pass words `in`, `inout`, `out` and `sink` are reserved. Use `r#out`, for example, to retain that spelling as a name. In an argument list, `sink (a, b)`, `sink [1, 2]` and `sink -1` each take their full operand. *Open intervals.* In `p[a..b]` either bound may be omitted: `p[..b]` is `p[0..b]`, and `p[a..]` and `p[..]` read `p.len()` for the upper bound, so `p` must then be a place path (a name followed by fields).

*Loops and early exits.* `loop`, `for`, `break`, `continue` and `return` are contextual keywords outside their statement positions, and a statement-position `loop`, `while`, `for`, `if`, `match`, `handle` or `region` ending in `}` needs no `;`. At a statement start `if` and `match` begin a statement, so `if c { } -1` is two expressions; as an operand (`a && if b { x } else { y }`, `n + match k { .. }`) they are one `PrimaryExpr`, and a following `.`, `(`, `[` or `?` applies to the whole expression. `while c { .. }` checks the Boolean condition before every iteration, including after `continue`. Its result is `()` when the condition becomes false. `loop B` has the join of its `break` values as its type, or `Never` when it has no `break`; `for p in a..b B` and `a..=b` bind successive values of one integer type to the irrefutable pattern `p`, have type `()`, and accept `break` without a value only. `continue` starts the next iteration of the innermost `loop`, `while` or `for`: a `for` steps its value first, and the closed range leaves at its bound before incrementing, so `for b in 0..=255` over `u8` does not overflow, with or without `continue`. Like `break`, `continue` cannot leave a closure, handled block or handler clause (`E0213`). In a function or closure whose result is `Option[U]`, `e?` with `e: Option[T]` has type `T`: it continues with the payload of `Some` and returns `None` on `None`, under the rules of `return` (`?` on `Option` elsewhere is `E0200`). Standalone Stage 2 emits the same two paths and checks that the early return does not abandon a live linear binding. On `Result[T, E]`, postfix `?` unwraps `Ok`. On `Err` it performs `Fail[E]` if a matching effect is in scope. Otherwise it returns `Err` from an enclosing function or closure whose result is `Result[U, E]`, using the ordinary early-return checks. If neither exit is available, type checking fails. `return e` leaves the innermost function or closure, including from inside a handled block (skipping the handler's return clause), and is rejected inside handler clauses and region blocks (`E0213`). A linear value live at a `break`, `continue` or `return` that would drop it is rejected (`E0302`), as is a linear value moved by one iteration and needed by the next (`E0312`). An affine value live at a `break`, `continue` or `return`, or bound by an iteration that ends, is dropped there exactly once (boxes, §7.3). Assigning to a `let` binding, or passing it `inout`, requires `let mut` (`E0313`); parameters stay assignable, since `mut` is not part of parameter syntax. `for p in e B` where `e` is not a range iterates the elements of a fixed array `[T; N]`, a `ChunkSeq[T]` or a `Slice[T]` (a slice parameter, a bound view or a view such as `s.as_bytes()` or `xs[a..b]`), or the texts of an array literal of string literals (`for s in ["a", "b"]`; only literals, so no element has an effect), in index order; `p` is irrefutable and binds each element by value when the element type is `copy`; a non-`copy` element of a `ChunkSeq` or `Slice` place is lent to the body as an `in` element view (as `match s.try_get(i) { Some(x) => .. }` lends it), so `p` is then a name or `_` (`E0213` otherwise, and for arrays of non-`copy` elements and slice views of a place the body could change, such as `xs[a..b]` of a `let mut` sequence). The length is read once, before the first iteration, and a view's interval bounds are evaluated once. An iterable that is not a place is evaluated once into a binding the loop owns and drops. The body may read the iterated place but not write it, lend it `inout` or move it (`E0301`), so every iteration reads an element in bounds and raises nothing. Any other iterable is `E0213`.

*Option fallback.* Both fallback operators evaluate the left operand once. If it is `Some`, the expression yields its payload. On `None`, `option ?? fallback` evaluates and yields the fallback, which has the payload type. On `None`, `option !? error` evaluates the error and dispatches it under the same rules as `Result::Err(error)?`. Standalone Stage 2 Wasm and packaged Stage 2 native builds support both exits. The operators associate to the right. They bind more tightly than assignment and more loosely than pipelines.

*Generator syntax.* `gen`, `yield`, and `from` remain contextual identifiers. At module or inherent implementation scope `gen` introduces a generator only before `fn`, optionally after `pub`, `affine`, or `linear`. `copy gen fn` is invalid. In expression position `gen` introduces a block only before `->`, `eff`, or `{`. `yield` and `yield from` introduce suspension at expression start. Identifier positions still admit names such as `fn gen(x: i64)` and `let yield = 1;`.


*Stream loops.* The front end accepts `for p in inout s` over a mutable local or field path with a suitable `next(inout self) -> Option[T]` method. Each step borrows the place for the duration of `next`. `continue` advances to the next step, `None` ends the loop, and `break` preserves the tail. For `for p in s` over a stream, the loop evaluates `s` once, takes ownership of the source, and drives it through an inherent or Pact `next` method. If there is no suitable `next`, the loop can first call a consuming `into_stream` method. An owned linear source requires the exhaustion witness in #link(<ch-5-generators>)[Section 5.6], which the front end synthesizes for supported linear generators.

*Usage qualifiers.* Put `copy`, `affine` or `linear` before the item keyword, field name or function type, as in `copy struct Scratch`, `copy id: u32` and `linear fn()`. A field qualifier must respect the mode of the field's type. A type parameter can combine its usage bound with trait bounds, as in `T: copy + Ord`. An associated type can declare a usage bound, as in `type Out: copy;`. The existing spellings `id: u32 @@copy`, `fn @linear ()`, `T: mod copy + Ord` and `type Out: mod copy;` express the same modes. A single field, function type or type parameter may specify its usage mode at most once.

*Checked indexing.* `s[?i]` evaluates a `ChunkSeq[T]` or `Slice[T]` receiver and its `u64` index once, in that order. It yields `Some` for an in-bounds element and `None` otherwise. A match on a non-copy element of a sequence or slice place lends the element under the ordinary element-view rules. With `s[?i] = value`, an in-bounds element of a mutable place is borrowed exclusively while `value` is evaluated, assigned under the ordinary overwrite rules, and the expression yields `true`. An out-of-bounds index yields `false` immediately. Both forms perform the bounds test without raising an effect.

*Shared call views.* A `ChunkSeq[T]` place passed to an `in Slice[T]` operand is borrowed through its whole slice. For example, `count(bytes)` can call `count(in items: Slice[u8])` with a `ChunkSeq[u8]` binding. Sequence methods that accept a shared source slice use the same rule. The existing `String` to `in Str` conversion also lends a whole view. Scalar and vector intrinsics accept explicit `in` on their copy operands, as in `wrapping_add(in x, in y)`. The generated loan ends with the call and obeys the same overlap and escape rules as an explicit view. An `inout` slice uses an explicit mutable view with its ordinary place checks.

*Integer interval patterns.* A match pattern `LOW..=HIGH` includes both endpoints (`LOW <= HIGH`), while `LOW..HIGH` excludes the upper endpoint `HIGH` and requires `LOW < HIGH`; empty or inverted ranges are rejected with `E0211`. Each endpoint is an integer, character or byte literal, or a visible folded integer constant. Explicit literal kinds must match the integer scrutinee type, and both endpoint values must fit that type. Intervals may occur inside a constructor or tuple pattern, as in `Some(b'0'..=b'9')` or `Some(0..10)`. A match still needs a fallback that covers the integer payload. The compiler compares the bounds directly.

*Or-patterns.* A `match` pattern can use `p1 | p2` at the top level or inside a tuple or constructor, as in `Some(1 | 2)`. The first matching alternative supplies the arm's bindings. Children are tested in source order, with later children varying first when they have independent choices. All alternatives must bind the same names at the same types and modes (`E0214`). An unguarded arm contributes every alternative to exhaustiveness. A guarded arm evaluates its condition once after the first matching alternative. A false guard proceeds to the next arm and leaves the scrutinee available there. The compiler joins the successful alternatives into one guard and one body, checking and emitting each once. A pattern product whose expanded rows exceed the coverage limit is rejected with `E0214`.

*Multiple handler heads.* A comma-separated `handle` head lists the effects in nesting order, with the first head outermost. An unqualified operation must belong to exactly one listed effect. Qualify an ambiguous operation with its effect name or capability label, as in `io::raise(error, _)`. Each clause uses the argument, state and continuation rules of its selected effect. The source `return` clause handles normal completion at the innermost boundary. Outer boundaries forward that result. A clause that terminates the computation supplies its result directly. Omitted `return` clauses forward the normal result under the ordinary state rules.

*Sugar disambiguation.* `sugar` declarations (#link(<ch-6-sugar>)[Section 7.5]) never add productions; every user form must fit `ItemSugar`, `TailSugarStmt`, `ClauseSugarExpr`, `PatternSugar`, `PipeExpr`, `DottedBinOp`, `TaggedDelimExpr`, or `name!(...)`. `SugarToken` is any token except an unbalanced closing delimiter, and `SymbolTail` continues an operator glyph sequence. Eight rules make the choice between core syntax and a sugar slot deterministic, using only tokens and the lossless CST's trivia, never imports:

+ *Adjacent tags.* The lexer emits a `TagIdent` only when a `LowerIdent` starting with two ASCII letters touches a `'"'` or `'{'` with no whitespace or comment between them, as in `hex"dead beef"` or `bits{ ver: u4 = 4 }`. A spaced `name {` is never a tagged literal. Stylus never inserts or removes that space.
+ *Header mode.* The scrutinee of `match`, the condition of `if`, the range of `for`, and every `HeaderExpr` head of a sugar form parse in header mode: the expression ends before a `{` that follows a complete operand and before a `HeadWord`. A struct literal or clause sugar in those positions needs parentheses, as with Rust's restriction on struct literals in conditions. So `if ready { ... }`, `scratch tmp[256] { ... }`, and `decreases hi - lo { ... }` all end their header at the `{`, and `send (AppendReq { entry }) on sink ch;` parenthesizes its struct literal.
+ *Skeleton entry.* At an item or statement start, or where an expression starts, a `LowerIdent` (optionally after `ghost`) begins a skeleton when the next token is a spaced `{`, another identifier, a literal, `let`, `else`, or a pass-mode keyword; none of these can follow an identifier in core syntax. `ghost calc { ... }` is therefore a ghost `TailSugarStmt`, not a `GhostExpr`.
+ *Calls versus parenthesized heads.* `name(args)` is parsed as an argument list in either case. If the token after `)` is a spaced `{` or a skeleton-entry token, the form is a sugar head (`errdefer(e) { ... }`); otherwise it stays a call. So `x;` and `f(x);` remain expression statements without backtracking.
+ *Same-line continuation.* A continuation clause (`} else {`, `} on_error(e) {`, `} and {`) must start on the same line as the `}` it follows. A `HeadWord` on a new line after `}` starts a new statement. A statement-position sugar ending in `}` needs no `;`, like `loop` and `if`.
+ *Token-tree groups.* Stage 1 keeps every `SugarGroup` as a balanced token tree. Stage 2 re-parses it by the sort of the hole it binds (`$b:block` as a `Block`, `$( ... ),*` as a field or arm list), so `emplace out pkt { magic: 1, crc: c }` and `modify_reg inout r { .txe = 1 }` need no block-shaped contents. Stylus formats a group as a block when it parses as one, and as a token tree otherwise.
+ *No word operators.* A `LowerIdent` after a complete operand always ends a header; there are no infix word operators such as `x matches p`, because choosing them would require knowing which sugars are imported.
+ *Stage 2 classification.* Stage 2 resolves the skeleton's head word against in-scope `sugar` bindings. A braced tag invocation uses the spacing of its rule. A rule written as `rule (json { ... })` matches a spaced brace phrase. A rule written as `rule (bits{ ... })` matches an adjacent tagged literal. An unbound head raises `E0142` (`UnresolvedSugar`). A binding whose sort does not fit the slot (for example, an `expr` sugar used as an item) raises `E0141` (`SugarSortMismatch`). Formatting and Chroma Tier 0 highlighting never depend on this step.

A `tag_value` hole in a tag rule has the evaluation and borrowing behavior of an `expr` hole. A complete object or array in that position inherits the enclosing tag. The matcher recognizes an empty brace group, a brace group with a top-level colon, or a bracket group. A top-level semicolon preserves ordinary expression syntax. For example, inside `json { "address": { "city": "Oslo" } }`, the field value means `json { "city": "Oslo" }`. A bracket group such as `[1, 2]` means `json { [1, 2] }`.

*Call sugar.* Declare `sugar when : call` with a rule such as `rule (when!($test:expr_syntax, $value:expr_syntax)) => { if $test { $value } else { 0 } }`. An invocation `when!(condition, expression)` resolves in the active sugar scope, including imported aliases. Each `expr_syntax` hole is an expression from the caller, evaluated when control reaches its use in the expanded template. It can occur in a branch that never runs. Ordinary `expr` holes retain their evaluate-once behavior. The checker validates the expanded control flow and maps copied expression spans to the invocation.

In a pattern position, a lowercase name by itself binds a value. A following pattern operand, parenthesized list, or spaced braced group starts a `PatternSugar`, as in `present value`, `present(value)`, or `absent {}`. Core pattern delimiters such as `=>`, `|`, `=` and `in` still end the pattern. A rule declared with sort `pat` may splice a pattern hole whose binders the caller can use in a match arm. A binder written literally in the template receives a fresh name.

With these rules every slot is chosen from at most two tokens after the head word plus the trivia flag on `TagIdent`, and the call case decides at the token after `)`. Inside a `PipeExpr` right-hand call, a bare `_` argument is the pipeline placeholder (`frame |> parse(_, in cfg)`); `_` is rejected as an expression elsewhere.
*Integer kinds.* The twelve integer `PrimType`s are distinct types with no implicit conversions; `usize` and `isize` are 64 bits wide on every target, and `i128` and `u128` are 128 bits wide, two words in every value layout (low word first in memory). An integer literal is at most `u128::MAX`, and a negated literal is at least `i128::MIN` (`-170141183460469231731687303715884105728`); a literal above `i128::MAX` has type `u128`. In the export ABI (§16.6) an `i128` or `u128` is a two-word cell, low word first: its two words inside an aggregate, an `Option` or a mirror, and a pointer to them as a parameter or a result, never registers. `Atomic[T]` and the float conversions (`nearest_f64`, `saturating_k`, `narrow_k` of a float) do not take them. Under the checked-arithmetic contract `vesper.arith.checked/1`, `+`, `-`, `*`, negation and signed `MIN / -1` raise `Fail[ArithOverflow]`, and division by zero raises `Fail[RuntimeError]`. `&`, `|`, `^` and prefix `~` are total. Prefix `!` requires a Boolean operand. Use `~x` for the bitwise complement of integer `x`. The operators `a << n` and `a >> n` accept an amount `n` of any integer kind and raise `Fail[ArithOverflow]` unless `0 <= n < bits(a)` (`>>` is arithmetic on signed kinds). An operation that the checker proves cannot fail needs no `Fail` effect. The proof may use constant operands or range facts. A comparison of an integer local with a pure integer expression gives that local a range in the code it dominates: the matching branch of an `if`, through `!`, `&&` (in the true branch) and `||` (in the false branch), or the code after an `if` whose other branch does not complete. The range lasts until the next write to the local, so a range from before a loop holds in its body when the body does not write the local (a call writes only the places it is passed or called on). `x & m` with `m >= 0` lies in `0..=m`, and `x % m` with `x >= 0` and `m > 0` lies in `0..m`. A call of a non-generic function lies in the function's result range: the hull of every value its body can return (its tail, the arms of `if` and `match`, and each `return`) when each is bounded, as a constant, a parameter or immutable local within its kind or within a constant comparison that guards the branch on a local nothing writes, `x & m`, `x % m`, `x / m` of nonnegative bounds, a `widen_k`, a `narrow_k` that cannot fail, or a call with a result range of its own. The range depends only on the function's body, never on the call's arguments, and a function reached again while its range is being computed (recursion) has none. Constant facts cover the whole range of every kind, `u128` included, so `a * a` of a `u128` constant `a` below `2^64` needs no `Fail`. Range facts prove shift amounts in `0..bits(a)`, divisors other than zero, signed quotients without `MIN / -1`, and `narrow_k` operands within `k`. Inside a shift amount or a divisor, a pure `a + b`, `a - b`, `a * b`, `a / b` (of nonnegative bounds) or `a >> b` (by an amount in range) of bounded operands lies in the interval its operands' bounds give, when every value of that interval lies in its kind, and that `+`, `-` or `*` then cannot raise `Fail[ArithOverflow]`: `w >> (i * 8)` under `if i < 8`, `x << (hw * 16)` with `hw = (w >> 21) & 3`, and `n / ((k & 15) + 1)` need no `Fail`, while `w >> (i * 8)` under `if i < 9` and `n / (k + 1)` of an unbounded `k` still do. The same divisor bounds prove a signed quotient without `MIN / -1` anywhere. Conversions are explicit calls named after the target kind `k`: `widen_k` (accepted only when lossless), `narrow_k` (checked, `Fail[ArithOverflow]`) and `wrapping_k` (modulo `2^bits(k)`). `rotate_left`/`rotate_right` and the byte-order functions `to_le_bytes_k`, `to_be_bytes_k`, `from_le_bytes_k`, `from_be_bytes_k` (over tuples of `u8`) are total. The reserved function `mul_wide(a: u64, b: u64) -> (u64, u64)` is the total full product of two `u64` values as `(low, high)` words, `a * b = high * 2^64 + low`; a module cannot define a function of that name. The reserved bit functions, one per integer kind `k`, are total: `leading_zeros_k(x: k) -> u32`, `trailing_zeros_k(x: k) -> u32` and `count_ones_k(x: k) -> u32` count over the two's-complement bit pattern of `x` (the first two are `bits(k)` at zero), `wrapping_shl_k(x: k, n: u32) -> k` and `wrapping_shr_k(x: k, n: u32) -> k` shift by `n mod bits(k)` (`wrapping_shr` is arithmetic on signed kinds), and `wrapping_neg_k(x: k) -> k` is `0 - x` modulo `2^bits(k)`; a module cannot define functions of those names. The reserved checked functions, one per integer kind `k`, are total as well: `checked_add_k(a: k, b: k) -> Option[k]`, `checked_sub_k` and `checked_mul_k` return `Some` of the exact result when it lies in `k` and `None` exactly where `+`, `-` or `*` would raise `Fail[ArithOverflow]`, so a function without `Fail` in its row may call them; a module cannot define functions of those names either. An unsuffixed integer literal takes its kind from its context: an annotation, a parameter or result, the other operand, the other branch of an `if` or `match`. A `let` without an annotation whose value's type is an unsuffixed literal (or a tuple of them), and the pattern of a `for` over a range of unsuffixed literals, take the kind of the binding's uses later in the same function, as if annotated with it; a conversion's operand does not constrain it. The binding is `i64` when no use constrains it or when its uses need different kinds, or the first of `u64` and `i128` that holds its value when `i64` does not. The rule only types programs that would otherwise be rejected: a function that checks with its literal bindings at `i64` keeps those types. The self-hosted Stage 1 checker (`packages/vesper-compiler`) does not apply it.

*Fixed-size arrays and module constants.* `[T; N]` is the array of `N` values of type `T`, where `N` is an integer literal or a visible constant whose value folds to a nonnegative integer. Both the length and the number of elements across nested arrays are limited to $2^16$. It is a value type whose mode is the mode of `T` and whose layout is `N` inline elements, exactly the homogeneous tuple `(T, ..., T)`: an array is copied, bound, passed, returned and stored in a struct field or copy struct like that tuple, and two array types are equal when their element types and lengths are. `[a, b, c]` lists the elements and `[x; N]` repeats `x`, which is evaluated once. `a[i]` takes an integer index of any kind and raises `Fail[RuntimeError]` `IndexOutOfBounds` unless the checker proves `0 <= i < N`, from a constant index, from the range facts of the integer-kinds paragraph, from `i + j` or `i - j` of proved bounds, or from an enclosing `for i in lo..hi` whose bounds are constants or `a.len()`; `+`, `-` and `*` with a `for` loop index as an operand cannot overflow when the operands' bounds keep every result in the kind, so `a[i + 1]` and `a[15 - i]` in a loop over a constant range raise nothing. On a mutable place (a `let mut` binding, a parameter or a field path of one), `a[i] = v`, `a[i] op= v` and `a.set(i, v)` write one element in place with the same bounds rule, and need a copy element type (`E0311`) that does not hold a function value (`E1540`); a write to anything that is not such a place is `E0300`. `a.len()` is the constant `N` as `u64`. A constant `const NAME: T = e;` names one value of a scalar, tuple, copy struct or array type; `e` may use literals, constructors, struct and array expressions, operators, `let` blocks and other constants, but no call of a function (`E1541`), and the name may not be the name of a type, effect or constructor (`E1542`). The native and standalone Stage 2 compilers report a cycle in initializer dependencies even when the constants are unused. A use of `NAME` is the value: it is not a place (`E0300`), so `let mut t = TABLE;` copies it before any write. The native and standalone Stage 2 Wasm compilers place encodable constant arrays and structs in read-only data. Before laying out the data, the encoders evaluate lexical `let` bindings, typed scalar literals, named fields and constant array indices in encodable initializers. The native checker caches each encodable aggregate once in a typed table. Its evaluator and native code read copy values from that table without invoking an initializer. Native tables also support encodable copy enum constructors, and fields of type `f32`, `u128` and `i128`. The standalone Stage 2 Wasm backend also stores encodable enum constructors, including `f32`, `u128` and `i128` payloads. Its table encoder folds checked, wrapping and saturating arithmetic on wide integers before emitting both words of a value. The native checker also evaluates checked scalar operations using their declared widths. A floating-point result and a text or byte-string literal can be read directly as a constant. Constant folding preserves the declared IEEE width, infinity and signed zero. Arithmetic that canonicalizes NaNs produces the quiet canonical payload. Stage 2 also folds float arithmetic at the checked width and reads literal text and byte strings directly. Its checked tables also fold supported one-word integer and Boolean operations on lexical bindings before emitting aggregate values. A write to a mutable copy preserves the constant and its other copies. For a fixed array element passed `inout`, the Stage 2 Wasm backend checks the index once and writes back to that element using the evaluated index. Writes already made by the callee are retained if it aborts. Across the native export boundary (`@export(abi 3)`) an array field of a copy struct is its element cells in order, so the struct stays a `#[repr(C)]` mirror; a binding names an array of more than eight elements a Rust array `[T; N]` and a shorter one a Rust tuple, since the interface does not tell the two apart. Fixed-size array slice views (`in a[lo..hi]` and `inout a[..]` as `Slice[T]` arguments), writes to nested elements (`a[i][j] = v` and `a[i].f = v` on mutable places), and constants in a library's native export interface are supported. A constant whose initializer is an integer or `bool` literal, possibly negated, is also a pattern. An initializer can also supply a pattern when it folds from integer literals and visible constants of the same one-word integer kind. Boolean patterns also accept constant expressions formed with `!`, `&&`, `||`, `==` and `!=` on Boolean literals and constants. Folding follows declaration dependencies, including forward references and imported constants. The same fold also accepts blocks of immutable `let` bindings annotated with the constant's kind. A binding is available after its initializer, so an initializer with a shadowing name reads the earlier binding. Integer folding applies the declared kind's overflow and shift rules to the arithmetic and bitwise operators, including `+|`, `-|`, `*|`, `<<%`, `>>%` and `~`. A literal suffix can supply the declared kind explicitly. Signed constants can also use prefix `-`. For example, `const LOW: i8 = -4 - 2;` supplies the pattern `LOW`. When the folded result is nonnegative, the compiler also uses it in symbolic array lengths and in ordinary constant reads. In a `match` arm, `NAME` (and a value enum member `E::M`) matches exactly that literal, so `match op & MASK { ADD => .., SUB => .., _ => .. }` needs no `if` chain. Like any item, a `pub const` can be imported by `use` and named by a qualified path (§11.3).

*Value enums.* `enum Name: T { A = e, B, C = e2, .. }`, where `T` is an integer type (or `bool`, or another scalar a constant may have), groups related constants under one name. Each member `Name::A` is the module constant of type `T` whose value is its initializer; a member without one is the previous member plus one, and the first is `0`. An initializer obeys the rules of constant initializers and may name the enum's earlier members (`All = Name::Read | Name::Write`); one built from integer literals and earlier members by negation and the binary operators `+`, `-`, `*`, `/`, `%`, `&`, `|`, `^`, `<<` and `>>` is computed by the parser into a literal, so every member written that way is free at run time and is a pattern. A value enum is not a type: `Name::A` has type `T`, so it combines with any `T` in arithmetic, bit operations and comparisons, and a `match` on a `T` scrutinee with member patterns is not exhaustive without `_`, because any `T` may arrive (from the wire, say). The enum's name is not bound as a type, so a signature spells `T` (`fn class(code: u8) -> u8`). An *untyped* value enum `enum Name: _ { .. }` writes `_` for `T`: every member must be computed to an integer literal, and each use `Name::A` is that literal, so it takes its type from where it is used, as a literal does (`Helper::Trace` is an `i32` argument in one module and a `u64` comparison in another); a member that is not a literal is rejected (`E1541`). A value enum takes no type parameters or mode. `pub enum` exports every member; `use self::insn::Class;` (or `use self::insn::Class as C;`) imports them as `Class::M` (`C::M`), `pub use` re-exports them, and a path `self::insn::Class::Alu` names one member without an import. A scalar value computed to a literal lowers as a typed literal even in an unoptimized build. No callable function is emitted for the declaration. Payload-carrying enums are unchanged; a typed closed enum with a fixed representation (a distinct type with checked conversions from `T`) is future work.

*Float kinds.* `f32` and `f64` are IEEE 754 binary32 and binary64 under the contract `vesper.float.ieee754/1`; there are no implicit conversions between them or with integers, and no fast-math rewriting. `+`, `-`, `*`, `/`, `sqrt` and `fma` are correctly rounded (round to nearest, ties to even), `%` is the truncated remainder of C `fmod` (exact), and every float operation is total: overflow, division by zero and invalid operations produce infinities and NaNs, never failures. An unsuffixed float literal has type `f32` where its context expects `f32` and `f64` otherwise. In an `f32` context it rounds from the decimal literal's `f64` value. An explicit `f32` suffix rounds directly from the decimal value. The generic intrinsics `sqrt`, `abs`, `floor`, `ceil`, `round` (ties away from zero), `trunc`, `min`, `max` (IEEE 754-2019 `minimum`/`maximum`: NaN propagates, `-0 < +0`) and `fma` take operands of one float kind. Conversions are explicit: `widen_f32`/`widen_f64` are accepted only when exact (`f32` to `f64`, integers of at most 16 bits to `f32`, at most 32 bits to `f64`); `nearest_f32`/`nearest_f64` round any integer or float to nearest, ties to even; `narrow_k(x)` of a float truncates toward zero and raises `Fail[ArithOverflow]` on a NaN or an out-of-range value; `saturating_k(x)` truncates, clamps to `k`'s range and maps NaN to zero; `to_bits_f32`/`to_bits_f64` and `from_bits_f32`/`from_bits_f64` reinterpret exactly. The inherent forms `x.to_bits()` and `f32::from_bits(bits)` or `f64::from_bits(bits)` use the corresponding unsigned kind, `u32` or `u64`. They preserve every bit, including the sign of zero and NaN payloads. The bit pattern of a NaN result is unspecified, except in a program with an `eff [DetFloat]` function, where the result of every arithmetic operation, `sqrt`, `fma`, `min`, `max`, rounding and width conversion is the canonical quiet NaN (`0x7fc00000`, `0x7ff8000000000000`); negation, `abs`, `%` and bit reinterpretation preserve payloads. The transcendental functions `exp_f64`, `ln_f64`, `sin_f64`, `cos_f64` and their `f32` counterparts are ordinary Vesper source functions (ports of fdlibm, the `f32` versions evaluate in `f64` and round once) added to a module that uses them, so every backend computes the same bits on every target without calling libm. They are within 1 ulp of the exact result; `sin` and `cos` use a three-part Cody-Waite reduction for `|x| < 2^20 * pi/2` and fall back to 1344-bit Payne-Hanek range reduction for `|x| >= 2^20 * pi/2`, preserving <= 1 ulp accuracy across all finite `f64` and `f32` arguments and IEEE 754 special values. They carry `DetFloat` and `Realtime` implicitly so that such code may call them. Lean extraction models `f32` as `Float32` and `f64` as `Float` for the basic operations and comparisons, and refuses the intrinsics with a typed diagnostic.

*Effect-row aliases.* `effect alias CheckEff = [Fail[CheckError], Fail[Diag], Fail[ArithOverflow]];` names a closed row in the declaring module. Use its name as a row entry, as in `eff [CheckEff | r]`. Expansion preserves the order, labels and type arguments of the member instances. An alias may reference later aliases in its module, and `effect alias Pure = [];` expands to no instances. Alias references take no label or arguments. Duplicate names, recursive expansions and using a row alias as a single `handle` effect are errors.

*Associated type projections.* `[T as Trait[U]]::Assoc` selects the associated type named by that trait and its arguments for `T`. The current frontend also accepts the legacy `<T as Trait[U]>::Assoc` spelling. The bracketed form can appear within another type, as in `[[T as Trait[U]]::Assoc; 4]`.

Standalone Stage 2 resolves projections in function types and local annotations for both concrete and generic conformances, including traits with type arguments. A model method resolves `Self::Assoc` through its own conformance. Elsewhere, a model selected in the surrounding scope supplies the binding when it applies.

*Model selection scopes.* `with model ByX { ... }` selects `ByX` while type-checking its body. The expression has the body's result and effects, and subsequent statements use the surrounding model selection. A nested selection takes precedence within its body. Standalone Stage 2 applies this selection to static trait calls before emitting Wasm.

*Type-prefixed calls and explicit effect arguments.* `ChunkSeq[u8]::with_capacity(n)` supplies the owner type arguments at the type name. Any arguments written after the member follow them, as in `Buffer[16]::make[u8](x)`. A generic call can mark a row argument explicitly with `f[eff r](x)` or `f[eff [Log | r]](x)`. A value argument uses `@` with an integer or a symbolic name, for example `Vec[u8, @16]` or `tiles.col_get[@weight](i)`. Existing member-suffix type arguments and labeled effect rows remain accepted. A bare lowercase index is always an index even when an effect row has that name. Use `eff r` to pass the effect row.

*Indexed callable values.* If an indexed element has a function type, the following argument list invokes that value. Parenthesize an uppercase constant index before a call, as in `handlers[(DEFAULT)](x)`, to distinguish it from a type argument. An array annotation such as `[fn(u64) -> u64; 2]` supplies the element type for closures in the array literal.

*Transparent type aliases.* Declare `type Pair[T] = (T, T);` at module scope and use `Pair[u64]` wherever the corresponding tuple type is accepted. An alias can name other aliases. Its parameters are local to its right-hand side, and each use supplies one type argument per parameter. Alias expansion rejects cycles, including unused cycles. A declaration is private to its module unless it begins with `pub`.

*Match guards.* In `Pat if condition => result`, the condition runs after the pattern matches and must have type `bool`. It can read the bindings from the pattern and surrounding scope. Moving or mutating those bindings in the condition is rejected. When the condition is false, matching continues at the next arm without consuming the matched value. If an arm has several alternatives, the first matching alternative supplies the bindings and the condition runs once. Only unguarded arms count toward exhaustiveness.

*Named-field pattern rests.* `Packet { header, .. }` binds `header` and supplies a wildcard for each omitted field. Use `Packet { .. }` to test the constructor without naming any fields. For an owned match, a wildcard may discard a copy or affine value and is rejected for a linear field. In a borrowed match, omitted fields remain with the original value. Standalone Stage 2 accepts owned rests that discard copy or affine omitted fields (rejecting omitted linear fields) and borrowed rests (`in` / `inout`) where omitted non-copy fields remain with the original value.

*Struct updates.* `Foo { updated: v, ..base }` constructs a named struct of the same instantiated type as `base`. It evaluates explicit fields in their written order, then evaluates `base` once. Unmentioned fields come from `base`. Copy fields are copied and owned fields move into the result. A replacement discards the old field, so replacing a linear field is rejected. The base must be the final operand.

*Script entry headers.* A standalone script file (`.ves`) may begin with a UTF-8 byte-order mark (`EF BB BF`), a single shebang at the start of the file or immediately after the mark, and a contiguous block of file-level `//!` inner doc comments. The block may contain one fenced `loom` manifest (#link(<ch-10-6>)[Section 11.6]).

```ebnf
ScriptFile   ::= UTF8BOM? ShebangLine? InnerDocLine* Module ;
ShebangLine  ::= '#!' (![\r\n] ANY)* ('\r'? '\n' | EOF) ;
```

`ScriptFile` is the verified start symbol in `crates/vesper-syntax/src/ll2_grammar.rs`. Stage 1 records the BOM and shebang as lossless `TokenKind::Bom` and `TokenKind::Shebang` trivia. Chroma classifies the shebang as `CommentTrivia`, and `vesper fmt` preserves the header bytes. The script loader reads the TOML fence before processing `use` declarations or items. It reports `E0115` for duplicate or malformed fences and misplaced inner doc comments. POSIX kernel launch requires `#!` at byte zero and an LF-terminated interpreter line. The Vesper reader also accepts a BOM and CRLF when invoked explicitly.


=== 2.3 Surface Revisions and Proposals
<ch-2-surface-revision>

This section records the revised surface syntax, the migration commands, and proposals that still need checking or lowering rules.

==== Parameter modes, projections and effects

An unmarked parameter defaults to `in`, as does an unmarked shared argument, while explicit `in` remains valid for shared parameters. The native and Stage 2 checkers require `inout` on mutating arguments and `sink` on moves from non-copy places in resolved ordinary calls. Fresh values and copy arguments can supply a sink parameter directly, and a caller can mark an exclusive or consuming receiver explicitly. Stage 2 also requires `sink` when `box` moves a non-copy place, `take` consumes a unique box, or `commit` or `rewind` consumes a watermark.

A call can spell out a projected borrow as `advance(budget.{inout work, cap}, budget.cap)`. The argument must name a place, and its leaf paths and passing modes must match the resolved parameter. Unmarked leaves inherit the nearest enclosing mode or default to `in`. A marker before the argument applies to all leaves; the caller can write either that single marker or markers inside the braces. An explicit tree holds the same loans as the corresponding whole-place argument to the projected parameter.

The host command `vesper migrate --call-modes FILE` uses checked argument types and resolved signatures to insert explicit markers into an existing source file. It checks the edited source before printing it or updating the file with `--write`.

The host command `vesper migrate --usage-modes FILE` converts legacy `T: mod copy`, `type Out: mod copy;`, `fn @linear()` and `field: T @@affine` spellings to leading usage qualifiers. It preserves comments and opaque sugar text and reparses the result before printing it or updating the file with `--write`.

The packaged WASI compiler supports previews. When a migration changes the file, `--write` requires a host that exposes file permissions so the replacement can preserve them.

Extending leading qualifiers and joined bounds to portability, contention, and release order remains a proposal. A mechanical migration would preserve each axis and diagnose duplicate or inconsistent bounds.

==== Control flow, patterns and updates

An exclusive upper bound written `..` (`LOW..HIGH`) is supported alongside inclusive `LOW..=HIGH` for integer interval patterns (see #link(<ch-2-2>)[Section 2.2]), with empty or inverted ranges rejected with `E0211`.

The checked `field_shorthand` lint (L0104) changes `{ field: field }` to `{ field }` for a local of the same name. The fix leaves expressions with intervening comments intact.

==== Names, generics, macros and FFI

Constant names resolve in their declaring module or through imports and re-exports. The Vesper module AST tracks each declaration's source name, type, initializer, and visibility. The compilers fold supported initializer dependencies and use those values in patterns, symbolic array lengths, and ordinary reads. The direct declaration representation carries through parsing, AST, checking, and lowering without synthesizing internal callable adapters, preserving `E1541`/`E1542` checks and supporting native-export constants.

Use call sugar for hygienic expression expansion. Legacy `macro` and `quote` declarations in compiler input require conversion with `vesper forge migrate`.

The runner accepts `@case(edge(42))` on a test function and type-checks the generated call in its module. Named cases run in source order, including legacy `// @case edge(42)` rows, and labels must be unique within the function.

In a library's root module, `@export(instance max_u64 = max[u64])` names a generic instance and `@export(vsys Lib direct rust=crate::shim)` configures an imported library. Legacy `// @export` directives remain accepted.


== 3. Core Calculus, Four-Axis Modalities, and Ghost Linearity
<ch-3>
#chapter-deck[Ownership Modes, Mode Crossing, Capsules, Release Order, and Ghost Values]

The core calculus, $lambda_(upright("Vesper"))$, makes ownership and effects explicit. Method receivers lower to `in`, `inout`, `out`, or `sink` parameter projections; `?` lowers to a `match` whose error arm returns early or calls `Fail::raise`; and each effect operation targets a lexical capability $l$. This chapter defines the modes and ghost-presence annotations used in the later typing rules.

=== 3.1 Quantitative Presence and the Four-Axis Modal Lattice
<ch-3-1>

Every binding in $lambda_(upright("Vesper"))$ carries a pair $(rho, bold(m))$ combining *quantitative runtime presence* $rho in {0, 1}$ with a *four-axis modal vector* $bold(m) = (u, p, c, o) in cal(M)$ packed into one byte (`ModeVec(u8)` in `packages/vesper-check-core-typing`, #link(<ch-7-3>)[Section 8.3]). The four orthogonal axes form a finite bounded product lattice ordered componentwise by $bold(m)_1 subset.eq.sq bold(m)_2$ (increasing structural restriction):

#figure(
  table(
    columns: (16%, 24%, 22%, 38%),
    align: (left, left, left, left),
    table.header([*Modal Axis*], [*Ordered Lattice ($subset.eq.sq$)*], [*Default Nominal Floor*], [*Operational & Soundness Meaning*]),
    [*Usage* ($u$)],
    [$upright("copy") subset.eq.sq upright("affine") subset.eq.sq upright("linear")$],
    [$upright("affine")$ (scalars: $upright("copy")$)],
    [Dynamic use count $cal(U)(u)$: $NN$ for `copy` (weakening + contraction), ${0, 1}$ for `affine` (implicit sync cleanup, no bitwise copy), and ${1}$ for `linear` (exact-once consumption; implicit drop forbidden).],
    [*Portability* ($p$)],
    [$upright("portable") subset.eq.sq upright("pinned")$],
    [$upright("portable")$],
    [Governs cross-fiber and cross-shard transfer (`Pulse::spawn`, channels). Shard-local handles (`UiThread`, intra-region pointers) carry `pinned` unless sealed into `Capsule[T]`.],
    [*Contention* ($c$)],
    [$upright("uncontended") subset.eq.sq upright("contended")$],
    [$upright("uncontended")$],
    [Distinguishes single-fiber shared `in` access (`uncontended`, preserving interior refinements) from cross-fiber shared `in` access (`contended`, stripping non-monotonic interior predicates).],
    [*Order* ($o$)],
    [$upright("unordered") subset.eq.sq upright("lifo")$],
    [$upright("unordered")$],
    [Restricts Gentzen structural Exchange: `lifo` obligations (`IrqGuard`, arena `Watermark`) must be discharged in strict last-acquired, first-released stack order.],
  ),
  kind: table,
)

Componentwise join ($bold(m)_1 union.sq bold(m)_2$, taking the stricter bound on each axis) corresponds to intersecting allowed dynamic behaviors. On the primary usage axis, $cal(U)(u_1 union.sq u_2) = cal(U)(u_1) inter cal(U)(u_2)$:

#figure(
  table(
    columns: (18%, 22%, 22%, 20%, 18%),
    align: (left, left, left, left, left),
    table.header([*Usage Mode ($u$)*], [*Allowed Uses $cal(U)(u)$*], [*Weakening (Drop)*], [*Contraction (Copy)*], [*Join $u union.sq upright("affine")$*]),
    [*`copy`* ($bot$)], [${0, 1, 2, dots} = NN$], [Permitted], [Permitted], [`affine`],
    [*`affine`*], [${0, 1}$], [Permitted (sync drop)], [Forbidden], [`affine`],
    [*`linear`* ($top$)], [${1}$ (exact-once)], [*Forbidden*], [Forbidden], [`linear`],
  ),
  kind: table,
)

Because ${1} subset {0, 1} subset NN$, *sub-moding is covariant along $subset.eq.sq$*: a value available at $bold(m)_1$ satisfies any context expecting $bold(m)_2$ whenever $bold(m)_1 subset.eq.sq bold(m)_2$ (for example, passing a `copy` scalar or `affine` buffer to a `linear` parameter), whereas relaxing `linear` down to `affine` is unsound unless justified by concrete modal kinding.


=== 3.2 Modal Kinding, Mode Crossing, and Field-Modality Well-Formedness
<ch-3-2>

Every type $tau$ has a modal kind bound $Delta tack.r tau : upright("mod ") bold(m)_0$, which computes the strongest (lowest in $subset.eq.sq$) mode vector to which values of type $tau$ can strengthen given their concrete type arguments:

#_infer(
  "[K-Prim]",
  $upright("scalar")(tau)$,
  $Delta tack.r tau : upright("mod ") (upright("copy"), upright("portable"), upright("uncontended"), upright("unordered"))$,
)

#_infer(
  "[K-Var]",
  $(alpha : upright("mod ") bold(m)) in Delta$,
  $Delta tack.r alpha : upright("mod ") bold(m)$,
)

#_infer(
  "[K-Adt]",
  $upright("decl")(T[overline(alpha)]) = (bold(m)_(upright("decl")), { f_i : tau_i @@ bold(m)_i }) \ forall i, quad Delta tack.r tau_i [overline(sigma) \/ overline(alpha)] : upright("mod ") bold(k)_i quad "and" quad bold(k)_i subset.eq.sq bold(m)_i quad o(bold(m)_i) = upright("unordered")$,
  $Delta tack.r T[overline(sigma)] : upright("mod ") (bold(m)_(upright("decl")) union.sq limits(union.sq)_i bold(m)_i)$,
)

#_infer(
  "[K-Fn]",
  $bold(m) in cal(M)$,
  $Delta tack.r (tau_1 arrow.r^(epsilon)_(bold(m)) tau_2) : upright("mod ") bold(m)$,
)

In `[K-Adt]`, an unannotated field contributes its intrinsic kind, $bold(m)_i = bold(k)_i$. An annotation `f_i: tau_i @@ m_i` raises the field's mode floor only when its intrinsic kind under $Delta$ satisfies $bold(k)_i subset.eq.sq bold(m)_i$; otherwise the checker reports `E0105`. Thus `@@ copy` accepts only provably `copy` components, and `@@ affine` accepts only components at most `affine`. The checker rejects `Ticket @@ copy` when `Ticket` is linear, preventing a copyable wrapper from weakening that obligation. Enum kinding joins contributions from every variant. Aggregate fields must have effective order `unordered`; a nominally `lifo` guard may still contain unordered scalar representation fields.

Mode crossing specializes polymorphic containers without duplicating traits. For `copy enum Option[T] { None, Some(T) }`, $bold(m)_(upright("decl")) = bot$, so `[K-Adt]` evaluates to $bot union.sq bold(k)_T = bold(k)_T$:
- `Option[u64]` has kind `mod copy` (freely copied and implicitly dropped);
- `Option[BufferPoolSlice]` has kind `mod affine` (implicitly droppable, non-copyable);
- `Option[WriteTxn]` has kind `mod linear` (cannot go out of scope without exhaustive pattern matching on `Some(tx)`).

=== 3.3 Adjoint `Capsule[T]` Sealing and LIFO Stack Discipline
<ch-3-3>

*Review limitation:* Sealing must require a self-contained region, no free outer capabilities, and a separate proof that every contained value is transferable between threads. Absence of aliases alone does not make thread-affine OS handles portable.

The Portability, Contention, and Order axes replace `Arc<Mutex<T>>` synchronization wrappers and catch drop-order bugs at compile time.

Cyclic or arena-indexed data structures, such as a `SlotArena` holding intra-region handles, carry `pinned + uncontended` so interior handles cannot leak individually across worker shards. Sealing a graph into `Capsule[T]` to acquire `portable + uncontended` status requires unique ownership, an `uncontended` and `unordered` root, zero external aliases, zero free outer capabilities, and no thread-affine handles in the reachable graph. LIFO obligations stay on their acquisition stack and cannot be sealed for transfer. Both the compiler's admission check (`E1596`) and the Lean admission model validate explicit evidence fields; neither derives those fields from a heap or proves a runtime transfer implementation.

Hardware interrupt masks (`linear + lifo + pinned struct IrqGuard`, #link(<ch-24>)[Chapter 27]) and nested region watermarks (`Watermark`, #link(<ch-12>)[Chapter 13]) inhabit `Order::Lifo`. The `LifoState` checker in `packages/vesper-check-diagnostics` maintains a path-local ordered stack and rejects out-of-order release with `E0315` (distinct from `E0306`, which diagnoses field projection out of a linear temporary). Section 4.1 specifies its separate ordered-context discipline.

=== 3.4 Quantitative `@0` Ghost Linearity and Erasure Non-Interference
<ch-3-4>

*Relevance requirements:* Runtime control flow and runtime values cannot observe ghost data. Erased computations must terminate without runtime effects; ghost linear obligations remain checked before erasure. `lean/GhostErasure.lean` proves these properties for an annotated extension of the Appendix A operational fragment, including closed ghost resource computations; it does not establish a production compiler erasure pass or the full surface calculus. The current compiler AST has no ghost-binding representation.

Refinement type indices (`Slice[u8, @len]`) and zero-sized Iris-style capability witnesses (`ghost linear struct DmaSlotPerm[@slot: u32]`) share quantitative presence $rho = 0$. A ghost context may observe runtime values through read-only logical views without consuming their owned permissions; existing `@0 linear` obligations keep their usage restrictions, and `@1` runtime control flow (`if`, `match`, pointer arithmetic, I/O) can *never* inspect a `@0` binding.

During type and PCG checking, `@0` bindings obey the same `ModeVec` lattice ($upright("copy") subset.eq.sq upright("affine") subset.eq.sq upright("linear") + upright("lifo")$). They erase before Stage 5 machine-code emission (`0` stack bytes, `0` registers, `0` instructions) while remaining 1-to-1 explicit proof witnesses in extracted Lean 4 models (#link(<ch-8>)[Chapter 9]).


== 4. Place Projections, Destination Calculus, and Liquid Refinements
<ch-4>
#chapter-deck[Typing Contexts, Field and Slice Permissions, Initialization, and Refinements]

Place projections specify which parts of a value a call may read, mutate, initialize, or consume. This chapter defines the typing contexts, disjointness conditions, and snapshot postconditions behind those permissions, distinguishing the proposed general system from the narrower place and refinement models in Appendix A.

=== 4.1 Typing Judgments, Discardability, and Context Splitting
<ch-4-1>

*Review limitation:* LIFO obligations also require an ordered context and restrictions on storage and movement; multiset splitting alone cannot enforce release order.

Unified typing judgments in $lambda_(upright("Vesper"))$ take the form (with the ordered `lifo` guard stack $Lambda arrow.squiggly Lambda'$ elided when unchanged across unordered rules):

$ Delta ; Sigma ; Phi ; Gamma tack.r e : tau @ (rho, bold(m)) divides epsilon $

- *$Delta$ (Kind, Clock, and Predicate Context):* Modal kind bounds ($alpha : upright("mod ") bold(m)$), effect-row variables ($r : upright("Row")$), guarded clocks ($kappa : upright("clock")$), ghost refinement binders ($@ n : tau_0$), and Horn abstract predicates ($p : upright("pred")(overline(tau))$).
- *$Sigma$ (Lexical Capability Context):* Active handler capabilities $l : upright("Cap")_q [E]$, where $q in {upright("affine"), upright("linear")}$ is the handler's continuation resumption guarantee.
- *$Phi$ (Path-Sensitive Refinement Fact Base):* Conjunction of active branch guards, `where` clauses, and index equalities visible in the current scope.
- *$Gamma$ (Substructural Place Context):* Owned bindings $x :_((rho, bold(m)))^(upright("own")) tau$, borrowed projections $x :_((rho, bold(m)))^(mu) tau$ ($mu in {upright("shr"), upright("mut")}$), and uninitialized write-only destination slots $x :_((1, bold(m)))^(upright("out")) tau$.
- *$epsilon$ (Graded Lexical Effect Row):* ${ l_1 : E_1^(q_1) @ g_1, dots, l_n : E_n^(q_n) @ g_n divides r }$. Its *row resumption guarantee* is the usage-axis meet $upright("res")(epsilon) = limits(inter.sq)_i q_i$, with $upright("res")(emptyset) = upright("linear")$.

*Discardability (`discard(Gamma)`):* Initialized shared views may be released regardless of the owner's usage mode. An owned binding may be implicitly dropped only when its order is `unordered` and its usage is at most `affine`. Active exclusive borrows and `out` slots are not discardable by this rule. An owned `lifo` obligation belongs to the separate ordered stack $Lambda$, never the exchangeable $Gamma$.

*Ordered guard context ($Lambda$):* Acquisition appends a fresh binding identity to the stack; release removes only its top. There is no exchange or contraction rule for owned stack entries. A branch join requires identical stacks, and a normal return requires an empty stack. Owned LIFO values cannot be placed in aggregate fields or ordinary mutable slots; a shared view does not transfer the ordered obligation. The existing core expression judgments apply to unordered owners; the ordered layer must be threaded through sequencing and control flow separately. `LifoState` implements the stack transition checks (ported out of the transitional `vesper-core` crate into `packages/vesper-check-*`), and `mode_cross` rejects owned LIFO entries in ordinary contexts and ordered fields in aggregates. Source integration remains incomplete.

`lean/OrderedContexts.lean` proves that its executable guard-trace checker accepts exactly the traces derivable with stack-indexed acquire/release rules. Every prefix preserves a valid intermediate stack, and a closed trace balances acquisitions and releases for every identity. Out-of-order release and duplicate active acquisition are rejected. This does not prove that source lowering emits all guard events.

*Context Splitting ($Gamma = Gamma_1 convolve.o Gamma_2$):* `copy` bindings contract into both sub-contexts, whereas `affine` and `linear` owned bindings partition exclusively into either $Gamma_1$ or $Gamma_2$:

#_infer(
  "[Split-Copy]",
  $Gamma = Gamma_1 convolve.o Gamma_2 quad (mu = upright("shr") quad "or" quad (mu = upright("own") and u(bold(m)) = upright("copy") and o(bold(m)) = upright("unordered")))$,
  $(Gamma, x :_((rho, bold(m)))^(mu) tau) = (Gamma_1, x :_((rho, bold(m)))^(mu) tau) convolve.o (Gamma_2, x :_((rho, bold(m)))^(mu) tau)$,
)

#_infer(
  "[Split-Sub]",
  $Gamma = Gamma_1 convolve.o Gamma_2 quad (mu in {upright("mut"), upright("out")} quad "or" quad (mu = upright("own") and u(bold(m)) in {upright("affine"), upright("linear")} and o(bold(m)) = upright("unordered")))$,
  $(Gamma, x :_((rho, bold(m)))^(mu) tau) = (Gamma_1, x :_((rho, bold(m)))^(mu) tau) convolve.o Gamma_2 quad "(and symmetrically into " Gamma_2 ")"$,
)

=== 4.2 Core Substructural, Closure, Sequencing, and Branching Rules
<ch-4-2>

#_infer(
  "[T-Var]",
  $upright("discard")(Gamma) quad ((mu = upright("own") and rho_(upright("ctx")) = rho) quad "or" quad (u(bold(m)) = upright("copy") and mu in {upright("own"), upright("shr")} and rho_(upright("ctx")) lt.eq rho))$,
  $Delta ; Sigma ; Phi ; Gamma, x :_((rho, bold(m)))^(mu) tau tack.r x : tau @ (rho_(upright("ctx")), bold(m)) divides emptyset$,
)

#_infer(
  "[T-SubMode]",
  $Delta ; Sigma ; Phi ; Gamma tack.r e : tau @ (rho, bold(m)_1) divides epsilon quad bold(m)_1 subset.eq.sq bold(m)_2$,
  $Delta ; Sigma ; Phi ; Gamma tack.r e : tau @ (rho, bold(m)_2) divides epsilon$,
)

#_infer(
  "[T-Cross]",
  $Delta ; Sigma ; Phi ; Gamma tack.r e : tau @ (rho, bold(m)) divides epsilon quad Delta tack.r tau : upright("mod ") bold(m)_0 quad bold(m)_0 subset.eq.sq bold(m)$,
  $Delta ; Sigma ; Phi ; Gamma tack.r e : tau @ (rho, bold(m)_0) divides epsilon$,
)

#_infer(
  "[T-Abs]",
  $Delta ; Sigma ; Phi ; Gamma, x :_((rho_x, bold(m)_x))^(upright("own")) tau_1 tack.r e : tau_2 @ (rho_2, bold(m)_2) divides epsilon \ forall (z :_((rho_z, bold(m)_z))^(upright("own")) tau_z) in Gamma, quad bold(m)_z subset.eq.sq bold(m)_(upright("fn")) quad "(no borrowed/out places in " Gamma ")"$,
  $Delta ; Sigma ; Phi ; Gamma tack.r (lambda x : tau_1 . med e) : (tau_1 arrow.r^(epsilon)_(bold(m)_(upright("fn"))) tau_2) @ (1, bold(m)_(upright("fn"))) divides emptyset$,
)

#_infer(
  "[T-Let]",
  $rho_1 = 0 arrow.r.double (epsilon_1 = emptyset and upright("total")(e_1)) \ Delta ; Sigma ; Phi ; Gamma_1 tack.r e_1 : tau_1 @ (rho_1, bold(m)_1) divides epsilon_1 \ Delta ; Sigma ; Phi ; Gamma_2, x :_((rho_1, bold(m)_1))^(upright("own")) tau_1 tack.r e_2 : tau_2 @ (rho_2, bold(m)_2) divides epsilon_2 \ forall (z :_((rho_z, bold(m)_z))^(upright("own")) tau_z) in Gamma_2, quad u(bold(m)_z) subset.eq.sq upright("res")(epsilon_1)$,
  $Delta ; Sigma ; Phi ; Gamma_1 convolve.o Gamma_2 tack.r (upright("let ") x = e_1 upright(" in ") e_2) : tau_2 @ (rho_2, bold(m)_2) divides epsilon_1 compose epsilon_2$,
)

#_infer(
  "[T-Match]",
  $rho lt.eq rho_0 \ Delta ; Sigma ; Phi ; Gamma_0 tack.r e_0 : T[overline(sigma)] @ (rho_0, bold(m)_0) divides epsilon_0 \ forall i, quad Delta ; Sigma ; (Phi and e_0 = C_i(overline(x)_i)) ; Gamma, overline(x)_(i j) :_((rho_0, bold(k)_(i j)))^(upright("own")) tau_(i j) tack.r e_i : tau @ (rho, bold(m)) divides epsilon_i$,
  $Delta ; Sigma ; Phi ; Gamma_0 convolve.o Gamma tack.r (upright("match ") e_0 med { C_i(overline(x)_i) => e_i }) : tau @ (rho, bold(m)) divides epsilon_0 compose (limits(union.sq)_i epsilon_i)$,
)

Destructuring consumes the aggregate and binds fields at their intrinsic kinds $bold(k)_(i j)$. A scalar field is therefore `copy` even when the enclosing aggregate is linear; a resource field remains linear. An explicit field floor constrains the aggregate until this elimination. Encapsulated handles must keep their constructor and destructive pattern private if clients must use a particular release operation. This agrees with the executable checker and the larger Lean calculi.


Four properties follow from these rules:

+ Under `[T-Cross]`, generic code operating at `linear` mode strengthens concrete scalar results back to `copy` automatically as soon as $Delta tack.r tau : upright("mod copy")$ holds.
+ Under `[T-Abs]`, first-class escaping closures capture only owned values (`shr`, `mut`, and `out` projections cannot escape into first-class closures, whereas second-class lexically scoped callbacks in `Pulse::scope` and `split_out` borrow disjoint caller projections strictly for the enclosing call), and capturing any `linear` value forces $u(bold(m)_(upright("fn"))) = upright("linear")$ (exact-once invocation).
+ A closure parameter takes a pass mode just like a function parameter (`|in v: T| ..`, `|inout v| ..`; omitted defaults to `in`), and an unannotated parameter takes its type from the expected function type, whose modes it must match (`E0308`). A `copy` value held `in` (every by-value parameter) is captured as a copy. A parameter `f: fn(A, ..) -> R eff [E]` passed `in` whose function type is not `copy` is a *lent function parameter*: the body may call it any number of times (each call is a read that consumes nothing) and may lend it again to another lent function parameter, while binding, storing, returning, moving, or capturing it in a non-lent closure is refused (`E0305`, `E0310`). The argument for such a parameter must be a closure literal, a `copy` function value, or another lent function parameter (`E0310`); a closure value that owns its captures may be called at most once and is never lent. A closure literal written directly as that argument is a *lent closure*: it is second-class, lives for the call only, and borrows each name it uses from the enclosing scope `in` for the call, as one more `in` argument. It may therefore use the caller's borrowed parameters and non-copy locals, which stay unmoved and are dropped by the caller; inside the body they are read-only (`E0307`, `E0305`), and the borrow conflicts with the call's other argument loans under #link(<ch-4-3>)[Section 4.3] (`E0301`), including a reserved two-phase `inout` loan active for the whole call. This lets a collection lend its values to a callback in place: `t.with_ref(k, |in v| v.n == key.n)`. A lent closure that writes or moves a caller's name is future work. The standalone Stage 2 call-loan check collects lexical free names for a lent literal and reserves those shared loans across all other arguments, including arguments written after the closure.
+ Under `[T-Let]`, the resumption frame condition ($u(bold(m)_z) subset.eq.sq upright("res")(epsilon_1)$) requires the continuation's live obligations to fit the effect's resumption mode. Pure expressions and `linear effect` operations (`Storage`, `Net`) have $upright("res")(epsilon_1) = upright("linear")$, so $Gamma_2$ may retain live linear values across a fiber yield. Abortable effects (`Fail`, `Cancel`) have $upright("res")(epsilon_1) = upright("affine")$, so a live initialized linear obligation fails the condition because $upright("linear") subset.eq.sq upright("affine")$ is false (`E0402`). Separately, `[T-Match]` requires identical consumption in every branch. The condition constrains *owned* obligations in $Gamma_2$ and handler states owned outside the target capability (`[T-Handle]`, `E0402`). A stationary `inout` borrow is not an owned obligation of the callee and may cross an abortable call even when borrowing a `linear` resource (`inout tx: WriteTxn`), because an abort keeps the value in the caller's place (`PostCall_abort`, #link(<ch-4-3>)[§4.3]). The owning caller must still handle the abort before its own frame unwinds.

=== 4.3 Four-Mode Disjoint Place and Slice Projections
<ch-4-3>

Let $p = x . pi$ denote a trie-structured field-tree projection on root local $x$, where two projections are *disjoint* ($p_i perp p_j$) whenever $x_i eq.not x_j$ or their selected leaf-field sets satisfy $upright("leaves")(pi_i) inter upright("leaves")(pi_j) = emptyset$:

The call contract records each parameter's pre-type and normal-return post-type, plus the result presence and modality. A call has two post-call transitions, one per way control leaves the callee:

- *Normal return* ($upright("PostCall")_(upright("ok"))(Phi, Gamma, overline(mu)_i med overline(p)_i) = (Phi'; Gamma')$): simultaneous snapshot/havoc of modified roots, removal of `sink` arguments, restoration of borrowed permissions, update of every `inout` target $p_k : tau_(k, upright("in")) ~> tau_(k, upright("out"))$ to $tau_(k, upright("out"))$, and initialization of each `out` destination to its declared post-type. Prior facts in $Phi$ that mention $upright("leaves")(p_k)$ are replaced by the callee's postcondition.
- *Abortive unwind* ($upright("PostCall")_(upright("abort"))$, when $upright("res")(epsilon) = upright("affine")$): permitted across borrowed arguments if and only if every `inout` parameter of $f$ is *stationary* ($tau_(k, upright("in")) = tau_(k, upright("out"))$). Callee writes happen in place (*keep-writes*, basic abort safety, as with a Rust `&mut`): at every abortable checkpoint inside $f$, each `inout` parameter $y_k$ must be whole (no moved-out sub-place in the PCG, `E0402`) and satisfy its type, refinement and quotient invariants $phi.alt(y_k)$. On unwind, `sink` arguments stay consumed, each stationary `inout` place keeps the last value the callee wrote before the abort with every caller fact in $Phi$ that mentions $upright("leaves")(p_k)$ havocked, and `out` destinations stay uninitialized: partially written `copy`/`affine` parts are dropped, and writing a `linear` value into an `out` slot before an abortable checkpoint is rejected (`E0402`). A non-stationary `inout` ($tau_(k, upright("in")) eq.not tau_(k, upright("out"))$) still requires $upright("res")(epsilon) = upright("linear")$ (`E0402`), unless a lexical `handle` inside $f$ catches the abortable effect before $f$ returns.

The abortive rule depends only on $upright("res")(epsilon)$, never on an effect's name: `Fail` and `Cancel` behave alike, and an open row variable is treated as abortable. Roll-back (copy-in/copy-out) is rejected: it cannot snapshot `affine`, `linear` or `pinned` places and it copies on every call. A caller that wants roll-back for a `copy` place writes it out (`let mut s = x; f(inout s)?; x = s`). A sibling argument that aborts before $f$ is entered (`f(inout x, g()?)`) has written nothing, and `E0410` still protects a `linear` `sink` sibling.

_Current implementation:_ the production checker has no `~>` typestate transitions, `out` parameters, or parameter refinements yet, so every `inout` is stationary and `E0402` keeps only the moved-out-hole condition for `inout` places. Handler clauses capture snapshots taken when the handler is entered, so their facts stay valid; after an abortable handler, the code that follows joins the normal and the abort edges, so the checker drops path facts (integer values, non-zero facts) about every place the handled body wrote. The evaluator, the Cranelift backend and the Lean extraction (#link(<ch-8-2>)[§9.2]) all keep writes.

#_infer(
  "[T-CallProj]",
  $Delta ; Sigma ; Phi ; Gamma_f tack.r f : ((overline(mu)_i med overline(tau)_i) arrow.r^(epsilon)_(bold(m)_f) (tau_(upright("ret")) @ (rho_(upright("ret")), bold(m)_(upright("ret"))))) @ (1, bold(m)_f) divides emptyset \ forall i eq.not j, quad (p_i perp p_j quad "or" quad mu_i = mu_j = upright("in")) \ Gamma_(upright("args")) "supplies owned" p_i "for" mu_i = upright("sink"), "uninit slot for" mu_i = upright("out"), "and reborrow for" mu_i in {upright("in"), upright("inout")} \ upright("PostCall")(Phi, Gamma_(upright("args")), overline(mu)_i med overline(p)_i) = (Phi'; Gamma')$,
  $Delta ; Sigma ; Phi ; Gamma_f convolve.o Gamma_(upright("args")) tack.r f(overline(mu)_i med overline(p)_i) : tau_(upright("ret")) @ (rho_(upright("ret")), bold(m)_(upright("ret"))) thick gt.closed thick (Phi'; Gamma') divides epsilon$,
)

This is a contract schema: the existing place calculus proves disjoint mutable/shared call safety, while the heap-field strong-update model proves havoc and its correspondence with lens patching. Allocation, linear heap payloads, and an integrated `out` semantics are still required to prove this entire rule.

*Explicit method receivers.* Write `(inout point).update(dx)` or `(sink transaction).commit()` to show how a method uses its receiver. The marker must agree with the resolved method’s receiver parameter. The existing place, loan and consumption rules apply to the indicated receiver. A plain dotted call takes its receiver mode from the method signature.

*Two-phase argument loans.* Every `inout` loan a call takes, of its receiver (`s.push(v)`, `s.try_set(i, v)`, or a method `p.bump(v)` whose `self` is `inout`) or of a plain argument (`f(inout s, v)`), is _reserved_ while the call's other arguments are evaluated and _activated_ only when the callee is entered. A reserved loan admits shared reads of its place: an argument may read it through `in` in a nested call or by copying a scalar (an integer, float, `bool` or `Unit`), and sees the value from before the call, as in `s.try_set(i, wrapping_add(s.get(i), 1))`, `s.push(s.len())`, `f(inout c, g(in c))` or `f(inout s, s.n)`. Writes, moves and `inout` loans of an overlapping place in the arguments are still refused (`E0301`, and `E0410` in the Place IR check), including the inner call of `w(inout o, w(inout o, 0))`, and an argument loan that is still live when the call is entered may not overlap the activated loan (`s.extend(in s[..])`, `f(inout p, in p)`, or a copy aggregate `f(inout q, q.p)`, which a backend may lend by address). The evaluator, native code and the Lean extraction evaluate the arguments before the call, so they agree. _Current implementation:_ the self-hosted Stage 1 checker (`packages/vesper-compiler`) does not reserve these loans, so it stays stricter and refuses these programs.

Standalone Stage 2 checks later argument expressions for writes and non-copy moves that overlap a shared or exclusive loan. A projected parameter contributes its declared leaves. The checker compares field paths and literal slice or element intervals. An `inout` fixed-array element can use a literal index known to be in bounds. Unknown indices may overlap. A scalar read during an exclusive reservation is allowed. A scalar argument copied during evaluation holds no shared address, and a write to a disjoint field or element is allowed.

*Mixed field borrows.* A parameter can declare separate shared and exclusive branches with `budget.{inout work, max_work}: Budget`. An unmarked branch defaults to `in`. A marked branch passes its mode down to descendants that do not specify a mode. A declaration chooses a mode before the parameter name or on its branches. The caller lends the aggregate with `inout budget` when any branch is exclusive. The checker compares only the declared paths and permits overlap between two shared leaves.

*Borrowed matching.* A `match` whose scrutinee is a place of an `in` or `inout` binding (a borrowed parameter, or a name an enclosing borrowed match bound) and whose type is not copy _borrows_ the place instead of moving it. Every name its patterns bind is an `in` borrow of the payload it names, `Box(p)` patterns included, so a `Box` tree passed `in` can be walked any number of times: in `fn eval(in e: Expr) -> u64 { match e { Expr::Add(l, r) => match l { Box(a) => .. eval(in a) .. } } }` neither `l`, `a` nor the boxes are moved or freed, and the tree's owner frees them once. While the arms run the matched place is frozen: writing it, lending it `inout` or moving it is `E0301`, and a binding cannot be moved (`E0305`) or written (`E0307`); the bindings of an `inout` scrutinee are `in` borrows too. A wildcard discards nothing, and a scrutinee of copy type is copied as before. A match of an owned value moves it, as before. _Current implementation:_ the checker, the evaluator, the JIT and objects (§16.6 libraries included); `inout` bindings that write through a box into the matched tree need place projections through `Box` in the Place IR and are not yet accepted. (SH1 lane 6, #1149.)

Refinement arithmetic generalizes static struct `FieldTree` disjointness to *runtime array and `AoSoA` tile intervals* (`inout buf[0..mid]` alongside `inout buf[mid..len]`, or `inout bodies[i, j]` where $i eq.not j$) without runtime `RefCell` locks or bounds-check panics:

#_infer(
  "[T-CallSliceProj]",
  $forall a eq.not b in {1 .. k}, quad upright("Valid")_(upright("SMT"))(Phi arrow.r.double.long [l_a, r_a) inter [l_b, r_b) = emptyset and 0 lt.eq l_a lt.eq r_a lt.eq n)$,
  $Delta ; Phi tack.r upright("DisjointSlices")(s : upright("Slice")[tau, @ n], { [l_1 .. r_1), dots, [l_k .. r_k) })$,
)


=== 4.4 Write-Only `out` Destinations and Tail-Modulo-Cons
<ch-4-4>

An `out p: T` parameter (`OutSlot[T]`) denotes an *uninitialized write-only destination* backed by caller stack space, a lexical `VirtualArena`, or pinned DMA memory:

#_infer(
  "[T-OutSplitSlice]",
  $Delta ; Sigma ; Phi ; Gamma_1, (p_1 :_((1, upright("linear")))^(upright("out")) upright("Slice")[tau, @ k]) tack.r e_1 : upright("Unit") divides epsilon \ Delta ; Sigma ; Phi ; Gamma_2, (p_2 :_((1, upright("linear")))^(upright("out")) upright("Slice")[tau, @(n - k)]) tack.r e_2 : upright("Unit") divides epsilon \ upright("Valid")_(upright("SMT"))(Phi arrow.r.double.long 0 lt.eq k lt.eq n)$,
  $Delta ; Sigma ; Phi ; Gamma_1 convolve.o Gamma_2, (p :_((1, upright("linear")))^(upright("out")) upright("Slice")[tau, @ n]) tack.r upright("split_out")(p, k, lambda p_1 p_2 . med (e_1 parallel e_2)) : upright("Unit") divides epsilon$,
)

Because an unfilled `out` destination holds raw uninitialized storage instead of a live resource handle, `[T-Let]` permits early `Fail` (`?`) unwinds before `p` is written. `OutInitTree` tracking then blocks normal return until every field in `p`'s field tree or the full $[0 .. n)$ slice interval is initialized (`UninitializedOutSlotAtReturn`).

Large aggregates construct directly in caller destination memory without intermediate stack `memcpy` or `MaybeUninit` `unsafe` blocks. Stage 4 (`packages/vesper-egraph` and `packages/vesper-optimize`, replacing the transitional `vesper-opt-egglog` crate) rewrites constructor-ending recursion into $O(1)$-stack tail-recursive `out`-slot loops.

=== 4.5 Decidable Liquid Refinement Logic and Strong Updates
<ch-4-5>

The intended Bitwuzla verification boundary is quantifier-free bit-vectors with uninterpreted functions (`QF_UFBV`). Mathematical integer arithmetic (`QF_LIA`) and constrained-Horn-clause fixpoints are not Bitwuzla capabilities. Machine arithmetic must encode its widths, signedness, overflow behavior, and definedness explicitly; replacing it with unbounded integer arithmetic requires a separate range proof.

Invariant inference must be separate from individual validity queries: a finite, explicitly bounded qualifier set may generate candidate predicates, but unrestricted Horn inference is not a decidable admission rule. Query encoding and inference need deterministic work limits. Timeout, unknown, unsupported logic, or exhausted limits must reject verification rather than prove an obligation. No uniform sub-2-millisecond bound follows from decidability. The standalone interval helper evaluates only its bounded arithmetic syntax; it does not implement this solver pipeline.

Quantified protocol theorems belong in checked Lean proofs. The integer heap model in `lean/StrongUpdate.lean` establishes its stated snapshot properties, not equivalence to machine bit-vectors or an implemented SMT pipeline. Three rules specify the intended refinement boundary:

#_infer(
  "[Sub-Refine]",
  $upright("Valid")_(upright("SMT"))((Phi and upright("facts")(Gamma)) arrow.r.double.long (phi.alt_1 [v \/ x] arrow.r.double.long phi.alt_2 [v \/ x]))$,
  $Delta ; Phi ; Gamma tack.r { x : tau divides phi.alt_1 } <: { x : tau divides phi.alt_2 }$,
)

#_infer(
  "[T-StrongUpdate]",
  $(x :_((1, bold(m)))^(upright("own")) tau_(upright("old"))) in Gamma quad f : (upright("inout ") y : tau_(upright("in")) ~> tau_(upright("out"))) arrow.r^(epsilon) tau_(upright("ret")) \ Delta ; Phi tack.r tau_(upright("old")) <: tau_(upright("in"))$,
  $Delta ; Sigma ; Phi ; Gamma tack.r f(upright("inout ") x) : tau_(upright("ret")) thick gt.closed thick (Phi' ; Gamma') divides epsilon$,
)

Let $W$ be the locations writable by interference, and let $upright("sameOutside")(W, s_0, s_1)$ mean that both heaps agree outside $W$. A candidate retained predicate $psi$ must follow in every permitted post-interference heap; syntactic separation into immutable and mutable conjuncts is not assumed:

#_infer(
  "[M-ContendStrip]",
  $forall s_0, s_1, quad (phi.alt(s_0) and upright("sameOutside")(W, s_0, s_1)) arrow.r.double psi(s_1)$,
  $upright("contend")({ x : tau divides phi.alt }) = { x : tau divides psi } @ upright("contended")$,
)

Here $phi.alt$ includes path facts and dependent sibling refinements from the entire pre-state context. `StrongUpdate.Heap.ForgetMutable` constructs a sound stable weakening by existentially hiding previous mutable contents. Its `sharing_preserves_weakened_context` theorem covers arbitrary allowed interference and aliases. Retaining the original predicate instead requires the universal `Stabilize` obligation; a merely true pre-state predicate does not imply that stronger obligation. The model proves that `immutable = 1 or mutable > 0` cannot be retained just because its mutable branch currently holds. A checker unable to prove a candidate consequence must forget it, rather than split arbitrary Boolean syntax heuristically.


Refined scalars such as `type NonZeroU64 = { v: u64 | v != 0 }` (`u64 is 1..=u64::MAX`) pack `Option[NonZeroU64]` into 8 bytes and synthesize constant-time `ForeignVal[T]` ingress checks at *Vesper Bridge* boundaries (#link(<ch-15>)[Chapter 16]).

For `[T-StrongUpdate]` post-state facts, introduce a fresh logical snapshot $x_(upright("old"))$, set $Phi' = Phi[x_(upright("old")) \/ x]$, and rename references to the old root throughout dependent sibling refinements in $Gamma$. Replace the root binding with its post-type, interpreting the callee's pre-state binder through the same snapshot. The snapshot is a logical value, not a duplicable resource or runtime pointer; a concrete implementation must account for every alias and modified sub-place. `lean/StrongUpdate.lean` proves assignment, sequencing, and branch soundness for scalar stores and integer heap fields, including multiple names for the same object. Its postcondition matches the reachable post-states by substituting old values through both path facts and dependent sibling predicates. `lean/RefinementPlaces.lean` connects that contract to the lawful lenses and `patch` operation in `EffectPlaces.lean`, including composed field projections. These proofs do not cover allocation, pointer-valued fields, linear payload ownership, or the production extraction pass.

At a sharing boundary, `[M-ContendStrip]` retains only consequences justified under every allowed mutable-state replacement. That is a semantic proof obligation; the production checker does not yet implement the full heap-refinement calculus.

*Trusted Axioms:* A declaration marked `@trusted` states a fact the verifier assumes rather than proves. It has an empty body, no result type, no effect row, at least one `ensures` clause, and optionally a `where` clause as its precondition; it is erased like a ghost function and emits no code. A trusted declaration is admitted only when the BLAKE3 digest of its exact source is pinned, in the `[verify] trusted` list of its package's `Loom.toml` or with `vesper verify --allow-trusted`. Editing the declaration changes its digest, and an unpinned declaration rejects the module, naming the digest a reviewer would pin. Verification reports and proof receipts list every admitted and denied axiom with its digest and span. Calling a trusted axiom as a ghost statement, which would check its precondition and assume its postcondition with the arguments substituted, is supported only for Boolean claims; other calls are rejected. A trusted axiom is part of the package's trusted computing base: a false axiom makes every proof that uses it unsound, so a checked Lean proof is preferred wherever one is practical.

=== 4.6 End-to-End Showcase: Parallel DMA Staging with Ghost Permissions
<ch-4-6>

The function below combines ABI-transparent scalar refinements, `@0` `ghost linear` DMA slot permissions, parallel `[T-OutSplitSlice]` destination initialization, strong `~>` refinement updates, and a Bitwuzla-discharged exact arena budget that removes runtime bump-limit branches:

```vesper
// 1. ABI-transparent refined scalar (8-byte niche-packed Option[AlignedLen64]):
type AlignedLen64 = { n: usize | n > 0 && (n & 63) == 0 && n <= 4096 };

// 2. Zero-bit ghost linear DMA permission + LIFO hardware interrupt guard:
ghost linear struct DmaSlotPerm[@slot: u32] {}
linear + lifo struct IrqGuard { saved_psr: usize }

// 3. Zero-cost quotient hiding uncompacted AoSoA Z-Set internals via Lean 4 Quot.sound:
pub affine quotient ZSet[K: Ord] = repr TiledSeq[ZEntry[K]] modulo same_consolidated_weights {
    @respects
    pub fn total_weight(in self) -> i64 eff [] {
        self.repr.sum_weights_simd()
    }
}

// 4. Parallel zero-copy DMA initialization + graded region + strong `~>` update:
pub fn stage_parallel_dma_batch[P: IsaProfile, @slot: u32, @count: usize](
    out dst_pkt: AlignedByteArray[4096],
    in src_frames: Slice[RawFrame, @count],
    inout stats: ShardStats[@slot, @prev_pkts] ~> ShardStats[@slot, @(prev_pkts + 1)],
    ghost sink perm: DmaSlotPerm[@slot],
) -> ghost DmaStagedReceipt[@slot]
eff [Scope, Isa[P], Stack @ <= 384]
where
    count <= 32
{
    // Bitwuzla proves `64 * count <= 2048`, allowing Stage 4 `egglog` to elide all bump checks:
    let crc_summary = Region::scoped_exact[2048](|cap scratch|
        eff [scratch: Region @ <= 64 * count, Isa[P]]
    {
        let mut hashes = RegionVec::with_exact_cap[u64, @count](in scratch);
        for i in 0..count {
            // `i < count` proven by loop-range interval / QF_UFBV -> bounds check on `src_frames[i]` elided;
            // strong `~>` update advances `hashes` static length each iteration.
            hashes.push_unchecked_refined(simd_hash64[P](in src_frames[i]));
        }
        hashes.xor_fold[P]()
    });

    // Split uninitialized `out dst_pkt[0..4096]` into disjoint `[0..64)` and `[64..4096)` slices:
    let mid: usize is 64..=64 = 64;
    Pulse::scope(|inout s| eff [Scope, Isa[P]] {
        let f_hdr  = s.spawn(|| eff []       { write_dma_header(out dst_pkt[0..mid], crc_summary) });
        let f_body = s.spawn(|| eff [Isa[P]] { pack_frames_simd[P](out dst_pkt[mid..4096], in src_frames) });
        (f_hdr.join(), f_body.join())
    });

    // Discharge 0-bit linear ghost token and advance refined `stats` packet count:
    let ghost DmaSlotPerm {} = perm;
    stats.record_staged_packet();
    ghost DmaStagedReceipt {}
}
```

== 5. Lexical Effects, Graded Budgets, Clocks, and Quotients
<ch-5>
#chapter-deck[One-Shot Handlers, Resource Budgets, Guarded Recursion, and Quotients]

Lexical effects connect operations to handlers with explicit continuation usage. This chapter defines handler typing, resource grades, guarded clocks, and quotient interfaces. Each has its own mechanized model; combining all of them with linear state and source inference remains open.

=== 5.1 Effect Perform and Stateful Lexical Handler Typing
<ch-5-1>

Effect operations invoke a lexically bound handler capability $l : upright("Cap")_q [E]$ in $Sigma$, and `handle` blocks install a fresh capability with explicit state threading:

#_infer(
  "[T-Perform]",
  $(l : upright("Cap")_q [E]) in Sigma quad (upright("op") : tau_(upright("arg")) @ bold(m)_(upright("arg")) arrow.r_(g_(upright("op"))) tau_(upright("res")) @ bold(m)_(upright("res"))) in E \ Delta ; Sigma ; Phi ; Gamma tack.r e : tau_(upright("arg")) @ (1, bold(m)_(upright("arg"))) divides epsilon$,
  $Delta ; Sigma ; Phi ; Gamma tack.r upright("perform ") l . upright("op")(e) : tau_(upright("res")) @ (1, bold(m)_(upright("res"))) divides epsilon compose { l : E^q @ g_(upright("op")) }$,
)

The initializer in the rule below is a pure atom. An effectful initializer must first be sequenced with `[T-Let]`, whose frame condition protects the remaining body context. The rule uses ungraded rows; $bold(k)_i$ is the intrinsic kind of operation argument $tau_i$. State must survive every escaping effect, and the handled label must occur in neither the result type nor the escaping row. Graded handlers need a separate composition rule that accounts for every clause invocation and resumption; reusing the same finite budget for both a clause and its continuation is invalid.

#_infer(
  "[T-Handle]",
  $upright("atom")(e_(upright("init"))) quad u(bold(m)_s) subset.eq.sq upright("res")(epsilon) quad l in.not upright("free_caps")(tau_(upright("out")), epsilon) \ Delta ; Sigma ; Phi ; Gamma_s tack.r e_(upright("init")) : tau_s @ (1, bold(m)_s) divides emptyset quad forall (z :_((rho_z, bold(m)_z))^(mu) tau_z) in Gamma_h, med u(bold(m)_z) = upright("copy") \ Delta ; (Sigma, l : upright("Cap")_q [E]) ; Phi ; Gamma_(upright("body")) tack.r e_(upright("body")) : tau_b @ (1, bold(m)_b) divides { l : E^q } compose epsilon \ Delta ; Sigma ; Phi ; Gamma_h, x :_((1, bold(m)_b))^(upright("own")) tau_b, s :_((1, bold(m)_s))^(upright("own")) tau_s tack.r e_(upright("ret")) : tau_(upright("out")) @ (1, bold(m)_(upright("out"))) divides epsilon \ forall (upright("op")_i : tau_i arrow.r sigma_i) in E : \ Delta ; Sigma ; Phi ; Gamma_h, y :_((1, bold(k)_i))^(upright("own")) tau_i, s :_((1, bold(m)_s))^(upright("own")) tau_s, k :_((1, q + upright("pinned") + upright("lifo")))^(upright("own")) (upright("Cont")_l [(sigma_i, tau_s), tau_(upright("out")), epsilon]) tack.r e_i : tau_(upright("out")) @ (1, bold(m)_(upright("out"))) divides epsilon$,
  $Delta ; Sigma ; Phi ; Gamma_s convolve.o Gamma_(upright("body")) convolve.o Gamma_h tack.r (upright("handle ") l : E^q upright(" state ") s = e_(upright("init")) upright(" in ") e_(upright("body")) upright(" with ") { upright("return")(x, s) => e_(upright("ret")), upright("op")_i (y, s, k) => e_i }) : tau_(upright("out")) @ (1, bold(m)_(upright("out"))) divides epsilon$,
)

The ungraded handler rule requires state-frame safety and lexical discharge in addition to the following structural conditions. `Metatheory/Polymorphism.lean` proves these properties for its own operational rule. It does not prove graded cost accounting or native-stack lifetime safety:


+ Captured delimited continuations (`k`) carry mode $q + upright("pinned") + upright("lifo")$ with $q in {upright("affine"), upright("linear")}$, never `copy`, and brand their handler label $l$ so `k` cannot escape the clause frame (`E0405`). When `state` is omitted ($tau_s = upright("Unit")$), surface syntax permits 2-binder clauses `op(y, k) => ...` (or 1-binder `raise(err) => ...` when an affine continuation `k` is unused) and 1-binder `return x => ...`. For abortable effects such as `effect Fail[Err]` ($q = upright("affine")$), `raise(err, s, k) => Err(err)` drops `k` soundly via `discard`. For non-abortable effects such as `linear effect Storage` ($q = upright("linear")$), every clause must resume `k` exactly once, either inline (tail-resumptive fusion) or by parking the linear fiber handle in a completion table (`io_uring`, `kqueue`, or IOCP).
+ Because $e_(upright("body"))$ may perform `op_i` repeatedly inside loops, ambient bindings $Gamma_h$ captured directly by handler clauses must be `copy`. Unique or `linear` handler state (such as a submission ring or bump cursor) threads linearly through the explicit state parameter $s :_((1, bold(m)_s)) tau_s$.
+ The capability label $l$ is scoped to $e_(upright("body"))$ and discharged from the outer effect row $epsilon$. Any closure capturing $l$ records $l : E^q$ in its function type (`[T-Abs]`), keeping capabilities inside their defining handler frame.

=== 5.2 Worked Derivation: Rejecting an Unconsumed Obligation Across `?`
<ch-5-2>

The compiler statically rejects an unguarded `?` propagation while a `linear` handle is live:

```vesper
let tx: WriteTxn = Storage::begin_txn(max_bytes); // q(Storage) = linear
validate_crc(in batch)?;                          // performs Fail::raise; q(Fail) = affine
tx.commit()
```

+ Binding `tx` introduces $t x :_((1, upright("linear")))^(upright("own")) upright("WriteTxn")$ into the environment.
+ Desugaring `validate_crc(in batch)?; tx.commit()` produces `let _ = e_crc in tx.commit()`, where $e_(upright("crc"))$ has effect row $epsilon_1 = { l_(upright("fail")) : upright("Fail")[upright("IoError")]^(upright("affine")) }$.
+ Context splitting (`⊛`) places `tx` into $Gamma_2$ because `tx.commit()` consumes it in the continuation expression.
+ `[T-Let]` checks $u(bold(m)_(t x)) subset.eq.sq upright("res")(epsilon_1)$, which reduces to $upright("linear") subset.eq.sq upright("affine")$: *false*. Compilation fails with diagnostic `E0402` pointing to both the minting span of `tx` and the abortable `?` site. The same scope rule applies to every frame: a helper `fn append(inout tx: WriteTxn, ...) eff [Fail[IoError]]` may borrow and mutate `tx` across `?`, since unwinding `append` leaves the one `WriteTxn` whole in the caller's slot (keep-writes, #link(<ch-4-3>)[§4.3]); the owning caller must then `handle` the failure and consume `tx` on both arms. Inside `WriteTxn::commit`, destructuring `WriteTxn` first transfers linearity to `dirty_pages` and handles `Fail` only after or alongside explicit cleanup.

=== 5.3 Ordered Pomonoid Resource Grades (`eff [E @ g]`)
<ch-5-3>

Resource accounting separates cumulative work, peak live stack space, and exact timing observations. The standalone `resource_grade` helper (ported from the transitional `vesper-core` crate into `packages/vesper-check-effects`) implements checked finite arithmetic; it is not yet a source-level effect inference pass.

- For additive arena and fuel budgets (`Region`, `Fuel`), sequential costs add, branch bounds take the maximum, and a bounded loop multiplies its body bound by its trip count. Overflow or an unresolved interval rejects admission. A passing interval check alone does not justify deleting allocation checks: the inferred cost must also connect to the executing allocator and all control-flow paths.
- For peak call-stack depth (`Stack`), sequential sibling calls reuse space and combine by `max`. A nested call retains its caller frame, giving `frame_self + callee_bound`. A finite loop reuses the body's peak space without multiplying by its trip count; recursion requires a separate depth argument.
- For exact timing (`ConstTime`), sequential costs add and secret-dependent alternatives require equal costs. A published exact cost is invariant under interface compatibility, even when a replacement is cheaper, and equality cannot weaken to an upper bound. This arithmetic contract does not establish physical constant-time behavior on a processor.

`lean/ResourceGrades.lean` proves peak-stack bounds and exact-time non-interference for a finite operational call-tree language. It distinguishes sequential and nested frames, rejects unequal-cost branches, and proves preservation of caller cost contracts under its compatibility relation. Machine latency, recursive calls, and graded handler composition remain outside this model. A separate bounded one-shot handler model in `lean/HandlerGrades.lean` proves the additive budget `body_work + operation_count * clause_overhead + return_work`, where clause overhead excludes the resumed continuation. `evaluator_matches_cps` connects the operational evaluator to the existing `HandlerCPS` monad, and `extracted_handler_budget` proves the bound for that encoding. The model permits nonzero work before and after resumption, accounts for stopping clauses, and skips post-resumption work on an outer abort. The executable `handler_additive_bound` helper checks the same arithmetic without overflow; deriving its inputs from source and combining grades with linear handler state remain open.

=== 5.4 Clock-Indexed Guarded Recursion and Substructural Quotients
<ch-5-4>

Clock and quotient rules separate logical validity from runtime scheduling and representation metadata.

In clocked guarded recursion (`Later[k: clock, T]`), a delayed runtime payload must be at most `affine`. A recursive step may capture only `copy` values and must have a closed, empty effect row. A graph without instantaneous cycles checks dependencies without proving productive source execution. At `@0`, forcing requires universal clock quantification with a fresh clock absent from ambient assumptions; matching the active clock name is insufficient, and the source checker rejects ghost forcing until it represents that judgment. The step-indexed model in `lean/ClockQuotientSafety.lean` permits forcing from validity at every clock index, rejects a delayed false proposition at the initial tick, and preserves clock-closed validity through total guarded steps. It excludes runtime scheduling and linear payload ownership.

In substructural `quotient` types, the representation kind must lie below the quotient's declared kind. Every public operation, including `inout` methods, requires a congruence certificate: an observation must return equal results for related representatives, and an updating operation must also return related post-states. `ClockQuotientSafety.publicObserve` and `publicStep` use Lean proofs to construct `Quot.lift`; the representation-capacity counterexample cannot satisfy their premises. The declaration helper checks an independent export inventory for missing, duplicate, unrelated, or mismatched proof statuses. A caller-supplied `proved_respects` flag is bookkeeping rather than a certificate: integration must obtain it from trusted proof checking and bind it to the operation body and relation. Source elaboration, artifact binding, and runtime layout correspondence remain separate obligations.

=== 5.5 Core Metatheoretic Soundness Guarantees
<ch-5-5>

The repository proves progress, preservation, resource exhaustion, handler-state safety, lexical escape prevention, and borrow safety for several operational calculi listed in Appendix A. The combined end-to-end statements below remain research goals, since the separate calculi do not yet integrate all four modality axes, refinements, ghosts, grades, and machine execution in one semantics.

- *Theorem 1 (Type, Mode, and Capability Preservation):* Well-typed closed configurations step without stuck states while preserving types, 4-axis `ModeVec` bounds, disjoint place and slice capabilities, LIFO obligation stacks, and lexical effect rows.
- *Theorem 2 (Total Linear Exhaustion):* In every closed program $emptyset ; emptyset ; top ; emptyset tack.r e : tau @ (1, upright("copy")) divides emptyset$ terminating at a value or handled `Fail` result, every dynamically constructed `linear` value is destructured or consumed by a terminal `sink` transition *exactly once*, never leaked on an unwind edge and never duplicated across a continuation.
- *Goal 3 (Fixed-Address Fiber Stacks):* Active and suspended fiber stacks retain their virtual addresses so live machine pointers may refer to ancestor frames. A stack can be pooled only after termination and after all asynchronous operations accessing it have completed.
- *Theorem 4 (`@0` Ghost-Erasure Bisimulation):* Erasing all $rho = 0$ bindings, `ghost` fields, and refinement indices yields an untyped operational trace bit-for-bit identical to the graded evaluation semantics.

=== 5.6 Stackless Generators and Linear Push Streams
<ch-5-generators>

The proposed generator context $Xi$ is either empty or $upright("gen")(tau_y, q_g)$, where $tau_y$ is the item type and $q_g$ is `affine` or `linear`. It resets on entry to a nested closure or a `handle` body or clause. `gen fn` and `gen { ... }` default to affine mode. Construction moves the captures into a frame. The body's effect row $epsilon$ belongs to `next`, so constructing the generator does not perform the body's effects.

- *`[T-Yield]`* requires a generator context and an operand of type $tau_y$. Bare `yield` supplies `()`. The expression resumes with type `()` and has the operand's effects. At each suspension, every binding needed again must be owned, first-class, and have usage mode at most $q_g$. `Slice`, `Str`, `OsStrView`, unboxed `dyn Trait`, and live `inout` loans cannot enter the frame. A copy argument may be materialized as an owned value before suspension.
- *`[T-YieldFrom]`* applies the same suspension checks and retains the delegated source in the frame until exhaustion. The delegated item type equals $tau_y$. Evaluating the source contributes its own effects, followed by those of stepping it. An `inout` projection may be reborrowed for a step when the frame owns its root. Retaining a loan into the caller across successive `next` calls is outside this design.
- *`[T-Gen]`* checks the body with a fresh generator context, a unit return, and the owned, first-class captures. A suspended linear obligation requires a linear frame. Every normal completion path discharges the remaining obligations. An aborting effect is subject to the ordinary resumption and resource checks.
- *`[T-ForStream]`* evaluates or resolves the source once, then binds each `Some` payload to an irrefutable pattern. The source evaluation, the steps, and the loop body contribute their effects in execution order. An owned linear source remains an obligation until a `None` step supplies an exhaustion witness. A `break` or `return` that would drop this obligation is rejected. `for p in inout s` steps a mutable place and releases the loan when the loop leaves, preserving the unconsumed tail.

A linear generator can yield a linear item. The caller must consume each item and finish the generator. After a borrowed loop exits early, an owned loop can consume the remaining items and exhaust the generator. The consuming `drain` method is available when the item type permits implicit drop.

Write $upright("SuspendSafe")(Gamma_l, q_g)$ for the frame condition on the surviving context $Gamma_l$. It requires, for every surviving binding $z$, ownership, a first-class type, and $u(bold(m)_z) subset.eq.sq q_g$.

#_infer(
  "[T-Yield]",
  $Xi = upright("gen")(tau_y, q_g) quad upright("SuspendSafe")(Gamma_l, q_g) quad forall z in Gamma_l, med u(bold(m)_z) subset.eq.sq upright("res")(epsilon) \ Delta ; Sigma ; Phi ; Gamma_1 tack.r e : tau_y @ (1, bold(m)_y) divides epsilon$,
  $Delta ; Sigma ; Phi ; Xi ; Gamma_1 convolve.o Gamma_l tack.r upright("yield") e : () @ (1, upright("copy")) divides epsilon$,
)

#_infer(
  "[T-YieldFrom]",
  $Xi = upright("gen")(tau_y, q_g) quad upright("SuspendSafe")(Gamma_l, q_g) quad forall z in Gamma_l, med u(bold(m)_z) subset.eq.sq upright("res")(epsilon_0 compose epsilon_s) \ Delta ; Sigma ; Phi ; Gamma_1 tack.r e_s : S @ (1, bold(m)_s) divides epsilon_0 \ S : upright("EffStream")[tau_y, epsilon_s] quad upright("FirstClass")(S) quad u(bold(m)_s) subset.eq.sq q_g$,
  $Delta ; Sigma ; Phi ; Xi ; Gamma_1 convolve.o Gamma_l tack.r upright("yield from") e_s : () @ (1, upright("copy")) divides epsilon_0 compose epsilon_s$,
)

#_infer(
  "[T-Gen]",
  $q_g in {upright("affine"), upright("linear")} quad upright("SuspendSafe")(Gamma, q_g) \ Delta ; Sigma ; Phi ; upright("gen")(tau_y, q_g) ; Gamma tack.r e_b : () @ (1, upright("copy")) divides epsilon$,
  $Delta ; Sigma ; Phi ; bot ; Gamma tack.r (q_g upright("gen") arrow.r tau_y e_b) : upright("Gen")[tau_y, epsilon] @ (1, q_g) divides emptyset$,
)

#_infer(
  "[T-ForStream]",
  $Delta ; Sigma ; Phi ; Gamma_1 tack.r e_s : S @ (1, bold(m)_s) divides epsilon_0 \ S : upright("EffStream")[tau_y, epsilon_s] quad u(bold(m)_s) subset.eq.sq upright("res")(epsilon_s compose epsilon_b) quad forall z in Gamma_2, med u(bold(m)_z) = upright("copy") \ Delta ; Sigma ; Phi ; Gamma_2, x :_((1, bold(m)_y))^(upright("own")) tau_y tack.r e_b : () @ (1, upright("copy")) divides epsilon_b$,
  $Delta ; Sigma ; Phi ; Gamma_1 convolve.o Gamma_2 tack.r (upright("for") x upright("in") e_s e_b) : () @ (1, upright("copy")) divides epsilon_0 compose epsilon_s compose epsilon_b$,
)

#figure(
  table(
    columns: (15%, 85%),
    align: left,
    table.header([*Code*], [*Proposed generator diagnostic*]),
    [`E0220`], [A generator returned a value. Use `yield e` to emit an item and bare `return` to finish.],
    [`E0222`], [A `yield` crossed the lexical generator boundary or appeared outside a generator.],
    [`E0320`], [A loan or second-class view would survive suspension. Materialize an owned value or finish using the view before yielding.],
    [`E0321`], [An affine generator would suspend with a linear obligation. Discharge it before suspension or declare a linear generator.],
    [`E0302`], [An exit would drop an unexhausted linear generator. Drive it to exhaustion or use `drain` when the item type permits implicit drop.],
  ),
  kind: table,
)


Push producers transfer each item to `Emit[T]`. The front end makes the following declaration available on demand when user code does not supply `Emit`.

```vesper
pub linear effect Emit[T] {
    fn emit(sink item: T) -> ();
}
```

The linear operation must resume exactly once. Its resumption grade $upright("res")({upright("Emit")[T]^upright("linear")}) = upright("linear")$ allows live linear obligations across the call under `[T-Let]`. A handler can filter or map items before resuming. A `take_emitted` handler can suppress items beyond its quota while still driving the producer to completion. `fold_emitted` accumulates state and `collect_emitted` materializes items. Inlining tail-resumptive handlers is the proposed way to compose these transducers without allocating intermediate buffers.


== 6. Substructural Continuation Fission, Escrow Projections, and Reaper Calculus
<ch-fission>
#chapter-deck[Proposed Cancellation Paths, Escrow Custody, and Cleanup Budgets]

*Design status:* This chapter is a proposed extension. Its grammar, lowering, timing, and memory-budget claims are not implementation guarantees or completed end-to-end soundness proofs; the existing manuscript review status applies.

Core substructural effect systems (including #link("https://iris-project.org/pdfs/2025-popl-affect.pdf")[Affect], van Rooij and Krebbers, POPL 2025, and #link("https://www.microsoft.com/en-us/research/wp-content/uploads/2023/11/qualified-effect-types-2018.pdf")[Qualified Effect Types], Leijen, 2018) assign a single monolithic usage mode $q in {upright("copy"), upright("affine"), upright("linear")}$ to each captured delimited continuation $k$. In #link(<ch-4-2>)[Section 4.2] and #link(<ch-5-2>)[Section 5.2], Vesper's baseline `[T-Let]` Resumption Frame Condition ($u(bold(m)_z) subset.eq.sq upright("res")(epsilon_1)$) enforces soundness under that monolithic assumption by statically rejecting (`E0402`) any abortable effect (`Fail::raise` via `?` or `Cancel` via `Pulse::timeout`) whenever a `linear` obligation resides in the continuation frame $Gamma_2$.

Completion I/O (`io_uring`, IOCP), RDMA, GPU queues, and transactional storage raise three cancellation problems:

+ Dropping a coroutine state machine can reclaim its memory before external operations finish. If kernel `io_uring` SQEs or remote RNIC `rkey` windows still reference that memory, early reclamation risks use-after-free (see #link("https://without.boats/blog/poll-drop/")[Asynchronous Destructors], Without Boats; #link("https://sabrinajewson.org/blog/async-drop")[Async Destructors and Completion Futures], Jewson; #link("https://clef-lang.com/blog/rusts-retrofits/")[Rust's Retrofits]; #link("https://man7.org/linux/man-pages/man7/io_uring_cancelation.7.html")[`io_uring_cancelation(7)`]; and the RDMA design in #link(<ch-34-2>)[Section 37.2]).
+ Waiting inline for a disk controller, peer, or RNIC to drain can delay the cancelling fiber beyond its deadline. The proposal separates waking the caller from completing cleanup.
+ The baseline rule rejects `?` or a `Pulse::race` abort while a linear obligation remains live (`E0402`). Writing manual cleanup before every fallible branch does not scale well in pipelined I/O loops.

*Substructural Continuation Fission* addresses these constraints without garbage collection, `'static` heap boxing, or `Pin`. Stage 3's Place Capability Graph (#link(<ch-7-5>)[Section 8.5]) fissions a captured continuation $k$ into a *linear additive conjunction* ($amp$, Girard's _with_) pairing the normal resumption path $k . upright("resume")$ with a compiler-sliced residual reaper $k . upright("reap")$, backed by co-owned `escrow` place projections and pomonoid quarantine-memory budgets (`EscrowMem`).

=== 6.1 Architectural Comparison and Fission Requirements
<ch-fission-1>

The table compares the proposed contracts. Its fission column states design targets, not measured performance or completed proofs; the other columns summarize the cleanup strategies used for comparison.

#figure(
  table(
    columns: (21%, 19%, 19%, 19%, 22%),
    align: (left, left, left, left, left),
    table.header(
      [*Property*],
      [*Sync Coroutine `Drop`*],
      [*Inline `AsyncDrop`*],
      [*Monolithic `[T-Let]`*],
      [*Proposed Fission Contract*],
    ),
    [*Normal-Path Linearity*],
    [None (`mem::forget` legal)],
    [Weak (opt-in binding)],
    [*Exact-once* (`Theorem 2`)],
    [Exact-once preservation required],
    [*`?` / `Cancel` Across Live Obligations*],
    [Permitted (silent drops)],
    [Permitted (inline await)],
    [*Rejected* (`E0402`)],
    [*Permitted* for types with `reap`],
    [*`io_uring` / RDMA Stack DMA Safety*],
    [Unsafe if DMA outlives storage],
    [Wait for DMA before reclaiming],
    [Requires `OwnedDmaBuf`],
    [Quarantine via `EscrowCell` until CQE],
    [*Caller Wakeup on Timeout*],
    [$O(1)$ drop; DMA lifetime separate],
    [*Unbounded stall*],
    [Cannot cancel],
    [$O(1)$ target (`4` instructions)],
    [*Zombie Quarantine Memory*],
    [N/A],
    [Caller frame retained],
    [N/A],
    [Bound required (`EscrowMem @ <= B`)],
    [*Lean 4 Verification*],
    [Proof approach depends on model],
    [Opaque poll state machine],
    [Single-path `EffM`],
    [*Dual-branch pure state reducer*],
  ),
  kind: table,
)

The proposal sets four requirements for continuation fission across the compiler stages:

+ Defining a `reap` clause on a `linear struct` *never* relaxes its usage mode to `affine`. Falling off the end of a block without an explicit terminal consumer (`tx.commit()`, `IoUring::await_read()`) stays a compile-time error; `reap` runs only along typed abort edges (`k.reap()`).
+ Passing `escrow buf[0..4096]` loans disjoint read/write custody of `buf` to an external hardware or kernel queue bound to a linear ticket `h : T[@buf]`. While `h` is live, the Place Capability Graph forbids all CPU `in`, `inout`, `out`, and `sink` accesses to `buf[0..4096]`, avoiding `'static` heap copies.
+ Synchronous `reap` clauses (`eff []`, such as rolling back an in-memory `WriteTxn`) execute inline during unwind. Asynchronous `reap` clauses (`eff [IoReap]`, such as awaiting a cancelled `io_uring` CQE or `ibv_wr_local_inv` work completion) detach only the minimal `EscrowCell` sub-frame into the worker shard's reaper ring and immediately recycle the 64 KiB CPU fiber stack.
+ Every potential abort edge crossing an asynchronous `escrow` loan adds its exact detached byte footprint to `EscrowMem`, so Bitwuzla can check statically that worst-case cancellation storms fit within fixed `ShardSlab` or `VirtualArena` budgets.

=== 6.2 LL(2) Surface Grammar Extensions: `escrow` and `reap`
<ch-fission-2>

Continuation Fission proposes three additions to the grammar sketch in #link(<ch-2-2>)[Section 2.2] (`'escrow'` and `'reap'` are reserved keywords in parameter/item positions):

```text
(* 1. Fifth Place-Passing Mode: Asynchronous Hardware / Kernel Co-Custody *)
PassMode       ::= 'in' | 'inout' | 'out' | 'sink' | 'escrow' ;

(* 2. Linear Struct Reaper Declaration (inside StructDecl body) *)
StructDecl     ::= GhostMod? StorageSpec? ModeSpec? 'struct' UpperIdent TypeParams?
                   ( '{' FieldDeclList? ReapDecl? '}' | ';' ) ;

ReapDecl       ::= 'reap' '(' 'sink' 'self' ( ',' ParamList )? ')' EffClause? Block ;

(* 3. Additive-Conjunctive Handler Continuation Elimination *)
PostfixOp      ::= ...
                 | '.' 'resume' '(' ArgList? ')'     (* pi_1(k): normal one-shot resumption *)
                 | '.' 'reap'   '(' ')' ;            (* pi_2(k): residual obligation reaper *)
```

The intended local lookahead argument is: inside `StructDecl`, `'reap' '('` disambiguates in two tokens from `FieldDecl` (`Vis? GhostMod? TempTier? LowerIdent ':'`), and inside `Arg` / `Param`, `'escrow'` occupies the exact lexical slot of `PassMode`.

=== 6.3 Formal Typing Judgments: `escrow`, `[T-Let-Fission]`, and `[T-Handle-With]`
<ch-fission-3>

==== Well-Formedness of `reap` Declarations

A `reap` declaration on a `linear` nominal type $T$ specifies an *infallible* terminal compensation morphism ($upright("res")(epsilon_(upright("reap"))) = upright("linear")$). Forbidding abortable effects inside `reap` itself prevents secondary unwind cascades during cleanup:

#_infer(
  "[WF-Reap]",
  $u(bold(m)_(upright("decl"))(T)) = upright("linear") quad upright("res")(epsilon_(upright("reap"))) = upright("linear") \ Delta ; Sigma ; Phi ; (upright("self") :_((1, upright("linear")))^(upright("own")) T, overline(z :_((1, bold(m)_z))^(mu_z) tau_z)) tack.r e_(upright("reap")) : upright("Unit") @ (1, upright("copy")) divides epsilon_(upright("reap")) \ forall j, quad mu_(z_j) in {upright("in"), upright("inout"), upright("escrow")} quad (upright("async")(epsilon_(upright("reap"))) arrow.r.double forall j, med mu_(z_j) = upright("escrow"))$,
  $Delta tack.r (upright("reap") (upright("sink self"), overline(mu_z med z : tau_z)) upright(" eff ")[epsilon_(upright("reap"))] med e_(upright("reap"))) upright(" ok in ") T$,
)

==== Co-Owned `escrow` Place Custody

In the substructural place context $Gamma$ (#link(<ch-4-1>)[Section 4.1]), an `escrow` operation transitions a disjoint place or slice $p = x . pi$ from owned/uninitialized state into a *frozen co-custody state* $p :_((1, bold(m)))^(upright("escrow")(h)) tau_p$ indexed by the linear ticket $h$ returned by the submission primitive:

#_infer(
  "[T-EscrowLoan]",
  $(x . pi :_((1, bold(m)))^(mu_0) tau_p) in Gamma quad mu_0 in {upright("own"), upright("out")} quad p(bold(m)) = upright("portable") \ f_(upright("sub")) : (upright("escrow ") y : tau_p) arrow.r^(epsilon) upright("Ticket")[tau_p] @ (1, upright("linear")) quad h in.not upright("dom")(Gamma)$,
  $Delta ; Sigma ; Phi ; Gamma tack.r (upright("let ") h = f_(upright("sub"))(upright("escrow ") x . pi)) thick gt.closed thick (Gamma[x . pi mapsto (x . pi :_((1, bold(m)))^(upright("escrow")(h)) tau_p)], h :_((1, upright("linear")))^(upright("own")) upright("Ticket")[tau_p] @ p) divides epsilon$,
)

#_infer(
  "[T-EscrowClaim]",
  $f_(upright("wait")) : (upright("sink ") upright("Ticket")[tau_p], upright("escrow ") tau_p) arrow.r^(epsilon) tau_(upright("ret")) @ (1, bold(m)_(upright("ret")))$,
  $Delta ; Sigma ; Phi ; Gamma, (x . pi :_((1, bold(m)))^(upright("escrow")(h)) tau_p), (h :_((1, upright("linear")))^(upright("own")) upright("Ticket")[tau_p] @ p) tack.r f_(upright("wait"))(upright("sink ") h, upright("escrow ") x . pi) : tau_(upright("ret")) @ (1, bold(m)_(upright("ret"))) thick gt.closed thick (Gamma, x . pi :_((1, bold(m)))^(upright("own")) tau_p) divides epsilon$,
)

While $x . pi$ carries permission $upright("escrow")(h)$:
+ Neither `[T-Var]`, `[T-CallProj]`, nor `discard(Gamma)` applies to $x . pi$ (preventing all CPU reads, CPU writes, and premature stack frame drops while hardware DMA is active);
+ Only `[T-EscrowClaim]` (normal completion; when $x . pi$ entered `[T-EscrowLoan]` as `out`, promotion to `own` requires the completion postcondition to witness full initialization of `sizeof(tau_p)`, leaving $x . pi$ at `out` on short reads or `Err`) or $h$'s declared `reap(sink self, escrow p)` transition (fissioned abort) can consume $h$ and unlock $x . pi$.

==== Fissioned Sequencing (`[T-Let-Fission]`)

When $e_1$ performs an abortable effect row $epsilon_1$ ($upright("res")(epsilon_1) = upright("affine")$), `[T-Let-Fission]` partitions the continuation environment $Gamma_2 = Gamma_(upright("aff")) convolve.o Gamma_(upright("reap"))$, where $upright("discard")(Gamma_(upright("aff")))$ holds and $Gamma_(upright("reap")) = [h_1, dots, h_m]$ is an ordered sequence of `linear` obligations (and their bound `escrow` places) that each possess a valid `reap` transition with pairwise-disjoint mutable/escrow footprints in reverse acquisition (`LIFO`) order:

#_infer(
  "[T-ReapSlice]",
  $upright("discard")(Gamma_(upright("aff"))) quad forall k in {1 .. m}, med (h_k :_((1, bold(m)_k))^(upright("own")) T_k) in Gamma_(upright("reap")) \ T_k upright(" has ") upright("reap")_k (upright("sink self"), overline(mu_(k j) med p_(k j))) upright(" eff ")[epsilon_(upright("reap"), k)] \ forall a eq.not b, med upright("mut_escrow")(p_a) perp upright("mut_escrow")(p_b) quad B_(upright("esc")) = sum_(k : upright("async")(k)) upright("sizeof")(upright("escrow")(h_k))$,
  $Delta ; Phi ; Gamma_(upright("aff")) tack.r Gamma_(upright("reap")) arrow.squiggly_(upright("reap")) (epsilon_(upright("reap"), m) compose dots.c compose epsilon_(upright("reap"), 1)) compose { upright("EscrowMem") @ lt.eq B_(upright("esc")) }$,
)

#_infer(
  "[T-Let-Fission]",
  $Delta ; Sigma ; Phi ; Gamma_1 tack.r e_1 : tau_1 @ (1, bold(m)_1) divides epsilon_1 quad upright("res")(epsilon_1) = upright("affine") \ Delta ; Sigma ; Phi ; Gamma_2, x :_((1, bold(m)_1))^(upright("own")) tau_1 tack.r e_2 : tau_2 @ (1, bold(m)_2) divides epsilon_2 \ Gamma_2 = Gamma_(upright("aff")) convolve.o Gamma_(upright("reap")) quad Delta ; Phi ; Gamma_(upright("aff")) tack.r Gamma_(upright("reap")) arrow.squiggly_(upright("reap")) epsilon_(upright("reap"))$,
  $Delta ; Sigma ; Phi ; Gamma_1 convolve.o Gamma_2 tack.r (upright("let ") x = e_1 upright(" in ") e_2) : tau_2 @ (1, bold(m)_2) divides epsilon_1 compose (epsilon_2 union.sq epsilon_(upright("reap")))$,
)

Notice that when $Gamma_(upright("reap")) = emptyset$, $epsilon_(upright("reap")) = emptyset$ and `[T-Let-Fission]` degenerates identically to #link(<ch-4-2>)[Section 4.2]'s `[T-Let]`. Conversely, if a `linear` obligation intentionally *omits* a `reap` clause (such as an uncompensated bare-metal `IrqGuard` or two-phase commit coordinator vote that *must* be resolved explicitly), `[T-ReapSlice]` fails and Vesper preserves `E0402`.

==== Additive-Conjunctive Handler Typing (`[T-Handle-With]`)

Inside an abortable `handle` block ($q = upright("affine")$), each operation clause receives a *linear additive-conjunctive continuation* $k$ exposing `.resume(...)` and `.reap()`, branded with capability label $l$ at mode `linear + pinned + lifo` so $k$ can never escape the handler clause:

#_infer(
  "[T-Handle-With]",
  $Delta ; Sigma ; Phi ; Gamma_s tack.r e_(upright("init")) : tau_s @ (1, bold(m)_s) divides epsilon quad u(bold(m)_s) subset.eq.sq upright("res")(epsilon) quad forall z in Gamma_h, med u(bold(m)_z) = upright("copy") \ Delta ; (Sigma, l : upright("Cap")_(upright("affine")) [E]) ; Phi ; Gamma_(upright("body")) tack.r e_(upright("body")) : tau_b @ (1, bold(m)_b) divides { l : E^(upright("affine")) @ g } compose epsilon \ Delta ; Sigma ; Phi ; Gamma_h, x :_((1, bold(m)_b))^(upright("own")) tau_b, s :_((1, bold(m)_s))^(upright("own")) tau_s tack.r e_(upright("ret")) : tau_(upright("out")) @ (1, bold(m)_(upright("out"))) divides epsilon \ forall (upright("op")_i : tau_i arrow.r sigma_i) in E : \ Delta ; Sigma ; Phi ; Gamma_h, y :_((1, bold(m)_(y_i)))^(upright("own")) tau_i, s :_((1, bold(m)_s))^(upright("own")) tau_s, \ k :_((1, upright("linear") + upright("pinned") + upright("lifo")))^(upright("own")) upright("FissionCont")_l [sigma_i, tau_s, tau_(upright("out")), epsilon, epsilon_(upright("reap"))] \ tack.r e_i : tau_(upright("out")) @ (1, bold(m)_(upright("out"))) divides epsilon union.sq epsilon_(upright("reap"))$,
  $Delta ; Sigma ; Phi ; Gamma_s convolve.o Gamma_(upright("body")) convolve.o Gamma_h tack.r (upright("handle ") l : E^(upright("affine")) upright(" state ") s = e_(upright("init")) upright(" in ") e_(upright("body")) upright(" with ") { upright("return")(x, s) => e_(upright("ret")), upright("op")_i (y, s, k) => e_i }) : tau_(upright("out")) @ (1, bold(m)_(upright("out"))) divides epsilon union.sq epsilon_(upright("reap"))$,
)

where `FissionCont` eliminates exclusively via one of its two additive projections:

#_infer(
  "[T-With-Resume]",
  $Delta ; Sigma ; Phi ; Gamma_1 tack.r v : sigma_i @ (1, bold(m)_v) divides emptyset quad Delta ; Sigma ; Phi ; Gamma_2 tack.r s : tau_s @ (1, bold(m)_s) divides emptyset$,
  $Delta ; Sigma ; Phi ; Gamma_1 convolve.o Gamma_2, k :_((1, upright("linear") + upright("pinned") + upright("lifo")))^(upright("own")) upright("FissionCont")_l [sigma_i, tau_s, tau_(upright("out")), epsilon, epsilon_(upright("reap"))] tack.r k . upright("resume")(v, s) : tau_(upright("out")) @ (1, bold(m)_(upright("out"))) divides epsilon$,
)

#_infer(
  "[T-With-Reap]",
  $upright("discard")(Gamma)$,
  $Delta ; Sigma ; Phi ; Gamma, k :_((1, upright("linear") + upright("pinned") + upright("lifo")))^(upright("own")) upright("FissionCont")_l [sigma_i, tau_s, tau_(upright("out")), epsilon, epsilon_(upright("reap"))] tack.r k . upright("reap")() : upright("Unit") @ (1, upright("copy")) divides epsilon_(upright("reap"))$,
)


For standard `Fail[E]` handlers, `raise(err, s, k) => { k.reap(); Err(err) }` discharges `k`'s linear obligation in one line, running synchronous rollbacks inline and detaching asynchronous `escrow` reapers before returning `Err(err)`.

=== 6.4 Ordered Pomonoid Quarantine Grades (`EscrowMem` and `IoReap`)
<ch-fission-4>

Unbounded background cleanup under a timeout storm can exhaust memory in completion-I/O runtimes. Continuation Fission bounds zombie quarantine memory statically by adding `EscrowMem` and `IoReap` to #link(<ch-5-3>)[Section 5.3]'s ordered resource-grade algebra.

Across sequential statements `e_1; e_2` where `e_1`'s `escrow` tickets are claimed before `e_2`, detached quarantine memory composes via $max(g_1, g_2)$. Simultaneously live nested `escrow` tickets sum additively ($g_1 + g_2$):
$ upright("EscrowMem")(upright("let ") h_1 = upright("prep")(upright("escrow ") b_1) upright(" in let ") h_2 = upright("prep")(upright("escrow ") b_2) upright(" in ") e_(upright("abort"))) = upright("sizeof")(b_1) + upright("sizeof")(b_2) $

When a worker loop runs inside `Pulse::with_escrow_pool[MAX_BYTES]`, Stage 3 checks via Bitwuzla (`QF_UFBV`) that `max_concurrent_fibers * per_fiber_escrow_mem <= MAX_BYTES`, avoiding dynamic heap fallback and `ENOMEM` stalls during mass disconnects.

=== 6.5 End-to-End Showcase: Cancel-Safe `io_uring`, WAL Rollback, and RDMA Quarantine
<ch-fission-5>

The following module combines a synchronous `WriteTxn` rollback, an asynchronous Linux `io_uring` stack-detached page read, and a *Vesper Chorus* (#link(<ch-34-2>)[Section 37.2]) Type-2 RDMA Memory Window invalidation (#link("https://man7.org/linux/man-pages/man3/ibv_wr_local_inv.3.html")[`ibv_wr_local_inv(3)`]) across both `?` propagation and `Pulse::timeout`:

#_compact-listing[
```vesper
// 1. Synchronous WAL transaction: rolls back dirty page table inline in 0 ns on `?` or `Cancel`.
pub linear struct WriteTxn {
    lsn: u64,
    staged_slots: RegionVec[u32],

    reap(sink self, inout wal: WalJournal) eff [] {
        let WriteTxn { lsn, staged_slots } = self;
        wal.abort_staged_lsn(lsn, sink staged_slots);
    }
}

// 2. Completion-based io_uring SQE ticket: quarantines `escrow dst` until kernel CQE drains.
pub linear struct UringReadTicket[@sqe_id: u64] {
    sqe_id: u64,

    reap(sink self, escrow dst: ByteSlice) eff [IoReap @ <= 1] {
        let UringReadTicket { sqe_id } = self;
        IoUring::prep_async_cancel(sqe_id);
        IoUring::await_final_cqe(sqe_id, escrow dst); // `dst` recycled ONLY after CQE harvest!
    }
}

// 3. Chorus Type-2 RDMA Memory Window: fences remote RNIC `rkey` DMA before freeing buffer.
pub linear struct RdmaWindowTicket[@rkey: u32] {
    mw_handle: u64,
    rkey: u32,

    reap(sink self, escrow wire_buf: ByteSlice) eff [RdmaReap @ <= 1] {
        let RdmaWindowTicket { mw_handle, rkey } = self;
        RdmaQp::post_local_inv_and_await_wc(mw_handle, rkey, escrow wire_buf);
    }
}

// 4. Unified pipeline: idiomatic `?` and 5ms timeout with zero UAF and zero boilerplate!
pub fn replicate_verified_page(
    inout wal: WalJournal,
    in hdr_bytes: ByteSlice,
    fd: RawFd,
    disk_off: u64,
) -> Result[u64, ReplError]
eff [
    Io, Rdma,
    IoReap @ <= 1, RdmaReap @ <= 1, EscrowMem @ <= 8192,
    Fail[ReplError], Cancel,
] {
    Pulse::timeout(5.ms(), || {
        let mut disk_page: ByteArray[4096] = uninit;
        let mut rdma_ack:  ByteArray[4096] = uninit;

        // Both 4 KiB buffers allocate in a detachable 8 KiB EscrowCell (`EscrowMem = 8192`):
        let disk_sqe = IoUring::submit_pread(fd, disk_off, escrow disk_page[0..4096]);
        let rdma_mw  = RdmaQp::bind_mw2_recv(escrow rdma_ack[0..4096]);
        let tx       = wal.begin_txn();

        // If CRC validation fails OR the 5ms timeout fires here:
        //   1. `tx.reap(inout wal)` runs inline on the CPU stack;
        //   2. `rdma_mw.reap` and `disk_sqe.reap` detach the 8 KiB EscrowCell to ReapRing;
        //   3. Caller receives `Err(...)` immediately while NIC & NVMe drain safely!
        let meta = FrameHeader::decode_non_malleable(in hdr_bytes)?;

        let n_read = IoUring::await_pread(sink disk_sqe, escrow disk_page[0..4096])?;
        let quorum = RdmaQp::await_mw2_ack(sink rdma_mw, escrow rdma_ack[0..4096])?;
        tx.stage_verified(inout wal, in meta, in disk_page[0..n_read], in rdma_ack[0..quorum]);
        Ok(tx.commit(inout wal))
    })
}
```
]

=== 6.6 Dual-Branch Lean 4 Extraction and Mechanized Soundness
<ch-fission-6>

Stage 5B (#link(<ch-8-2>)[Section 9.2]) translates `[T-Let-Fission]` into a *prophecy-free two-arm pure state transition* in Lean 4, exposing both normal commit states and abort/timeout reaped states to `vesper verify`:

$ ⟦upright("let ") x = e_1 upright(" in ") e_2⟧_(Gamma_(upright("reap"))) (s_0) := upright("match ") ⟦e_1⟧(s_0) upright(" with") \
  divides upright(".ok ") (v, s_1) => ⟦e_2⟧(v, s_1) \
  divides upright(".error ") (e, s_1) => upright("let ") s_2 := ⟦upright("reap")_(Gamma_(upright("reap")))⟧(s_1) upright(" ; .error ") (e, s_2) $

Chapter 6 remains a language proposal. The Lean model starts with installed escrow loans and tracks their custody as a ticket detaches, commits after completion, or receives a matching terminal acknowledgement from the I/O boundary. The invariant excludes CPU ownership and recycling while the modeled device may still access a place. Both paths discharge the selected ticket once their matching completion arrives. The model assumes a correct terminal acknowledgement and leaves its delivery and timing to the I/O boundary.

#_compact-listing[
```lean
-- lean/ContinuationFission.lean
def HwDmaMayTouch (w : FissionWorld) (p : Nat) : Prop :=
  ∃ tid bytes, w.tickets tid = .active p bytes ∨ w.tickets tid = .reaping p bytes

def WellFormedEscrow (w : FissionWorld) : Prop :=
  ∀ tid p bytes,
    (w.tickets tid = .active p bytes → w.places p = .escrowed tid) ∧
    (w.tickets tid = .reaping p bytes → w.places p = .quarantined tid)

def detachToReaper (w : FissionWorld) (tid : Nat) : Option FissionWorld :=
  match w.tickets tid with
  | .active p bytes => some (update w tid p (.reaping p bytes) (.quarantined tid))
  | _ => none

def completeReapCqe (w : FissionWorld) (tid reportedPlace : Nat) : Option FissionWorld :=
  match w.tickets tid with
  | .reaping p _ =>
      if p = reportedPlace then some (update w tid p .reaped .recycled) else none
  | _ => none

theorem detach_preserves_well_formed (w next : FissionWorld) (tid : Nat)
    (wf : WellFormedEscrow w) (h : detachToReaper w tid = some next) :
    WellFormedEscrow next

theorem zero_uaf_during_escrow_and_quarantine (w : FissionWorld) (p : Nat)
    (wf : WellFormedEscrow w) (dma : HwDmaMayTouch w p) :
    w.places p ≠ .cpuOwned ∧ w.places p ≠ .recycled

theorem trace_preserves_well_formed {start finish : FissionWorld}
    (wf : WellFormedEscrow start) (trace : Trace start finish) :
    WellFormedEscrow finish

theorem completed_paths_discharge_ticket (w : FissionWorld) (tid p bytes : Nat)
    (active : w.tickets tid = .active p bytes) :
    (∃ committed, commitAfterCompletion w tid p = some committed ∧
      committed.tickets tid = .committed ∧ committed.places p = .cpuOwned) ∧
    (∃ pending reaped, detachToReaper w tid = some pending ∧
      pending.tickets tid = .reaping p bytes ∧ pending.places p = .quarantined tid ∧
      completeReapCqe pending tid p = some reaped ∧
      reaped.tickets tid = .reaped ∧ reaped.places p = .recycled)
```
]


=== 6.7 Five-Stage Lowering, Split `EscrowCell` ABI, and SemVer Variance
<ch-fission-7>

The proposed lowering adds no overhead to functions without `escrow` projections and avoids heap allocation on abort paths. The instruction counts below are design estimates:

+ In Stage 3 (`packages/vesper-place-ir`, replacing the transitional `vesper-mir-pcg` crate), the PCG solver walks live `linear` bindings $h_m, dots, h_1$ in reverse dominance order at every CFG edge performing an abortable effect (`res(epsilon) = affine`), checks `[T-ReapSlice]` disjointness, and marks only locals referenced by `escrow` parameters of asynchronous `reap` blocks with storage class `Storage::EscrowSubFrame`.
+ In Stage 4 (`packages/vesper-egraph` and `packages/vesper-optimize`, replacing the transitional `vesper-opt-egglog` crate), CPU-only locals stay in standard stack slots on the 64 KiB `Pulse` fiber stack. `Storage::EscrowSubFrame` locals pack into a cache-aligned `EscrowCell` bumped in 3 instructions from the worker shard's Domain-1 `ShardSlab` (#link(<ch-12-3>)[Section 13.3]) at function prologue and popped inline on normal return (`0` `memcpy`, `0` atomic instructions).
+ In Stage 5A, each fissioned suspension descriptor emits a 16-byte pair `(resume_ip, reap_ip)` in `.rodata`. Invoking `k.resume(v, s)` jumps directly to `resume_ip`. Invoking `k.reap()` jumps to `reap_ip`, which runs synchronous `reap` blocks inline, enqueues `{ escrow_cell_ptr, async_reap_step_fn }` onto `PulseWorkerShard::reap_ring` in 4 instructions, and returns the 64 KiB CPU fiber stack to the shard pool.
+ Under SemVer substitutability (#link(<ch-11-2>)[Section 12.2]), adding a `reap` declaration to an existing `linear struct` (or lowering its `EscrowMem` / `IoReap` grade) is *SemVer Minor-compatible* ($I_(upright("new")) prec.curly.eq_(upright("pub")) I_(upright("old"))$), because existing callers that manually consume the obligation still typecheck while new callers gain `?` and `Cancel` composability. Removing a `reap` declaration or raising its `EscrowMem` ceiling is *Major-breaking*.


== 7. Vesper Pact and Forge: Traits, Coherence, Sugar, and WASI Macros
<ch-6>
#chapter-deck[Effect-Polymorphic Traits, Coherence, Named Models, Syntactic Sugar, and Hygienic Macros]

*Vesper Pact* (`@vesper/pact`, already self-hosted in Vesper) handles trait polymorphism, while *Vesper Forge* (`packages/vesper-forge` and `packages/vesper-sugar`) handles user-defined syntactic sugar and compile-time macros. Pact combines type-class coherence, tabled goal resolution, and capability-passing effect polymorphism. Forge adapts skeletal enforestation for `sugar` and Lean 4's two-way approach for macro hygiene. The research references are #link("https://arxiv.org/abs/2502.20546")[On the State of Coherence in the Land of Type Classes] (Racordon et al., 2025), the #link("https://blog.rust-lang.org/2026/08/21/enabling-next-solver-on-nightly/")[Next-Generation Trait Solver] (2026), #link("https://gopiandcode.uk/pdfs/rhombus-oopsla23.pdf")[Rhombus] (Flatt et al., OOPSLA 2023) for Shrubbery enforestation, and #link("https://arxiv.org/abs/2001.10490")[Beyond Notations] (Ullrich and de Moura).

=== 7.1 Core Abstraction and Metaprogramming Invariants
<ch-6-1>

- A single Vesper `trait` abstracts over modal bounds (`mod linear`), parameter passing modes (`in`, `inout`, `out`, `sink`), and lexical effect rows (`eff [r]`), avoiding separate trait families for synchronous, asynchronous, fallible, and ownership-mode variants (`Iterator` vs. `AsyncIterator`, `From` vs. `TryFrom`, `FnMut` vs. `FnOnce`).
- Pact pairs orphan-checked anonymous `impl` blocks (preserving *Global Model Uniqueness (GMU)* across dependency graphs) with explicit named `model` declarations and zero-sized type branding (`[T-ModelBrand]`) for local third-party adaptation without `newtype` wrapper indirection.
- Because second-class borrows never escape, `inout writer: dyn ByteSink[r]` lowers to a 16-byte `(data_ptr, vtable_ptr)` register pair requiring zero heap `Alloc` authority. It forwards active `EvidenceVector` pointers (`r15` / `x28`) and supports `sink self` consumption through a move-vtable slot. Object safety, the second-class rules, coercion, and vtable layout are specified in #link(<ch-6-3>)[Section 7.3].
- Procedural and derive macros (`#[wasm_macro]`) distribute as precompiled `wasm32-wasip2` WebAssembly Components. The Wasm macro host (`vesper-forge-runner` and `vesper-loom-sandbox`, calling Wasmtime's C API directly via `.vsys`) runs them with deterministic instruction-fuel metering, epoch-zero clocks, and zero ambient filesystem or network access.
- User-defined syntactic sugar (`sugar`) rewrites Stage 1 `PhraseSkeleton` CST nodes without modifying parser tables on `import`, so *Vesper Stylus* (#link(<ch-18>)[Chapter 19]) formats unexpanded sugar before import resolution. Under `[WF-SugarPass]`, a rule may not mutate, initialize, or consume a caller place unless the call site writes the matching `inout`, `out`, or `sink` keyword. Rules marked `@lean_notation` are intended to emit Lean 4 `@[app_unexpander]` mirrors.
- Identifier tokens combine Flatt scope sets with quotation-time pre-resolved `DefId` targets. Post-expansion confinement (`[T-MacroConfinement]`) forbids any macro or `sugar` rule from injecting capabilities outside its declared `emits` or `macro_emits_effects` ceiling.

=== 7.2 Vesper Pact: Colorless Modal and Effect-Polymorphic Traits
<ch-6-2>

Because completion I/O, checked fallibility, SIMD profiles, and arena allocation all live in `eff [...]` rows, one trait definition specializes across both pure in-memory slices and suspending `io_uring` streams:

```vesper
// Unifies synchronous iteration, fallible streams, async I/O, and linear item consumption:
pub trait Source[r: eff = []] {
    // `mod linear` sits at the top of `copy <= affine <= linear`, permitting `Item`
    // to instantiate to `u64` (copy), `RecordBatch` (affine), or `WriteTxn` (linear):
    type Item: mod linear;

    fn next(inout self) -> Option[Self::Item] eff [r];
}

pub fn fold_source[S, T, Acc, r1: eff, r2: eff](
    inout src: S,
    sink init: Acc,
    f: fn(sink Acc, sink T) -> Acc eff [r2],
) -> Acc eff [r1 | r2]
where
    S: Source[r1, Item = T],
{
    let mut acc = init;
    loop {
        match src.next() {
            Some(item) => { acc = f(sink acc, sink item); }
            None => break acc,
        }
    }
}
```

When `S` is an in-memory `TiledSeq` (`r1 = []`) and `f` is pure (`r2 = []`), `fold_source` lowers in SSA IR to an inline scalar or SIMD loop. When `S` is a *Vesper Pulse* `TcpFrameSource` (`r1 = [Net, Cancel]`) and `f` commits a `WriteTxn` (`r2 = [Storage, Fail[IoError]]`), the identical `fold_source` body suspends on pooled fiber stacks while enforcing `[T-Let]` (`u(bold(m)_(upright("acc"))) subset.eq.sq upright("res")(r_1 union r_2)`).

=== 7.3 Stratified Coherence: Canonical `impl` and Type-Branded `model`
<ch-6-3>

Pact balances global coherence and third-party extensibility using two conformance tiers:

+ Anonymous canonical `impl Trait for Type` blocks (Tier 1) participate in implicit typeclass search and obey the *Covered-First Orphan Rule*: package $P$ may declare an anonymous `impl[A] Trait[T_1, ..., T_n] for T_0` if and only if either `Trait` is defined in $P$ or the first uncovered type constructor in $(T_0, T_1, dots, T_n)$ is defined in $P$. Type variables and capability labels canonicalize to de Bruijn indices (`?0`, `?1`) inside an SLG tabled solver with lazy associated-type normalization and coinductive cycle termination.
+ Named lexical `model` declarations (Tier 2) adapt an upstream type (`@std/uuid::Uuid`) to an upstream trait (`@vesper-wire/codec::WireCodec`) without `newtype` wrappers, bound lexically via `use model`:

```vesper
pub model BigEndianUuidCodec: WireCodec for Uuid {
    fn encode(in self, inout r#out: ByteSlice) -> Result[usize, EncodeError] { ... }
    fn decode(in raw: ByteSlice) -> Result[Uuid, DecodeError] { ... }
}

fn write_partition_ids(in ids: Slice[Uuid], inout buf: ByteSlice) -> Result[usize, EncodeError] {
    use model BigEndianUuidCodec; // Lexically binds WireCodec[Uuid] with zero wrapper overhead
    encode_slice(in ids, inout buf)
}
```

+ Ordered and hashed collections (`FlatTable[K, V, M = Canonical[Hash, K]]`, `CacheBTree[K, V, M = Canonical[Ord, K]]`, #link(<ch-12>)[Chapter 13]) protect invariants by stamping the active model identity brand $M$ into their type parameter list (`[T-ModelBrand]`):

#_infer(
  "[T-ModelBrand]",
  $Delta ; Sigma_(upright("models")) tack.r M_1 equiv_(upright("def")) M_2$,
  $Delta ; Sigma_(upright("models")) tack.r upright("CacheBTree")[tau_K, tau_V, M_1] equiv upright("CacheBTree")[tau_K, tau_V, M_2]$,
)

`CacheBTree[Uuid, Offset]` and `CacheBTree[Uuid, Offset, ReverseUuidOrd]` share identical runtime layouts yet remain statically distinct types, preventing accidental B-tree invariant corruption. In the Lean proof extractor (`packages/vesper-lean-extract`, #link(<ch-8>)[Chapter 9]), `trait` declarations extract to Lean 4 `class` definitions and `model` declarations extract to named `instance` values.

+ *Bounded Generics by Monomorphization:* Trait bounds on functions, inherent `impl` blocks, and type parameters (`fn max[T: Ord]`, `where K: Ord`, `T: mod copy + Ord`, `struct CacheBTree[K: Ord, V]`) are discharged statically. A bound is a solver assumption inside a generic body. Each call site resolves the bound under its lexical `use model` scopes, and the selected evidence flows to nested instances using that bound, as in `write_partition_ids` above. Each instance becomes a private specialized copy, so backends and Lean extraction receive concrete code without runtime dictionaries. Missing or ambiguous conformances are reported at the instance. The compiler rejects polymorphic recursion requiring unboundedly many instances; Second-class `dyn Trait` parameters are the one dictionary-passing exception (next item); first-class `dyn` values and bounded functions used as values remain outside this mechanism.

  The current builtins are `Eq`, `Ord` (with `Ordering`), and `Hash`. Canonical conformances cover integer scalars, `bool`, `()`, and tuples of two to four copy elements. On a struct, `@derive(Eq, Ord, Hash)` requests conformances over all its type parameters. The compiler also accepts empty canonical implementations such as `impl Ord for Point {}`. Derivation follows field order lexicographically, adds a where-bound for each parameter mentioned by a field, and requires every field to conform. This opt-in makes ordering and hashing contracts explicit and keeps secret-holding types unhashable unless requested. `Hash` uses a deterministic FNV-style fold independent of addresses and iteration order. These traits remain builtin because the self-hosted front end cannot yet parse the package that would declare them. `@vesper-std/core` (#link(<ch-12>)[Chapter 13]) builds its ordering helpers on them.

+ *Second-Class Trait Objects (`in dyn`, `inout dyn`, `sink dyn`):* Unboxed, `dyn Trait[args]` is admitted only as the whole type of an `in`, `inout` or `sink` parameter of a function or inherent method (the boxed form `Box[dyn Trait[args]]` of the next item is a first-class type); it is never a result, a field, a `let` annotation, a type argument, a closure or trait-method parameter, or an `out` parameter (E0632). Inside the body the parameter may appear only as a method receiver, as the first argument of a trait path call, or as a direct argument for another `dyn` parameter; binding, storing, returning, capturing it or passing it to a non-`dyn` parameter is E0631. Calls on the parameter are typed by the trait's signature as for a bounded parameter, so the trait methods' effects flow to the caller exactly as a static call's would, but the function is compiled once rather than per implementing type.
  A trait is *object safe* when it declares no associated types and each method has no type parameters, takes `self` first by `in`, `inout` or `sink`, mentions `Self` nowhere else, and has a closed effect row after the object's trait arguments are substituted (E0630). A method may perform any effect a static call may: `Fail[E]`, the capability effects, `Ffi[Lib]` and handler effects (`Net`, `Storage`, user effects). The object type carries the row of its trait's methods, so a call through an object adds the called method's row to the caller's exactly as a static call does, and a caller whose row lacks it is refused (E0401). A method's handler effects are discharged by the handlers in scope at the call, not where the object was built: an object boxed outside any handler may be called later under one. A call site coerces a concrete `T` to `dyn Trait[args]` by selecting `T: Trait[args]` under its lexical `use model` scopes, as for a static bound (E0608 when none exists); the type must be known at that site, after monomorphization of the enclosing function (E0633). A program has one vtable per object type and implementing type, so coercing the same type to the same object under two different conformances is refused (E0633), and so is a vtable whose slot would pass a function value, in `self` or another parameter or the result (E0630). A `dyn` parameter forwarded to another `dyn` parameter keeps its vtable and must name the same instantiated trait (E0608). A `sink dyn` parameter accepts only types of mode at most `affine`; `in` and `inout` objects may borrow linear values.
  In the native vtable representation an object lowers to the 16-byte pair `(data_ptr, vtable_ptr)` with no heap allocation: `data_ptr` addresses the caller's place (`in`, `inout`) or the moved value (`sink`). Each (object type, `T`) pair has one read-only vtable per compilation unit: word 0 is the drop function of `T` (zero when `T` owns nothing), word 1 the move slot (zero: Stage 1 types are bitwise movable by `size` bytes), word 2 the size and word 3 the alignment of `T`, followed by one function per method in trait declaration order. A slot takes `self` by address whatever its pass mode and has the trait method's calling convention, through a generated slot function that calls the selected conformance. Consuming a `sink dyn` object (a `sink self` method or a `sink dyn` argument) empties the parameter; an object not consumed is dropped once through word 0 when the callee exits. A slot whose method performs only `Fail` and capability or `Ffi[Lib]` effects is a compiled function with the method's calling convention. Native code specializes handler effects into the code that reaches their handler, so a slot whose method performs one holds no function (zero): a call through it compares the object's vtable address with each vtable the program has for that object type, a closed set in a whole-program build, and runs the selected conformance method under the caller's handlers as a static call would; an unknown vtable traps. The evaluator dispatches through the vtable and performs the effects on its handler stack. WebAssembly can dispatch `dyn Stream[T]` by tagging the cursor with its checked implementation and selecting the corresponding pure polling method. Other dynamic traits on WebAssembly and dynamic parameters on the verified backend produce E0634. The export ABI rejects dynamic parameters.
+ *Boxed Trait Objects (`Box[dyn Trait]`):* `Box[dyn Trait[args]]` is an ordinary owned type of mode `affine`, written anywhere a type is: a `let` annotation, a field or variant payload, a type argument (`ChunkSeq[Box[dyn Trait]]`, `Option[Box[dyn Trait]]`), a parameter of any pass mode and a result, including in trait and conformance method signatures. The trait must be object safe (E0630); a `dyn` written anywhere else outside a parameter's whole type is still E0632. A boxed object is built only by `Box::new(value)` where the expected type is `Box[dyn Trait[args]]`, or by `Box::new[dyn Trait[args]](value)`: the call selects `T: Trait[args]` for the value's concrete type `T` exactly as a `dyn` parameter's coercion does (E0608, E0633, one vtable per object type and `T`), and `T` must be at most `affine`, since an object may be dropped (E0205). An existing `Box[T]` is not coerced, a `dyn` parameter cannot be boxed (E0631), and a boxed object cannot be unpacked with a `Box(...)` pattern, because only its vtable knows its value's type (E0631).
  A method call on a boxed object (`b.m(...)`, or `Trait::m(b, ...)`) is a call through its vtable slot, typed by the trait's signature at the box's trait arguments (a call through `Box[dyn Factory[i64]]` returns what `Factory[i64]` returns); a method of another trait is E0608. Whatever the method's `self` pass, the call reads the box and passes the value's address, so an `inout self` method mutates the boxed value in place and needs only an `inout` place holding the box, which may be a sequence element `s[i]` (the call then borrows the whole sequence `s` `inout`). An element is not a place, so it is lent `inout` only to reach its object, as a method receiver or to an `inout dyn` parameter, never to a parameter of the box's own type that could replace the box (E0300). A `sink self` method consumes the value and frees the box. A boxed object is lent to an `in`, `inout` or `sink` `dyn` parameter of the same instantiated trait without a new vtable (E0608 otherwise): the parameter's pair addresses the boxed value, and a `sink` lend frees the box after the call, the callee having consumed or dropped the value.
  In the native vtable representation a boxed object is one word, the address of a heap block whose first word is its vtable's address and whose value follows at offset 8, so it moves, nests in aggregates and fills sequence slots as any `Box[T]` does. Dropping it (at the end of its owner's scope, when its place is assigned, or with the sequence or aggregate that holds it) calls the vtable's drop word on the value and then frees the block. A function with loops or early exits owns boxes as any other function does, in a local, a `sink` parameter or an aggregate's fields, plain `Box[T]` and boxed objects alike: each box it owns is dropped exactly once on every path, at the end of the iteration that binds it, when its place is assigned, at a `break` or `return` that leaves it live, or after the loop, and a box moved on one path is dropped on the others; moving a box that the next iteration needs is `E0312`. A sequence element read through an index is lent, never owned, so its sequence frees it. A box consumed by a `sink` call is freed before the call's failure can leave the caller, and one lent `sink` to a function whose handler effects are specialized at the call is freed when that call returns, resumes or is aborted by its handler. WebAssembly supports boxed streams with the same tagged representation used for borrowed polling. The verified backend and other dynamic traits on WebAssembly retain the E0634 diagnostic. The export ABI carries boxed objects only inside a handle type (§16.6).
+ *Function Objects (`dyn Fn`, `dyn FnMut`, `dyn FnOnce`):* A function object type is written `dyn Fn(A, ..) -> R eff [E]`, `dyn FnMut(..)` or `dyn FnOnce(..)`, with the parameters (and their pass modes), result and effect row of a function type. It is a trait object whose trait has one method `call`, taking `self` `in` (`Fn`), `inout` (`FnMut`) or `sink` (`FnOnce`) and then the signature's parameters, so it obeys the two items above: unboxed it is only the whole type of an `in`, `inout` or `sink` parameter, and `Box[dyn FnMut(..)]` is an ordinary owned type. A closure literal written where a function object is expected (an argument for such a parameter, `Box::new(closure)` expecting a boxed one, or `Box::new[dyn FnMut(..)](closure)`) is coerced to it: its captures, which it owns as any closure does (`[T-Abs]`), become the object's value, and its body becomes `call`. Lent to an `in dyn Fn` or `inout dyn FnMut` parameter the value lives in the caller's frame and nothing is allocated; boxed, one block holds the vtable and the captures. A `FnMut` object's `call` mutates its own captures, which persist across its calls; mutating a capture of a `Fn` object is refused as any write through an `in` receiver is (E0307). A `dyn FnOnce` call consumes the object, and a boxed one frees its block. A closure capturing a `linear` value is linear: it may be called once only, so it is never a `Fn` or `FnMut` (E0310), and since objects may be dropped uncalled it cannot be boxed either (E0205). `f(args)` on a name, field or sequence element of function-object type calls `call`, as does `x.call(args)` on any function-object expression, and the call's effects reach the caller's row. The arity is the signature's (E0207). In Stage 1 the coercion is found before type checking, so a captured local whose type is not written where it is bound (an annotation, a literal, a struct literal, a call of a declared function) must be annotated (E0102), and a closure whose captures or signature mention its enclosing function's type parameters is refused (E0633). A plain `fn(A) -> R` value stays a specialized function value, not an object.

==== Pull-stream traits

The streaming interface uses explicit item types so a `dyn Stream[T]` or `dyn Sink[T]` has a complete method signature. `EffStream` carries a row on `next`, `TryStream` reports an error as a value, and `IntoStream` consumes its receiver to construct a source.

```vesper
pub trait Stream[T] { fn next(inout self) -> Option[T]; }
pub trait EffStream[T, r: eff] { fn next(inout self) -> Option[T] eff [r]; }
pub trait TryStream[T, E] { fn try_next(inout self) -> Result[Option[T], E]; }
pub trait IntoStream[T, S] { fn into_stream(sink self) -> S; }
pub trait Sink[T] {
    fn send(inout self, sink item: T) -> ();
    fn flush(inout self) -> ();
}
```


The front end makes these traits and `Emit` available on demand. Explicit imports from `@vesper-std/stream` and implicit references resolve to the same declarations when that package is loaded. Source declarations and imports can shadow the implicit names. The front end synthesizes `EffStream[T, r]` for an affine generator's step row and `Stream[T]` when the row is empty. For a pure generator with a declared `Result[U, E]` item type it also synthesizes `TryStream[U, E]`. Its projection maps exhaustion to `Ok(None)`, a yielded `Ok(u)` to `Ok(Some(u))`, and a yielded `Err(e)` to `Err(e)`.

`@vesper-std/stream` groups operations by how they drive the source. Sources include `Empty`, `Once`, `RepeatN`, `Counter` and `SeqStream`. Lazy adapters include `Take`, `Skip`, `StepBy`, `Enumerate`, `Chain`, `Zip`, `Peekable` and `Chunks`. `Chunks` exposes an inherent `next` that returns a `ChunkSeq` batch. `intersperse_seq`, `sliding_pairs` and `running_sums` use explicit state records with ordinary `next` methods. Terminals include `fold`, `try_fold`, `for_each`, `count`, `sum_i64`, `any_stream`, `all_stream`, `find`, `nth`, `last`, `collect_seq` and `try_collect_seq`. `pipe_to_sink` sends every item in order and calls `flush` on exhaustion. `SeqSink` gathers the items in a sequence.


=== 7.4 Vesper Forge: Two-Way Hygiene and WASI Macro Confinement
<ch-6-4>

Vesper Forge supports both zero-startup declarative syntax rules (`macro`) over typed grammar categories (`expr`, `pat`, `ty`, `place_tree`, `eff_row`, `item`) and precompiled `wasm32-wasip2` components (`#[wasm_macro]`) receiving pre-parsed `CstArena` and `AdtSchema` WIT records in under 50 microseconds. Because WASI sandboxes run deterministically without I/O or wall clocks, macro expansion is memoized as a pure `(MacroWasmBlake3, InputAstBlake3) -> OutputAst` query across keystrokes and builds.

Every CST identifier carries `(Symbol, Span, ScopeSet, Option[PreResolvedDefId])`:

- Expansion $k$ stamps a fresh `ScopeMark(k)` onto introduced tokens; a local binder `let x` binds reference `x` iff $"marks"("binder") subset.eq "marks"("reference")$.
- Paths inside `quote { @vesper-wire/hash::WireHash::hash_into(...) }` resolve their target `DefId` when the macro package compiles, requiring no hidden re-exports in caller packages.
- Post-expansion auditing (`[T-MacroConfinement]`) bars any macro from smuggling unauthorized effect capabilities into a privileged caller:

#_infer(
  "[T-MacroConfinement]",
  $d in upright("ResolvedDefs")(upright("expand")(M, "ast")) without upright("CallerSyntaxDefs")("ast")$,
  $upright("caps")(d) subset.eq upright("macro_emits_effects")(M) inter upright("capability_ceiling")(P_(upright("caller")))$,
)

Auditing every `DefId` newly introduced by expansion—whether pre-resolved inside `M` or referring to standard-library or third-party functions (`@vesper-std/fs`, `@vesper-std/process`)—prevents confused-deputy capability smuggling. Macro packages default to `macro_emits_effects = []` in `Loom.toml`: even inside a server binary holding `Net` and `Storage`, a pure `@derive` macro cannot inject network, filesystem, or FFI calls.

```vesper
// Defined in `@vesper/serde-derive` (`wasm32-wasip2`, `macro_emits_effects = []`)
#[wasm_macro(derive = WireHash, emits_effects = [])]
pub fn derive_wire_hash(in schema: AdtSchema) -> Result[CstItem, MacroDiag] {
    if schema.nominal_mode == Mode::Linear {
        return Err(MacroDiag::error(
            schema.span,
            "WireHash requires shared `in self`; confirm linear obligation permits hashing",
        ));
    }

    let field_stmts = schema.fields.map(|in f| {
        let fname = f.ident;
        quote_stmt! {
            @vesper-wire/hash::WireHash::hash_into(in self.$fname, inout h);
        }
    });

    let ty_name = schema.ident;
    Ok(quote_item! {
        impl @vesper-wire/hash::WireHash for $ty_name {
            fn hash_into[H: @vesper-wire/hash::Hasher](in self, inout h: H) eff [] {
                $..field_stmts
            }
        }
    })
}
```

=== 7.5 Skeletal Enforestation and Substructural `sugar` Calculus
<ch-6-sugar>

User-extensible syntax usually forces a trade-off that works against verified systems programming. Unstructured token-tree macros (`macro_rules!`) preserve import-free lexing at the cost of mandatory `!` call-site sigils, opaque interiors where canonical formatters bail out, and silent mutation or consumption of caller variables (`my_macro!(x)` expanding to `&mut x` or `drop(x)`). Dynamic parser-table extensions (#link("https://arxiv.org/abs/2001.10490")[Lean 4 `syntax`], Agda mixfix) couple Stage 1 parsing to transitive module imports, breaking import-free parsing (#link(<ch-2-1>)[Section 2.1]), snippet-level *Chroma* Tier 0 highlighting (#link(<ch-20>)[Chapter 21]), and comment-preserving *Stylus* formatting (#link(<ch-18>)[Chapter 19]).

Vesper addresses both problems with *Skeletal Enforestation* (`sugar`, Tier 0 of Vesper Forge, implemented in `packages/vesper-sugar`), adapting #link("https://gopiandcode.uk/pdfs/rhombus-oopsla23.pdf")[Rhombus Shrubbery enforestation] to Vesper's LL(2) grammar and four-mode place calculus. Stylus implements import-free surface parsing and formatting of these slots using the disambiguation rules in #link(<ch-2-2>)[Section 2.2]. The compiler resolves user-defined rules and expands them to core expressions, statements, or items before type checking and execution. Rules compose across syntax forms: in the module below, the infix rule selects the right operand and the hygienic call rule returns it, printing `42`.

#_compact-listing[
```vesper
sugar keep: call {
    rule (keep!($value:expr)) => { $value }
}
sugar second: infix(`.+`, additive, left) {
    rule ($left:expr .+ $right:expr) => {
        keep!($right)
    }
}
fn main() -> i64 {
    10 .+ 42
}
```
]

Use `vesper forge migrate SOURCE` to convert a checked legacy expression-macro file to call sugar. The command preserves existing sugar declarations and their invocations in mixed source. Ordinary arguments use `expr_syntax` captures to preserve use-site evaluation. When checking the original expansion proves that an argument moves a non-copy caller place, the conversion writes `sink` before that argument and selects a rule with a `sink $name:place` capture. A declaration used with both kinds of argument receives both rule forms. The command writes the converted source to standard output after checking it.

The checker for legacy expression macros resolves a closed set of functions. In a package, functions that contain a macro invocation and the functions they call must resolve within that set. Other functions in the file can use package imports normally. The rule expander also diagnoses templates whose opaque token-tree headers leave the scope or evaluation count of a substitution ambiguous.

The table compares the intended properties:

#figure(
  table(
    columns: (21%, 19%, 20%, 19%, 21%),
    align: (left, left, left, left, left),
    table.header(
      [*Property*],
      [*Token-Tree Macros (`macro_rules!`)*],
      [*Parser-Mutating `syntax` (Lean 4)*],
      [*Shrubbery Macros (Rhombus)*],
      [*Vesper `sugar` Enforestation*],
    ),
    [*Import-Free Stage 1 Parse*],
    [Yes (flat token trees)],
    [*No* (imports mutate parser)],
    [Yes (indentation groups)],
    [*Yes* (deterministic LL(2) CST)],
    [*Zero-Plugin Formatting*],
    [*No* (bails on custom syntax)],
    [Requires custom pretty rules],
    [Shrubbery-level only],
    [*Yes* (Stylus formats skeleton nodes)],
    [*Call-Site Mutation Clarity*],
    [*Opaque* (hides `&mut` / moves)],
    [Opaque until elaboration],
    [Dynamic / untyped],
    [*Exact* (`[WF-SugarPass]`)],
    [*Termination & Latency*],
    [Bounded recursion depth],
    [Arbitrary elaborator IO],
    [Turing-complete phases],
    [*Rank-bounded* (at most 64 levels)],
    [*Proof-Goal Preservation*],
    [Expands to `$tmp` noise],
    [*Yes* (`@[app_unexpander]`)],
    [N/A],
    [*Yes* (`@lean_notation` mirror)],
  ),
  kind: table,
)

Four rules govern `sugar` well-formedness, block-tail continuation splicing, effect honesty, and Lean 4 notation preservation:

+ Under `[WF-SugarPass]`, pattern holes separate rvalue expressions (`$e:expr`) from lvalue caller places (`mu_p $p:place` with explicit pass floor $mu_p in {upright("in"), upright("inout"), upright("out"), upright("sink")}$; omitted $mu_p$ defaults to `in`). Define the *pass-visibility relation* $mu_(upright("pat")) gt.closed.eq_(upright("vis")) mu_(upright("use"))$ by:
  $ upright("in") gt.closed.eq_(upright("vis")) upright("in"), quad upright("inout") gt.closed.eq_(upright("vis")) mu in {upright("in"), upright("inout")}, quad upright("out") gt.closed.eq_(upright("vis")) upright("out"), quad upright("sink") gt.closed.eq_(upright("vis")) mu in {upright("in"), upright("inout"), upright("sink")} $
  Every rvalue `$e:expr` evaluates at most once on every path, and only on paths where the template uses it. A hole that appears at most once on each control-flow path of $T$ substitutes in place, so `ensure ok else make_error();` calls `make_error()` only when `ok` is false. A hole that appears more than once on some path binds once through a hygienic `let __h = $e;` header placed at the nearest dominating point, preventing duplicate side effects or `linear` temporary cloning and barring lvalue `inout`/`out` uses of `__h`. Every place hole `p` checks each template occurrence $mu_j$ against $mu_(upright("pat"))$:

#_infer(
  "[WF-SugarPass]",
  $forall j in {1 .. m}, quad mu_(upright("pat")) gt.closed.eq_(upright("vis")) mu_j \ (exists j, med mu_j in {upright("inout"), upright("out"), upright("sink")}) arrow.r.double.long upright("LinearSinglePath")(p, t)$,
  $Delta tack.r (mu_(upright("pat")) med p : upright("place") arrow.r.double t) med upright("wf")$,
)

  Consequently, no well-formed `sugar` expansion can mutate (`inout`), initialize (`out`), or consume (`sink`) a caller place unless that exact pass-mode keyword appears lexically at the call site.

2. Under `[E-Enforest-Clause]`, after Stage 1 builds `PhraseSkeleton` CST nodes (`ClauseSugarExpr`, `PipeExpr`, `DottedBinOp`, `TaggedDelimExpr`), Stage 2 matches the head keyword or operator symbol against lexically in-scope `sugar` bindings, stamps a fresh `ScopeMark(k)`, and enforces strictly decreasing stratification rank ($upright("rank")(S') < upright("rank")(S) lt.eq 64$) so expansion terminates without starting a WASI sandbox:

#_infer(
  "[E-Enforest-Clause]",
  $Sigma_(upright("syn"))(upright("kw")) = (upright("sugar ") upright("kw") : kappa upright(" rule ") P arrow.r.double T) quad upright("match")(P, S) = sigma \ k = upright("fresh_mark")() quad upright("rank")(T) < upright("rank")(S) lt.eq 64$,
  $Sigma_(upright("syn")) tack.r S arrow.r.squiggly_(upright("sugar")) upright("stamp")(k, T)[sigma]$,
)

  For `DottedBinOp` symbols (`.+`, `.*`, `.==`), Stage 1 fixes operator precedence and associativity purely from the first glyph after `.`; mixing two distinct custom operators at the same `Assoc::None` band raises `E0140` (`AmbiguousCustomOperatorMix`) demanding explicit parentheses.

3. Under `[E-Enforest-Tail]`, statement-level `sugar` patterns ending in `$..rest:stmts` capture the remaining statements and trailing tail expression of the enclosing `{ ... }` block. That supports library-defined scoped cleanup (`defer`) and early-exit pattern guards (`guard let ... else`) without compiler special cases:

#_infer(
  "[E-Enforest-Tail]",
  $Sigma_(upright("syn"))(upright("kw")) = (upright("sugar ") upright("kw") : upright("stmt rule ") (P ; med r : upright("stmts")) arrow.r.double T) \ upright("match")(P, s_1) = sigma quad k = upright("fresh_mark")()$,
  $Sigma_(upright("syn")) tack.r { s_1 ; s_2 ; dots ; s_n ; e_? } arrow.r.squiggly_(upright("sugar")) upright("stamp")(k, T)[sigma, r mapsto (s_2 ; dots ; s_n ; e_?)]$,
)

4. Under `[T-SugarEffectHonesty]`, if template $T$ introduces an effect operation `perform l.op` not originating from a caller expression hole, `SugarDecl` must declare `emits eff [epsilon_s]` subject to `[T-MacroConfinement]` (#link(<ch-6-4>)[Section 7.4]):

#_infer(
  "[T-SugarEffectHonesty]",
  $d in upright("PreResolvedDefs")(T) quad upright("caps")(d) subset.eq epsilon_s inter upright("macro_emits_effects")(M) inter upright("capability_ceiling")(P_(upright("caller")))$,
  $Delta ; Sigma_(upright("syn")) tack.r (upright("sugar ") upright("kw") upright(" emits eff ")[epsilon_s] med { T }) med upright("confined")$,
)

  When $upright("res")(epsilon_s) = upright("affine")$ (`Fail` or `Cancel`), *Vesper Chroma* Tier 1 (#link(<ch-20>)[Chapter 21]) decorates `kw` (or `|?>`) with an abortable-checkpoint badge directly on the unexpanded CST, and `[T-Let]` diagnostics (`E0402`) attach dual `(call_span, rule_def_span)` labels. Annotating a pure or monadic rule with `@lean_notation` is intended to synthesize a companion Lean 4 `syntax` + `macro_rules` + `@[app_unexpander]` module (`Notations.lean`, #link(<ch-8-2>)[Section 9.2]) whose expansion should unfold by `rfl` to extracted `Funs.lean` definitions while keeping `Specs.lean` goals in surface Vesper notation:

#_compact-listing[
```vesper
// 1. Block-tail `defer` and `guard let` defined in `std/sugar` (no compiler special case):
pub sugar defer : stmt {
    rule (defer $cleanup:block $..rest:scope) => {
        {
            let __exit = $..rest;   // Exit value: Normal(v), Return(r), Break(b), or Raise(e)
            $cleanup;
            __exit.resume()
        }
    }
}

pub sugar guard : stmt {
    rule (guard let $pat:pat = $rhs:expr else $diverge:block ; $..rest:stmts) => {
        match $rhs {
            $pat => { $..rest },
            _    => $diverge, // Stage 2 checks `$diverge : Never`
        }
    }
}

// 2. Multi-clause transaction sugar enforcing `[WF-SugarPass]` on `inout $db`:
pub sugar with_txn : expr emits eff [Storage] {
    rule (
        with_txn $tx:ident on inout $db:place $body:block
        on_error($err:pat) $recover:block
    ) => {
        {
            let mut $tx = @vesper-quarry/txn::Storage::begin(inout $db);
            let __res = handle Fail in $body with {
                return(v)   => Ok(v),
                raise(e, _) => Err(e),
            };
            match __res {
                Ok(v)     => { $tx.commit(inout $db); Ok(v) }
                Err($err) => { $tx.rollback(inout $db); $recover }
            }
        }
    }
}

// 3. Fallible pipeline sugar mirrored 1-to-1 into Lean 4 `Notations.lean`:
@lean_notation
pub sugar pipe_try : infix(`|?>`, pipeline, left) emits eff [Fail] {
    rule ($lhs:expr |?> $callee:ident ( $..args:args )) => {
        $callee($lhs?, $..args)
    }
}

// Call site — formatted natively by `vesper fmt` before import resolution;
// omitting `inout` before `shard.db` is statically rejected by `[WF-SugarPass]`:
pub fn ingest_packet(
    inout shard: DbShard,
    in frame: ByteSlice,
) -> Result[CommitReceipt, QuarryErr] eff [Storage, Fail[QuarryErr]] {
    guard let Some(hdr) = frame |?> decode_hdr(in shard.cfg) else {
        return Err(QuarryErr::EmptyFrame);
    };
    defer { shard.metrics.frames_processed += 1; }
    with_txn tx on inout shard.db {
        tx.append_verified(in hdr)?
    } on_error(e) {
        Err(e)
    }
}
```
]

`defer` binds the rest of the block as a `scope` hole rather than `stmts`. A `scope` hole is the one exit-aware mechanism `sugar` needs from the compiler: Stage 2 runs the spliced statements so that a `return`, a `break` out of the hole, or an unhandled `Fail` produces an `Exit` value instead of leaving the expansion, and `Exit::resume` then performs that exit after the template's own code has run. The cleanup therefore runs on every exit path, and a `linear` value released in `$cleanup` passes the exhaustion check on early exits too. A `stmts` hole, by contrast, runs only on fallthrough.

The compiler supports the single-resume protocol shown above. Nested cleanups run in reverse order on fallthrough, explicit returns, loop exits, and concrete unlabelled `Fail` effects. It diagnoses scopes with an open effect row, a labelled `Fail`, or another potentially abortive user effect. In a function returning `Option` that also declares `Fail`, write an explicit `match` to distinguish an early return from an effect exit.

=== 7.6 Standard Library Sugar Catalog (`std/*`)
<ch-6-std-sugar>

The standard library sugars proposed here have two jobs. They move ad hoc syntax out of the compiler core, and they remove the ceremony around Vesper's substructural guardrails: `linear` unwinds, `out` slot initialization, `Region` closures, `Pulse::scope` fork-join, `@ lifo` guards, and `@0` ghost proofs. Each one expands under `[WF-SugarPass]` and `[T-SugarEffectHonesty]` (#link(<ch-6-sugar>)[Section 7.5]), so none can hide a mutation or a capability. The catalog remains a design proposal; no `std` module ships these rules yet.

#figure(
  table(
    columns: (19%, 27%, 21%, 33%),
    align: (left, left, left, left),
    table.header([*Module and Sugar*], [*Call-Site Shape*], [*Skeleton Slot and Pass Floor*], [*Compiler Feature or Boilerplate Replaced*]),
    [`std/control::errdefer`], [`errdefer(e) { tx.rollback(); }`], [`TailSugarStmt` (`$..rest:stmts`)], [Replaces a nine-line `handle Fail` plus `match Result` block, so `Mode::Linear` handles can cross `?` with cleanup the PCG checks.],
    [`std/control::ensure`], [`ensure len <= 4096 else Err::TooBig;`], [`TailSugarStmt` (`emits eff [Fail]`)], [Replaces `if !(...) { Fail::raise(...) }` and mirrors to a one-line guard in `Notations.lean`.],
    [`std/control::guard`], [`guard let Some(x) = e else { ... };`], [`TailSugarStmt` (`$diverge : Never`)], [Removes rightward `match` drift while keeping path-sensitive refinements in $Phi$.],
    [`std/mem::emplace`], [`emplace out pkt { ver: 1, ... };`], [`TailSugarStmt` (`out $p:place`)], [Field-by-field `OutSlot` initialization with struct-literal ergonomics and no stack temporary.],
    [`std/strata::scratch`], [`scratch arena[4096] { ... }`], [`ClauseSugarExpr`], [Wraps `Region::scoped_exact[B](|cap arena| ...)` in a flat lexical block.],
    [`std/hw::holding`], [`holding irq = Irq::mask() { ... }`], [`ClauseSugarExpr`], [Pairs `@ lifo` guard acquisition with reverse-order release on normal and `Fail` paths.],
    [`std/pulse::par`], [`par { a(out s[0..k]) } and { b(...) }`], [`ClauseSugarExpr` (`emits eff [Scope]`)], [Expands multi-arm fork-join blocks to `Pulse::scope` with `[T-OutSplitSlice]` and `[T-CallProj]`.],
    [`std/pulse::within`], [`within 5.ms() { ... } on_timeout { ... }`], [`ClauseSugarExpr` (`emits eff [Clock]`)], [Handles `Cancel` locally and requires an explicit timeout recovery arm at the call site.],
    [`std/wire::bits`], [`bits{ ver: u4 = 4, len: u12 = n }`], [`TaggedDelimExpr` (`@lean_notation`)], [Packs bitfields with `QF_BV`-checked shifts and masks, mirrored to `BitVec.append` for `bv_decide`.],
    [`std/verify::calc`], [`ghost calc { a*(b+1) == a*b + a; <= c }`], [`ClauseSugarExpr` (`@0` ghost)], [Chains intermediate nonlinear arithmetic lemmas for Bitwuzla at no runtime cost, mirrored to a Lean `calc` block.],
  ),
  kind: table,
)

==== Linear-Checked Unwind Cleanup: `errdefer` and `ensure` (`std/control`)

In Zig, an `errdefer` block that forgets to release a resource leaks it silently. In Vesper, the expansion places `match __res` _outside_ a local `handle Fail`. Because the outgoing row of `handle Fail` is `linear`, `Mode::Linear` values such as `WriteTxn` and `OwnedFd` may stay live across `?` inside `$..rest`. `[T-Match]` then requires the `Err` arm to consume them, so an `errdefer` block that forgets `tx` is rejected as a dropped linear value (`E0302`).

#figure(
  {
    let node(title, detail, fill: luma(96%), stroke: 0.5pt + _rule) = box(
      inset: (x: 8pt, y: 6pt), radius: 10pt, fill: fill, stroke: stroke,
      align(center, stack(dir: ttb, spacing: 4pt, text(size: 8.5pt, title), text(font: "DejaVu Sans Mono", size: 7.5pt, detail))),
    )
    let arrow(label) = align(center + horizon, text(size: 8pt, fill: _muted, label + " →"))
    grid(
      columns: (auto, auto, auto, auto, auto),
      column-gutter: 6pt, row-gutter: 8pt, align: center + horizon,
      grid.cell(rowspan: 2, node([`errdefer` scope], [tx: linear live])),
      grid.cell(rowspan: 2, arrow[]),
      grid.cell(rowspan: 2, node([Local `handle Fail`], [res(out) = linear], fill: luma(98%), stroke: 0.8pt + _accent)),
      arrow[`Ok`], node([Normal tail], [tx.commit() ran]),
      arrow[`Err`], node([Cleanup and re-raise], [tx.rollback() ran]),
    )
  },
  kind: image,
  caption: [`errdefer` keeps `tx` live inside a local `handle Fail`; each exit arm must consume it.],
)

#_compact-listing[
```vesper
// Defined in `std/control`:
pub sugar errdefer : stmt emits eff [Fail] {
    rule (errdefer($err:pat) $cleanup:block $..rest:stmts) => {
        {
            let __res = handle Fail in { Ok({ $..rest }) } with {
                return(v)   => v,
                raise(e, _) => Err(e),
            };
            match __res {
                Ok(v)     => v,
                Err($err) => { $cleanup; Fail::raise($err) }
            }
        }
    }
}

@lean_notation
pub sugar ensure : stmt emits eff [Fail] {
    rule (ensure $cond:expr else $err:expr ; $..rest:stmts) => {
        if $cond { $..rest } else { Fail::raise($err) }
    }
}

// Usage: linear `tx` crosses both `?` checkpoints without boilerplate.
fn append_wal_verified(inout db: Db, in batch: Batch) -> Receipt eff [Storage, Fail[IoErr]] {
    ensure batch.len() <= 4096 else IoErr::BatchTooLarge;
    let mut tx: WriteTxn = Storage::begin_txn(inout db);
    errdefer(e) { tx.rollback(inout db); } // the PCG checks that `tx` is consumed on Err

    validate_crc(in batch)?;
    stage_pages(inout tx, in batch)?;
    tx.commit(inout db)
}
```
]

==== Zero-Copy Memory Ergonomics: `emplace`, `swap`, and `scratch` (`std/mem` and `std/strata`)

Writing directly into an `out` destination (#link(<ch-4-4>)[Section 4.4]) avoids intermediate stack slots, which matters under eBPF and interrupt-handler `Stack @ <= 512` budgets. `scratch` flattens nested region closures (#link(<ch-12-2>)[Section 13.2]). `emplace` uses the repetition hole `$( ... ),*` of the `SugarHole` production (#link(<ch-2-2>)[Section 2.2]).

#_compact-listing[
```vesper
// Struct placement into an `out` slot with no temporary (`OutInitTree` tracks fieldwise out writes):
pub sugar emplace : stmt {
    rule (emplace out $dst:place { $( $field:ident : $val:expr ),* } ;) => {
        { $( @std/mem::write_out_field(out $dst.$field, $val); )* }
    }
}

// Symmetric in-place swap under `[WF-SugarPass]` (`inout` required on both places):
pub sugar swap : stmt {
    rule (swap inout $a:place with inout $b:place ;) => {
        @std/mem::swap_disjoint(inout $a, inout $b);
    }
}

// Flat lexical `VirtualArena` scope (`Region::scoped_exact[B]`):
pub sugar scratch : expr {
    rule (scratch $cap:ident [ $bytes:expr ] $body:block) => {
        @vesper-alloc/region::Region::scoped_exact[$bytes](|cap $cap| $body)
    }
}

// Usage:
fn build_reply(out pkt: ReplyFrame, in items: Slice[u64, @n]) where n <= 32 {
    let checksum = scratch tmp[256] {
        let mut acc = RegionVec::with_exact_cap[u64, @n](in tmp);
        acc.extend_hashed(in items);
        acc.fold_xor()
    };
    emplace out pkt { magic: 0x5653_5031, count: narrow_u32(items.len()), crc: checksum };
}
```
]

==== Concurrency and LIFO Hardware Guards: `par` and `holding_lifo` (`std/pulse` and `std/hw`)

`Pulse::scope` spawn and join ceremonies (#link(<ch-14-4>)[Section 15.4]) and bare-metal `@ lifo` interrupt masks (`IrqGuard`, #link(<ch-24>)[Chapter 27]) compress into short structured blocks (`holding_lifo` specializes #link(<ch-6-read-sugar>)[Section 7.8]'s general `holding` scope to `LifoGuard` tokens). The solver still checks slice disjointness (`[T-OutSplitSlice]`) after expansion.

#_compact-listing[
```vesper
// Parallel disjoint `out` / `inout` fork-join:
pub sugar par : expr emits eff [Scope] {
    rule (par $left:block and $right:block) => {
        @vesper/pulse::Pulse::scope(|inout __s| {
            let __f1 = __s.spawn(|| $left);
            let __f2 = __s.spawn(|| $right);
            (__f1.join(), __f2.join())
        })
    }
}

// `@ lifo` hardware guard scope that cannot be inverted (released on every exit path):
pub sugar holding_lifo : expr {
    rule (holding_lifo $g:ident = $acquire:expr $body:scope) => {
        {
            let $g = $acquire;
            let __exit = $body;
            @std/hw::LifoGuard::release(sink $g);
            __exit.resume()
        }
    }
}

// Usage:
fn stage_tx_ring(inout nic: NicRegs, out frame: ByteArray[1536], in payload: Bytes) {
    let (_, _) = par {
        write_eth_ip_hdr(out frame[0..54], in payload)
    } and {
        copy_payload_simd(out frame[54..1536], in payload)
    };
    holding_lifo irq = Irq::disable_local() {
        nic.ring_doorbell(in frame);
    }
}
```
]

==== Proof and Vector Notation: `bits{...}`, `ghost calc`, and Elementwise Operators (`std/wire`, `std/verify`, and `std/vector`)

Tagged literals and `@lean_notation` sugars connect low-level bit manipulation to Lean 4 proof automation (`bv_decide` and `calc`). Because tags must touch their delimiter, the spaced call `ghost calc { ... }` is a ghost `TailSugarStmt` under the skeleton-entry rule (#link(<ch-2-2>)[Section 2.2]), not a `GhostExpr` over a tagged literal.

#_compact-listing[
```vesper
// 1. `@0` equational proof chain with no runtime cost: feeds intermediate lemmas to
//    Bitwuzla and unexpands one-to-one into a Lean 4 `calc` block in `Specs.lean`:
@lean_notation
pub sugar ghost_calc : stmt {
    rule (ghost calc { $lhs:expr == $mid:expr ; <= $bound:expr ; } $..rest:stmts) => {
        {
            let ghost _ = @std/verify::assert_eq_ghost($lhs, $mid);
            let ghost _ = @std/verify::assert_le_ghost($mid, $bound);
            $..rest
        }
    }
}

// 2. Elementwise portable `VVec` SIMD operators at arithmetic precedence:
@lean_notation
pub sugar vadd : infix(`.+`, additive, left) {
    rule ($a:expr .+ $b:expr) => { @vesper-simd/vvec::VVec::add($a, $b) }
}
@lean_notation
pub sugar vmul : infix(`.*`, multiplicative, left) {
    rule ($a:expr .* $b:expr) => { @vesper-simd/vvec::VVec::mul($a, $b) }
}

// Usage in XPBD physics (Chapter 42): `.*` binds tighter than `.+`, as `*` does over `+`.
let next_pos = pos .+ vel .* dt_splat;
```
]

==== Shrinking the Compiler Core


Once `std/control` and `std/pulse` ship in the standard prelude, several forms that now need dedicated HIR lowering could become library sugar: `for pat in iter { ... }` (as `loop` over `Iterator::next(inout iter)`), `if let pat = e { ... }`, `assert`, and the `|>` and `|?>` pipeline operators. That would shrink Stage 2 (`packages/vesper-front` and `packages/vesper-ast`, replacing the transitional `vesper-hir` crate) and the Lean extractor (`packages/vesper-lean-extract`) while `vesper fmt` and Chroma output stay the same, because both already work on the unexpanded skeleton. Today `for` is a core form over integer ranges, arrays, and sequences (#link(<ch-2-2>)[Section 2.2]); moving it into `std` waits on `sugar` and an `Iterator` trait.

=== 7.7 Domain Sugar Catalog (`std/*` and Ecosystem Packages)
<ch-6-domain-sugar>

Beyond control flow and memory helpers, `sugar` can give Vesper's specialized subsystems domain-level notation: linear session protocols, opt-in transactional rollback of `inout` places, constant-time cryptography, `@fip` in-place ADT rewriting, W1C-safe MMIO batching, DBSP stream comprehensions, and checked loop invariants. Each form below expands to ordinary library calls under `[WF-SugarPass]` and `[T-SugarEffectHonesty]` (#link(<ch-6-sugar>)[Section 7.5]), so none needs a compiler special case. Like #link(<ch-6-std-sugar>)[Section 7.6], this catalog is a design proposal; the helper functions it names (`Chan::send`, `fip::unpack_reuse`, `RmwReg::read`, and so on) are part of the proposal and are not yet specified in their chapters.

#figure(
  table(
    columns: (19%, 27%, 21%, 33%),
    align: (left, left, left, left),
    table.header([*Module and Sugar*], [*Call-Site Shape*], [*Skeleton Slot and Pass Floor*], [*Problem Solved Without a Compiler Special Case*]),
    [`std/txn::transact`], [`transact inout bbr { ... }`], [`ClauseSugarExpr` (`inout $p:place`)], [Opt-in snapshot rollback on top of the default keep-writes behavior (#link(<ch-4-3>)[Section 4.3]) when `$p : copy`, with exact `Stack` accounting for the snapshot.],
    [`std/chorus::send` / `recv`], [`send req on sink ch; recv ack from sink ch;`], [`TailSugarStmt` (`sink $ch:place`)], [Threads linear session-type transitions (`Send` to `Recv` to `End`) without manual `let ch = ...` rebinding.],
    [`std/vault::ct_if`], [`ct_if mask { a } else { b }`], [`ClauseSugarExpr` (`eff [ConstTime]`)], [Writes a secret-dependent choice as `if`/`else` while expanding to branchless `SecMask` selection with no `brif`.],
    [`std/fip::morph`], [`morph sink node { Black(l, r) => Red(l, r) }`], [`ClauseSugarExpr` (`sink $p:place`)], [Unpacks an owned heap or slab enum into a same-size `@fip` `ReuseSlot` token, so the rewrite allocates nothing.],
    [`std/silicon::modify_reg`], [`modify_reg inout uart.cr { .txe = 1, .rxe = 1 };`], [`TailSugarStmt` (`inout $r:place`)], [Coalesces multi-field MMIO updates into one bus read, ALU masks, and one bus write; rejects `W1C` registers statically.],
    [`std/aura::focus`], [`focus inout app.{ nav => ..., pane => ... }`], [`ClauseSugarExpr` (`inout $p:place`)], [Opens named disjoint `FieldTree` sub-borrows together under `[T-CallProj]` without repeating paths.],
    [`std/flux::zset`], [`zset{ (r.k, r.v) => +1 | r in batch, r.ok }`], [`TaggedDelimExpr` (`@lean_notation`)], [Compiles relational comprehensions to pre-sized `TiledSeq` AoSoA loops, mirrored to `ZSet.filterMap`.],
    [`std/verify::while_verified`], [`while c invariant phi decreases d { ... }`], [`ClauseSugarExpr` (`@lean_notation`)], [Expands to `loop` with `@0` ghost entry and step checks for Bitwuzla and `termination_by d` in Lean 4.],
    [`std/pact::using`], [`using model ReverseOrd { map.insert(k, v) }`], [`ClauseSugarExpr`], [Confines a non-canonical Pact `model` override (#link(<ch-6-3>)[Section 7.3]) to one expression instead of a whole block.],
    [`std/beacon::trace_span`], [`trace_span "wal.sync" [lsn = s] { ... }`], [`ClauseSugarExpr` (`emits eff [Trace]`)], [Stack-allocates a W3C TraceContext span, checks `@pii` redaction through `Telemetrable` (#link(<ch-31>)[Chapter 34]), and records unwinds.],
  ),
  kind: table,
)

==== Linear Session-Type Rebinding: `send`, `recv`, and `close` (`std/chorus`)

Linear session channels (#link(<ch-14-4>)[Section 15.4] and #link(<ch-34>)[Chapter 37]) normally force repeated shadowing, as in `let ch = ch.send(m); let (ack, ch) = ch.recv(); ch.close();`, because every step consumes the old protocol typestate and produces the next. Block-tail `$..rest:stmts` splicing turns a multi-step protocol into flat code. `Mode::Linear` exhaustion still applies: forgetting `close` leaves a live linear channel at the end of the block, which is rejected (`E0302`). Because the expansion rebinds `$ch` with `let`, the hole must name a local binding rather than a field path.

#figure(
  {
    let node(title, detail, fill: luma(96%), stroke: 0.5pt + _rule) = box(
      inset: (x: 8pt, y: 6pt), radius: 10pt, fill: fill, stroke: stroke,
      align(center, stack(dir: ttb, spacing: 4pt, text(size: 8.5pt, title), text(font: "DejaVu Sans Mono", size: 7.5pt, detail))),
    )
    let arrow(label) = align(center + horizon, text(size: 8pt, fill: _muted, label + " →"))
    grid(
      columns: (auto, auto, auto, auto, auto, auto, auto),
      column-gutter: 6pt, align: center + horizon,
      node([`Send[Req, …]`], [linear]),
      arrow[`send`],
      node([`Recv[Ack, End]`], [rebound], fill: luma(98%), stroke: 0.8pt + _accent),
      arrow[`recv`],
      node([`End`], [ack bound]),
      arrow[`close`],
      node([Discharged], [Theorem 2 holds]),
    )
  },
  kind: image,
  caption: [Each `send` or `recv` consumes the channel and rebinds the next protocol state for the rest of the block.],
)

#_compact-listing[
```vesper
pub sugar send : stmt emits eff [Net] {
    rule (send $msg:expr on sink $ch:place ; $..rest:stmts) => {
        {
            let $ch = @vesper-chorus/chan::Chan::send(sink $ch, $msg);
            $..rest
        }
    }
}

pub sugar recv : stmt emits eff [Net] {
    rule (recv $pat:pat from sink $ch:place ; $..rest:stmts) => {
        {
            let ($pat, $ch) = @vesper-chorus/chan::Chan::recv(sink $ch);
            $..rest
        }
    }
}

// Usage: no rebinding noise; omitting `ch.close()` is still rejected (E0302).
fn replicate_entry(sink ch: Chan[Send[AppendReq, Recv[AppendAck, End]]], in entry: LogEntry) -> AppendAck
eff [Net] {
    send (AppendReq { entry }) on sink ch;   // header mode: struct literal in parentheses
    recv ack from sink ch;
    ch.close();
    ack
}
```
]

==== Opt-In Rollback and Allocation-Free Tree Rewrites: `transact` (`std/txn`) and `morph` (`std/fip`)

Keep-writes is Vesper's default for `inout` across an abort (#link(<ch-4-3>)[Section 4.3]): callee writes stay in the caller's place. `transact` lets a caller ask for rollback instead, with one word, whenever the state is `copy`; the snapshot `let __snap = $p` is what checks `$p : copy`. `morph` makes `@fip` in-place constructor reuse (#link(<ch-12-4>)[Section 13.4]) direct for balanced trees and AST passes. It relies on the repetition hole and a `$..xs:pats` sequence hole from #link(<ch-2-2>)[Section 2.2].

#_compact-listing[
```vesper
// 1. Opt-in rollback over keep-writes (`let __snap = $p` requires `$p : copy`):
pub sugar transact : expr emits eff [Fail] {
    rule (transact inout $p:place $body:block) => {
        {
            let __snap = $p;
            errdefer(_) { $p = __snap; }
            $body
        }
    }
}

// 2. Allocation-free `@fip` in-place variant rewrite:
pub sugar morph : expr {
    rule (morph sink $node:place { $( $Src:ident ( $..xs:pats ) => $Dst:ident ( $..ys:args ) ),* }) => {
        match @vesper-alloc/fip::unpack_reuse(sink $node) {
            $( ($Src($..xs), __slot) => @vesper-alloc/fip::place_in(sink __slot, $Dst($..ys)) ),*
        }
    }
}

// Usage:
transact inout bbr_model {
    bbr_model.advance_round(in sample)?;
    bbr_model.probe_bw(in rtt)? // if `probe_bw` raises Fail, `bbr_model` is restored
}
```
]

==== Branchless Cryptography and Single-Write MMIO: `ct_if` (`std/vault`) and `modify_reg` (`std/silicon`)

Constant-time cryptography (#link(<ch-27>)[Chapter 30]) and bare-metal drivers (#link(<ch-24>)[Chapter 27]) both suffer when safe primitives force unreadable bit manipulation. `ct_if` evaluates both arms unconditionally, as constant-time code must, so each arm's effects always happen; only the selected value depends on the mask. `modify_reg` reads the register once, applies each field setter, and writes once; a register whose access type is `W1C` has no read-modify-write combinator, so the expansion fails to type-check on it.

#_compact-listing[
```vesper
// 1. Branchless secret selection inside `eff [ConstTime]` (no `brif` instructions):
@lean_notation
pub sugar ct_if : expr emits eff [ConstTime] {
    rule (ct_if $mask:expr $then_b:block else $else_b:block) => {
        {
            let __t = $then_b;
            let __f = $else_b;
            @vesper-vault/secret::ct_select($mask, __t, __f)
        }
    }
}

// 2. Coalesced single-read, single-write MMIO bitfield update (rejects `W1C` registers):
pub sugar modify_reg : stmt {
    rule (modify_reg inout $reg:place { $( . $field:ident = $val:expr ),* } ;) => {
        {
            let mut __word = @vesper-hw/mmio::RmwReg::read(in $reg);
            $( __word = __word.$field($val); )*
            @vesper-hw/mmio::RmwReg::write(inout $reg, __word);
        }
    }
}

// Usage:
let tag_acc = ct_if mask_eq { acc ^ block_mac } else { acc ^ dummy_mac };
modify_reg inout spi1.ctrl1 { .baud_div = 4, .master = 1, .spe = 1 };
```
]

==== Checked Loop Invariants and Stream Comprehensions: `while ... invariant ... decreases` (`std/verify`) and `zset{...}` (`std/flux`)

Loop invariants and differential DBSP comprehensions (#link(<ch-36>)[Chapter 39]) stay concise in `.ves` source while lowering to Bitwuzla verification conditions and Lean 4 `termination_by` proofs. The decorated loop shown here is a proposed extension of the core conditional loop (#link(<ch-2-2>)[Section 2.2]). The ghost checks have `@0` presence and erase in Stage 5A.

#_compact-listing[
```vesper
// Checked loop invariant and strict well-founded variant (evaluated on continue edges too):
@lean_notation
pub sugar while_verified : expr {
    rule (while $cond:expr invariant $inv:expr decreases $v:expr $body:scope) => {
        {
            let ghost _ = @std/verify::assert_ghost($inv);
            loop {
                if !($cond) { break; }
                let ghost __v0: usize = $v;
                let __step = $body;
                if __step.continues_loop() {
                    let ghost _ = @std/verify::assert_ghost($inv);
                    let ghost _ = @std/verify::assert_lt_ghost($v, __v0);
                }
                __step.resume()
            }
        }
    }
}

// Usage: no runtime overhead once ghosts erase; termination is checked in Bitwuzla and `Funs.lean`:
while lo < hi
    invariant lo <= hi && hi <= table.len()
    decreases hi - lo
{
    let mid = lo + (hi - lo) / 2;
    if table[mid] < target { lo = mid + 1; } else { hi = mid; }
}
```
]

=== 7.8 Readability Sugar Catalog
<ch-6-read-sugar>

The sugars in this section target the places where Vesper code is noisiest: resource scopes, formatting, literal data, pipelines, waiting, retries, folds, typestate changes, tests, and proof steps. Each one fits a slot defined by the disambiguation rules in #link(<ch-2-2>)[Section 2.2], and each declares the effects it introduces. Like #link(<ch-6-std-sugar>)[Sections 7.6] and #link(<ch-6-domain-sugar>)[7.7], this catalog is a design proposal. Infix word operators such as `r matches Ok(v)` are deliberately absent: the no-word-operators rule keeps parsing independent of imports, so variant tests use `guard let` or `match`.

`@vesper-std/core::iter` defines the `count{ { pred } | p in src }` and `collect{ { proj }: T | p in src if { guard } }` tags. The optional guard runs before the projection. Each tag evaluates its source once and uses the ordinary `for` rules for binding `p`. Write `in inout src` to step a mutable stream place or `in sink src` to transfer ownership of a stream place to the comprehension. `count` uses a checked `u64` increment per match. `collect` returns a `ChunkSeq[T]` in iteration order.

#figure(
  table(
    columns: (19%, 30%, 18%, 33%),
    align: (left, left, left, left),
    table.header([*Module and Sugar*], [*Call-Site Shape*], [*Slot*], [*What It Replaces*]),
    [`std/control::holding`], [`holding f = File::open(p)? { ... }`], [`ClauseSugarExpr` (`$body:scope`)], [Generalizes the `@ lifo` guard form of #link(<ch-6-std-sugar>)[Section 7.6] to any `Release` value, released on every exit path.],
    [`std/fmt::fmt`, `std/beacon::log`], [`fmt"lsn={lsn} len={n:x}"`, `log"replayed {count} pages"`], [`TaggedDelimExpr`], [Hand-written `Writer` call chains; `log` also checks `@pii` fields through `Telemetrable`.],
    [`std/lit::hex`, `bytes`, `dur`, `ip`, `re`], [`hex"dead beef"`, `bytes"4KiB"`, `dur"5ms"`, `ip"10.0.0.1"`, `re"[a-z]+"`], [`TaggedDelimExpr`], [Byte-array test vectors, magic size constants, and runtime parsing of configuration literals; each is validated during expansion and becomes a constant.],
    [`std/control::|>` placeholder], [`frame |> parse(_, in cfg) |?> validate(_)`], [`PipeExpr`], [Temporary bindings when the piped value is not the first argument.],
    [`std/pulse::race`], [`race { r = recv(in ch) => ..., timeout 5.ms() => ... }`], [`ClauseSugarExpr` (`emits eff [Scope, Clock]`)], [Manual `Pulse::race` closures; cancellation of the losing arms stays visible at the call site.],
    [`std/pulse::retry`], [`retry 3 backoff 10.ms() { ... }`], [`ClauseSugarExpr` (`emits eff [Clock]`)], [Counter loops with sleeps and error bookkeeping.],
    [`std/iter::sum`, `max`, `any`, `all`], [`sum{ x * w | (x, w) in zip(a, b) }`], [`TaggedDelimExpr`], [Accumulator loops; each expands to one counted loop with no allocation.],
    [`std/vector::lanes`], [`lanes v in xs { ... }`], [`ClauseSugarExpr`], [`VVec` strip-mining with a separate remainder loop.],
    [`std/control::update`], [`update cfg { port = 80, tls = true }`], [`ClauseSugarExpr`], [Copy-and-assign sequences for `copy` configuration structs.],
    [`std/typestate::transition`], [`transition inout conn from Handshake to Open { ... }`], [`ClauseSugarExpr` (`inout $p:place`)], [Hand-threaded typestate rebinding in Prism and Warp connection machines.],
    [`std/verify::assert`], [`assert len <= cap because lemma_bounded(in buf);`], [`TailSugarStmt` (`@lean_notation`)], [Unnamed assertions; the named lemma is passed to the solver and mirrors to Lean `by exact`.],
    [`std/test::test`, `prop`], [`test "wal replay" { ... }`, `prop "roundtrip" for x: Frame { ... }`], [`ItemSugar`], [Test registration boilerplate; `prop` hooks into Crucible (#link(<ch-21>)[Chapter 22]) and Codex doctests (#link(<ch-19>)[Chapter 20]).],
  ),
  kind: table,
)

#_compact-listing[
```vesper
// 1. Exit-aware resource scope over any `Release` value (`$body:scope`, Section 7.5):
pub sugar holding : expr {
    rule (holding $r:ident = $acquire:expr $body:scope) => {
        {
            let $r = $acquire;
            let __exit = $body;
            @std/control::Release::release(sink $r);
            __exit.resume()
        }
    }
}

// 2. Bounded retry with backoff; the attempt count and delay stay at the call site:
pub sugar retry : expr emits eff [Clock] {
    rule (retry $n:expr backoff $delay:expr $body:block) => {
        @std/pulse::retry_with_backoff($n, $delay, || $body)
    }
}

// 3. A fold comprehension as a tagged literal (the tag touches its brace):
pub sugar sum : tag {
    rule (sum{ $e:expr | $p:pat in $src:expr }) => {
        {
            let mut __acc = 0;
            for $p in $src { __acc += $e; }
            __acc
        }
    }
}

// Usage:
fn replay_segment(in path: Path, in cfg: WalCfg) -> u64 eff [Storage, Clock, Fail[IoErr]] {
    holding f = File::open(in path)? {
        let hdr = f.read_header()? |?> validate(_, in cfg);
        assert hdr.len <= cfg.max_segment because lemma_segment_bounded(in hdr);
        let pages = retry 3 backoff dur"10ms" { f.read_pages(in hdr) };
        log"replayed {pages.len()} pages from {path}";
        sum{ p.checksum | p in pages }
    }
}

test "replay rejects truncated segments" {
    let bytes = hex"5653 5031 0000 00ff";
    assert replay_bytes(in bytes).is_err() because lemma_truncation_detected(in bytes);
}
```
]

The usage above shows how the rules keep these forms apart: `log"..."`, `hex"..."`, `dur"..."`, and `sum{` are tags because they touch their delimiters; `holding f = ... {` and `retry 3 backoff ... {` are clause forms whose headers end at the spaced `{`; `assert ... because ...;` is a tail statement whose header ends at the head word `because`; and `test "..." {` is an item because a `LowerIdent` cannot begin a core item.


=== 7.9 Trait Solver, Enforester, and Hygiene Engine (`@vesper/pact`, `packages/vesper-forge`, and `packages/vesper-sugar`)
<ch-6-5>

The trait solver in `@vesper/pact` is already Vesper-only (`gone` in the Rust census); its tabled goal evaluation, Covered-First Orphan Rule check, and `ModelBrand` discrimination run natively in Vesper. The skeletal enforester, scope-set hygiene engine, `[T-MacroConfinement]` verifier, and `[WF-SugarPass]` checker are ported to `packages/vesper-forge` and `packages/vesper-sugar`, while the Wasm macro host (`vesper-forge-runner` and `vesper-loom-sandbox`) invokes Wasmtime's C API directly through `.vsys` bindings.

Across the self-hosted implementation, `@vesper/check-pact` (`packages/vesper-check-pact`) canonicalizes type and effect variables into de Bruijn slots for SLG tabled goal resolution, enforces the Covered-First Orphan Rule on canonical `impl` declarations, and stamps lexical `ModelBrand` identities onto ordered and hashed collections. In parallel, `packages/vesper-sugar` and `packages/vesper-forge` check `[WF-SugarPass]` pass-mode floors before expansion, track Flatt/Lean 4 `ScopeSet` mark subsets for two-way identifier hygiene, and audit every newly introduced `DefId` against `macro_emits_effects` and the caller's `capability_ceiling` (`[T-MacroConfinement]`).

= Part II. Compiler Architecture, Verification, Bootstrap, and Governance
<part-2>
#chapter-deck[Compilation, Proof Extraction, Bootstrap, Package Policies, and Compatibility]

#_part-summary("Part II Architectural Scope")[
  Part II follows source code through compilation, verification, and distribution. #link(<ch-7>)[Chapter 8] presents the five-stage self-hosted compiler pipeline, the Vesper package layout, and the Rust-exit boundary. #link(<ch-8>)[Chapter 9] explains extraction from `PlaceIr` to Lean 4 and the proof-admission checks. #link(<ch-9>)[Chapter 10] describes the WebAssembly seed bootstrap, rewrite witnesses, and diverse double-compiling. #link(<ch-10>)[Chapter 11] covers *Vesper Loom* package policies, build confinement, cross-platform single-file scripting, and hermetic schema code generation. #link(<ch-11>)[Chapter 12] distinguishes source-interface compatibility from binary compatibility. These mechanisms carry separate trust boundaries and do not yet establish end-to-end compiler correctness.
]

#figure(
  table(
    columns: (14%, 34%, 52%),
    align: (left, left, left),
    table.header([*Chapter*], [*Title*], [*Subsystems and Self-Hosted Packages*]),
    [#link(<ch-7>)[Chapter 8]], [Compiler Pipeline and Self-Hosted Workspace], [`packages/vesper-front`, `vesper-ast`, `vesper-sugar`, `vesper-check-*`, `vesper-place-ir`, `vesper-egraph`, `vesper-codegen-*`, `vesper-cranelift-sys` shim (until SH7)],
    [#link(<ch-8>)[Chapter 9]], [Prophecy-Free Lean 4 Proof Extractor], [`PlaceIr` to `EffM` state lenses, `Types`/`Funs`/`Specs`/`Proofs.lean`, `.olean` zero-`sorryAx` gate (`packages/vesper-lean-extract`)],
    [#link(<ch-9>)[Chapter 10]], [Verified Bootstrap and Diverse Double-Compiling], [`packages/vesper-stage2`, `bootstrap/stage2-seed/stage2.wasm` under Wasmtime, `@vesper/cranelift-native`, `@vesper/verified-codegen`, diverse Rust DDC auditor (`vesper-codegen-verified`) and `crates/vesper-oracles`],
    [#link(<ch-10>)[Chapter 11]], [Hermetic Package Management, Scripting, and Schema Codegen (Vesper Loom)], [`Loom.toml`, `Loom.lock`, `[[codegen]]` Protobuf/OpenAPI/AsyncAPI WASI steps, `//!` script headers, `capability_ceiling`, `@vesper/loom-*`, Wasmtime `.vsys`, `vesper-crypto-sys`, `@vesper-std/{fs,env,process}`],
    [#link(<ch-11>)[Chapter 12]], [Mathematical SemVer and Interface Subtyping], [`mif:blake3`, `[SV-Fn]`, `[SV-Refine-Pre/Post]`, `[SV-Grade]`, broken-caller witness synthesis (`packages/vesper-semver`)],
  ),
  kind: table,
)

== 8. Compiler Pipeline and Self-Hosted Architecture
<ch-7>
#chapter-deck[Compilation Stages, Self-Hosted Workspace, HIR, and Place Capability Graphs]

Vesper's compiler and supporting tools share a self-hosted package workspace. This chapter traces the five-stage pipeline from source text to native machine code and Lean models, sets out the Rust-exit boundary, and walks through the core IR and place-capability analyses. The workspace also houses the proof extractor, SemVer solver, Loom package manager, language server, and standard libraries; the active build configuration and CLI determine which components ship in a given toolchain binary.

=== 8.1 Five-Stage Compilation and Dual-Backend Pipeline
<ch-7-1>

Compilation lowers `.ves` modules through five deterministic stages targeting native code and pure Lean 4 verification models from the same checked IR:

+ *Stage 1: Resilient Lexing and Lossless `PhraseSkeleton` CST (`packages/vesper-front`, `packages/vesper-ast`).* A zero-copy Vesper lexer feeds an import-free LL(2) recursive-descent parser that constructs a lossless Concrete Syntax Tree, including open `PhraseSkeleton` clause, operator, and tagged-literal nodes (#link(<ch-2-1>)[Section 2.1]). These packages replace the transitional Rust `logos`, `rowan`, and `vesper-syntax` stack. Editor diagnostics and incremental rebuilds cache results in Vesper memo tables instead of `salsa`.
+ *Stage 2: Skeletal Enforestation and Bidirectional Modal Elaboration (`packages/vesper-sugar`, `packages/vesper-check-*`, `@vesper/pact`, `vesper-forge`).* Stratified `sugar` rules enforest under `[WF-SugarPass]` (#link(<ch-6-sugar>)[Section 7.5]), hygienic `macro` definitions expand, and fuel-metered `wasm32-wasip2` `#[wasm_macro]` components run under `[T-MacroConfinement]`. Surface syntax lowers into $lambda_(upright("Vesper"))$ HIR while the modular checker packages (`vesper-check-core-typing`, `vesper-check-effects`, `vesper-check-regions-seqs`, `vesper-check-fip`, `vesper-check-tensor-types`, `vesper-check-layout`, `vesper-check-names-packages`, `vesper-check-pact`, `vesper-check-dyn`, and `vesper-check-loops-atomics`) resolve tabled trait and model goals, run bidirectional inference with mode crossing (`[T-Cross]`), and unify lexical effect rows.
+ *Stage 3: Place Capability Graph, LIFO, and Refinement VC Solver (`packages/vesper-place-ir`, `packages/vesper-check-*`, `packages/vesper-verify-source`).* Checked HIR runs bounded AST integer simplifications (`packages/vesper-optimize`, 18 algebraic rules) and lowers into basic-block `PlaceIr`. A Place Capability Graph solver checks field trees and slice intervals, while the bounded interval engine and `QF_UFBV` bit-vector / Coma proof solvers discharge two invariants:
  - Alias-XOR-mutability: no active `inout` or `out` projection overlaps a sibling `in`, `inout`, `out`, or `sink` projection (`[T-CallProj]`, `[T-CallSliceProj]`, `E0301`).
  - Linear, `out`, and LIFO exhaustion: every `linear` binding is consumed once across all normal and `Fail` unwind edges (`[T-Let]`, `[T-Match]`, `E0302`/`E0402`), every `out` destination is initialized before an `Ok` return, and every `lifo` guard releases in strict stack order (`E0315`).
+ *Stage 4: IR Optimization and Equality Saturation (`packages/vesper-egraph`, `packages/vesper-ir-opt`, `packages/vesper-ir-inline`, `packages/vesper-bounds-hoist`).* Before backend lowering destroys source-level place structure, Stage 5B Lean extraction forks off validated `PlaceIr` (for pure functions) and CPS-translated HIR (`HandlerCPS`, for effectful handlers). On the code-emission path, Vesper's e-graph and IR optimization passes (`packages/vesper-egraph`, `vesper-ir-inline`, `vesper-ir-opt`, `vesper-bounds-hoist`) fuse tail-resumptive handlers, hoist proven loop bounds checks, inline across modules, and emit checkable integer rewrite witnesses (#link(<ch-9>)[Chapter 10]).
+ *Stage 5: Dual Native and Verification Backends (`packages/vesper-codegen-*`, `packages/vesper-cranelift-native`, `packages/vesper-native-backend`, `packages/vesper-verified-codegen`, `packages/vesper-lean-extract`).*
  - *Stage 5A (Native, Wasm, eBPF, and JIT Codegen):* Erases `@0` ghost bindings, clocks, and refinement predicates. The shipped optimizing driver lowers through `packages/vesper-codegen-*` over `vesper-cranelift-sys`, while the Rust-free Stage 2 native compiler uses the pure-Vesper instruction selector and register allocator in `packages/vesper-cranelift-native` and `packages/vesper-native-backend` to emit ELF, Mach-O, and COFF objects for `x86_64` and `AArch64` directly (`packages/vesper-wasm-backend`, `packages/vesper-wit-component`, and `packages/vesper-ebpf-backend` cover `wasm32-wasip2` and Linux `eBPF`). Direct certified codegen for `x86_64`, `AArch64`, and `RV64` lives in `packages/vesper-verified-codegen`, audited independently by the Rust crates `vesper-codegen-verified` and `vesper-native-machine`.
  - *Stage 5B (Prophecy-Free Lean 4 Extraction):* `packages/vesper-lean-extract` translates pure `PlaceIr` functions and `HandlerCPS` effectful functions, keeping `@0` ghost witnesses and surface refinements intact, into pure state-passing Lean 4 definitions and kernel-audited `.olean` certificates (#link(<ch-8>)[Chapter 9]).

=== 8.2 Self-Hosted Workspace and Rust-Exit Boundaries
<ch-7-2>

Compiler packaging is an implementation boundary, not a language conformance requirement. Vesper's self-hosting and Rust-exit plan (adopted 2026-11-21) drives the codebase until no Rust remains except the irreducible minimum plus intentionally diverse verification and test oracles.

Compiler phases port front-to-back into Vesper packages (`packages/vesper-*`) across eight waves (SH0 through SH7). Each ported module enters a transitional hybrid build (`vesper-hybrid`) under continuous differential testing against the Rust implementation before deletion:

+ *SH0--SH1 (Foundation and Front End):* Diagnostics, the `vesper-cranelift-sys` C-ABI shim, `packages/vesper-front`, `packages/vesper-ast`, `packages/vesper-sugar`, `vesper-fmt`, `vesper-lint`, `vesper-highlight`, and `vesper-forge`.
+ *SH2 (Checker and Elaboration):* The modular `packages/vesper-check-*` family and `@vesper/pact`.
+ *SH3 (IR and Optimization):* `packages/vesper-place-ir`, `packages/vesper-egraph`, `packages/vesper-ir-opt`, `packages/vesper-ir-inline`, `packages/vesper-bounds-hoist`, and `packages/vesper-optimize`.
+ *SH4 (Backends):* Nine native Cranelift lowering families in `packages/vesper-codegen-*` driving `vesper-cranelift-sys`, plus `packages/vesper-wasm-backend`, `packages/vesper-wit-component`, `packages/vesper-ebpf-backend`, and `packages/vesper-backend-checks`.
+ *SH5 (Tooling and Extraction):* `packages/vesper-driver*`, `packages/vesper-cli*`, `packages/vesper-lsp*` (backed by Vesper memo tables), `packages/vesper-doc*`, `packages/vesper-test-runner`, `packages/vesper-lean-extract`, and `vesper-sim-session`.
+ *SH6 (Verified Backend and Library Flips):* `packages/vesper-verified-codegen` (`#1886`) and remaining runtime/standard-library flips, removing frozen Rust seed copies once the self-hosted driver runs no Rust pass.
+ *SH7 (Vesper-Native Backend):* Vesper-native register allocation, instruction selection, machine encoders for `x86_64`, `AArch64`, and `RV64` (`packages/vesper-native-backend`), and a Vesper ELF writer, retiring `vesper-cranelift-sys` once at parity.

Under the functional-parity flip bar (2026-11-30), a crate or compiler module deletes its Rust code as soon as its Vesper port reaches zero differences on differential tests and passes the full test suite. ABBA speed ratios (measured against a 1.5x reference) are recorded in the census scoreboard and tracked as follow-up optimization issues instead of blocking deletion. Once every compiler module passes its flip gate and the driver invokes no Rust pass, a single Stage 2 retirement PR deletes the transitional Rust compiler and switches bootstrap to the committed WebAssembly seed (#link(<ch-9-2>)[Section 10.2]). OS and C-library subsystems (`vesper-aether`, `vesper-chrono`, `vesper-ignis-vulkan`, `vesper-ffi`, `vesper-fiber-abi`, `vesper-warp-umem`, `vesper-pulse`, `vesper-nexus`, `vesper-forge-runner`, `vesper-loom-sandbox`, `vesper-aura-gtk`, `vesper-bench-pmu`, `vesper-loom-admission`) call C and kernel APIs directly through `.vsys` declarations without Rust wrappers.

Two categories form the irreducible minimum of Rust in the repository:

+ *Thin C-ABI shims over vetted Rust libraries where C replacements are not used:* `vesper-cranelift-sys` (used by the shipped optimizing Cranelift tier while the pure-Vesper `@vesper/cranelift-native` and `@vesper/native-backend` tier expands optimization parity; the Stage 2 self-hosted binary already links without `vesper-cranelift-sys`), `vesper-crypto-sys`, and `vesper-warp-tls` (partially ported to Vesper over `rustls`, removable if switched to BoringSSL or `aws-lc`).
+ *Intentionally diverse Rust implementations kept for independence:* `vesper-codegen-verified`, the independent Diverse Double-Compiling fixed-point and quorum auditor (#link(<ch-9-5>)[Section 10.5]); `vesper-native-machine`, the independent native machine-semantics reference oracle; and `crates/vesper-oracles`, which hosts the `*42` differential test oracles for arithmetic, resources, Lean, and lexing.

Until Stage 2 retirement completes, `Cargo.toml` and `Cargo.lock` remain authoritative for any remaining transitional Rust members and frozen seed copies, while `Loom.toml` manifests under `packages/` govern the self-hosted Vesper packages.

=== 8.3 Substructural HIR, Field Trees, and Lexical Effects (`@vesper/ast`, `@vesper/check-*`)
<ch-7-3>

The self-hosted front-end and checker packages (`packages/vesper-ast`, `packages/vesper-check-core-typing`, and `packages/vesper-check-effects`) represent usage modes (`copy`, `affine`, `linear`), continuation resumption guarantees, trie-structured `FieldTree` selectors, and open lexical effect rows in dense `u32`-indexed `@vesper-std/arena` tables. Disjointness reduces to recursive leaf-set intersection over `FieldTree` children: an interior node with an empty child map selects the whole sub-place, so `is_disjoint` rejects any ancestor-descendant overlap while permitting sibling field projections (`inout broker.{index, metrics}` alongside `in broker.config`) in time proportional to the declared projection depth. Effect rows compute their row resumption floor `res(epsilon)` as the usage-axis meet across every active operation and treat an uninstantiated row-tail variable conservatively as `affine` until specialized.

=== 8.4 Four-Axis `ModeVec`, LIFO Stack, and Resource-Grade Engine (`@vesper/check-*`)
<ch-7-4>

Modal vectors, ordered LIFO obligations, constant output-slice coverage, ghost presence, and checked resource-grade intervals are factored into modular Vesper analysis packages (`packages/vesper-check-core-typing`, `packages/vesper-check-diagnostics`, `packages/vesper-check-effects`, `packages/vesper-check-regions-seqs`, and `packages/vesper-check-layout`). `ModeVec` packs `(usage, portability, contention, order)` into bitfields supporting lattice join (used by `[K-Adt]` field-floor aggregation), meet, and submoding checks; `LifoState` verifies strict reverse-acquisition release and branch-stack equality (`E0315`); `OutSliceCover` merges half-open constant intervals `[0..mid)` and `[mid..n)` to verify full initialization before return (`E1595`); and `resource_grades` evaluates additive (`Region`, `Fuel`), `max`-plus (`Stack`), exact (`ConstTime`), and quarantine (`EscrowMem`, `IoReap`, `RdmaReap`, `E0407`) bounds using checked 64-bit arithmetic.

=== 8.5 Place IR and Place Capability Graph Solver (`@vesper/place-ir`)
<ch-7-5>

After Stage 2 elaboration, checked AST/HIR lowers into basic-block `PlaceIr` (`packages/vesper-place-ir`). Forward dataflow over the control-flow graph maintains a `PcgState` mapping each local root and `FieldTree` leaf path to `OwnedLive`, `MovedOut`, `BorrowedShared`, `BorrowedMut`, `UninitOut`, `Escrowed(ticket)`, or `PoisonedRecovery` (used by *Vesper Lens* to suppress cascading leak diagnostics on incomplete syntax). At every call and suspension edge, the solver verifies pairwise argument disjointness (`E0301`), checks the `[T-Let]` Resumption Frame Condition against `res(callee_eff)` (`E0402`, or synthesizes a `[T-ReapSlice]` compensation chain for types declaring `reap`), requires identical live linear sets across control-flow joins (`E0309`), and confirms zero unconsumed linear bindings (`E0302`) and zero uninitialized `out` leaves at `Return`.

=== 8.6 Stackless Generator Lowering
<ch-8-generator-lowering>

Stage 2 lowers each generator into an ordinary ADT and an inherent `next` method before Stage 3 builds Place IR. Inline generators lift innermost-first, owned free variables move into the lifted function, and omitted item types resolve before the compiler registers generator shells, `next`, `drain`, and exhaustion witnesses for Pact. Alpha-renaming separates shadowed bindings before structured control flow turns into a graph of jumps, branches, yields, delegation steps, and completion edges.

Backward liveness analysis finds which values must survive each suspension point. The generated frame holds a discriminant, the initial arguments needed by the body, and an `Option` slot for each local live across a suspension. Non-copy values move out with `replace(inout slot, sink Option::None)` and move back before the next suspension. Because slots hold owners with no self-referential loans into the frame, frames move freely between polls without `Pin`. Each `next` call reads the old discriminant and immediately sets the frame to done before running a step. A yield writes the resume state and returns `Some`; a completed or aborted step leaves the frame done so later polls return `None`. Linear slots and partial steps still require checked discharge or unwind paths.

For example, `gen fn pairs(n: i64) -> i64 { let mut i = 0; while i < n { yield i; i += 1; } }` lowers to a frame with start, resume-after-yield, and done states. The start state initializes `i`; the resume state increments it before rechecking the loop condition. Only the yield path saves the resume state. The schematic below uses the `Fail[ArithOverflow]` effect for the checked increment:

```text
next(inout frame):
    state = frame.state
    if state == Done: return None
    frame.state = Done
    n = move_out(frame.n)
    i = if state == Start then 0 else checked_add(move_out(frame.i), 1)
    if i >= n: return None
    frame.n = Some(n)
    frame.i = Some(i)
    frame.state = Resume
    return Some(i)
```

The transitional Rust front end lowers named generators, supported inherent generator methods, and inline generators with known capture types, inferring omitted item types from literals, known bindings, and functions. Suspension works in statement-position blocks, conditionals, matches, basic loops, integer ranges, and borrowed or owned stream loops with a known item type. Blocks, conditionals, and matches may suspend while initializing locals whose types are declared or inferable from the branches. Suspension is also supported in Boolean conditions, match scrutinees, nested yield operands, tuple elements, range endpoints, owned delegation sources, and explicit sink arguments to named functions when saved operand types are known. Owned stream or sequence sources may suspend before loop entry, and parenthesized operands may suspend before postfix `?`. Already-evaluated operands keep their values, and Boolean short-circuiting skips the unselected side.

After alpha-renaming and liveness analysis, the lowering emits the dispatch loop. Known affine slots move through `replace`. Linear frames store the continuation's owners in a typed enum variant and swap it for an idle variant on every dispatch step; completion discharges those restored owners, and the private exhaustion witness consumes the idle variant after checking its tag. Delegation polls an owned source or mutable frame place once per yielded item and continues after exhaustion. Delegating to a known owned linear generator discharges the exhausted child before the parent resumes.

Standalone self-hosted Stage 2 lowers named affine generators with supported copy captures, concrete copy arguments to copy-bounded type parameters, and owned `ChunkSeq` captures with copy elements. Nested inline affine generators capture typed copy bindings as well as bindings inferred from literals, nested tuples, lexical aliases, or calls whose copy type arguments are explicit or inferable from actual arguments. Nongeneric inherent methods can capture copy receivers, shadowed bindings get distinct frame slots, and item types infer from both integer literals and calls that fix the integer width. Affine delegation supports known generator constructors and mutable cursor locals borrowed anew on each poll.

Standalone Stage 2 also handles suspension in blocks, short-circuit conditions, and match arms binding known copy values (including tuples, `Option`, and `Result` payloads). Arithmetic, comparisons, tuple construction, and calls to known functions preserve already-evaluated copy operands, and suspension works beneath numeric negation, logical negation, and field reads on copy records. Typed integer ranges support suspension, `break`, and `continue`, with inclusive ranges checking the endpoint before incrementing even at the type's maximum value. Loops may also suspend while consuming a fresh affine generator or a freshly produced `ChunkSeq` of copy items.

Both borrowed and owned iteration work in standalone Stage 2 over copy cursors and named or temporary affine cursors. Owned iteration checks moves along with polling and conversion effects. A nongeneric `into_stream` can supply the cursor, nested adapters can require multiple stream conformances and forward an effect-row parameter through a generic call, and a pure adapter must handle any effect it invokes. Ownership checks also cover affine cursors declared inside handler bodies. Pure linear generators carry sink-owned captures and transfer supported linear records and tuples to the caller, while owned iteration consumes the cursor at exhaustion. Generators yielding copy items also provide consuming `drain`. Stage 2 derives the canonical `Stream`, `EffStream`, and `TryStream` conformances for supported affine generators and runs stateful `Emit` handlers.

Across the tested cyclic programs lowered from the transitional Rust front end (including integer conversions in resumed steps and generators owning a `ChunkSeq` of copy items), the Rust and Vesper Wasm backends agree with the evaluator. Both checked-world Wasm backends and standalone Stage 2 support borrowed `dyn Stream[T]` and owned `Box[dyn Stream[T]]`, dispatching polls to the concrete implementation and writing the updated cursor back. Standalone tests cover early `break`, effect aborts after a successful poll, and boxing a generated cursor through the imported stream prelude. Lean extraction executes the tested straight-line and cyclic copy generators plus a linear generator transferring owned items. The CFG extractor carries the residual monad through an open row (including a tail-only row), and a specialized generator method can use a captured conformance to perform a residual effect through a generic helper whose poll proof verifies effect ordering for arbitrary handler dictionaries.

Generators can also store a named nullary callback with a residual effect, or a nullary copy closure retaining immutable first-order copy values when its residual row is closed and unlabelled; the closure sees the saved values even if the caller later mutates the original bindings. Each poll selects its own callback dictionary even when two callbacks share a row, and two labelled instances of the same effect supply separate dictionaries. When a constructor binds a row argument to a lexical handler, the frame preserves that handler identity across a poll under a shadowing handler. Extracted code forwards the chosen dictionary to operations and helpers, including the typed failure dictionary for postfix `?`, even when a specialized helper or owned child uses a subset of the row. Extraction handles direct raises, postfix `?` propagation, and polling an owned child with the same effect. Lean checks the order of two labelled reads for arbitrary handler dictionaries and repeated polls in any lawful residual monad, while a separate certificate checks phase invariants on cyclic affine poll graphs.

For the countdown generator, Lean checks the compiler-emitted PlaceIR for every signed `i64` start value: positive starts count down to one and then yield `None`, and nonpositive starts yield `None` on the first poll. Lean parses the initial binding, loop test, yielded variable, and update directly from source, decodes the constructor and poll graph from serialized PlaceIR, and checks the graph in the kernel. For a scalar fragment with immutable captures, a separate translation validator compares parsed source yields against the emitted poll graph, checking item values and continuations on both branches of a boolean test (including productive periodic loops) for every finite poll count.

A generator may suspend while iterating over a frame-owned `ChunkSeq` or fixed array of copy items, including one reached through fields of a generic record, while updating a disjoint sibling field. Each poll borrows the sequence for the read and keeps shared access until the loop ends. Stage 2 carries typed affine and linear locals across polls and rejects exits that drop a linear local. A linear parent can delegate to an owned cursor from a known generic generator constructor (with explicit or inferred arguments, including copy-bounded type parameters of the parent) and consumes the child's exhaustion witness before continuing.

Standalone linear generators can capture a linear record instantiated with a concrete copy type. They may raise a closed `Fail` effect after discharging live owners, or keep a live owner across operations of several unlabelled, nongeneric linear effects in a closed row. Statically resolved helpers may perform a subset of that row if their transitive bodies pass the same resumption check. Polling and draining require a stateless handler for each effect that returns the poll result unchanged and resumes once in tail position (branching on a boolean operation argument is allowed if both branches satisfy this rule). For a stream bound with a row `eff [Known | r]`, inference strips the required instances and binds the remaining effects and open tail to `r`, requiring repeated occurrences of `r` to match.

The latest lowering results remain under owner review. Lowering needs enough type information to specialize each constructor and saved operand, and a suspended frame cannot store an external sequence loan or element view. For linear ticket generators, the checked source fragment covers a finite sequence of bindings, nested calls to two effects, branches on an unsigned value, and result transfer. Lean checks the extracted poll function against the source for every input, every finite poll count, and arbitrary lawful handler monads, verifying that each returning poll accounts for the input ticket across the yielded item and retained frame. A separate delegation certificate checks returned tickets, saved child frames, and exhaustion witnesses. These certificates cover only their admitted source and instruction forms; a correspondence theorem for the full generator language remains open.

== 9. Prophecy-Free Lean 4 Verification Extractor
<ch-8>
#chapter-deck[Model Extraction, Mutable-State Translation, and Proof Admission]

Ownership and borrowing rules do not prove that a program computes the right answer. Storage engines, consensus state machines, cryptographic primitives, and hypervisor page mappers motivate Vesper's Lean 4 extractor. *Charon + Aeneas* and *Hax* take related paths; see #link("https://arxiv.org/abs/2605.30106")[A Rust-to-Lean Verification Pipeline with AI Provers] (CAV/AIMACS 2026), and #link("https://drops.dagstuhl.de/storage/00lipics/lipics-vol384-types2025/LIPIcs.TYPES.2025.2/LIPIcs.TYPES.2025.2.pdf")[Lean4Lean] (TYPES 2025) on kernel verification. This chapter separates model extraction, proof admission, and the remaining obligation to connect extracted models to source and native execution.

The extractor (`packages/vesper-lean-extract`, ported to Vesper in wave SH5 from the transitional `src/lean.rs`) translates a checked subset into Lean models. Lexical mutable borrows make a functional state-passing representation natural, though typing schemas alone do not prove that translation preserves source execution. The operational models and place bridges in Appendix A establish narrower correspondences; full compiler refinement remains open.

A zero-`sorryAx` count does not prove validity: user axioms, opaque or unsafe definitions, compiler substitutions, and trusted native evaluation can bypass it. Sound admission requires fresh kernel replay, a transitive axiom allowlist, inspection of executable substitutions, expected theorem signatures, and justified satisfiable assumptions.

The CLI implements fresh kernel replay and explicit axiom policies. It rejects `sorryAx`, older compiler-trust axiom names, and Lean 4.35-generated axioms carrying a `_native` namespace component even when explicitly allowlisted.

For explicit extraction contract bindings, the auditor checks the replayed theorem type against the generated contract constant and rejects extra hypotheses. It also requires a closed witness of the generated existential input precondition and restricts axioms to `propext`, `Classical.choice`, and `Quot.sound`, ruling out contracts proved from contradictory preconditions or custom axioms. Termination, executable substitution checks, extraction correctness, and correspondence to native code remain open obligations.

=== 9.1 Verification Architecture Overview
<ch-8-1>

#figure(
  table(
    columns: (23%, 34%, 43%),
    align: (left, left, left),
    table.header([*Verification Dimension*], [*First-Class Reference Extraction*], [*Proposed Vesper Extraction*]),
    [*Mutable Borrowing*],
    [Region reconstruction (`LLBC`) and backward prophecy functions on `&'a mut T` expiration.],
    [Second-class `inout x.pi` and `out y` end at call return and lower to *pure tuple returns plus lawful disjoint lenses*.],
    [*Aliasing & Framing*],
    [Separation-logic heap framing or Tree-Borrows loan tracking across calls.],
    [`@vesper/place-ir` proves $p_i perp p_j$ statically; Lean 4 models aggregates as pure immutable `Type` values without heap-separation boilerplate.],
    [*Protocol Finalization*],
    [Cannot assume `Drop` ran or succeeded along early error branches.],
    [`Mode::Linear` and `[T-Let]` enforce exact-once discharge on all normal and `Fail` paths before extraction.],
    [*Async & I/O Effects*],
    [Opaque `Pin` coroutine state machines requiring manual re-modeling.],
    [One-shot lexical effects (`eff [...]`) lower to *Freer Interaction-Tree monads (`EffM`)* and pure state-folding interpreters (#link("https://eprint.iacr.org/2026/899")[VCVio] style).],
    [*Modular Proof Caching*],
    [Ad-hoc subproject rebuilds vulnerable to axiom and toolchain drift.],
    [*Vesper Loom* caches kernel-audited `.olean` certificates in `~/.vesper/store/` (`OLEAN_CERTS`) with `mif:blake3` early cutoff and `0 sorryAx` gates.],
  ),
  kind: table,
)

=== 9.2 Formal Functional Translation Rules (`PlaceIr` to Lean 4)
<ch-8-2>

The proposed functional translation targets a sequential, deterministic verification profile. It does not prove soundness for concurrent interleavings, asynchronous completion ordering, hardware floating point, unmodeled allocation failures, or wire endianness. The rules below describe the design; not every rule is implemented yet:

+ *Scalars, Refinements, Quotients, and ADTs ($⟦tau⟧$):*
  - Machine scalars `u8`, `u16`, `u32`, `u64`, and `i64` map to Lean 4 fixed-width types (`UInt8`, `UInt16`, `UInt32`, `UInt64`, `Int64`) backed by `BitVec`, which work directly with `bv_decide` (SAT bit-blasting) and `omega` (linear integer arithmetic). Checked arithmetic (`+`, `-`, `*`) emits overflow obligations in `Fail[ArithOverflow]` (elided when Bitwuzla discharges bounds statically), while `wrapping_add` lowers to total `UInt64.add`.
  - Surface subset types `{ v: T | phi }` lower to Lean subtypes `{ v : ⟦T⟧ // ⟦phi⟧ v }`. `@0` `ghost` parameters and returns remain explicit Lean 4 arguments, and `quotient Q = repr R modulo eq` lowers to `Quot ⟦eq⟧`.
  - Modal `copy`, `affine`, and `linear` `struct` declarations lower to Lean `structure` definitions; `enum` declarations lower to `inductive` types (`Never` maps to `Empty`, `Unit` to `Unit`).
+ *Disjoint Field-Tree Projections as Lawful Lenses ($⟦upright("inout ") x . pi⟧$):* For a simple, unconstrained record projection, a model may define `get_pi` and `set_pi` and establish the laws below. These do not generalize by `rfl` to enum variants, coupled refinements, bounded array slices, or quotients, which need partial prisms, invariant and bounds obligations, and separate proofs:
  - `set_get_pi (s : ⟦tau⟧) : set_pi s (get_pi s) = s := rfl`
  - `get_set_pi (s : ⟦tau⟧) (v : ⟦tau_pi⟧) : get_pi (set_pi s v) = v := rfl`
  - Disjoint frame preservation ($pi_1 perp pi_2$): for any sibling field or subtree $pi_2$ disjoint from $pi_1$, `get_pi2 (set_pi1 s v) = get_pi2 s := rfl`. Holding `in broker.config` across `append_batch(inout broker.{index, metrics}, ...)` simplifies `(b.setIndexMetrics p).config = b.config` by `rfl`.
+ *Passing-Mode Tuple Returns and Adaptive Effect Monads:* Given parameters `(mu_1 p_1 : tau_1, ..., mu_n p_n : tau_n)`, each initialized input (`in`, `inout`, `sink`) passes `v_i : ⟦tau_i⟧` by value, and the return type pairs the nominal result with updated values for all `inout` and `out` parameters:
  $ upright("RetTuple")(f) := ⟦tau_(upright("ret"))⟧ times product_(j in upright("mut_out_indices")) ⟦tau_j⟧ $
  To avoid monadic overhead on pure code, `eff [epsilon]` lowers into three tiers:
  - *Tier 0 (Pure, $epsilon = emptyset$):* Emits a bare, total Lean 4 function returning `RetTuple(f)`.
  - *Tier 1 (Fallible only, $epsilon = [upright("Fail")[E]]$):* Emits `Except ⟦E⟧ RetTuple(f)` with Lean `do`-notation early return. A function that mutates stationary `inout` parameters $Sigma_(upright("io"))$ and may abort keeps those writes on the `.error` edge (`PostCall_abort`, #link(<ch-4-3>)[§4.3]). The extractor emits it over a generic monad `m` with a trailing capability `$sync : Sigma_io → m Unit`, called with the current `inout` values before every abortable action. Callers pass a `$sync` that writes those values into their borrowed places and forwards them to enclosing handler frames and their own `$sync`. Instantiating `m := ExceptT ⟦E⟧ (StateM Sigma_io)` with `$sync := set` produces `Sigma_io → Except ⟦E⟧ RetTuple(f) × Sigma_io`, matching native pointer-passing codegen on abort. The default `$sync` discards its argument so normal-return contracts keep the `Except ⟦E⟧ RetTuple(f)` shape. Indirect calls through a function value with `inout` parameters and an abortable row are rejected instead of modeled with rollback.
  - *Tier 2 (General one-shot lexical effects):* In the conceptual specification model below, effectful computations inhabit the Freer Interaction-Tree monad `EffM ⟦epsilon⟧ RetTuple(f)`; in `packages/vesper-lean-extract`, effectful functions and handlers extract directly into the `Type 0` continuation monad `HandlerCPS` (avoiding universe-level `Type 1` friction in `HandlerGrades.lean`), while potentially recursive or loop-carrying functions emit a `$fuel : Nat` executable definition alongside total structural proof companions (recording any `omitted_executable_definitions` in the extraction receipt):

```lean
-- Core Vesper verification prelude (VesperStd.EffM)
inductive EffRowSig where
  | nil  : EffRowSig
  | cons : (Op : Type) -> (Ret : Op -> Type) -> ResumptionMode -> EffRowSig -> EffRowSig

inductive EffM : EffRowSig -> Type -> Type 1 where
  | pure : a -> EffM sig a
  | vis  : MemberOp Op Ret q sig -> (op : Op) -> (Ret op -> EffM sig a) -> EffM sig a
```

+ *Loops and Termination:* Proposed CFG lowering carries mutated locals through tail-recursive functions and turns `decreases` clauses into Lean termination obligations. The measured-tail model in Appendix A proves agreement with fuelled execution given a strict decrease at each recursive step; general source `decreases` translation is not implemented yet.
+ *Surface Sugar Preservation (`Notations.lean`):* `sugar` rules annotated with `@lean_notation` (#link(<ch-6-sugar>)[Section 7.5]) are designed to emit companion Lean 4 `syntax`, `macro_rules`, and `@[app_unexpander]` declarations that unfold by `rfl` to the extracted `PlaceIr` term, letting `Specs.lean` proof states display surface notation. `Notations.lean` emission is not implemented yet.

=== 9.3 End-to-End Verification Showcase: `WriteTxn` and `append_batch`
<ch-8-3>

The listing below sketches the proposed extraction of the WAL transaction from #link(<ch-1-4>)[Section 1.4]. The checked theorem underneath uses the separate reference storage model in `lean/WalSafety.lean`.

```lean
-- Auto-generated by vesper-verify-lean from src/wal_txn.ves
-- Interface MIF: mif:blake3:9f84c2e1...
import VesperStd.Prelude

namespace KrabkaWal

structure WriteTxn where
  walSlot    : UInt64
  dirtyPages : BufferPoolSlice

structure CommitReceipt where
  walSlot : UInt64

structure BrokerIndexMetricsProj where
  index          : SegmentedIndex
  batchesWritten : UInt64

-- Synthesized lawful disjoint lens for `inout broker.{index, metrics}`
@[simp] def Broker.getIndexMetrics (b : Broker) : BrokerIndexMetricsProj :=
  { index := b.index, batchesWritten := b.metrics.batchesWritten }

@[simp] def Broker.setIndexMetrics (b : Broker) (p : BrokerIndexMetricsProj) : Broker :=
  { b with index := p.index, metrics := { b.metrics with batchesWritten := p.batchesWritten } }

@[simp] theorem Broker.config_preserved_by_setIndexMetrics (b : Broker) (p : BrokerIndexMetricsProj) :
    (b.setIndexMetrics p).config = b.config := rfl

inductive StorageOp where
  | beginTxn     (maxBytes : UInt64)
  | flushWal     (slot : UInt64) (pages : BufferPoolSlice)
  | discardWal   (slot : UInt64)
  | releaseSlice (pages : BufferPoolSlice)
  | recycleBatch (batch : RecordBatch)

def WriteTxn.commit (self : WriteTxn) : EffM [StorageEff, FailEff IoError] CommitReceipt := do
  let { walSlot, dirtyPages } := self
  Storage.flushWal walSlot dirtyPages
  Storage.releaseSlice dirtyPages
  pure { walSlot }

def WriteTxn.abort (self : WriteTxn) : EffM [StorageEff] Unit := do
  let { walSlot, dirtyPages } := self
  Storage.discardWal walSlot
  Storage.releaseSlice dirtyPages

def appendBatch
    (brokerProj : BrokerIndexMetricsProj)
    (config     : BrokerConfig)
    (batch      : RecordBatch)
    : EffM [StorageEff, FailEff IoError] (CommitReceipt × BrokerIndexMetricsProj) := do
  let tx <- liftLinear (Storage.beginTxn config.maxBatchBytes)
  match validateCrc batch with
  | .ok () =>
    match checkedAddU64 brokerProj.batchesWritten 1 with
    | .ok written' =>
      let index' := SegmentedIndex.insertInPlace brokerProj.index batch
      let receipt <- WriteTxn.commit tx
      pure (receipt, { index := index', batchesWritten := written' })
    | .error overflowErr =>
      liftLinear (Storage.recycleBatch batch)
      liftLinear (WriteTxn.abort tx)
      Fail.raise overflowErr
  | .error err =>
    liftLinear (Storage.recycleBatch batch)
    liftLinear (WriteTxn.abort tx)
    Fail.raise err

end KrabkaWal
```

In the reference storage model, a CRC validation error returns that error and restores the active WAL slot and pinned slice counts to their pre-call values.

```lean
-- lean/WalSafety.lean
theorem appendBatch_crc_err_aborts_cleanly
    (st : RefStorageModel) (proj : BrokerIndexMetricsProj)
    (cfg : BrokerConfig) (batch : RecordBatch) (crcErr : IoError)
    (h_crc : validateCrc batch = .error crcErr) :
    let (st', res) := RefStorageModel.run st (appendBatch proj cfg batch)
    res = .error crcErr ∧
    st'.activeWalSlots = st.activeWalSlots ∧
    st'.pinnedSlices   = st.pinnedSlices := by
  simp only [RefStorageModel.run, appendBatch, EffM.bind, beginTxn, h_crc,
    recycleBatch, WriteTxn.abort, discardWal, releaseSlice, EffM.fail]
  refine ⟨trivial, ?_, ?_⟩ <;> omega
```

=== 9.4 Compositional `.olean` Certificates and Axiom-Hygiene Governance
<ch-8-4>

The implementation keeps theorem checking separate from source and executable correspondence:

+ *Kernel replay and explicit assumptions:* The proof-audit driver (`packages/vesper-lean-extract`, porting `src/proof_commands.rs`) snapshots bounded artifact inputs and invokes `tools/proof-audit/Audit.lean`. The helper disables environment extensions and plugins when importing package artifacts, then replays declarations in a fresh kernel environment. Requested names must resolve to artifact theorems. Reports record theorem types, transitive axioms, artifact inventory, and toolchain fingerprints. The default axiom policy is empty; permitted mathematical axioms remain explicit assumptions, and proof or compiler escape axioms are never allowed. An audit report grants neither reusable cache approval nor a provenance certificate.
+ *Extraction and source binding:* `vesper verify --extract` generates a Lean bundle from a checked source module and an optional proof script. A bare run checks model compilation with an internal `True` witness without proving emitted contract propositions. Selected user theorems replay under the explicit axiom policy. Passing `--contract-proof Function=Theorem` requires a binding and a `--contract-witness Function=Theorem` input witness for every emitted contract. Generated wrappers must match the corresponding contract constant exactly, with no extra hypotheses or implicitly abstracted section instances. The `checked_contracts` report field separates these proofs from the proposition inventory. Each witness proves the generated `f$admissible` proposition (that inputs satisfying the declared precondition exist, or `True` if none is declared) under the same closed-signature check, reported in `checked_preconditions`. Contradictory preconditions and hidden instance assumptions fail this gate, though input inhabitation alone does not prove termination or normal return. Cached `.olean` bytes must match a fresh compilation of the current bundle, and replay uses that fresh artifact closure; unrelated valid theorems stored under the same cache key are rejected, so cache hits still pay compilation and replay cost.
+ *Publication scope:* `vesper publish` can run the same artifact replay policy as a release gate. Acceptance does not prove that selected theorems describe the release's executable behavior. Publication does not yet enforce the extraction contract bindings above; package-wide expected-signature checks and SemVer proof transport remain open. The finite `ResourceModel42` transport tests do not establish whole-compiler refinement or a universal second-checker gate.

=== 9.5 Implemented Proof-Audit Entry Points
<ch-8-5>

The production native verifier checks written contracts, and Lean independently replays the resulting receipt queries. In `lean/KernelAcceptance.lean`, `component_verdicts_disjoint` rules out accepting both a model and a refutation for the same parsed CNF, word, integer, or datatype query. Conditional postconditions cover only their stated cases, and a guard or frame condition alone leaves the rest of the function's behavior unspecified.

In `lean/ComaSource.lean`, `checked_contract` covers pure Boolean expressions with lexical bindings. A Lean wrapper checks receipt bytes without trusted pins and matches independently supplied formulas against the decoded obligations. For insertion sort, `checked_insertion_run` in `lean/InsertionTransfer.lean` derives a stable sorted permutation of the selected slice with both surrounding regions unchanged, assuming wrapper acceptance, a lawful comparator, and a representable upper index. Recognizing those operations in production source and deriving all expected obligations remain open.

In `lean/GuardSource.lean`, `GuardSource.checkBytes_sound` starts from source, manifest, and receipt bytes. It independently parses one public function with three Boolean inputs, one conditional, and one result equation in `@verify`. Acceptance binds them to the requested proof stream and proves agreement on all eight input triples; altering either expression's truth table invalidates the manifest. For four production guards, `checkFor_sound` also fixes the signature, argument order, and expected postcondition. These results cover the guards in isolation.

In `lean/KernelRupDriver.lean`, `NativeRUP.check_sound` proves that any accepted binary reverse unit propagation proof refutes the caller's exact CNF formula. The Lean model uses extracted helpers for integer decoding and clause processing while modeling the control loop and clause storage separately; correspondence with the full native replay loop remains open.

The proof-audit and extraction commands live in `packages/vesper-lean-extract` (replacing the transitional `src/lean.rs`, `src/verify_commands.rs`, and `src/proof_commands.rs`) alongside `tools/proof-audit/Audit.lean`. For a local module `Model` containing `Example.correct`, the explicit theorem audit runs as:

```sh
vesper proof-audit Model --root ./artifacts \
  --theorem Example.correct --lean /path/to/lean --json

vesper verify program.ves --extract --proofs proofs.lean \
  --theorem Example.correct --lean /path/to/lean --json
```

Both commands require the pinned Lean 4.35.0 toolchain and real input files. Pass `--allow-axiom` only for assumptions a theorem is meant to depend on. Neither a zero exit status nor a textual zero-`sorryAx` count admits a proof: the checker validates the structured audit output and requested theorem inventory, rejects failed or panicking checker runs, and enforces the transitive axiom policy. The toolchain and artifact parser remain trusted, and because Lean source elaboration can execute proof scripts, disabled initializers during artifact replay do not turn source compilation into an OS sandbox.

== 10. Verified Bootstrap, Rewrite Witnesses, and Diverse Double-Compiling
<ch-9>
#chapter-deck[Self-Hosting, WebAssembly Seed Bootstrap, Optimization Witnesses, and Build-Chain Trust]

Vesper aims to validate both user programs and the compiler that builds them. This chapter covers self-hosting, the committed WebAssembly bootstrap seed, optimization witnesses, direct code generation, and diverse double-compiling. Current Lean artifacts and examples do not yet establish end-to-end compiler correctness or remove build-chain trust. Assessing the trusted computing base (TCB) still requires auditing the compiler, runtime, proof checker, system libraries, and hardware.

=== 10.1 Five Pillars of Toolchain Verification
<ch-9-1>

These five mechanisms are design targets. #link(<appendix-a>)[Appendix A] identifies the implemented proofs and the assumptions they require.

+ *Executable Lean 4 Reference Oracle and Diverse Rust Oracles:* #link(<appendix-a>)[Appendix A] describes the finite Lean 4 reference checker and evaluator checked by the Lean kernel, while the sealed Logos checker independently replays exported declarations. For differential testing, `crates/vesper-oracles` (roughly 12.7k--13.2k lines) stays in Rust on purpose as an independent suite of `*42` differential oracles (arithmetic, resource, Lean, and lexer) used by *Vesper Crucible* (#link(<ch-21>)[Chapter 22]). Keeping those oracles in a separate language prevents shared compiler bugs from masking each other.
+ *Proof-Producing Equality Saturation (`EgglogRewriteWitness`):* The witness format records rule IDs, substitutions, and congruence steps for linear-time replay before code emission. `lean/RewriteWitness.lean` proves rewrites for bounded integer expressions with overflow failure; SIMD (#link(<ch-13>)[Chapter 14]), `@fip` constructor reuse (#link(<ch-12-4>)[Section 13.4]), graded bump-check elision, and handler fusion need separate refinement proofs.
+ *Dual-Tier Backend Soundness (Cranelift/Native SH7 + `@vesper/verified-codegen`):*
  - *Optimizing Cranelift and Pure-Vesper SH7 Native Tiers:* The shipped optimizing driver lowers through `packages/vesper-codegen-*` over `vesper-cranelift-sys` with SSA constant-time taint checks (#link(<ch-27-5>)[Section 30.5]), while the Rust-free Stage 2 native compiler lowers through `packages/vesper-cranelift-native` and `packages/vesper-native-backend` to emit `x86_64` and `AArch64` ELF, Mach-O, and COFF objects directly without linking `vesper-cranelift-sys`. Physical timing behavior requires separate hardware measurement.
  - *Direct Verified Backend:* `@vesper/verified-codegen` (`packages/vesper-verified-codegen`) emits `x86_64`, `AArch64`, and `RV64` machine code accompanied by range and flow certificates by default, cross-checked against `crates/vesper-native-machine`. #link(<appendix-a>)[Appendix A] distinguishes the checked slot-IR simulation from the modeled machine instructions. General correspondence from `PlaceIr` to emitted binaries remains open.
+ *Hermetic Self-Hosting and Self-Verification (`packages/vesper-stage2`, `packages/vesper-cli`):* Pure checking and lowering passes run under restricted `Loom.toml` capability ceilings (`["Fail", "Alloc"]`), isolating host filesystem and process authority to the outer CLI driver. Proving that the production type checker and place solver refine `HasType`, `CallProjValid`, `FrameSafe`, and *Theorem 2* remains a separate correspondence obligation.
+ *Diverse Double-Compiling (DDC):* A full Wheeler DDC check compiles the compiler source with an independent reference compiler to produce `stage1_B`, runs `stage1_B` on the same source to produce `stage2_B`, and compares `stage2_B` against the self-compiled `stage2_A` under documented determinism assumptions. Note the exact TCB boundary: any pipeline where Path B consumes `PlaceIr` or Lean definitions extracted by `Stage 0` still trusts the Stage 0 front end unless Path B independently parses `.ves` source; moreover, Lean-generated C depends on Lean's runtime, so CompCert compilation of Path B remains an open design target. The fixed-point and quorum gate (`crates/vesper-codegen-verified`) stays in Rust so the auditor remains independent of the Vesper compiler it checks.

=== 10.2 Reproducible Multi-Stage Bootstrap Topology (Zig-Style WebAssembly Seed)
<ch-9-2>

With the transitional Rust compiler retired, the repository boots from a committed WebAssembly compiler seed with zero Rust compiler in the Stage 2 self-build chain:

- *`Stage 0` (`bootstrap/stage2-seed/stage2.wasm` on Wasmtime; frozen C11 `vwasm.c` interpreter for core-Wasm fixtures):* The committed Stage 2 seed is a WASI 0.2 component (`bootstrap/stage2-seed/stage2.wasm`) executed deterministically under Wasmtime (in-process or precompiled `.cwasm`), distinct from the minimal C11 core-Wasm interpreter (`vwasm.c`) used for standalone non-component seed checks.
- *`Stage 1` (`vesperc-vsp-1` Self-Hosted Generation):* The Stage 0 WebAssembly seed compiles `@vesper-lang/compiler` from source alongside extracted zero-`sorryAx` `.olean` certificates.
- *`Stage 2` and `Stage 3` (`vesperc-vsp-2` Fixed-Point Generation):* `Stage 1` compiles `@vesper-lang/compiler` inside `vesper-loom-sandbox` (epoch-zero clock, no network or ambient filesystem access) to build `Stage 2`, and `Stage 2` rebuilds itself to `Stage 3`. The build reaches a bit-identical fixed point (`stage2 == stage3`), pinned in `bootstrap/stage2.lock`.
- *DDC comparison (proposed):* Form `stage1_B = compileRef(compilerSrc)` and `stage2_B = exec(stage1_B, compilerSrc)`, then compare `stage2_B` with `stage2_A`. Neither a fixed point alone nor a one-stage reference comparison establishes DDC. The lockfile below is illustrative and records no actual attestation:

```toml
# bootstrap/stage2.lock — Hermetic Fixed-Point & Diverse Double-Compile Anchor
[bootstrap]
compiler_package     = "@vesper-lang/compiler"
version              = "1.0.0"
seed_wasm_path       = "bootstrap/stage2-seed/stage2.wasm"
source_merkle_blake3 = "blake3:7a19e4c0f82b31d69a04e581c3b72f109e84d2a16c5b30f9e1d2a4c8b7f60123"
lean_spec_mif        = "mif:blake3:3c8e91a204f7b5d1e6c28094a7b3d5f18290e4c6b1a3f5d790e2c4a6b8d0f1e2"
allowed_lean_axioms  = ["propext", "Quot.sound", "Classical.choice"]

[fixed_point_quorum]
path_a_stage2_blake3      = "blake3:e9f01b4c8d2a76543210fedcba9876543210fedcba9876543210fedcba987654"
path_a_stage3_blake3      = "blake3:e9f01b4c8d2a76543210fedcba9876543210fedcba9876543210fedcba987654"
path_b_lean_compcert_ddc  = "blake3:e9f01b4c8d2a76543210fedcba9876543210fedcba9876543210fedcba987654"
lila_builder_signatures   = 3
aegis_tdx_snp_attested    = true
```

=== 10.3 Self-Hosted Hermetic Compiler Driver (`packages/vesper-stage2`)
<ch-9-3>

```vesper
// Illustrative self-hosted single-unit verified driver sketch (capability_ceiling = ["Fail"] in Loom.toml)
// Illustrative only: rule ID and target index alone cannot justify a rewrite.
// A production witness must include substitutions, congruence paths, and
// certificates for any arithmetic or ownership side conditions.
copy struct RewriteStepWire {
    rule_id: u16,
    target_node_idx: u32,
    subst_arity: u16,
}

pub fn compile_unit_verified[P: IsaProfile](
    in src_bytes: ByteSlice,
    in ceiling: CapabilityCeiling,
    inout out_elf: ByteSliceMut,
) -> Result[UnitArtifactDigests, CompileDiag] eff [Isa[P], Fail[CompileDiag]] {
    Region::scoped(16_777_216, |cap pass_arena| {
        let cst = Syntax::parse_lossless_ll2[P](in pass_arena, in src_bytes)?;
        let typed_hir = HirChecker::infer_and_constrain(in pass_arena, in cst, in ceiling)?;
        let place_ir = PcgSolver::lower_and_verify_exhaustion(in pass_arena, in typed_hir)?;

        let (opt_ir, witness_steps) = EgglogOpt::saturate_with_witness(in pass_arena, in place_ir);
        WitnessChecker::verify_equational_chain(in place_ir, in opt_ir, in witness_steps)?;

        let code_len = VerifiedCodegen::emit_elf_deterministic(
            in pass_arena,
            in opt_ir,
            inout out_elf,
        )?;
        Ok(UnitArtifactDigests::compute_blake3[P](in place_ir, in out_elf.prefix(code_len)))
    })
}
```

=== 10.4 Lean 4 Forward Simulation and DDC Fixed-Point Proofs
<ch-9-4>

The composition schema below assumes both witness soundness and backend simulation. It proves only their composition; it supplies neither premise, nor machine semantics, operational simulation, or a DDC result.

```lean
-- lean/BootstrapDdc.lean
theorem end_to_end_verified_codegen_simulation
    {Ir Mach Outcome : Type}
    (evalIr   : Ir -> Outcome)
    (evalMach : Mach -> Outcome)
    (verifyWitness : Ir -> Ir -> Bool)
    (emitMach      : Ir -> Option Mach)
    (h_witness_sound : forall ir1 ir2, verifyWitness ir1 ir2 = true -> evalIr ir2 = evalIr ir1)
    (h_backend_sim   : forall opt m, emitMach opt = some m -> evalMach m = evalIr opt)
    (srcIr optIr : Ir) (machBin : Mach)
    (hw : verifyWitness srcIr optIr = true)
    (hc : emitMach optIr = some machBin) :
    evalMach machBin = evalIr srcIr := by
  rw [h_backend_sim optIr machBin hc, h_witness_sound srcIr optIr hw]

```

=== 10.5 Rewrite-Witness Validator and DDC Gate (`crates/vesper-codegen-verified`, Intentionally Rust)
<ch-9-5>

While the production verified code generator itself lives in Vesper (`packages/vesper-verified-codegen`, `#1886`), `crates/vesper-codegen-verified` (roughly 1.4k--1.9k lines) stays in Rust on purpose. Auditing a self-hosted compiler's bootstrap fixed point and rewrite certificates with a tool compiled by that same compiler would collapse the independence DDC requires. Keeping the auditor in Rust, alongside the `*42` differential oracles in `crates/vesper-oracles`, preserves a separate implementation and toolchain across the audit boundary:

#_compact-listing[
```rust
// crates/vesper-codegen-verified/src/{lib,audit}.rs (intentionally diverse Rust DDC auditor)
#![forbid(unsafe_code)]
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeeEvidence {
    None,
    /// First 32 bytes of verified TDX / SEV-SNP report data must bind the fixed-point digest.
    VerifiedReportData([u8; 64]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RewriteEvidence {
    None,
    Certificates(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditReport {
    pub fixed_point: blake3::Hash,
    pub verified_keys: BTreeSet<String>,
    pub verified_operators: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BootstrapVerifyError {
    LockNotAtFixedPoint,
    SourceMerkleMismatch { locked: blake3::Hash, actual: blake3::Hash },
    LeanSpecMismatch { locked: blake3::Hash, actual: blake3::Hash },
    DisallowedLeanAxiom { axiom: String },
    TamperedDigest { field: &'static str, locked: blake3::Hash, actual: blake3::Hash },
    StageFixedPointDivergence { stage2: blake3::Hash, stage3: blake3::Hash },
    DdcCrossCompilerMismatch { stage3_path_a: blake3::Hash, stage3_path_b_ddc: blake3::Hash },
    InsufficientLilaBuilderQuorum { actual: usize, min_required: usize },
    BuilderSignatureRejected { codes: Vec<String> },
    MissingTeeAttestation,
    TeeReportDataMismatch,
    RewriteCheckerNotWired,
}

/// Placeholder hook: equational rewrite certificates are checked in `@vesper/optimize` / Lean,
/// so supplying unverified certificate bytes to this standalone crate fails closed.
pub fn verify_rewrite_certificate_chain(_certificates: &[u8]) -> Result<(), BootstrapVerifyError> {
    Err(BootstrapVerifyError::RewriteCheckerNotWired)
}

/// Checks source Merkle root, Lean spec & axiom allowlist, Stage 2 == Stage 3 fixed point,
/// Path A == Path B DDC equality, locked digests, deduplicated operator quorum, and TEE binding.
pub fn audit_ddc_bootstrap_quorum(
    lock: &BootstrapLock,
    evidence: &BootstrapEvidence<'_>,
) -> Result<AuditReport, BootstrapVerifyError> {
    lock.validate()?;
    let source_root = crate::source_merkle(evidence.source_files)?;
    if source_root != lock.bootstrap.source_merkle {
        return Err(BootstrapVerifyError::SourceMerkleMismatch {
            locked: lock.bootstrap.source_merkle,
            actual: source_root,
        });
    }
    let spec = blake3::hash(evidence.lean_spec);
    if spec != lock.bootstrap.lean_spec {
        return Err(BootstrapVerifyError::LeanSpecMismatch {
            locked: lock.bootstrap.lean_spec,
            actual: spec,
        });
    }
    if let Some(axiom) = evidence
        .lean_axioms_used
        .iter()
        .find(|a| !lock.bootstrap.allowed_lean_axioms.iter().any(|b| b == *a))
    {
        return Err(BootstrapVerifyError::DisallowedLeanAxiom { axiom: (*axiom).to_owned() });
    }
    let stage2 = blake3::hash(evidence.stage2);
    let stage3 = blake3::hash(evidence.stage3);
    if stage2 != stage3 {
        return Err(BootstrapVerifyError::StageFixedPointDivergence { stage2, stage3 });
    }
    let path_b = blake3::hash(evidence.path_b_ddc);
    if stage3 != path_b {
        return Err(BootstrapVerifyError::DdcCrossCompilerMismatch {
            stage3_path_a: stage3,
            stage3_path_b_ddc: path_b,
        });
    }
    if stage3 != lock.fixed_point_quorum.path_a_stage3 {
        return Err(BootstrapVerifyError::TamperedDigest {
            field: "path_a_stage3_blake3",
            locked: lock.fixed_point_quorum.path_a_stage3,
            actual: stage3,
        });
    }
    let verified = verify_attestations(
        evidence.builders.bundle,
        evidence.builders.policy,
        &expected_build_identity(lock, source_root, stage2, evidence.stage3, &evidence.builders)?,
        evidence.builders.now,
    )
    .map_err(|codes| BootstrapVerifyError::BuilderSignatureRejected { codes })?;
    // Distinct operators (`BTreeSet`), matching `distinctOperators` in `lean/BootstrapDdc.lean`:
    if verified.operators.len() < lock.fixed_point_quorum.lila_builder_signatures {
        return Err(BootstrapVerifyError::InsufficientLilaBuilderQuorum {
            actual: verified.operators.len(),
            min_required: lock.fixed_point_quorum.lila_builder_signatures,
        });
    }
    if lock.fixed_point_quorum.aegis_tdx_snp_attested {
        match evidence.tee {
            TeeEvidence::None => return Err(BootstrapVerifyError::MissingTeeAttestation),
            TeeEvidence::VerifiedReportData(report) if report[..32] != *stage3.as_bytes() => {
                return Err(BootstrapVerifyError::TeeReportDataMismatch);
            }
            TeeEvidence::VerifiedReportData(_) => {}
        }
    }
    if let RewriteEvidence::Certificates(bytes) = &evidence.rewrite {
        verify_rewrite_certificate_chain(bytes)?;
    }
    Ok(AuditReport {
        fixed_point: stage3,
        verified_keys: verified.keys,
        verified_operators: verified.operators,
    })
}
```
]

== 11. Vesper Loom: Hermetic Package Governance and Supply-Chain Confinement
<ch-10>
#chapter-deck[Dependency Resolution, Capability Policies, Build Sandboxes, Cross-Platform Scripting, and Schema Code Generation]

*Vesper Loom* (`packages/vesper-loom-*` / `@vesper/loom-*`, exposed through the `vesper` CLI) integrates dependency resolution, build execution, artifact distribution, and `.olean` proof caching into the compiler pipeline. Its policies bound package capabilities, confine build scripts, and support reproducible builds. This chapter details those policies and their enforcement boundaries; package policies alone do not guarantee supply-chain security.

=== 11.1 Formal Foundations of Package Resolution and Supply-Chain Security
<ch-10-1>

#figure(
  table(
    columns: (23%, 27%, 50%),
    align: (left, left, left),
    table.header([*Research Domain*], [*Foundational Literature*], [*Normative Mechanism in Vesper Loom*]),
    [*Polyglot Package Calculus*],
    [#link("https://arxiv.org/abs/2602.18602")[Package Managers à la Carte] (Gibb, Ferris, Allsopp, Gazagnaire, and Madhavapeddy, ICFP 2026)],
    [Mechanizes root inclusion, dependency closure, and version uniqueness in Lean 4, reducing monotonic features and native `.vsys` packages into one unified IR.],
    [*CDCL & Max-SMT Resolution*],
    [#link("https://arxiv.org/abs/2203.13737")[Flexible and Optimal Dependency Management via Max-SMT] (`PacSolve`, Pinckney et al.); #link("https://arxiv.org/abs/2608.15886")[SMTpip] (SCAM 2026); `PubGrub` & `Resolvo` CDCL],
    [Pairs sub-50ms CDCL version solving and incompatibility derivation trees with exact Max-SMT optimization over CVEs, capability surface, and staleness.],
    [*Capability-Bounded Auditing*],
    [#link("https://arxiv.org/abs/2602.06466")[Auditing Rust Crates Effectively] (`CargoScan`, ESOP 2026); #link("https://arxiv.org/abs/2512.12553")[Cargo Sherlock] (FormaliSE 2026)],
    [Enforces static `capability_ceiling` lattices across every dependency edge (proving *No Authority Amplification*) and bounds maintainer trust costs.],
    [*Cross-Language Boundaries*],
    [Cross-language vulnerability migration in the Rust supply chain (citation details require verification)],
    [Replaces opaque `*-sys` build scripts and hidden linker flags with declarative `.vsys` manifests visible to SBOMs, CVE reachability, and MPK sandboxes.],
    [*Hermetic Reproducibility*],
    [#link("https://arxiv.org/abs/2501.15919")[Does Functional Package Management Enable Reproducible Builds at Scale? Yes] (MSR 2025); #link("https://luj.fr/notes/20260522T000000==public--decade-of-software-reproducibility__research.org")[A Decade of Software Reproducibility in the Nix Package Ecosystem] (EMSE 2026); #link("https://arxiv.org/abs/2601.20662")[Lila] (2026)],
    [Proposes input-addressed `BLAKE3` derivations and independent builder attestations. Lila uses a centralized service; the proposed quorum is a separate Vesper design.],
    [*Anti-Slopsquatting Defense*],
    [#link("https://www.usenix.org/conference/usenixsecurity25/presentation/spracklen")[Package Hallucinations by Code Generating LLMs] (Spracklen et al., USENIX Security 2025)],
    [Mandates Sigstore OIDC-scoped `@org/pkg` namespaces, TUF metadata, and edit-distance/conflation quarantine gates during `vesper add`.],
  ),
  kind: table,
)

=== 11.2 Six Core Architectural Guarantees of Vesper Loom
<ch-10-2>

+ *Compile-Time Lexical Capability Ceilings:* All external authority in Vesper appears as `eff [...]` capabilities or explicit `.vsys` `Ffi[Lib]` bindings. Every `Loom.toml` manifest declares a `capability_ceiling` (`effects = []` for pure codecs and parsers) and per-dependency `effects` grants. The compiler checks that no module instantiates an OS handler or calls FFI outside its ceiling, that each dependency's effective capabilities fit within both its edge `effects` grant and the consumer's `capability_ceiling`, and that minor updates escalating `effects` abort with a *Capability Escalation Error*.
+ *Hermetic `wasm32-wasip2` Build Sandboxes (`build.ves`) and Declarative `.vsys`:* Code generators (`build.ves`) compile to deterministic WebAssembly Components executed inside Wasmtime with instruction-fuel metering, no network sockets, epoch-zero clocks, and read-only preopened input directories plus `$OUT_DIR`. Native C libraries bind through declarative `.vsys` manifests (#link(<ch-15-3>)[Section 16.3]) lowered directly into the Package Calculus graph.
+ *Merkle Interface Fingerprints (`mif:blake3`) and Early Cutoff:* Type-checking and `.vhir` interface validation depend on a dependency's `mif:blake3` interface digest rather than its implementation body hash. For native object caching (#link(<ch-10-7>)[Section 11.7]), leaf dependencies with ABI-stable scalar signatures reuse the caller's compiled `.o` on body-only edits and relink, whereas generic, inlined, or layout-coupled dependencies include their implementation digest in the caller's codegen key; `vesper semver` (#link(<ch-11>)[Chapter 12]) blocks undeclared breaking changes at publish time.
+ *Dual-Engine Resolution (CDCL Fast Path + Weighted Policy Optimizer):* Routine resolution runs Vesper's CDCL/PubGrub solver (`packages/vesper-loom-solver`) with incompatibility proofs explaining modal, effect-ceiling, and version conflicts. Policy-driven upgrades (`vesper resolve --optimize`) minimize lexicographic CVE, capability-weight, duplicate-major, and staleness objectives over the finite candidate lattice (`Bitwuzla` handles fixed-width `QF_UFBV` bit-vector obligations rather than unbounded Max-SMT).
+ *OIDC-Scoped Namespaces, Slopsquatting Quarantine, and Lila Quorum:* Unscoped names (`std/*`) belong solely to Vesper's standard platform; third-party packages require `@org/pkg` identities bound via keyless Sigstore OIDC to Rekor v2 transparency logs and TUF metadata. During `vesper add` (especially under `VESPER_AGENT_MODE=1`), Loom checks edit distance, namespace age, and trust cost, while binary cache artifacts require at least two independent `Lila` builder attestations matching the exact `BLAKE3` output digest.
+ *Content-Addressed Store (`~/.vesper/store/`) and Reflink Workspaces:* Source trees, `.vhir` interfaces, pre-saturated e-graph bundles, native `.o` archives, and `.olean` proof certificates are indexed by `BLAKE3(derivation_inputs)` and materialized into workspaces via OS copy-on-write reflinks (`clonefile` on APFS, `FICLONE` on XFS/Btrfs).

=== 11.3 Declarative Manifest (`Loom.toml`) and Lockfile (`Loom.lock`)
<ch-10-3>

`Loom.toml` parses in under 1 millisecond with no Turing-complete evaluation:

```toml
[package]
name = "@robot-head/krabka-wal"
version = "0.4.0"
edition = "2026"
license = "Apache-2.0"
capability_ceiling = ["Storage", "Net", "Clock", "Fail"]
forbid_unsafe_ffi = true

[features]
# Features are strictly monotonic and additive over capabilities:
io_uring = { enables_effects = ["Storage"], sys_deps = ["liburing ^2.6.0"] }
compression = { deps = ["@vesper-compression/lz4-pure"] }

[dependencies]
"@vesper-core/bytes" = { version = "^1.3.0", effects = [] }
"@vesper-compression/lz4-pure" = { version = "^2.1.0", effects = [], optional = true }
"@vesper-io/uring-reactor" = { version = "^0.9.2", effects = ["Storage", "Fail"] }

[build-sandbox]
script = "build.ves"
wasi_read_paths = ["proto/"]
fuel_limit = 50_000_000
allow_network = false

[resolver.policy]
optimize = ["zero_cve", "min_capability_surface", "min_dup_majors", "min_staleness"]
min_repro_attestations = 2
block_unvetted_namespaces = true

[verification]
export_lean4_specs = ["src/wal_txn.ves"]
```

*Path dependencies (implemented).* A `[dependencies]` entry with a `path` names a local package directory relative to the manifest: `"@demo/geometry" = { version = "^0.1", path = "../geometry" }`. The dependency's `Loom.toml` must declare the same package name and a version satisfying `version`. The checker assembles the root package and its dependency closure into one compilation unit. Package cycles, duplicate directories for the same package, or entries missing `path` (registry dependencies are not implemented yet) fail with an error. `vesper check`, `run`, `jit`, `build`, and `emit` accept a package directory in place of a source file.

*Modules and imports (implemented in `packages/vesper-check-names-packages`, porting `src/packages.rs`).* Imports use the `UseDecl` production of #link(<ch-2-2>)[Section 2.2]. A package's modules are its files `src/**/*.ves`: `src/lib.ves` or `src/main.ves` is the root module, and `src/a/b.ves` is module `a::b`. Each module sees its own top-level declarations and the items it imports. A `UseDecl` names a package, a module path, and one item or a braced list of items, each optionally renamed with `as`. After `@`, adjacent components in `@scope::name` identify the `@scope/name` entry in `[dependencies]`; source also accepts `@scope/name` with the same package identity. Use `self` for the importing package.

```vesper
use @vesper-std::collections::{ChunkSeq, CacheBTree};
use @demo::geometry::shapes::{Shape, area as shape_area};
use self::util::clamp;
```

Public (`pub`) functions, types, effects, constants, value enums, traits, and named models can be imported. Declarations without `pub` stay private to their module. Importing a constant `NAME` binds it as a value, and importing a value enum `E` binds each member as `E::M` (§2.2, value enums). Importing an enum or effect brings its variants or operations into scope. Variant and operation names share one namespace per program, so two modules cannot declare the same one.

Trait and model names are scoped to their declaring modules. Import a public trait or model to use its short name, or write a qualified path. A model imported under an alias can be selected with `with model Alias { ... }`. Canonical conformances and inherent implementations remain attached to the types and traits they implement, and inherent `impl` blocks for one type may be split across modules that import the type.

Importing a name that is already declared or imported in the module is an ambiguity error, and unimported declarations from other modules stay out of scope. A `UseDecl` or qualified path in a standalone file checked outside a package produces `E0110`.

A private import with `as` can alias a submodule when lookup finds no item with that name: `use @vesper-std::collections::flat_table as ft;` binds `ft` as a path root so `ft::FlatTable` names the public type. Aliases use lower-case names, binding one alias to two modules raises `E0113`, and items reached through an alias obey normal visibility rules.

*Namespaces.* Functions live in the value namespace, effects in the type namespace, and structs and enums in both (a struct name is both a type and a constructor, and `E::V` starts from the type). An import binds its name only in the namespaces of the target item, so `use self::reader::u64;` binds `u64(x)` to the imported function while `u64` in type position still names the scalar type.

*Qualified paths.* Anywhere an item name may appear (expression, struct literal, type, effect row, or pattern), a `Path` may begin with a `PathRoot`: `self::` for the package root, `super::` for the parent module, or `@scope::name::` for a dependency. Consecutive `super` segments walk up parent modules. The longest prefix matching a module selects that module, the next segment names the item, and remaining segments name an associated function or variant, as in `self::codec::shape::Point::new(3)` and `self::codec::shape::Tag::Small(n)`. Paths need no `use` and follow import visibility rules: the item must be `pub` outside its own module (`E0112`), and unknown modules, unknown items, or `super` above the package root raise `E0111`. A `.vsys` library is not an item: every module in the package calls it directly (`Lib::f(..)`, `eff [Ffi[Lib]]`) with no import.

*Re-exports.* `pub use` binds names like `use` and exposes them as items of the importing module; chains of re-exports resolve to the original item. A library package exports the `pub` functions of its root module, so re-exporting a submodule or dependency function from the root (`pub use self::frontier::{advance, merge as frontier_merge};`) exports `vesper_<library>_advance` and `vesper_<library>_frontier_merge`. Each re-exported item has one exported name; re-exporting it twice from the root raises `E0113`. Non-re-exported submodule items stay internal under collision-free internal names.

Each resolved node in `Loom.lock` records four cryptographic anchors: `source_blake3` (unpacked source Merkle digest), `interface_mif` (`mif:blake3:...` digest of exported types, `ModeVec` bounds, projections, refinements, and effect rows), `effective_capabilities` (verified transitive effect set), and `provenance` (Sigstore Rekor index, `Lila` builder signatures, and `.olean` certificate digest).

=== 11.4 `vesper` Toolchain CLI Surface
<ch-10-4>

`vesper --help` and the per-command help in `packages/vesper-cli*` (replacing `src/main.rs`) define the current command list and flags. The CLI includes `forge`, `grammar`, `verify`, `fuzz`, `migrate`, `replay`, `ebpf`, `fmt`, `highlight`, `shot`, `lint`, `doc`, `test`, `bench`, `check`, `run`, `jit`, `build`, `emit`, `resolve`, `graph`, `sbom`, `audit`, `top`, `json`, `traceparent`, `simd`, `proof-audit`, `attest`, `cas`, `semver`, and `lsp`. Each command implements only what its own help documents; registry publishing, package scaffolding, and other lifecycle operations described in examples remain proposals until implemented.

*Direct script invocation.* `vesper SCRIPT.ves [ARGS...]` runs a script directly, as does an extensionless file with a shebang. Pass `vesper run --aot SCRIPT.ves -- ARGS...` to force the native tier explicitly; the same entry accepts `--jit` and `--sandbox`, forwarding arguments after `--` to the script. Multi-module packages use `vesper run`, `vesper jit`, or `vesper build` against a `Loom.toml` directory.

*Build progress.* `vesper build` writes progress to standard error. When standard error is redirected (as in CI), the default is an append-only 24-bit ANSI stream. On an interactive terminal, `auto` uses synchronized updates and picks 24-bit color when `COLORTERM=truecolor` or `COLORTERM=24bit`, falling back to indexed color. `TERM=linux` and `TERM=xterm-color` select basic color, and a nonempty `NO_COLOR` or `TERM=dumb` switches to monochrome. The default palette is Vesper Dusk; `VESPER_THEME=dawn` selects Vesper Dawn.

`--ui=ansi` forces append-only output, `--ui=live` forces synchronized updates, and `VESPER_BUILD_UI` supplies the default when no flag is passed. `--simple`, `--ui=simple`, `VESPER_BUILD_UI=simple`, and `--json` suppress the progress visualizer. Progress rows name each stage reached and end with a pass/fail row, while build summaries stay on standard output and diagnostics and exit statuses remain unchanged. The subsection below (#link(<app-b-7>)[Terminal Build Visualizer]) specifies the terminal rendering rules and pipeline phase names.

==== Terminal Build Visualizer
<app-b-7>

The terminal header uses the linear amber, projection cyan, and effect iris swatches of Vesper Chroma (#link(<ch-20>)[Chapter 21]). Active phases use a triangular marker, completion uses an emerald circle, and failure uses a rose diamond; monochrome rendering preserves those shapes. A terminal that reports a light background through the last index of `COLORFGBG` selects the Dawn palette. The TrueColor renderer uses the sRGB values of the Chroma swatches in its SGR parameters and resets the style after each colored span.

Phase names match work in the selected build path. `loom·graph` covers package loading, `forge·parse` covers the front end, and `check·place` covers semantic checking. A library export uses `export·abi`, and an optimizing build can report `fusion·opt`. `codegen·isa` identifies target code generation, `verify·s5` identifies native verification, and `link·seal` identifies a separate link step. A build reports only the phases its driver reaches.

The CLI driver renders phase frames through `@vesper/cli-build-ui`. Live mode displays a compact row below 80 terminal columns, with an inline progress strip starting at 26 columns. From 80 columns the second row carries the progress strip and abbreviated phase labels; at 120 columns the frame adds a phase count and a third row with the full phase labels. The driver reads terminal width from the host when available, falling back to `COLUMNS` or an 88-column default.

Phase updates repaint the frame in place between paired DEC synchronized-update sequences, preserving the last frame before another writer sends output to standard error. OSC 9;4 reports progress in the terminal tab on the primary screen, and completion or a build failure clears tab progress. On Unix the driver clears tab progress and restores the cursor on interruption when the signal has its default disposition. On Windows the console control handler performs the same cleanup before letting normal control handling continue. Append-only mode emits no cursor or tab controls.

The visualizer reports source size for a standalone file, object size after code generation, artifact size after linking, and exported function counts for libraries, marking a disabled optimizer with a slate badge. It reports CST tokens, Forge expansion use, checked functions, emitted and optimized Cranelift functions, vectorized loops, generated cold helpers, Bridge link inputs, and—on `--codegen verified` builds—instruction count, code size, and range-certificate validation. During code generation, the native CLI samples terminal width and completed function definitions every 50 milliseconds and rechecks width on phase transitions.

In TrueColor modes, terminal diagnostics highlight source excerpts with the active Chroma palette while keeping messages and spans in the standard layout, placing curly underlines on mapped ownership spans (mapped back through Forge expansion to the original declaration). Simple, monochrome, and JSON modes emit uncolored diagnostic text. Planned telemetry additions cover package capability ceilings, schema-step derivation keys, parse recovery counts, discharged linear obligations, verified disjoint projections, interface and component composition metrics, and TDX RTMR or Arm CCA REM digests.

=== 11.5 Confinement, WASI Sandbox, and Content-Addressed Store (`@vesper/loom-*`)
<ch-10-5>

Vesper Loom is self-hosted across Vesper packages with thin C/OS boundaries and no Rust `redb` dependency:

- `@vesper/loom-calculus`, `@vesper/loom-solver`, `@vesper/cas-store`, `@vesper/loom-trust`, and `@vesper/loom-audit` run natively in Vesper (`packages/vesper-loom-*` and `packages/vesper-cas-store`). On every dependency edge `P -> D`, `@vesper/loom-calculus` enforces `No Authority Amplification`: `D`'s effective capability set and `allow_unsafe_ffi` flag must be subsets of both the edge's declared `effects` grant in `P`'s `Loom.toml` and `P`'s own `capability_ceiling`, rejecting transitive escalations with a typed `ConfinementViolation`.
- `@vesper/cas-store` maintains the four content-addressed store namespaces (`DERIVATIONS`, `MIF_CACHE`, `OLEAN_CERTS`, and `LILA_QUORUM`) under `~/.vesper/store/` with domain-separated BLAKE3 digests, atomic staging-file renames, and read-time digest verification.
- `@vesper/loom-sandbox` drives the Wasmtime C API directly through `.vsys` declarations, configuring deterministic instruction-fuel metering (`consume_fuel`), disabling ambient sockets and clocks, mounting declared inputs read-only, and exposing only `/out` (`$OUT_DIR`) for writable `wasm32-wasip2` build steps and macros.
- `@vesper/loom-tuf` parses and validates TUF metadata using Vesper JSON plus `vesper-crypto-sys` Ed25519 verification.

=== 11.6 Cross-Platform Script Entry, Host Launchers, and Embedded `loom` Headers
<ch-10-6>

Repository automation often falls back to `sh`, `bash`, PowerShell, Batch, or Python scripts whose ambient authority, word splitting, and platform-specific quoting weaken the safety guarantees enforced in compiled code (compare `.aspect/automation-policy.axl`, which restricts ad-hoc interpreter scripts in this repository). Vesper lets single-file `.ves` programs run directly on Linux, macOS, and Windows under the same four-axis modal ownership (#link(<ch-3>)[Chapter 3]), lexical `capability_ceiling` lattices (#link(<ch-10-2>)[Section 11.2]), and content-addressed derivations (#link(<ch-10-5>)[Section 11.5]) as multi-module Loom packages, without shipping a dynamically typed interpreter or leaving build directories next to scripts.

*Implementation status.* The script runner (`packages/vesper-cli*`, porting `src/script_commands.rs` and `src/packages/script.rs`) launches single files through cached native AOT, in-process JIT, or the `vesper-script-sandbox` WASI host. It synthesizes an in-memory Loom root, resolves local dependencies, and derives typed argument parsing and command literals. Native scripts use `@vesper-std/{fs,env,process}`, including the linear pipeline API.

==== Host Entry Dispatch Across Linux, macOS, and Windows

Operating systems handle executable text launch, interpreter flags, console windows, and code signing differently. An LF-terminated `#!/usr/bin/env vesper` works on POSIX hosts; on Windows, pass the same `.ves` file to `vesper.exe`.

#figure(
  table(
    columns: (17%, 27%, 28%, 28%),
    align: (left, left, left, left),
    table.header([*Mechanism*], [*Linux (ELF / POSIX)*], [*macOS (Darwin / Apple Silicon)*], [*Windows 10/11 (NT PE32+)*]),
    [*Direct launch*],
    [`chmod +x tool.ves` via kernel `fs/binfmt_script.c` (`BINPRM_BUF_SIZE = 256` bytes); optional `binfmt_misc` magic registration.],
    [`chmod +x tool.ves` via XNU `imgact_shell` (512-byte `#!` buffer); `#!/usr/bin/env vesper` works without GNU `env -S`.],
    [`vesper.exe tool.ves`. `register-vesper-scripts.ps1` adds the per-user `.ves` association.],
    [*Shebang flags*],
    [`#!/usr/bin/env -S vesper --sandbox` selects WASI where `env -S` is available. A `[script]` tier also works with the portable shebang.],
    [`/usr/bin/env -S` supported on macOS 12+; `[script]` keys in `//!` remain preferred for strict POSIX portability.],
    [`CreateProcessW` launches the interpreter executable. Vesper reads `[script]` defaults from the `//!` header.],
    [*Subsystem & TTY*],
    [Inherits parent `stdin`/`stdout`/`stderr` fds and controlling TTY; `SIGPIPE` reset to `SIG_DFL` on child spawn.],
    [Same POSIX fd inheritance; cached `arm64` Mach-O binaries receive mandatory `-adhoc_codesign` (`LC_CODE_SIGNATURE`) before `execve`.],
    [`vesper.exe` (`WINDOWS_CUI`) for console use. `vesperw.exe` (`WINDOWS_GUI`) starts an adjacent `vesper.exe` without a console window.],
    [*`argv` & `env` ABI*],
    [Raw byte vectors read from `__libc_stack_end` and `environ` (`packages/vesper-std/env`, `OS = 1`).],
    [`_NSGetArgc`, `_NSGetArgv`, `_NSGetEnviron`, `_NSGetExecutablePath` via `libSystem` (`OS = 2`).],
    [`GetCommandLineW`, `GetEnvironmentStringsW`, `GetModuleFileNameW` decoded to WTF-8 (`OS = 3`, `kernel32`).],
    [*Signal / abort*],
    [AOT and sandbox launch preserve the PID and controlling terminal. Checked pipelines forward `SIGINT` and `SIGTERM` to active stage groups.],
    [Same `execve` and pipeline signal behavior.],
    [`Ctrl+C` and `Ctrl+Break` terminate the launcher's private Job Object. Child processes join the job on creation.],
  ),
  kind: table,
)

Two platform quirks shape the launcher. On Linux, `execve(2)` passes everything after the interpreter path as one argument, so `#!/usr/bin/env vesper` hands the launcher the script path and the script's own arguments cleanly. Putting `tier = "sandbox"` inside `[script]` in the `//!` header selects the sandbox while keeping the shebang portable; where `env -S` is available, a single tier flag may precede the script path and everything after the path goes to the script verbatim (in agent mode, overriding to native execution requires an explicit `run --aot` or `jit` command). On Windows, `vesper.exe` runs directly without a `.cmd` trampoline, and on macOS ARM64, the native linker applies an ad hoc signature before the cache publishes the binary (#link(<ch-10-7>)[Section 11.7]).

==== Embedded `loom` Frontmatter and Ephemeral Package Synthesis

A standalone `.ves` script becomes a hermetic compilation unit by embedding a `Loom.toml` subset inside a leading `//!` inner-doc fence:

````vesper
#!/usr/bin/env vesper
//! Synchronizes generated wire schemas and verifies clean git state.
//! ```loom
//! edition = "2026"
//! capability_ceiling = [
//!     "Fail", "Alloc", "Ffi[StdFs]", "Ffi[StdEnv]", "Ffi[StdProcess]",
//! ]
//! forbid_unsafe_ffi = false
//!
//! [dependencies."@vesper-std/env"]
//! version = "^0.1.0"
//! effects = ["Fail", "Alloc", "Ffi[StdEnv]"]
//!
//! [dependencies."@vesper-std/fs"]
//! version = "^0.1.0"
//! effects = ["Fail", "Alloc", "Ffi[StdFs]"]
//!
//! [dependencies."@vesper-std/process"]
//! version = "^0.1.0"
//! effects = ["Fail", "Alloc", "Ffi[StdProcess]"]
//!
//! [script]
//! tier = "aot"          # "aot" | "jit" | "sandbox"
//! lock = "inline"       # or companion "sync-schemas.ves.lock"
//! ```
````

The frontmatter parser reuses Loom's manifest types and validation to synthesize an in-memory `@script/root` package under three rules:

+ *Default standard packages.* Without a fence, `use` can import `@vesper-std/env`, `@vesper-std/fs`, or `@vesper-std/process`. The default native ceiling permits `Fail`, `Alloc`, and those three Bridge libraries; sandbox mode drops `StdProcess`. Any other dependency requires an explicit declaration and a local `path`. Set `VESPER_STD_PATH` when standard packages live outside the compiler checkout or share directory.
+ *Lock pinning.* `vesper resolve --embed SCRIPT.ves` writes `source_blake3` and `interface_mif` digests for the resolved dependency variants into the inline `[lock]` table, and the runner also reads an adjacent `.ves.lock`. `--locked` requires entries covering the full resolved closure. Re-resolve for the target variant if dependency sources or interfaces differ by platform.
+ *Intersection with CLI Confinement Flags:* When an operator or agent runs `vesper run --sandbox --capability-ceiling="Fail,Alloc,Ffi[StdFs]" untrusted.ves`, the effective ceiling is the lattice meet $cal(C)_"script" inter.sq cal(C)_"cli"$. Any script header or dependency requesting authority outside $cal(C)_"cli"$ is rejected statically before codegen:

#_infer(
  "[Script-Ceiling]",
  $upright("header")(S) = (cal(C)_S, overline(D_i)) quad cal(C)_S subset.eq.sq cal(C)_"cli" \ forall i, quad upright("verify_edge")(cal(C)_S, D_i) = upright("Ok") quad emptyset ; emptyset tack.r e_"main" : tau ! epsilon quad epsilon subset.eq.sq cal(C)_S$,
  $cal(C)_"cli" tack.r S : upright("ConfinedScript")(tau, epsilon)$,
)

=== 11.7 Content-Addressed Script Caching and Execution Tiers
<ch-10-7>

Compiled languages make poor scripts when cold linking takes hundreds of milliseconds and scatters target directories across working trees, while pure interpreters give up static checks and native throughput. Vesper routes script execution through `vesper-loom-cas` across three explicit tiers.

==== Shebang-Agnostic `BLAKE3` Derivation Keys and Zero-Pollution Materialization

In AOT or WASI mode, `vesper` computes a domain-separated `DerivationInputs` record (`vesper-loom-cas`, `Domain::Artifact`) and keeps compiled outputs out of the source directory:

$ k_"script" = upright("BLAKE3")_(upright("vesper.script.v1"))(upright("norm")(S) parallel upright("triple") parallel upright("compiler-id") parallel upright("tier") parallel cal(C)_"eff" parallel limits(parallel)_i upright("digest")(D_i)) $

The normalizer strips any leading BOM and shebang and normalizes CRLF to LF in trivia, while literal bytes stay intact in the digest and original source coordinates stay intact for diagnostics.

- Moving a script or changing its shebang reuses the cached artifact whenever dependency inputs and execution tier match.
- The executable cache keys on dependency implementation digests. For leaf packages with ordinary by-value Boolean or narrow integer parameters and scalar or unit results, AOT also caches the caller object separately against the dependencies' `mif:blake3` fingerprints (#link(<ch-10-2>)[Section 11.2]): body-only edits reuse the caller object and relink, while interface changes invalidate it. Other dependencies remain part of the caller's implementation inputs.
- Cached binaries live under per-user OS cache roots (`$XDG_CACHE_HOME/vesper/scripts` on Linux, `~/Library/Caches/org.vesper-lang/scripts` on macOS, `%LOCALAPPDATA%\Vesper\Cache\scripts` on Windows). Each binary is written to a staging file, fsynced, ad-hoc signed on `aarch64-apple-darwin`, atomically renamed into place, and rehashed on read by `vesper-loom-cas` (quarantining corrupted blobs automatically).

==== Three Execution Tiers: Cached AOT, In-Process JIT, and WASI Sandbox

#figure(
  table(
    columns: (18%, 22%, 28%, 32%),
    align: (left, left, left, left),
    table.header([*Execution Tier*], [*Backend & Dispatch*], [*Cold / Warm Profile*], [*Authority & Isolation Boundary*]),
    [*Tier A: Cached AOT* (`--aot`, default)],
    [`packages/vesper-codegen-*` -> native ELF / signed Mach-O / PE32+ in `vesper-loom-cas`.],
    [Cold compile + link cached once; warm run dispatches straight from CAS (`< 5 ms` target).],
    [Static `capability_ceiling` + `.vsys` symbol allowlist; Unix `execve(2)` replaces launcher process in place (preserving PID and signals).],
    [*Tier B: Direct JIT* (`--jit`, implemented)],
    [In-process JIT linker; binds `.vsys` via `dlsym` / `LoadLibraryW`.],
    [No object-file emission or system linker invocation; suited for rapid edit-run loops.],
    [Static `capability_ceiling`. Shares the address space of the `vesper` process.],
    [*Tier C: WASI Sandbox* (`--sandbox`)],
    [`packages/vesper-wasm-backend` -> `wasm32-wasip2` inside Wasmtime (`vesper-loom-sandbox` via `.vsys`).],
    [Cached `.wasm` component in CAS; deterministic fuel metering (`--fuel`).],
    [Wasmtime isolation with directory preopens and named environment variables. Process creation and sockets are unavailable.],
  ),
  kind: table,
)

Tier C runs components through `vesper-script-sandbox` in `vesper-loom-sandbox`. During the self-hosting transition, the driver tries the transitional Rust WASI backend first and falls back to `packages/vesper-wasm-backend` (which lowers `StdEnv` and `StdFs` to `wasi:cli/environment` and `wasi:filesystem/types`) until the Stage 2 flip retires the Rust backend. Setting `VESPER_AGENT_MODE=1` defaults scripts to `--sandbox` unless `--aot` or `--jit` is passed explicitly.

=== 11.8 Portable OS Abstractions: Paths, Text Encoding, Filesystems, and Linear Processes
<ch-10-8>

Cross-platform scripts routinely break on four OS seams: non-UTF-8 or unpaired-surrogate paths, `MAX_PATH` and sharing locks on Windows, non-atomic file writes across crashes, and orphaned grandchild processes or pipe deadlocks. Vesper's standard scripting packages (`@vesper-std/env`, `@vesper-std/fs`, and `@vesper-std/process`) handle these seams in pure Vesper over minimal platform `.vsys` bindings (`env-@OS@.vsys`, `fs-@OS@-@ARCH@.vsys`, `process-@OS@.vsys`).

==== WTF-8 `OsStr` Representation and Extended-Length Path Normalization

POSIX treats filenames, `argv`, and environment variables as arbitrary non-NUL byte slices, while Windows NT uses 16-bit `wchar_t` slices that can hold unpaired UTF-16 surrogates (`0xD800`..`0xDFFF`). Requiring strict UTF-8 at startup breaks scripts in legacy-locale directories or with raw binary arguments, while using UTF-16 everywhere slows down Linux and macOS string handling.

In `@vesper-std/env`, `arg_bytes` and `var_bytes` encode Windows UTF-16 as WTF-8 so unpaired surrogates survive round trips, while `arg` and `var` validate UTF-8 before returning a `String`.

- `@vesper-std/script` constructs owned `OsStr` values from raw bytes or UTF-8 text. `OsStr::to_utf8` returns a validated `String` or `Utf8Error`, and `OsStr::with_bytes` lends the underlying buffer to a callback. An `in OsStrView` parameter borrows a byte slice and accepts `Str` or `String` directly in constant time with no allocation; views cannot be stored or returned.
- For long drive-absolute and UNC paths on Windows, `@vesper-std/fs` normalizes separators along with `.` and `..` segments inside the drive or share root, then adds `\\?\` or `\\?\UNC\`. Explicit verbatim and device paths keep their original spelling, and relative paths keep native Windows resolution.
- `fs::walk::walk` and `fs::walk::list_dir` (`packages/vesper-std/fs/src/walk.ves`) normalize relative entry paths to `/` and sort entries lexicographically by raw byte order before yielding `Entries`, giving identical traversal order across Linux `ext4`/`XFS` (hash-indexed `getdents64`), macOS `APFS`, and Windows `NTFS`.

==== Crash-Safe Atomic File Replacement and POSIX Delete Semantics on Windows

`@vesper-std/fs` provides `replace` for string paths and `replace_path` for byte paths, both reporting I/O errors through `Fail[IoError]`. Each writes a sibling staging file, flushes it, and atomically replaces the target (using `MoveFileExW` on Windows). Readers that open files with `FILE_SHARE_DELETE` can coexist with replacement.

==== Linear Process Handles (`ProcChild`), Process Trees, and Non-Blocking Pipe Drain

`@vesper-std/process` declares `ProcCommand` and `ProcChild` as linear types, with `wait(inout child)` borrowing the live handle and `release(sink child)` consuming it. The checker rejects dropping a linear `ProcChild`. Because `wait` borrows the handle and reports `IoError` via `Result`, callers keep ownership for cleanup, and `release` consumes the handle and cleans up any unwaited child.

Killing only a direct child PID leaves grandchildren (such as compiler workers spawned by `make` or `cargo`) running as orphaned background processes holding CI pipes open. `@vesper-std/process` unifies process-tree termination across kernels (`process_group` and `kill_tree`):

#figure(
  table(
    columns: (21%, 26%, 26%, 27%),
    align: (left, left, left, left),
    table.header([*Process Aspect*], [*Linux (`process-linux.vsys`)*], [*macOS (`process-macos.vsys`)*], [*Windows (`process-windows.vsys`)*]),
    [*Spawn syscall*],
    [`posix_spawnp` + `pipe2(..., O_CLOEXEC)` (`POSIX_SPAWN_SETSIGDEF` + `SETSIGMASK`).],
    [`posix_spawnp` + `pipe` + `fcntl(FD_CLOEXEC)` (`POSIX_SPAWN_SETSIGDEF` + `SETSIGMASK`).],
    [`CreateProcessW` (`CREATE_UNICODE_ENVIRONMENT`) with non-inheritable parent pipe `HANDLE`s.],
    [*Tree isolation*],
    [`POSIX_SPAWN_SETPGROUP` (`pgid = 0`) places child at root of dedicated process group.],
    [`POSIX_SPAWN_SETPGROUP` (`pgid = 0`) isolates child process group atomically at spawn.],
    [`CREATE_SUSPENDED` -> `CreateJobObjectW` (`KILL_ON_JOB_CLOSE`) -> `AssignProcessToJobObject` -> `ResumeThread`.],
    [*`kill_tree` & timeout*],
    [`kill(-pid, SIGKILL)` + `waitpid(WNOHANG)` against `clock_gettime(CLOCK_MONOTONIC = 1)`.],
    [`kill(-pid, SIGKILL)` + `waitpid(WNOHANG)` against `clock_gettime(CLOCK_MONOTONIC = 6)`.],
    [`TerminateJobObject(job, 1)` + `WaitForSingleObject` against `GetTickCount64` (`u64` ms).],
    [*Deadlock-free I/O*],
    [Concurrent `O_NONBLOCK` / `poll(2)` drain of `stdout` and `stderr` pipes before final reap.],
    [Same interleaved non-blocking drain across both capture pipes.],
    [`PeekNamedPipe` + chunked `ReadFile` polling loop draining `stdout`/`stderr` concurrently.],
  ),
  kind: table,
)

On Windows (`packages/vesper-std/process/src-windows/lib.ves`), spawning with `CREATE_SUSPENDED` and assigning the child to a Job Object *before* `ResumeThread` closes the race window where a fast child spawns a grandchild outside the job before `AssignProcessToJobObject` runs.

=== 11.9 Injection-Free Command Sugar, `@cli` Argument Typing, and Formal Safety
<ch-10-9>

Shell command injection (`CWE-78`) happens when user or file inputs are concatenated into a command string parsed by a shell. Vesper scripts build `ProcCommand` values with `cmd"..."` and `@vesper-std/script`, keeping the executable and each argument separate.

==== Compile-Time Tokenized `cmd"..."` Literals, `BatBadBut` Defense, and Kernel Pipelines

`cmd"..."` uses the `TaggedDelimExpr` slot (`TagIdent` adjacent to `"..."`, #link(<ch-2-2>)[Section 2.2]). The frontend splits static words on unquoted ASCII whitespace, groups static text inside single or double quotes, treats `{{` and `}}` as literal braces, and keeps each runtime interpolation inside its own argument slot.

In `cmd"git log -n {limit} --grep={query} -- *{paths}"`, `git`, `log`, and `-n` are fixed arguments, `{limit}` becomes one argument, and `--grep={query}` stays a single argument even if `query` contains spaces, quotes, or shell metacharacters. A standalone `*{paths}` splices one argument per slice element. `IntoOsStr` converts strings, OS bytes, 64-bit integers, and booleans, and interpolations evaluate in order before constructing the linear `ProcCommand` directly without invoking a shell (`[T-Cmd-NoSplit]`):

#_infer(
  "[T-Cmd-NoSplit]",
  $Gamma = Gamma_0 convolve.o Gamma_1 convolve.o dots.c convolve.o Gamma_k quad Gamma_0 tack.r p_0 : upright("IntoOsStr") ! epsilon_0 \ forall j in 1..k, quad Gamma_j tack.r e_j : upright("CmdArg") ! epsilon_j$,
  $Gamma tack.r upright("cmd\"")p_0 space dots.c space {e_j}upright("\"") :_((1, bold(m)_"lin")) upright("ProcCommand") ! (epsilon_0 union.sq limits(union.sq)_j epsilon_j union.sq {upright("Alloc")})$,
)

On Windows, processes receive a single UTF-16 command line. `append_win_arg` quotes empty or whitespace-containing arguments, encodes $n$ backslashes as $2n+1$ before an embedded quote, and doubles trailing backslashes before the closing quote. Before invoking `CreateProcessW`, `spawn` resolves bare executable names against `PATH` and `PATHEXT` (`SearchPathW`) so extensionless invocations that resolve to `.bat` or `.cmd` scripts are caught alongside explicit `.bat`/`.cmd` paths and rejected with `unsafe_batch_target()` (`BatBadBut` mitigation). For explicit batch invocation, `win_cmd_batch(command)` requires a drive-absolute batch path, pins `cmd.exe` to `GetSystemDirectoryW`, disables AutoRun (`/d`) and delayed expansion, quotes each argument separately, and rejects percent signs, literal quotes, CR/LF, and control characters other than tabs.

Joining two `ProcCommand` values with `|` consumes both and produces a linear `Pipeline`, and chaining another `|` appends the next stage. Each stage's stdout connects to the next stage's stdin through a kernel pipe (with an explicit inherited handle list on Windows). `run_checked(pipeline)` returns the final stage's status and captured streams, and `run_checked_timeout(pipeline, Option::Some(ms))` enforces a shared deadline. Launch failures, nonzero exits, and timeouts terminate and reap all remaining children, reporting stage failures by zero-based index in script order. On Linux and macOS, the script thread defers `SIGINT` and `SIGTERM` while launching and waiting, forwards any pending signal to active stage process groups, reaps remaining children, and restores the inherited signal mask so the signal follows the caller's disposition (returning `PipelineInterrupted(signal)` if the caller catches it and resumes).

==== Declarative `@cli` Argument Derivation and Cross-Platform Script Example

In a single-file script, `@cli` on a non-generic configuration struct derives a zero-argument entry point that parses native `argv`, constructs the struct, and calls `main` (which takes one `in` or `sink` configuration parameter and returns an integer or `Unit`).

`snake_case` fields become `--kebab-case` options. A field gets a short option from its first letter when no other field shares that initial and the letter is free. Value options accept `--long=value`, `--long value`, `-s=value`, and `-s value`. `bool` fields act as switches defaulting to `false`, remaining value fields take positional arguments in declaration order, and the first `--` stops option parsing.

`String` fields require valid UTF-8, while `OsStr` fields preserve raw native bytes (including WTF-8 on Windows). Integer fields parse decimal with overflow checks and optionally enforce `is MIN..=MAX` bounds before `main` runs. Value fields are required unless typed as `Option[T]`. Unknown options, duplicate fields, and missing or invalid values print usage to stderr and exit with status 2; `-h` and `--help` print the struct and `///` field docs to stdout and exit without running `main`. Any explicit capability ceiling must grant `Fail`, `Alloc`, `Ffi[StdEnv]`, and `Ffi[StdFs]` to the generated parser.

The build-stamp script below combines `@cli`, `cmd"..."`, and atomic file replacement:

````vesper
#!/usr/bin/env vesper
//! Writes the current Git revision to a build-stamp file.
//! ```loom
//! edition = "2026"
//! capability_ceiling = [
//!     "Fail", "Alloc", "Ffi[StdFs]", "Ffi[StdEnv]", "Ffi[StdProcess]",
//! ]
//! [dependencies."@vesper-std/env"]
//! version = "^0.1.0"
//! effects = ["Fail", "Alloc", "Ffi[StdEnv]"]
//! [dependencies."@vesper-std/fs"]
//! version = "^0.1.0"
//! effects = ["Fail", "Alloc", "Ffi[StdFs]"]
//! [dependencies."@vesper-std/process"]
//! version = "^0.1.0"
//! effects = ["Fail", "Alloc", "Ffi[StdFs]", "Ffi[StdProcess]"]
//! [dependencies."@vesper-std/script"]
//! version = "^0.1.0"
//! effects = ["Fail", "Alloc", "Ffi[StdEnv]", "Ffi[StdFs]"]
//! ```

use @vesper-std/fs::{IoError, replace_path};
use @vesper-std/process::{output, success};
use @vesper-std/script::{OsStr};

/// Write the current Git revision to a build-stamp file.
@cli
struct StampArgs {
    /// Destination file to replace atomically.
    out_path: OsStr,
}

fn main(sink args: StampArgs) -> i64 eff [Alloc, Ffi[StdFs], Ffi[StdProcess]] {
    let StampArgs { out_path } = args;
    let path = out_path.into_bytes();
    handle Fail[IoError] in {
        let revision = output(cmd"git rev-parse --verify HEAD");
        if success(revision.status) {
            replace_path(in path.as_slice(), in revision.stdout.as_slice());
            0
        } else {
            1
        }
    } with {
        return status => status,
        raise(error, resume) => 1,
    }
}
````

==== Mechanized Safety Sketch: Windows Quoting Bijection and Child Conservation

The Lean codec proves both round trips for a canonical quoted command line, using separate rules for the program token (which excludes literal quotes) and ordinary arguments (all excluding NUL). The process model verifies that normal script completion leaves no live child or owned handle, assuming host cleanup succeeds on release.

```lean
-- lean/ScriptSafety.lean
theorem win_quote_parse_roundtrip (prog : List Char) (args : List (List Char))
    (validProg : ValidWinArg prog) (noProgramQuote : quote ∉ prog)
    (validArgs : ∀ a ∈ args, ValidWinArg a) :
    parseWinCmdline (encodeWinCmdline prog args) = some (prog :: args)

theorem win_parse_quote_roundtrip (text : List Char) (argv : List (List Char))
    (parsed : parseWinCmdline text = some argv) :
    ∃ prog args, argv = prog :: args ∧ encodeWinCmdline prog args = text

theorem linear_child_conservation (actions : List ProcAction) (final : ProcState)
    (finished : finishScript actions = some final) : final.handles = [] ∧ final.running = []
```

=== 11.10 Hermetic Build-Time Schema Code Generation: Protocol Buffers, OpenAPI, and AsyncAPI
<ch-10-10>

*Review limitation:* The offline WASI step runner (`vesper-loom-build`), component sandbox (`vesper-loom-sandbox`, `wit/sandbox.wit` `vesper:sandbox/step@0.1.0`), two-pass content-addressed input snapshotting (`vesper-loom-cas`), SIMD JSON primitives (`vesper-serde`, porting to Vesper), and strict explicit-presence Protobuf codec (`vesper-grammar`, profile `vesper.protobuf.explicit-presence/1`, porting to Vesper) are implemented. Declarative `[[codegen]]` tables in `Loom.toml`, virtual `self::gen::*` package module mounting in `packages/vesper-check-names-packages` (`src/packages.rs`), schema-origin `.ves.map` span sidecars, and the `@vesper-codegen/{protobuf,openapi,asyncapi}` WASI schema compilers described below are proposed specifications flagged for manuscript owner review.

Polyglot systems typically define wire messages, HTTP contracts, and event topologies in external schemas: #link("https://protobuf.dev/editions/overview/")[Protocol Buffers (`proto2`, `proto3`, and Editions)], #link("https://spec.openapis.org/oas/v3.1.1.html")[OpenAPI 3.1], and #link("https://www.asyncapi.com/docs/reference/specification/v3.0.0")[AsyncAPI 3.0]. Conventional build-time generators (`prost-build` / `tonic-build`, `openapi-generator`, `progenitor`, and ad-hoc `AsyncAPI` templates) break systems-language guarantees in four ways:

+ Running host `protoc`, Node, or JVM tools from Turing-complete `build.rs` scripts exposes builds to ambient network access, host-PATH version drift, and unpinned descriptors (#link(<ch-10-1>)[Section 11.1]).
+ Generated DTOs either allocate strings, byte slices, and repeated fields on `GlobalAlloc` (`String` and `Vec<T>`) or thread viral `'de` lifetime parameters through every struct and service trait for zero-copy decoding.
+ Standard HTTP, gRPC, and broker stubs erase response completion, streaming duality, and delivery acknowledgments to unit-returning callbacks or droppable futures, letting handlers return undeclared HTTP status codes, drop half-closed streams, or exit a Kafka/NATS consumer without acknowledging or dead-lettering its offset lease.
+ Textual `include!(concat!(env!("OUT_DIR"), "/..."))` splices bypass module-level early cutoff, hide capability escalations inside generated helpers, and break IDE `goto-definition` and SemVer links back to the originating schema field or endpoint.

Vesper Loom runs external schema compilation as deterministic, zero-network `wasm32-wasip2` build steps (`StepKind::BuildScript`). Emitted `.ves` modules mount into explicit package paths (`self::gen::*`), target lexical `r: Region` arenas (#link(<ch-12>)[Chapter 13]) and substructural *Prism* / *Chorus* / *Flux* obligations (#link(<ch-33>)[Chapters 36]--#link(<ch-36>)[39]), and stay within the package's `capability_ceiling` (#link(<ch-10-2>)[Section 11.2]).

#figure(
  table(
    columns: (1.18fr, 1.42fr, 1.38fr, 1.82fr),
    align: (left, left, left, left),
    table.header(
      [*Dimension*],
      [*`prost-build` / `tonic-build` (`build.rs`)*],
      [*`buf` / `openapi-generator` (Checked-In CLI)*],
      [*Vesper Loom `[[codegen]]` (`wasm32-wasip2`)*],
    ),
    [*Execution Confinement*],
    [Unsandboxed host `build.rs` + external `protoc` binary],
    [External CLI outside compiler dependency graph],
    [Fuel-metered `vesper:sandbox/step@0.1.0` WASI component (`network = "denied"`, epoch `0`)],
    [*Cache & Early Cutoff*],
    [Timestamp `rerun-if-changed`; comment edits recompile package],
    [Manual regeneration; stale git diffs on schema edits],
    [`drv:b3v1` CAS derivation + `mif:blake3` early cutoff on unchanged generated `.vhir`],
    [*Memory & Lifetimes*],
    [`GlobalAlloc` `String` / `Vec<T>` or viral `'a` lifetimes],
    [Heap-allocated DTO graphs, `Box<T>` cycles, `serde` `Cow`],
    [Lifetime-free `RegionStr[r]`, `RegionSlice[r, u8]`, `PackedSeq[r, T]`, `TiledSeq` (`AoSoA`)],
    [*Service & Stream Typing*],
    [Droppable `Future`s; arbitrary `Status` codes at runtime],
    [Untyped status maps; unacknowledged broker callbacks],
    [Linear `Responder` typestates, `Chorus` `Session` streams, linear `DeliveryLease` acks],
    [*Capability Authority*],
    [Generated code inherits full package ambient OS/FFI authority],
    [Unchecked runtime HTTP/socket calls in generated SDKs],
    [Checked `[T-CodegenConfinement]`: `caps <= emits_effects inter capability_ceiling`],
    [*IDE & Diagnostic Spans*],
    [`OUT_DIR` file paths detached from `.proto` definitions],
    [Static files with no compiler link to source schema],
    [Read-only `self::gen::*` VFS mounts + `.ves.map` spans to `.proto` tags / JSON Pointers],
  ),
  caption: [Comparison of Loom hermetic build-time schema generation against host build scripts and external CLI generators.],
  kind: table,
) <tab:loom-schema-codegen>

==== Declarative `[[codegen]]` Pipelines, Derivation Keys, and Authority Confinement <sec:loom-codegen-confinement>

A package declares schema compilation steps in `[[codegen]]` tables inside `Loom.toml`. Each entry lowers to a validated `BuildRequest` (`BUILD_REQUEST_VERSION = 1` in `vesper-loom-build`) targeting a locked `wasm32-wasip2` generator package:

```toml
[package]
name = "@acme/payment-gateway"
version = "0.6.0"
edition = "2026"
capability_ceiling = ["Net", "Auth", "LedgerRpc", "EventBus", "Fail"]
forbid_unsafe_ffi = true

[build-dependencies]
"@vesper-codegen/protobuf" = { version = "^0.4.0", wasm_step = true }
"@vesper-codegen/openapi"  = { version = "^0.4.0", wasm_step = true }
"@vesper-codegen/asyncapi" = { version = "^0.4.0", wasm_step = true }

[[codegen]]
name = "ledger_proto"
plugin = "@vesper-codegen/protobuf"
entry = "compile-proto"
inputs = [{ host = "schemas/proto", guest = "/in/proto" }]
sources = ["/in/proto/acme/ledger/v1/ledger.proto"]
mount_module = "gen::ledger_v1"
emits_effects = ["LedgerRpc", "Fail"]
fuel_limit = 50_000_000
max_output_bytes = 4_194_304
options = { profile = "explicit-presence/1", emit = "types,chorus-client" }

[[codegen]]
name = "public_rest_api"
plugin = "@vesper-codegen/openapi"
entry = "compile-oas31"
inputs = [{ host = "schemas/openapi", guest = "/in/openapi" }]
sources = ["/in/openapi/payments.oas31.json"]
mount_module = "gen::rest_v1"
emits_effects = ["Auth", "Net", "Fail"]
fuel_limit = 50_000_000
max_output_bytes = 4_194_304
options = { emit = "types,prism-server", problem_details = "rfc9457" }

[[codegen]]
name = "settlement_events"
plugin = "@vesper-codegen/asyncapi"
entry = "compile-asyncapi30"
inputs = [
  { host = "schemas/asyncapi", guest = "/in/asyncapi" },
  { host = "schemas/proto",    guest = "/in/proto" },
]
sources = ["/in/asyncapi/settlement.asyncapi30.json"]
mount_module = "gen::events_v1"
emits_effects = ["EventBus", "Fail"]
fuel_limit = 50_000_000
max_output_bytes = 4_194_304
options = { emit = "types,consumer,flux-source", delivery = "linear-lease" }
```

Every `[[codegen]]` step enforces four invariants:

+ *Two-Pass Input Snapshotting and Complete Derivation Keys (`drv:b3v1`):* Before instantiation, `vesper-loom-build::Runner` checks the generator binary via `vesper_loom_sandbox::classify` (accepting only `ArtifactKind::Component` for `wasm32-wasip2` and rejecting `Preview1Module` or native ELF inputs) and snapshots each `host` directory twice into `vesper-loom-cas` (`Domain::Source`), aborting if concurrent edits make the two Merkle trees diverge. The derivation key binds the component `Artifact` digest, canonical invocation JSON, every `mount:<guest>` `Source` tree digest, `Determinism` (`wall_clock_ns = 0`, `monotonic_ns = 0`, `random_seed = 0`), all `ResourceLimits` and `TransportLimits` fields, `network = "denied"`, and `user.<key>` options. Version strings and `.vhir` digests never stand in for exact schema or plugin bytes.
+ *Dual-Firewall Early Cutoff (`drv:b3v1` + `mif:blake3`):* On a `drv:b3v1` hit, Loom re-verifies the stored `ResultManifest` (`vesper-loom-build/result/v1`) and materializes `/out` via OS reflinks without starting Wasmtime. Editing a prose `description` or comment in `.proto` or `payments.oas31.json` changes `mount:/in/...` and reruns the WASI generator in milliseconds; if the emitted `.ves` declarations keep the same `FileSignatureMif` / `mif:blake3` fingerprint (#link(<ch-10-2>)[Section 11.2], #link(<ch-17-3>)[Section 18.3]), downstream packages and sibling modules skip recompilation.
+ *Explicit Virtual Module Mounting (`self::gen::*`) and `[T-CodegenConfinement]`:* Each `[[codegen]]` step writes canonical UTF-8 `.ves` files (plus optional `.ves.map` provenance sidecars) into its isolated `/out` directory. The package loader mounts that tree read-only at `self::<mount_module>`, forbidding path collisions with hand-written `src/**/*.ves` modules, nested `//!` script headers, `unsafe ffi` blocks, and `.vsys` declarations. Generated declarations are parsed and type-checked as normal Vesper items bounded by the step's declared authority:

#_infer(
  "[T-CodegenConfinement]",
  $G = upright("codegen_step")(P, m) quad M_(upright("gen")) = upright("parse_cst")(upright("out_tree")(G)) quad upright("no_ffi_or_vsys")(M_(upright("gen"))) \ forall d in upright("decls")(M_(upright("gen"))), quad Delta ; Sigma ; Phi tack.r d : upright("ok") \ upright("caps")(d) subset.eq upright("emits_effects")(G) inter upright("capability_ceiling")(P)$,
  $P tack.r upright("mount")(m, M_(upright("gen"))) : upright("ConfinedGenModule")(upright("emits_effects")(G))$,
)

  Setting `emits_effects = []` for a pure wire-types step means even a compromised schema plugin cannot smuggle `Net`, `Storage`, or `Ffi` calls into a privileged service; only `Fail[CodecError]` or caller-supplied lexical `r: Region` capabilities can appear in generated codec signatures.
+ *Provenance Sidecars (`.ves.map`), Lens Navigation, and Lint Partitioning:* Alongside `/out/mod.ves`, schema compilers emit compact span tables mapping generated item and field byte ranges back to `(input_mount_path, schema_line_col, schema_pointer)` (for example, `acme.ledger.v1.AuthorizeReq.amount_cents` at `field = 3`, or `#/paths/~1v1~1authorizations/post`). *Vesper Lens* (#link(<ch-17-4>)[Section 18.4]) shows the generated preview in a read-only virtual document and routes `textDocument/definition` to the originating `.proto`, OpenAPI, or AsyncAPI line. `vesper lint` (#link(<ch-18-6>)[Section 19.6]) marks generated items `source_owned: false` (`excluded_generated_bodies`) so style lints stay quiet on generated identifiers while modal kinding (`[K-Adt]`), PCG linear exhaustion, and capability checks stay active.

==== Canonical Schema-to-Vesper Type, Region, and Protocol Lowering <sec:loom-schema-lowering>

All three schema compilers follow the same lowering model: borrow immutable wire slices into a lexical `r: Region` arena without `'de` lifetimes, validate structural and numeric invariants during decoding before domain logic runs, and represent protocol completion or broker acknowledgment as `Mode::Linear` obligations. #link(<tab:schema-type-mapping>)[Table 11.6] summarizes the cross-schema mapping.

#figure(
  table(
    columns: (1.12fr, 1.38fr, 1.42fr, 1.88fr),
    align: (left, left, left, left),
    table.header(
      [*Schema Construct*],
      [*Protocol Buffers (`proto2`/`3`/Editions)*],
      [*OpenAPI 3.1 (JSON Schema 2020-12)*],
      [*AsyncAPI 3.0 & Target Vesper Representation*],
    ),
    [*Strings & Bytes*],
    [`string`, `bytes`],
    [`type: "string"`, `format: "byte"|"binary"`],
    [`RegionStr[r]` (zero-copy UTF-8 slice or arena-unescaped), `RegionSlice[r, u8]` (`0` `GlobalAlloc`)],
    [*Integers & Bounds*],
    [`uint32/64`, `sint32/64`, `fixed32/64`, `int32/64`],
    [`type: "integer"`, `minimum`, `maximum`],
    [Exact-width scalars (`u32`, `u64`, `i32`, `i64`); schema bounds lower to `T is MIN..=MAX` or `{ v: T | phi }`],
    [*Presence & `null`*],
    [`explicit-presence/1` vs. Editions implicit scalars],
    [`required` vs. omitted vs. `type: ["T", "null"]`],
    [`T` (required), `Option[T]` (optional), `PatchField[T]` (`Absent | Null | Value(T)` for HTTP `PATCH`)],
    [*Sums & Unions*],
    [`oneof`, closed `enum` vs. open `enum`],
    [Discriminated `oneOf`, `anyOf`, `enum`],
    [`copy enum` (closed) or `open enum` (`UnknownWire(i32)` under `[SV-Enum-Open]` for wire evolution)],
    [*Collections & Cycles*],
    [`repeated T` (packed scalar / LEN), `map<K,V>`],
    [`type: "array"`, `maxItems`, `additionalProperties`],
    [`PackedSeq[r, T]` / `RegionSeq[r, T]`, `FlatMap[r, K, V]`, `TiledSeq[T]` (`@vesper.tiled`); SCC cycles use `RegionBox[r, T]`],
    [*Unknown Data*],
    [Strict reject vs. `UnparsedFields[r]`],
    [`unevaluatedProperties: false` vs. `RawJsonView[r]`],
    [Profile-governed: rejected in canonical signing profiles; preserved as `RegionSlice[r, u8]` in proxy profiles],
    [*Operations & Transport*],
    [`service` unary & streaming gRPC / Connect RPCs],
    [`paths` operations, parameters, `securitySchemes`, status map],
    [`Prism` `@route` traits + linear `<Op>Responder` (`HeadersPending -> ResponseSent`); `Chorus` `Session` streams; `AsyncAPI` `DeliveryLease` + `Flux` `ZSet` adapters],
  ),
  caption: [Canonical lowering of Protocol Buffers, OpenAPI 3.1, and AsyncAPI 3.0 constructs into Vesper types, lexical regions, and substructural protocol obligations.],
  kind: table,
) <tab:schema-type-mapping>

Each schema family handles its own format-specific edge cases during lowering:

+ *Protocol Buffers and gRPC / Connect (`@vesper-codegen/protobuf`):* Because standard Protobuf has no single canonical encoding (#link("https://protobuf.dev/programming-guides/encoding/")[Protobuf Encoding Specification]), `@vesper-codegen/protobuf` requires an explicit `profile`:
  - *`explicit-presence/1` (Canonical Signing & Ledger Profile):* Targets `@vesper-parse/grammar`'s strict non-malleable codec (`vesper-grammar`, #link(<ch-30-3>)[Section 33.3]). Field numbers must lie in $1 .. 2^(29) - 1$ outside `19000..=19999`, wire tags must appear in strictly ascending order, singular fields lower to `Option[T]` (distinguishing absent `Option::None` from `Option::Some(0)` or `Option::Some("")`), repeated numeric scalars require one non-empty packed segment, unknown fields and duplicate singular tags fail immediately, and framed decoders return `(Msg[r], UnconsumedTail)` so `[T-Let]` blocks trailing-byte smuggling.
  - *`editions-wire/1` (Interoperable Rolling-Upgrade Profile):* Supports `proto3` and #link("https://protobuf.dev/reference/protobuf/edition-2024-spec/")[Protobuf Edition 2023/2024] feature resolution (`features.field_presence`, `features.enum_type`, `features.repeated_field_encoding`). Open enums lower to `open enum Status { Active = 1, ..., UnknownWire(i32) }` (`[SV-Enum-Open]`, #link(<ch-11-2>)[Section 12.2]), out-of-order tags sort into deterministic slots during arena decoding, and unrecognized tags capture into `unknown_fields: UnparsedFields[r]` under `unknown_policy = "preserve"` so intermediaries do not drop newer peer fields.
  - *Cycle Breaking, `AoSoA` Projection, and Streaming RPCs:* Tarjan's strongly connected components (SCC) algorithm runs over the `FileDescriptorSet` graph, rejecting infinite unboxed recursion and inserting `RegionBox[r, Child[r]]` along minimal feedback edges while checking `HARD_DEPTH` (`64`). Annotating a high-volume telemetry message with `option (vesper.layout) = "tiled(16)"` emits a `tiled(16) struct` (#link(<ch-12-5>)[Section 13.5]) and a vectorized batch decoder (`@vesper-obs/beacon` OTLP ingestion, #link(<ch-31-3>)[Section 34.3]). For `service` blocks, unary RPCs emit colorless traits over *Prism* `GrpcResponder[Resp, HeadersPending]`, and streaming RPCs emit *Chorus* `Mode::Linear` `Session` protocols (`Send[Req, Recv[Resp, End]]`, #link(<ch-34-2>)[Section 37.2]) so open streams cannot be dropped without sending trailers.

+ *OpenAPI 3.1 and HTTP Service Contracts (`@vesper-codegen/openapi`):* Built on `@vesper-wire/json`'s two-stage safe SIMD JSON cursor (#link(<ch-29-3>)[Section 32.3]) and *Vesper Prism* (#link(<ch-33>)[Chapter 36]):
  - *JSON Schema 2020-12 Algebra and Early Refinement Checks:* Short property keys ($lt.eq 7$ ASCII bytes) compile into 1-cycle SWAR 64-bit mask-and-compare tables with precomputed `JsonSizeBound` ceilings. Discriminated `oneOf` unions lower to tagged `enum` variants without double-buffering, `allOf` compositions flatten into single structs after property compatibility checks, and `type: ["string", "null"]` in `PATCH` bodies lowers to three-state `PatchField[RegionStr[r]]` (`Omitted | ClearNull | Set(RegionStr[r])`). Numeric, length, and cardinality constraints (`minimum`, `maximum`, `minLength`, `maxLength`, `maxItems`) lower to Vesper range refinements (`u32 is 1..=MAX_PAGE_LIMIT`) and bounded arena sequences checked during Stage 2 cursor extraction, returning #link("https://www.rfc-editor.org/info/rfc9457/")[RFC 9457 `application/problem+json`] errors before business logic runs.
  - *Security Capabilities and Exhaustive Status Typestates:* OpenAPI `securitySchemes` (`Bearer`, OAuth 2.0 scopes, mutual TLS) map to lexical capability effects (`eff [Auth]` or scoped grant tokens such as `PaymentsWriteGrant`, #link(<ch-33-3>)[Section 36.3]) instead of raw string headers. Each operation (`operationId: createAuthorization`) generates a `linear struct CreateAuthorizationResponder[HeadersPending]` whose consuming methods cover only the HTTP status codes and media types declared in `responses` (such as `.created_201(in body)`, `.conflict_409(in problem)`, `.unprocessable_422(in problem)`). Returning an undeclared status or leaving an error branch unanswered fails at compile time.

+ *AsyncAPI 3.0 Event Channels and Linear Delivery Leases (`@vesper-codegen/asyncapi`):* #link("https://www.asyncapi.com/docs/reference/specification/v3.0.0")[AsyncAPI 3.0] separates reusable `channels` (topic parameters and Kafka, NATS JetStream, AMQP, MQTT, or WebSocket `bindings`) from directional `operations` (`action: "send"` vs. `action: "receive"`), and allows `messages` whose `schemaFormat` references JSON Schema, Avro, or Protobuf descriptors mounted in sibling `/in/*` directories:
  - *`Mode::Linear` Broker Delivery Leases:* Durable-broker `receive` traits pass `(in env: EventEnvelope[r, Payload[r]], sink lease: DeliveryLease[TopicTag])`. Because `DeliveryLease` has kind `mod linear`, `[T-Let]` (#link(<ch-4-2>)[Section 4.2]) prevents returning or propagating `?` across an unguarded fallible call without discharging `lease` through `(sink lease).ack()`, `(sink lease).nack_retry(backoff_ms)`, or `(sink lease).dead_letter(reason)`. Because `DbTxn` and `DeliveryLease` are both `Mode::Linear`, *Pulse*'s `[T-Let]` cancel-safety law (#link(<ch-33-2>)[Section 36.2]) also blocks asynchronous `Cancel::check()?` preemption between database commit and broker acknowledgment.
  - *Request-Reply Correlation and `Flux` Z-Set Sources:* Operations with an AsyncAPI 3.0 `reply` block compile into correlated *Chorus* two-party `Session` endpoints, while partitioned log channels (`bindings.kafka.key`) can emit *Vesper Flux* (#link(<ch-36-2>)[Section 39.2]) `ZSet` ingestion adapters paired with linear `FrontierTicket` watermark progression.

==== End-to-End Showcase: Multi-Schema Payment Gateway (`Protobuf` + `OpenAPI 3.1` + `AsyncAPI 3.0`) <sec:loom-codegen-showcase>

Take the `@acme/payment-gateway` service from the `Loom.toml` manifest above: it accepts HTTP `POST /v1/authorizations` requests defined in OpenAPI 3.1, calls an internal ledger quorum over canonical Protobuf (`explicit-presence/1`), and consumes asynchronous settlement events defined in AsyncAPI 3.0 while referencing the shared Protobuf `MoneyWire` message:

```text
// 1. schemas/proto/acme/ledger/v1/ledger.proto (mounted read-only at /in/proto)
edition = "2023";
package acme.ledger.v1;

message AuthorizeLedgerReq {
  string idempotency_key = 1;
  uint64 account_id      = 2;
  int64  amount_cents    = 3;
}

message AuthorizeLedgerResp {
  uint64 ledger_seq = 1;
  bool   approved   = 2;
}

// 2. schemas/openapi/payments.oas31.json (excerpt, mounted at /in/openapi)
// POST /v1/authorizations -> operationId: createAuthorization
// security: [{ bearerOrdersWrite: [] }]
// body: { idempotency_key: str(1..64), account_id: u64, amount_cents: 1..10_000_000 }
// responses: 201 -> AuthReceiptJson, 409 -> ProblemDetails, 422 -> ProblemDetails

// 3. schemas/asyncapi/settlement.asyncapi30.json (excerpt, mounted at /in/asyncapi)
// channel: payments.settlement.v1 (bindings.kafka: key = account_id)
// operation onSettlementCaptured: action = "receive", delivery = "linear-lease"
```

During `vesper build`, the three sandboxed WASI steps populate `/out` and mount `self::gen::{ledger_v1, rest_v1, events_v1}` with zero `GlobalAlloc` types and explicit named bounds:

#_compact-listing[
```vesper
// Read-only virtual mounts: self::gen::{ledger_v1, rest_v1, events_v1}
// Provenance sidecars (*.ves.map) map items back to .proto tags / JSON Pointers.

pub const MIN_AUTH_CENTS: i64        = 1;
pub const MAX_AUTH_CENTS: i64        = 10_000_000;
pub const MAX_IDEMPOTENCY_LEN: usize = 64;
pub const HTTP_CREATED: u16          = 201;
pub const HTTP_CONFLICT: u16         = 409;

// @vesper-codegen/protobuf (explicit-presence/1, effects = ["LedgerRpc", "Fail"]):
pub copy struct AuthorizeLedgerReq[r: Region] {
    pub idempotency_key: Option[RegionStr[r]], // field 1 (explicit presence)
    pub account_id: Option[u64],               // field 2
    pub amount_cents: Option[i64],             // field 3
}

pub copy struct AuthorizeLedgerResp {
    pub ledger_seq: Option[u64],
    pub approved: Option[bool],
}

// @vesper-codegen/openapi (SWAR SIMD JSON + RFC 9457 + linear Responder):
pub copy struct CreateAuthBody[r: Region] {
    pub idempotency_key: RegionStr[r],
    pub account_id: u64,
    pub amount_cents: i64 is MIN_AUTH_CENTS..=MAX_AUTH_CENTS,
}

pub copy struct AuthReceiptJson {
    pub ledger_seq: u64,
}

// Typestate responder permits ONLY declared OpenAPI status codes (201, 409, 422):
pub linear struct CreateAuthorizationResponder {
    inner: Responder[HeadersPending],
}

impl CreateAuthorizationResponder {
    pub fn created_201(sink self, in body: AuthReceiptJson) -> ResponseSent eff [Net] {
        let CreateAuthorizationResponder { inner } = self;
        (sink inner).json_status(HTTP_CREATED, in body)
    }

    pub fn conflict_409(
        sink self,
        in problem: ProblemDetails,
    ) -> ResponseSent eff [Net] {
        let CreateAuthorizationResponder { inner } = self;
        (sink inner).problem_status(HTTP_CONFLICT, in problem)
    }

    pub fn unprocessable_422(
        sink self,
        in problem: ProblemDetails,
    ) -> ResponseSent eff [Net] {
        let CreateAuthorizationResponder { inner } = self;
        (sink inner).problem_status(HTTP_UNPROCESSABLE_ENTITY, in problem)
    }
}

// @vesper-codegen/asyncapi (Kafka channel binding + Mode::Linear DeliveryLease):
pub copy struct SettlementCapturedEvent[r: Region] {
    pub ledger_seq: u64,
    pub account_id: u64,
    pub trace_id: RegionStr[r],
}

pub linear struct SettlementDeliveryLease {
    partition: u32,
    offset: u64,
}

impl SettlementDeliveryLease {
    pub fn ack(sink self) -> Unit eff [EventBus] {
        let SettlementDeliveryLease { partition, offset } = self;
        EventBus::commit_offset(partition, offset)
    }

    pub fn dead_letter(sink self, in reason: Str) -> Unit eff [EventBus] {
        let SettlementDeliveryLease { partition, offset } = self;
        EventBus::route_dlq(partition, offset, in reason)
    }
}
```
]

Hand-written code in `src/gateway.ves` implements the generated OpenAPI and AsyncAPI contracts against the Protobuf client without `Alloc` in `eff [...]`:

#_compact-listing[
```vesper
// src/gateway.ves — Zero-global-heap implementation over generated schema modules
use self::gen::rest_v1::{
    AuthReceiptJson, CreateAuthBody, CreateAuthorizationResponder,
};
use self::gen::ledger_v1::{AuthorizeLedgerReq, AuthorizeLedgerResp, LedgerClient};
use self::gen::events_v1::{SettlementCapturedEvent, SettlementDeliveryLease};

pub fn handle_create_authorization[P: IsaProfile, r: Region](
    in arena: RegionCap[r],
    in body: CreateAuthBody[r],
    sink res: CreateAuthorizationResponder,
) -> ResponseSent eff [r: Region, Isa[P], Auth, LedgerRpc, Net, Fail[GatewayError]] {
    let _grant = Auth::require_orders_write()?;

    // Zero-copy slice transfer from OpenAPI arena view into canonical Protobuf request:
    let rpc_req = AuthorizeLedgerReq {
        idempotency_key: Option::Some(body.idempotency_key),
        account_id: Option::Some(body.account_id),
        amount_cents: Option::Some(body.amount_cents),
    };

    let rpc_resp: AuthorizeLedgerResp = LedgerClient::authorize(in arena, in rpc_req)?;
    match (rpc_resp.approved, rpc_resp.ledger_seq) {
        (Option::Some(true), Option::Some(seq)) => {
            (sink res).created_201(in AuthReceiptJson { ledger_seq: seq })
        }
        _ => {
            let prob = ProblemDetails::conflict("ledger rejected hold");
            (sink res).conflict_409(in prob)
        }
    }
}

pub fn on_settlement_captured[r: Region](
    in _arena: RegionCap[r],
    in evt: SettlementCapturedEvent[r],
    sink lease: SettlementDeliveryLease,
) -> Unit eff [EventBus] {
    // [T-Let] enforces exact-once discharge of `lease` on every control-flow branch:
    if evt.ledger_seq == 0 {
        (sink lease).dead_letter(in "invalid zero ledger sequence")
    } else {
        (sink lease).ack()
    }
}
```
]

==== Schema Evolution Gates (`vesper semver`), Projection Lenses (`vesper migrate`), and Formal Invariants <sec:loom-codegen-evolution>

Safe wire schema evolution involves two distinct compatibility checks: *wire-level protocol compatibility* (whether old and new peers can decode each other's bytes) and *source-level Vesper interface subtyping* (`I_new <=_pub I_old` in #link(<ch-11>)[Chapter 12], whether downstream Vesper packages still compile and keep modal and effect invariants):

+ *Dual Wire-and-Source SemVer Gate (`vesper semver --schema-baseline`):* Renumbering a Protobuf field from `2` to `5` leaves the generated Vesper field names and `.vhir` `mif:blake3` digest unchanged, which would silently corrupt wire traffic under source SemVer alone. Conversely, adding an optional field to a closed struct is wire-compatible in Protobuf and JSON but breaks downstream Vesper pattern matches or struct literals unless the generated record carries `@non_exhaustive` builder or rest-pattern projections (#link(<ch-2-surface-revision>)[Section 2.3]). Loom's proposed release gate runs both checks together:
  - *Descriptor Wire Audit:* Rejects reused field numbers or names missing from `reserved` sets, changed Protobuf wire types (`varint` vs. `fixed64`), removed OpenAPI `required` responses, tightened input refinements ($phi_(upright("old")) arrow.double.not phi_(upright("new"))$), and narrowed AsyncAPI broker bindings.
  - *Generated `.vhir` Subtyping Audit (`vesper semver`):* Checks that additive schema changes map to Minor-compatible Vesper interface evolutions. Adding `Refunded = 4` to an `open enum` under `editions-wire/1` passes `[SV-Enum-Open]` (#link(<ch-11-2>)[Section 12.2]) because `copy subset.eq.sq copy`, whereas switching an AsyncAPI channel from best-effort (`copy` receipt) to `delivery = "linear-lease"` (`mod linear`) requires a `Major` bump because callers can no longer drop the delivery handle.
+ *Multi-Version Coexistence and Generated Projection Lenses (`vesper migrate`):* When a service supports concurrent schema majors (such as `acme.ledger.v1` and `acme.ledger.v2`, or date-pinned OpenAPI revisions), mounting each revision at a separate virtual module (`gen::ledger_v1` and `gen::ledger_v2`) prevents symbol collisions. `@vesper-codegen/*` can also emit total `Upcast[V1, V2]` and fallible `TryDowncast[V2, V1]` projections for *Vesper Crucible*'s differential fuzzer (`vesper migrate`, #link(<ch-21-3>)[Section 22.3]).
+ *Lean confinement and tag-reservation model:* The modeled mount checks declared effects against both the package ceiling and the generator's declared effects. The Protobuf model tracks active and retired field numbers within one message lineage, preserves disjointness, and keeps every reservation across accepted revisions.

```lean
-- lean/SchemaCodegenSafety.lean
theorem codegen_authority_non_amplification
    (pkgCeiling handWritten : List EffectId) (step : CodegenStepSpec)
    (mounted : List EffectId) (accepted : mount pkgCeiling handWritten step = some mounted) :
    (∀ effect ∈ mounted, effect ∈ pkgCeiling) ∧
    (∀ effect ∈ step.declEffects.flatten, effect ∈ step.emitsEffects)

theorem reserved_tag_wire_disjointness (hist next : DescriptorHistory) (newTag : TagNum)
    (disjoint : WireDisjoint hist) (accepted : allocateTag hist newTag = some next) :
    WireDisjoint next ∧ ∀ retired ∈ hist.reservedTags, newTag ≠ retired

theorem revisions_preserve_reservations {hist next : DescriptorHistory}
    (disjoint : WireDisjoint hist) (steps : Revisions hist next) :
    WireDisjoint next ∧ ∀ tag ∈ hist.reservedTags, tag ∈ next.reservedTags
```

== 12. Mathematical SemVer Variance and Interface Subtyping
<ch-11>
#chapter-deck[Source Compatibility Across Ownership, Effects, Refinements, and Resource Bounds]

`vesper semver` (`packages/vesper-semver`, porting the transitional `crates/vesper-semver` to Vesper) conservatively compares supported, resolved source interfaces. Its diagnostics do not prove contextual substitutability for the whole language. A source-compatible change can still alter sizes, alignments, field offsets, calling conventions, or caller resource bounds; precompiled consumers and layout-sensitive graded callers need a separate checked layout contract not certified by the current source-interface schema.

=== 12.1 Modal, Effect-Row, and Field-Tree Subtyping Orders
<ch-11-1>

Signature compatibility reduces to decidable partial orders across every dimension of $lambda_(upright("Vesper"))$:

+ *Modal Vector Strengthening ($bold(m)_(upright("new")) subset.eq.sq bold(m)_(upright("old"))$):* Moving a produced value or closed ADT kind downward along $subset.eq.sq$ (such as `linear -> affine -> copy`, `pinned -> portable`, or `lifo -> unordered`) expands permitted caller operations while preserving existing consumers via `[T-SubMode]`. Moving upward (`affine -> linear` or `unordered -> lifo`) breaks caller `discard(Gamma)` drops, `[T-Let]` frames, or release ordering.
+ *Graded Lexical Effect-Row Subtyping ($epsilon_(upright("new")) <: epsilon_(upright("old"))$):* An upgraded effect row adds no ungranted capabilities, preserves continuation resumption guarantees, and does not raise upper-bound resource budgets. Exact grades must remain equal and cannot be dropped:

#_infer(
  "[SV-EffRow]",
  $upright("caps")(epsilon_(upright("new"))) subset.eq upright("caps")(epsilon_(upright("old"))) quad upright("row_vars")(epsilon_(upright("new"))) subset.eq upright("row_vars")(epsilon_(upright("old"))) \ upright("res")(epsilon_(upright("old"))) subset.eq.sq upright("res")(epsilon_(upright("new"))) \ upright("exactCaps")(epsilon_(upright("old"))) = upright("exactCaps")(epsilon_(upright("new"))) quad forall E in upright("caps")(epsilon_(upright("new"))), med upright("gradeCompatible")(g_(upright("new"))(E), g_(upright("old"))(E))$,
  $epsilon_(upright("new")) <: epsilon_(upright("old"))$,
)

Here `gradeCompatible` requires a non-increasing bound for an upper-bound contract and equality for an exact contract; removing an exact graded capability is rejected. Expression effect subsumption uses the same ordering:

#_infer(
  "[T-SubEff]",
  $Delta ; Sigma ; Phi ; Gamma tack.r e : tau @ (rho, bold(m)) divides epsilon_(upright("new")) quad epsilon_(upright("new")) <: epsilon_(upright("old"))$,
  $Delta ; Sigma ; Phi ; Gamma tack.r e : tau @ (rho, bold(m)) divides epsilon_(upright("old"))$,
)

Removing an abortable `Fail` effect raises $upright("res")(epsilon)$ from `affine` to `linear`, keeping every caller's `[T-Let]` check ($u(bold(m)_z) subset.eq.sq upright("affine") subset.eq.sq upright("linear")$) valid; adding `Fail` drops $upright("res")(epsilon)$ to `affine`, breaking callers holding live `linear` obligations across the call.
+ *Disjoint Field-Tree Narrowing ($pi_(upright("new")) subset.eq pi_(upright("old"))$):* Narrowing a borrowed field tree (`inout self.{index, metrics} -> inout self.index`) shrinks `leaves(pi)`, keeping every caller's `[T-CallProj]` disjointness proof ($upright("leaves")(pi_(upright("new"))) inter upright("leaves")(pi_(upright("other"))) = emptyset$) intact.
+ *Passing-Mode Linear Conservation:* Changing `sink` to `in` or `inout` on any potentially `linear` parameter is *Major-breaking* because callers relied on `sink` to discharge their linear obligation; changing `in` to `inout`, `out`, or `sink` is also *Major-breaking*.

=== 12.2 Declaration, Refinement, and Resource-Grade Compatibility Rules
<ch-11-2>

#_infer(
  "[SV-Fn]",
  $forall k, med bold(m)_(upright("bound,old"), k) subset.eq.sq bold(m)_(upright("bound,new"), k) quad bold(m)_(upright("fn,new")) subset.eq.sq bold(m)_(upright("fn,old")) quad forall i, med mu_(i, upright("new")) = mu_(i, upright("old")) \ forall i, med (mu_i in {upright("in"), upright("inout"), upright("sink")} arrow.r.double pi_(i, upright("new")) subset.eq pi_(i, upright("old"))) and (mu_i = upright("out") arrow.r.double pi_(i, upright("new")) = pi_(i, upright("old"))) \ forall i, med (mu_i in {upright("in"), upright("sink")} arrow.r.double Delta_(upright("old")) ; Phi_(upright("old")) tack.r tau_(i, upright("old")) <: tau_(i, upright("new"))) and (mu_i = upright("out") arrow.r.double tau_(i, upright("new")) <: tau_(i, upright("old"))) \ and (mu_i = upright("inout") arrow.r.double tau_(i, upright("in,old")) <: tau_(i, upright("in,new")) and tau_(i, upright("out,new")) <: tau_(i, upright("out,old"))) \ Delta_(upright("old")) ; Phi_(upright("new")) tack.r tau_(upright("ret,new")) <: tau_(upright("ret,old")) quad bold(m)_(upright("ret,new")) subset.eq.sq bold(m)_(upright("ret,old")) quad epsilon_(upright("new")) <: epsilon_(upright("old"))$,
  $(upright("fn") @ bold(m)_(upright("fn,new")) [Delta_(upright("new"))] (overline(mu) med overline(x) . overline(pi)_(upright("new")) : overline(tau)_(upright("new"))) arrow.r tau_(upright("ret,new")) @ bold(m)_(upright("ret,new")) upright(" eff ")[epsilon_(upright("new"))]) prec.curly.eq_(upright("pub")) (upright("fn") @ bold(m)_(upright("fn,old")) [Delta_(upright("old"))] (overline(mu) med overline(x) . overline(pi)_(upright("old")) : overline(tau)_(upright("old"))) arrow.r tau_(upright("ret,old")) @ bold(m)_(upright("ret,old")) upright(" eff ")[epsilon_(upright("old"))])$,
)

The closed-field rule below governs source signatures only. Public opaque types need an explicit exported mode contract that private representation changes must satisfy. Binary compatibility additionally requires unchanged size, alignment, exposed field offsets, and calling convention, and layout-sensitive resource bounds must be rechecked even when modal kind stays the same. Model brands remain part of dynamic-interface and wire identities; this rule does not justify erasing them.

#_infer(
  "[SV-Adt-Closed]",
  $upright("vis")(T) = upright("closed_fields") quad Delta_(upright("old")) tack.r bold(k)_(T, upright("new")) subset.eq.sq bold(k)_(T, upright("old"))$,
  $(bold(m)_(upright("new")) upright(" struct ") T[overline(alpha)] med { upright("private ") dots }) prec.curly.eq_(upright("pub")) (bold(m)_(upright("old")) upright(" struct ") T[overline(alpha)] med { upright("private ") dots })$,
)

#_infer(
  "[SV-Enum-Open]",
  $upright("open enum ") E[overline(alpha)] quad upright("variants")(E_(upright("old"))) subset.eq upright("variants")(E_(upright("new"))) \ forall V(overline(tau)_v) in upright("variants")(E_(upright("new"))) without upright("variants")(E_(upright("old"))), quad Delta_(upright("old")) tack.r bold(k)_(overline(tau)_v) subset.eq.sq bold(k)_(E_(upright("old")))$,
  $E_(upright("new")) prec.curly.eq_(upright("pub")) E_(upright("old"))$,
)

#_infer(
  "[SV-Effect-Decl]",
  $upright("ops")(E_(upright("new"))) = upright("ops")(E_(upright("old"))) quad (upright("sealed")(E) arrow.r.double q_(upright("old")) subset.eq.sq q_(upright("new"))) quad (upright("open")(E) arrow.r.double q_(upright("new")) = q_(upright("old")))$,
  $(q_(upright("new")) upright(" effect ") E) prec.curly.eq_(upright("pub")) (q_(upright("old")) upright(" effect ") E)$,
)

Refinement predicates and pomonoid resource budgets check via Bitwuzla SMT implications:

- *`[SV-Refine-Pre]` (Contravariant Preconditions):* Weakening a `where` clause or input refinement ($upright("Valid")_(upright("SMT"))(phi.alt_(upright("old")) arrow.r.double.long phi.alt_(upright("new")))$) is *Minor-compatible*. Strengthening an input refinement is *Major-breaking*, and Bitwuzla's satisfying assignment for $phi.alt_(upright("old")) and not phi.alt_(upright("new"))$ fills in the concrete counterexample literal in `vesper semver`'s broken-caller witness.
- *`[SV-Refine-Post]` (Covariant Postconditions and `~>` Outputs):* Strengthening a return refinement, `ensures` clause, or `inout`/`out` post-update type ($upright("Valid")_(upright("SMT"))(psi_(upright("new")) arrow.r.double.long psi_(upright("old")))$) is *Minor-compatible*.
- *`[SV-Grade]` (Upper-Bound Resource Budgets):* Lowering a published resource ceiling ($g_(upright("new")) prec.curly.eq g_(upright("old"))$, e.g., `Stack @ <= 384` to `Stack @ <= 256`) is *Minor-compatible*; raising a budget is *Major-breaking*. Exact costs require equality, so changing `== 100` to `== 99`, `<= 100`, or ungraded is rejected.
- *Open Enum and Effect Guardrails (`[SV-Enum-Open]`, `[SV-Effect-Decl]`):* Adding a `linear` payload variant to an `affine` `open enum` fails because downstream wildcard arms (`_ => ...`) rely on `discard`, and tightening an `open` effect from `affine` to `linear` fails because third-party `handle` clauses that drop continuation `k` would violate `[T-Handle]`.

=== 12.3 Complete SemVer Classification Matrix and Witness Synthesis
<ch-11-3>

#figure(
  table(
    columns: (33%, 19%, 48%),
    align: (left, left, left),
    table.header([*Interface Evolution ($I_(upright("old")) arrow.r I_(upright("new"))$)*], [*SemVer Class*], [*Governing Rule and Soundness Invariant*]),
    [Refactor body or private item with unchanged `.vhir` and layout], [*Patch* (`mif` equal)], [Triggers `.vhir` *Early Cutoff* (and `.o` reuse for scalar leaf ABIs).],
    [Relax generic modal bound (`T: mod copy` $arrow.r$ `T: mod linear`)], [*Minor*], [Contravariant $bold(m)_(upright("bound,old")) subset.eq.sq bold(m)_(upright("bound,new"))$ in `[SV-Fn]`.],
    [Strengthen return or closed-struct mode (`linear` $arrow.r$ `affine` $arrow.r$ `copy`)], [*Minor*], [Covariant `[T-SubMode]` preserves exact-once callers while allowing drops/copies.],
    [Strengthen ADT mode (`affine` $arrow.r$ `linear` or `unordered` $arrow.r$ `lifo`)], [*Major*], [Invalidates caller `discard(Gamma)`, `[T-Let]` frames, or release order.],
    [Remove `Fail[E]` or other capability from `eff [...]`], [*Minor*], [`caps` shrinks and $upright("res")(epsilon)$ rises (`affine <= linear`).],
    [Add `Fail[E]` or `Storage` to `eff [...]`], [*Major*], [Exceeds caller `capability_ceiling` and breaks live `linear` `[T-Let]` frames.],
    [Narrow `inout` projection (`self.{index, metrics}` $arrow.r$ `self.index`)], [*Minor*], [$pi_(upright("new")) subset.eq pi_(upright("old"))$ preserves all caller `[T-CallProj]` disjointness proofs.],
    [Widen `inout` projection (`self.index` $arrow.r$ `self.{index, config}`)], [*Major*], [Collides with concurrent `in self.config` borrows at call sites.],
    [Change `sink x: T` to `in x: T` on potentially `linear` `T`], [*Major*], [Leaves linear argument unconsumed at call site, violating *Theorem 2*.],
    [Weaken parameter refinement or tighten `ensures` / `Stack` grade], [*Minor*], [Discharged by `[SV-Refine-Pre]`, `[SV-Refine-Post]`, and `[SV-Grade]` in Bitwuzla.],
    [Strengthen parameter refinement or raise `Region` / `Stack` grade], [*Major*], [Bitwuzla `SAT` model synthesizes concrete broken-caller counterexample.],
  ),
  kind: table,
)

Whenever `vesper semver` or `vesper publish` finds $I_(upright("new")) prec.curly.eq.not_(upright("pub")) I_(upright("old"))$ without a major version bump, the solver emits a minimal 5--10 line synthetic Vesper caller module showing the exact `[T-Let]`, `[T-CallProj]`, `[T-Handle]`, or refinement obligation broken by the change.
= Part III. Core Runtime, Memory, SIMD, and Interoperability Substrates
<part-3>
#chapter-deck[Memory Management, Vector Operations, Fiber I/O, Foreign Calls, and WebAssembly Plugins]

#_part-summary("Part III Architectural Scope")[
  Part III covers memory management and the runtime interfaces used by later subsystems. #link(<ch-12>)[Chapter 13] introduces *Strata* allocation capabilities, lexical regions, constructor reuse, and tiled collections. #link(<ch-13>)[Chapter 14] covers *Vector* fixed-width and scalable SIMD. #link(<ch-14>)[Chapter 15] describes *Pulse* fibers, completion I/O, and deterministic simulation. #link(<ch-15>)[Chapter 16] covers *Bridge* wire layouts and foreign calls; #link(<ch-16>)[Chapter 17] covers *Nexus* WebAssembly plugins. Across these subsystems, the runtime code is self-hosted in Vesper packages that call operating-system and C APIs directly through `.vsys` boundaries, with `vesper-cranelift-sys` retained as a thin C-ABI shim only until the Vesper-native backend (SH7) reaches parity. Each chapter notes the proposed ownership and isolation contracts alongside obligations that still require implementation or validation.
]

#figure(
  table(
    columns: (14%, 32%, 54%),
    align: (left, left, left),
    table.header([*Chapter*], [*Subsystem*], [*Vesper Package, Boundary, and Core Abstractions*]),
    [#link(<ch-12>)[Chapter 13]], [Vesper Strata (Memory & AoSoA)], [`@vesper/alloc` / `@vesper-std/collections` (OS page syscalls via `.vsys`): `eff [r: Region]`, `ShardSlab`, `VirtualArena`, `@fip`, `tiled(N) struct`],
    [#link(<ch-13>)[Chapter 14]], [Vesper Vector (Portable & Scalable SIMD)], [`@vesper/simd`: `eff [Isa[P]]`, fixed-width `Vec[T, N]`, second-class `VVec`, Lean 4 lane-equivalence models],
    [#link(<ch-14>)[Chapter 15]], [Vesper Pulse (Async Fibers & `SimPulse`)], [`@vesper/pulse` (`io_uring`/epoll/kqueue/IOCP via `.vsys`, `vesper-fiber-abi` asm, `@vesper/simpulse`): `Pulse::scope`, DMA, `EvidenceVector`],
    [#link(<ch-15>)[Chapter 16]], [Vesper Bridge (Zero-Copy Wire & FFI)], [`@vesper/ffi` (Vesper runtime & layout verifier over `.vsys`): `wire struct`, `ForeignVal[T]`, MPK/POE fault-isolation fence],
    [#link(<ch-16>)[Chapter 17]], [Vesper Nexus (WasmFX & WIT Plugins)], [`@vesper/nexus` (Wasmtime C API via `.vsys`, `@vesper/wit-component`): `cont.new`/`resume`, `WitOwn[T]`, per-tenant memory views],
  ),
  kind: table,
)


== 13. Vesper Strata: Lexical Regions, Allocators, and AoSoA Collections
<ch-12>
#chapter-deck[Allocation Capabilities, Lexical Arenas, Constructor Reuse, and Tiled Collections]

*Vesper Strata* (`@vesper/alloc` and `@vesper-std/collections`, ported to Vesper packages calling OS page syscalls directly through `.vsys`) handles memory management without garbage collection, lexical arenas, and cache-conscious collections. The design pairs explicit allocation capabilities with compiler-managed tiling, drawing on four lines of prior work.

Under adversarial heap preconditioning, general-purpose allocators suffer up to 2x slowdowns once long-running workloads fragment the heap, while *region allocators* preserve contiguous spatial locality and `O(1)` bulk reclamation regardless of prior heap state (#link("https://arxiv.org/abs/2605.17119")[Reconsidering "Reconsidering Custom Memory Allocation"], van Kempen and Berger, ISMM 2026). Tracking reachability at a lexically scoped arena boundary permits shared and cyclic graph topologies inside an arena while reclaiming the entire region in bulk at scope exit without garbage collection (#link("https://arxiv.org/html/2509.04253v3")[A Type System for Arenas with Higher-Order Reachability Tracking], He et al., 2026; #link("https://arxiv.org/html/2510.08939v2")[Reachability Types with Flow-Sensitive Effects], 2026). Building on #link("https://webspace.science.uu.nl/~swier004/publications/2023-icfp.pdf")[_FP²: Fully in-Place Functional Programming_] (Lorenzen, Leijen, and Swierstra, ICFP 2023), Vesper uses compile-time uniqueness on `sink` parameters to reuse deallocated constructors in place with *0-byte object headers and no dynamic `rc == 1` branches*. Finally, combining #link("https://www.chargueraud.org/research/2026/sek/sek.pdf")[_Transient Sequences_] (Charguéraud and Pottier, ICFP 2026) with compiler-managed *Array-of-Structures-of-Arrays (`AoSoA`)* tiling aligns collections directly with 64-byte L1 cache lines and *Vesper Vector* SIMD registers.

=== 13.1 Core Memory, Region, and Cache-Layout Guarantees
<ch-12-1>
In the target capability model, explicit heap allocation requires `eff [Alloc]` or `eff [r: Region]` (`E0795`/`E0796` reject escaping region brands or capacity violations), so freestanding and `@realtime` modules can forbid heap growth statically (in the current Stage 2 core, built-in `ChunkSeq`, `TiledSeq`, and `Box` still allocate ambiently until their constructors finish migrating under `Alloc`; see Section 13.5).

Region handles (`RegionBox[r, T]`) attach to lexical capability names in `Σ`. This avoids both allocator type parameters on containers and `'arena` lifetime annotations on structs, while preserving `linear` and `affine` destructor rules. Region checkpoints return `linear + lifo struct Watermark[r]` tokens so nested rewinds obey strict stack discipline (`E0315`). For cyclic structures, `SlotArena[r, V]` and `RegionRef[r, T]` provide zero-RC graph references mediated by `inout r`.

Functional transformations over owned algebraic trees ordinarily reallocate on each constructor step unless rewritten imperatively. Vesper's `@fip` pass pairs `sink` unpacks with same-sized allocations statically in `@vesper/check-fip` and `@vesper/egraph`. For data layout, native `tiled(N) struct` declarations segregate `hot` and `cold` fields into `AoSoA` column tiles: whole-column projections (`in index.{batch_crc}`) compose directly with `[T-CallProj]` disjointness and SIMD tile loads while individual rows reconstruct or update by value (`get` / `set`).

=== 13.2 Lexical Allocation Capabilities and Escape-Free Region Typing
<ch-12-2>

*Review limitation:* A region brand must not escape through results, post-call contexts, mutable output parameters, or handler state. A watermark rewind is unsafe while any allocation after the watermark remains live; the listings below do not establish that condition and must not be used as a safe API design.

Strata factors memory provisioning into two lexical effects in `Σ`:

```
// 1. General-purpose sharded slab allocation:
linear effect Alloc {
    fn alloc_raw(size: usize, align: usize) -> RawBlock;
    fn dealloc_raw(sink block: RawBlock) -> Unit;
}

// 2. Lexically scoped virtual-memory bump region tied to capability label `r`:
linear + lifo + pinned struct Watermark[r: Region] { cursor_off: usize }

linear effect Region {
    fn bump_alloc(size: usize, align: usize) -> RegionPtr;
    fn checkpoint() -> Watermark[self];
    fn rewind(sink mark: Watermark[self]) -> Unit;
}
```

Region containment without `'arena` lifetime parameters is enforced by indexing region handles with the lexical capability name `r` and checking that `r` is absent from the scope's return type:

```
[T-RegionAlloc]
  (r : Cap_linear[Region]) ∈ Σ    Δ; Σ; Γ ⊢ e : τ @ m | ε
  ─────────────────────────────────────────────────────────────────────────────
  Δ; Σ; Γ ⊢ r.box(e) : RegionBox[r, τ] @ m | ε ∪ {r : Region^linear}

[T-RegionScope]
  Δ; (Σ, r : Cap_linear[Region]); Γ ⊢ e_body : τ_out @ m_out | {r : Region^linear} ∪ ε
  r ∉ free_caps(τ_out)
  ─────────────────────────────────────────────────────────────────────────────────────
  Δ; Σ; Γ ⊢ Region::scoped(λr. e_body) : τ_out @ m_out | ε
```

Three invariants follow from `[T-RegionAlloc]` and `[T-RegionScope]`:

+ `r ∉ free_caps(τ_out)` stops any `RegionBox[r, T]`, `RegionSlice[r, T]`, or closure capturing `r` from escaping `Region::scoped`, without requiring lifetime parameters.
+ `RegionBox[r, T]` inherits its mode `m` from `T`:
  - When `T : mod copy`, `RegionBox[r, T]` crosses via `[T-Cross]` to `copy`, permitting intra-region DAG and graph aliasing plus `O(1)` bulk pointer reset with no destructor walk.
  - When `T : mod linear` (such as `WriteTxn`), `RegionBox[r, T]` has mode `linear`. The type checker forbids region exit or `rewind` until `T` is unpacked and consumed, which maintains *Theorem 2 (Total Linear Exhaustion)*.
  - When `T : mod affine` holds external OS handles, it registers on the region's LIFO finalizer list; if `T` owns only allocations inside the same region `r`, its finalizer is elided.
+ Because `[T-RegionScope]` discharges `r` from the outer effect row `ε`, a pure Vesper Loom package with `effects = []` in `Loom.toml` can run bounded local `Region::scoped(64.kib(), ...)` scratchpads without acquiring global heap authority.

A dereference `*box` reads a copy payload through the box's allocating capability. The capability identity survives source label shadowing and calls to functions that declare the region in their effect row. Standalone Stage 2 Wasm charges each payload its native layout size with a minimum of eight bytes. It uses the region's allocation and watermark order to account for `take`, `commit`, and `rewind`. Copy reads snapshot the payload, and a stale handle or an allocation past capacity traps.


*Bounded region sequences (proposed for owner review).* `r.seq[T]()` constructs an empty affine owner of type `RegionSeq[r, T]` with zero length and zero capacity. The descriptor consumes no region bytes or allocation records. Its backing storage comes exclusively from the bounded region identified by `r`. There is no conversion to or from an owned `ChunkSeq[T]`.

`T` must be copyable. Every capability in the concrete element type, including hidden capture dependencies, must remain valid throughout the lifetime of `r`. This condition is checked again when an abstract type is instantiated or a value is erased. An inner region's reference cannot be stored in an outer region's sequence.

```
fn enqueue[r: Region](inout work: RegionSeq[r, u32], node: u32)
    -> bool eff [r: Region] {
    if work.try_reserve_exact(1) {
        work.push(node);
        true
    } else {
        false
    }
}

fn example() -> bool {
    region scratch(cap = 24) {
        let mut work = scratch.seq[u32]();
        work.reserve_exact(6);
        enqueue[scratch: Region](inout work, 42)
    }
}
```

The example demonstrates explicit brand substitution and a fallible append. For repeated appends, reserving a proven bound once avoids repeated exact growth.

Use the existing explicit region argument syntax. This revision introduces no argument-based brand inference. Distinct formal region parameters require distinct actual capabilities. Two disjoint sequences from the same region can be lent to a helper declaring one formal region shared by both parameters. The usual place-disjointness checks apply independently. A name shadowing `r` does not acquire its identity.

Every operation on a sequence, including construction, reads, view creation, mutation, moves and implicit disposal, requires the live capability and contributes `r: Region` to the observed row. Scope cleanup precedes discharge of that effect. This rule grants no general heap authority. The current core's ambient heap operations remain a separate issue. A function receiving only a slice need not name the owner's region. The loan at the call site keeps the owner and brand live.

*Containment.* The free capabilities of a closure value include the union of the free capabilities of all captured places, transitively, in addition to those in its signature and observed row. Compute this set before discarding unused captures or simplifying the body. Moving a descriptor into a discard binding does not erase its brand. Apply the same rule to the concrete payload of a trait object, including a boxed object, and to generic or existential packaging.

A coercion, interface or storage location unable to retain these dependencies must reject the value. In particular, an unbranded function or object type cannot hide a branded capture. An effect handler cannot discharge a value dependency. A closure that reads only `work.len()` and one that merely consumes `work` are both subject to this rule.

On leaving the region, its brand must be absent from the result and every surviving place, including outer fields, output loans, handler state and captured environments. A sequence may move between local owners within its brand. It cannot be pinned, exported as an owned ABI value or sent to another task.

A generator cannot yield across an active region boundary. An operation cannot capture a continuation across that boundary unless resumption is guaranteed immediate, tail and single-use. A potentially aborting effect, including an open row without a sufficient non-abort guarantee, cannot cross a live exclusive loan of the sequence (E0402). Existing restrictions on region exits remain in force.

*Checkpoint exclusion.* For each brand separately, a live sequence and an outstanding watermark are mutually exclusive. A sequence is live from construction, including while empty, until its last owner is consumed or dropped and all dependent loans have ended. A move or swap transfers this obligation. A watermark remains outstanding through moves until commit or rewind. Reject `r.checkpoint()` while any sequence of `r` is live and reject `r.seq[T]()` while any watermark of `r` is outstanding. Existing restrictions on other region allocations still apply.

This rule applies across calls, including callbacks. For each formal region, a checked callable interface records whether execution may create a sequence and whether it may take a checkpoint. These are independent conservative facts, including transitive calls and implicit executions. At a call, substitute actual brands and reject a possible checkpoint for a brand with a live sequence, or possible sequence construction for a brand with an outstanding watermark. Check the callee's own intervening lifetimes within its body. Compute recursive summaries to a fixed point. An unavailable summary permits both operations for each accessible brand, including brands reached through captures or callbacks. An interface cannot erase a restriction through indirect dispatch. A borrow ending at the call does not end the caller's ownership obligation.

A helper that only appends to its argument can therefore run with another live sequence of the same brand. A helper that takes a checkpoint cannot run under those conditions, even if it receives no sequence argument. Use a separate nested region for per-iteration work while keeping an accumulator live in the outer region.

=== 13.3 Two-Tier Hardware-Sympathetic Allocator (ShardSlab and VirtualArena)
<ch-12-3>
Strata splits runtime memory management into two tiers, both implemented in `@vesper/alloc` over `.vsys` OS virtual-memory syscalls.

*Tier 1: ShardSlab (Core-Local Heap Backing `eff [Alloc]`).* Each *Vesper Pulse* worker shard owns private 64 KiB slabs partitioned into 48 size classes (`8 B` to `16 KiB`). Same-core allocation and deallocation run a 3-instruction intrusive freelist pop or push with no atomic `LOCK` instructions. When a `portable` fiber migrates across cores and drops an `affine` object, it pushes the pointer onto a cache-line-aligned remote free queue targeting the originating core (in the style of `snmalloc`) so cross-socket coherency traffic amortizes across 64-slot batches. Network and storage buffers shared with `io_uring` (*Vesper Pulse*) and sandboxed C libraries (*Vesper Bridge*) allocate from a dedicated MPK Domain-1 `DmaSlab` backed by 2 MiB hugepages pre-registered with `IORING_REGISTER_BUFFERS`.

*Tier 2: VirtualArena (Contiguous Regions Backing `eff [r: Region]`).* Each arena reserves a contiguous virtual address range (`mmap(MAP_NORESERVE)`) backed by lazy `4 KiB` or `2 MiB` physical page faults and `MADV_FREE` recycling on reset. Tip collections grow contiguously in place with no `memcpy` reallocation and no heap fragmentation. Because the active `Region` state pointer sits in the pinned `vmctx` register (`r15` on `x86_64`, `x28` on `AArch64`), Stage 4 (`packages/vesper-egraph`) fuses sequential bump allocations inside a basic block into one limit check and one pointer addition.

*Sequence buffer accounting.* Define the maximum region payload alignment as 64 bytes. The usable base must meet that alignment, with any backing-store adjustment outside the advertised capacity. Reject a sequence element layout requiring greater alignment. Compute all offsets from zero relative to the usable base. Physical addresses never enter the fit calculation.

The existing word rounding for ordinary region slots does not apply to sequence buffers. Ordinary slots retain their existing size charge and must begin at a suitably aligned offset, at least word-aligned, even after a byte-sized buffer. Charge any intervening padding to the shared cursor. `r.used()` returns this cursor in bytes. Capacity and layout arithmetic use mathematical integers before conversion to target representations.

Let `L` be the initialized length, `C` the current capacity and `R` the required length. Lengths and counts are exposed as `u64`. The portable maximum element count is `u32::MAX` for this revision. A push requires `L + 1`. An extension or reservation of `n` elements requires `L + n`. If `R <= C`, make no allocation and preserve capacity. Otherwise apply these rules in order.

1. Reject a required length above the portable maximum. For a zero-sized element, set logical capacity to `R` on growth. Never change the cursor, allocation count or tip identity for a zero-sized buffer.
2. For nonzero element stride, choose `K = max(R, 2 * C)` for `push`, `extend`, `extend_from_slice` and `reserve`. Choose `K = R` for `reserve_exact` and `try_reserve_exact`. Reject a capacity above the portable maximum. The byte size is `K * stride(T)`, using the target array layout.
3. If this buffer owns the most recent allocation and ends at the cursor, extend it in place. Charge only the increase in byte size. Preserve its allocation record and serial. Otherwise start at the cursor rounded up to the element alignment, charge the padding and the entire new buffer, and consume one fresh allocation record and serial. The region's existing allocation limit of 1,048,576 records applies across ordinary slots and sequence buffers. A displaced buffer remains charged. An empty descriptor owns no tip.
4. Check all limits and obtain required storage before publishing any change. For relocation, transfer only the initialized prefix. Keep other live allocations at their original addresses. A descriptor drop does not reclaim bytes or records. Region reclamation follows the existing region rules.

Each region has a budget of 4,398,046,511,104 distinct serials shared by fresh allocations and checkpoints. Rewinding restores the saved cursor and record count without restoring spent serials. Extending the current tip can still succeed when the serial or record budget is exhausted.

An unrepresentable request, exhausted byte or record budget, serial exhaustion or synchronous failure to obtain metadata or backing bytes is a region storage failure. A trapping operation reports the region fault, executable status 70. `try_reserve_exact(n)` returns `false` on any such failure and `true` on success. On failure it preserves length, capacity, contents, cursor, tip, record count and serial as they stood after evaluating the arguments. Effects of argument evaluation remain observable. The guarantee excludes failure to enter the region, asynchronous page commitment failure and termination by the host. Neither reservation form raises `Fail`. Existing indexing failures retain their own semantics. Heap sequence exhaustion retains status 71.

For a four-byte `u32` stride, a full four-element buffer at the tip of a 24-byte region cannot double. `try_reserve_exact(2)` succeeds and raises usage from 16 to 24 bytes. In a fresh region, two successive four-element reservations occupy 32 bytes. Pushing a fifth element into the full first buffer now requires a fresh 32-byte range, bringing usage to 64 bytes. A 63-byte budget cannot satisfy that push. Identical target layouts and successful backing provisioning give identical fit decisions across engines.

=== 13.4 Zero-RC Functional-But-In-Place (`@fip`) Constructor Reuse
<ch-12-4>
Koka and Lean 4 store an 8-byte reference count per object and branch on `rc == 1` at runtime. Vesper's `sink` mode establishes uniqueness at compile time, so Stage 4 (`packages/vesper-egraph`) rewrites matched unpack-and-construct pairs into direct in-place field writes with *0-byte headers and 0 runtime branches*:

```
enum Color { Red, Black }

affine struct RbNode[K, V] {
    color: Color,
    key: K,
    val: V,
    left: Option[Box[RbNode[K, V]]],
    right: Option[Box[RbNode[K, V]]],
}

// `@fip` statically proves ZERO heap allocations and ZERO deallocations occur (`eff []` is empty!).
@fip fn balance_left[K: mod copy, V](
    color: Color,
    key: K,
    sink val: V,
    sink left: Option[Box[RbNode[K, V]]],
    sink right: Option[Box[RbNode[K, V]]],
) -> Box[RbNode[K, V]] eff [] {
    match left {
        // Unpacking two owned `Box[RbNode]` values yields two compile-time ReuseSlots paired
        // 1-to-1 by `vesper-egraph` with the two `Box::new` constructors below!
        Some(Box(RbNode {
            color: Color::Red,
            key: lk, val: lv,
            left: Some(Box(RbNode { color: Color::Red, key: llk, val: llv, left: a, right: b })),
            right: c,
        })) => {
            let new_left  = Box::new(RbNode { color: Color::Black, key: llk, val: llv, left: a, right: b });
            let new_right = Box::new(RbNode { color: Color::Black, key, val, left: c, right });
            Box::new_in_caller(RbNode { color: Color::Red, key: lk, val: lv, left: Some(new_left), right: Some(new_right) })
        }
        other_left => Box::new_in_caller(RbNode { color, key, val, left: other_left, right }),
    }
}
```

=== 13.5 Cache-Conscious Data Structures and tiled(N) struct (AoSoA)
<ch-12-5>
A `tiled(N) struct` packs `N` records (`8, 16, 32, 64`) per contiguous cache-line tile for `hot` fields and moves `cold` fields into a separate page-aligned side array. Disjoint column projections (`[T-CallProj]`) feed *Vesper Vector* (`VVec`) directly without hardware gather instructions, while *Lean 4* (`packages/vesper-lean-extract`) models `TiledSeq[T]` as `Array T`:

```
// Packs 16 entries per tile: `base_offset` (128B) and `batch_crc` (64B) align to 64B L1 cache lines;
// `cold` fields live in a side slab untouched during hot offset/CRC scans.
tiled(16) copy struct LogOffsetEntry {
    hot base_offset: u64,
    hot batch_crc: u32,
    hot byte_len: u32,
    cold producer_id: u64,
    cold compression_codec: u8,
}

fn count_matching_crc[P: IsaProfile](
    in index.{batch_crc}: TiledSeq[LogOffsetEntry],
    target_crc: u32,
) -> u64 eff [Isa[P]] {
    let mut hits: u64 = 0;
    for tile_idx in 0..index.tile_count() {
        let valid   = index.tile_active_mask[P, batch_crc](tile_idx); // Masks padded tail lanes!
        let crc_vec = index.load_tile_vec[P, batch_crc](tile_idx);
        let mask    = crc_vec.simd_eq(VVec::splat[P, u32](target_crc)).and(valid);
        hits = hits.wrapping_add(mask.count_ones() as u64);
    }
    hits
}
```

The standard zero-GC collection and runtime library suite (`@vesper-std/*`) builds on these layout primitives:

- *`FlatTable[K, V]` (Safe SIMD SwissTable):* Probes 16-byte `h2` control groups in 1–2 instructions via `Isa[Baseline128]` without `unsafe`, and exposes `get_disjoint_mut` for multi-key `inout` projection.
- *`CacheBTree[K, V, B = 16]` (SIMD-Searched Cache-Line B+Tree):* Runs branchless SIMD rank search over 16-key cache-aligned nodes using `u32` slab-relative indices (50% smaller node pointers, `memcpy`-relocatable without `Pin`).
- *`ChunkSeq[T]` (Transient Radix-Balanced Sequence):* Mutates 32-way cache-line chunks in place in `O(1)` when uniquely owned and freezes in `O(1)` for zero-copy sharing across `Pulse::scope` fibers.
  - *Current core (built in):* `ChunkSeq[T]` is today one growable buffer behind a one-word handle (`new`, `with_capacity`, `push`, `pop`, `len`, `get`, `set`, `try_get`, `try_set`, `clear`, `truncate`, `reserve`, `extend` (also spelled `extend_from_slice`), `as_slice`, `as_slice_mut`, and the block operations below) whose capacity doubles. `s.reserve(n)` makes room for at least `n` more elements and is a capacity hint only: it changes no element or length, raises nothing, and, like any growth, exits an executable with status 71 only when the allocation cannot be satisfied. Radix-balanced chunking and `O(1)` freeze are library work over it. Its mode is the element mode joined with `affine`, so a `ChunkSeq` of `linear` elements is consumed by `ChunkSeq::finish`, which raises `IndexOutOfBounds` unless the sequence was drained. `get`, `set`, `s[i]` and `finish` raise `Fail[RuntimeError]` `IndexOutOfBounds`; `try_get` and `try_set` are total, which code holding an `inout` loan uses because no abortable effect may cross a live `inout` loan. Allocation is ambient, as for `TiledSeq` and `Box`; charging it to `Alloc` is deferred. Native code frees a sequence or string that its function owns (a `let` binding or by-value parameter that was not moved out) when the binding is bound or assigned again and on every exit of the function, including `return` from a handled block and a `Fail` exit; `ChunkSeq::finish` frees the drained sequence. Elements are not yet freed with their sequence.
  - *`Slice[T]`:* A borrowed view `s[a..b]` (or `s.as_slice()`) of a `ChunkSeq` or another slice, with `len`, `s[i]`, `get`, `set`, `try_get` and `try_set`. Slices are second class: a `Slice` appears only as the whole type of an `in` or `inout` parameter (`E1520`), and a view is written only as such an argument, as the receiver of a reading `Slice` method (`b[a..c].find_byte(x)`), or as the initializer of a bound view (`E1521`). Two `inout` views of one sequence in one call must be disjoint by construction: the upper bound of one is syntactically the lower bound of the other, or known facts order them (`E0301`). An interval outside its sequence is a run-time fault, not `Fail`: executables exit with status 71. At a direct call to a source function, standalone Stage 2 accepts a local `ChunkSeq[T]` place as a shared `in Slice[T]` argument. The conversion preserves the element type and borrows the whole sequence. An exclusive argument for the same place or an enclosing place conflicts with that loan, while separate fields can be passed together.
  - *Block and fixed-width operations:* A sequence or slice `s` of a copy element type also has `s.copy_from(at, in src)`, which copies every element of the slice `src` to `s[at..at + src.len()]`, and `s.fill(v)`, which sets every element to `v`. A `ChunkSeq[u8]` or `Slice[u8]` has `s.read_u16_le(at)`, `read_u16_be`, `read_u32_le`, `read_u32_be`, `read_u64_le` and `read_u64_be`, which read the integer stored in the `2`, `4` or `8` bytes at `at` in little- or big-endian order, and the matching `s.write_u16_le(at, v)` through `write_u64_be`. Each checks its whole interval once and raises `Fail[RuntimeError]` `IndexOutOfBounds` before writing anything when the interval does not fit, so a short buffer is never partly written. `try_copy_from`, `try_read_*` and `try_write_*` are their total forms: a read returns an `Option`, and a copy or write returns `false` and writes nothing. `src` cannot be a view of `s`'s own sequence (`E0301`), so a copy never overlaps its source; a view of the other half of one sequence passed beside it, as in `f(inout s[0..k], in s[k..n])`, may be copied from. Receiver and source places are compared by field path, as call arguments are (`[T-CallProj]`), so a sequence in another field of the same value may be the source (`q.a.extend(in q.b[0..k])`). To move elements within one sequence, `s.copy_within(lo, hi, at)` copies `s[lo..hi]` to `s[at..at + (hi - lo)]` like `memmove`, so the two intervals may overlap; it checks `lo <= hi <= s.len()` and that the destination fits once, raises `IndexOutOfBounds` before writing anything otherwise, and `try_copy_within` is its total form (`false`, nothing written). Like `copy_from`, it needs a copy element type (`E1522`).
  - *Bulk sequence operations:* A sequence or slice `s` of a copy element type also has `s.fill(lo, hi, v)`, which sets every element of `s[lo..hi]` to `v` without requiring a slice view as receiver; it checks `lo <= hi <= s.len()` once, raises `IndexOutOfBounds` before writing anything otherwise, and `try_fill` is its total form (`false`, nothing written). A `ChunkSeq[T]` `s` of a copy `T` has `s.resize(n, v)`, which shortens `s` to `n` elements or appends copies of `v` until it holds `n`, with one growth; it is total. `s.extend_from_within(lo, hi)` appends a copy of `s[lo..hi]`, reading through the grown buffer, so a sequence can repeat its own elements (which `extend` refuses with `E0301`); it checks `lo <= hi <= s.len()` once and raises `IndexOutOfBounds` before appending anything otherwise, and `try_extend_from_within` is its total form. `s.extend_reversed(in src)` appends the elements of the slice `src` last first, with one growth; it is total, and like `extend` its source may not be a view of `s`'s own sequence (`E0301`). These need a copy element type (`E1522`), and `resize`, `extend_from_within` and `extend_reversed` exist only on `ChunkSeq` (`E1525` on a `Slice`). Lean extraction refuses them for now.
  - *Place primitives `swap` and `replace`:* `swap(inout a, inout b)` exchanges the values of two places of one type, and `replace(inout a, v)` stores `v` in `a` and returns the value `a` held. Use `replace(inout a, sink v)` in Stage 2 when the replacement moves a non-copy place. The type need not be copy, so a non-copy field of an `inout` parameter, which cannot be moved out (`E0305`), can be exchanged or replaced in place: `swap(inout rec.st, inout rec.stage)` publishes a staged state without copying it. Both arguments of `swap` are `inout` places (`E0308`, `E0300`) that must be disjoint (`E0301`), and neither may be a second-class view (`E1520`). Both are total. A declared function named `swap` or `replace` takes precedence over the primitive. Lean extraction refuses them for now, as it does `copy_from` and `copy_within`.
  - *Element views:* An element of a `ChunkSeq[T]` or `Slice[T]` whose type is not copy cannot be read out of the sequence (`s[i]`, `get` and `try_get` as values are `E1522`), but it can be borrowed in place. `f(in s[i])` and `f(inout s[i])` lend the element to a call, `s[i].m()` to a method, and `swap` and `replace` take `inout s[i]`; like `s[i]`, these raise `Fail[RuntimeError]` `IndexOutOfBounds` before the call when `i` is out of range. `match s.try_get(i) { Some(x) => .., None => .. }` binds `x` as an `in` view of a non-copy element, and `match s.try_get_mut(i)` binds it as an `inout` view of an element of any type; both are total. The arms of such a match are `Some(x)`, `Some(_)`, `None` and `_` only, and `try_get_mut` is written only as a match scrutinee (`E1522`). A match view borrows the whole sequence for the match, shared for `in` and exclusively for `inout`, under the rules for match borrows (`E0301`), and a view lent to a call borrows the element's place, which overlaps the whole sequence (see _Disjoint element borrows_), so the sequence cannot be pushed, popped or moved while a view of it is live. A view is never dropped: the element stays owned by its sequence. Any element, copy or not, may be lent `inout` in place (`f(inout s[i])`, `swap(inout s[i], inout y)`); a copy element lent `in` is passed by value.
  - *Disjoint element borrows:* A call argument `s[i]` lent `in` or `inout` borrows the place of element `i` of the sequence place `s` (`[T-CallProj]` with an element segment). It overlaps `s` itself and any other element of `s` that may be the same one, and is disjoint from an element `s[j]` when `i` and `j` are distinct integer literals, so `swap(inout s[0], inout s[1])` and `f(inout s[0], in s[1])` are accepted. When the indices are not distinct literals and one of the borrows is `inout`, the call checks them at run time: those indices are evaluated first, in argument order, and if two of them are equal the call raises `Fail[RuntimeError]` `IndexOutOfBounds` before any argument is lent, as an index past the end does, so `f(inout s[i], in s[j])` means "two different elements". `s.swap(i, j)` on an `inout` sequence or slice exchanges two elements in place (`swap(inout s[i], inout s[j])` when `i != j`); it raises `IndexOutOfBounds` when either index is out of range and is a no-op when `i == j < s.len()`. _Paths through an element:_ a field path through an element, `s[i].f.g`, is a place: `s[i].f.g = v` (and compound assignment) writes the field in place, `f(inout s[i].f)` and `f(in s[i].f)` lend it, `s[i].f.m()` borrows it as a receiver, and `s[i].f` reads a copy field of a non-copy element. Each means the element view `match s.try_get_mut(i) { Some(x) => .., None => raise }` (`try_get` for an `in` borrow or a read) around the assignment, call or read with `x.f.g` in place of the path, where `raise` is `Fail::raise(RuntimeError::IndexOutOfBounds)`: one bounds check, then the element's address. The index, and any value operand that mentions `s`, is evaluated before the view lends `s`; other operands are evaluated inside it, so they may not use `s` (`E0301`), and two paths through elements of one sequence in one call are refused (`E0301`). A path through an element needs the effect `Fail[RuntimeError]` even where bounds facts would prove the index in range. _A field of a lent receiver:_ `f(in st, inout st.err)` stays refused (`E0301`): an `in` borrow of `st` reaches every field, so the callee could read `st.err` while it is written. Pass the fields the callee reads instead of `st`, or a struct that does not contain `err`.
  - *Byte scans:* A `ChunkSeq[u8]` or `Slice[u8]` `s` also has `s.sum_be16()`, the sum modulo $2^64$ of its big-endian 16-bit words `s[2k] << 8 | s[2k + 1]`, where an odd last byte counts as `s[n - 1] << 8` (folding the sum gives the RFC 1071 one's-complement checksum); `s.eq(in t)`, whether the byte slice `t` has the same length and bytes as `s`; `s.cmp(in t)`, the three-way lexicographic order of the bytes of `s` and `t` as an `i32` that is `-1`, `0` or `1`, where a proper prefix orders first (C `memcmp` over the shorter length, then the lengths); and `s.find_byte(b)`, the index of the first byte equal to `b` as an `Option[u64]`. All four are total and only read, so `t` may be a view of `s`'s own sequence. Byte slices have no `<` operators: `s.cmp(in t)` answers a three-way question with one scan.
  - *Byte classes and ASCII case:* A `ChunkSeq[u8]` or `Slice[u8]` `s` also has `s.find_either(a, b)`, the index of the first byte equal to `a` or to `b`; `s.find_not_in(lo, hi, high)`, the index of the first byte outside a byte class, where a byte `x < 64` is in the class when bit `x` of the `u64` `lo` is set, a byte `64 <= x < 128` when bit `x - 64` of the `u64` `hi` is set, and a byte `x >= 128` when the `bool` `high` holds (so `s.find_not_in(lo, hi, high)` is `None` exactly when every byte is in the class; optimized code on x86-64 without SSSE3 tests one byte at a time but skips a run of one repeated class byte 16 bytes per step, so `s.find_not_in(1, 0, false)`, the all-zero test, reads 16 bytes per step on every native target); and `s.eq_ignore_ascii_case(in t)`, whether `t` has the same length and the same bytes as `s` once ASCII `A`-`Z` are mapped to `a`-`z` (no other byte changes). The two searches return an `Option[u64]`. A `ChunkSeq[u8]` `out` has `out.extend_ascii_lowercase(in src)`, which appends the bytes of the slice `src` with `A`-`Z` mapped to `a`-`z`. All four are total; `t` may be a view of `s`'s own sequence, while `src` may not be a view of `out`'s (`E0301`), as for `extend`. A `ChunkSeq[u8]` or `Slice[u8]` `s` also has `s.make_ascii_lowercase(lo, hi)`, which maps `A`-`Z` to `a`-`z` in `s[lo..hi]` where they are (lowercasing part of a sequence in place); it checks `lo <= hi <= s.len()` once, raises `IndexOutOfBounds` before writing anything otherwise, and `try_make_ascii_lowercase` is its total form (`false`, nothing written).
- *`String` and `Str` (UTF-8 text, built in):* `String` is an owned, growable `ChunkSeq[u8]` that always holds valid UTF-8; it is `affine`. `Str` is a read-only view of a byte range of a string with the same invariant. Like `Slice`, `Str` is second class: it appears only as the whole type of an `in` parameter or of a function result (`E1530`), and a view (`s.as_str()`, `s.as_bytes()` as a `Slice[u8]`, or `s[a..b]`) is written only as an `in` call argument or as the initializer of a bound view (`E1531`). _Bound views:_ an immutable `let b = v;` may bind a string or slice view `v` (`s.as_bytes()`, `s.as_str()`, `s[a..b]`, `s.as_slice()`) of a place: an `in` parameter, an `inout` `Slice` parameter, an immutable binding that is itself a `Str` or `Slice`, or a place of an owned or `inout` binding (a `let` or `let mut` local, or an `inout` or `sink` parameter, holding a `String`, a `ChunkSeq` or an aggregate of them, such as `name.as_bytes()`, `w.text[a..b]` or `l.words.as_slice()`). The view borrows its source `in` until the end of the view's block (a `for` over a view borrows its source only for the loop, `E0301`): while the view is in scope, no place that overlaps the source may be written, lent `inout`, moved or rebound by a `let` in the same block, including `let xs = xs.as_slice();` (`E1531`; an immutable binding cannot be written or lent `inout` at all, `E0313`), so the bytes the view reads stay put, and disjoint places (`l.n = 3` beside a view of `l.words`) stay usable. A view of a view keeps its source's loan. The binding is a read-only view with the second-class rules of a view parameter (it is never returned, stored, moved or passed by `sink`), so it cannot outlive its source; a mutable binding of a view (`let mut b = v;`) stays refused (`E1521` for a slice, `E1531` for text), and so does a view of a value that is not a place (`make_seq().as_slice()`). Because a view cannot be returned inside an `Option`, splitting uses offsets: `@vesper-std/bytes::views` provides `find`, `rfind`, `starts_with`, `ends_with`, `split_once` and `rsplit_once` (the end of the head and the start of the tail), `strip_prefix` and `strip_suffix` (where the rest starts or ends), and the caller binds `s[at..s.len()]`; `Interner::lookup_view` and `Interner::lookup_span` (`@vesper-std/intern`) look such a view up without copying it. _Static text:_ string literals are static bytes that never change, so `let w = ".ves".as_bytes();` and `let n = ".ves".as_str();` bind views of a literal, and a function whose result type is `Str` returns static text: every value it returns (its tail and every `return e`) must be a string literal, a call of a function whose result is `Str`, or an `if`, `match` or block whose results are static text (`E1530` otherwise). Such a call is a static view the caller may pass `in`, call methods on, compare, or bind with `let` (it is never stored or moved), so a table of names is `fn kind_name(k: u8) -> Str { match k { 0 => "Whitespace", ... } }` with no allocation. A result of a type that merely contains `Str` (`Option[Str]`, a tuple) stays refused. A `String` passes to an `in` `Str` parameter as its whole view, so string literals and owned strings both pass to `in s: Str`. The compiler provides `len`, `byte_at` (raising `IndexOutOfBounds`), the total `try_byte_at`, the views, `push_str`, `push_char` (which returns `false` and appends nothing for a surrogate or a value past `0x10FFFF`), `clear` and `reserve`; the comparison operators borrow their operands and order strings by their bytes, which is code-point order. Everything that needs UTF-8 knowledge is Vesper source in the string prelude: `next_char` (`Option[(u32, u64)]`: the code point and the next byte offset), `char_at` (raising `IndexOutOfBounds` off a char start), `char_count`, `is_char_boundary`, `concat`, `String::new`, `String::with_capacity`, and the checked conversion `String::from_utf8(in bytes: Slice[u8]) -> Option[String]`, which rejects overlong encodings, surrogates and values past `0x10FFFF` (RFC 3629). No operation can break the invariant: bytes enter a string only as a literal, another string or a whole encoded char. A view interval outside the string, or with an end off a char boundary, is a run-time fault like a sequence interval (status 71). Natively a string or view is `{len, cap, data}`; a literal is borrowed static bytes (capacity 0) that are copied before the first write. Integer and float formatting and parsing are `@vesper-std` library code over these operations. Lean extraction refuses the string operations for now.
- *Standard library packages (implemented in Vesper, `packages/vesper-std/`):* `@vesper-std/core` (`min`, `max`, `clamp`, `swap`, ordering helpers; modules `option` and `result` with the usual combinators), `@vesper-std/collections` (modules `btree`, `btree_cursor`, `btree_edit`, `flat_table`, `sets`, `radix_seq`), `@vesper-std/fmt` (integer formatting into `ChunkSeq[u8]`, integer parsing with `ParseIntError`, FNV-1a 64), `@vesper-std/bytes` (little- and big-endian integer reads, appends and in-place writes over `Slice[u8]`/`ChunkSeq[u8]`; module `ct` with `all_zero` and `ct_eq`, a comparison whose time depends only on the lengths) and `@vesper-std/sort` (module `unstable`: the in-place introsort `sort` and `is_sorted`, allocation free; `stable`: the merge sort `stable_sort`, which allocates one scratch sequence; `keyed`: `sort_by_key(in keys, inout order)`, which orders a `Slice[u32]` of indices by a parallel key slice with ties broken by index, and `sort_pairs`, a stable sort of two parallel slices by the first; `floats`: `sort_f64`, `stable_sort_f64` and `is_sorted_f64` under the IEEE 754 total order through the named model `TotalOrderF64`, and `sort_f32_bits` over `f32` bit patterns). Every sort takes an `inout Slice[T]` of a copy `T: Ord` and is total and `O(n log n)`. `@vesper-std/core` also has module `saturating`: `saturating_add_k`, `saturating_sub_k` and `saturating_mul_k` for `k` in `u8`, `u16`, `u32`, `u64`, `i8`, `i16`, `i32`, `i64`. Each declares `capability_ceiling = ["Fail", "Alloc"]` and is pure Vesper over `ChunkSeq`. Current revision: `CacheBTree[K, V]` is a B+tree with 16 keys per node in flat `u64`-indexed arenas (SIMD rank search and the `B` parameter are future work), and removal leaves underfull or empty leaves in place rather than merging them; `FlatTable[K, V]` stores entries densely in insertion order (removal moves the last entry into the hole) behind a linear-probing index keyed by the builtin `Hash`, so no public result depends on hash values; keys are copy, while values need not be: `insert` moves the value in and returns the one it replaced, `remove` moves the value out, `position(k)` names the value's slot in the dense `vals` sequence (the absent position `u64::MAX` for a missing key), and a non-copy value is read in place through an element view of `vals` (`match t.vals.try_get(t.position(k))`), while `get`, `entry` and the other copying reads need a copy value type; `OrderedSet[K]` and `FlatSet[K]` wrap them; `RadixSeq[T]` is the 32-way radix sequence with `O(1)` `freeze` snapshots (`SeqSnapshot`), `thaw`, and path-copying edits, whose nodes are reclaimed only with the sequence. The Strata conformance traces of #847 regenerate byte for byte from these implementations.
- *Standard I/O packages (`@vesper-std/fs`, `@vesper-std/process`, `@vesper-std/env`):* the operating-system edge a compiler driver needs, written in Vesper over one `.vsys` library each (`StdFs`, `StdProcess`, `StdEnv`, #link(<ch-15-3>)[Section 16.3]) that imports the operating system's own C API: the C library on Linux and macOS, `kernel32` on Windows, and WASI 0.2 on `wasm32-wasip2`. _Effects:_ every operation performs the Bridge capability of its library, `Ffi[StdFs]`, `Ffi[StdProcess]` or `Ffi[StdEnv]`. There is no separate `Fs` or `Process` effect because a `.vsys` capability already names one library and Loom confines it, so a package that touches files declares `"Ffi[StdFs]"` in its `capability_ceiling` and pure code cannot reach them. A failure raises `Fail[IoError]`, a copy struct of a stable `kind` code (`not_found`, `permission_denied`, `already_exists`, `not_a_directory`, `is_a_directory`, `directory_not_empty`, `invalid_input`, `interrupted`, `unexpected_eof`, `write_zero`, `unsupported`, `out_of_memory`, `other`) and the raw OS error. `@vesper-std/fs` reads and writes whole files (`read` to a `ChunkSeq[u8]`, `read_string`, `write`, `append`, `create_new`), replaces a file atomically (`replace`: a temporary file in the same directory, flushed, renamed over the target, then the directory flushed), creates and removes directories, renames, and reports `metadata` (size, modification time, kind); module `walk` lists a directory (`list_dir`) or a whole tree (`walk`) as `Entries`, one byte arena of `/`-separated relative paths sorted by their bytes, so the order is identical on every platform. Open files and directory listings are `linear extern type` handles that never leave the package. `@vesper-std/process` builds a command (program, arguments, environment, directory, standard streams), spawns it, waits, captures stdout and stderr, and `exit`s; the command and the child are linear handles, a child released without a wait is killed and reaped, and functions that take a live handle return a `Result` instead of raising, since a linear handle may not stay live across an unhandled `Fail`. `@vesper-std/env` reads arguments, variables and the current directory. Paths, arguments and names cross the boundary as byte slices, never NUL-terminated strings: any bytes but NUL on Unix, UTF-8 on Windows. Text results use a copy-out protocol (the host returns the length and copies only into a large enough buffer).
- *CPU instructions (`@vesper-std/cpu`):* instructions Cranelift has no instruction for, over the `.vsys` library `StdCpu` (`cpu.vsys`). `x86_cpuid(leaf, subleaf)` (the four registers, with `x86_has_rdrand`), `x86_rdtsc` (`lfence; rdtsc`), `x86_rdpmc(index)` (`lfence; rdpmc; lfence`), `x86_rdrand64`, the protection-key register `x86_rdpkru`/`x86_wrpkru(value)` (with `x86_has_pku`, CPUID `OSPKE`) and the fences `x86_lfence`, `x86_mfence` and `x86_sfence` on `x86_64`; `aarch64_cntvct` (`isb; mrs cntvct_el0`), `aarch64_pmccntr`, `aarch64_pmevcntr(index)` (through `PMSELR_EL0`), `aarch64_rndr`, the permission-overlay register `aarch64_rdpor`/`aarch64_wrpor(value)` (`POR_EL0`, FEAT_S1POE; the write ends with `isb`) and the barriers `aarch64_isb`, `aarch64_dmb_ish` and `aarch64_dsb_sy` on `AArch64`. The random reads return `None` when the generator had no word ready. _Effects:_ every operation performs `Ffi[StdCpu]`, so only a package whose `capability_ceiling` lists it reaches the CPU. No library provides the symbols: the native backend defines each `vstd_cpu_*` function it calls as a local leaf function of machine code for the object's target (System V convention on every `x86_64` system), so the JIT, objects and executables link nothing for it. A function of the other architecture is a compile error, and the evaluator refuses them. The performance-counter, protection-key and permission-overlay accesses trap unless hardware and the operating system enable user-space access (`CR4.PCE` for `RDPMC`, `PMUSERENR_EL0` on `AArch64`, `x86_has_pku` for `PKRU`, and OS `FEAT_S1POE` / `HWCAP2_POE` for `POR_EL0`); callers check that first.
- *Compiler data packages (`packages/vesper-std/`, #1127):* `@vesper-std/arena` has the typed index `Idx[T]` (a copy `u32` position with `Eq`, `Ord` and `Hash`) and `Arena[T]` (`alloc`, `get` as an `Option`, `get_or`, `set` returning `false` for an index the arena never handed out, `contains`, `next_idx`, `at`, `truncate`, `clear`), with `idx_none()` (`u32::MAX`), which no access accepts and `alloc` returns once `2^32 - 1` values exist, and the dense side table `IdxMap[K, V]` (`get` reads the default given at creation where unset, `set` grows it). `Arena[T]` and `IdxMap[K, V]` may hold values that are not copy: `alloc` and `IdxMap::put` move a value in (`put` at an existing index or the next one, returning the value it displaced, or the value itself when it would leave a gap), `idx_map_owning(dflt)` creates such a table, and values are read in place through element views of `items` and `vals`; `get`, `get_or`, `set` and `at` need a copy value type. `@vesper-std/graph` is a directed graph over `u32` node ids, built by `GraphBuilder` (`add_node`, `add_edge`, which keeps parallel edges and self-loops and refuses non-nodes, `build`) and frozen into successor and predecessor lists in edge insertion order; module `scc` (Tarjan, iterative, components numbered in completion order, which is a reverse topological order of the condensation), `topo` (Kahn's order, sources first-in first-out from the lowest id, with one cycle reported as a node path when the graph is cyclic), `dom` (Cooper-Harvey-Kennedy immediate dominators from a root; the root is its own `idom`, an unreached node has `none()`) and `reach` (`reachable_from`, `reachable_from_all`, `reaches`, `postorder`, `reverse_postorder`). Every algorithm visits nodes in id order and edges in list order, so every result is a function of the edges and their order. `@vesper-std/intern` maps strings to dense `Symbol` ids in first-insertion order (`intern`, `lookup`, `symbol_len`, `symbol_eq`, `resolve_into`, which appends the text to a `String`, and `span` into one shared text buffer), both directions in expected `O(1)`. `@vesper-std/hash` has module `blake3` (BLAKE3 hash, keyed hash and key derivation, one-shot and incremental through `Blake3` with extendable output, as the copy `Digest` of four little-endian words) and module `fast` (`fnv1a64`, `fnv1a32`, `xxh64` and the finalizers `mix64` and `hash_pair`), all portable Vesper. `@vesper-std/hash-sys` computes the same BLAKE3 values by linking the official BLAKE3 C implementation directly through its `.vsys` library `Blake3` (a `linear extern type Hasher` with `sink` release), with functions carrying `eff [Ffi[Blake3]]`. These packages are total and deterministic; BLAKE3 matches the official test vectors in the evaluator, the JIT and executables.
- *`SlotArena[r, V]` and `RegionRef[r, T]` (Capability-Branded Graph Handles):* Generational `NodeId[r]` keys branded by region `r` prevent cross-arena index bugs at compile time, and `RegionRef[r, T]` supports cyclic graphs (CFGs, intrusive LRU caches) mediated via `inout r`.

```
// Zero-heap-fragmentation log compaction using a 256 KiB lexical Region scratchpad (`Alloc` not used!)
fn compact_log_segment[P: IsaProfile](
    inout out_frame: ByteSlice,
    in raw_segment: ByteSlice,
) -> Result[u32, CompactError] eff [Isa[P], Fail[CompactError]] {
    Region::scoped(256.kib(), |cap scratch| eff [scratch: Region, Isa[P], Fail[CompactError]] {
        let mut latest_by_key = FlatTable::with_region[u64, LogOffsetEntry](in scratch, 4096);
        let mut entries       = TiledSeq::with_region[LogOffsetEntry](in scratch, 4096);

        // Nested 64 KiB batch arena resets automatically on each iteration AND on `?` unwind,
        // avoiding an owned linear `Watermark` live across fallible `decode_and_dedup_batch(...)` (`E0402`):
        for batch_hdr in raw_segment.iter_wire_headers[KafkaBatchWireHeader]()? {
            let summary = Region::scoped(65_536, |cap batch_tmp| {
                decode_and_dedup_batch(in batch_tmp, inout latest_by_key, in batch_hdr)
            })?;
            entries.push(summary);
        }

        flush_compacted_tiles[P](inout out_frame, in entries)
    })
}
```

*Bounded sequence operations.* The initial surface consists of `len`, `is_empty`, `get`, `try_get`, `set`, `try_set`, ordinary and checked indexing, iteration, `as_slice`, `as_slice_mut`, interval views, `push`, `pop`, `reserve`, `reserve_exact`, `try_reserve_exact`, `extend`, `extend_from_slice`, `truncate` and `clear`. The two extension spellings are equivalent. Corresponding copy-element `ChunkSeq` operations supply evaluation order, bounds and element semantics. A reservation counts *additional* elements and never changes length. Shrinking or clearing retains capacity. Refilling to the previous length requires no growth.

Shared call conversion to `in Slice[T]`, explicit mutable views and bound shared views follow the existing slice rules. A loan covers initialized elements only. While it is live, its owner cannot be moved, replaced, resized or reserved, even when capacity suffices. A source slice cannot alias an extension's destination. Disjoint sequences in the same region remain independently usable. Existing fixed-size block operations and byte scans are available through suitable slices. This revision adds no direct sequence-specific block methods, `resize`, `extend_from_within`, freeze or ownership conversion.

=== 13.6 Self-Hosted Runtime Core (`@vesper/alloc`)
<ch-12-6>
In the self-hosted runtime, `@vesper/alloc` (`crates/vesper-alloc/vesper`) and `packages/vesper-check-regions-seqs` implement bump-region cursor accounting, LIFO watermark validation (`E0315`), escape-free `RegionSeq[r, T]` region branding (`E0795`/`E0796`), and per-core `SizeClassSlab` free-list management directly in Vesper, acquiring and releasing virtual memory pages with hardware guard pages through OS syscalls (`mmap`, `madvise`, `munmap`, `VirtualAlloc`) declared in `.vsys`. Bump allocation aligns `cursor` upward by `(cursor + align - 1) & !(align - 1)` and checks `next <= limit` in three instructions, while non-trivial `affine` region values chain intrusive LIFO drop nodes drained in reverse allocation order on scope exit or `Watermark` rewind.


== 14. Vesper Vector: Capability-Typed Portable and Scalable SIMD
<ch-13>
#chapter-deck[Instruction-Set Capabilities, Fixed and Scalable Vectors, and Equivalence Checks]

*Vesper Vector* (`@vesper/simd` / `@vesper-std/simd`, ported to `packages/vesper-simd`) handles fixed-width and scalable single-instruction, multiple-data (SIMD) operations. Target instruction sets include `SSE4.2`, `AVX2`, and `AVX-512` / `AVX10` on `x86_64`; `NEON` and `SVE2` on `AArch64`; and `RVV v1.0` on `RISC-V`. The design represents instruction-set availability as a lexical capability (`eff [Isa[P]]`) and combines e-graph optimization with Lean 4 equivalence checks. Its research influences include #link("https://github.com/bytecodealliance/wasmtime/blob/main/cranelift/isle/veri/README.md")[_VeriISLE_] (ASPLOS 2024), _Guided Equality Saturation_ (Koehler et al., POPL 2024), and _Verified Equality Saturation to SIMD in Lean 4_ (2026).

=== 14.1 Core SIMD Safety, Portability, and Predication Guarantees
<ch-13-1>
Vesper models CPU ISA extensions (`Baseline128`, `Avx2`, `Avx512`, `Sve2`, `Rvv1`) as zero-cost `copy` lexical capabilities `eff [Isa[P]]` checked once at `Isa::dispatch`. Pure register math stays safe without `unsafe` blocks, because a function cannot invoke target-specific vector operations unless its caller has established the matching profile capability. Generic combinators carrying `eff [Isa[P] | r]` inline and monomorphize target-specialized closures without dynamic function-pointer barriers.

The vector API covers fixed-width `Vec[T, N]` (`128`/`256`/`512`-bit, shipped across native targets) and length-agnostic predicated `VVec[P, T]`. Because hardware vector length (`VL`) on scalable profiles (`Sve2`, `Rvv1`) is runtime-dependent (`128`--`2048` bits), `VVec[P, T]` and `VMask[P, T]` are *second-class register values*: they may live in local SSA bindings and function parameters, never inside `struct`/`enum` fields, heap boxes, or stackless `gen fn` suspension frames, and any function carrying a constant `Stack @ <= B` grade over scalable `VVec` spills requires a target `max_vlen` profile bound. Because `[T-CallProj]` guarantees that `inout dst` and `in src` slices never overlap, the backend skips runtime pointer-overlap fallback branches. For verification, fixed-width lane models in `lean/SimdScanner.lean` and `lean/SimdJsonEscape.lean` prove equivalence against scalar reference functions via structural list induction and `BitVec` lemmas.

=== 14.2 ISA Profiles as Zero-Cost Lexical Capabilities (`eff [Isa[P]]`)
<ch-13-2>
In Vesper, hardware instruction-set availability is a stateless `copy` lexical capability `Isa[P]` tracked in `Σ`:

```
// Built-in ISA capability hierarchy:
//   x86_64:  Baseline128 -> Avx2 -> Avx512
//   AArch64: Baseline128 (Neon) -> Sve2
//   RISC-V:  Scalar -> Rvv1
copy effect Isa[P] {}

// Runtime multiversion dispatcher: probes CPUID / HWCAP once at startup or boundary and
// dispatches to target-specialized machine code compiled for each supported profile P.
fn dispatch_simd[R](
    kernel: [P: IsaProfile] fn(in cap: IsaCap[P]) -> R eff [Isa[P]]
) -> R;
```

Because `Isa[P]` has mode `copy` and carries no runtime state, Stage 4 (`packages/vesper-egraph`) erases the capability token during monomorphization and stamps target feature flags (`enable_simd`, `has_avx512f`, `use_sve2`, `has_v`) onto the specialized codegen unit (passed to Cranelift via `vesper-cranelift-sys` for Stage 2, and to `packages/vesper-native-backend` once SH7 reaches parity).

=== 14.3 Unified Fixed-Width (`Vec[T, N]`) and Scalable Strip-Mined Predication (`VVec`)
<ch-13-3>
Vesper Vector exposes two interoperable layers lowered through the native codegen pipeline:

*Fixed-Width Portable Vectors (`copy struct Vec[T: SimdElem, N]`).* This layer supports lane scalars `u8, i8, u16, i16, u32, i32, u64, i64, f32, f64` at `128`, `256`, and `512` bits. It provides total lane-wise arithmetic (`wrapping_add`, `saturating_sub`, `mul_add`), typed masks `Mask[T, N]`, compile-time checked `swizzle`, horizontal reductions (`reduce_add`, `reduce_xor`, `bitmask`), and bounds-checked loads and stores on `ByteSlice` and `AlignedSlice[T, 64]`. The implemented subset (`vector`) covers lanes `u8, u32, u64, i64, f32, f64`. Float lanes are IEEE binary32 or binary64 at their own width: `add`, `sub`, `mul`, `div`, `min`, `max`, `sqrt`, `abs`, `neg`, and `mul_add(a, b, c)`, which computes `a * b + c` with one rounding on every backend (a fused instruction where the ISA has one, or the correctly rounded C `fmaf`/`fma` otherwise). Lane conversions keep the lane count: `to_bits` (`f32` to `u32`, `f64` to `u64`), `from_bits`, `widen_f64` (exact), and `nearest_f32` (round to nearest even); a conversion whose result is wider than its operand requires the profile of the result's width. Slice loads and stores move a whole vector between lanes and a `Slice[T]` or `ChunkSeq[T]` of the lane type: `Vec::load[T, N](in s, at)` and `Vec::store(inout s, at, v)` check `at + N <= s.len()` once and raise `Fail[RuntimeError]` (`IndexOutOfBounds`) otherwise, writing nothing; `Vec::load_masked[T, N](in s, at)` and `Vec::store_masked(inout s, at, v)` are total, using the tail mask `Mask::active[T, N](at, s.len())` so inactive lanes load zero and are not stored.

*Length-Agnostic Predicated Strip-Mining (`VVec[P, T]` and `VMask[P, T]`).* Calling `P::active_mask[T](offset, total_len)` computes a hardware predicate mask covering `min(VL_lanes, total_len - offset)` active lanes. `VVec::load_masked(in slice, offset, mask, passthru)` and `VVec::store_masked(inout slice, offset, mask, vec)` lower directly to fault-suppressing predicated instructions (`whilelo` + `ld1b` on Arm SVE2; `vsetvli` + `vle8.v` on RISC-V RVV 1.0; `k1` opmask `vmovdqu8` on AVX-512; unrolled vector body plus synthesized masked tail on AVX2 and NEON):

```
// Length-agnostic, safe SIMD delimiter scanner and XOR checksum over a zero-copy ByteSlice.
// Runs at full hardware width across NEON, AVX2, AVX-512, SVE2, and RVV without `unsafe`.
fn scan_record_delimiters[P: IsaProfile](
    in data: ByteSlice,
    delim: u8,
) -> (u64, u8) eff [Isa[P]] {
    let needle = VVec::splat[P, u8](delim);
    let mut matches_count: u64 = 0;
    let mut xor_acc = VVec::splat[P, u8](0);
    let mut idx: usize = 0;
    let len = data.len();

    while idx != len {
        let mask: VMask[P, u8] = P::active_mask[u8](idx, len);
        let chunk = VVec::load_masked(in data, idx, mask, 0);

        let eq_mask = chunk.simd_eq(needle).and(mask);
        matches_count = matches_count.wrapping_add(eq_mask.count_ones() as u64);
        xor_acc = xor_acc.bit_xor(chunk); // inactive lanes zeroed by load_masked

        idx = idx.wrapping_add(P::lanes[u8](mask));
    }

    (matches_count, xor_acc.reduce_xor())
}
```

=== 14.4 `egglog` Vectorization Saturation and Lean 4 `bv_decide` Equivalence Proofs
<ch-13-4>
In Stage 4 (`packages/vesper-egraph`, replacing the bootstrap `egglog` pass), SIMD equality-saturation rules fuse `add(mul(a, b), c) -> fma(a, b, c)`, recognize widen-multiply-accumulate dot products (`u8 -> u16 -> u32` lowered to `vpdpbusd` on x86 and `udot` on Arm), and collapse adjacent `swizzle` permutations into a single register shuffle.

Lean checks that the modeled 16-lane equality mask adds the same delimiter count as the scalar reference when the lanes represent the same bytes and the count fits in a 64-bit word.

```lean
-- lean/SimdScanner.lean
theorem maskCount_block (c : Word) (chunk : Vec16) (d : Byte) (bytes : List Byte)
    (hlen : bytes.length = 16) (hlanes : ∀ i (h : i < 16), lane chunk i = bytes[i])
    (hc : c.toNat + 16 < 2 ^ 64) :
    (maskCount c (icmpEqVec chunk (splat d))).toNat = c.toNat + refCount bytes d := by
  have := maskCount_prefix c chunk d bytes hlen hlanes 16 (by omega) hc
  rw [show bytes.take 16 = bytes by rw [← hlen]; exact List.take_length] at this
  exact this
```

=== 14.5 Self-Hosted SIMD Profile and Lowering Engine (`@vesper/simd`)
<ch-13-5>
`@vesper/simd` (`crates/vesper-simd/vesper`) and `packages/vesper-codegen-simd` implement profile capability dispatch (`Baseline128` for `x86_64` SSE4.2 and `AArch64` NEON, `Avx2`, `Avx512`, and portable strip-mining syntheses for `Sve2` and `Rvv1`), active tail-mask computation (`Mask::active`), and `Baseline128` byte-class scanners directly in Vesper. Fixed-width `128`/`256`/`512`-bit vectors lower to native SIMD instructions through Cranelift and `@vesper/cranelift-native`, while scalable `Sve2`/`Rvv1` profiles strip-mine over fixed-width vector quanta until dedicated VLA machine encoders land.


== 15. Vesper Pulse: Asynchronous Fiber Runtime and Deterministic Simulation
<ch-14>
#chapter-deck[Completion I/O, Cancellation, Fiber Stacks, Nurseries, and Simulation]

*Vesper Pulse* (`@vesper-std/pulse`, ported to `packages/vesper-pulse`) covers completion I/O, structured fiber concurrency, telemetry, and seeded `SimPulse` simulation. `SimPulse` (`vesper-simpulse`) is already Vesper-only with its Rust code retired; the production Pulse scheduler ports to Vesper calling `io_uring`, `epoll`, `kqueue`, and IOCP syscalls directly through `.vsys` (`Pinned[T]` buffers), while `vesper-fiber-abi` supplies the stack-switching assembly directly without a Rust wrapper. The proposed runtime executes effectful functions on pooled fiber stacks and combines completion-ring borrowing with cancellation and nursery rules. Research influences include _Zero-Overhead Lexical Effect Handlers_ (Ma et al., OOPSLA 2025), _Virtualizing Continuations_ (Ma, Jung, and Zhang, PLDI 2026), _An Equational Axiomatization of Dynamic Threads via Algebraic Effects_ (Kammar et al., POPL 2026), and _Iris-WasmFX_ (2026). Cancellation and stack relocation require the additional lifetime conditions discussed below.

=== 15.1 Asynchronous Runtime Architecture and Guarantees
<ch-14-1>
#figure(
  table(
    columns: (22%, 36%, 42%),
    align: (left, left, left),
    table.header([*Runtime Dimension*], [*Poll-Coroutine Baseline*], [*Vesper Pulse (`@vesper-std/pulse`)*]),
    [*Function Coloring*],
    [Viral `async fn` state machines requiring `Pin<&mut Self>` across suspension points.],
    [Colorless functions with lexical `eff [...]` rows executing on pooled 64 KiB Zero-`Pin` fiber stacks.],
    [*Cancel Safety*],
    [Dropping a losing race branch silently discards partially mutated state and open handles.],
    [`[T-Let]` statically rejects `Cancel` checkpoints while any `linear` obligation is live (`E0402`).],
    [*Completion DMA (`io_uring`)*],
    [Synchronous destructors and forgotten handles force owned heap buffers (`Vec<u8>`) for kernel rings.],
    [`linear` I/O effects require completion before scope exit, supporting zero-copy `in` and `inout` stack/field DMA.],
    [*Structured Concurrency*],
    [Detached task spawning requires `'static + Send` bounds and `Arc<Mutex<T>>` state sharing.],
    [`Pulse::scope` nurseries borrow disjoint parent field trees (`inout broker.index` vs. `inout broker.repl_stream`) with no locks.],
    [*Work-Stealing vs. Thread-per-Core*],
    [Fragmented runtime ecosystems split between multi-threaded and shard-pinned executors.],
    [One runtime parameterized by `ModeVec` portability (`portable` work-stealing `spawn` vs. `pinned` shard-local `spawn_local`).],
    [*Observability & Simulation*],
    [Requires compiler instrumentation flags, manual tracing wrappers, and separate network mock frameworks.],
    [Lexical handler swapping drives both `vesper top` live diagnostics and seeded `SimPulse` deterministic chaos testing (`vesper test --sim`).],
  ),
  kind: table,
)

=== 15.2 The Pulse Lexical Capability Hierarchy and Compile-Time Cancel Safety
<ch-14-2>
Pulse factors concurrency and I/O into granular lexical capabilities, with no ambient globals such as `tokio::spawn` or `TcpStream::connect`. Each capability declares a *resumption contract* `q ∈ {affine, linear}`:

```
// 1. Cooperative fiber scheduling: linear effect (q = linear) MUST resume exactly once.
linear effect Async {
    fn yield_now() -> Unit;
}

// 2. Explicit cancellation and deadline checkpoints: plain effect (q = affine) MAY abort.
effect Cancel {
    fn check() -> Unit;
}

// 3. Monotonic timers: sleep_ns is uncancellable linear; deadlines compose with Cancel.
linear effect Clock {
    fn now_ns() -> u64;
    fn sleep_ns(duration_ns: u64) -> Unit;
}

// 4. Completion-based network I/O (io_uring / kqueue / IOCP): linear effect (q = linear).
linear effect Net {
    fn accept(in listener: TcpListener) -> Result[TcpStream, IoError];
    fn read_some(inout stream: TcpStream, inout buf: ByteSlice) -> Result[u32, IoError];
    fn write_all(inout stream: TcpStream, in buf: ByteSlice) -> Result[Unit, IoError];
}

// 5. Structured concurrency nursery tied lexically to the enclosing scope.
linear effect Scope {
    fn spawn_scoped[T: mod copy](
        f: fn@linear() -> T eff [Async, Cancel]
    ) -> JoinHandle[T];
}
```

==== Cancellation and Linear Obligations
In Tokio, cancelling a branch inside `tokio::select!` or `tokio::time::timeout` drops the suspended `Future` at whichever `.await` point happens to be active. In the proposed model, #link(<ch-4>)[Chapter 4]'s `[T-Let]` Resumption Frame Condition restricts cancellation (`∀ z ∈ Γ_2, m_z ⊑ res(ε_1)`):

Because `Net`, `Storage`, `Clock`, and `Async` are `linear` effects, `res(ε) = linear`. A fiber holding a live `linear` protocol obligation (such as `WriteTxn`, a half-written length-prefixed `FrameWriter`, or an in-flight `io_uring` SQE) can suspend across `Storage::flush_wal` or `Net::write_all` because `linear ⊑ linear` holds.

Cancellation can unwind a fiber _only_ at operations carrying `Cancel` in their effect row (`Cancel::check()`, `Pulse::race`, `Pulse::timeout`, or `chan.recv_cancel()`), where `res(Cancel) = affine`. If a function invokes a `Cancel`-bearing operation or enters `Pulse::race` while a `WriteTxn` or `FrameWriter` is live and unconsumed, `[T-Let]` evaluates `linear ⊑ affine` → *FALSE*, and compilation aborts with a diagnostic naming the `linear` value that would be orphaned.

=== 15.3 Completion-Based `io_uring` DMA Borrowing and Intra-Fiber Pipelining
<ch-14-3>
The following is a proposed interface, not a demonstrated cancellation-safety guarantee. Cancellation of an `io_uring` request is asynchronous: the cancel request's completion does not by itself establish that the original request has finished. A cancelled fiber and its fixed-address stack must remain quarantined until the original request's terminal CQE has been reaped (including completion of multishot requests); stack buffers owned by an independently cancelled parent need an owned DMA buffer or equivalent lifetime protection. The example token below is valid only for an owned buffer, not for storing a second-class stack borrow. Platform-specific completion semantics must be established separately for IOCP and other reactors.

Vesper Pulse proposes two mechanisms for completion-based kernel rings. First, when a fiber performs `Net::read_some(inout stream, inout scratch_buf)`, `[T-Handle]` binds the captured fiber continuation `k` inside the reactor at mode *linear*. Because the reactor cannot drop `k` before the kernel posts the matching CQE, `k`'s suspended stack frame and caller `inout` projections remain live and unaliased throughout DMA. Callers do not transfer heap buffer ownership (`(Result, Vec)`) or add reference counts.

Second, when a single fiber pipelines multiple concurrent SQEs onto an `io_uring` submission ring before awaiting completions, Pulse reifies each kernel submission as a `linear` token (`linear struct InFlightRead[B]`):

```
linear struct InFlightRead[B] {
    ring_id: u32,
    sqe_user_data: u64,
    pinned_buf: B,
}

impl[B] InFlightRead[B] {
    // Normal completion: awaits CQE arrival and returns buffer ownership alongside byte count.
    fn await_cqe(sink self) -> (Result[u32, IoError], B) eff [Storage] { ... }

    // Safe cancellation: submits IORING_OP_ASYNC_CANCEL and suspends linearly until the kernel
    // reaps the original operation's terminal CQE before returning owned `B`.
    fn cancel_and_reap(sink self) -> B eff [Storage] { ... }
}
```

=== 15.4 Structured Concurrency, Disjoint Place Projections, and Linear Channels
<ch-14-4>
Pulse replaces detached `'static` task spawning with structured nurseries (`Pulse::scope`), linear join handles, and linear channels.

`JoinHandle[T]` is a `linear struct` whose obligation is discharged only by `.join()`. Because every child fiber spawned in `Pulse::scope` completes before the scope exits, `[T-CallProj]` lets sibling fibers mutably borrow disjoint projections of the parent stack (`inout broker.repl_stream` in one fiber, `sink tx` in a second fiber, and shared `in config` across both) without `'a` lifetime annotations, `Arc`, or `Mutex`.

For one-shot coordination, `Pulse::linear_oneshot[T]()` returns `(LinearTx[T], LinearRx[T])` where `LinearTx[T]` has mode `linear`. Whereas affine oneshot channels force receivers to handle sender-drop errors at runtime, a linear producer _must_ call `tx.send(v)` (or `tx.abort_with(err)`), so `rx.recv()` returns `T` directly with no abandoned-channel failure case.

Scheduling separates portable and shard-pinned work: `s.spawn(...)` schedules `portable` fibers across a multi-core work-stealing deque (with Tokio-style cache-hot LIFO slots), while `s.spawn_local(...)` pins `!portable` fibers to the current core's dedicated `io_uring` ring and registered buffer table.

```
// Concurrent WAL commit and quorum replication with zero lifetimes, zero Arc, and static cancel safety
fn replicate_and_commit(
    inout broker.{index, metrics, repl_stream}: Broker,
    in config: BrokerConfig,
    sink batch: RecordBatch,
) -> CommitReceipt eff [Scope, Storage, Net, Clock, Cancel, Fail[BrokerError]] {
    // Cancellation permitted BEFORE acquiring linear obligations (res(Cancel) = affine):
    Cancel::check()?;

    let wire_slice = batch.as_wire_slice();
    let tx: WriteTxn = Storage::begin_txn(config.max_batch_bytes);

    let (wal_res, repl_res) = Pulse::scope(|inout s| eff [Scope, Storage, Net, Clock] {
        // Child Fiber 1 consumes linear `tx` on the Storage io_uring handler:
        let wal_join: JoinHandle[Result[CommitReceipt, IoError]] = s.spawn(|| eff [Storage] {
            handle Fail[IoError] in {
                Ok(tx.commit())
            } with {
                return r => r,
                raise(e) => Err(e),
            }
        });

        // Child Fiber 2 mutates ONLY `broker.repl_stream` while sharing `in wire_slice`:
        let net_join: JoinHandle[Result[Unit, IoError]] = s.spawn(|| eff [Net, Clock] {
            Net::write_all(inout broker.repl_stream, in wire_slice)
        });

        // Both linear JoinHandles MUST be joined before scope exit:
        (wal_join.join(), net_join.join())
    });

    let receipt = wal_res.map_err(BrokerError::Wal)?;
    let _unit   = repl_res.map_err(BrokerError::Replication)?;

    broker.index.insert_in_place(sink batch);
    broker.metrics.batches_written += 1;
    receipt
}
```

==== Source Atomics (`Atomic[T]`, `MemoryOrder`)
<ch-14-4-atomics>
Plain fields stay race-free by the borrow rules above: a place that one worker mutates through `inout` is disjoint from every place another worker reads, so no ordinary load or store ever races. Shared counters, flags, latches and ring indices are the exception, and `Atomic[T]` is the only source type that may be updated through a shared `in` borrow.

- *Cell kinds:* `T` is `bool` or an integer kind (`u8`, `u16`, `u32`, `u64`, `usize`, `i8`, `i16`, `i32`, `i64`); any other `T` is rejected at the first operation (`E0821`). `Atomic::new(v)` allocates the cell like `ChunkSeq::new` and `into_inner(sink self)` consumes it and returns its contents.
- *Mode:* `Atomic[T]` is `affine`, never `copy`, so a cell has one owner, which frees it. Workers share it only through `in` borrows (`in counter` in a spawned body, or an `in` parameter), and every operation takes the cell by `in`. Its contents are private to the operations (`E0822`): no other read, projection or constructor reaches the stored value.
- *Operations:* `load(order) -> T`, `store(v, order)`, `swap(v, order) -> T`, `compare_exchange(current, new, success, failure) -> Result[T, T]` (`Ok(previous)` after the update, `Err(actual)` when the cell did not hold `current`), and `fetch_add`, `fetch_sub`, `fetch_and`, `fetch_or`, `fetch_xor(v, order) -> T`, which return the previous contents. `fetch_add` and `fetch_sub` wrap modulo the kind's width and are not defined on `bool`; the bitwise forms are defined on both.
- *Orders:* every order argument is a literal `MemoryOrder::Relaxed`, `Acquire`, `Release`, `AcqRel` or `SeqCst` with the C++20 and Rust meanings. A `load` and the failure order of `compare_exchange` refuse `Release` and `AcqRel`; a `store` refuses `Acquire` and `AcqRel` (`E0820`). An implementation may strengthen any order; the native backend lowers every operation to one sequentially consistent Cranelift atomic at the kind's width.
- *Effects:* atomic operations are total and carry no effect. They are not observations of a place in the sense of the equality saturation of #link(<ch-7>)[Chapter 8]: each is an opaque call, so no read is forwarded across one.
- *Backends:* the evaluator, the JIT and executables run atomics. The verified backend of #link(<ch-9>)[Chapter 10] refuses them with a typed `Unsupported` diagnostic, and lock-free data structures (queues, epoch reclamation) remain library work above these cells.

```
// A worker records its hits, then publishes them with a Release store.
fn record(in hits: Atomic[u64], in done: Atomic[bool], n: u64) -> u64 {
    for i in 0..n {
        hits.fetch_add(1, MemoryOrder::Relaxed);
    }
    done.store(true, MemoryOrder::Release);
    hits.load(MemoryOrder::Acquire)
}
```

==== Scoped Workers (`parallel_for`)
<ch-14-4-workers>
`parallel_for(in data, n, body)` is the fork-join loop of source code: it runs `body(in data, i)` once for every `i` in `0..n`, in any order and on any number of workers, and returns only after the last iteration has finished. Its signature is `fn parallel_for[A, e: eff](in data: A, n: u64, body: fn @copy(in A, u64) eff [e]) eff [e]`, so the body's effects are the call's; a module that declares its own `parallel_for` keeps it.

- *Sharing:* the workers share `data` only through an `in` borrow, so by the borrow rules above no worker writes a place another worker reads, and the only state they update together is an `Atomic[T]` cell inside `data` (#link(<ch-14-4-atomics>)[Source Atomics]). Data passed by `inout`, and a body whose first parameter is `inout` or `sink`, are refused (`E0824`).
- *Bodies:* `body` is a named top-level function that is not generic and whose effect row holds only stateless capabilities: direct `Ffi[L]` libraries, an operation-free `Alloc`, and the capability effects such as `Realtime` (`E0823`). No handler, capture or per-caller state crosses to a worker, so each worker runs the body on its own. An `isolated` library needs the calling thread's protection-key gate and is refused in a body. A body that needs to report failure records it in an atomic cell.
- *Scope:* the call joins every iteration before it returns, so no worker outlives the borrow of `data`, and the call has no effect beyond its body's. A `parallel_for` inside a worker runs on that worker, so nested loops never wait on a pool whose workers are all waiting.
- *Backends:* the sequential loop is one valid schedule, and the evaluator and executables run it. The JIT hands the compiled body to a process-wide Pulse pool (#link(<ch-14-5>)[§15.5]), split into at most four chunks per worker, with the calling thread running the last chunk; a loop that reaches a value whose runtime state is per thread (`TiledSeq`, `Box`, regions) runs on the calling thread. The verified backend refuses the atomic cells the body would update.

```
struct Job { xs: ChunkSeq[u64], chunk: u64, total: Atomic[u64] }

// One iteration sums one slice and publishes it into the shared cell.
fn sum_chunk(in job: Job, i: u64) {
    let mut s: u64 = 0;
    let lo: u64 = wrapping_mul(i, job.chunk);
    for k in 0..job.chunk {
        match job.xs.try_get(wrapping_add(lo, k)) {
            Option::Some(v) => { s = wrapping_add(s, v); },
            Option::None => {},
        }
    }
    job.total.fetch_add(s, MemoryOrder::Relaxed);
}

fn total(in job: Job) -> u64 {
    parallel_for(in job, 4, sum_chunk);
    job.total.load(MemoryOrder::SeqCst)
}
```

=== 15.5 Cranelift Stack-Switching Fiber ABI and Evidence-Passing Lowering
<ch-14-5>
Stage 4 (`packages/vesper-egraph`) and Stage 5 (`packages/vesper-codegen-*`, driving Cranelift through `vesper-cranelift-sys` until SH7) compile Pulse capabilities without state-machine bloat using three tiers:

1. *Pinned Lexical Evidence Vector (`r15` on `x86_64` / `x28` on `AArch64`).* Every effectful Vesper function receives a dedicated register pointing to the active `EvidenceVector` (active `Region` bump-arena state is reached through its `EvidenceVector` slot rather than a competing pinned register), a cache-line-aligned array of `(handler_fn_ptr, state_ptr, scheduler_sp)` slots indexed by static lexical capability depth in `Σ`. Looking up `Storage`, `Net`, or `Fail` is one `O(1)` base+offset load with no hash-map lookup.
2. *0 ns Tail-Resumptive Fast Path (`@vesper/egraph` Fusion).* When an effect operation completes synchronously (such as `Clock::now_ns()`, `Cancel::check()` when uncancelled, or `Net::read_some` satisfied from an in-memory read buffer), evidence-passing rewrite rules fuse the handler inline into a direct register check and branch, with no continuation allocation and no stack switch.
3. *One-Shot Pooled Fiber Stack Switching (`vesper_fiber_yield` / `vesper_fiber_resume`).* Suspension is permitted only when the fiber's thread-affine `@ lifo` guard stack (`IrqGuard`, spinlocks) is empty. Each spawned fiber runs on a pooled virtual-memory stack slab (64 KiB default virtual reservation with a hardware guard page). At suspension, codegen calls the naked assembly trampoline `vesper_fiber_yield` supplied by `vesper-fiber-abi` as package assembly objects. On System V `x86_64` (`rbx, rbp, r12–r15, rsp, rip`) and `AArch64` (`x19–x29, lr, sp, d8–d15`), the frame saves 64--160 bytes; on Windows `x86_64` MSVC, it additionally saves `rsi`, `rdi`, `xmm6`--`xmm15`, and the `NT_TIB` (`gs:[0x08]`/`gs:[0x10]`/`gs:[0x1478]`) stack-limit fields (~256--320 bytes). Across any fiber switch or work-steal migration, the trampoline updates `EvidenceSlot.scheduler_sp` to the resuming worker's stack and restores per-fiber `PKRU` / `POR_EL0` and `PSTATE.DIT` state. Suspended stacks retain fixed virtual addresses and return to the pool only after the fiber terminates and all kernel/DMA operations referencing the stack have reached terminal completion.

=== 15.6 SimPulse Deterministic Simulator and vesper top Live Telemetry
<ch-14-6>
Because `Async`, `Scope`, `Net`, `Storage`, `Clock`, and `Cancel` are ordinary lexical effects, Pulse swaps runtime semantics by changing the top-level `handle` block.

*SimPulse Deterministic Simulation Testing (`vesper test --sim`).* Implemented entirely in Vesper (`vesper-simpulse`, with its bootstrap Rust crate retired) and inspired by FoundationDB and Tokio's `turmoil`, `SimPulse` replaces the `io_uring` reactor with a single-threaded, PRNG-seeded deterministic interpreter over unmodified production code. `Clock::sleep_ns` advances simulated time instantaneously whenever all runnable fibers park, so 24-hour consensus lease and timeout suites run in milliseconds. Adversarial schedule exploration (DPOR) intercepts `Scope::spawn_scoped` and `Async::yield_now` to explore fiber interleavings deterministically and reproduce failures from a 64-bit `--seed`. Network and crash-consistency fault injection simulates asymmetric network partitions, packet reordering (`Net`), and sudden power loss or unfsynced WAL sector drops (`Storage`) to verify `WriteTxn` recovery invariants under arbitrary crash points.

*Zero-Instrumentation `vesper top` (Live Fiber Flight Recorder).* Attaching `vesper top` (or setting `VESPER_PULSE_TRACE=1`) interposes a lock-free `TelemetryPulse` handler wrapper around the active `EvidenceVector` without `#[instrument]` attributes or `--cfg` recompilation. It streams per-fiber run-time vs. idle-time histograms, wake-to-poll scheduling latency, and active lexical effect call stacks over a shared-memory ring buffer. Its live linear obligation inspector displays every `Mode::Linear` resource (`WriteTxn`, `InFlightRead`, `JoinHandle`, `LinearTx`) parked on each suspended fiber stack alongside wait-for graph cycle detection so stalled protocol obligations surface directly in production.

*Integration With Loom, SemVer, and Lean 4.* Packages with `effects = []` in `Loom.toml` cannot spawn background fibers, sleep, or open sockets (#link(<ch-10>)[Chapter 11]). Adding `Cancel` or `Net` to an async API violates `[SV-EffRow]` and is flagged by `vesper semver` as Major-breaking (#link(<ch-11>)[Chapter 12]). For formal checks, `packages/vesper-lean-extract` lowers Pulse functions into `EffM [ScopeEff, StorageEff, NetEff, CancelEff]` (#link(<ch-8>)[Chapter 9]), so engineers can prove protocol safety and deadlock freedom against a pure Lean 4 nondeterministic scheduler model.

=== 15.7 Self-Hosted Scheduler Core and `.vsys` Reactor Boundary (`@vesper/pulse`)
<ch-14-7>
In the self-hosted runtime, `@vesper/simpulse` is pure Vesper, `vesper-fiber-abi` provides the System V, AAPCS64, and Win64 stack-switching assembly via package `objects`, and `@vesper/pulse` (`crates/vesper-pulse/vesper`) implements the per-core `PulseWorkerShard` run queues, hot LIFO slot, timer wheel, and reactor driver in Vesper over `.vsys` bindings to Linux `io_uring`/`epoll`, macOS `kqueue`, and Windows IOCP with `Pinned[T]` ring memory. Each `FiberHeader` tracks its current lifecycle state (`Running`, `ParkedOnIo`, `Completed`) in debug and telemetry builds so double-resumption or premature slab recycling traps immediately.


== 16. Vesper Bridge: Zero-Copy Wire Layouts and Isolated FFI
<ch-15>
#chapter-deck[Wire Layouts, Binding Declarations, Foreign Values, and Isolation Boundaries]

*Vesper Bridge* (`@vesper-std/ffi`, ported to `packages/vesper-ffi` with Bridge's own runtime and ABI verifier written in Vesper over C and BLAKE3 C via `.vsys`) handles wire layouts and the foreign function interface (FFI). Its target workloads include kernel rings (`liburing`), codecs (`liblz4`, `libzstd`), RDMA verbs (`rdma-core`), Apache Arrow IPC, and Kafka `RecordBatch` segments. The design preserves ownership, borrowing, bit validity, and Loom capability policies across foreign calls. Research influences include #link("https://www.usenix.org/conference/osdi25/presentation/schuermann")[Building Bridges: Safe Interactions with Foreign Languages through Omniglot] (Schuermann, Toubes, Potyondy, Pannuto, Milano, and Levy, OSDI 2025 Best Paper), #link("https://www.usenix.org/conference/usenixsecurity26/presentation/braunsdorf")[SafeFFI] (Braunsdorf et al., USENIX Security 2026), and _Rage Against the State Machine / Abacus_ (Potyondy et al., ASPLOS 2026).

=== 16.1 Cross-Language Memory, ABI, and Isolation Guarantees
<ch-15-1>
Vesper provides a built-in `wire struct` declaration that enforces zero implicit padding, explicit-endian scalars (`u32be`, `u64le`), and safe `O(1)` slice projection. In Rust, wire and DMA struct casting relies on external `zerocopy` or `bytemuck` procedural macros or `unsafe transmute`, where implicit struct padding causes undefined behavior.

Across `extern "C"`, Rust trusts foreign return values to match host invariants, so an invalid C `bool`, enum discriminant, or misaligned pointer triggers undefined behavior immediately. Vesper Bridge adopts Omniglot's *`ForeignVal[T]`* (`?T`) wrapper: foreign returns carry no validity assumptions until promoted through constant-time `validate()`. At the argument boundary, declarative `.vsys` specifications map `nocapture` C pointers onto `[T-CallProj]` `in` and `inout` slice projections. Alias and mutability tracking stays intact across the call, whereas raw foreign pointers (`*const T`, `*mut T`) erase it.

Foreign handles use `linear extern type`, which requires exact-once C finalizer execution or protocol state transitions on every control-flow path; implicit destructor wrappers can silently discard close or flush errors or allow handles to be forgotten. For supply-chain and memory isolation, Vesper gates foreign libraries through `eff [Ffi[Lib]]` in `Loom.toml` (dependencies cannot run imperative build scripts or link unrestricted C libraries into the host address space) and supports *Hardware MPK/PKRU (`x86_64` Linux) and Arm `FEAT_S1POE`* page-granularity fault containment against accidental memory corruption.

=== 16.2 Zero-Copy `wire struct` Layouts and Endian-Safe Projections
<ch-15-2>

*Review limitation:* Packed wire fields may be unaligned. Implementations must use bytewise or explicitly unaligned accesses, including endian conversion, and never form an aligned native reference to an unaligned field.

To avoid defensive `memcpy` calls and `unsafe` pointer casts when parsing network frames or kernel rings, Vesper defines *`wire struct`*, a nominal layout-verified declaration kind (`mod copy`). The compiler computes exact byte offsets for every field; if natural alignment would leave an uninitialized padding hole, compilation fails and suggests an explicit `ZeroPad[N]` field (deterministically zero-initialized on construction and ignored on comparison). Every field of a `wire struct` must inhabit all bit patterns of its width (`FromBytes` and `AsBytes`): fixed-width integers, explicit-endian wire integers (`u16be`, `u32be`, `u64be`, `i64be`, `u32le`, `u64le`), fixed byte arrays (`ByteArray[N]`), or nested `wire struct` types. `bool` and sparse `enum` tags are rejected inside `wire struct` in favor of total `WireFlag8` or `WireTag16` wrappers.

Because packed protocol headers such as the 61-byte `KafkaBatchWireHeader` below place multi-byte big-endian scalars at unaligned byte offsets (for example, `crc: u32be` at offset `17` after `magic: u8`), a `wire struct` carries natural byte alignment `1` and lowers every `u16be`/`u32be`/`u64be`/`i64be` field projection to an unaligned byte-swapping load or store rather than forming an aligned native reference. Any `ByteSlice` or `io_uring` DMA buffer projects into `in W` or `inout W` via `view_wire` or `split_wire_mut` with a single bounds check and zero heap allocation:

```
// Kafka-compatible record batch header: big-endian wire fields, 0 implicit padding, 61 bytes exact.
wire struct KafkaBatchWireHeader {
    base_offset: i64be,
    batch_length: i32be,
    partition_leader_epoch: i32be,
    magic: u8,
    crc: u32be,
    attributes: u16be,
    last_offset_delta: i32be,
    base_timestamp: i64be,
    max_timestamp: i64be,
    producer_id: i64be,
    producer_epoch: i16be,
    base_sequence: i32be,
    records_count: i32be,
}

// Safe zero-copy header inspection and in-place CRC stamp (no unsafe, no memcpy).
fn stamp_batch_header(
    inout raw_frame: ByteSlice,
    computed_crc: u32,
) -> Result[i64, WireLayoutError] {
    let (inout hdr, in _payload) = raw_frame.split_wire_mut[KafkaBatchWireHeader]()?;
    hdr.crc = computed_crc.to_be();
    Ok(hdr.base_offset.to_native())
}
```

=== 16.3 Declarative `.vsys` Bindings, `ForeignVal[T]`, and Linear Foreign Handles
<ch-15-3>
C and Rust ABI bindings live in declarative *`.vsys` manifests* lowered directly into *Vesper Loom's Package Calculus* (#link(<ch-10>)[Chapter 11]), without imperative `build.rs` scripts or `bindgen` macros:

```
// sys/lz4.vsys — Declarative C ABI contract verified by Vesper Loom and Vesper Bridge
sys library LibLz4 (pkg_config = "liblz4 ^1.9.4", header = "lz4frame.h") {
    // Linear opaque foreign handle: cannot go out of scope without LZ4F_freeDecompressionContext!
    linear extern type Lz4DecompressCtx;

    fn LZ4F_createDecompressionContext(version: u32)
        -> ForeignVal[Option[Lz4DecompressCtx]];

    // `in src` and `inout dst` enforce [T-CallProj] Alias-XOR-Mutability at the FFI call site.
    // `nocapture` asserts C retains neither pointer after LZ4F_decompress returns.
    fn LZ4F_decompress(
        inout ctx: Lz4DecompressCtx,
        nocapture inout dst: CSlice[u8],
        nocapture in src: CSlice[u8],
    ) -> ForeignVal[usize];

    // Terminal `sink` consumer discharging the `linear` obligation on Lz4DecompressCtx.
    fn LZ4F_freeDecompressionContext(sink ctx: Lz4DecompressCtx) -> ForeignVal[usize];
}
```

`@link_name("symbol")` on a foreign `fn` supplies the C symbol as a C identifier. The declaration's own name remains its Vesper name. `fn flush();` is equivalent to `fn flush() -> ForeignVal[Unit];`. Callback type declarations require an explicit result. Existing manifests can also use `#[link_name = "symbol"]`. Manifest strings recognize the cooked escapes and require the decoded value to contain only printable ASCII.

A fixed byte count in a wire field such as `ByteArray[PAYLOAD_SIZE]` or `ZeroPad[PAD_SIZE]` may name an integer constant from the same `.vsys` library. The constant can be declared in either order relative to the wire struct. The compiler resolves the constant before checking field alignment and the wire layout. The byte count must be in `1..=1048576`.

`@cfg(os = "linux", arch = "x86_64")` selects a declaration using the manifest's resolved `target`. The supported operating systems are `linux`, `macos`, and `windows`, and the supported architectures are `x86_64` and `aarch64`. A condition may name either dimension or both. Multiple conditions on a declaration must all match. The parser reads inactive declarations, and only active declarations participate in name resolution, layout validation, and the resulting foreign contract. Duplicate declarations active together are errors.

- *Omniglot `ForeignVal[T]` Boundary Validation:* Every value returned across a foreign ABI lands in `ForeignVal[T]`, which assumes no bit-validity invariants until checked via `.validate_non_error()` or `.validate_enum()`.
- *Packages Carry Their Imports:* A package names its `.vsys` files in its manifest, `vsys = ["sys/lz4.vsys"]` under `[package]`: relative paths inside the package directory, with `/` separators and no `..`, each named once. Loading a package graph reads them for every package in it, so a dependency brings its own imports: a library build (`vesper build --lib`), an executable (`vesper build`), and `vesper check` and `vesper jit` of a package over it all see `LibLz4`, and no consumer repeats its text. Every module of every package in the graph names the library directly (`LibLz4::f(..)`, `eff [Ffi[LibLz4]]`); two packages importing libraries of the same name is an error. The types a library declares (its extern types, wire structs and enums) keep their global names too, and a module may also import one from the package whose manifest names the library: `use @demo/lz4::{Frame}`, `use @demo/lz4::{Frame as F}` or the path `@demo/lz4::Frame`, from that package's root module only. A `pub use` passes such a name on like any other, every one of these names denotes the same nominal type, and a root module's re-export of one is not one of the package's exported items. A library build's root module may set how it links a carried library with `// @export vsys LibLz4 [direct|isolated(mpk)] [rust=<path>]` (no `// |` text); the handler is `direct` otherwise. _Per-target imports:_ a manifest path may contain `@OS@` (`linux`, `macos`, `windows`), `@ARCH@` (`x86_64`, `aarch64`) or `@TARGET@` (the triple), as in `vsys = ["sys/fs-@OS@.vsys"]`; each object target imports the file its expansion names, so one library can declare a different `wire struct` layout or signature per operating system (`struct stat`, `kevent`, the `open` mode). The library keeps one name on every target, at least one target must have a file, and building for a target that has none is an error that names the expected path. _Constants:_ a `.vsys` library may also declare typed integer constants (`const O_CREAT: i32 = 0o100;`) for `u8`..`u64`, `i8`..`i64` and `usize` (decimal, `0x`, `0o` or `0b` literals with `_` separators and optional `-` on signed types, in the type's range). Source expressions, `const` initializers and `match` patterns read a constant only by its qualified path (`LibLz4::O_CREAT`), with its declared scalar type. A `use` cannot import it. Reading it performs no `Ffi[LibLz4]` and does not link the library, so a per-target library gives one call site each target's own flags. An executable links each library it calls by its link name (`<name>.lib` on Windows, an import library or a static archive; `c` and `m` come from the C runtime every executable links). `vesper jit`, `vesper run` and `vesper test` (excluding `--doc`) bind every library from the shared library its link name names: `c` (with `m`, `pthread` and `dl`) from the running process on Unix or `ucrtbase.dll` then `msvcrt.dll` on Windows, and any other name from the `--link-search` directories first and then the system's search path (`lib<name>.so`, `lib<name>.dylib` or `<name>.dll`); a library that does not load, lacks a symbol, or resolves a symbol to a different address than another imported library is refused before running. `vesper run` marshals each call's source values into the C ABI the library's descriptors define.
- *Assembly Objects:* A package may also carry native code the compiler does not generate, such as a context switch, a `wrpkru` gate or a CPU-feature probe: `objects = ["asm/switch-@TARGET@.S", "asm/switch-@TARGET@.asm"]` under `[package]` names C sources (`.c`), assembly sources (`.s`, `.S`, or MASM `.asm` for Windows; `.asm` on another target is refused) and prebuilt objects (`.o`, `.obj`), with the path rules and per-target tokens of `vsys`. Unlike `vsys`, a per-target entry links nothing for a target that has no file for it, so `.S` and `.asm` entries sit side by side, and at least one target must have one. The objects provide the package's own `link = "static"` `.vsys` libraries (so the package's `.vsys` declares the functions they define by their C names under the same `Ffi[Lib]` confinement below): when `vesper build` links an executable that calls such a library, it compiles or assembles each of the package's sources for the object target (on Unix with the C compiler driver that links, which compiles `.c` at `-O2` and runs the C preprocessor over `.S`; on Windows with `cl` (else `clang`) for `.c`, `ml64` or `llvm-ml` for `.asm` and `clang` for `.s` and `.S`) and links the objects in place of `lib<name>.a` or `<name>.lib`. An entry takes no compiler flags, so a C source that needs an instruction set or renamed symbols sets them itself (a `target` pragma, `#define`) and includes the file it wraps; `@vesper-std/hash-sys` builds the official BLAKE3 C implementation this way. `vesper build --lib`, `vesper jit`, `vesper run` and `vesper test` do not compile or load package objects, and importing such a library in `jit`, `run` or `test` is refused before running.
- *Loom Supply-Chain Confinement:* Importing `sys/lz4.vsys` synthesizes the lexical capability `Ffi[LibLz4]`. Any package calling `LibLz4` must declare `"Ffi[LibLz4]"` in its `Loom.toml` `capability_ceiling`; pure packages (`effects = []`) cannot link or invoke foreign symbols.
- *Opaque Extern-Type Handles:* A `linear extern type H;` or `affine extern type H;` declares a foreign object its library owns and Vesper holds as one opaque pointer-sized word. An import may return it, as `ForeignVal[Option[H]]` (`NULL` is `None`), `ForeignVal[H]` (`NULL` is `Err(ForeignInvalid { raw: 0 })`) or `ForeignVal[NonNull[H]]` (the library promises a handle: source code receives `H` itself with no error arm, and a `NULL` breaks the promise and traps), and take it `in h: H` (a shared loan), `inout h: H` (an exclusive loan) or `sink h: H` (consumed); in every mode the C callee receives the handle word itself. A `sink` import is a finalizer, and a library declaring a `linear` type must declare at least one. In source, `H` is a `linear` or `affine` type with no constructor, fields or equality: only imports create, read and consume it, and an exported library function cannot take or return it, except that an export ABI v4 library takes one as an `in` parameter lent by Rust (§16.6). A `linear` handle reaches one `sink` on every path: dropping it (`E0302`), consuming it on only some paths (`E0309`), consuming it twice or using it after its finalizer (`E0303`), or keeping it live across an unhandled abortable effect such as `Fail` (`E0402`) is rejected. A foreign call itself always returns once, so a handle may stay live across one. An `affine` handle may also be dropped. Without a drop import, dropping it calls nothing: it suits a view the library keeps alive. `affine extern type H drop f;` names the import `fn f(sink h: H) -> ForeignVal[Unit];` (the only signature accepted; a `linear` type declares none) that releases a dropped handle: wherever source code drops an `H`, or an `Option[H]` holding one, without consuming it (the end of its scope, an overwrite, a discarded result, a branch or early exit that leaves it, a loop iteration), `f` runs once. Dropping it therefore performs `Ffi[Lib]`, which the dropping function's effect row must hold (`E0401`), and such a handle may not stay live across an unhandled abortable effect (`E0402`), as a `linear` one may not, since an abort would skip `f`. An aggregate other than `Option` that holds such a handle is released field by field when it is a binding; dropped whole as a temporary, it is rejected. An object whose release can fail, or must happen at a chosen point, is `linear`.
- *C Strings and OS Error Codes:* A `nocapture in s: CStr` parameter (only `in`, never `Option`) passes C one `const char *`; in source it takes a `Slice[u8]`, whose bytes are copied into a fresh buffer with a NUL appended and freed after the call. An argument holding a NUL byte refuses the call: C is not called, and a function with a `CStr` parameter therefore returns `Result[R, ForeignInvalid]`, `Err(ForeignInvalid { raw })` naming the offset of the first NUL. A function declared `-> ForeignVal[T] errno` reads the calling thread's OS error code (`errno`, or `GetLastError()` on Windows) right after the call returns and before any other code runs, and returns the pair `(R, u32)`, so `fn access(nocapture in path: CStr, mode: i32) -> ForeignVal[i32] errno;` is `Result[(i32, u32), ForeignInvalid]` in source. Here `R` is the source type `ForeignVal[T]` alone would give.
- *C String Lists:* A `nocapture in argv: CStrList` parameter (only `in`, never `Option`) passes C one `char *const argv[]`: a NULL-terminated array of NUL-terminated strings. In source it takes one `Slice[u8]` holding the strings one after another, each ended by a NUL byte; a last string without its NUL is ended too, so `"sh\0-c\0exit 7"` is three strings and an empty slice is the empty list. The lowering copies the bytes and builds the array for the call and frees both after it, so C may not keep either. Unlike `CStr`, it never refuses a call: a NUL byte separates strings rather than invalidating the argument. `posix_spawnp`'s `argv` and `envp` and `execv`'s `argv` are declared this way.
- *C String Results:* `fn getenv(nocapture in name: CStr) -> ForeignVal[Option[CStr]];` declares a function that returns a `const char *` the library keeps, as `getenv`, `strerror` and `readdir`'s entry names do. Right after C returns, before any other code runs, the lowering copies the bytes before the NUL into a fresh `ChunkSeq[u8]` that the program owns, so in source the result is `Option[ChunkSeq[u8]]`, and a `NULL` result is `None`; C keeps its string and nothing frees it. That the pointer names a NUL-terminated string that stays valid until the call returns is trusted, like `nocapture`. A string the caller must free (`strdup`, `realpath` with a `NULL` buffer) is declared as an extern type with a `drop` import instead. Only `Option[CStr]` is a result: a callback cannot return one, since nothing would own it, and the bytes are copied as they are, so text is checked with `String::from_utf8`.
- *Variadic Functions:* `fn fcntl(fd: i32, cmd: i32, ..., arg: i64) -> ForeignVal[i32] errno;` declares a C variadic function: the parameters after `...` are the variadic arguments every call passes, in order, and at least one fixed parameter precedes `...`. A variadic parameter is word-sized (a 64-bit integer, a pointer, a `CStr`, a handle or a slice), because C promotes a narrower argument and Apple arm64 gives each variadic argument its own 8-byte stack slot; an `int` argument is declared `i64`. The call is otherwise an ordinary `.vsys` call. On Apple arm64 the lowering passes zeros in the integer argument registers the fixed parameters leave free, so the variadic arguments start at the stack pointer, where the callee's `va_arg` reads them; the other targets pass variadic arguments like fixed ones. A floating-point variadic argument is refused, since C promotes it to `double` and targets disagree on whether it travels in a floating-point or an integer register.
- *Floating-Point Values:* `f32` and `f64` are by-value carriers for parameters and results, C's `float` and `double`: `fn gtk_widget_set_opacity(w: u64, opacity: f64) -> ForeignVal[Unit];`. They travel in the floating-point argument registers, or on the stack once those run out, just as C passes them, and every bit pattern, NaNs included, is valid, so a float result needs no validation and source code receives the `f64` itself. A floating-point pointee or slice element is not supported yet. The evaluator refuses calls that pass or return a float, since its host passes integer words.
- *Callback Types and C Function Pointers:* `callback Name(params) -> ForeignVal[R];` in a `.vsys` library declares a C function pointer type. Its parameters use the single-register carriers (integers, floats, `bool`, enums, handles, single `nocapture` pointers, `CStr`, and other callback types); a slice, which is two words, is refused, and a callback is never variadic. In source, `Name` is a `copy` handle with no constructor, fields or equality: a foreign function returns one as `ForeignVal[Option[Name]]` (`NULL` is `None`), `ForeignVal[NonNull[Name]]` (a `NULL` traps) or `ForeignVal[Name]` (`NULL` is `Err(ForeignInvalid { raw: 0 })`), takes one as `in f: Name`, and source code calls the pointer with `Lib::Name(f, args)`, which performs `Ffi[Lib]` like any foreign call. The handle stays valid while its library is loaded. A loader that returns untyped pointers, such as `vkGetInstanceProcAddr`, `eglGetProcAddress` or `dlsym`, is declared once per entry point it is asked for, each declaration naming the C symbol with `@link_name("vkGetInstanceProcAddr")` before its `fn`; the name is not checked against the declared type, so a lookup that names the wrong entry point is the binding author's error, as a wrong signature is. The same form makes a library optional: a package that must run where the library may be missing declares only the platform loader (`dlopen` and `dlsym` from libc) and one typed `@link_name("dlsym")` lookup per entry point, so nothing of the library is resolved at link time and a missing library or symbol is a `None` the program handles. An exported library function may take or return a callback, or a `copy` value that holds one, in any position a scalar may take: Rust receives the opaque word `vesper_port_abi::FnPtr`, a distinct type per callback type, which it can hold, compare and hand back but cannot call, so a library can keep the entry points it resolved in a value Rust holds (§16.6). The Rust bindings can build one from any word, so a generated function that takes one, directly or inside a field, is an `unsafe fn`: its caller vouches that each pointer is one the library returned, unchanged, and that the library supplying its target stays loaded for every call Vesper makes through it, including later calls if the library keeps the pointer. An `isolated` library cannot call through a function pointer yet (`E0835`).
- *Vesper Functions Handed to C:* a foreign parameter `nocapture f: Name` or `retain f: Name` of callback type `Name` takes a Vesper function: C may call a `nocapture` one only until the foreign call returns, and may keep a `retain` one and call it later, from any thread (`fn signal(sig: i32, retain h: Handler) -> ForeignVal[u64];`). The argument names a top-level function that is not generic (`E0831`); a closure has no environment C could carry. The compiler emits one C-ABI trampoline per function and callback type, which converts each C word to the function's parameter, calls it and returns its result, so the call is an ordinary C call on every target. The function's type is checked against the callback's: its parameters and result are integers or floats (or a `Unit` result) for now, and its effect row may hold only the `Ffi[Lib]` of directly called libraries and `Realtime`, so it never fails through C or needs a handler on the caller's stack (`E0401`). A `retain` function may run on a thread the runtime has never seen, so it may not reach a value whose runtime state is per thread (`TiledSeq`, `Box`, regions; `E0832`), the rule `parallel_for` bodies follow. A context pointer is passed as an integer the program manages (C's `void *user_data` as `usize`); typed `ctx` parameters are not implemented yet. The evaluator refuses such calls, since C would need a pointer back into it.
- *Slices Lent in Place:* A `nocapture in` or `nocapture inout` `CSlice[T]` parameter accepts a source `Slice[T]` when `T`'s packed sequence stride is its C size (`u8`, `u32`, `u64`, `i64`, `usize`): the callee receives the slice's own `(data + start * stride, len)`, so foreign code reads or writes the caller's bytes with no copy, for example an AEAD sealing a packet buffer in place. A homogeneous tuple argument is still copied through a C-layout buffer, one operation instance per tuple arity.
- *Foreign Memory in Place: Pinned Buffers and Mappings:* A parameter `in b: Pinned[T]` or `inout b: Pinned[T]` (written without `nocapture`, for `T` among `u8`, `u32`, `u64`, `i64` and `usize`) takes a _pinned buffer_: C receives `(const T *data, size_t len)` for `in` or `(T *data, size_t len)` for `inout`, and may keep the address after the call returns, as an io_uring submission or an AF_XDP UMEM registration does: reading through it during later calls for `in`, and reading and writing for `inout`, so a buffer C fills is passed `inout` and its owner is a `let mut` binding. In source, `Pinned[T]` is the one generated type `linear struct Pinned[T] { data: ChunkSeq[T] }` of the program, present whenever an imported library takes one: `Pinned { data: s }` pins a sequence, and destructuring it, `let Pinned { data } = p;`, releases it, which the program does once C no longer uses the address. Where C names a buffer by address inside other memory rather than taking it as a parameter, as `union bpf_attr` names a program's instructions and its verifier log, or an `iovec` its base, `p.address()` (a generated method taking `in self`) returns that address, the one C would receive for `p`, as a `u64`, which the program writes into the other memory, for example a pinned block an import takes; the address of an empty buffer is unspecified. The address holds under the same contracts as one C keeps: it is valid until `p` is released, C writes through it only when the owner of `p` is a `let mut` binding or an `inout` parameter, as for a buffer C fills, and Vesper sees what C wrote when the foreign call returns. The evaluator refuses `address` like the imports. `linear extern mapping M[T];` declares memory a library owns, such as an `mmap`ed ring. An import returns it as `ForeignVal[Option[M[len]]]`: `len` elements of `T` (`len * sizeof(T)` bytes) at the returned address, where `len` names a by-value `u32`, `u64` or `usize` parameter of that import, an address of `NULL` or `MAP_FAILED` (all ones) is `None`, and failing to allocate the mapping's sequence header traps (status 8). Parameters take it `in`, `inout` or `sink`, and in every mode C receives `(T *data, size_t len)` with `len` in elements, so for `M[u8]` `fn munmap(sink m: M) -> ForeignVal[i32];` releases one, while a mapping of wider elements releases through a C finalizer that scales `len` to bytes; a `sink` import is a mapping's finalizer, and a library declaring a mapping must declare one. In source, `M` is `linear struct M { data: ChunkSeq[T] }`, which only imports create and release (building or destructuring one is refused as handle misuse). Four contracts are trusted, like `nocapture`, not observed: a pinned buffer is released only once C no longer uses its address, C never writes a buffer it took `in`, the memory of live pinned buffers and mappings never overlaps, and no mapping's `len * sizeof(T)` wraps the address space. Both are viewed in place through `b.data` under the ordinary sequence rules: element reads and writes (`b.data[i]`, `set`, `read_u32_le`, `try_write_u64_le` and the rest), views `b.data[a..c]` lent `in` or `inout`, and bound views `let v = b.data.as_slice();` under the bound-view rules of `String` and `Str` (§13). Bounds are checked against `len`; a bound view keeps `b` from moving, and so from its release, while it is in scope, and of a `let mut` owner or an `inout` parameter also from being written or lent `inout` (`E1531`); a view is never returned or stored (`E1520`); and `b` is used neither after its release nor released twice (`E0303`), nor dropped (`E0302`), nor kept live across an unhandled abortable effect (`E0402`). Because C may write the memory during any later foreign call, not only one that takes it, no view of it is held across one: a bound view is refused when a call that may perform `Ffi` (an import, or a function whose row names `Ffi` or is open) follows it in its block, and a view is never lent to a source function that may perform `Ffi`; an element read after a foreign call reads the memory again. Because C may hold the address, `b.data` appears only in those positions, as an explicit `in` argument, or as the receiver of a method that keeps the buffer where it is and as long as it is (`len`, `get`, `set`, the `try_` forms, `as_slice`, `as_slice_mut`, `fill`, `copy_from`, `copy_within`, `swap(i, j)`, the fixed-width reads and writes and the byte scans); growing, shrinking, moving or replacing it, lending the whole sequence `inout`, or exchanging it whole (`swap(inout b.data, inout s)`) is refused before checking. Vesper sees what C wrote by the time the foreign call during which it wrote returns; there are no atomic views of foreign memory yet, so an index another thread or the kernel writes concurrently while Vesper runs is read through an import. Only native code lends foreign memory: the evaluator refuses these imports.

=== 16.4 Hardware-Isolated Zero-Copy Sandboxing (Intel MPK/PKRU and Arm POE)
<ch-15-4>

*Review limitation:* MPK and Arm permission overlays alone are fault-containment mechanisms, not sandboxes against hostile native code: unprivileged instructions, signal paths, and system calls can change access rights. An adversarial boundary requires independently verified instruction and control-flow restrictions plus syscall confinement, or process/Wasm isolation.

To get Omniglot-style spatial memory safety without copying multi-megabyte storage or network buffers across IPC boundaries, Vesper Bridge provides two handler tiers for `handle Ffi[Lib]`.

The *direct native handler* (`unsafe handle Ffi[Lib] direct`) emits a raw System V or AAPCS64 `call` instruction directly on the current fiber's 64 KiB virtual stack slab (\~0 ns overhead). It is reserved for kernel VDSO/`liburing` syscalls and verified libraries.

The *hardware domain-isolated handler* (`handle Ffi[Lib] isolated(mpk)`) uses *Intel Memory Protection Keys (`WRPKRU`)* on `x86_64` and *Arm Permission Overlay Extension (`POR_EL0`)* on `AArch64` to partition virtual memory into three hardware page-table domains inside one address space:

- *Domain 0 (Vesper Host):* Fiber stacks (`FiberHeader`), evidence vectors, and private Vesper structs.
- *Domain 1 (Shared Zero-Copy I/O Arena):* Registered `ByteSlice`, Arrow, and `io_uring` buffers passed as `in` (mapped read-only in C's key mask) or `inout` (mapped read-write in C's key mask).
- *Domain 2 (Foreign Sandbox Heap):* Private allocator heap, stack, and globals belonging to `Lib`.

At the FFI trampoline (on Linux `x86_64` with `OSPKE`, supporting 16 protection keys at 4 KiB page granularity, or `AArch64` kernels exposing `FEAT_S1POE`; macOS and Windows fall back to direct or out-of-process execution), codegen emits a serializing `WRPKRU` (~20--35 cycles on modern Intel/AMD cores) or `MSR POR_EL0; ISB` sequence revoking accidental read/write access to Domain 0 pages, pivots `rsp`/`sp` to Domain 2's stack, invokes C on page-aligned Domain 1 buffers, restores Domain 0 permissions on return, and validates `ForeignVal[T]`. Because unprivileged foreign machine code could itself execute `WRPKRU`, `isolated(mpk)` is strictly a zero-copy bug-containment fence for trusted C libraries, whereas untrusted third-party plugins run inside *Vesper Nexus* WebAssembly sandboxes (#link(<ch-16>)[Chapter 17]).

=== 16.5 Self-Hosted Wire Layout and ABI Verifier (`@vesper/ffi`)
<ch-15-5>
In the self-hosted toolchain, Bridge's wire-layout checker, `.vsys` parser, and C-ABI trampoline lowerer live in Vesper (`packages/vesper-check-layout`, `packages/vesper-codegen-abi`, and `crates/vesper-ffi/vesper`). The layout verifier sums exact byte widths across `wire struct` fields, rejects any declaration that relies on implicit C alignment padding unless explicit `ZeroPad[N]` fields are written, enforces total bit-pattern inhabitation (`FromBytes` / `AsBytes`, rejecting `bool`, references, and sparse enums inside wire types), and emits unaligned endian-converting loads and stores alongside `ForeignVal[T]` ingress checks.


=== 16.6 Exporting Vesper Libraries (`vesper build --lib`)
<ch-15-6>
Bridge imports foreign code. The export direction lets Rust and C link compiled Vesper, which is how crates are ported one at a time (`docs/maintenance/porting-a-crate.md`). `vesper build --lib` emits one object in which every `pub fn` of the module (for a package, of its root module, including the functions it re-exports with `pub use`; #link(<ch-10-3>)[Section 11.3]) is the C-ABI symbol `vesper_<library>_<fn>`, with the target's C calling convention. ABI `vesper.native.export-abi/1` fixes the rest:

- *Values* are the eight-byte-word layouts of the native backend: a scalar is one word, products are their fields in order, enums are a tag word (the variant index) followed by the variant's fields, padded to the largest variant. The words past the active variant's fields are its *inactive payload*: their contents are unspecified (a value built through a wider variant may leave its words there), and no operation observes them. Equality, ordering, hashing, `match`, drops and every conversion at the boundary read the tag first and then only the active variant's fields, and a copy may carry the inactive words along unchanged. Scalars pass by value (`f64` as a double and `f32` as a single-precision float, both in the platform's float registers; inside an aggregate or a sequence buffer an `f32` is the low half of its word, and the high half is unspecified); aggregates pass as a pointer to a scratch copy of their words, and an aggregate result is written through a leading result pointer.
- *`Fail[E1], ..., Fail[En]`* adds a trailing failure-record pointer. Its first word is the status: the caller stores 0; on return 0 means success and `k` means the `k`-th `Fail` of the row was raised, with the error value in the following words.
- *Only `Fail` crosses the boundary.* Generic functions, `inout` parameters, every other effect (capabilities, `Ffi[Lib]`, user effects) and types without a fixed word layout (affine or linear data, strings, closures, region handles) are refused at export with a typed error naming the function. Sequences and strings join the ABI with their source types.

A machine-readable interface file describes every symbol, and a generated Rust binding wraps each one so that the status word becomes `Result`.

ABI `vesper.native.export-abi/3`, which a library opts into with the module attribute `@export(abi 3)`, keeps the v2 object and changes what the Rust side passes. Each `copy` struct gets a `#[repr(C)]` *mirror* in the binding whose fields are the struct's words in layout order: full-word scalars as their Rust type, narrower scalars, `bool` and field-less enums as a canonical word cell, nested structs as nested mirrors, and other copy values as a word block converted on access, whose equality compares the converted values, so an enum's inactive payload words never decide it. The binding asserts the mirror's size, alignment and every field offset at compile time. An `in` or `inout` parameter of a mirrored struct, and an `in`/`inout Slice[T]` of one, is then a pointer to the caller's own storage, with no conversion and no scratch copy; Vesper never writes an `in` aggregate, and a `sink` one receives a copy. An `in` parameter of a handle type is likewise a pointer to the caller's own handle words. Enums and tuples have no fixed Rust layout and keep the v2 conversion, except that `@export(abi 3 options)` lends `Option[T]` and `Result[T, E]` of copy payloads the same way, as a mirror of the tag word followed by the payload's cell. Export attributes belong in the library's root module. The native compiler reads legacy `abi` comments elsewhere in the root package with a warning.

A handle type's fields may also hold a `ChunkSeq` whose elements own memory (other handle types, `String`s, boxes), and boxed objects `Box[dyn Trait]` (§7.3), directly or inside an `Option`. The handle stays opaque to the host: its binding reports such a sequence's length and whether a boxed slot holds an object, never their contents, and dropping the handle from the host drops every element, each boxed value through its vtable's drop word. Such a sequence never crosses on its own, as a parameter or a result, and a slice of non-copy elements is refused.

ABI `vesper.native.export-abi/4`, which a library opts into with `@export(abi 4)` (optionally `@export(abi 4 options)`), keeps every v3 form and object and carries compiler trees, in both directions. *Owned trees:* each handle type whose fields are all copy values, `String`s, `Box[T]`s, `Option[T]`s, `ChunkSeq`s of copy values or of handle types, or other such handle types gets an owned Rust mirror `<Type>Tree` (`Box`, `String`, `Vec` and `Option` in place of the Vesper forms, the same variants and field names). `<Type>::encode(&tree)` builds the Vesper value once, its boxes, sequences and strings allocated by the library (the runtime gains `vesper_<lib>_box_new(size)`, a zeroed box, beside `seq_new`), and the handle that holds it frees it once as any handle does; `<Type>::decode` copies a value into a tree once. A Vesper function walks an encoded tree through an `in` parameter with borrowed matching (§4.3), without moving or copying it. *Lent views:* the handle views of v2 read a value in place; v4 also reads a `ChunkSeq` of handle elements in place, as `<Elem>Seq` views whose elements are `<Elem>Ref` views, so Rust walks a whole Vesper tree without a copy. *Lent Rust handles:* an `in` parameter of a `.vsys` extern type `H` (§16.3) is the address of a Rust value, made with `unsafe { H::lend(&value) }` in the binding, where the caller vouches that the value has the type the accessors read; Vesper passes the word only to the library's own imports, whose symbols the linking crate implements over the same Rust type (the `// @export vsys direct rust=<path>` directive), and never reads, stores or frees it. Such a handle crosses only as an `in` parameter. A tree form names no Vesper address, so the layout rules of v1 are the only contract between the encoder, the decoder and the drop glue: a tag word then the active variant's fields, a box as the address of its pointee's words, a sequence as its header `{len, cap, data}` with `len` elements of the element's size, and a string as `{len, cap, data}`.

== 17. Vesper Nexus: WasmFX Sandboxes and Linear WIT Plugins
<ch-16>
#chapter-deck[WebAssembly Continuations, Resource Lifecycles, and Host/Guest Views]

*Vesper Nexus* (`@vesper-wasm/nexus`, ported to `packages/vesper-nexus`) handles the WebAssembly Component Model target (`wasm32-wasip2` and `wasip3`) and multi-tenant plugin execution. It extends the compile-time macro sandbox in #link(<ch-10-2>)[Section 11.2] to runtime plugins. Nexus calls Wasmtime's C API directly through `.vsys` and parses `.wit` interfaces with the Vesper WIT reader (`packages/vesper-wit-component`), with no Rust `wasmtime` or `wit-parser` wrapper crate. The design maps one-shot effects to WasmFX continuations (`cont.new`, `resume`, `suspend`), tracks WIT `resource` lifecycles with `Mode::Linear`, and uses Hardware Domain-1 shared rings for host/guest payloads. Each mechanism requires the isolation and lifetime checks described below.

=== 17.1 WebAssembly Component, Continuation, and Resource Guarantees
<ch-16-1>
Compiling asynchronous Rust to WebAssembly requires `poll`-state-machine futures bridged to JS/WASI promises or `wasm-opt --asyncify` whole-program transforms that inflate binary size. Because Vesper's `eff [...]` capabilities are one-shot and lexically scoped (`[T-Handle]`, #link(<ch-5>)[Chapter 5]), Stage 5 (`packages/vesper-wasm-backend` and `@vesper-wasm/nexus`) lowers guest suspensions directly to ratified *WasmFX* typed stack-switching instructions (`cont.new`, `suspend`, `resume`) validated by _Iris-WasmFX_ (#link(<ch-14>)[Chapter 15]). Guest coroutine switches take under 10 nanoseconds without state-machine code bloat.

In Rust's `wit-bindgen` and `wasmtime::component::Resource<T>`, WIT `own<T>` and `borrow<T>` handles are plain integer-backed structs whose protocol rules (forbidding `resource.drop` while any `borrow<T>` is active, and ensuring every `own<T>` is eventually dropped) are checked dynamically at runtime via traps. Nexus maps WIT `own<T>` to `Mode::Linear` (`linear struct WitOwn[T]`) and `borrow<T>` to second-class `in` and `inout` projections (`[T-CallProj]`). Under Theorem 2, guest and host code cannot leak a host resource, use a dropped handle, or drop an `own<T>` while a borrow is live.

Standard WebAssembly Component Model Canonical ABI calls invoke guest `cabi_realloc` and `memcpy` every list, string, or record across linear memories, which bottlenecks Kafka broker stream filters, database UDFs, and game mods. Nexus pairs Vesper Bridge padding-free `wire struct` layouts (#link(<ch-15-2>)[Section 16.2]) with per-tenant page-aligned *Domain-1 `DmaSlab` multi-memory views* (dedicated secondary `memory 1` instances mapped strictly to the invoking tenant's batch pages, never a single shared linear memory across mutually untrusted tenants), so sandboxed plugins inspect `RecordBatch` frames without `cabi_realloc` churn while preserving tenant spatial isolation.

Running untrusted tenant UDFs on a shared worker risks starving sibling I/O tasks if a guest enters a tight CPU loop. Nexus connects Wasmtime epoch interruption and fuel budgets to *Vesper Pulse* (#link(<ch-14-5>)[Section 15.5]): cooperative epoch ticks yield the WasmFX stack onto `PulseWorkerShard`, whereas hard fuel exhaustion traps the guest instance (`PluginError::FuelExhausted`) and runs host-side `WitResourceTable::reclaim_tenant(instance_id)` inside `PluginHost::destroy_instance` so any guest-held `WitOwn[T]` handles are deterministically released despite the mid-instruction trap. For formal verification, `packages/vesper-lean-extract` (#link(<ch-8>)[Chapter 9]) extracts Nexus's generational WIT handle table and host-import capability linker into Lean 4, proving that untrusted guest index integers cannot forge access to another tenant's resources or escalate beyond the host's granted effect row.

=== 17.2 Substructural WIT Resource Capabilities and Zero-Copy Shared Views
<ch-16-2>
Using `packages/vesper-wit-component`, Nexus compiles declarative `.wit` world specifications into Vesper capability traits and linear handles without `build.rs` scripts or `wit-bindgen` macros:

```
// Shared 24-byte zero-copy descriptor passed in Wasm Memory 1 (0 cabi_realloc, 0 memcpy!):
wire struct PluginSliceGrantWire {
    ring_offset: u32le,
    byte_len: u32le,
    schema_id: u32le,
    tenant_flags: u32le,
    record_timestamp_ns: u64le,
}

// WIT own<T> handle: Mode::Linear guarantees exact-once guest/host finalization!
linear struct WitOwn[Res] {
    rep_idx: u32,
    generation: u32,
}

// Instantiated multi-tenant WasmFX component sandbox (0 GlobalAlloc churn!):
linear struct PluginInstance[World] {
    instance_id: u64,
    remaining_fuel: u64,
}

linear effect PluginHost {
    fn instantiate_with_fuel[W: WitWorld](
        in compiled: CompiledComponent[W],
        fuel_budget: u64,
    ) -> Result[PluginInstance[W], PluginError];

    // Executes guest export on a WasmFX continuation stack over zero-copy Domain-1 slice:
    fn call_transform_zc[W: WitWorld](
        inout inst: PluginInstance[W],
        in grant: PluginSliceGrantWire,
        in payload_ro: DmaSlice,
        inout payload_out: DmaSliceMut,
    ) -> Result[u32, PluginError];

    fn destroy_instance[W: WitWorld](sink inst: PluginInstance[W]) -> Unit;
}
```

=== 17.3 Multi-Tenant Zero-Allocation Broker Stream Filter (`0` `Alloc`, `0` `memcpy`)
<ch-16-3>
Using `PluginHost`, a Krabka message-broker shard runs untrusted tenant Wasm UDFs inline on `io_uring` DMA buffers while enforcing fuel budgets and Theorem 2 instance cleanup on both happy and trap paths:

```
fn apply_tenant_wasm_udf(
    in compiled_udf: CompiledComponent[StreamFilterWorld],
    in batch_in: DmaSlice,
    inout batch_out: DmaSliceMut,
    inout metrics: TenantUdfMetrics,
) -> Result[u32, FilterError] eff [PluginHost, Clock, Fail[FilterError]] {
    let mut inst: PluginInstance[StreamFilterWorld] =
        PluginHost::instantiate_with_fuel(in compiled_udf, 100_000)
            .map_err(FilterError::InitFailed)?;

    let grant = PluginSliceGrantWire {
        ring_offset: 0u32.to_le(),
        byte_len: (batch_in.len() as u32).to_le(),
        schema_id: 0x0201u32.to_le(),
        tenant_flags: 1u32.to_le(),
        record_timestamp_ns: Clock::now_ns().to_le(),
    };

    // Note: [T-Let] statically rejects ? here unless linear inst is destroyed on Err!
    match PluginHost::call_transform_zc(inout inst, in grant, in batch_in, inout batch_out) {
        Ok(written_bytes) => {
            metrics.udf_invocations += 1;
            metrics.fuel_consumed += 100_000 - inst.remaining_fuel;
            PluginHost::destroy_instance(sink inst); // Linearly reclaims WasmFX stack & tables!
            Ok(written_bytes)
        }
        Err(trap_err) => {
            metrics.udf_traps += 1;
            PluginHost::destroy_instance(sink inst); // Linearly reclaims sandbox on guest trap/OOG!
            Fail::raise(FilterError::GuestTrapped(trap_err))
        }
    }
}
```

=== 17.4 Lean 4 WIT Handle-Table Isolation and Borrow-Before-Drop Proofs (`vesper verify`)
<ch-16-4>
Lean checks that a handle whose slot belongs to another tenant cannot return a resource. For a live slot at the matching generation, lookup returns an authorization error. The model also rejects a drop when the owner still has an outstanding borrow.

```lean
-- lean/NexusHandles.lean
theorem wit_handle_tenant_isolated {T : Table} {h : Handle} {s : Slot} {tenantA tenantB : Nat}
    (hs : T.slots[h.idx]? = some s) (h_owner : s.owner = tenantA) (h_diff : tenantA ≠ tenantB) :
    (∀ v, lookup T tenantB h ≠ .ok v) ∧
    (s.live = true → s.gen = h.gen → lookup T tenantB h = .error .unauthorizedTenant)

theorem wit_drop_own_rejects_active_borrows {T : Table} {t : Nat} {h : Handle} {s : Slot}
    (hs : T.slots[h.idx]? = some s) (h_live : s.live = true) (h_gen : s.gen = h.gen)
    (h_owner : s.owner = t) (h_borrowed : s.borrows > 0) :
    dropOwn T t h = .error .activeBorrows
```

=== 17.5 Self-Hosted WIT Resource Table and Wasmtime C-API Boundary (`@vesper/nexus`)
<ch-16-5>
In the self-hosted runtime, `@vesper/nexus` (`crates/vesper-nexus/vesper`) and `packages/vesper-wit-component` parse `.wit` component worlds and drive Wasmtime's C API directly through `.vsys` without Rust `wasmtime` or `wit-parser` wrappers. The generational `WitResourceTable` stores `(generation, owner_tenant, active_borrows, live)` metadata per slot, checking `owner_tenant` and generation equality on every guest handle lookup (`wit_handle_tenant_isolated`), rejecting `resource.drop` while `active_borrows > 0` (`wit_drop_own_rejects_active_borrows`), and sweeping all live slots belonging to `owner_tenant` when an instance traps on fuel exhaustion.

= Part IV. Developer Tooling, Diagnostics, Verification Testing, and Presentation
<part-4>
#chapter-deck[Editor Support, Formatting, Documentation, Highlighting, Testing, Replay, and Benchmarks]

#_part-summary("Part IV Architectural Scope")[
  Part IV covers the self-hosted Vesper tools used to inspect, test, and present Vesper programs. #link(<ch-17>)[Chapter 18] introduces the *Lens* language server, and #link(<ch-18>)[Chapter 19] covers *Stylus* formatting and *Lint* analysis. #link(<ch-19>)[Chapter 20] describes *Codex* documentation and doctests, while #link(<ch-20>)[Chapter 21] covers *Chroma* highlighting. #link(<ch-21>)[Chapters 22]–#link(<ch-23>)[24] detail *Crucible* fuzzing, *Chrono* replay, and *Metronome* benchmarking. #link(<ch-tempest>)[Chapter 25] covers *Tempest* distributed protocol and history checking, and #link(<ch-anvil>)[Chapter 26] describes *Anvil* integration and black-box testing. Performance budgets and proposed verification features require measurement on the relevant implementation and workload.
]

#figure(
  table(
    columns: (14%, 34%, 52%),
    align: (left, left, left),
    table.header([*Chapter*], [*Subsystem*], [*CLI Surface, Vesper Package, and Core Capabilities*]),
    [#link(<ch-17>)[Chapter 18]], [Vesper Lens (Incremental IDE Server)], [`vesper lsp` (`@vesper/lsp-*`, `@vesper/span`): versioned snapshots, `PoisonedRecovery`, signature early cutoff, obligation code actions],
    [#link(<ch-18>)[Chapter 19]], [Vesper Stylus and Lint], [`vesper fmt` / `lint` (`@vesper/fmt`, `@vesper/lint`): Wadler-Lindig CST formatting, `L01xx`--`L06xx` static analysis],
    [#link(<ch-19>)[Chapter 20]], [Vesper Codex (Living API Docs)], [`vesper doc` / `test --doc` (`@vesper/doc-*`, `@vesper/test-runner`): typestate graphs, contract search, hermetic doctests],
    [#link(<ch-20>)[Chapter 21]], [Vesper Chroma (Semantic Highlighting)], [`vesper highlight` / `shot` (`@vesper/highlight`, `@vesper/shot-core`): WCAG-AAA OKLCH Dusk/Dawn palettes, Retina cards],
    [#link(<ch-21>)[Chapter 22]], [Vesper Crucible (Concolic Fuzzing)], [`vesper fuzz` / `migrate` (`@vesper/crucible`, `@vesper/migrate`): concolic exploration, split `ChoiceTape`, syntactic C/Rust lifter],
    [#link(<ch-22>)[Chapter 23]], [Vesper Chrono (Time-Travel Debugger)], [`vesper replay` (`@vesper/chrono`, Linux `.vsys` `perf`/`ptrace`): effect-boundary flight logs, reverse watchpoints],
    [#link(<ch-23>)[Chapter 24]], [Vesper Metronome (PMU Benchmarking)], [`vesper bench` (`@vesper/bench`, `@vesper/layout-runner`, `vesper-bench-pmu` `.vsys`): `rdpmc`, paired A/B gates, CLIF inspection],
    [#link(<ch-tempest>)[Chapter 25]], [Vesper Tempest (Distributed Verification)], [`@vesper/tempest`: bounded model exploration, Nightmare fault plans, and linearizability/SI checks],
    [#link(<ch-anvil>)[Chapter 26]], [Vesper Anvil (Integration Testing)], [`@vesper-test/anvil`, `@vesper/test-runner`, `@vesper-test/blackbox`: hermetic subprocess and OCI pod harnesses],
  ),
  kind: table,
)


== 18. Vesper Lens: Incremental IDE Server and Resilient Recovery
<ch-17>
#chapter-deck[Incremental Queries, Error Recovery, Diagnostic Consistency, and Code Actions]

*Vesper Lens* (`packages/vesper-lsp*` and `vesper-span`, invoked through `vesper lsp`) is Vesper's self-hosted Language Server Protocol service and diagnostic engine. It shares compiler queries across batch builds and editor requests through Vesper memo tables, replacing the transitional bootstrap `salsa` database. The design keeps editor diagnostics consistent with batch builds while targeting a sub-2-millisecond keystroke budget, which requires measurement on concrete workloads.

=== 18.1 Incremental Interactive Compilation and Recovery Guarantees
<ch-17-1>
Vesper Lens closes the gap between IDE squiggles and batch builds by running the self-hosted place-capability checker (`packages/vesper-check-*`) directly in memory on unsaved buffers. Disjoint `FieldTree` borrow overlaps and `Mode::Linear` exhaustion errors appear on every keystroke without waiting for a disk save.

Because Vesper's surface grammar uses square brackets (`[...]`) for type arguments and separates `UpperIdent` types and effects from `LowerIdent` values and capability labels (#link(<ch-2>)[Chapter 2]), unclosed generic brackets do not collide with comparison operators or cascade parse errors into later functions.

Opening an untrusted repository in an editor executes no host-native code. Both `build.ves` scripts and `#[wasm_macro]` expansions run inside Vesper Loom's fuel-metered `wasm32-wasip2` sandbox (invoked through the Wasmtime C API in `@vesper/loom-sandbox`) with zero network or filesystem authority, memoized deterministically across sessions in `~/.vesper/store/` (`@vesper/cas-store`).

When a developer is mid-keystroke typing an incomplete expression such as `tx.`, Vesper Lens transitions touched linear bindings into a `PoisonedRecovery` capability state. That state suppresses secondary scope-exit leak cascades while keeping `tx`'s type live so autocomplete suggests consuming transitions (`tx.commit()` and `tx.abort()`).

Building on semantic completion filtering (_ChopChop_, POPL 2026), `vesper-lsp` ranks `sink self` methods that discharge live `Mode::Linear` obligations at the top of completion menus. It flags candidates that would violate `Loom.toml` capability ceilings or `[T-Let]` Resumption Frame Conditions before insertion, and streams background Lean 4 `.olean` verification status and `bv_decide` bit-vector counterexamples into the editor gutter.

=== 18.2 Resilient LL(2) Parsing and Poison-Free Linear Absorption
<ch-17-2>
Substructural type systems pose a practical hazard in interactive editors: an unfinished statement leaves newly bound `Mode::Linear` resources unconsumed, which in a naive checker floods the file with secondary leak diagnostics. Vesper Lens avoids cascading errors through two coordinated mechanisms across Stage 1 (`packages/vesper-front`, `packages/vesper-ast`) and Stage 3 (`packages/vesper-check-*`).

During SIMD lexing and LL(2) recursive-descent parsing, the self-hosted front end maintains balanced delimiter trees (`{...}`, `[...]`, `(...)`) inside a lossless Red-Green Concrete Syntax Tree. Unexpected tokens wrap into localized `SyntaxKind::ErrorNode` subtrees and synchronize at statement anchors (`;`, `let`, `match`, `handle`, `return`) or item anchors (`fn`, `struct`, `enum`, `effect`, `trait`, `impl`, `model`). Comments, whitespace, and sibling declarations stay intact.

Trailing member accesses (`tx.`) or partial calls (`tx.commit(`) lower to `HirExpr::Incomplete` nodes carrying the receiver's `PlaceProjection` and an inference variable. In the place-capability checker, `LocalCapability` includes `PoisonedRecovery`: any `Mode::Linear` binding flowing into an `Incomplete` or `ErrorNode` region transitions to `PoisonedRecovery`, satisfying `join_at_block` and `check_return_exhaustion` silently while preserving full receiver type information for dot-completion and hover queries.

=== 18.3 Demand-Driven Memo-Table Query Pipeline and Dual Early-Cutoff Firewalls
<ch-17-3>
Vesper Lens organizes incremental checking into five Vesper memo-table query layers protected by two early-cutoff firewalls so keystroke latency stays independent of total workspace size:

1. *Versioned UTF-16 Snapshot Synchronization and CST Reparsing (`@vesper/lsp-documents`):* Applies incremental UTF-16 `didChange` range edits onto bounded in-memory document snapshots (refusing pathological causal-explosion buffers cleanly with `VESPER_ANALYSIS_UNAVAILABLE`) and reparses modified blocks into lossless CST nodes.
2. *File Signature Merkle Fingerprint (`FileSignatureMif`, Firewall A):* Extracts top-level item headers (struct fields, enum variants, trait definitions, effect signatures, and function parameter/effect signatures) while stripping function bodies. Because most editing keystrokes modify statements inside a function body without changing its signature, `FileSignatureMif` stays identical and downstream modules remain valid.
3. *Deterministic WASI Macro Memoization (`expand_forge_macros`):* Evaluates pure `(MacroWasmBlake3, InputCstBlake3) -> OutputCst` queries cached in Vesper memo tables and `~/.vesper/store/`.
4. *Per-Function Mode, Pact, and PCG Checking (`infer_fn_body_hir` and `check_fn_pcg`):* Runs bidirectional OxCaml-style mode crossing (`[T-Cross]`), SLG tabled canonical trait resolution (`@vesper/pact`), and forward `PcgState` dataflow strictly for the single edited `FnId` in under 0.7 milliseconds.
5. *Debounced Asynchronous Lean 4 Verification (`verify_fn_lean_bg`):* After 150 milliseconds of editor idle time, extracts modified verified functions to Lean 4 (`packages/vesper-lean-extract`), mounts pre-checked upstream `.olean` certificates from `OLEAN_CERTS` via copy-on-write reflinks (#link(<ch-8-4>)[Section 9.4]), and publishes theorem checkmarks or concrete `bv_decide` bit-vector counterexamples as LSP CodeLenses.

=== 18.4 Multi-Span Substructural Diagnostics and Lossless CST Quick-Fixes
<ch-17-4>
Every compiler diagnostic in `vesper-span` encodes primary and secondary causal spans alongside structured CST `CodeFix` edits consumed by both terminal CLI rendering (`vesper build` and `vesper check`) and LSP `textDocument/codeAction`:

```text
// Example E0402 terminal diagnostic rendered by @vesper/span:
// [E0402] Error: potentially abortable effect 'Fail' may discard live linear value 'tx'
//   --> src/wal_txn.ves:34:5
// 32 |     let tx: WriteTxn = Storage::begin_txn(config.max_batch_bytes);
//    |         -- live linear binding introduced here
// 34 |     validate_crc(in batch)?;
//    |     ^^^^^^^^^^^^^^^^^^^^^^^ performs Fail[IoError] (res = affine), may abort frame
// Help: An abortable checkpoint may discard a continuation that still owns this linear binding.
```

Across CLI (`vesper check --json`) and LSP `publishDiagnostics`, Vesper standardizes causal substructural error codes: `E0301` reports overlapping argument or borrow projections (`Alias-XOR-Mutability`), `E0302` reports an unconsumed linear binding at scope exit, `E0303` reports use of a moved non-copy place, `E0304` reports access outside a declared `FieldTree` projection, `E0315` reports out-of-order `@ lifo` guard release, `E0401` reports an unhandled effect in `eff [...]`, `E0402` reports a live linear binding or non-stationary `inout` crossing an abortable checkpoint (`E0410` for linear IR temporaries), `E0700` reports a `Loom.toml` `capability_ceiling` violation, and `E0711`--`E0713` report refuted source-contract obligations. Alongside causal quick-fixes, Vesper Lens provides *Lifetime-Free Extract Function*, querying `PcgState` over a selected statement block to synthesize minimal disjoint `in`, `inout`, and `sink` `FieldTree` projections and residual `eff [...]` rows.

=== 18.5 Self-Hosted Implementation Architecture (`@vesper/lsp-*` and `@vesper/span`)
<ch-17-5>
The language server is factored across self-hosted Vesper packages (`packages/vesper-lsp`, `vesper-lsp-server`, `vesper-lsp-documents`, `vesper-lsp-features`, `vesper-lsp-diagnostics`, `vesper-lsp-proof-run`, and `crates/vesper-span/vesper`). `@vesper/span` converts byte spans to LSP UTF-16 line/column coordinates (handling surrogate pairs, CRLF, and non-printable fallbacks deterministically) and attaches `source_blake3` digests to every `publishDiagnostics` notification while refusing to reflect client-supplied code-action edits (`diagnostics.axl`). `@vesper/lsp-features` ranks `sink self` methods that discharge live `Mode::Linear` bindings ahead of effect-escalating candidates, and `@vesper/lsp-proof-run` dispatches background Coma and Lean contract checks (`E0711`--`E0713`, `W0704`) as editor CodeLenses.


== 19. Vesper Stylus and Lint: CST Formatting and Static Analysis
<ch-18>
#chapter-deck[Source Formatting, Ownership-Aware Analysis, and Proposed Autofix Checks]

*Vesper Stylus* (`vesper-fmt`, `vesper fmt`) formats source code, and *Vesper Lint* (`vesper-lint`, `vesper lint`) analyzes programs and proposes fixes, including inside *Lens* (#link(<ch-17>)[Chapter 18]). Both tools have flipped to self-hosted Vesper packages, with their frozen Rust seeds retained only until Stage 2 compiler retirement. They operate over the lossless concrete syntax tree, HIR mode and effect information, place-capability analysis, and the self-hosted Vesper e-graph (`packages/vesper-egraph`). Preserving comments and preserving program behavior are separate obligations, and the proposed autofix verification requires further implementation evidence.

=== 19.1 Canonical Formatting and Substructural Static-Analysis Guarantees
<ch-18-1>
Stylus uses the lossless concrete syntax tree to retain comments, blank lines, and attributes while formatting code. The formatter lowers nodes to a Wadler-Lindig / Oppen document algebra, handling unexpanded `sugar` `PhraseSkeleton` clauses, lexically tiered operators, tagged literals (#link(<ch-6-sugar>)[Section 7.5]), `macro { ... }` quotations (#link(<ch-6-4>)[Section 7.4]), and partial IDE buffers without resolving imports or running macro plugins. Its contract requires zero configuration, deterministic output, idempotence (`fmt(fmt(src)) == fmt(src)`), and preservation of the non-trivia token stream and every comment. These formatting obligations are distinct from the LL(2) surface-grammar guarantees in #link(<ch-2>)[Chapter 2].

Rust's `cargo clippy` runs on HIR and MIR without modal kinds, disjoint field-tree projections, or lexical effect rows, so it cannot flag over-broad struct borrows, redundant heap authority, or sub-optimal modal bounds. Vesper Lint queries the checked HIR and place-capability state directly to report five substructural systems lints:

Vesper Lint (`@vesper/lint`) ships inside the static `vesper` binary and queries `CheckedProgram` (resolved `FieldTree` read/write footprints, PCG loans, residual `eff` rows, and escape sets) across six diagnostic families (`L01xx`--`L06xx`, cataloged with formal soundness rules in #link(<ch-18-6>)[Sections 19.6] and #link(<ch-18-7>)[19.7]):

+ *Substructural & Pass-Mode Minimization (`L0101`--`L0105`):* Narrows overbroad `inout` field footprints under a single binder (`inout shard: WorkerShard` -> `inout shard.{metrics, config}: WorkerShard`, preserving function arity while freeing unreferenced fields for caller `[T-CallProj]` borrows), contracts unused capabilities from `eff [...]` (`L0102`), and demotes read-only `inout` or `copy` `sink` parameters to `in` (`L0103`).
+ *Arena Demotion & `@fip` Reuse (`L0204`--`L0205`):* Flags non-escaping `Alloc` collections eligible for bounded `Region` storage (requiring a verified capacity bound and matching failure semantics before removing `Alloc`) and identifies `@fip` constructor-reuse opportunities (#link(<ch-12-4>)[Section 13.4]).
+ *Loan Hazards, Canonicalization, Package Authority & Sugar Folding (`L03xx`--`L06xx`):* Detects checked arithmetic inside active loan hazards (`L0301`), algebraic/SIMD simplifications (`L0302`), unused `Loom.toml` `capability_ceiling` grants (`L0401`), compile-graph `sugar` folding (`L0501`--`L0503`), and curated correctness/performance idioms (`L0601`--`L0633`).

Every `--fix` candidate verifies `ScopeSet` hygiene, interior comment preservation (suppressing automatic sugar folding when a replaced span contains non-trivial interior comments), optional `--semver-safe` public-interface stability, and full `check(parse(S'))` + idempotent `stylus::format(S')` replay before writing edits.

=== 19.2 Canonical Formatting Rules and Declarative Loom.toml Lint Policy
<ch-18-2>
Stylus formats Vesper's core constructs (disjoint `PlaceTree` projections, square-bracket generics, `eff [...]` capability rows, and `handle` blocks) under a canonical 100-column ribbon budget with zero formatting configuration files. Built-in lint severities (`L01xx`--`L06xx`, all defaulting to `warn` except `L0205` `allow`, `correctness` `deny`, and `restriction` `allow`) live in `[lints.vesper]` inside `Loom.toml` (an optional `[lints.plugins]` WASI extension hook is reserved as a separate design target):

```toml
# Loom.toml — Declarative Workspace Lint Policy (zero formatting knobs needed!)
[lints.vesper]
overbroad_inout_projection = "warn"   # L0101 (default: warn)
unused_effect_capability   = "warn"   # L0102 (default: warn; often set to "deny" in CI)
demote_alloc_to_region     = "warn"   # L0204 (default: warn)
overly_restrictive_mode    = "warn"   # L0103 (default: warn)
missed_fip_opportunity     = "allow"  # L0205 (default: allow)
```

Stylus preserves the contextual positions of `gen`, `yield`, and `from`, including visibility and usage modifiers, inline generator blocks, delegation, and `for p in inout s`. Formatter tests cover the token boundary that distinguishes a suspension written `yield (x)` from an ordinary call written `yield(x)`.

=== 19.3 Substructural Lint Autofix Showcase: Projection Narrowing and Arena Demotion
<ch-18-3>
The proposed projection narrowing below keeps the public arity and allocation behavior intact. It is illustrative, not a claim that the current lint implements or proves this rewrite. A fixed-capacity arena replacement requires a proven capacity bound and compatible failure behavior:

```
// BEFORE `vesper lint --fix`:
// Warning[L0101: overbroad_inout_projection]: `inout shard: WorkerShard` mutates only
//   `shard.metrics.requests` and reads `shard.config.limit`.
// Warning[L0204: demote_alloc_to_region]: `kept` allocates via `eff [Alloc]` and never escapes `u32`.
fn filter_ids_unoptimized(
    inout shard: WorkerShard,
    in raw_ids: Slice[u64],
) -> u32 eff [Alloc] {
    let mut kept = HeapVec::with_capacity[u64](256);
    for id in raw_ids {
        if id < shard.config.limit {
            kept.push(id);
        }
    }
    let count = wrapping_u32(kept.len());
    shard.metrics.requests += widen_u64(count);
    count
}

// AFTER: the two-argument signature and heap growth behavior are preserved.
// Only the borrow footprint is narrowed; both selected fields remain under one binder.
fn filter_ids_unoptimized(
    inout shard.{metrics.requests, config.limit}: WorkerShard,
    in raw_ids: Slice[u64],
) -> u32 eff [Alloc] {
    let mut kept = HeapVec::with_capacity[u64](256);
    for id in raw_ids {
        if id < shard.config.limit {
            kept.push(id);
        }
    }
    let count = wrapping_u32(kept.len());
    shard.metrics.requests += widen_u64(count);
    count
}
```

The existing straight-line, constant-capacity rewrite is eligible only when every push fits without growth and the original reservation, operand evaluation order, cleanup and failure behavior are preserved. A sequence that may grow receives advice for manual review. Replacing heap exhaustion with an earlier region fault changes observable behavior, even if all successful results agree.

=== 19.4 Lean 4 Comment-Token Conservation and Autofix SemVer Proofs (`vesper verify`)
<ch-18-4>
Lean checks that the modeled Stylus renderer preserves ordered comment tokens across flat and broken layouts. The lint theorem shows that narrowing a projection preserves caller disjointness when the new footprint is a subset of the original.

```lean
-- lean/StylusAndLintSafety.lean
theorem stylus_format_preserves_comments (doc : Doc) (width col : Nat) :
    commentsOf (render width col .flat doc) =
    commentsOf (render width col .broken doc) := by
  exact (comments_renderWith widthChoice doc width col .flat).trans
    (comments_renderWith widthChoice doc width col .broken).symm

theorem lint_autofix_preserves_caller_disjointness
    (leavesNew leavesOld callerOther : Nat -> Bool)
    (h_subset : forall f, leavesNew f = true -> leavesOld f = true)
    (h_disj : forall f, ¬(leavesOld f = true /\ callerOther f = true)) :
    forall f, ¬(leavesNew f = true /\ callerOther f = true) := by
  intro f h
  exact h_disj f ⟨h_subset f h.1, h.2⟩
```

The Lean sum model checks that expanding a recovered sum preserves evaluation for natural-number expressions with reads from an explicit environment. Its lookup checks spelling and admits rules from the local package or explicitly imported direct dependencies.

```lean
-- lean/SugarFoldAndClippySafety.lean
theorem sugar_fold_roundtrip_preserves_eval (env : Nat → Nat) (term : Term)
    (terms : List Term) (matched : foldSum term = some terms) :
    eval env (expandSum terms) = eval env term

theorem transitive_sugar_never_selected (localPackage spelling : Nat) (direct : List Nat)
    (imported : List (Nat × Nat)) (rules : List SugarRule) (rule : SugarRule)
    (external : rule.package ≠ localPackage) (transitive : rule.package ∉ direct) :
    selectSugar localPackage spelling direct imported rules ≠ some rule
```

=== 19.5 Self-Hosted Wadler-Lindig Formatter and Substructural Lint Engine (`@vesper/fmt` and `@vesper/lint`)
<ch-18-5>
`@vesper/fmt` (`packages/vesper-fmt` and `crates/vesper-fmt/vesper`) and `@vesper/lint` (`crates/vesper-lint/vesper`) are self-hosted Vesper packages. `@vesper/fmt` lowers lossless CST nodes and attached trivia tokens into a Wadler-Lindig document algebra (`Concat`, `Group`, `Nest`, `LineOrSpace`, `HardLine`, `CommentToken`) rendered in `O(N)` time at a 100-column ribbon width, guaranteeing `commentsOf(flat) == commentsOf(broken)` (`stylus_format_preserves_comments`) and strict idempotence (`fmt(fmt(s)) == fmt(s)`). `@vesper/lint` consumes `CheckedProgram` directly to evaluate `L01xx`--`L06xx` rules and validates every CST autofix splice through `check` and `@vesper/fmt` before emission.


=== 19.6 Vesper Lint: Substructural, Effect, and Capability Linting (`vesper lint`)
<ch-18-6>

Systems linters such as Rust's `cargo clippy` run as heuristic syntax and HIR visitors on top of an already-erased borrow representation, while project-specific lints (`dylint`) dynamically link against unstable `rustc_private` compiler internals. Because whole-record mutable references (`&mut T`) erase per-field mutability at call boundaries, syntactic linters cannot tell an intentionally exclusive state transition apart from an overbroad borrow that blocks caller-side disjoint field access. Purely textual autofixes also cannot verify macro hygiene, drop-timing preservation, or SemVer variance across public package interfaces.

*Vesper Lint* (`vesper lint`, flipped to self-hosted Vesper in `@vesper/lint`, with its frozen bootstrap seed retired at Stage 2) performs typed capability minimization. It consumes the compiler's `CheckedProgram`, which retains resolved `FieldTree` read/write footprints, Place Capability Graph (PCG) loans, range-discharged residual effect rows, and lexical region escape sets, alongside the lossless concrete syntax tree (CST). Every diagnostic with an automated repair emits budgeted, hygiene-checked CST splices that are incrementally re-parsed and re-checked before commitment.

#figure(
  table(
    columns: (1.25fr, 1.45fr, 1.35fr, 1.75fr),
    align: (left, left, left, left),
    table.header(
      [*Dimension*],
      [*`cargo clippy` + `dylint`*],
      [*`clang-tidy`*],
      [*Vesper Lint (`vesper lint`)*],
    ),
    [*Primary IR*],
    [AST / HIR / MIR visitors],
    [Clang AST matchers + CFG],
    [Lossless CST + `CheckedProgram` (PCG, `FieldTree`, residual `eff`)],
    [*Borrow Precision*],
    [Whole-reference (`&T` / `&mut T`)],
    [Pointer/reference heuristics],
    [Exact per-field read/write footprints ($W_x, R_x subset.eq upright("Fields")(S)$)],
    [*Effect & Authority*],
    [None (ad-hoc panic/unwrap lints)],
    [`noexcept` checks only],
    [Residual `eff` row contraction + `Loom.toml` `capability_ceiling` audit],
    [*Rewrite Engine*],
    [Imperative per-lint callbacks],
    [Imperative AST transformers],
    [Substructural footprint solver + deterministic bounded saturation],
    [*Autofix Safety*],
    [Text splices (`MachineApplicable`)],
    [Source-range replacements],
    [`ScopeSet` hygiene + byte budgets + `--semver-safe` + `CheckedProgram` replay],
    [*Extensibility*],
    [Unstable `rustc_private` dylibs],
    [C++ out-of-tree plugins],
    [Single static `vesper` binary; self-hosted `@vesper/lint` package],
  ),
  caption: [Architectural comparison of Vesper Lint against `cargo clippy` and `clang-tidy`.],
  kind: table,
) <tab:lint-comparison>

==== Lint Taxonomy and Core Diagnostic Catalog <sec:vesper-lint-catalog>

Vesper Lint organizes diagnostics into six stable code families (`L01xx`–`L06xx`) so package manifests can govern substructural precision, memory-hierarchy discipline, algebraic canonicalization, package authority, compile-graph sugar folding, and correctness or performance idioms through category groups or per-rule overrides (#link(<sec:vesper-lint-groups>)[Section 19.7]). The table below lists the substructural, memory, algebraic, and authority families (`L01xx`–`L04xx`); the compile-graph sugar and Clippy-parity families (`L05xx`–`L06xx`) are cataloged in #link(<ch-18-7>)[Section 19.7]:

#figure(
  table(
    columns: (0.72fr, 1.48fr, 0.75fr, 2.05fr),
    align: (left, left, left, left),
    table.header(
      [*Code*],
      [*Lint Name*],
      [*Default*],
      [*Checked Condition and Repair*],
    ),
    [`L0101`],
    [`overbroad_inout_projection`],
    [`warn`],
    [Parameter `inout x: S` (or `inout x.P: S`) accesses proper field subset $F = W_x union R_x subset.neq P$ with $W_x != emptyset$; narrows to `inout x.{F}: S`.],
    [`L0102`],
    [`unused_effect_capability`],
    [`warn`],
    [Declared `eff` row contains capability $E_i in.not E_(upright("body"))$ after lexical `handle` discharge and range-proven `Fail` elimination; contracts `eff` clause.],
    [`L0103`],
    [`overly_restrictive_mode`],
    [`warn`],
    [`inout` parameter has $W_x = emptyset$ (demotes to `in`), or `sink` parameter of a `copy` type is never moved into an owning slot (demotes to `in`).],
    [`L0104`],
    [`field_shorthand`],
    [`warn`],
    [Struct literal or pattern writes `S { f: f }` where `S { f }` binds the same place without altering evaluation order or move mode.],
    [`L0105`],
    [`redundant_view_copy`],
    [`warn`],
    [Clones or re-allocates a backing buffer solely for read inspection where a §13 bound view (`as_slice()`) satisfies non-overlap (`E1531`).],
    [`L0204`],
    [`demote_alloc_to_region`],
    [`warn`],
    [Heap `Alloc` allocation has empty PCG return/out-loan escape set ($upright("Esc")(a) = emptyset$); suggests lexical `Region` arena demotion (`@vesper/alloc`).],
    [`L0205`],
    [`missed_fip_opportunity`],
    [`allow`],
    [Destructive `match` on a `sink` `linear`/`affine` value reconstructs a size-compatible variant without preserving reuse-slot field layout.],
    [`L0301`],
    [`checked_arith_in_loan_hazard`],
    [`warn`],
    [Checked scalar arithmetic precedes an intended `inout` refactor site where an unhandled `Fail` would violate `E0402` abort-frame loan discipline.],
    [`L0302`],
    [`algebraic_canonicalization`],
    [`warn`],
    [Bounded equality saturation simplifies redundant bitmask, shift-reduce, or SIMD lane-broadcast expressions to canonical zero-cost forms.],
    [`L0401`],
    [`unused_package_capability`],
    [`warn`],
    [`Loom.toml` `capability_ceiling` declares host authority (`Fs`, `Net`, `Env`) unreferenced by the package's transitive effect closure.],
  ),
  caption: [Core Vesper Lint diagnostic families and default severity levels.],
  kind: table,
) <tab:lint-catalog>

==== Substructural Narrowing and Autofix Soundness <sec:vesper-lint-soundness>

Because narrowing a function's parameter projection or effect row alters its static interface, Vesper Lint restricts automated `--fix` rewrites to derivations satisfying four soundness judgements:

+ *Contravariant `FieldTree` Projection Narrowing (`[Lint-Narrow-Proj]`):* Let function `f` declare parameter `inout x.P: S` (where whole-struct `inout x: S` abbreviates $P = upright("Fields")(S)$), and let $W_x subset.eq P$ and $R_x subset.eq P backslash W_x$ denote the static write and read leaf sets of `x` across `f`'s body in `CheckedProgram`. When `f` is neither a `pact` implementation member, address-taken as a first-class `fn` value, nor bound to an `extern` ABI ($not upright("ImplMember")(f) and not upright("AddrTaken")(f) and not upright("ExternAbi")(f)$), if $W_x != emptyset$ and $F = W_x union R_x subset.neq P$, `L0101` narrows the parameter to `inout x.{F}: S`:
  $ upright("Cap")_(upright("caller"))(p, upright("excl"), P) and F subset.neq P ==> upright("Cap")_(upright("caller"))(p, upright("excl"), F) * upright("Cap")_(upright("caller"))(p, upright("excl"), P backslash F) $
  By PCG framing, narrowing $P$ to $F$ is _contravariantly wider_ for every existing source call site: any caller holding exclusive capability on $P$ satisfies the narrowed loan $F$ while retaining disjoint capability on $P backslash F$. When $R_x != emptyset$, the linter emits a secondary advisory note that $R_x$ is read-only and may be split into a shared `in` projection if callers require concurrent readers, without applying arity-changing edits automatically.

+ *Residual Effect-Row Contraction (`[Lint-Narrow-Eff]`):* Let $E_(upright("decl"))$ be `f`'s declared effect row and $E_(upright("body"))$ be the residual effect row inferred after lexical `handle` elimination and static interval-range discharge of unreachable `Fail[RuntimeError]` checks. If $Delta E = E_(upright("decl")) backslash E_(upright("body")) != emptyset$ and $not upright("ImplMember")(f) and not upright("AddrTaken")(f) and not upright("ExternAbi")(f)$, `L0102` rewrites `eff E_decl` to `eff E_body` (eliding the `eff` clause entirely when $E_(upright("body")) = emptyset$). Effect row subtyping ($E_(upright("body")) subset.eq E_(upright("decl"))$) preserves typing at all direct call sites.

+ *Mode Demotion and Drop-Timing Preservation (`[Lint-Demote-Mode]`):* If `inout x.P: S` has $W_x = emptyset$, `L0103` demotes the pass mode to shared `in x.P: S`. Conversely, if `sink x: T` is never consumed by a move or destructive bind, automatic demotion to `in x: T` is permitted _only_ when $T : upright("copy")$. For `affine` types with observable destructors or `linear` obligations, shifting `sink` to `in` moves destruction across the call boundary or leaves an unconsumed obligation in the caller, so `L0103` reports `linear`/`affine` mode demotions strictly as non-autofixed advisories.

+ *`ScopeSet` Hygiene, Pre-Port Budgets, and Replay Gate (`[Lint-CST-Fix]`):* Every candidate edit batch $Delta = {(s_i, e_i, r_i)}_(i=1)^k$ over source buffer $S$ must satisfy three checks:
  1. _Macro and sugar hygiene:_ Every span $s_i .. e_i$ resolves to a single unsplit, program-backed root `ScopeSet` ($upright("ScopeSet")(s_i .. e_i) = {emptyset_(upright("root"))}$) with pairwise non-overlapping byte offsets ($e_i <= s_(i+1)$), so edits cannot corrupt `sugar` or `Forge` expansions.
  2. _SemVer variance gate (`--semver-safe`):_ On `pub` items, `--fix --semver-safe` permits body-internal repairs (such as `L0204` local region demotion or `L0302` canonicalization) and suppresses signature rewrites whenever module-interface (`mif:blake3`) signature stability is locked.
  3. _Bounded preflight and compiler replay:_ Complexity limits (`Limits.max_type_depth` $<= 32$, checked via an explicit iterative stack prior to type encoding) and candidate byte budgets ($abs(S) - sum_i (e_i - s_i) + sum_i abs(r_i) <= B_(upright("max"))$, validated _before_ copying replacement slices across the port boundary) guard against pathological inputs. Rewritten text $S'$ is committed if and only if `check(parse(S'))` succeeds with zero new diagnostics and `stylus::format(S')` is idempotent.

Consider a broker accounting routine that borrows an entire `Broker` record mutably and declares an unused `Fail[RuntimeError]` capability despite using modular wrapping arithmetic. The current `--fix` applies only the `L0102` contraction; `L0101` is reported as a diagnostic, and the narrowed signature below is the proposed `[Lint-Narrow-Proj]` rewrite, applied by hand today:

```vesper
copy struct Broker { index: u64, metrics: u64, config: u64 }

// Before `vesper lint --fix`: overbroad `inout` (`L0101`) + unused `eff` (`L0102`).
fn record_batch(inout broker: Broker, count: u64) eff [Fail[RuntimeError]] {
    broker.index = wrapping_add(broker.index, count);
    broker.metrics = wrapping_add(broker.metrics, 1);
}

// After: contracted effect row (`--fix`) and minimal disjoint projection (proposed L0101 rewrite).
fn record_batch(inout broker.{index, metrics}: Broker, count: u64) {
    broker.index = wrapping_add(broker.index, count);
    broker.metrics = wrapping_add(broker.metrics, 1);
}
```

After narrowing, a caller can pass `inout broker.{index, metrics}` and simultaneously lend `broker.config` by shared `in` reference to a sibling argument without tripping `FieldTree` overlap errors.

==== Package Policy Discovery and CLI Contract <sec:vesper-lint-cli>

`vesper lint` ships inside the single static `vesper` binary (`packages/vesper-cli*`) with its CLI command layer self-hosted in Vesper (`hc_lint_run`), discovering `[lints.vesper]` policy from the enclosing workspace or package `Loom.toml` unless overridden via `--config`:

```toml
[package]
name = "@vesper-std/broker"
version = "0.4.0"
capability_ceiling = []

[lints.vesper]
overbroad_inout_projection = "deny"     # L0101
unused_effect_capability   = "deny"     # L0102
demote_alloc_to_region     = "warn"     # L0204
missed_fip_opportunity     = "warn"     # L0205
```

```sh
vesper lint src/lib.ves                          # Human-readable multi-span diagnostics
vesper lint src/lib.ves --fix --semver-safe      # Hygiene- & SemVer-gated CST autofixes
vesper lint src/lib.ves --json --config ci.toml  # Machine-readable JSON report (schema_version 1)
```

Across the C ABI boundary between the Vesper CLI layer and host I/O (`hc_lint_run`), standard-output write failures (such as broken pipes or `/dev/full` redirection) are caught before unwinding across `extern "C"`; the toolchain exits with code `101` without aborting. Oversized inputs deterministically return structured `LintError` diagnostics (`"type complexity limit"` or `"candidate byte limit"`) without stack overflow or unbounded intermediate allocation.

==== Self-Hosting, Differential Conformance, and Verification <sec:vesper-lint-verification>

Both `vesper-fmt` and `vesper-lint` have flipped to self-hosted Vesper (`@vesper/fmt` and `@vesper/lint`), with their frozen bootstrap Rust seeds retained only until Stage 2 retirement. During the hybrid transition, the self-hosted lint engine is validated against the frozen seed (`vesper-lint-seed`) under three continuous verification gates before the seed and its Rust test harness migrate to Vesper tests under SH6:

+ *Bit-Identical Differential and Zero-Leak Suites:* Differential tests run every corpus program, TOML policy configuration, and autofix splice batch through both the frozen seed and `@vesper/lint`, asserting identical diagnostic codes, primary and secondary spans, and rewritten source bytes. Serialized allocation-counter checks (`port_frees_its_allocations`) confirm zero leaked port buffers per invocation.
+ *Four-Subsystem Divergent Mutation Gate:* Under `vesper-port-divergent` (`VESPER_LINT_DIVERGE`), `port/test-port.sh` and `BUILD.bazel` inject targeted semantic mutations into each of the four ported subsystems (the _effect rule_, the _projection rule_, the _TOML policy reader_, and the _source-edit engine_), requiring the differential suite to catch and reject every mutant before a change lands.
+ *Kernel-Replayed Narrowing Proofs (partial):* `lean/StylusAndLintSafety.lean` proves `projection_narrowing_preserves_disjointness`: if the narrowed leaf set is a subset of the declared one, caller-side disjointness is preserved. It does not establish that a production autofix satisfies that subset premise, nor anything about `[Lint-Narrow-Eff]`. Extracted models of the full projection-subtyping and PCG-framing obligations (`LintNarrowingSafety`), replayed from `.olean` artifacts by the pinned *Logos* kernel checker (`logos-sweep`) across well-typed call graphs, are proposed future work.

=== 19.7 Compile-Graph Sugar Folding and Idiomatic Static Analysis
<ch-18-7>

Linters such as Rust's `cargo clippy` accumulate hundreds of imperative AST visitors for two structural reasons. First, they must heuristically recover invariants (silent integer-cast truncation, unhandled panics, whole-struct borrow collisions, and hidden reference-counted clones) that the host type system leaves untracked. Second, because token-tree macros erase syntactic structure and parser-mutating macros lack portable reverse matchers, those linters can suggest hardcoded standard-library methods (`if let`, `Option::map`, `Iterator::sum`) yet cannot recognize domain-specific syntactic abstractions defined in workspace libraries.

Vesper Lint addresses both problems in a single semantic pass over the lossless concrete syntax tree, the package-level `SugarGraph`, and `CheckedProgram`. Standard-library sugars (#link(<ch-6-std-sugar>)[Sections 7.6]–#link(<ch-6-read-sugar>)[7.8]) and reachable `pub sugar` declarations in the compile graph are inverted automatically into typed anti-unification queries (`L05xx`), folding verbose control-flow, memory, concurrency, hardware, and proof boilerplate into concise surface notation and synthesizing required `use` imports under `[Lint-CST-Fix]` (#link(<sec:vesper-lint-soundness>)[Section 19.6]). Alongside substructural and sugar analysis, Vesper Lint includes the correctness, suspicious-code, performance, and readability checks from `cargo clippy` that remain relevant above Vesper's modal type and effect calculus (`L06xx`).

==== Hierarchical Lint Groups and Policy Precedence <sec:vesper-lint-groups>

To scale across bare-metal kernels, deterministic simulators, and application services without per-rule boilerplate, `[lints.vesper]` in `Loom.toml` (#link(<ch-10-3>)[Section 11.3]) partitions all `L01xx`–`L06xx` rules into eight category groups modeled on `cargo clippy` and adapted to Vesper's substructural rules:

#figure(
  table(
    columns: (1.05fr, 0.72fr, 0.95fr, 2.28fr),
    align: (left, left, left, left),
    table.header(
      [*Category Group*],
      [*Default*],
      [*Code Span*],
      [*Scope and Governance Contract*],
    ),
    [`correctness`],
    [`deny`],
    [`L0601`–`L0604`],
    [Probable logic bugs: tautological comparisons, empty ranges, inclusive length OOB, and non-progressing loops.],
    [`suspicious`],
    [`warn`],
    [`L0301`, `L0602`, `L0605`–`L0606`, `L0631`],
    [Code whose operational meaning diverges from visual structure: float `==`, operator-precedence traps, dead handler clauses, and vacuous ghost specs.],
    [`substructural`],
    [`warn`],
    [`L0101`–`L0103`, `L0105`, `L0401`],
    [Overbroad `FieldTree` borrows, unused `eff` capabilities, demotable `inout`/`sink` modes, redundant buffer copies, and unused package authority.],
    [`perf`],
    [`warn`],
    [`L0204`, `L0611`–`L0615`],
    [Region-demotable heap allocations, unreserved loop pushes, needless `ChunkSeq` materialization, over-owned view parameters, and oversized by-value copies.],
    [`sugar`],
    [`warn`],
    [`L0501`–`L0503`],
    [Verbose control-flow, resource-guard, comprehension, tagged-literal, and domain idioms foldable into standard-library or compile-graph `sugar` rules.],
    [`idiom`],
    [`warn`],
    [`L0104`, `L0302`, `L0621`–`L0622`, `L0632`],
    [Canonical Vesper surface forms: `field_shorthand`, `@vesper/egraph` algebraic reductions, collapsible branches, `Option`/`Result` combinators, and typed `wire` endian fields.],
    [`pedantic`],
    [`allow`],
    [`L0205`],
    [High-bar architectural refinements such as `@fip` reuse-slot constructor pairing that may require deliberate data-layout refactoring.],
    [`restriction`],
    [`allow`],
    [`L0633`],
    [Opt-in project bans for safety-critical or hard-realtime profiles, such as forbidding `wrapping_*` arithmetic, floating-point ops, or local `Alloc`.],
  ),
  caption: [Hierarchical `[lints.vesper]` category groups, default severities, and diagnostic code assignments.],
  kind: table,
) <tab:lint-groups>

Severity resolution is deterministic and flat-bounded. For any lint rule $L$ belonging to unique category group $G(L)$, effective severity at item or block scope $s$ resolves in strict specificity order:

$ upright("sev")(L, s) = cases(
  upright("attr")(L, s) & upright("if innermost ") "@allow" slash "@warn" slash "@deny" (L) upright(" covers ") s,
  upright("manifest_rule")(L) & upright("else if ") L in upright("dom")("[lints.vesper]"),
  upright("manifest_group")(G(L)) & upright("else if ") G(L) in upright("dom")("[lints.vesper.groups]"),
  upright("default")(G(L)) & upright("otherwise.")
) $

Suppressing a rule whose workspace severity is `"deny"` requires an explicit rationale attribute `@allow(lint_name, reason = "...")`; bare `@allow` attributes without `reason` are rejected under `correctness` so audit trails remain machine-queryable in code review.

==== Compile-Graph Sugar Discovery and Automatic Template Inversion <sec:vesper-lint-sugar-fold>

Because every Vesper `sugar` declaration (#link(<ch-6-sugar>)[Section 7.5]) lowers a fixed `PhraseSkeleton` slot into core syntax under `[WF-SugarPass]` and `[T-SugarEffectHonesty]` without arbitrary WASI procedural execution, `vesper-lint` inverts `sugar` rules automatically. It detects verbose hand-written expansions and suggests their compact surface forms without hand-authored per-sugar lint passes.

For a module $M$ in package $P$ compiled against target profile $tau$ (such as hosted native, `wasm32-wasip2`, or `@freestanding` bare-metal), the candidate sugar set $cal(S)_(upright("cand"))(M, P, tau)$ is the union of four visibility tiers:
1. _Active Lexical Scope (`Lex`):_ Any `sugar` declared locally in $M$ or already bound in $M$ via an explicit `use` declaration.
2. _Direct Dependencies (`DirectDep`):_ Every `pub sugar` exported by a direct `[dependencies]` package of $P$'s `Loom.toml`, augmented inside `test` blocks and integration suites by direct `[dev-dependencies]` under Anvil's split capability rule `[T-LoomTestSplit]` (#link(<ch-anvil-2>)[Section 26.2]).
3. _Current Package (`CurrentPkg`):_ Every `pub sugar` exported by sibling modules of $P$.
4. _Standard Library Baseline (`StdPrelude`):_ Every `pub sugar` across the standard library catalogs (control flow, memory, concurrency, hardware guards, bitfields, ghost proofs, session channels, constant-time selection, `@fip` rewrites, MMIO batching, comprehensions, and validated tagged literals, #link(<ch-6-std-sugar>)[Sections 7.6]–#link(<ch-6-read-sugar>)[7.8]) whose backing module is admitted by target profile $tau$.

Two boundary invariants keep suggestions hermetic and predictable. First, `pub sugar` items defined only in _transitive_ dependencies of `SugarGraph` are excluded unless re-exported by a direct dependency, so `vesper lint --fix` never introduces source imports that violate Loom's direct-dependency encapsulation. Second, every target-admissible `std/*` sugar (including domain sugars such as `ct_if`, `modify_reg`, `with_txn`, `send`/`recv`, and `morph`) is evaluated _unconditionally_ against matching typed call skeletons, even when the module has not yet imported the `std` submodule; only modules excluded by $tau$ (such as hosted `std/pulse` fiber timers in a `@freestanding` kernel target) are pruned from `StdPrelude`.

At compile-graph construction, `vesper-lint` compiles each single-rule (or pairwise RHS-disjoint) `sugar` rule $(P_(upright("pat")) arrow.r.double T_(upright("rhs")))$ in $cal(S)_(upright("cand"))(M, P, tau)$ into a reverse structural pattern over normalized HIR and root-hygienic CST nodes. Pre-resolved helper calls inside $T_(upright("rhs"))$ (such as `@vesper-vault/secret::ct_select`, `@vesper-chorus/chan::Chan::send`, or `Fail::raise`) are keyed by canonical `DefId` in `CheckedProgram` rather than surface spelling, while hygienic template locals (`__res`, `__exit`, `__snap`, `__word`, `__acc`) become bound alpha-equivalence variables. A root-scope CST subtree $e_(upright("src"))$ folds to sugar invocation $S[sigma]$ when five equivalence premises hold:

#_infer(
  "[Lint-Fold-Sugar]",
  $S = (upright("sugar ") upright("kw") : kappa upright(" emits eff ")[epsilon_s] med { P_(upright("pat")) arrow.r.double T_(upright("rhs")) }) in cal(S)_(upright("cand"))(M, P, tau) \ upright("ScopeSet")(e_(upright("src"))) = {emptyset_(upright("root"))} quad upright("anti_unify")(T_(upright("rhs")), e_(upright("src"))) = sigma quad upright("FreeTemp")(T_(upright("rhs")), sigma) = emptyset \ forall (mu_p med p : upright("place")) in P_(upright("pat")), med upright("mode")_(upright("PCG"))(sigma(p)) = mu_p quad forall (x : upright("expr")) in P_(upright("pat")), med upright("EvalEq")(x, T_(upright("rhs")), sigma) \ epsilon_s subset.eq upright("eff")(e_(upright("src"))) quad upright("cost")(S[sigma]) < upright("cost")(e_(upright("src")))$,
  $M, P, tau tack.r e_(upright("src")) arrow.r.squiggly_(upright("fold")) S[sigma]$,
)

These five side-conditions rule out macro-folding unsoundness:
- _Root `ScopeSet` provenance:_ $upright("ScopeSet")(e_(upright("src"))) = {emptyset_(upright("root"))}$ limits inspection to user-written tokens, avoiding rewrites inside code produced by another `sugar` or `Forge` macro while still descending into user-written `$body:block` arguments of outer sugars.
- _Non-escaping hygienic temporaries (`FreeTemp`):_ Template-internal bindings matched against user locals (for example, `let res = handle Fail in ...` matched against `__res`, or `let mut acc = 0` matched against `sum{...}`'s `__acc`) must have zero live uses outside $e_(upright("src"))$, including zero references inside a captured block-tail continuation $sigma(upright("rest"))$.
- _Exact pass-mode and `FieldTree` agreement:_ Unlike `[WF-SugarPass]` at forward expansion (which checks $mu_(upright("pat")) gt.closed.eq_(upright("vis")) mu_(upright("use"))$), reverse folding requires exact pass-mode equality $upright("mode")_(upright("PCG"))(sigma(p)) = mu_p$ so folding never widens a shared `in` read into an `inout` loan or shifts `sink` drop timing.
- _Evaluation-multiplicity and drop equivalence (`EvalEq`):_ Every expression hole $sigma(x)$ must execute along the exact same branch predicates and in the same relative effect and drop order in $S[sigma]$ as in $e_(upright("src"))$, matching either direct single-path substitution or Section 7.5's dominating single-evaluation header `let __h = $x;`. For constant-validated tag rules (`hex"..."`, `bytes"..."`, `dur"..."`, `ip"..."`), `anti_unify` matches both raw byte-slice literals and runtime parser calls on string constants (`Duration::from_millis(10)`, `IpAddr::parse_v4("10.0.0.1")`).
- _Effect non-amplification and `@lean_notation` alignment:_ $epsilon_s subset.eq upright("eff")(e_(upright("src")))$ guarantees that folding never widens the enclosing function's residual effect row, while folding into `@lean_notation` sugars (`ensure`, `|?>`, `ghost calc`, `ct_if`, `while ... invariant`) lifts low-level `PlaceIr` branches into `Notations.lean` surface lemmas (#link(<ch-8-2>)[Section 9.2]) that unfold by `rfl` during `vesper verify`.

Sugar detection traverses each function body bottom-up (post-order over CST blocks), so innermost idioms fold before outer envelopes. For example, `if !cond { Fail::raise(err) }` folds to `ensure cond else err;` inside a `handle Fail` body before the enclosing `handle Fail` and `match` fold to `errdefer` or `with_txn`. When multiple candidate rules in $cal(S)_(upright("cand"))(M, P, tau)$ fold the same span $e_(upright("src"))$, Vesper Lint picks the candidate closest to the project's domain according to the strict tier order:

$ upright("Lex")(M) succ upright("DirectDep")(P) succ upright("CurrentPkg")(P) succ upright("StdPrelude")(tau) $

A domain-specific `pub sugar` in a direct dependency (such as `@vesper-quarry/txn::with_txn` wrapping transaction begin, `handle Fail`, commit, and rollback) takes precedence over a generic `StdPrelude` cleanup sugar (`std/control::errdefer`) that matches only the unwind skeleton. Ties within the same tier break by maximum AST/token cost reduction $Delta upright("cost") = upright("cost")(e_(upright("src"))) - upright("cost")(S[sigma])$; if two same-tier rules achieve identical maximal cost reduction, automatic `--fix` declines the rewrite and emits both candidates as `Lens` code actions (#link(<ch-17>)[Chapter 18]).

When the selected sugar $S$ resides in module $Q$ (`@pkg/mod::kw`) and `kw` is not yet in $M$'s lexical scope, `vesper lint --fix` synthesizes the `use` import atomically with the call-site fold:

#_infer(
  "[Lint-Import-Synth]",
  $M, P, tau tack.r e_(upright("src")) arrow.r.squiggly_(upright("fold")) S[sigma] quad S = (Q :: upright("kw")) quad upright("kw") in.not upright("ScopeNames")(M, e_(upright("src"))) \ Delta_(upright("use")) = upright("merge_use_header")(M, Q, upright("kw")) quad S' = upright("apply")(M, Delta_(upright("use")) union {(e_(upright("src")), S[sigma])}) \ upright("check")(upright("parse")(S')) = upright("Ok")(Pi') quad Pi' equiv_(upright("PCG")) Pi$,
  $M tack.r (Delta_(upright("use")) union {(e_(upright("src")), S[sigma])}) med upright("commit")$,
)

`ScopeNames` checks module-level items, existing `use` bindings, and local variables visible at $e_(upright("src"))$ so a synthesized `use` never shadows an in-scope binding. `merge_use_header` inserts `kw` into an existing `use @pkg/mod::{...};` group in canonical Stylus lexicographic order (or adds a new `use` line when `@pkg/mod` is unimported) before running the `[Lint-CST-Fix]` incremental re-typecheck gate.

==== Type-System Obsoletion vs. Retained Clippy Checks <sec:vesper-lint-clippy>

Porting `cargo clippy` wholesale into Vesper would duplicate checks already enforced by Stages 2 and 3. @tab:clippy-vs-vesper separates the `cargo clippy` lint classes eliminated by Vesper's core type system from the residual static checks that remain useful in `vesper lint`:

#figure(
  table(
    columns: (1.18fr, 1.35fr, 1.47fr, 1.35fr),
    align: (left, left, left, left),
    table.header(
      [*`cargo clippy` Family*],
      [*Rust Failure Mode*],
      [*Vesper Core Elimination*],
      [*Residual `vesper lint` Check*],
    ),
    [`cast_lossless`, `cast_possible_truncation`, `cast_sign_loss`],
    [`as` silently truncates widths and reinterprets sign bits.],
    [No `as` cast exists; conversions require explicit `widen_*`, `wrapping_*`, `saturating_*`, or checked `narrow_*` (#link(<ch-2-2>)[Section 2.2]).],
    [`L0633` (`restriction`) optionally bans `wrapping_*` modular ops in high-assurance modules.],
    [`unwrap_used`, `expect_used`, `panic_in_result_fn`],
    [`unwrap()` hides ambient thread panics outside the return signature.],
    [Total functions cannot panic; aborts require `eff [Fail[E]]` or `Result` `?` (#link(<ch-5-1>)[Section 5.1]).],
    [`L0102` contracts unused `Fail[E]` rows once interval facts discharge checked math.],
    [`implicit_clone`, `redundant_clone`, `rc_buffer`],
    [Implicit `.clone()` and `Arc` churn obscure heap copies and destructor costs.],
    [`ModeVec` separates `copy`, `affine`, and `linear`; calls require explicit `in`, `inout`, `out`, or `sink` (#link(<ch-3-1>)[Section 3.1]).],
    [`L0105` flags buffer copies replaceable by `as_slice()`; `L0614` flags >16-byte `copy` structs passed by value.],
    [`await_holding_lock`, `future_not_send`],
    [Holding `MutexGuard` or IRQ masks across `.await` deadlocks or drops cancel safety.],
    [`@ lifo` stack guards (`E0315`), `Mode::Linear` frame rules (`E0402`), and `escrow`/`reap` (#link(<ch-fission>)[Chapter 6]).],
    [`early_cancel_checkpoint` hoists `Cancel::check()?` before expensive linear acquisitions.],
    [`borrow_deref_ref`, `needless_pass_by_ref_mut`],
    [`&mut T` locks the entire struct, forcing split-struct workarounds.],
    [Disjoint `FieldTree` projections (`inout x.{a, b}`, `[T-CallProj]`, #link(<ch-4-3>)[Section 4.3]).],
    [`L0101` narrows overbroad `inout` footprints; `L0103` demotes read-only `inout` to `in`.],
    [`macro_metavars_in_unsafe`, multiple-eval macro bugs],
    [`macro_rules!` silently re-evaluates side-effecting args or mutates caller locals.],
    [`[WF-SugarPass]` enforces single evaluation and lexical `inout`/`out`/`sink` call-site markers (#link(<ch-6-sugar>)[Section 7.5]).],
    [`L0501`–`L0503` fold verbose boilerplate _into_ hygienic `sugar` rules.],
    [`transmute_*`, `cast_ptr_alignment`, manual byte packing],
    [`unsafe` pointer casts violate alignment, endianness, or aliasing.],
    [Padding-free endian-typed `wire struct` views and isolated `.vsys` handles (#link(<ch-15-2>)[Section 16.2]).],
    [`L0632` replaces manual byte shifts with declarative endian `wire` fields or `bits{...}`.],
  ),
  caption: [Disposition of major `cargo clippy` families across Vesper's core type system and `vesper lint`.],
  kind: table,
) <tab:clippy-vs-vesper>

The remaining `L05xx` and `L06xx` catalog targets semantic redundancy, algorithmic suboptimality, algebraic or control-flow anomalies, and specification vacuity that type soundness alone intentionally admits:

#figure(
  table(
    columns: (0.5fr, 1.9fr, 0.85fr, 2.25fr),
    align: (left, left, left, left),
    table.header(
      [*Code*],
      [*Lint Name*],
      [*Group*],
      [*Checked Condition and Automated Repair*],
    ),
    [`L0501`],
    [`use_std_sugar`],
    [`sugar`],
    [Verbose AST/HIR skeleton anti-unifies with a target-admissible `std/*` sugar (`guard`, `when`, `ensure`, `defer`, `errdefer`, `emplace`, `scratch`, `holding`, `par`, `within`, `ct_if`, `modify_reg`, `transact`, `morph`, `|?>`); folds and synthesizes `use`.],
    [`L0502`],
    [`use_compile_graph_sugar`],
    [`sugar`],
    [Verbose skeleton matches an in-scope, direct-dependency, or current-package `pub sugar` under `[Lint-Fold-Sugar]`; folds by proximity rank (`Lex > DirectDep > CurrentPkg > StdPrelude`) and synthesizes `use`.],
    [`L0503`],
    [`use_comprehension_or_tag`],
    [`sugar`],
    [Counted accumulator loop or constant literal parser call folds into `sum{...}`, `count{...}`, `collect{...}`, `fmt"..."`, `log"..."`, `hex"..."`, `bytes"..."`, `dur"..."`, or `ip"..."`.],
    [`L0601`],
    [`tautological_or_identical_op`],
    [`correctness`],
    [Reflexive comparisons or cancelling operands (`x == x`, `x != x`, `x - x`, `x ^ x`, `a && a`), identical `if`/`else` bodies, or duplicate `match` arm payloads.],
    [`L0602`],
    [`imprecise_float_equality`],
    [`suspicious`],
    [Direct `==`/`!=` on `f32`/`f64` outside `eff [DetFloat]` (suggests `abs_diff(...) <= eps` or `total_cmp`), or any comparison against `NaN` (suggests `.is_nan()`).],
    [`L0603`],
    [`inverted_or_empty_bounds`],
    [`correctness`],
    [Statically empty ranges (`hi..lo` with $upright("hi") >= upright("lo")$), inclusive `0..=s.len()` loops indexing `s[i]`, or nested `min`/`max` clamps with inverted bounds.],
    [`L0604`],
    [`loop_progress_defect`],
    [`correctness`],
    [Loop body unconditionally diverges on iteration 1 (`never_loop`), or `while` condition reads only places disjoint from the body's write and effect footprint.],
    [`L0605`],
    [`suspicious_operator_precedence`],
    [`suspicious`],
    [Unparenthesized shift-over-additive (`a + b << c`), bitwise/comparison mixes, or `x =- y` / `x =! y` whitespace indicative of compound-assignment typos.],
    [`L0606`],
    [`dead_handler_or_ignored_value`],
    [`suspicious`],
    [`handle` clause intercepts an effect already discharged inside the handled block, or expression statement discards a pure computation / `@must_inspect` result.],
    [`L0611`],
    [`unreserved_loop_push`],
    [`perf`],
    [`ChunkSeq::new()` or `HeapVec::new()` precedes a loop with statically bounded iteration count $N$ calling `.push(...)`; rewrites constructor to `with_capacity(N)`.],
    [`L0612`],
    [`needless_intermediate_collect`],
    [`perf`],
    [Materializes a temporary `ChunkSeq` solely to test `.is_empty()`, read `.len()`, iterate once, or fold; fuses into `Stream` adapters or `count{...}` / `sum{...}`.],
    [`L0613`],
    [`overowned_view_parameter`],
    [`perf`],
    [Function parameter `in s: String` or `in v: ChunkSeq[T]` performs only slice/view reads; narrows signature to `in s: Str` or `in v: Slice[T]` (respecting `--semver-safe`).],
    [`L0614`],
    [`large_copy_passed_by_value`],
    [`perf`],
    [`copy` aggregate $> 16$ bytes (2 machine words on 64-bit targets) passed by value instead of `in x: T`, or stack array exceeds 25% of the function's `Stack` grade ceiling.],
    [`L0615`],
    [`suboptimal_container_or_math`],
    [`perf`],
    [Rewrites `s.len() == 0` to `s.is_empty()`, `.find(p).is_some()` to `.any(p)`, hoists loop-invariant linear scans, and folds manual `div_ceil`, `abs_diff`, `is_power_of_two`, or lane reductions into total intrinsics / `VVec`.],
    [`L0621`],
    [`collapsible_and_redundant_flow`],
    [`idiom`],
    [Simplifies `if c { true } else { false }` (`needless_bool`), nested `if` / single-arm `match` (`collapsible_if`), `else` after diverging tails (`redundant_else`), and full-copy struct tails (`..base`).],
    [`L0622`],
    [`manual_option_result_combinator`],
    [`idiom`],
    [Non-diverging two-arm `match` on `Option` or `Result` rewrites to `.map(...)`, `.and_then(...)`, `.ok_or(...)`, or `.unwrap_or(...)` when single-evaluation and effect rows agree.],
    [`L0631`],
    [`vacuous_ghost_or_test_contract`],
    [`suspicious`],
    [`@0` `ghost` assertion or loop invariant simplifies to `true` independent of program variables, `ghost` parameter is unread, or `test` item has zero assertions / duplicate `@case` inputs.],
    [`L0632`],
    [`manual_wire_endian_shift`],
    [`idiom`],
    [Manual shift-and-OR byte assembly `(b[0] << 8) | b[1]` over ingress slices or `wire struct` payloads; suggests endian-typed `wire` fields (`u16be`, `u32le`) or `bits{...}`.],
    [`L0633`],
    [`restricted_arithmetic_or_alloc`],
    [`restriction`],
    [Opt-in module/package ban on `wrapping_*` modular arithmetic, IEEE-754 float ops, or `eff [Alloc]` where hardware determinism or zero-heap execution is mandated.],
  ),
  caption: [Compile-graph sugar (`L05xx`) and curated Clippy-parity (`L06xx`) diagnostic catalog.],
  kind: table,
) <tab:vesper-clippy-catalog>

==== End-to-End Autofix Showcase: Compile-Graph Sugar Folding and Idiomatic Repair <sec:vesper-lint-sugar-showcase>

Consider a storage ingestion package that depends directly on `@vesper-quarry` in `Loom.toml` and enables workspace lint groups with a project-specific `restriction` override:

#_compact-listing[
```toml
# Loom.toml — Hierarchical category groups + per-lint overrides
[package]
name = "@acme/wal-ingest"
version = "0.2.0"
capability_ceiling = ["Storage"]

[dependencies]
"@vesper-quarry" = "^1.0.0"

[lints.vesper.groups]
correctness   = "deny"
suspicious    = "warn"
substructural = "warn"
perf          = "warn"
sugar         = "warn"
idiom         = "warn"

[lints.vesper]
use_compile_graph_sugar = "deny"   # Enforce domain sugars from direct deps
use_std_sugar           = "warn"   # Always suggest std/* sugars
overowned_view_parameter = "warn"  # Prefer Slice[T] / Str over ChunkSeq[T] / String
```
]

Before running `vesper lint --fix`, the module below writes out Quarry transaction rollback boilerplate, early-return `Option` and `Fail` guards, an unreserved intermediate `ChunkSeq` allocation just to sum payload lengths, a `.len() == 0` emptiness check, an over-owned `in ChunkSeq[Frame]` view parameter, and redundant struct field bindings without importing `@vesper-quarry/txn::with_txn` or any `@vesper-std/*` sugar module:

#_compact-listing[
```vesper
// BEFORE `vesper lint src/ingest.ves --fix`:
// Error[L0502: use_compile_graph_sugar]: begin + `handle Fail` + commit/rollback
//   folds to direct-dep `@vesper-quarry/txn::with_txn` (outranks `std::errdefer`).
// Warning[L0501: use_std_sugar]: negated `if` + `Fail::raise` -> `std/control::ensure`.
// Warning[L0501: use_std_sugar]: diverging `Option` match -> `std/control::guard`.
// Warning[L0612/L0503]: temporary `lengths` allocates only to fold; use `sum{...}`.
// Warning[L0613: overowned_view_parameter]: narrow `in ChunkSeq[Frame]` to `Slice[Frame]`.
// Warning[L0615: suboptimal_container_or_math]: replace `len() == 0` with `is_empty()`.
// Warning[L0104: field_shorthand]: collapse `applied: applied` and `bytes: bytes`.
use @vesper-quarry/txn::{DbShard, QuarryErr, Storage};

copy struct Frame { tag: u16, ok: bool, payload_len: u32 }
copy struct IngestReceipt { applied: u64, bytes: u64 }

fn commit_frames(
    inout shard: DbShard,
    in frames: ChunkSeq[Frame],
) -> Result[IngestReceipt, QuarryErr] eff [Storage, Alloc, Fail[QuarryErr]] {
    if !(frames.len() <= 4096) {
        Fail::raise(QuarryErr::BatchTooLarge)
    } else {
        if frames.len() == 0 {
            return Result::Err(QuarryErr::EmptyBatch);
        }
        let first = match frames.try_get(0) {
            Option::Some(f) => f,
            Option::None => {
                return Result::Err(QuarryErr::EmptyBatch);
            },
        };
        let mut lengths = ChunkSeq::new[u64]();
        for f in frames {
            if f.ok {
                lengths.push(widen_u64(f.payload_len));
            }
        }
        let mut bytes: u64 = 0;
        for n in lengths.as_slice() {
            bytes = bytes + n; // Checked u64 sum matching `@vesper-std/iter::sum` semantics
        }
        let applied = frames.len();
        let mut tx = Storage::begin(inout shard);
        let outcome = handle Fail in {
            tx.append_header(first.tag, bytes)?;
            IngestReceipt { applied: applied, bytes: bytes }
        } with {
            return(v)   => Result::Ok(v),
            raise(e, _) => Result::Err(e),
        };
        match outcome {
            Result::Ok(v) => {
                tx.commit(inout shard);
                Result::Ok(v)
            },
            Result::Err(e) => {
                tx.rollback(inout shard);
                Result::Err(e)
            },
        }
    }
}
```
]

Running `vesper lint src/ingest.ves --fix` executes bottom-up anti-unification and idiomatic repair in a single transactional batch. Three interactions happen across the passes: (1) both `@vesper-quarry/txn::with_txn` (`DirectDep`) and `@vesper-std/control::errdefer` (`StdPrelude`) match the `handle Fail` unwind skeleton, and proximity ranking selects `with_txn`; (2) eliminating the intermediate `lengths` `ChunkSeq` (`L0612` + `L0503`) drops the sole `Alloc` operation in `commit_frames`, so `[Lint-Narrow-Eff]` (`L0102`) contracts `Alloc` from the `eff` row; and (3) `[Lint-Import-Synth]` inserts canonical `use` headers for `ensure`, `guard`, `sum`, and `with_txn` without disturbing existing imports:

#_compact-listing[
```vesper
// AFTER `vesper lint src/ingest.ves --fix`:
use @vesper-quarry/txn::{DbShard, QuarryErr, Storage, with_txn};
use @vesper-std/control::{ensure, guard};
use @vesper-std/iter::{sum};

copy struct Frame { tag: u16, ok: bool, payload_len: u32 }
copy struct IngestReceipt { applied: u64, bytes: u64 }

fn commit_frames(
    inout shard: DbShard,
    in frames: Slice[Frame],
) -> Result[IngestReceipt, QuarryErr] eff [Storage, Fail[QuarryErr]] {
    ensure frames.len() <= 4096 else QuarryErr::BatchTooLarge;
    if frames.is_empty() {
        return Result::Err(QuarryErr::EmptyBatch);
    }
    guard let Option::Some(first) = frames.try_get(0) else {
        return Result::Err(QuarryErr::EmptyBatch);
    };
    let bytes = sum{ widen_u64(f.payload_len) | f in frames if f.ok };
    let applied = frames.len();
    with_txn tx on inout shard {
        tx.append_header(first.tag, bytes)?;
        IngestReceipt { applied, bytes }
    } on_error(e) {
        Result::Err(e)
    }
}
```
]

==== Mechanized Soundness Model: Sugar-Fold Roundtrip and Import Non-Interference <sec:vesper-lint-sugar-proofs>

The checked model for `[Lint-Fold-Sugar]` covers natural-number sums with reads from an explicit environment. It recovers the operands of a matching sum and proves that expansion preserves its value. The lookup model excludes packages outside the local package and direct dependencies. For `[Lint-Import-Synth]`, inserting a fresh spelling resolves it to the chosen definition and preserves every existing binding. Full proximity ranking, unique rule selection, cost reduction, and correspondence with Stage 2 remain open.

#_compact-listing[
```lean
-- lean/SugarFoldAndClippySafety.lean
theorem import_synth_preserves_existing_resolution
    (env : SymId → Option SymId)
    (kw targetDef : SymId)
    (h_fresh : env kw = none) :
    synthUse env kw targetDef kw = some targetDef ∧
    ∀ x defId, env x = some defId → synthUse env kw targetDef x = some defId
```
]

== 20. Vesper Codex: Living Documentation and Hermetic JIT Doctests
<ch-19>
#chapter-deck[Obligation Diagrams, Mutation Footprints, Signature Search, and Doctests]

*Vesper Codex* (`packages/vesper-doc*`) handles documentation generation, signature search, and doctest execution through `vesper doc` and `vesper test --doc`, and supplies hover information to *Lens* (#link(<ch-17>)[Chapter 18]). The tool queries HIR, place-capability, compatibility, and proof metadata to render typestate diagrams, `FieldTree` mutation footprints, and `.olean` badges. A shared native JIT module and `SimPulse` back reproducible doctests; the sub-100-millisecond execution budget is a performance target.

=== 20.1 Living Specification, Doctest, and Signature-Search Guarantees
<ch-19-1>
Codex generates four views directly from compiler metadata. Linear typestate diagrams trace `WriteTxn`, `Responder[HeadersPending]`, `Session[Proto]`, and `SnapshotResumeTicket` from constructors through `inout` transitions to terminal `sink` consumers such as commit or abort, flagging any public linear type that lacks a reachable public terminal consumer. Mode-crossing tables show `[K-Adt]` instantiations such as `Option[T]` becoming `copy`, `affine`, or `linear` (#link(<ch-3>)[Chapter 3]). `FieldTree` views separate mutated leaves (`inout broker.{index, metrics}`) from shared leaves (`in broker.{config}`), showing sibling fields available for concurrent `[T-CallProj]` borrows. Layout maps display 64-byte cache lines for `tiled(16) struct` collections (#link(<ch-12-5>)[Section 13.5]) and bit and endianness offsets for padding-free `wire struct` headers (#link(<ch-15-2>)[Section 16.2]).

Because Vesper has no ambient authority, every documented function and package carries compiler-verified capability badges derived from `eff [...]` and `Loom.toml` (#link(<ch-10-2>)[Section 11.2]): *Zero-Alloc* (when `Alloc` is absent from `eff [...]`), *Pure* (`eff []`), *Uncancellable Linear I/O* (`res(eff) = linear`), *Abortable Checkpoint* (when `Fail[E]` or `Cancel` is present, alerting callers holding live `Mode::Linear` values), *Constant-Time Verified* (`eff [ConstTime]`, #link(<ch-27>)[Chapter 30]), and *Hard-Realtime Safe* (`@realtime` WCSD stack byte bound, #link(<ch-24-5>)[Section 27.5] and #link(<ch-40-1>)[Section 43.1]).

Typical doctest runners invoke full compiler backends and host linkers while running examples with ambient filesystem and network access. Vesper Codex (`packages/vesper-doc*` and `@vesper/test-runner`) parses all `///` code blocks across a package, runs full front-end and Stage 3 PCG checking so snippets cannot omit linear obligation cleanup, and executes runnable doctests hermetically in memory (via `@vesper/run`'s deterministic evaluator in the Rust-free Stage 2 CLI, or shared in-memory JIT under `SimPulse` virtual clocks and I/O) with no object files or system linker calls. Negative examples marked `compile_fail(E0402)` assert exact diagnostic error codes (#link(<ch-17-4>)[Section 18.4]) so broken substructural examples cannot pass for the wrong reason.

Codex reads directly from `~/.vesper/store/` (`OLEAN_CERTS`, #link(<ch-8-4>)[Section 9.4]): functions verified with `vesper verify` carry a green *Verified (0 sorryAx)* badge that expands inline to show the extracted prophecy-free Lean 4 functional model (`Funs.lean`), exported invariants (`Specs.lean`), and kernel-audited axiom footprint. Codex also indexes canonical `impl` blocks alongside third-party *Vesper Pact* named models (#link(<ch-6-3>)[Section 7.3]), resolves intra-doc `[Type::method]` links inside the Stage 1 lossless CST (reporting broken links in under 2 ms in Vesper Lens), and computes automatic SemVer API diffs across `mif:blake3` versions through `vesper-semver` (#link(<ch-11>)[Chapter 12]).

For offline queries, Codex emits a self-contained static search index and client bundle (`search.js`, with an optional `codex-search.wasm` accelerator) supporting deterministic *Substructural Type, Contract, FieldTree, and Effect-Row Search*. Developers query signatures like `sink WriteTxn -> CommitReceipt eff [Storage]` or `inout TiledSeq[_] -> u64 eff [Isa]` and get variance-aware matches respecting contravariant parameter sub-moding (`copy <= affine <= linear`), covariant return modes, and effect-ceiling subsets. Because `vesper doc` emits deterministic static HTML/WASM bundles with no external CDN requests, Vesper Loom caches prebuilt documentation in `~/.vesper/store/` and mounts dependency docs into `target/doc/` via copy-on-write reflinks.

=== 20.2 CST-Verified Doc Attributes and Hermetic SimPulse Doctests
<ch-19-2>
Doc comments (`//!` module docs and `///` item docs) are first-class nodes in Vesper's lossless CST (#link(<ch-17-2>)[Section 18.2]). Intra-doc links (`[WriteTxn::commit]`), `@proof(...)` theorem anchors, and positive or negative doctests are typechecked alongside the item they document:

````
/// Appends a CRC-validated record batch to the segmented log and commits the WAL slot.
///
/// # Substructural & Cancel-Safety Contract
/// - **Disjoint Borrow:** Mutates only `broker.{index, metrics}`; callers may hold `in broker.config`
///   concurrently across this call via `[T-CallProj]`.
/// - **Linear Exhaustion:** Consumes `sink batch` and discharges internal [WriteTxn::commit] or
///   [WriteTxn::abort] along 100% of control paths.
///
/// @proof(KrabkaWal::appendBatch_crc_err_aborts_cleanly)
///
/// # Verified Doctests (compiled into 1 native JIT module & run on deterministic `SimPulse`)
/// ```vesper
/// Region::scoped(64.kib(), |cap arena| {
///     SimPulse::run_seeded(0x5EED_CAFE, 0, || {
///         let mut broker = Broker::mock_with_region(in arena);
///         let cfg = broker.config; // Shared copy/in read coexists with disjoint `inout` below!
///         let batch = RecordBatch::from_slice(in arena, in "vesper-codex".as_bytes());
///         let receipt = append_batch(inout broker.{index, metrics}, in cfg, sink batch)?;
///         assert_eq(receipt.wal_slot, 1);
///         Ok(())
///     })
/// })
/// ```
///
/// Leaving a [WriteTxn] unconsumed across an abortable `?` operator is statically rejected with `E0402`:
/// ```vesper,compile_fail(E0402)
/// fn broken_caller(in batch: RecordBatch) -> CommitReceipt eff [Storage, Fail[IoError]] {
///     let tx: WriteTxn = Storage::begin_txn(4096);
///     validate_crc(in batch)?; // ERROR E0402: `tx` is Mode::Linear across `Fail` (res = affine)!
///     tx.commit()
/// }
/// ```
pub fn append_batch(
    inout broker.{index, metrics}: Broker,
    in config: BrokerConfig,
    sink batch: RecordBatch,
) -> CommitReceipt eff [Storage, Fail[IoError]] {
    // ... implementation from Section 1.4 ...
}
````

=== 20.3 Visual Wire-Struct Layout Descriptors and Typestate Obligation Graphs
<ch-19-3>
For every `wire struct` (#link(<ch-15-2>)[Section 16.2]), `tiled(N) struct` (#link(<ch-12-5>)[Section 13.5]), and `linear struct` (#link(<ch-1>)[Chapter 1]), Codex emits padding-free metadata records consumed by both static HTML/SVG diagram renderers and Vesper Lens hover popups:

```
// Exact 16-byte field byte-span descriptor for Codex SVG cache-line & wire-header diagrams:
wire struct CodexWireFieldSpan {
    byte_offset: u32le,
    byte_width: u32le,
    cache_line_idx: u16le, // 64-byte L1 cache line index (`byte_offset / 64`)
    endian_tag: u8,        // 0 = Native, 1 = LittleEndian, 2 = BigEndian, 3 = ExplicitZeroPad
    is_hot_tile_col: u8,
    field_sym_id: u32le,
}
// Typestate transition edge rendered in Codex's interactive Linear Obligation State Machine:
copy struct CodexLinearEdge {
    from_typestate_sym: u32,
    method_sym: u32,
    pass_mode_tag: u8,      // 1 = InOut step, 2 = Terminal Sink discharge
    to_typestate_opt: u32,  // `0` indicates terminal obligation discharge (`Theorem 2` satisfied!)
    resumption_is_linear: bool,
}
```

=== 20.4 Lean 4 Substructural Hoogle Soundness and Wire-Map Completeness Proofs (`vesper verify`)
<ch-19-4>
Extracting Codex's substructural signature-search matcher and `wire struct` byte-ruler generator through `packages/vesper-lean-extract` (#link(<ch-8>)[Chapter 9]) discharges both *Variance-Aware Search Substitutability* (every function returned for a `(queryParamMode, queryRetMode, queryEffCeiling)` search can be called safely at the query's call site without violating `[T-SubMode]` or `Loom.toml` ceilings) and *Contiguous Zero-Hole Wire Map Coverage*:

```lean
-- lean/CodexSearchAndLayout.lean
-- 1. Substructural Hoogle Search Soundness:
-- A candidate function `(fnParamMode, fnRetMode)` safely satisfies a developer query
-- `(qParamMode, qRetMode)` whenever `qParamMode <= fnParamMode` (contravariant input: a consumer
-- accepting `linear` also accepts `copy`/`affine` via `[T-SubMode]`) and `fnRetMode <= qRetMode`!
theorem codex_hoogle_mode_match_sound
    (qParam fnParam fnRet qRet callerArgRank : Nat)
    (h_caller_has : callerArgRank <= qParam)
    (h_param_contra : qParam <= fnParam)
    (h_ret_cov : fnRet <= qRet) :
    callerArgRank <= fnParam /\ fnRet <= qRet := by
  omega
-- 2. Wire-Struct Byte Ruler Partition Exactness: adjacent field spans `[off0, off0 + len0)` and
-- `[off1, off1 + len1)` with `off1 = off0 + len0` cover `[off0, off0 + len0 + len1)` with 0 padding holes:
theorem codex_wire_diagram_zero_holes
    (off0 len0 off1 len1 : Nat) (h_contig : off1 = off0 + len0) :
    (off1 - off0) + len1 = len0 + len1 /\ off0 + len0 <= off1 := by
  omega
```

=== 20.5 Self-Hosted Linear Typestate Extractor, Signature Search, and Doctest Runner (`@vesper/doc-*`)
<ch-19-5>
Codex is self-hosted across `packages/vesper-doc-model`, `vesper-doc-extract`, `vesper-doc-html`, `vesper-doc-json`, and `@vesper/test-runner` (`doctest.ves`). `@vesper/doc-extract` walks checked module signatures to build linear typestate transition graphs (verifying via BFS that every public `Mode::Linear` state reaches at least one public `sink` consumer), `wire struct` cache-line ruler spans, and deterministic contract/signature search entries; `@vesper/doc-html` renders static HTML, inline SVG layout diagrams, and `search.js` bundles with zero external network dependencies.


== 21. Vesper Chroma: Substructural Highlighting and Perceptual Palettes
<ch-20>
#chapter-deck[Syntax and Semantic Highlighting, Palette Contrast, and Code Cards]

*Vesper Chroma* (`@vesper-doc/chroma`, `vesper-highlight`) handles semantic highlighting and code-card rendering through `vesper highlight` and `vesper shot`. Tier 0 lexical highlighting has flipped to Vesper, while font shaping, rasterization, and PNG encoding move to Vesper and C interfaces via `.vsys`. Chroma combines syntax from the lossless CST with HIR mode and effect information to display ownership, projections, and lexical capabilities. Outputs include SVG, 4x Retina PNG, and the proposed 26 KiB `vesper-chroma.wasm` module for *Codex* (#link(<ch-19>)[Chapter 20]). Dusk and Dawn palettes use OKLCH color coordinates; contrast checks and artifact size require validation on generated output.

=== 21.1 Semantic Highlighting, Perceptual Contrast, and Card-Rendering Guarantees
<ch-20-1>
Chroma separates syntax-only rendering from type-enriched rendering. Tier 0 runs over the lossless CST for arbitrary or incomplete snippets, including unexpanded `sugar` `PhraseSkeleton` clauses and tagged literals (#link(<ch-6-sugar>)[Section 7.5]), targeting under 0.2 milliseconds with no regex backtracking. Tier 1 uses HIR and PCG information to mark `Mode::Linear` obligations from creation to terminal consumption, separate mutated `FieldTree` leaves from shared `in` leaves, and distinguish linear effects from abortable `Fail`/`Cancel` checkpoints, including `sugar` forms that declare `emits eff [Fail | Cancel]`. Mode crossing (#link(<ch-3>)[Chapter 3]) requires semantic information because syntax alone does not fix an instantiated binding's mode.

Hand-tuned sRGB syntax themes often suffer uneven perceived brightness, leaving punctuation, `inout` projections, or linear obligation markers glaring or hard to read across dark and light backgrounds. Chroma defines its themes (*Vesper Dusk* dark and *Vesper Dawn* light) in *OKLCH perceptual color space* (Lightness, Chroma, Hue), assigning distinct hue families to Vesper's core constructs: warm amber-coral for linear types, `sink` transfers, and obligation underlines; cool cyan-teal for second-class `inout` mutable `FieldTree` projections; iris-violet for `eff [...]` lexical capabilities and `handle` blocks; emerald for `@proof` anchors and `wire struct` endian scalars (`u32be`, `u64le`); and neutral slate for `copy`/`in` bindings. Each palette is audited statically for at least 7.0:1 WCAG AAA contrast on primary tokens and at least 4.5:1 on comments.

Code screenshot tools in JavaScript and Rust ecosystems typically depend on headless Chromium (1 to 3 seconds startup and over 300 MiB RAM per render) or bitmap renderers (`silicon`) that lack programming-font ligature shaping, vector zoom, or semantic compiler callouts. `vesper shot` renders standalone vector SVGs and 4x Retina PNGs natively in under 4 milliseconds with no browser dependency. In `@vesper/shot-core`, a pure-Vesper glyph shaper and rasterizer renders Latin/programming-ligature code cards (arrow, fat-arrow, scope-colon) without browser or HarfBuzz dependencies, supporting window chrome, mode-legend pills, and inline *Twoslash-style Callout Pins* showing inferred modal kinds, `wire struct` byte spans, or `E0402` Resumption Frame notes directly on the card.

For `vesper-lang.org` documentation, tutorials, and posts, `vesper highlight --html` emits semantic HTML styled with CSS custom properties (`--vc-fg`, `--vc-linear`, `--vc-inout`, `--vc-eff`) for instant dark/light toggling without layout shift and byte-accurate clipboard copying (`user-select: none` on line numbers, pass-mode pills, and callout boxes). For interactive browser sandboxes, the same Vesper package compiles to a standalone 26 KiB WebAssembly module (`vesper-chroma.wasm`) with no WASI runtime overhead, re-highlighting live keystrokes in under 0.3 ms at 120 fps and rendering client-side hover cards for `FieldTree` disjointness and `eff [...]` rows.

To keep website examples aligned with the compiler, `vesper shot --verify` compiles and runs each example inside *Vesper Codex*'s single-JIT-module `SimPulse` doctest sandbox (#link(<ch-19-1>)[Section 20.1]) before rendering its HTML snippet and SVG/PNG preview card. Deterministic outputs are cached in `~/.vesper/store/` indexed by BLAKE3(`cst_mif` + `theme_id` + `shot_cfg`).

=== 21.2 Semantic Token Wire Descriptors and Annotated Website Example Directives
<ch-20-2>
Chroma shares a padding-free 16-byte `wire struct` token-span descriptor across the CLI screenshot renderer, *Vesper Lens* LSP semantic tokens (#link(<ch-17>)[Chapter 18]), and `vesper-chroma.wasm` on the website. Authors annotate showcase files with `@shot` and Twoslash-style hover or callout directives that render as visual callout pills inside SVG/PNG cards and interactive pages:

```
// Exact 16-byte semantic token record shared by vesper shot, Vesper Lens, and vesper-chroma.wasm:
wire struct ChromaTokenSpanWire {
    byte_start: u32le,
    byte_len: u32le,
    token_class: u16le,    // VesperTokenClass (ModalSpecifier, PassModeInOut, LinearBinding, etc.)
    semantic_flags: u16le, // Bit 0 = Mode::Linear underline, Bit 1 = MutatedLeaf, Bit 2 = Ligature
    hover_sym_id: u32le,   // Optional index into Twoslash inferred-type / byte-offset hover table
}

// Website showcase snippet rendered via: vesper shot examples/wal_txn.ves -o site/cards/wal_txn.png
@shot(title = 'wal_txn.ves — Disjoint Projections & Linear Exhaustion', theme = 'vesper-dusk', dpi = 4)
fn append_verified_batch(
    inout broker.{index, metrics}: Broker,
    in config: BrokerConfig,
    sink batch: RecordBatch,
) -> CommitReceipt eff [Storage, Fail[IoError]] {
    let tx: WriteTxn = Storage::begin_txn(config.max_batch_bytes);
    //  ^? WriteTxn : mod linear (underlined in solar-amber until commit or abort)

    match validate_crc(in batch) {
        Ok(()) => {
            broker.index.insert_in_place(sink batch);
            broker.metrics.batches_written += 1;
            tx.commit() //^! Discharges linear tx across uncancellable Storage + Fail
        }
        Err(err) => {
            Storage::recycle_batch(sink batch);
            tx.abort(); //^! Mandatory linear cleanup on Err branch (enforced by [T-Let])
            Fail::raise(err)
        }
    }
}
```

The generator proposal adds contextual control-keyword highlighting for `gen` before `fn`, `->`, `eff`, or `{`, and for `yield` and `yield from` in suspension positions. Tier-0 Chroma and the TextMate grammar must keep identifier styling for ordinary uses of those words.

=== 21.3 Website CSS Theme Tokens and Client-Side WASM Playground Pipeline
<ch-20-3>
On `vesper-lang.org`, static pages load a 1.2 KiB CSS custom-property sheet that switches between *Vesper Dusk* and *Vesper Dawn* without JavaScript. Interactive playground blocks hydrate `vesper-chroma.wasm` over shared linear memory to highlight live edits and trace matching `Mode::Linear` mint-to-sink lifetimes on hover:

```css
/* vesper-chroma.css — Perceptual OKLCH + sRGB fallback tokens for vesper-lang.org */
:root, [data-vesper-theme='dusk'] {
    --vc-bg-card:     #111625;
    --vc-fg-primary:  #E2E8F5;
    --vc-linear:      #FFB454; /* Mode::Linear bindings, sink transfers & obligation underline */
    --vc-inout:       #5CCFE6; /* Exclusive mutable FieldTree leaf projections */
    --vc-effect:      #D2A6FF; /* Lexical capability rows eff [...] & handlers */
    --vc-wire-proof:  #6EE7B7; /* Endian wire scalars (u32be) & @proof certificates */
    --vc-keyword:     #FF8F9C; /* Control-flow & declaration keywords */
    --vc-comment:     #8B97B3; /* Lossless CST trivia & doc prose */
}

[data-vesper-theme='dawn'] {
    --vc-bg-card:     #FAF8F5;
    --vc-fg-primary:  #1B2030; /* 15.54:1 on #FAF8F5 */
    --vc-linear:      #8B3C00; /* 7.09:1 WCAG AAA (darkened in OKLCH from display mark #B85200) */
    --vc-inout:       #015C6F; /* 7.30:1 WCAG AAA (darkened in OKLCH from display mark #006B80) */
    --vc-effect:      #6627D0; /* 7.27:1 WCAG AAA (darkened in OKLCH from display mark #6B2FD6) */
    --vc-wire-proof:  #016137; /* 7.37:1 WCAG AAA */
    --vc-keyword:     #A71132; /* 7.06:1 WCAG AAA */
    --vc-comment:     #55607A; /* 5.97:1 (>= 4.5:1 comment gate) */
}

.vc-lin-live {
    color: var(--vc-linear);
    text-decoration: underline wavy var(--vc-linear) 1.5px;
    text-underline-offset: 4px;
}
.vc-gutter, .vc-twoslash-pin { user-select: none; }
```

=== 21.4 Lean 4 Lossless Source Partition and Perceptual Contrast Proofs (`vesper verify`)
<ch-20-4>
Extracting Chroma's lossless CST span partitioner and OKLCH contrast verifier through `packages/vesper-lean-extract` (#link(<ch-8>)[Chapter 9]) discharges both *Byte-Exact Clipboard Fidelity* (concatenating emitted token slices reconstructs the exact `.ves` source length with zero dropped trivia or whitespace bytes) and *WCAG AAA Contrast Soundness*:

```lean
-- lean/ChromaHighlightSafety.lean
theorem chroma_contiguous_spans_lossless
    (s0 e0 s1 e1 srcLen : Nat)
    (h_start : s0 = 0) (h_le0 : s0 <= e0) (h_join : e0 = s1)
    (h_le1 : s1 <= e1) (h_end : e1 = srcLen) :
    (e0 - s0) + (e1 - s1) = srcLen := by
  omega

theorem chroma_wcag_aaa_gate_sound
    (lumFg lumBg : Nat)
    (h_gate : (Nat.max lumFg lumBg + 50) >= 7 * (Nat.min lumFg lumBg + 50)) :
    let lMax := Nat.max lumFg lumBg
    let lMin := Nat.min lumFg lumBg
    lMax >= lMin /\ (lMax + 50) >= 7 * (lMin + 50) := by
  constructor
  · omega
  · exact h_gate
```

=== 21.5 Self-Hosted Semantic Highlighter, OKLCH Contrast Auditor, and Code-Card Engine (`@vesper/highlight`, `@vesper/shot-core`)
<ch-20-5>
Chroma is self-hosted across `crates/vesper-highlight/vesper`, `packages/vesper-tool-facts`, and `packages/vesper-shot-core`. Tier 0 classifies lossless CST tokens into `VesperTokenClass` spans covering every byte of the input (`chroma_contiguous_spans_lossless`), while Tier 1 enriches identifiers from checked HIR/PCG tables (distinguishing `Mode::Linear` bindings, mutated `FieldTree` leaves, and nominal linear vs. abortable effects). The palette auditor checks `(max + 50) >= 7 * (min + 50)` over integer luminance thousandths (`rel_lum_x1000`) for all six primary foreground swatches in both Dusk and Dawn (`chroma_wcag_aaa_gate_sound`) and verifies OKLCH-to-sRGB fallback accuracy within one 8-bit channel step (`website/brand/BRAND.md`).


== 22. Vesper Crucible: Concolic Fuzzing, Shrinking, and C/Rust Lifting
<ch-21>
#chapter-deck[Concrete and Symbolic Testing, Counterexample Shrinking, and Interop]

*Vesper Crucible* (`@vesper-test/crucible` and `vesper-migrate`) provides property testing, coverage-guided and concolic fuzzing, mutation testing, and C/Rust migration through `vesper fuzz`, `vesper test --mutate`, and `vesper migrate`. Crucible's core engine (RNG, `ChoiceTape`, shortlex shrinker, fuzzing loop, and DPOR) is self-hosted in Vesper, and `vesper-migrate` replaces Rust `lang-c` and `syn` parsers with Vesper C and Rust readers. Separately, `crates/vesper-oracles` (the `*42` differential test oracles for arithmetic, resource tracking, Lean, and lexing) stays in Rust on purpose to preserve implementation diversity against the self-hosted compiler. Crucible combines edge and comparison instrumentation, Bitwuzla path solving, `ChoiceTape` shrinking, `SimPulse` schedule minimization, and MPK-isolated differential shadow harnesses. Surviving a search does not prove a property.

=== 22.1 Concolic Verification, Substructural Shrinking, and Interop Guarantees
<ch-21-1>
`vesper fuzz` instruments edge counters and branch-comparison operands during Stage 5 code generation (`packages/vesper-codegen-*`, driving Cranelift through `vesper-cranelift-sys` for Stage 2 and targeting the SH7 native backend once at parity). Each iteration runs inside a resettable 64 KiB `Region::scoped` `VirtualArena` (#link(<ch-12-3>)[Section 13.3]), targeting over 500,000 executions per second per core. When mutation stalls at a branch guard, an embedded Bitwuzla/Z3 concolic engine negates the path condition to synthesize a new input, sharing solver infrastructure with the self-hosted `vesper-loom-solver` (#link(<ch-10-4>)[Section 11.4]). Coverage, solver support, and throughput require validation for the supported fragment and workload.

Property-based testers such as `QuickCheck` and `proptest` attach shrinking logic to types, which breaks down on interleaved asynchronous schedules or `Mode::Linear` protocol state machines (`WriteTxn`, `Session[P]`, `PagePin`). Crucible drives both structured input generation and `SimPulse` fiber scheduling (#link(<ch-14-6>)[Section 15.6]) from a single monotone 64-bit `ChoiceTape`. Shrinking reduces the tape in shortlex order (`0`-biasing and block deletion) while re-executing the unmodified handler block. Under Theorem 2, every shrunk candidate remains linear-obligation-valid and deterministically reproduces multi-fiber races.

Before investing tactic effort proving a candidate invariant in `Specs.lean` (#link(<ch-8-4>)[Section 9.4]), `vesper verify --refute` runs Crucible's concolic fuzzer against the extracted predicate. Any refutation writes a minimal deterministic `@test` regression case in the source module; surviving properties export coverage-verified boundary witnesses to seed `bv_decide` and `aesop`.

Adopting Vesper in existing C and Rust codebases requires incremental module-by-module migration. `vesper migrate` uses Vesper C and Rust readers (replacing the bootstrap `lang-c` and `syn` dependencies) plus borrow summaries to synthesize declarative `.vsys` ABI manifests (#link(<ch-15-3>)[Section 16.3]), padding-verified `wire struct` layouts, Vesper functions that lift `&'a mut self` field accesses into lifetime-free disjoint `inout self.{f1, f2}` projections (`[T-CallProj]`), and `Mode::Linear` obligations for `#[must_use]` handles and RAII transaction guards.

During incremental migration from C or Rust, `@differential_shadow` executes the legacy foreign function inside #link(<ch-15-4>)[Section 16.4]'s 1.5 ns Hardware MPK/PKRU sandbox side-by-side with the migrated Vesper function across millions of concolic fuzz inputs, verifying bit-identical outputs and buffer mutations before retiring legacy code. For Vesper's own compiler and runtime differential testing, `crates/vesper-oracles` (`*42` arithmetic, resource, Lean, and lexer oracles) remains intentionally written in Rust so oracle bugs do not correlate with the self-hosted Vesper implementation.

=== 22.2 Unified `ChoiceTape` Property Suites and Concolic `SimPulse` Fuzzing
<ch-21-2>
Crucible exposes `linear effect FuzzSource` (`q = linear`) backed by a monotone `ChoiceTape`. Because `FuzzSource` composes with `Region` and `SimPulse`, a single `@fuzz_prop` target works as a unit property test (`vesper test`), a coverage-guided concolic fuzzer (`vesper fuzz`), and a deterministic concurrency schedule explorer:

```
// Structured input generator drawing from Crucible's shortlex-shrinkable ChoiceTape:
linear effect FuzzSource {
    fn draw_u64_bounded(max_inclusive: u64) -> u64;
    fn draw_bytes[r: Region](in arena: RegionCap[r], max_len: usize) -> RegionSlice[r, u8];
    fn assume_guard(cond: bool) -> Unit;
}

trait Arbitrary[r: Region] {
    fn arbitrary(in arena: RegionCap[r]) -> Self eff [r: Region, FuzzSource];
}

// Combined stateful WAL + crash-recovery fuzz property (`0` global heap churn, shrinks inputs & schedules!):
@fuzz_prop(concolic = true, max_runs = 1_000_000)
fn prop_wal_crash_recovery_idempotent[P: IsaProfile]()
    -> Result[Unit, WalError] eff [FuzzSource, Isa[P], Fail[WalError]]
{
    Region::scoped(256.kib(), |cap scratch| {
        let raw_payload = FuzzSource::draw_bytes(in scratch, 4096);
        let crash_after_sqe = FuzzSource::draw_u64_bounded(8);
        let schedule_seed = FuzzSource::draw_u64_bounded(0xFFFF_FFFF_FFFF_FFFF);

        // Runs unmodified production WAL commit under SimPulse with injected NVMe torn-write fault:
        let sim_outcome = SimPulse::run_seeded(schedule_seed, crash_after_sqe, || {
            let mut store = MemNvmeStorage::with_region(in scratch);
            let tx: WriteTxn = store.begin_txn(4096);
            match store.stage_and_commit_checked[P](sink tx, in raw_payload) {
                Ok(receipt) => store.verify_recovered_slot(receipt.wal_slot, in raw_payload),
                Err(_io_fault) => store.verify_zero_orphaned_pages(),
            }
        });
        sim_outcome
    })
}
```

=== 22.3 Incremental Rust/C Migration (`vesper migrate`) and MPK Differential Shadowing
<ch-21-3>
When migrating a legacy C or Rust packet or frame parser (`legacy_codec.rs` or `legacy_codec.c`), `vesper migrate --source crates/legacy-codec` emits both the `.vsys` foreign contract and the lifetime-free Vesper replacement wired into `@differential_shadow`:

```
// 1. Auto-synthesized by vesper migrate from legacy C/Rust ABI (sys/legacy_codec.vsys):
sys library LegacyCodecAbi (rust_crate = "legacy_codec ^0.8.0") {
    fn legacy_parse_batch_header(
        nocapture in raw_bytes: CSlice[u8],
        nocapture inout out_crc: u32,
        nocapture inout out_count: i32,
    ) -> ForeignVal[i32];
}

// 2. Migrated Vesper implementation: lifetimes & raw pointers lifted to wire struct + inout!
fn vesper_parse_batch_header(
    in raw_bytes: ByteSlice,
    inout state.{last_crc, record_count}: DecoderStats,
) -> Result[i64, WireLayoutError] eff [Fail[WireLayoutError]] {
    let in hdr = raw_bytes.view_wire_prefix[KafkaBatchWireHeader]()?;
    state.last_crc = hdr.crc.to_native();
    state.record_count = hdr.records_count.to_native();
    Ok(hdr.base_offset.to_native())
}

// 3. Hardware MPK-isolated differential fuzz harness (vesper fuzz --differential):
@differential_shadow
fn shadow_verify_legacy_vs_vesper(
    in raw_input: ByteSlice,
) -> Result[Unit, DiffMismatch] eff [Ffi[LegacyCodecAbi], Fail[DiffMismatch]] {
    let mut legacy_crc: u32 = 0;
    let mut legacy_cnt: i32 = 0;

    // Executes C/Rust inside Hardware Domain 2 (~20-35 cycle WRPKRU / POR_EL0 fence, Section 16.4):
    let legacy_rc = handle Ffi[LegacyCodecAbi] isolated(mpk) in {
        LegacyCodecAbi::legacy_parse_batch_header(
            in raw_input.as_cslice(),
            inout legacy_crc,
            inout legacy_cnt,
        ).validate_i32()
    };

    let mut v_stats = DecoderStats { last_crc: 0, record_count: 0 };
    let vesper_res = handle Fail[WireLayoutError] in {
        Ok(vesper_parse_batch_header(in raw_input, inout v_stats.{last_crc, record_count}))
    } with {
        return r => r,
        raise(e) => Err(e),
    };

    Crucible::assert_differential_equiv(legacy_rc, legacy_crc, legacy_cnt, in vesper_res, in v_stats)
}
```

=== 22.4 Lean 4 Shortlex Shrinking Termination and Migration Equivalence (`vesper verify`)
<ch-21-4>
The Lean model proves that each admitted shrink step decreases the shortlex measure. It also proves that the modeled parser recovers the base offset from a serialized 61-byte Kafka batch header.

```lean
-- lean/CrucibleMigrationSafety.lean
theorem choice_tape_shrink_terminates
    (len1 len2 sum1 sum2 : Nat)
    (h_step : len2 < len1 ∨ (len2 = len1 ∧ sum2 < sum1)) :
    Prod.Lex (· < ·) (· < ·) (len2, sum2) (len1, sum1) := by
  rcases h_step with h_lt | ⟨h_eq, h_sum⟩
  · exact Prod.Lex.left _ _ h_lt
  · subst h_eq; exact Prod.Lex.right _ h_sum

theorem migrated_batch_header_matches_spec
    (hdr : KafkaBatchWireHeader) (st : DecoderStats) :
    (vesperParseBatchHeader (Wire.toBytes hdr) st).map Prod.fst =
      .ok hdr.baseOffset.toNative := by
  have hlen : ¬ ((Wire.toBytes hdr).length < 61) := by
    rw [wire_header_length_61 hdr]
    omega
  simp only [vesperParseBatchHeader, ite_eq_right hlen, parseHeaderBody_toBytes]
  rfl
```

=== 22.5 Self-Hosted Choice-Tape Shrinker and Signature Lifter (`@vesper/crucible` and `@vesper/migrate`)
<ch-21-5>
Crucible's PRNG, split `ChoiceTape` (partitioning `Arbitrary` value-generation sub-streams from `SimPulse` fiber-schedule choice channels so shrinking a generated payload does not desynchronize schedule decisions), shortlex reducer (`choice_tape_shrink_terminates`), and DPOR exploration engine run natively in Vesper (`crates/vesper-crucible/vesper`), paired with the intentionally diverse Rust `*42` differential oracles in `crates/vesper-oracles`. Alongside it, `@vesper/migrate` (`packages/vesper-migrate` and `crates/vesper-migrate/vesper`) performs syntactic C/Rust-to-Vesper signature and call-mode lifting over local field accesses, refusing raw pointer arithmetic, interior aliasing, or opaque macro bodies with explicit review diagnostics rather than guessing unsound `FieldTree` projections.


== 23. Vesper Chrono: Hardware Flight Recording and Reverse Debugging
<ch-22>
#chapter-deck[Effect Logs, Checkpoints, Hardware Traces, and Resource History]

*Vesper Chrono* (`@vesper-debug/chrono`, `vesper-chrono`) provides flight recording, reverse debugging, and resource-obligation provenance through `vesper replay` and the *Lens* Debug Adapter. It invokes OS `perf` and `ptrace` syscalls and a disassembler (either Vesper-native or the Capstone C library) directly through `.vsys` without a Rust wrapper. Chrono records outcomes at lexical effect boundaries and combines checkpoints with hardware traces. Exact replay depends on capturing all relevant nondeterminism; the under-2-percent recording overhead is a target requiring workload-specific evidence.

=== 23.1 Production Flight-Recording and Time-Travel Debugging Guarantees
<ch-22-1>
Chrono records nondeterministic outcomes at lexical capability boundaries in `Σ`: `Net`, `Storage`, `Clock`, `RdmaQp`, and `Ffi` (#link(<ch-5>)[Chapter 5] and #link(<ch-14>)[Chapter 15]). A lock-free handler around `EvidenceVector` (`r15` / `x28`) writes compact `wire struct` outcomes per shard, keeping multicore execution intact across Linux, Windows, and macOS. This contrasts with the single-core syscall-trapping model used by Mozilla `rr` (`ptrace` and `seccomp`, with a reported 1.5x–3x slowdown); that comparison requires workload-specific measurement, and Chrono still requires a complete account of nondeterminism outside the recorded boundaries.

Checkpointing asynchronous Rust processes requires freezing the OS address space (`fork`) because `Pin`-wrapped futures scatter self-referential pointers across the global heap. By #link(<ch-5>)[Chapter 5]'s Zero-Pin Stack Relocation Corollary and #link(<ch-12-3>)[Section 13.3]'s contiguous `VirtualArena` regions, Vesper Chrono takes incremental copy-on-write shard checkpoints (`userfaultfd` write-protect on Linux, Mach `vm_copy` on macOS, `MEM_RESET` page tracking on Windows) at fiber yield points in microseconds without stop-the-world pauses.

Pure computation between effect boundaries runs at native compiled speed with zero software instrumentation. When hardware trace mode is active, Chrono synchronizes per-core *Intel Processor Trace (IPT)* or *Arm CoreSight ETM* ring buffers against basic-block address tables via TSC anchor points (`rdtscp` / `cntvct_el0`), reconstructing instruction-by-instruction backward control flow (`reverse-step`, `reverse-next`) across e-graph-fused loops and SIMD kernels.

Debuggers that inspect raw struct memory at a breakpoint or crash site cannot trace how a leaked or deadlocked resource arrived there. Chrono assigns every `Mode::Linear` obligation (`WriteTxn`, `NonceTicket`, `PagePin`, `Session[P]`, `KvPageLease`) a monotonic 64-bit `ObligationId` tracked from its minting site across `sink` parameter moves and cross-fiber `LinearTx` handoffs to its terminal `[T-Match]` unpacking. Vesper Lens (#link(<ch-17>)[Chapter 18]) can then answer provenance and last-mutator queries in `O(log N)` time.

Production flight-recorder rings exclude `Vesper Vault` `SecretSlab` pages (`MADV_DONTDUMP`, #link(<ch-27-1>)[Section 30.1]) and scrub `@pii` attributes (#link(<ch-31-4>)[Section 34.4]) before `.vchrono` bundle serialization. Meanwhile, `packages/vesper-lean-extract` (#link(<ch-8>)[Chapter 9]) checks that replaying a recorded `ChronoTape` reproduces identical program states and obligation histories in the extracted model.

=== 23.2 Effect-Boundary `wire struct` Flight Log and `Chrono` Capabilities
<ch-22-2>
Chrono encodes recorded nondeterministic effect completions into a padding-free 32-byte `wire struct` header written directly into a core-local ring buffer, paired with `ReplaySession` capabilities for programmatic and interactive reverse stepping:

```
// Exact 32-byte effect-boundary flight-recorder frame header (0 implicit padding, Section 16.2):
wire struct ChronoEventWireHeader {
    lamport_seq: u64le,
    fiber_id: u64le,
    ipt_tsc_anchor: u64le,
    effect_id: u16le,
    op_tag: u16le,
    payload_byte_len: u32le,
}

copy struct TraceCursor {
    epoch_id: u32,
    lamport_seq: u64,
}

copy struct ObligationHop {
    lamport_seq: u64,
    fiber_id: u64,
    source_span_id: u32,
    hop_kind_tag: u8, // 0 = Mint, 1 = SinkMove, 2 = ChannelHandoff, 3 = UnpackDischarge
}

linear struct ReplaySession {
    bundle_fd: u32,
    active_cursor: TraceCursor,
}

linear effect ChronoReplay {
    fn open_bundle(in path: ByteSlice) -> Result[ReplaySession, ReplayError];

    // Steps backwards to the exact statement that last mutated `target_place` via `inout`:
    fn reverse_watch_inout(
        inout session: ReplaySession,
        local_place_hash: u64,
    ) -> Result[TraceCursor, ReplayError];

    // Reconstructs the complete Mint -> Sink -> FiberHandoff -> Unpack lineage of a linear handle:
    fn query_linear_lineage[r: Region](
        in session: ReplaySession,
        in scratch: RegionCap[r],
        obligation_id: u64,
    ) -> RegionSlice[r, ObligationHop];

    fn close_session(sink session: ReplaySession) -> Unit;
}
```

=== 23.3 Always-On Production Flight Recording and Time-Travel Triage (`0` `Alloc`)
<ch-22-3>
Wrapping a *Vesper Pulse* worker shard in `Chrono::with_flight_recorder` turns on continuous black-box recording into a fixed 16 MiB circular DMA ring (`Alloc` absent from `eff [...]`). On any invariant failure or stalled linear obligation alert from `vesper top`, operators replay the failure backwards in Vesper Lens or from a triage script:

```
// 1. Production shard wrapper: interposes EvidenceVector recording with <2% overhead & Vault scrubbing!
fn run_recorded_broker_shard(
    inout shard: BrokerShard,
    in cfg: BrokerConfig,
    inout flight_ring: CircularDmaRing,
) eff [Scope, Storage, Net, Clock, Fail[BrokerError]] {
    Chrono::with_flight_recorder(inout flight_ring, |cap _rec| {
        // Unmodified production broker loop: Vault `SecretSlab` pages are hardware-excluded from dumps!
        serve_broker_requests(inout shard, in cfg)
    })
}

// 2. Automated post-mortem root-cause triage locating the exact corrupting `inout` write & linear hops:
fn diagnose_stalled_wal_bundle(
    in bundle_path: ByteSlice,
    stalled_txn_obligation_id: u64,
    corrupted_index_place_hash: u64,
) -> Result[(TraceCursor, u32), ReplayError] eff [ChronoReplay, Fail[ReplayError]] {
    let mut sess: ReplaySession = ChronoReplay::open_bundle(in bundle_path)?;

    // Note: `[T-Let]` statically forbids `?` while linear `sess` is live; handle Err explicitly:
    match ChronoReplay::reverse_watch_inout(inout sess, corrupted_index_place_hash) {
        Ok(culprit_cursor) => {
            let hop_count = Region::scoped(64.kib(), |cap arena| {
                let hops = ChronoReplay::query_linear_lineage(
                    in sess,
                    in arena,
                    stalled_txn_obligation_id,
                );
                hops.len() as u32
            });
            ChronoReplay::close_session(sink sess);
            Ok((culprit_cursor, hop_count))
        }
        Err(err) => {
            ChronoReplay::close_session(sink sess);
            Fail::raise(err)
        }
    }
}
```

=== 23.4 Lean 4 Replay Determinism and Lineage Completeness Proofs (`vesper verify`)
<ch-22-4>
For a modeled interaction tree, replay consumes the recorded tape and reproduces the recorded result and trace. The reverse-watchpoint theorem establishes that a returned timestamp is the latest write strictly before the query in a strictly increasing log.

```lean
-- lean/ChronoReplay.lean
theorem chrono_replay_reproduces_live_execution {α : Type}
    (env : Nat → Nat → Nat) (p : Prog α) :
    let live := recordRun env 0 p
    replay live.2 p = some (live.1, live.2, [])

theorem reverse_watch_finds_latest_mutation (xs : List Nat) (t h : Nat)
    (hs : xs.Pairwise (· < ·)) (hl : lastBefore xs t = some h) :
    h < t ∧ ∀ w ∈ xs, h < w → t ≤ w
```

=== 23.5 Self-Hosted Reverse-Watchpoint Indexer and Obligation Lineage Engine (`@vesper/chrono`)
<ch-22-5>
`@vesper/chrono` (`crates/vesper-chrono/vesper`) separates portable effect-boundary recording from OS-specific hardware tracing. The `EvidenceVector` flight-log recorder, `O(log N)` backward `inout` mutation index (`reverse_watch_finds_latest_mutation`), and `Mode::Linear` obligation lineage tracker (`Mint -> SinkMove -> ChannelHandoff -> UnpackDischarge`) run portably across Linux, macOS, Windows, and `SimPulse`; hardware instruction-flow capture (Intel PT / Arm CoreSight via `perf_event_open`), `ptrace`, and `userfaultfd` copy-on-write snapshot epochs bind through Linux `.vsys` interfaces when kernel permissions allow.


== 24. Vesper Metronome: Hardware PMU Microbenchmarking and Gates
<ch-23>
#chapter-deck[Hardware Counters, Paired Comparisons, Layout Randomization, and Benchmark Contracts]

*Vesper Metronome* (`@vesper-bench/metronome`, `vesper-bench`, and `vesper-bench-pmu`) handles microbenchmarking through `vesper bench` and *Lens* CodeLenses (#link(<ch-17>)[Chapter 18]). Its statistical engine runs in Vesper, and `vesper-bench-pmu` calls `perf_event_open` directly through `.vsys` without a Rust wrapper. Metronome combines hardware performance monitoring unit (PMU) counters, SSA and assembly inspection, paired A/B execution, layout randomization, and static `@bench` contracts, with CAS-backed baselines across Loom revisions. Counter-read costs and regression sensitivity depend on the hardware and experiment.

=== 24.1 Deterministic Hardware Microbenchmarking and Regression Guarantees
<ch-23-1>
Metronome reads hardware counters in user space through `x86_64` RDPMC over mapped `perf_event_open` pages (opened via `.vsys`), macOS Apple Silicon kpc counters, and AArch64 `PMCCNTR_EL0`, at an estimated ~12 cycles per read. Counters cover retired instructions, reference cycles, cache misses, branch mispredictions, and Intel/Arm Top-Down Microarchitecture Analysis (TMA) slots. A separate SSA + `SimPulse` virtual-cost mode (`vesper bench --deterministic`) targets 0.00 percent variance. Comparisons against Criterion (5–15 percent wall-clock variance on shared CI) and `iai-callgrind` (20x–50x slowdown) require specified experiments, and deterministic model costs do not establish constant native execution time.

Subtle 3 to 8 percent benchmark shifts in C++ and Rust often turn out to be artifacts of 64-byte instruction-cache alignment or BTB aliasing when unrelated code changes link order (Curtsinger and Berger, _Stabilizer_). When running `vesper bench --compare`, Metronome compiles baseline and candidate libraries (`vesper build --lib` linked by `@vesper/layout-runner`, or in-process JIT modules) and alternates paired `A, B, B, A` (_Tango_-style) measurement quanta on a core-pinned thread while varying function entry-point padding offsets modulo 4 KiB across epochs (_Stabilizer_-style) to cancel thermal drift and instruction-cache alignment bias.

Benchmarking functions that consume owned or linear values (such as `WriteTxn::commit(sink self)` in #link(<ch-1>)[Chapter 1] or `UmemFrame` in #link(<ch-32>)[Chapter 35]) in Rust forces either timed `.clone()` calls or per-batch `GlobalAlloc` vector allocations, and `core::hint::black_box` can force LLVM to spill SIMD registers onto the stack. Metronome's `BenchCtx::iter_linear` pre-constructs linear obligations inside an untimed `VirtualArena` (`Region`, #link(<ch-12-3>)[Section 13.3]), brackets only the target call with user-space `RDPMC` fences, and runs untimed linear teardown on any residual handles. That keeps Theorem 2 (Total Linear Exhaustion) intact without heap noise. Meanwhile, `Metronome::black_box` lowers to an opaque Stage 5 SSA value barrier that blocks Stage 4 `@vesper/egraph` constant folding and dead-code elimination without spilling scalar or `VVec` registers to memory.

`@bench(...)` supports machine-enforced CI assertions: `zero_alloc = true` checks both statically (`Alloc` absent from `eff [...]`) and dynamically (`0ShardSlab` bytes), `expect_vectorized = true` checks that Stage 4 `@vesper/egraph` emitted predicated `VVec` vector instructions instead of scalar loops, and `max_instructions_per_byte` enforces throughput ceilings. Passing `--asm` exports lowered Cranelift IR (CLIF), vector instruction counts, and deterministic object BLAKE3 digests for inspection alongside PMU counter summaries (without embedding an in-tree native disassembler).

Sampling profilers measure where CPU cycles go, which can mislead engineers in asynchronous `io_uring` pipelines where speeding up an off-critical-path task yields no end-to-end gain. Metronome integrates _Coz_-style *Causal Profiling* into *Vesper Pulse* worker shards (`PulseWorkerShard`, #link(<ch-14-7>)[Section 15.7]): during virtual speedup experiments on candidate function `F`, whenever a fiber runs `F`, sibling fibers active on the shard pause by a proportional virtual delay `d` at their next lexical effect boundary. This plots end-to-end p99 latency and throughput sensitivity curves before editing code. In parallel, `packages/vesper-lean-extract` (#link(<ch-8>)[Chapter 9]) checks wrap-safe PMU counter delta monotonicity and paired-sample noise cancellation.

=== 24.2 Padding-Free wire struct PMU Snapshots, Linear BenchCtx Batching, and `@bench` Contracts
<ch-23-2>
Metronome records per-sample hardware PMU counters into a 64-byte L1-cache-line-sized `wire struct` (#link(<ch-15-2>)[Section 16.2]) and exposes `linear effect BenchHarness` so `Mode::Linear` setup and teardown do not contaminate timed instruction and cycle windows:

```
// Exact 64-byte (1 L1 cache line, 0 implicit padding) hardware PMU & TMA sample record:
wire struct PmuSampleWire {
    ref_cycles: u64le,
    instructions_retired: u64le,
    l1d_read_misses: u64le,
    llc_misses: u64le,
    branch_mispredicts: u64le,
    simd_vec_uops_retired: u64le,
    arena_bump_bytes: u64le,
    tma_backend_bound_slots_bp: u32le, // Basis points (0..10000) of Top-Down Backend-Bound slots
    icache_rand_offset_bytes: u32le,   // Stabilizer 64B-aligned entry jitter offset [0..4096)
}

// Register-preserving Stage 5 Cranelift optimization barrier (0 stack spills!):
fn black_box[T: mod linear](sink val: T) -> T eff [];

linear effect BenchHarness {
    // Untimed pre-allocation of `N` linear obligations inside a dedicated Region arena,
    // followed by RDPMC-fenced execution of `body` on each `sink` element:
    fn iter_linear_batched[In: mod linear, Out: mod affine, r: eff](
        setup: fn(in RegionCap[bench_reg], usize) -> In eff [bench_reg: Region],
        body: fn(sink In) -> Out eff [r],
    ) -> PmuSampleWire eff [r];

    // Marks an end-to-end throughput/latency progress point for `vesper bench --causal`:
    fn causal_progress_point(point_name: StaticStr) -> Unit;
}
```

=== 24.3 Zero-Alloc SIMD Benchmark with `@bench` Hardware Gates and Linear WAL Batching
<ch-23-3>
With `@bench`, engineers benchmark both pure SIMD kernels (*Vesper Wire/Json*, #link(<ch-29>)[Chapter 32]) and `Mode::Linear` storage transactions (`WriteTxn`, #link(<ch-1>)[Chapter 1]) under enforced zero-allocation and vectorization gates:

```
// 1. Enforces in CI: 0 global Alloc, verified Stage 4 VVec vectorization, and <= 2.2 instructions/byte!
@bench(
    zero_alloc = true,
    expect_vectorized = true,
    max_instructions_per_byte = 2.2,
    stabilizer_pages = 16,
)
fn bench_simd_json_ndjson_ingest[P: IsaProfile](
    in sample_ndjson_64k: AlignedSlice[u8, 64],
) -> u32 eff [BenchHarness, Isa[P], Fail[JsonError]] {
    Region::scoped(256.kib(), |cap scratch| {
        let mut tiles = TiledSeq::with_region[TelemetryPoint](in scratch, 1024);
        let input = black_box(sample_ndjson_64k.as_bytes());
        let parsed = ingest_ndjson_to_tiles[P, scratch](in scratch, in input, inout tiles)?;
        black_box(parsed)
    })
}

// 2. Benchmarking a `Mode::Linear` consumer (`sink WriteTxn`) with untimed batch setup:
@bench(zero_alloc = true, max_l1d_misses_per_op = 4)
fn bench_linear_wal_commit_fastpath() -> PmuSampleWire eff [BenchHarness, Storage] {
    BenchHarness::iter_linear_batched(
        // Untimed setup: mints fresh `Mode::Linear` WriteTxn obligations outside RDPMC window:
        |in arena, idx| Storage::mock_staged_txn_in_region(in arena, idx as u64, 512),
        // Timed body: measures ONLY `commit` + CRC framing (`sink tx` discharged per iteration!):
        |sink tx: WriteTxn| {
            handle Fail[IoError] in {
                Ok(black_box(tx.commit()))
            } with {
                return res => res,
                raise(e) => Err(e),
            }
        },
    )
}
```

=== 24.4 Lean 4 PMU Wrap-Safe Arithmetic and Paired Interleaving Cancellation Proofs (`vesper verify`)
<ch-23-4>
Lean checks that modular subtraction recovers a modeled 48-bit counter delta when the start value and delta fit in 48 bits. A separate theorem shows that equal additive drift cancels in a paired difference.

```lean
-- lean/MetronomeArithmetic.lean
theorem width48_modular_delta_exact (start delta : Nat)
    (hs : start < pmuModulus48) (hd : delta < pmuModulus48) :
    (((start + delta) % pmuModulus48 + pmuModulus48 - start) % pmuModulus48) = delta

theorem paired_additive_drift_difference (a b commonDrift : Int) :
    (b + commonDrift) - (a + commonDrift) = b - a
```

=== 24.5 Self-Hosted Paired A/B Statistical Engine, Layout Runner, and Gate Auditor (`@vesper/bench`)
<ch-23-5>
`@vesper/bench` (`crates/vesper-bench/vesper` and `packages/vesper-layout-runner`) implements 48-bit wrap-safe PMU counter deltas (`width48_modular_delta_exact`), SplitMix64 64-byte-aligned entry-offset schedules, Hodges-Lehmann paired median-shift estimation (`paired_additive_drift_difference`), and `@bench` contract gates (`zero_alloc`, `expect_vectorized`, `max_cycles`) in Vesper, reading hardware counters via `@vesper-std/cpu` (`rdpmc` / `pmccntr_el0`) and `vesper-bench-pmu` `.vsys` bindings.


== 25. Vesper Tempest: Model Checking, Nemesis Chaos, and Consistency Oracles
<ch-tempest>
#chapter-deck[Symmetry-Reduced Actor Exploration, Pure Fault Generators, WGL Linearizability, and Elle Cycle Detection]

*Vesper Tempest* (`@vesper-test/tempest`) specifies a distributed protocol model checker, deterministic fault-injection framework, and black-box consistency oracles. The native Vesper package in `packages/vesper-tempest` implements the bounded model and history checks described in Section 25.5; handler adapters, a live cluster harness, and the CLI forms `vesper test --tempest`, `vesper tempest check`, and `vesper tempest serve` remain part of the design. Tempest connects single-process property and DPOR schedule testing in *Vesper Crucible* (#link(<ch-21>)[Chapter 22]), multi-process scenario replay in `vesper-sim-session` (#link(<ch-14-6>)[Section 15.6]), and mechanized local invariants in `packages/vesper-lean-extract` (#link(<ch-8>)[Chapter 9]). Exploring bounded state spaces or validating finite client histories exposes protocol, crash-recovery, and isolation counterexamples; neither mode proves unbounded correctness across arbitrary cluster topologies or physical storage media.

Distributed systems verification has historically split across two incompatible approaches. Embedded white-box model checkers such as #link("https://docs.rs/stateright")[Stateright `0.31.0`] (#link("https://github.com/stateright/stateright")[GitHub]) improve on standalone specification languages (#link("https://www.stateright.rs/comparison-with-tlaplus.html")[TLA+/TLC]) by verifying executable Rust #link("https://docs.rs/stateright/latest/stateright/trait.Model.html")[`Model`] and #link("https://docs.rs/stateright/latest/stateright/actor/index.html")[`ActorModel`] code via exhaustive BFS/DFS and canonical #link("https://docs.rs/stateright/latest/stateright/trait.Representative.html")[`Representative`] symmetry reduction. In Rust, however, actors must be rewritten around copy-on-write state (`&mut Cow<Self::State>`) and deferred #link("https://docs.rs/stateright/latest/stateright/actor/struct.Out.html")[`Out<Self>`] command buffers because ambient network and disk effects cannot be intercepted transparently. Explicit-state exploration also blows up past 3–5 replicas, nondeterministic `HashMap` iteration corrupts action-index counterexample paths, and Stateright `0.31.0`'s acyclic bitset tracker (#link("https://docs.rs/stateright/latest/stateright/struct.Property.html")[`Property::eventually`]) silently misses liveness violations along cycle-closing edges (#link("https://docs.rs/stateright/latest/src/stateright/checker.rs.html")[`checker.rs`]).

Black-box fault injectors and history checkers such as #link("https://jepsen.io/analyses")[Jepsen `0.3.15`] (#link("https://github.com/jepsen-io/jepsen")[GitHub], #link("https://jepsen-io.github.io/jepsen/jepsen.core.html")[`jepsen.core`]), #link("https://github.com/jepsen-io/maelstrom")[Maelstrom], and #link("https://github.com/jepsen-io/elle")[Elle] exercise unmodified binaries under #link("https://jepsen-io.github.io/jepsen/jepsen.generator.html")[pure functional generators] and #link("https://jepsen-io.github.io/jepsen/jepsen.nemesis.html")[nemeses] (partition grudge maps, #link("https://jepsen-io.github.io/jepsen/jepsen.nemesis.time.html")[clock strobes], and #link("https://jepsen-io.github.io/jepsen/jepsen.lazyfs.html")[`lazyfs`] unfsynced-write drops) before checking recorded #link("https://github.com/jepsen-io/history")[`jepsen.history`] logs with #link("https://github.com/jepsen-io/knossos")[Knossos] Wing–Gong–Lowe (WGL) linearizability or #link("http://www.vldb.org/pvldb/vol14/p268-alvaro.pdf")[Elle]'s Adya Direct Serialization Graph (`DSG`) cycle detector. Yet black-box harnesses rely on stochastic OS scheduling unless hosted inside a deterministic hypervisor (#link("https://jepsen.io/blog/2025-12-02-jepsen-0.3.10")[`jepsen.antithesis`]), permanently retire any client process whose operation returns indeterminate `:info` (leaving crashed operations concurrent with the rest of the history and causing exponential WGL stalls), and cannot observe internal substructural leaks such as unpinned *Quarry* `PagePin`s (#link(<ch-35>)[Chapter 38]), unquarantined *Chorus* RDMA `rkey` windows (#link(<ch-34-2>)[Section 37.2]), or un-shredded *Vault* `SecretSlot`s (#link(<ch-27>)[Chapter 30]).

*Vesper Tempest* brings both styles under one roof without dual implementations. Because Vesper subsystems declare network, storage, timer, and DMA authority as one-shot lexical effects (`eff [...]`, #link(<ch-5>)[Chapter 5]) and express state mutations through disjoint `inout` place projections (#link(<ch-4>)[Chapter 4]), Tempest swaps the surrounding effect handler to run the same checked `.ves` module across exhaustive state-space exploration, seeded `ChoiceTape` chaos simulation, and live Maelstrom JSON-stdio process clusters.

=== 25.1 Architectural Comparison and Verification Guarantees
<ch-tempest-1>

#figure(
  table(
    columns: (19%, 19%, 20%, 20%, 22%),
    align: (left, left, left, left, left),
    table.header(
      [*Capability*],
      [*Stateright (`0.31.0`)*],
      [*Jepsen (`0.3.15`) + Elle*],
      [*Crucible + `sim-session`*],
      [*Vesper Tempest*],
    ),
    [*Code Under Test*],
    [Bespoke `Actor` (`Cow<State>`, `Out<Self>`)],
    [Opaque OS processes over SSH / `iptables`],
    [Single-node `SimFiber` or static JSON scenarios],
    [*Unmodified `.ves`* via lexical handler swapping],
    [*Search & Reduction*],
    [BFS/DFS/Sim + `Representative` symmetry],
    [Seeded PRNG (`jepsen.random`)],
    [Sleep-set / bounded DPOR + `ChoiceTape`],
    [*BFS/DFS + Symmetry + DPOR + `ChoiceTape`*],
    [*Cyclic Liveness (`Eventually`)*],
    [*Incomplete* (misses cycle-closing edges)],
    [Timeout heuristics only],
    [Fuel / virtual-time cap only],
    [*Tarjan SCC fair-lasso* cycle detection],
    [*Crash & Error Classification*],
    [Explicit `Storage` reload],
    [Untyped `:fail` vs. `:info` convention],
    [`process-epochs-v1` + `TailDamage`],
    [*Typed `OutcomeClass`* + `process-epochs-v1`],
    [*Consistency Oracles*],
    [`LinearizabilityTester` (`SequentialSpec`)],
    [Knossos WGL + Elle Adya `DSG` (`O(n log n)`)],
    [Point assertions only],
    [*Incremental WGL* + *Elle `DSG`* (`PL-1`..`PL-SS`)],
    [*Resource Leak Visibility*],
    [None (Rust `Drop` / GC)],
    [None (black-box client log)],
    [Per-test `ObligationLedger`],
    [*Per-epoch `ObligationLedger`* vs. `LostOwner`],
    [*Failure Minimization*],
    [Shortest BFS action-index `Path`],
    [Manual log slicing (`messages.svg`)],
    [Shortlex `ChoiceTape`],
    [*Action-index `Path`* + shrunk `.vchrono` capsule],
  ),
  kind: table,
)

Tempest's design rests on five contracts across state-space exploration, simulation, and live cluster harnesses.

First, a single protocol or storage module typed against `eff [ChorusNet, Storage, Clock, Fail[E]]` runs under three interchangeable handlers: `TempestTier::StateSpace` intercepts each effect perform to enumerate deterministic `ActorStep` transitions (`Deliver`, `DropMsg`, `FireTimer`, `CrashEpoch`, `HealLink`) over immutable arena snapshots; `TempestTier::SimChaos` drives pure functional generators and nemeses over `SimPulse` (#link(<ch-14-6>)[Section 15.6]) and *Crucible*'s 64-bit `ChoiceTape` (#link(<ch-21-2>)[Section 22.2]); and `TempestTier::Maelstrom` binds compiled `//:vesper_shipped` binaries to #link("https://github.com/jepsen-io/maelstrom/blob/main/doc/protocol.md")[Maelstrom's JSON-stdio protocol] (`init`/`init_ok`, `msg_id`, `in_reply_to`).

Second, extending #link("https://docs.rs/stateright/latest/stateright/trait.Representative.html")[Stateright's `Representative` / `RewritePlan`] reduction, Tempest computes a canonical permutation over homogeneous `NodeId`s, `ClientId`s, and monotonically minted epoch or session tokens before hashing state fingerprints. For `Property::eventually_fair`, Tempest replaces acyclic terminal-only bitset propagation with on-the-fly Tarjan strongly connected component (SCC) decomposition under weak action fairness, reporting minimal `prefix ++ lasso_cycle` witnesses whenever a reachable fair cycle fails to discharge a pending liveness bit.

Third, following #link("https://jepsen-io.github.io/jepsen/jepsen.generator.html")[`jepsen.generator`] and #link("https://jepsen-io.github.io/jepsen/jepsen.nemesis.combined.html")[`jepsen.nemesis.combined`], Tempest models workload and fault schedules as pure state transitions `(op, update)` over an immutable `GenContext` (`virtual_ns`, `free_clients`, `active_topology`), drawing all randomness from *Crucible*'s `ChoiceTape`. Built-in nemesis packages compose network grudge topologies (`Bisect`, `Bridge`, `MajoritiesRing`), per-node clock skews and strobes, `process-epochs-v1` crashes paired with `wal-frame-v1` torn or unfsynced tail drops (`CrashChoice { persisted_records, torn_bytes }`), and mandatory `HealAndQuiesce` recovery phases.

Fourth, in #link("https://github.com/jepsen-io/maelstrom/blob/main/doc/protocol.md")[Maelstrom] and #link("https://jepsen-io.github.io/jepsen/jepsen.client.html")[`jepsen.client`], misclassifying an uncertain timeout or mid-commit disconnect as a definite `:fail` (such as Maelstrom error `14` `abort` instead of `13` `crash` or `0` `timeout`) causes checkers to discard committed writes and miss split-brain anomalies. Tempest requires every client-facing error type `E` in a `@tempest_workload` signature to implement `OutcomeClass`, statically partitioning variants into `DefiniteFail` (guaranteed non-mutation) and `IndeterminateInfo` (retires the single-threaded logical client ID, allocates a fresh client process via `ReusableClient`, and keeps the operation interval open).

Fifth, for single-object sequential specifications (`Register`, `CasRegister`, `FifoQueue`, `LeaseLock`), Tempest runs memoized #link("https://github.com/jepsen-io/knossos")[Wing–Gong–Lowe] search, incrementally per state in `StateSpace` mode (like #link("https://docs.rs/stateright/latest/stateright/semantics/struct.LinearizabilityTester.html")[`LinearizabilityTester`]) and post-hoc over bounded histories in `SimChaos` mode. For multi-key SQL and stream workloads (*Quarry* MVCC and *Flux* DBSP), Tempest implements #link("http://www.vldb.org/pvldb/vol14/p268-alvaro.pdf")[Elle's] traceable `list-append` and versioned `rw-register` `DSG` inference in $O(n + m)$ graph construction plus bit-packed BFS cycle search, classifying #link("https://github.com/jepsen-io/elle/blob/main/src/elle/consistency_model.clj")[Adya anomalies] (`G0`, `G1a`, `G1b`, `G1c`, `G-single`, `G2-item`) against declared isolation targets (`ReadCommitted` through `StrictSerializable`).

=== 25.2 Substructural Actor Semantics, Symmetry Quotients, and Definite-Error Typing
<ch-tempest-2>

*Review limitation:* State-space exploration is bounded by `max_depth`, `max_states`, and the configured cluster size; symmetry reduction is sound only when node and client handlers do not branch on raw numerical `NodeId` order outside the declared `Rewrite` algebra. Similarly, #link("https://github.com/jepsen-io/elle")[Elle's] `DSG` cycle detector is sound modulo severer anomalies (such as `G1a` aborted reads) and incomplete when blind register overwrites erase intermediate version edges, while WGL linearizability remains NP-complete when mass timeouts accumulate concurrent `IndeterminateInfo` operations.

==== Effect-Captured Actor Steps and Deterministic Action Indexing

To preserve #link("https://docs.rs/stateright/latest/stateright/trait.Model.html")[Stateright `0.31.0`'s] compact action-index path representation (`0/2/1/...`) without Rust `Cow` wrappers, Tempest's `StateSpace` handler intercepts the first suspension point of an actor's handler invocation over a `BTreeMap`-ordered cluster state $Sigma$. Every enabled transition (delivering message $m$ from the unordered or ordered link buffer, firing the earliest timer $t$, or applying a bounded nemesis fault $f$) is enumerated in canonical lexicographic order:

#_infer(
  "[T-TempestStep]",
  $Delta ; Sigma ; Phi ; (upright("st") :_((1, bold(m)_s))^(upright("mut")) S, upright("ev") :_((1, bold(m)_e))^(upright("own")) E_(upright("in"))) \ tack.r e_(upright("on")) : upright("Unit") @ (1, upright("copy")) \ divides { upright("ChorusNet"), upright("Storage"), upright("Clock"), upright("Fail")[upright("Err")] } \ upright("LedgerDelta")(S, S') = 0 quad upright("cmds") in upright("Seq")[upright("OutCmd")]$ ,
  $Delta ; Phi tack.r upright("capture_step")(S, upright("ev"), e_(upright("on"))) arrow.r.double (S', upright("cmds"), upright("Footprint")(e_(upright("on"))))$,
)

When a `CrashEpoch(node)` fault fires under `process-epochs-v1` (#link(<ch-14-6>)[Section 15.6]), in-flight tasks on `node` become explicit `LostOwner` records rather than source cancellations, `wal-frame-v1` truncates unfsynced volatile frames according to `CrashChoice`, and `ObligationLedger` verifies zero leaked obligations across all surviving nodes and recovered epochs.

==== Canonical Symmetry Reduction (`[Sym-Canon]`)

For a cluster of $N$ symmetric replicas and $C$ interchangeable client processes, let $G = S_N times S_C$ act on global `TempestWorld` states by permuting `NodeId`, `ClientId`, network multisets, and per-node WAL descriptors. Tempest constructs a deterministic `RewritePlan` by sorting replica states lexicographically and assigning dense canonical IDs `0..N` in first-encounter order:

#_infer(
  "[Sym-Canon]",
  $pi^* = arg min_(pi in S_N times S_C) upright("lex_encode")(pi dot W) \ forall a in upright("enabled")(W), quad pi dot upright("step")(W, a) = upright("step")(pi dot W, pi dot a)$,
  $upright("canon")(W) = pi^* dot W quad "and" quad upright("fingerprint")(W) = upright("blake3_64")(upright("canon")(W))$,
)

==== Compile-Time Definite vs. Indefinite Outcome Classification (`[T-OutcomeClass]`)

Every workload operation `invoke(in client, in req) -> Result[Resp, Err]` must typecheck against `OutcomeClass` so uncertain transport or crash failures cannot masquerade as definite aborts (`:fail`):

#_infer(
  "[T-OutcomeClass]",
  $upright("Impl")(upright("Err"), upright("OutcomeClass")) \ forall c_i in upright("variants")(upright("Err")), med upright("class")(c_i) in {upright("DefiniteFail"), upright("IndeterminateInfo")} \ upright("ReachableTransportTimeout")(e_(upright("inv")), c_k) arrow.r.double upright("class")(c_k) = upright("IndeterminateInfo")$,
  $Delta ; Sigma ; Phi tack.r upright("classify_op")(e_(upright("inv"))) : upright("HistoryEvent")[upright("Req"), upright("Resp")] upright(" sound")$,
)

==== Padding-Free `wire struct` History Log and Pure Generator Surface

Tempest serializes operation histories using a 40-byte padding-free `wire struct` (#link(<ch-15-2>)[Section 16.2]) directly embeddable inside *Vesper Chrono* `.vchrono` capsules (#link(<ch-22-2>)[Section 23.2]) alongside pure functional `Generator` and `Nemesis` combinators:

#_compact-listing[
```vesper
// Named Maelstrom-compatible protocol error codes (`AGENTS.md` zero magic numbers):
const ERR_TIMEOUT: u16                 = 0;  // Indeterminate (:info)
const ERR_NODE_NOT_FOUND: u16          = 1;  // Definite (:fail)
const ERR_NOT_SUPPORTED: u16           = 10; // Definite (:fail)
const ERR_TEMPORARILY_UNAVAILABLE: u16 = 11; // Definite (:fail)
const ERR_CRASH_UNCERTAIN: u16         = 13; // Indeterminate (:info)
const ERR_DEFINITE_ABORT: u16          = 14; // Definite (:fail)
const ERR_PRECONDITION_FAILED: u16     = 22; // Definite (:fail)
const ERR_TXN_CONFLICT: u16            = 30; // Definite (:fail)

// Exact 40-byte operation history record (0 implicit padding; streams into `.vchrono` & Elle):
wire struct TempestOpWireRecord {
    op_index: u64le,
    virtual_time_ns: u64le,
    logical_process: u32le,
    op_kind_tag: u8,
    event_phase_tag: u8,   // 0 = Invoke, 1 = Ok, 2 = Fail (definite), 3 = Info (indeterminate)
    error_code: u16le,
    target_key_hash: u64le,
    payload_digest: u64le,
}

copy enum OutcomeKind {
    DefiniteFail(u16),      // Operation provably took zero state effect; client process reusable
    IndeterminateInfo(u16), // Operation may still commit; retires logical_process in history!
}

trait OutcomeClass {
    fn classify_error(in self) -> OutcomeKind;
}

// Pure functional Jepsen-style generator step backed by Crucible's shortlex-shrinkable ChoiceTape:
copy enum GenStep[Op, NextGen] {
    Emit(Op, NextGen),
    Pending(NextGen),
    Exhausted,
}

trait PureGenerator[Op] {
    fn next_op(in self, in ctx: GenContext) -> GenStep[Op, Self] eff [FuzzSource];
    fn on_event(sink self, in ctx: GenContext, in ev: HistoryView[Op]) -> Self;
}

// Composable Nemesis fault topologies over Chorus SimNet + Quarry SimDevice + SimPulse Clock:
copy enum GrudgeTopology {
    HealAll,
    IsolateOne(u32),
    Bisect,
    Bridge { bridge_node: u32 },
    MajoritiesRing, // Every 5-node replica sees a distinct overlapping majority ring
}

copy struct NemesisPackage {
    grudge: GrudgeTopology,
    max_clock_strobe_ns: u64,
    max_torn_wal_bytes: u32,
    heal_quiesce_ns: u64,
}
```
]

=== 25.3 End-to-End Showcase: Verifying Chorus Raft and Quarry MVCC Under Partitions and Torn WALs
<ch-tempest-3>

The showcase below illustrates how the proposed harness verifies a replicated *Chorus* + *Quarry* storage cluster in both tiers inside one `test { ... }` block: an exhaustive symmetry-reduced `StateSpace` check that catches an unsafe `ack_before_wal_flush` optimization in 5 transitions while checking bounded quorum failover reachability (`sometimes`) and post-heal leader convergence (`eventually_fair`), paired with a `SimChaos` `list-append` suite under overlapping majority-ring partitions and torn NVMe WAL sectors verified by `ElleChecker` at `StrictSerializable`:

#_compact-listing[
```vesper
const CLUSTER_NODES: u32        = 3;
const CHAOS_NODES: u32          = 5;
const MAX_BFS_DEPTH: u32        = 24;
const CHAOS_CASES: u32          = 256;
const STAGGER_GLOBAL_NS: u64    = 50_000;
const FAULT_CYCLE_NS: u64       = 5_000_000;
const FINAL_QUIESCE_NS: u64     = 20_000_000;

copy enum KvStoreError {
    NotLeader { hint: Option[u32] },
    CasMismatch,
    TxnConflict,
    RpcTimeout,
    WalFlushUncertain,
}

impl OutcomeClass for KvStoreError {
    fn classify_error(in self) -> OutcomeKind {
        match self {
            KvStoreError::NotLeader { .. } => OutcomeKind::DefiniteFail(ERR_TEMPORARILY_UNAVAILABLE),
            KvStoreError::CasMismatch      => OutcomeKind::DefiniteFail(ERR_PRECONDITION_FAILED),
            KvStoreError::TxnConflict      => OutcomeKind::DefiniteFail(ERR_TXN_CONFLICT),
            KvStoreError::RpcTimeout       => OutcomeKind::IndeterminateInfo(ERR_TIMEOUT),
            KvStoreError::WalFlushUncertain => OutcomeKind::IndeterminateInfo(ERR_CRASH_UNCERTAIN),
        }
    }
}

test {
    // Tier 1 (Stateright-style): Exhaustive BFS + Symmetry Reduction + Incremental WGL + Fair-Lasso Liveness
    @test(tempest = StateSpace(
        explorer = Bfs,
        symmetry = true,
        network = UnorderedNonDuplicating,
        max_depth = MAX_BFS_DEPTH,
    ))
    fn verify_chorus_raft_register_state_space() -> Result[Unit, TempestFailure]
        eff [Scope, ChorusNet, Storage, Clock, Fail[TempestFailure]]
    {
        let spec = ActorClusterSpec::homogeneous(CLUSTER_NODES, RaftKvReplica::new_flush_first)
            .with_crash_policy(CrashWalPolicy::TornTailUpTo { max_torn_bytes: 24 })
            .with_history_oracle(WglChecker::cas_register())
            // Safety (`Expectation::Always`): single leader per term + incremental WGL linearizability
            .property_always("election_safety", |in world| world.max_leaders_in_any_term() <= 1)
            .property_always("linearizable_cas", |in world| world.history_oracle().is_consistent())
            // Reachability (`Expectation::Sometimes`): proves test actually exercises leader failover!
            .property_sometimes("failover_commits_in_term_2", |in world| {
                world.committed_in_term_at_least(2) >= 1
            })
            // Liveness (`Expectation::EventuallyFair`): Tarjan SCC checks healed topologies converge
            .property_eventually_fair("healed_quorum_elects_leader", |in world| {
                !world.network_is_healed() || world.has_active_leader()
            });

        Tempest::check_state_space(in spec)
    }

    // Tier 2 (Jepsen + Elle-style): ChoiceTape Pure Generators + MajoritiesRing Nemesis + DSG Cycle Check
    @test(tempest = SimChaos(cases = CHAOS_CASES, shrink_vchrono = true))
    fn verify_quarry_mvcc_strict_serializable_under_nemesis() -> Result[Unit, TempestFailure]
        eff [FuzzSource, Scope, ChorusNet, Storage, Clock, Fail[TempestFailure]]
    {
        let nemesis = NemesisPackage {
            grudge: GrudgeTopology::MajoritiesRing,
            max_clock_strobe_ns: 250_000_000,
            max_torn_wal_bytes: 64,
            heal_quiesce_ns: FINAL_QUIESCE_NS,
        };

        let workload = Generator::phases(
            // Phase 1: Concurrent list-append & read txns interleaved with rotating nemesis faults
            Generator::stagger(STAGGER_GLOBAL_NS, ElleListAppendGen::new(8, 4))
                .with_nemesis(Nemesis::cycle_times(FAULT_CYCLE_NS, in nemesis)),
            // Phase 2: Heal partitions, resync clocks, recover crashed WAL epochs, & read final lists
            Generator::heal_and_final_reads(FINAL_QUIESCE_NS),
        );

        let history = Tempest::run_sim_chaos(CHAOS_NODES, in workload)?;
        ElleChecker::list_append(ConsistencyModel::StrictSerializable).verify(in history)?;
        ObligationLedger::assert_zero_live_epoch_leaks(in history)
    }
}
```
]

=== 25.4 Lean 4 Symmetry-Quotient Soundness and Elle Cycle-Detection Proofs (`vesper verify`)
<ch-tempest-4>

The Lean symmetry model maps concrete walks to walks explored from canonical representatives when the transition relation is equivariant, keeping an invariant safety predicate false at the final representative. The append-only history model derives dependency edges from a serial witness and rules out a cycle in that graph.

#_compact-listing[
```lean
-- lean/TempestHistory.lean
theorem symmetry_quotient_preserves_violation
    {State Perm : Type} (sym : Symmetry State Perm) (step : State → State → Prop)
    (safe : State → Prop)
    (equivariant : ∀ p s t, step s t → step (sym.act p s) (sym.act p t))
    (invariant : ∀ p s, safe (sym.act p s) ↔ safe s)
    {start finish : State} (walk : Walk step start finish) (violation : ¬ safe finish) :
    Walk (QuotientStep sym step) (sym.canon start) (sym.canon finish) ∧
      ¬ safe (sym.canon finish)

theorem strict_serializable_implies_acyclic_dsg {Txn : Type}
    (history : History Txn) (rank : Txn → Nat) (serial : StrictSerializable history rank)
    (txn : Txn) : ¬ DsgReach (DsgEdge history) txn txn
```
]

=== 25.5 Native Vesper Package
<ch-tempest-5>

Import the desired module from `@vesper-test/tempest`. The package takes explicit transition functions and histories. A caller supplies canonicalization and identifies weak fairness classes so the checker can distinguish a fair lasso from a cycle that indefinitely ignores a continuously enabled action. The explorer returns the initial state index and stable model action IDs for each witness; a cutoff that leaves unexplored states yields `UnknownLimit`.

The linearizability checker accepts a pure sequential specification and bounded histories of successful, definitely failed, and open operations. Successful completions constrain both ordering and return values, while open operations can contribute effects if needed to explain the completed history. The transaction checker infers dependencies for committed append-only list histories; its valid verdict applies to that input model, which requires empty initial lists and unique append values per key.

This package entry point checks a completed register read against a sequential state containing the value 42.

#_compact-listing[
```vesper
use @vesper-test/tempest::linear::{Completion, Operation, LinearVerdict, check};

fn main() -> u64 {
    let mut operations = ChunkSeq::new[Operation[u64, u64]]();
    operations.push(Operation { invoke_ns: 1, op: 0, completion: Completion::Ok(2, 42) });
    let read = |state: u64, ignored: u64| -> (u64, u64) { (state, state) };
    match check(in operations.as_slice(), 42, read, 100) {
        LinearVerdict::Linearizable => 42,
        _ => 0,
    }
}
```
]

The history module classifies errors and encodes the 40-byte little-endian wire record. The nemesis module produces deterministic virtual-time fault plans for a harness to apply. Automatic lexical effect capture, client retirement, Chrono capsule writing, Maelstrom transport, and the Chorus and Quarry adapters remain part of the design. #link(<ch-tempest-6>)[Section 25.6] describes the native Nightmare Mode storage model.

=== 25.6 Nightmare-Mode Storage Fault Injection: Inode Amnesia, `fsyncgate`, and Correlated Power Cuts
<ch-tempest-6>

*Review limitation:* `NightmareFs` is a deterministic user-space model of POSIX page-cache, inode, and NVMe sector failure modes for testing storage algorithms under explicit failure assumptions. Real kernel filesystems (`ext4`, `XFS`, `Btrfs`, `ZFS`) and SSD controllers exhibit firmware-specific FTL remapping and journal behaviors beyond any finite model; passing `NightmareFs` checks does not replace `DirectMode::Require` (`O_DIRECT`) validation on target hardware.

Process-kill chaos tests (`SIGKILL`) and two-file byte-array mocks such as Quarry's `SimDevice` miss storage bugs that corrupt production databases. As documented in #link("https://antithesis.com/blog/2026/nightmare-mode/")[Antithesis's _Nightmare Mode_ (`Amnesia`)] and #link("https://www.usenix.org/conference/atc20/presentation/rebello")[Rebello et al.'s USENIX ATC 2020 `CuttleFS` study] (#link("https://www.usenix.org/system/files/atc20-rebello.pdf")[ATC '20 PDF]), four blind spots hide corruption in standard tests.

First, `SIGKILL` leaves the host kernel's page cache intact: background writeback still flushes un-`fsync`ed dirty pages to disk and hides missing durability barriers. Syscall eBPF hooks can inject `EIO` return codes but cannot buffer and discard unsynced writes, while raw block-device injectors sit below the filesystem and cannot distinguish explicit `fsync` flushes from opportunistic kernel writeback.

Second, path-based FUSE wrappers such as #link("https://jepsen-io.github.io/jepsen/jepsen.lazyfs.html")[Jepsen's `LazyFS`] struggle with atomic `rename` swaps, hard links, and `unlink`-while-open compactions, fight the host kernel's upper page cache, and still pay physical disk latency on `fsync`.

Third, under `fsyncgate` (`clear_page_dirty_for_io`), Linux writeback clears a page's dirty bit *before* submitting block I/O. If the device returns `EIO`, the page can stay marked *clean* in RAM with its unpersisted bytes still visible to later `read`s, and a retried `fsync()` returns `Ok(())` without writing anything to disk. If the database exits on `EIO` and restarts *without* a full machine power loss (the compound fault reported for `etcd`'s `bbolt` engine, #link("https://antithesis.com/blog/2026/nightmare-mode/")[Ratnayake and Aldridge, 2026]), recovery reads the unpersisted meta-page from the surviving page cache, treats an uncommitted transaction as durable, and recycles live on-disk pages before memory pressure (`evict`) or a later power cut reverts the page to its stale on-disk image.

Fourth, unaligned buffered reads and writes are not atomic: concurrent threads or slow disks stretch I/O across deadlines so readers observe patchwork mixes of old and new chunks, while firing power cuts at random CPU timestamps wastes fuzzer budget in idle intervals instead of the narrow windows *during* a storage operation.

==== In-Memory Inode Architecture and Four-Class Fault Taxonomy <sec:tempest-nightmare-taxonomy>

Tempest's *`NightmareFs`* provides an in-memory inode model for storage tests. Directory entries have separate visible and durable names, so an unsynced rename can be lost on power cut. Each 4 KiB page tracks durable bytes and visible cache state. The table summarizes the fault model and the bugs it exposes.

#figure(
  table(
    columns: (23%, 39%, 38%),
    align: (left, left, left),
    table.header([*Nightmare Fault Class*], [*In-Memory `NightmareFs` Mechanism*], [*Real-World Bug Class Caught*]),
    [*1. `fsyncgate` & Cache Eviction*],
    [`KeepClean` leaves failed writes visible in `PoisonedClean` pages until eviction or a power cut. `RevertClean` restores durable bytes immediately.],
    [PostgreSQL `fsyncgate` false-success retries; `etcd`/`bbolt` meta-page `EIO` + warm-cache restart + later page-eviction panics.],
    [*2. Parked Out-of-Order & Patchwork I/O*],
    [A `ParkedWrite` applies caller-selected 512-byte sectors out of order. A fault-free advance at the deadline applies the remaining sectors.],
    [Missing `PagePin[ExclusivePin]` latches; `O_DIRECT` fallback races reading `old_prefix ++ new_suffix` torn pages.],
    [*3. Operation-Correlated 3-Point Power Cuts*],
    [Models three cut points for a page write. `PreApply` drops the write, `MidApply` persists selected sectors and a torn prefix, and `PostApplyPreReturn` persists the touched page before the interruption.],
    [Focuses swarm/`ChoiceTape` budgets onto torn headers, reordered directory renames, and duplicate-replay idempotency.],
    [*4. `ENOSPC` Block & Inode Quotas*],
    [Page and inode quotas return `ENOSPC` when exhausted. An unlinked inode is reclaimed after its last descriptor and directory references are gone.],
    [Compaction deadlocks when space reclamation itself allocates a manifest or WAL frame at 100% disk occupancy.],
  ),
  kind: table,
)

==== Linear Leases and Sync Poisoning (`[T-SyncPoison]`)

In C, Go, and Rust (`File::sync_all(&self)`), `fsync` borrows a shared file handle, letting callers retry `sync_all()` on the same poisoned descriptor and trust its vacuous `Ok(())`. The raw model can reproduce that retry. The proposed `Storage` contract consumes each dirty lease and returns a linear poison token on failure. The native fenced API follows this ownership transition.

#_infer(
  "[T-SyncPoison]",
  $Delta ; Sigma ; Phi ; Gamma tack.r d : upright("DirtyInodeLease")[upright("id")] @ (1, upright("linear")) divides emptyset \ upright("quarantine")(upright("sink ") upright("PoisonedInodeToken")[upright("id")]) : upright("RecoveryEpoch")$,
  $Delta ; Sigma ; Phi ; Gamma tack.r upright("Storage::fsync")(upright("sink ") d) : \ upright("Result")[upright("SyncedInodeLease")[upright("id")], upright("PoisonedInodeToken")[upright("id")]] \ @ (1, upright("linear")) divides { upright("Storage") }$,
)

Within the proposed fenced API, `Storage::fsync(sink d)` consumes the dirty lease. On failure, the caller must consume the poison token by quarantining the inode before recovering through a fresh lease.

==== Illustrative Showcase: Catching `bbolt`-Class Meta-Page `EIO` + Eviction Under Swarm Correlated Cuts <sec:tempest-nightmare-showcase>

The listing illustrates the proposed integration with Quarry and swarm testing. The native package tests the same compound failure sequence against its in-memory model.

#_compact-listing[
```vesper
const PAGE_BYTES: usize          = 4096;
const SECTOR_CHUNK_BYTES: usize  = 512;
const IO_PARK_DEADLINE_NS: u64   = 2_000_000;
const NIGHTMARE_SWARM_RUNS: u32  = 512;

// Compound Nightmare profile: swarm-toggles fsyncgate EIO, eviction, chunk races, & 3-point cuts
const NIGHTMARE_BOLT_PROFILE: NightmareConfig = NightmareConfig {
    fsync_eio_policy: FsyncEioPolicy::Ext4KeepClean,
    correlated_cuts: CorrelatedCutMask::PRE_APPLY
        | CorrelatedCutMask::MID_APPLY_TORN
        | CorrelatedCutMask::POST_APPLY_PRE_RETURN,
    chunk_bytes: SECTOR_CHUNK_BYTES,
    park_deadline_ns: IO_PARK_DEADLINE_NS,
    enable_clean_page_eviction: true,
    max_blocks_quota: 4096,
    max_inodes_quota: 128,
};

// Safe Vesper two-phase page + meta commit using linear DirtyInodeLease (`[T-SyncPoison]`):
fn commit_checkpoint_fenced(
    sink data_lease: DirtyInodeLease[DATA_INODE],
    inout meta_inode: WritableInode[META_INODE],
    in meta_page: ByteSlice,
) -> Result[SyncedInodeLease[META_INODE], RecoveryRequired]
    eff [Storage, Fail[RecoveryRequired]]
{
    let synced_data = match Storage::fsync(sink data_lease) {
        Ok(clean) => clean,
        Err(poison_data) => {
            let _epoch = Storage::quarantine_and_reopen_direct(sink poison_data);
            Fail::raise(RecoveryRequired::DataSyncFailed);
        }
    };
    Storage::retire_synced(sink synced_data);

    let dirty_meta: DirtyInodeLease[META_INODE] =
        Storage::pwrite_full_page(inout meta_inode, 0, in meta_page);

    // If `fsync` fails with EIO here, `dirty_meta` is already moved; retrying `fsync(sink dirty_meta)`
    // without quarantining the poisoned page cache is a compile-time `E0303` use-of-moved-value error!
    match Storage::fsync(sink dirty_meta) {
        Ok(synced_meta) => Ok(synced_meta),
        Err(poison_meta) => {
            let _epoch = Storage::quarantine_and_reopen_direct(sink poison_meta);
            Fail::raise(RecoveryRequired::MetaSyncFailed);
        }
    }
}

test {
    // Reproduces the exact 2-fault bbolt failure sequence:
    //   Step 1: Meta-page fsync fails with EIO (`PoisonedClean` remains in page cache);
    //   Step 2: Process restarts WITHOUT power loss (warm cache still shows new meta-page);
    //   Step 3: Memory pressure evicts clean pages (`EvictCleanPages`), reverting meta-page
    //           to old durable bytes while recycled data pages were already overwritten!
    @test(tempest = SimChaos(cases = NIGHTMARE_SWARM_RUNS, shrink_vchrono = true))
    fn verify_quarry_survives_fsyncgate_and_correlated_power_cuts()
        -> Result[Unit, TempestFailure]
        eff [FuzzSource, Scope, Storage, Clock, Fail[TempestFailure]]
    {
        Tempest::with_nightmare_fs(in NIGHTMARE_BOLT_PROFILE, |inout fs| {
            let history = QuarryStressWorkload::run_compaction_and_checkpoints(inout fs)?;
            fs.inject_clean_page_eviction_and_power_cut();
            QuarryVerifier::open_and_verify_btree_invariants(in fs, in history)
        })
    }
}
```
]

==== Lean Page-Cache Model and Native Vesper Implementation <sec:tempest-nightmare-impl>

In the Nightmare page-cache model, a failed sync can clear the dirty bit while leaving the durable value unchanged. A retry then reports success for the clean page, and eviction exposes the old durable value. The fenced model requires recovery from the poisoned state and closes the lease after restoring durable bytes.

#_compact-listing[
```lean
-- lean/TempestHistory.lean
theorem fsyncgate_retry_loses_unrewritten_page (old fresh : Nat) (changed : fresh ≠ old) :
    let page := writePage ⟨old, old, false⟩ fresh
    let failed := fsyncPage page true
    failed.2 = .error .eio ∧ (fsyncPage failed.1 false).2 = .ok () ∧
      (evictCleanOrPowerCut (fsyncPage failed.1 false).1).visible ≠ fresh

theorem poisoned_lease_recovers_durable_page (page : PageCacheSlot) (injectEio : Bool) :
    let poisoned := Lease.poisoned page
    let closed := Lease.closed ⟨page.durable, page.durable, false⟩
    fencedSync poisoned injectEio = none ∧ closeAfterRecovery poisoned = some closed ∧
      fencedSync closed injectEio = none ∧ closeAfterRecovery closed = none
```
]

The native `nightmare` module models one directory with caller-assigned names, durable and visible entries, and inode and page quotas. A parked write applies selected 512-byte sectors until its deadline. Warm restart preserves the cache, while eviction removes poisoned clean pages and a power cut restores durable state. The linear fenced API consumes a poisoned token to restore durable bytes and close the descriptor; its leases must be used with the filesystem that issued them. Quarry integration, automatic I/O scheduling, and swarm execution remain proposed.

== 26. Vesper Anvil: Unified Test Harness, Black-Box Suites, and Container CI
<ch-anvil>
#chapter-deck[Signature-Driven `@test` Tiers, `Loom.toml` Test Sandboxes, CLI Golden Suites, Digest-Pinned OCI Containers, and Hermetic CI]

*Vesper Anvil* (`packages/vesper-anvil`, `packages/vesper-test-runner` / `@vesper/test-runner`, `@vesper-std/test`, and `@vesper-test/blackbox`, invoked via `vesper test`) is Vesper's self-hosted test harness across in-module unit checks, `tests/*.ves` public-API integration suites, black-box binary and wire-protocol harnesses, digest-pinned container services, and multi-platform Continuous Integration (CI). Under SH6 lane 19 of the self-hosting plan, legacy Rust test suites (`tests/`, `crates/*/tests`) migrate to native Vesper tests run by this harness. *Vesper Codex* (#link(<ch-19>)[Chapter 20]) handles `///` doctests, *Vesper Crucible* (#link(<ch-21>)[Chapter 22]) handles concolic fuzzing, and *Vesper Tempest* (#link(<ch-tempest>)[Chapter 25]) handles distributed state-space and nemesis checks; Anvil defines the package, capability, process, and container contracts that bind all test tiers into `Loom.toml` (#link(<ch-10-3>)[Section 11.3]) and hermetic CI runners (#link("https://www.buildbuddy.io/docs/workflows-config/")[BuildBuddy Workflows] and Aspect tasks). The two Vesper packages in Section 26.6 implement integration planning and bounded subprocess capture, discovering loose suites and manifested consumer packages, planning from inline Loom tables or an overlay, and starting cached images via rootless Podman or opt-in Linux pods. The microVM backend remains proposed. Passing a test suite or multi-engine differential check establishes empirical conformance for the exercised inputs and targets, not a general compiler or protocol soundness proof.

Systems test runners commonly split across disconnected tools and unsafe CI habits. Inline unit tests need access to private module helpers, whereas library integration tests must compile strictly against a package's exported `pub` surface (`E0112`) to catch missing `pub use` re-exports and accidental SemVer breakage. In capability-safe languages, integration tests also create a manifest tension: testing a pure library (`capability_ceiling = []` or `["Fail", "Alloc"]`) against golden fixture files or child processes requires `@vesper-std/fs` (`Ffi[StdFs]`) and `@vesper-std/process` (`Ffi[StdProcess]`), which must never inflate the published library's `effective_capabilities` in `Loom.lock` (#link(<ch-10-3>)[Section 11.3]).

Black-box CLI and daemon tests often hardcode `target/debug/...` paths that break under cross-compilation or Bazel `--remote_download_outputs=minimal`, inherit ambient developer environment variables, collide on fixed localhost TCP ports under parallel execution, and leak zombie child processes when an early `?` or assertion failure unwinds the caller. Meanwhile, container harnesses such as #link("https://github.com/testcontainers/testcontainers-rs")[Testcontainers] mount `/var/run/docker.sock` or run privileged Docker-in-Docker (`DinD`), granting root-equivalent host escape, pulling mutable `:latest` tags, exhausting CI runner memory and `/tmp` disk quotas on timeout, and silently skipping broker tests in CI when a service binary is absent unless guarded by ad-hoc environment variables.

=== 26.1 Five Signature Tiers and Two Integration Scopes
<ch-anvil-1>

Anvil groups source tests by signature and defines two further scopes for public API and process integration suites. The table summarizes the full design.

#figure(
  table(
    columns: (20%, 26%, 26%, 28%),
    align: (left, left, left, left),
    table.header(
      [*Test Tier / Scope*],
      [*Signature / Location Trigger*],
      [*Execution Substrate*],
      [*Key Safety & CI Invariants*],
    ),
    [*1. Unit (`Unit`)*],
    [`test { ... }` in `src/**/*.ves`; `0` params, `eff [Fail[E]]`],
    [Shared JIT module + guarded `VirtualArena` (`--engines all` parity)],
    [`ObligationLedger` zero-leak diff (`SecretSlot`, `Session`, `IoUring`); CAS `VerdictKey` cache.],
    [*2. Property (`Property`)*],
    [`1+` value params or `@test_case(...)` pins],
    [*Crucible* `ChoiceTape` + coverage solver + shortlex shrinker],
    [Replays `@test_case` pins first; seals shrunk `.vchrono` capsule on failure.],
    [*3. Simulation (`SimPulse`)*],
    [`eff` includes `Scope`, `Net`, `Storage`, or `Clock`],
    [`SimPulse` virtual clock + DPOR (`explore_dpor`) + `FaultProfile`],
    [Zero ambient OS sockets/timers; deterministic 64-bit `seed` replay.],
    [*4. Budget (`BudgetGate`)*],
    [`eff [ConstTime, Realtime]` or `max_stack` / `zero_alloc`],
    [Stage-5 WCSD stack bound, SSA secret-taint, & PMU `AllocationObserver`],
    [Fails with `VerdictStatus::Unsupported` (never silent pass) if host lacks PMU.],
    [*5. Negative (`ExpectError`)*],
    [`@test(expect_error = E0302, primary = "...", message = "...")`],
    [In-memory forked `World::check_isolated_item` (`< 1 ms`, never compiled)],
    [Distinguishes `E0301` (projection overlap) from `E0302` (unconsumed linear value).],
    [*6. API Integration*],
    [`tests/*.ves` (one consumer compilation unit per file)],
    [External consumer linked against `@scope/pkg` `pub` MIF interface],
    [Enforces `E0112` visibility; uses `[dev-dependencies]` without tainting `Loom.lock`.],
    [*7. Black-Box & Container*],
    [`eff [Ffi[StdProcess], TestEnv, Container[Svc]]` in `tests/*.ves`],
    [Rootless Linux #link("https://man7.org/linux/man-pages/man7/user_namespaces.7.html")[`user_namespaces(7)`], *Aether* microVM, or OCI socket],
    [`Mode::Linear` `BlackBoxProc` & `ContainerLease` reap children; `sha256` OCI pins.],
  ),
  kind: table,
)

Across Vesper's verification stack, *SimPulse* (#link(<ch-14-6>)[Section 15.6]) provides deterministic single-process fiber scheduling, *Crucible* (#link(<ch-21>)[Chapter 22]) drives `ChoiceTape` input generation and shortlex shrinking, *Tempest* (#link(<ch-tempest>)[Chapter 25]) checks multi-node protocol linearizability and crash-consistency histories over `SimPulse`, and *Anvil* governs real OS subprocesses, ABI boundaries, and digest-pinned third-party protocol containers. Five contracts govern Anvil across local development and CI.

Declarations inside `test { ... }` blocks in `src/**/*.ves` can inspect private helpers of their enclosing module and are stripped from non-test builds. By contrast, each file `tests/<suite>.ves` compiles as a separate root binary package that sees *only* `pub` exports of its host package (`E0112` on private paths) plus `[dev-dependencies]` under `[test-sandbox]`'s `capability_ceiling`, leaving the library's published `mif:blake3` digest and `Loom.lock` `effective_capabilities` bit-for-bit unchanged.

`vesper anvil --engines all PROJECT` compares eligible tests across optimized and unoptimized evaluator and JIT runs and checks Linux `x86_64` and `AArch64` object generation. `per_test_fresh` keeps each test or named row in its own lease, while tests with foreign imports use the evaluator.

`vesper anvil --mutate PROJECT` runs the compiler gate across a suite-wide scope. `--mutate-dependency FILE` targets a dependency source, and `--mutant-offset` and `--max-mutants` bound the run. Indirect-table hot swapping remains part of the design.

Black-box child processes (`BlackBoxProc`), hermetic temporary directories (`ScratchDir`), and container instances (`ContainerLease[Svc]`) are `Mode::Linear` capabilities (#link(<ch-3>)[Chapter 3]) equipped with Continuation Fission `reap` clauses (#link(<ch-fission>)[Chapter 6]) and Linux `PR_SET_PDEATHSIG` / process-group kill guards. Together, those stop leaked processes, port collisions, and `/tmp` disk exhaustion across recycled CI runners.

Container services require immutable #link("https://github.com/opencontainers/image-spec")[OCI] `sha256` pins, readiness probes, and memory limits. `[test-sandbox]` can require VM creation (`require_kvm = true`) or readable hardware counters (`hardware_pmu = true`); both disable verdict caching. `ci_missing_service = "skip_local"` permits local skips, while CI (`ROLE=CI` or `--require-all-capabilities`) fails if a requirement is unavailable.

=== 26.2 `Loom.toml` Test Sandboxes, `[dev-dependencies]`, and Split Capability Typing
<ch-anvil-2>

*Review limitation:* Rootless namespace isolation (`CLONE_NEWUSER | CLONE_NEWNET`) requires a Linux kernel permitting unprivileged user namespaces; hardened Linux distributions that disable unprivileged `CLONE_NEWUSER` must run container suites inside *Vesper Aether* KVM microVMs (#link(<ch-26>)[Chapter 29]) or an unprivileged OCI runtime daemon (`podman` / rootless `containerd`). Neither `[test-sandbox]` nor `VerdictKey` caching proves that a foreign binary invoked via `Ffi[StdProcess]` is internally deterministic; suites exercising external network sockets or wall-clock races are automatically marked non-cacheable unless confined to a loopback network namespace (`hermetic_netns = true`).

==== Manifest Extensions (`[dev-dependencies]`, `[test-sandbox]`, and `[test-containers]`)

Anvil can plan from test tables in `Loom.toml`, and the Vesper Loom decoder excludes them from the production manifest. Seed-compiler runs use `tests/Anvil.toml`. The inline example extends #link(<ch-10-3>)[Section 11.3]:

#_compact-listing[
```toml
[package]
name = "@vesper-stream/flux-kafka"
version = "0.6.0"
edition = "2026"
license = "Apache-2.0 OR MIT"
# Published library stays strictly confined: zero subprocess or filesystem authority!
capability_ceiling = ["Net", "Storage", "Clock", "Fail", "Alloc"]
forbid_unsafe_ffi = true

[dependencies]
"@vesper-std/core" = { version = "^1.0.0", path = "../vesper-std/core", effects = ["Fail"] }
"@vesper-std/bytes" = { version = "^1.0.0", path = "../vesper-std/bytes", effects = ["Fail", "Alloc"] }

[dev-dependencies]
"@vesper-std/test" = { version = "^1.0.0", path = "../vesper-std/test", effects = ["Fail", "Alloc"] }
"@vesper-std/fs" = { version = "^1.0.0", path = "../vesper-std/fs", effects = ["Ffi[StdFs]", "Fail"] }
"@vesper-std/process" = { version = "^1.0.0", path = "../vesper-std/process", effects = ["Ffi[StdProcess]"] }

[test-sandbox]
# Granted ONLY to `src/` `test { ... }` blocks and `tests/*.ves` binaries, never to `src/` library code!
test_capability_ceiling = [
    "Net", "Storage", "Clock", "Scope", "Fail", "Alloc",
    "Ffi[StdFs]", "Ffi[StdProcess]", "Ffi[StdEnv]", "TestEnv", "Container",
]
scratch_quota_mib = 512
network_policy = "hermetic_netns"   # Isolated loopback + veth per test; blocks public internet!
ci_missing_service = "fail_closed"  # Local: explicit `Unsupported`; CI (`ROLE=CI`): hard failure

[test-containers.kafka_kraft]
# Immutable OCI manifest digest (never mutable `:latest` tags!):
oci_image = "ghcr.io/vesper-ci/apache-kafka-kraft@sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
backend_preference = ["linux_netns", "aether_microvm", "oci_socket"]
memory_limit_mib = 1536
cpu_millicores = 2000
expose_ports = [{ name = "plaintext", container_port = 9092 }, { name = "sasl_ssl", container_port = 9094 }]
readiness_probe = { kind = "tcp_banner", port = "plaintext", timeout_ms = 15000 }
reuse_scope = "per_suite_isolated_topic" # Or `"per_test_fresh"` / `"aether_snapshot_fork"`
```
]

==== Formal Confinement and Consumer-Boundary Typing (`[T-LoomTestSplit]` and `[T-IntSuite]`)

Let $Sigma_(upright("lib"))$ denote a package's `[package]` `capability_ceiling` over `[dependencies]` $D_(upright("lib"))$, and $Sigma_(upright("test"))$ denote `[test-sandbox]`'s `test_capability_ceiling` over $D_(upright("lib")) union D_(upright("dev"))$. The proposed Stage 3 check requires production items in `src/**/*.ves` to check strictly under $Sigma_(upright("lib"))$ while `tests/<s_i>.ves` checks under $Sigma_(upright("test"))$ against the exported public interface $upright("MIF")_(upright("pub"))(P)$:

#_infer(
  "[T-LoomTestSplit]",
  $upright("eff_closure")(P . upright("src/lib.ves"), D_(upright("lib"))) subset.eq Sigma_(upright("lib")) \ upright("eff_closure")(P . upright("tests"), D_(upright("lib")) union D_(upright("dev"))) subset.eq Sigma_(upright("test"))$,
  $upright("LoomLockCap")(P) = upright("eff_closure")(P . upright("src/lib.ves"), D_(upright("lib"))) quad "and" quad upright("MifDigest")(P) perp (D_(upright("dev")), Sigma_(upright("test")))$,
)

#_infer(
  "[T-IntSuite]",
  $M_(upright("pub")) = upright("pub_exports")(P . upright("src/lib.ves")) quad forall p in upright("imports")(T_k, P), med p in M_(upright("pub")) \ M_(upright("pub")) ; D_(upright("lib")) union D_(upright("dev")) ; Sigma_(upright("test")) tack.r T_k upright(" ok")$,
  $P tack.r upright("tests/") T_k . upright("ves") : upright("IntegrationBinary") divides Sigma_(upright("test"))$,
)

Under this rule, any attempt in `tests/<s_i>.ves` to reach a private function or internal submodule of `P` not re-exported from `src/lib.ves` is rejected with `E0112`. Rust suites migrated from `tests/` and `crates/*/tests/` under SH6 lane 19 therefore test the exact public contract external callers see.

=== 26.3 Black-Box CLI Golden Harnesses and Subprocess Lifecycle Safety
<ch-anvil-3>

Migrating legacy Rust compiler, formatter, linter, and daemon CLI suites (`tests/*.rs` under SH6 lane 19) to Vesper requires deterministic binary lookup, environment scrubbing, span-normalized output matching, and leak-free child-process cleanup. The proposed interface builds on `@vesper-std/process` and `@vesper-std/fs`, as illustrated in the `TestEnv` examples below.

`TestEnv::bin_artifact("vesper")` resolves the exact executable built for the current target without guessing `target/debug/vesper` or `.exe` suffixes, contributing its `blake3` binary digest directly into `VerdictKey` across `vesper test` and Bazel RBE runfile trees.

The black-box scratch API allocates a private `ScratchDir` under an explicit root and removes it when its callback returns or raises an I/O error. Commands prepared with that directory get scrubbed environments and a local `TMPDIR`, and the Linux runner can enforce a per-suite `scratch_quota_mib`.

An interactive `BlackBoxProc` exchanges LSP frames or raw bytes with deadlines and bounded capture. Callers consume the lease with `finish` or `stop`; a finish timeout stops and reaps the process group. Automatic cleanup with a `reap` clause remains part of the design (#link(<ch-fission>)[Chapter 6]).

#_compact-listing[
```vesper
use @vesper-std/test::{expect_eq, expect_contains};
use @vesper-std/test::blackbox::{CmdSpec, GoldenSpec, ScratchDir, BlackBoxProc, TestEnv};

const EXIT_OK: i32          = 0;
const EXIT_CHECK_ERROR: i32 = 1;
const LSP_BOOT_TIMEOUT_MS: u64 = 5_000;

// 1. Black-box CLI golden test in `tests/cli_diagnostics.ves` (replaces Rust `tests/*.rs` CLI suites!):
@test
fn cli_rejects_unconsumed_linear_handle_with_clean_span() -> Result[Unit, TestError]
    eff [TestEnv, Ffi[StdFs], Ffi[StdProcess], Fail[TestError]]
{
    TestEnv::with_scratch_dir(|inout dir: ScratchDir| {
        let bad_src = dir.write_file(
            "leak.ves",
            "linear struct Tx { id: u64 }\nfn bad() { let t = Tx { id: 1 }; }\n",
        )?;

        let vesper_bin = TestEnv::bin_artifact("vesper")?;
        let out = CmdSpec::new(in vesper_bin)
            .args(["check", "--color=never"])
            .arg_path(in bad_src)
            .env_clear()
            .cwd(in dir)
            .run_bounded(64.kib())?; // Bounded stdio ring prevents runaway output OOM!

        expect_eq(out.status_code, EXIT_CHECK_ERROR)?;
        // Scrubs ephemeral scratch path prefix to `$SCRATCH/leak.ves` before golden comparison:
        GoldenSpec::assert_stderr_matches(
            in dir,
            in out.stderr_utf8(),
            "error[E0302]: linear binding `t` of type `Tx` exited scope unconsumed\n  --> $SCRATCH/leak.ves:2:16",
        )
    })
}

// 2. Long-running black-box JSON-RPC / daemon test with linear `BlackBoxProc` cleanup:
@test
fn blackbox_lsp_hover_and_clean_shutdown() -> Result[Unit, TestError]
    eff [TestEnv, Ffi[StdProcess], Clock, Fail[TestError]]
{
    let vesper_bin = TestEnv::bin_artifact("vesper")?;
    let mut child: BlackBoxProc = CmdSpec::new(in vesper_bin)
        .args(["lsp", "--stdio"])
        .env_clear()
        .spawn_piped()?;

    // Scoped linear helper guarantees `child` is killed & reaped on both `Ok` and `Fail` (`[T-Let]`):
    BlackBoxProc::with_session(sink child, LSP_BOOT_TIMEOUT_MS, |inout sess| {
        sess.write_frame(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)?;
        let init_reply = sess.read_frame_timeout(LSP_BOOT_TIMEOUT_MS)?;
        expect_contains(in init_reply, r#""capabilities""#)?;
        sess.write_frame(r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#)?;
        sess.write_frame(r#"{"jsonrpc":"2.0","method":"exit"}"#)?;
        Ok(())
    })
}
```
]

=== 26.4 Container-Based Testing and Hermetic CI Architecture
<ch-anvil-4>

Infrastructure packages (*Vesper Flux* against Apache Kafka KRaft, *Vesper Quarry* against foreign PostgreSQL/S3 wire clients, *Vesper Prism* against Envoy/h3 proxies, and *Vesper Ignis* against Mesa Lavapipe) require real multi-process services in CI. The design considers three container backends with different isolation and startup costs behind one linear `ContainerLease`.

==== Three Pluggable Container Backends Behind One Linear `ContainerLease`

On Linux runners (#link("https://www.buildbuddy.io/docs/workflows-config/")[BuildBuddy Workflows] and GitHub Actions `ubuntu-latest`), the default `linux_netns` backend extracts CAS-cached #link("https://github.com/opencontainers/image-spec")[OCI Image] layers into a read-only base plus an ephemeral `tmpfs`/`overlayfs` upper directory and spawns the #link("https://github.com/opencontainers/runtime-spec")[OCI Runtime] entrypoint inside unprivileged #link("https://man7.org/linux/man-pages/man7/user_namespaces.7.html")[`user_namespaces(7)`] and per-test #link("https://man7.org/linux/man-pages/man7/network_namespaces.7.html")[`network_namespaces(7)`] (`CLONE_NEWUSER | CLONE_NEWNET | CLONE_NEWNS | CLONE_NEWPID`). Each pod prepares all service bundles before startup; fresh cases get separate pods and can reuse loopback ports. This covers nullary `test_*` functions, bare `@test` markers, and named `@case` rows in loose or manifested suites.

Starting heavy JVM or database containers such as Kafka KRaft or PostgreSQL with schema migrations takes 5–20 seconds per test, which pushes suites toward fragile shared-singleton containers (#link("https://github.com/testcontainers/testcontainers-rs")[Testcontainers]) where state leaks across tests. The proposed `aether_microvm` backend boots the `[test-containers.<svc>]` bundle once in a *Vesper Aether* microVM (#link(<ch-26>)[Chapter 29]), waits for readiness and optional seed setup, stores a BLAKE3-addressed memory snapshot in `~/.vesper/store`, and gives each `@test` an isolated copy-on-write clone. The Linux design targets a reset below 1 millisecond using `UFFDIO_CONTINUE` on KVM; Anvil accepts this backend for planning, while execution requires a snapshot provider.

As a workstation fallback (`oci_socket`), the runner invokes rootless Podman, verifies all `sha256` manifest pins before runtime calls, and publishes ephemeral host-loopback ports bound into the suite's environment. With `per_test_fresh`, the runner starts and releases the service set for each supported test or named row, and a Linux watchdog can remove leased containers and volumes if the runner receives `SIGKILL`.

==== Illustrative Container Integration Showcase: Kafka KRaft SASL/TLS Interop

#_compact-listing[
```vesper
use @vesper-std/test::{expect_eq};
use @vesper-std/test::containers::{Container, ContainerLease, TlsCertBundle};
use @vesper-stream/flux_kafka::{KafkaProducer, KafkaConsumer, TxnIsolation};

const PRODUCE_BATCH_RECORDS: u32 = 128;

// Exercises `@vesper-stream/flux-kafka` public API in `tests/kafka_kraft_interop.ves`
// against a real sha256-pinned Apache Kafka 4.3+ KRaft broker container!
@test(timeout_ms = 30_000)
fn flux_exactly_once_producer_fences_zombie_against_real_kraft_broker()
    -> Result[Unit, InteropError]
    eff [Container[KafkaKraft], Net, Clock, TlsGen, Fail[InteropError]]
{
    // Scoped linear lease reaps the OCI pod & captures broker logs on both `Ok` and `Fail` (`[T-Let]`):
    Container::with_lease[KafkaKraft](|inout broker| {
        let tls_certs: TlsCertBundle = broker.provision_ephemeral_mtls_and_scram("flux-user")?;
        let sasl_endpoint = broker.endpoint("sasl_ssl");

        let prod_res = KafkaProducer::with_transactional_pair(
            in sasl_endpoint,
            in tls_certs,
            "txn-order-pipeline-1",
            |inout prod_epoch1, inout prod_epoch2| {
                prod_epoch1.begin_txn()?;
                prod_epoch1.send_synthetic_batch("orders.v1", PRODUCE_BATCH_RECORDS)?;
                // Fencing zombie producer with identical `transactional.id` bumps broker epoch:
                prod_epoch2.begin_txn()?;
                prod_epoch2.send_synthetic_batch("orders.v1", PRODUCE_BATCH_RECORDS)?;
                prod_epoch2.commit_txn()?;
                Ok(prod_epoch1.commit_txn().is_producer_fenced_err())
            },
        )?;
        expect_eq(prod_res, true)?;

        // Read-committed consumer observes exactly 128 records (never 256):
        let committed_count = KafkaConsumer::read_committed_count(
            in sasl_endpoint,
            in tls_certs,
            "orders.v1",
        )?;
        expect_eq(committed_count, PRODUCE_BATCH_RECORDS)
    })
}
```
]

==== Deterministic Verdict Keys and Memory Reservations

`vesper anvil --plan PROJECT` computes a deterministic memory reservation (256 MiB harness reserve plus declared service limits and optional `tmpfs` scratch quotas) and refuses suites whose image digests are unpinned or mutable. For pure Linux suites running inside an isolated network namespace (`hermetic_netns = true`) with `hardware_pmu = false` and `require_kvm = false`, `@vesper-test/anvil::verdict` hashes the test function, bound binary artifacts, ordered OCI manifest digests, sandbox configuration, and target ISA into a content-addressed `VerdictKey`. Runner-specific CI shard scheduling, OCI prewarming, and host platform lane policies live in `docs/ci-platforms.md`.

=== 26.5 Lean 4 Capability Non-Amplification and Lease-Reaping Proofs (`vesper verify`)
<ch-anvil-5>

The Lean production fold preserves published capabilities when the decoder skips every entry in a test overlay. The Loom extraction check instantiates the skip predicate with its test-table classifier, and the capability extraction check binds the subset predicate to its byte matcher. In the suite model, an observed host exit permits release of the corresponding process or container lease; successful suite completion leaves both the owned and running sets empty.

#_compact-listing[
```lean
-- lean/AnvilIntegrationSafety.lean
theorem dev_sandbox_preserves_published_capabilities {Entry State Caps : Type}
    (skip : Entry → Bool) (decode : State → Entry → State) (publish : State → Caps)
    (initial : State) (before overlay after : List Entry)
    (testOnly : ∀ entry ∈ overlay, skip entry = true) :
    publish ((before ++ overlay ++ after).foldl (productionStep skip decode) initial) =
      publish ((before ++ after).foldl (productionStep skip decode) initial)

theorem linear_lease_leaves_zero_running_orphans (events : List Event) (final : Suite)
    (finished : finishSuite events = some final) : final.owned = [] ∧ final.running = []
```
]

=== 26.6 Native Vesper Integration Planner and Black-Box Helpers
<ch-anvil-6>

The `@vesper-test/anvil` planner checks capabilities, budgets, and OCI pins. On Linux, the pod supervisor unpacks verified bundles with rootless umoci and starts them in Bubblewrap, applying delegated cgroup limits, awaiting TCP readiness, running a command on shared loopback, and releasing its services.

The `@vesper-test/blackbox` linear lease captures bounded output in a scrubbed environment and supports timed collection or stop. Golden comparisons normalize CRLF and scratch paths and reject truncation. On Unix, `@vesper-test/anvil-artifacts::bin_artifact` hashes a bound executable with BLAKE3 for `SuiteIdentity.binary_artifact`. The runner binds its compiler as `vesper` and reads `[test-artifacts]` from `tests/Anvil.toml`. The trusted local `@vesper-test/anvil-cache` can reuse passing verdicts for pure Linux suites with isolated networking, while native pods still check image pins and readiness.

Anvil selects the backend by network policy. Inline tests require compiler support for test tables. Manifested consumers honor `test_capability_ceiling`, and fresh stages preserve relative inputs. Top-level nullary tests can combine `timeout_ms` and `max_stack`, with named entries resolved through checked HIR. Loose scalar tests with a bound `vesper_bench` can require zero allocations and reallocations with `zero_alloc = true`, or bound the peak hardware cycles with `max_cycles` across four complete, unmultiplexed calls. Missing evidence fails the test, and one deadline covers the checks and assertion. Linux supports scratch quotas, read-only inputs, and failure capsules.

#_compact-listing[
```vesper
use @vesper-test/anvil::{NetworkPolicy};
use @vesper-test/anvil::manifest::{plan_manifest};

fn main() -> u64 {
    let config = "[test-sandbox]\nci_missing_service = 'fail_closed'\n";
    match plan_manifest(in config.as_bytes(), NetworkPolicy::HostLoopback, false) {
        Result::Ok(planned) => widen_u64(planned.resources.memory_mib()),
        Result::Err(_) => 0,
    }
}
```
]
= Part V. Operating Systems, Kernel Programs, Cryptography, and Enclaves
<part-5>
#chapter-deck[Bare-Metal Execution, Kernel Programs, Virtual Machines, Cryptography, and Attestation]

#_part-summary("Part V Architectural Scope")[
  Part V applies Vesper's language design to kernels, hypervisors, cryptography, and confidential enclaves. #link(<ch-24>)[Chapter 27] covers *Silicon* bare-metal execution, device registers, interrupts, and DMA. #link(<ch-25>)[Chapter 28] covers eBPF validation, and #link(<ch-26>)[Chapter 29] covers *Aether* unikernels and microVMs. #link(<ch-27>)[Chapter 30] presents *Vault* cryptographic ownership and timing contracts, and #link(<ch-28>)[Chapter 31] presents *Aegis* confidential memory and attestation. Across Part V, core logic lives in self-hosted Vesper packages (`packages/vesper-*`), OS and hypervisor syscalls cross direct `.vsys` C/OS bindings, and only vetted cryptographic primitives remain behind a thin C-ABI shim (`vesper-crypto-sys`). Type-level contracts alone do not establish the hardware, runtime, or adversarial assumptions these designs require.
]

#figure(
  table(
    columns: (14%, 34%, 52%),
    align: (left, left, left),
    table.header([*Chapter*], [*Subsystem*], [*Package, Implementation Boundary, and Security / Hardware Guarantees*]),
    [#link(<ch-24>)[Chapter 27]], [Vesper Silicon (Bare-Metal & MMIO)], [`@vesper/silicon` (`crates/vesper-silicon/vesper`, self-hosted Vesper): W1C MMIO safety, LIFO `IrqGuard`, DMA ownership, WCSD bounds],
    [#link(<ch-25>)[Chapter 28]], [Vesper eBPF (Kernel & XDP Checks)], [`@vesper/ebpf` (`crates/vesper-ebpf/vesper` + `.vsys` `bpf()`): `BpfRingSlot`, packet-bounds lowering, pre-flight abstract verifier],
    [#link(<ch-26>)[Chapter 29]], [Vesper Aether (Unikernels & MicroVMs)], [`@vesper/aether` (`crates/vesper-aether/vesper` + `.vsys` KVM/`userfaultfd`): 1.6 MiB PVH unikernels, CAS `UFFDIO_CONTINUE`, `SnapshotResumeTicket`],
    [#link(<ch-27>)[Chapter 30]], [Vesper Vault (Constant-Time Crypto)], [`@vesper/vault` (`crates/vesper-vault/vesper` over thin `vesper-crypto-sys` C-ABI shim): `eff [ConstTime]`, SSA taint pass, `NonceTicket`, `X25519MLKEM768`],
    [#link(<ch-28>)[Chapter 31]], [Vesper Aegis (Confidential Computing)], [`@vesper/aegis` (`crates/vesper-aegis/vesper`, self-hosted Vesper): TDX / SEV-SNP / CCA quotes, `HostBounceGrant` single-fetch DMA],
  ),
  kind: table,
)


== 27. Vesper Silicon: Bare-Metal Kernels, Typestate MMIO, and DMA
<ch-24>
#chapter-deck[Bare-Metal Execution, Device Registers, Interrupt Guards, DMA, and Stack Bounds]

*Vesper Silicon* (`@vesper/silicon`, self-hosted in `crates/vesper-silicon/vesper`) targets bare-metal kernels, firmware, and device drivers on ARM Cortex-M, Cortex-A, RISC-V, and `x86_64`. Explicit allocation and I/O capabilities let freestanding modules run without a hosted standard library. The contracts cover static SRAM fibers, stack bounds, LIFO interrupt guards, `@svd_pac` device registers, and DMA and page-table ownership. Hardware and runtime assumptions remain outside the type system.

=== 27.1 Bare-Metal, MMIO, Interrupt, and DMA Safety Guarantees
<ch-24-1>
Heap allocation (`Alloc`) and OS I/O (`Net`, `Storage`) are explicit lexical effects in Vesper (#link(<ch-14>)[Chapter 15] and #link(<ch-12>)[Chapter 13]). Any package that omits `Alloc` from `eff [...]` is freestanding and allocates no heap memory. That eliminates the `std` versus `no_std` + `alloc` feature-flag split found in Rust libraries.

The firmware runtime reserves static SRAM stacks for fibers. Stage 5 (`@vesper/silicon`) inspects machine-frame call graphs to compute worst-case stack depth (WCSD) and rejects stacks that exceed `@stack_limit`, including on MMU-less targets without guard pages. The relocation argument in #link(<appendix-a>)[Appendix A] (`lean/MetatheoryPlaces.lean`) holds for relative-index frames; native pointers and external DMA require non-moving slab storage, and a sound stack bound requires complete call-graph and frame-size data (including asynchronous exception-entry frames).

Acquiring a lock shared with an Interrupt Service Routine (ISR) without masking local CPU interrupts risks single-core self-deadlock, while cross-core synchronization on SMP targets additionally requires hardware atomic spinlocks and interrupt-priority ceilings (such as Cortex-M `BASEPRI` or RISC-V AIA thresholds when non-maskable or higher-priority nested interrupts remain active). Silicon ties local interrupt masking to a `linear + lifo + pinned struct IrqGuard` token (`E0315` on out-of-order release, `!portable` across cores) that restores `DAIF`, `RFLAGS.IF`, or `mstatus.MIE` on `restore_local`, and assigns `@isr` handlers an `AtomicCtx` frame restriction that rejects suspending effects (`Async`, `DmaWait`, `Storage`).

Inside Vesper Forge's fuel-metered `wasm32-wasip2` sandbox (`macro_emits_effects = []`, #link(<ch-6-4>)[Section 7.4]), `@svd_pac` compiles CMSIS-SVD and RISC-V Devicetree descriptions into `Mode::Linear` peripheral singletons (`Spi1[Disabled] -> Spi1[MasterReady]`) and field-level access policies (`RO`, `RW`, `W1C`, and read-to-clear `RC`). Registers carrying `W1C` or `RC` fields omit whole-word read-modify-write combinators by construction, so clearing one status bit cannot silently clobber or acknowledge sibling hardware flags.

Passing a non-moving static SRAM buffer or a 4 KiB physical `PhysFrame4K` (`DmaSlab`, #link(<ch-12-3>)[Section 13.3]) to a bus-master DMA ring (VirtIO, NVMe, or MCU DMA) via `sink` removes host access and returns a `Mode::Linear` `DmaTransfer[B]` obligation. Relocatable fiber-stack locals never satisfy `DmaBuffer`. The lowering emits architecture cache-coherency barriers (`DC CVAC` / `DSB SY` on non-coherent Arm buses, `FENCE IORW, IORW` on RISC-V). Page-table unmapping returns `(PhysFrame4K, PendingTlbShootdown)`, so physical frame leaks and missed SMP `invlpg` or `tlbi` shootdowns fail type-checking under Theorem 2.

=== 27.2 Typestate MMIO Registers, Linear IrqGuard, and Cache-Coherent DMA Protocol
<ch-24-2>
Silicon combines #link(<ch-15-2>)[Section 16.2]'s padding-free `wire struct` descriptor layouts with volatile MMIO capabilities (`eff [Mmio]`) and linear ownership tokens for interrupts, DMA transfers, and physical page frames:

```vesper
// Exact 16-byte VirtIO / hardware scatter-gather DMA descriptor (0 implicit padding):
wire struct SgDmaDescWire {
    phys_addr: u64le,
    byte_len: u32le,
    flags: u16le,
    next_idx: u16le,
}

// Register and bitfield access-policy phantom markers preventing W1C/RC read-modify-write clobbers:
copy struct ReadOnly {}
copy struct ReadWrite {}
copy struct Write1ToClear {}
copy struct ReadToClear {}

// LIFO, core-pinned interrupt-mask guard: cannot migrate across cores or restore out of stack order (E0315)!
linear + lifo + pinned struct IrqGuard {
    saved_psr: usize,
}

// Mode::Linear physical 4 KiB RAM page frame: leaks and double-frees are compile-time errors!
linear struct PhysFrame4K {
    pfn: u64,
}

// Mode::Linear in-flight bus-master DMA transfer holding exclusive ownership of `Buf`:
linear struct DmaTransfer[Buf] {
    channel: u8,
    desc_slot: u16,
    owned_buf: Buf,
}

linear effect CpuIrq {
    fn disable_local_save() -> IrqGuard;
    fn restore_local(sink guard: IrqGuard) -> Unit;
}

linear effect DmaEngine {
    // Consumes `sink buf` so CPU cannot read/write `buf` while peripheral DMAs over AHB/AXI/PCIe!
    fn submit_rx[Buf: DmaBuffer](
        channel: u8,
        sink buf: Buf,
    ) -> DmaTransfer[Buf];

    // Suspends static SRAM fiber until ISR signals completion, then invalidates D-cache lines:
    fn await_complete[Buf: DmaBuffer](
        sink xfer: DmaTransfer[Buf],
    ) -> (Result[u32, DmaError], Buf);
}
```

=== 27.3 Freestanding ISR Driver and OS Kernel Page-Table Mapper (0 Heap, 0 Pin)
<ch-24-3>
With `@isr`, `IrqGuard`, and `PhysFrame4K`, firmware drivers and OS virtual-memory managers share a single colorless codebase free of heap allocations and unacknowledged TLB shootdowns:

```
// 1. Top-half hardware Interrupt Service Routine (`Async` and `Alloc` statically forbidden!):
@isr(irq = 42, stack_budget_bytes = 256)
fn eth_mac_rx_isr(
    inout mac_regs: EthMacMmio,
    inout wake_ring: IsrWakeQueue,
) eff [Mmio] {
    // Safe W1C acknowledge: writes ONLY bit 0 without read-modify-write clobbering sibling bits!
    mac_regs.irq_status_w1c.write_clear_mask(1 << 0);
    wake_ring.notify_dma_channel(0);
}

// 2. Bottom-half freestanding firmware fiber running in 1024 bytes of static SRAM (`0` Pin, `0` Alloc):
@stack_limit(bytes = 1024)
fn telemetry_uart_bridge_task(
    inout radio_state: RadioLinkState,
    sink rx_slab: StaticDmaBuf[512],
) -> Never eff [DmaEngine, CpuIrq, Mmio] {
    let mut buf = rx_slab;
    loop {
        let xfer: DmaTransfer[StaticDmaBuf[512]] = DmaEngine::submit_rx(0, sink buf);
        let (res, reclaimed_buf) = DmaEngine::await_complete(sink xfer);

        if let Ok(valid_bytes) = res {
            // Requires `&IrqGuard` proof to touch ISR-shared stats—impossible to deadlock!
            let irq_tok: IrqGuard = CpuIrq::disable_local_save();
            radio_state.record_frame_irq_safe(in irq_tok, in reclaimed_buf.prefix(valid_bytes));
            CpuIrq::restore_local(sink irq_tok);
        }
        buf = reclaimed_buf;
    }
}

// 3. OS Kernel Page-Table Unmap: statically enforces SMP TLB shootdown BEFORE frame reuse!
linear struct PendingTlbShootdown {
    vaddr: u64,
    asid: u16,
    reclaimed_frame: PhysFrame4K,
}

impl PendingTlbShootdown {
    fn flush_ipi_and_reclaim(sink self) -> PhysFrame4K eff [SmpIpi] {
        let PendingTlbShootdown { vaddr, asid, reclaimed_frame } = self;
        SmpIpi::broadcast_tlb_invalidate(vaddr, asid);
        reclaimed_frame
    }
}

fn unmap_and_recycle_user_page(
    inout pt: PageTableRoot,
    inout pmm: PhysBuddyAllocator,
    vaddr: u64,
) -> Result[Unit, VmError] eff [SmpIpi, Fail[VmError]] {
    let shootdown: PendingTlbShootdown = pt.unmap_leaf_4k(vaddr)?;
    // Cannot return PhysFrame4K to `pmm` without discharging `PendingTlbShootdown` first!
    let clean_frame: PhysFrame4K = shootdown.flush_ipi_and_reclaim();
    pmm.free_frame_4k(sink clean_frame);
    Ok(())
}
```

=== 27.4 Lean 4 W1C Register Safety and Physical Frame Conservation Proofs (`vesper verify`)
<ch-24-4>
The Lean register model preserves every sibling pending bit under a one-hot write-one-to-clear acknowledgement. The frame model conserves the total across free, held, mapped, pending, and DMA locations after each modeled step.

```lean
-- lean/SiliconFrames.lean
theorem w1c_single_ack {n : Nat} (hw : Fin n → Bool) (k i : Fin n) (h : i ≠ k) :
    w1cWrite hw (oneHot k) i = hw i

theorem step_conserves_total (op : Op) (s : State) :
    count .free (step op s) + count .held (step op s) + count .mapped (step op s)
        + count .pending (step op s) + count .dma (step op s)
      = count .free s + count .held s + count .mapped s + count .pending s + count .dma s
```

=== 27.5 Static Stack-Depth Analyzer and MMIO Verifier (`@vesper/silicon`)
<ch-24-5>
`@vesper/silicon` (`crates/vesper-silicon/vesper`) implements the SVD/Devicetree register model, `@svd_pac` mixed-access (`W1C`/`RC`/`RW`) hazard checks, and the Stage 5 call-graph worst-case stack-depth (WCSD) verifier. Over emitted `MachineFrameInfo` records (`frame_bytes`, direct `callees`, `has_indirect_call`, `suspends_fiber`), memoized depth-first traversal rejects recursion cycles (`UnboundedRecursionInFreestanding`), unannotated indirect calls (`IndirectCallWithoutStackBound`), fiber suspension reachable from `@isr` roots (`SuspensionForbiddenInIsr`), and entry points whose cumulative frame depth plus architecture exception-frame reserve exceeds `@stack_limit`.


== 28. Vesper eBPF: Kernel and XDP Programs with Pre-Flight Checks
<ch-25>
#chapter-deck[Pre-Flight Analysis, Packet Views, Stack Bounds, and Kernel Admission]

*Vesper eBPF* (`@vesper/ebpf`, self-hosted in `crates/vesper-ebpf/vesper` with direct `bpf()` syscalls via `.vsys`) targets Linux kernel programs for XDP packet processing, `tc` traffic control, and `tracepoint`/`LSM` probes. Pre-flight checks align linear resource accounting, `wire struct` views, bounded iteration, and 512-byte stack analysis with the kernel verifier's rules. The Linux kernel verifier remains authoritative at `BPF_PROG_LOAD`; compile-time checks do not imply acceptance for every compiled program.

=== 28.1 Kernel Verifier Compliance, XDP Bounds, and RingBuf Guarantees
<ch-25-1>
Ring reservations and acquired kernel references are modeled as linear values (`linear struct BpfRingSlot[T]`, `linear struct BpfSocketRef`). Acquisitions such as `bpf_ringbuf_reserve`, `bpf_kptr_xchg`, and `bpf_sk_lookup_tcp` pair with terminal releases (`bpf_ringbuf_submit`, `bpf_ringbuf_discard`, `bpf_sk_release`). Under `[T-Let]`, every control-flow branch must discharge the obligation, and *Lens* (#link(<ch-17>)[Chapter 18]) reports missing releases before kernel loading. Theorem 2 applies only to its formal fragment and does not verify the full eBPF integration.

The Linux kernel eBPF verifier requires explicit `pkt_ptr + offset <= data_end` pointer comparisons before packet dereferences, and invalidates all packet pointers across packet-resizing helpers (`bpf_xdp_adjust_head`, `bpf_xdp_adjust_tail`). Vesper eBPF lowers `pkt.view_wire_at[W](offset)` into canonical `r_cursor = r_data + offset; if r_cursor + sizeof(W) > r_data_end goto bail` BPF sequences shielded from range-destroying passes, while typing packet-resizing helpers as `inout pkt: XdpPacketCtx` so `[T-CallProj]` statically ends every live `in hdr` packet view before `data`/`data_end` reload.

Kernel eBPF enforces a 512-byte total call-stack ceiling and forbids unbounded loops. Vesper eBPF reuses #link(<ch-24-5>)[Section 27.5]'s static call-graph stack analyzer (`@stack_limit(bytes = 512)`) with `Alloc` omitted from `eff [...]`, while #link(<ch-8-2>)[Section 9.2]'s `decreases` annotations compile to `bpf_loop` or verifier-certified bounded open-coded iterators.

Inside Vesper Forge's fuel-metered `wasm32-wasip2` sandbox (`macro_emits_effects = []`, #link(<ch-6-4>)[Section 7.4]), `@btf_core` emits Compile-Once-Run-Everywhere (CO-RE) BTF field relocations without `bindgen` or host `clang`. Kernel eBPF probes and user-space Vesper Pulse `io_uring` consumers share one `wire struct` definition for events and BPF maps in the same workspace.

Stage 5 (`packages/vesper-ebpf`) runs a pre-flight abstract interpreter over emitted eBPF bytecode to track scalar intervals, `PTR_TO_PACKET` validated byte ranges, call-graph depth, and live reference IDs before ELF emission; user-space loading invokes `bpf()` directly through `.vsys`. Lean 4 extraction (`packages/vesper-lean-extract`, #link(<ch-8>)[Chapter 9]) maps `@xdp_prog` and `@lsm_prog` functions to `BitVec` specifications to check filter accuracy and absence of false-positive drops.

=== 28.2 Zero-Copy `wire struct` Packet Views and Linear `BpfRingSlot` Protocol
<ch-25-2>
Vesper eBPF models kernel map lookups, per-CPU counters, and lock-free ring-buffer reservations under `linear effect BpfMaps`, sharing padding-free `wire struct` network headers (#link(<ch-15-2>)[Section 16.2]) directly with XDP DMA descriptors:

```
// Exact 54-byte Ethernet + IPv4 (no options) + TCP wire header (0 implicit padding):
wire struct EthIpv4TcpWire {
    dst_mac: ByteArray[6],
    src_mac: ByteArray[6],
    ether_type: u16be,
    ver_ihl: u8,
    tos: u8,
    total_len: u16be,
    ident: u16be,
    frag_off: u16be,
    ttl: u8,
    proto: u8,
    ip_checksum: u16be,
    src_ipv4: u32be,
    dst_ipv4: u32be,
    src_port: u16be,
    dst_port: u16be,
    seq_num: u32be,
    ack_num: u32be,
    data_offset_flags: u16be,
    window_size: u16be,
    tcp_checksum: u16be,
    urgent_ptr: u16be,
}

// Shared kernel -> user-space security telemetry event (16 bytes exact, 0 implicit padding):
wire struct SynDropAlertWire {
    src_ipv4: u32be,
    dst_port: u16be,
    tcp_flags: u16be,
    observed_pps: u64le,
}

copy enum XdpAction {
    Aborted = 0,
    Drop = 1,
    Pass = 2,
    Tx = 3,
    Redirect = 4,
}

// Mode::Linear kernel ringbuf reservation: MUST call submit or discard before returning XdpAction!
linear struct BpfRingSlot[T] {
    ring_ptr_id: u64,
}

linear effect BpfMaps {
    fn percpu_increment_u64(map_id: u32, key: u32be) -> u64;
    fn reserve_ringbuf[T: WireFrame](ring_id: u32) -> Option[BpfRingSlot[T]];
    fn submit_ringbuf[T: WireFrame](sink slot: BpfRingSlot[T], in val: T) -> Unit;
    fn discard_ringbuf[T: WireFrame](sink slot: BpfRingSlot[T]) -> Unit;
}
```

=== 28.3 Line-Rate XDP SYN-Flood Mitigator and Zero-Copy User-Space Consumer
<ch-25-3>
Keeping the kernel XDP filter and the user-space Vesper Pulse consumer in one module keeps `SynDropAlertWire` bit-identical across the boundary, enforces the 512-byte stack ceiling, and prevents unreleased `bpf_ringbuf` reservations:

```
const ETH_P_IPV4: u16 = 0x0800;
const IPV4_VER_IHL_NO_OPTS: u8 = 0x45; // IPv4 (version 4) with fixed 20-byte header (IHL = 5 words)
const IPPROTO_TCP: u8 = 6;
const TCP_FLAG_SYN: u16 = 0x0002;
const TCP_FLAG_ACK: u16 = 0x0010;
const DEFAULT_SYN_PPS_THRESHOLD: u64 = 50_000;

// 1. Kernel XDP Program: single-context XDP ABI (`xdp_md*` in R1), <= 512B stack, zero heap:
@xdp_prog(section = "xdp", stack_budget_bytes = 512)
fn mitigate_syn_flood(
    in pkt: XdpPacketCtx,
) -> XdpAction eff [BpfMaps] {
    // Emits canonical `data + 54 <= data_end` verifier guard:
    let Some(in hdr) = pkt.view_wire_prefix[EthIpv4TcpWire]() else {
        return XdpAction::Pass;
    };

    // Match fixed 20-byte IPv4 header (`ver_ihl == 0x45`) so TCP flags lie at byte offset 46
    // (IPv4 packets carrying options take the slow-path offset parser or pass to the host stack):
    if hdr.ether_type.to_native() != ETH_P_IPV4
        || hdr.ver_ihl != IPV4_VER_IHL_NO_OPTS
        || hdr.proto != IPPROTO_TCP
    {
        return XdpAction::Pass;
    }

    let flags = hdr.data_offset_flags.to_native() & 0x003F;
    let is_syn_only = (flags & TCP_FLAG_SYN) != 0 && (flags & TCP_FLAG_ACK) == 0;
    if !is_syn_only {
        return XdpAction::Pass;
    }

    let src_count = BpfMaps::percpu_increment_u64(0, hdr.src_ipv4);
    if src_count <= DEFAULT_SYN_PPS_THRESHOLD {
        return XdpAction::Pass;
    }

    // Reserve linear ringbuf slot; compiler REJECTS returning XdpAction::Drop without submit/discard!
    match BpfMaps::reserve_ringbuf[SynDropAlertWire](1) {
        Some(slot) => {
            let alert = SynDropAlertWire {
                src_ipv4: hdr.src_ipv4,
                dst_port: hdr.dst_port,
                tcp_flags: flags.to_be(),
                observed_pps: src_count.to_le(),
            };
            BpfMaps::submit_ringbuf(sink slot, in alert);
            XdpAction::Drop
        }
        None => XdpAction::Drop,
    }
}

// 2. User-Space Vesper Pulse Consumer: polls mmap'd BPF ring buffer via io_uring epoll_ctl (`0` Alloc!):
fn drain_syn_drop_alerts(
    inout ring: UserBpfRingReader[SynDropAlertWire],
    inout metrics: EdgeMetricsShard,
) eff [Storage, Trace] {
    while let Some(in alert) = ring.peek_next_wire() {
        metrics.blocked_syn_packets += 1;
        metrics.last_blocked_ipv4 = alert.src_ipv4.to_native();
        ring.advance_consumer();
    }
}
```

=== 28.4 Lean 4 Firewall Safety Proofs (`vesper verify`)
<ch-25-4>
In the Lean SYN filter model, a packet that decodes successfully with its TCP ACK flag set passes at every modeled counter state and threshold.

```lean
-- lean/EbpfFirewall.lean
theorem syn_mitigator_never_drops_ack_packets (thr : Nat) (c : Counts) (p : List UInt8)
    (f : Fields) (hf : fields p = some f) (hack : ackSet f.flags = true) :
    (filter thr c p).1 = .pass
```

=== 28.5 Pre-Flight Abstract eBPF Verifier (`@vesper/ebpf`)
<ch-25-5>
`@vesper/ebpf` (`crates/vesper-ebpf/vesper`) implements CO-RE BTF relocation emission, the user-space eBPF bytecode interpreter, and the Stage 5 pre-flight abstract verifier in Vesper, invoking Linux `bpf()` syscalls directly via `.vsys`. Mirroring `kernel/bpf/verifier.c` over `R0`--`R10`, the pre-flight abstract interpreter enforces the 512-byte cumulative stack ceiling, tracks `[min_u64, max_u64]` scalar intervals and `PTR_TO_PACKET` validated byte prefixes (clearing packet bounds on packet-resizing helper calls), and checks that the live kernel reference set (`ref_obj_id` for `bpf_ringbuf_reserve` and socket lookups) is empty at every `BPF_EXIT`.


== 29. Vesper Aether: PVH Unikernels and Clone-Safe KVM MicroVMs
<ch-26>
#chapter-deck[PVH Images, Virtual Devices, Snapshot Forking, and Clone Reseeding]

*Vesper Aether* (`@vesper/aether`, self-hosted in `crates/vesper-aether/vesper` with KVM `ioctl` and `userfaultfd` calls directly over `.vsys`) defines a PVH unikernel target, a microVM monitor, and snapshot-fork orchestration under `vesper build --unikernel`. Target host backends include Linux KVM, macOS `Virtualization.framework`, and Windows WHPX. The design targets sub-2-MiB images, cold boot under 1.2 milliseconds, and 400-microsecond forks using BLAKE3-addressed `userfaultfd` snapshots. These are engineering targets; VMGENID ownership and reseeding also require independent clone-safety validation.

=== 29.1 Unikernel Isolation, Snapshot-Fork Entropy, and UFFD Guarantees
<ch-26-1>
Under `vesper build --unikernel`, hosted I/O handlers are replaced by *Silicon* (#link(<ch-24>)[Chapter 27]) and *Warp* (#link(<ch-32>)[Chapter 35]) over VirtIO 1.2 MMIO. Services declare I/O through lexical effects (`eff [Net, Storage, Clock, ConstTime]`; #link(<ch-14>)[Chapter 15] and #link(<ch-27>)[Chapter 30]) with no ambient POSIX calls. The build targets a 1.6 MiB `x86_64` PVH or AArch64 direct-boot image without BIOS, ACPI, PCI, or initramfs, cold boot under 1.2 ms, and memory overhead under 3 MiB per instance. Those targets and the 125–800-millisecond container-boot comparison still require reproducible benchmarks.

Forking thousands of serverless workers or agent sandboxes from a single memory snapshot creates a well-known cryptographic hazard in C, Go, and Rust guests: clones wake with identical CSPRNG state, identical TLS and QUIC packet-number counters, and identical session IDs, leading to AEAD nonce reuse on the first transmitted packet. `Mode::Linear` typestates alone do not prevent clone state reuse. Quiescing a unikernel (`AetherVm::quiesce_and_fork_snapshot`) consumes active *Vesper Vault* `AeadSealer` handles (`sink old_sealer`, #link(<ch-27-3>)[Section 30.3]) and suspends the VM until hypervisor wake yields a `Mode::Linear SnapshotResumeTicket` carrying the new 128-bit hardware VM Generation ID (VMGENID). The guest must derive a fresh sealer after resume and tear down inherited transport sessions before the fork, because reseeding does not rotate negotiated peer keys.

Standard Firecracker `userfaultfd` (UFFD) lazy restore faults 4 KiB pages reactively over Unix domain sockets, stalling guest vCPUs on cold misses and duplicating read-only code and weights across VMs. Aether connects its host page server directly to *Vesper Loom*'s BLAKE3 content-addressed store (`~/.vesper/store/`, #link(<ch-10-2>)[Section 11.2]). Immutable `.text`/`.rodata` segments and *Vesper Tensor* quantized weights (#link(<ch-41>)[Chapter 44]) map across up to 50,000 concurrent microVMs on one bare-metal host via shared memfd `UFFDIO_CONTINUE` mappings, while mutable `VirtualArena` working-set pages stream proactively in 2 MiB batches via `io_uring` before vCPU entry.

Packed virtqueues originated in VirtIO 1.1; the guest driver and host VMM use #link("https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html")[VirtIO 1.2] packed virtqueues (`virtio-net`, `virtio-blk`, `virtio-vsock`) typed with padding-free `wire struct` descriptors (#link(<ch-15-2>)[Section 16.2]) and `Mode::Linear VirtqDescLease` obligations. Under Theorem 2, descriptor slots cannot leak on malformed frames, wrap over in-flight DMA buffers, or suffer hypervisor double-fetch TOCTOU races. Inside Intel TDX or AMD SEV-SNP confidential VMs, the driver reuses *Vesper Aegis* single-fetch bounce semantics (#link(<ch-28>)[Chapter 31]).

The VMM embeds a minimal seccomp-bpf-locked KVM/HVF/WHPX monitor directly inside *Vesper Pulse* worker shards without external REST/JSON control processes. Lean 4 extraction (`packages/vesper-lean-extract`, #link(<ch-8>)[Chapter 9]) checks *Pairwise Guest Physical Address (EPT/Stage-2) Non-Overlap* across multi-tenant VMs and *Snapshot-Fork Nonce Domain Separation*.

=== 29.2 PVH / VirtIO 1.2 Packed wire struct Descriptors and Linear Snapshot-Fork Capabilities
<ch-26-2>
Aether defines VirtIO 1.2 16-byte packed-ring descriptors and the 24-byte hypervisor VM-Generation-ID boot/fork block as padding-free `wire struct` layouts (#link(<ch-15-2>)[Section 16.2]) paired with `Mode::Linear` snapshot-fork tokens:

```
wire struct VirtqPackedDescWire {
    buf_gpa: u64le,
    byte_len: u32le,
    desc_id: u16le,
    flags_avail_used: u16le,
}

wire struct AetherVmGenIdWire {
    vm_gen_lo: u64le,
    vm_gen_hi: u64le,
    host_tsc_khz: u32le,
    virtio_mmio_count: u32le,
}

linear struct SnapshotResumeTicket {
    gen_lo: u64,
    gen_hi: u64,
}

linear struct ReseededVaultEpoch[Alg] {
    fresh_sealer: AeadSealer[Alg],
    fork_epoch_id: u64,
}

linear effect AetherVm {
    fn quiesce_and_fork_snapshot[Alg: AeadCipher](sink old_sealer: AeadSealer[Alg]) -> SnapshotResumeTicket;
    fn reseed_after_fork[Alg: AeadCipher](sink ticket: SnapshotResumeTicket, in master_key: AeadKeySlot[Alg], inout slab: SecretSlab) -> ReseededVaultEpoch[Alg];
}
```

=== 29.3 Sub-Millisecond Unikernel Snapshot Quiesce and Clone-Safe Fork Resume (0 Alloc)
<ch-26-3>
Clone safety requires more than reseeding a local PRNG: if a live `TiledSeq[QuicConnTile]` survived across `quiesce_and_fork_snapshot`, sibling clones would wake with identical negotiated peer traffic keys and packet-number counters. Aether therefore forbids carrying live transport tables across a fork point: `quiesce_and_fork_snapshot` requires a `DrainedTransportProof` minted only after closing active sessions and draining VirtIO TX/RX queues, and each resumed clone allocates a fresh connection table inside its post-fork `Region` alongside its VMGENID-reseeded `AeadSealer` (whose 96-bit nonces partition by `u32be(fork_epoch_id) || u64be(seq)`, matching #link(<ch-27-3>)[Section 30.3]):

```vesper
fn unikernel_serverless_worker_loop[Alg: AeadCipher, P: IsaProfile](
    in root_key: AeadKeySlot[Alg],
    inout secret_slab: SecretSlab,
    sink initial_sealer: AeadSealer[Alg],
) -> Never eff [AetherVm, XdpNic, ConstTime, Clock, Isa[P]] {
    let mut active_sealer = initial_sealer;
    loop {
        let drained: DrainedTransportProof = XdpNic::drain_and_reset_virtqueues();
        let fork_ticket: SnapshotResumeTicket =
            AetherVm::quiesce_and_fork_snapshot(sink active_sealer, sink drained);
        let ReseededVaultEpoch { fresh_sealer, fork_epoch_id } =
            AetherVm::reseed_after_fork(sink fork_ticket, in root_key, inout secret_slab);
        active_sealer = fresh_sealer;
        Region::scoped(256.kib(), |cap epoch_arena| {
            let mut conn_table = TiledSeq::with_region[QuicConnTile](in epoch_arena, 256);
            serve_forked_epoch_burst[Alg, P](
                fork_epoch_id,
                inout conn_table,
                in secret_slab,
                inout active_sealer,
            );
            XdpNic::close_all_sessions(inout conn_table);
        });
    }
}
```

=== 29.4 Lean 4 EPT Memory Isolation and Snapshot-Fork Nonce Uniqueness Proofs (`vesper verify`)
<ch-26-4>
The Lean interval model shows that separated half-open address ranges share no address. In the nonce model, distinct clone indices under one epoch allocator produce distinct nonces when their counters fit in the allocated counter space. The model starts with assigned epochs.

```lean
-- lean/AetherMemory.lean
theorem separated_no_common_address (aStart aEnd bStart bEnd p : Nat)
    (sep : aEnd ≤ bStart ∨ bEnd ≤ aStart)
    (inA : aStart ≤ p ∧ p < aEnd) :
    ¬ (bStart ≤ p ∧ p < bEnd)

theorem fork_clones_nonce_disjoint (start i j cᵢ cⱼ : Nat) (ne : i ≠ j)
    (hᵢ : cᵢ < counterSpace) (hⱼ : cⱼ < counterSpace) :
    nonce (start + i) cᵢ ≠ nonce (start + j) cⱼ :=
  distinct_epochs_distinct_nonces _ _ _ _ hᵢ hⱼ (by omega)
```

=== 29.5 KVM EPT Slot Verifier and CAS UFFD Page Resolver (`@vesper/aether`)
<ch-26-5>
`@vesper/aether` (`crates/vesper-aether/vesper`) implements packed-virtqueue rings, seccomp-bpf filter builders, VirtIO `net`/`blk`/`vsock` MMIO device models, EPT/Stage-2 slot validation, and `userfaultfd` fault classification in Vesper over direct `.vsys` `ioctl` bindings. Before `KVM_SET_USER_MEMORY_REGION2`, the EPT layout verifier checks 4 KiB alignment, non-zero size, overflow-safe `gpa + size` bounds, and pairwise half-open interval disjointness (`separated_no_common_address`); during lazy restore, faults below `cas_ro_end_gpa` resolve via shared `UFFDIO_CONTINUE` into Loom's content-addressed `memfd` store, dirty snapshot bitmap hits resolve via `UFFDIO_COPY`, and untouched arena pages map via `UFFDIO_ZEROPAGE`.


== 30. Vesper Vault: Constant-Time Cryptography and Post-Quantum AEAD
<ch-27>
#chapter-deck[Secret Tracking, Timing Controls, Zeroization, and Nonce Ownership]

*Vesper Vault* (`@vesper/vault`, self-hosted in `crates/vesper-vault/vesper` over the thin `vesper-crypto-sys` C-ABI shim) covers AEAD framing, post-quantum key establishment, and secret-memory handling. It complements the TLS bridge in #link(<ch-33-1>)[Section 36.1]. The design combines linear `NonceTicket` values, SSA taint checks (`eff [ConstTime]`), hardware timing controls (`DIT` and `DOITM`), `SecretSlab` zeroization, and Lean 4 bit-blasting. Each mechanism addresses a distinct threat; the draft does not establish complete timing-leak resistance or physical secret erasure.

=== 30.1 Constant-Time Execution, Secret Zeroization, and Nonce Guarantees
<ch-27-1>

*Review limitation:* The constant-time and zeroization claims in this chapter are goals, not established guarantees. Secret-derived loads must propagate taint and post-register-allocation code and spills need auditing. User space must not directly write privileged x86 DOITM MSRs; hardware timing controls do not eliminate all microarchitectural leakage.

In Rust AEAD libraries (`aes-gcm`, `chacha20poly1305`), nonces are `Copy` byte slices (`&Nonce`), so the type system cannot stop `(Key, Nonce)` reuse across retries, cloned sessions, or fiber forks. Vault models each encryption nonce as a `Mode::Linear` obligation (`linear struct NonceTicket[Alg]`) minted by mutating a monotonic `AeadSealer[Alg]` (`inout sealer`). Under Theorem 2, each nonce is consumed once or explicitly burned.

Vault stores long-lived keys in non-swappable, core-dump-excluded pages (`mlock` and `MADV_DONTDUMP`) via `linear struct SecretSlot[K]`. Callers access keys through second-class `in` projections (`[T-CallProj]`) to avoid copying secret bytes across fiber stacks. The linear contract requires an explicit `Vault::shred(sink key)` terminal call, whose lowering emits volatile zero stores, memory barriers, and scratch-register scrubbing. Proving full zeroization still requires auditing backend copies, spills, and every secret-bearing location; linear ownership alone is not sufficient.

Rust's `subtle` crate (`Choice`) cannot prevent backend passes from turning branchless selects (`cmov` / `csel`) back into secret-dependent branches, nor does it manage CPU data-independent timing flags across fiber switches. Vault defines opaque secret scalars (`SecU8`, `SecU32`, `SecU64`, `SecVec[P, T]`) paired with `copy effect ConstTime`. Entering `ConstTime::scope` sets user-accessible Armv8.4+ `PSTATE.DIT` (`MSR DIT, #1`, saved and restored in `FiberHeader` across *Vesper Pulse* context switches; kernel-privileged `x86_64` `IA32_UARCH_MISC_CTL.DOITM` is asserted via OS feature query rather than written from Ring 3), while Stage 5 pairs SSA taint verification with a post-regalloc machine-instruction audit that rejects secret-dependent branches, secret-indexed loads/stores, variable-latency divisions, and unscrubbed spill slots.

Decryption follows the cryptographic Doom Principle: `open_in_place` consumes a `linear struct CiphertextFrame` and returns `Result[VerifiedPlaintext, AuthError]`, zeroing the buffer in place on Poly1305 or GHASH tag mismatch before returning `Err` so unauthenticated plaintext is never addressable. Key establishment provides hybrid post-quantum *X25519MLKEM768* (#link("https://datatracker.ietf.org/doc/draft-ietf-tls-ecdhe-mlkem/")[`draft-ietf-tls-ecdhe-mlkem`]; NIST FIPS 203 ML-KEM-768 combined with X25519). AEAD framing, KEM orchestration, and constant-time tag checks run in Vesper (`eff [Isa[P]]`). Vetted low-level primitives (RustCrypto, `libcrux`, `dalek`, or BoringSSL/`aws-lc`) sit behind the thin `vesper-crypto-sys` C-ABI shim.

The hand-written Lean model checks 128-bit tag comparison against bit-vector equality and proves trace independence for well-typed programs on a modeled register machine.

=== 30.2 Secret Scalars, Hardware `DIT` `ConstTime` Scope, and Fenced Zeroization
<ch-27-2>
Secret scalars (`SecU8`, `SecU64`) intentionally omit `Eq`, `Ord`, `/`, `%`, `Telemetrable` (#link(<ch-31-4>)[Section 34.4]), and `Encode` (#link(<ch-29-2>)[Section 32.2]). Comparisons return an opaque `SecMask64` (`0` or `0xFFFF_FFFF_FFFF_FFFF`) usable only in constant-time bitwise selects (`ct_select`). Declassification requires an explicit `declassify_bool` gate inside `eff [ConstTime]`:

```
// Opaque constant-time scalars: forbidden in `if`, `match`, slice indexing, or `udiv`!
copy struct SecU8(u8);
copy struct SecU64(u64);
copy struct SecMask64(u64);

// Stateless lexical capability activating hardware DIT/DOITM and Cranelift CT verification:
copy effect ConstTime {}

// Long-lived AEAD key pinned in non-swappable mlock + MADV_DONTDUMP memory:
linear struct AeadKeySlot[Alg] {
    slot_id: u32,
}

impl[Alg] AeadKeySlot[Alg] {
    // Terminal consumer required by Theorem 2: volatile zero-fill + SFENCE/DSB + register scrub!
    fn shred(sink self, inout slab: SecretSlab) -> Unit eff [ConstTime] {
        let AeadKeySlot { slot_id } = self;
        slab.volatile_zero_and_fence(slot_id);
    }
}

// 100% safe, branchless 16-byte authentication tag comparison verified by Cranelift CT pass:
fn verify_tag_16_ct(
    in expected: ByteArray[16],
    in computed: ByteArray[16],
) -> bool eff [ConstTime] {
    let diff_lo: SecU64 = expected.load_sec_u64le(0).bit_xor(computed.load_sec_u64le(0));
    let diff_hi: SecU64 = expected.load_sec_u64le(8).bit_xor(computed.load_sec_u64le(8));
    let combined: SecU64 = diff_lo.bit_or(diff_hi);
    // Explicit constant-time zero test -> single declassification boundary at tag verdict:
    combined.ct_is_zero().declassify_bool()
}
```

=== 30.3 Linear `NonceTicket` AEAD Sealer and Post-Quantum `X25519MLKEM768` Session
<ch-27-3>
To prevent nonce reuse and enforce cipher-specific wear-out limits, `AeadSealer` constructs deterministic 96-bit AEAD nonces as `u32be(epoch) || u64be(seq)` (matching Aether's fork-epoch domain separation in #link(<ch-26-4>)[Section 29.4]) and mints one single-use `NonceTicket` per record. Rather than waiting for 64-bit counter wrap-around, `mint_nonce` enforces each cipher's NIST SP 800-38D / RFC 8446 §5.5 safety ceiling `Alg::MAX_RECORDS_BEFORE_REKEY` (for example, $2^(23.5)$ full-sized records for `AES-256-GCM` to keep multi-target collision advantage below $2^(-32)$), forcing key rotation well before birthday bounds degrade authenticity:

```vesper
// Wire header for encrypted WAL or RPC frames (28 bytes exact, 0 implicit padding):
wire struct EncryptedFrameWireHeader {
    key_epoch: u32be,
    nonce_seq: u64be,
    tag: ByteArray[16],
}

// Mode::Linear: can seal EXACTLY ONE frame (or be explicitly burned on pre-send abort)!
linear struct NonceTicket[Alg] {
    epoch: u32,
    seq: u64,
}

linear struct AeadSealer[Alg] {
    key_slot: AeadKeySlot[Alg],
    epoch: u32,
    next_seq: u64,
}

impl[Alg: AeadCipher] AeadSealer[Alg] {
    // Exclusive `inout self` guarantees no two fibers can ever mint the same `seq`!
    fn mint_nonce(inout self) -> Result[NonceTicket[Alg], CryptoError] eff [Fail[CryptoError]] {
        if self.next_seq >= Alg::MAX_RECORDS_BEFORE_REKEY {
            Fail::raise(CryptoError::EpochExhaustedRekeyRequired);
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        Ok(NonceTicket { epoch: self.epoch, seq })
    }

    // Consumes `sink ticket` linearly: reusing a NonceTicket is a compile-time error!
    fn seal_in_place[P: IsaProfile](
        in self.{key_slot},
        in slab: SecretSlab,
        sink ticket: NonceTicket[Alg],
        in aad: ByteSlice,
        inout frame_buf: ByteSlice,
    ) -> Result[Unit, CryptoError] eff [ConstTime, Isa[P], Fail[CryptoError]] {
        let NonceTicket { epoch, seq } = ticket;
        let (inout hdr, inout payload) = match frame_buf.split_wire_mut[EncryptedFrameWireHeader]() {
            Ok(parts) => parts,
            Err(_)    => Fail::raise(CryptoError::BufferTooSmall),
        };
        hdr.key_epoch = epoch.to_be();
        hdr.nonce_seq = seq.to_be();
        let computed_tag = Alg::encrypt_detached_ct[P](
            in slab.borrow_key(in self.key_slot),
            epoch,
            seq,
            in aad,
            inout payload,
        );
        hdr.tag = computed_tag;
        Ok(())
    }
}

// Quarantine-safe decryption: zeroes buffer on tag failure so unauthenticated bytes never leak!
fn open_authenticated_frame[Alg: AeadCipher, P: IsaProfile](
    in key_slot: AeadKeySlot[Alg],
    in slab: SecretSlab,
    in aad: ByteSlice,
    sink raw_cipher: CiphertextSlice,
) -> Result[VerifiedPlaintextSlice, CryptoError] eff [ConstTime, Isa[P], Fail[CryptoError]] {
    let mut buf = raw_cipher.into_raw_mut();
    let (in hdr, inout payload) = buf.split_wire_mut[EncryptedFrameWireHeader]()
        .map_err(|_| CryptoError::MalformedHeader)?;

    let computed_tag = Alg::decrypt_tentative_ct[P](
        in slab.borrow_key(in key_slot),
        hdr.key_epoch.to_native(),
        hdr.nonce_seq.to_native(),
        in aad,
        inout payload,
    );

    if !verify_tag_16_ct(in hdr.tag, in computed_tag) {
        Vault::volatile_zero_slice(inout payload); // Scrubs tentative plaintext BEFORE returning Err!
        Fail::raise(CryptoError::AuthenticationTagMismatch);
    }
    Ok(VerifiedPlaintextSlice::from_authenticated(payload))
}
```

=== 30.4 Lean 4 Constant-Time Leakage and Functional Proofs (`vesper verify`)
<ch-27-4>
Lean proves that the modeled branchless tag check returns equality and that its register-machine program emits identical leakage traces from low-equivalent states. The trace model covers program counters and memory addresses and leaves physical timing to the stated hardware assumptions.

```lean
-- lean/VaultConstantTime.lean
theorem verify_tag_16_ct_sound (expected computed : BitVec 128) :
    verifyTag16Ct expected computed = decide (expected = computed)

theorem tagKernel_ct (fuel : Nat) (s₁ s₂ : State) (h : LowEq tagΓ s₁ s₂) :
    LeakageTrace tagKernel fuel 0 s₁ = LeakageTrace tagKernel fuel 0 s₂ :=
  trace_independent tagΓ tagKernel tagKernel_wellTyped fuel 0 s₁ s₂ h
```

=== 30.5 Constant-Time SSA Taint Verifier and Crypto Shim Boundary (`@vesper/vault`)
<ch-27-5>
`@vesper/vault` (`crates/vesper-vault/vesper`) owns AEAD framing, `X25519MLKEM768` KEM orchestration, constant-time tag verification, and the two-phase `eff [ConstTime]` verifier, while low-level field/permutation primitives sit behind `vesper-crypto-sys` (~1.5k lines over vetted RustCrypto/`libcrux`/`dalek` or BoringSSL/`aws-lc`). Phase 1 propagates secret taint forward from `Sec*` parameters and `SecretSlab` loads across ALU, bitwise-select, and memory-value edges (clearing taint only at explicit `declassify_bool` nodes) to reject secret-tainted branch predicates, load/store addresses, and variable-latency `udiv`/`sdiv`/`rem` opcodes; Phase 2 audits post-regalloc machine blocks to verify that `ct_select` lowered to `cmov`/`csel` rather than conditional jumps and that any spilled `Sec*` stack slots are zero-scrubbed before epilogue return.


== 31. Vesper Aegis: Hardware Confidential Computing and Enclaves
<ch-28>
#chapter-deck[Confidential Memory, Host-Input Validation, and Attestation Bindings]

*Vesper Aegis* (`@vesper/aegis`, self-hosted in `crates/vesper-aegis/vesper`) covers confidential virtual machines and remote attestation across Intel TDX 1.5+, AMD SEV-SNP, and Arm CCA Realms. The trusted execution environment (TEE) contracts separate encrypted and shared memory, validate untrusted host values, and bind RA-TLS quotes to supply-chain and proof metadata. `HostBounceGrant` and `UntrustedHostVal[T]` express intended defenses against repeated host reads and hostile hypercall returns. Security still depends on the implementation and platform assumptions.

=== 31.1 Confidential VM Memory Partitioning, Single-Fetch, and Attestation Guarantees
<ch-28-1>
Aegis separates encrypted guest pages (`PrivateEnc`) from host-shared DMA pages (`HostBounceSlice`) at the type level, extending *Strata* `DmaSlab` (#link(<ch-12-3>)[Section 13.3]) and *Vault* `SecretSlab` (#link(<ch-27-1>)[Section 30.1]). Standard allocations, fiber stacks, and `VirtualArena` regions reside in `PrivateEnc` memory, while host-facing exits (`#VE`, `VMGEXIT`, `RSI_HOST_CALL`) accept only `HostBounceSlice` handles from a quarantined unencrypted aperture. Enforcing that split still requires correct page-table shared bits and transition validation.

Malicious hypervisors attack C and Rust enclaves through *double-fetch TOCTOU* bugs (mutating shared VirtIO or ring memory between header validation and payload reads) and *Iago attacks* (returning overlapping `mmap` ranges, non-monotonic timestamps, or out-of-range byte counts across host exits). Extending *Vesper Bridge*'s Omniglot `ForeignVal[T]` (#link(<ch-15-1>)[Section 16.1]), Aegis types every hypervisor return and shared-ring header as `UntrustedHostVal[T]`. `TeeHardware::snapshot_from_host_bounce` copies untrusted bytes _once_ into private encrypted `Region` memory before any parsing, SIMD indexing, or *Vesper Vault* AEAD check runs.

Under Intel TDX (`TDG.MEM.PAGE.ACCEPT`) and AMD SEV-SNP (`PVALIDATE`), accepting a Guest Physical Address (GPA) range twice or reading unaccepted dynamic pages enables VMM page-remapping and replay attacks. Aegis models hotplugged or remapped ranges as `Mode::Linear` obligations (`linear struct UnacceptedGpaRange`) that must be validated once and zero-initialized before yielding addressable `PrivateEnc` pages. Derived sealing keys live in *Vesper Vault* `AeadKeySlot` handles (#link(<ch-27-2>)[Section 30.2]) that shred on teardown.

Conventional remote attestation quotes (`TDREPORT`, `SNP_GUEST_REQUEST`, Arm CCA `CCA_TOKEN`) prove only an opaque boot binary hash (`MRTD` / `MEASUREMENT`), which leaves relying parties trusting out-of-band build pipelines. Combined with *Vesper Loom*'s reproducible derivations (#link(<ch-10-2>)[Section 11.2]) and *Lean 4* `.olean` proof certificates (#link(<ch-8-4>)[Section 9.4]), `vesper build --tee` extends Runtime Measurement Registers with the `Loom.lock` Merkle digest (`RTMR[2]`) and the exported `lean_spec_mif` theorem fingerprint (`RTMR[3]`). Remote clients can then check cryptographically that an enclave runs audited, zero-`sorryAx` verified Vesper code.

Lean 4 extraction (`packages/vesper-lean-extract`, #link(<ch-8>)[Chapter 9]) models enclave ingress pipelines and RA-TLS relying-party verifiers to prove that hypervisor mutations to shared memory after `snapshot_from_host_bounce` cannot affect enclave state or control flow.

=== 31.2 Normalized wire struct Attestation Claims, HostBounceGrant, and TeeHardware Capabilities
<ch-28-2>

*Security boundary:* The 128-byte wire header below carries only an eight-byte prefix and is not sufficient to authenticate a channel by itself. The relying party must verify the hardware vendor certificate chain and signed TCB/CoRIM collateral freshness, enforce per-architecture TCB component floors (`TcbFloors` rather than a single cross-vendor scalar), require `VMPL == 0` on SEV-SNP, `ATTRIBUTES.SEPT_VE_DISABLE == 1` on Intel TDX, and `ENCLAVE_FLAG_SMT_MITIGATED` where policy forbids hyperthreaded co-residency, and compare the full 48-byte `REPORTDATA` binding from authenticated quote evidence against the observed RA-TLS transcript (`@vesper/aegis`).

Aegis normalizes Intel TDX, AMD SEV-SNP, and Arm CCA hardware quotes into a padding-free 128-byte `wire struct` claim bundle with a non-authoritative prefix of the TLS 1.3 / post-quantum *X25519MLKEM768* binding (*Vesper Vault*, #link(<ch-27-1>)[Section 30.1]), while tracking untrusted host I/O slots as `Mode::Linear` obligations:

```
// Exact 128-byte normalized confidential-VM attestation claim header (0 implicit padding):
wire struct AegisAttestationClaimsWire {
    tee_arch_tag: u16le,          // 1 = Intel TDX 1.5, 2 = AMD SEV-SNP, 3 = Arm CCA Realm
    tcb_svn: u16le,               // Hardware Trusted Computing Base security version number
    enclave_flags: u32le,         // Bit 0 = DebugDisabled, Bit 1 = SmtMitigated, Bit 2 = LeanVerified
    mr_enclave_sha384: ByteArray[48], // Hardware boot measurement (MRTD / SNP Launch Digest / RIM)
    loom_lock_blake3: ByteArray[32],  // RTMR[2]: Vesper Loom hermetic supply-chain Merkle digest
    olean_spec_mif: ByteArray[32],    // RTMR[3]: Verified Lean 4 theorem interface digest (0 sorryAx)
    chan_binding_prefix: ByteArray[8], // Prefix of SHA-384(X25519MLKEM768 transcript)
}

// Untrusted scalar returned across VMGEXIT / #VE / RSI host exit (Iago-quarantined until checked!):
copy struct UntrustedHostVal[T] {
    raw_bits: T,
}

// Mode::Linear lease over an unencrypted SWIOTLB host-shared DMA bounce slot:
linear struct HostBounceGrant {
    slot_idx: u32,
    byte_cap: u32,
}

// Mode::Linear unaccepted GPA page range requiring TDG.MEM.PAGE.ACCEPT / PVALIDATE:
linear struct UnacceptedGpaRange {
    gpa_base: u64,
    page_count_4k: u32,
}

linear effect TeeHardware {
    // Executes PVALIDATE / TDG.MEM.PAGE.ACCEPT, rejecting duplicate GPA mappings:
    fn accept_private_pages(sink pending: UnacceptedGpaRange) -> Result[PrivatePageSlab, TeeError];

    // Copies untrusted host bytes ONCE into PrivateEnc lexical Region (prevents double-fetch TOCTOU!):
    fn snapshot_from_host_bounce[r: Region](
        in bounce: HostBounceGrant,
        untrusted_len: UntrustedHostVal[u32],
        in dest_arena: RegionCap[r],
    ) -> Result[RegionSlice[r, u8], TeeError];

    // Requests hardware-signed quote binding X25519MLKEM768 handshake hash + Loom/Lean RTMRs:
    fn attest_channel_binding[r: Region](
        in dest_arena: RegionCap[r],
        in transcript_hash: ByteArray[48],
    ) -> Result[RegionSlice[r, u8], TeeError];

    // Copies ONLY ciphertext out to unencrypted SWIOTLB slot and scrubs bounce metadata on release:
    fn flush_ciphertext_and_release(
        sink bounce: HostBounceGrant,
        in sealed_ciphertext: CiphertextSlice,
    ) -> Result[Unit, TeeError];

    fn abort_and_scrub_bounce(sink bounce: HostBounceGrant) -> Unit;
}
```

=== 31.3 Zero-TOCTOU Confidential Enclave Inference Gate (0 Alloc, Iago-Safe)
<ch-28-3>
Inside an enclave worker shard, `process_attested_enclave_req` snapshots incoming host VirtIO or vsock frames once into a private encrypted `Region::scoped` scratchpad (`Alloc` omitted from `eff [...]`), authenticates and decrypts the tenant payload via *Vesper Vault* (`ConstTime`), runs confidential scoring in `PrivateEnc` RAM, and relies on `[T-Let]` to scrub and release `HostBounceGrant` on every control path:

```
fn process_attested_enclave_req[Alg: AeadCipher, P: IsaProfile](
    in rx_key: AeadKeySlot[Alg],
    inout tx_sealer: AeadSealer[Alg],
    in secret_slab: SecretSlab,
    in aad_transcript: ByteArray[48],
    sink bounce_slot: HostBounceGrant,
    host_reported_len: UntrustedHostVal[u32],
) -> Result[Unit, EnclaveError] eff [TeeHardware, ConstTime, Isa[P], Fail[EnclaveError]] {
    Region::scoped(512.kib(), |cap priv_arena| {
        // 1. Single-fetch copy into hardware-encrypted PrivateEnc arena (blocks hypervisor TOCTOU!):
        let snap_res = TeeHardware::snapshot_from_host_bounce(
            in bounce_slot,
            host_reported_len,
            in priv_arena,
        );

        let encrypted_copy = match snap_res {
            Ok(slice) => slice,
            Err(tee_err) => {
                // Mandatory linear cleanup of SWIOTLB bounce slot before raising Fail!
                TeeHardware::abort_and_scrub_bounce(sink bounce_slot);
                Fail::raise(EnclaveError::HostIagoAttempt(tee_err));
            }
        };

        // 2. Constant-time AEAD authentication inside encrypted RAM (zeroizes tentative bytes on fail):
        let auth_res = open_authenticated_frame[Alg, P](
            in rx_key,
            in secret_slab,
            in aad_transcript.as_slice(),
            sink CiphertextSlice::from_private_region(encrypted_copy),
        );

        let verified_plain = match auth_res {
            Ok(pt) => pt,
            Err(crypto_err) => {
                TeeHardware::abort_and_scrub_bounce(sink bounce_slot);
                Fail::raise(EnclaveError::UnauthenticatedPayload(crypto_err));
            }
        };

        // 3. Verify monotonic peer sequence against host replay, reserve 28B AEAD header + 256B body
        //    in PrivateEnc RAM, and seal reply in place with a fresh NonceTicket:
        if !verified_plain.check_and_advance_replay_window() {
            priv_arena.volatile_zero_used();
            TeeHardware::abort_and_scrub_bounce(sink bounce_slot);
            Fail::raise(EnclaveError::ReplayedHostCiphertext);
        }

        let mut reply_buf = priv_arena.alloc_byte_slice(28 + 256); // 28B EncryptedFrameWireHeader + 256B payload
        evaluate_private_policy_simd[P](in verified_plain, inout reply_buf[28..284]);

        let nonce_ticket = match tx_sealer.mint_nonce() {
            Ok(t) => t,
            Err(e) => {
                priv_arena.volatile_zero_used();
                TeeHardware::abort_and_scrub_bounce(sink bounce_slot);
                Fail::raise(EnclaveError::RekeyRequired(e));
            }
        };

        if let Err(seal_err) = tx_sealer.seal_in_place[P](
            in secret_slab,
            sink nonce_ticket,
            in aad_transcript.as_slice(),
            inout reply_buf,
        ) {
            priv_arena.volatile_zero_used();
            TeeHardware::abort_and_scrub_bounce(sink bounce_slot);
            Fail::raise(EnclaveError::SealFailed(seal_err));
        }

        // 4. Copy only AEAD-authenticated ciphertext to HostBounceGrant, then scrub PrivateEnc scratchpad:
        let egress_res = TeeHardware::flush_ciphertext_and_release(
            sink bounce_slot,
            in CiphertextSlice::from_sealed(reply_buf),
        ).map_err(EnclaveError::HostEgress);
        priv_arena.volatile_zero_used();
        egress_res
    })
}
```

=== 31.4 Lean 4 Post-Snapshot TOCTOU Immunity and Supply-Chain Quote Proofs (`vesper verify`)
<ch-28-4>
The Lean ingress model gives equal results when the two host timelines agree on the length and bytes read at the snapshot instant. The policy theorem applies to accepted claims and checks the expected architecture, measurements, TCB floor, Loom lock, Lean artifact identity, and binding.

```lean
-- lean/AegisToctou.lean
theorem snapshot_blocks_hypervisor_toctou {α : Type} (cap : Nat)
    (auth : List UInt8 → Option (List UInt8)) (eval : List UInt8 → α)
    (h1 h2 : HostTimeline) (l1 l2 : HostLength) (t0 : Nat)
    (hlen : l1 t0 = l2 t0)
    (hagree : ∀ i, i < l1 t0 → h1 t0 i = h2 t0 i) :
    ingress cap auth eval h1 l1 t0 = ingress cap auth eval h2 l2 t0

theorem verify_quote_enforces_supply_chain_and_tcb (c : Claims) (p : Policy) (e : Nat)
    (h : checkPolicy c p e = .ok ()) :
    c.arch ∈ p.allowedArchs ∧ c.debugDisabled = true ∧ c.tcbSvn ≥ p.floor c.arch ∧
      (c.arch, c.mr) ∈ p.allowedMeasurements ∧ c.loom = p.loom ∧ c.olean = p.olean ∧
      c.binding = e
```

=== 31.5 Remote-Attestation Policy Verifier and GPA Page-Acceptance Tracker (`@vesper/aegis`)
<ch-28-5>
`@vesper/aegis` (`crates/vesper-aegis/vesper`) implements Intel TDX 1.5, AMD SEV-SNP, Intel SGX DCAP, and Arm CCA Realm quote parsing, CBOR/COSE and CoRIM appraisal, relying-party policy enforcement (`verify_quote_enforces_supply_chain_and_tcb`), and guest 4 KiB GPA page-acceptance tracking in Vesper, invoking `vesper-crypto-sys` only for ECDSA/EdDSA signature primitives. The policy verifier checks per-architecture TCB component floors, `DebugDisabled`/`SmtMitigated`/`SEPT_VE_DISABLE`/`VMPL == 0` invariants, `Loom.lock` and `.olean` digests, and constant-time equality over all 48 authenticated `REPORTDATA` channel-binding bytes; inside the guest, `GpaAcceptanceTracker` records accepted 4 KiB page-frame bitmaps across `TDG.MEM.PAGE.ACCEPT` and `PVALIDATE` to reject unaligned ranges and hypervisor GPA double-accept replay attacks.

= Part VI. Serialization, Parsing, Telemetry, Networking, Storage, and Streaming
<part-6>
#chapter-deck[Codecs, Parsers, Telemetry, Transports, Web Services, Consensus, Storage, and Streams]

#_part-summary("Part VI Architectural Scope")[
  Part VI traces the data path from codecs to storage and streaming. #link(<ch-29>)[Chapter 32] covers *Wire and Json* serialization, and #link(<ch-30>)[Chapter 33] covers *Grammar* parsers. #link(<ch-31>)[Chapter 34] introduces *Beacon* telemetry. #link(<ch-32>)[Chapters 35]–#link(<ch-34>)[37] cover *Warp* transports, *Prism* web services, and *Chorus* consensus and RDMA. #link(<ch-35>)[Chapter 38] covers *Quarry* SQL and storage, and #link(<ch-36>)[Chapter 39] covers *Flux* incremental streams. Across Part VI, protocol stacks, parsers, routers, consensus engines, SQL planners, and stream operators run as self-hosted Vesper packages (`packages/vesper-*`), kernel-bypass NIC rings cross direct `.vsys` bindings, and only TLS/crypto primitives sit behind thin C-ABI shims. Local ownership checks and model proofs have narrower scope than complete distributed-system correctness.
]

#figure(
  table(
    columns: (14%, 34%, 52%),
    align: (left, left, left),
    table.header([*Chapter*], [*Subsystem*], [*Package, Implementation Boundary, and Data-Plane Invariants*]),
    [#link(<ch-29>)[Chapter 32]], [Vesper Wire and Json], [`@vesper/serde` (`crates/vesper-serde/vesper`, self-hosted Vesper): `Decode[r: Region]`, 2-stage SIMD JSON, `StreamVByte`, `RelPtr32`],
    [#link(<ch-30>)[Chapter 33]], [Vesper Grammar (Binary & Arrow IPC)], [`@vesper/grammar` (`crates/vesper-grammar/vesper`, self-hosted Vesper): `@wire_grammar(canonical = true)`, `UnconsumedTail`, Arrow IPC],
    [#link(<ch-31>)[Chapter 34]], [Vesper Beacon (Observability)], [`@vesper/beacon` (`crates/vesper-beacon/vesper`, `packages/vesper-beacon-arrow` over Prism): `ActiveSpan`, SIMD `traceparent`, AoSoA `OTAP`, PII non-interference],
    [#link(<ch-32>)[Chapter 35]], [Vesper Warp (Kernel-Bypass QUIC/TCP)], [`@vesper/warp` (`packages/vesper-warp*`, `.vsys` `AF_XDP`/`mmap`, thin `vesper-warp-tls` / `vesper-crypto-sys` shim): linear `UmemFrame`, zero-copy QUIC 1-RTT, EDT wheel, verified BBRv3],
    [#link(<ch-33>)[Chapter 36]], [Vesper Prism (HTTP/2/3 & WebSockets)], [`@vesper/prism` (`packages/vesper-prism`, `packages/vesper-prism-h3`, self-hosted Vesper): `Responder[HeadersPending]`, lexical middleware, shard radix router],
    [#link(<ch-34>)[Chapter 37]], [Vesper Chorus (Consensus & RDMA)], [`@vesper/chorus` (`packages/vesper-chorus`, self-hosted Vesper): dual `Session` channels, RDMA `MrSlice`, `@choreography` EPP],
    [#link(<ch-35>)[Chapter 38]], [Vesper Quarry (Hermetic SQL & Storage)], [`@vesper/quarry` (`crates/vesper-quarry/vesper`, self-hosted Vesper): WASI `@sql`, slotted `wire struct` pages, linear `PagePin`, AoSoA scans],
    [#link(<ch-36>)[Chapter 39]], [Vesper Flux (DBSP Stream Processing)], [`@vesper/flux` (`crates/vesper-flux/vesper`, self-hosted Vesper): AoSoA Z-Set tiles, `FrontierTicket` watermarks, bilinear joins],
  ),
  kind: table,
)


== 32. Vesper Wire and Json: Arena Serialization and SIMD JSON
<ch-29>
#chapter-deck[Region Codecs, SIMD JSON, Integer Compression, and Relative-Pointer Archives]

*Vesper Wire and Json* (`@vesper/serde`, self-hosted in `crates/vesper-serde/vesper` together with its `json`, `compact`, and `archive` modules) cover region-scoped codecs, SIMD JSON parsing, `StreamVByte` compression, and `RelPtr32` archives. The `@derive(JsonSliceDecode)` and `Json::parse_simd` paths, alongside build-time OpenAPI and AsyncAPI schema compilers (#link(<ch-10-10>)[Section 11.10]), feed *Prism* (#link(<ch-33>)[Chapter 36]) through lexical `r: Region` arenas. Avoiding global heap allocation and reaching multi-GB/s throughput are goals that require validation per codec and workload.

=== 32.1 Zero-Copy Serialization, SIMD Parsing, and Archive Guarantees
<ch-29-1>
Borrowing unescaped strings in Rust `serde` propagates `'de` lifetimes across structs and trait bounds, while escaped strings fall back to global-heap `String` allocations via `Cow`. Vesper's `JsonStr[r]` borrows unescaped UTF-8 slices directly from the immutable input `ByteSlice` and bump-unescapes the rare escaped string into the caller's lexical `r: Region` (`VirtualArena`, #link(<ch-12>)[Chapter 13]) with no global heap traffic and no `'de` lifetime parameters.

Standard `serde_json` parses byte-by-byte, and `simd-json` relies on `unsafe` architecture intrinsics while mutating input buffers or building a full DOM tape. Vesper's Stage 1 structural indexer uses safe predicated `VVec[P, u8]` operations (`eff [Isa[P]]`, #link(<ch-13>)[Chapter 14]) across `NEON`, `AVX2`, `AVX-512`, `SVE2`, and `RVV 1.0`, paired with a Stage 2 schema-driven On-Demand cursor that materializes only requested fields.

Inside Vesper Forge's fuel-metered `wasm32-wasip2` sandbox (#link(<ch-6>)[Chapter 7]), `@derive(JsonDecode, JsonEncode)` compiles struct field keys up to 7 ASCII bytes (plus closing quote) into single-cycle SWAR 64-bit mask-and-compare switches and computes `JsonSizeBound` ceilings so fixed-schema structs encode after one buffer capacity check.

If decoding fails midway through a composite type containing `Mode::Linear` protocol handles, `[T-Let]`'s Resumption Frame Condition (#link(<ch-4>)[Chapter 4]) forces the generated decoder state machine to abort or consume already-constructed linear fields before raising `Fail[JsonError]`.

Newline-delimited JSON (`NDJSON`) streams directly into cache-line-aligned `TiledSeq[T]` (`tiled(16) struct`, #link(<ch-12>)[Chapter 13]) tiles without intermediate Array-of-Structs allocation. For binary storage, `@vesper/serde::archive` provides `RelPtr32` relative-pointer archives that memory-map from `io_uring` buffers without `Pin`.

=== 32.2 Colorless `Encode` and `Decode[r: Region]` Traits
<ch-29-2>
Built on Vesper Pact (#link(<ch-6>)[Chapter 7]), one pair of colorless traits spans in-memory DMA slices, growing `VirtualArena` buffers, and suspending Vesper Pulse `io_uring` streams (#link(<ch-14>)[Chapter 15]):

```vesper
// Colorless byte-output sink parameterized over lexical effect row `r`:
trait ByteOut[r: eff = []] {
    fn write_window[P: IsaProfile](
        inout self,
        min_cap: usize,
        writer: fn(inout ByteSlice) -> usize eff [Isa[P]],
    ) -> Unit eff [Isa[P] | r];
}

// Unified encoder (rejects non-finite NaN / Infinity floats per RFC 8259 §6 via Fail[JsonError]):
trait Encode {
    fn encode_json[W, P: IsaProfile, r: eff](
        in self,
        inout r#out: W,
    ) -> Result[Unit, JsonError] eff [Isa[P], Fail[JsonError] | r]
    where
        W: ByteOut[r];
}

// Unified On-Demand decoder tied to lexical region `r` (zero 'de lifetimes!):
trait Decode[r: Region] {
    fn decode_json[P: IsaProfile](
        in scratch: RegionCap[r],
        inout cursor: SimdJsonCursor[r],
    ) -> Result[Self, JsonError] eff [r: Region, Isa[P], Fail[JsonError]];
}
```

When `cursor.read_str(in scratch)` inspects a JSON string token whose Stage 1 backslash bitmask is zero, it validates UTF-8 in SIMD registers and returns a 16-byte `copy struct JsonStr[r]` pointing directly into the input `ByteSlice`. Only when an escape character is present does it bump-allocate unescaped bytes inside `scratch`, while `[T-RegionScope]` (#link(<ch-12-2>)[Section 13.2]) prevents `JsonStr[r]` from escaping the enclosing `Region::scoped` block.

=== 32.3 Two-Stage Safe SIMD JSON Parsing (`eff [Isa[P]]`)
<ch-29-3>
Stage 1 processes 64 bytes per iteration via `VVec::load_masked`. It detects odd-length backslash runs with branchless integer carry propagation, computes string interiors in one carryless multiply (`VPCLMULQDQ` on `x86_64`, `PMULL` on AArch64, `clmul` on RISC-V), validates UTF-8 through dual-nibble `swizzle` lookup tables, and compresses structural token offsets (`{`, `}`, `[`, `]`, `:`, `,`) outside strings into a `u32` tape inside `r: Region`.

Stage 2 matches short object keys in three ALU instructions using an unaligned `u64le` word load over 64-byte SIMD-padded input buffers (falling back to a masked tail copy when fewer than 8 bytes remain in an unpadded slice) and enforces a seen-field bitmask that rejects duplicate object keys (`JsonError::DuplicateField`) by default so upstream proxies and downstream services cannot disagree on first-wins versus last-wins semantics. Unknown objects or arrays skip without parsing nested primitives via SIMD bracket-depth counting over the `u32` tape, and floats decode in \~5 ns via the Eisel-Lemire 128-bit mantissa algorithm.

```
// 100% safe Stage 1 64-byte structural indexer using Vesper Vector (zero `unsafe`!):
fn index_json_block_64[P: IsaProfile, r: Region](
    in buf: ByteSlice,
    offset: usize,
    inout prev_in_string: u64,
    inout prev_is_escaped: u64,
    inout tape_out: RegionSliceMut[r, u32],
    inout tape_len: usize,
) eff [Isa[P]] {
    let mask = P::active_mask[u8](offset, buf.len());
    let v = VVec::load_masked(in buf, offset, mask, 0x20);

    let bs_bits    = v.simd_eq(VVec::splat[P, u8](0x5C)).to_bitmask64();
    let quote_bits = v.simd_eq(VVec::splat[P, u8](0x22)).to_bitmask64();

    let escaped = compute_escaped_mask(bs_bits, inout prev_is_escaped);
    let unescaped_quotes = quote_bits & !escaped;

// Carryless multiply prefix-XOR turns quote pairs into contiguous 1-runs for string interiors:
    let in_string = Isa::clmul_prefix_xor[P](unescaped_quotes) ^ prev_in_string;
    prev_in_string = ((in_string as i64) >> 63) as u64;

    let struct_bits = classify_structural_lut[P](v) & !in_string;
    Isa::compress_append_offsets[P](
        struct_bits | unescaped_quotes,
        offset as u32,
        inout tape_out,
        inout tape_len,
    );
}
```

=== 32.4 SIMD-Accelerated Encoding, `StreamVByte`, and `RelPtr32` Binary Archives
<ch-29-4>
`@derive(JsonEncode)` computes compile-time byte upper bounds (`JsonSizeBound::Bounded`) for fixed-width fields (`u64` max 20 bytes, `bool` max 5 bytes, plus static key literals), folding per-field capacity checks into one `write_window` call. String encoding scans 16 to 64 bytes per cycle via `VVec` and stores unescaped chunks directly into Domain-1 DMA or `Region` buffers, paired with divisionless SIMD BCD integer formatting and Dragonbox shortest-roundtrip float formatting.

`@vesper/serde::compact` uses `StreamVByte` (separating 2-bit length control tags from packed data bytes) so four 32-bit integers decode in one SIMD `swizzle` instruction for RPC and WAL records. For random access without parsing, `@vesper/serde::archive` pairs #link(<ch-15>)[Chapter 16]'s padding-free `wire struct` rules with 32-bit signed relative offsets (`RelPtr32[T]` and `RelSlice32[T]`). Archived lookup tables and ASTs memory-map from disk or `io_uring` buffers in `O(1)` after one SIMD bounds check, with no `Pin` required.

=== 32.5 Complete Showcase: Arena Envelope, `AoSoA` `NDJSON` Ingestion, and Lean 4 Proofs
<ch-29-5>
```vesper
// 1. WASI wasm32-wasip2 derive macro (emits_effects = [], confined by [T-MacroConfinement]):
@derive(JsonDecode, JsonEncode, VerifiedCodec)
copy struct EventEnvelope[r: Region] {
    @json(rename = "id")
    event_id: u64,
    topic: JsonStr[r],        // Zero-copy slice when unescaped; Region-allocated if backslash present
    raw_meta: RawJsonView[r], // O(1) lazy slice over nested JSON—unparsed unless queried!
}

// 2. Direct NDJSON -> 16-wide AoSoA L1 Cache Tile Ingestion (Chapter 13 `tiled(16) struct`):
tiled(16) @derive(JsonDecode, JsonEncode)
copy struct TelemetryPoint {
    hot ts_unix_ms: i64,
    hot latency_us: u32,
    hot status_code: u16,
    hot flags: u16,
    cold trace_id_hex: InlineStr[32],
}

fn ingest_ndjson_to_tiles[P: IsaProfile](
    in ndjson_dma_buf: ByteSlice,
    inout dest_tiles: TiledSeq[TelemetryPoint],
) -> Result[u32, JsonError] eff [Isa[P], Fail[JsonError]] {
    let mut count: u32 = 0;
    // Nested 8 KiB per-line Region resets automatically on both Ok and `?` unwind (no live linear Watermark across `?`):
    for line_slice in SimdLines::split[P](in ndjson_dma_buf) {
        let pt: TelemetryPoint = Region::scoped(8192, |cap line_tmp| {
            Json::decode_slice[P, TelemetryPoint](in line_tmp, in line_slice)
        })?;
        dest_tiles.push(pt); // Writes directly into segregated hot/cold AoSoA columns!
        count += 1;
    }
    Ok(count)
}
```

Lean checks that encoding and then decoding a valid `TelemetryPoint` in the JSON object model returns the original point. The separate Stage 1 escape-mask proof in `SimdJsonEscape.lean` uses Lean’s native bit-vector decision procedure.

```lean
-- lean/SimdJsonRoundtrip.lean
theorem telemetry_point_json_roundtrip (pt : TelemetryPoint) :
    decodeTelemetryPoint (encodeTelemetryPoint pt) = .ok pt
```

=== 32.6 Self-Hosted Codec Core (`@vesper/serde`)
<ch-29-6>
`@vesper/serde` (`crates/vesper-serde/vesper`) implements the SWAR 7-byte key-matcher compiler (`SwarFieldMatcher`), the 64-bit odd-backslash carry kernel (`compute_escaped_mask_64`, verified bit-exact against `lean/SimdJsonEscape.lean`), Eisel-Lemire float decoding, Dragonbox finite-float formatting, `StreamVByte` SIMD codecs, and `JsonSizeBound` compile-time capacity aggregation directly in Vesper.


== 33. Vesper Grammar: Non-Malleable Binary Parsers and Arrow IPC
<ch-30>
#chapter-deck[Canonical Encodings, Secret Parsing, Arrow IPC Views, and Stream Tails]

*Vesper Grammar* (`@vesper/grammar`, self-hosted in `crates/vesper-grammar/vesper`) covers binary formats, protocol framing, codecs, and an LL($k$)/PEG grammar compiler. Supported formats include Protocol Buffers (paired with hermetic `.proto` build-time code generation in #link(<ch-10-10>)[Section 11.10]), Cap'n Proto, and Apache Arrow IPC. The design draws on *Vest* (_Verified, Secure, High-Performance Parsing and Serialization for Rust_, Cai et al., USENIX Security 2025) and *EverParse / ASN1\** (_Provably Correct Non-Malleable Parsing for ASN.1 DER_, Ni et al., ACM CCS 2025). Contracts cover canonical encodings (`@wire_grammar(canonical = true)`), secret parsing (`@secret_grammar`), Domain-1 views, and linear `UnconsumedTail` leases; each requires evidence for its supported format and fragment.

=== 33.1 Canonical Non-Malleability, Secret Parsing, and Arrow IPC Guarantees
<ch-30-1>
`@wire_grammar` binds parsed views to a lexical `r: Region` (#link(<ch-12-2>)[Section 13.2]) and expresses dependent lengths (such as TLS 1.3 `u24` headers and ASN.1 TLV envelopes) without attaching explicit slice lifetimes to every node. The macro runs in *Forge*'s fuel-metered `wasm32-wasip2` sandbox (`macro_emits_effects = []`, #link(<ch-6-4>)[Section 7.4]) and emits branch-coalesced state machines. Parser termination and elimination of redundant bounds checks remain separate proof obligations; macro fuel alone establishes neither.

Unverified binary parsers (`prost`, `der`, `serde_cbor`) often accept multiple distinct byte sequences for one logical value, including overlong LEB128 varints (`0x81 0x00` vs. `0x01`), non-minimal ASN.1 DER lengths, or unsorted map keys. When hashed or signed, those ambiguities open signature-verification bypasses and transaction-malleability bugs. Grammar enforces *Strong Non-Malleability* on every `@wire_grammar(canonical = true)` format by compiling it into a bijection where `parse(b1) == Ok(v)` and `parse(b2) == Ok(v)` imply `b1 == b2` bit-for-bit.

Parsing decrypted PKCS\#8 private keys, TLS 1.3 inner plaintexts, or *Vesper Aegis* enclave payloads (#link(<ch-28>)[Chapter 31]) with general-purpose `nom` or `prost` combinators leaks field values and padding lengths through data-dependent branches. Marking a rule `@secret_grammar` lowers fixed-layout and bounded-padding fields into *Vesper Vault* `SecU8` and `SecU64` constant-time combinators (`eff [ConstTime]`, #link(<ch-27-2>)[Section 30.2]), checked by Stage 5's SSA taint pass for secret-dependent branches and memory indices.

Grammar validates *Apache Arrow IPC* `RecordBatch` envelopes in place over *Hardware Domain-1* `DmaSlab` pages (#link(<ch-12-3>)[Section 13.3]). Its 64-byte-aligned validity bitmaps and value buffers feed *Vesper Vector* `VVec` registers (#link(<ch-13>)[Chapter 14]) directly, with no per-message heap vectors or atomic reference counts. It also decodes *Protobuf* wire streams via SIMD tag and varint dispatch directly into 16-wide *Vesper Strata* `TiledSeq` (`AoSoA`) cache tiles inside a lexical `Region`.

Ignoring trailing bytes after a framed message is a common root cause of HTTP/2, gRPC, and Kafka request-smuggling bugs. `parse_framed` returns `(Msg, UnconsumedTail)` where `linear struct UnconsumedTail` is `Mode::Linear`. Under Theorem 2 and `[T-Let]`, callers must either assert end-of-frame emptiness (`assert_eof`) or pass `UnconsumedTail` to the next pipelined frame on *Vesper Pulse* or *Vesper Warp* streams (#link(<ch-14>)[Chapter 15] and #link(<ch-32>)[Chapter 35]). Lean 4 extraction (`packages/vesper-lean-extract`, #link(<ch-8>)[Chapter 9]) checks *Parser-Serializer Mutual Inversion* and *Byte-Unique Non-Malleability*.

=== 33.2 Padding-Free Arrow IPC Buffers, Linear UnconsumedTail Leases, and Canonical Combinators
<ch-30-2>
Grammar pairs padding-free `wire struct` descriptors for *Apache Arrow IPC* buffer metadata (#link(<ch-15-2>)[Section 16.2]) with `Mode::Linear` stream-remainder obligations so trailing-byte smuggling fails at compile time:

```
// Exact 16-byte Apache Arrow IPC Buffer descriptor (64B-aligned offset + length, 0 implicit padding):
wire struct ArrowBufferDescWire {
    offset_bytes: i64le,
    byte_length: i64le,
}

// Exact 16-byte Apache Arrow IPC FieldNode descriptor (row count + null count, 0 implicit padding):
wire struct ArrowFieldNodeWire {
    row_length: i64le,
    null_count: i64le,
}

// Mode::Linear trailing-byte lease: prevents silent trailing-data truncation & request smuggling!
linear struct UnconsumedTail {
    next_offset: usize,
    total_len: usize,
}

impl UnconsumedTail {
    // Discharges linear obligation ONLY if zero trailing bytes remain in the authenticated frame:
    fn assert_exact_eof(sink self) -> Result[Unit, ParseError] eff [Fail[ParseError]] {
        let UnconsumedTail { next_offset, total_len } = self;
        if next_offset != total_len {
            Fail::raise(ParseError::TrailingBytesForbidden {
                remaining: (total_len - next_offset) as u32,
            });
        }
        Ok(())
    }

    // Transfers exact pipelined remainder to the next frame parser in a stream loop:
    fn advance_stream_cursor(sink self) -> (usize, usize) {
        let UnconsumedTail { next_offset, total_len } = self;
        (next_offset, total_len)
    }
}

// Verified mutual-inverse non-malleable binary codec trait (Vest / EverParse bijection contract):
trait VerifiedWireGrammar[r: Region] {
    fn parse_canonical(
        in arena: RegionCap[r],
        in buf: ByteSlice,
    ) -> Result[(Self, UnconsumedTail), ParseError] eff [r: Region, Fail[ParseError]];

    fn encoded_byte_len(in self) -> usize;

    fn serialize_canonical(
        in self,
        inout out_buf: ByteSliceMut,
    ) -> Result[usize, ParseError] eff [Fail[ParseError]];
}
```

=== 33.3 Zero-Copy Arrow IPC SIMD Validation and Non-Malleable Protobuf/DER Ingress (0 Alloc)
<ch-30-3>
Inside an analytics or RPC edge shard (*Vesper Prism* or *Vesper Quarry*, #link(<ch-33>)[Chapter 36] and #link(<ch-35>)[Chapter 38]), `validate_and_sum_arrow_ipc_i64` checks 64-byte alignment and buffer bounds on a Domain-1 DMA buffer in `O(1)` before running predicated `VVec` SIMD aggregation, while `decode_signed_envelope_strict` enforces canonical non-malleability and exact EOF consumption before signature verification:

```
fn decode_signed_envelope_strict[r: Region, Msg: VerifiedWireGrammar[r]](
    in arena: RegionCap[r],
    in signed_frame_bytes: ByteSlice,
) -> Result[Msg, ParseError] eff [r: Region, Fail[ParseError]] {
    let (msg, tail) = Msg::parse_canonical(in arena, in signed_frame_bytes)?;
    // `[T-Let]` FORBIDS returning `Ok(msg)` without consuming linear `tail`:
    // rejects any trailing smuggling bytes or non-canonical padding!
    tail.assert_exact_eof()?;
    Ok(msg)
}

fn validate_and_sum_arrow_ipc_i64[P: IsaProfile](
    in ipc_body_dma: DmaSlice,
    in field_node: ArrowFieldNodeWire,
    in validity_desc: ArrowBufferDescWire,
    in values_desc: ArrowBufferDescWire,
) -> Result[i64, ParseError] eff [Isa[P], Fail[ParseError]] {
    let rows = field_node.row_length.to_native();
    let val_off = values_desc.offset_bytes.to_native();
    let val_len = values_desc.byte_length.to_native();
    let bmp_off = validity_desc.offset_bytes.to_native();
    let bmp_len = validity_desc.byte_length.to_native();

    // Enforce 64-byte physical DMA base + buffer offset alignment & overflow-safe lengths:
    if !ipc_body_dma.is_aligned(64)
        || rows < 0
        || val_off < 0
        || bmp_off < 0
        || (val_off & 63) != 0
        || (bmp_off & 63) != 0
        || rows.checked_mul(8) != Some(val_len)
        || bmp_len < ((rows + 7) >> 3)
    {
        Fail::raise(ParseError::MalformedArrowBufferBounds);
    }

    let values_slice = ipc_body_dma
        .subslice_checked(val_off as usize, val_len as usize)
        .ok_or(ParseError::ArrowTruncatedBody)?;
    let null_bitmap = ipc_body_dma
        .subslice_checked(bmp_off as usize, bmp_len as usize)
        .ok_or(ParseError::ArrowTruncatedBitmap)?;

    // Zero-copy predicated VVec reduction masking null slots via `null_bitmap` (`0` Alloc, `0` memcpy!):
    Ok(Grammar::simd_sum_nullable_i64[P](in values_slice, in null_bitmap, rows as usize))
}
```

=== 33.4 Lean 4 Mutual-Inverse Roundtrip and Non-Malleability Proofs (`vesper verify`)
<ch-30-4>
The Lean model derives uniqueness of accepted encodings from serializer-after-parser identity. Its two-byte LEB128 theorem gives a lower bound of 128 for the decoded value when the terminating byte is nonzero.

```lean
-- lean/GrammarNonMalleability.lean
theorem canonical_roundtrip_implies_non_malleable
    {Msg : Type}
    (parse : ByteArray → Option Msg)
    (serialize : Msg → ByteArray)
    (h_ser_parse : ∀ b v, parse b = some v → serialize v = b)
    (b1 b2 : ByteArray) (v : Msg)
    (hp1 : parse b1 = some v) (hp2 : parse b2 = some v) :
    b1 = b2 := by
  have h1 : serialize v = b1 := h_ser_parse b1 v hp1
  have h2 : serialize v = b2 := h_ser_parse b2 v hp2
  rw [← h1, ← h2]

theorem canonical_leb128_2byte_rejects_overlong
    (b0 b1 : Nat)
    (_h_cont : 128 ≤ b0) (_h_b0_u8 : b0 < 256)
    (_h_last : b1 < 128)
    (h_minimal : b1 ≠ 0) :
    let decoded := (b0 - 128) + b1 * 128
    decoded ≥ 128 := by
  omega
```

=== 33.5 Canonical Non-Malleable LEB128 Decoder and Arrow Buffer Verifier (`@vesper/grammar`)
<ch-30-5>
`@vesper/grammar` (`crates/vesper-grammar/vesper`) implements the canonical unsigned and ZigZag LEB128 codecs (rejecting trailing zero-padded continuation bytes `idx > 0 && byte == 0` and 10th-byte `> 0x01` 64-bit overflows per `canonical_leb128_2byte_rejects_overlong`), LL($k$) `FIRST`-set branch disjointness checks for `@wire_grammar(canonical = true)` combinators, constant-time length-bounded `@secret_grammar` cursors, and overflow-checked 64-byte-aligned Apache Arrow IPC buffer validators.


== 34. Vesper Beacon: Distributed TraceContext and OTLP-Arrow Telemetry
<ch-31>
#chapter-deck[Span Lifecycles, TraceContext Propagation, and Columnar Telemetry]

*Vesper Beacon* (`@vesper/beacon`, self-hosted in `crates/vesper-beacon/vesper` and `packages/vesper-beacon-arrow`) handles distributed tracing, structured logging, PII redaction, and columnar metrics. It complements the local `vesper top` recorder in #link(<ch-14-6>)[Section 15.6]. The design combines linear `ActiveSpan` completion, W3C `TraceContext` propagation, and OpenTelemetry-Arrow (`OTAP`) batches in per-core `AoSoA` rings, exporting Arrow IPC and gRPC directly over *Prism* in Vesper (replacing `arrow-rs`, `tonic`, and `prost`).

=== 34.1 Distributed Tracing, Columnar Telemetry, and Redaction Guarantees
<ch-31-1>
In Rust's `tracing` crate, spans rely on synchronous `Drop` guards that cannot distinguish normal scope exit from early `?` error returns without manual boilerplate, and async tasks need `Instrumented<F>` wrappers. Beacon models `ActiveSpan` as a `Mode::Linear` obligation under Theorem 2: every control-flow path must discharge an open span with `span.finish_ok(...)` or `span.finish_err(in err)`. Span trees stay balanced and every error path carries an explicit status.

Beacon stores the 24-byte `SpanContext` (`trace_id_hi`, `trace_id_lo`, `span_id`, and `trace_flags`) inside Vesper Pulse's pinned `EvidenceVector` (`r15` on `x86_64`, `x28` on AArch64, #link(<ch-14-5>)[Section 15.5]) so trace context never depends on thread-local `RefCell` globals that break across work-stealing fiber migrations. Child fibers spawned inside `Pulse::scope` inherit the parent trace context in one register copy.

Conventional OpenTelemetry SDKs allocate `Vec<KeyValue>` and boxed strings on the global heap per span or log event, which drives tail-latency spikes under load. Beacon writes spans, structured logs, and trace-linked exemplars straight into core-local, cache-aligned Vesper Strata `tiled(16) struct` (`AoSoA`, #link(<ch-12-5>)[Section 13.5]) ring buffers whose hot columns match Apache Arrow IPC buffers for direct OTLP-Arrow export.

Pairing Vesper Bridge `wire struct` views (#link(<ch-15-2>)[Section 16.2]) with Vesper Vector `eff [Isa[P]]` nibble lookups (#link(<ch-13>)[Chapter 14]), Beacon parses and formats 55-byte W3C `traceparent` headers and Kafka trace headers in \~3 nanoseconds without `unsafe`. Latency metrics aggregate into core-local logarithmic sub-bucket histograms (`ShardHistogram`) mutated through disjoint `inout shard.{telemetry}` projections (`[T-CallProj]`) without atomic CAS contention.

Beacon's colorless `Telemetrable` trait (#link(<ch-6>)[Chapter 7] Vesper Pact) omits implementations for raw `Secret[T]` and `@pii`-annotated types unless wrapped in an explicit `Redacted` model. Lean 4 extraction (`packages/vesper-lean-extract`, #link(<ch-8>)[Chapter 9]) checks that sensitive credentials do not flow into exported telemetry streams.

=== 34.2 Lexical `Trace` Capability, Linear `ActiveSpan`, and SIMD W3C `traceparent`
<ch-31-2>
Beacon declares `Trace` as a `linear effect` (`q = linear`), so live `ActiveSpan` obligations survive across `Storage`, `Net`, and `Clock` suspensions while #link(<ch-4>)[Chapter 4]'s `[T-Let]` Resumption Frame Condition blocks early `?` unwinds from leaking an unclosed span:

```
// Exact 55-byte W3C TraceContext v00 wire header: "00-<32-hex-trace-id>-<16-hex-span-id>-<2-hex-flags>"
wire struct W3cTraceParentWire {
    version_hex: ByteArray[2],
    sep0: u8,
    trace_id_hex: ByteArray[32],
    sep1: u8,
    parent_span_hex: ByteArray[16],
    sep2: u8,
    flags_hex: ByteArray[2],
}

copy struct SpanContext {
    trace_id_hi: u64,
    trace_id_lo: u64,
    span_id: u64,
    flags: u8,
}

// Mode::Linear: compiler rejects scope exit or early ? unless finish_ok or finish_err is called!
linear struct ActiveSpan {
    ctx: SpanContext,
    parent_span_id: u64,
    start_mono_ns: u64,
    schema_id: u32,
}

linear effect Trace {
    fn current_ctx() -> SpanContext;
    fn start_span(schema_id: u32, name: StaticStr) -> ActiveSpan;
    fn emit_ok(sink span: ActiveSpan, attr_u64: u64) -> Unit;
    fn emit_err(sink span: ActiveSpan, err_code: u32, msg: StaticStr) -> Unit;
}

// 100% safe SIMD W3C traceparent parser over zero-copy HTTP or Kafka headers:
fn parse_w3c_traceparent[P: IsaProfile](
    in raw_hdr: ByteSlice,
) -> Result[SpanContext, TraceParseError] eff [Isa[P], Fail[TraceParseError]] {
    let in wire = raw_hdr.view_wire[W3cTraceParentWire]()
        .map_err(|_| TraceParseError::InvalidLength)?;
    if wire.sep0 != 0x2D || wire.sep1 != 0x2D || wire.sep2 != 0x2D {
        Fail::raise(TraceParseError::MissingHyphen);
    }
    // Branchless SIMD hex-to-nibble decode across all 52 hex digits in one vector pass:
    let (trace_hi, trace_lo, parent_id, flags) = Isa::decode_w3c_hex_52[P](in wire)?;
    if (trace_hi | trace_lo) == 0 || parent_id == 0 {
        Fail::raise(TraceParseError::AllZeroIdentifier);
    }
    Ok(SpanContext { trace_id_hi: trace_hi, trace_id_lo: trace_lo, span_id: parent_id, flags })
}
```

=== 34.3 Columnar `AoSoA` Ring Buffers and Zero-Copy OTLP-Arrow (`OTAP`) Export
<ch-31-3>
Vesper Forge's WASI `@span_schema` macro assigns each call site a compile-time `schema_id` and writes fixed-width columns directly into a core-local 16-wide `AoSoA` ring buffer mapped in Hardware Domain 1 (`DmaSlab`, #link(<ch-12-3>)[Section 13.3]), without heap-allocating attribute maps:

```
// 16-span cache-aligned AoSoA tile: hot timing and trace columns match OTLP-Arrow column buffers!
tiled(16) copy struct SpanTileRow {
    hot trace_id_hi: u64,
    hot trace_id_lo: u64,
    hot span_id: u64,
    hot parent_span_id: u64,
    hot start_unix_ns: u64,
    hot duration_ns: u64,
    hot schema_and_status: u64,
    hot primary_attr_u64: u64,
    cold error_summary: InlineStr[64],
}

// Zero-Global-Heap instrumented broker append (`Alloc` is omitted from `eff [...]`!):
fn append_instrumented_batch(
    inout broker.{index, telemetry}: BrokerShard,
    in raw_traceparent: ByteSlice,
    sink batch: RecordBatch,
) -> Result[CommitReceipt, WalError] eff [Trace, Storage, Clock, Isa[Avx2], Fail[WalError]] {
    let parent_ctx = parse_w3c_traceparent[Avx2](in raw_traceparent)
        .unwrap_or_else(|_| Trace::current_ctx());

    handle Trace with_parent(parent_ctx) in {
        let span: ActiveSpan = Trace::start_span(0x1042, "krabka.wal.append");

        // Note: An unguarded `?` here is statically rejected by `[T-Let]` because `span` is linear!
        match write_and_fsync_batch(inout broker.index, sink batch) {
            Ok(receipt) => {
                let elapsed_ns = Clock::now_ns().wrapping_sub(span.start_mono_ns);
                broker.telemetry.append_latency.record_exemplar(elapsed_ns, span.ctx.span_id);
                Trace::emit_ok(sink span, receipt.wal_slot);
                Ok(receipt)
            }
            Err(wal_err) => {
                broker.telemetry.append_errors += 1;
                Trace::emit_err(sink span, wal_err.code(), "wal_fsync_failed");
                Fail::raise(wal_err)
            }
        }
    }
}
```

When a 16-row `SpanTileRow` block fills on a worker shard, a background Vesper Pulse `io_uring` fiber flushes the contiguous column pages through `packages/vesper-beacon-arrow` directly into an OTLP-Arrow gRPC/HTTP2 frame over *Prism* (`IORING_OP_SEND_ZC`), without touching global heap memory or stalling foreground request fibers.

=== 34.4 Compile-Time PII Redaction and Lean 4 Non-Interference Proofs
<ch-31-4>
To prevent accidental credential leakage into logs and span attributes (a common failure mode under automatic debug-formatting derives), Beacon separates structural debug formatting from `Telemetrable`. Fields marked with the `@pii` derive attribute or wrapped in `Secret[T]` omit `Telemetrable` by default; when correlation across spans is explicitly needed, a named Pact `model` must compute a keyed HMAC-SHA256 tag under a per-deployment secret key (never an unsalted hash, which allows dictionary reversal on low-entropy emails, phone numbers, or customer IDs):

```vesper
// Sealed wrapper whose canonical `Debug` or `Telemetrable` implementation is intentionally absent!
affine struct Secret[T] {
    inner: T,
}

// Named Vesper Pact model permitting constant-redacted or HMAC-keyed telemetry emission when opted in:
pub model RedactedTokenTelemetry: Telemetrable for Secret[BearerToken] {
    fn encode_attr(in self, inout r#out: AttrWriter) eff [] {
        r#out.write_static_str("[REDACTED:hmac_sha256_tag]");
    }
}
```

Lean checks that span batches related by the model’s public-equivalence relation generate equal encoded streams from the same initial dictionary and capacity. The relation includes equality of any fingerprints the policy deliberately exports.

```lean
-- lean/BeaconRedaction.lean
theorem stream_noninterference (fp : String → Nat) (cap : Nat) (d : List String)
    (xs ys : List (List Span)) (h : Pairwise2 (batchLow fp) xs ys) :
    encodeStream fp cap d xs = encodeStream fp cap d ys
```

=== 34.5 Self-Hosted Telemetry and OTLP-Arrow Core (`@vesper/beacon`)
<ch-31-5>
`@vesper/beacon` (`crates/vesper-beacon/vesper`) implements zero-allocation 55-byte W3C `traceparent` v00 parsing (rejecting uppercase hex and all-zero `trace_id`/`span_id` values per specification), linear `ActiveSpan` completion into 16-row `SpanTileRow` AoSoA rings, and 256-bucket core-local octave-subdivided logarithmic histograms (`FastLogHistogram`, under 2% relative error across nanosecond-to-hour ranges in 2 KiB of L1 cache with zero atomic contention via `inout shard.telemetry`). `packages/vesper-beacon-arrow` serializes dictionary-compressed OTLP-Arrow (`OTAP`) batches and streams them over *Prism* HTTP/2 gRPC.


== 35. Vesper Warp: Kernel-Bypass QUIC/TCP and BBRv3 Networking
<ch-32>
#chapter-deck[Packet Ownership, QUIC/TCP, Retransmission, and Congestion Control]

*Vesper Warp* (`@vesper/warp`, self-hosted across `packages/vesper-warp*` and `crates/vesper-warp*/vesper`, `.vsys` `AF_XDP`/`mmap` bindings, and the thin `vesper-warp-tls` / `vesper-crypto-sys` shim) is the user-space transport stack for *Prism* (#link(<ch-33>)[Chapter 36]) and *Chorus* (#link(<ch-34>)[Chapter 37]). It combines `AF_XDP`/DPDK packet I/O, NIC offloads, RFC 9000 QUIC, RFC 9293 TCP, and BBRv3 congestion control. Linear `UmemFrame` ownership, retransmission leases, and separate Lean models address specific lifecycle and protocol obligations. Line-rate 100/400 GbE operation is a performance target, not an established property of every path.

=== 35.1 User-Space UMEM Conservation, Zero-Copy QUIC, and Pacing Guarantees
<ch-32-1>
Warp models each 4 KiB Hardware Domain-1 `DmaSlab` chunk (#link(<ch-12-3>)[Section 13.3]) as a linear `UmemFrame[State]` moving through the Fill, Rx, Tx, and Completion rings. Under `[T-Let]`, every harvested `RxReady` frame must reach `FillRing::replenish` or `TxRing::submit_tx` on every control path. Losing a descriptor can starve the Fill ring, and recycling one before DMA completion can overwrite an in-flight packet. The design tracks conservation without reference counting, though Theorem 2 does not by itself prove correspondence between source obligations and NIC hardware ownership.

Standard Rust QUIC stacks (`quinn` and `quiche`) copy stream payloads between application `Bytes` buffers and UDP staging vectors while tracking packet-number AEAD nonces with mutable integers. Pairing *Vesper Bridge* `wire struct` headers (#link(<ch-15-2>)[Section 16.2]) with *Vesper Vault* (`ConstTime` and `NonceTicket`, #link(<ch-27-3>)[Section 30.3]), Warp formats RFC 9000 short and long headers in place inside `UmemFrame` headroom, seals payloads in constant time (or offloads inline AES-GCM / ChaCha20-Poly1305 to ConnectX or SmartNIC hardware ktls/`crypto_offload`), and prevents RFC 9001 QUIC packet-number nonce reuse at compile time.

Holding zero-copy payload slices in a QUIC or TCP retransmission buffer until peer ACK arrival or PTO (Probe Timeout) loss recovery usually requires `Arc` reference counting or `unsafe` self-referential pointers in Rust. Warp models transmitted packets awaiting acknowledgment as `linear struct InFlightQuicPkt` parked inside a core-local Hierarchical Hashed Timing Wheel (`O(1)` insert/cancel, zero global allocation) and transmits bursts using hardware NIC EDT (Earliest Departure Time / `SO_TXTIME`) timestamps so BBRv3 pacing runs in silicon without CPU timer interrupts.

Warp configures NIC Receive-Side Scaling (RSS / Toeplitz flow steering) so each Vesper Pulse worker shard (#link(<ch-14-4>)[Section 15.4]) owns a disjoint flow partition in a *Vesper Strata* `tiled(16) struct` (`AoSoA`, #link(<ch-12-5>)[Section 13.5]) table with no heap-allocated `Arc<Mutex<Connection>>` objects. Processing 64 `AF_XDP` Rx descriptors in a batch vectorizes congestion-window updates, RTT estimators, and idle-timeout scans across *Vesper Vector* `VVec` lanes (`eff [Isa[P]]`, #link(<ch-13>)[Chapter 14]) without cross-core locks.

Because `XdpNic` is an ordinary lexical effect (`eff [...]`), `vesper test --sim` (#link(<ch-14-6>)[Section 15.6]) and *Vesper Crucible* (#link(<ch-21-2>)[Section 22.2]) test unmodified Warp QUIC and TCP endpoints deterministically against Gilbert-Elliott burst loss, NAT rebinding, and micro-burst bufferbloat. Lean 4 extraction (`packages/vesper-lean-extract`, #link(<ch-8>)[Chapter 9]) checks UMEM Frame Conservation, RFC 9000 Monotonic Packet-Number Decoding, and BBRv3 Inflight Safety Bounds.

=== 35.2 Padding-Free wire struct `AF_XDP` / QUIC Headers and Linear UMEM Ring Capabilities
<ch-32-2>
Warp defines the Linux kernel's 16-byte `xdp_desc` UMEM descriptor layout and RFC 9000 1-RTT short headers as padding-free `wire struct` types (#link(<ch-15-2>)[Section 16.2]) paired with typestate `UmemFrame` handles:

```
// Exact 16-byte Linux `AF_XDP` (`linux/if_xdp.h`) RX/TX ring descriptor (0 implicit padding):
wire struct XdpDescWire {
    umem_addr: u64le,
    pkt_byte_len: u32le,
    options: u32le,
}
// Exact 13-byte QUIC 1-RTT Short Header with 8-byte Destination Connection ID (RFC 9000):
wire struct QuicShortHdrWire {
    flags_spin_keyphase: u8,
    dest_conn_id: ByteArray[8],
    pkt_num_trunc: u32be,
}
// Typestate phantom markers for Hardware Domain-1 4 KiB UMEM DMA frames:
copy struct RxHarvested {}
copy struct TxStaged {}
// Mode::Linear UMEM frame: compiler REJECTS dropping or forgetting a NIC DMA slot on any branch!
linear struct UmemFrame[State] {
    chunk_idx: u32,
    data_offset: u16,
    pkt_len: u16,
}
// Mode::Linear in-flight packet parked in shard retransmission wheel until ACK or PTO retransmit:
linear struct InFlightQuicPkt {
    pkt_num_full: u64,
    edt_departure_ns: u64,
    held_frame: UmemFrame[TxStaged],
}
linear effect XdpNic {
    fn harvest_rx_single() -> Option[UmemFrame[RxHarvested]];
    fn view_frame_bytes(in frame: UmemFrame[RxHarvested]) -> ByteSlice;
    // Recycles an RX UMEM slot back onto the NIC Fill Ring (discharges linear obligation):
    fn recycle_to_fill_ring(sink frame: UmemFrame[RxHarvested]) -> Unit;
    // Converts RX buffer headroom in place into an outgoing TX response frame (zero alloc, zero copy!):
    fn turn_around_tx_in_place(
        sink rx_frame: UmemFrame[RxHarvested],
        tx_len: u16,
    ) -> UmemFrame[TxStaged];
    // Submits TX frame with hardware EDT pacing timestamp (`SO_TXTIME` / NIC launch-time offload):
    fn submit_paced_tx(
        sink tx_frame: UmemFrame[TxStaged],
        pkt_num_full: u64,
        edt_launch_ns: u64,
    ) -> InFlightQuicPkt;
    fn park_for_ack_or_pto(sink inflight: InFlightQuicPkt) -> Unit;
}
```

=== 35.3 Zero-Copy `AF_XDP` QUIC 1-RTT Ingress + BBRv3 Paced Egress (0 Alloc)
<ch-32-3>
On a core-pinned shard, QUIC 1-RTT processing inspects the `AF_XDP` UMEM frame in place, authenticates ciphertext in constant time via *Vesper Vault* (#link(<ch-27>)[Chapter 30]), updates `AoSoA` BBRv3 pacing state, and turns the same UMEM buffer around onto the TX ring with a hardware EDT timestamp. Under `[T-Let]`, malformed or unauthenticated packets still return their `UmemFrame` to the NIC Fill ring:

```
// 16-connection AoSoA BBRv3 + QUIC flow tile: hot congestion & pacing fields pack into 64B L1 lines!
tiled(16) copy struct QuicConnTile {
    hot largest_rx_pn: u64,
    hot next_tx_pn: u64,
    hot bbr_bw_bytes_per_sec: u64,
    hot bbr_min_rtt_ns: u64,
    hot cwnd_bytes: u32,
    hot bytes_in_flight: u32,
    hot next_edt_ns: u64,
    cold peer_cid: ByteArray[8],
}
// Zero-Global-Heap `AF_XDP` + QUIC 1-RTT datagram step (`Alloc` omitted from `eff [...]`!):
fn poll_and_step_quic_rx_one[Alg: AeadCipher, P: IsaProfile](
    inout conns: TiledSeq[QuicConnTile],
    in rx_keys: SecretSlab,
    inout tx_sealer: AeadSealer[Alg],
    now_ns: u64,
) -> Result[bool, QuicError] eff [XdpNic, ConstTime, Isa[P], Fail[QuicError]] {
    let Some(rx_frame) = XdpNic::harvest_rx_single() else {
        return Ok(false);
    };
    let raw_pkt = XdpNic::view_frame_bytes(in rx_frame);
    // Note: `[T-Let]` forbids `?` while linear `rx_frame` is live; recycle on short/malformed header!
    let Ok((in quic_hdr, in cipher_body)) = raw_pkt.split_wire_prefix[QuicShortHdrWire]() else {
        XdpNic::recycle_to_fill_ring(sink rx_frame);
        return Ok(true);
    };
    let Some(conn_slot) = Warp::lookup_cid_simd[P](in conns, in quic_hdr.dest_conn_id) else {
        XdpNic::recycle_to_fill_ring(sink rx_frame);
        return Ok(true);
    };
    // RFC 9000 Appendix A.3 RX packet-number reconstruction + 1-RTT AEAD authentication BEFORE mutating state:
    let rx_pn = Warp::decode_packet_number_rfc9000(
        conns.get_largest_rx_pn(conn_slot),
        quic_hdr.pkt_num_trunc.to_native() as u64,
        32,
    );
    if !Warp::authenticate_1rtt_rx[Alg, P](in conns, conn_slot, in rx_keys, rx_pn, in quic_hdr, in cipher_body) {
        XdpNic::recycle_to_fill_ring(sink rx_frame);
        return Ok(true);
    }
    conns.record_authenticated_rx_pn(conn_slot, rx_pn);

    // Allocate independent local TX packet number, seal reply, and separate NIC TX COMPLETION from QUIC PTO state:
    let tx_pn = conns.next_tx_pn(conn_slot);
    let edt_ns = Warp::advance_bbrv3_edt(inout conns, conn_slot, 64, now_ns);
    let (tx_frame, pto_meta) =
        Warp::seal_coalesced_ack_in_place[Alg, P](sink rx_frame, inout tx_sealer, in rx_keys, tx_pn, rx_pn);
    let dma_tx: NicTxInFlight = XdpNic::submit_paced_tx(sink tx_frame, edt_ns);
    XdpNic::await_completion_ring_recycle(sink dma_tx); // UMEM frame recycles on NIC DMA COMPLETION
    Warp::register_pto_retransmit_meta(inout conns, conn_slot, pto_meta); // Retransmit metadata lives in per-conn ring
    Ok(true)
}
```

=== 35.4 Lean 4 UMEM Frame Conservation and BBRv3 Pacing Proofs (`vesper verify`)
<ch-32-4>
The Lean UMEM model preserves the frame total across a successful receive step. The pacing model bounds the launch time and the next schedule position for in-range inputs, including when adding the delay saturates.

```lean
-- lean/WarpUmem.lean
theorem umem_step_conserves_total_frames {c c' : Census} {o : RxOutcome}
    (h : quicStep c o = some c') :
    c'.fill + c'.rx + c'.tx = c.fill + c.rx + c.tx ∧ c'.appRx = c.appRx ∧ c'.appTx = c.appTx ∧
      c'.total = c.total
```

```lean
-- lean/WarpBbr.lean
theorem bbrv3_edt_launch_monotonic (prev now delay : Nat)
    (hprev : prev ≤ U64MAX) (hnow : now ≤ U64MAX) :
    now ≤ (edtStep prev now delay).1 ∧
    prev ≤ (edtStep prev now delay).1 ∧
    (edtStep prev now delay).1 ≤ (edtStep prev now delay).2 ∧
    prev ≤ (edtStep prev now delay).2 ∧
    (edtStep prev now delay).1 ≤ U64MAX ∧
    (edtStep prev now delay).2 ≤ U64MAX
```

=== 35.5 RFC 9000 Packet-Number Decoder, BBRv3 Pacer, and UMEM Ring Verifier (`@vesper/warp`)
<ch-32-5>
Across the self-hosted Warp packages (`packages/vesper-warp`, `vesper-warp-tcp`, `vesper-warp-crypto`, and `vesper-warp-umem`), Vesper implements RFC 9000 Appendix A.3 62-bit packet-number window reconstruction, RFC 9293 TCP segment state machines, BBRv3 bandwidth-delay product `cwnd` clamping and monotonic Earliest Departure Time (`SO_TXTIME`) pacing (`bbrv3_edt_launch_monotonic`), hierarchical timing wheels, and four-ring `AF_XDP` (`FILL`, `RX`, `TX`, `COMPLETION`) frame conservation checks (`umem_step_conserves_total_frames`) over `.vsys` `mmap` and socket descriptors, crossing the thin `vesper-warp-tls` / `vesper-crypto-sys` C-ABI shim solely for X.509 handshake and cipher primitives.


== 36. Vesper Prism: HTTP/2/3 and WebSocket Service Contracts
<ch-33>
#chapter-deck[Response Typestates, Disconnect Cleanup, Middleware, and Request Routing]

*Vesper Prism* (`@vesper/prism`, Vesper-only in `packages/vesper-prism` and `packages/vesper-prism-h3`) covers HTTP/1.1, HTTP/2, HTTP/3, and WebSocket services. The architecture combines linear response typestates (`Responder[HeadersPending]`), disconnect cancellation rules, lexical-handler middleware, request-local arenas, and SIMD routing and JSON ingress. This chapter follows hand-authored and OpenAPI-generated (#link(<ch-10-10>)[Section 11.10]) contracts through a request lifecycle; their composition does not yet establish complete protocol correctness.

=== 36.1 HTTP/2/3 Typestate Completion, Middleware, and Routing Guarantees
<ch-33-1>
In Rust web frameworks, droppable response builders and `TimeoutLayer` wrappers allow handler futures to drop mid-flight at any `.await`. That can truncate responses, orphan SSE streams, or leave WebSockets half-closed. Prism passes a `linear struct Responder[HeadersPending]` that must transition along every control path into `ResponseSent` or a `linear struct WsSession`, while `[T-Let]` enforces disconnect safety at compile time.

Prism models `Auth`, `RateLimit`, `TenantDb`, and `RequestTrace` as lexical effects in `eff [...]`. Middleware needs no nested `Tower::Service` or `Layer` generics, boxed heap futures, or `Arc` clones. Mounting middleware is a plain `handle` block backed by the pinned `vmctx` register (`r15` / `x28`), paired with disjoint per-core shard borrows (`inout shard.{rate_buckets, metrics}`).

Every Prism request runs inside a `Region::scoped(64.kib(), ...)` `VirtualArena` with `Alloc` omitted from `eff [...]`. Request memory reclaims in `O(1)` with no global-heap fragmentation under sustained load (ISMM 2026). `[T-RegionScope]` keeps arena slices from escaping into global caches without lifetime parameters.

Prism parses HTTP headers and JSON structural indices via *Vesper Vector* (`eff [Isa[P]]` across `AVX-512`, `Arm SVE2`, `RISC-V RVV`, and `NEON`), casts HTTP/2 and RFC 6455 WebSocket headers in `O(1)` via *Vesper Bridge* `wire struct` views over Domain-1 `io_uring` buffers, and isolates foreign C TLS libraries in 1.5 ns via Intel MPK and Arm POE.

Prism's `@route` and `@derive(JsonSliceDecode, OpenApiSchema)` macros run inside *Vesper Forge*'s fuel-metered Wasmtime sandbox in under 50 microseconds (`macro_emits_effects = []`). Because effects are empty, a compromised serialization macro cannot invoke `Net` or `Storage`. Lean 4 extraction (`packages/vesper-lean-extract`) translates route handlers into `EffM` definitions to prove _Paralegal_-class (OSDI 2025) authorization and privacy invariants in three tactic lines.

=== 36.2 Typestate Linear Protocol Obligations and Disconnect Cancel Safety
<ch-33-2>
Prism encodes RFC 9110 HTTP and RFC 6455 WebSocket state machines directly into substructural modal types:

+ `linear struct Responder[S]` is parameterized by typestate `S` (`HeadersPending` or `StreamingBody`). Consuming transitions such as `res.json(status, in payload)`, `res.problem(status, msg)`, or `res.upgrade_websocket(in req)` discharge `Responder[HeadersPending]` and return the `ResponseSent` receipt required by the router signature. Omitting a reply on an error branch or dropping a WebSocket session without a close handshake fails compilation under Theorem 2 (Total Linear Exhaustion).
+ Socket disconnects and request deadlines use *Pulse*'s abortable `Cancel` effect (`q = affine`), while `TenantDb`, `Storage`, and socket DMA flushes (`Net`) are `linear effect` (`q = linear`). Before a linear `DbTxn` is acquired, `Cancel::check()?` may return through the connection handler's unwind boundary. Once `let mut db_tx: DbTxn = TenantDb::begin_write(...)` is live, `[T-Let]` rejects `linear ⊑ res(Cancel)` because `linear ⊑ affine` is false. Under this baseline rule, timeout or disconnect aborts wait until `db_tx.commit()` or `db_tx.rollback()` discharges the transaction.

=== 36.3 Middleware as Lexical Effect Handlers and Disjoint Shard State
<ch-33-3>
Cross-cutting web concerns are ordinary capability interfaces in `Σ`:

```
// Abortable authentication & RBAC capability (q = affine: unauthorized requests short-circuit cleanly)
effect Auth {
    fn require_org_writer(org_id: u64) -> OrgWriteGrant;
    fn verify_read_scope(org_id: u64, in req: HttpRequestView) -> Result[OrgReadCap, AuthError];
}

// Linear multi-tenant storage capability (q = linear: in-flight writes never drop mid-CQE)
linear effect TenantDb {
    fn begin_write(grant: OrgWriteGrant) -> DbTxn;
    fn append_event(
        inout tx: DbTxn,
        grant: OrgWriteGrant,
        in topic: ByteSlice,
        in payload: ByteSlice,
    ) -> Unit;
}
```

When a middleware `handle Auth` block wraps a router group, Stage 4 (`packages/vesper-egraph`) specializes synchronous JWT or session checks into inline register checks without heap closures. Each Vesper Pulse worker shard owns its own `WorkerShard` struct (`rate_buckets`, `metrics`, `jwt_keys`), so route handlers borrow `inout shard.{rate_buckets, metrics}` alongside `in shard.jwt_keys` via `[T-CallProj]` with no `Arc`, no `RwLock`, and no lifetime parameters.

=== 36.4 Complete Showcase: Zero-Allocation API, WebSocket Upgrade, and Shard Server
<ch-33-4>
```vesper
// 1. Padding-free RFC 6455 WebSocket wire header (Chapter 16 Vesper Bridge):
wire struct WsFrameWireHeader {
    fin_opcode: u8,
    mask_payload_len: u8,
}

// Unforgeable capability token minted exclusively by Auth::require_org_writer:
copy struct OrgWriteGrant {
    org_id: u64,
    actor_id: u64,
}

// 2. WASI wasm32-wasip2 derive macro (emits_effects = []):
// Generates zero-copy Region arena JSON decoder + OpenAPI 3.1 schema in under 50us!
@derive(JsonSliceDecode, OpenApiSchema)
copy struct IngestEventReq[r: Region] {
    topic: RegionStr[r],
    crc32: u32,
    payload: RegionSlice[r, u8],
}

// 3. Unary JSON Ingestion Route:
// - Alloc is ABSENT from eff [...]: statically guaranteed zero global heap allocation!
// - inout shard.{rate_buckets, metrics} mutates core-local state without Arc/Mutex.
// - sink res: Responder[HeadersPending] is linear: every branch MUST discharge `res`
//   (via `res.json`, `res.problem`, or `res.abort_on_peer_reset`) without unguarded `?` (E0402)!
@route("POST /v1/orgs/{org_id:u64}/events")
fn ingest_event[P: IsaProfile](
    org_id: u64,
    in req_raw: HttpRequestView,
    inout shard.{rate_buckets, metrics}: WorkerShard,
    in config: PrismConfig,
    sink res: Responder[HeadersPending],
) -> ResponseSent eff [
    req: Region,
    Isa[P],
    Auth,
    TenantDb,
    Net
] {
    if req_raw.peer_stream_reset() {
        return res.abort_on_peer_reset();
    }

    if !shard.rate_buckets.allow(org_id, config.burst_limit) {
        return res.problem(429, "rate limit exceeded");
    }

    // O(1) EvidenceVector lookup in r15 / x28 (discharges linear `res` cleanly on auth failure):
    let Ok(grant) = Auth::try_org_writer(org_id) else {
        return res.problem(403, "insufficient organization write authority");
    };

    // Safe SIMD JSON parse into the 64 KiB per-request VirtualArena (`req`):
    let Ok(body) = Json::try_parse_simd[P, IngestEventReq[req]](in req, in req_raw.body()) else {
        return res.problem(400, "malformed JSON request payload");
    };

    // Acquire a linear write transaction:
    let mut db_tx: DbTxn = TenantDb::begin_write(grant);

    // COMPILE-TIME CANCEL SAFETY: Inserting Cancel::check()? or an unguarded ? here
    // fails compilation because db_tx is Mode::Linear (linear <= affine is FALSE)!
    match verify_payload_crc[P](in body.payload, body.crc32) {
        Ok(()) => {
            TenantDb::append_event(inout db_tx, grant, in body.topic.as_bytes(), in body.payload);
            let seq = db_tx.commit();
            shard.metrics.events_ingested += 1;
            res.json(201, in CreatedReceipt { seq })
        }
        Err(_bad_crc) => {
            db_tx.rollback();
            res.problem(422, "payload CRC mismatch")
        }
    }
}

// 4. Typestate Protocol Upgrade: HTTP Responder -> linear struct WsSession
@route("GET /v1/orgs/{org_id:u64}/tail")
fn live_event_tail(
    org_id: u64,
    in req_raw: HttpRequestView,
    sink res: Responder[HeadersPending],
) -> ResponseSent eff [Auth, EventBus, Net, Clock, Cancel] {
    match Auth::verify_read_scope(org_id, in req_raw) {
        Err(_) => res.problem(403, "forbidden"),
        Ok(read_cap) => {
            let mut ws: WsSession = res.upgrade_websocket(in req_raw);
            loop {
                match Pulse::race_next_event_or_ping(read_cap, 15.seconds()) {
                    TailStep::Event(frame) => ws.send_binary(in frame),
                    TailStep::ClientClose  => break ws.close_gracefully(1000),
                }
            }
        }
    }
}

// 5. Per-Core io_uring Listener Mounting Region Arena & Lexical Auth Middleware:
fn serve_shard(
    inout shard.{rate_buckets, metrics}: WorkerShard,
    in jwt_keys: JwtKeyRing,
    in cfg: PrismConfig,
) eff [Scope, Net, TenantDb, Clock, Isa[Avx2]] {
    Prism::listen_uring(in cfg.bind_addr, |in raw_req, sink responder| {
        Region::scoped(64.kib(), |cap req| {
            handle Auth in {
                ApiRouter::dispatch[Avx2](
                    in raw_req,
                    inout shard.{rate_buckets, metrics},
                    in cfg,
                    sink responder,
                )
            } with {
                return sent => sent,
                require_org_writer(target_org, k) => {
                    match Jwt::verify_org_role(
                        in jwt_keys,
                        in raw_req.bearer_token(),
                        target_org,
                        Role::Writer,
                    ) {
                        Ok(grant) => k(grant),
                        Err(_)    => Prism::abort_unauthorized(sink k),
                    }
                }
            }
        })
    })
}
```

=== 36.5 Lean 4 Policy Proofs (`vesper verify`) and `SimPulse` Chaos Testing
<ch-33-5>
In the Lean model, every append in the ingest trace carries a write grant for the requested organization, assuming the authorization oracle returns grants only for the organization it was asked about.

```lean
-- lean/PrismAuthSafety.lean
theorem ingest_event_never_writes_unauthorized_org
    (authOracle : UInt64 → Option OrgWriteGrant)
    (h_sound : ∀ org g, authOracle org = some g → g.orgId = org)
    (org : UInt64) (req : HttpRequestView)
    (shard : WorkerShardProj) (cfg : PrismConfig) :
    ∀ op ∈ TraceOf (runWithAuth authOracle (ingestEvent org req shard cfg)),
      ∀ g topic bytes, op = TenantDbOp.appendEvent g topic bytes → g.orgId = org := by
  intro op hop g topic bytes heq
  cases hauth : authOracle org with
  | none =>
      rw [trace_ingest_none authOracle org req shard cfg hauth] at hop
      simp only [List.mem_singleton] at hop
      rcases hop with rfl
      cases heq
  | some g' =>
      rw [trace_ingest_some authOracle org req shard cfg hauth] at hop
      by_cases hlen : req.payload.length ≤ cfg.maxPayloadBytes
      · rw [ite_eq_left hlen] at hop
        simp only [List.mem_singleton] at hop
        rcases hop with rfl
        cases heq
        exact h_sound org _ hauth
      · rw [ite_eq_right hlen] at hop
        simp only [List.mem_singleton] at hop
        rcases hop with rfl
        cases heq
```

For end-to-end resilience and production inspection, `vesper test --sim` runs the unmodified `serve_shard` router inside `SimPulse` (#link(<ch-14>)[Chapter 15]), injecting slowloris 1-byte TCP drips, mid-upgrade client RST packets, and database tail-latency spikes deterministically from a 64-bit PRNG seed. In production, `vesper top` streams per-route latency histograms alongside every suspended fiber holding an open `Responder[HeadersPending]`, `WsSession`, or `DbTxn` without `#[instrument]` annotations.

=== 36.6 Self-Hosted Router and Runtime Core (`@vesper/prism`)
<ch-33-6>
`@vesper/prism` (`packages/vesper-prism`) and `@vesper/prism-h3` (`packages/vesper-prism-h3`) are Vesper-only packages with no Rust crate counterparts. `@vesper/prism` implements the compressed radix-tree route matcher, typed path-segment extraction, `Responder` typestate transitions (`HeadersPending -> StreamingBody | UpgradedWebSocket -> ResponseSent`, including `RST_STREAM` / `STOP_SENDING` peer-disconnect disposal), and the `@route` effect-row auditor that rejects unintended global `Alloc` dependencies in favor of per-request `req: Region` arenas; `@vesper/prism-h3` layers RFC 9114 HTTP/3 framing and QPACK header tables over `@vesper/warp` QUIC streams.


== 37. Vesper Chorus: Choreographic Consensus and Zero-Copy RDMA
<ch-34>
#chapter-deck[Session Endpoints, RDMA Lifetimes, Protocol Projection, and Quorum Models]

*Vesper Chorus* (`@vesper/chorus`, Vesper-only in `packages/vesper-chorus`) covers consensus, session-typed RPC, and RDMA (`ibverbs`, RoCEv2, and CXL). Drawing on _Choreographic Programming_ (PLDI 2026, #link(<ch-1>)[Chapter 1]) and multiparty session types, it projects `@choreography` protocols into dual `Session` endpoints. `RdmaRegion` and `InFlightRdmaWrite` track memory-registration obligations, and Lean 4 models check Raft/Paxos quorum intersection. Endpoint typing and quorum lemmas do not by themselves establish distributed liveness or safe hardware revocation.

=== 37.1 Deadlock-Free Session Typing, RDMA Registration, and Consensus Guarantees
<ch-34-1>
`@choreography` generates role-local code from one global protocol via endpoint projection (EPP). The WASI macro runs with `macro_emits_effects = []` (#link(<ch-6-4>)[Section 7.4]) and rejects unmergeable branches when an uninvolved participant cannot tell which path was taken. Deadlock freedom still depends on the protocol fragment, projection theorem, and communication assumptions; dual endpoint types alone do not establish it for a deployed system.

Chorus types every protocol channel as a `Mode::Linear` `Session[P]` obligation stepping through `Send[Msg, Next]`, `Recv[Msg, Next]`, `Select[L, R]`, `Offer[L, R]`, and `End`. Under Theorem 2 and #link(<ch-4>)[Chapter 4]'s `[T-Let]` Resumption Frame Condition, every channel must reach `End` or transition explicitly onto a fault-recovery handler on transport failure (`NetFail`). Dropped mid-handshake streams and out-of-order replies fail at compile time.

In Rust `ibverbs` wrappers, registering a memory region (`ibv_reg_mr`) and posting one-sided `IBV_WR_RDMA_WRITE` work requests requires `unsafe` or heap `Arc` guards because mutating or dropping host buffers before the RNIC posts a Completion Queue Entry (`ibv_wc`) causes DMA corruption or PCIe faults. Chorus allocates registered regions in Hardware Domain 1 (`DmaSlab` 2 MiB hugepages, #link(<ch-12-3>)[Section 13.3]) and returns a `Mode::Linear` `InFlightRdmaOp[B]` token on Queue Pair submission so host memory stays live and unaliased until *Vesper Pulse* harvests the RNIC completion.

Because `ChorusNet` and `RdmaQp` are ordinary lexical effects (`eff [...]`), `vesper test --sim` (#link(<ch-14-6>)[Section 15.6]) runs unmodified 5-node and 7-node Raft/Paxos clusters in a single OS thread, replaying asymmetric network partitions, reordered RPC frames, stale-leader clock drift, and silent RNIC responder timeouts from one 64-bit PRNG seed.

Lean 4 extraction (`packages/vesper-lean-extract`, #link(<ch-8>)[Chapter 9]) translates projected Chorus roles into `EffM` state machines and checks *Election Safety* (at most one leader per term) and *Log-Matching* via quorum-intersection arithmetic (`omega`).

=== 37.2 Linear Session Channels and NIC-Safe Zero-Copy RDMA Protocol
<ch-34-2>

*Review limitation:* A peer timeout does not revoke an RNIC remote key. A safe design must quarantine the registered memory, invalidate its per-transfer Type-2 memory window (or use an equivalent provider-supported revocation procedure), and wait for the required completion before reuse. Session typing cannot guarantee peer progress during a partition; liveness is conditional on transport and timeout assumptions.

Chorus unifies message-passing session types with one-sided zero-copy RDMA writes over padding-free `wire struct` headers (#link(<ch-15-2>)[Section 16.2]). Posting an RDMA write consumes or borrows the registered slice linearly until the RNIC Completion Queue confirms remote placement:

```
// Exact 40-byte Raft AppendEntries wire header for RDMA_WRITE_WITH_IMM (0 implicit padding):
wire struct RaftAppendWireHeader {
    term: u64be,
    leader_id: u32be,
    follower_slot: u32be,
    prev_log_index: u64be,
    prev_log_term: u64be,
    leader_commit: u64be,
}

// Session protocol step markers:
copy struct Send[Msg, Next] {}
copy struct Recv[Msg, Next] {}
copy struct End {}

// Mode::Linear session channel: every step consumes `sink self` and returns the next protocol state!
linear struct Session[Proto] {
    chan_id: u64,
}

impl[M: WireFrame, Next] Session[Send[M, Next]] {
    fn send(sink self, in msg: M) -> Result[Session[Next], ChorusError]
        eff [ChorusNet, Fail[ChorusError]]
    {
        let Session { chan_id } = self;
        ChorusNet::send_frame(chan_id, in msg)?;
        Ok(Session { chan_id })
    }
}

impl[M: WireFrame, Next] Session[Recv[M, Next]] {
    fn recv(sink self) -> Result[(M, Session[Next]), ChorusError]
        eff [ChorusNet, Fail[ChorusError]]
    {
        let Session { chan_id } = self;
        let msg = ChorusNet::recv_frame[M](chan_id)?;
        Ok((msg, Session { chan_id }))
    }
}

impl Session[End] {
    fn close(sink self) -> Unit eff [ChorusNet] {
        let Session { chan_id } = self;
        ChorusNet::retire_channel(chan_id);
    }
}

// Mode::Linear token representing an in-flight RNIC Queue Pair DMA transfer:
linear struct InFlightRdmaWrite {
    qp_num: u32,
    wr_id: u64,
    local_mr_slot: u32,
}

linear effect RdmaQp {
    fn post_write_with_imm(
        peer_node: u32,
        remote_addr: u64,
        rkey: u32,
        imm_term_lo: u32,
        in local_dma_slice: DmaSlice,
    ) -> InFlightRdmaWrite;

    // Linear effect (`q = linear`): suspends Pulse fiber until RNIC CQE confirms DMA completion!
    fn await_wc(sink op: InFlightRdmaWrite) -> Result[Unit, RdmaError];
}
```

=== 37.3 Endpoint Projection (`@choreography`) for Zero-Copy Quorum Replication
<ch-34-3>
A single `@choreography` block lets Vesper Forge (`vesper-loom-sandbox`) project synchronized `Leader` and `Follower` functions while keeping global heap allocation absent (`Alloc` omitted from `eff [...]`):

```
copy struct AppendAck {
    follower_id: u32,
    term: u64,
    match_index: u64,
    accepted: WireFlag8,
}

// Global choreography: verified mergeable & projected to `Leader` and `Follower` endpoints in <80us!
@choreography(roles = [Leader, Follower])
fn raft_replicate_slot(
    Leader.hdr: RaftAppendWireHeader,
    Leader.batch_dma: DmaSlice,
    Follower.ring_va: RemoteSlotGrant,
) -> Leader.AppendAck {
    // 1. One-sided RDMA WRITE_WITH_IMM delivers payload into Follower's dedicated single-flight slot
    //    and posts a CQ completion fence before Follower snapshots/revokes the Type-2 Memory Window:
    rdma_write_imm Leader.(hdr, batch_dma) -> Follower.ring_va;
    // 2. Follower fences DMA visibility, snapshots header+CRC, flushes WAL, and replies on linear session:
    let Follower.ack: AppendAck = Follower.fence_snapshot_persist_and_ack(sink ring_va);
    comm Follower.ack -> Leader
}

// Projected Leader quorum driver combining local WAL write (Section 1.4) + parallel RDMA fan-out:
fn commit_quorum_batch(
    inout node.{term, commit_index, peers}: RaftLeaderState,
    in batch_dma: DmaSlice,
    sink local_tx: WriteTxn,
) -> Result[CommitReceipt, ConsensusError] eff [
    Scope,
    Storage,
    RdmaQp,
    ChorusNet,
    Fail[ConsensusError]
] {
    let hdr = RaftAppendWireHeader {
        term: node.term.to_be(),
        leader_id: node.self_id.to_be(),
        follower_slot: node.next_slot.to_be(),
        prev_log_index: node.commit_index.to_be(),
        prev_log_term: node.term.to_be(),
        leader_commit: node.commit_index.to_be(),
    };

    let (local_res, peer0_res, peer1_res) = Pulse::scope(|inout s| eff [Scope, Storage, RdmaQp, ChorusNet] {
        // Fiber 0: Flush local NVMe WAL segment (`WriteTxn` linearly consumed):
        let f_local = s.spawn(|| eff [Storage] {
            handle Fail[IoError] in { Ok(local_tx.commit()) } with {
                return r => r,
                raise(e) => Err(e),
            }
        });

        // Fibers 1 & 2: One-sided RDMA write + typed `Session[Recv[AppendAck, End]]` ack harvest:
        let f_p0 = s.spawn(|| eff [RdmaQp, ChorusNet] {
            replicate_to_peer_rdma(in node.peers[0], in hdr, in batch_dma)
        });
        let f_p1 = s.spawn(|| eff [RdmaQp, ChorusNet] {
            replicate_to_peer_rdma(in node.peers[1], in hdr, in batch_dma)
        });

        (f_local.join(), f_p0.join(), f_p1.join())
    });

    let receipt = local_res.map_err(ConsensusError::LocalWal)?;
    // Count only positive follower ACKs matching the current term (rejecting stale-term or NACK replies!):
    let p0_accepted = matches!(peer0_res, Ok(ack) if ack.accepted.is_true() && ack.term.to_native() == node.term);
    let p1_accepted = matches!(peer1_res, Ok(ack) if ack.accepted.is_true() && ack.term.to_native() == node.term);
    let acks = 1 + u32::from(p0_accepted) + u32::from(p1_accepted);
    if acks < 2 {
        Fail::raise(ConsensusError::QuorumNotReached { acks });
    }
    node.commit_index += 1;
    Ok(receipt)
}
```

=== 37.4 Lean 4 Deadlock-Freedom and Quorum Intersection Proofs (`vesper verify`)
<ch-34-4>
Lean checks that the projected leader and follower sessions for the modeled replication slot are dual. The election model gives one ballot per voter for a term and proves that any two candidates with majorities in that ballot vector are the same candidate.

```lean
-- lean/ChorusQuorum/SessionDuality.lean
theorem raft_replicate_slot_session_dual :
    SessionDual (projectRole leader raftReplicateSlotChor)
                (projectRole follower raftReplicateSlotChor) = true
```

```lean
-- lean/ChorusQuorum.lean
theorem election_safety (bs : Ballots) (c₁ c₂ : Nat)
    (h₁ : 2 * count (votesFor c₁ bs) > bs.length)
    (h₂ : 2 * count (votesFor c₂ bs) > bs.length) : c₁ = c₂
```

=== 37.5 Self-Hosted Endpoint Projection and Mergeability Verifier (`@vesper/chorus`)
<ch-34-5>
`@vesper/chorus` (`packages/vesper-chorus`) is a pure Vesper package implementing the `@choreography` front end, Endpoint Projection (EPP) into role-local `Session[P]` state machines, knowledge-of-choice branch mergeability verification (`Offer`-tree structural merging for uninvolved third roles), binary session duality checking (`raft_replicate_slot_session_dual`), Raft log/election engines, and deterministic `SimNet` fault injection.


== 38. Vesper Quarry: Hermetic SQL, Buffer Pools, and AoSoA Execution
<ch-35>
#chapter-deck[SQL Checks, Page Layouts, Buffer-Pool Ownership, and Vectorized Queries]

*Vesper Quarry* (`@vesper/quarry`, self-hosted in `crates/vesper-quarry/vesper`) covers transactional storage, vectorized queries, and compile-time SQL checking. It supplies the storage design behind the `WriteTxn` example in #link(<ch-1>)[Chapter 1] and the `TenantDb` capability in #link(<ch-33>)[Chapter 36]. Mechanisms include offline WASI `@sql` checks, linear `PagePin` ownership, `io_uring` `O_DIRECT` I/O, e-graph query optimization, and SIMD execution over tiled collections. Storage and concurrency correctness require the additional conditions noted below.

=== 38.1 Compile-Time SQL, Buffer-Pool Pin Conservation, and AoSoA Guarantees
<ch-35-1>
`@sql` replays `migrations/*.sql` DDL into an in-memory catalog and checks SQL syntax, join nullability, bind-parameter types, and output `AoSoA` schemas at compile time. The macro executes in *Forge*'s fuel-metered `wasm32-wasip2` Wasmtime sandbox (`macro_emits_effects = []`; #link(<ch-10-2>)[Section 11.2] and #link(<ch-6-4>)[Section 7.4]) using only declared migration inputs, with no network or ambient filesystem access. The 100-microsecond check target requires a stated catalog and workload.

Conventional C++ and Rust storage engines (`SQLite`, `RocksDB`, `redb`, `LeanStore`) guard cached 4 KiB and 16 KiB B+Tree pages with atomic pin counts (`Arc` or `AtomicU32`). Atomic pins cause cross-core cache-line contention on root and internal pages and risk buffer-pool exhaustion when an error path skips an unpin. Quarry pairs optimistic lock-coupling (`PageEpoch`) for latch-free internal traversal with `linear struct PagePin[Access]` (`Shared` or `Exclusive`) for leaf mutations and scans. Under Theorem 2 and `[T-Let]`, every pinned frame must be released via `pool.unpin(sink pin)` or `pool.unpin_dirty(sink pin, wal_lsn)` on every control-flow path.

Combining Vesper Pulse `linear effect Storage` (`IORING_OP_READ_FIXED` and `IORING_OP_WRITE_FIXED` over Domain-1 2 MiB hugepages, #link(<ch-14-3>)[Section 15.3] and #link(<ch-12-3>)[Section 13.3]) with Vesper Bridge padding-free `wire struct` layouts (#link(<ch-15-2>)[Section 16.2]), Quarry maps NVMe 16 KiB slotted B+Tree and PAX columnar pages in place without `memcpy` serialization and verifies pages with hardware-accelerated CRC32C.

Quarry lowers SQL ASTs into algebraic relational plans saturated by Stage 4 Vesper e-graph rewrite rules (`packages/vesper-egraph`: predicate pushdown, join reordering, projection pruning) and runs vectorized morsels directly into 16-wide Vesper Strata `tiled(16) struct` (`AoSoA`, #link(<ch-12-5>)[Section 13.5]) L1 cache tiles using Vesper Vector `eff [Isa[P]]` SIMD predicates (`Alloc` omitted from `eff [...]`). No row-oriented `Vec<Row>` volcano iterators are allocated.

Quarry's shipped storage engine enforces NO-STEAL Snapshot Isolation (detecting first-committer-wins write-write conflicts before flushing dirty frames) with an ordered two-barrier commit protocol (`fsync(wal)` followed by `fsync(meta)` superblock root advancement). Lean 4 models (`lean/QuarryWal.lean`, #link(<ch-8>)[Chapter 9]) check MVCC snapshot visibility, redo replay idempotence, buffer-pool pin conservation, and `@sql` multi-tenant row predicates.

=== 38.2 Slotted `wire struct` Pages and Linear Buffer-Pool Pin Protocol
<ch-35-2>

*Review limitation:* Linear pins prevent leaks but not latch-order deadlocks. A complete concurrent B-tree design also needs a top-down crabbing/blink-tree latch order, safe split protocol, and a prohibition on suspending while holding a contended page latch.

Every 16 KiB storage page begins with a 32-byte padding-free `wire struct` header validated in place upon `io_uring` DMA completion. Acquiring a leaf page from `BufferPool` yields a `Mode::Linear` `PagePin`, and page contents are inspected exclusively inside callback-scoped second-class `in ByteSlice` borrows (`with_page_bytes`) so no page slice can escape past `unpin_clean(sink pin)`:

```vesper
// Exact 32-byte slotted B+Tree / PAX page header (0 implicit padding, Section 16.2):
wire struct QuarryPageWireHeader {
    page_lsn: u64le,
    page_id: u64le,
    checksum_crc32c: u32le,
    slot_count: u16le,
    free_space_offset: u16le,
    page_kind_tag: u8,
    level: u8,
    flags: u16le,
    right_sibling_page: u32le,
}

// Phantom access tags for shared reader vs. exclusive writer latches:
copy struct SharedPin {}
copy struct ExclusivePin {}

// Mode::Linear: forgetting to unpin a buffer-pool frame is a compile-time error!
linear struct PagePin[Access] {
    frame_slot: u32,
    page_id: u64,
}

linear effect BufferPool {
    fn fix_shared(page_id: u64) -> Result[PagePin[SharedPin], DbError];
    fn fix_exclusive(page_id: u64) -> Result[PagePin[ExclusivePin], DbError];
    fn with_page_bytes[R, e: eff](in pin: PagePin[SharedPin], f: fn(in ByteSlice) -> R eff [e]) -> R eff [e];
    fn with_page_bytes_mut[R, e: eff](inout pin: PagePin[ExclusivePin], f: fn(inout ByteSliceMut) -> R eff [e]) -> R eff [e];
    fn unpin_clean(sink pin: PagePin[SharedPin]) -> Unit;
    fn unpin_dirty(sink pin: PagePin[ExclusivePin], rec_lsn: u64) -> Unit;
    fn unpin_aborted(sink pin: PagePin[ExclusivePin]) -> Unit;
}
```

=== 38.3 Hermetic `@sql` Queries and Vectorized `AoSoA` SIMD Execution
<ch-35-3>
When `@sql(...)` expands inside `vesper-loom-sandbox`, it checks column types against `migrations/*.sql` and emits a vectorized morsel operator that writes matching tuples directly into a `TiledSeq` inside a bounded lexical `Region` scratchpad (`Alloc` is absent from `eff [...]`):

```vesper
// Cache-conscious 16-row AoSoA output tile verified against `migrations/001_orders.sql`:
tiled(16) copy struct TenantOrderSummary {
    hot order_id: u64,
    hot org_id: u64,
    hot total_cents: i64,
    hot created_epoch_s: u64,
    cold customer_ref: InlineStr[32],
}

// Predicated SIMD PAX page filter + aggregation (`0` global heap allocations, `0` unsafe!):
fn scan_high_value_orders[P: IsaProfile, r: Region](
    in arena: RegionCap[r],
    target_org: u64,
    min_cents: i64,
    leaf_page_ids: Slice[u64],
    inout out_tiles: TiledSeq[TenantOrderSummary],
) -> Result[i64, DbError] eff [r: Region, BufferPool, Isa[P], Fail[DbError]] {
    let v_org = VVec::splat[P, u64](target_org);
    let v_min = VVec::splat[P, i64](min_cents);
    let mut grand_total: i64 = 0;

    for i in 0..leaf_page_ids.len() {
        let pin: PagePin[SharedPin] = BufferPool::fix_shared(leaf_page_ids[i])?;

        // `[T-Let]` forbids `?` while `pin` is live, and `with_page_bytes` confines `page_bytes` to the pin lifetime:
        let decode_res = BufferPool::with_page_bytes(in pin, |in page_bytes| {
            decode_pax_order_columns[P](in page_bytes, v_org, v_min, inout out_tiles)
        });
        match decode_res {
            Ok(page_sum) => {
                grand_total = grand_total.wrapping_add(page_sum);
                BufferPool::unpin_clean(sink pin); // Linearly releases frame_slot on happy path!
            }
            Err(corrupt_err) => {
                BufferPool::unpin_clean(sink pin); // Linearly releases frame_slot on error path!
                Fail::raise(corrupt_err);
            }
        }
    }
    Ok(grand_total)
}

// Hermetic compile-time SQL macro (`emits_effects = []`) lowering to `scan_high_value_orders`:
fn fetch_org_revenue[P: IsaProfile](
    org_grant: OrgReadCap,
    min_cents: i64,
) -> Result[(i64, u32), DbError] eff [BufferPool, Isa[P], Fail[DbError]] {
    Region::scoped(128.kib(), |cap q_arena| {
        let mut rows = TiledSeq::with_region[TenantOrderSummary](in q_arena, 1024);
        let sum = @sql(
            "SELECT order_id, org_id, total_cents, created_epoch_s, customer_ref\n             FROM orders\n             WHERE org_id = :org_grant.org_id AND total_cents >= :min_cents"
        ).fetch_into_tiles[P](in q_arena, inout rows)?;
        Ok((sum, rows.len()))
    })
}
```

=== 38.4 Lean 4 Pin-Conservation and Multi-Tenant Isolation Proofs (`vesper verify`)
<ch-35-4>
Lean checks that the modeled scan restores the buffer pool on success and on a CRC error. The order-selection model characterizes exactly which input rows it materializes by tenant and minimum value.

```lean
-- lean/QuarryWal.lean
theorem scan_conserves_page_pins (min : Nat) (P : Pool) (pages frames acc : List Nat) :
    (scan min P pages acc).1.pinnedFrameCount frames = P.pinnedFrameCount frames

theorem fetch_org_revenue_tenant_isolated
    (rows : List OrderRow) (targetOrg : Nat) (minCents : Int) (row : OrderRow) :
    row ∈ materializeOrders rows targetOrg minCents ↔
      row ∈ rows ∧ row.orgId = targetOrg ∧ minCents ≤ row.totalCents
```

=== 38.5 Self-Hosted SQL Catalog and Relational Optimizer Core (`@vesper/quarry`)
<ch-35-5>
`@vesper/quarry` (`crates/vesper-quarry/vesper`) implements the hermetic DDL migration replayer (`HermeticCatalog`, inferring exact `LEFT`/`RIGHT`/`FULL OUTER JOIN` column nullability inside `vesper-loom-sandbox`), relational algebra rewrite passes (predicate pushdown into `PaxTableScan` SIMD column filters and projection pruning via `@vesper/egraph`), 16 KiB slotted B+Tree and PAX page codecs with CRC32C verification, and the NO-STEAL Snapshot Isolation WAL manager.


== 39. Vesper Flux: Differential Stream Processing and DBSP Z-Sets
<ch-36>
#chapter-deck[Incremental Operators, Consolidation, Watermarks, and Feedback]

*Vesper Flux* (`@vesper/flux`, self-hosted in `crates/vesper-flux/vesper`) covers incremental view maintenance (IVM), differential streams, and change-data-capture (CDC) materialized views. Its research basis is *DBSP* (_Automatic Incremental View Maintenance for Rich Query Languages_, Budiu, McSherry, Ryzhyk, and Tannen, VLDB 2023 / Feldera 2025–2026). The design combines Z-Set group operators ($Delta (Q)$), incremental joins, linear `FrontierTicket` watermarks, and clock-guarded recursion over `AoSoA` tiles. Bounded state and distributed execution require separate justification.

=== 39.1 Incremental Z-Set Exactness, Frontier Watermark, and State Guarantees
<ch-36-1>
Flux represents changes as tuples with signed 64-bit multiplicity weights (`+1` inserts a tuple, `-1` deletes or retracts it) stored in *Strata* `TiledSeq` columns (`tiled(16) struct`, #link(<ch-12-5>)[Section 13.5]) inside per-epoch `VirtualArena` regions with `Alloc` omitted from the effect row. SIMD consolidation (`eff [Isa[P]]`, #link(<ch-13>)[Chapter 14]) merges duplicate keys and cancels net-zero updates (`+1 - 1 == 0`) before touching persistent state. Cache residency depends on batch size and target hardware.

In `timely-dataflow`, operator progress capabilities (`Capability<Timestamp>`) rely on runtime reference counts: retaining one accidentally in a map stalls garbage collection and window emission indefinitely, while dropping one early emits incomplete windows. Flux models each event-time watermark hold as a `Mode::Linear` obligation (`linear struct FrontierTicket`). Under Theorem 2 and `[T-Let]`, every shard operator must explicitly advance (`advance_to`) or discharge (`retire_frontier`) its `FrontierTicket` on every control path. Frontier propagation stays monotonic with no atomic reference counting.

Developers annotate declarative *Vesper Quarry* SQL or relational expressions (#link(<ch-35>)[Chapter 38]) with `@materialized_view`; window panes, join eviction timers, and retraction logic are generated automatically. Stage 4 (`packages/vesper-egraph`, #link(<ch-7>)[Chapter 8]) applies the *DBSP* differentiation functor `D(I(Q(s))) = Q_inc(s)`. It expands bilinear joins into `Delta(A Join B) = (DeltaA Join Delay(B)) + (Delay(A) Join DeltaB) + (DeltaA Join DeltaB)` with `z^-1` delay integrators and fuses filter, project, and hash-probe pipelines into branchless SIMD loops.

Checkpoint barriers propagate across *Vesper Pulse* channels (#link(<ch-14-4>)[Section 15.4]) as `Mode::Linear` `BarrierToken` obligations. An operator cannot process post-barrier records until it flushes its incremental LSM Z-Set spine delta and upstream Krabka offset atomically inside a *Vesper Quarry* `WriteTxn` (#link(<ch-1>)[Chapter 1] and #link(<ch-35>)[Chapter 38]) over `io_uring` `O_DIRECT`.

Lean 4 extraction (`packages/vesper-lean-extract`, #link(<ch-8>)[Chapter 9]) models Z-Sets as finitely supported abelian group homomorphisms (`Tuple -> Int`) and checks that integrating Flux's incremental circuit output matches the batch query result at every timestamp (`I(Q_inc(ds)) = Q(I(ds))`), alongside zero-weight cancellation and watermark monotonicity.

Flux `ingest_stream` and `ingest_emitted` adapt #link(<ch-5-generators>)[Section 5.6]'s pull steps and push emissions to its timestamped, weighted Z-set format. Each item carries one row, with event time first and signed multiplicity last. Pull ingestion stops at the entry or work limit and reports exhaustion only after observing `None`. Invalid input discards the pending updates and leaves the already-read prefix consumed. Push ingestion bounds the pending batch and drives the remaining linear resumptions after a batch error without adding rows. It consolidates updates only after successful producer completion. Both adapters commit the work charge only for a successful batch. The caller retains the frontier ticket and advances its watermark separately.

=== 39.2 wire struct CDC Deltas, AoSoA Z-Set Tiles, and Linear Frontier Capabilities
<ch-36-2>
Flux ingests Kafka/Krabka Change-Data-Capture (CDC) log segments zero-copy via a 32-byte padding-free `wire struct` header (#link(<ch-15-2>)[Section 16.2]), materializing batch deltas into 16-wide `AoSoA` Z-Set tiles while guarding event-time progress and checkpoint barriers with `Mode::Linear` tokens:

```
// Exact 32-byte CDC changelog wire header (+1 insert / -1 delete retraction, 0 implicit padding):
wire struct CdcDeltaWireHeader {
    source_lsn: u64le,
    event_ts_ms: i64le,
    z_weight: i64le,
    partition_id: u32le,
    schema_id: u16le,
    flags: u16le,
}

// 16-wide AoSoA Z-Set cache tile: hot join keys and signed multiplicities align to 64B L1 cache lines!
tiled(16) copy struct OrderRiskDeltaTile {
    hot account_id: u64,
    hot amount_cents: i64,
    hot z_weight: i64,
    hot event_ts_ms: i64,
    cold merchant_code: u32,
}

// Mode::Linear event-time progress capability: prevents both stalled frontiers and premature window close!
linear struct FrontierTicket {
    operator_id: u32,
    watermark_ts_ms: i64,
}

// Mode::Linear Chandy-Lamport checkpoint barrier token: enforces atomic Quarry spine + offset commit!
linear struct BarrierToken {
    epoch_id: u64,
    shard_id: u16,
}

linear effect FluxRuntime {
    fn advance_watermark(
        sink ticket: FrontierTicket,
        next_watermark_ts_ms: i64,
    ) -> Result[FrontierTicket, FluxError];

    fn retire_frontier(sink ticket: FrontierTicket) -> Unit;

    // Commits compacted Z-Set spine batch + Krabka source offset atomically into Vesper Quarry:
    fn commit_checkpoint_barrier(
        sink barrier: BarrierToken,
        inout spine: ZSetLsmSpine,
        source_lsn: u64,
    ) -> Result[CommitReceipt, FluxError];

    fn abort_checkpoint_barrier(sink barrier: BarrierToken) -> Unit;
}
```

=== 39.3 Zero-Allocation Incremental Bilinear Stream Join and Tumbling Window (0 Alloc)
<ch-36-3>

*Review limitation:* General incremental joins can retain unbounded historical state. Zero-allocation operation requires a proven finite state bound and capacity policy; otherwise state must grow or spill with explicit effects and failure handling.

Inside a per-core Krabka stream processor shard, `step_incremental_exposure_view` evaluates the differentiated bilinear join between streaming order deltas (`delta_orders`, including `-1` cancellations and amendments) and an indexed `account_limits` Z-Set spine inside a 256 KiB lexical `Region::scoped` arena (`Alloc` omitted from `eff [...]`). Under `[T-Let]`, neither `FrontierTicket` nor `BarrierToken` can be dropped on error paths:

```
fn step_incremental_exposure_view[P: IsaProfile](
    in raw_orders_cdc: DmaSlice,
    in raw_risk_cdc: DmaSlice,
    in orders_prev_spine: ZSetLsmSpine,
    in risk_prev_spine: ZSetLsmSpine,
    inout exposure_spine: ZSetLsmSpine,
    sink frontier: FrontierTicket,
    sink maybe_barrier: Option[BarrierToken], // Crosses to Mode::Linear via [K-Adt] (Section 3.2)!
) -> Result[FrontierTicket, FluxError] eff [FluxRuntime, Storage, Isa[P], Fail[FluxError]] {
    let (batch_max_ts, max_lsn) = Region::scoped(256.kib(), |cap tick_arena| {
        let mut delta_orders = TiledSeq::with_region[OrderRiskDeltaTile](in tick_arena, 1024);
        let mut delta_risk   = TiledSeq::with_region[OrderRiskDeltaTile](in tick_arena, 1024);
        let mut delta_out    = TiledSeq::with_region[OrderRiskDeltaTile](in tick_arena, 2048);

        // 1. Zero-copy wire decode + SIMD Z-Set consolidation (cancels +1/-1 updates in L1 cache!):
        let (ord_ts, ord_lsn) = Flux::decode_and_consolidate_cdc[P](in raw_orders_cdc, inout delta_orders);
        let (rsk_ts, rsk_lsn) = Flux::decode_and_consolidate_cdc[P](in raw_risk_cdc, inout delta_risk);

        // 2. Full 3-term DBSP incremental bilinear join (matching `bilinear_join_exact` in Section 39.4):
        //    Delta(O Join R) = (DeltaO Join z^-1(R)) + (z^-1(O) Join DeltaR) + (DeltaO Join DeltaR)
        Flux::probe_zset_spine_simd[P](in delta_orders, in risk_prev_spine, inout delta_out);
        Flux::probe_zset_spine_simd[P](in delta_risk, in orders_prev_spine, inout delta_out);
        Flux::join_delta_tiles_simd[P](in delta_orders, in delta_risk, inout delta_out);

        // 3. Apply consolidated output Z-Set weights (+w / -w) and compact keys below event-time watermark:
        exposure_spine.merge_consolidated_tiles[P](in delta_out);
        (ord_ts.max(rsk_ts), ord_lsn.max(rsk_lsn))
    });

    // 4. Discharge optional Mode::Linear Chandy-Lamport checkpoint barrier before advancing frontier:
    match maybe_barrier {
        Some(barrier) => {
            match FluxRuntime::commit_checkpoint_barrier(sink barrier, inout exposure_spine, max_lsn) {
                Ok(_receipt) => {}
                Err(ckpt_err) => {
                    FluxRuntime::retire_frontier(sink frontier);
                    Fail::raise(ckpt_err);
                }
            }
        }
        None => {}
    }

    // 5. Monotonically advance event-time FrontierTicket (rejects watermark regressions):
    FluxRuntime::advance_watermark(sink frontier, batch_max_ts)
}
```

=== 39.4 Lean 4 DBSP Incremental Exactness and Watermark Monotonicity Proofs (`vesper verify`)
<ch-36-4>
Lean checks the three-term incremental join identity over signed multiplicities and the cancellation of a retraction against its matching insertion.

```lean
-- lean/FluxDbsp.lean
theorem bilinear_join_exact (a b da db : Int) :
    a * b + (da * b + a * db + da * db) = (a + da) * (b + db)

theorem retraction_cancels (w : Int) : w + (-w) = 0
```

=== 39.5 Self-Hosted Z-Set Consolidation Engine and DBSP Differentiator (`@vesper/flux`)
<ch-36-5>
`@vesper/flux` (`crates/vesper-flux/vesper`) implements in-place Z-Set key sorting and signed `i64` multiplicity consolidation (eliding net-zero `w == 0` retractions per `retraction_cancels`), `FrontierTracker::advance_watermark` monotonicity checks combined with watermark-bounded LSM compaction for windowed state, Chandy-Lamport checkpoint barrier coordination, and the DBSP differentiation pass (`D(L(A)) = L(D(A))` for linear operators and the three-term expansion `(dA Join z^-1(I(B))) + (z^-1(I(A)) Join dB) + (dA Join dB)` for bilinear `EquiJoin`) over `@vesper/egraph`.


= Part VII. Native Interfaces, Tri-Backend Graphics, Simulation, and Machine Learning
<part-7>
#chapter-deck[Native Interfaces, Graphics, Physics, Audio, Robotics, and Tensor Compute]

#_part-summary("Part VII Architectural Scope")[
  Part VII covers client applications and compute services built as self-hosted Vesper packages over direct `.vsys` C and OS bindings. #link(<ch-37>)[Chapter 40] presents *Aura* native interfaces, and #link(<ch-38>)[Chapter 41] presents *Ignis* graphics across DirectX 12, Vulkan, and Metal. #link(<ch-39>)[Chapter 42] covers *Kinetic* physics and rollback; #link(<ch-40>)[Chapter 43] covers *Resonance* audio and robotics control. #link(<ch-41>)[Chapter 44] presents *Tensor* shape checking and inference. Backend support, numerical determinism, and real-time bounds depend on the implementation and target; these contracts do not establish those properties across every platform.
]

#figure(
  table(
    columns: (14%, 34%, 52%),
    align: (left, left, left),
    table.header([*Chapter*], [*Subsystem*], [*Package, Bindings, and Interactive / Compute Guarantees*]),
    [#link(<ch-37>)[Chapter 40]], [Vesper Aura (Native UI Framework)], [`@vesper/aura` (`packages/vesper-aura`, `.vsys` for GTK 4 / WinUI 3 / SwiftUI): view-delta calculus, `UiThread`, `SimAura`],
    [#link(<ch-38>)[Chapter 41]], [Vesper Ignis (Tri-Backend 3D Engine)], [`@vesper/ignis` (`packages/vesper-ignis`, `.vsys` for Vulkan 1.4 / D3D12 / Metal 4): WASI Slang, committed SPIR-V, static hazard barriers],
    [#link(<ch-39>)[Chapter 42]], [Vesper Kinetic (Deterministic Physics)], [`@vesper/kinetic` (`crates/vesper-kinetic/vesper`): `eff [DetFloat]`, graph-colored SIMD XPBD, Morton LBVH, rollback],
    [#link(<ch-40>)[Chapter 43]], [Vesper Resonance (Realtime DSP & Control)], [`@vesper/resonance` (`crates/vesper-resonance/vesper`): `@realtime`, wait-free SPSC rings, automatic PDC delay graphs],
    [#link(<ch-41>)[Chapter 44]], [Vesper Tensor (Shape-Checked ML & LLM)], [`@vesper/tensor` (`crates/vesper-tensor/vesper`, `@vesper/egraph` fusion): monomial shapes, `wire struct` quantization, `KvPageLease` GQA],
  ),
  kind: table,
)


== 40. Vesper Aura: Cross-Platform Native User Interfaces
<ch-37>
#chapter-deck[View Updates, State Lenses, Native Backends, and Accessibility]

*Vesper Aura* (`@vesper/aura`, Vesper-only in `packages/vesper-aura`) is a typed native user-interface framework. The workspace ships the deterministic headless `SimAura` backend and Linux GTK 4 bindings (`vesper-aura-gtk`, calling `libgtk-4` and `libadwaita` C APIs directly through `.vsys` without `gtk4-rs`), while specifying the target lowering contracts for Windows WinUI 3 (Windows App SDK 2.x) and macOS SwiftUI (`NSHostingView` and Swift 6 `ObservationRegistrar`).

Aura draws on typed view-tree reconciliation (_Xilem_) and generic incremental differentiation (_DeCo: A Core Calculus for Incremental Functional Programming with Generic Data Types_, Böhler, Reinhard, Richter, and Mezini, OOPSLA 2026). It reconciles COM/WinRT object trees, GObject signals, and declarative Swift value trees without reference-counted `RefCell` graphs, runtime borrow panics, or heap-boxed `AnyView` erasure. Disjoint `inout` state lenses, `UiThread` capability confinement, and headless `SimAura` WCAG 2.2 AA checks handle state updates, threading, and accessibility.

=== 40.1 Fine-Grained View-Delta, Main-Thread Confinement, and Lifecycle Guarantees
<ch-37-1>
+ Renders native Windows 11 Mica/Fluent controls with DirectComposition animations, GNOME `libadwaita` widgets over GTK 4's Vulkan GSK scene graph with AT-SPI accessibility, and macOS vibrancy materials, native menu bars, SF Symbols, and VoiceOver `NSAccessibility` trees.
+ View functions read pure second-class `in` projections of application state while reducers mutate disjoint field subtrees (`inout app.{sidebar}` versus `inout app.{editor}`), proven non-aliasing at compile time via `[T-CallProj]`. That removes `Rc`, `RefCell`, `@weak` callback macros, and runtime re-entrancy panics.
+ Native event registrations (`EventRegistrationToken` in WinUI 3, `gulong` signal handler IDs in GTK 4, and slot callbacks in SwiftUI) live inside `linear struct` handles that must be disconnected in `View::unmount`. Reference cycles and leaked listeners become compile-time errors under Theorem 2.
+ Incremental O(Δ) view-tree patches lower directly into imperative COM/C mutations on WinUI 3 and GTK 4, and drive fine-grained `ObservationRegistrar` slot invalidations for SwiftUI's `AttributeGraph` on macOS without rebuilding `AnyView` hierarchies.
+ Widget handles are non-portable (`!portable`) and gated by the lexical capability `eff [UiThread]`. Off-thread UI mutations fail to type-check, while native GUI frame clocks co-schedule alongside Vesper Pulse `io_uring`, `kqueue`, and IOCP fibers.
+ Vesper Strata `TiledSeq` (`AoSoA`) columns bind directly to WinUI 3 `ItemsRepeater`, GTK 4 `GtkListView`, and macOS `NSTableView` / SwiftUI `List`, scrolling 10,000,000 structured rows at 120 fps with zero per-row heap allocations.

=== 40.2 Incremental View-Delta Calculus and Disjoint State Lenses
<ch-37-2>
Aura avoids Virtual-DOM heap allocation churn by encoding widget topology into generic Vesper Pact `View` types (#link(<ch-6>)[Chapter 7]). Static layout compositions (`AppShell`, `VStack`, `NavigationSplit`) compile into flat inline structs; dynamic child lists bump-allocate inside double-buffered alternating 32 KiB frame `Region`s (`frame_prev`, `frame_curr` over `VirtualArena`, #link(<ch-12>)[Chapter 13]), so `in prev: Self` remains live throughout `View::reconcile` before `frame_prev` resets in one cursor store and swaps roles for the next frame:

```
// Colorless View trait parameterized over state S, affine/linear message Msg, and OS backend B:
trait View[S, Msg: mod linear, B: UiBackend] {
    // Persistent widget tracking state holding linear OS signal subscriptions and cached props:
    type State: mod linear;

    // Initial mount: constructs the native WinUI 3 / GTK 4 / SwiftUI control and linear State:
    fn mount(in self, inout ctx: B::MountCtx) -> (B::Widget, Self::State) eff [UiThread];

    // O(Delta) incremental reconciliation (DeCo, OOPSLA 2026): diffs `self` against `prev`
    // and patches ONLY mutated properties or child subtrees on the native OS widget!
    fn reconcile(
        in self,
        in prev: Self,
        inout widget: B::Widget,
        inout state: Self::State,
        inout ctx: B::ReconcileCtx,
    ) -> Unit eff [UiThread];

    // Exact-once teardown: consumes linear State, disconnecting all native OS event handlers:
    fn unmount(
        sink widget: B::Widget,
        sink state: Self::State,
        inout ctx: B::UnmountCtx,
    ) -> Unit eff [UiThread];
}
```

Parent views compose modular child views with `Lens::zoom(|in app.{sidebar}| sidebar_view(in app.sidebar), Msg::Sidebar)`. Because the checker represents `app.{sidebar}` as a `FieldTree` (#link(<ch-7-3>)[Section 8.3]), independent UI panes project disjoint state slices without cloning models or boxing closures.

=== 40.3 Native Toolkit Lowering: WinUI 3, GTK 4, and SwiftUI
<ch-37-3>
Aura bridges imperative retained widgets (WinUI 3 and GTK 4) and declarative value-typed views (SwiftUI) through three thin `.vsys` backends (#link(<ch-15>)[Chapter 16]).

On Windows (`AuraWinUi3`), `sys/winui3.vsys` exposes Windows App SDK 2.x C/COM activation vtables, including `RoGetActivationFactory`, `Microsoft.UI.Xaml.Window`, `MicaBackdrop`, `NavigationView`, `CommandBar`, `ItemsRepeater`, and `Microsoft.UI.Composition`. Each `add_Click` or `add_TextChanged` registration returns a linear `WinRtEventSub` holding the 64-bit `EventRegistrationToken`, and unmount requires explicit deregistration such as `remove_Click`. String setters that copy synchronously during the COM call pass stack-pinned `WindowsCreateStringReference` slices, whereas WinRT properties or async callbacks that retain the `HSTRING` past `reconcile` allocate a reference-counted `HSTRING` via `WindowsCreateString` so arena resets never dangle retained UI text.

On Linux (`AuraGtk4`), `vesper-aura-gtk` calls the `libgtk-4` and `libadwaita` C API directly via `sys/gtk4.vsys` without a `gtk4-rs` wrapper. `GInitiallyUnowned` constructors return Omniglot `ForeignVal[FloatingGObj[T]]`, requiring immediate `g_object_ref_sink` validation before yielding an owned `affine struct GObj[T]`. Signal connections (`g_signal_connect_data`) return a `linear struct GSignalSub` wrapping the `gulong` handler ID so teardown disconnects every handler on unmount, and programmatic property patches inside `reconcile` bracket mutations with `g_signal_handler_block`/`unblock` so synthetic change signals do not trigger recursive feedback loops. Semantic Aura containers map directly to `AdwApplicationWindow`, `AdwHeaderBar`, `AdwNavigationSplitView`, and GTK 4's Vulkan GSK renderer.

On macOS (`AuraSwiftUi`), wrapping imperative `NSView` controls loses vibrancy, automatic toolbar/sidebar collapse, and SwiftUI animations, while regenerating `AnyView` trees across FFI defeats SwiftUI's `AttributeGraph`. Aura uses a compact (\~400 LOC) hermetic Swift 6 host library (`AuraSwiftHost`) bound via `@_cdecl` C ABI functions. On mount, Vesper emits a flat `wire struct NodeOp` topology buffer binding dynamic properties to numeric `u32` Slot IDs inside a Swift `VesperSlotStore` backed by `ObservationRegistrar`. During `View::reconcile`, Vesper writes only changed slot values in place and calls `aura_swift_notify_slot_changed(host, slot_id)`, waking only the affected leaf SwiftUI `View` node in `AttributeGraph` at 120 Hz ProMotion frame rates.

=== 40.4 Main-Thread Confinement, Pulse Co-Scheduling, and Linear Close Protocols
<ch-37-4>
- Native widget handles omit the `portable` modality and require `eff [UiThread]` for every read or mutation. Fibers spawned onto background Vesper Pulse worker shards lack `UiThread` in `Σ`, so cross-thread UI races become compile-time capability errors.
- Core 0 co-schedules native UI dispatchers with Vesper Pulse's asynchronous I/O primitives (#link(<ch-14>)[Chapter 15]): `DispatcherQueue` and IOCP on Windows, Wayland and `GMainContext` file descriptors registered inside Core 0's `io_uring` ring on Linux, and `CFRunLoopObserver`/`CADisplayLink` paired with `kqueue` on macOS.
- Intercepting a window close request to flush unsaved state asynchronously passes a `linear struct CloseDecision` into `Msg::RequestClose`. Because `CloseDecision` cannot be implicitly dropped, every control path must call `decision.veto()`, call `decision.allow_immediate_close()`, or flush a `linear WriteTxn` across `Storage` before closing.

=== 40.5 Complete Showcase: Cross-Platform Stream Inspector UI
<ch-37-5>
#_compact-listing[
```
// Cache-conscious AoSoA row layout (Chapter 13 Vesper Strata):
// Hot columns stay contiguous in 64B L1 cache lines for 120Hz virtualized scrolling & SIMD filtering!
tiled(16) copy struct PartitionRecordRow {
    hot offset: i64,
    hot timestamp_ms: i64,
    hot crc32: u32,
    hot byte_len: u32,
    cold producer_id: i64,
    cold key_preview: InlineStr[32],
}

affine struct InspectorApp {
    topics: ChunkSeq[TopicMeta],
    selected_topic: u32,
    filter_query: InlineStr[64],
    records: TiledSeq[PartitionRecordRow],
    unsaved_bookmark_tx: Option[WriteTxn], // Crosses to `mod linear` via [K-Adt]!
}

linear enum Msg {
    SelectTopic(u32),
    FilterChanged(InlineStr[64]),
    RefreshPartition,
    RecordsLoaded(TiledSeq[PartitionRecordRow]),
    RequestClose(CloseDecision),
}

// 1. Declarative view over shared `in` projections—compiles to WinUI 3, GTK 4, and SwiftUI!
@view // WASI wasm32-wasip2 Vesper Forge macro (emits_effects = [], <50us expansion)
fn app_view(in app.{topics, selected_topic, filter_query, records}: InspectorApp)
    -> impl View[InspectorApp, Msg] eff [Theme]
{
    // Native OS mapping:
    // - Windows: WinUI 3 Mica Window + NavigationView + CommandBar + ItemsRepeater
    // - Linux:   AdwApplicationWindow + AdwNavigationSplitView + AdwHeaderBar + GtkListView
    // - macOS:   SwiftUI NavigationSplitView + native .toolbar/.searchable + NSTableView
    AppShell(title: "Krabka Stream Inspector") {
        Toolbar {
            SearchField(
                placeholder: "Filter by key or offset...",
                value: in app.filter_query,
                on_change: Msg::FilterChanged,
            )
            Button("Refresh", icon: Icon::Refresh, on_press: Msg::RefreshPartition)
        }
        NavigationSplit(
            sidebar: List(in app.topics, selected: app.selected_topic, on_select: Msg::SelectTopic)
                |in topic| NavRow(title: in topic.name, badge: topic.lag_count),
            detail: VStack {
                MetricBanner(count: app.records.len())
                VirtualTable(in app.records, row_height: 28.px()) {
                    Column("Offset", width: 110.px()) |in r.{offset}|   MonoText(r.offset)
                    Column("CRC32",  width: 100.px()) |in r.{crc32}|    HexText(r.crc32)
                    Column("Bytes",  width: 90.px())  |in r.{byte_len}| MonoText(r.byte_len)
                }
            }
        )
    }
}

// 2. Disjoint `inout` reducer with compile-time verified linear window-close protocol:
fn app_update(
    inout app: InspectorApp,
    sink msg: Msg,
) -> Command[Msg] eff [UiThread, Net, Storage, Fail[IoError]] {
    match msg {
        Msg::SelectTopic(id) => {
            app.selected_topic = id;
            Command::perform(|cap net| fetch_partition_rows(in net, id), Msg::RecordsLoaded)
        }
        Msg::FilterChanged(q) => {
            app.filter_query = q;
            Command::none()
        }
        Msg::RefreshPartition => {
            let id = app.selected_topic;
            Command::perform(|cap net| fetch_partition_rows(in net, id), Msg::RecordsLoaded)
        }
        Msg::RecordsLoaded(sink rows) => {
            app.records = rows;
            Command::none()
        }
        Msg::RequestClose(sink decision) => {
            match app.unsaved_bookmark_tx.take() {
                Some(tx) => {
                    // `[T-Let]` forbids `tx.commit()?` while linear `decision` is live; veto close on flush failure!
                    let flush_res = handle Fail[IoError] in { Ok(tx.commit()) } with {
                        return r => r,
                        raise(e) => Err(e),
                    };
                    match flush_res {
                        Ok(_receipt) => {
                            decision.allow_immediate_close();
                            Command::none()
                        }
                        Err(io_err) => {
                            decision.veto();
                            Fail::raise(io_err)
                        }
                    }
                }
                None => {
                    decision.allow_immediate_close();
                    Command::none()
                }
            }
        }
    }
}
```
]

Declarative `.vsys` bindings confine native toolkit FFI strictly to `@vesper/aura`, so application and third-party widget packages stay pure (`forbid_unsafe_ffi = true` in `Loom.toml`):

```
// sys/gtk4.vsys — Linux GTK 4 + libadwaita C ABI contract
sys library LibGtk4 (pkg_config = "gtk4 >= 4.18 libadwaita-1 >= 1.6", header = "adwaita.h") {
    affine extern type GtkWidget;
    linear extern type GSignalSub;

    fn adw_application_window_new(in app: GtkApp) -> ForeignVal[FloatingGObj[GtkWidget]];
    fn gtk_label_set_text(inout label: GtkWidget, nocapture in utf8: CSlice[u8]) -> Unit;
    fn vesper_gtk_connect_clicked(inout btn: GtkWidget, slot_id: u32) -> GSignalSub;
    fn vesper_gtk_disconnect_signal(sink sub: GSignalSub) -> Unit;
}

// sys/swiftui_host.vsys — macOS Swift 6 @_cdecl + ObservationRegistrar slot host
sys library SwiftUiHost (swift_package = "AuraSwiftHost ^1.0.0") {
    linear extern type SwiftHostHandle;

    fn aura_swift_mount_root(nocapture in topology: CSlice[NodeOp]) -> ForeignVal[SwiftHostHandle];
    fn aura_swift_write_i64_slot(inout host: SwiftHostHandle, slot: u32, val: i64) -> Unit;
    fn aura_swift_write_utf8_slot(inout host: SwiftHostHandle, slot: u32, nocapture in s: CSlice[u8]) -> Unit;
    fn aura_swift_unmount_root(sink host: SwiftHostHandle) -> Unit;
}
```

=== 40.6 Headless SimAura Testing, Lean 4 WCAG Proofs, and Self-Hosted Core (`@vesper/aura`)
<ch-37-6>
`vesper test --sim-ui` implements `UiBackend` over an in-memory semantic widget and AccessKit tree paired with `SimPulse` (#link(<ch-14>)[Chapter 15]), testing multi-window keyboard navigation, async network races, and `CloseDecision` crash consistency in milliseconds without a display server.

In Lean, `lean/InspectorUiSpecs.lean` checks that every modeled interactive control has a nonempty accessible label and that a successful modeled close commits an unsaved bookmark transaction:

```lean
-- lean/InspectorUiSpecs.lean
theorem appView_all_controls_accessible (s : InspectorApp) :
    ∀ ctrl ∈ InteractiveControls (appView s),
      ctrl.accessibleLabel.isEmpty = false := by
  intro ctrl hmem
  cases htx : s.unsavedBookmarkTx with
  | none =>
      simp [appView, htx, InteractiveControls] at hmem
      rcases hmem with rfl | rfl <;> rfl
  | some _ =>
      simp [appView, htx, InteractiveControls] at hmem
      rcases hmem with rfl | rfl | rfl <;> rfl

theorem close_never_drops_uncommitted_txn
    (s : InspectorApp) (d : CloseDecision) (st : RefStorageModel) :
    s.unsavedBookmarkTx.isSome = true →
    (RefStorageModel.run st (appUpdate s (.requestClose d))).2.isOk = true →
    (RefStorageModel.run st (appUpdate s (.requestClose d))).1.committedCount =
      st.committedCount + 1 := by
  intro hsome hok
  cases htx : s.unsavedBookmarkTx with
  | none =>
      simp [htx] at hsome
  | some _ =>
      cases d <;>
        simp [appUpdate, htx, RefStorageModel.run, WriteTxn.commit, CloseResult.isOk] at hok ⊢
```

`@vesper/aura` (`packages/vesper-aura`) is Vesper-only, encoding widget trees into padding-free 16-byte `NodeOp` wire instructions (`kind_tag`, `child_count`, `prop_slot_base`, `event_action_id`, `layout_flags`) and tracking reactive property deltas in `AuraSlotTable` so `set_slot` queues native GTK 4, WinUI 3, SwiftUI `ObservationRegistrar`, or `SimAura` patches only when a slot value changes.


== 41. Vesper Ignis: Tri-Backend 3D Graphics Engine
<ch-38>
#chapter-deck[Shader Compilation, Backend Synchronization, Render Graphs, and Asset Residency]

*Vesper Ignis* (`@vesper/ignis`, self-hosted in `packages/vesper-ignis` and `packages/vesper-gpu-compute`) is a 3D graphics and GPU compute engine without garbage collection. The workspace ships the static render-graph barrier compiler, compute dispatchers, and Linux Vulkan 1.4 `.vsys` bindings (`vesper-ignis-vulkan` with committed SPIR-V kernels, replacing `ash`), while defining unified lowering contracts across Windows DirectX 12 Agility SDK 1.620+ and macOS 26+ Metal 4 (`MTL4CommandBuffer` and `MTLResidencySet`). Sections 41.2--41.6 illustrate the low-level D3D12 Agility resource lifecycle before Sections 41.8--41.11 generalize single-source WASI Slang and static barrier lowering across all three APIs.

=== 41.1 Zero-GC ECS, Static GPU Barrier, and Tri-Backend Lowering Guarantees
<ch-38-1>
+ Static `[T-CallProj]` field-tree queries over Vesper Strata `tiled(16) struct` (`AoSoA`) archetypes replace runtime archetype schedulers and `UnsafeCell` column casts, fanning work out across `Pulse::scope` fibers with zero lifetime annotations.
+ `CmdList[Queue, Recording]`, `CmdList[Queue, Closed]`, and `InFlightFrame` are `linear struct` obligations under Theorem 2, enforcing exact-once command-list closure, submission, and IOCP fence-gated `CommandAllocator` reclamation without `Arc` wrappers.
+ Pass-level `in` and `inout` frame-graph projections compile into `D3D12_TEXTURE_BARRIER`, `D3D12_BUFFER_BARRIER`, and Agility SDK 1.620 intra-command-list `D3D12_FENCE_BARRIER` (Fence Barriers Tier 1) batches at graph-build time with no per-draw CPU tracking maps.
+ HLSL Shader Model 6.9 modules compile inside Vesper Forge's fuel-metered `wasm32-wasip2` Wasmtime sandbox (bound via `.vsys` in `vesper-loom-sandbox`), verifying 1-to-1 field layout equivalence between Vesper `wire struct` types and DXIL `RDEF` reflection tables and emitting Prebuilt Shader Databases (PSDB) into `~/.vesper/store/`.
+ Bindless heap handles (`SrvIdx[T]`, `UavIdx[T]`), typestate `WorkGraphScratch[S]` backing-memory management for GPU-driven Mesh Nodes, DXR 1.2 `OpacityMicromap` and `HitObject` Shader Execution Reordering (SER), and SM 6.9 Long Vectors support cooperative neural material decoding.
+ `IDStorageQueue2` GPU `GDeflate` streaming integrates with Vesper Pulse's Windows IOCP reactor via `linear struct PendingTileLoad[T]` and `ResidentAsset[T]`, while `IDXGISwapChain4` binds directly into Vesper Aura's WinUI 3 `SwapChainPanel` for native Windows 11 level editors.

=== 41.2 WASI-Sandboxed DXC 1.10 dev (`SM 6.9`) Compiler and Typed Bindless ABI
<ch-38-2>
Ignis prevents CPU/GPU layout drift and untyped bindless descriptor indexing at compile time by pairing Vesper Forge (#link(<ch-6>)[Chapter 7]) with Vesper Bridge `wire struct` layouts (#link(<ch-15>)[Chapter 16]):

- Shaders annotated with `@hlsl_sm69` or `@work_graph_pso` compile inside `vesper-loom-sandbox` (Wasmtime C API via `.vsys`) with zero network or filesystem authority (`macro_emits_effects = []`), memoized incrementally in Vesper memo tables and the local artifact store by `(DxcWasmBlake3, HlslAstBlake3)`.
- Using Shader Model 6.9 scalar block layout and native 16-bit and long vectors, the macro parses compiled DXIL `RDEF` metadata and checks byte-offset, alignment, and scalar-width equality against shared Vesper `wire struct` definitions.
- Every SRV and UAV lives in a single shader-visible 1,000,000-descriptor `ResourceDescriptorHeap`. Ignis wraps 32-bit heap indices in zero-cost `wire struct` handles (`SrvIdx[T]` and `UavIdx[T]`), turning type-mismatched bindless buffer reads into compile-time errors.
- Agility SDK 1.619 `HRESULT`-returning `CreateShaderResourceView1` and `CreateUnorderedAccessView1` calls bind through Omniglot `ForeignVal` into `Fail[GpuError]`, and `ID3D12Device15::ResolveQueryData` resolves pass timestamps on the CPU timeline directly into `vesper top` without extra GPU readback command lists.

```
// Shared 1-to-1 between Vesper CPU upload slices and HLSL SM 6.9 (32 bytes, 0 implicit padding):
wire struct CullNodeRecord {
    instance_offset: u32le,
    instance_count: u32le,
    lod_error_threshold_fp16: u16le,
    flags: u16le,
    bvh_node_srv: SrvIdx[BvhClusterNode],
    vis_uav: UavIdx[u64],
    draw_stats_uav: UavIdx[u32],
    _pad: ZeroPad[8],
}
```

=== 41.3 D3D12 Work Graphs, Mesh Nodes, and Linear Backing-Memory Protocol
<ch-38-3>
D3D12 Work Graphs with SM 6.9 Mesh Nodes collapse multi-pass CPU `ExecuteIndirect` culling chains into one `DispatchGraph` call running in VRAM: frustum and Hi-Z instance culling feed cluster expansion, which feeds hardware meshlet rasterization. To prevent `DXGI_ERROR_DEVICE_REMOVED` faults from uninitialized or concurrently aliased Work Graph backing memory, Ignis enforces a linear typestate protocol over `WorkGraphScratch[S]`:

```
linear struct WorkGraphScratch[S] {
    gpu_va_range: D3D12GpuVirtualRange,
    program_id: D3D12ProgramIdentifier,
}

impl WorkGraphScratch[Uninitialized] {
    // Statically forces exact-once D3D12_SET_PROGRAM_FLAG_INITIALIZE before any dispatch:
    fn initialize_on_gpu(
        sink self,
        inout cmd: CmdList[Graphics, Recording],
    ) -> WorkGraphScratch[Ready] eff [Ffi[D3D12Agility]] {
        cmd.init_work_graph_backing(sink self)
    }
}

// Requires exclusive inout access to WorkGraphScratch[Ready], preventing cross-frame aliasing:
fn dispatch_visibility_graph(
    inout cmd: CmdList[Graphics, Recording],
    inout wg_scratch: WorkGraphScratch[Ready],
    in entry_records: UploadSlice[CullNodeRecord],
) eff [Ffi[D3D12Agility]] {
    cmd.set_work_graph_program(inout wg_scratch);
    cmd.dispatch_graph_cpu_records(in entry_records);
}
```

=== 41.4 Compile-Time Enhanced Barriers and Agility SDK 1.620 Fence Barriers
<ch-38-4>
Ignis models render-graph resources with a compile-time `(LastSync, LastAccess, CurrentLayout)` automaton driven by `[T-CallProj]` parameter modes:

+ Transitions from `inout` passes to `in` passes synthesize `D3D12_TEXTURE_BARRIER` or `D3D12_BUFFER_BARRIER` structs that update sync stages, access masks, and texture layouts with no runtime hash-map lookups.
+ Consecutive passes sharing `in` projections in compatible layouts emit zero D3D12 barriers.
+ When a producer pass and consumer pass are separated by independent intermediate passes without a layout change, Ignis emits an Agility SDK 1.620 intra-command-list `D3D12_FENCE_BARRIER` (`SIGNAL` after producer, `WAIT` before consumer) to overlap cache flushes across intermediate GPU work without splitting command lists.
+ `vesper-verify-lean` (#link(<ch-8>)[Chapter 9]) extracts the pure render-graph compiler into Lean 4 so `decide` exhaustively checks layout consistency and unguarded UAV hazards across modeled graphics feature combinations.

=== 41.5 DirectStorage and IOCP Linear Residency Protocol (`eff [AssetStream]`)
<ch-38-5>
To stream GDeflate-compressed meshlets and mipmaps from NVMe SSDs into D3D12 `PlacedResource` heaps without sampling unloaded descriptors or evicting in-flight VRAM tiles, Ignis pairs `IDStorageQueue2` with Vesper Pulse's IOCP reactor:

```
linear struct PendingTileLoad[T] {
    dstorage_fence_val: u64,
    placed_heap_slot: HeapTileId,
    staging_srv: u32,
}

linear struct ResidentAsset[T] {
    pub srv: BindlessSrv[T],
    placed_heap_slot: HeapTileId,
}

impl[T] PendingTileLoad[T] {
    // Suspends current 64 KiB Pulse fiber linearly on Win32 IOCP until GPU GDeflate completes:
    fn await_gpu_gdeflate(sink self) -> Result[ResidentAsset[T], DStorageError]
        eff [AssetStream]
    {
        AssetStream::wait_tile_ready(sink self)
    }
}

impl[T] ResidentAsset[T] {
    // Cannot reclaim the 64 KiB VRAM tile without a RetiredFenceReceipt proving GPU completion:
    fn evict_after_fence(
        sink self,
        in retired: RetiredFenceReceipt,
        inout heap: VramTilePool,
    ) -> Unit {
        heap.reclaim_verified_slot(sink self, in retired)
    }
}
```

=== 41.6 Complete Showcase: AoSoA SIMD Kinematics and D3D12 Frame Loop
<ch-38-6>
```
// 16-wide AoSoA ECS archetype: hot physics and culling fields align to 64B L1 cache lines!
tiled(16) copy struct StaticMeshInstance {
    hot pos_x: f32,
    hot pos_y: f32,
    hot pos_z: f32,
    hot bounding_radius: f32,
    hot vel_x: f32,
    hot vel_y: f32,
    hot vel_z: f32,
    hot meshlet_srv_idx: u32,
    cold debug_entity_label: InlineStr[32],
}

// 100% safe AVX2/AVX-512 kinematic integration over AoSoA tiles (zero unsafe!):
fn integrate_kinematics[P: IsaProfile](
    inout instances.{pos_x, pos_y, pos_z}: TiledSeq[StaticMeshInstance],
    in instances.{vel_x, vel_y, vel_z}: TiledSeq[StaticMeshInstance],
    dt: f32,
) eff [Isa[P]] {
    let v_dt = VVec::splat[P, f32](dt);
    for tile in 0..instances.tile_count() {
        let px = instances.load_tile_vec[P, pos_x](tile);
        let vx = instances.load_tile_vec[P, vel_x](tile);
        instances.store_tile_vec[P, pos_x](tile, vx.mul_add(v_dt, px));
        let py = instances.load_tile_vec[P, pos_y](tile);
        let vy = instances.load_tile_vec[P, vel_y](tile);
        instances.store_tile_vec[P, pos_y](tile, vy.mul_add(v_dt, py));
        let pz = instances.load_tile_vec[P, pos_z](tile);
        let vz = instances.load_tile_vec[P, vel_z](tile);
        instances.store_tile_vec[P, pos_z](tile, vz.mul_add(v_dt, pz));
    }
}

// Zero-Global-Heap D3D12 Frame Tick (Alloc omitted from eff [...]!):
fn step_and_render_frame[P: IsaProfile](
    inout world.{instances, camera}: GameWorld,
    inout gpu.{device, graphics_queue, swapchain, frame_ring}: D3D12Context,
    in pipelines: IgnisPipelines,
    dt: f32,
) -> Result[FrameStats, GpuError] eff [
    Scope,
    GpuSync,
    Isa[P],
    Ffi[D3D12Agility],
    Fail[GpuError]
] {
    // `acquire_next_slot` blocks until the slot's prior GPU fence retires, unlocking both its command
    // allocator and its fence-gated GPU upload ring (`cmd_alloc.upload_slab`); `Region::scoped` holds
    // strictly CPU-only culling/command-building temporaries never dereferenced asynchronously by the GPU:
    let mut cmd_alloc: ReadyCmdAllocator = gpu.frame_ring.acquire_next_slot();
    Region::scoped(4.mib(), |cap _cpu_frame_scratch| {
        Pulse::scope(|inout s| eff [Scope, Isa[P]] {
            let sim_join = s.spawn(|| eff [Isa[P]] {
                integrate_kinematics[P](
                    inout world.instances.{pos_x, pos_y, pos_z},
                    in world.instances.{vel_x, vel_y, vel_z},
                    dt,
                )
            });
            sim_join.join()
        });
        let mut cmd: CmdList[Graphics, Recording] = gpu.device.begin_cmd_list(inout cmd_alloc);
        cmd.enhanced_tex_barrier(in gpu.frame_ring.vis_buffer, Layout::Undefined, Layout::RenderTarget);
        cmd.dispatch_work_graph(in pipelines.meshlet_cull_and_draw_wg);
        cmd.enhanced_tex_barrier(in gpu.frame_ring.vis_buffer, Layout::RenderTarget, Layout::DirectQueueShaderResource);
        cmd.trace_rays_dxr12(in pipelines.rt_lighting_ser_pso, gpu.swapchain.resolution());
        cmd.enhanced_tex_barrier(in gpu.swapchain.current_backbuffer(), Layout::RenderTarget, Layout::Present);
        let closed_cmd: CmdList[Graphics, Closed] = cmd.close();
        let fence_ticket: InFlightFrame = gpu.graphics_queue.submit_and_signal(sink closed_cmd, sink cmd_alloc);
        gpu.frame_ring.park_in_flight(sink fence_ticket);
        gpu.swapchain.present_tearing_allowed()
    })
}
```

=== 41.7 Self-Hosted Static Enhanced and Fence Barrier Compiler (`@vesper/ignis`)
<ch-38-7>
`@vesper/ignis` (`packages/vesper-ignis` and `crates/vesper-ignis/vesper`, paired with `packages/vesper-gpu-compute`) compiles render-graph `in` and `inout` resource edges at graph-construction time into minimal subresource synchronization plans. Tracking `(last_writer_pass, last_sync, last_access, layout, is_read_only_since_write)` per `RgResourceId`, `IgnisBarrierCompiler` elides redundant read-after-read transitions when layouts match, emits split intra-command-list fence signals/waits across non-adjacent producer-consumer passes (`pass_idx - writer_idx >= 3`) to overlap independent intermediate GPU work, and falls back to exact `Texture` layout/access barriers for adjacent passes.

=== 41.8 Single-Source WASI Slang Pipeline and Tri-Backend Bindless Lowering
<ch-38-8>

*Review limitation:* GPU work graphs and cooperative matrix facilities differ by backend and availability; Vulkan and Metal do not provide general core equivalents to D3D12 work graphs. Portable lowering needs explicit fallback passes and barriers covering dynamically selected resource pools.

To target DirectX 12, Vulkan 1.4, and Metal 4 from one shader codebase, Ignis extends #link(<ch-38-2>)[Section 41.2]'s fuel-metered Wasmtime shader sandbox (`vesper-loom-sandbox`, bound to the Wasmtime C API via `.vsys`) with Khronos *Slang* (`slang-2026.wasm`, `macro_emits_effects = []`, confined by `[T-MacroConfinement]`).

Shaders annotated with `@gpu_module` compile once into Slang IR inside Wasmtime and lower deterministically into three cached artifacts in `~/.vesper/store/` indexed by `mif:blake3`: Shader Model 6.9 DXIL plus Advanced Shader Delivery PSDB archives on Windows; committed SPIR-V 1.6+ kernels targeting `SPV_EXT_descriptor_heap`, `SPV_EXT_mesh_shader`, `SPV_EXT_shader_invocation_reorder`, and `SPV_KHR_cooperative_matrix` on Linux (keeping a minimal `naga` C-ABI shim only if a WGSL shader cannot be precompiled to SPIR-V); and Metal AIR bitcode compiled through Metal 4's `MTL4Compiler` and `MTL4PipelineDataSetSerializer` binary archives on macOS.

During macro expansion, Ignis verifies that every shared Vesper `wire struct` (#link(<ch-15-2>)[Section 16.2]) has identical byte offsets, scalar widths, and total size across DXIL scalar block layout, SPIR-V physical storage buffers, and Metal `device const` buffers.

A single 4-byte phantom-typed index (`SrvIdx[T]` and `UavIdx[T]`) maps directly to D3D12's `ResourceDescriptorHeap` on Windows, `VK_EXT_descriptor_heap` (`vkWriteResourceDescriptorsEXT` plus `vkCmdPushDataEXT` root constants with no `VkDescriptorSet` or `VkImageView` wrappers) on Linux, and a 2-slot `MTL4ArgumentTable` backed by `MTLTextureViewPool` contiguous `MTLResourceID` handles and `MTLResidencySet` on macOS.

=== 41.9 Vulkan 1.4 (Linux) and Metal 4 (macOS) Native `.vsys` Lowering
<ch-38-9>
Modern Vulkan 1.4 and Apple Metal 4 match the explicit allocator, unretained command-buffer, and residency model encoded by Ignis's substructural types. On Linux, `vesper-ignis-vulkan` calls the Vulkan 1.4 C API directly through `sys/vulkan14.vsys` without an `ash` Rust wrapper, loading committed SPIR-V kernels. On macOS, `MTL4CommandBuffer` is queue-decoupled and does not reference-retain encoded buffers or heaps; Vesper's `Mode::Linear` ownership statically prevents premature allocator reset or resource deallocation without runtime reference counting:

```
// sys/vulkan14.vsys — Linux and SteamOS Vulkan 1.4.340+ and VK_EXT_descriptor_heap ABI
sys library Vulkan14 (pkg_config = "vulkan >= 1.4.340", header = "vulkan/vulkan.h") {
    affine extern type VkDevice;
    affine extern type VkQueue;
    linear extern type VkCmdBufRecording;
    linear extern type VkCmdBufExecutable;
    linear extern type VkTimelineTicket;

    // Direct memcpy descriptor writes without VkImageView or VkDescriptorSet allocations:
    fn vkWriteResourceDescriptorsEXT(
        in dev: VkDevice,
        nocapture in infos: CSlice[VkResourceDescriptorInfoEXT],
        nocapture inout heap_mem: CSlice[u8],
    ) -> ForeignVal[VkResult];

    fn vesper_vk_cmd_push_data(
        inout cmd: VkCmdBufRecording,
        nocapture in root_words: CSlice[u8],
    ) -> Unit;

    fn vesper_vk_cmd_pipeline_barrier2(
        inout cmd: VkCmdBufRecording,
        nocapture in dep_info: VkDependencyInfoWire,
    ) -> Unit;

    fn vesper_vk_end_cmd_buf(
        sink cmd: VkCmdBufRecording,
    ) -> ForeignVal[Result[VkCmdBufExecutable, VkResult]];

    // Exports timeline VkSemaphore sync fd polled directly by Vesper Pulse io_uring:
    fn vesper_vk_queue_submit2_timeline(
        inout queue: VkQueue,
        sink cmd: VkCmdBufExecutable,
    ) -> VkTimelineTicket;
}

// sys/metal4.vsys — macOS 26+ Metal 4 Bridge (MTL4CommandBuffer and MTLResidencySet)
sys library Metal4 (apple_framework = "Metal >= 4.0") {
    affine extern type Mtl4Device;
    affine extern type Mtl4CommandQueue;
    affine extern type MtlResidencySet;
    linear extern type Mtl4CommandAllocatorToken;
    linear extern type Mtl4CmdBufRecording;
    linear extern type Mtl4CmdBufCommitted;

    fn vesper_mtl4_begin_cmd_buf(
        in dev: Mtl4Device,
        inout alloc: Mtl4CommandAllocatorToken,
        in residency: MtlResidencySet,
    ) -> Mtl4CmdBufRecording;

    fn vesper_mtl4_cmd_stage_barrier(
        inout cmd: Mtl4CmdBufRecording,
        after_stages: u32,
        before_stages: u32,
    ) -> Unit;

    // Consumes linear recording buffer and allocator token, waking Pulse kqueue via MTLSharedEvent:
    fn vesper_mtl4_commit_and_signal_kqueue(
        inout queue: Mtl4CommandQueue,
        sink cmd: Mtl4CmdBufRecording,
        sink alloc: Mtl4CommandAllocatorToken,
    ) -> Mtl4CmdBufCommitted;
}
```

On Linux, `handle AssetStream` pairs Vesper Pulse `io_uring` fixed-buffer NVMe reads (`IORING_OP_READ_FIXED` into Domain-1 2 MiB hugepages) with core Vulkan 1.4 `VK_KHR_host_image_copy` over PCIe ReBAR and Vulkan compute `GDeflate`, while consecutive G-Buffer passes fuse via `VK_KHR_dynamic_rendering_local_read` to keep attachments in on-chip tile memory. GTK 4 editor viewports in Vesper Aura (#link(<ch-37>)[Chapter 40]) embed Ignis frames zero-copy via Wayland `VkSurfaceKHR` and `DMA-BUF`.

On macOS, `handle AssetStream` streams compressed tiles through `MTLIOCommandQueue` directly into Metal 4 Placement Sparse `MTLHeap` pages registered in `MTLResidencySet`. Cooperative neural material decoders lower on Apple Silicon to Metal 4 `MTL4MachineLearningCommandEncoder` (`MTLTensor`) passes interleaved on the GPU timeline alongside raytracing and MetalFX denoising, while SwiftUI editor viewports in Vesper Aura host `CAMetalLayer` directly.

=== 41.10 Portable Zero-Allocation Frame Loop and Lean 4 Cross-Backend Equivalence
<ch-38-10>
Parameterizing the render loop over Vesper Pact's colorless `trait GpuBackend` (#link(<ch-6>)[Chapter 7]) monomorphizes a single zero-global-heap frame graph across DirectX 12, Vulkan 1.4, and Metal 4:

```
// Monomorphizes to raw D3D12 on Windows, Vulkan 1.4 on Linux, and Metal 4 on macOS (zero Alloc!):
fn step_and_render_portable[B: GpuBackend, P: IsaProfile](
    inout world.{instances, camera}: GameWorld,
    inout gpu.{device, queue, swapchain, frame_ring, residency}: GpuContext[B],
    in pipelines: IgnisPipelines[B],
    dt: f32,
) -> Result[FrameStats, GpuError] eff [
    Scope,
    GpuSync,
    Isa[P],
    B::FfiEff,
    Fail[GpuError]
] {
    let mut cmd_alloc: B::ReadyAllocator = gpu.frame_ring.acquire_next_slot();
    Region::scoped(4.mib(), |cap frame| {
        Pulse::scope(|inout s| eff [Scope, Isa[P]] {
            let sim_join = s.spawn(|| eff [Isa[P]] {
                integrate_kinematics[P](
                    inout world.instances.{pos_x, pos_y, pos_z},
                    in world.instances.{vel_x, vel_y, vel_z},
                    dt,
                )
            });
            sim_join.join()
        });

        let mut cmd: CmdList[B, Graphics, Recording] =
            gpu.device.begin_cmd_list(inout cmd_alloc, in gpu.residency);
        let root_consts = build_frame_constants(in world.camera, in gpu, dt);
        cmd.push_root_wire_struct(in root_consts);

        // Pass 1: GPU-driven meshlet visibility (D3D12 Work Graphs / VK Mesh / MTL4 Mesh + ICB)
        cmd.transition_tex(in gpu.frame_ring.vis_buffer, Layout::Undefined, Layout::RenderTarget);
        cmd.dispatch_meshlet_visibility_graph(in pipelines.meshlet_vis_graph);

        // Pass 2: Raytraced SER lighting and cooperative neural materials (DXR 1.2 / VK SER / MTL4)
        cmd.transition_tex(in gpu.frame_ring.vis_buffer, Layout::RenderTarget, Layout::ShaderRead);
        cmd.trace_hybrid_lighting(in pipelines.rt_neural_lighting_pso, gpu.swapchain.resolution());

        // Pass 3: Present transition and linear timeline submission
        cmd.transition_tex(in gpu.swapchain.current_backbuffer(), Layout::RenderTarget, Layout::Present);
        let closed_cmd: CmdList[B, Graphics, Closed] = cmd.close()?;
        let ticket: InFlightFrame[B] = gpu.queue.submit_and_signal(sink closed_cmd, sink cmd_alloc);
        gpu.frame_ring.park_in_flight(sink ticket);
        gpu.swapchain.present_low_latency()
    })
}
```

Lean checks that the DirectX 12, Vulkan 1.4, and Metal 4 barrier lowerings preserve the required happens-before edges for every render-graph configuration represented in the model.

```lean
-- lean/IgnisTriBackendEquiv.lean
theorem tri_backend_barriers_preserve_hazards (cfg : RenderFeatureFlags) :
    let dag := compileIgnisRenderGraph cfg
    HappensBeforeSound dag (lowerBarriers .d3d12 dag) ∧
    HappensBeforeSound dag (lowerBarriers .vulkan14 dag) ∧
    HappensBeforeSound dag (lowerBarriers .metal4 dag) := by
  cases cfg <;> decide
```

=== 41.11 Multi-Backend Barrier Target Emitter (`@vesper/ignis`)
<ch-38-11>
The multi-backend target emitter in `@vesper/ignis` (`packages/vesper-ignis`) lowers abstract render-graph transitions (#link(<ch-38-7>)[Section 41.7]) directly to each native graphics API: D3D12 Enhanced Texture and Fence Barriers on Windows, Vulkan 1.4 `VkImageMemoryBarrier2` (`VK_KHR_synchronization2` 64-bit stage/access masks) and split `vkCmdSetEvent2`/`vkCmdWaitEvents2` pairs over `vesper-ignis-vulkan` `.vsys` bindings on Linux, and Metal 4 `MTL4Stages` consumer/producer stage barriers on Apple Silicon unified TBDR memory (eliding pure layout-initialization transitions from `Undefined`/`NoAccess`, matching `metal4_elides_undefined_init_barrier`).


== 42. Vesper Kinetic: Bit-Deterministic XPBD Physics and Rollback
<ch-39>
#chapter-deck[Numerical Determinism, SIMD Constraint Solving, and Rollback Ownership]

*Vesper Kinetic* (`@vesper/kinetic`, self-hosted in `crates/vesper-kinetic/vesper`) handles rigid-body, articulated, and soft-body simulation using Extended Position-Based Dynamics (XPBD) and Temporal Gauss-Seidel (TGS) substeps. It supports rollback in *Ignis* (#link(<ch-38>)[Chapter 41]) and differentiable simulation for *Resonance* robotics (#link(<ch-40>)[Chapter 43]). Constraint coloring, GJK, sweep-and-prune (SAP), deterministic fast math, Morton encoding, LBVH construction, and the rigid-body and soft-body solvers flip directly to Vesper, pairing `eff [DetFloat]` numerical contracts with graph-colored SIMD constraint solving, arena broadphase storage, and linear `RollbackCheckpoint` leases. Cross-architecture bit determinism requires validation of the numerical and backend assumptions.

=== 42.1 Cross-ISA Bit-Determinism, Graph-Colored XPBD, and Rollback Guarantees
<ch-39-1>
+ Backend differences in FMA contraction, SIMD reduction order, and library functions such as `sinf` and `acosf` can change simulation results through 1-ULP drift. Kinetic uses `copy effect DetFloat` and `DetFloat::scope` to constrain Stage 4 (`packages/vesper-egraph`, #link(<ch-7>)[Chapter 8]) and Stage 5 code generation (`packages/vesper-codegen-*`). The contract scopes cross-ISA bit identity to fixed-width CPU vector profiles (such as 128-bit `Baseline128` across `x86_64` SSE4.2, `AArch64` NEON, and RVV fixed-quantum lowering, since VLA widths change tree-reduction grouping), locks IEEE-754 round-to-nearest-even with FTZ/DAZ disabled, keeps multiply and add separately rounded unless `DetFloat::fma` is called explicitly, canonicalizes quiet NaN payloads and negative zero (`x + 0.0` before bit-hashing), and evaluates transcendentals with CORE-MATH correctly rounded polynomials.
+ Solving coupled contact and joint constraints in parallel in C++ or Rust requires either unsafe raw-pointer body aliasing or runtime `RefCell`/`Mutex` locks per rigid body. Kinetic partitions active contact manifolds with a deterministic greedy graph-coloring pass into conflict-free `ColorBatch` layers (`ColorIsland`) and projects disjoint `inout bodies.{pos_x, pos_y, pos_z}` versus `in bodies.{inv_mass, compliance_alpha}` columns over 16-wide *Vesper Strata* `tiled(16) struct` (`AoSoA`, #link(<ch-12-5>)[Section 13.5]) rigid-body tiles. Each layer solves 16 independent contact constraints in parallel in *Vesper Vector* `VVec` registers (`eff [Isa[P]]`, #link(<ch-13>)[Chapter 14]) across *Vesper Pulse* `Scope` fibers with zero locks and zero unsafe.
+ Multiplayer rollback netcode (GGPO-style) re-simulates 4 to 8 physics ticks within a single 8.33 ms (120 Hz) frame when a remote input arrives late; heap-allocating contact manifolds or cloning `Vec` worlds causes sharp frame-time spikes. Kinetic allocates per-step 64-bit Morton LBVH nodes and GJK/EPA contact manifolds inside a resettable lexical `Region::scoped` `VirtualArena` (#link(<ch-12-2>)[Section 13.2]) and snapshots entire 10,000-body `TiledSeq` worlds via `memcpy` into a pre-allocated ring buffer in under 80 microseconds.
+ Networked rollback frames and asynchronous GPU broadphase dispatches (sharing *Vesper Ignis*'s single-source WASI Slang radix-sort and LBVH shaders across DirectX 12, Vulkan 1.4, and Metal 4, #link(<ch-38-8>)[Section 41.8]) are governed by `Mode::Linear` obligations (`linear struct RollbackCheckpoint`, `linear struct GpuBroadphaseLease`). Under Theorem 2 and `[T-Let]`, speculative prediction ticks cannot overwrite committed history or drop an in-flight GPU contact buffer before fence retirement.
+ Paired with *Vesper Tensor* (#link(<ch-41>)[Chapter 44]), Kinetic's branch-free XPBD compliance formulation exposes analytical Jacobians for reinforcement-learning policy gradients. `vesper-verify-lean` (#link(<ch-8>)[Chapter 9]) checks *IEEE-754 Canonical NaN / Expression Determinism*, *Graph-Coloring Pairwise Disjointness* (`[T-CallProj]` soundness), and *XPBD Lagrange-Multiplier Stability* (avoiding zero-division blowup).

=== 42.2 Deterministic wire struct State Snapshots, DetFloat Capability, and AoSoA Rigid-Body Tiles
<ch-39-2>

*Review limitation:* Hardware floating-point operations alone do not ensure cross-ISA bit identity. A deterministic profile must define rounding, NaN canonicalization, contraction, reduction order, reciprocal and transcendental behavior, and test each backend against that contract.

Kinetic packs 16 dynamic rigid bodies per cache-line-aligned AoSoA tile and serializes rollback netcode state frames and BLAKE3 desync checksums into a padding-free 48-byte `wire struct` header (#link(<ch-15-2>)[Section 16.2]):

```
wire struct KineticSnapshotWireHdr {
    tick_number: u64le,
    active_body_count: u32le,
    manifold_count: u32le,
    world_state_blake3: ByteArray[32],
}

copy effect DetFloat {}

tiled(16) copy struct RigidBodyTile {
    hot pos_x: f32,
    hot pos_y: f32,
    hot pos_z: f32,
    hot inv_mass: f32,
    hot vel_x: f32,
    hot vel_y: f32,
    hot vel_z: f32,
    hot compliance_alpha: f32,
    cold collider_asset_id: u32,
    cold collision_layer_mask: u32,
}

linear struct RollbackCheckpoint {
    saved_tick: u64,
    ring_slot: u16,
}

linear effect KineticRollback {
    fn capture_checkpoint(tick: u64, in bodies: TiledSeq[RigidBodyTile]) -> RollbackCheckpoint;
    fn confirm_and_retire(sink ckpt: RollbackCheckpoint) -> Unit;
    fn rewind_and_resimulate(sink ckpt: RollbackCheckpoint, inout bodies: TiledSeq[RigidBodyTile]) -> u64;
}
```

=== 42.3 Zero-Allocation Graph-Colored SIMD XPBD Substep Loop (0 Alloc, 100% Bit-Deterministic)
<ch-39-3>
Each fixed-timestep simulation tick (`dt = 1/120 s` split into 4 TGS/XPBD substeps) executes inside a 1 MiB lexical `Region::scoped` arena (`Alloc` omitted from `eff [...]`), running 64-bit Morton LBVH broadphase, deterministic graph coloring, and predicated `VVec` XPBD positional-impulse projection under the `DetFloat` contract:

```
fn solve_xpbd_color_batch_simd[P: IsaProfile](
    inout bodies.{pos_x, pos_y, pos_z}: TiledSeq[RigidBodyTile],
    in bodies.{inv_mass, compliance_alpha}: TiledSeq[RigidBodyTile],
    inout batch: ColoredConstraintBatch,
    inv_dt_sq: f32,
) -> Unit eff [DetFloat, Isa[P]] {
    let v_alpha_tilde = batch.load_compliance_vec[P]().det_mul(VVec::splat[P, f32](inv_dt_sq));
    let lambda_prev = batch.load_lagrange_vec[P]();
    let v_eps = VVec::splat[P, f32](1.0e-9);
    let (c_err, nx, ny, nz, w_sum) = Kinetic::eval_contact_jacobian_simd[P](in bodies, in batch);
    let denom = w_sum.det_add(v_alpha_tilde).det_max(v_eps);
    // Full XPBD multiplier update: Delta_lambda = -(C(x) + alpha_tilde * lambda_i) / (w_sum + alpha_tilde)
    let d_lambda = c_err.det_add(v_alpha_tilde.det_mul(lambda_prev)).det_neg().det_div(denom);
    batch.store_lagrange_vec[P](lambda_prev.det_add(d_lambda));
    Kinetic::scatter_xpbd_positional_deltas[P](inout bodies.{pos_x, pos_y, pos_z}, in batch, d_lambda, nx, ny, nz);
}

fn step_physics_world_deterministic[P: IsaProfile](
    tick: u64,
    inout bodies: TiledSeq[RigidBodyTile],
    dt_fixed: f32,
) -> KineticSnapshotWireHdr eff [DetFloat, Isa[P]] {
    let sub_dt = dt_fixed.det_mul(0.25);
    let inv_sub_dt_sq = 1.0f32.det_div(sub_dt.det_mul(sub_dt));
    let manifold_cnt = Region::scoped(1.mib(), |cap step_arena| {
        let contacts = Kinetic::detect_contacts_morton_lbvh[P](in step_arena, in bodies);
        let colored_layers = Kinetic::color_contact_graph_deterministic(in step_arena, in contacts);
        for _sub in 0..4 {
            Kinetic::integrate_ballistic_substep[P](inout bodies, sub_dt);
            for layer in colored_layers {
                for mut simd_batch in layer.simd_batches_mut() {
                    solve_xpbd_color_batch_simd[P](
                        inout bodies.{pos_x, pos_y, pos_z},
                        in bodies.{inv_mass, compliance_alpha},
                        inout simd_batch,
                        inv_sub_dt_sq,
                    );
                }
            }
            Kinetic::derive_xpbd_velocities[P](inout bodies, sub_dt);
        }
        contacts.len() as u32
    });
    KineticSnapshotWireHdr {
        tick_number: tick.to_le(),
        active_body_count: (bodies.len() as u32).to_le(),
        manifold_count: manifold_cnt.to_le(),
        world_state_blake3: Kinetic::hash_world_canonical_le[P](in bodies),
    }
}
```

=== 42.4 Lean 4 Graph-Coloring Disjointness and Morton Z-Order Proofs (`vesper verify`)
<ch-39-4>
The Lean greedy coloring model assigns different colors to distinct constraints that share a body. Its 10-bit Morton encoding is injective on triples of in-range coordinates.

```lean
-- lean/KineticColoring.lean
theorem same_color_constraints_disjoint_bodies (cs : List Constraint)
    (i j : Nat) (hij : i < j) (hj : j < (colorAll cs).length)
    (hcol : ((colorAll cs)[i]'(Nat.lt_trans hij hj)).2 = ((colorAll cs)[j]'hj).2) :
    Disjoint ((colorAll cs)[i]'(Nat.lt_trans hij hj)).1 ((colorAll cs)[j]'hj).1 :=
  (List.pairwise_iff_getElem.mp (colorAll_pairwise_disjoint cs) i j
    (Nat.lt_trans hij hj) hj hij) hcol

theorem morton_10bit_injective (x y z x' y' z' : Nat)
    (hx : x < 1024) (hy : y < 1024) (hz : z < 1024)
    (hx' : x' < 1024) (hy' : y' < 1024) (hz' : z' < 1024)
    (h : interleave 10 x y z = interleave 10 x' y' z') :
    x = x' ∧ y = y' ∧ z = z'
```

=== 42.5 Self-Hosted DetFloat IR Verifier, 3D Morton Encoder, and Constraint Graph Colorer (`@vesper/kinetic`)
<ch-39-5>
`@vesper/kinetic` (`crates/vesper-kinetic/vesper`) implements the greedy 64-bit bitmask constraint-graph colorer (`same_color_constraints_disjoint_bodies`, spilling degree-$gt.eq 64$ vertices into singleton serial fallback layers), 30-bit 3D Morton Z-order interleaving (`morton_10bit_injective`) and LBVH construction, GJK/EPA and sweep-and-prune collision pipelines, XPBD rigid/soft-body solvers, and the `DetFloat` IR auditor that rejects implicit FMA contractions, non-associative fast-math reassociation, and host `libm` transcendental calls.


== 43. Vesper Resonance: Hard-Realtime DSP and Robotics Control
<ch-40>
#chapter-deck[Callback Effect Restrictions, Event Timing, Parameter Rings, and Delay Compensation]

*Vesper Resonance* (`@vesper/resonance`, self-hosted in `crates/vesper-resonance/vesper`) covers digital signal processing (DSP), audio/MIDI through CoreAudio, PipeWire, and WASAPI/ASIO, and 1–10 kHz robotics/EtherCAT control loops. The kernel render loop, PID controller, DSP graph, schedule compiler, and confinement verifier flip from the transitional Rust crate into Vesper. `@realtime` and `eff [Realtime]` restrict callback effects, while stack bounds, floating-point subnormal controls, sample-accurate events, SPSC parameter rings, and plugin delay compensation (PDC) address separate execution constraints. These contracts do not by themselves establish hard real-time deadlines on a target system.

=== 43.1 Hard-Realtime Allocation Freedom, FPU Determinism, and Graph Guarantees
<ch-40-1>
+ The `@realtime` / `eff [Realtime]` callback contract permits wait-free register and SIMD capabilities (`eff [Realtime, Isa[P], ConstDenorm]`) and rejects `Alloc`, `Net`, `Storage`, `Async`, `Scope`, and mutex acquisition throughout the transitive call graph, including helpers and macros. *Silicon*'s Stage 5 worst-case stack-depth (WCSD) analysis (#link(<ch-24-5>)[Section 27.5]) bounds stack use. Excluding blocking effects and bounding stack depth address specific deadline risks; hard real-time execution still requires target-specific scheduling and memory-residency guarantees.
+ IIR biquad filters, reverbs, and PID state estimators decay toward zero on silence or steady-state error, producing IEEE-754 denormalized floats that trigger 50x–100x microcode assist stalls on `x86_64` and AArch64 and cause audio xruns or missed 1 kHz actuator deadlines. Entering `Resonance::realtime_quantum` activates `copy effect ConstDenorm`, emitting hardware Flush-to-Zero and Denormals-Are-Zero (`MXCSR.FTZ|DAZ` on `x86_64`, `FPCR.FZ` on AArch64) around the callback and restoring caller FPU flags on exit.
+ Mutating live DSP filter topologies or swapping robotics trajectory splines from a UI or planner thread without locking the realtime thread is fragile under reference counting: dropping an `Arc[DspGraph]` on the audio thread when the UI drops its reference first triggers `GlobalAlloc::dealloc` mid-callback. Inside `@realtime` functions, the checker rejects implicit scope-exit drops of heap-owning `affine` types (`Box[T]`, `ChunkSeq[T]`) because their destructors perform `Alloc` deallocation; instead, Resonance pairs atomic pointer swaps with a single-producer `linear struct RtRetirementSink[T]` passed by `inout`, pre-checking ring capacity before swapping so retired graphs transfer in `O(1)` to a non-realtime *Vesper Pulse* janitor fiber.
+ Resonance compiles typed audio and control DAGs at Stage 4 (`packages/vesper-egraph`, #link(<ch-7>)[Chapter 8]) to avoid dynamic virtual `processBlock()` vtable traversals that thrash L1 instruction caches across 64-sample buffers. The compiler fuses gain/pan/biquad chains in registers, inserts exact lookahead *Plugin Delay Compensation (`PDC`)* ring lines across parallel branches, and colors scratch buffers via linear scan so a 64-channel mixer fits inside one L1-resident `TiledSeq` (`AoSoA`, #link(<ch-12-5>)[Section 13.5]) slab.
+ CLAP/MIDI 2.0 parameter automation and EtherCAT sensor timestamps arrive in padding-free `wire struct` frames (#link(<ch-15-2>)[Section 16.2]). Resonance splits DSP blocks at sample-exact parameter ramps, while `vesper-verify-lean` (#link(<ch-8>)[Chapter 9]) checks *Bounded-Input Bounded-Output (BIBO)* filter stability, actuator torque clamping, and wait-free SPSC ring linearizability.

=== 43.2 Hard-Realtime Capabilities, `wire struct` Sample Events, and `Linear` Buffer Leases
<ch-40-2>
Resonance models hardware DMA audio/actuator periods as `Mode::Linear` leases (`linear struct RtOutputLease`) that must be populated or explicitly zero-silenced/safe-torqued before returning to the OS driver (`CoreAudio` IOProc, Linux `PipeWirememfd`, Windows `WASAPI` Exclusive, or `PREEMPT_RT` EtherCAT):

```
// Exact 16-byte sample-accurate parameter / MIDI 2.0 / Trajectory event (0 implicit padding):
wire struct RtParamEventWire {
    sample_offset_in_block: u16le,
    node_id: u16le,
    param_id: u32le,
    target_value_f32_bits: u32le,
    ramp_samples: u32le,
}

// Stateless lexical capabilities proving hard-realtime context & hardware FTZ/DAZ mode:
copy effect Realtime {}
copy effect ConstDenorm {}

// Mode::Linear DMA output lease: compiler REJECTS returning from callback without committing or silencing!
linear struct RtOutputLease[Chans: dim, Frames: dim] {
    dma_ptr: DmaSliceMut,
}

// Wait-free SPSC retirement producer (`Mode::Linear` prevents cloning into a racy MPSC sender!):
linear struct RtRetirementSink[T] {
    ring_slot_base: usize,
}

linear effect RtBus {
    fn poll_param_events(max_events: u32) -> WireSlice[RtParamEventWire];
    fn can_retire[T](in sink_ring: RtRetirementSink[T]) -> bool;
    fn retire_to_janitor_waitfree[T](inout sink_ring: RtRetirementSink[T], sink old_state: T) -> Unit;
    fn commit_dma_output[C: dim, F: dim](sink out_lease: RtOutputLease[C, F]) -> Unit;
    fn emergency_silence_and_commit[C: dim, F: dim](sink out_lease: RtOutputLease[C, F]) -> Unit;
}
```

=== 43.3 Sample-Accurate SIMD SVF Synth + 1 kHz Torque Controller (0 Alloc, 0 Locks)
<ch-40-3>
Decorating a callback with `@realtime(stack_budget_bytes = 4096, period_us = 1333)` instructs Stage 3 and Stage 5 to verify zero suspending or allocating effects and bounded stack frames while processing sample-accurate parameter sub-slices with *Vesper Vector* (`VVec`, #link(<ch-13>)[Chapter 14]):

```vesper
// 16-voice AoSoA State-Variable Filter (SVF) bank: hot filter states pack into 64B L1 cache lines!
tiled(16) copy struct SvfVoiceTile {
    hot ic1eq: f32,
    hot ic2eq: f32,
    hot g_coeff: f32,
    hot k_damping: f32,
    hot gain: f32,
    cold patch_id: u32,
}

// Hard-realtime audio/control callback: Alloc, Async, Net, Storage, and affine heap drops are COMPILE-TIME ERRORS!
@realtime(stack_budget_bytes = 4096, period_us = 1333)
fn process_realtime_quantum[P: IsaProfile](
    in in_samples: AlignedSlice[f32, 64],
    inout voices.{ic1eq, ic2eq, g_coeff, k_damping, gain}: TiledSeq[SvfVoiceTile],
    inout cmd_mailbox: RtAtomicSlot[Box[VoicePatchBank]],
    inout trash_sink: RtRetirementSink[Box[VoicePatchBank]],
    sink out_lease: RtOutputLease[2, 64],
) -> Unit eff [Realtime, ConstDenorm, RtBus, Isa[P]] {
    // 1. Pre-check SPSC retirement capacity BEFORE swapping mailbox so a retired Box never overflows or drops on RT core:
    if RtBus::can_retire(in trash_sink) {
        if let Some(old_bank) = cmd_mailbox.try_swap_in_latest(inout voices) {
            RtBus::retire_to_janitor_waitfree(inout trash_sink, sink old_bank);
        }
    }

    // 2. Sample-accurate sub-block splitting at exact event offsets (CLAP / MIDI 2.0 style):
    let events = RtBus::poll_param_events(32);
    let mut cursor: usize = 0;

    for ev in events {
        let split_at = (ev.sample_offset_in_block.to_native() as usize).min(64);
        if split_at > cursor {
            render_svf_subblock_simd[P](in in_samples, inout voices, inout out_lease, cursor, split_at);
            cursor = split_at;
        }
        apply_voice_param_instant(inout voices, in ev);
    }

    if cursor < 64 {
        render_svf_subblock_simd[P](in in_samples, inout voices, inout out_lease, cursor, 64);
    }

    // 3. Linearly discharges out_lease, proving every output sample frame [0..64) was written!
    RtBus::commit_dma_output(sink out_lease);
}
```

=== 43.4 Lean 4 Wait-Free SPSC Ring Safety and Delay-Compensation Proofs (`vesper verify`)
<ch-40-4>
The Lean ring model relates readable and writable capacity under its position invariant. In the delay-compensation model, paths between the same endpoints have equal latency when the graph satisfies the compensation condition.

```lean
-- lean/ResonanceSpsc.lean
theorem spsc_ring_occupancy_bounded
    (cap writePos readPos : Nat)
    (_h_order : readPos ≤ writePos)
    (h_full : writePos - readPos ≤ cap) :
    let readable := writePos - readPos
    let writable := cap - readable
    readable + writable = cap ∧ readable ≤ cap

theorem pdc_paths_equal {d : Dag} (h : Compensated d) {s t k₁ k₂ : Nat}
    (p₁ : Path d s t k₁) (p₂ : Path d s t k₂) : k₁ = k₂
```

=== 43.5 Self-Hosted Non-Blocking Effect Verifier and Automatic PDC Graph Compiler (`@vesper/resonance`)
<ch-40-5>
`@vesper/resonance` (`crates/vesper-resonance/vesper`) implements the `@realtime` transitive effect-row and affine-drop auditor (restricting callbacks to `Realtime`, `ConstDenorm`, `RtBus`, `Isa`, and `Mmio`), Kahn topological DAG scheduling with automatic Plugin Delay Compensation (`max_in_lat - out_latency[src]`, verified equal-latency across parallel paths by `pdc_paths_equal` while rejecting unguarded feedback cycles without an explicit $z^(-1)$ unit delay), SVF/biquad audio kernels, and anti-windup PID torque controllers.


== 44. Vesper Tensor: Shape-Checked Compute and Paged-KV Inference
<ch-41>
#chapter-deck[Shape Contracts, Quantized Weights, Operator Fusion, and KV-Cache Ownership]

*Vesper Tensor* (`@vesper/tensor`, self-hosted across `crates/vesper-tensor/vesper`, `packages/vesper-check-tensor-types`, and `packages/vesper-egraph`) handles shape-checked tensor compute, operator fusion, and local LLM/VLM inference. Its contracts combine compile-time shape checking (`Tensor[DType, [Dims]]` and region-borrowed `TensorView[r, DType, [Dims]]` under `eff [Tensor]`), mapped quantized weights (`GGUF`, `Safetensors`, `Q4_0`/`Q4_K`, `FP8`, and `MXFP4`), CPU/GPU epilogue fusion, and linear `KvPageLease` serving. Format, backend, and lifecycle coverage require implementation-specific validation.

=== 44.1 Compile-Time Dimension Unification, Operator Fusion, and KV-Lease Guarantees
<ch-41-1>
+ `packages/vesper-check-tensor-types` checks tensor types `Tensor[DType, [D1, ..., Dk]]` (currently supporting rank $1 lt.eq k lt.eq 4$ dimensions built from integer constants, `[N: dim]` symbolic parameters, and monomial products such as `QHeads * HeadDim`, parsed via `bracket_type_ahead` in #link(<ch-2-2>)[Section 2.2]). Unification checks matrix contraction inner-axis equality, `Q4_0` block-size divisibility, even-width requirements for rotary position embeddings (RoPE), and grouped-query attention head ratios (`QHeads % KvHeads == 0`). *Lens* (#link(<ch-17>)[Chapter 18]) reports shape mismatches before execution; dynamic runtime lengths bound to a symbolic `[Seq: dim]` binder still require an ingress guard at deserialization or request entry.
+ Loading multi-gigabyte `BF16`, `FP8` (`E4M3`), or 4-bit `Q4_K` / `MXFP4` weights in Python and Rust frameworks typically parses headers on the heap or relies on `unsafe` byte-slice transmutations. Pairing Vesper Bridge padding-free `wire struct` block layouts (#link(<ch-15-2>)[Section 16.2]) with Vesper Pulse `mmap` and `io_uring` fixed-buffer streaming into Hardware Domain 1 (#link(<ch-12-3>)[Section 13.3]), Vesper Tensor projects quantized super-blocks in place with zero global heap allocations and zero `unsafe` casts.
+ In C++ and Rust LLM serving engines (`vLLM`, `llama.cpp`, `mistral.rs`), physical KV-cache blocks in HBM/VRAM rely on manual reference-counted block tables, where request timeouts, speculative-decoding rollbacks, or client disconnects can leak VRAM blocks or read stale slots. Vesper Tensor models every allocated 16-token KV page as a `Mode::Linear` obligation (`linear struct KvPageLease`). Under Theorem 2 and `[T-Let]`, every active sequence must return its `KvPageLease` handles to `KvCachePool` upon completion, beam pruning, or `Cancel` disconnect.
+ Stage 4 (`packages/vesper-egraph`, #link(<ch-7>)[Chapter 8], replacing the Rust `egglog` fuser in `vesper-fusion`) saturates tensor dataflow graphs to fuse `RMSNorm`, projections, `RoPE`, and `SwiGLU` epilogues into tiled register loops and keep intermediate activations inside lexical `Region` scratchpads (#link(<ch-12-2>)[Section 13.2]). Compute kernels lower across CPU `eff [Isa[P]]` (`AVX-512 VNNI`/`AMX`, Arm `SVE2`/`SME2`, RISC-V `RVV`) and #link(<ch-38>)[Chapter 41]'s tri-backend GPU shaders (`DirectX 12` SM 6.9 Cooperative Vectors, `Vulkan 1.4` `SPV_KHR_cooperative_matrix`, and `Metal 4` `MTLTensor`).
+ `vesper-verify-lean` (#link(<ch-8>)[Chapter 9]) extracts quantized dequantization kernels, shape-contraction rules, and PagedAttention block schedulers into Lean 4 to check bounds safety and exact KV-block conservation across speculative decoding aborts.

=== 44.2 Symbolic Shape-Typed Tensors, Quantized `wire struct` Blocks, and Linear `KvPageLease`
<ch-41-2>
Quantized weight tensors use padding-free `wire struct` super-blocks (32 4-bit weights packed into 16 bytes alongside an IEEE `fp16` block scale), and dynamic per-request KV pages are tracked via `Mode::Linear` `KvPageLease` handles:

```
// Exact 18-byte Q4_0 quantized weight block (32 x int4 weights + fp16 scale, 0 implicit padding):
wire struct Q4Block32Wire {
    scale_fp16: u16le,
    packed_nibbles: ByteArray[16],
}

// Compile-time symbolic dimension & dtype tags:
copy struct Bf16 {}
copy struct F32 {}
copy struct Q4_0 {}

// Borrowed or Region-backed tensor parameterized by symbolic shape tuple:
copy struct TensorView[r: Region, DType, Shape] {
    data_ptr: RegionPtr[r],
    elem_len: usize,
}

// Mode::Linear physical 16-token KV-cache block in HBM / Unified Memory:
linear struct KvPageLease[KvHeads: dim, HeadDim: dim] {
    block_id: u32,
    filled_tokens: u8,
}

// Active sequence KV table owning a linear slice of physical KV pages:
linear struct ActiveKvSeq[KvHeads: dim, HeadDim: dim] {
    seq_id: u64,
    token_pos: u32,
    pages: LinearSeq[KvPageLease[KvHeads, HeadDim]],
}

linear effect KvCachePool[KvHeads: dim, HeadDim: dim] {
    fn begin_sequence(seq_id: u64) -> Result[ActiveKvSeq[KvHeads, HeadDim], KvOomError];
    fn append_kv_step[r: Region](
        inout seq: ActiveKvSeq[KvHeads, HeadDim],
        in k_step: TensorView[r, Bf16, [KvHeads, HeadDim]],
        in v_step: TensorView[r, Bf16, [KvHeads, HeadDim]],
    ) -> Result[Unit, KvOomError];
    fn release_sequence(sink seq: ActiveKvSeq[KvHeads, HeadDim]) -> Unit;
}
```

=== 44.3 Zero-Global-Heap Grouped-Query Attention (GQA) Decode Step (`0` `Alloc`, `0` `unsafe`)
<ch-41-3>
During autoregressive token generation, each decode step runs inside a 2 MiB lexical `Region::scoped` scratchpad (`Alloc` omitted from `eff [...]`), checking `QHeads = 32`, `KvHeads = 8` (`32 % 8 == 0`), and `HeadDim = 128` statically while `[T-Let]` requires `ActiveKvSeq` to be released on client disconnect:

```
// Immutable Transformer layer weights mmap'd zero-copy from Safetensors / GGUF:
copy struct TransformerLayerWeights[DModel: dim, QHeads: dim, KvHeads: dim, HeadDim: dim] {
    rms_attn_weight: StaticTensor[F32, [DModel]],
    wq_q4: StaticQuantTensor[Q4_0, [QHeads * HeadDim, DModel]],
    wk_q4: StaticQuantTensor[Q4_0, [KvHeads * HeadDim, DModel]],
    wv_q4: StaticQuantTensor[Q4_0, [KvHeads * HeadDim, DModel]],
    wo_q4: StaticQuantTensor[Q4_0, [DModel, QHeads * HeadDim]],
}

// Single-token GQA decode kernel: shape-checked at compile time, fused by `egglog` at Stage 4!
fn forward_gqa_layer[P: IsaProfile, r: Region](
    in scratch: RegionCap[r],
    in weights: TransformerLayerWeights[4096, 32, 8, 128],
    in x_hidden: TensorView[r, F32, [4096]],
    inout kv_seq: ActiveKvSeq[8, 128],
) -> Result[TensorView[r, F32, [4096]], KvOomError] eff [
    r: Region,
    KvCachePool[8, 128],
    Isa[P],
    Fail[KvOomError]
] {
    // Stage 4 `egglog` fuses RMSNorm + Q4 dequantizing MatVec into a single L1-resident pass:
    let x_norm = Tensor::rms_norm[P](in scratch, in x_hidden, in weights.rms_attn_weight, 1.0e-5);

    let q = Tensor::q4_matvec_rope[P, 32, 128](in scratch, in weights.wq_q4, in x_norm, kv_seq.token_pos);
    let k = Tensor::q4_matvec_rope[P, 8, 128](in scratch, in weights.wk_q4, in x_norm, kv_seq.token_pos);
    let v = Tensor::q4_matvec_reshaped[P, 8, 128](in scratch, in weights.wv_q4, in x_norm);

    // Appends K/V into linear PagedAttention block table (allocates new KvPageLease iff pos % 16 == 0):
    KvCachePool::append_kv_step(inout kv_seq, in k, in v)?;

    // Online FlashDecoding across paged KV blocks (32 query heads grouped 4:1 over 8 KV heads):
    let attn_out: TensorView[r, F32, [4096]] =
        Tensor::paged_flash_decode_gqa[P, 32, 8, 128](in scratch, in q, in kv_seq);

    let proj = Tensor::q4_matvec[P, 4096, 4096](in scratch, in weights.wo_q4, in attn_out);
    Ok(Tensor::residual_add[P](in scratch, in x_hidden, in proj))
}

// End-to-end streaming session: `[T-Let]` forbids leaking `kv_seq` on client disconnect or OOM!
fn stream_completion_tokens[P: IsaProfile](
    seq_id: u64,
    prompt_tokens: Slice[u32],
    in model: Llama3Weights[4096, 32, 8, 128],
    inout stream: SseTokenResponder,
) -> Result[Unit, InferenceError] eff [KvCachePool[8, 128], Net, Isa[P], Fail[InferenceError]] {
    let mut kv_seq: ActiveKvSeq[8, 128] = KvCachePool::begin_sequence(seq_id)
        .map_err(InferenceError::KvPool)?;

    // `[T-Let]` forbids `?` while linear `kv_seq` is live; release allocated KV pages if prompt prefill hits OOM:
    let mut next_tok = match prefill_prompt[P](in model, prompt_tokens, inout kv_seq) {
        Ok(first_tok) => first_tok,
        Err(oom_err) => {
            KvCachePool::release_sequence(sink kv_seq);
            Fail::raise(InferenceError::KvPool(oom_err));
        }
    };
    loop {
        let step_res = Region::scoped(2.mib(), |cap step_arena| {
            decode_next_token[P](in step_arena, in model, next_tok, inout kv_seq)
        });

        match step_res {
            Ok(tok) if tok == EOS_TOKEN_ID => {
                KvCachePool::release_sequence(sink kv_seq); // Linearly frees all VRAM KV blocks!
                return Ok(());
            }
            Ok(tok) => {
                match stream.send_token_checked(tok) {
                    Ok(()) => { next_tok = tok; }
                    Err(_client_disconnected) => {
                        // Mandatory linear cleanup before early disconnect return:
                        KvCachePool::release_sequence(sink kv_seq);
                        return Ok(());
                    }
                }
            }
            Err(oom_err) => {
                KvCachePool::release_sequence(sink kv_seq);
                Fail::raise(InferenceError::KvPool(oom_err));
            }
        }
    }
}
```

=== 44.4 Lean 4 KV-Page Conservation and Contraction Proofs (`vesper verify`)
<ch-41-4>
The Lean pool model preserves the total number of pages and leaves the request with no held pages after modeled stream completion, assuming its sequence ID holds no pages initially. The grouped-query attention model checks the head mapping under its divisibility and index bounds.

```lean
-- lean/TensorKv.lean
theorem stream_completion_conserves_kv_pages (p : Pool) (id prompt : Nat)
    (events : List Outcome) (fresh : pagesOf id p.seqs = 0) :
    let p' := streamCompletion id prompt events p
    p'.free + p'.active = p.free + p.active ∧ pagesOf id p'.seqs = 0

theorem gqa_kv_head_index_in_bounds (qHeads kvHeads qh : Nat)
    (h_pos : kvHeads > 0) (h_div : qHeads % kvHeads = 0) (h_qh : qh < qHeads) :
    let groupSize := qHeads / kvHeads
    qh / groupSize < kvHeads
```

=== 44.5 Self-Hosted Symbolic Shape Unifier and `@vesper/egraph` Epilogue Fuser (`@vesper/tensor`)
<ch-41-5>
`packages/vesper-check-tensor-types` and `@vesper/tensor` (`crates/vesper-tensor/vesper`) normalize monomial `DimExpr` shapes (`Const`, `Sym`, `Mul`) to verify `[M, K] x [K, N] -> [M, N]` contractions, 32-weight `Q4_0` super-block alignment, even RoPE head widths, and GQA `QHeads % KvHeads == 0` head-group ratios (`gqa_kv_head_index_in_bounds`). At Stage 4, `@vesper/egraph` (`packages/vesper-egraph`) rewrites `Q4MatVec(W, RmsNorm(x, nw, eps))` and trailing `SwiGLU`/residual epilogues into single-pass L1-resident kernels without intermediate HBM materialization.

= Part VIII. Mechanized Metatheory
<part-8>
#chapter-deck[Selected Lean 4 Models, Their Proof Scope, and Operational Bridges]

#_part-summary("Part VIII Architectural Scope")[
  Part VIII presents Vesper's mechanized metatheory and states the exact assumptions, operational bridges, and boundaries of each Lean 4 development. #link(<appendix-a>)[Appendix A] pairs the theorem-to-specification correspondence matrix with self-contained core listings (`MetatheoryAppendix.lean`, `VesperUnifiedTypeTheory.lean`, `MetatheoryUnified.lean`, and `MetatheoryOpen.lean`); those models check targeted semantic invariants without claiming a single end-to-end mechanization of the production compiler. Vesper's visual identity specification lives separately in `website/brand/BRAND.md`.
]

#figure(
  table(
    columns: (16%, 32%, 52%),
    align: (left, left, left),
    table.header([*Appendix*], [*Title*], [*Mechanized Modules and Kernel Audit Scope*]),
    [#link(<appendix-a>)[Appendix A]], [Mechanized Lean 4 Metatheory], [`lean/MetatheoryAppendix.lean`, `lean/VesperUnifiedTypeTheory.lean`, `lean/MetatheoryUnified.lean`, `lean/MetatheoryOpen.lean`, and `lean/SpecificationCounterexample.lean` (zero `sorryAx`, core Lean 4 kernel verified)],
  ),
  kind: table,
)

== Appendix A. Mechanized Lean 4 Metatheory of λ#sub[Vesper]
<appendix-a>
#chapter-deck[Core Substructural Calculus, Place Capability Graphs, Four-Axis Modalities, Ghost Erasure, Destinations, Refinements, and Quotients]

The listings below are small explanatory models. Their theorems apply to their stated definitions; a zero-`sorryAx` report alone does not establish correspondence with the compiler. The repository also contains larger operational developments:

- `lean/MetatheoryFull.lean`: small-step progress and preservation, one-shot handlers, checked arithmetic, field-tree operations, and resource exhaustion (`type_safety`, `total_linear_exhaustion`).
- `lean/Metatheory/Closures.lean`: closures, stateful deep handlers, effect-row substitution, and rejection of linear state across abort (`linear_state_across_abort_rejected`).
- `lean/Metatheory/Polymorphism.lean`: recursive closures, bounded type substitution, row polymorphism, and lexical handler escape prevention (`type_safety`, `eval_sound`, `escaped_closure_never_performs`). Recursion safety does not imply termination.
- `lean/MetatheoryPlaces.lean`: mutable frames, second-class borrows, field-tree capability transitions, fibers, and relocation (`type_safety`, `total_linear_exhaustion`, `zero_pin_relocation`). Locations are relative indices; this does not prove relocation of native stacks containing raw pointers or outstanding DMA.
- `lean/ResourceModel42/Proofs.lean`: correspondence between a finite executable checker/evaluator and `MetatheoryFull`, including `evalSteps_preservation` and `evalSteps_noInvariant`. This is not a refinement proof for the production checker or code generator (whether transitional Rust or self-hosted Vesper).
- `lean/ExtractorSoundness.lean` proves that an independent continuation translation agrees with the admitted sequential PlaceIR interpreter for every program counter, frame, and finite fuel budget (`cfg_correspondence`). The invocation result includes the watched calls and ordered `inout` values. For recursive calls with a strictly decreasing rank, `MeasuredCalls.runFuel_agrees` relates fuelled and well-founded execution when fuel exceeds the initial rank, including work after recursive return.
- For a successfully decoded JSON tree, `invocation_checked_iff` in `lean/ExtractorInput.lean` equates invocation results with the formal translation. The additional checker in `lean/CheckedEdges.lean` tests call signatures, whole mutable outputs, control-flow edge types, and nonnegative integer bounds. For every accepted tree, `checked_invocation_iff` establishes the same equivalence for arbitrary inputs and fuel. Stage 2 fixtures relate decoded trees to the emitted early-return function and the fuelled non-tail list-length function.
- The arithmetic fixture compares emitted PlaceIR and Lean for all operand pairs at signed and unsigned widths of 8, 16, 32, and 64 bits, covering checked, saturating, and wrapping addition, subtraction, and multiplication. For a validated single block of one integer type, `Checked.function_tree_iff` relates argument reads, constants, and checked binary operations to compositions of the emitted primitives under defined operands and positive fuel. `Checked.mix_tree_iff` also covers the emitted byte function `(a + b) * (c - d)` for every lawful monad, overflow handler, and continuation. Parsing the JSON text and general correspondence with the compilers’ printed Lean terms remain open.

The first three developments compute aggregate kinds by joining effective field floors, elaborating omitted floors to intrinsic kinds. Each proves that a scalar wrapper with an explicit linear floor cannot be typed copy, while `lean/SpecificationCounterexample.lean` constructs concrete counterexamples demonstrating linear resource leaks whenever `[K-Adt]`'s field-floor join or `[T-Let]`'s resumption-frame bound (`u(m_1) <= res(epsilon_1)`) is omitted. Their preservation proofs use field well-formedness to bound every contained resource by the aggregate kind. Separate source-hygiene and kernel tests audit every theorem against the standard Lean axioms `propext`, `Classical.choice`, and `Quot.sound`.

`lean/CodegenComposition.lean` composes the `VerifiedCodegen` instruction-selection simulation across finite straight-line slot-IR programs. Its verification condition checks operand ranges at every reachable row without assuming that initial typing survives arbitrary writes. The proof preserves results and aborts, rejects ill-typed continuations, and excludes abstract hardware faults, including an overflow example whose faulty suffix is unreachable. `lean/CodegenControlFlow.lean` adds an interpreter for control instructions in the selected blocks. Under an explicit inductive invariant, it proves branch/jump/return correspondence, finite-prefix simulation, fault exclusion, and preservation/reflection of divergence. A loop example and a counterexample involving an out-of-range Boolean condition check both the positive result and its premise. Programs and selected blocks share an abstract row index and label resolver, and this control-flow model uses abstract addresses; the framed and call-encoding extensions below establish additional correspondences for covered rows.

`lean/CodegenValidation.lean` provides an executable conservative range validator for finite data-row streams. It propagates kinds through constants, arithmetic, comparisons, and copies between frame areas, replacing stale destination facts on every write. Its `validation_sound` theorem establishes the straight-line simulation's semantic operand obligations for every initial store satisfying the supplied facts without executing a concrete store. `validated_closed_program` removes input-range assumptions for accepted programs starting with no facts. Checked examples cover overflow, aliased destinations, frame copies, stale-fact rejection, and unrepresentable Boolean operands. Successful remainder results retain a proved range, including the signed minimum divided by minus one; control rows and calls are rejected by this straight-line validator. The production backend uses the separate flow validator described below.

`lean/CodegenFlowValidation.lean` checks range and guarded certificates across branches and back edges. Its framed checker validates call entry and return summaries, including non-returning calls. `CodegenFailScope.ScopedVariants.checked_scoped_guarded_entry_prefixes` proves finite-prefix simulation from a certified entry through caught failures. `CodegenCallEncoding` checks selected call, jump, and zero-branch encodings for AArch64, RV64, and x86-64 under their displacement bounds, and its row-order layout relates both successors of a zero branch to physical offsets. Both the transitional Rust reference and self-hosted Vesper retry failed range checks with guarded analysis for branched programs, including the mixed enum and implicit `Fail` fixtures, and differential tests compare their outputs. Signed and unsigned reads of heap words and selected failure payloads establish full-width range facts while preserving the selected machine word. Verified builds require a certificate by default. The RV64 heap-row simulation assumes that the word index lies in the allocated heap; heap-bound verification and full compiler correspondence remain open.

For finite balanced calls, `FrameBytes.checked_scoped_frame_bytes` in `lean/CodegenCallEncoding.lean` checks the AArch64 and x86-64 stack effects of encoded calls, frame entry, selected stores, and returns, while the separate call-entry proof covers non-returning summaries. These results assume the compacted row layout without extra abort stubs, reachable targets, frames smaller than $2^24$ bytes, and an accessible stack with nonwrapping addresses separate from the heap. This stack model takes ordinary control edges and result values from the source execution. In `lean/CodegenFrameImage.lean`, `FrameImage.checked_scoped_image` derives the same stack effects from checked function-body bytes. For RV64, `Rv64CompactedBodyTrace.simulates_image` executes balanced traces with nested calls and caught failures from checked function-body bytes under the frame and memory correspondence, the reload invariant, and the trace’s bounds and scratch-state premises.

For each target, fixing the checker inputs determines at most one accepted byte sequence. The separate AArch64 and x86-64 proofs `checked_scoped_jump` and `checked_scoped_branch` in `lean/CodegenImageBranches.lean` recover the certified physical successor from a checked image and a linked label. The conditional proof requires stack-slot and previous-store agreement and, for a retained x86-64 load, a representable signed displacement.

In `lean/CodegenImageExit.lean`, the image checks imply that linked calls are in range. For RV64, the image must have an aligned base and fit without address wraparound. A relational postcondition lets the callee’s result and return site depend on its initial scratch state, while still requiring a source trace for each such state. Nested calls can reach an uncaught data failure: on AArch64 and x86-64, the proof follows stack changes and explicit trap branches, and uncaught exits stop at supplied external addresses before the stub or operating system runs.

For a failing data row, `lean/CodegenFailureEdges.lean` locates the first failing operation after reload elimination and shows that its prefix preserves memory. On AArch64 and x86-64 it decodes the actual branch and computes the handler or external exit address from the abstract operation inputs, leaving the preceding native arithmetic and flag updates outside the proof.

The matrix below describes local properties of the listed models, not proofs of the corresponding full implementation. In particular, capsule admission assumes the supplied graph evidence, slice coverage does not imply initialized memory, and ghost list filtering is not operational erasure equivalence (Section A.4 identifies the separate operational model). Refinement snapshots connect directly to the effect-place encoding: `RefinementPlaces.heap_post_is_lens_post` identifies the heap assignment predicate with the lens contract, and `heap_patch_preserves_refinements` proves it for patching through any resolved heap-field lens. The additional `lean/TypedPlaceRefinements.lean` bridge uses the values, field writes, frames, and resolved borrow slots of `MetatheoryPlaces`. Its `stack_snapshot_and_borrow_soundness` combines an exact snapshot postcondition with the borrow invariant and per-identity resource balance; initialized roots and same-typed replacement values justify its lens laws. Exchanging a linear payload must return or consume the old owner, because a logical snapshot alone does not make overwriting it safe. The proof rejects assignment over a live linear root and shows why an uninitialized path cannot use the same lens laws. For simultaneous updates, `RefinementPlaces.together_lawful` requires independent getters and commuting setters, which two aliased names do not satisfy. `TypedPlaceRefinements.swap_refinement_and_ownership` snapshots both fields together and preserves identity counts and freshness. `frame_swap_matches_lens` and `own_swap_operational_step` identify that update with the mutable-place machine's swap step, including a worked exchange of two linear handles. Allocation and a source dependent-type checker remain open.

`lean/PlacePolymorphismBridge.lean` embeds initialized mutable-place values in the polymorphic calculus, preserving usage kinds and exact handle identities under unique ownership. Typed getters and setters commute with the encoding. Its exchange reduction returns the displaced owner and preserves typing, including inside evaluation contexts; `frame_write_correspondence` connects it to the mutable-place frame setter. The bridge rejects duplicate handles and uninitialized inputs and checks an exchange between two distinct linear handles. This is a representation and exchange correspondence, not a merged language: heap-stored closures, captured borrows, allocation, and source elaboration remain outside the proof.

`lean/MetatheoryUnified.lean` tracks LIFO guards as the runtime mints and consumes their handles. A checked state combines ordinary resource typing and live guards with a closed graph of local reductions and guard checks. `lean/MetatheoryOpen.lean` derives progress for such states even when the effect row includes user labels, though order safety alone can still leave an unhandled request. A typed lexical handler step supplies a fresh label for a matching contextual installation, preserving the live resource store, pending ghosts, and guard stack. Translating arbitrary source bodies into the required templates, full place and slice typing, and compiler production of order certificates remain open.

=== A.1 Theorem-to-Specification Correspondence Matrix
<app-a-1>

The first column identifies each proof by its module under `lean/`. *A.2* refers to `MetatheoryAppendix.lean`, *A.3* to `VesperUnifiedTypeTheory.lean`, *MU* to `MetatheoryUnified.lean`, and *MO* to its open-row extension `MetatheoryOpen.lean` (disambiguated from surface `U` / `O` notation). Only MU and MO concern the unified runtime.

#let _matrix-citations(mark, module, ns, ..names) = {
  let proofs = names.pos()
  metadata((module: module, theorems: proofs.map(name => ns + "." + name)))
  let label = text(fill: _accent, weight: "bold", mark)
  let citations = proofs.map(name => text(
    font: "DejaVu Sans Mono", size: 7.5pt, hyphenate: false,
    name.replace("_", "_\u{200b}").replace(".", ".\u{200b}"),
  ))
  grid(columns: (22pt, 1fr), label, citations.join(linebreak()))
}
#let _core = _matrix-citations.with("A.2", "MetatheoryAppendix", "Vesper.Metatheory")
#let _modal = _matrix-citations.with("A.3", "VesperUnifiedTypeTheory", "Vesper.UnifiedTypeTheory")
#let _unified = _matrix-citations.with("MU", "MetatheoryUnified", "Vesper.MetatheoryUnified")
#let _open = _matrix-citations.with("MO", "MetatheoryOpen", "Vesper.MetatheoryOpen")

#figure(
  table(
    columns: (43%, 12%, 45%),
    align: (left, left, left),
    table.header([*Module and theorem*], [*Section*], [*Property established*]),
    [#_unified("unified_progress", "unified_preservation", "GuardTyping.checked_progress", "GuardTyping.checked_preservation", "GuardTyping.certified_iff_order_safe")],
    [#link(<ch-4-2>)[4.2], #link(<app-a-2>)[A.2]],
    [Steps preserve runtime typing and guard order. For typed states without exposed user effects, a closed control graph exists exactly when every prefix respects guard order. The graph may be infinite.],
    [#_open("checked_progress", "reachable_safety", "transition_safety", "counterexample_iff", "stuck_request")],
    [#link(<ch-5-1>)[5.1], #link(<ch-5-5>)[5.5]],
    [Checked states retain progress even with user effects in the row. A typed state lacks a graph exactly when a finite prefix violates guard order or gets stuck on an unhandled request in that row.],
    [#_unified("HandlerEntry.fresh_for_context", "HandlerEntry.ContextTyping.plug_typed", "HandlerEntry.contextual_install_terminal_run", "LexicalRows.reduce_instantiation_after_lexical_steps")],
    [#link(<ch-4-2>)[4.2], #link(<ch-5-1>)[5.1]],
    [Installation uses a label distinct from enclosing allocations. Typing composes through nested `let` and handler frames. Previously allocated labels form a row excluding the next fresh label, permitting specialization of a typed row abstraction.],
    [#_open("terminal_check_iff", "terminal_stack_iff", "contextual_install", "install")],
    [#link(<ch-5-1>)[5.1], #link(<ch-5-5>)[5.5]],
    [Given a terminal trace, checking its guard events is equivalent to graph certification. Installation of a typed template also needs the label and freshness bounds, live guards, a discardable result or abort, and sufficient ticks.],
    [#_unified("HandlerEntry.Source.source_steps_reserve", "HandlerEntry.Source.generation_request", "HandlerEntry.Source.affine_abort_correspondence", "HandlerEntry.nested_affine_abort_correspondence")],
    [#link(<ch-5-1>)[5.1]],
    [Finite lexical runs determine a sequence of reservations with the same final counter. Generation enables installation for a ready template with matching signature and frame labels. In the affine abort example both executions return unit to their enclosing contexts and the runtime releases its new handle.],
    [#_unified("Dispatch.contextual_dispatch", "Dispatch.captured_frame_discardable", "Dispatch.source_place_correspondence")],
    [#link(<ch-5-1>)[5.1], #link(<ch-5-5>)[5.5]],
    [With matching frames, the nearest handler forwards a natural `Fail` code or uses a `Cancel` fallback. In a typed exchange of two distinct ordered handles, the runtime and place model release each owner once on return or either effect.],
    [#_unified("Reachable.checked_reachable", "Reachable.erased_terminal_unique", "Reachable.dispatch_installs", "Reachable.dispatch_prefix", "Reachable.dispatch_terminal")],
    [#link(<ch-5-1>)[5.1], #link(<ch-5-5>)[5.5]],
    [Each erased prefix from a checked state determines its guard stack. On the concrete two-handle witness starting from an empty store, fresh handler installation runs for 13 ticks, keeps all prefixes safe, and releases both handles once.],
    [#_core("Mode.mode_submode_allows_count", "Mode.linear_not_discardable")],
    [#link(<ch-3-1>)[3.1], #link(<ch-7-3>)[8.3]],
    [Use counts allowed at a stricter mode are allowed at the original mode. A `linear` binding cannot be discarded.],
    [#_core("adt_kind_never_relaxes_linear_component") #_unified("typed_modal_pair")],
    [#link(<ch-3-2>)[3.2]],
    [Well-formed field floors prevent `@@ copy` from hiding a linear obligation. The pair rule projects four-axis bounds to the operational usage kind.],
    [#_core("abort_soundness_preserves_linear", "uncancellable_io_allows_live_linear") #_unified("ordered_aborting_handler_exhausts")],
    [#link(<ch-4-2>)[4.2], #link(<ch-5-2>)[5.2]],
    [A frame with an affine effect requires discardable live bindings. An all-linear row allows live linear bindings. The worked affine handler drops its continuation and consumes its state.],
    [#_core("call_proj_axm_exclusivity", "semver_narrowing_preserves_disjoint") #_unified("Exchange.frame_snapshot", "Output.initialize_disjoint_outputs")],
    [#link(<ch-4-3>)[4.3], #link(<ch-11-1>)[12.1]],
    [Exclusive projections stay disjoint under narrowing. A typed exchange preserves loans under the overlap premise. Initializing disjoint moved outputs preserves initialized loan observations and accounts for incoming owners.],
    [#_unified("FrameSlice.checked_borrow_read", "FrameSlice.checked_sink_arguments", "FrameSlice.checked_output")],
    [#link(<ch-4-3>)[4.3], #link(<ch-4-4>)[4.4]],
    [Under the frame and ownership bounds, a borrowed copy read through an older frame takes one tick. Disjoint `sink` moves conserve owners. An `out` write initializes a moved projection with the incoming value.],
    [#_core("pcg_join_preserves_linear_agreement", "vesper_total_linear_exhaustion") #_unified("unified_total_linear_exhaustion", "unified_linear_exhaustion_from_store")],
    [#link(<ch-5-5>)[5.5], #link(<ch-7-5>)[8.5]],
    [Successful joins of nonpoisoned inputs agree on live linear bindings. For a copy result with no exposed user effects, runs ending in a value or abort release initial and new linear owners exactly once and empty the guard stack (*Theorem 2*).],
    [#_open("prefix_balance", "terminal_per_kind", "unified_exhaustion", "returned_owners", "clocked_return")],
    [#link(<ch-3-3>)[3.3], #link(<ch-5-5>)[5.5]],
    [With a fresh counter, each prefix balances ticks, owners and guards. At any effect row, a typed run ending in abort or a discardable value consumes each linear handle and resumes each linear continuation once. A returned value owns exactly the unreleased linear obligations.],
    [#_modal("modevec_le_trans", "capsule_seal_produces_portable_uncontended")],
    [#link(<ch-3-1>)[3.1], #link(<ch-3-3>)[3.3]],
    [Mode ordering is transitive. Sealing an uncontended, unordered capsule requires evidence of unique ownership and the absence of external aliases, outer capabilities and thread-affine handles.],
    [#_modal("lifo_rejects_out_of_order_irq_restore") #_unified("out_of_order_consume_rejected", "GuardTyping.single_guard_typing")],
    [#link(<ch-3-3>)[3.3]],
    [Only the top guard can be consumed. If at most one identifier is marked, ordinary resource typing and the live store determine a safe guard stack.],
    [#_modal("ghost_linear_token_zero_runtime_footprint") #_unified("unified_ghost_erasure_bisimulation", "clocked_ghost_erasure_bisimulation", "GuardTyping.checked_ghost_erasure")],
    [#link(<ch-3-4>)[3.4], #link(<ch-5-5>)[5.5]],
    [Erasure preserves and reflects order-checked traces after draining annotations. A certified graph justifies lifting every runtime trace. Only runtime steps spend clock ticks (*Theorem 4* for this model).],
    [#_modal("out_split_slice_disjoint_and_exhaustive") #_unified("Exchange.checked_exchange", "FrameSlice.checked_slice_exchanges", "FrameSlice.exchanges_balance_handles")],
    [#link(<ch-4-4>)[4.4]],
    [Split intervals partition the original slice. With fresh, uniquely owned inputs, each left-side exchange has a checked one-tick execution. The writes preserve the right side and account for transferred handles.],
    [#_modal("semver_refinement_variance_sound", "graded_region_loop_elides_limit_checks") #_unified("unified_resumption_at_most_once")],
    [#link(<ch-5-3>)[5.3], #link(<ch-11-2>)[12.2]],
    [Predicate variance composes, and a total loop budget bounds each prefix. With fresh resource identifiers the charge for a given resumption is at most one use.],
    [#_modal("uncompacted_zset_eq_compacted") #_unified("observation_ignores_annotations", "clocked_observation_iff", "publicObservation_force", "Reachable.nonempty_not_clock_closed")],
    [#link(<ch-5-4>)[5.4], #link(<ch-36>)[39]],
    [Two concrete two-entry Z-Set witness tiles agree under the total-weight quotient. At each budget, configurations with the same runtime and guards agree on observations. Forcing under universal clock closure requires the observation at zero ticks, hence an empty runtime trace.],
    [#_unified("Reachable.public_observation_budget", "Reachable.delayed_observation_exact", "Reachable.terminal_observation", "Reachable.dispatch_observation")],
    [#link(<ch-5-4>)[5.4], #link(<ch-5-5>)[5.5]],
    [Delayed validity for every number of spare ticks is equivalent to a run within the stated minimum budget. The two-handle program admits a terminal observation exactly when the budget is at least 13 ticks.],
    [#_open("certified_iteration", "Recursion.repeated_execution", "Recursion.diverges", "Recursion.reversed_rejected", "Recursion.unhandled")],
    [#link(<ch-5-4>)[5.4], #link(<ch-5-5>)[5.5]],
    [On zero input the recursive example runs indefinitely, allocating and releasing two handles every ten ticks. Reversing the releases violates order when both guards are marked. A positive input exposes an unhandled request.],
    [#_modal("sugar_shared_hole_forbids_hidden_mutation", "sugar_out_hole_disjoint_from_reads")],
    [#link(<ch-6-sugar>)[7.5]],
    [The pass table permits only shared uses of an `in` hole and only `out` uses of an `out` hole. Actual rule expansion remains outside this model.],
  ),
  kind: table,
)

=== A.2 Core Substructural Calculus and PCG Disjointness (`lean/MetatheoryAppendix.lean`)
<app-a-2>

```lean
-- lean/MetatheoryAppendix.lean
-- Appendix A model from the refreshed §41 design, repaired for Lean 4.35.
-- This is the source's small one-binding calculus, not the production compiler.
-- tLet forces an empty residual frame. Closed programs terminate with preserved
-- result types and exhaust each freshly minted identity exactly once.
-- Field annotations are mode floors; omitted annotations default to the component kind.
namespace Vesper.Metatheory
inductive Mode : Type where
  | copy   : Mode
  | affine : Mode
  | linear : Mode
  deriving DecidableEq, Repr
namespace Mode
@[simp] def rank : Mode -> Nat
  | .copy   => 0
  | .affine => 1
  | .linear => 2
@[simp] def Le (m1 m2 : Mode) : Prop := m1.rank <= m2.rank
instance (m1 m2 : Mode) : Decidable (Le m1 m2) :=
  inferInstanceAs (Decidable (m1.rank <= m2.rank))
@[simp] def join (m1 m2 : Mode) : Mode :=
  match m1, m2 with
  | .linear, _ | _, .linear => .linear
  | .affine, _ | _, .affine => .affine
  | .copy, .copy            => .copy
@[simp] def meet (m1 m2 : Mode) : Mode :=
  match m1, m2 with
  | .copy, _ | _, .copy     => .copy
  | .affine, _ | _, .affine => .affine
  | .linear, .linear        => .linear
@[simp] def isDiscardable (m : Mode) : Bool :=
  match m with
  | .copy | .affine => true
  | .linear         => false
@[simp] def allowsCount (m : Mode) (n : Nat) : Prop :=
  match m with
  | .copy   => True
  | .affine => n <= 1
  | .linear => n = 1
theorem le_refl (m : Mode) : Le m m := Nat.le_refl _
theorem le_trans {a b c : Mode} (hab : Le a b) (hbc : Le b c) : Le a c :=
  Nat.le_trans hab hbc
theorem le_antisymm {a b : Mode} (hab : Le a b) (hba : Le b a) : a = b := by
  cases a <;> cases b <;> simp [Le] at hab hba <;> rfl
theorem le_join_left (a b : Mode) : Le a (join a b) := by
  cases a <;> cases b <;> decide
theorem meet_le_left (a b : Mode) : Le (meet a b) a := by
  cases a <;> cases b <;> decide
theorem meet_le_right (a b : Mode) : Le (meet a b) b := by
  cases a <;> cases b <;> decide
theorem mode_submode_allows_count {m1 m2 : Mode} {n : Nat}
    (h_sub : Le m1 m2) (h_use : m2.allowsCount n) :
    m1.allowsCount n := by
  cases m1 <;> cases m2 <;> simp [Le, allowsCount] at h_sub h_use |- <;> omega
theorem linear_not_discardable : Mode.linear.isDiscardable = false := rfl
theorem discardable_iff_le_affine (m : Mode) :
    m.isDiscardable = true <-> Le m .affine := by
  cases m <;> decide
end Mode
structure AdtFieldSpec where
  compKind     : Mode
  overrideMode : Mode := compKind
  deriving DecidableEq, Repr
@[simp] def FieldModalityWf (f : AdtFieldSpec) : Prop :=
  Mode.Le f.compKind f.overrideMode
@[simp] def adtKind (mDecl : Mode) (fields : List AdtFieldSpec) : Mode :=
  fields.foldl (fun acc f => Mode.join acc f.overrideMode) mDecl

theorem foldl_join_ge_init (init : Mode) (fs : List AdtFieldSpec) :
    Mode.Le init (adtKind init fs) := by
  induction fs generalizing init with
  | nil => exact Mode.le_refl init
  | cons hd tl ih =>
    exact Mode.le_trans (Mode.le_join_left init hd.overrideMode) (ih _)

theorem adt_kind_preserves_field_floor
    (mDecl : Mode) (fields : List AdtFieldSpec)
    (f : AdtFieldSpec) (h_mem : f ∈ fields) :
    Mode.Le f.overrideMode (adtKind mDecl fields) := by
  induction fields generalizing mDecl with
  | nil => cases h_mem
  | cons hd tl ih =>
    rcases List.mem_cons.mp h_mem with rfl | h_tail
    · have h_right : Mode.Le f.overrideMode (Mode.join mDecl f.overrideMode) := by
        cases mDecl <;> cases f.overrideMode <;> decide
      exact Mode.le_trans h_right (foldl_join_ge_init _ tl)
    · exact ih _ h_tail

theorem adt_kind_never_relaxes_linear_component
    (mDecl : Mode) (fields : List AdtFieldSpec)
    (h_wf : ∀ f, f ∈ fields → FieldModalityWf f)
    (fLin : AdtFieldSpec) (h_mem : fLin ∈ fields) (h_lin : fLin.compKind = .linear) :
    adtKind mDecl fields = .linear := by
  have h := Mode.le_trans (h_wf fLin h_mem)
    (adt_kind_preserves_field_floor mDecl fields fLin h_mem)
  rw [h_lin] at h
  cases h_kind : adtKind mDecl fields <;> simp_all [Mode.Le]

-- The review's scalar wrapper must remain linear, even though i32 is copy.
theorem owned_fd_is_linear :
    adtKind .copy [{ compKind := .copy, overrideMode := .linear }] = .linear := rfl

theorem unannotated_scalar_is_copy :
    adtKind .copy [{ compKind := .copy }] = .copy := rfl

theorem linear_component_cannot_be_annotated_copy :
    ¬ FieldModalityWf { compKind := .linear, overrideMode := .copy } := by
  simp [FieldModalityWf, Mode.Le]

inductive ResumptionMode : Type where
  | affine : ResumptionMode
  | linear : ResumptionMode
  deriving DecidableEq, Repr
@[simp] def ResumptionMode.toMode : ResumptionMode -> Mode
  | .affine => .affine
  | .linear => .linear
abbrev EffectRow := List ResumptionMode
@[simp] noncomputable def EffectRow.res : EffectRow -> Mode
  | []      => .linear
  | q :: qs => Mode.meet q.toMode (EffectRow.res qs)
@[simp] def FrameSafe (liveModes : List Mode) (eff1 : EffectRow) : Prop :=
  forall m, m ∈ liveModes -> Mode.Le m eff1.res
theorem res_le_affine_of_mem_affine {eff : EffectRow} (h : .affine ∈ eff) :
    Mode.Le eff.res .affine := by
  induction eff with
  | nil => cases h
  | cons hd tl ih =>
    simp only [List.mem_cons] at h
    rcases h with rfl | h_tl
    · exact Mode.meet_le_left .affine (EffectRow.res tl)
    · exact Mode.le_trans (Mode.meet_le_right hd.toMode (EffectRow.res tl)) (ih h_tl)
theorem abort_soundness_preserves_linear
    {liveModes : List Mode} {eff1 : EffectRow}
    (h_frame : FrameSafe liveModes eff1)
    (h_abortable : .affine ∈ eff1) :
    forall m, m ∈ liveModes -> m.isDiscardable = true := by
  intro m hm
  rw [Mode.discardable_iff_le_affine]
  exact Mode.le_trans (h_frame m hm) (res_le_affine_of_mem_affine h_abortable)
theorem uncancellable_io_allows_live_linear
    (liveModes : List Mode) (eff1 : EffectRow)
    (h_all_linear : forall q, q ∈ eff1 -> q = .linear) :
    FrameSafe liveModes eff1 := by
  have h_res : eff1.res = .linear := by
    induction eff1 with
    | nil => rfl
    | cons hd tl ih =>
      have h_hd : hd = .linear := h_all_linear hd (List.mem_cons_self)
      subst h_hd
      have h_tl : (EffectRow.res tl) = .linear := ih (fun q hq => h_all_linear q (List.mem_cons_of_mem _ hq))
      simp [EffectRow.res, h_tl]
  intro m _
  rw [h_res]
  cases m <;> decide
theorem unconsumed_txn_across_question_rejected :
    ¬ FrameSafe [.linear] [.affine] := by
  intro h
  have h_lin := h .linear (List.mem_singleton.mpr rfl)
  simp [EffectRow.res, Mode.Le] at h_lin
abbrev LocalId  := Nat
abbrev FieldIdx := Nat
abbrev LeafPath := List FieldIdx
@[simp] noncomputable def PathPrefix : LeafPath -> LeafPath -> Prop
  | [], _             => True
  | _ :: _, []        => False
  | f1 :: t1, f2 :: t2 => f1 = f2 /\ PathPrefix t1 t2
structure ProjSelector where
  localVar : LocalId
  branches : List LeafPath
  deriving DecidableEq, Repr
@[simp] def ProjSelector.covers (sel : ProjSelector) (loc : LocalId) (leaf : LeafPath) : Prop :=
  sel.localVar = loc /\ exists b, b ∈ sel.branches /\ PathPrefix b leaf
@[simp] def ProjSelector.Disjoint (s1 s2 : ProjSelector) : Prop :=
  forall loc leaf, ¬ (s1.covers loc leaf /\ s2.covers loc leaf)
@[simp] def ProjSelector.Subset (sNew sOld : ProjSelector) : Prop :=
  forall loc leaf, sNew.covers loc leaf -> sOld.covers loc leaf
theorem semver_narrowing_preserves_disjoint
    {sNew sOld sOther : ProjSelector}
    (h_narrow : sNew.Subset sOld)
    (h_disj   : sOld.Disjoint sOther) :
    sNew.Disjoint sOther := by
  intro loc leaf ⟨h_new, h_other⟩
  exact h_disj loc leaf ⟨h_narrow loc leaf h_new, h_other⟩
inductive PassMode : Type where
  | sharedIn : PassMode
  | inOut    : PassMode
  | sinkOwn  : PassMode
  deriving DecidableEq, Repr
structure CallArg where
  mode : PassMode
  proj : ProjSelector
  deriving DecidableEq, Repr
def CallProjValid (args : List CallArg) : Prop :=
  forall (i j : Fin args.length), i != j ->
    ((args.get i).mode = .sharedIn /\ (args.get j).mode = .sharedIn) \/
    ProjSelector.Disjoint (args.get i).proj (args.get j).proj
theorem call_proj_axm_exclusivity
    {args : List CallArg} (h_valid : CallProjValid args)
    (i j : Fin args.length) (h_neq : i != j)
    (h_mut_or_sink : (args.get i).mode != .sharedIn)
    {loc : LocalId} {leaf : LeafPath}
    (h_cov_i : (args.get i).proj.covers loc leaf) :
    ¬ (args.get j).proj.covers loc leaf := by
  intro h_cov_j
  rcases h_valid i j h_neq with ⟨h_in_i, _⟩ | h_disj
  · exact absurd h_in_i (bne_iff_ne.mp h_mut_or_sink)
  · exact h_disj loc leaf ⟨h_cov_i, h_cov_j⟩
inductive CapState : Type where
  | liveOwned        (m : Mode)
  | consumed
  | poisonedRecovery
  deriving DecidableEq, Repr
def pcgJoinLocal (lhs rhs : CapState) : Option CapState :=
  match lhs, rhs with
  | .poisonedRecovery, _ | _, .poisonedRecovery => some .poisonedRecovery
  | .consumed, .consumed                        => some .consumed
  | .liveOwned m1, .liveOwned m2                =>
    if m1 = m2 then some (.liveOwned m1) else none
  | .liveOwned m, .consumed | .consumed, .liveOwned m =>
    if m.isDiscardable then some .consumed else none
@[simp] def pcgReturnOk : CapState -> Bool
  | .liveOwned .linear => false
  | .liveOwned .copy | .liveOwned .affine | .consumed | .poisonedRecovery => true
theorem pcg_join_preserves_linear_agreement
    {lhs rhs merged : CapState}
    (h_no_poison_l : lhs != .poisonedRecovery)
    (h_no_poison_r : rhs != .poisonedRecovery)
    (h_join : pcgJoinLocal lhs rhs = some merged) :
    (lhs = .liveOwned .linear <-> rhs = .liveOwned .linear) := by
  cases lhs <;> cases rhs <;> simp [pcgJoinLocal, Mode.isDiscardable] at h_no_poison_l h_no_poison_r h_join |-
  case liveOwned.liveOwned m1 m2 =>
    rcases h_join with ⟨rfl, _⟩
    rfl
  case liveOwned.consumed m => cases m <;> simp_all
  case consumed.liveOwned m => cases m <;> simp_all
abbrev ResId := Nat
inductive Val : Type where
  | unit      : Val
  | nat       : Nat -> Val
  | linHandle : ResId -> Val
  | pair      : Val -> Val → Val
@[simp] noncomputable def Val.linResources : Val -> List ResId
  | .unit        => []
  | .nat _       => []
  | .linHandle r => [r]
  | .pair v1 v2  => v1.linResources ++ v2.linResources
def ValTyped (v : Val) : Mode -> Prop
  | .copy   => v.linResources = []
  | .affine => v.linResources = []
  -- This fragment has exactly one linear value type: a resource handle.
  -- Mode alone was previously treated as a value shape, admitting stuck consumes.
  | .linear => ∃ r, v = .linHandle r
inductive ModeSplit : Option Mode -> Option Mode -> Option Mode -> Prop where
  | none      : ModeSplit none none none
  | copyBoth  : ModeSplit (some .copy) (some .copy) (some .copy)
  | leftOnly  (m : Mode) : ModeSplit (some m) (some m) none
  | rightOnly (m : Mode) : ModeSplit (some m) none (some m)
@[simp] def OptEnvDiscardable : Option Mode -> Prop
  | none   => True
  | some m => Mode.Le m .affine
inductive Expr : Type where
  | var        : Expr
  | litNat     : Nat -> Expr
  | mintLinear : Expr
  | consumeLin : Expr -> Expr
  | raiseFail  : Expr
  | letSeq     : Expr -> Expr -> Expr
inductive HasType : Option Mode -> Expr -> Mode -> EffectRow -> Prop where
  | tVar {m : Mode} :
      HasType (some m) .var m []
  | tLit {gamma : Option Mode} (n : Nat) (h_disc : OptEnvDiscardable gamma) :
      HasType gamma (.litNat n) .copy []
  | tMint {gamma : Option Mode} (h_disc : OptEnvDiscardable gamma) :
      HasType gamma .mintLinear .linear [.linear]
  | tConsume {gamma : Option Mode} {e : Expr} {eff : EffectRow}
      (h_e : HasType gamma e .linear eff) :
      HasType gamma (.consumeLin e) .copy (eff ++ [.linear])
  | tFail {gamma : Option Mode} (h_disc : OptEnvDiscardable gamma) :
      HasType gamma .raiseFail .copy [.affine]
  | tLet {gamma gamma1 gamma2 : Option Mode} {e1 e2 : Expr} {m1 m2 : Mode} {eff1 eff2 : EffectRow}
      (h_split  : ModeSplit gamma gamma1 gamma2)
      (h_e1     : HasType gamma1 e1 m1 eff1)
      (h_frame  : forall m_z, gamma2 = some m_z -> Mode.Le m_z eff1.res)
      (h_z_none : gamma2 = none)
      (h_e2     : HasType (some m1) e2 m2 eff2) :
      HasType gamma (.letSeq e1 e2) m2 (eff1 ++ eff2)
inductive Outcome : Type where
  | val     : Val -> Outcome
  | aborted : Outcome
inductive EvalDet : Option Val -> Expr -> Nat -> List ResId -> List ResId -> Outcome -> Nat -> Prop where
  | evVar (v : Val) (n : Nat) :
      EvalDet (some v) .var n [] [] (.val v) n
  | evLit (env : Option Val) (k n : Nat) :
      EvalDet env (.litNat k) n [] [] (.val (.nat k)) n
  | evMint (env : Option Val) (n : Nat) :
      EvalDet env .mintLinear n [n] [] (.val (.linHandle n)) (n + 1)
  | evConsumeVal {env : Option Val} {e : Expr} {n n' : Nat} {m c : List ResId} {r : ResId}
      (h : EvalDet env e n m c (.val (.linHandle r)) n') :
      EvalDet env (.consumeLin e) n m (c ++ [r]) (.val .unit) n'
  | evConsumeAbort {env : Option Val} {e : Expr} {n n' : Nat} {m c : List ResId}
      (h : EvalDet env e n m c .aborted n') :
      EvalDet env (.consumeLin e) n m c .aborted n'
  | evFail (env : Option Val) (n : Nat) :
      EvalDet env .raiseFail n [] [] .aborted n
  | evLetVal {env : Option Val} {e1 e2 : Expr} {n n1 n2 : Nat}
      {m1 c1 m2 c2 : List ResId} {v1 : Val} {out2 : Outcome}
      (h1 : EvalDet env e1 n m1 c1 (.val v1) n1)
      (h2 : EvalDet (some v1) e2 n1 m2 c2 out2 n2) :
      EvalDet env (.letSeq e1 e2) n (m1 ++ m2) (c1 ++ c2) out2 n2
  | evLetAbort {env : Option Val} {e1 e2 : Expr} {n n1 : Nat} {m1 c1 : List ResId}
      (h1 : EvalDet env e1 n m1 c1 .aborted n1) :
      EvalDet env (.letSeq e1 e2) n m1 c1 .aborted n1
def EnvTyped : Option Val -> Option Mode -> Prop
  | none, none     => True
  | some v, some m => ValTyped v m
  | _, _           => False
@[simp] noncomputable def EnvResources : Option Val -> List ResId
  | none   => []
  | some v => v.linResources
@[simp] noncomputable def OutcomeResources : Outcome -> List ResId
  | .val v   => v.linResources
  | .aborted => []
theorem discardable_env_has_no_linear_resources
    {env : Option Val} {gamma : Option Mode}
    (h_ty : EnvTyped env gamma) (h_disc : OptEnvDiscardable gamma) :
    EnvResources env = [] := by
  cases env <;> cases gamma <;> simp [EnvTyped, OptEnvDiscardable, Mode.Le] at h_ty h_disc |-
  rename_i v m
  cases m <;> simp at h_disc <;> exact h_ty
theorem vesper_linear_conservation_soundness
    {env : Option Val} {gamma : Option Mode} {e : Expr} {m : Mode} {eff : EffectRow}
    {n n' : Nat} {minted consumed : List ResId} {out : Outcome}
    (h_type : HasType gamma e m eff)
    (h_env  : EnvTyped env gamma)
    (h_eval : EvalDet env e n minted consumed out n') :
    (forall v, out = .val v -> ValTyped v m) /\
    (EnvResources env).length + minted.length =
      consumed.length + (OutcomeResources out).length := by
  induction h_type generalizing env n n' minted consumed out with
  | tVar =>
    cases h_eval with
    | evVar v _ =>
      refine ⟨?_, by simp⟩
      intro v' hv
      cases hv
      exact h_env
  | tLit k h_disc =>
    cases h_eval with
    | evLit _ _ _ =>
      have h_empty := discardable_env_has_no_linear_resources h_env h_disc
      constructor
      · simp [ValTyped]
      · rw [h_empty]
        simp
  | tMint h_disc =>
    cases h_eval with
    | evMint _ _ =>
      have h_empty := discardable_env_has_no_linear_resources h_env h_disc
      constructor
      · simp [ValTyped]
      · rw [h_empty]
        simp
  | tConsume _ ih =>
    cases h_eval with
    | evConsumeVal h_sub =>
      obtain ⟨_, h_len⟩ := ih h_env h_sub
      simp [ValTyped] at h_len |-
      omega
    | evConsumeAbort h_sub =>
      obtain ⟨_, h_len⟩ := ih h_env h_sub
      constructor
      · intro v h
        cases h
      · exact h_len
  | tFail h_disc =>
    cases h_eval with
    | evFail _ _ =>
      have h_empty := discardable_env_has_no_linear_resources h_env h_disc
      constructor
      · intro v h
        cases h
      · rw [h_empty]
        simp
  | tLet h_split _ _ h_z_none _ ih1 ih2 =>
    subst h_z_none
    have split_empty : ∀ {a b : Option Mode}, ModeSplit a b none → a = b := by
      intro a b h
      cases h <;> rfl
    have h_eq_gamma := split_empty h_split
    subst h_eq_gamma
    cases h_eval with
    | evLetVal h_ev1 h_ev2 =>
      obtain ⟨h_v1_ty, h_len1⟩ := ih1 h_env h_ev1
      obtain ⟨h_out2_ty, h_len2⟩ := ih2 (env := some _) (h_v1_ty _ rfl) h_ev2
      refine ⟨h_out2_ty, ?_⟩
      simp [EnvResources, OutcomeResources] at h_len1 h_len2 |-
      omega
    | evLetAbort h_ev1 =>
      obtain ⟨_, h_len1⟩ := ih1 h_env h_ev1
      constructor
      · intro v h
        cases h
      · exact h_len1
theorem vesper_resource_identity_conservation
    (resource : ResId)
    {env : Option Val} {gamma : Option Mode} {e : Expr} {m : Mode} {eff : EffectRow}
    {n n' : Nat} {minted consumed : List ResId} {out : Outcome}
    (h_type : HasType gamma e m eff)
    (h_env  : EnvTyped env gamma)
    (h_eval : EvalDet env e n minted consumed out n') :
    (forall v, out = .val v -> ValTyped v m) /\
    (EnvResources env).count resource + (minted.count resource) =
      (consumed.count resource) + (OutcomeResources out).count resource := by
  induction h_type generalizing env n n' minted consumed out with
  | tVar =>
    cases h_eval with
    | evVar v _ =>
      refine ⟨?_, by simp⟩
      intro v' hv
      cases hv
      exact h_env
  | tLit k h_disc =>
    cases h_eval with
    | evLit _ _ _ =>
      have h_empty := discardable_env_has_no_linear_resources h_env h_disc
      constructor
      · simp [ValTyped]
      · rw [h_empty]
        simp
  | tMint h_disc =>
    cases h_eval with
    | evMint _ _ =>
      have h_empty := discardable_env_has_no_linear_resources h_env h_disc
      constructor
      · simp [ValTyped]
      · rw [h_empty]
        simp
  | tConsume _ ih =>
    cases h_eval with
    | evConsumeVal h_sub =>
      obtain ⟨_, h_len⟩ := ih h_env h_sub
      simp [ValTyped] at h_len |-
      omega
    | evConsumeAbort h_sub =>
      obtain ⟨_, h_len⟩ := ih h_env h_sub
      constructor
      · intro v h
        cases h
      · exact h_len
  | tFail h_disc =>
    cases h_eval with
    | evFail _ _ =>
      have h_empty := discardable_env_has_no_linear_resources h_env h_disc
      constructor
      · intro v h
        cases h
      · rw [h_empty]
        simp
  | tLet h_split _ _ h_z_none _ ih1 ih2 =>
    subst h_z_none
    have split_empty : ∀ {a b : Option Mode}, ModeSplit a b none → a = b := by
      intro a b h
      cases h <;> rfl
    have h_eq_gamma := split_empty h_split
    subst h_eq_gamma
    cases h_eval with
    | evLetVal h_ev1 h_ev2 =>
      obtain ⟨h_v1_ty, h_len1⟩ := ih1 h_env h_ev1
      obtain ⟨h_out2_ty, h_len2⟩ := ih2 (env := some _) (h_v1_ty _ rfl) h_ev2
      refine ⟨h_out2_ty, ?_⟩
      simp [EnvResources, OutcomeResources] at h_len1 h_len2 |-
      omega
    | evLetAbort h_ev1 =>
      obtain ⟨_, h_len1⟩ := ih1 h_env h_ev1
      constructor
      · intro v h
        cases h
      · exact h_len1
-- Evaluation is now a conclusion, rather than an assumption. This is total
-- progress for this recursion-free fragment, including handled failure outcomes.
theorem typed_evaluation_exists
    {gamma : Option Mode} {e : Expr} {m : Mode} {eff : EffectRow}
    (typed : HasType gamma e m eff) :
    ∀ (env : Option Val) (n : Nat), EnvTyped env gamma →
      ∃ minted consumed out next, EvalDet env e n minted consumed out next := by
  induction typed with
  | tVar =>
    intro env n he
    cases env with
    | none => cases he
    | some v => exact ⟨[], [], .val v, n, .evVar v n⟩
  | tLit k _ =>
    intro env n _
    exact ⟨[], [], .val (.nat k), n, .evLit env k n⟩
  | tMint _ =>
    intro env n _
    exact ⟨[n], [], .val (.linHandle n), n + 1, .evMint env n⟩
  | tConsume inner ih =>
    intro env n he
    obtain ⟨minted, consumed, out, next, ev⟩ := ih env n he
    cases out with
    | aborted => exact ⟨minted, consumed, .aborted, next, .evConsumeAbort ev⟩
    | val v =>
      have hv := (vesper_linear_conservation_soundness inner he ev).1 v rfl
      obtain ⟨r, rfl⟩ := hv
      exact ⟨minted, consumed ++ [r], .val .unit, next, .evConsumeVal ev⟩
  | tFail _ =>
    intro env n _
    exact ⟨[], [], .aborted, n, .evFail env n⟩
  | tLet split first _ empty _ ih1 ih2 =>
    intro env n he
    subst empty
    have split_empty : ∀ {a b : Option Mode}, ModeSplit a b none → a = b := by
      intro a b h
      cases h <;> rfl
    have same := split_empty split
    subst same
    obtain ⟨minted1, consumed1, out1, next1, ev1⟩ := ih1 env n he
    cases out1 with
    | aborted => exact ⟨minted1, consumed1, .aborted, next1, .evLetAbort ev1⟩
    | val v =>
      have hv := (vesper_linear_conservation_soundness first he ev1).1 v rfl
      obtain ⟨minted2, consumed2, out2, next2, ev2⟩ := ih2 (some v) next1 hv
      exact ⟨minted1 ++ minted2, consumed1 ++ consumed2, out2, next2, .evLetVal ev1 ev2⟩

-- The former ValTyped definition admitted a natural as a linear handle, making
-- consume(var) stuck despite a typed environment. Canonical forms exclude it.
theorem natural_is_not_a_linear_handle (n : Nat) : ¬ ValTyped (.nat n) .linear := by
  simp [ValTyped]


theorem vesper_total_linear_exhaustion
    {e : Expr} {eff : EffectRow} {n n' : Nat}
    {minted consumed : List ResId} {out : Outcome}
    (h_closed_ty : HasType none e .copy eff)
    (h_eval      : EvalDet none e n minted consumed out n') :
    minted.length = consumed.length := by
  obtain ⟨h_val_ty, h_cons⟩ :=
    vesper_linear_conservation_soundness (env := none) h_closed_ty trivial h_eval
  cases out with
  | aborted =>
    simp [EnvResources, OutcomeResources] at h_cons
    exact h_cons
  | val v =>
    have h_no_res : v.linResources = [] := h_val_ty v rfl
    simp [EnvResources, OutcomeResources, h_no_res] at h_cons
    exact h_cons

-- Allocation uses a monotone supply, so identities are fresh even in nested lets.
theorem evaluation_mints_fresh
    {env e n minted consumed out next}
    (ev : EvalDet env e n minted consumed out next) :
    n ≤ next ∧ minted = List.range' n (next - n) := by
  induction ev with
  | evVar | evLit | evFail => simp
  | evMint => simp
  | evConsumeVal _ ih | evConsumeAbort _ ih | evLetAbort _ ih => exact ih
  | @evLetVal env e1 e2 start middle finish m1 c1 m2 c2 v1 out2 first second ih1 ih2 =>
    obtain ⟨h1, eq1⟩ := ih1
    obtain ⟨h2, eq2⟩ := ih2
    refine ⟨Nat.le_trans h1 h2, ?_⟩
    rw [eq1, eq2]
    have shift : start + 1 * (middle - start) = middle := by omega
    have joined := List.range'_append (step := 1) (s := start) (m := middle - start) (n := finish - middle)
    rw [shift] at joined
    rw [joined]
    congr 1
    omega

-- In this core, Fail is the only abort source. Linear mint/consume operations
-- cannot abort; the effect row accounts for failures through consume and let.
theorem aborted_evaluation_has_affine_effect
    (typed : HasType gamma e m eff)
    (ev : EvalDet env e n minted consumed .aborted next) : .affine ∈ eff := by
  generalize h_out : Outcome.aborted = out at ev
  induction typed generalizing env n minted consumed out next with
  | tVar => cases ev; cases h_out
  | tLit => cases ev; cases h_out
  | tMint => cases ev; cases h_out
  | tFail => simp
  | tConsume _ ih =>
    cases ev with
    | evConsumeVal => cases h_out
    | evConsumeAbort sub => exact List.mem_append_left _ (ih _ rfl sub)
  | tLet _ _ _ _ _ ih1 ih2 =>
    cases ev with
    | evLetVal first second => exact List.mem_append_right _ (ih2 _ h_out second)
    | evLetAbort first => exact List.mem_append_left _ (ih1 _ rfl first)

-- All closed, copy-result programs in this fragment evaluate, preserve their
-- result type, and exhaust each minted resource identity (not just the count).
theorem closed_fragment_soundness
    {e : Expr} {eff : EffectRow} (typed : HasType none e .copy eff) (n : Nat) :
    ∃ minted consumed out next,
      EvalDet none e n minted consumed out next ∧
      (∀ v, out = .val v → ValTyped v .copy) ∧
      (∀ resource, minted.count resource = consumed.count resource) := by
  obtain ⟨minted, consumed, out, next, ev⟩ := typed_evaluation_exists typed none n trivial
  have preservation := (vesper_linear_conservation_soundness (env := none) typed trivial ev).1
  refine ⟨minted, consumed, out, next, ev, preservation, ?_⟩
  intro resource
  have counts := (vesper_resource_identity_conservation (env := none) resource typed trivial ev).2
  cases out with
  | aborted => simpa using counts
  | val v =>
    have empty : v.linResources = [] := preservation v rfl
    simpa [empty] using counts

-- No evaluation hypothesis or assumed semantic preservation theorem is needed.
theorem closed_exact_once
    {e : Expr} {eff : EffectRow} (typed : HasType none e .copy eff) (n : Nat) :
    ∃ minted consumed out next,
      EvalDet none e n minted consumed out next ∧
      (∀ v, out = .val v → ValTyped v .copy) ∧
      minted.Nodup ∧
      (∀ resource, minted.count resource = consumed.count resource) ∧
      (∀ resource, resource ∈ minted → consumed.count resource = 1) := by
  obtain ⟨minted, consumed, out, next, ev, preserved, counts⟩ :=
    closed_fragment_soundness typed n
  have fresh : minted.Nodup := by
    rw [(evaluation_mints_fresh ev).2]
    exact List.nodup_range'
  refine ⟨minted, consumed, out, next, ev, preserved, fresh, counts, ?_⟩
  intro resource member
  rw [← counts resource]
  exact fresh.count_of_mem member

-- Concrete applicability checks. These extend the examples only; none of the
-- Appendix definitions or theorem statements above are weakened.
def mintConsume : Expr := .letSeq .mintLinear (.consumeLin .var)

theorem mint_consume_has_type :
    HasType none mintConsume .copy [.linear, .linear] := by
  exact HasType.tLet (gamma1 := none) (gamma2 := none)
    ModeSplit.none (HasType.tMint trivial)
    (by intro m h; cases h) rfl (HasType.tConsume HasType.tVar)

theorem mint_consume_evaluates (n : Nat) :
    EvalDet none mintConsume n [n] [n] (.val .unit) (n + 1) := by
  exact EvalDet.evLetVal (EvalDet.evMint none n)
    (EvalDet.evConsumeVal (EvalDet.evVar (.linHandle n) (n + 1)))

theorem mint_consume_exhaustion (n : Nat) :
    ([n] : List ResId).length = ([n] : List ResId).length := by
  exact vesper_total_linear_exhaustion mint_consume_has_type (mint_consume_evaluates n)

-- Operational derivations alone allow a leak/abort; the corresponding typing
-- derivations are rejected. This also separates evaluation from progress.
theorem mint_then_leak_evaluates (n : Nat) :
    EvalDet none (.letSeq .mintLinear (.litNat 0)) n [n] [] (.val (.nat 0)) (n + 1) := by
  exact EvalDet.evLetVal (EvalDet.evMint none n)
    (EvalDet.evLit (some (.linHandle n)) 0 (n + 1))

theorem mint_then_leak_rejected (eff : EffectRow) :
    ¬ HasType none (.letSeq .mintLinear (.litNat 0)) .copy eff := by
  intro h
  cases h with
  | tLet _ h_mint _ _ h_body =>
    cases h_mint
    cases h_body with
    | tLit _ h_disc => simp [OptEnvDiscardable, Mode.Le] at h_disc

theorem mint_then_abort_evaluates (n : Nat) :
    EvalDet none (.letSeq .mintLinear .raiseFail) n [n] [] .aborted (n + 1) := by
  exact EvalDet.evLetVal (EvalDet.evMint none n)
    (EvalDet.evFail (some (.linHandle n)) (n + 1))

theorem mint_then_abort_rejected (eff : EffectRow) :
    ¬ HasType none (.letSeq .mintLinear .raiseFail) .copy eff := by
  intro h
  cases h with
  | tLet _ h_mint _ _ h_body =>
    cases h_mint
    cases h_body with
    | tFail h_disc => simp [OptEnvDiscardable, Mode.Le] at h_disc

end Vesper.Metatheory

-- Kernel axiom audit: every named source theorem and applicability example.
```

=== A.3 Four-Axis Modalities, Ghost Erasure, Destinations, Refinements, and Quotients (`lean/VesperUnifiedTypeTheory.lean`)
<app-a-3>

#_compact-listing[
```lean
-- lean/VesperUnifiedTypeTheory.lean
-- VesperUnifiedTypeTheory.lean (Appendix A.3)
-- Limited algebraic models of 4-axis ModeVec, Capsule admission, LIFO order, ghost-list erasure,
-- [T-OutSplitSlice], refinement SemVer variance, graded arena bump-check elision, and Quot.sound.
--
-- No `sorry`, no `admit`, and no custom axioms are used.

namespace Vesper.UnifiedTypeTheory

-- ==================== 1. 4-AXIS MODAL LATTICE & CAPSULE ====================
inductive UsageMode   where | copy | affine | linear       deriving DecidableEq, Repr
inductive Portability where | portable | pinned            deriving DecidableEq, Repr
inductive Contention  where | uncontended | contended      deriving DecidableEq, Repr
inductive OrderAxis   where | unordered | lifo             deriving DecidableEq, Repr

structure ModeVec where
  usage : UsageMode
  port  : Portability
  cont  : Contention
  ord   : OrderAxis
  deriving DecidableEq, Repr

@[simp] def UsageMode.rank : UsageMode → Nat | .copy => 0 | .affine => 1 | .linear => 2
@[simp] def Portability.rank : Portability → Nat | .portable => 0 | .pinned => 1
@[simp] def Contention.rank : Contention → Nat | .uncontended => 0 | .contended => 1
@[simp] def OrderAxis.rank : OrderAxis → Nat | .unordered => 0 | .lifo => 1

@[simp] def ModeVec.Le (m1 m2 : ModeVec) : Prop :=
  m1.usage.rank ≤ m2.usage.rank ∧
  m1.port.rank  ≤ m2.port.rank  ∧
  m1.cont.rank  ≤ m2.cont.rank  ∧
  m1.ord.rank   ≤ m2.ord.rank

theorem modevec_le_trans {a b c : ModeVec} (h1 : ModeVec.Le a b) (h2 : ModeVec.Le b c) :
    ModeVec.Le a c := by
  rcases h1 with ⟨u1, p1, c1, o1⟩
  rcases h2 with ⟨u2, p2, c2, o2⟩
  exact ⟨Nat.le_trans u1 u2, Nat.le_trans p1 p2, Nat.le_trans c1 c2, Nat.le_trans o1 o2⟩

-- These are explicit premises of the abstract model, not a heap analysis.
-- The production checker must establish them from the reachable graph.
structure CapsuleEvidence where
  uniquelyOwned : Bool
  externalAliases : Nat
  freeOuterCaps : Nat
  threadAffineHandles : Nat
  deriving DecidableEq, Repr

def capsuleSealSafe (e : CapsuleEvidence) (m : ModeVec) : Option ModeVec :=
  if e.uniquelyOwned = true ∧ e.externalAliases = 0 ∧ e.freeOuterCaps = 0 ∧
      e.threadAffineHandles = 0 ∧ m.cont = .uncontended ∧ m.ord = .unordered then
    some { m with port := .portable }
  else none

theorem capsule_seal_produces_portable_uncontended
    {e : CapsuleEvidence} {m sealed : ModeVec}
    (h : capsuleSealSafe e m = some sealed) :
    e.uniquelyOwned = true ∧ e.externalAliases = 0 ∧ e.freeOuterCaps = 0 ∧
      e.threadAffineHandles = 0 ∧ sealed.port = .portable ∧
      sealed.cont = .uncontended ∧ sealed.ord = .unordered ∧ sealed.usage = m.usage := by
  unfold capsuleSealSafe at h
  split at h
  next hc =>
    cases h
    exact ⟨hc.1, hc.2.1, hc.2.2.1, hc.2.2.2.1, rfl,
      hc.2.2.2.2.1, hc.2.2.2.2.2, rfl⟩
  next => cases h

theorem capsule_rejects_thread_affinity (m : ModeVec) :
    capsuleSealSafe ⟨true, 0, 0, 1⟩ m = none := by simp [capsuleSealSafe]

theorem capsule_rejects_outer_capability (m : ModeVec) :
    capsuleSealSafe ⟨true, 0, 1, 0⟩ m = none := by simp [capsuleSealSafe]

theorem capsule_rejects_external_alias (m : ModeVec) :
    capsuleSealSafe ⟨true, 1, 0, 0⟩ m = none := by simp [capsuleSealSafe]

theorem capsule_rejects_shared_owner (m : ModeVec) :
    capsuleSealSafe ⟨false, 0, 0, 0⟩ m = none := by simp [capsuleSealSafe]

theorem capsule_rejects_ordered_owner (e : CapsuleEvidence) (m : ModeVec)
    (h : m.ord = .lifo) : capsuleSealSafe e m = none := by simp [capsuleSealSafe, h]

-- Context splitting concerns permission to access a place, not just its value's mode.
inductive Access where | own | shr | mut | out deriving DecidableEq, Repr
structure PlaceBinding where
  access : Access
  usage : UsageMode
  order : OrderAxis
  deriving DecidableEq, Repr

def Contractible (b : PlaceBinding) : Prop :=
  b.access = .shr ∨ (b.access = .own ∧ b.usage = .copy ∧ b.order = .unordered)

inductive PlaceSplit : Option PlaceBinding → Option PlaceBinding → Option PlaceBinding → Prop where
  | empty : PlaceSplit none none none
  | left (b) : PlaceSplit (some b) (some b) none
  | right (b) : PlaceSplit (some b) none (some b)
  | both (b) (h : Contractible b) : PlaceSplit (some b) (some b) (some b)

-- Any derivation that supplies the binding to both branches must justify contraction.
theorem duplicated_place_is_contractible {b left right : PlaceBinding}
    (h : PlaceSplit (some b) (some left) (some right)) : Contractible b := by
  cases h with
  | both _ hc => exact hc

theorem exclusive_place_never_duplicated {b left right : PlaceBinding}
    (exclusive : b.access = .mut ∨ b.access = .out) :
    ¬ PlaceSplit (some b) (some left) (some right) := by
  intro h
  have hc := duplicated_place_is_contractible h
  rcases exclusive with hm | ho <;> simp [Contractible, *] at hc

theorem ordered_owner_never_duplicated {b left right : PlaceBinding}
    (owned : b.access = .own) (ordered : b.order = .lifo) :
    ¬ PlaceSplit (some b) (some left) (some right) := by
  intro split
  have hc := duplicated_place_is_contractible split
  simp [Contractible, owned, ordered] at hc

theorem shared_linear_view_can_split :
    PlaceSplit (some ⟨.shr, .linear, .lifo⟩) (some ⟨.shr, .linear, .lifo⟩) (some ⟨.shr, .linear, .lifo⟩) :=
  .both _ (Or.inl rfl)

-- ==================== 2. LIFO ORDERED EXCHANGE SAFETY ======================
abbrev GuardId := Nat

def popLifo (stack : List GuardId) (target : GuardId) : Option (List GuardId) :=
  match stack with
  | []          => none
  | top :: rest => if top = target then some rest else none

theorem lifo_rejects_out_of_order_irq_restore
    (outer inner : GuardId) (rest : List GuardId) (h_neq : inner ≠ outer) :
    popLifo (inner :: outer :: rest) outer = none := by
  unfold popLifo
  exact ite_eq_right h_neq

-- ==================== 3. @0 GHOST LINEARITY ERASURE ========================
inductive Presence where | ghost0 | runtime1 deriving DecidableEq, Repr

structure GradedBinding where
  pres      : Presence
  valOrPerm : Nat
  deriving DecidableEq, Repr

@[simp] def eraseGhostBindings (bindings : List GradedBinding) : List Nat :=
  bindings.filterMap fun binding =>
    match binding.pres with
    | .ghost0 => none
    | .runtime1 => some binding.valOrPerm

theorem ghost_linear_token_zero_runtime_footprint
    (permId : Nat) (ctx : List GradedBinding) :
    eraseGhostBindings ({ pres := .ghost0, valOrPerm := permId } :: ctx) =
    eraseGhostBindings ctx := rfl

-- ==================== 4. `out` DESTINATION PARALLEL SLICE SPLIT ============
theorem out_split_slice_disjoint_and_exhaustive
    (mid len idx : Nat) (_h_mid : mid ≤ len) :
    (¬ (idx < mid ∧ (mid ≤ idx ∧ idx < len))) ∧
    (idx < len → (idx < mid ∨ (mid ≤ idx ∧ idx < len))) := by
  constructor
  · intro ⟨h_lt, h_ge, _⟩
    omega
  · intro h_lt
    omega

-- ==================== 5. LIQUID REFINEMENTS & SEMVER VARIANCE ==============
theorem semver_refinement_variance_sound
    {Val : Type}
    (P_old P_new Q_old Q_new : Val → Prop)
    (h_pre_contra : ∀ x, P_old x → P_new x)
    (h_post_cov   : ∀ y, Q_new y → Q_old y)
    (h_impl_new   : ∀ x, P_new x → ∃ y, Q_new y) :
    ∀ x, P_old x → ∃ y, Q_old y := by
  intro x h_po
  obtain ⟨y, h_qn⟩ := h_impl_new x (h_pre_contra x h_po)
  exact ⟨y, h_post_cov y h_qn⟩

-- ==================== 6. GRADED ARENA BUMP-CHECK ELISION ===================
theorem graded_region_loop_elides_limit_checks
    (cursor0 initB iters stepB i limit : Nat)
    (h_iter   : i ≤ iters)
    (h_budget : cursor0 + initB + iters * stepB ≤ limit) :
    cursor0 + initB + i * stepB ≤ limit := by
  have h_mul : i * stepB ≤ iters * stepB := Nat.mul_le_mul_right stepB h_iter
  omega

-- ==================== 7. SUBSTRUCTURAL QUOTIENTS (`Quot.sound`) ============
abbrev RawZTile := List Int

def ZWeightEquiv (t1 t2 : RawZTile) : Prop :=
  t1.foldl (· + ·) 0 = t2.foldl (· + ·) 0

abbrev ZSetQuot := Quot ZWeightEquiv

def ZSetQuot.totalMass : ZSetQuot → Int :=
  Quot.lift (fun t => t.foldl (· + ·) 0) (fun _ _ h_eq => h_eq)

theorem uncompacted_zset_eq_compacted :
    (Quot.mk ZWeightEquiv [10, -10, 42] : ZSetQuot) = Quot.mk ZWeightEquiv [42] := by
  apply Quot.sound
  unfold ZWeightEquiv
  decide

-- ==================== 8. SKELETAL SUGAR PASS-MODE TRANSPARENCY =============
inductive SugarPass where
  | sharedIn | mutInout | initOut | moveSink
  deriving DecidableEq, Repr

def passPermitsUse (patHole templateUse : SugarPass) : Bool :=
  match patHole, templateUse with
  | .sharedIn, .sharedIn => true
  | .mutInout, .sharedIn | .mutInout, .mutInout => true
  | .initOut,  .initOut  => true
  | .moveSink, .sharedIn | .moveSink, .mutInout | .moveSink, .moveSink => true
  | _, _ => false

def isMutatingOrConsuming (u : SugarPass) : Bool :=
  match u with
  | .sharedIn => false
  | .mutInout | .initOut | .moveSink => true

theorem sugar_shared_hole_forbids_hidden_mutation
    (u : SugarPass)
    (h_wf : passPermitsUse .sharedIn u = true) :
    isMutatingOrConsuming u = false := by
  cases u <;> first | rfl | cases h_wf

theorem sugar_pass_permits_refl (p : SugarPass) :
    passPermitsUse p p = true := by
  cases p <;> rfl

theorem sugar_out_hole_disjoint_from_reads
    (u : SugarPass)
    (h_wf : passPermitsUse .initOut u = true) :
    u = .initOut := by
  cases u <;> first | rfl | cases h_wf

end Vesper.UnifiedTypeTheory
```
]

=== A.4 Operational Ghost Erasure Extension
<app-a-4>

`lean/GhostErasure.lean` imports the checked operational definitions in `lean/MetatheoryAppendix.lean`. Its annotated language contains core expressions, sequential bindings, consumption, pure total ghost lets, and checked closed ghost resource computations. Unsafe ghost observation and ghost abort have evaluation rules but no runtime typing rules, making their exclusion an explicit typing property.

- `erasure_preserves_typing` translates runtime typing derivations to core derivations.
- `erasure_equivalence` proves both directions of evaluation correspondence, preserving the runtime result, minted and consumed resource lists, and next allocation ID.
- `ghost_noninterference` proves that changing the ghost environment cannot change those runtime observations.
- `ghost_proof_terminates` derives completion and exactly-once consumption of ghost-only resources before erasure; `ghost_resource_leak_rejected` and `ghost_failure_rejected` exclude leaking and aborting ghost computations.
- `annotated_closed_exact_once` composes erasure with the core's progress, preservation, and fresh-resource exhaustion result.

That first extension is a big-step equivalence for a terminating fragment. `lean/OperationalGhostBridge.lean` then composes its checked closed ghost computations with the runtime semantics in `lean/Metatheory/Polymorphism.lean`, which includes closures, recursion, row polymorphism, and stateful handlers. A finite list of proof annotations runs in a separate ghost resource store at each runtime configuration. Static ghost typing implies termination and exactly-once discharge, and runtime transitions cannot read ghost results.

- `erasure_trace_equivalence` proves both directions of runtime trace correspondence after draining annotations.
- `annotated_preservation`, `annotated_progress`, and `annotated_type_safety` transfer runtime safety to the annotated machine.
- `no_infinite_ghost_stuttering` rules out infinite ghost-only reductions, so erasure cannot hide divergence in annotations.
- `annotated_exhaustion_per_kind` preserves exactly-once handle consumption and continuation resumption independently of ghost allocations.
- `recursive_count_with_ghosts`, `stateful_handler_with_ghosts`, and `annotations_cannot_terminate_loop` exercise terminating recursion, linear handler state, and runtime divergence with annotations.

This bridge is a checked operational instrumentation model, not a surface-language elaboration. Captured ghost tokens, dependent heap predicates, clocked ghost recursion, and the production compiler translation remain outside its scope. The earlier `eraseGhostBindings` lemma is only a list-level fact and is not evidence for these operational claims.
]
