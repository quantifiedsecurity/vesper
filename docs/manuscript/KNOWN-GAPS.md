# Known gaps

The manuscript mixes proposed designs, implemented components and Lean 4
models. This file lists the gaps that remain between what the manuscript
describes and what the implementation and proofs establish. Each Lean model
proves properties of its stated fragment only; the warnings in the manuscript
mark these limits but do not close them.

[Appendix A](content.typ) and the Chapter 1 evidence table (Appendix A.1) name
the theorems that are checked and the assumptions they rely on. `aspect
manuscript verify` checks that cited declarations exist and pass the axiom
audit. It does not check that the prose claims match the proofs; reviewers
still compare stated claims and assumptions with the proofs by hand.

## Whole-language soundness

- The separate calculi (`MetatheoryAppendix`, `MetatheoryFull`,
  `Metatheory/Closures`, `Metatheory/Polymorphism`, `MetatheoryPlaces`) each
  prove progress, preservation and resource properties for their own model.
  They are not one proof of all features together, and none covers the native
  runtime.
- The `MetatheoryAppendix` fragment covers variables, literals, mint, consume,
  fail and let only: no higher-order functions, ADTs, heap, borrowing,
  handlers, recursion or ghost erasure.
- The heap-field lens, capsule admission, ghost, handler and place results
  are not integrated into a single calculus with dependent heap updates,
  graded effects, guarded proof recursion, quotients, ordered contexts,
  solver limits and SemVer, ABI and model-brand rules.
- `PlacePolymorphismBridge` does not merge heap-stored closures, captured
  borrows, allocation or source elaboration into either calculus.
- Correspondence between source programs and the Lean models is open
  wherever a proof scope names a gap.

## Part I: core language (Chapters 1–7)

**Modes and crossings.** The modal restriction and crossing proofs cover
decoded declarations, masks and signatures through the extracted transfer
functions. Parser correspondence, placement of the scope operations throughout
traversal, method resolution and the remaining crossings are not proved.
`ModalCoverage` models restriction propagation and crossing containment over a
declaration graph apart from the checker. `DecisionCorrespondence` proves that
the checker's extracted join keeps the facts of both inputs; the walk that
chooses the inputs is not covered there.

