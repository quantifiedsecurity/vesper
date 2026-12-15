# Lean extractor proof support (#593)

The #7362 follow-up started from `47507c691` and was reconciled with
`6a091156d`. The kernel checks total recursive equations on a restricted
source fragment. The executable tests cover six linked AArch64 symbols.
The general compiler theorem and all seven outstanding production contracts
remain open.

## Termination and recursive callbacks

Both extractors keep the guard and recursive call in one definition.
For a pure scalar function taking immutable `u64` arguments, the measured
argument can occur in any position. Its zero branch returns a scalar
expression. The other branch tail-calls the same function or a reciprocal
peer, replacing that argument with its wrapping predecessor. The proof
of `termination_by remaining.toNat` uses the branch condition to exclude
underflow. Both edges of the two-function cycle must use the same position.
The [counter proof](../../tests/fixtures/lean_extract/decreases.proofs.lean)
establishes addition for all words, including wraparound, and proves that
moving the measure to the last argument preserves the result.

The [recursive list and parity examples](../../tests/fixtures/lean_extract/recursion.ves)
exercise structural and mutual recursion. For the structural fold the match
scrutinee stays the original argument. Each recursive argument must be a
direct constructor field. Lean checks the resulting ordinary recursive
definition. The proof projection retains these measured equations in a
noncomputable section so it can pass the artifact audit.

The [callback proofs](../../tests/fixtures/lean_extract/recursive_callbacks.proofs.lean)
show that for every `n` and `fuel > n.toNat`, a pure forwarding call returns
42, a generic recursive callback returns its payload, and two labeled
`Fail[u64]` instances route the error to the left injection. A callback
stored locally captures the predecessor fuel and the distinct dictionaries.
Pure forwarding requires a direct call with all arguments used once in
order. Changing the label breaks the proof. A non-forwarding pure
higher-order use still receives a partial classification.

The same script defines an unbounded tail-call semantics using Lean's
`partial_fixpoint`. A step returns either an observable outcome or the next
state. `successful_run` proves that a successful companion evaluation
agrees with this semantics at any depth. `sufficient_fuel` proves equality
when each transfer decreases a natural rank and the initial rank is below
the fuel. Both theorems require the companion's zero and successor
equations. `callback_agreement` discharges them for the three generated
companions, including the exact failure injection. The proof projection
uses a noncomputable fixed point so the audit can reject unsafe recursive
declarations as usual. The choice of the transition for each source body
remains a manual correspondence.

Three boundaries matter for termination.

- The manuscript's decorated loop is proposed `std/verify` sugar. The source
  `while i > 0 invariant i <= n decreases i { i = wrapping_sub(i, 1); }`
  fails with E0142 before extraction. The ordinary loop lowers to a cyclic
  CFG. Its branch facts and invariant and measure proofs would need to
  survive translation to the recursive block parameters.
- An unguarded or nondecreasing edge cannot enter the measured fragment.
  Fuel proves partial correctness for a successful run. A Lean `partial def`
  is opaque in logic. Proving agreement for arbitrary recursive code needs
  a translation from each executable body to its steps and a proof that
  the steps simulate the generated code. The callback proof checks the
  companion against those steps, leaving that translation open.
- Higher-order functions that store or inspect a pure callback result need
  a representation of divergence at the function type. Assigning an
  arbitrary default on exhaustion would change the semantics.

## Combined contract and extraction paths

The [combined fixture](../../tests/fixtures/lean_extract/combined_contracts.ves)
updates a projected generic record field through `inout cell.{tag}`.
A handled linear `Counter` effect advances the state on success. Two
labeled failures carry `u64` and `bool`. The [proofs](../../tests/fixtures/lean_extract/combined_contracts.proofs.lean)
relate the original tag, return value and updated tag, distinguish the
error injections and supply both precondition witnesses. Removing the
write or incrementing by two breaks the proof. Both mutations pass
source checking. The `settle_total` theorem establishes the exact result
on both error exits and preservation of the generic payload on success
for every `n` and `fuel > n.toNat`.

