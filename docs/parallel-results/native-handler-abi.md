# Native handler ABI (#586)

## Current contract `vesper.native.handler-abi/2`

The JIT and Linux x86-64 and AArch64 object emitters use the same
Cranelift lowering. A source function has one code address across handler
installations. The generic `exchange` fixture calls the same definition
under both `Swap[i64]` and `Swap[bool]`. Type arguments determine the
capabilities to pass at the call site. They create no extra code bodies.

Each value occupies a 64-bit word. A product word points to arena storage
in declaration order. An enum points to a tag and a payload pointer. The
payload uses the same layout as a product. A field write rebuilds its
path, preserving earlier copies. An `inout` local travels through a
shared word. The caller reads the word before checking for cancellation,
preserving writes on abort. A borrowed operation argument points to an
accessor and its live root slot. The accessor follows the current path
on each read and copies the parent records before a write. This keeps
earlier snapshots intact even when a clause writes after resumption.
A destructuring pattern retains the path to each field.
Closure records contain the code address followed by captured values.
When a function value gains effects, an adapter forwards only the
capabilities its original signature expects.
The ABI uses the platform calling convention.

| Generated function | Arguments in order |
|---|---|
| Source function | Runtime, capabilities, arguments |
| Closure | Runtime, closure record, capabilities, arguments |
| Handled body | Runtime, environment, installed capability |
| Operation clause | Runtime, environment, one-shot continuation, state, argument vector |
| Return clause | Runtime, environment, result, state |

Capabilities follow the declaration's canonical effect order. The
compiler resolves a captured lexical slot before looking for an ambient
effect instance. This keeps a generator's original evidence available
when a second handler for the same effect surrounds a poll. A handler
descriptor contains the body, environment, return clause, state flag,
initial state and counted table of operation clauses. An operation parks
the current fiber. A forwarding handler parks its own fiber while awaiting
the outer handler. A tail resumption transfers control to the driver loop.
A non-tail resumption keeps a distinct return point on the calling stack.
Abandonment cancels the parked frames and the unwind flag propagates to
the matching handler. The long-loop test exercises 100,000 tail resumptions.

Each clause activation receives a fresh one-shot token. Passing the
continuation to a generic helper packages that token in a closure with
shared code for its arity. The runtime checks for reuse and removes the
token when the clause exits. An expired token cannot name a later
activation, even if the runtime reuses the same stack.

The runtime lives in `vesper-fiber-abi` alongside the pinned fiber machinery.
Its imports are `vesper_handlers_handle`, `vesper_handlers_perform`,
`vesper_handlers_resume`, `vesper_handlers_tail_resume`,
`vesper_handlers_alloc`, and `vesper_handlers_fault`. Linked programs also
call `vesper_handlers_run(entry, copy, out)`. This creates a fresh runtime
for each invocation. Scalar entries take no arguments. A product entry
takes a leading output pointer and returns zero on success. Its generated
copier walks the arena records, selects the active variant for an enum
and stores leaves at native layout offsets
before releasing the arena. The C fixture checks this convention.

Build the matching static library with
`cargo +1.100.0 build --locked -p vesper-fiber-abi`. The compiler looks
for `libvesper_fiber_abi.a` beside its executable. Set
`VESPER_HANDLER_RUNTIME` to use a target-specific archive elsewhere.
The ordinary executable linker adds the archive only for an object with
the runtime entry import. Instrumented compilation, unsupported targets
and executable builds without an archive retain the general backend.
A runtime error never retries the program.

Standalone Stage 2 runs the same 22 fixtures through its portable WebAssembly
handler functions and continuation frames. The Wasm component has its own
runtime representation and requires no native archive. A non-tail handler
requires stable cells for borrowed operation arguments. All installations
of its effect agree on the argument convention, including handlers that
resume in tail position. A destructuring write first copies the product
so another binding can still read the previous value. The separate
serialized facts interface keeps its existing value-passing convention.

Before checking one-shot use, Stage 2 recognizes a pure helper whose
entire body tail-calls its linear continuation parameter. It forwards
literal operands or the remaining sink arguments once each, in order.
The portable compiler rejects escaping continuations.

## Measurements on Linux x86-64