**Projections, modal closures, and destinations.** Separation is proved for
registered arguments through the emitted conflict scan. Still open: aligning
the scan's order pairs and conflict flags with checker state; registration and
release of loans from typed scrutinees; source elaboration and mechanized
correspondence for mutating (`inout`) and consuming (`sink`) lent closure
capture sets (`[T-LentAbs]`), boxed generic adapter captures (`E0324`), sparse
0-CFA caller-provided closure environments, and defunctionalized `lazy` enum
forcing with Schorr-Waite pointer reversal; proof that every receiver and
operand form enters the scan; deriving expression rows from the parser with
stable slot resolution, layout and access coverage; and relating every source loan and control-flow join to
actual byte offsets and machine bounds. One explicit mutable view can still
update two sibling fields. `LoanCoverage` models
element-range loans, subranges and a two-way join apart from the compiler.
`DecisionCorrespondence` covers the checker's extracted range tests; how it
finds the endpoints is open. `FunctionalBehavior`
proves facts about small models of capture scaling and destination holes,
written apart from the checker. Functions in
`@vesper/check-diagnostics` (lent capture sets, `E0324`, skew usage grades),
`@vesper/check-dyn` (type substitution for function objects) and
`@vesper/check-fip` (hole ages) state these rules with their own tests, and the
compiler calls none of them. The checker applies the usage rules to closures
that move a capture (`E0303`, `E0305`, `E0309`, `E0312`), refuses a generic
adapter that would let a lent callback leave its call (`E0324`), and refuses a
capability that leaves its handler (`E0403`). It declines some closures that
carry a capability out of a handler whose clause resumes; a package `check`
passes such a program and `run` and `build` refuse it
([#9108](https://github.com/robot-head/vesper/issues/9108)).
`vesper check` types `open_hole`, `try_open_hole`, `fill_ctor`, `fill_leaf` and
the `abandon` operations in a single-file module and in a package, with no hole
ages: a block's value and error hold no `linear` value, an `open_hole` or
`try_open_hole` body performs no effect but `Alloc`, and a `try_open_hole` body
captures no `linear` value. `vesper run` and `vesper build`, native and
`wasm32-wasip2`, execute the holes. In a package, `fill_ctor` of a constructor
another module declares needs the types of its fields imported and a type name
that only one module declares, and a module that declares or imports one of the
hole names uses no holes. A Wasm module that uses holes is unoptimized, and in
it a function resets the heap only when no argument can hold a hole or a
callback and it performs no effect but `Fail` and host effects. A `reuse_hole`
or `open_hole` body may capture a `Box` or a value that holds one; a native
build refuses one that captures any other value that owns memory (#9486).

**Closures in native builds.** A native build expands a closure in the function
that receives it, or, where it cannot, compiles a copy of that function with
the closure built in. It copies only a function without type parameters that
calls its function parameter or passes it on to such a function, and that holds
no closure or handler of its own. It does this for a closure literal written at
the call, or bound by a `let` that the call alone reads, where no `handle` or
closure separates the two and nothing writes a `copy` variable the closure
captures. A call through a local that a `let` binds to a function, and that
nothing else reads, counts as a call of that function. It refuses any other
call with a closure it cannot expand, such as a call through a function value,
or a generic function given a closure that captures a struct, and it refuses a
value that is a named function on one path and a closure on another. A function
that can call itself and takes a second function is not copied: it takes only a
lent closure that captures scalars it reads, with scalar arguments and result
and no effect (#9681).

`@vesper-std/core::fip` is a library arena of lazy catenable lists, separate
from `lazy` constructors.

For destination holes (`[T-HoleOpen]`, `[T-HoleFill]`, `[T-HoleLeaf]`,
`[T-Abandon]`), `LinearCorrespondence` proves that a walk which asks Stage 2's
extracted whole-use and debt checks about each hole operation accepts exactly
the traces that the hole model accepts, where no leaf value carries a hole.
Stage 2's native ownership walk calls those checks. Unproved: that the hole
operations consume and introduce the bindings that walk states by hand,
including one token collecting several holes through `abandon_more`; that the
ownership walk reaches every operation, in execution order; that the separate
walk of `vesper check` makes the same decisions; that no `linear` value leaves
a hole block and no leaf value carries a hole, which other type rules refuse;
the sorts and field types the operations are
checked against; and the release of what a failed block wrote.

**Lazy variants (Chapter 13).** The compiler lowers a `lazy` variant to a
strict one with a function for its body, and a `match` whose first arm names a
variant of the enum forces its scrutinee first, as do `if let`, `while let` and
`let else` with such a pattern. A force takes constant stack
where one lazy value is another's body, and where a body is a `match` of its
`!` child: that child is forced before the body runs, with the variants that
wait for it on a heap list, where Section 13.4 reverses pointers in place. A
body that forces a lazy value anywhere else recurses; one that instead returns
another lazy variant, whose body starts with that `match`, takes constant
stack. An owned scrutinee is
consumed. A place lent `inout`, and the operand of `match inout`, is forced by
moving the value out and writing the result back. A forcing match through a
shared borrow and a nested pattern of such an enum are refused.
There is no lock on the cell: the exclusive loan keeps other code out. An enum
with lazy variants cannot be `pub` or derive traits. A body may allocate, where
Section 13.4 admits only an empty or `Div` row.
[Issue 9491](https://github.com/robot-head/vesper/issues/9491) tracks these.

**Lent closures in Lean.** The extractor models a lent closure's captured
writes only where it can make the callback's environment explicit, and refuses
the closure otherwise. It refuses when a method that takes such a callback shares
its name with another function or a built-in mutator, when the call lends a
stored function value or a named function with a parameter that is not `in`, when
the call writes type arguments, when a closure uses a callback parameter of the
enclosing function, when a closure inside another closure would put a name the
outer closure captures into a record of several captures, and when the closure
binds a captured name again. Inside a `handle` body, it also refuses an abortable
call through a function value with `inout` parameters made outside that body. No
check proves in general that the module with explicit environments means what the
source means.

**`match inout` in Lean.** The extractor spells out an arm's writes as a
rebuild of the matched place when the arm ends, and refuses the module where
that could differ (§9.2): for example an arm that returns early, or one in a
function that declares an effect row. No check proves in general that the
rewritten module means what the source means.

**Scoped memory and worker access.** The Wasm access proofs assume correct
operands, stable descriptors and backing storage. Symbol decoding, selection
of calls and operands, local lifetime, allocation stability, and preservation
of access coverage and independence through each backend's layout, lowering
and scheduling are open.

**Handlers.** `HandlerGrades.General` relates direct and CPS evaluation with
captures, handler state and scheduler cancellation in its model; elaboration
of source handlers into that model is open. Source grade inference, full
dependent-heap calls and integration with linear handler state are open. The
handler-evidence slot model is proved; the actual allocation, aliasing and
unwind sequences on each target are not checked. The native prototype needs a
parking clock at each required depth.

**Refinements.** The Sundance checker handles direct, deterministic scalar
expressions and scalar loop invariants. General qualifier inference, the
translation to circuits and a proof of source encoding are open.
`CircuitTranslation`, `QualifierInference` and `SourceEncoding` model
bit-blasting, bounded qualifier inference and loop verification conditions,
apart from the shipped checker.

The refinement solver covers less than the logic of Section 4.5
([#9907](https://github.com/robot-head/vesper/issues/9907)). A `u128` or
`i128` term adds, subtracts, compares and applies bitwise operators, and has
no circuit for multiplication, division or remainder, so the checker declines
a refinement that needs one, or that writes a literal past `u64::MAX`. Its
proof budget leaves some true bounds undecided, among them some products of
two variables, and an undecided obligation is rejected. `vesper semver`
compares constant integer ranges itself, calls no solver and builds no witness
from a solver model.

**Strong updates.** `UpdateCorrespondence` assumes path accuracy,
authorization and value representation. Deriving those obligations from
dependent source calls and connecting permissions to the heap model are open.

**Ghost code.** Erasure is proved for checked annotations and closed,
terminating ghost computations. Proof that source checking establishes
relevance and termination, and that every backend preserves traces, is open.
Captured ghost tokens and dependent heap typing are outside the bridge, and
the instrumentation is not a source elaboration.

**Ordered contexts and capsules.** Source event emission, solver integration
and combined operational soundness for ordered (LIFO) contexts are open.
Capsule admission checks explicit evidence; deriving that evidence from a real
heap graph is open. Clock quotients: source elaboration and binding
certificates to implementation bodies are open.

**Linear exhaustion.** Stage 2 tracks declared linear types through records,
projections, closures and branches, and `LinearExhaustionBridge` models
indexed container extraction, latent closure/effect discharge, and a
PlaceIR-to-unified-trace bridge under explicit correspondence hypotheses.
Proving general container index analyses and discharging those execution
hypotheses for compiled binaries remain open.

**Grammar (Chapter 2).** The LL(2) checker and Lean parser proofs cover the
encoded productions. The full parser, general diagnostic formatting and
dispatch, and item recovery are not proved. Preservation of the exported
grammar tables through export and execution, and equivalence over the full
grammar including error recovery and contextual tokens, are open. Not every
manuscript example has a parser test.

**Generators (Chapters 5 and 8).** `GeneratorStateSafety`,
`GeneratorDelegation`, `GeneratorEffectTrace`, and `GeneratorOwnedPlaceIR`
prove frame fusion, slot and continuation clearing, delegation cursor
preservation, lawful-monad poll correspondence, and local root preservation
for their admitted fragments; general correspondence for all generator bodies
is open. Standalone Stage 2 lowers copy, affine, and linear item and capture
ADTs (`Option`, `Result`, `Box`, `[K-Adt]` field-floor records, and generic
`struct`/`enum` ADTs instantiated with copy, affine, or linear type
arguments), lowers deferred generator shells alongside `dyn Stream[T]`,
`Box[dyn Stream[T]]`, and Pact traits in one module, and lowers scalar
`ChunkSeq` operations in `verified-codegen`. Full type inference across
arbitrary unannotated generator bodies, non-scalar `ChunkSeq` lowering in
`verified-codegen`, suspension in remaining expression positions, and general
iterator loops remain open.

**Continuation fission (Chapter 6).** This chapter is a proposed extension.
`lean/ContinuationFission.lean` assumes installed loans and a correct terminal
acknowledgement from the I/O boundary. The grammar, production lowering,
hardware completion guarantees, detachment timing and quarantine admission
bounds are open.

**Macros (Chapter 7).** Forge checks mount grants and cached requests;
`AnvilIntegrationSafety` proves grant-table construction, host expansion
lifecycle transitions, and the unified authority boundary across builds,
macros, zero-authority editor invocations, and runtime execution, while
`ForgeCorrespondence` connects those bounds to the extracted invocation gate.
Macro provenance and FFI authority need further evidence.

## Part II: compiler, verification and packages (Chapters 8–12)

**Compiler pipeline and PlaceIR analyses (Chapter 8).** The shipped compiler
and tools (`//:vesper_shipped`, `@vesper/cli`) build and run without linking
`vesper-cranelift-sys` (which lives only in the manual oracle workspace
`tools/cranelift-oracles/cranelift-sys`). `OrderedContexts`,
`ResourceGrades`, `LinearExhaustionBridge`, and the generator proof modules
certify their modeled stack, grade, exhaustion, and poll-CFG fragments;
proving end-to-end refinement from the production `vesper-check-*` and
`vesper-place-ir` implementations to `HasType`, `CallProjValid`, `FrameSafe`,
and emitted machine code remains open.

**Extraction, semantic linearity, and transient sequences (Chapters 8–10, 13).**
`ArenaCorrespondence` compares extracted and modeled monads; relating general
extractor output—including defunctionalized `inout` callback lenses across
abortable rows, partial enum/slice prisms, and predicate-transformer adequacy
for fuelled stream loops—to accepted source programs is open.
Simuliris/`blaze` certificate replay in `lean/RewriteWitness.lean`, and the
unified multi-arity `Sek` representation of the built-in `ChunkSeq[T]` remain
open between the specification and the shipped self-hosted toolchain.
`@vesper-std/collections::sek` implements that tree as a library. Its
snapshot modes are two types: `LocalSnap` appends in place into a tail buffer
beside the tree, not into the tree's own blocks, and `SeqSnap` never writes a
shared block. Its `par_map`, `par_filter` and `par_reduce` split a snapshot by
index into at most eight parts, not by `split` and `concat` of the tree, and take
pure functions with no effect row. Also open are
per-effect handler lowering with
abortive stack hoppers, the classifier check against capability scope
extrusion in `sugar` expansions (`E0412`), a proof that the split index of a
`split_out` lies within the slice (an index out of range traps when the program
runs), a `par_reduce` span bound below the snapshot's whole length, a work bound
for the two halves of a `split_out` below twice the slice's length, grades for
`par_reduce` with a combining function that is not a closure literal or on a
snapshot that is not a parameter, grades for `fill` on an `inout` slice,
and parts of function-object coercion after monomorphization. The checker
copies a generic function that lowers a closure to `dyn` once for each list of
type arguments it is called with, and refuses the closure (`E0633`) where the
function has an effect-row parameter or a trait bound, or where a call's type
arguments are not written and cannot be read from a literal, a parameter, an
annotated `let`, the result of a function without type parameters, or the
annotation of the `let` that takes the result. `vesper run`, `vesper test` and
`vesper build` compile function objects written in a program's root module,
and refuse an object type that holds itself, as when a closure captures a
function object of its own signature. `vesper run` also refuses them in a
module with generators or `dyn Trait` objects. For lent closures
(`[T-LentAbs]`), the checker judges capture overlap by root binding rather than
by field path, and the explicit capture clause is not parsed. A generic adapter can hold a callback
lent to the function that builds it only in a single-file program, where the
struct is bound by a `let` and only its fields are used; a use of the adapter
itself is refused (`E0324`), and an adapter cannot hold a closure that
captures a handler capability. `vesper build` holds in a plain
`fn` struct field a closure that captures at most three words, each a number or
`bool` it only reads; a `Box[dyn Fn(..)]` field holds any closure.
`FunctionalBehavior` proves properties of
small models of `$sync` write-back, slice prisms, fuelled folds, case-of-case
token traces, chunk merge density and snapshot isolation. The models are written
apart from the compiler, so they do not show that an implementation matches
them. `@vesper/lean-extract` and `@vesper/sugar`
(`E0412`) hold functions for these rules that no compiler stage calls. A
`sugar` expansion is checked as source written in place, so the handler and
borrow rules apply to it under their own codes. `@vesper/ir-check` validates
ownership in the program as lowered (`E0410`). A native build re-checks linear
balance after the optimizer's rewrites (`E0414`, `@vesper/place-ir::balance`):
it refuses a program in which more functions fail to balance after the
rewrites than before. The re-check follows only values a function owns, so it
does not follow `in` and `inout` parameters, or the parameters of closure and
handler bodies. `vesper run`, `jit` and `emit` only forward scalar reads and
are not re-checked.
`@vesper/rewrite-cert` replays `VRWC\x01` certificate chains; no stage emits
one, and the bootstrap auditor refuses certificates
(`RewriteCheckerNotWired`). The sequential extractor model is not
proved to match the emitted Lean text in general. The input proof starts from
a parsed JSON tree; parsing the text, including duplicate keys, is outside
it. Dominance of definitions over uses and constructor field typing are not
checked. General translation of source bodies into handler templates is open.
Termination, extraction correctness, publication integration and native
executable correspondence need separate justification. A zero-`sorryAx`
count alone does not establish correctness.

**Code generation (Chapter 10).** The arena allocator evidence certifies one
exported implementation (`allocate_once`) against both linked targets. Open
obligations include local initialization and register preservation through
whole-graph lowering; producer dispatch, operand selection, request decoding,
nonzero coercions and translation to native code; storage and reload through
plan temporaries; the decoder, stack mapping and physical register assignment
during clause traversal; source inference and name registration for the
operator index; faithfulness of the scanner projection for all helper effects,
scanner termination and agreement with native instructions; the remaining
lexer branches, runtime slicing and parser dispatch; binding the optimizer and
lookups to the shipped binary; and proof that general lowering preserves
result, charge and alignment for all requests, including dynamic ones.
`ArenaLoweringModel` models SSA resolution, stack-base bounds and request
accounting apart from the native backend. `DecisionCorrespondence` compares the
backend's block-parameter collapse rule with it, and the frame rounding and value
homes of the RISC-V and bare-metal AArch64 encoder. The x86-64 and AArch64 native
backend's frame layout has its own proofs and is not compared with the model, and
neither is the model's request accounting.

**Guarded code-generation certificates.** Each RV64 scratch input still needs
a source trace satisfying the postcondition. Execution of the external stub
and the operating system is outside the proofs. For failing arithmetic rows on
AArch64 and x86-64 the proof decodes the branch from the abstract inputs, not
from executed flags. General correspondence with the compilers' emitted
images is open. `CodegenComposition` and `CodegenControlFlow` do not prove
lowering, discharge the invariant for compiler output, or cover calls, frame
layout, physical addresses, byte encodings or hardware semantics.

**Bootstrap and DDC.** The Stage 2 fixed point is checked; a full
Wheeler-style diverse double-compiling comparison is a design target. A Path B
that consumes `PlaceIr` or Lean definitions extracted by Stage 0 still trusts
the Stage 0 front end. Executable refinement for the actual compiler, and
coverage of all release artifacts, are open.

**Packages (Chapter 11).** The Loom closure and ceiling proofs cover the
emitted worklist and table decisions. Not verified: system lookup
construction, spelling order, system name syntax, external semver ordering,
input offsets, candidate and feature-table ordering, full root traversal,
scheduling and target resolution across packages, active graph construction,
diagnostic text and order, and native execution. The full launcher path for
cross-platform scripts is not verified. `CapabilityEffects` models a per-function
effect graph that has no matching code: the checker tests declared effect rows at
each call, `vesper publish` compares reported effects with `capability_ceiling`,
and the unused-capability lint takes one union over the whole package.

**Package registry (Chapter 11).** `vesper-fetch`
(`packages/vesper-tool-fetch`) reads a manifest's `[registries]`, verifies the
releases its registry dependencies can reach and writes them to a catalog, from
which `vesper resolve --catalog` selects and records a `releases` row per
package in `Loom.lock`. These parts of Chapter 11 are missing:

- On Windows the registry state directory of `vesper fetch` is protected only by
  its access control list: `@vesper/loom-tuf` checks no owner and no permissions
  there.
- On Windows `vesper fetch` can refuse an `https` registry whose root
  certificate the `ROOT` store does not hold yet, since Windows adds some roots
  only when asked through its chain APIs
  ([#10533](https://github.com/robot-head/vesper/issues/10533)).
- Nothing removes what `vesper fetch` keeps in the content store, which every
  workspace shares and which does not record who uses a blob; `vesper cas`
  maintains a store.
- `vesper fetch` accepts at most 32,768 delegated roles, which bounds the
  packages of one registry. It fetches only the roles of the packages it
  resolves, and reads the whole `targets.json` and snapshot, which list every
  package.
- Requests are HTTP/1.1, one at a time.
- A `releases` row records no builder receipt or `.olean` certificate digest,
  and no tool verifies either.
- A registry is written only by `@vesper/loom-publish`, a library that holds it
  in memory and signs with seeds its caller supplies, for tests.
  `@vesper/loom-replay` publishes into it from the upload alone: the compiler
  exports the interface `--as-published`, against the newest published release
  that meets each dependency, without backtracking. The caller may have the
  compiler run under `vesper-confine`, which on Linux keeps it off the network
  and, apart from what the run needs, off the file system. That is not the
  gVisor or microVM isolation of the design: the compiler shares the host's
  kernel, can read the system's directories and has no memory limit. A release
  whose interface the compiler cannot export is refused. It yanks a release
  by logging a new revision of its record, which carries no withdrawal reason and
  asks for no token; the library's caller is trusted. Nothing tombstones a release.
- `@vesper/loom-local` keeps such a registry in a directory and serves it over
  plain HTTP on the loopback address, with fixed public test seeds. It runs on
  Linux and macOS, takes one request at a time and confines the compiler on
  Linux; elsewhere it publishes only `--unconfined`. Its server takes uploads
  and yanks with the tokens of `@vesper/loom-auth`: a capability token bound to
  the client's key, and a proof of that key on every request. The identity
  provider is a test one whose seed is public, so the server authenticates
  nobody. It does not read a real provider's OIDC token or JWKS and does not do
  WebAuthn, its accounts and grants are lines in a file, and it remembers the
  proofs it has taken only while it runs. A yank's reason is kept beside the
  journal and is not in the log or the index. The directory commands `publish`
  and `yank` ask for no token.

Only `loom-local` uploads a package, and only to itself. For a package directory
`vesper publish` runs the
check, the SemVer gate over the package's interface, the SBOM and advisory
gates over a solution snapshot, the Lean replay gate and the builder quorum gate
over the archive's source tree. A signature that holds a constant expression is not written,
so a package that exports one cannot pass the gate after its first release. There is
no exchange with a real OIDC or WebAuthn provider, no `vesper login`, `yank`, `owner`
or `add` command, no hosted registry service and no `[L-RegPublish]`
implementation. `@vesper/loom-tuf`, `@vesper/loom-quorum`,
`@vesper/loom-admission` and `@vesper/tool-publish` have no Lean refinement
proofs.

**Compatibility (Chapter 12).** Source compatibility is separate from layout
and binary compatibility. Complete ABI contracts, model-brand transport and
full SemVer proof transport are open.

## Part III: runtime (Chapters 13–17)

**Fiber parking and I/O requests.** The park emitter proofs cover request
emission and byte-buffer copyback. Scalar writeback and execution, deriving
the live binding across lowering, response execution and native effects,
deriving the input invariants from earlier lowering, and connecting every
return, failure and cancellation edge to the scheduler's actual pending
operation, scope and owners are open.

**Cancellation and escrow.** The lookup and overlap proofs assume complete
alias rows. Complete capture and owner resolution through lowering, and the
invariant at every accepted suspension site (including aliases into mutable
state), are open. `ContinuationFissionWorkers` models suspension admission and escrow custody.
`DecisionCorrespondence` ties the checker's reaper capture conflict test to the
model's compatibility rule for known byte ranges.

**Fiber stacks.** The reservation and first-frame proofs hold under ABI,
symbol and caller-placement assumptions. Proof that the scheduler and drivers
supply those frames, leases and completions on every target is open.
`RuntimeFrames` models frame admission and completion leases.
`DecisionCorrespondence` covers the fiber runtime's stack plan, without the
larger Windows guard, and the timer wheel's handle generations; no I/O driver's
completion matching is covered.

**Systems requirements.** DMA cancellation and stack lifetime handling, region
escape and rewind safety, native-code isolation, snapshot transport teardown,
attestation and constant-time protections, and the remaining hardware,
alignment, SIMD, SMP and eBPF requirements are not implemented and verified.
The manuscript's warnings do not implement these controls.

## Parts IV–VII: tools and libraries

- Lint autofix verification is proposed. `projection_narrowing_preserves_disjointness`
  does not establish that a production autofix meets its subset premise.
- RDMA revocation and partition behavior, GPU backend fallbacks,
  deterministic floating point, UI targets, database latching and bounded
  stream state, migration alias handling and the other domain-specific
  constraints need design and tests.

## Publication

- Prose claims need owner review; the source checker validates only cited
  declaration signatures and replays cited proof artifacts.
- Illustrative code and crate or package references need an
  implementation-by-implementation audit.
- The bibliography needs a source-by-source check of links and claims.
- The publication checks validate structure, code preservation and cited
  proofs, not technical claims.