Both front ends accept an unconstrained payload. For a direct field of
a live `inout` record, the packaged ownership checker distinguishes a
write to an ordinary Copy field from a move out of the record. It still
checks the right-hand side and reads the place. Overwriting a linear
payload, writing through a shared borrow and exceeding the projection
are refused. The record literal in a handler carries its instantiated
type. The native extractor also checks that adding Copy bounds leaves
both projections unchanged.

Stage 2 calls the Vesper extractor on checked lowering for both text and
verification reports. The historical hybrid swap was gated in #2289.
The differential checks both input encodings, both modules, omitted names,
totality and contracts against the Rust reference. The callback model
also traces a directly stored Copy parameter through a generator frame.

## From extracted functions to native instructions

The Logos sweep (`.aspect/logos-sweep.axl`, `_extract_aarch64_exports`)
compiles the production `inc` and `saturating_add_u64` declarations and
three mutable-state exports as an AArch64 library with the shipped
`vesper build --lib`, reads the five exported instruction lists from the
object (`.aspect/lib/elf-exports.axl`) and emits them as `def <name>_code`
beside the extracted model. The
[scalar decoder](../../tests/fixtures/lean_extract/aarch64.proofs.lean)
checks the result for arbitrary input words, scratch registers and carry.
The [memory decoder](../../tests/fixtures/lean_extract/state_exports.proofs.lean)
models a single valid aligned word exclusively borrowed at the incoming X0.
For `replace`, `add_if` and `guarded`, the observable pair is the return
register and the final word. The decoder checks the base on every access.
The guarded source call is inlined. Lean refutes a changed addition, a
lost store and a reversed guard. The decoders match the instruction
selection of the current Stage 2 backend: a change in the emitted words
fails the replay until the decoder is updated to the new selection.

With `ld.lld` beside `lean` the sweep links an executable ELF with no
unresolved imports, drops unused runtime sections and requires the same
five instruction lists in it as in the object. Without LLD the lists are read
from the relocatable object only. The reader rejects any export whose code
carries a relocation. The sweep (`_extract_advance_native`) also builds the
recursive `advance` of `decreases.ves` as an AArch64 library. Its object
carries an unresolved CALL26 relocation, so this proof requires LLD and reads
its code from the linked image only.
The [call semantics](../../tests/fixtures/lean_extract/advance_native.proofs.lean)
fetch from the linked symbol by relative PC and model the frame
allocation, the saved link register, BL, return and the branches. A frame
is one slot holding the caller's X30. For all `n`, accumulators, caller
frames, return addresses and initial Z flags, the model reaches the incoming
return address after `8 + 10 * n.toNat` steps with X0 equal to the
extracted `advance n acc`. LR and the caller's frame list are restored.
Replacing BL with a forward branch fails the specification for
`advance 1 41`. The proof assumes enough aligned, disjoint stack space.
It makes no claim that real machines can allocate a frame for each possible
64-bit counter value. Like the export decoders, it follows the current
instruction selection, so a codegen change that alters those words fails the
replay until the opcode tables are updated.

For this same symbol the IR encoder (`.aspect/lib/place-ir-blocks.axl`)
reads `vesper emit --emit ir` for the checked declaration. It serializes the
actual register IDs, source parameters, constants, binary operations,
branch targets, jump arguments, return and self-call. Other instructions,
fallible operations and different calling conventions are refused.
The [Lean interpreter](../../tests/fixtures/lean_extract/advance_ir.lean)
evaluates one traversal of the acyclic blocks. A suspended self-call can
only be forwarded to the return. Separate inductive relations define the
source rules and iteration of the IR. The [composition proof](../../tests/fixtures/lean_extract/advance_ir.proofs.lean)
proves equivalence of those relations for every input and result, relates
them to the extracted equation, and joins this with the linked trace.
A second encoding replaces wrapping addition by wrapping subtraction in
the actual IR. The transition from (1, 41) then fails the expected
recursive call to (0, 42).