The comparison uses the branch based on `ae16813fa`, Rust 1.100.0,
Cargo's `port-compiler` profile and an AMD EPYC 4344P. The JIT optimizes
generated code for speed. `code_size_against_the_specializing_path` sums
JIT function sizes and compares them with text sections emitted by the
general object backend, selected via the emission observer. Both measures
exclude the shared runtime.

| Fixture | ABI bytes | Specializing object bytes |
|---|---:|---:|
| `shared_function` | 1,464 | 185 |
| `runtime_closures` | 2,450 | 152 |
| `returned_closures` | 983 | 14 |
| `generic_record` | 1,538 | 27 |
| `inout_record` | 865 | 14 |
| `tuple_continuation` | 808 | 30 |
| `option_resume` | 1,055 | 14 |
| `wide_operation` | 1,304 | 14 |
| `borrowed_after_resume` | 685 | 68 |
| `borrowed_fields` | 1,143 | 14 |
| `write_after_resume` | 861 | 76 |
| `forward_resume` | 582 | 68 |
| `effect_instances` | 980 | 14 |
| `forwarded_abandon` | 848 | 14 |
| `nested_forwarding` | 2,459 | 264 |
| `resume_then_compute` | 1,161 | 128 |
| `shared_locals` | 696 | 14 |
| `stateful_counter` | 1,263 | 14 |
| `widened_function_value` | 805 | 38 |
| `deep_recursion` | 1,518 | Exceeded inline depth |
| `abort_through_handlers` | 1,436 | Exceeded inline depth |
| `unresumed` | 1,706 | Exceeded inline depth |
| `examples/checked_math` | 696 | 141 |
| `examples/closures` | 983 | 14 |
| `examples/counter` | 1,263 | 14 |
| `examples/fail` | 1,287 | 229 |
| `examples/fibonacci` | 963 | 360 |
| `examples/projections` | 352 | 34 |
| `examples/resumptions` | 1,161 | 128 |
| `examples/transaction` | 84 | 26 |

The runtime convention costs code space on small examples. It permits
recursive calls that exhaust the general backend's inline budget.
`measure_linked_handler_programs` reports one cold compile and link
after source checking, then a median over nine batches of repeated runs
after a warmup and an evaluator comparison. Each run includes runtime
creation, execution, result conversion and teardown.

| Fixture | Runs per batch | Compile and link | Median per run |
|---|---:|---:|---:|
| `shared_function` | 100 | 1.29 ms | 32.3 µs |
| `generic_record` | 100 | 1.33 ms | 21.9 µs |
| `deep_recursion` | 10 | 1.41 ms | 405 µs |

These times are descriptive samples from a shared build host. Non-tail
resumption depth still consumes stack, and arena storage lasts for one run.
The first-class native path accepts word-sized integers and Boolean
values, unit, functions, tuples, records and enums. The eight repository
examples exercise inherent methods, checked division, `?`, recursion,
closures, stateful handlers and resumption. Open effect rows, dynamic
containers and floating-point operations can still require the general
backend. The direct ABI API reports an `Unsupported` error for constructs
outside its lowering.

## Reproducing the checks

Build the runtime archive in the same profile as the test. The Linux
linkage test requires the archive and a C linker. Run it explicitly with
`--ignored` as shown below. The Native handler ABI workflow runs it on
Linux x86-64 and Arm64 runners. The separate cross-target test checks
the runtime import in each object without executing it.

On both Linux hosts, all 21 scalar fixtures built through `vesper build`,
contained the runtime entry symbol, and returned the evaluator's low byte
as their Linux exit status. The C caller checked the full nested product
derived from `generic_record`. The JIT compared full values for all 22
fixtures. The x86-64 host used the `port-compiler` profile. The AArch64
run used a 16-core Neoverse V2 VM (Google Cloud C4A, Ubuntu 24.04)
and the Cargo test profile with debug info and incremental builds off.
Each host passed all 103 tests across `native_handlers`,
`native_handler_loops`, `chapter5_contracts` and `for_sequences`, including
the manual timing test. Both executed the generated code directly.