The trust boundary includes the source checker, extraction and source-to-IR
mapping, compiler invocation, ELF and symbol reader, source-to-symbol
selection, the mapping to the hand-written source rules and IR vocabulary,
the AArch64 semantics, the Lean toolchain and artifact reader. The IR
projection is pre-optimization. The test compiles the same declaration
separately through the optimized export path. The concrete words and IR
agree on the result. There is no simulation proof for arbitrary typed Vesper steps,
each lowering pass, the linker, native effects, arbitrary memory, traps,
startup code, interrupts or hardware. Strict replay permits only
`propext`, `Classical.choice` and `Quot.sound`.

## Generated arithmetic rules

Every extracted module now contains the ordinary theorem
`Vesper.«$arith_simps»`. Its 52 rules cover the eight original arithmetic
and comparison rules per unsigned width, four upper bounds, four
`ofNat (toNat x)` round trips and twelve directed conversions between
`UInt8`, `UInt16`, `UInt32` and `UInt64`. The separate `Vesper.«$model_simps»`
bundle reduces both projections of a returned state pair and the
`ExceptT.run` observations of `pure` and `throw` over `Option`.
Lean's simplifier splits conjunction theorems into their component rules.

```lean
simp only [Vesper.«$arith_simps»] at *
omega
```

The arithmetic rules retain the machine modulus. In particular, unsigned
subtraction rewrites to `(2^width - b.toNat + a.toNat) % 2^width`, and
addition/multiplication retain their modulo as well. Dropping that modulo
requires a separate range argument. Existing pure and `Except` contract
proofs now use the named bundle. The division and remainder rules concern
Lean's total word operations. Vesper's runtime error checks still apply.

The emitter constructs both proposition and proof through the existing
structured Lean AST. Each component is proved by a fixed standard-library
lemma. `And.intro` joins the evidence. The reserved `$` name cannot collide
with an ordinary source function named `arith_simps`. No new Lean imports,
custom attribute initialization, tactic metaprograms or raw-source printer
escape were added. The ordinary theorem is checked during compilation and
kernel replay like other generated declarations.

## Validation

With Lean 4.35.0 on PATH, the extraction tests check both projections
and print the axiom dependencies of each fixture theorem. The CLI tests
replay the compiled artifact, check exact contract and witness signatures,
and reject a lost state update. The production verifier has a
[separate measurement](../maintenance/native-verifier-coverage.md).
Replaying the linked package proofs with `inventory-native-contracts`
checked 211 distinct theorem names, 15 extraction cases and 25 typed
production tests. These checks include hypotheses about the package
environment. Ordinary verification still needs to derive those hypotheses
and admit the corresponding transitions.

On the optimized native compiler the 20 Boolean integration tests
finished uncached in about three minutes with 100,000,000 evaluator
steps per test. The runner reported `native batch world limit` and
used the evaluator. It now avoids optimizing the entire IR on fallback
when the world exceeds the batch limits. This result covers the fallback.
It does not exercise JIT execution of that oversized world. The four
mixed-module and four uniform-sequence cases passed at the same budget.
Two recursive-invariant tests exhausted that budget. All four passed with
1,000,000,000 evaluator steps each and the original verifier budget of
4,096. These are separate limits.

Both input encodings matched all 206 test programs and mutations, including
74 matching refusals. Six fixtures produced byte-identical Lean with the
packaged CLI and native reference. The 19 extraction CLI tests, five
formatter proof tests, five Lean syntax comparisons and three native
verification CLI tests passed. Another 109 tests covered Lean extraction
and syntax, verified code generation, native batches, verifier hooks and
the test runner.

The first unsampled module comparison checked 511 worlds. It found three
mismatched sequence diagnostics and two unencodable packages. The five
packages now have pinned comparisons. The lowering path preserves method
names such as `try_copy_from` and `try_read_u64_le`. The checked-world
encoder preserves both words of a wide integer literal. This lets the
extractors compare their actual `i128` and `u128` refusals. Checking
individual structured functions also caught a truncated `[]` operator.
The assignment extractor now removes only trailing equals signs.

A sixth pinned package, `byte_literal_surface`, exposed a structured
function that treated raw bytes as Lean text. Both extraction paths now
refuse byte strings and byte-string patterns. Testing the packaged command
also caught a separate encoder error that emitted the symbol ID as a wide
integer. The source encoder now uses the Place IR literal tags. Checked
indexing of a Copy byte uses the same shared loan as `try_get`.
The separate source-lowering suite matched 242 files (1,475 functions)
with zero IR differences. It declined 38 files in world construction and
two during core typing. The 242 accepted files also matched on the Lean
lowering input and IR diagnostics.

The gate streams each checked world through both full reports and the
head, CFG, structured, closure and signature comparisons. It fails on
unencodable cases or different bytes, including a missing final newline.
The corpus is the common harness's cleanly checked worlds. It excludes
packages rejected by the Rust checker, including the CLI and driver
passes packages. The packaged CLI checks above run separately.

The unsampled comparison accepted 511 checked worlds with **zero
differences and zero unencodable inputs**. It counted 29 contracts, 210
matching refusals and 299 prefix checks. Two successful modules need a
function to supply their ambient callback monad, so their heads cannot
be checked in isolation. All 20 ordinary self-hosted tests passed. The
four ignored entries are timing workloads. The gate runs `abba_module`
separately for the full module.

The portable `lean-extract` flip gate **passed**. The six-round
`lean-module-encoded` ABBA measurement was **2.48×** the Rust time
(gate interval 2.40× to 2.53×). Each pair includes the Vesper path's
lifting, input encoding and module generation. The gate excludes corpus
loading from both sides. A concurrent repeat on the final source
reproduced all 511 comparisons and all 206 program and mutation results.
The timing is an observation for this shared machine and workload.
The gate decides parity on the tests and differential results.

Stage 2 lint reported no findings in four checked files and 21 partially
analyzed files. It declined `recursion.ves` with `lint recursive nominal
expansion unsupported`. Lean accepted the recursive declaration. The
historical hybrid timing is in `.aspect/rust-census.axl`. Native emission,
the LSP proof lens, Forge provenance and native proof replay still call
`lean::extract` or `lean::extract_report`. Removing the Rust extractor
requires a replacement for those typed APIs and an independent reference
for differential testing. Stage 2 already uses the Vesper implementation.

Bare `verify` in the reference binary launches the packaged verifier via
Wasmtime when `VESPER_STAGE2_CLI` points to `vesper-cli.wasm`. Without
that component the binary reports the verifier as unavailable. The WASI
CLI used here can emit Lean and check native contracts. Its standalone
Wasmtime host cannot spawn Lean for `verify --extract` and returns a
toolchain rejection. Use the native binary with pinned Lean for replay.
The configured-component test checks both a valid increment and a
mutant with the same postcondition that returns its argument. With the
component unset a separate test requires `unavailable`.