The separate `self_host_wasm_backend::port_matches_rust` differential
exercised the serialized interface under four configurations. It found
zero discrepancies in 1,800 program and configuration pairs. The harness
classified 1,392 as identical, agreed on 148 error classes and used
40 sequence execution comparisons. For operations the Rust backend
refused, the port emitted 208 modules and refused 12 cases later in
lowering. The harness executed 327 of the matching modules and 52
Rust-refused cases. No input was unencodable or marked unported.
The standalone gate separately checks the compiler's internal argument
convention on the handler fixtures.

```text
cargo +1.100.0 build --locked -p vesper-fiber-abi
cargo +1.100.0 test --locked -p vesper-fiber-abi
cargo +1.100.0 test --locked -p vesper --test native_handlers --test native_handler_loops -- --nocapture
cargo +1.100.0 test --locked -p vesper --test native_handlers -- linked_handler_executables_match_the_evaluator --ignored
cargo +1.100.0 test --locked -p vesper --test native_handlers -- measure_linked_handler_programs --ignored --nocapture
cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- stage2_first_class_handler_corpus
cargo +1.100.0 test --locked -p vesper --profile port-compiler --test self_host_wasm_backend -- port_matches_rust --test-threads=1 --nocapture
```

## Historical report

The following measurements and implementation notes describe the original
backend at baseline `5a018bd`, removed in #1830. The current JIT integration
also exports `vesper_handlers_tail_resume`.

### What was built

A second native lowering, `vesper::native_handlers`, that compiles user
effects with resuming handlers and function values **once each** and passes
them at run time, instead of specializing them into every caller as
`vesper::native` does. Contract name: `vesper.native.handler-abi/1`. It is
additive: it uses native/fiber ABI v2 (`vesper-fiber-abi`) unchanged and adds
no IR operations.

- `src/native_handlers.rs`: public API (`jit`, `code_size`, `Run`,
  `CodeSize`, `HandlerAbiError {Unsupported, Invalid, Runtime}`) and the ABI
  description.
- `src/native_handlers/lower.rs`: source AST to Cranelift, one function per
  source function, closure body, handled body, return clause and operation
  clause.
- `src/native_handlers/runtime.rs`: the run-time side (fibers, handler
  records, continuations, arena) behind five `extern "C"` entry points.
- `tests/native_handlers.rs` and `tests/fixtures/native_handlers/*.ves`.

### The ABI (`vesper.native.handler-abi/1`)

- **Words.** Every value is one 64-bit word (`i64`, `u64`, `u32`, `u8`,
  `bool`, unit, function values).
- **Calls.** A source function `f(params) eff [E1..En]` is
  `extern "C" fn(rt, cap_1..cap_n, params..) -> word`. `rt` is the run-time
  context. There is one capability word per operation-carrying effect in the
  row, in canonical order (by effect name, then arguments). Capability-only
  effects (`Realtime`, `ConstTime`, ...) are erased, as in the wave-seven
  capability ABI. Row-polymorphic rows are rejected.
- **Capabilities.** A capability is the address of the handler record the
  enclosing `handle` installed. Records live until the run ends, so a stale
  capability faults instead of dangling.
- **Function values.** A function value is a pointer to a closure record,
  `[code, captures..]`. A call passes `(rt, record, caps.., args..)`. A source
  function used as a value gets a forwarding adapter record.
- **`handle`.** Generated code writes a descriptor (offsets 0 body, 8 env,
  16 return clause, 24 stateful, 32 initial state, 40 clause count, 48..
  clauses) and calls `vesper_handlers_handle(rt, desc)`. The body runs on a
  fresh fiber with a 16 MiB lazily reserved stack.
- **`perform`.** `vesper_handlers_perform(rt, cap, op, args, n)` parks the
  innermost running fiber with the request (up to 4 arguments).
- **Driving.** The `handle` that owns the fiber looks at each request:
  - if it is the owner's capability, the clause runs on the handler's stack
    with a one-shot continuation;
  - otherwise the request is forwarded outward (performed on the outer
    fiber) and the answer resumes the inner fiber.
- **`resume`.** `vesper_handlers_resume(rt, k, value, state)` returns the
  value of the rest of the `handle` (deep handlers). A second resume faults.
  A continuation that was never resumed is cancelled, which unwinds its fiber.
- **Unwinding.** `rt[0]` is the unwinding flag. Generated code checks it
  after every effectful call and returns at once while it is set. The fiber
  trampoline clears it when the cancelled fiber ends.
- **Faults.** `vesper_handlers_fault(rt, code)` records the fault: 1
  unhandled operation, 2 a `raise` resumed, 3 no `match` arm. The run
  reports it as `HandlerAbiError::Runtime`.

## Supported slice

The supported constructs are:

- scalar values and function values;
- checked arithmetic raising `Fail[ArithOverflow]`, plus `wrapping_*` builtins;
- `let`, `if`, `match` on literals, wildcards and bindings;
- assignment to locals;
- closures with captures, and closures returned from functions;
- direct and indirect calls;
- effect operations with up to 4 arguments;
- stateless and stateful (`state x = ..`) handlers, nested handlers, and
  forwarding;
- handlers that abort (never resume).

Everything else is rejected with `HandlerAbiError::Unsupported`, never
miscompiled. That covers aggregates (tuples, structs, enums), generic
functions, floats and strings, fields, indexing and `?`, constructor
patterns, `inout` parameters, row-polymorphic rows, more than 4 operation
arguments, and continuations captured by closures. There is no silent
fallback to the specializing backend.

## Checks

| Check | Result |
|---|---|
| `cargo test --test native_handlers` | 4 passed |
| `cargo +1.100.0 clippy --locked --all-targets -- -D warnings` (root package) | clean |
| `cargo fmt --all -- --check` | clean |
| `vesper fmt --check` on the new fixtures | canonical |

The full `cargo test --workspace --locked` was not run locally because of the
cloud disk allowance. CI runs it on Linux (Bazel), macOS AArch64 and Windows
x64.

### Differential tests (`fixtures_agree_with_the_evaluator`)

Each fixture is run by the evaluator and by the handler ABI, and the two
values must be equal. Each run must also have used at least one fiber.

| Fixture | Covers |
|---|---|
| `resume_then_compute` | resuming handler, computation after `resume` |
| `stateful_counter` | stateful handler |
| `nested_forwarding` | two handlers, inner body performs the outer effect (forwarded) |
| `abort_through_handlers` | `Fail` raised under an inner handler aborts through it |
| `unresumed` | clause returns without resuming; the fiber is cancelled |
| `shared_function` | one effectful function reached under two handlers |
| `deep_recursion` | 2000 nested frames each performing an operation |
| `returned_closures` | closures returned and composed at run time |
| `runtime_closures` | closure chosen at run time, passed to an effectful function |
| `widened_function_value` | a pure function passed where `fn .. eff [Ask]` is expected |
| `forwarded_abandon` | an outer handler abandons an operation forwarded through an inner one |
| `shared_locals` | a handled body assigns enclosing locals; clauses keep snapshots |
| `effect_instances` | `Tell[i64]` and `Tell[bool]` nested, operations with type arguments |

`effectful_functions_are_compiled_once` checks that `twice` in
`shared_function` is one compiled function, although it runs under two
handlers. `unsupported_programs_are_rejected_with_typed_errors` checks the
typed rejections.

### Code size against the specializing path

`code_size_against_the_specializing_path` prints this table. The corpus is
`examples/*.ves` plus the fixtures.

- **Handler ABI** is the sum of the compiled Cranelift function sizes. It
  excludes the Rust run-time (`runtime.rs`, shared by every program, about
  480 lines).
- **Specializing** is the `.text` size of `vesper::native::object`.

Both are x86-64 Linux, debug profile of the compiler; the code itself is
Cranelift `opt_level=none` in both.

| Program | Handler ABI bytes | Specializing bytes |
|---|---:|---:|
| examples/checked_math.ves | unsupported (constructor patterns) | 341 |
| examples/closures.ves | 884 | 566 |
| examples/counter.ves | 1099 | 464 |
| examples/fail.ves | unsupported (`?`) | 647 |
| examples/fibonacci.ves | 852 | 943 |
| examples/projections.ves | unsupported (aggregates) | 153 |
| examples/resumptions.ves | 998 | 360 |
| examples/transaction.ves | unsupported (aggregates) | 149 |
| abort_through_handlers | 1240 | unsupported (recursive closure specialization exceeds 64 inline frames) |
| deep_recursion | 1427 | unsupported (recursive closure specialization exceeds 64 inline frames) |
| effect_instances | 925 | 307 |
| forwarded_abandon | 796 | 70 |
| nested_forwarding | 2086 | 1272 |
| resume_then_compute | 998 | 360 |
| returned_closures | 884 | 566 |
| runtime_closures | 2152 | 4256 |
| shared_function | 1332 | 593 |
| shared_locals | 591 | 335 |
| stateful_counter | 1099 | 464 |
| unresumed | 1432 | unsupported (recursive effect specialization exceeds 64 inline frames) |
| widened_function_value | 785 | 248 |