```sh
cargo +1.100.0 test --locked -p vesper --test lean_extract --test lean_ir_ast --test verify_extract_cli
cargo +1.100.0 test --locked -p vesper --release --test self_host_lean_extract decreasing_and_combined
cargo +1.100.0 test --locked -p vesper-lean-syntax --test differential
cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli --test format_proof_cli
cargo +1.100.0 test --locked -p vesper --test lean --test lean_literal_syntax --test lean_effect_ast --test highlight_lean --test verified_codegen_lean --test native_batch --test native_verifiers_cli -p vesper-cli-tests --test test_runner_cli -- --test-threads=1
aspect ci flip-gate -- lean-extract --portable --epochs 6
cargo +1.100.0 test --locked -p vesper --release --test self_host_check_lower_input -- --test-threads=1 --nocapture
vesper test packages/vesper-verify-source/integration/src/lib.ves --no-cache --fuel 100000000 --json
vesper test packages/vesper-verify-source/integration/src/mixed_modules.ves --no-cache --fuel 100000000 --json
vesper test packages/vesper-verify-source/integration/src/uniform_sequences.ves --no-cache --fuel 100000000 --json
vesper test packages/vesper-verify-source/integration/src/recursive_cycle_invariants.ves --no-cache --fuel 1000000000 --json
cargo +1.100.0 test --locked -p vesper --release --test self_host_checked_diagnostics -- checked_byte_index_is_a_shared_copy_read ownership_recognizes_shared_view_operands_of_sequence_builtins inout_copy_field_of_generic_record_preserves_ownership linear_fields_and_extra_arguments --test-threads=1
aspect ci inventory-native-contracts -- --refinements
aspect ci measure-verifier-coverage
```

## Single labeled Fail contract follow-up

Base: `d5ec6ff1`. Branch: `codex/extractor-labeled-fail-contracts`.

A function with one `Fail[E]` effect can now have a label on that effect.
For example, `fn choose(n: u64, reject: bool) -> u64 eff [stop: Fail[u64]]`
can use `ensures_choose(n: u64, reject: bool, result: u64) -> bool`. Calls to
`stop.raise(n)` use the existing explicit capability evidence; the contract
selects the same canonical Fail model already used for unlabeled effects.
With exactly one effect instance, this introduces no ambiguity about which
label supplies the evidence. This initial slice refused multiple instances;
the follow-up below adds their distinct tagged model.

The proposition constrains successful returns in `Except E`; recursive fuel
companions use `ExceptT E Option` and constrain successful `some (.ok result)`
observations. It does not constrain error payloads or guarantee success or
termination. Separate kernel-checked fixture theorems establish the concrete
`.error 13` and `.ok 42` observations, and a fuel induction establishes the
recursive contract. A labeled forwarding call and a source handler are also
covered. No runtime, effect evidence, ownership or admission rule changes.

All 14 extraction tests pass with Lean 4.35.0. The targeted end-to-end admission
test accepts the closed contract proof/input witness and rejects that proof
after the successful branch returns an incorrect value. Strict scoped Clippy,
workspace/fixture formatting, Bazel manifest synchronization and diff checks
pass. Additional commands for this slice:

```sh
VESPER_LEAN=/tmp/lean-4.35.0-linux/bin/lean cargo +stable test --locked --test lean_extract
VESPER_LEAN=/tmp/lean-4.35.0-linux/bin/lean cargo +stable test --locked --test verify_extract_cli labeled_fail_contract_admission
cargo +stable clippy --locked -p vesper --test lean_extract --test verify_extract_cli --no-deps -- -D warnings
target/debug/vesper fmt --check tests/fixtures/lean_extract/labeled_fail_contracts.ves
```

## Multiple Fail contract follow-up

The [multiple-Fail report](lean-extractor-multi-fail-contracts.md) records the
dependent follow-up: a right-associated error sum in row order, explicit
per-instance capability evidence, and kernel-checked pure/recursive contracts.
Labels with identical payload types remain distinguishable by their sum tags.
Open rows and non-Fail model monads remain unsupported.

## Remaining #593 work

The [earlier recursive-value report](lean-extractor-recursive-values.md)
covers stored and zero-argument effectful callbacks. The examples above
extend that result to polymorphic and labeled callbacks and pure
forwarding. A general solution still needs a semantics of divergence
through a higher-order argument, a proof that executable steps agree
with the fuel projection, and measures for cyclic control flow.
Unhandled operations outside the existing models and open rows need
typed models before contract admission. The executable proof boundary
is the six linked symbols above. General translation validation and
the [seven package contracts](../maintenance/native-verifier-corpus.md#the-seven-remaining-public-functions)
remain open.