There are three findings.

- **Small programs.** For small programs with one handler and one call site,
  specializing is 1.5–3.2× smaller, because the handler ABI pays for the
  descriptor, the fiber entry and the clause functions. (`forwarded_abandon`
  is the extreme, 796 against 70: specialization folds the abandoned
  operation away entirely.)
- **Several closures or call sites.** Where several closures reach several
  call sites, the handler ABI is smaller, because specialization duplicates
  each body per combination: `runtime_closures` is 2152 bytes against 4256.
  (`fibonacci` is also smaller, 852 against 943.)
- **Recursion through an effect or closure.** These programs do not compile
  on the specializing path at all (it bounds inlining at 64 frames), and
  compile and agree with the evaluator under the handler ABI.

## Decisions

- **Review fixes (Codex review of the first head).** Four findings, each
  now covered by a fixture above:
  - A function value used at a type with a wider effect row (the checker
    allows the weakening) is wrapped in a *widening adapter* record whose
    code receives the wider row and passes on only the capabilities the
    value takes.
  - Cancelling an inner fiber restores the enclosing `unwinding` state, so
    an outer handler that abandons a forwarded operation keeps unwinding
    past the inner `handle`.
  - A handled body shares the enclosing locals, as the evaluator's handled
    bodies share their slots. Assignments write through to a `cells`
    record (the last word of the environment), and the enclosing function
    reads them back when `handle` returns. Clauses still get the values as
    of installation.
  - An operation written with type arguments (`Tell::tell[i64](..)`) goes
    to the innermost handler of that instance, otherwise to the innermost
    handler of the effect, as the evaluator does.
  - Rows are also deduplicated: an inferred row can list one instance
    several times under the checker's internal labels, and that is one
    capability.

- **Deep handlers by nesting.** A clause's `resume` drives the rest of the
  `handle` on the handler's stack, so N resumed operations nest N `drive`
  frames. Hence the 16 MiB fiber stack (reserved with `MAP_NORESERVE` by
  `vesper-fiber-abi`, so unused pages cost nothing). Tail-resumptive clauses
  could avoid the nesting; that is not done.
- **Canonical row order.** The checker infers a closure's row where the
  closure is built, and the type written at its call site can list the same
  effects in another order. Ordering capabilities by effect instance makes
  the two agree. The checker's internal labels (`$latent:…`, `$fncap:…`,
  `$cap…`) are not source labels. A `$latent` label keeps only the label the
  program wrote.
- **Separate module, no `src/native.rs` hunk.** The specializing backend is
  untouched. The optional hunk that would make `vesper::native` fall back to
  this ABI on its "exceeds 64 inline frames" errors is left for after #576
  (Codex holds `src/native.rs`).
- **`unsafe`.** As in `src/native.rs`, this module calls JIT code and
  dereferences pointers that generated code passes back. The five entry
  points are `unsafe extern "C"` with a documented contract. They are
  reached only from code this lowering generated.
- **Source typing.** Linearity and one-shot use are enforced by the checker
  on the source. The run-time additionally faults on a second `resume`.
  Rust ownership in the run-time is not evidence that the source typing
  rules are implemented.

## Remaining gaps in ABI version 1

- Aggregates (tuples, structs, enums), generics, floats and strings, `?`,
  constructor patterns, `inout`, and row-polymorphic rows.
- Continuations stored in closures or escaping their clause (one-shot,
  second-class use only).
- JIT only: no object or executable emission under this ABI yet, and no
  linking with the specializing path's objects.
- No tail-resumption optimization; stack use grows with the number of
  resumed operations in one `handle`.
- Only x86-64 Linux was run locally. macOS AArch64 and Windows x64 are
  exercised by CI through `vesper-fiber-abi`'s ports.
