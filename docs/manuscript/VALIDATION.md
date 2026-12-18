# Manuscript publication checks

## Chapter 1 park return and byte-buffer copyback (#7802)

**Owner review requested** for the matrix, status and validation changes. With the import, input binding, target and capacity hypotheses in `buffer_copyback`, Lean checks the opened request, join allocation and reverse copy against their generated fuel equations. The proof tracks the original buffer, staging and returned value identifiers and the requested remaining capacity. The caller check rejects swapped copy operands and replacing the fresh join with the returned join. Scalar writeback, execution and scheduler handoff remain open.

The focused Lean 4.35.0 build and native `vesper proof-audit` replayed 8,615 declarations for 13 roots, including `park_returns` and `buffer_copyback`. The required dependency replay and manuscript controls passed in 45.2 seconds. Both audits allowed only `propext`, `Classical.choice` and `Quot.sound`. Repeat the integrated checks with `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`. The graph-home audit at `4161fab85` also passed for 20 roots and 108 required dependencies across 23,822 declarations.

The earlier chapter run at `54277aec8` passed in 57m29s with CLI SHA-256 `5a92b80d6becb47aa901b3fb900297f949afd2c84bc7da0df6a3413f2eec7f13`. Its 3,517 roots produced 31 reports with 70,656 entries (31,978 distinct), zero proof aliases and only the standard three axioms. It predates these changes. At `c48878c35`, Bazel built `//:cli_wasm` and `//:port_builder` including the Stage 2 rebuild. The composed CLI SHA-256 was `f19280aaff61fa84dbb341d0fa99cbf0645065dccecf4ea25b11b17b2a0b7d42`. Native self-hosting remains a separate check.

## Chapter 1 graph entry and request checks (#7802)

**Owner review requested** for the status, validation and evidence matrix edits. Focused kernel replay of `ArenaGraphBlocks` checked 25 new roots and 120 required dependencies across 23,486 declarations, with the three standard axioms and no markers. It covers a missing or zero count as well as positive bounded counts, the initial jump, predecessor and fresh block metadata and register capacity. The separate graph homes extraction passed optimized and unoptimized controls for field records, mixed placement paths, overflow and truncation. Repeat via `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`.

At the park request change (`7137edabc`), `vesper build --lib --lib-name vesper_native_lib --target x86_64-unknown-linux-gnu packages/vesper-native-lib -o /tmp/park.o` built 36 exports and 26,699,048 object bytes. `nm /tmp/park.o` included both `Body__emit_session_park` and `Body__park_request`. This establishes that the build includes the method. Runtime behavior still needs separate verification.

At `c48878c35`, `vesper fmt` and `vesper fmt --check` passed for the two changed Vesper files. Stage 2 `vesper lint FILE --json` returned partial coverage, 303 diagnostics in `body.ves` (none in `park_request` or `graph_homes`) and zero in `solve.ves`. No new suppressions. The manuscript test, Logos fixtures, automation policy against `origin/main`, scoped Clippy, handwritten Rust formatting, Bazel package query, Typst and qpdf checks passed. The 378-page draft is pending final publication checks.

## Chapter 1 production park request (#7802)

**Owner review requested** for the matrix and status edits. The projection now includes the actual `Body::park_request` called by `emit_session_park` and checks the return pair, branch arguments and staging call order. The CLI from `41bc68240` passed both optimized and `--no-opt` runs for the direct, scalar, empty copy, mixed word and byte, and missing local paths. Both emitted the same Lean and report. SHA-256 of the generated continuation module with its Std import was `6c7e218b891fc95f9cc0ccc5019c0e881413c0c8ec192fa6cdc756d3165a911c`.

The focused Lean 4.35.0 build compiled the generated module, transfer, resolver and session dependencies. Native `vesper proof-audit` replayed 8,571 declarations for 13 new roots with only `propext`, `Classical.choice` and `Quot.sound`. The kernel dependency check and manuscript controls passed in 28.1s. Reproduce in the integrated suite with `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`. The proof assumes valid input capacity, import and violation target and a live pre-preparation local in the buffered case. It covers the builder and returned source pointer through emission. It does not prove memory effects after native execution or the scheduler handoff.

The standalone Stage 2 gate on the earlier CLI builder from `41bc68240` passed all 140 tests with no ignored cases in 835.27s. Repeat with `cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- --test-threads=1 --nocapture` using the recorded native compiler and the composed builder.

## Chapter 1 nested graph extraction and earlier chapter replay (#7802)

**Owner review requested** for the evidence. The scalar extractor checks the production graph call and count forwarding and rejects a discarded count. The CLI from `41bc68240` passed optimized and unoptimized controls for the initial jump, predecessor and block order, cursor advance and missing count. The new emitted equations compiled. These checks do not prove general graph preservation.

At `f126466c2`, `vesper fmt` and `vesper fmt --check` passed on the two changed Vesper files. `vesper lint FILE --json` reported partial coverage with 304 findings in `body.ves` (none in `graph_blocks`) and none in `solve.ves`. `aspect manuscript test`, `aspect ci tests logos-sweep`, `aspect ci check-automation-policy -- --base origin/main`, the Bazel package query, scoped Clippy, handwritten Rust formatting, Typst and `qpdf --check` passed. The draft has 377 pages.

The earlier snapshot `a5ae740c5` completed `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER` in 59m21s with CLI SHA-256 `db49af1d894d6592433fa4163e2200f2588889e60176601f34657ee9ab642b3b`. The gate counted 3,349 theorems. Its 31 reports contained 69,114 entries (30,594 distinct), no proof aliases and only `propext`, `Classical.choice` and `Quot.sound`. Linked checks ran on x86-64 and emulated AArch64. This snapshot predates the latest graph and session changes.

## Chapter 1 buffered park emission (#7802)

**Owner review requested** for the new matrix row and records. The focused Lean 4.35.0 build imported the session and local resolver proofs from the same extraction as the copy proof. Native `vesper proof-audit` checked 8,357 declarations across `use_staged`, `local_stage` and `buffered_ready` with only the three standard axioms. The kernel dependency replay and manuscript controls passed in 40.4 seconds after syncing the scratch Loom sources. The earlier scratch run had passed replay but failed to find the new Loom matrix entries. The joint proof family has its own checked import closure. Run `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER` for the integrated audit. Establishing a live local binding at preparation and executing the emitted memory operations remain separate obligations.

`aspect manuscript test`, Logos sweep fixtures, the automation policy against `origin/main`, scoped Clippy, handwritten Rust formatting, the Bazel package query, Typst and `qpdf --check` passed. The 376-page PDF is a draft. No Vesper or Rust source changed since `0815e5f65`.

## Chapter 1 constructor replay after integration (#7802)

**Owner review requested** for the constructor, identifier and dependency evidence. The constructor extraction passed both controls. Isolated replay checked 17 roots, 92 dependencies and 23,203 declarations with only the standard three axioms and no markers. The `first_registers` result starts at initial construction. It does not establish preservation across the intervening graph operations. Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`.

After integrating `52984163b` in `71ec5c2d6`, `aspect manuscript test`, `aspect ci tests logos-sweep`, `aspect ci check-automation-policy -- --base origin/main`, the Bazel package query, scoped Clippy and handwritten Rust formatting passed. `vesper fmt` and `vesper fmt --check` passed on `packages/vesper-loom-calculus/src/solve.ves`. `vesper lint packages/vesper-loom-calculus/src/solve.ves --json` reported partial graph coverage, zero diagnostics and six existing suppressions. Typst and `qpdf --check` passed on a 376-page draft.

## Chapter 1 buffer emission and native build (#7802)

**Owner review requested** for the matrix and evidence. `copy_ready` derives non-wrapping loop arithmetic from the actual argument capacity. The session projection from the CLI built at `41bc68240` replayed 245 roots in two batches after correcting the required recursive dependencies to Lean's `$fuel._f` declarations. The native `vesper proof-audit` replayed 7,666 constants for the three new roots using only `propext`, `Quot.sound` and `Classical.choice`. Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`. No claim about native offsets or byte effects follows from builder agreement alone.

`bazel build //:vesper_shipped_compiler --jobs=1 --local_resources=cpu=1` at `a1d20ae1c` failed after 2,571 seconds in `object-batched`. The builder trap followed `memory.grow` failure in function 22 of the component's memory64 core (maximum 262144 pages). The earlier group flush change did not suffice. The host OOM kill counter was unchanged. Fresh self-hosting remains unverified.

## Chapter 1 register and intern projections (#7802)

**Owner review requested** for the evidence matrix, tracker and record. Focused `proof-audit` replay of `ArenaRegisters` covered 39 roots and 205 required dependencies (22,955 declarations). The `LookupProbeFuel` replay covered 11 new claims and a revised proof with 63 dependencies (15,812 declarations). Both used only the standard three axioms with no markers. Long identifiers still depend on hash, comparison and lowercase helper convergence. Repeat the integrated check with `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`.

At `0a7109a81`, `aspect manuscript test`, `aspect ci tests logos-sweep`, `aspect ci check-automation-policy -- --base origin/main`, Bazel package query, scoped Clippy and handwritten Rust formatting passed. No Rust or Vesper source changed since `41bc68240`. Typst compiled a 375-page draft and `qpdf --check` passed. Publication remains pending.

## Chapter 1 buffered copy extraction (#7802)

**Owner review requested** for evidence changes. `aspect manuscript test` passed with the composed CLI from `41bc68240` in the extraction harness. The optimized and unoptimized controls inspect the load and store offsets, width, flags, source, destination, and value linkage across both word boundaries. Altered continuation labels and a changed fuel classification must fail. The generated session module matched the previous CLI byte for byte (SHA-256 `891a1fe94bc6f52017f7085a66cd677c1070582cfb6cbde7739144796ac79e90`). These controls alone do not establish arbitrary-length or native execution correspondence.

## Chapter 1 staging operations (#7802)

**Owner review requested** for the matrix and evidence. Rebuilt the complete session proof group against the CLI431 extraction after generalizing store flags, retaining the existing trusted defaults. The two kernel replay batches passed 242 roots, including the five new staged operation roots, in 95s. The memory operations preserve live identifiers, block count and imported signatures. The staged request theorem still requires these facts for the whole intervening path. Repeat via `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`.

At `a5ae740c5` with CLI475 (`db49af1d894d6592433fa4163e2200f2588889e60176601f34657ee9ab642b3b`), `aspect manuscript bootstrap-evidence -- WASMTIME CLI LEAN WAL CORE WAC` passed in 39m03s. The report contains five replay entries and 3,154 theorems with only `propext`, `Classical.choice` and `Quot.sound`. This predates the new staging proofs.

## Chapter 1 extractor and native export regressions (#7802)

**Owner review requested** for the validation record. With `VESPER` set to compiler SHA-256 `7e9a5941ccfa246b341481745d9c8c823c10dad6b76a1e8bc2443568a7c88871`, `VESPER_CLI_WASM` set to CLI509 (`5a92b80d6becb47aa901b3fb900297f949afd2c84bc7da0df6a3413f2eec7f13`), `VESPER_LEAN` selecting Lean 4.35 and `WASMTIME_BIN` selecting Wasmtime, `cargo +1.100.0 test -j 1 --locked -p vesper-cli-tests --test verify_extract_cli --test native_export_cli -- --test-threads=1 --nocapture` passed 35 extraction tests in 301.56s and 9 export tests in 0.78s, with none ignored. This includes the scalar constant and class scan regressions. The executable under test depends on the individual test. Wasm fixtures use the composed CLI and direct commands use the native compiler.

Without `VESPER`, 19 direct tests failed. With the older local shipped executable (`68f93b878e437061be9969129d1f55a3a84d5968809fe0446189c68645cb5133`), 32 passed and three failed, including the proof store roundtrip. Those three passed with the identified compiler above. Neither binary establishes the current native rebuild.

## Chapter 1 preparation to emission (#7802)

**Owner review requested** for the matrix and evidence. Lean 4.35 with the CLI431 session extraction checked `ArenaPreparedCall.lean`. The two kernel replay batches passed 237 roots including all seven new declarations and their required dependencies. `aspect manuscript test` passed in 5.5s with checks that mutate the forwarded identity, unbuffered length, intervening builder effects and staging condition in the scalar caller. The source guard catches caller drift. Lean establishes preservation for both modes and composition of the two extracted helpers on the direct path. The local read and byte copy in the buffered caller, execution and memory validity remain open. Repeat integrated replay via `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`.

## Chapter 1 register declarations (#7802)

**Owner review requested** for the tracker and validation changes. CLI509 (`5a92b80d6becb47aa901b3fb900297f949afd2c84bc7da0df6a3413f2eec7f13`) passed the resume extraction and controls in 33.5s. The checks cover empty and mixed word, f32, f64 and i128 lanes, fresh identifiers, typed readback, initial cache sentinels and ordinary publication. A scratch export forcing the graph path built 1,718 functions in the native library and exposed `Body__declare_registers` in the symbol table. Repeat the controls through `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`. The general initialization proof is outstanding.

## Chapter 1 park dispatch (#7802)

**Owner review requested** for the matrix, tracker and evidence. The CLI431 session extraction passed replay of all 230 roots (128 and 102), including the dependency on the generated `session_park_emit_v2$fuel`. Native `vesper proof-audit` on the eight new `ArenaDispatch.lean` roots replayed 7,199 declarations with only `propext`, `Classical.choice` and `Quot.sound`. `park_ready` covers both buffer modes and all three response tests during emission. Establishing the initial conditions at all reachable call sites and executing the emitted instructions remain open.

At `28aaccb4f` with CLI414 (`e04ad95188ae2a1203477c4ea744e9d23068147cb32ba269971f08c7d8e21779`), `VESPER_AUDIT_REPORT=chapter.jsonl aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER` passed in 63m27s. The 31 reports contained 67,627 theorem entries including imports, 29,327 distinct names, zero proof aliases and the same three permitted axioms. This run predates the dispatch proof. Use the same command for integrated replay.

## Chapter 1 comparison and continuation (#7802)

**Owner review requested** for the matrix and evidence. With CLI431, replay of the 222 session roots initially rejected a misspelled dependency on `Turn`. After correcting the qualified name, both batches passed in 55.7s with the dependency enforced. `ArenaTurn.lean` covers a single branch and the sealed continuation. Repeat via `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`.

## Chapter 1 selecting existing destinations (#7802)

**Owner review requested** for the evidence changes. The CLI431 session replay passed 218 roots in two batches (128 and 90) including seven additional kernel-checked declarations and their required dependencies in `ArenaSelect.lean`. The branch preserves the other open targets and the value table. The seal keeps distinct pending rows intact. Repeat through `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`. The full chapter run started on `54277aec8` with CLI509 predates this selection proof.

## Chapter 1 register publication (#7802)

**Owner review requested** for the evidence matrix, tracker and validation changes. On the focused CLI431 extraction, `ArenaAssignment.lean` passed kernel replay over 34 roots and 22,464 declarations with 194 dependency checks, no markers and only `propext`, `Classical.choice` and `Quot.sound`. Repeat the combined replay through `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`. It covers field lookup, rejection, replay, declaration preservation, ordinary writes and readback. The final word and comparison results assume the selected planned path, zero word post, live operands, a permitted in-bounds scalar destination, three spare table entries and growth capacity. The integrated run and general handler reachability are outstanding.

## Chapter 1 response destinations (#7802)

**Owner review requested** for the matrix, tracker and validation changes. Lean 4.35 checked `ArenaDestinations.lean` against the CLI431 session extraction. Focused kernel replay passed both batches (128 and 83 roots) including all five new roots and their required dependencies. Repeat through `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`. The proof relates allocation in the executable and fuel computations for any initial builder with the stated headroom, including capacity and pending-parameter invariants. It leaves branch selection and scheduler execution open.

## Chapter 1 instruction result publication (#7802)

**Owner review requested** for the tracker and validation changes. The CLI431 resume extraction and controls passed in 41.8s. They check rejection of unplaced fields, cache-only replay, ordinary SSA assignment and a destination without a field home. A temporary export of `body::emit_body_words` in the scalar emitter library forced 1,717 functions on x86-64. Repeat the integrated controls with `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`. The control cases alone do not prove general publication or native correspondence.

CLI495 (`28c035552a73e2de8c36c362645d926e11b18a526f750790b2646c428e6b0b25`) passed the `verify_extract_cli` tests `constant_array_literals_follow_the_declared_element_types`, `lean_models_utf8_and_sequence_mutation` and `lean_report_exposes_the_checked_loop_companion_and_rejects_omitted_obligations` with Lean 4.35. These cover typed scalar constants, both class words, high bytes, empty and offset slices and user-defined method shadowing. This CLI predates the result publication change.

## Chapter 1 park request and response composition (#7802)

**Owner review requested** for the matrix and evidence. The focused session replay with CLI431 and `ArenaDelivery.lean` passed 206 roots across two batches. A separate `vesper proof-audit` of the second batch checked 78 roots and 6,963 declarations with kernel replay and only `propext`, `Classical.choice` and `Quot.sound`. Repeat through `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`. The proof tracks capacity through the actual request stores and call, then applies the response decoder. It stops before response-kind dispatch and assumes a valid initial builder and ABI.

## Chapter 1 response decoding (#7802)

**Owner review requested** for the response matrix and evidence. The CLI431 extraction with `ArenaDecode.lean` passed session replay of 198 roots, including 19 new theorems with required dependencies. The emitted response decoder retains the signal and evidence through guard checks. It produces valid SSA identifiers for the kind, value and base. Memory validity and runtime delivery require further work. Repeat with `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`. At `45dbd04e9` with CLI380 (`ce3bdf77ea65d3c756654474a8d0e3f5c5eea5d9d3c6e7a63af417ed4c7231d1`), the full chapter command passed in 68m28s with 31 reports, 60,789 entries, 28,041 distinct names, zero aliases and only `propext`, `Classical.choice` and `Quot.sound`. `aspect manuscript bootstrap-evidence -- WASMTIME CLI LEAN WAL CORE WAC` passed in 45m39s with CLI414 (`e04ad95188ae2a1203477c4ea744e9d23068147cb32ba269971f08c7d8e21779`) on the park-preparation snapshot. These full runs predate the response proof.

## Chapter 1 instruction headers (#7802)

**Owner review requested** for the matrix and evidence. The CLI431 operand controls and optimized/unoptimized parity passed. The focused `ArenaHeader.lean` replay audited 15 roots, 69 dependencies and 22,043 declarations with no markers and only `propext`, `Classical.choice` and `Quot.sound`. This covers arbitrary header bits and surrounding words, the cursor, source location clamping and both outcomes of the planned offset selection. The default emitter library build alone does not force all nested bodies. A scratch export of `body::emit_body_words` forced 1,716 functions including `Body::inst`, `operand_values`, `resolve_operands` and `read_inst_header`. The planner emitted 1,149. Repeat the integrated extraction, controls and replay with `aspect manuscript chapter-one` below. Type, layout and result publication obligations remain.

## Chapter 1 branch and seal replay (#7802)

**Owner review requested** for the control-flow matrix and evidence. `ArenaControl.lean` checked without warnings against the CLI431 emission. `aspect manuscript test` with the session replay checked 179 registered roots in two batches, including all 26 new declarations with required dependencies and permitted axioms. Repeat through `aspect manuscript chapter-one` as below. The proof derives an empty pending parameter list for a newly created guard destination, shows that predecessor registration preserves it, and follows the emitted side effect loop. Response load composition, branch outcomes at runtime and scheduler delivery remain open. A subsequent native compiler build received SIGKILL during hoisting under host memory pressure, before exercising the revised batch release.

## Chapter 1 operand resolution and linked encoders (#7802)

**Owner review requested** for the operand matrix, tracker and validation record. `ArenaResolve.lean` replay over the emitted CLI431 source passed 22 theorem checks, 114 required dependencies and 21,914 declarations without proof markers. The initial typed operands, needed live locals, space, layout and arm metadata remain premises. The two linked allocator encoders now name instruction encodings. With `import ArenaExtracted` followed by `ArenaArm.lean` and `ArenaX86.lean`, `lean -j1 -o Codes472.olean Codes472.lean` and `vesper proof-audit Codes472` over all 12 roots replayed 12,320 declarations. Both audits used only `propext`, `Classical.choice` and `Quot.sound`. Repeat with the integrated `aspect manuscript chapter-one` command below. At `29cfd7b47` that gate passed with CLI356 in 73m07s, with 31 audit reports, 60,353 theorem entries including imports, 27,723 distinct names, no proof aliases and the same permitted axioms. Final revalidation remains pending.

## Chapter 1 intermediate gates and native rebuild (#7802)

**Owner review requested** for these evidence changes. At `96c1f2813` with CLI SHA-256 `08ba0c1091fda76bf2136829a698071c73e81f0460b5c4faccfcb616f74dda83`, `VESPER_AUDIT_REPORT=chapter.jsonl aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER` passed in 76m04s. Its 29 reports contained 56,256 theorem entries (27,053 distinct names including imports), zero proof aliases and only `propext`, `Classical.choice` and `Quot.sound`. `aspect manuscript bootstrap-evidence -- WASMTIME CLI LEAN WAL CORE WAC` passed in 49m48s on `1ff1b0094` with CLI `ce3bdf77ea65d3c756654474a8d0e3f5c5eea5d9d3c6e7a63af417ed4c7231d1`. Neither run qualifies the final source.

`bazel build //:vesper_shipped_compiler --jobs=1` at `29cfd7b47` failed in the object-batched phase, with a guest allocator trap during SSA sealing. The revised batching closes the preceding group before a large plan. `vesper build --lib --lib-name vesper_native_lib --target x86_64-unknown-linux-gnu packages/vesper-native-lib -o /tmp/native.o` emitted 26,691,816 bytes with 36 exports. The shipped compiler lacks `vesper test`. In a scratch copy, lift both `lib.ves` test functions to file scope and return zero from `pub fn main() -> u64` only if both succeed. `vesper build packages/vesper-native-lib -o /tmp/batch-check` and `/tmp/batch-check` passed. The shipped compiler rebuild remains unverified.

## Chapter 1 request composition (#7802)

**Owner review requested** for the request matrix, tracker and validation changes. With the CLI431 emission described below, `ArenaRequest.lean` checked without diagnostics. The registered kernel replay checked 153 session roots and their required dependencies, including all 14 new roots. The native `vesper proof-audit` replay of the 25-root tail batch checked 6,635 declarations, using only `propext`, `Classical.choice` and `Quot.sound`. The 172 scalar and temporary roots passed their separate combined replay. Use `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER` to repeat the integrated checks. These focused replays preceded the later operand extraction changes. The first park-stage equation requires a writable builder, capacity, valid context and evidence and the imported signature. This does not establish the runtime link or the remaining two stages.

## Chapter 1 park emission and call results (#7802)

**Owner review requested** for the six matrix entries and evidence changes. Stage 2 and native-lib now share the park emitter in control-emit. CLI431 (`a15670d87ed7bfd6f82b9827d778780ce00af5583647d67fc51a557fafc75ee0`) reproduced equal optimized and unoptimized extraction and reports. Controls returned 42 for buffered and unbuffered preparation, park, identity and kind dispatch, invalid callees, direct stages, depth and wrap cases. `vesper build --lib --lib-name vesper_native_lib --target x86_64-unknown-linux-gnu packages/vesper-native-lib -o /tmp/session.o` emitted 26,682,496 bytes and 36 exports. Replay of the emitted session with `ArenaPark` and `ArenaInvoke` passed all 139 session roots and registered dependencies in batches of 128 and 11. Native proof audit replayed 6,567 declarations per batch with only `propext`, `Classical.choice` and `Quot.sound`. `aspect manuscript test` passed. Reproduce the combined gate with `aspect manuscript chapter-one` as below. The three stage premises, general runtime correspondence and scheduler obligations remain open.

## Chapter 1 scalar operand transport (#7802)

**Owner review requested** for the matrix and evidence changes. The emitted operand replay through `OpEnds.olean` and `lean --run Audit.lean` checked 26 roots, 21,762 constants and 170/170 requested dependencies. Kernel replay passed with no markers and only `propext`, `Classical.choice` and `Quot.sound`. The CLI356 optimized and unoptimized controls returned 42, covering receiver overrides, refresh-all, packet subtraction, unknown operands at both sites and malformed cases. Both native builds passed (1,147 and 187 functions). Reproduce the integrated checks with `aspect manuscript chapter-one` using the tool arguments below. Arbitrary-length read-all and read-listed paths assume local SSA for visited slots, unchanged source location, ordinary reads, typed effective values and positional and capacity bounds. Gap 10 remains partial.

## Chapter 1 bootstrap and standalone regression runs (#7802)

**Owner review requested** for this intermediate validation record. These runs
precede the shared session wrapper update and do not certify the final tree.

- `aspect manuscript bootstrap-evidence -- WASMTIME CLI LEAN WAL CORE WAC`
  passed in 51m09s on the source snapshot corresponding to `29cfd7b47`.
  The composed CLI hash was
  `94e11235366384feb465ba6a481001be75e8758b5fab4bba3ea57d24d1c6fbb8`.
  The receipt records 30 extraction digests and 2,747 theorem roots.
  The union of reported axioms was `propext`, `Quot.sound` and
  `Classical.choice`. Agreement on these extractions does not prove
  general compiler refinement.
- With `VESPER_STAGE2_SERIAL=1`, `VESPER_PORT_COMPILER` set to the earlier
  native build (SHA-256
  `7e9a5941ccfa246b341481745d9c8c823c10dad6b76a1e8bc2443568a7c88871`) and `VESPER_PORT_BUILDER` set to the port builder with SHA-256
  `d03129b663fe069b0e7287b5c268cc960262d6b22961e1d0bf31005220d68fca`,
  `cargo +1.100.0 test -j 2 --locked -p vesper-stage2-gate --test wasm_seed_package_io -- --test-threads=1 --nocapture`
  passed all 140 tests with none ignored (1,159.29 s). Both
  `VESPER_PORT_WASMTIME` and `WASMTIME_BIN` selected the same Wasmtime.
- With the same native compiler as `VESPER` and composed CLI
  `e04ad95188ae2a1203477c4ea744e9d23068147cb32ba269971f08c7d8e21779`
  as `VESPER_CLI_WASM`, `cargo +1.100.0 test -j 2 --locked -p vesper-cli-tests --test verify_extract_cli --test native_export_cli -- --test-threads=1`
  passed 35 extraction and 9 native export tests with none ignored.
- At `3eae202c6`, `vesper build --lib --lib-name vesper_loom_calculus --target x86_64-unknown-linux-gnu packages/vesper-loom-calculus -o /tmp/loom.o`
  built 12 exports (2,823,592 object bytes). The review PDF passed
  `qpdf --check` with 366 pages. This was an intermediate layout check.

## Chapter 1 park preparation and data addressing (#7802)

**Owner review requested** for the new matrix rows and review records.
The focused continuation extraction used composed CLI SHA-256
`2fc389c5743d4180b761c70c57107d8cdaf5808d12c653bdab58795994f4810f`.
Both optimized and unoptimized executions passed the unbuffered maximum
depth, buffered zero depth with negative offset, direct address and invalid
context controls. Both Lean and report products matched across modes.
The session dependency replay and native auditor checked 127 theorem roots
and 5,892 constants with only `propext`, `Classical.choice` and `Quot.sound`.
`aspect manuscript test` passed. Repeat the integrated extraction and replay
with `aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`.
These results assume builder capacity and a valid context operand. They
establish SSA construction, including the two loads whose results are
discarded. Memory validity and scheduler behavior remain separate obligations.

## Chapter 1 scalar plan index (#7802)

**Owner review requested** for the evidence matrix and both review records.
The actual body emitter now calls `plan_records` and `plan_offset`. The
focused continuation run with composed CLI
`2fc389c5743d4180b761c70c57107d8cdaf5808d12c653bdab58795994f4810f`
checked identical Lean and report output with and without optimization.
The executable controls exercise nonzero block and instruction origins,
offset zero, gaps, out-of-range keys and replacement. The focused kernel
replay of `ArenaRecords.lean` checked 22 theorem roots, 21,036 constants
and all 78 dependency checks. Only `propext`, `Quot.sound` and
`Classical.choice` occurred. To repeat in the full pipeline, run
`aspect manuscript chapter-one -- WASMTIME CLI LEAN TYPST VESPER`.
The updated CLI built with `bazel build //:cli_wasm //:vesper-port-builder.wasm`
(SHA-256 `e04ad95188ae2a1203477c4ea744e9d23068147cb32ba269971f08c7d8e21779`).
`vesper fmt --check packages/vesper-codegen-scalar/src/body.ves` passed.
`vesper lint packages/vesper-codegen-scalar/src/body.ves --json` returned
partial coverage, 100 diagnostics and zero remaining denials. The full
pipeline on this revision, caller invariants and native code correspondence
remain unverified.

## Chapter 1 session entry and record readback (#7802)

**Owner review requested** for the matrix and review records.
Using the composed CLI with SHA-256
`ce3bdf77ea65d3c756654474a8d0e3f5c5eea5d9d3c6e7a63af417ed4c7231d1`,
the continuation controls from
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
passed with and without optimization. They include the two consecutive
failures, wraparound at the largest index, a scalar return and the
zero inserted after an aggregate copy. Focused dependency and native
replay passed on 111 session theorems and 5,465 constants. Only
`propext`, `Classical.choice` and `Quot.sound` occurred.

`vesper build --lib --lib-name vesper_native_lib --target x86_64-unknown-linux-gnu packages/vesper-native-lib -o /tmp/session.o`
produced 26,664,320 object bytes and 36 exported functions with shipped
compiler SHA-256
`68f93b878e437061be9969129d1f55a3a84d5968809fe0446189c68645cb5133`.
This checks code generation only. Native session execution, entry
preconditions and scheduler correspondence still need independent checks.

## Chapter 1 scalar plan producer (#7802)

**Owner review requested** for the evidence matrix and both review records.
Focused continuation extraction via
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
exercised 18 producer controls and both optimization settings. Replay
checked 16 producer, copy and dispatch theorems, 65 required dependencies
and 20,666 constants with only `propext`, `Classical.choice` and
`Quot.sound`. The remaining assumptions include eligibility, symbol
identities, record offsets, live operands and capacity.
Native `vesper fmt --check` passed on both planner files. Stage 2
`vesper lint FILE --json` reported partial coverage, zero denials and 103
warnings in `packages/vesper-codegen-scalar/src/body.ves` and 31 in
`packages/vesper-codegen-scalar/src/lib.ves`, outside the changed functions.

## Chapter 1 stored failure code (#7802)

**Owner review requested** for the Typst matrix and review records.
The focused session replay from
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
checked 90 theorem roots with the required dependencies. The native
auditor replayed 5,088 constants, using only `propext`, `Classical.choice`
and `Quot.sound`. The final-table theorem covers every unsigned instance
index. It describes wrapping at the maximum index without assuming that
a real package can contain that many instances. The executable control
for two consecutive failures and the integrated chapter run are pending.

## Chapter 1 failure dependency check (#7802)

**Owner review requested** for this record. The initial native audit
accepted the proof terms, but the dependency check in
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
found that simplification had eliminated the use of `failure_calls` in
`failure_exact`. The revised proof composes that equality explicitly.
The focused dependency replay and native audit passed for all 79 session
roots, replaying 5,063 constants with only `propext`, `Classical.choice`
and `Quot.sound`. The 363-page review PDF at `fe3d05709` passed
`qpdf --check`. Neither check establishes publication readiness.

## Chapter 1 instruction packets and shared failure tail (#7802)

**Owner review requested** for the evidence matrix and review records.
The production `planned_packet` and `session_failure` helpers are extracted
by `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`.
The controls include a missing packet, valid operations and instance 41
returning code 42 via the failure slot. With the composed CLI from
`de7b896a9`, the continuation controls passed in both optimization modes.
The focused packet replay checked ten roots, 52 required dependencies and
20,274 constants with only `propext`, `Classical.choice` and `Quot.sound`.
Missing immediates read as zero. The acceptance check for a missing
request does not apply to every kind of truncation.

Lean checked `failure_exact` against the generated module. Switching
the counter increment to `+%` left the extracted module byte-identical.
Combined dependency replay remains pending. Native `vesper fmt --check`
passed on `packages/vesper-codegen-scalar/emit/src/body.ves`. Stage 2
`vesper lint packages/vesper-codegen-scalar/emit/src/body.ves --json`
reported partial coverage, no diagnostics in the changed functions and
305 diagnostics elsewhere in the file.

## Chapter 1 ABI violation branch (#7802)

**Owner review requested** for the Typst matrix and both review records.
With the composed CLI from `de7b896a9`, both optimization modes in the
continuation controls of `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
accepted a distinct writable block and rejected a filled or absent block.
Focused Lean and native replay of the session group plus two transfer
roots checked 65 theorems and 4,988 constants. The only axioms were
`propext`, `Classical.choice` and `Quot.sound`. The ABI violation path
does not establish the scheduler's choice of the target. All 35 extraction
and nine native export tests passed with the same CLI and the earlier
native test compiler using
`cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli --test native_export_cli -- --test-threads=1`.
Rebuilding from a matching source snapshot produced the same core SHA-256
`11bca5bacc312d3800e4fd4fa2d294cc9c37f16f223126cb08726633c95267db`.
The remaining bootstrap evidence still requires separate verification.

## Chapter 1 builder replay and binder hygiene (#7802)

**Owner review requested** for the two Typst evidence rows and this record.
On `56feec1dc` the 52 selected `wasm_seed_package_io` tests passed (88
filtered). The selection covered the contributor tests added on the branch,
including `dynamic_slice_order_stays_in_the_proving_branch`. Rerun with
`cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- --test-threads=1`
to include the other tests too.

With the composed CLI from `de7b896a9` (SHA-256
`94e11235366384feb465ba6a481001be75e8758b5fab4bba3ea57d24d1c6fbb8`)
and the native test compiler, `cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli -- lean_monad_binder_does_not_capture_parameters_or_fields --exact`
passed. The bootstrap run using the earlier CLI and the tree at
`56feec1dc` failed at the byte comparison. The task now reports both core
hashes before failing on a mismatch and still requires `cmp` to succeed.
The builder proof split passed the import closure and ownership checks
in `aspect manuscript test`. Full replay and fixed-point verification
remain independent checks. Typst produced a 362-page review PDF and
`qpdf --check` found no syntax or stream encoding errors.

## Chapter 1 scalar plan operations (#7802)

**Owner review requested** for the Typst matrix, tracker and validation record.
Focused continuation extraction with both optimizer settings in
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
passed for the CLI with SHA-256
`08ba0c1091fda76bf2136829a698071c73e81f0460b5c4faccfcb616f74dda83`.
The scalar replay checked 21 roots, 324 dependencies and 20,243
constants with only `propext`, `Classical.choice` and `Quot.sound`.
The zero-modulus result describes a failed observation. It does
not prove a runtime check. Combined replay remains pending.

## Chapter 1 final exit table (#7802)

**Owner review requested** for the Typst matrix, tracker and validation record.
The focused continuation checks in
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
used CLI SHA-256 `14faba0f6854e8a7c0ad2ad9a4a3586c0971b96f1f765d60869c7f9630ec69d8`.
Optimized and unoptimized controls passed. The continuation module
with the Std import hashed to
`89e0e43f29f7c451c726358062f249a5d4d86741cc34509df8cef0aabdb6ca16`.
Dependency checks passed on 58 roots and the native auditor replayed
4,612 constants. Four additional reader claims compiled against this
module and passed native replay over 4,622 constants. The only axioms
were `propext`, `Classical.choice` and `Quot.sound`. The combined
proof still needs integrated replay. The read-back covers the emitted
function tables before native compilation.

The Wasm CLI above returned partial lint JSON with no warnings or
denials for `packages/vesper-cli/src/front.ves`. The native linter
requires a separate check.

## Chapter 1 branch snapshot lifetime (#7802)

**Owner review requested** for this record. Running
`vesper lint packages/vesper-cli/src/front.ves --json` with the
native compiler from `7b2cbc2ba` under AddressSanitizer identified
an invalid read in the copy of the checker's cut-order table.
The true-arm join now borrows its snapshot and restores the facts
in checker-owned storage. The new positive and negative cases in
`cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- dynamic_slice_order_stays_in_the_proving_branch --exact`
passed in 298.06s. The rebuilt native linter still needs verification.
The previous shipped linter reported partial analysis, 53 warnings
and no denials for `packages/vesper-stage2/src/linear.ves`. None of
the diagnostics were in `join_cuts`. No exclusions were added.

The additional continuation controls for aliased operands, negative
offsets and statuses, no dead block and a double-precision result
passed with and without optimization. The generated Lean source
matched the 44-root replay below byte for byte.

## Chapter 1 emitted exit paths and parser proof partition (#7802)

**Owner review requested** for the matrix, tracker and validation record.

The continuation stage of `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
used CLI SHA-256 `08ba0c1091fda76bf2136829a698071c73e81f0460b5c4faccfcb616f74dda83`.
Focused dependency checks and native replay passed for 44 roots and
4,575 constants, with only `Classical.choice`, `propext` and
`Quot.sound`. The executable and fuel proofs cover both floating
conversions, the unchanged input path, and both block choices.
They concern builder output under the premises in row 12.

The seven restructured parser and optimizer modules passed native
and independent Lean replay on the focused extraction, 909 claims in
ten requests per auditor. The largest import closure measured 106.01 MiB
under the existing 128 MiB cap. The first integrated run failed when
the new graph helper shadowed the source assembler. At `96c1f2813`
the two have distinct names, and `aspect manuscript test` passed with a
regression exercising both. Full integrated replay is still required.

The CLI suites described below passed 34 extraction and nine native
export tests with the sequence-pop fixture. The selected Stage 2
suite again passed 52 tests (88 filtered out) before the subsequent
branch-snapshot changes.

## Chapter 1 emitted temporary lookups (#7802)

**Owner review requested** for the Typst matrix and both records.
The continuation controls from
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`
passed in both modes with the CLI identified in the next section.
Focused replay covered 16 roots and 264 required dependencies across
18,338 constants, with only `Classical.choice`, `propext` and
`Quot.sound`. The two temporary lookups assume a valid indexed
table, a writable block, an idle SSA call stack and bounded result
storage. The CFG pop regression passed on the composed CLI, including
negative cases, user-defined methods, empty and discarded results and
the Lean equations for arbitrary arrays. Reproduce with
`cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli -- cfg_pop_reads_before_updating_the_original_field --exact`
with `VESPER_LEAN` set to the Lean 4.35.0 binary.

## Chapter 1 session insertion and integrated replay (#7802)

**Owner review requested** for all manuscript changes.

The continuation portion of `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
ran the two execution controls and compared both emissions and reports
with CLI SHA-256 `08ba0c1091fda76bf2136829a698071c73e81f0460b5c4faccfcb616f74dda83`.
Kernel replay checked 28 roots including the shared jump insertion
proof. Native replay checked 4,050 constants with only `propext`,
`Classical.choice` and `Quot.sound`. The premises and open obligations
are listed in row 12. This was a focused replay.

At `a34866cd9` the full chapter command passed in 49m35s with 2,506
claims, 27 groups, no aliases and only those three axioms. At
`b3c3d6ccb` the bootstrap evidence command passed in 33m57s, but the
full chapter command failed native replay because the parser import
closure exceeded 128 MiB. Neither run certifies the later tree.

After merging main through `beb77d8c9`, the selected 52 package I/O
tests passed (88 filtered out). The CLI suites passed 33 extraction
and nine native export tests before adding the sequence pop fixture.
Run `cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli --test native_export_cli -- --test-threads=1`
with the native compiler, composed CLI and Lean configured as below.
The existing shipped compiler returned lint JSON for 107 changed
Vesper paths, 99 partial, with 2,860 diagnostics in total. A native
build from `7b2cbc2ba` aborted with a malloc error on
`vesper lint packages/vesper-cli/src/front.ves --json`. The Wasm retry
was killed under memory pressure. Lint remains unresolved.

## Chapter 1 public temporary bindings (#7802)

**Owner review requested** for the matrix, tracker and validation record.
The temporary portion of `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
passed the optimized and unoptimized controls. Replay of 64 SSA roots
with 17,671 constants satisfied 279 dependency checks using only
`propext`, `Classical.choice` and `Quot.sound`. The result follows the
public API through the raw local table. The recursive lookup along
predecessor edges remains open.

The budget-only checks for `classes_plan` and `overwritten_pc`
compiled the full ArenaGraphProofs and ArenaClifProofs groups against
the earlier generated arena module. Native replay checked 17,014 and
16,744 constants respectively with the same three axioms.

## Chapter 1 SSA temporaries (#7802)

**Owner review requested** for all manuscript changes. The SSA portion of
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
returned 42 with and without optimization. The emitted Lean and reports
agreed. The kernel checked 61 roots and 17,494 constants, including 261
dependency checks. Only `propext`, `Classical.choice` and `Quot.sound`
were used. The controls exercise growth, replacement, cross-block
lookups and invalid identifiers and types. The two-variable result
assumes typed inputs, a valid block, two available IDs and an indexed
power-of-two table with two free slots and capacity below 2^62.

## Chapter 1 session exit emission (#7802)

**Owner review requested** for the matrix and both records. At the
session portion of `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`,
CLI `caaec94b33bb8435d22ce67079af93d4cc865d77bd2bf129bc2b36e8ce73ca76`
returned 42 in both control runs. The optimized and unoptimized Lean
and reports matched. The focused kernel audit of the 17 Session roots
checked 2,085 constants with only `Classical.choice`, `Quot.sound` and
`propext`. The controls inspect a floating return, a new dead block and
invalid operands. This covers the API calls through to raw builder calls.
Proving successful insertion and native execution for all generated
sessions remains open.

At `68d34b4ea` the full chapter command passed in 50m20s with 2,461
cited theorems. The 26 native report groups recorded no aliases and only
the permitted axioms. At `a34866cd9` the bootstrap command below passed
in 33m48s. Both predate the current compiler and session proofs.

## Chapter 1 continuation exit fields (#7802)

**Owner review requested** for the Typst matrix, tracker and validation
record. The QueueCorrespondence portion of
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
passed on the CLI identified below. Native replay checked 84 roots
and 2,402 constants using only `propext`, `Classical.choice` and
`Quot.sound`. Removing the status assignment defeats decoding. Reading
the result as the status gives a different exit when the words differ.
The statement quantifies over entry returns. It does not verify each
generated exit or prove the context survives arbitrary user code.

At `cabb2f73f` the following Stage 2 checks passed in 176.69s (three
selected). They recheck the projected callback and WAL cases as well
as infix grouping. Subsequent parser probes are recorded separately.

`cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- nested_projections_through_an_inferred_callback chapter_one_wal_exits_preserve_ownership stage2_infix_grouping_matches_lowering --test-threads=1 --exact --nocapture`

## Chapter 1 Rust first switch and native allocator budgets (#7802)

**Owner review requested** for the matrix, tracker and validation record.
The StateExports portion of
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
passed with CLI SHA-256
`caaec94b33bb8435d22ce67079af93d4cc865d77bd2bf129bc2b36e8ce73ca76`.
Kernel replay audited 72 roots and 2,806 constants with only `propext`,
`Classical.choice` and `Quot.sound`. The source decoder checks the SP
fields in the Rust constructor, first switch and exit. The proof assumes
ABI argument assignment, live memory and symbol bindings. It leaves the
Rust compiler and preservation of the scheduler field across user code open.

- `cargo +1.100.0 test --locked -p vesper-fiber-abi --test round_trip -- --test-threads=1`
  passed all 18 cases on x86-64 Linux. The AArch64 build under QEMU
  with the sysroot below also passed 18. The new case inspects the
  live context and stack addresses and checks all four status codes.
- After naming the unchanged native leaf budgets, compiling both leaf
  fragments together against ArenaExtracted and running
  `vesper proof-audit Budget --root ROOT --lean LEAN --timeout 300 --allow-axiom propext --allow-axiom Classical.choice --allow-axiom Quot.sound --json`
  with one `--theorem` per encoding, trace and emitted result on each
  target replayed six roots and 12,185 constants with those axioms.
  The chapter command above includes these in ArenaCorrespondence.
- For `01f116cc8`, formatting passed on 107 Vesper files. Per-file
  `vesper lint FILE --json` exited successfully but returned 2,860
  diagnostics, with partial coverage on 99 files. No exclusions were added.

## Chapter 1 extended comparison (#7802)

**Owner review requested** for all manuscript changes. The focused
ArenaCorrespondence replay of the nine conversion and eighteen branch
theorems checked 18,286 constants and 150 dependencies using only
`propext`, `Classical.choice` and `Quot.sound`. Both optimization modes
passed the runtime controls and produced matching extraction and reports.
Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`.
This result extends the direct branch run below through unsigned extension.
It assumes typed SSA reads and space for three instructions.

## Chapter 1 conditional branch emission (#7802)

**Owner review requested** for the matrix and both records. In the
ArenaCorrespondence portion of
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`,
the optimized and unoptimized controls returned 42 with identical
extraction and reports. Kernel replay of the 18 branch and 12 guard
claims covered 18,169 constants and 175 dependency checks, using only
`propext`, `Classical.choice` and `Quot.sound`. The comparison feeds
the argument-free branch directly here. The temporary writes, extension
and reload in plan lowering still need a correspondence proof.

## Chapter 1 stack reservations and bootstrap replay (#7802)

**Owner review requested** for the Typst matrix and both records. With
the checked Linux stack layout and CLI built with the precedence guard,
the StateExports portion of `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
passed extraction and dependency checks. Native kernel replay audited
65 roots and 2,666 constants with only `Classical.choice`, `Quot.sound`
and `propext`. The placement results assume a successful fresh mapping,
a valid context address and the stated caller and code conditions.
They do not verify the OS or establish those conditions at every call.

- `cargo +1.100.0 test --locked -p vesper-fiber-abi -- --test-threads=1 --nocapture`
  passed on the host including both new layout tests. The AArch64 Linux
  `--test round_trip` binary built with the cross sysroot and run under
  `qemu-aarch64 -L SYSROOT/usr/aarch64-linux-gnu` passed all 17 tests.
- At `2e5c6de5b`, `aspect manuscript bootstrap-evidence -- WASMTIME CLI.wasm LEAN WAL.wasm CORE.wasm WAC`
  passed in 33m53s with CLI SHA-256
  `d1c2aecd9511d26b1901fbab10aa5ce5a1a95c9f4467ba0066158d1ba9ed9603`.
  This predates the current parser and checker changes.

The checked-in PDF was regenerated from the under-review manuscript using Typst 0.15.1 and bundled fonts. The current review status and outstanding technical findings are recorded in [REVIEW-STATUS.md](REVIEW-STATUS.md).

## Chapter 1 first entry and emitted allocator decisions (#7802)

**Owner review requested** for the Typst matrix, tracker and validation
record. Gap 10 remains open for the mapping of actual live values and
branch execution through general lowering. The focused comparison audit
used the rebuilt rotation-capable CLI (SHA-256
`2413f4edb125ae4094a9c1b04e85612853620cb8cc36c814b1654e33eb70a400`).
Both optimization modes returned 42 on the controls and emitted identical
Lean and reports. The kernel replay checked 12 comparison claims and
18 machine claims, 144 dependency checks and 17,840 constants with
only the three permitted axioms.

With the merged CLI at `56b1b6040`, the focused StateExports extraction
and dependency checks passed. Native replay covered 53 roots, 2,534
constants and only the same three axioms. These include the Linux start
routines and the updated size expressions. Use
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
to reproduce both groups together. This entry records the focused runs.

## Chapter 1 native chapter replay and trampoline checks (#7802)

**Owner review requested** for all manuscript changes. At `5b6196f2a`
the full `aspect manuscript chapter-one` command with the five inputs
below and `VESPER_AUDIT_REPORT` set to a fresh file passed in 39m02s.
It reported 2,246 cited theorems. The 25 native report groups contained
zero proof aliases and only `propext`, `Classical.choice` and `Quot.sound`.
This run predates the merge of `9675c950a`, the new extractor operations,
and the first-frame proofs. It does not certify the final tree.

- `aspect ci tests logos-sweep` and `aspect acceptance test-fiber-images -- HOST_LIFECYCLE LIFECYCLE`
  with `VESPER_FIBER_ARTIFACTS` set to the target directory passed on
  the two Linux lifecycle images. The linked switch and start bytes
  matched the runtime archives and assembled source on both architectures.
  The hidden start and return symbols have local binding with LLD and
  global binding with GNU ld in these images. Both return markers point
  at the trap immediately following the call.
- The x86-64 round-trip command below passed. Cross-compile with
  `cargo +1.100.0 rustc --locked -p vesper-fiber-abi --target aarch64-unknown-linux-gnu --test round_trip --message-format=json -- -C link-arg=--sysroot=SYSROOT`
  using the AArch64 GCC linker. Run the reported executable with
  `qemu-aarch64 -L SYSROOT/usr/aarch64-linux-gnu EXECUTABLE --test-threads=1`.
  Both targets passed 17 tests. The first cross-link omitted the explicit
  sysroot and failed to resolve the target math libraries.
- With the rebuilt CLI at `b7d5538eb` and Lean 4.35.0 configured,
  `cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli -- lean_rotations_use_the_full_bit_pattern_and_modular_count --exact`
  passed. This covers both optimization modes, large and negative counts,
  signed operands, wrapping shifts and rejection of unsupported types.

## Chapter 1 Linux first switch (#7802)

**Owner review requested** for the matrix and tracker. The first-frame
checks read the non-Windows initializer and both cfg branches. They
interpret the array and stores in an aligned word memory. They assume
valid initial caller placement and accessible stack storage, as well as
the ABI layout, start address and initial floating-point images. They
reach the start routine. They do not verify that routine or all possible
callers. Item 20 remains open.

- `cargo +1.100.0 test -j 2 --locked -p vesper-fiber-abi --test round_trip -- --test-threads=1 --nocapture`
  passed all 17 cases on Linux x86-64 including the minimum-size stack
  with canaries on both sides of the written range.
- `aspect ci tests logos-sweep` and `aspect manuscript test` passed.
  The focused StateExports extraction with CLI `2e5c6de5b` executed the
  five AArch64 exports under QEMU, matched both linked Linux switch
  symbols, and passed kernel dependency checks. Native replay checked
  48 roots and 2,482 constants using only the three permitted axioms
  before the frame size expressions were factored. Regenerate with
  `aspect manuscript chapter-one` and the five inputs below.

## Chapter 1 scheduler answers and exit decisions (#7802)

**Owner review requested** for the matrix and tracker. Repeating the
focused queue and native replay below with `scheduled_exit` passed
78 claims and 2,226 constants under the same three axioms. The focused
`aspect manuscript test` also passed. This composes the emitted ready
queue with dispatch validation and exit handling for every representable
history of the projected transitions. It allows arbitrary terminal lists
between answers. Deriving the transitions and terminal reports from
each driver and every generated program is still open.

## Chapter 1 cross-target allocator schedules (#7802)

**Owner review requested** for the matrix and tracker. Focused replay
of the x86-64 group covered 37 roots, 93 required dependencies and
18,294 constants. The AArch64 group covered 27 roots, 86 dependencies
and 18,603 constants. Both passed with only permitted axioms. Regenerate
both groups with the allocator extraction in `aspect manuscript chapter-one`.
The negative controls include a changed instruction, a saved return PC
overwritten by an overlapping output and a clobbered link register.
`both_total` relates both executions to CLIF over arbitrary finite
schedules under the stated aligned, disjoint and accessible memory
assumptions. Gap 10 still requires general lowering correspondence.

## Chapter 1 shared native exit handler (#7802)

**Owner review requested** for the matrix and tracker edits. Gap 12
remains open for generated control flow and scheduler correspondence.
Fresh cancellation joins the same recording branch as other exits. The
decoder checks five Rust methods after removing whole comment lines and
splitting at whitespace. It recognizes this implementation's exit branch,
not arbitrary Rust. The history argument quantifies over all projected
notifications, typed flags and ABI status words.

- `cargo +1.100.0 test -j 2 --locked -p vesper-fiber-abi -- --test-threads=1 --nocapture`
  passed with the Stage 2 port builder, including 15 lifecycle tests.
  These cover cancellation before start and typed and untyped failures
  after a submission error.
- With the CLI built at `2e5c6de5b`, the focused queue extraction and
  dependency audit described below passed. Native `proof-audit` replayed
  74 claims over 2,204 constants. The only axioms were `propext`,
  `Classical.choice` and `Quot.sound`. For full regeneration run
  `aspect manuscript chapter-one` with the five inputs documented below.
- `aspect manuscript bootstrap-evidence` passed on the earlier
  `7b2cbc2ba` snapshot in 26m35s. The CLI SHA-256 was
  `d1c2aecd9511d26b1901fbab10aa5ce5a1a95c9f4467ba0066158d1ba9ed9603`.
  This run predates the CLIF and native exit changes.
- Through `2be98ab7f`, both Vesper format passes, handwritten Rust
  formatting, Clippy, automation policy and Bazel package query passed.
  Stage 2 lint returned success for 105 files, with 98 partial reports
  and 3,018 diagnostics. This does not establish complete lint coverage.

## Chapter 1 completion identity (#7802)

**Owner review requested** for the matrix and review records. The shared
Rust slab checks both the slot and the non-reused request ID before
moving an owner. A rejected record yields a poll error without discarding
other completions in the batch. With the CLI from `7b2cbc2ba`, the queue
extraction and all required dependencies passed focused replay in a scratch
copy of `aspect manuscript test` using the production extraction and
kernel procedures. The native command in the worker entry below passed
64 queue claims over 2,108 constants with only the three permitted axioms.
The proof reads the Rust slab methods. It derives dispatch validity for
the projected task transitions. Establishing those inputs for every
driver and every emitted cleanup path is still open for items 12 and 20.

- `cargo +1.100.0 test --locked -p vesper-pulse -- --test-threads=1 --nocapture`
  with the Stage 2 port builder passed 105 tests on Linux. Eighteen
  measurement tests were ignored. The reported differential counts
  totalled 5,041,290 cases with zero discrepancies, including 60,000 epoll
  and 40,000 io_uring cases. The three new tests cover stale and duplicate
  reports, out-of-range tokens, mixed batches and error precedence.
- `cargo +1.100.0 clippy --locked -p vesper-pulse --all-targets --target aarch64-apple-darwin --target x86_64-apple-darwin -- -D warnings`
  passed. `cargo +1.100.0 check --locked -p vesper-pulse --all-targets --target aarch64-apple-darwin`
  passed with the port compiler. The Arm64 kqueue Mach-O object exported
  15 functions and the generated Rust binding matched byte for byte. The
  Intel macOS library build declined foreign descriptors (reason 8),
  as specified by `test_intel_macos_has_objects_without_foreign_descriptors`.
  Neither platform was executed here.
- `aspect manuscript bootstrap-evidence` passed at `079bb09f4` in 27m31s.
  That run predates the new CLIF comparison and request slab checks.

## Chapter 1 optimized allocator CLIF (#7802)

**Owner review requested** for the matrix and review records. Run
`aspect manuscript chapter-one` to extract the allocator package, then
`aspect manuscript bootstrap-evidence` to compare compiler outputs.
Focused `emit --emit clif --entry dispatch_arena` on that package gave
SHA-256 `41b601786863bd12c67754c3f6c6669865ff24ec311cfef539e221337d866c80`
on both Linux targets with the shipped compiler and Stage 2 CLI
`d1c2aecd9511d26b1901fbab10aa5ce5a1a95c9f4467ba0066158d1ba9ed9603`
(raw and precompiled, writable Wasm TMPDIR). Focused replay verified
9 claims and 37 dependencies over 17,895 declarations without markers,
using only the three standard axioms. The proof assumes disjoint stack
slots and a writable result area. The text decoder, concrete address
mapping and surrounding handler lowering remain open in item 10.

## Chapter 1 native worker replay (#7802)

**Owner review requested** for the dispatch matrix and review records.
With the earlier string conversion, native replay of the ready queue and
the Fission group in `aspect manuscript chapter-one` exceeded the kernel
memory budget. `FiberLease.lean` now loads the original Rust files via
`include_str` and emits their UTF-8 bytes as Lean list literals. This
changes the representation of the input only. The kernel still checks
tokenization, each decoder and the production policies. A cut import
and an appended return are both rejected.

With Lean 4.35.0 and the unchanged 8 GiB limit, focused replay of the
14 registered worker roots checked all 54 required dependencies and
1,165 constants without markers. Using the isolated module roots and
theorem lists from `aspect manuscript chapter-one`, run
`vesper proof-audit MODULE --root ARTIFACTS --lean LEAN --timeout 300 --allow-axiom propext --allow-axiom Classical.choice --allow-axiom Quot.sound --json`
with one `--theorem` per claim. `QueueCorrespondence` passed 46 claims
and 1,916 constants. `Fission` passed five and 1,486 respectively on the
earlier linked extraction. Only the three permitted axioms were used.
These focused checks do not close items 12 or 20.

At `71b0358a2`, `aspect manuscript bootstrap-evidence` passed in 27m17s.
The separate full chapter audit on that snapshot failed at Fission as
described above. The later whole-chapter run is tracked separately.

## Chapter 1 dynamic arena arithmetic (#7802)

**Owner review requested** for the matrix and review records. The
machine-operation group of `aspect manuscript chapter-one` passed focused
replay for 18 new roots, 68 dependencies and 17,612 declarations. There
were no markers and only `propext`, `Quot.sound` and `Classical.choice`.
Both emission modes passed 61 controls. The generated remainder,
alignment, bump and charge calculations agree with the linear handler
under the stated live-input and instruction-capacity assumptions. This
uses semantic branch decisions and integer evaluation. Item 10 still
requires the path from clause traversal through machine execution.

## Chapter 1 instructions before resume (#7802)

**Owner review requested** for the matrix and review records. Item 10
remains partial. The arithmetic group in `aspect manuscript chapter-one`
passed focused replay for 25 new theorems and 119 required dependencies.
The auditor replayed 17,233 declarations with no markers and only
`propext`, `Quot.sound` and `Classical.choice`. Extraction with and
without optimization passed 57 controls. `clauses_total` extends the
direct result below to finite sequences of valid single-result,
non-terminating instructions. It derives frame preservation at each
step. It still needs the SSA valuation at transfer and its machine
implementation.

## Chapter 1 slot reuse and ready histories (#7802)

**Owner review requested** for the new evidence rows and both records.
Items 12 and 20 remain partial. The 43-claim direct kernel audit including
`ready_history` checked 1,903 constants with no markers and only
`propext`, `Quot.sound` and `Classical.choice`. The registered check in
`aspect manuscript chapter-one` additionally rejects three mutations of
the Rust sources. The 46 registered claims and required dependencies
passed a focused run of that extraction and kernel replay in a scratch
copy of `aspect manuscript test` with the rebuilt CLI below. The check
extracts words from the slab and scheduler port,
checks the supported operations in Lean and relates the queue calls to
the generated scheduler. The proof uses vector, option and iterator
semantics, successful allocation and representable array lengths. It does
not verify Rust compilation or derive driver arrivals. The earlier dispatch
entry below records the obligations before adding slot correspondence.

After the range and mask changes at `079bb09f4`,
`bazel build //:cli_wasm //:vesper-port-builder.wasm` produced CLI SHA-256
`c0c41888942be52a4a6f107167b60d9232696ebc4ec0cf27ac0cd44c353e41ea`.
`cargo +1.100.0 test --locked -p vesper-stage2-gate --test fixed_point stage2_native_objects -- --exact --nocapture`
passed with 164/164 objects per target on Linux and Darwin (Arm64 and
x86-64) and Windows x86-64. These are object checks. A draft Typst
build and `qpdf --check` passed at 346 pages before publication.

## Chapter 1 direct resume jumps (#7802)

**Owner review requested** for the matrix and review records. Item 10
remains partial. The direct-site group in `aspect manuscript chapter-one`
was replayed separately on the emitted SSA definitions with and without
optimization. The focused check passed 48 controls, including predecessor
lookup and count. The 19 added roots passed 62 dependency checks and
kernel replay of 16,832 declarations with only `propext`, `Quot.sound`
and `Classical.choice`. Allocation establishes the parameter pair and
the jump establishes the single predecessor. The direct-site theorem
uses a semantic reply handoff and allows no intervening instructions.

## Chapter 1 ready queue and dispatch (#7802)

**Owner review requested** for the Typst evidence and both review records.
Items 12 and 20 stay partial. With Stage 2 CLI SHA-256
`3cf0da03b530e66b11bb4b098aebdcdb32b448aa6a20eada4cb59c1f0f46a1e9`,
the focused queue extraction and kernel replay passed in a scratch copy of
`aspect manuscript test` with the queue group selected. The permanent replay
is part of `aspect manuscript chapter-one`. The direct audit checked 24
claims and 1,650 constants with only `propext`, `Quot.sound` and
`Classical.choice`. The live suffix can have any length. For n live rows
the generated cancellation entry needs exactly 3n + 4 fuel. The open
loop agrees independently of the function supplied at the recursive cut.
Dispatch still needs the matching stored payload, operation and scope.

`cargo +1.100.0 test --locked -p vesper-pulse --lib scheduler:: -- --nocapture`
with the Stage 2 port builder passed eight tests, including 324,000
differential cases with zero differences. The existing release benchmark
was ignored. The regression retains the buffer address through successful
and failed I/O, repeated cancellation and slot reuse. A draft build with
`typst compile --ignore-system-fonts --root . docs/manuscript/main.typ draft.pdf`
gave 344 pages and passed `qpdf --check draft.pdf`. This is not a release PDF.

## Chapter 1 native optimizer replay (#7802)

**Owner review requested** for the Chapter 1 evidence and status changes.
The earlier optimizer extraction from `f0ce9db65` with the proof rewrites
through `7d25a3af9` took 129,473,136 bytes including imported artifacts.
The native `vesper proof-audit` command with `--timeout 300`, Lean 4.35.0
and the three standard axiom allowances accepted five batches of 128
distinct roots each. Each replay checked 15,355 constants. This result
covers the earlier inventory only. The Chapter 1 task now builds separate
parser, resume and graph modules importing the common proof module.
Each request still includes its full local import closure. Run
`aspect manuscript test` to check theorem ownership and missing, duplicate
and empty inventories. Those controls passed. Full replay on the expanded
inventory is pending.

`cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena_checked_source_specialization_preserves_both_observables --exact`
passed in 296.70 seconds, including mixed decisions and repeat traversal.
On `d67a4f6e3`, `cargo +1.100.0 test --locked -p vesper-stage2-gate --test fixed_point stage2_native_objects -- --exact --nocapture`
passed with 164/164 objects per target on Linux x86-64 and AArch64,
macOS x86-64 and AArch64, and Windows x86-64. This checks emission.
The draft at `34065a67b` compiled to 341 pages and passed `qpdf --check`.
Format checks passed on 103 Vesper files. Stage 2 lint reported 96
partial results and 2,964 diagnostics. The parser file fell from 64 to
60 diagnostics. Handwritten Rust formatting, targeted Clippy, automation
policy and Bazel package synchronization passed.

## Chapter 1 traversal accounting and bootstrap replay (#7802)

**Owner review requested** for the Chapter 1 evidence and tracker changes.
On the earlier `f0ce9db65` snapshot the bootstrap command below passed
in 36 minutes 55 seconds. Stages B and C both hashed to
`67202a03c369ee69612e7b475974c7a5ced5b19b3dbd2d7b48072808e6c2ec0f`.
The recomposed CLI matched the supplied CLI
`041eaf5d015ceb1406785852c3385ca069c7f1bdc3149f60bf858590b94302da`.
The run checked the WAL executable and its five roots and replayed
1,506 Chapter 1 theorems. This result predates the parser recovery
change and does not establish general executable correspondence.

For the traversal proofs run `aspect manuscript chapter-one` as below.
A focused `lean -j1 --run tools/proof-audit/Audit.lean REQUEST.json`
replay of `count_zero`, `count_visits`, `count_selection` and
`closed_growth` against the earlier emitted optimizer checked 15,358
constants without macro markers. The base case used no axioms. The
others used only `propext`, `Classical.choice` and `Quot.sound`.
Dependencies reached the actual closed entry point, bound selection,
body scan and installation growth equations. Input expression and
literal counts must fit in 64 bits. This proof accounts for AST rows,
leaving dynamic code generation and machine execution open.

## Chapter 1 audit size and integration (#7802)

**Owner review requested** for the manuscript, evidence matrix and records.
After integrating `e629f8f34`, `bazel build //:cli_wasm //:vesper-port-builder.wasm`
passed. The composed CLI had SHA-256
`45e630ed069ce287e6f178483adb8cf7e3cbfffcece337192e3ca6c00b8f6f41`.
The earlier build spanning the merge had failed to resolve the new
callbacks module. The separate shipped build on the older snapshot was
killed under memory pressure. Its replacement still needs verification.

The Chapter 1 command on `f0ce9db65` passed direct kernel replay and failed
the native 128 MiB input bound on ArenaCorrespondence. At `cb469bb8c`
the lexer mask and binary entry proofs use targeted rewrites. In a focused
Lean 4.35.0 module importing the earlier extraction, the two rewritten
proofs compiled to 597 KiB together. Direct replay through
`lean -j1 --run tools/proof-audit/Audit.lean REQUEST.json` checked 15,348
constants with no macro markers and only `propext`, `Classical.choice`
and `Quot.sound`. Dependencies included `byte_info` for the mask and
`binary$fuel`, `invoke_postfix` and `openM` for entry. Reproduce the
integrated proof checks with the Chapter 1 command below. Full native
replay and publication remain open.

`cargo +1.100.0 test --locked -p vesper-forge --test authority` passed
43 tests. `aspect manuscript test` passed. The draft compiled to 340 pages
and passed `qpdf --check`. Vesper formatting and format checks passed on
103 files. Stage 2 lint returned partial coverage on 96 files and
reported 2,968 diagnostics overall. Automation policy, Bazel package
query, handwritten Rust formatting and targeted Clippy passed.

## Chapter 1 projection loop and integration (#7802)

**Owner review requested** for the projection table and status updates.
The Chapter 1 command extracts the production slice location loop with
its three AST readers as parameters. Optimized and unoptimized executable
equations and reports agreed on CLI `7233a0cd`. The proof import uses the
compiler's verification module, with noncomputable loop companions.
The full modal proof compiled. Replaying the four bound claims and three
path claims checked 3,194 constants with only the standard three axioms
and no macro markers. This covers arbitrary finite paths for supplied
readers. The provenance of all compiler inputs remains open.

All 26 targeted seed tests including WAL and projected callbacks passed
on the nested-slice sources. Replaying the earlier CLI answer comparison
without regeneration passed. The earlier combined snapshot at
`c56fc8bc6` passed the direct kernel phase, then the native auditor refused
the arena snapshot above 128 MiB. This run cannot certify publication.

## Chapter 1 nested suspension views (#7802)

**Owner review requested** for the evidence matrix, review status and
validation record. Build `bazel build //:cli_wasm //:vesper-port-builder.wasm`
and run the Chapter 1 command below with the composed CLI. The CLI used
for these focused cases had SHA-256
`7233a0cd6426ae45156f987f5e5dd97c8ed1667b53cae0a50b6123ca42da5ee0`.

Previously the checker skipped the function for both overlapping and
disjoint nested slices. After the fix the source checker and AArch64
object emitter reported E0301 for overlapping nested views, a dynamic
endpoint, overflow and access before claim. Both reported E0200 for a
Boolean in either set of bounds on a separate owner. Two disjoint views
and one empty view ran with result 42 and emitted AArch64 objects.
The emitted objects were not executed in this focused check.

Isolated kernel replay of `parent_exact`, `chain_exact`, `chain_allows`
and `nested_reap_disjoint` checked 407 constants and ten required links.
The only axioms were `propext`, `Classical.choice` and `Quot.sound`.
The proof covers the extracted endpoint operation for every parent chain
and applies the extracted conflict test to consistent realizations.
The driver bindings are checked syntactically. General resolution of
the AST chain and ownership through lowering remains open.

## Chapter 1 interrupted resume validation (#7802)

**Owner review requested** for §1, the matrix, tracker and validation record.
The fresh-task regression first observed a foreign file of length zero
where the task originally held no file. After validation moved ahead of
delivery, both adapters passed with and without an original file, zero to
two cancellation wrappers and a nested start cancellation.

Run `cargo +1.100.0 test --locked -p vesper-fiber-abi -p vesper-pulse-rt`
with the port builder configured. Both suites passed. Run
`aspect ci tests lean-replay-scope` and `aspect manuscript test` for the
17 tagged targets and caller mutation controls. Use the Chapter 1 command
below for full replay. The isolated Lean 4.35 kernel replay of the six
new Worker theorems checked 1,158 constants and all 23 required links,
with no macro markers and only `propext`, `Classical.choice` and `Quot.sound`.
The replay reads the Rust validation function. The adapter check guards
the call site syntactically. The proofs still take scheduler state and
truthful driver completions as inputs.

The earlier native Fission and FiberLease audits each exceeded 120 seconds.
The per-invocation wall clock allowance is now the CLI maximum of 300
seconds. The theorem sets, required links and axiom checks are unchanged
by that adjustment.

Two separate scratch generations agreed byte for byte on the CLI answers
in `2ad5d8a90`. The updated Forge answers retain the unsupported handler
and metadata budget failures. Generation alone does not verify the gate.

## Chapter 1 parser integration and authority (#7802)

**Owner review requested** for the matrix, text and evidence records.
The combined Chapter 1 replay caught a duplicate `Seen` definition
and a shadowed generated `ast_read`. Commit `c56fc8bc6` separates
`ParsedRows` and `stored_ast_read` from those names. An earlier native
replay timed out on FiberLease. Neither run counts as a passing audit.

After integration of `fac5cf413`, the focused bracket replay checked
10 theorems, 44 dependency links and 12,247 declarations. The focused
clause replay checked 13 theorems, 76 links and 11,023 declarations.
`parsed_rewrite` still assumes retained expression and name tables,
successful primary frames, matching tags and a valid handler width.
The authority replay covered 363 theorems including absent declarations
along finite generated ancestry. These checks used only `propext`,
`Classical.choice` and `Quot.sound`. Run the Chapter 1 command below
for the combined extraction and replay.

At `3a3151906`, `cargo +1.100.0 test --locked -p vesper-forge --test authority`
passed all 38 cases with the port builder configured. The wide field and
optional payload test in `native_export_cli` passed with the rebuilt
Stage 2 Wasm CLI. `aspect manuscript test` passed.

## Chapter 1 binary parser equations (#7802)

**Owner review requested** for the added matrix rows and records.
The Chapter 1 command below lifts the external parser calls to typed
parameters. With the cast arm factored into its own function, optimized
and unoptimized CLI extraction gave identical Lean and report output.
Focused replay of the 12 additional theorems checked 10,925 declarations
and 90 required links, with only the standard axioms. The executable
equations and the fuel companion agree on unprefixed core expressions
under the stated cursor, primary parsing and storage hypotheses. The
proof does not discharge those hypotheses for arbitrary source input.

## Chapter 1 linked proposals and integrated drafts (#7802)

**Owner review requested** for the traversal, grammar and gate evidence,
review tracker and validation notes. Use the Chapter 1 invocation below.
Focused replay of `linked_candidate`, `generated_linked` and
`closed_linked` checked 11,827 constants. The dependencies include both
linked code lists, the generated proposal, the closed driver and the
higher-order traversal. Only the three standard axioms occurred. This
establishes substitution in the emitted equations. The compiler binary
and the general implementation of effect lowering remain outside that
result.

The earlier draft check on the export and parser snapshot passed with
1,466 matrix theorems in 65 modules, 43 Lean listings, 375 bookmarks,
776 links and no layout errors. The later 336-page draft passed Typst
and `qpdf --check`. Its full audit is separate. The two ELF readers
agreed on the five AArch64 exports in the object and linked package,
and the linked driver ran under QEMU after integration of `f4f34a0ad`.

## Chapter 1 parser progress and byte addresses (#7802)

**Owner review requested** for the Chapter 1 text, evidence matrix,
review tracker and this record.

At `32ebe3ea0`, the Chapter 1 command below replayed 1,337 theorems in
29 modules, including the native audit. At `c5dce75c1` the native audit
timed out on Fission. Neither run certifies the subsequent additions.
Use the rebuilt component, native CLI, Lean 4.35.0 and Typst 0.15.1
with the linked runtime setup below.

```text
env QEMU_AARCH64=QEMU VESPER_FIBER_ARTIFACTS=TARGET aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
aspect manuscript test
aspect ci tests release-validation
```

Focused kernel replay covered 20 storage, 27 event and 16 progress
theorems, checking 73, 99 and 61 dependency links respectively.
The optimizer search replay checked 12 roots and 121 links. The
audits used only the three standard axioms. Mutating the threshold,
branch or child order failed the parser controls. The successful
trace preserves the operator order and earlier arena rows. Progress
depends on operand parsing, source sites and space bounds. The full
recursive parser and its executable correspondence are still open.

The release comparison below also replays `field_access` on the
decoded variants of both objects. Its aligned base can be anywhere
the object fits, including immediately below the address limit.
The proof covers every field byte and every later field in the same
variant. It does not prove that each native instruction uses those
addresses. The wide mirror comparison passed on all six targets with
this additional root. Only the Linux x86-64 consumer ran natively.

At `c5dce75c1` the separate `aspect manuscript bootstrap-evidence`
command below passed with 1,175 theorems. It used the pinned seed,
the CLI core and component from the same build and the WAL executable
compiled by that component.

## Chapter 1 wide mirrors and graph closure (#7802)

**Owner review requested** for §§1 and 12 and these evidence updates.
The previous binding for the wide record had three words instead of
five. Rust 1.100.0 rejected the size assertion with E0080. The new
generator shares the planner's signed and unsigned width classification.
`aspect ci tests release-validation` passed. The comparison command
rejected the old binding and accepted the new binding and independent
consumer for each of the six supported targets. Schema 3 records both
source hashes, the Rust ABI source hashes and the Rust compiler identity.
The independent checker covers public C mirrors with ASCII field and
type names or tuple positions. It fails closed on unrecognized names.
Converted types have no C mirror.

Use a fresh absolute directory D, the rebuilt CLI component CLI, and
WASMTIME. Repeat for each TARGET in `.aspect/release-validation.axl`
with its Rust standard library installed. Here P denotes the absolute
path of `tests/fixtures/lean_extract/wide_mirror`. Both sides of this
identity test use the same object. It checks reconstruction, target
metadata, field layout and kernel replay, without testing an upgrade.

```text
WASMTIME run --dir P --dir D CLI build --lib --lib-name wide --target TARGET P -o D/wide.o --interface D/wide.json --rust-binding D/wide.rs
env RUSTUP_TOOLCHAIN=1.100.0 aspect ci compare-export-builds -- WASMTIME CLI TARGET wide P P D/wide.o D/wide.o
env VESPER_CLI_WASM=CLI WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-cli-tests --test native_export_cli -- wide_fields_and_optional_payloads_use_two_word_cells --exact
```

For x86-64 Linux the linked object also returned the exact five words
and decoded values for 40 records, plus five present and one absent
optional value. The allocation counter was zero. The other targets
were cross-compiled only.

```text
rustc +1.100.0 --edition 2024 --crate-name vesper_port_abi --crate-type rlib crates/vesper-port-abi/src/lib.rs -o D/libvesper_port_abi.rlib
rustc +1.100.0 --edition 2024 --crate-type rlib --extern vesper_port_abi=D/libvesper_port_abi.rlib D/wide.rs -o D/libwide.rlib
rustc +1.100.0 --edition 2024 -L dependency=D --extern vesper_port_abi=D/libvesper_port_abi.rlib --extern wide=D/libwide.rlib -C link-arg=D/wide.o P/probe.rs -o D/checkprobe
D/checkprobe
```

The preceding parser snapshot passed 26 Stage 2 guest tests. This
increment passed 31 Forge authority tests and 13 CLI extraction cases.
Stage 2 lint returned 94 partial reports across 101 sources. The three
binding generator files retained their 107 previous diagnostics and
the new Vesper fixture had no findings. A native compiler build on the
older snapshot ended in SIGKILL during object generation. That attempt
does not establish native self-hosting.

## Chapter 1 sequence exchange in generated loops (#7802)

**Owner review required** for the Typst evidence row. The Stage 2 CLI
with the swap lowering change (Wasm SHA-256
`076718cbd2ec36ef87cddc398d52f41e1e1fd2957f794856686d627de50b9f27`)
passed `check`, `fmt --check` and `lint tests/fixtures/lean_extract/swap_loop.ves --json`
on that fixture. Invoke each with `wasmtime run --dir . CLI.wasm` and the
fixture path. Moving `empty_and_repeated` out of the test block and running
it with `fn main() -> i64 { if empty_and_repeated() { 0 } else { 1 } }`
returned 0. Separate checks of the two invalid functions outside the
test block exited 1 with generic #2922.

The subsequent Stage 2 regression builds each case from
`tests/fixtures/lean_extract/swap_loop.ves` with a reachable entry point.
Before the checker change, the distinct-type exchange compiled. With
bidirectional compatibility checks, the following passed in 232.83s.
The successful run exercised zero, one and two iterations. The invalid
calls produced E0301 and E0200 respectively. Exact message text and
the annotation runner remain unverified.

`cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- swap_loop_exchanges_pre_update_values_and_rejects_invalid_places --exact --nocapture`

The Exchange portion of `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`
passed in isolation. Optimized and unoptimized extraction agreed, with
`ExchangeExtracted.lean` SHA-256
`f978553d94888f25d560b3e8fa25ee86277481bcd429f22d0a112f16ba64de38`.
The kernel replay checked all three registered roots and dependencies
with only `propext` and `Quot.sound`. This verifies the generated
exchange loops for arbitrary inputs and rounds. It leaves the enclosing
Loom sorting and diagnostic coverage proof open.

## Chapter 1 Loom complete package visit (#7802)

**Owner review required** for the Typst changes. `visit_complete`
composes the generated entry and fuel companion through the cache
return or the complete refresh. `VisitInputs` supplies the selected
manifest, feature ordering and maps, bounded intervals, initialized
rows and clean marks. `VisitSpace` requires a node table and room to
append every declared dependency and every system request across the
manifest's features. The refreshed visit installs both spans and
preserves the other packages' words. `native_keys_for` relates the
native keys to selected effects. `check_systems` reads actual packed
triples and follows the present, missing and mismatch paths.
Mismatch byte claims retain their pool bounds.

The supplied system lookup table, spelling order, system name
classifier, external version semantics, scheduling across packages,
active graph and native execution remain separate obligations. This
theorem covers a single visit and uses the generated classifier.
Equal ID pairs retain one input request. Selection of a particular
source record among ties is unproved.

The worklist commands below with Stage 2 CLI SHA-256
`5a92b80d6becb47aa901b3fb900297f949afd2c84bc7da0df6a3413f2eec7f13`
produced matching optimized and unoptimized extraction with SHA-256
`19713075fdfabe53e948bb26cf211cc27cff4de9597d84d37a4818000addc532`.
Lean compiled without warnings. Registered replay checked 596 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage using a 3 GiB Wasmtime
memory limit. The standalone probe returned 0 across 40 lifted test
bodies. `test_native_visit` checks nonempty prior storage, repeated
native requests, distinct text IDs, missing and mismatched versions,
one accepted requirement, installed spans and a cache hit.

## Chapter 1 Loom merge ordering (#7802)

**Owner review required** for the Typst changes. `sort_lane`
checks the generated merge sort for native edges and diagnostics.
Every pass preserves the indices with multiplicity and doubles
the ordered run width. With room for the index buffers, the
returned indices are pairwise ordered by native name and text IDs
or by diagnostic code, respectively. Ordering equal-code diagnostic
reports, deriving ID order from strings, and proving the subsequent
native deduplication and report steps remain open.

The worklist commands below with Stage 2 CLI SHA-256
`5a92b80d6becb47aa901b3fb900297f949afd2c84bc7da0df6a3413f2eec7f13`
produced matching optimized and unoptimized extraction with SHA-256
`19713075fdfabe53e948bb26cf211cc27cff4de9597d84d37a4818000addc532`.
Lean compiled without warnings. Registered replay checked 560 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage using a 3 GiB Wasmtime
memory limit. The standalone probe returned 0 across 39 lifted test
bodies. `test_native_order` checks empty and singleton lists,
an incomplete final run, ties and preservation of edge storage.
The test checks tie stability. The theorem checks order and
multiplicity.

## Chapter 1 Loom visit and node spans (#7802)

**Owner review required** for the Typst changes. `visit_prefix`
checks the generated `visit` entry, cache branch, calls through
dependency dispatch and nested cleanup loops. Under `VisitInputs`
the refreshed branch restores the complete original scratch array.
`visit_save` and `saved_nodes` check the final block against the
layout in `initialized_nodes` and show that an in-range package
receives the supplied dependency and native spans. The result for
a refresh still takes the intervening native selection as a
continuation. Its termination, ordering and span contents, and
composition through the outer package loop remain open.

The worklist commands below with Stage 2 CLI SHA-256
`5a92b80d6becb47aa901b3fb900297f949afd2c84bc7da0df6a3413f2eec7f13`
produced matching optimized and unoptimized extraction with SHA-256
`19713075fdfabe53e948bb26cf211cc27cff4de9597d84d37a4818000addc532`.
Lean compiled without warnings. Registered replay checked 544 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage using a 3 GiB Wasmtime
memory limit. The standalone probe returned 0 across 38 lifted test
bodies. `test_visit_spans` checks an inactive optional dependency,
two identical requests on refresh, mark cleanup, span installation,
preservation of a neighbor and a subsequent cache hit.

## Chapter 1 Loom dependency scan (#7802)

**Owner review required** for the Typst changes. The dependency loop
in `visit` now runs in `select_dependencies` with the same package
name and manifest. `visit_dependencies` composes the generated visit
prefix, effect selection and dependency loop. For a refresh with
clear marks, live occurrences are the mandatory dependencies and
those requested by reachable features. Their indices are appended in
input order. `dispatch_rows` derives the union of requested features
at every resolved target. `dispatch_queue` gives exact membership of
the appended queue, including repeated requests and earlier growth
within the same scan. The step relation records missing targets and
mismatches. The latter still transfer features. Prepared intervals
and bounded lookups supply the row premises. Restoration of scratch,
native edges, installed node spans and the outer package loop remain
separate obligations.

The worklist commands below with Stage 2 CLI SHA-256
`5a92b80d6becb47aa901b3fb900297f949afd2c84bc7da0df6a3413f2eec7f13`
produced matching optimized and unoptimized extraction with SHA-256
`b2780ab44b55019b56f7e587a87ad4337e42e2c04d5353a5dfebcfaceca92e7e`.
Lean compiled without warnings. Registered replay checked 529 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage using a 3 GiB Wasmtime
memory limit. An initial run with a 2 GiB limit trapped. The standalone probe
returned 0 across 37 lifted test bodies. `test_dependency_selection`
checks an empty interval, disabled optional dependency, parallel
requests to a reached package, one mismatch, a missing package,
queue growth and preservation of an existing edge prefix.

## Chapter 1 Loom version diagnostics (#7802)

**Owner review required** for the Typst changes. `write_decimal`
verifies the generated width, pool resize and digit loops for all
64-bit unsigned inputs. `mismatch_report` composes the generated
version and message writers, including literal UTF-8 bytes and
pool copies. The record and frame hold unconditionally. The exact
message and its byte interval require readable original IDs and a
representable final pool. The package and native callers still have
to establish those conditions.

The worklist commands below with Stage 2 CLI SHA-256
`5a92b80d6becb47aa901b3fb900297f949afd2c84bc7da0df6a3413f2eec7f13`
produced matching optimized and unoptimized extraction with SHA-256
`c58f5bfa9ff7938a9b239de0530c5ed00930641900d3294c17770701034a96ff`.
Lean compiled without warnings. Registered replay checked 505 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage. The standalone probe
returned 0 across 36 lifted test bodies. `test_version_mismatch`
checks zero and the largest 64-bit component, optional metadata,
the native message prefix and successive report intervals.

## Chapter 1 Loom version requirements (#7802)

**Owner review required** for the Typst changes. Extraction now reads
the comparator array, lookup and operation tags, and the complete
`semver.ves` matching path. `requirement_match` proves the conjunction
of the individual comparator decisions and the prerelease gate. The
proof includes short-circuit failure, empty requirements, unknown
operations, partially specified versions and the search for a
prerelease comparator matching the candidate's version triple. It
uses the actual generated identifier order. Input decoding, external
semver equivalence and edge dispatch remain separate obligations.

The worklist commands below with Stage 2 CLI SHA-256
`94e11235366384feb465ba6a481001be75e8758b5fab4bba3ea57d24d1c6fbb8`
produced matching optimized and unoptimized extraction with SHA-256
`54af24038694d79f1962ec31d36ff4c5daf6fefa4f8b5d6e3b956680d0f413d1`.
Lean compiled without warnings. Registered replay checked 484 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage. The standalone probe
returned 0 across 35 lifted test bodies. `test_requirement_selection`
and `test_requirement_operators` exercise all eight tags, a missing
comparator, a later matching prerelease, and a failing final bound.

## Chapter 1 Loom prerelease comparison (#7802)

**Owner review required** for the Typst changes. The extraction now
opens the actual `util.ves` identifier and prerelease comparisons and
their segment, decimal and leading zero scans. `prerelease_order`
relates equal IDs, absence and the generated identifier order in both
execution paths. `identifier_total` covers ordinary and build mode,
including unequal segment counts and zero-prefixed digit sequences.
The termination proof uses the first separator on the left and a
nonwrapping advance whenever that segment ends before the bound.
The proof does not yet establish the full external semver ordering
contract or connect a version decision to a package edge.

The worklist commands below with Stage 2 CLI SHA-256
`94e11235366384feb465ba6a481001be75e8758b5fab4bba3ea57d24d1c6fbb8`
produced matching optimized and unoptimized extraction with SHA-256
`54cd05ddb65de05ebb7f011198dfc7dba733cacc2816df5b1b649f48cf4cbc2e`.
Lean compiled without warnings. Registered replay checked 471 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage. The standalone probe
returned 0 across 33 lifted test bodies. `test_identifier_order`
covers absent prereleases, equal IDs, prefix order in both directions,
numeric versus text segments and all-zero build metadata.

## Chapter 1 Loom target feature transfer (#7802)

**Owner review required** for the Typst changes. The visit now calls
`forward_features` for the same inner loop and enqueue decision.
The helper reads the unchanged feature width from the state.
`transfer_features` proves the complete update to the target row
and queue for any valid dependency feature interval and prepared
target, including duplicates. `prepared_transfer` derives the initial
lookup premises from dense numbering and packed intervals. The
caller must still establish the live dependency, resolve the target
and maintain those premises over successive package visits.

The worklist commands below with Stage 2 CLI SHA-256
`94e11235366384feb465ba6a481001be75e8758b5fab4bba3ea57d24d1c6fbb8`
produced matching optimized and unoptimized extraction with SHA-256
`ec660dea66508c7292514b07a0fed5b76d7e6ba5f8c88cd892427d5baab3024e`.
Lean compiled without warnings. Registered replay checked 455 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage. The standalone probe
returned 0 across 32 lifted test bodies. `test_feature_transfer`
covers empty requests before and after reach, repeated IDs,
nonidentity indices, growth at the last entry, an untouched sibling
row and queue append on a repeated request to an unreached target.

## Chapter 1 Loom selected feature effects (#7802)

**Owner review required** for the Typst changes. The extraction now
includes the packed requirements table, the system request scan and
the entire selected feature loop. `visit_requirements` composes
`prepare_visit` and `select_effects`. When the visit refreshes a
node, the capability row contains exactly the manifest ceiling and
effects of features reachable from incoming requests or defaults.
`selected_effects` also characterizes the dependency marks and
membership of the new system edge list, including both parsed
requirement and name checks. It does not assert a sort order or
multiplicity. The proof retains the input order, validity and
representability premises. The cache-hit path preserves prior rows as
proved in the visit prefix. Establishing when those cached rows were
built belongs to the outer package loop.

The worklist commands below with Stage 2 CLI SHA-256
`94e11235366384feb465ba6a481001be75e8758b5fab4bba3ea57d24d1c6fbb8`
produced matching optimized and unoptimized extraction with SHA-256
`fb9b233df9432a52d996ff0fc0ca5b36b300b897c4a6fb4c171e2a0e586cbf2a`.
Lean compiled without warnings. Registered replay checked 447 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage. The standalone probe
returned 0 across 31 lifted test bodies. `test_selected_effects`
covers an inactive declaration, repeated dependency and capability
names, nonidentity capability indices, valid and invalid system names,
a malformed requirement, an empty selection and state reuse.

## Chapter 1 Loom visit prefix (#7802)

**Owner review required** for the Typst changes. `prepare_visit`
groups the reach update, nested expansion and comparison. On a
refresh the generated code saves the chosen feature row, clears the
requirement row and then adds the selected package ceiling. The
`add_requirements` traversal is shared with feature effects.
`refresh_rows_exact` characterizes reuse in both directions.
`visit_start` proves the reach bit, exact saved feature row and
correspondence for the generated executable Lean blocks and their
fuel companions. These proofs retain the selected manifest, table
ordering and row bounds. `prepared_capability` derives dense
capability lookups from the universe preparation and valid input
intervals.

The worklist commands below with Stage 2 CLI SHA-256
`94e11235366384feb465ba6a481001be75e8758b5fab4bba3ea57d24d1c6fbb8`
produced matching optimized and unoptimized extraction with SHA-256
`c0c7479dad9d835fabdc168b9e9b20f25dbe2ac6e39762c122b422e6382baf29`.
Lean compiled without warnings. Registered replay checked 424 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage. The standalone probe
returned 0 across 30 lifted test bodies. `test_visit_refresh` covers
an empty request on first use, a cache hit preserving accumulated
effects, a changed final column, a missing cache entry, stale bit
removal and an unaffected package. Selection of feature effects,
dependency traversal and the outer package loop remain separate.

## Chapter 1 Loom nested feature closure (#7802)

**Owner review required** for the Typst changes. `visit` calls the
factored `expand_features` immediately after setting the reach bit.
Extraction checks that call and opens the actual request, seed, lookup,
enqueue, diagnostic and traversal blocks. It rejects missing expansion,
default or seed calls.

`visit_features` proves that the resulting row of the selected package
is the finite-path closure of the incoming requests and manifest
defaults along the declared subfeature edges. It covers arbitrary
representable inputs, cycles, repeated references and undeclared
targets under the explicit table premises. Names must be strictly
ordered in the feature table and the indices must avoid the absence
sentinel. `feature_lookup` proves binary search correctness under those
conditions. `prepared_expansion` derives the interval mappings for an
initialized row from valid universe inputs. Other packages retain their
request bits. The traversal terminates since each successful enqueue
adds a distinct column and each iteration advances the cursor.

The worklist commands below with Stage 2 CLI SHA-256
`94e11235366384feb465ba6a481001be75e8758b5fab4bba3ea57d24d1c6fbb8`
produced matching optimized and unoptimized extraction with SHA-256
`d0baac3deff4afa50e259e6524dd1aee55512abcac691fa637ba42b37fbca0e4`.
Lean compiled without warnings. Registered replay checked 404 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage. The standalone probe
returned 0 across 29 lifted test bodies. `test_nested_feature_closure`
covers a stale queue with no columns, defaults and incoming requests,
self and mutual cycles, repeated edges, a missing declaration, an
unreachable self-cycle and an unaffected package.

Proving input order, root traversal, feature transfer between packages,
active graph construction, diagnostic text and order and native
execution remain open.

## Chapter 1 Loom manifest traversal (#7802)

**Owner review required** for the Typst changes. The extraction now
opens the enclosing `check_manifest` blocks and checks their outgoing
calls. `manifest_total` covers the initial ceiling, both sandbox
branches, path and dependency scans and the entire nested feature
traversal. It proves termination, agreement of the generated Lean
executable and its fuel companion and preservation of all fields
except diagnostics and the byte pool. The proof works at every
manifest index for arbitrary input state. `validated_packages` thus
removes the `Validates` premise of `ordered_packages`. Construction
and ordering of valid candidates, full feature resolution, diagnostic
text and order and correspondence to native execution remain open.

The worklist commands below with Stage 2 CLI SHA-256
`94e11235366384feb465ba6a481001be75e8758b5fab4bba3ea57d24d1c6fbb8`
produced matching optimized and unoptimized extraction with SHA-256
`73ca003264640a8a6c62cf0e8a6d420a273fbe030cebe07f5bcbb1881db33356`.
Lean compiled without warnings. Registered replay checked 378 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage. The standalone probe
returned 0 across 28 lifted test bodies.
`test_manifest_dependencies` exercises hits at all three positions of
a sorted table, a miss in every gap, invalid capabilities on a feature
and dependency and a malformed system requirement.

The shipped binary with SHA-256
`68f93b878e437061be9969129d1f55a3a84d5968809fe0446189c68645cb5133`
built a 2,820,008-byte object with 12 exported functions.

```text
vesper build --lib --lib-name vesper_loom_calculus --target x86_64-unknown-linux-gnu packages/vesper-loom-calculus -o loom406.o
```

This confirms package compilation only. The shipped binaries refused
`vesper test packages/vesper-loom-calculus` as unavailable.

## Chapter 1 Loom validation helpers (#7802)

**Owner review required** for the Typst changes. Factoring the byte
predicates and the parent component test in the actual validator makes
their short-circuit branches available to extraction. The generated
feature name, system name, capability and relative path loops have
termination and executable Lean versus fuel agreement proofs for all
arguments. `search_bounds` proves the binary search midpoint lies in
the nonempty half-open interval even at the machine word boundary.
`findDep_total` and `findFeat_total` prove termination and agreement
without assuming well-formed input. Search completeness on sorted
inputs is separate. `quote_report` preserves the existing pool prefix.
`cap_total` proves the complete capability loop agrees and preserves
all fields except pool and diagnostics. These results do not yet
discharge the enclosing manifest checker's `Validates` premise.

The worklist commands below with Stage 2 CLI SHA-256
`94e11235366384feb465ba6a481001be75e8758b5fab4bba3ea57d24d1c6fbb8`
produced matching optimized and unoptimized extraction with SHA-256
`3b477c50613198436bc01b5c6b34e9294af276e19fb7f6d407461d3d66fd0528`.
Lean compiled without warnings. Registered replay checked 369 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage. The standalone probe
returned 0 across 27 lifted test bodies. `test_manifest_reports`
checks nested capability punctuation, bracket errors, parent and
absolute path rejection, feature lookup hits and misses, system
name punctuation and diagnostic order.

## Chapter 1 Loom winner traversal (#7802)

**Owner review required** for the Typst changes. `select_winners`
groups the original candidate loop without moving the checks or
duplicate reports. Extraction includes the manifest checker, the
diagnostic writers and the candidate loop. The checker uses the
original `m` parameters of `find_dep` and `find_feat`. The previous
extractor emitted a colliding monad binder for those functions.
The emitter now distinguishes same-named locals in monadic definitions.
`lean_monad_binder_does_not_capture_parameters_or_fields` covers
the generated inout field update and a method of the same name.
The fixture returned 42. Both Lean modules failed before the fix and
checked the zero fuel, zero iteration and two iteration equations
afterwards.

`candidate_table` derives the traversal preconditions given a fresh
winner table and representable arrays of valid manifest indices with
in-range names. `ordered_winners` proves exact last occurrence in
the supplied order and the correspondence of the generated winner loop
and its fuel companion. `ordered_packages` supplies the manifest lookup
for every output package. These results retain the explicit
`Validates` premise. At each call the manifest checker must terminate,
agree with its fuel companion and leave all fields except diagnostics
and the pool unchanged. Discharging that premise and proving the order
of the candidates remain open.

The worklist commands below with Stage 2 CLI SHA-256
`94e11235366384feb465ba6a481001be75e8758b5fab4bba3ea57d24d1c6fbb8`
produced matching optimized and unoptimized extraction with SHA-256
`30045fcb9b44cfdc890ca35e21ea8deee271bd72b94913826505ea99ae19684e`.
Lean compiled without warnings. Registered replay checked 353 roots
with required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage. The standalone probe
returned 0 across 26 lifted test bodies. The new case exercises an
empty traversal, a missing name, non-monotone candidate indices,
multiple duplicate names and an intervening build policy diagnostic.

## Chapter 1 Loom package numbering (#7802)

**Owner review required** for the Typst changes. The existing loop
that converts manifest indices by name into package numbers is now
`package_indices`. The caller records the returned count as before.
Extraction checks the call and count assignment before the native
selection pass, rejecting a missing invocation.

The loop proof starts with any winner table of the declared size.
`package_indices` proves termination and the correspondence of
both generated forms. `winner_names`, `package_lookup` and
`package_missing` distinguish present names from absent entries.
`package_slot` recovers the earlier manifest index and the inverse
name mapping for every assigned package. `package_selected` derives
the manifest lookup when the earlier table refers to records of
the corresponding names. Proving the construction of that table,
including the order and handling of duplicate names, remains open.

The worklist commands below with Stage 2 CLI SHA-256
`076718cbd2ec36ef87cddc398d52f41e1e1fd2957f794856686d627de50b9f27`
produced matching optimized and unoptimized extraction with SHA-256
`5a7eca305eb425e0ade740a9270836a2a2e0f33d4fc4adbefa374b10dd07764a`.
Lean compiled without warnings. Registered replay checked 341 roots
with the required dependencies and only `propext`, `Classical.choice`
and `Quot.sound`. Formatting and package checking passed. Lint found
no diagnostics with partial graph coverage. The standalone probe
returned 0 across 25 lifted test bodies, including empty and sparse
tables, stale output lists, first and last names, omitted names and
replacement of a winner before numbering.

## Chapter 1 Loom universe initialization (#7802)

**Owner review required** for the Typst changes. `initialize_universes`
groups the five adjacent operations before root processing in `solve`.
The extractor checks their order, mode flags, count assignments and
the call after both destination lists are cleared. Negative controls
remove a marking pass or the enclosing invocation.

`prepare_indices` follows the emitted entry, executable loop blocks and
fuel companions through marking, numbering and row initialization.
It assumes arrays sized to the string count, clear marks, empty
destination lists, valid packed ID intervals returned by the record
readers and in-range feature names. The traversals include selected
manifest defaults and ceilings, dependency requests and effects,
feature names, subfeatures and effects, and root requests. A feature
or capability appears in its column list exactly when its in-range
ID occurs in the corresponding traversal. `prepared_root` and
`prepared_default` establish request preconditions for live packages
and representable feature matrices. `prepared_scratch` proves the marks
are clear and the capability count agrees with the column list.
The existing snapshot proof now uses a separate `sorted_frame` lemma
for the expanded record projection.

This does not establish the validity of input table offsets, the chosen
versions or package mappings, the later feature fixed point, diagnostic
ordering or native execution. The worklist verification commands below
with the same Stage 2 CLI produced identical optimized and unoptimized
extraction with module SHA-256
`f6ac1119455fcfa8d87a60a8a452b0b70df86dc1b0b51fc8779fba71fce984cc`.
Lean compiled without warnings and registered replay verified 329 roots
with required dependencies and only `propext`, `Classical.choice` and
`Quot.sound`. Formatting and package checking passed. Lint found no
diagnostics with partial graph coverage. The standalone probe returned
0 across 24 lifted test bodies, including nonzero selection and root
offsets, repeated intervals, excluded records, both numbering modes,
matrix dimensions, mark reuse and empty selections.

## Chapter 1 Loom dense numbering (#7802)

**Owner review required** for the Typst changes. Extraction now includes
`dense` and checks both assignments in `solve` before row initialization.
Controls reject removal of either assignment. `dense_indices` proves
termination for the executable and fuel blocks for either Boolean mode.
Given a mark array and destination map of length `k` and an empty
destination list, the result is the ascending list of marked IDs.
The map at each such ID contains its position. The other map and list
are preserved and every mark is clear.

`numbered_features` derives the `FeatureSpan` lookup and row conditions
after initialization for any valid interval of marked targets, live
package and representable feature matrix. `numbered_caps` establishes
the scratch invariant immediately after the capability pass. The source
of the marks, initial selection tables and complete feature traversal
still require proof.

The worklist commands below with the same Stage 2 CLI produced
identical optimized and unoptimized extraction with module SHA-256
`f5e179402958f76cadff23591883f1aa24280d470b4ced5839cc86bc208c6d77`.
Lean compiled without warnings and registered replay verified 301
roots with the required dependencies and only `propext`,
`Classical.choice` and `Quot.sound`. Formatting and package checking
passed. Lint found no diagnostics with partial graph coverage. The
standalone probe returned 0 across 23 lifted test bodies. The new
case exercises repeated marks, gaps, both endpoints, an empty pass,
inverse lookups and preservation of the other index.

## Chapter 1 Loom root requests and manifest defaults (#7802)

**Owner review required** for the Typst changes. The repeated feature
loop in `solve` and `visit` is now `request_features`. The root path
passes the selected package index and the actual root record to
`request_root`. Extraction includes both helpers and checks the source
bindings for the root lookup and the selected manifest. Controls reject
a missing call or changed selector.

`FeatureSpan` assumes a valid packed interval, a live matrix index,
representable dimensions, matching row length, and a dense mapping
whose forward and reverse lookups agree. Under those conditions
`root_request` and `default_request` prove a cell-by-cell union with
the earlier row and preservation of unrelated rows. They also cover
duplicate IDs and empty ranges. Deriving the maps, proving the full
root traversal and resolving transitive features remain open.

With the same Stage 2 CLI and worklist commands as below, optimized and
unoptimized extraction agreed. The generated module SHA-256 was
`ef9f7035fdd088d60f57d695f4c61e512c53a09fa5914e8843efdd69069d9060`.
Lean compiled without warnings and registered replay verified 288
roots with the required dependencies and only `propext`,
`Classical.choice` and `Quot.sound`. Formatting and package checking
passed. Lint found no diagnostics with partial graph coverage.
The standalone probe returned 0 across 22 lifted test bodies. The
new case covers nonidentity column numbering, repeated IDs, overlapping
requests, a separate package with an empty request and exact queue
order.

## Chapter 1 Loom row initialization (#7802)

**Owner review required** for the Typst changes. The statements between
dense numbering and root processing in `solve` now form
`initialize_rows`, with the original local package count as an argument.
The extraction checks the call site, includes the helper and both fill
loops and rejects a missing initialization call. The generated
initializer and its fuel companion agree for every old state and count.
`initial_rows` assumes that the package count times each row width and
span stride fits in a word. It proves the initial dimensions, every
in-bounds cell value and removal of stale flags, edges and queue entries.
Dense numbering, root feature requests and the feature fixed point are
separate obligations.

Using the same CLI and worklist commands as below, optimized and
unoptimized extraction agreed. The generated module SHA-256 was
`b8cfe2be7d5265b72ac1bff199696f3f8c0df40a23219f5ae0ea490eca4df167`.
Lean compiled without warnings. Registered replay checked 281 roots
and dependencies with only `propext`, `Classical.choice` and
`Quot.sound`. Stage 2 package checking and formatting passed, and lint
reported no diagnostics with partial graph coverage. The standalone
probe printed 0 across 21 test bodies. `test_initialize_rows` exercises
different feature and capability widths, stale contents and a second
initialization with no packages.

## Chapter 1 Loom warning coverage through commit (#7802)

**Owner review required** for the Typst changes. The byte writers now
prove that the existing pool is a prefix of the resulting pool. The
node and edge loop proofs carry this invariant through every diagnostic
append. `warning_coverage` uses the original capability spellings and
finite-path uses to characterize all newly warned package names before
sorting. `checked_foreign` proves the corresponding code decision for
the actual diagnostic range in the committed snapshot. An earlier
warning in that range is retained. The result assumes valid initial
spelling intervals and the same declaration and capacity conditions as
`checked_complete`. It does not assert a particular diagnostic order or
a per-package multiplicity after sorting.

Using the CLI and commands below, both extraction modes agreed on the
same generated Lean module. Lean compiled without warnings and registered
replay checked 275 roots and their dependencies using only `propext`,
`Classical.choice` and `Quot.sound`. Stage 2 package checking and formatting
passed. Lint found no issues with partial graph coverage. The 20-body
standalone probe printed 0. Its extended foreign warning regression
starts with two prior checking passes, propagates the requirements
through a cycle, and checks the package reported in the new snapshot
and the original pool spellings.

## Chapter 1 Loom foreign capability scan (#7802)

**Owner review required** for the Typst changes. `foreign_exact`
connects the emitted search and fuel companion to the UTF-8 bytes
before the first opening bracket in the actual pool interval. The
comparison is case sensitive and includes every byte when there is no
bracket. The detector classifies the head alone. It does not validate
the remainder of the capability spelling.

For a valid interval at every scanned column, `ffi_reports` derives the
exact change to the list of warned package names. A match on any
required column appends the name once. The remaining edge reports
preserve the list. `after_report` also covers the disabled branch.
This result assumes valid spellings at scanner entry. Preservation of
the original pool intervals through preceding diagnostic writes and
the compiler's authority audit remain open.

Using the solve suffix CLI and commands below, optimized and unoptimized
extraction still agreed on the same generated module. Lean compiled
without warnings. Registered replay verified all 267 roots and their
dependencies with only `propext`, `Classical.choice` and `Quot.sound`.
Stage 2 package checking and formatting passed. Lint reported zero
findings with partial graph coverage. The standalone probe ran 20
lifted test bodies and printed 0. The two added tests cover bare heads,
nested and empty suffixes, case and multibyte near misses, no required
foreign column, multiple matches in one package and disabling the
package policy.

## Chapter 1 Loom solve suffix (#7802)

**Owner review required** for the Typst changes. The four original calls
after the feature queue drains are now in `complete_snapshot`, in the same
order with the same arguments. The extraction checks the actual call at
the end of `solve`, rejects a deleted call and takes the complete callee.
`checked_complete` combines the four generated calls and their fuel
companions at one common execution threshold. Its index capacity
hypothesis ranges over the reports produced by the preceding stages.
`checked_reports` establishes their existence independently of allocation.

With the same CLI and worklist commands as the diagnostic sorting check
below, optimized and unoptimized extraction agreed. The generated module
SHA-256 was `c11fdea21953bc179f6284d6950665f9c3efe8a7a71a46f1783a2fe834871674`.
Lean compiled without warnings. Registered replay verified the dependencies
of 254 roots, with only `propext`, `Classical.choice` and `Quot.sound`.
Stage 2 package checking and formatting passed. Lint found no diagnostics
with partial graph coverage. The standalone probe ran 18 lifted tests and
printed 0. The added cyclic graph case checks the inherited bit, both
package and both edge reports, the earlier diagnostic and both node ranges.

The entry assumes a valid post-selection state with representable node
and diagnostic allocations. It leaves the initial tables, feature
resolution, foreign authority classification, diagnostic order and text,
native lowering and release evidence open.

## Chapter 1 Loom diagnostic sorting and snapshot finish (#7802)

**Owner review required** for the Typst changes. The extraction now includes
the shared sort implementation, byte comparison, diagnostic ordering, the
entire sort and deduplication procedure and the call to commit. It checks
the omitted blocks for other sort kinds. The new Lean proofs quantify over
arbitrary implementations of the unused branches. They prove that the index
output is a permutation and that the committed suffix has exactly the same
set of codes. Diagnostic ordering and the complete message text remain open.

Use the worklist verification commands below with the Stage 2 Wasm CLI
(SHA-256 `076718cbd2ec36ef87cddc398d52f41e1e1fd2957f794856686d627de50b9f27`).
Optimized and unoptimized Lean and reports agreed. The generated module
SHA-256 was `a3ce2eb6f2825acb17c562190d7dd8a3c897bc1aa708e657219a701ffe4ffbdf`.
Lean compiled without warnings. Three sequential requests covered all
252 roots. Each replayed 4,477 constants, with only `propext`, `Classical.choice`
and `Quot.sound`. All required dependencies were present. Package checking
and formatting passed. Stage 2 lint reported no findings with partial graph
coverage. The standalone probe ran 17 lifted test bodies, and printed 0
with `wasmtime run -W max-memory-size=9663676416 --dir . CLI.wasm run packages/vesper-loom-calculus`.
The probe includes `test_sorted_snapshot`, which checks an odd-length suffix with duplicate
diagnostics, distinct messages, a preserved prefix and a second empty
range.

`checked_finish` requires the earlier `Declarations` and node capacity
conditions, a valid diagnostic start, a representable post-check length
and room for the scratch indices. The index buffers hold `u64` values.
`allocated_index_fits` derives the bound for the merge arithmetic from
either the native payload limit in
`crates/vesper-native-link/src/sequence_storage.rs` or the packed Wasm
capacity limit in `packages/vesper-wasm-backend/src/seq_runtime.ves`.
Successful allocation remains a premise. The proof covers the emitted
Lean blocks and fuel companion, leaving actual native lowering, initial
packing, feature selection, foreign authority classification and release
coverage open.

## Chapter 1 Loom snapshot commit (#7802)

**Owner review requested** for §11.2, the matrix, tracker and this record.

The extraction now includes the complete `commit`, `commit_node` and `commit_rest` functions and the node, native edge and snapshot records. A source check verifies that `finish_snapshot` passes the count returned by `sort_diags` into commit. Replacing this count with zero fails a control.

Use the worklist commands below. With the same Stage 2 CLI, optimized and unoptimized Lean and reports matched. The generated module SHA-256 was `a6d26ed7f39d761582caca408e5cb3958fa1f72fc2072d6f4eb97afbdc4edef6`. Lean compiled without warnings. Two sequential requests replayed 216 roots with 3,313 constants each. The registered dependencies passed with only `propext`, `Classical.choice` and `Quot.sound`. Package checking and formatting passed. Stage 2 lint reported zero diagnostics with partial graph coverage. The standalone probe exercised sixteen test bodies and printed 0 with `wasmtime run -W max-memory-size=9663676416 --dir . CLI.wasm run packages/vesper-loom-calculus`. The snapshot regression covers a preexisting ID, interleaved features, distinct package selections, an inactive package on a second commit and both values of the graph flag.

`checked_snapshot` assumes `Declarations` and enough room for at most one node and all capability and feature columns per package. It derives exact requirement intervals and the correspondence between their IDs and finite-path uses. Its statement exposes the entire diagnostic array and range as parameters to commit. It does not prove that sorting and deduplication produce those arguments. Initial packing, feature resolution, diagnostic text, foreign authority classification, native correspondence and release coverage remain open.

## Chapter 1 Loom escalation diagnostics (#7802)

**Owner review requested** for §11.2, the matrix, tracker and this record.

The extraction reads the full `final_checks`, package and edge checks, foreign authority predicate, text pool writers and diagnostic emitters. The two complete check functions and their calls are renamed together to coexist with the earlier selection prefixes. Only referenced state fields enter the isolated unit. Removing the call to `final_checks` fails a control.

Use the worklist commands below. On the same Stage 2 CLI the optimized and unoptimized Lean and reports matched. The generated module SHA-256 was `723ca2fe6ce0bf77e27ef99ce1f964102140fbc65021c56a4c47a2691aab0558`. Lean compiled without warnings. Two sequential requests replayed 187 roots with 2,728 constants each. The registered dependencies passed with only `propext`, `Classical.choice` and `Quot.sound`. Package checking and formatting passed. Stage 2 lint reported zero diagnostics with partial graph coverage. The standalone probe ran fifteen test bodies and printed 0 with `wasmtime run -W max-memory-size=8589934592 --dir . CLI.wasm run packages/vesper-loom-calculus`. Smaller 4 and 6 GiB guest memory caps trapped. `test_final_reports` covers a preexisting diagnostic, both escalation codes, a foreign authority warning, manifest reordering, distinct budgets on parallel edges and an inactive target on the second traversal.

`checked_reports` retains the packed-table premises of `table_decision`. The emitted checks terminate, agree with their fuel companions and preserve the computed rows. They append a diagnostic suffix containing no package or edge escalation exactly when the graph has a checked solution. This is a statement about two codes before `finish_snapshot`. It does not certify the text, foreign capability classification, sorting, deduplication, initial packing, feature resolution, native correspondence or release coverage.

## Chapter 1 Loom declaration selection (#7802)

**Owner review requested** for §11.2, the matrix, tracker and this record.

The extraction now includes `man`, `mans`, `psel` and both check prefixes up to the first statement that builds a diagnostic. It retains the early returns and the original calls to `collect_excess`. Controls replace the manifest and dependency selections with constant indices and verify rejection.

Use the worklist commands below. With the same Stage 2 CLI, optimized and unoptimized Lean and reports matched. The generated module SHA-256 was `75b0b463a8aae74fa9af94fd24db1141a6e81ea9995d41817b898477a406cbac`. Two sequential requests replayed 154 roots with 1,760 constants each. The registered dependencies passed with only `propext`, `Classical.choice` and `Quot.sound`. This extension changes no production Vesper source.

`table_decision` takes the packed forward table, valid selected manifests and dependency spans, initial rows, cleared flags, usable scratch space and representable dimensions. It derives the graph directly from those records. Each budget applies to its own live occurrence, including parallel edges. The result concerns the individual scans at the report boundary. Initial packing, feature resolution, execution of the outer checks, diagnostic handling, native correspondence and release coverage remain open.

## Chapter 1 Loom reverse-index construction (#7802)

**Owner review requested** for §11.2, the matrix, tracker and this record.

The count and write passes now share `index_edges`. Inlining the helper at both constant flag values and reinserting the index body at the original point in `propagate` reproduced the earlier source byte for byte. The extraction reads the full `reverse_index` and `propagate` functions, their table helpers and the dependency record, and checks that `solve` runs them in order before `final_checks`. It retains the original executable block equations and the fuel companions for both passes.

Use the worklist commands below. With the same Stage 2 CLI, optimized and unoptimized Lean and reports matched. The extracted module SHA-256 was `3940a1cb9791ba34592478ddda83130210a70f62788c10e635481b64e891ad30`. Two sequential requests replayed 134 roots, each request checking 1,630 constants. The registered dependencies passed with only `propext`, `Classical.choice` and `Quot.sound`. The standalone probe ran all fourteen test bodies and returned 0. The new cases cover an empty index, repeated edges, a self edge, an absent selection, exact parent order and scratch reuse after deactivating a package. Package checking and formatting passed. Stage 2 lint reported zero diagnostics with partial graph analysis.

`indexed_ceiling` derives the reverse index from the forward table. Its `ForwardInput` and `Table` premises require valid node spans and dependency record indices, enough word space, initial rows and flags, and agreement of the graph with active forward selections. `Spans` still requires faithful selection of the declaration intervals. The proof does not establish feature resolution, initial graph packing, diagnostic emission, native correspondence or release coverage.

## Chapter 1 Loom capability mask construction (#7802)

**Owner review requested** for §11.2, the matrix, tracker and this record.

The two marking, collection and clearing sequences in `solve.ves` are identical after substituting each caller's start, count and row base. Both now call `collect_excess`. The extraction takes that implementation and `id_at` and projects the four additional fields `ids`, `clist`, `work` and `mk`. The last becomes `marks` in the isolated unit because Lean reserves `L.mk` for the constructor. The extraction checks the declaration and all three references. Changing either call's declaration offsets, removing propagation, renaming a loop block or changing totality fails a control.

Use the commands in the worklist entry below. With the same CLI, the optimized and unoptimized executable and reports agreed. The new generated module SHA-256 was `f918aa1bf6b3ab5f38467206630233bd6250acc45d40fb203d56a91948d2dd9a`. Focused kernel replay verified 69 roots, 1,015 constants and the registered dependencies with only `propext`, `Classical.choice` and `Quot.sound`. The standalone package probe now ran twelve tests and returned 0. The two new cases cover stale output with zero columns, nonidentity column order, repeated IDs, empty budgets, complete budgets and reuse of the mark array. Package checking and formatting passed. Stage 2 lint reported zero diagnostics with partial graph analysis.

`packed_ceiling` derives the masks and the exact report from the supplied intervals. It assumes faithful selection of manifest and dependency intervals, an initially clear mark array, valid interned IDs and representable lengths. The reverse index, diagnostic consumers, executable correspondence and release coverage remain separate obligations.

## Chapter 1 Loom reverse-edge worklist (#7802)

**Owner review requested** for §11.2, the evidence matrix, tracker and validation record.

The Chapter 1 extraction takes the two dimension bindings and the entire suffix of `solve.ves`'s `propagate` from the queue reset. It projects `L` to the eight referenced fields and includes the original word, bit and arithmetic helpers. The optimized and unoptimized Lean and reports matched on the Stage 2 CLI (SHA-256 `45e630ed069ce287e6f178483adb8cf7e3cbfffcece337192e3ca6c00b8f6f41`). The module hash was `3738a29e51bb3714769c60bd91138a6680c5c5bd88a2c41aceacdc082cd02cfd`. Controls rejected missing queue reset, propagation and budget reads, renamed blocks and a changed totality classification.

Lean 4.35.0 compiled the module, `ReleaseContract` and `LoomCorrespondence` without warnings. Focused replay of all 46 roots checked 740 constants. The registered dependencies passed and only `propext`, `Classical.choice` and `Quot.sound` occurred. `Input` assumes valid active reverse edges, initial rows, cleared active flags and sufficient word capacity. The proof derives termination, the queue bound and exact finite-path closure from those inputs. The policy result assumes faithful masks. Construction of the reverse index, selection of feature effects, mask construction, diagnostic emission, native correspondence and release coverage remain open.

```text
aspect manuscript test
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
wasmtime run --dir . CLI.wasm check packages/vesper-loom-calculus
wasmtime run --dir . CLI.wasm fmt --check packages/vesper-loom-calculus/src/solve.ves
wasmtime run --dir . CLI.wasm lint packages/vesper-loom-calculus/src/solve.ves --json
vesper test packages/vesper-loom-calculus
```

The Chapter 1 command includes this focused replay. The standalone CLI lacked the Rust test driver. In an isolated package copy, expose the test functions in `solve.ves` and `lock_graph.ves` as ordinary public functions, keep their local helpers and call them from `src/lib.ves`'s temporary `fn main() -> i64`, returning zero only if all ten succeed. `wasmtime run --dir . CLI.wasm run packages/vesper-loom-calculus` returned 0 on that probe before and after replacing the seven existing lint findings with `is_empty` and wrapping subtraction syntax. The three new cases cover a zero-column cycle, a two-bit cycle with exactly one requeue and an inactive child. The existing transitive Net case checks both ancestors and the root budget. Stage 2 package checking and formatting passed. Lint reported zero diagnostics with partial graph coverage.

## Chapter 1 export, parser and traversal checks (#7802)

**Owner review requested** for §§1 and 12, the matrix and this evidence.
The ABI comparator now shares its actual offset loop and branch checks
with the Chapter 1 replay. The standalone extraction combines the body of
`packages/vesper-semver/src/abi.ves` with `util.ves`'s `sw`. With the
`c5dce75c1` CLI, optimized and unoptimized reports agreed. Four changed
block names and three altered reports were refused. Focused replay checked
11 roots, including the agreement of the opened and fuelled decisions on
all representable lengths and transport for accepted clients. Only
`propext`, `Classical.choice` and `Quot.sound` were used. This check
assumes faithful export identities. It does not establish binary coverage.
Reproduce through the Chapter 1 command below with the new matrix.

The Stage 2 guest ran the ABI module's test cases, including empty
offsets, absent fields, zero alignment and the payload boundary. The
shipped CLI's `test` command declined to run them. The 25 earlier
guest cases passed at `c5dce75c1`. The first merged bootstrap attempt
ended with exit 137 under memory pressure. No success is inferred from
this attempt.

The parser extraction checks the actual trivia loop, ordinal lookup
and binary operator decision. Focused kernel replay accepted 16 roots
and 66 required dependencies over 8,837 constants with the same permitted
axioms. Grouping probes passed under Stage 2 and the native compiler.
Recursive AST construction is still open. Naming the lexer operations
preserved the projection of both scanner IR reports and all six controls.

The next commands cover the guest and the relocated SemVer Bazel inputs.
The reverse dependency query included both the Stage 2 guest and the
port harness. The 30 Forge authority tests and 13 targeted CLI tests
passed. Formatting covered 97 Vesper files. Stage 2 lint returned 91
partial reports and 2,556 diagnostics. The AST and parser lost four
and one findings respectively with none added by code and function.

```text
env WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- stage2_semver_export_compatibility --exact --nocapture
bazel query 'rdeps(//crates/vesper-stage2-gate:all + //crates/vesper-port-harness:all, //packages/vesper-semver:files)'
```

## Chapter 1 integration with d1ee94dd6 (#7802)

**Owner review requested** for the SemVer package reference and this record.
The earlier commands using `-p vesper-semver` describe the old Rust package.
The comparison now lives in `packages/vesper-semver/src/abi.ves`. Its
contents survived the move unchanged. The Chapter 1 replay command below
passed 1,197 theorems at `b9df11f8f`, before the merge and the new header
proof. This result cannot certify the merged tree.

At `c5dce75c1`, building `//:cli_wasm` and `//:vesper-port-builder.wasm`
passed, as did the 13 targeted CLI tests. The pre-push checks below
passed with the retired Rust crate removed. Formatting covered 97 Vesper
files. Stage 2 lint returned partial reports on 91 files, with 2,561
diagnostics overall. The editor guard had the same 100 diagnostics by
code and function as its baseline. The relocated comparison had none.
`aspect manuscript test` and the automation policy check also passed
after naming the lookup recursion and heartbeat limits.

## Chapter 1 scanner, grade and allocator follow-up (#7802)

**Owner review requested for these manuscript and evidence changes.**

The sealed Logos command under Independent Logos replay passed at
`d202993db` with 315 modules, 50 batches, 6,122,149 declarations counted
with repeated imports, zero declines and no withheld roots. The exporter
skipped 476 unsafe or partial declarations in the requested modules and
68,235 across their closures. Batch 2 refused the negative control.
That sweep predates the new declarations below.

At `6104ca431`, Stage 2 reported the scanner width as total and inlined
it into the header's basic blocks. The earlier replay first lacked this
report entry, then the fuel proof did not reduce the emitted branches.
The replacement follows all six layers and audits the actual read block.
Focused replay checked the header and 16 cursor claims over 8,046
constants. The projected optimized and unoptimized scanner graphs agree.
Six controls change a read width, writes or branches. For a completed
pass the proof locates each non-final row in the cursor history. It
allows arbitrary unrelated scanner answers and diagnostic counts.
It does not prove termination, source-to-IR translation or parser coverage.

Three additional linked allocator claims replayed over 5,501 constants.
All 14 required dependencies were present. Both focused replays used
only the standard three axioms and had no macro markers. The Linux
driver now passes the previous cursor and address into two subsequent
calls. The x86-64 and emulated AArch64 drivers both returned zero.
Changing the next cursor input to the previous address caused each
driver to fail at row 20. This covers the linked allocator leaf.

The Rust expansion suite passed 78 tests. Stage 2 matched exact budgets
and rejected one byte less for five grade literals through the largest
unsigned 128-bit value. The editor guard accounts for the decimal value
and both span offsets. Nonliteral expressions still have unknown printed
size. In the diagnostic build Forge reached its unsupported handler
verdict on both continuation examples and its checked function mapping
rejection on the escrow view. These are still refusals.

```text
cargo +1.100.0 test --locked -p vesper-syntax --test expansion
env WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- stage2_editor_guard_counts_effect_grade_terms --exact
WASMTIME run --dir . CLI.wasm forge check examples/continuation_fission.ves
WASMTIME run --dir . CLI.wasm forge check examples/continuation_fission_batch.ves
WASMTIME run --dir . CLI.wasm forge check tests/fixtures/lean_extract/escrow_views.ves
env QEMU_AARCH64=QEMU VESPER_FIBER_ARTIFACTS=TARGET aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
```

## Chapter 1 lexer and string-view replay (#7802)

**Owner review requested for the manuscript, tracker, evidence matrix and validation record.**
On `d76c23688` the bootstrap fixed point and extraction replay passed 985
theorems. The separate native chapter audit timed out in `FiberLease`.
On `b9df11f8f` the 24 targeted Stage 2 tests, 13 CLI tests and 24 Forge
authority tests passed. The CLI corpus exposed a later Forge decline
on `examples/continuation_fission.ves` after the macro header fix.

The isolated packed-word and dispatch replay checked 20 theorems and
60 dependency edges. The independent string-view replay checked five
theorems and 14 edges. Both used only `propext`, `Quot.sound` and
`Classical.choice`. The combined Lean file also compiled with
`lexer_registration` using `memory_view` at the exact parsed range.
The instruction reader checks the two fault codes against the hosted
runtime. The empty result after a fault describes a returning handler.
The hosted handler terminates. Neither the scratch allocation nor native
instruction selection follows from this emitter proof.

The hosted `stage2_native_objects` run passed with 164/164 objects
for each of five targets. The Linux host linked the expanded string
probe, including all ten ordered pairs of UTF-8 boundaries of “hé界”
and the eight fault cases. Object checks alone do not establish
execution on macOS or Windows.

```text
aspect manuscript test
env WASMTIME_BIN=WASMTIME VESPER_NATIVE_STORAGE_ROOT=HOSTED cargo +1.100.0 test --locked -p vesper-stage2-gate --test fixed_point stage2_native_objects -- --exact --nocapture
env WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-stage2-gate --test cli_front -- cli_front_answers_as_recorded --exact --nocapture
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
```

Use the five target objects built by `.aspect/hosted-sequence.axl` for
`HOSTED`. The programs above must use the same checkout for extraction,
execution and source hashes.

## Chapter 1 compiler and replay follow-up (#7802)

**Owner review required for the manuscript and evidence matrix.**
The `dccebfdbf` chapter passed 1,101 theorems. On the `d202993db`
tree bootstrap passed 970. The separate chapter audit timed out in
native `FiberLease` replay under load. A retry uses the same snapshot,
timeout and dependency requirements.

The lexer initially gave the index mask a local binding. Stage 2 Wasm
compiled this, but native Forge refused the table index. With the
named `ByteIndex::Mask` the constant operand is visible to the native
bounds check. Native Forge built and passed 24 authority tests. The
mask and both table entries replayed in Lean. Rust passed all 47
syntax and 77 expansion tests. The Stage 2 guest reported the two
parameter names at bytes 15–18 and 32–36 and rejected the malformed
escrow header. Direct Lean emission of the escrow view is distinct
from Forge's checked macro path. The latter still declined in a trial
CLI after parsing the corrected header.

```text
bazel build //:cli_wasm //:vesper-port-builder.wasm
env VESPER_PORT_COMPILER=NATIVE VESPER_PORT_BUILDER=BUILDER.wasm VESPER_PORT_WASMTIME=WASMTIME VESPER_STAGE2_SERIAL=1 cargo +1.100.0 test --locked -p vesper-forge --test authority
WASMTIME run --dir .::. CLI.wasm forge lean tests/fixtures/lean_extract/escrow_views.ves
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
```

## Chapter 1 production arena search (#7802)

**Owner review required for the manuscript and evidence matrix.** The
generated solver terminates for all requests and candidates at every
depth of at least 1,026 layers. The bound allows a full cycle of memo
probes with no assumption about the hash distribution. The proof follows
all nine insertions, the union, the nine pending reinsertions, class
sorting, cost propagation and extraction. The selected five-node plan
decodes every valid candidate, including the full range of stored words.
The generated production proposal agrees with `checked_candidate` at
every depth of at least 1,031 layers. A failed check returns an explicit
rejection. These sufficient bounds make no minimality claim.
`closed_sufficient` gives a threshold for the entire emitted traversal
on any AST with a valid name insertion history and any encoded table.
Every deeper run returns the same result, including on malformed tables
and missing operators. The higher-order checker using the checked candidate
and the reconstructed operator lookup returns that same result at the
corresponding depth. Correspondence with the shipped executable
remains open.

The five new proof files compiled with Lean 4.35.0 as two scratch
modules importing the generated optimizer and correspondence proofs from
the closed-import check below. Kernel replay checked 11,817 declarations
for 12 claims with 121 required dependencies, no macro markers and only
`propext`, `Classical.choice` and `Quot.sound`. `aspect manuscript test`
passed. The integrated Stage 2 run passed all 26 cases, including
`tail_arena_witness_checks_the_extracted_bump` with high-bit words,
overflow, exhaustion, zero alignment and corrupted plans. Repeat the
full replay on the integrated compiler.

```text
aspect manuscript test
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
```

## Chapter 1 closed optimizer imports (#7802)

**Owner review required for the manuscript and evidence matrix.** The
closed optimizer receives only an AST and encoded type rows. The proof
compares every generated hash, spelling and probe block at arbitrary
fuel using the two nominal interner types, then transfers symbol and
operator lookup. `closed_run` gives the actual entry equation, including
exhaustion. `closed_history` recovers the ordered attempts, decoded
graph plans and linked allocator conclusion without supplying a lookup
or search callback. It requires an insertion history and representable sizes. The
proof works at every fuel depth because increasing the lookup budget
preserves completed results, including misses. At this stage search termination and
whole-compiler executable equivalence remain open.

Stage 2 optimized and unoptimized extraction and report checks passed
in scratch. Lean 4.35.0 compiled the combined module with the generated
string-view IR and corrected header proof. Kernel replay checked 10,790
declarations for 12 claims and 190 required dependencies with no macro
markers and only `propext`, `Classical.choice` and `Quot.sound`. The
audit requires both emitted range readers directly because Lean reduces
the range transfer equation by definitional equality. `aspect manuscript
test` passed. Repeat the full replay on the integrated scanner changes.

```text
aspect manuscript test
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
```

## Chapter 1 first-order optimizer traversal (#7802)

**Owner review required for the manuscript and evidence matrix.** The
second extraction preserves the first-order proposal argument and its
production dispatch at the actual visit. It renames colliding declarations
and lifts the interner lookup, which `bound_history` instantiates using the
emitted lookup equations for an insertion history. It supplies no search
callback. Every changed traversal visits the eligible bodies in order,
including rejections. The theorem records each attempt's AST and fuel,
the successful graph search and decoder, and the linked allocator result.
This still requires sufficient depth for lookup. It leaves total search,
the enclosing compiler and its executable correspondence open.

Both Stage 2 extraction modes and report checks passed in scratch. Lean
4.35.0 compiled the combined module. A focused kernel replay checked
9,842 declarations for 12 claims and 54 required dependencies with no
macro markers and only `propext`, `Classical.choice` and `Quot.sound`.
`aspect manuscript test` passed.

```text
aspect manuscript test
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
```

## Chapter 1 first-order arena graph search (#7802)

**Owner review required for the manuscript and evidence matrix.** The
arena extraction now includes the production search, e-graph and plan
extractor. Renaming the two colliding entry points keeps the first-order
solver and the parameterized traversal in one Lean module. For every
successful visit using the emitted search, `solver_history` recovers the
current AST request, graph result, decoded plan and matching first-order
proposal. The solver equations distinguish exhaustion and rejection.
This does not prove search termination or equivalence of the enclosing
optimizer to its shipped binary.

Both affected guests returned zero under Stage 2b, including the empty
pending stack, cascading congruences and ordered-child regression.
Stage 2 formatting passed. Lint reported the same 27 diagnostics by
function and code as the baseline. Optimized and unoptimized extraction
and report checks passed. Lean 4.35.0 compiled the combined module.
In scratch the operand equation simplified for the emitted search. It
failed after replacing bytes with the limit, address with the next cursor
or the extractor's source class with the direct class.
A focused kernel replay checked 9,701 declarations for ten claims and
42 required dependencies with no macro markers and only `propext`,
`Classical.choice` and `Quot.sound`.
`aspect manuscript test` passed. Repeat publication validation and
native builds on the integrated head.

```text
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena --test-threads 1
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
bazel build //:vesper_shipped_unix
```

## Chapter 1 marker and lexer checks (#7802)

**Owner review required for all manuscript edits.** Bootstrap replay
on `dccebfdbf` passed 939 theorems. The subsequent explicit loan
scan passed all 23 targeted guest tests, including unrelated bindings
between projections, all 22 authority cases and 12 extraction tests.
The generic generator control now includes the copy and mutable cases.

The CLI answer comparison exposed a refusal of the escrow-view
fixture in the macro header reader. It treated `escrow` and `out` as
parameter names. Both syntax implementations now account for all five
explicit modes. In the isolated revision, the Rust expansion suite
passed 77 tests. The bracket and parameter-marker replay passed 11
theorems, 443 declarations and every registered dependency. The lexer
replay passed 18 theorems and 50 dependencies over 7,563 declarations,
including the emitted 256-entry table. Only `propext`,
`Classical.choice` and `Quot.sound` were used. The lexer proof still
assumes a correctly packed input word and the specified token writes.

```text
cargo +1.100.0 test --locked -p vesper-syntax --test expansion
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- stage2_macro_parameters_skip_out_and_escrow --exact
env VESPER_CLI_WASM=CLI.wasm VESPER_LEAN=LEAN WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli -- constant_array_literals_follow_the_declared_element_types --exact
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
```

## Chapter 1 first-order arena planning (#7802)

**Owner review required for all manuscript changes.** The native builder
refused the higher-order call in `specialize_tail_arenas`. The optimizer
now selects a first-order plan source. A scratch package using the parser
and optimizer returned 42 both under Stage 2 Wasm and in a linked x86-64
ELF built by the Stage 2 port builder. It rejected missing type rows,
installed address 8 and cursor 12, then rejected stale replay. This is a
targeted package check. Repeat the complete shipped build on the PR head.

The two affected gate guests independently returned zero on Stage 2b.
The optimized and unoptimized CLI extractions and reports matched. Lean
4.35.0 compiled the combined arena module. A focused kernel replay checked
14 claims and 50 dependencies with no macro markers and only `propext`,
`Classical.choice` and `Quot.sound`. The extraction opens the lookup
and search imports, representing the proposal argument by its action on
requests. Four binding mutations were rejected. The proof quantifies over
solver replies and does not establish completeness of the solver or
machine-code equivalence of the shipped compiler.

```text
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena --test-threads 1
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
bazel build //:vesper_shipped_unix
```

## Chapter 1 loan scanning and Logos integration (#7802)

**Owner review required for all manuscript changes.** The `58b7a0bd0`
CLI built from Stage 2 and passed 12 extraction tests. All 47 syntax,
23 targeted guest and 21 authority tests passed. Stage 2 lint returned
2,138 inherited diagnostics over 88 files, with 82 partial analyses.
The two additional files account for 67 and 1 existing diagnostics.
The `d202993db` merge retained this tree and integrated `c800c3f09`
with its leaf-copy and owned-effect fixes already covered. The branch
checks the entire executable family, represents evaluated source
locals and replays the extracted state exports against native lists.
The Logos control suite and automation check against that base passed.

The next revision computes explicit order pairs and loan flags in
the checker. Isolated replay of the generated operations reached
106 theorems, 2,080 declarations and every required dependency.
Only `propext`, `Classical.choice` and `Quot.sound` were used.
Absent flags stop the search at that index. Missing order pairs
supply no ordering evidence. The proof uses aligned rows and assumes
the enclosing checker supplies them correctly. It does not prove the
whole checker or the shipped compiler.

```text
env VESPER_FIBER_ARTIFACTS=TARGET aspect ci tests logos-sweep
aspect ci check-automation-policy -- --base origin/main
cargo +1.100.0 test --locked -p vesper-syntax --lib
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- nested_slice_loans_check_prefixes_at_each_stored_offset --exact
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
```

## Chapter 1 source tokens and generated frames (#7802)

**Owner review required for the manuscript and matrix changes.** At
`c243ebd6c` the chapter audit passed 986 theorems and bootstrap replay
passed 840. The `698325d96` bootstrap also rejected the misplaced Forge
registration described below. The `89728332e` Stage 2 build, 22 guest
tests, 11 CLI controls and 19 authority tests passed. Its command
arity checks now use the same input lists as the usage text.

The parser distinguishes names already mapped to symbols from source
ranges passed to the interner. A combined CLI build caught a collision
on the short variant name `Source`. After renaming the variants, the
CLI built and the isolated token replay reached 7,280 declarations,
13 theorems and all 47 required dependencies. The only axioms were
`propext`, `Classical.choice` and `Quot.sound`, with no macro markers.
This assumes valid token spans and correct runtime slicing.

Lean rejected the generic affine and nested generator fixtures because
the frame's integer state initializer was emitted with type `T`. Using
the instantiated record field type for an integer literal allowed both
executables to compile and evaluate to 42 in both optimization modes
with the rebuilt CLI. All 12 targeted CLI tests, 22 guest tests, 20
authority tests and 9 grammar tests passed. Stage 2 lint reported
2,070 findings across 86 inputs with 80 partial analyses. The targeted
changes added no diagnostics. Bootstrap replay at `89728332e` passed
910 theorems. CI on that revision failed the expected refusal stage
for mixed slice overlap in `stage2_native_objects`. The executable
qualification remains open.

```text
env VESPER_LEAN=LEAN VESPER_CLI_WASM=CLI.wasm WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli -- generic_generator_state_is_integer --exact
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
```

The native build of `3ed21a0fb` with
`bazel build //:vesper_shipped_compiler --jobs=1` refused six of
30,514 definitions during object generation. The affected operations
were arena specialization, place construction, argument conflict
checking, cut joins, path overlap and index resolution. The native
compiler and dependent executable checks remain outstanding.

## Chapter 1 projection lookup and branch joins (#7802)

**Owner review required for all manuscript changes.** Chapter replay
on the predecessor to `dccebfdbf` passed 1,056 theorems. The next
Stage 2 revision replaces captures of the checker in branch joins,
index resolution and place construction with explicit inputs. Replay
of the extracted cut operations passed 104 theorems over 2,006
declarations, all registered dependencies and only `propext`,
`Classical.choice` and `Quot.sound`. The proof covers the missing
position fallback as well as paths built from resolved steps. Correct
symbol and bound resolution in the enclosing parser is still assumed.

```text
aspect manuscript test
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- dynamic_slice_order_stays_in_the_proving_branch nested_slice_loans
```

The mixed shared and exclusive slice regression at `89728332e`
failed in CI because rejection moved to linearity. Reproduction on
the rebuilt Stage 2 guest gave E0301 on the shared slice. The updated
test requires the precise span and checks the accepted object is
unchanged. Native object qualification is pending.

## Chapter 1 contextual bracket dispatch (#7802)

**Owner review requested for all manuscript changes.** The Rust and
self-hosted parsers now distinguish the six endian primitive names from
ordinary index names and accept a float constructor in an index.
The earlier behavior treated the wire names as index operands and
`f32::from_bits` and `f64::from_bits` as type arguments.

The isolated Rust syntax unit suite passed 47 tests, including 35
bracket forms. A Stage 2 Wasm guest exercising those forms returned
42. The extracted decision and contextual-word module agreed byte for
byte with optimization disabled and with the total Lean proof module.
Lean 4.35.0 replayed ten theorems over 404 declarations with no macro
markers and only `propext`, `Classical.choice` and `Quot.sound`.
This checks the decision on supplied codes and the wire spelling
recognizer. It leaves source tokenization, trivia filtering, member
lookahead and recovery correspondence open.

```text
cargo +1.100.0 test --locked -p vesper-syntax --lib
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- stage2_bracket_predictions_match_lowering --exact
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER
```

## Chapter 1 significant-token lookahead (#7802)

**Owner review required for all manuscript and evidence changes.**
For every token table shorter than `2^32` rows, every position through
the table end and every 32-bit offset, `lookahead_exact` relates the
generated index, kind and word readers to a filtered list of raw row
numbers. It covers arbitrary runs of trivia, an empty list and offsets
past the end. On a missing row it preserves the implementation's
unsigned token count minus one, including wraparound on an empty table.
`argument_decision` proves agreement of the open and fuelized parser
initializers on the generic-call predicate for all sufficiently large
fuel. This includes named rows, dynamic and qualified paths, wire types
and the float-constructor exception. It assumes no scanner classification
theorem. Correct classification from source bytes, complete grammar
equivalence and recovery remain open.

In a scratch snapshot the optimized and unoptimized Stage 2 CLI 147
lookup definitions and reports matched, including the combined binary
and bracket extraction. A changed `generic_call` totality report was
rejected. Lean 4.35.0 kernel replay of the ten new claims checked
44 required dependencies and 11,931 declarations with no macro markers.
Only `propext`, `Classical.choice` and `Quot.sound` occurred. This was
a focused replay through the parser proof. Reproduce the integrated
check with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.

## Chapter 1 associated-member dispatch (#7802)

**Owner review required for all manuscript and evidence changes.**
The production postfix parser now calls `bracket_call` for both the
call decision and the associated-member flag. The generated scan
converges on every start and end index, including an empty interval.
On an opening bracket, `member_opening` reduces the result to unbounded
natural-number depth on the significant tail. `raw_decision` specifies
both flags. `parsed_call` connects the open executable equations and
fuelized definitions to arbitrary token tables shorter than `2^32`
rows. Reachability of those parser states, token classification, complete
tree construction and recovery correspondence remain open.

In a scratch snapshot, Stage 2 CLI 148 emitted identical optimized and
unoptimized definitions and reports. Controls reject altered scan edges,
missing fuel companions, swapped flags, a changed head and an inverted
member branch. Lean 4.35.0 focused kernel replay checked 14 claims with
53 required dependencies over 12,496 declarations, no macro markers
and only `propext`, `Classical.choice` and `Quot.sound`.

The Stage 2 test built by Rust 1.100.0 against cached dependencies booted
the seed and passed all 39 cases. Four new cases check a member with
and without inner type arguments, trivia after a nested close, an ordinary
nested call and an uppercase index. Stage 2 formatting was unchanged.
Lint reported no denied findings or new warnings. Warnings in `parse.ves`
fell from 66 to 64 and `lower.ves` retained 95. Reproduction commands
include the integrated manuscript gate.

```text
vesper fmt --check packages/vesper-front/src/parse.ves
vesper fmt --check packages/vesper-ast/src/lower.ves
vesper lint packages/vesper-front/src/parse.ves --json
vesper lint packages/vesper-ast/src/lower.ves --json
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- stage2_bracket_predictions_match_lowering --exact
aspect manuscript test
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER
```

## Chapter 1 index events (#7802)

**Owner review required for all manuscript and evidence changes.**
The lowerer uses the parser's `Event` and `NodeKind` constants, and its
token-to-event loop now has the name `index_events`. The generated
position table stores the last token occurrence. `indexed_ahead`
connects table construction and search to the suffix after that event
when its position fits in 32 bits. `reads_index_iff` characterizes the
first visible event. Expression starts and range operators give a
positive result. Finish markers, other nodes and exhausted streams do
not. `marker_choice` checks the emitted node writers. For a visible
opening bracket, `bracket_stream` proves the path from parser consumption
through both forms of the lowerer's decision for arbitrary prior events
and any suffix that does not repeat the bracket token. It requires
fewer than `2^31` token rows and `2^32` events. Proving the entire
parser generates the appropriate suffix on each branch remains open.

Stage 2 CLI 148 emitted identical optimized and unoptimized definitions
and reports in a scratch snapshot. Negative controls rejected changed
marker and index users, missing fuel companions and changed loop edges.
Focused Lean 4.35.0 kernel replay checked 17 claims, 72 required
dependencies and 13,156 declarations with no macro markers. The only
axioms were `propext`, `Classical.choice` and `Quot.sound`. The fresh
seed-built Stage 2 test passed all 44 cases, adding four range forms
and a type argument after trivia. Formatting was unchanged. The partial
Stage 2 lint report had zero denied findings and 92 warnings, down from
95. Reproduce these checks with the commands under associated-member
dispatch above, including the integrated manuscript gate.

## Chapter 1 token order and retroactive markers (#7802)

**Owner review required for all manuscript and evidence changes.**
For every valid checkpoint and any original event count below `2^64`,
`checkpoint_exact` relates the executable backward copy and the
fuelized loop to insertion between the original prefix and suffix.
`ordered_parser`, `emitted_order`, `checkpoint_emits` and `bump_emits`
cover the initializer, node writers and token consumption across trivia.
For ordered streams, `ordered_ahead` supplies the occurrence and
uniqueness facts for the lowerer. It applies to a consumed token in a
table below `2^31` rows and an event sequence below `2^32` entries.
Global preservation by every parser path, including recovery, is open.

In a scratch snapshot, Stage 2 CLI 148 produced identical optimized and
unoptimized definitions and reports. Controls rejected an altered copy
edge and missing fuel companion. Lean 4.35.0 focused kernel replay checked
17 claims, 56 required dependencies and 13,251 declarations with no
macro markers and only `propext`, `Classical.choice` and `Quot.sound`.
Reproduce with `aspect manuscript test` and the integrated gate
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.

## Chapter 1 CST exhaustion and terminal token writes (#7802)

**Owner review required for all manuscript and evidence changes.**
The limited-input parser previously subtracted one from the token count
to skip the final EOF. This wrapped on an empty caller-supplied table.
The lexer ordinarily supplies a sentinel. Core and surface profiles now
share the exhaustion loop with the parser's depth and diagnostic limits.
It stops at the first EOF or the bound and retains all prior leaves.
For malformed limited tables this also preserves a final non-EOF row
and ignores rows past an early sentinel.

`drain_exact`, `drain_bounds`, `drain_frame` and `drain_cost` relate the
emitted loop and its fuel companion to the exact range of appended
leaves, cursor and unchanged fields. `limited_parser` composes the
initializer, start marker, loop and finish marker. `trivia_total` and
`bump_total` cover ordinary token consumption, even on all-trivia rows
or missing EOF. The order invariant uses at most `2^31` rows, in-range
cursors and token counts equal to actual table lengths. Source checks
bind the callers. A general proof for diagnostic dispatch, editor resets
and the surrounding recursive parser is still open.

Stage 2 CLIs 151 and 153 produced identical optimized and unoptimized definitions
and reports in a scratch snapshot. Negative controls changed a recovery
edge, fuel companion and caller sites. `vesper fmt --check` passed on
`packages/vesper-front/src/parse.ves`. Stage 2 `vesper lint` reported
partial coverage and 60 warnings, down from 64 with no new diagnostic.
Rust 1.100.0 formatting and a direct `rustc --test -Dwarnings` build
passed. `stage2_recovery_events_stop_before_eof` passed on the core and
surface limited paths, depth exhaustion, EOF-only and empty tables.
Reproduce with `cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io stage2_recovery_events_stop_before_eof -- --exact`.

Lean 4.35.0 focused kernel replay checked 18 claims, 71 required
dependencies and 13,392 declarations with no macro markers and only
`propext`, `Classical.choice` and `Quot.sound`. Reproduce with
`aspect manuscript test` and the integrated gate
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.

## Chapter 1 editor reset and contextual names (#7802)

**Owner review required for all manuscript and evidence changes.**
The extraction includes the production `editor_reset`, both scope
restoration loops, the initializer for diagnostics and the complete
`item_names` traversal. `restore_exact` preserves the prefix at any
mark for representable trails. `item_names_exact` handles every
significant row, both test settings, brace nesting, the four control
words and the existing-binding check. `editor_parser` connects the
reset to the new table and raw lookahead for any cursor through the
bound, less than `2^32` tokens and a 32-bit offset. It proves an empty
event stream, fresh diagnostics and cleared halt state. Parsing the
next item and its recovery decisions remains open.

In a scratch snapshot CLI 153 produced identical optimized and
unoptimized definitions and reports. Controls rejected changed
scope and insertion edges and missing fuel companions. CLI 170
reproduced the same report. Lean 4.35.0 focused kernel replay checked
32 claims, 174 required dependencies and 14,116 declarations with
no macro markers and only `propext`, `Classical.choice` and `Quot.sound`.
Reproduce with `aspect manuscript test` and the integrated gate
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.

Rust 1.100.0 formatting and direct `rustc --test -Dwarnings` compilation
passed. `stage2_editor_reset_reindexes_and_restores_scopes` passed on a
stale parser, duplicate declarations, a skipped test, and an empty
replacement. Reproduce with
`cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io stage2_editor_reset_reindexes_and_restores_scopes -- --exact`.

## Chapter 1 ranged lexer rows and parser dispatch (#7802)

**Owner review required for all manuscript and evidence changes.**
`ranged_tokens` previously computed a wrapping capacity for a reversed
range. It now preallocates the fresh kind column only for increasing
bounds using `with_capacity`, supported by the Lean extractor. Empty
and reversed ranges contain just EOF. `ranged_exact` and `copied_at`
cover the complete emitted loop. `copied_name` preserves symbol mapping
and source dispatch for a valid interval with the final offset taken
from the next row. `sentinel_offset` derives that offset from the last
token end used at the recovery and macro call sites.

`range_lookahead` composes the emitted copier and both parser profiles,
including initialization, reset and indexing. `range_registered`
transports a witnessed lexer row for `<=` or `+%` through these calls,
including a final copied operator, with the original precedence decision
and source registration. It requires the indicated raw row and offset,
only trivia between the cursor and operator, a completed lexer trace,
valid range, representable sizes and the interner history invariant.
The full lexer, declaration parser and caller equivalence are still open.

CLI 170 emitted identical optimized and unoptimized definitions and
reports. Controls rejected altered copy edges, range bounds, sentinel
offsets and missing fuel companions. Lean 4.35.0 focused kernel replay
checked 23 claims, 114 required dependencies and 14,354 declarations,
with zero macro markers and only `propext`, `Classical.choice` and
`Quot.sound`. Reproduce with `aspect manuscript test` and the integrated
gate `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.

Stage 2 `vesper fmt --check` passed on `packages/vesper-front/src/recover.ves`.
Stage 2 lint reported partial coverage with 54 warnings, down from
55 and no new diagnostic. Rust 1.100.0 formatting and direct
`rustc --test -Dwarnings` compilation passed. The Stage 2 regression
passed for both profiles, both operators, a contextual name, empty and
reversed ranges. Reproduce with
`cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io stage2_ranged_tokens_preserve_dispatch_rows -- --exact`.

## Chapter 1 outer lexical loop and limit exits (#7802)

**Owner review required for all manuscript and evidence changes.**
The two emitted `lex_tokens` control-flow graphs now yield `attemptIR`
alongside the successful-write projection. It retains the replacement
of the last kind and optional symbol at the token cap, the diagnostic
overflow error row, both limit flags and the diagnostic count passed to
the next iteration. The extractor checks the code append in `diag_push`
and rejects a mutation that clears the column. Mutated limit kinds change
the generated equations.

`lex_table_exact` proves that at most one more iteration than the token
budget suffices, even when a recognizer repeats a cursor. At sufficiently
large read depths, the executable and fuel equations give the same table,
including a final EOF row and aligned active columns. A result without
a limit flag supplies `Complete`. For any such table, `lex_table_read`
identifies the actual visit to every nonfinal row and gives the source
range at an operator boundary. Source lengths must fit 32 bits. The
non-punctuation recognizers and symbol storage still supply values at
the checked joins. Their concrete behavior, preflight, full diagnostic
contents and the surrounding parser remain open.

CLI 170 emitted identical optimized and unoptimized projections. Lean
4.35.0 focused kernel replay checked 10 claims, 54 required dependencies
and 14,448 declarations with no macro markers and only `propext`,
`Classical.choice` and `Quot.sound`. Reproduce with
`aspect manuscript test` and the integrated
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.

The standalone Stage 2 test passed for exact capacity, classified and
unclassified token exhaustion and both sides of the diagnostic limit.
Reproduce with
`cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io stage2_lexer_limit_exits_preserve_columns -- --exact`.

## Chapter 1 lexical entry points and preflight (#7802)

**Owner review required for all manuscript and evidence changes.**
The extraction includes all four bounded entry points and both default
calls. Because Vesper forbids `Slice` in a function value, the scanner
import is specialized to the caller’s immutable byte slice. The extractor
checks the forwarded source and inout diagnostic operands, and rejects
altered bindings and missing totality reports. The diagnostic formatter
receives the original failure kind, limit, observed count and retained
length. Its byte output remains a parameter.

`emitted_preflight` identifies the first failed bound. `rejection_facts`
proves that the rejected table is empty and one E0003 is appended at
0..0. `entry_accepted_iff` proves that an overflow while scanning does
not set the rejection bit. `entry_execution` and `default_tables` connect
the entry points to the outer loop using the original diagnostic count,
classification mode, profile and limits. The source length must fit 32
bits. Other token recognizers, identifier updates and final scanning
diagnostics still require concrete correspondence.

CLI 170 produced identical optimized and unoptimized equations and
reports. Lean 4.35.0 focused replay covered 15 claims, 61 required
dependencies and 14,656 declarations with zero macro markers and only
`propext`, `Classical.choice` and `Quot.sound`. Reproduce with
`aspect manuscript test` and the integrated gate
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
The standalone Stage 2 regression passed at every ceiling, each invalid
configuration boundary and an oversized source, and distinguished
profile-specific punctuation and raw symbol policies. Reproduce with
`cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io stage2_lexer_entry_profiles_and_preflight -- --exact`.

## Chapter 1 parser depth and exhaustion (#7802)

**Owner review required for all manuscript and evidence changes.**
The extraction adds `diag_push_limit`, `exhaust`, `enter`, `record` and
their support routines. `label_execution` proves termination of the
label cleanup loop. `cleared_labels` identifies the maximal stale suffix
when the label count is representable. Each pop truncates the label
text at the removed label’s byte offset. `push_exact` and `retained_code`
show the exact diagnostic replacement at capacity, assuming an initial
count within a positive budget for the code count formula.

`depth_exact` covers entry at the limit, excessive expression height,
ordinary calls and calls after the parser has already halted. On the
first exhaustion, `exhaustion_frame` proves that the emitted diagnostic
write and drain preserve the original token table, depth and ordered
leaves under the incoming order invariant and at most 2^31 raw rows.
The formatter still supplies the diagnostic bytes. Full recursive
caller and language equivalence remain open.

CLI 170 emitted identical optimized and unoptimized equations and
reports. Mutations of the label loop edge and missing fuel companions
were rejected. Lean 4.35.0 focused kernel replay checked 17 claims,
77 required dependencies and 14,958 declarations with zero macro
markers and only `propext`, `Classical.choice` and `Quot.sound`.
Reproduce with `aspect manuscript test` and the integrated gate
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.

The expanded standalone Stage 2 test passed normal parsing, zero-depth
exhaustion with and without existing diagnostics, preservation of the
earlier label and deletion of two stale labels. Reproduce with
`cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io stage2_recovery_events_stop_before_eof -- --exact`.

## Chapter 1 parser entry, return and header state (#7802)

**Owner review required for all manuscript and evidence changes.**
The extraction now includes `expr`, `primary`, `postfix`, `binary_operand`,
`binary`, `dexpr`, `restricted`, `type_args` and `pattern` from the front
end. Their own inner parser bodies are typed imports. The control flow
around them, including exhaustion and the height check, uses the emitted
definitions. The argument list includes the precedence threshold and
pipeline flag. `wrapper_total` characterizes every return, including
refused entry and a halt inside the imported operation. `wrapper_depth`,
`unit_total` and `header_total` show restoration of the original depth
and applicable header flag for arbitrary inner results. `wrapper_order`
transports ordered events when the invoked body preserves their order,
the token table and its count. Proving those conditions for every inner
operation and completing the grammar correspondence remain open.

CLI 170 produced matching optimized and unoptimized equations and
reports. Controls reject altered edges and missing fuel companions.
Lean 4.35.0 focused kernel replay checked 16 claims, 83 required
dependencies and 15,160 declarations with zero macro markers and only
`propext`, `Classical.choice` and `Quot.sound`. Reproduce with
`aspect manuscript test` and the integrated gate
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.

The new standalone Stage 2 test passed both core and surface parsing of
operator expressions with indexing and generic calls and a match with
nested type arguments. It exercises every depth budget from 0 through
31, checking restoration, complete consumption and the transition from a
single depth-limit diagnostic to success. Reproduce with
`cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io stage2_parser_restores_depth_across_expression_entries -- --exact`.

## Chapter 1 parser precedence and depth dispatch (#7802)

**Owner review required for all manuscript and evidence changes.**
The extraction includes the front end's `binary_inner` loop with typed
imports for recursive bodies, diagnostics, surface operators and place
inspection. `infix_dispatch` follows the generated branch graph from
the loop head for arbitrary parser states and thresholds. It checks
option and cast classification, priority of custom operators, binding
power, equality at the minimum, early exit and transfer to the depth
test. `arithmetic_dispatch` connects that actual branch to the
lowerer's `binary_step` for core `<=` and `+%` at every shared minimum.
`infix_gate_exact` supplies sufficient fuel for both height and entry
limits, including exhaustion, uniformly in the continuation.
`infix_kind` checks the next split. Full loop consumption, recursive
calls, return preservation and grammar equivalence remain open.

CLI 170 produced matching optimized and unoptimized equations and
reports. Extraction controls rejected changed edges and missing fuel.
Lean 4.35.0 focused kernel replay checked 12 claims, 56 required
dependencies and 15,807 declarations, with zero macro markers and only
`propext`, `Classical.choice` and `Quot.sound`. `aspect manuscript test`
passed. Reproduce integrated verification with
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.

The standalone Stage 2 probe passed grouping on both sides of a
comparison, equal precedence, parentheses, mixed multiplication,
comments, all four casts, invalid targets and a missing right operand.
Reproduce with
`cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io stage2_infix_grouping_matches_lowering -- --exact`.

## Chapter 1 parser operator consumption and recursion (#7802)

**Owner review required for all manuscript and evidence changes.**
The parser masked every token kind into the 128-slot precedence table,
so a malformed byte could alias an assignment or arithmetic token. The
new guard returns zero outside the table. `unknown_operator` checks the
entire rejected range against the generated front end and lowerer.
`binary_core` proves agreement over every token byte and every shared
minimum. It checks enabled state, flags, left or right association, the
recursive floor and AST tag. The kernel exhausts the finite byte domain
for the static power and proves the minimum comparison symbolically.

`infix_read_total` covers place validation, diagnostics, trivia and token
consumption. `infix_operand_total` checks recursive wrapper selection and
depth restoration. `core_iteration` composes these with entry and both
limits from the head of the actual core loop through its immediate
return, cast entry or post-operand continuation. The fuel bound is
independent of the continuation. Imported inner bodies, formatting,
valid-place inspection, surface readers and the remaining loop blocks
still need end-to-end correspondence.

CLI 248, including the guard, matched CLI 237's regenerated equations
byte for byte. Both matched optimized and unoptimized output, including
the report, and rejected the extraction controls. Lean 4.35.0 replayed
the 12 prior infix and 19 new claims together, with 144 required
dependencies, 15,986 declarations, zero macro markers and only
`propext`, `Classical.choice` and `Quot.sound`. Reproduce with
`aspect manuscript test` and
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.

The standalone Stage 2 probe passed all high token bytes, boundaries,
assignment chains, valid and invalid wrapping places, option fallback
chains and malformed operands. Reproduce with
`cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io stage2_infix_grouping_matches_lowering -- --exact`.
CLI 237 formatting was unchanged. Lint reported zero denied findings
and the same 60 warnings by rule, function and message as the baseline.

## Chapter 1 infix assembly, cast recovery and loop termination (#7802)

**Owner review required for all manuscript and evidence changes.**
`infix_assemble` and `result_fields` follow the generated ordinary,
wrapping and checked-write branches, including spans, purity and exact
word arithmetic. `marker_frame` and `surface_assemble` check both
surface markers at a valid event checkpoint. `cast_total` follows
the generated cast test, trivia, invalid-target recovery and height
recording. `core_step` composes one complete iteration, including both
back edges, for arbitrary callback results and every core parser
entering the loop at a shared byte-sized precedence floor.

`loop_total` proves termination and a unique result from the loop head.
The open continuations and fuel-indexed blocks agree for all sufficiently
large budgets, independent of checkpoint and of the final open
continuation. The proof uses a decreasing rank based on the remaining
32-bit height space, assigning zero to a halted parser. It requires a
core parser with three height levels of headroom above its depth cap,
and preservation of those two properties by the imported recursive
expression bodies and error handler. It assumes no cursor progress
from those imports. Establishing the premises for the complete grammar,
including the prefix, primary and postfix paths, remains open.

Using the equations regenerated with CLI 248, focused Lean 4.35.0 replay
checked 32 new claims and the refactored `infix_read_total`, 146 required
dependencies and 16,346 declarations. There were zero macro markers and
only `propext`, `Classical.choice` and `Quot.sound`. Reproduce with
`aspect manuscript test` and
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.

Both standalone Stage 2 probes passed, including invalid cast targets
before an operator or closing brace and a mixed expression with checked
writes, chained casts, wrapping updates and option fallback. The depth
probe checks budgets 0 through 31 in both profiles. Reproduce with
`cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io -- --exact stage2_infix_grouping_matches_lowering stage2_parser_restores_depth_across_expression_entries`.

## Chapter 1 prefix dispatch and binary wrapper (#7802)

**Owner review required for all manuscript and evidence changes.**
`prefix_exact` follows the generated prefix check, including token
consumption and the recursive call at power 24, or the postfix path
with its incoming pipeline flag. `start_shape` checks negated literals,
unary height, source span and purity. `binary_inner_total` links the
opening checkpoint to the entire core infix loop and its final result.
`inner_unique` proves independence from the open equations' base
procedures. `binary_operand_total` substitutes that program into the
operand wrapper at the actual gate state and checks depth restoration,
early refusal and result recording.

This requires a shared byte-sized minimum, the core profile and enough
height room for a checked write. The error handler and imported recursive
binary, expression and postfix bodies must preserve the profile and
height bound. These premises still need proof for the concrete imports.
The result does not establish whole-parser grammar equivalence.

With the CLI 248 equations, focused Lean 4.35.0 replay checked 13 new
claims and two previous claims, 84 required dependencies and 16,467
declarations. It reported zero macro markers and only `propext`,
`Classical.choice` and `Quot.sound`. Reproduce with
`aspect manuscript test` and
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
Both standalone Stage 2 tests passed, including all four unary starts,
an incomplete unary operand and the depth boundary sweep on both
profiles. Reproduce with
`cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io -- --exact stage2_infix_grouping_matches_lowering stage2_parser_restores_depth_across_expression_entries`.

## Chapter 1 parser error reporting (#7802)

**Owner review required for all manuscript and evidence changes.**
The extracted error handler reads the current significant token's start
and end, stores E0002 and the byte offset into the message buffer, and
appends the supplied UTF-8 bytes. A halted parser is unchanged. Reaching
the diagnostic budget invokes the generated exhaustion and drain logic.
`error_exact` checks both generated interfaces at all caps, including
zero. `error_frame` establishes depth, token count, tokens, event order
and the exact halt condition for ordered inputs with representable
event indices. `binary_with_errors` supplies the binary loop with this
handler under the preceding core and height hypotheses. The remaining
imports include the recursive bodies and limit message formatter.

Focused Lean 4.35.0 replay of the CLI 248 equations checked seven claims,
45 required dependencies and 16,529 declarations with zero macro markers
and only `propext`, `Classical.choice` and `Quot.sound`. Reproduce with
`aspect manuscript test` and
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
Both standalone Stage 2 tests passed, including the exact diagnostic
bytes and spans after multibyte trivia and the zero, one and default
diagnostic caps. Reproduce with
`cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io -- --exact stage2_infix_grouping_matches_lowering stage2_parser_restores_depth_across_expression_entries`.

## Chapter 1 concrete limit diagnostics (#7802)

**Owner review required for all manuscript and evidence changes.**
`decimal_exact` checks each recursive layer of the generated writer
against decimal digits. Twenty layers suffice for all 64-bit inputs.
`decimal_read` proves numeric read-back, ASCII range and absence of
leading zeroes on nonzero values for arbitrary naturals.
`render_exact` checks both generated formatter interfaces for every
resource, initial buffer, limit, observed value and retained length.
`parser_limit` uses the wrapping successor, while `lexer_limit` uses
the supplied observation. `emitted_diagnostic` connects the message
to the retained bytes, offset, code, span and labels. `binary_diagnostics`
supplies both callbacks in the core binary theorem. The recursive
parser imports, general diagnostics and grammar equivalence remain open.

Focused Lean 4.35.0 replay of the equations from CLI SHA-256
`8dec64af0ef4689ff8066058783e71ffc9cc1ae55be5bdd37cbb69547e016259`
checked twelve
claims, 61 required dependencies and 16,608 declarations with zero macro
markers and only `propext`, `Classical.choice` and `Quot.sound`.
Reproduce with `aspect manuscript test` and
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
Both standalone Stage 2 tests passed, including all five resource names,
the maximum word, wrapping observation, nonempty buffer and the exact
diagnostic at zero budget. Reproduce with
`cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io -- --exact stage2_infix_grouping_matches_lowering stage2_parser_restores_depth_across_expression_entries`.

## Chapter 1 wrapping update paths (#7802)

**Owner review required for all manuscript and evidence changes.**
`place_runs` and `place_exact` cover the entry and 39 generated blocks
of the backwards `wrapping_place_at` scan, including early exits, trivia, byte offsets
and the decreasing token index. `place_language` and `place_recognized`
characterize acceptance by the reversed sequence of significant names
and dots. The root may be `self`, but a member may not. Contextual names
use the generated predicate.

`lower_place` proves that the core parser and lowerer produce the same
wrapping decision when they share token and index columns, token count,
cursor and left span start. `place_decision` checks the invalid-place
diagnostic branch. `binary_places` instantiates the generated reader and
diagnostic callbacks for the full core loop. This does not establish
the shared columns and span across the whole parser or the recursive
body hypotheses.

Focused Lean 4.35.0 replay of the CLI 305 equations checked twelve
claims, 97 required dependencies and 13,898 declarations with zero macro
markers and only `propext`, `Classical.choice` and `Quot.sound`.
Reproduce with `aspect manuscript test` and
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
Both standalone Stage 2 probes passed, including names, member chains,
trivia, contextual names, calls, indexing, malformed paths and both
empty intervals. Reproduce with
`cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io -- --exact stage2_infix_grouping_matches_lowering stage2_parser_restores_depth_across_expression_entries`.

## Chapter 1 generated expression dispatch (#7802)

Owner review required. Gaps 10 and 21 remain open. The expression body
agrees with the ordered dispatch through all 82 generated blocks. The generated
bump and binary entry fuel programs supply their calls.
Other recognizers are typed parameters. The expression variants and
postfix body still need preservation proofs, and the cycle between the
binary body and expression dispatch still needs to be closed.

Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
The optimized and unoptimized CLI545 operator modules and reports agreed.
The extraction rejected changing the default binary floor. Focused Lean
4.35.0 kernel replay checked 16,720 declarations for 16 claims with 77
required dependencies. The only axioms were `propext`, `Classical.choice`
and `Quot.sound`, with no macro markers.

## Chapter 1 recursive binary fixed point (#7802)

Owner review required. Gaps 10 and 21 remain open. Unary and ordinary
operand paths retain their generated bump results. Every live recursive
binary call begins at a strictly greater depth and uses a byte precedence
floor. Under the core and height bounds, all sequences of unfoldings agree
on the output after enough layers. The resulting fixed point supplies the
same recursive function to the generated inner parser, operand wrapper
and repeated cast proof. Expression and postfix bodies still need their
frame proofs. Surface parsing and general executable correspondence are
also open.

Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
Focused Lean 4.35.0 kernel replay checked 16,328 declarations for 33 new
and nine affected claims with 176 required dependencies. The only axioms were
`propext`, `Classical.choice` and `Quot.sound`, with no macro markers.

## Chapter 1 parser index through repeated binary calls (#7802)

Owner review required. Gaps 10 and 21 remain open. The cast path now
records both generated bump computations. Starting from parser
initialization, the specified prefix transitions retain the index across
depth refusal, diagnostics and complete core binary traces. Under the
classified table, spelling and trivia conditions, a continuing cast step
selects the certified grammar decision and consumes the accepted target
before checking the resulting height. The expression, recursive binary
and postfix bodies still need to preserve the index in general.

Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
Focused Lean 4.35.0 kernel replay checked 16,248 declarations for 19 new
claims and three strengthened or affected proofs with 94 required dependencies.
The only axioms were `propext`, `Classical.choice` and `Quot.sound`,
with no macro markers.

## Chapter 1 generated long-name helpers (#7802)

Owner review required. Gaps 10 and 21 remain open. The emitted word
reader, spelling classifier, identifier hash and long-symbol comparison
converge. The hash needs room for the last word stride. Every ordinary
identifier in a successful classified table within the source and row
bounds supplies this room. The cast proof now includes the generated
interner at the reached target. Other recognizers and preservation of
the saved parser index through recursive calls remain open.

Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
Focused Lean 4.35.0 kernel replay checked 16,003 declarations for 18 claims
with 78 required dependencies. The only axioms were `propext`,
`Classical.choice` and `Quot.sound`, with no macro markers.

## Chapter 1 generated interner probe fuel (#7802)

Owner review required. Gaps 10 and 21 remain open. The generated fuel
definitions for interning, probing and insertion agree at every sufficient
depth with the terminating traversal. Short names require the table and
kind invariants. Longer names additionally need convergence for the hash,
symbol comparison and lower-case classification helpers.

Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
Focused Lean 4.35.0 kernel replay checked 15,812 declarations for 11 new
claims and one refactored preservation proof with 63 required dependencies.
The only axioms were `propext`, `Classical.choice` and `Quot.sound`,
with no macro markers.

## Chapter 1 interner invariant for every classified row (#7802)

Owner review required. Gaps 10 and 21 remain open. Every reached prefix
of the classified lexer preserves the slot layout, occupancy and contextual
target invariant under the 32-bit row bound. The capacity needs at most 33
index bits. This establishes the integer target test without an assumed
interner state. It does not establish lossless storage of arbitrary symbol
identifiers in the narrower token field. Production probe fuel and helper
correspondence, other recognizers and the remaining parser still need proof.

Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
Focused Lean 4.35.0 kernel replay checked 15,748 declarations for 16 new
claims and three generalized proof paths with 96 required dependencies.
The only axioms were `propext`, `Classical.choice` and `Quot.sound`, with
no macro markers.

## Chapter 1 cast correspondence across a full token table (#7802)

Owner review required. Gaps 10 and 21 remain open. The lexer with the
emitted identifier recognizer now supplies both the cast and target
reads, their writes, and the target's successful suffix. The indexed
parser retains its lookup through the trivia run and bump. This requires
a successful run, in-range rows separated by trivia, the parser index
and the interner invariant at the actual target prefix. Other recognizers,
the full interner and recursive parser still need correspondence proofs.

Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
Focused Lean 4.35.0 kernel replay checked 15,714 declarations for 12 claims
and 71 required dependencies. The only axioms were `propext`,
`Classical.choice` and `Quot.sound`, with no macro markers.

## Chapter 1 indexed cast target context (#7802)

Owner review required. Gaps 10 and 21 remain open. The generated index
and both bump paths now supply the target position after an operator,
including arbitrary trivia before and after it. The proof requires the
parser to retain the index, a preceding cast token, and a successful
classified row and suffix with the table invariants. These conditions
still need to be established across the entire front end.

Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
Focused Lean 4.35.0 kernel replay checked 15,648 declarations for 11 claims
and 53 required dependencies. The only axioms were `propext`,
`Classical.choice` and `Quot.sound`, with no macro markers.

## Chapter 1 ordinary identifier dispatch (#7802)

Owner review required. Gaps 10 and 21 remain open. The generated lexer
projection now distinguishes the ordinary lower-case call from the raw
loop fallback. Both actual source readers converge to that call on ordinary
prefixes. Every checked integer target enters this branch. This leaves the
table and parser-position invariants, other recognizers, and whole-program
execution correspondence open.

- Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
  Focused lexer extraction from the optimized and unoptimized CFGs agreed.
  Interchanging the position and packed-word operands changed the result
  on both paths. Lean 4.35.0 kernel replay checked 15,609 declarations for
  nine claims and 42 required dependencies. The only axioms were `propext`,
  `Classical.choice` and `Quot.sound`, with no macro markers.

## Chapter 1 identifier scanning and keyword classification (#7802)

Owner review required. Gaps 10 and 21 remain open. The emitted packed-byte
comparison and scalar fallback return the maximal ASCII continuation span
for any starting position through end of input and a representable length.
The span supplies the zero-free prefix and rules out escaped dispatch in
the symbol writer. For a successful classified row with a ready table and
sufficient space, the lower-case kind and the parser's cast decision at
that row hold together exactly for grammar target spellings. The full
lexer still needs to establish the dispatch and table invariants across
rows. The parser must still reach the corresponding context.

- Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
  The focused optimized and unoptimized lookup extractions agreed.
  Lean 4.35.0 kernel replay checked 15,569 declarations for 24 claims and
  99 required dependencies, with only `propext`, `Classical.choice` and
  `Quot.sound` and no macro markers.
- Reproduce with `cargo +1.100.0 test -p vesper-cli-tests --test verify_extract_cli`
  using `VESPER_CLI_WASM`, `WASMTIME_BIN` and `VESPER_LEAN`. The focused
  binary built with prebuilt dependencies passed
  `lean_models_utf8_and_sequence_mutation`,
  `constant_array_literals_follow_the_declared_element_types` and
  `lean_report_exposes_the_checked_loop_companion_and_rejects_omitted_obligations`.
  These cover scalar constants, computed table indexes, class-mask
  boundaries, empty and sliced searches, shadowed methods and refusal
  of missing loop obligations.

## Chapter 1 interner growth and contextual preservation (#7802)

Owner review required. Gaps 10 and 21 remain open. The emitted slot insertion
and growth blocks and their fuel companions agree at all sufficient depths,
including every collision path. Initialization and ordinary or escaped
lower-case rows preserve the occupancy and contextual invariants, assuming
sufficient width for the next identifier and doubled slot count. The
source decision uses depths computed from the current table. This still
requires preservation for other kinds, production fuel correspondence for
the complete probing path and parser context throughout a run.

- Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
  Focused Lean 4.35.0 kernel replay checked 15,392 declarations for 38 claims
  and 154 required dependencies with only `propext`, `Classical.choice` and
  `Quot.sound` and no macro markers.
- Reproduce with `cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io -- --exact stage2_lexer_entry_profiles_and_preflight`
  with Stage 2 and Wasmtime configured. The focused test binary built
  with prebuilt dependencies passed. The regression checks the half-full
  boundary, the first insertion requiring a larger table, and repeated
  escaped and plain spellings.

## Chapter 1 symbol probing and integer target spellings (#7802)

Owner review required. Gaps 10 and 21 remain open. The lower-case
classifier, interner, token storage and contextual read now connect to
the checked grammar decision. The proof covers every probe chain on a
table with power-of-two capacity, a free slot and consistent contextual
codes. The number of probes is bounded by the capacity plus one, including
the initial address before masking. It assumes a plain lower-case token,
no zero byte in the prefix, sufficient identifier width and a parser at
the corresponding slot. Hashing, long-name comparisons and the result of
growth may vary arbitrarily. Establishing table preservation, production
fuel correspondence and the parser context throughout a run remains open.

- Reproduce the integrated checks with
  `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
  Focused CLI431 optimized and unoptimized projections agreed and ten
  added control-flow mutations were rejected. Lean 4.35.0 kernel replay
  checked 15,143 declarations for 22 claims with 103 required dependencies,
  no macro markers and only `propext`, `Classical.choice` and `Quot.sound`.
- `aspect manuscript test` passed for the updated evidence matrix.
- Reproduce with `cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io -- --exact stage2_lexer_entry_profiles_and_preflight`
  with Stage 2 and Wasmtime configured. The focused test binary built
  with prebuilt dependencies passed. The regression checks the
  eight-byte boundary, distinct longer identifiers sharing their entire
  packed prefix, and repeated lookup of each spelling.

## Chapter 1 contextual symbol tags (#7802)

Owner review required. Gaps 10 and 21 remain open. For plain lower-case
names, the interning call receives the packed bytes of the source spelling.
The parser at the corresponding slot reads the returned contextual byte
after any successful suffix scan. The link to the grammar still requires
proving the result of interning and the parser position in each context.

- Reproduce the integrated checks with
  `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
  The focused CLI399 optimized and unoptimized projections agreed and
  the mutation controls passed. Lean 4.35.0 kernel replay checked 14,797
  declarations for 16 claims with 72 required dependencies, no macro
  markers and only `propext`, `Classical.choice` and `Quot.sound`.
- Reproduce with `cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io -- --exact stage2_lexer_entry_profiles_and_preflight`
  with Stage 2 and Wasmtime configured. The focused Rust test binary built
  with prebuilt dependencies passed with escaped and plain integer names
  before and after slot growth, both with and without classification.

## Chapter 1 cast scanner and grammar choices (#7802)

Owner review required. Gaps 10 and 21 remain open. The emitted scanner
recognizes `as%`, `as?` and `as|` in three bytes. The new proof connects the
source spelling to the stored token and indexed parser kind. For every
target code the emitted test accepts precisely the image of the checked
grammar choices. For every packed word it accepts exactly an encoded
integer target. The checked grammar step covers every continuation and
stack at positive fuel, including invalid second terminals. These results
do not prove that every target code in an actual parser run comes from
the corresponding source spelling or that complete traces agree.

- `aspect manuscript grammar-evidence -- LEAN` passed with Lean 4.35.0.
  The Rust export contained 701 rules, 74,312 decisions and 170 traces.
  SHA-256 was `5f99341e0e066c2b58ce6e15413abf31dab18ed493c6321ad042cd9743ad0306`.
  The checker rejected a missing integer target and an extra float target.
- Reproduce the integrated checks with
  `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
  Focused optimized and unoptimized scanner projections agreed, including
  the width and branch controls. Kernel replay checked 14,713 declarations
  for 18 scanner, classifier and parser claims with 107 required dependencies,
  no macro markers and only `propext`, `Classical.choice` and `Quot.sound`.
  The certificate imports the same standard library as the generated parser
  to avoid regenerating a standard byte-array equation in the joint closure.
- Reproduce with `cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io -- --exact stage2_infix_grouping_matches_lowering`
  with Stage 2 and Wasmtime configured. The focused test target passed for
  chained conversions, trivia, missing and invalid targets and separated
  operator bytes. Rust formatting and compilation with warnings denied passed.

## Chapter 1 shebang recognition (#7802)

Owner review required. Gaps 10 and 21 remain open. The scanner projection
now extracts the shebang branch, its two line-ending constants, the loop
backedge and both exits. The proof identifies the allowed offset from the
source bytes, proves that the loop ends before the first CR or LF or at EOF
and carries the result through the bounded scanner. It leaves identifiers,
strings and other recognizers outside the extracted branches as parameters.

- Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
  Focused optimized and unoptimized Stage 2 projections agreed. Controls
  rejected a changed cursor helper and detected a changed loop exit. Lean
  4.35.0 replayed 12,584 declarations for 13 claims with 90 required
  dependencies, no macro markers and only `propext`, `Classical.choice`
  and `Quot.sound`. This is the focused closure, not a full chapter run.
- Reproduce with `cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io -- --exact stage2_lexer_entry_profiles_and_preflight`
  with Stage 2 and Wasmtime configured. The focused test target passed for
  bare EOF, the UTF-8 mark followed by a shebang, CRLF, LF and a misplaced
  marker. Rust formatting and compilation with warnings denied passed.

## Chapter 1 scanner choices from source bytes (#7802)

Owner review required. Gaps 10 and 21 remain open. The scanner projection
now follows the actual token and end-offset computations for the initial UTF-8
mark and the two option operators. The theorem compares every byte lane in
the loaded word with source indexing, including zero padding. It identifies
the exact three mark bytes and transfers these choices through the bounded
scanner for every sufficiently deep reader. Other recognizers and symbol
updates remain parameters. This does not establish complete lexer or parser
correspondence.

- Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
  Focused optimized and unoptimized Stage 2 extraction agreed, including
  negative controls changing each option width. Lean 4.35.0 replayed 12,475
  declarations for nine claims including the existing transfer theorem,
  with 67 required dependencies, no macro markers and only `propext`,
  `Classical.choice` and `Quot.sound`. This count excludes other theorem groups.
- Reproduce the execution checks with `cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io -- --exact stage2_lexer_entry_profiles_and_preflight stage2_infix_grouping_matches_lowering`
  with Stage 2 and Wasmtime configured. Both probes passed in a focused
  build of that target, including offsets after the mark, paired and single
  punctuation and EOF. Rust formatting and compilation with warnings denied
  passed.

## Chapter 1 grammar certificate decoding (#7802)

**Owner review required for all manuscript and evidence changes.**
`Wire.file_exact` proves that the reader accepts exactly canonical
encodings of records with valid fields. This includes the final line
ending, tagged terminal and nonterminal symbols, decimal indices and the
difference between empty success, exhaustion and rejection. `Wire.loaded`
proves preservation of rule and trace order, fact membership and the
decision at every name and lookahead pair. `Wire.accepted` connects
the received text to the prediction theorem and the execution theorem
for every input and budget. `short_derivation` and `rejection_sound`
distinguish an insufficient budget from a definitive rejection.

Both commands below passed in a scratch snapshot using Lean 4.35.0.
The fresh Rust export had 220,928 records and the same SHA-256 as the
prediction certificate below. Lean checked all 701 rules, 74,312 decisions
and 170 recorded outcomes. Kernel replay checked 676 declarations for
34 claims with 88 required dependencies, no macro markers and only
`propext`, `Classical.choice` and `Quot.sound`.

The checker rejects missing
final line endings, carriage returns, noncanonical integers, unknown
symbol tags, malformed traces and repeated decisions. Existing negative
checks for missing facts, changed alternatives and additional keys remain
in place. This covers the received certificate. A general proof that the
Rust implementation exports its entire state faithfully, a proof of its
execution and correspondence to production parsing remain open.

```text
aspect manuscript test
aspect manuscript grammar-evidence -- LEAN
```

## Chapter 1 prediction certificates (#7802)

**Owner review requested for all manuscript changes**, including §2.2,
Appendix A.1, the review tracker and this record.

`aspect manuscript grammar-evidence -- LEAN` exports the encoded grammar,
FIRST and FOLLOW facts, and the replayed decision table from the
`vesper-syntax` unit test. Use an absolute path to Lean 4.35.0.
The task checks theorem dependencies, replays the kernel and runs the
checker over those data. It fails if no certificate is produced.

The integrated Aspect task passed with the same certificate digest as
the isolated run. In isolation, all nine LL(2) tests passed. The
checker accepted 701 production rows with 32,938 FIRST words, 112,806
FOLLOW words and 74,312 decisions. It rejected missing FIRST and FOLLOW
facts, a missing selector, changed alternatives and an extra key. Lean
matched all 170 Rust outcomes for empty, nested, truncated and invalid
inputs across the tested budgets. The export SHA-256 was
`5f99341e0e066c2b58ce6e15413abf31dab18ed493c6321ad042cd9743ad0306`.
Kernel replay of 16 theorems reached 322 declarations with no macro
markers and only `propext`, `Classical.choice` and `Quot.sound`.

The proof is universal over tables that pass the finite checker.
Checking the concrete data and comparing executions do not prove the
Rust serializer, fixed-point implementation or production parser
correct. The printed shorthand, contextual classifications and error
recovery still need full correspondence proofs.

## Chapter 1 mutable interner and UTF-8 extraction (#7802)

**Owner review requested** for the string extraction description, evidence
matrix, review status and validation entries.

The optimizer proposals at `be8b1d71a` passed the 21 guest tests and
nine CLI controls. The cache suite passed ten tests, the typed suites
passed 28 and the authority suite passed 15. The draft rendered to 321
pages and passed QPDF. The second native compiler build was still
running after the older one exited on SIGKILL during object generation.

The mutable lookup checks use the production initializer, insertion
and growth bodies. The 34 new claims replayed in isolation over 6,943
declarations. All dependencies were present, without macro markers and
with only `propext`, `Classical.choice` and `Quot.sound`. Ten altered
control-flow or report cases were rejected. The histories are bounded
by representable identifiers and byte offsets. This proof assumes
successful allocation and does not establish parser provenance.

The follow-up history audit replayed eight claims over 6,965 declarations
with all 29 dependency checks, no macro markers and the same three axioms.
It establishes first-occurrence numbering and the exact case in which
an operator is absent. At `c243ebd6c` all ten CLI controls, 21 guest
tests and 16 authority tests passed. In particular both sections of
the Lean report use the UTF-8 byte count for `Str.len()` and extraction
still refuses unsupported substring ranges and separate ghost proofs.

```text
env VESPER_LEAN=LEAN VESPER_CLI_WASM=CLI.wasm WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli -- lean_matches_intern_growth_reuse_and_operator_ids lean_report_exposes_the_checked_loop_companion_and_rejects_omitted_obligations --test-threads=1
```

At `cfc392fca`, the frozen Chapter 1 audit replayed 907 theorems.
At `be8b1d71a`, the draft publication check passed for 321 pages,
999 matrix theorems and 43 Lean blocks. These are snapshot results.
The follow-up module replay for the interner covered five more
theorems over 8,177 declarations and all 21 registered dependencies.
It found no macro markers and only the same three axioms. The proof
uses the extracted lookup equations at sufficient depth and preserves
the operator IDs at each eligible visit. It assumes a supplied search.

**Owner review requested for the fold registration evidence.** The
isolated lookup audit of the actual `fold_operators` loop checked
ten theorems over 7,078 declarations, all 34 dependencies and the
same three axioms, with zero macro markers. Optimized and unoptimized
CLI reports agreed. Given the loop runs, its wrapping-add slot remains
stable through later insertions. It does not register the comparison
operator. Parser dispatch and the originating slices remain open.

A separate insertion trace included collisions, repeated names, the empty
string, multibyte UTF-8, overlapping prefixes, growth and the final
operator lookup. Stage 2 Wasm, the emitted executable Lean and the
500-fuel companion returned 12770997732759272746. The scalar-boundary
and resize probes returned 17051505540345259097 and 5650440230.
The extractor declines string slicing in a loop where a byte-array
slice would omit the UTF-8 boundary check.

```text
cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli -- lean_models_utf8_and_sequence_mutation string_bytes_only_converts_the_resolved_read_only_method
cargo +1.100.0 test --locked -p vesper-stage2-gate --test cli_front -- cli_front_answers_as_recorded --exact
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
```

## Chapter 1 optimizer proposals (#7802)

**Owner review requested** for the evidence matrix, tracker and validation record.

At `c847763be`, the chapter and bootstrap audits passed with 897 and 751
claims. The draft PDF passed `qpdf --check` after locating QPDF on the
local path. The initial combined draft command lacked QPDF. The next
live chapter audit read a newer Forge proof after generating the previous
extraction. Repeat against a frozen checkout of the same revision.

The optimizer now supplies its emitted proposal closure to the checked
entry. The closure checks dispatch results before search and decodes the
actual returned expression. It can reject a plan even if the initial
candidate fits. Lean 4.35.0 replayed all six new proofs over 7,546
declarations in isolation. The audit found all required dependencies,
no macro markers and only `propext`, `Classical.choice` and `Quot.sound`.
The result holds for arbitrary returned plans. It does not prove that
search always succeeds or that every backend lowers arbitrary programs
correctly.

```text
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
aspect manuscript check-draft -- WASMTIME CLI.wasm LEAN TYPST PDF
```

## Chapter 1 checked optimizer entry (#7802)

**Owner review requested** for the evidence matrix and progress records.

At `3ed21a0fb` the chapter and bootstrap checks passed with 850 and 704
claims. The new optimizer entry checks the raw table and returns its rows
to the rest of the optimizer. A failed validation leaves the AST unchanged.
A successful visit uses a complete table with sorted spans. Lookup and
proposal are still arguments to the extracted function.

Lean 4.35.0 replayed the six new entry claims in isolation over 7,473
declarations. All required dependencies were present, with no macro
markers and only `propext`, `Classical.choice` and `Quot.sound`.
The guest test adds a trailing word to a complete table from the checker
and checks the unchanged handler and the returned row count. All 21 guest
tests passed. The composed CLI SHA-256 was
`9f21c10d2b7b65e086674c8af12db5074ebcbad04d9186f67b8f992f499cd9f0`.
Formatting passed on 82 Vesper files. Stage 2 lint reported 2,059 inherited
diagnostics including 76 partial reports. Handwritten Rust passed rustfmt,
and Clippy passed with warnings denied. Rustfmt also reported differences
on the generated binding outside `src/`. As documented in
`docs/maintenance/porting-a-crate.md`, the build checks this file against
the generator. The sandbox Cargo run passed 25 tests with four existing
benchmark ignores. The checked-in and generated bindings matched byte for
byte. Automation policy and the Bazel package query passed.

```text
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena_checked_source_specialization_preserves_both_observables
aspect manuscript test
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
aspect manuscript bootstrap-evidence -- WASMTIME CLI.wasm LEAN WAL.wasm CORE.wasm WAC
```

## Chapter 1 Forge resolver mixed record streams (#7802)

**Owner review requested** for the three resolver writers, evidence matrix, gap 22 and this record.

The two new writer functions contain the former binder and reference output statements verbatim. Substitution at their call sites recovered the original source byte for byte. `stream_result` derives the operation cursor positions across arbitrary interleavings from the emitted header, valid writer inputs, uninterrupted output and updates confined to header indices. The gate result retains the earlier collection, graph and session contracts. The proof still needs the resolver to select and supply the right records, correct token indices and successful unrelated host field lookups.

Optimized and unoptimized extraction matched. Lean 4.35.0 compiled the extracted and proof modules. Four kernel replay requests checked all 406 Forge theorems and registered dependencies. Only `propext`, `Classical.choice` and `Quot.sound` occurred. Aspect rejected redirected binder control flow and changed binder and reference cursor strides.

The six linked Rust 1.100.0 test suites passed 91 tests on both objects. The new test covers increasing binder scope counts and correct rejection positions after interleaved references. An isolated comparison over seeds 0 through 1999 in `tests/corpus` produced byte-identical resolver results, next scope and symbol probes, and authority gate decisions for the same inputs. It compared `world!` and `gate_world!` outputs before and after factoring, using `case(seed)` and `gate_spec(seed)`. Vesper formatting and Rust formatting passed. Stage 2 lint was identical to baseline with zero diagnostics and partial compiler graph analysis. The Clippy driver passed on the changed test target. Native and standalone Stage 2 builds of the factored source produced the same x86-64 object (SHA-256 `b91c265b1d21281dcf7bbed1cac85c80a66f54d2144d21caec5c83c27fd2cbc2`). The 39 exports and generated Rust bindings matched the original build.

Use the two Forge library build commands below, then run these checks. The full chapter command also performs publication checks, which the isolated replay does not cover.

```
vesper fmt --check crates/vesper-forge/vesper/src/resolve.ves
wasmtime run --dir . CLI.wasm lint crates/vesper-forge/vesper/src/resolve.ves --json
cargo +1.100.0 test --locked -p vesper-forge --test authority --test fragment --test hygiene --test typed_function_parameters --test typed_quote --test typed_tuple
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER
```

## Chapter 1 Forge resolver operation records (#7802)

**Owner review requested** for the origin pool description, evidence matrix, gap 22 and this record.

`emitted_operation` proves the emitted and fuelled `push_op` loops agree on every resolver state with a representable pool and valid start. Extraction keeps the resolver state and renames its record enum to avoid a name collision with the gate. `operation_cursor` checks each record at its boundary with an arbitrary following suffix. `operation_result` supplies the token positions and generated origins for the gate. The result assumes the resolver states and operations correspond, counts fit the host, origin lookups succeed and collection order and membership obey their contracts. Selecting operations, producing valid indices and reaching each record boundary in the full resolver remain open.

Use the definition search commands below. Regeneration matched with and without optimization. Aspect rejected a changed loop edge, origin table construction, origin selection and cursor offset. All 42 linked authority tests passed. `resolver_orders_repeated_origins_and_clears_the_pool_before_the_next_call` covers repeated origins encountered in reverse identifier order, a subsequent operation and denial only on the first. Rust formatting and the Clippy driver passed. Lean 4.35.0 compiled the extracted and proof modules. Four kernel replay requests checked all 393 Forge theorems and registered dependencies. Only `propext`, `Classical.choice` and `Quot.sound` occurred.

## Chapter 1 Forge creation and resolved ancestry (#7802)

**Owner review requested** for expansion provenance, evidence matrix, gap 22 and this record.

`created_ids` relates the emitted mint and begin decisions to a chronological log of registrations and consumed but unused identifiers. `collect_tokens` proves a sufficient bound for the unbounded resolver traversal and `visits_unique` proves the resulting key list is unique for the same inputs. The accumulator models key membership, independent of tree iteration order. `resolved_result` derives finite ancestry under the source transition, record lookup and numbering contracts. It assumes token origins refer to registered expansions and generated origins come from those tokens. It does not certify arbitrary deserialized fragments or compiled Rust.

Use the definition search commands below. Regeneration included the emitted counter and rejected altered mint arguments, counter increment, parent index and resolver parent selection. All 41 linked authority tests passed. `resolver_keeps_nested_ancestry_across_an_unused_id_and_exhaustion` covers an unused identifier after failed splice allocation, unfinished and foreign parents, the last valid identifier, exhaustion and accepted nested output. Rust formatting and the Clippy driver passed. Lean 4.35.0 compiled the extracted and proof modules. Four kernel replay requests checked all 385 Forge theorems and registered dependencies. Only `propext`, `Classical.choice` and `Quot.sound` occurred.

## Chapter 1 Forge accepted expansion and audit metadata (#7802)

**Owner review requested** for the successful return description, evidence matrix, gap 22 and this record.

`host_result` relates the gate output and decoding to the final host result. The successful branch preserves its supplied fragment, graph version and session and carries the audit version extracted from Rust. `accepted_stamps` proves membership in both directions against expansion keys and the macro and caller registries. These checks retain the table, ancestry and metadata premises below. The fragment is an arbitrary supplied value. Linking its construction to the typed gate tables and compiled Rust remains open.

Use the definition search commands below. Aspect rejected altered schema, session, graph version, getter, fragment and ambiguous or oversized schema declarations. Regeneration added only `AUTHORITY_SCHEMA_VERSION` to the extracted Lean source. The linked queue build passed all 40 authority tests. `successful_gate_preserves_session_graph_version_schema_and_fragment` exercised a maximum session, empty and Unicode versions including embedded NUL and newline, and rejection without declarations. Rust formatting and the Clippy driver passed. Lean 4.35.0 compiled the extracted and proof modules. Three kernel replay requests checked 374 Forge theorems and the registered dependencies. Only `propext`, `Classical.choice` and `Quot.sound` occurred.

## Chapter 1 Forge rejection for absent declarations (#7802)

**Owner review requested** for the declaration requirement, evidence matrix, gap 22 and this record.

`stamp_cover` proves the declaration records for each expansion in the packed fragment. `host_report` preserves them through all subsequent operations. `decoded_gate` proves that every missing policy or ceiling forces a rejection containing the corresponding violation, under the same ancestry, capacity and host collection assumptions as below. This covers an empty operation list. Fragment construction and the compiled host still need independent verification.

Use the definition search commands below. The generated source matched the incomplete declaration run. The linked queue build passed 39 authority tests. `literal_without_operations_still_checks_every_expansion_declaration` exercised all four combinations of policy and ceiling presence with zero operations. Rust formatting and the Clippy driver passed. Lean 4.35.0 compiled the full module and three kernel replay requests checked all 369 Forge theorems. The dependency report covers package declarations, so it checks `absence_event` against `resolved_member` while `List.mapM_cons` belongs to the Lean standard library. Only `propext`, `Classical.choice` and `Quot.sound` occurred.

## Chapter 1 Forge gate with incomplete declarations (#7802)

**Owner review requested** for the gate report description, evidence matrix, gap 22 and this record.

`dispatch_ready` and `gate_ready` separate traversal from the positive permission theorem. `host_report`, `host_events` and `decoded_gate` now need source-rooted ancestry for each generated origin but no longer require present declarations. Each emitted denial has a present, in-range grant reference. The earlier equivalence with typed permissions still assumes declared policies and ceilings.

Use the definition search commands below. The generated source matched the metadata run. The linked queue build passed all 38 authority tests, Rust formatting and the Clippy driver. With an absent outer policy and caller ceiling, `absent_outer_and_caller_declarations_preserve_a_transitive_inner_denial` checked both missing declarations and the inner denial. Supplying all three grants accepted the transitive operation. Lean 4.35.0 compiled the full module and three kernel replay requests checked all 363 Forge theorems, their registered dependencies and the axiom policy. Only `propext`, `Classical.choice` and `Quot.sound` occurred.

## Chapter 1 Forge gate metadata and collections (#7802)

**Owner review requested** for the gate metadata description, evidence matrix, gap 22 and this record.

Use the definition search commands below. Aspect checked host field reads and collection calls, rejecting changes to origin and authority indices, macro versions and result collection. The generated source matched the graph fault run. Lean 4.35.0 compiled the full proof and three kernel replay requests checked all 357 Forge theorems and the declared dependencies. Only `propext`, `Classical.choice` and `Quot.sound` occurred.

`host_report` now proves the relevant index bounds throughout the traversal. `host_events` resolves the records, including authority witnesses, graph faults, denials and stamps. `decoded_gate` proves the rejection or audit result, exact membership, deduplication, final-value selection for stamp keys and order of both audit lists. It uses registry version projections, one token per operation, the note directory, lawful key orders and the earlier host gate assumptions including declarations. Session, schema and graph version passthrough, Rust compilation, native calling conventions and correspondence with the executing component are separate obligations.

The queue build passed all 37 authority tests. Two nested expansions of the same caller produced one missing-ceiling violation. With a ceiling present they kept distinct expansion stamps, including a maximum version, and the inner origin survived audit decoding. Rust formatting and the Clippy driver passed.

## Chapter 1 Forge gate report cursor (#7802)

**Owner review requested** for the gate cursor description, evidence matrix, gap 22 and this record.

Use the definition search commands below. Aspect checked the Rust cursor methods, per-branch read order for all seven tags and both variable-length loops. Changes to cursor advancement, fault length, witness width, denial count or denial tag reads failed the checks. The combined extraction matched the fault decoder run. Lean 4.35.0 compiled the full proof and three kernel replay requests checked all 341 Forge theorems and declared dependencies. Only `propext`, `Classical.choice` and `Quot.sound` occurred.

`host_report` derives a full sequence of records for the emitted gate and proves that decoding its output succeeds and preserves every word. The proof covers variable-length rejection paths, denials, audits and graph faults under the gate table and permission assumptions above. `report_faults` identifies the nested faults. The structural cursor checks do not prove Rust semantics. Resolving restored indices to the host metadata and collecting the records into public results are separate obligations.

All 36 authority tests passed on the queue build. A mixed report with two different denial paths, a source operation, an unresolved edge and an empty audit preserved the two rejected authorities and the intervening fault. Rust formatting and the Clippy driver passed.

## Chapter 1 Forge graph fault decoding (#7802)

**Owner review requested** for graph fault decoding, the evidence matrix, gap 22 and this record.

Use the definition search commands below. The Rust extraction now includes the package, item, path, note and unresolved path offsets. Changing the note counter, swapping definition coordinates or shifting a note or path cursor failed the source checks. Two Stage 2 builds gave the same combined Lean source (SHA-256 `65a8f55c012525ffc099431030d93f41b027f81a4f50256ed545c8b1d16e7715`). Lean 4.35.0 compiled the complete proof. Three kernel replay requests validated all 319 Forge theorems and the declared dependencies with only `propext`, `Classical.choice` and `Quot.sound`.

`GraphFailure` preserves the fault words on every failing traversal, including evidence of absence or an unresolved edge of the selected definition. Under the same graph and host-size bounds, `emitted_fault` verifies the graph decoder's final cursor and source of the fault, and `gate_fault` verifies that the gate appends the complete payload. `packed_notes` supplies the note directory bound from sequential numbering. The Rust bindings and decoding the complete sequence of gate records remain separate obligations.

The queue build passed all 35 authority tests, including an empty note, a Unicode string with a NUL, maximum package and item values, and an earlier unreachable node inserted after a cached lookup. Rust formatting and the Clippy driver passed.

## Chapter 1 Forge host gate tables (#7802)

**Owner review requested** for the gate directory and permission description, evidence matrix, gap 22 and this record.

Use the definition search commands below. Aspect checks the Rust header positions, offset reservation and writes, ordered dictionaries, projection of expansion origins, parent and operation rows, and gate binding. Changes to the offset, source projection, parent lookup, origin row or gate argument failed the source checks. Optimized and unoptimized extraction still gave the same generated source as the graph walk branch run. Lean 4.35.0 compiled the full proof. Three kernel replay requests checked all 312 Forge theorems and the declared dependencies. Only `propext`, `Classical.choice` and `Quot.sound` occurred.

`packed_gate` derives the index, grant and operation reads for arbitrary variable-length runs. `host_gate` derives the gate trace from numbered host records and typed operations. `host_dispatch` verifies the audit decision against typed grants on the successful lookup branch. A finite invocation path to source has distinct identifiers, so its length is bounded by the expansion directory. The trace requires these paths, the relevant policies and caller ceilings, search and collection contracts, a common graph dictionary and representable input sizes. Source checks do not certify Rust compilation, native binding behavior, generation of the input graph or expansion records, or the interpretation of the entire output.

All 34 authority tests passed on the queue build. A source-only operation between generated calls preserved the later expansion index and did not trigger a macro denial. The final call failed on a missing exact grant and succeeded with a matching effect grant. Rust formatting and the Clippy driver passed.

## Chapter 1 Forge typed authorities and success decoding (#7802)

**Owner review requested** for the interning and decoding description, evidence matrix, gap 22 and this record.

Use the definition search commands below. Aspect checks the Rust authority and effect collections, numbering and grant lookups, the operation words, the host call and the success cursor. Mutations redirecting the search, authority rows, grant lookup, path coordinates record insertion or the handler effect package failed those checks. The extracted Lean source still has SHA-256 `542f6f1b3512f74558613ab1ecd50280e8396f83432d45afbd9e953c3035acaf`. Lean 4.35.0 compiled the full proof and three kernel replay requests checked the 278 Forge theorems and their declared dependencies. Only `propext`, `Classical.choice` and `Quot.sound` occurred.

`host_use` and `host_handler` relate the fuelled graph routines to typed host requirements on arbitrary input rows under the graph bounds. They cover initial handler rules and show that the success decoder reaches the end of the report, reading distinct keys and the recorded paths converted to 32-bit coordinates. `interned_grants` covers exact and effect matches and absent keys. The collection contracts assume unique keys below the absence marker, a correct search, the specified unions for authorities and effects, and host-sized counts. Node and edge identifiers are already encoded. Source checks bind the Rust operations to these contracts. They do not verify the Rust language, standard library, FFI, graph construction from executable code, fault decoding or the full gate tables.

All 33 authority tests passed on the queue build, including colliding text and integer displays, distinct packages, maximum definition coordinates and absent grants. Rust formatting and the Clippy driver passed.

## Chapter 1 Forge reachable requirements (#7802)

**Owner review requested** for graph traversal, the evidence matrix, gap 22 and this record.

Use the definition search commands below. The combined extraction remained byte-identical to the graph walk branch run (SHA-256 `542f6f1b3512f74558613ab1ecd50280e8396f83432d45afbd9e953c3035acaf`). Lean 4.35.0 checked the complete Forge proof. Two kernel replay requests checked 253 theorems and the declared dependencies. Only `propext`, `Classical.choice` and `Quot.sound` occurred. The queue build passed 31 authority tests. The new handler regression covers a missing final node, a self-loop, a repeated rule, a disconnected fault and the empty initial witness. Rust formatting and the Clippy driver passed.

`emitted_graph` proves sufficient fuel and exact success or failure for packed indirect, use and handler operations. It proves uniqueness and membership of success keys by induction over the emitted edge and queue loops, including cycles and first-match lookup. `graph_gate` now discharges both graph calls and the successful response layout inside the emitted gate. The proof assumes the operation and expansion directories, origin data and recorded policies for applicable authorities. It requires packed graph words below the address bound, node, rule and visit indices below the absence marker, room for additions and enough output space for a maximal simple path per authority. At least one more queue check than the size of the supplied finite set of possible visits suffices.

The result concerns the packed graph. Connecting compiler and host construction, interning and decoding to actual component and callback execution remains open.

## Chapter 1 Forge graph walk branches (#7802)

**Owner review requested** for graph traversal, the evidence matrix, gap 22 and this record.

Use the definition search commands below. Aspect now checks every executable successor in the extraction, including the wrapper and all `requirements_in` blocks. It checks the entry argument order and rejects changed insertion and handler branches. Isolated optimized and unoptimized extraction and reports matched. Two Stage 2 builds produced the same combined Lean source (SHA-256 `542f6f1b3512f74558613ab1ecd50280e8396f83432d45afbd9e953c3035acaf`). Lean 4.35.0 kernel replay checked 217 Forge theorems in two requests with only `propext`, `Classical.choice` and `Quot.sound`. The declared dependencies passed.

The local step proofs cover packed direct inputs, calls, handlers, unresolved edges, queue visits and exhaustion. Entry proofs cover indirect, use and handler operations. `emitted_requirements` connects the wrapper to the graph index and the enclosed lookup. These implications still require valid intermediate states and matching results for the invoked branches. A proof deriving them for the entire traversal from the input graph remains necessary.

The queue build passed all 30 authority tests, including the order of faults across a queued missing node, a handler rule and a later unresolved edge. Rust formatting and the Clippy driver passed.

## Chapter 1 Forge graph report writers (#7802)

**Owner review requested** for graph reports, the evidence matrix, gap 22 and this record.

Use the definition search commands below. Isolated Aspect checks compared optimized and unoptimized extraction and reports, rejected changed path and record branches and verified declared dependencies. Two Stage 2 builds produced identical combined Lean source (SHA-256 `5b1582528b50a269e26a5d3c32abff9d14a7170083af496bbbe3422b6c9279c7`). Lean 4.35.0 kernel replay checked all 200 Forge theorems in two requests. Only `propext`, `Classical.choice` and `Quot.sound` occurred.

`success_records` proves that the success blocks of `requirements_in` serialize stored columns into the gate's actual packed records given enough address space. `reported_permission` and `reported_rejection` connect those records to operation permission and the rejection payload. The fault block proofs cover indirect calls, missing initial and nested rules, missing nodes and unresolved edges with note indices. The Rust host uses a final match arm for unresolved edges. The proofs do not establish which branch the enclosing walk reaches, whether it builds complete columns or how the host decodes them.

All 29 authority tests passed against the queue build, including exact fault variants, a noninitial note and paths of several lengths. Rust formatting and the Clippy driver passed.

## Chapter 1 Forge handler witnesses (#7802)

**Owner review requested** for requirement collection, the evidence matrix, gap 22 and this record.

Use the definition search commands below. Isolated Aspect checks compared optimized and unoptimized extraction and reports and rejected redirected rule and witness branches. Two Stage 2 builds emitted identical combined Lean source (SHA-256 `d449fb391d8631c736d3e20fb2c5b634e13496da22f122424a3339f94bec427b`). Lean 4.35.0 kernel replay checked all 180 Forge theorems in two requests. The declared dependencies passed and only `propext`, `Classical.choice` and `Quot.sound` occurred.

`emitted_add` proves that a repeated authority leaves the entire state unchanged and a fresh one adds the supplied witness. `packed_handler` proves first-match lookup, exact collection and failure exactly on a missing rule, given an encoded graph, room for the authority records, representable path length and rule indices below the sentinel. `handler_witnesses` preserves prior records and uniqueness in the column encoding. Offsets here use word arithmetic. The reader still needs the aggregate path sizes to fit. The enclosing traversal, fault and success serialization and host coverage remain open.

The queue build passed all 28 authority tests including a missing handler rule, an empty rule and overlapping requirements from a caller, rule and handler body. Rust formatting and the Clippy driver passed.

## Chapter 1 Forge path reconstruction (#7802)

**Owner review requested** for path reconstruction, the evidence matrix, gap 22 and this record.

Use the definition search commands below. Isolated Aspect checks compared optimized and unoptimized extraction and reports, rejected redirected reversal and parent branches, and checked declared dependencies. Two Stage 2 builds produced identical combined Lean source (SHA-256 `993c8df4fa23f3ccb724b5dfcc5eaf19dd857007408c483dd0ad15c701ec4255`). Lean 4.35.0 kernel replay checked all 163 Forge theorems in two requests using only `propext`, `Classical.choice` and `Quot.sound`.

`emitted_reverse` covers all representable array lengths. `emitted_path` proves that the parent walk, including its two reversals, produces exactly the package and item columns of a walk from the root. `queue_witnesses` lifts that result to every reachable definition under the complete successor schedule and sentinel bound. Reading edges, collecting requirements, handling faults and serializing results in `requirements_in` remain separate obligations.

The compiled Forge object from the queue check passed all 27 authority tests, including odd and even path lengths, an empty handler rule path and a singleton handler witness. Rust formatting and the Clippy driver passed.

## Chapter 1 Forge visit queue (#7802)

**Owner review requested** for queue traversal, the evidence matrix, gap 22 and this record.

Use the definition search commands below. Forge now inserts both root forms and discovered children through `enqueue`. The native and Stage 2 builds produced the same object (SHA-256 `36fc29b259d84633ab447e685db2e14b64645428d0f6a46ff4be93a16aa7f4a6`) and the native binding was unchanged. All 26 authority tests passed, including repeated edges, cycles and two traversal orders for the first parent in fault and success paths. Rust formatting, the Clippy driver and Vesper formatting passed. Stage 2 lint reported zero diagnostics with partial analysis.

Isolated Aspect checks compared optimized and unoptimized extraction and reports, rejected a changed insertion branch and verified required dependencies. Two Stage 2 builds emitted identical combined Lean source (SHA-256 `14ad8330e3b9d2459dbda7edb47c1371a167984a241ae50dc633b69b75ae108c`). Lean 4.35.0 kernel replay checked all 154 Forge theorems in two requests. Only `propext`, `Classical.choice` and `Quot.sound` occurred.

`emitted_enqueue` covers the production insertion routine. Given complete successor lists for a finite domain whose indices fit below the sentinel, `enqueue_closure` iterates those emitted calls from cleared state and proves sufficient fuel, exact reachability, uniqueness and decreasing parent indices. `graph_visits` specializes the result to call and handler targets when their count is below the sentinel. It does not prove that `requirements_in` reads those lists, handles faults correctly, builds the required paths or emits all authorities.

## Chapter 1 Forge definition search (#7802)

**Owner review requested** for the search description, the evidence matrix, gap 22 and this record.

Use the dispatch and reporting commands below with `crates/vesper-forge/vesper/src/authority.ves` for formatting and lint. The node, rule and visited checks now use the same `find_definition` routine. The native and Stage 2 Forge builds produced the same object (SHA-256 `6bcddc7e5f568e0fe5865d74e73e4d2e205870e7d4aba2c472db7decce211ade`) and the native binding was unchanged. All 25 authority tests passed, including a cycle with shared package and item numbers and a missing pair whose two numbers occur separately. Rust formatting, the Clippy driver and Vesper formatting passed. Stage 2 lint reported zero diagnostics with partial analysis.

Isolated Aspect checks compared optimized and unoptimized extraction and reports, rejected a redirected item comparison and checked the dependencies of all 135 Forge theorems in two Lean 4.35.0 kernel replay requests. Only `propext`, `Classical.choice` and `Quot.sound` occurred. Two Stage 2 builds produced identical combined Lean source (SHA-256 `e47923d4b7e51f4dc59b011672ee6a9a3469e9f28051e950832069fa3882c106`).

`emitted_find` proves sufficient fuel and the exact scan on arbitrary words. `indexed_search` proves first-match and absence behavior for packed graph columns whose indices are strictly below the sentinel. The visited table still needs its invariant throughout traversal. These proofs alone do not establish graph closure.

## Chapter 1 Forge graph index (#7802)

**Owner review requested** for the graph index, the evidence matrix, gap 22 and this record.

Use the dispatch and reporting commands below. The isolated Aspect run extracted all 19 blocks of `graph_index` and read the edge tags from the Rust host. Optimized and unoptimized extraction and reports matched. Two Stage 2 builds emitted identical combined Lean source (SHA-256 `6161a200a6a353ce5cad234483409d2211db60b4d1422f7b0c93c1b9e9eda37b`). Lean 4.35.0 kernel replay checked 3,127 constants across 126 Forge theorems with no macro markers and only `propext`, `Classical.choice` and `Quot.sound`. The declared dependencies passed.

`emitted_index` establishes agreement with the fuelled code on arbitrary words. For every packed graph shorter than the word address space, `packed_index` proves the package, item and body positions for all node and rule rows. `indexed_gate` removes the index assumption in the gate trace. The proof still assumes an encoded graph and sufficient fuel and valid results for `requirements_in`. Rust construction, graph closure and execution coverage remain open.

All 24 authority tests passed against the compiled Forge object, including an unresolved edge after a call and handler, an empty node and a lookup of the final node and rule. Rust formatting and the Clippy driver passed.

## Chapter 1 Forge gate traversal (#7802)

**Owner review requested** for gate traversal, the evidence matrix, gap 22 and this record.

Aspect extracted the gate and authority routines together with the public `fg_gate` entry. It checked all 291 omitted executable declarations against their fuel companions, including the two fused entries. The call checks rejected a changed success branch, a redirected graph lookup and swapped graph arguments. Two Stage 2 builds emitted identical combined Lean source (SHA-256 `0ce609b722e85e7e02d37b00b41241c88c795f8bcc73621ea36fbc4c1c4a1d65`). The isolated Aspect run checked optimized and unoptimized code and reports and the declared dependencies. Lean 4.35.0 kernel replay checked 2,768 constants across 111 Forge theorems with no macro markers and only `propext`, `Classical.choice` and `Quot.sound`.

`emitted_gate` proves agreement for the extracted gate wrapper and the operation trace. It assumes the graph index and requirement calls yield the stated results at sufficient fuel, the operation and expansion tables are encoded, and successful graph responses meet the layout, origin and grant hypotheses. Graph traversal, host table construction, decoding and coverage of actual execution remain open.

Use the dispatch and reporting commands below. Renaming the scratch field to `ancestors` distinguishes it from the `chain` function during extraction. Both compilers produced the same object as before this rename, and the generated Rust binding matched. All 23 authority tests passed against the compiled Forge object, including source, graph fault, pure expansion and later denial in one fragment. Rust formatting, the Clippy driver and Vesper formatting passed. Stage 2 lint reported zero diagnostics with partial analysis.

## Chapter 1 Forge rejection records (#7802)

**Owner review requested** for rejection records, the evidence matrix, gap 22 and this record.

Aspect now reads the selected field and tag declarations from `crates/vesper-forge/src/port/authority.rs` and includes them in `ForgeExtracted.lean`. The isolated extraction checked optimized and unoptimized code and reports, rejected duplicate declarations and a changed absence marker, and checked theorem dependencies. Two Stage 2 builds emitted identical combined Lean source (SHA-256 `f7d60cf1c3da5ae2c5d221fad0a713460ca31e9ded07a5e3622ccbdf5d0a0ee9`). Lean 4.35.0 kernel replay checked 2,010 constants across 98 Forge theorems with no macro markers and only `propext`, `Classical.choice` and `Quot.sound`.

In a separate scratch copy, changing only Rust's `REC_EXCEEDS` from 6 to 8 and regenerating the extraction caused Lean to reject `rejection_payload`. The proof assumes a packed witness and a nonempty chain whose maximum denial count fits. It checks the emitted words, leaving Rust interning, table construction and decoding semantics open.

Use the requirement reporting commands below. The 22 authority tests passed against the compiled Forge object. The new Rust test decodes two successive rejections with different witness and denial counts. Rust formatting and the Clippy driver passed.

## Chapter 1 Forge key collection (#7802)

**Owner review requested** for key collection, the evidence matrix, gap 22 and this record.

The extracted `collect_keys` and `set_insert` functions cover the backward scan and shift, duplicate detection, and clearing scratch from the preceding operation. `collected_dispatch` composes the emitted collection, ordering and dispatch without a key completeness assumption. It proves membership for the permission decision. Ordering and uniqueness of the audit list, construction of the graph response and host encoding remain separate obligations.

Isolated Aspect extraction compared optimized and unoptimized code and reports, rejected a changed insertion branch and checked the dependencies. Two Stage 2 builds emitted identical Forge Lean source (SHA-256 `7f221ca471d20c564e4f9463c024b32a2fad135e5047bf6e88a0ede0eaf0aca3`). Lean 4.35.0 kernel replay checked 1,929 constants across 85 Forge theorems with no macro markers and only `propext`, `Classical.choice` and `Quot.sound`.

Use the dispatch and reporting commands below. The native compiler and Wasm CLI emitted identical x86-64 objects (SHA-256 `3faaca5735daa0af40be9f1ba7b20b4b42c6c4abb9b9b3ddfb1a698fa70182e5`). The generated binding matched. All 21 authority tests passed against the native object, including three successive operations with distinct and empty key lists. Rust formatting, the Clippy driver and Vesper formatting passed. Stage 2 lint reported zero diagnostics with partial analysis.

## Chapter 1 Forge requirement dispatch (#7802)

**Owner review requested** for the dispatch description, evidence matrix, gap 22 and this record.

The two origin and requirement loops now live in `dispatch_requirements` in `crates/vesper-forge/vesper/src/gate.ves`. The isolated Aspect check verified optimized and unoptimized extraction, rejected a changed branch and a changed argument at the production call site, and checked theorem dependencies. Two Stage 2 builds emitted identical Forge Lean source (SHA-256 `c74b05595a544dceadf7e6669804b4d39decfa0aa5ee3413d5e3ef9105306cbc`). Lean 4.35.0 kernel replay checked 1,703 constants across 74 Forge theorems with no macro markers and only `propext`, `Classical.choice` and `Quot.sound`. The proof assumes a complete key list, correctly encoded records and origins, representable lengths, present grant tables and complete paths within the expansion count. It covers the extracted dispatch. Calling it for every applicable operation and supplying those inputs are separate obligations.

The native compiler and Stage 2 Wasm CLI emitted identical x86-64 objects (SHA-256 `4a1754612f124ccf2a9e6fce99dca01a926dbd597ccc8155ba71dc29f191d0ee`). The generated Rust binding matched the checked-in file. All 20 authority integration tests passed against the native object, including separate denials at the two origins of a generated call with a spliced callee. Rust formatting, the Clippy driver and Vesper formatting passed. Changing the denial buffer emptiness check to `is_empty` resolved L0615. Stage 2 lint reported zero diagnostics with partial analysis.

Use the requirement reporting commands below and compare the two library builds with these commands.

```
vesper build --lib --lib-name forge --target x86_64-unknown-linux-gnu crates/vesper-forge/vesper -o forge-native.o --rust-binding forge-binding.rs
wasmtime run --dir . CLI.wasm build --lib --target x86_64-unknown-linux-gnu --lib-name forge crates/vesper-forge/vesper -o forge-stage.o --interface forge-stage.json
cmp forge-native.o forge-stage.o
cmp forge-binding.rs crates/vesper-forge/port/binding.rs
wasmtime run --dir . CLI.wasm lint crates/vesper-forge/vesper/src/gate.ves --json
```

## Chapter 1 Forge requirement ordering (#7802)

**Owner review requested** for record ordering, the evidence matrix, gap 22 and this record.

The isolated Aspect check compared optimized and unoptimized code and reports, rejected a changed match branch and verified theorem dependencies. Two Stage 2 builds emitted identical Forge Lean source (SHA-256 `6fe10a0210efb7ac15023253cab306d133aa4d8b4a412011d51f8aac65c3ef84`). Lean 4.35.0 kernel replay checked 1,503 constants across 58 Forge theorems with no macro markers and only `propext`, `Classical.choice` and `Quot.sound`. The proof covers the search and both loops, including absent keys and variable witness lengths. It assumes a correct record count, packed layout and representable lengths. Construction of the sorted keys and dispatch of the selected records are separate obligations.

Use the requirement reporting commands below. All 19 authority integration tests passed against the compiled Forge object, including reversed discovery order, three witness lengths and a repeated authority reached by a longer path. Rustfmt and the Clippy driver passed for the integration target.

## Chapter 1 Forge declaration reporting (#7802)

**Owner review requested** for declaration reporting, the evidence matrix, gap 22 and this record.

Isolated Aspect extraction checked optimized and unoptimized code and reports, rejected a changed stamp branch and verified the declared theorem dependencies. Two Stage 2 builds emitted identical Forge Lean source (SHA-256 `dd6286cf12de9be806162cb375a79864c82b06818301e238cb09ecaa830a2d2b`). Lean 4.35.0 kernel replay checked 1,331 constants across 52 Forge theorems with no macro markers and only `propext`, `Classical.choice` and `Quot.sound`. The proof covers every row of an encoded table, including the empty table and all combinations of missing declarations. Host construction and interpretation of these records remain separate obligations.

Use the requirement reporting commands below. All 18 authority integration tests passed against the compiled Forge object, including both missing declarations on a pure expansion. Rust formatting and the Clippy driver passed for the integration target.

## Chapter 1 Forge requirement reporting (#7802)

**Owner review requested** for the requirement check, evidence matrix, gap 22 and this record.

Isolated Aspect extraction compared optimized and unoptimized output and reports and rejected a changed policy edge. Two Stage 2 builds produced identical Forge Lean source (SHA-256 `69ab4fc14a68408a7391ec9d7d4010fc1204c50104b3447243127a0905377464`). Lean 4.35.0 kernel replay checked 1,163 constants across 49 Forge theorems with no macro markers and only `propext`, `Classical.choice` and `Quot.sound`. The extracted requirement proof covers both report loops, arbitrary initial scratch contents and the denial count bound. It assumes present grants and a complete path within the expansion count. Graph coverage, missing declarations and host encoding remain separate obligations.

All 17 authority integration tests passed against the compiled Forge object, including distinct denials and witnesses across successive requirements. Rust formatting and Clippy passed for the test target. Reproduce the integration suite with `cargo +1.100.0 test --locked -p vesper-forge --test authority`. The full publication command `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER` includes extraction and replay. The isolated run did not validate the PDF.

## Chapter 1 Forge parent traversal (#7802)

**Owner review requested** for the expansion table, evidence matrix, gap 15 and this record.

The isolated Aspect extraction checked the optimized and unoptimized code and reports, including the parent loop and both directory lookups. It rejected a changed parent edge. The two Stage 2 builds emitted identical Lean (SHA-256 `efb5b79a5041ac7e5d244b666be4f4af417f93b2e150b20cf2ff76533a3cec4d`). Kernel replay checked 831 constants across 23 theorems, without macro markers and with only `propext`, `Classical.choice` and `Quot.sound`. All 16 authority integration tests passed against the compiled Forge object, including a three-level quotation that distinguishes a middle macro denial from a caller denial.

Use the grant scan commands below. `chain_grants` assumes the host encodes complete paths and present grant tables. It composes the extracted checks. It does not prove graph completeness, execution of every check by the enclosing routine or construction of the host tables.

## Chapter 1 Forge grant scan (#7802)

**Owner review requested** for the discussion of grants, evidence matrix, gap 22 and this record.

The manuscript extraction now includes the production `permitted` loop from `crates/vesper-forge/vesper/src/gate.ves` and its word reader. The Aspect checks compared original and optimized executable definitions and proof reports and rejected changed control flow, definitions and result types. The two local Stage 2 builds produced the same `ForgeExtracted.report` (SHA-256 `075c9dd7a021385a5f8fd84af8bb822c0e72a8b7ab269f5772c62a6462ca6248`). The proof connects all 18 executable equations to the fuel scan at arbitrary lengths and accounts for the complete table layout using unbounded offsets.

The Forge kernel replay checked 615 constants for 15 theorems, with no macro markers and only `propext`, `Classical.choice` and `Quot.sound`. All 15 authority integration tests passed in an isolated Rust 1.100.0 test binary linked with the compiled Forge object. Reproduce with `cargo +1.100.0 test --locked -p vesper-forge --test authority` and `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`. The host's table construction, graph traversal and component import coverage still need proofs.

## Chapter 1 typed quotation parents (#7802)

**Owner review requested** for the quotation discussion, evidence matrix, gap 15 and this record.

All ten `quote_cache` integration tests passed in an isolated Rust 1.100.0 test binary linked with freshly built Forge and Forge runner objects. Reproduce with `cargo +1.100.0 test --locked -p vesper-forge-runner --test quote_cache`. Rejections on both a miss and a hit prevented a nested call. An authorized hit permitted a child. A caller mismatch without inputs and a distinct import of identical text both failed before dispatch. Input identity now costs one pointer comparison per input.

The composed Stage 2 CLI emitted identical optimized and unoptimized Lean. The Forge audit replayed 374 constants across three theorems without macro markers. `emitted_begin` depends on both `Vesper.fg_host_check_begin_expansion` and `Vesper.host_check_begin_expansion`, using only `propext`, `Classical.choice` and `Quot.sound`. The extraction resolves the utility import alias and checks the exported wrapper. The proof assumes accurate host status. The cross-tool authority boundary is still open.

## Chapter 1 aggregate resource accounting (#7802)

**Owner review requested** for the Forge discussion, evidence matrix, gap 22 and this record.

The Wasmtime limiter uses the same extracted Vesper decision for memory and table growth. In an isolated x86-64 Linux build, the native and composed Stage 2 compilers produced identical objects (SHA-256 `78a435a2176b8a785e828bc8d1a1f8df1bc58fe325e96e1452432eb227d58f3e`). The Rust test binary linked against that object passed 25 unit tests including 2,401 checked-arithmetic comparisons, aggregate overflow, declared maxima and rollback. Four existing benchmark tests were ignored. Stage 2 lint reported the existing L0204 allocation advisory in `transport_check_tokens`.

The optimized and unoptimized Forge extractions matched. Lean 4.35.0 replayed 331 constants with no macro markers. The audit confirmed the dependencies of `emitted_growth` on `Vesper.policy_growth` and of `emitted_limits` on `Vesper.request_limits` and `Vesper.AnvilIntegrationSafety.resourceLimits`. The only axioms in the two reports were `propext`, `Quot.sound` and `Classical.choice`. This checks the decisions given the supplied sizes. Coverage of host callbacks, all component imports and downstream effects remains open.

Reproduce the host suite with `cargo +1.100.0 test --locked -p vesper-loom-sandbox --lib`. The Forge extraction and audit run in `aspect manuscript verify`.

## Chapter 1 operator selection and evidence rows (#7802)

**Owner review requested** for the matrix, tracker and validation changes.

At `adc614e4b` the chapter and bootstrap checks passed with 834 and 688
claims. The next composed CLI has SHA-256
`d49e411bf26b876846663f108646afe21bf139536d94988b9fb94dad02b60693`.
The lookup and specialization replay checked 7,439 declarations in
isolation with only `propext`, `Classical.choice` and `Quot.sound`.
These results cover probing, spelling, index reconstruction and passing
the selected IDs to module traversal. They assume a consistent index
and leave the proposal function as a parameter. The 21 guest tests
included missing and swapped operator IDs. All passed, as did nine
CLI extraction controls. Stage 2 lint emitted 2,058 warnings across
81 files, with 76 partial reports. Comparison found no new warnings.

The earlier table put some citations in the scope column. The corrected
table pairs 160 citation cells with scope descriptions. Comparing the
quoted argument lists before and after regrouping found no missing names.
The new source check rejects incomplete rows and misplaced citations.
Reproduce the layout check with the commands below. The draft rendered
and the extracted text paired the operator results with their assumptions.
Full replay and publication are separate checks.

```text
aspect manuscript test
typst compile --ignore-system-fonts --root . docs/manuscript/main.typ /tmp/draft.pdf
pdftotext -layout /tmp/draft.pdf /tmp/draft.txt
```

## Chapter 1 reaper captures (#7802)

**Owner review requested** for the evidence matrix, gap 13 and this record.

Before the repair, the CLI accepted a reaper that wrote through a mutable
view of its own escrowed page. It also accepted a shared read in either
parameter order. All three ran and emitted AArch64 objects. The new check
collects all live loans first, then compares each ordinary capture and
its possible origins with those loans and earlier parameters. A Stage 2
guest using the parser and both `elaborate` and `elaborate_native` returned
42 for 15 cases, including overlapping, adjacent and empty ranges.

Isolated Lean replay of five new claims over the emitted checks verified
2,953 declarations and the expected dependencies, with no macro markers
and only `propext`, `Classical.choice` and `Quot.sound`. The arithmetic
covers all completions of the four optional endpoints. The pair proof
assumes correct owner and projection information. It leaves completeness
of capture collection and preservation through lowering open. Repeat
the production controls and replay with
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE`.

## Chapter 1 extraction and local operands (#7802)

**Owner review requested** for the saved-address proofs in the evidence
matrix and the accompanying review and validation entries.

At `ea5cb756e`, the chapter and bootstrap tasks passed with 805 and
659 claims. At `adc614e4b` the inclusive range report and composed CLI
were byte-identical before and after the wrapping operator cleanup.
The two allocator guests passed again. The merge with `58ae1a907`
uses main's named task offset helper and retains the call-count and
freestanding log fixes.

The next composed CLI SHA-256 is
`b9bc902f99664c9f1cdb91105d59843cb83a61a49e6d54ecbda697309153ff26`.
Nine CLI controls passed with Lean 4.35 selected. Add
`cfg_preserves_checked_little_endian_reads_and_utf8` to the eight CLI
filters below and set `VESPER_LEAN=LEAN`. The test includes a user
method with the intrinsic's spelling, unsupported widths and byte order,
UTF-8 length, a final complete word, a short read and maximal offset.
The loop control checks that the generated proof no longer references
a missing constant. The saved-address replay is detailed below.
The combined chapter and bootstrap checks are separate from these tests.

Formatting, Clippy, automation policy, Bazel package sync and manuscript
controls passed. Stage 2 lint succeeded on 80 files with 75 partial
reports and 2,050 warnings. The newly touched CFG and emission files
also had 23 and 45 warnings on the previous snapshot. No warning was
suppressed.

## Chapter 1 dispatch, table writes and range checks (#7802)

**Owner review requested** for all changes under `docs/manuscript/`,
including the new evidence rows and the gap 1, 2 and 10 entries.

The full chapter and bootstrap tasks passed at `3c00a89c1` with
787 and 641 theorems respectively. Those counts precede the new proofs.
The following results are from isolated kernel replay with Lean 4.35.
Each run checked the required dependencies and reported no macro markers
and only `propext`, `Classical.choice` and `Quot.sound`.

| Scope | Claims | Declarations | Remaining assumptions |
| --- | ---: | ---: | --- |
| Lexical or free function by spelling | 7 | 2,882 | Supplied lexical stack, unique spelling and representable indexes |
| Element table including the new write equations | 61 | 914 | Correct binding and saved address |
| Every successful module visit and both linked allocator replies | 3 | 5,740 | Tags, callback, types and machine ABI |
| Row bounds, including sentinel and reversed range | 6 | 6,551 | Sorted starts and representable table length |

The guest and extraction commands in the combined compiler checks below
passed 21 and eight tests respectively. The new cases cover nested
shadowing, duplicate functions, missing and dangling entries, empty
ranges, duplicate starts, reversed bounds and the maximum word. Replacing
the two wrapping helpers in `optimizer_window` with their operator
spellings produced an identical extraction report. Formatting and lint
returned success on 79 files, with 74 partial reports and 1,982 warnings
after that change. Rust formatting, Clippy, package sync, automation
policy and manuscript controls passed.

The first combined extraction rejected unchanged constant returns because
the filter removed every nullary block from one side of the comparison.
Only the two omitted range exits now use the fuel-companion check.
A mutation control checks retained constant returns. Repeat with
`aspect manuscript test` and the chapter and bootstrap commands below.

## Chapter 1 arena module traversal (#7802)

**Owner review requested** for this entry, the gap 10 tracker and the
18 new Typst evidence rows.

At `36035a443`, chapter verification passed with 756 theorems and
bootstrap verification passed with 610. For the new traversal, the
composed CLI SHA-256 is
`2d501f45c367606f457b5dc12d2426bd38af5ce53b9245a33eae9a42c4dbc5ce`.
The guest and CLI commands below passed all 19 and eight selected tests
respectively. The arena guest now rejects absent, forged and stale
proposals in the module traversal and checks the original tables after
rejection. Rust formatting, Clippy, manuscript controls, automation
policy and Bazel package sync passed.

Lean replayed the 18 traversal theorems in isolation over 5,727
declarations with no macro markers and only `propext`, `Classical.choice`
and `Quot.sound`. The registered dependencies include both the open
executable blocks and their fuel companions. The proofs quantify over
the supplied callback, tags and type rows. The upstream construction
of those arguments and general lowering still require evidence.

Formatting and Stage 2 lint returned success for all 79 changed Vesper
files. The two optimizer files had zero diagnostics. The branch still
has 74 partial reports and 1,984 warnings, unchanged from the prior run.

```text
bazel build //:cli_wasm //:vesper-port-builder.wasm
aspect manuscript test
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
aspect manuscript bootstrap-evidence -- WASMTIME CLI.wasm LEAN WAL.wasm CORE.wasm WAC
```

## Chapter 1 combined compiler checks (#7802)

**Owner review requested** for this record, the gap tracker and all
new Typst evidence rows.

The full chapter and bootstrap checks at `c2f1436d8` passed with
726 and 580 theorems respectively. The newer composed CLI
(`756ed547366bb22aa7ab4a02a816b0a5d355567b96dbe54bc931353926cd3a3d`)
passed eight extraction controls, including a recursive inout record
with generic fields. The old extractor failed to derive the required
Lean instance for `Ast`. The new fixture also checks that generic
parameters unused by a default constructor create no extra obligation.

The Stage 2 native builder twice trapped in `object-batched`. The
allocation backtrace and Stage 2 symbol table identify a repeated
program-wide block scan in `with_graph_locals`. The replacement indexes
the first enclosing function once per call-word computation. The new
guest compares every slot with the former scan on overlapping,
nonmonotone, empty and boundary ranges. Native linking and certificate
verification are still pending.

```text
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- nested_call_owners tail_arena stage2_modal dynamic_slice_order_stays_in_the_proving_branch nested_slice_loans chapter_one_wal_exits_preserve_ownership nested_projections_through_an_inferred_callback scoped_slice_access_preserves_sibling_and_frame_bytes --test-threads 1
env TMPDIR=D VESPER_CLI_WASM=CLI.wasm WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli -- recursive_inout_state_derives_instances_for_nested_generic_fields string_bytes_only_converts_the_resolved_read_only_method measured_direct_probe lent_callback_forwarding_requires_a_resolved_borrow_and_no_escape measured_callback_scan_requires_a_guard_and_a_stable_callback measured_record_scan_checks_fields_modes_and_captures measured_table_scan_requires_flat_copy_rows_and_unchanged_loans lean_report_exposes_the_checked_loop_companion_and_rejects_omitted_obligations --test-threads 1
bazel build //:vesper_shipped_compiler --jobs=1
```

All 19 guest tests passed. Formatting, Clippy, automation policy, Bazel
package sync and manuscript tests passed. Stage 2 lint returned success on
79 files, including 74 partial reports and 1,984 warnings. The same
files had 1,994 warnings before this increment.

## Chapter 1 indexed field writeback (#7802)

**Owner review requested** for the element binding evidence row and
the gap 2 and 3 tracking changes.

The new guest probe checks each modified field, an earlier copy, the
other element and the enclosing tag. Before the fix, the direct case
failed its field check and subslice cases stopped at backend site 211.
With the fix, three positive cases returned 42 on both memory32 and
memory64. An index at the upper bound took the handled error path and
both same-field aliases failed with E0301 on both widths.

Isolated Lean 4.35 replay of the extracted element code and its proof
helpers checked all 48 claims over 742 declarations. The five binding
claims had the required dependencies. Only `propext`, `Classical.choice`
and `Quot.sound` were used. Removing the decoder's subtraction of the
sentinel bias broke `binding_roundtrip`. The proofs assume that the
saved local holds the checked address. They leave binding lifetime,
allocation stability and the copy-on-write implementation open.

**Owner review required for the table evidence.** A second isolated run
added the production `set64`, `w` and `u64_at` to the element extraction.
Optimized and unoptimized Lean output and reports matched. Lean 4.35
replayed all 61 claims over 914 declarations with the same three axioms
and no macro markers. The dependency checks include all seven executable
equations and their fuel companions. Changing the padding from zero to
one broke both `write_step_fuel` and the executable loop proof.
`transferred_access` covers the two table updates given representable
identifiers, the selected binding slot and the correct saved local.
It leaves instruction selection, slot resolution and allocation stability
open. The Chapter 1 command below repeats extraction and replay.

**Owner review required for the saved-address evidence.** A Stage 2
driver called `lean_lower_input_bytes` and
`extract_report_bytes_from_lowering` on the combined element, table and
encoder input. Before the fix, the Stage 2 CLI emitted fuel companions
for `Code::get` and `Code::set` that referred to missing scalar constant
declarations. The corrected extraction passed the executable
block and dependency checks. Lean 4.35 replayed 77 theorems over
1,226 declarations with no macro markers and only `propext`,
`Classical.choice` and `Quot.sound`. Replacing the local write opcode
with the read opcode broke `local_matches` and `local_fuel`.
`saved_access` establishes the saved local contents for the composed
instructions. General dispatcher selection and the lifetime of the
saved local remain open.

**Owner review required for the encoder methods.** The direct and
optional indexed reads now share `Code::save_element_addr`. Extracting
this method and `Code::element_addr` checks the order of the local
reads and conversion in the actual encoder. The standalone Stage 2
CLI produced identical optimized and unoptimized Lean output and
reports. All registered dependencies passed. Lean 4.35 replayed 80
claims over 1,248 declarations with no macro markers and only
`propext`, `Classical.choice` and `Quot.sound`. This still assumes
the correct choice of operation, operands and resolved slot.
The 12 probes across the two memory widths preserved the previous
Wasm or diagnostics byte for byte. The three independent and snapshot
cases returned 42, handled bounds failures returned zero and both alias
violations produced E0301. Reversing the local reads broke `save_sequence`.

**Owner review required for the dispatch and binding evidence.** The
standalone Stage 2 CLI produced identical optimized and unoptimized
output and reports for the combined decoder, slot search, recorder,
binder and encoder. The changed control-flow checks and all registered
dependencies passed. Lean 4.35 replayed 98 claims over 1,687 declarations
with no macro markers and only `propext`, `Classical.choice` and
`Quot.sound`. The proof starts with a decoded operation for the
selection tests. It composes the actual recorder and binder on a
complete unary binding with a matching name. Proving the enclosing
call sites, operand provenance and stability of storage is still open.
Standalone probes at both memory widths returned 42 for a mutable
match, 16 for a missing element or a copied payload, and E0301 for a
repeated field loan. The command below runs those cases in the guest
suite. At `c243ebd6c` the checker still accepted two disjoint fields
through elements of one sequence in a call.

**Owner review requested for gap 2.** The follow-up checker uses the
sequence prefix through the first index or slice to compare field paths.
The guest test below passed at both memory widths. Two such paths in
one call now produce E0301, including different literal indices and
nested slices. Bare elements keep their separate disjointness rule.
One explicit view and successive single-path calls preserve the other
element, sibling fields and earlier copies. An out-of-bounds single
path still raises the handled error. The scan theorem assumes resolved
projections. Coverage of all operand forms remains open.

The frozen `be8b1d71a` chapter and bootstrap checks passed with 926 and
780 theorems respectively. At `698325d96` 22 guest, 11 extraction and
17 authority tests passed. Full chapter replay then stopped because
the Forge requirement dependencies were registered under the element
module. The follow-up moves them to Forge and checks every registered
name against its module during `aspect manuscript test`. That test and
all 18 authority tests passed. The chapter, draft and WAL commands
each rejected four and six arguments with exit 2 and their declared usage.

**Owner review required for element-match loans.** Standalone Stage 2
previously accepted an argument writing the same field through both
a `try_get_mut` binding and its original sequence. The checker now keeps
the receiver borrowed through guards and arm bodies. The direct alias
and accesses to another index of that sequence produce E0301. A
disjoint record field, a shadowed local and a new borrow after the
match remain usable. A shared `try_get` on a copy payload does not
reserve the receiver. Non-copy payloads keep a shared loan.
The standalone CLI emitted identical optimized and unoptimized cut
proof inputs and reports. Lean 4.35 replayed 101 claims over 1,980
declarations. All registered dependencies passed, with no macro
markers and only `propext`, `Classical.choice` and `Quot.sound`.
`match_serializable` assumes a registered receiver and covered accesses.
The full typed traversal establishing those premises remains open.

```text
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- nested_slice_loans_
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
```

## Chapter 1 publication and projection loops (#7802)

**Owner review requested** for the Typst evidence matrix, tracker and
this record. The full chapter check passed at `6d7f056d5` with 713
theorems.

In isolated kernel replay the seven arena publication claims passed
over 5,520 declarations. The 98 loan claims passed over 1,947. Both
used only `propext`, `Classical.choice` and `Quot.sound`. Replacing the
parent with the operand in the executable loan traversal broke
`collect_step_fuel`. The source path theorem accounts for every fuel
budget and connects field and index links to a named expression.
It assumes the supplied expression table, range decisions and bounds.

The checked-source probe invokes the real optimizer on 20 inputs. Its
four positive cases now each run a separate checked publication,
including malformed charge, wrong handler, successful installation
and stale replay. The expanded test exhausted the old 20-run allowance
after 1,300,000,000 fuel. With the same 65,000,000 allowance per run
and four additional runs, the standalone Wasm probe returned zero.

```text
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena_checked_source_specialization_preserves_both_observables nested_slice_loans_keep_field_and_element_order --test-threads 1
aspect manuscript test
```

The composed CLI (`f6ccfad1fb73a04838a8e3ea638fa57ffef90511d27eb2d5a832a46669634e82`)
passed seven extraction controls. Formatting, Clippy, automation policy,
Bazel sync and manuscript tests passed. The 76 lint reports included
71 partial reports with the same 1,731 warnings. The first full chapter
run stopped at the exact import comparison after formatting wrapped an
import. The expected import now includes that line break.
The other 16 guest tests passed in the first run. The focused rerun of
the expanded publication probe passed with the corrected case count.
An independent indexed-field writeback probe returned 2 instead of 42
on both memory widths. Its lowering and copy semantics remain open.

## Chapter 1 argument conflict scan and audit storage (#7802)

**Owner review requested** for the Typst evidence rows, gap tracker and
this validation record.

At `87e3d3b89` the full chapter audit passed with 686 theorems, and the
bootstrap check passed with 540. Both executed the linked allocator
on native x86-64 and QEMU AArch64. The commands below use the same
environment as the preceding Stage 2 checks.

The focused loan audit replayed 75 claims over 1,269 declarations with
only `propext`, `Quot.sound` and `Classical.choice`. Changing the exclusive
access test from disjunction to conjunction invalidated
`emitted_loan_conflict`. The scanner finds the first conflict among
the loans registered for a call. The proof still needs the supplied
access paths, slot bounds, layouts and trace coverage.

The CLI can now publish the private audit snapshot's module bytes
through the v1 certificate store. An isolated Wasm probe exercised
first publication, repeat lookup and rejection of missing or changed
objects and changed derivations. This checks the store in isolation.
Native compilation and repeated end-to-end kernel verification with
`--olean-store` remain pending after a build received SIGKILL.

```text
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena stage2_modal dynamic_slice_order_stays_in_the_proving_branch nested_slice_loans chapter_one_wal_exits_preserve_ownership nested_projections_through_an_inferred_callback scoped_slice_access_preserves_sibling_and_frame_bytes --test-threads 2
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
aspect manuscript bootstrap-evidence -- WASMTIME CLI.wasm LEAN WAL.wasm CORE.wasm WAC
```

All 16 guest tests passed. Seven CLI extraction controls passed with
the initial composed CLI (`35d7218372de74708ee6e63a9354f86fe3efcd8b64e9afc550f38215b30c1b05`).
The same seven passed after switching certificate emptiness checks
to `is_empty` and rebuilding the CLI
(`ef1fbf98d8300502a07d0fc1195ff1e8dc1a59bbd51e8adeb7afa39aa36d405b`).
Formatting, Clippy, package sync, automation policy and manuscript tests
passed. All 76 Stage 2 lint invocations returned success, including 71
partial reports with 1,731 warnings in total. The seven newly covered
files had the same warning counts before and after the changes. The
bootstrap check for `6d7f056d5` also passed with 567 theorems.

## Chapter 1 checker type rows and arena selection (#7802)

**Owner review requested** for the Typst evidence rows, review tracker
and this validation record.

The production checker now isolates its existing optimizer row loop and
one-row update. Both still read the module window, checked expression
rows, type nodes and intrinsic mask. The standalone extractor takes the
full checker records and the actual `Types.node` method. Its namespace
separates checker and syntax-tree records that share the name `TypeNode`.

On the scratch Stage 2 build, both the executable Lean output and
`lean-report` matched byte for byte before and after optimization.
The checker report and control-flow checks rejected changed edges,
argument types, missing blocks and a changed result abbreviation.
Lean 4.35.0 checked the correspondence. Direct kernel replay of all 15
new claims covered 6,018 declarations, with no macro markers and only
`propext`, `Classical.choice` and `Quot.sound`. Replacing the word code
by the smaller integer code broke `checker_word_iff`. Inverting the skip
test broke `emit_one_exact`. The checked-source optimization probe
compiled with Stage 2b and returned 0 under Wasmtime.

The complete repository replay uses the following commands with the
rebuilt tools. The focused run above does not replace that replay.

```text
aspect manuscript test
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io tail_arena_checked_source_specialization_preserves_both_observables -- --exact
```

The follow-up extraction also includes the unmodified `first_row_from`
search. Its 13 emitted control-flow equations agree with the fuelled
companion. The ordered partition theorem covers repeated starts, empty
tables and the full 64-bit range of representable table sizes. The
complete input and report matched in both optimization modes. The new
edge and block controls passed. A further 11 claims replayed over
6,261 declarations with the same three axioms and no macro markers.
`aspect manuscript test` passed after registration.

`WindowRuns` composes the emitted search results using the caller’s
sentinel and count arithmetic. Proving the actual call wiring, source
inference, sorting, symbol registration and intrinsic exclusion remains
open.

## Chapter 1 interner text and operator checks (#7802)

**Owner review requested** for both interner rows in the Typst evidence
matrix, the gap 10 tracker and this record.

A scratch Stage 2 compiler exposed `String.as_bytes()` to Lean as the
UTF-8 data array of the checked receiver. The read-only conversion
requires a resolved built-in method on an owned string and no arguments.
A same-named user method kept its own body. Wrong arity, `String.len()`
and `String.clear()` remained rejected. Isolated Lean checks covered
arbitrary byte indices and storage lengths, including a multibyte
character, empty input, the end boundary and the maximal 64-bit index.

The optimized and unoptimized `lean` outputs matched, as did both
`lean-report` outputs. The report and block controls passed. Lean 4.35.0
compiled the combined extraction with the prior dynamic allocator
symbols. The six new claims passed direct kernel replay over 5,482
declarations using only `propext`, `Classical.choice` and `Quot.sound`.
Changing the selector's emitted text operand to the empty string broke
`interner_request_exact`. The analogous installation mutation reached
Lean's heartbeat limit, so it gives no semantic counterexample.

The updated checked-source specialization probe returned 0 under
Wasmtime. `aspect manuscript test` passed, and the Typst metadata
query returned all six new claims. To repeat the durable controls with
the rebuilt CLI and compiler, run the following and the integrated
`aspect manuscript chapter-one` command below.

```text
env VESPER_CLI_WASM=CLI.wasm WASMTIME_BIN=WASMTIME cargo +1.100.0 test -p vesper-cli-tests --test verify_extract_cli string_bytes_only_converts_the_resolved_read_only_method -- --exact
cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io tail_arena_checked_source_specialization_preserves_both_observables -- --exact
```

The proofs require actual offsets whose UTF-8 slices decode to the
operators whenever selection succeeds. They do not show that interning
or hash lookup finds every valid operator, or establish inferred types.

## Chapter 1 loan registration and module scan (#7802)

**Owner review requested** for these changes and the Typst evidence rows.

The composed Stage 2 CLI has SHA-256
`1592f272ab817c10f535cf155c30b6676708674b07569dd2d14fdff0eb30178d`.
All 15 guest tests and six extraction controls passed. The three
probes that gained new cases during the build also passed on rerun.
They exercise nonzero loan offsets, shadowed names and mixed module
items. The focused registration audit accepted 68 claims over 1,173
declarations using only the three standard axioms. Replacing the stored
base with the incoming path length broke `emitted_store_loan`.
The registration proof derives the packed offset and length but still
assumes the supplied projections, slot order and grants.

```text
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- stage2_modal_lexical_and_signature_crossings tail_arena_reads_only_parser_generated_word_literals nested_slice_loans_check_prefixes_at_each_stored_offset --test-threads 1
aspect manuscript test
```

Formatting, Clippy, automation policy, Bazel package sync and manuscript
tests passed. The 69 lint invocations returned success with 64 partial
graphs and unchanged diagnostic counts per file. Chapter and bootstrap
replay for this revision remain pending.

## Chapter 1 lexical stack operations (#7802)

**Owner review requested for all manuscript changes.** The checker
uses the extracted local push, immutable alias lookup and recording,
and scope exit operations. Lean 4.35 kernel replay of the seven new
claims in isolation reached 3,014 declarations and only `propext`,
`Classical.choice` and `Quot.sound`. This establishes the operations
on supplied bindings. It leaves the choice of scope boundaries and
the placement of these calls in the parser and checker open.

```text
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- stage2_modal_dispatch_handles_missing_dangling_and_shadowed_rows --exact
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST NATIVE
```

## Chapter 1 direct modal table scans (#7802)

**Owner review requested** for the evidence matrix, tracker and validation record.

The compiler now passes declaration, item and local arrays directly into
measured scans. Each probe reads a concrete AST row. The occurrence check
shares its direct hit and child span with the extracted occurrence rule.
The remaining assumptions include correct parser output, recursive traversal
of child types and complete coverage of resolved calls.

The isolated Lean 4.35.0 replay of 15 modal and 14 escrow claims accepted
2,855 constants with only `propext`, `Classical.choice` and `Quot.sound`.
Reproduce the full matrix check with
`aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
The six changed modal sources passed formatting and standalone Stage 2 lint
with a partial package graph. The Wasmtime CLI returned 42 on 11 direct
probes and E1596 on 13 rejected probes, including both cases where the
matching local precedes an unrelated binding. The separate callback alias
probe returned the unsupported diagnostic #2922 on both the original and
updated CLI. The component tests use
`cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- stage2_modal`.
This isolated replay does not establish native self-hosting.

## Chapter 1 selection on the compiler AST (#7802)

**Owner review requested** for the matrix, tracker and validation record.

At `70477140d`, bootstrap reproduced the composed extractions and WAL
executable, replaying 521 claims plus the WAL checks. The additional
five prefix cases passed. The full chapter replay passed all 667 cited
claims with isolated native audit roots, direct kernel replay and the
whole-build artifact scan.

For CLI `899b608b` (full hash below), the original and optimized
extractions agree. Direct reads and writes avoid capturing the AST in a
closure. The new equivalence covers both acceptance and rejection for
arbitrary ASTs, interner bytes, type rows, tags and handler indices.
The successful rewrite proof composes the emitted scan with selection,
installation, post-commit reads, work and the linked leaf. The mounted
text and inferred types still need to be related to the source.

Lean 4.35 kernel replay of the 13 projection and AST claims checked
5,248 constants with only `propext`, `Classical.choice` and `Quot.sound`.
The 15 guest checks include the 20 checked-source allocator cases and
the five prefix cases. All six extraction controls passed. Use the
commands below, including `aspect manuscript chapter-one` to repeat the
integrated proof checks. Native compilation of the entire CLI is pending.
Formatting, Clippy, automation policy, Bazel sync and manuscript tests
passed. All 69 Vesper lint calls exited successfully with 64 partial
graphs and 1,608 diagnostics. Counts for previously checked files were
unchanged and the new selector had no findings.

## Chapter 1 dynamic escrow ranges and mutable views (#7802)

**Owner review requested** for the evidence matrix, tracker and validation.

The previous checker missed a view when either endpoint was nonliteral.
It also allowed a mutable slice loan to modify a frozen page. The latter
changed an observed value from 7 to 9. The new check considers all bounds
consistent with the known literals, retains known disjoint intervals and
tracks `as_slice_mut` alongside shared views. Its lexical scan now uses
direct row reads without aggregate-capturing closures.

- Build `//:cli_wasm` and run
  `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
  The scratch Stage 2 build passed 28 escrow cases. Ten examples returned
  42 and emitted AArch64 objects. Eighteen produced E0301 on both `check`
  and object emission and left no object. The matrix exercises each
  unknown endpoint, both unknown, empty and adjacent intervals, and
  mutable reads and writes before claim.
- The isolated Lean 4.35 audit replayed 694 constants for the fourteen
  escrow theorems and supporting lookup code, using only `propext`,
  `Classical.choice` and `Quot.sound`. The proof covers direct reverse
  search and the existence of a shared index for partially known ranges.
  It still assumes complete source rows and correct AST place comparisons.
  Native CLI compilation and all-site correspondence remain separate checks.

## Chapter 1 direct type lookup (#7802)

**Owner review requested** for the Typst evidence and this validation record.

The earlier native planner rejected the call inside `type_code`. In an
isolated reproduction it returned object reason 2. The direct search
linked and returned 42 on x86-64. A 4,097-row lookup with malformed
table controls exited 0 on x86-64 and under AArch64 QEMU. These probes
used the extracted source declarations, outside the full shipped CLI.

The CLI with SHA-256
`899b608bc8168adc5546729eb8215178058f0f930c859f550b427cfc50b529be`
passed the direct scan test and its eight mutations. Separate changes to
the guard, recursive budget and absent arm all yielded fuel companions.
An independently recursive probe also kept its caller out of the total
proof module. The two span tests passed in the Stage 2 guest.

Lean 4.35 replayed 15 lookup claims over 3,191 declarations from the
combined arena extraction with only `propext`, `Classical.choice` and
`Quot.sound`. Reading the row after the midpoint broke
`stored_span_step_exact`. The proof compares the two emitted searches
for all arrays and budgets. Native instruction correspondence remains open.

```text
env TMPDIR=D WASMTIME_BIN=WASMTIME VESPER_PORT_BUILDER=BUILDER.wasm VESPER_CLI_WASM=CLI.wasm VESPER=VESPER cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli -- measured_direct_probe
env TMPDIR=D WASMTIME_BIN=WASMTIME VESPER_PORT_BUILDER=BUILDER.wasm cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena_type_rows tail_arena_span_lookup
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER
```

## Chapter 1 stored paths and audit snapshots (#7802)

**Owner review requested** for the Typst evidence, tracker and validation updates.

The earlier integrated run checked 609 theorem names and passed the
artifact scan. At `7ee2721a4` direct kernel replay finished, but native
replay failed at the first module because the combined snapshot exceeded
128 MiB. The audit task now copies each root and all its local imports
from the same compilation. The native size limit, theorem batches,
direct replay and whole-build artifact scan are unchanged.
`aspect manuscript test` passed the isolated-root checks. Integrated
replay with those roots is pending.

The current Wasm CLI SHA-256 is
`388a41eb330c6c709397c26fa1503482fc3b36536a072401373faae002efd72e`.
The 14 guest tests and five extraction tests listed below passed again.
The prefix scan proof uses the actual two arrays and their starting
indices. It assumes that registration packed the paths correctly and
that the source traces satisfy the recorded grants. Isolated replay
accepted all 60 cut claims over 1,125 declarations with only the three
standard axioms. Run the following additional control for both orders of
a prefix conflict, a duplicate nested loan and two disjoint cases.

```text
env TMPDIR=D WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- nested_slice_loans_check_prefixes_at_each_stored_offset
env TMPDIR=D WASMTIME_BIN=WASMTIME bazel build //:vesper_shipped_compiler --jobs=2
```

The native build from an earlier revision failed on 21 definitions
in the modal and allocator code. Its body planner rejected closures
and generic calls over structured values. This also prevented the
Bazel Pulse runtime unit target from running. The native auditor in
the chapter command is a previously built executable.

## Chapter 1 reassignment of escrow views (#7802)

**Owner review requested** for these validation and tracking updates.

A mutable view originally borrowed from independent storage could be
reassigned to the escrowed page before submission. The checker now
retains sources introduced by assignments in conditional contexts. A
direct assignment statement in the binding's block replaces the old
source for following statements. Nested assignments conservatively
retain possible sources. The new `escrow_rebind` theorem proves that replacing
the innermost row selects its new source even under repeated shadowing.
Isolated Lean 4.35 audit of all ten escrow theorems replayed 592 constants
with only `propext`, `Classical.choice` and `Quot.sound`. The proof that
the checker supplies every row for every accepted program remains open.

The Stage 2 CLI in scratch passed all 19 cases of `_fission_views`.
Run `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
Six cases returned 42 and produced AArch64 objects. In particular, a
straight-line reassignment away from the page permits the read. Thirteen
cases produced E0301 and no object, including a read after unconditional
or conditional reassignment to the page and a conditional reassignment
away from it.

A further negative probe replaced `page.as_slice()` with `page[0..upto]`
where `upto` is bound to 1. The checker still allowed the frozen read.
This is a remaining gap in tracking dynamic bounds.

## Chapter 1 module item traversal (#7802)

**Owner review requested** for the two new evidence rows on the module
item scan and this validation record.

The scoped replay used the rebuilt Stage 2 Wasm CLI and the complete
arena extraction, including the production AST records. The optimized and
unoptimized outputs were byte-identical for each of `--emit lean` and
`--emit lean-report`. The executable part of the report matched the Lean
output. The generator checked the six table equations and nine module scan
equations. The AXL controls rejected nine malformed control-flow graphs
and seven altered reports.

Lean 4.35.0 replayed the nine new theorems with the arena proofs and
previously emitted allocator symbols, checking 5,472 declarations. The
only reported axioms were `propext`, `Classical.choice` and `Quot.sound`.
The step proof depends on all nine executable equations and nine total
companions. None of the nine theorems depends on an omitted scanner
definition. Separately changing the loop comparison to include the upper
bound, decrementing the success cursor or decrementing the skip cursor
made the correspondence proof fail in each case.

The Stage 2 compiler built both test probes below in an isolated package
tree. Wasmtime returned 0 for each, including the empty, reversed,
mixed-eligibility and maximal-index cases. A separate two-item probe
compiled as a native library gave the expected body 42 on x86-64 Linux
and under AArch64 Linux emulation with QEMU 10.2.1. No physical Arm
execution was performed. To rerun the durable tests, use the following
filters in addition to the integrated chapter checks below.

```text
cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io tail_arena_reads_only_parser_generated_word_literals -- --exact
cargo +1.100.0 test -p vesper-stage2-gate --test wasm_seed_package_io tail_arena_checked_source_specialization_preserves_both_observables -- --exact
```

The proof covers the emitted scan and repeated calls at their returned
cursors. Expression and literal writes preserve the source tables used
for eligibility. The proof does not establish the emitted outer mutation
loop, the correctness of type inference or the machine-code lowering.

## Chapter 1 executable type-table traversal (#7802)

**Owner review requested** for the two traversal rows in the evidence
matrix and this validation record.

The scoped replay used a Stage 2 Wasm CLI and the six table declarations
from its executable Lean output. The generator retains every parameter,
result type and body, adding typed parameters for successor blocks.
The separate proof module came from the compiler’s extraction report.
Its executable section matched ordinary Lean emission byte for byte.
The replay reused previously generated dynamic allocator symbols.

Lean 4.35.0 compiled the combined extraction and correspondence modules.
Kernel replay accepted the 21 table claims and eight new traversal claims,
checking 4,183 declarations. The only axioms in the dependency report were
`propext`, `Classical.choice` and `Quot.sound`. The step proof depended on
all six executable equations and all six fuel companions. No audited
theorem used any of the six omitted executable names.

The proof establishes a unique finite run for every input with three
steps per complete triple plus four fixed steps. Acceptance and lookup
use a word count representable in 64 bits. In isolated negative controls,
changing the initial flag, making the bound inclusive or doubling the
increment each failed Lean elaboration. The AXL checks rejected duplicate
or missing blocks, a redirected edge, an altered return type and a changed
recursion modifier. `aspect manuscript test` passed after integration.

To repeat the integrated extraction and audit with fresh native symbols,
use the toolchain and artifact paths below.

```text
aspect manuscript test
env RUSTUP_TOOLCHAIN=1.100.0 VESPER_FIBER_ARTIFACTS=TARGET WAL_ARM_SYSROOT=SYSROOT CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=LINKER QEMU_AARCH64=QEMU TMPDIR=D aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER
```

The result concerns the printed executable control-flow equations. It
still trusts the source lowering and printer, and does not establish
that the checker correctly inferred the supplied word triples or
that native or Wasm instructions implement the traversal.

## Chapter 1 published reads, nested views and type-table loop (#7802)

**Owner review requested** for §1 and the evidence and status records.
The Bazel build produced CLI SHA-256
`9b69267323db13778aa545cb66dff064230696cadae890bbdb4357dbe8f5d39d`.
Use the environment described below, with the same linked cleanup setup.

```text
env TMPDIR=D WASMTIME_BIN=WASMTIME bazel build //:cli_wasm //:vesper-port-builder.wasm
env TMPDIR=D WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena stage2_modal dynamic_slice_order_stays_in_the_proving_branch nested_slice_loans_use_the_parent_coordinates chapter_one_wal_exits_preserve_ownership nested_projections_through_an_inferred_callback scoped_slice_access_preserves_sibling_and_frame_bytes --test-threads=2
env TMPDIR=D WASMTIME_BIN=WASMTIME VESPER_CLI_WASM=CLI.wasm VESPER=VESPER cargo +1.100.0 test -j 2 --locked -p vesper-cli-tests --test verify_extract_cli -- measured_callback_scan measured_record_scan measured_table_scan lent_callback_forwarding lean_report_exposes --test-threads=1
aspect manuscript test
aspect ci check-automation-policy -- --base origin/main
bazel query @vesper_cargo//:packages.bzl
```

All 14 guest cases and five extraction tests passed. The controls cover
overlapping subviews, a disjoint sibling, charged work changed after
selection, and refusal to omit ghost obligations from a loop report.
The isolated kernel replays covered 47 cut and projection claims
(992 declarations) and nine selector and publication claims
(4,119 declarations). The latter include final address and cursor
reads through the updated root, for arbitrary accepted candidates.
They assume the supplied declaration and table callbacks and a
representable expression count. They do not prove general lowering.

The integrated chapter command caught a missing table separator.
The corrected replay is running. The optimized and unoptimized
`emit --emit lean-report ArenaStorage.ves` outputs for the combined
extraction matched (SHA-256
`c5617f814a6a3f2fb4631a3004a2623439967db4827ba1b033de58297978c06b`).
The command emits an extraction report without claiming kernel
verification. The audit checks the executable against `emit --emit lean`,
verifies the omission list and the retained definitions, and replays
the total fuel companions. The companion-to-executable step proof was
still outstanding in that run. The full
report hash was added to the bootstrap comparison after this run began.

Formatting, Clippy, automation policy, manuscript tests and Bazel
package synchronization passed. Stage 2 lint exited successfully on all
68 files with 63 partial reports and 1,608 warnings. The four newly
included files accounted for 13 warnings, all present before these edits.

## Chapter 1 escrow sources across branches (#7802)

**Owner review requested** for the evidence matrix, tracker and validation.

The previous checker accepted reads through a view returned by a block,
`if` or `match`, even when one branch exposed an escrowed page. The
checker now collects source places before lexical bindings leave scope.
The isolated Lean 4.35 replay accepted 588 constants for the nine escrow
theorems and their supporting lookup code with only `propext`,
`Classical.choice` and `Quot.sound`. Completeness of the collected rows
and whole-program correspondence remain open under gap 13.

The Stage 2 CLI in scratch passed the 15 cases in `_fission_views`.
Reproduce with `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
The five successful cases returned 42 and produced AArch64 objects,
including adjacent intervals and branches borrowing separate storage.
The ten rejection cases produced E0301 on both `check` and object
emission and left no object. They include overlapping intervals, nested
blocks and branches where only one arm aliases escrowed storage.

## Chapter 1 branch joins and allocator selection (#7802)

**Owner review requested** for Chapter 1 text, matrix, tracker and validation.

The rebuilt CLI had SHA-256
`2c97ffc4bcb58577b9b403a78f9dc882e0c592f13aa7e903a2379afe630b3daf`.
Use the environment and tool paths below.

```text
env TMPDIR=D WASMTIME_BIN=WASMTIME bazel build //:cli_wasm //:vesper-port-builder.wasm
env TMPDIR=D WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena stage2_modal dynamic_slice_order_stays_in_the_proving_branch --test-threads=2
aspect manuscript test
aspect ci check-automation-policy -- --base origin/main
bazel query @vesper_cargo//:packages.bzl
```

All ten guest tests passed. The order tests include different paths to
a common conclusion, a fact known on only one branch, changes of binding
and skipped operands. The arena controls cover out-of-range module indices,
different item kinds, parameters, generics and visible effects.
The isolated audits checked 31 branch theorems over 633 declarations
and 14 AST access theorems over 4,009 declarations. Both used only
`propext`, `Classical.choice` and `Quot.sound`. The branch proofs require
resolved slots and complete write information. In particular the
nested slice example with an offset in a child coordinate system remains
open. The AST results cover the individual reads and body selection.
Composition with the enclosing traversal is still required.

Rust formatting, Clippy with warnings denied, the manuscript unit tests,
automation policy and Bazel sync passed. Stage 2 formatting and its check passed
on 64 files. Lint exited successfully with partial analysis on 60 files
and 1,595 warnings, including the 28 described below. The integrated
chapter replay was started with the linked cleanup setup. It remains
pending at this checkpoint.

## Chapter 1 escrow receivers and shared views (#7802)

**Owner review requested** for the evidence matrix and both progress records.
Gap 13 remains open. The prior compiler allowed a method to access
`page[0..1]` during escrow, including through an earlier `page.as_slice()`
binding. The read returned the live value and changed the example result
from 42 to 49. The checker now walks the receiver and keeps lexical view
sources until their blocks end.

- Build `//:cli_wasm`, then run
  `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER`.
  The `fission_exports` check uses `tests/fixtures/lean_extract/escrow_views.ves`.
  With the Stage 2 CLI built in scratch, the post-claim, separate-page and
  shadowing cases each returned 42 and emitted AArch64 objects. Direct
  reads, writes, view reads before and after suspension, and submission
  through a borrowed view each gave E0301 on both `check` and object
  emission and produced no object.
- The isolated Lean 4.35 audit replayed 549 constants for the six extracted
  escrow theorems and their supporting lookup code. It used only
  `propext`, `Classical.choice` and `Quot.sound`. The proof assumes complete
  view rows and the supplied overlap predicate. Deriving these from every
  accepted AST, including aliases through aggregates and calls, remains open.
- Stage 2 `lint <file> --json` reported partial coverage. The 28 existing
  `fission.ves` warnings matched the baseline by rule, function, message
  and source fragment. Other touched files had no diagnostics. The escrow
  example received syntax-only analysis.

## Chapter 1 installation, raw type rows and modal occurrences (#7802)

**Owner review requested** for all Chapter 1 text, matrix, tracker and validation changes.

Using Rust 1.100.0, Wasmtime 51.0.1, Lean 4.35.0 and Typst 0.15.1,
the following commands built the composed CLI (SHA-256
`ed48f52e23402a9037b102c851844173d9a64539be2fc850cf1ad5b031f78c04`).
Use the cross-toolchain and artifact paths described below. D is writable
space on disk. The first callback test build exhausted the temporary
filesystem quota. The repeated build with TMPDIR set passed.

```text
env TMPDIR=D WASMTIME_BIN=WASMTIME bazel build //:cli_wasm //:vesper-port-builder.wasm
env TMPDIR=D WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena stage2_modal --test-threads=2
env TMPDIR=D WASMTIME_BIN=WASMTIME VESPER_CLI_WASM=CLI.wasm VESPER=VESPER cargo +1.100.0 test -j 2 --locked -p vesper-cli-tests --test verify_extract_cli -- measured_callback_scan measured_record_scan measured_table_scan lent_callback_forwarding --test-threads=1
aspect manuscript test
aspect ci check-automation-policy -- --base origin/main
bazel query @vesper_cargo//:packages.bzl
```

All nine guest tests and four extraction controls passed. The guest
controls exercise complete installation, exhausted row capacity,
incorrect tokens, marker and type mismatches, and rollback of both
arrays. They reject a type code of 259 that previously narrowed to 3
and allowed a rewrite. Formatting, Clippy with warnings denied,
manuscript unit tests, automation policy and Bazel sync passed.
Stage 2 lint exited successfully on 60 files. Per-file warning
counts were unchanged (1,567 total, 56 partial reports).

The separate replays checked eight installation, thirteen type table
and sixteen modal occurrence theorems. The installation replay checked
3,400 declarations. The table proof assumes a finite sequence of
extracted append steps. The occurrence proof assumes recursive dispatch
and resolved inputs. The chapter command below first caught a missing
matrix separator. At `710a686d5` the corrected command passed all 576
citations, Lean and native replay, and the complete artifact scan in
20m 28s. The only reported axioms were `propext`, `Classical.choice`
and `Quot.sound`. No additional gap is marked closed.

The bootstrap command below ran from a clean index export of
`710a686d5`. It finished in 13m 57s. B and C matched byte for byte
(SHA-256 `63a03277d80944773ab05663dc0d126ea6a4af0879845d33d020cb11b62cff16`).
C reproduced the CLI core. The recomposed CLI agreed on all generated
Lean inputs and replayed 430 citations. A and C reproduced the WAL core
(`ce955486246b57ebbfacabecaff338827141de034379239013217fd45af87a35`).
It returned zero and the five WAL claims replayed. This comparison
does not establish general compiler refinement.

```text
WASMTIME run --dir .::. --dir D::/out --env VESPER_STAGE2_CORE=1 bazel-bin/stage2_compiler_stage2b.wasm examples/wal /out/wal.wasm
env RUSTUP_TOOLCHAIN=1.100.0 VESPER_FIBER_ARTIFACTS=TARGET WAL_ARM_SYSROOT=SYSROOT CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=LINKER QEMU_AARCH64=QEMU TMPDIR=D aspect manuscript bootstrap-evidence -- WASMTIME CLI.wasm LEAN D/wal.wasm bazel-bin/cli_wasm_core.wasm WAC
```

## Chapter 1 plan decoder and repeated generic arguments (#7802)

**Owner review requested** for §1, the matrix and both progress records.
The composed CLIs from the default and a separate disk-backed Bazel build
agreed (SHA-256 `63aaf9ac8b4e557037a5aca6655effeb4736bffd08aa46f707a40994c7ab9e97`).
A temporary filesystem build produced a truncated Stage 2 module.
Both disk builds completed successfully.

```text
bazel build //:cli_wasm //:vesper-port-builder.wasm
cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena stage2_modal --test-threads=2
env WASMTIME_BIN=WASMTIME VESPER_CLI_WASM=CLI.wasm VESPER=VESPER cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli -- measured_callback_scan measured_record_scan measured_table_scan lent_callback_forwarding
aspect manuscript test
aspect ci check-automation-policy -- --base origin/main
```

All eight guest tests and four extraction controls passed. Coverage
includes a missing capability whose zero fallback would otherwise match,
a high-bit token in signed storage, changes to every plan opcode and
payload, and shared generic restrictions in different argument positions.
The typed install and plan proofs passed separate kernel replays on
extracted definitions, including the linked allocator results and
dependencies. They do not prove that the e-graph always finds a plan.

The first chapter run reached the kernel helper's 128-theorem request
limit for `ArenaCorrespondence`. The repaired caller checks the complete
inventory and replays bounded batches with the same schema, dependency
and axiom checks. Tests cover both sides of one and two full batches
and reject missing or duplicate names. At `58e356c55` all 539 citations
passed the Lean and native replay steps with the linked batch cleanup
setup below. The scan of declarations reachable from all artifact
roots also passed. The combined run took 18m 42s.
No additional gaps are marked closed.

```text
env RUSTUP_TOOLCHAIN=1.100.0 VESPER_FIBER_ARTIFACTS=TARGET WAL_ARM_SYSROOT=SYSROOT CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=LINKER QEMU_AARCH64=QEMU TMPDIR=D aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER
```

The manuscript unit tests, automation policy, formatting, Clippy and
Bazel package sync passed. Stage 2 lint exited successfully on all 60
files, including 56 partial reports and 1,567 warnings in total.

## Chapter 1 typed rows and compiler fixed point (#7802)

**Owner review requested** for Chapter 1, matrix, tracker and validation changes.
The bootstrap run passed in 7m 2s with Wasmtime 51.0.1 and Lean 4.35.0.
The seed produced A. B and C were byte-identical
(`752da80f9e9ecc1ed29c1c7881ef04d074d22ee53d72ce06f60f9b4f49b3ee1c`).
C reproduced the CLI core, and its recomposed CLI matched the extractions
from the supplied CLI (`e4053c9e42b5a3f8c18026ad79b61a78d55b1868f0d7f87826bcf39a4e4d4806`).
Bootstrap replay checked 365 citations, including `stage_checked`.
A and C produced the same WAL executable
(`ce955486246b57ebbfacabecaff338827141de034379239013217fd45af87a35`).
The entry returned zero and all five WAL claims replayed. These checks
do not establish semantic preservation for arbitrary compilations.

Use the artifact and QEMU paths described below. D is a writable
directory. CLI.wasm is the composed `bazel-bin/vesper-cli.wasm` and
WAC is the Bazel tool at `bazel-vesper/external/+wac+wac_linux_x86_64/dist/wac`.

```text
bazel build //:cli_wasm //:vesper-port-builder.wasm
WASMTIME run --dir .::. --dir D::/out --env VESPER_STAGE2_CORE=1 bazel-bin/stage2_compiler_stage2b.wasm examples/wal /out/wal.wasm
env VESPER_FIBER_ARTIFACTS=TARGET QEMU_AARCH64=QEMU TMPDIR=D aspect manuscript bootstrap-evidence -- WASMTIME CLI.wasm LEAN D/wal.wasm bazel-bin/cli_wasm_core.wasm WAC
env VESPER_FIBER_ARTIFACTS=TARGET QEMU_AARCH64=QEMU TMPDIR=D aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER
cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena stage2_modal --test-threads=2
env WASMTIME_BIN=WASMTIME VESPER_CLI_WASM=CLI.wasm VESPER=VESPER cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli -- lent_callback_forwarding_requires_a_resolved_borrow_and_no_escape measured_callback_scan_requires_a_guard_and_a_stable_callback measured_record_scan_checks_fields_modes_and_captures
```

The seven guest gates and three extraction tests passed. At `9b968dbc9`
the Chapter 1 run passed Lean and native replay of 510 citations and
the complete artifact scan in 11m 31s. The matrix was read before
adding the `stage_checked` citation. Its separate
native replay passed over 3,121 declarations with only `propext`,
`Classical.choice` and `Quot.sound`. The typed storage proof uses the
complete production `ExprNode` and `Lit` declarations. It assumes the
original cursor read and call type. The type search proof still takes a
projection of the type row. Formatting, Clippy with warnings denied,
automation policy and Bazel package sync passed. Stage 2 lint succeeded
on 60 files with partial analysis on 56 and 1,568 warnings. The seven
warnings in the newly included optimizer input file concern unchanged
functions.

## Chapter 1 scans, rollback and nested park objects (#7802)

**Owner review requested** for §1, the matrix, tracker and validation edits.
The preceding Chapter 1 run at `67c1f95b7` passed 424 theorem checks
(CLI SHA-256 `d1c661e277b98e2f4545a3a5546da6be187d4ec29be38bc0fdc8b794e3ecd277`).
The next run at `86dd2065c` passed all 465 citations, required dependencies,
native CLI replay and the artifact audit in 9m 30s. The allocator module
covered 2,824 declarations, with only `propext`, `Classical.choice` and
`Quot.sound` in the axiom report. The extraction
CLI (SHA-256 `1f887ef8e282673f991c670ee45b40583682180aa15d1db2a6de83d47858ad18`)
was built before factoring out the rollback helper. It read the updated
source directly. This run uses the previous shipped compiler as the
native auditor. A fresh fixed point and executable audit are outstanding.
No new gap is marked closed.

```text
bazel build //:cli_wasm //:vesper-port-builder.wasm
cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena stage2_modal stage2_field_floors linear_field_floor stage2_package_fields --test-threads=2
cargo +1.100.0 test --locked -p vesper-cli-tests --test verify_extract_cli -- measured_callback_scan_requires_a_guard_and_a_stable_callback lent_callback_forwarding_requires_a_resolved_borrow_and_no_escape
bazel test //crates/vesper-fiber-abi:test/objects //crates/vesper-fiber-abi:test/unwind
cargo +1.100.0 test --locked -p vesper-fiber-abi --test objects nested_allocations_match_lean -- --exact
```

Use the built CLI as `VESPER_CLI_WASM`, Wasmtime as `WASMTIME_BIN`
and the shipped compiler as `VESPER`. The two callback gates passed.
An earlier extractor declined the full arena module at the forwarded
borrow. After the checker fix, optimized and unoptimized emission of
`arena.ves` agreed (SHA-256 `560e64203d01df63be6526f0b1120328d8c187d296db9e2b8809b19d69f7824b`).
Three arena and five modal and field tests passed in two invocations.
The million-row scan initially exhausted 200 million guest fuel units.
The witness gate now allows 1,500 units per stress-test row and checks
rejection, rollback and restaging. Both Bazel targets passed. The object
comparison checks all four targets in both optimization modes. It does
not execute Windows or macOS code.

The wider `callback_` filter still fails
`effectful_recursive_callback_contract_admission_uses_total_proof_projection`.
The shipped compiler declines `--olean-store` (#2831 diagnostic).
The same explicit refusal is in `origin/main` at `be5ad78f9` in
`packages/vesper-verify/src/extract.ves` (tracking issue #6621).
The uncached command passed with `kernel_checked` scope
`source_lean_fuel_projection`. Cache miss and hit remain unverified.

```text
vesper verify tests/fixtures/lean_extract/recursive_values.ves --extract --proofs tests/fixtures/lean_extract/recursive_values.proofs.lean --contract-proof down=VesperProofs.RecursiveValues.down_contract --contract-witness down=VesperProofs.RecursiveValues.down_input --allow-axiom propext --allow-axiom Classical.choice --allow-axiom Quot.sound --lean /absolute/path/to/lean --timeout 300 --json
```

Formatting, Rust 1.100.0 Clippy with warnings denied for touched targets,
the automation policy and Bazel package query passed. Stage 2 lint exited
successfully for 57 files, 53 reporting partial analysis. Of 1,562
warnings, the 178 in the two additional files with warnings matched
`origin/main` by rule, function (accounting for the helper rename) and
message. No lint exclusions were added.

## Chapter 1 linked batch cleanup (#7802)

**Owner review requested** for Appendix A.1, the tracker and this entry.
For `examples/continuation_fission_batch.ves`, the generated package and
linked-image check are part of the Chapter 1 and publication audits. The
single-file object emitter declined this entry. Compiling the same file as
`src/main.ves` of a temporary Loom package reached the native library
backend. The shipped compiler and composed CLI supplied identical Lean
inputs for the fixed-address AArch64 executable. The proof reads the
entry, instructions, global offset table, and resume and reap pointers.
It requires disjoint stack, image and mailbox storage.

The five `Fission` theorems replayed 1,251 declarations with only
`propext`, `Classical.choice` and `Quot.sound`. The audit includes the
linked calls, callee saves, final packet, delayed cleanup arguments,
the Rust poll guard, and a counterexample obtained by replacing the
resume return instruction. The poll theorem assumes an admitted packet
already on the ring. These results cover the two cuts and the normal
return of this export. A general lowering theorem remains open.

Use the same Rust compiler to build and consume the two ABI libraries.
The website job installs LLVM, LLD, GNU AArch64 GCC and QEMU. For a
relocatable cross toolchain set `WAL_ARM_SYSROOT` and
`CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER` to its sysroot and linker.
With both artifact variables set, the gate also links the generated worker
to the real Rust shard. All eight combinations of cut flags and completion
order passed on x86-64 and QEMU AArch64, including inline cleanup, a
pending reaper, duplicate and out-of-range reports, and single invocation.

```text
cargo +1.100.0 build --locked -p vesper-fiber-abi --lib --target x86_64-unknown-linux-gnu --target aarch64-unknown-linux-gnu --target-dir target
env RUSTUP_TOOLCHAIN=1.100.0 VESPER_FIBER_ARTIFACTS=/absolute/path/to/target QEMU_AARCH64=/absolute/path/to/qemu-aarch64 aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER
```

## Chapter 1 cancellation delivery and exit routing (#7802)

**Owner review requested** for the worker paragraph, Appendix A.1, review
tracker and this record. Gap 12 remains open. Lean reads `take_cancel`,
`record_exit` and `finish` from the Rust modules shared by both adapters.
The proof assumes a scoped task with a live lease, a worker and validated
resume events. It quantifies over every status word and every value of
the ABI success constant. It does not establish that all compiler exits
invoke these methods or that the driver validates every event.

The first combined decoder exceeded the native audit memory limit.
Decoding each file separately passed at the original limit. Replaying
all 14 worker citations checked 930 declarations. The expected dependencies
were present and the only axioms were `propext`, `Classical.choice` and
`Quot.sound`. In separate scratch copies, replacing `is_none` with
`is_some` in `take_cancel` and replacing detachment with a claim in the
negative branch of `finish` both failed kernel checking.

Use an empty artifact directory D, the shipped VESPER compiler, Lean
4.35.0 LEAN, WASMTIME and a cross toolchain with linker AARCH64_GCC,
SYSROOT and QEMU. Pass the runner to the isolated cancellation probe too.

```text
lean -j1 -M8192 -R lean -o D/FiberLease.olean lean/FiberLease.lean
VESPER proof-audit FiberLease --root D --lean LEAN --timeout 120 --allow-axiom propext --allow-axiom Classical.choice --allow-axiom Quot.sound --theorem Vesper.FiberLease.Worker.task_decoded --theorem Vesper.FiberLease.Worker.finish_decoded --theorem Vesper.FiberLease.Worker.cleanup_decoded --theorem Vesper.FiberLease.Worker.delivery_once --theorem Vesper.FiberLease.Worker.delivery_history --theorem Vesper.FiberLease.Worker.method_exit --theorem Vesper.FiberLease.Worker.project_terminals --theorem Vesper.FiberLease.Worker.cleanup_history --theorem Vesper.FiberLease.Worker.decoded --theorem Vesper.FiberLease.Worker.worker_policy --theorem Vesper.FiberLease.Worker.ledger --theorem Vesper.FiberLease.Worker.drain_complete --theorem Vesper.FiberLease.Worker.reuse --theorem Vesper.FiberLease.Worker.suffix_hidden
env VESPER_PORT_COMPILER=VESPER VESPER_PORT_WASMTIME=WASMTIME cargo +1.100.0 test --locked -p vesper-fiber-abi --test escrow --test lifecycle --test scheduler -p vesper-pulse-rt --lib
env CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=AARCH64_GCC CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS=-Clink-arg=--sysroot=SYSROOT CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUNNER="QEMU -L SYSROOT/usr/aarch64-linux-gnu" VESPER_PROBE_RUNNER="QEMU -L SYSROOT/usr/aarch64-linux-gnu" cargo +1.100.0 test --locked -p vesper-fiber-abi --test escrow --test lifecycle --test scheduler --target aarch64-unknown-linux-gnu -- --nocapture
env VESPER_PORT_COMPILER=VESPER VESPER_PORT_WASMTIME=WASMTIME cargo +1.100.0 clippy --locked -p vesper-fiber-abi --test escrow --test lifecycle --test scheduler -p vesper-pulse-rt --lib -- -D warnings
aspect ci tests lean-replay-scope
aspect manuscript test
```

All 48 native tests passed, including cancellation through io_uring and
epoll. All 28 AArch64 tests passed under QEMU with epoll. QEMU returned
ENOSYS for io_uring, so that driver was only exercised natively. The
empty-batch regression covers cancellation before start and a generated
cancellation edge that suspends again before handing off the lease.
The status sweep includes the maximum unsigned word. Clippy, rustfmt,
replay scope, manuscript tests, automation policy and the Bazel package
query passed.

## Chapter 1 source selection, lexical calls and unwind rows (#7802)

**Owner review requested** for the new matrix, §1 and tracker entries.
The Chapter 1 command below passed 373 citations at `b4e35f9ca`,
including 2,105 declarations in the combined allocator proof, using CLI
SHA-256 `6bec3bf3a0103b607c6fa3e46ea6a03ebe74f7e84e950071a1728d91fafbb736`.
This predates the additional source, ghost and unwind checks.

```text
cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- stage2_ghost stage2_checks_ghost --test-threads=2
cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io tail_arena -- --test-threads=2
cargo +1.100.0 test --locked -p vesper-fiber-abi --test unwind
cargo +1.100.0 test --locked -p vesper-fiber-abi --test unwind --target aarch64-unknown-linux-gnu
```

Three ghost tests passed, including seven new rejection cases and
five executable comparisons. The 21 new roots replayed 401 declarations
in isolation. The walk over lexical records models the checker. Totality
of the full source language and backend preservation remain open.

All three arena tests passed. The parser probe agreed with the original folder on eight inputs,
including the maximum word, overflow, other suffixes and an ordinary
conversion. The matcher rejects missing declaration rows, duplicates,
wrong operation types and malformed operator spans. The separate word
audit replayed 13 roots over 1,789 declarations.

All four unwind tests passed on Linux x86-64 and under AArch64
QEMU with the cross linker and sysroot. The nested test covers two
optimization settings, stale replies and relocation. Seven unwind
roots replayed over 1,313 declarations. The proof assumes the decoded
register and spill locations. All three isolated proof audits used
only the three standard axioms.

## Chapter 1 linked requests and empty slices (#7802)

**Owner review requested** for the Chapter 1 additions, matrix and tracker.
Gaps 3 and 10 remain open.

```text
cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- empty_views_at_heap_end dynamic_slice_order scoped_slice_access scope_checks_both --test-threads=3
QEMU_AARCH64=/usr/bin/qemu-aarch64 VESPER_FIBER_ARTIFACTS="$PWD/target" aspect manuscript chapter-one -- "$WASMTIME_BIN" bazel-bin/vesper-cli.wasm "$LEAN" "$TYPST" bazel-bin/shipped/vesper
```

All four Rust gates passed. At the logical heap end an empty root
previously had length one on both memory layouts. An empty suffix
could accept a write. Both now retain length zero and reject that write.
The final valid word remains writable. The isolated Wasm replay checked
43 theorems and 690 declarations. Changing the unsigned comparison,
address mask or descriptor offset broke the corresponding emission proof.

The preceding revision `814a4309a` passed the full Chapter 1 check
with 331 citations using the rebuilt CLI (SHA-256
`468c8ccb42892b5755815537d9839ed3c957800751d02f11dac0a162641096fb`).
That run predates the new leaf, schedule and view proofs.

The second command requires the linked fiber archives for both Linux
targets. It rebuilt the allocator from the production suffix, checked
the ABI and compared the object with the linked symbol on both targets.
All 18 vectors passed on native x86-64 and emulated AArch64. Changing
the sixth expected charge from 10 to 9 in scratch gave exit 6 on both.
The isolated audit of 13 native and extraction roots replayed 2,059
declarations. Both isolated replays used only the three standard axioms.
The leaf proofs assume distinct valid stack and output regions. Neither
physical Arm execution nor arbitrary program lowering follows from this.

## Chapter 1 dynamic requests, emitted accesses and updates (#7802)

**Owner review requested** for the new evidence rows and status entries.
Gaps 3, 7 and 10 remain partial. At `1f6b588e3`, `aspect manuscript
chapter-one` accepted all 282 citations with CLI SHA-256
`463b4f06bb821fd6b2573657089d5f8c46a1817535e4ae191fe31c5f8da08d26`.

```text
bazel build //:cli_wasm //:vesper-port-builder.wasm --jobs=7
cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- tail_arena scoped_slice_access_preserves_sibling_and_frame_bytes --test-threads=2
```

The rebuild and both arena tests passed. Remainder is guarded before
acquiring the continuation so that a possible arithmetic failure cannot
abandon it. The schedule proof includes rejection and preserves the
cursor on that path. It assumes positive alignment for each request.

The slice regression exercises both memory widths and both element
sizes. Six generated modules matched the pre-refactor bytes. Changing
the word shift from three to two in scratch broke both emission proofs.
This does not certify view packing or the scheduler. Five source proof
tests (15 cases) passed in a Stage 2 probe. The update proof assumes
authorized, accurately resolved loans and matching value representations.
Standalone kernel replay checked 447 declarations for the Wasm bridge,
591 for the cut checks and 2,359 for the update bridge. Only
`propext`, `Classical.choice` and `Quot.sound` occurred.

## Chapter 1 branch guards and packed syntax (#7802)

**Owner review requested** for the revised Chapter 1 evidence rows
and the review tracker. Coverage remains partial for gaps 1, 2 and 10.

```text
cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- dynamic_slice_order nested_projections_through_an_inferred_callback caught_failures linear_field --test-threads=4
```

All five tests passed. The slice test includes ten executions returning
42 and sixteen E0301 rejections. These cover mixed arguments in both
orders, assignment after a comparison, shadowing, compound conditions
and branches with a direct return. The write summary can conservatively
discard an order when a different binding with the same spelling is
assigned. The proof requires complete write information.

At `ac8cff921`, `aspect manuscript chapter-one` accepted all 245
cited theorems. That run preceded the additional slice, traversal and
literal proofs. In a scratch copy, routing the update's left operand
through the right edge instead caused Lean to reject `reader_exact`.
The two arena tests passed again with five extra literal probes for
operand indices, source spans, signs, high words and tags.

Kernel replay checked 16 slice theorems (588 declarations) and 62
modal theorems (1,697 declarations). Only `propext`, `Classical.choice`
and `Quot.sound` occurred. Reversing the goal comparison in the extracted
edge decision made `follow_exact` fail. The queue scan and parser
traversals are transcriptions. The emitted functions cover the branch,
edge, marker and parameter decisions. The modal proof assumes
representable appends, fresh interned keys and resolved callables.

## Chapter 1 tree reads and linear ownership (#7802)

**Owner review requested** for the Chapter 1 edits and Appendix A.1
evidence rows. The reader follows the guard and update operands
from the operation clause using supplied AST accessors. Given a
recognized handler, the reader checks the call and fetches each
literal and type from the selected operand and span. This leaves the
accessors, effect resolution, symbol and suffix lookup and general
lowering to verify.

With Lean 4.35.0 the local kernel replay of the eight theorems
below accepted 1,209 constants. All eight use only `propext`,
`Classical.choice` and `Quot.sound`. To reproduce from the repository
root, set `LEAN_PATH` to an empty absolute directory, add the shipped
compiler to `PATH`, then run these commands in order.

```text
vesper emit packages/vesper-egraph/src/arena.ves --emit lean -o "$LEAN_PATH/ArenaExtracted.lean"
lean -R "$LEAN_PATH" -o "$LEAN_PATH/ArenaExtracted.olean" "$LEAN_PATH/ArenaExtracted.lean"
lean -R lean -o "$LEAN_PATH/EffectPlaces.olean" lean/EffectPlaces.lean
lean -R lean -o "$LEAN_PATH/HandlerGrades.olean" lean/HandlerGrades.lean
lean -R packages/vesper-egraph/proofs -o "$LEAN_PATH/ArenaCorrespondence.olean" packages/vesper-egraph/proofs/ArenaCorrespondence.lean
vesper proof-audit ArenaCorrespondence --root "$LEAN_PATH" --lean "$LEAN_BIN" --timeout 120 --allow-axiom propext --allow-axiom Classical.choice --allow-axiom Quot.sound --theorem Vesper.ArenaCorrespondence.reader_exact --theorem Vesper.ArenaCorrespondence.installed_tree --theorem Vesper.ArenaCorrespondence.sites_exact --theorem Vesper.ArenaCorrespondence.installed_clause --theorem Vesper.ArenaCorrespondence.call_exact --theorem Vesper.ArenaCorrespondence.word_exact --theorem Vesper.ArenaCorrespondence.request_exact --theorem Vesper.ArenaCorrespondence.installed_request
```

`LEAN_BIN` is the absolute path to the toolchain's Lean binary.

```text
cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io tail_arena -- --test-threads 2
cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- caught_failures linear_field closure_creation_transfers_linear_ownership_once result_propagation_stops_at_the_matching_handler fail_effect_calls_preserve_the_enclosing_obligations
```

Both arena tests passed. The source test compares the checked IR
before and after optimization for 20 programs. The first expanded
run exhausted the former 15-case fuel allowance. The rerun budgets
65 million units per case and retains the separate evaluator limit.
The six ownership tests passed in the combined run, including seven
caught-failure cases. Reversing the failure-state comparison in a
scratch extraction broke `exit_exact`.

The local Lean kernel audits replayed 7,276 declarations for the
linear transfers and 1,401 for the modal checks, using only the three
axioms above. Replay these with `aspect manuscript chapter-one` as
described below. The whole-use proof covers finite traces for a single
binding. The projected proof needs resolved paths. Modal signature
selection assumes supplied callable metadata, and wrapper decoding
uses a finite chain with unambiguous names. Neither establishes that
the parser and resolver supply those inputs for every program.

## Chapter 1 review after integrating 9a863e79a (#7802)

**Owner review requested** for this record and all earlier manuscript
edits. No additional gap is marked closed. The published PDF and its
receipts have not been replaced.

Before this integration, the native compiler rebuilt from `45188d132`
passed all 48 selected CLI tests. The native and Wasm compilers agreed on
the object hashes, executable hashes and exit codes of all 32 WAL cases.
The two-worker rerun of `compiler_packages` passed 12 of 12. Front-end
comparison matched 23,547 answers and declined 548. The native and
standalone draft checks agreed on the 306-page owner draft, 206 code
blocks and 289 matrix theorems in 56 modules. The repository-wide Lean
audit accepted 313 requested modules. The separate Logos run checked
6,122,904 declarations counting repeated imports, with zero declines
and 472 unsafe or partial declarations skipped by the exporter.

After integrating `9a863e79a`, the following results supersede the older
bootstrap hashes. The commands below use the same absolute paths as the
previous run. The chapter run used the rebuilt Wasm CLI and the native
proof auditor from `45188d132`.

| Check | Result |
| --- | --- |
| Bootstrap | B, C and the Bazel compiler matched at 27,535,841 bytes, SHA-256 `4da5e022e3dc4cfba71ec72aa869399becc6e4d7278537d11d133e78670d4a30`. The supplied and recomposed CLI matched at `390854f0552d59ba1b847fc654a49c6905cfaa3504f98eb858827498f40046f9`. The audit checked 84 theorems. |
| Chapter | All 216 named theorems passed. Dependency replay reached 5,738 distinct theorems in 37 modules, with no proof aliases and only `propext`, `Classical.choice` and `Quot.sound`. |
| Executables | The new Wasm CLI passed the linked allocator audit and all 32 WAL cases. The host passed 586 tests plus the nested probe and both separate timings. The AArch64 ABI run passed 97 results including its child. A Linux guest passed all 13 lifecycle tests including cancellation through both drivers. The website passed 18 checks with the rebuilt tour module. |
| Package inventory | The new benchmark driver imports `BenchImage`, which Wasm rejects. The native suite now builds and runs both the benchmark and migration commands, checks help and rejects invalid options. All three benchmark tests and both Stage 2 support and inventory tests passed. |
| AArch64 cross-build | The rebuilt CLI now passes the former `encode_pass` failure, then declines the labeled control flow of `scalar::encode_block_pass` at check 12. This blocks the separate codegen test binary. The ABI and guest runs do not cover it. See [the related frame allocation change](https://github.com/robot-head/vesper/pull/7884). |

```text
env VESPER=VESPER VESPER_PORT_BUILDER=PORT.wasm VESPER_PORT_WASMTIME=WASMTIME VESPER_STAGE2_SERIAL=1 cargo +1.100.0 test --locked -p vesper-cli-tests --test bench_kernel_cli --test converted_capability_effects --test source_contracts_cli --no-fail-fast -- --test-threads 3
env WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-stage2-gate --test compiler_packages -- --test-threads 2
WASMTIME run --dir . --dir D CLI.wasm build --lib --target aarch64-unknown-linux-gnu --lib-name hybrid_native_backend packages/vesper-native-backend -o D/arm.o --interface D/arm.json --rust-binding D/arm.rs --target-features neon
```

## Chapter 1 review after integrating a873b3da0 (#7802)

**Owner review requested** for the changes to §§1.3 and 2.2, the lease
discussion, Appendix A.1, this record and the tracker. The checked-in
publication and receipts predate the review. The 11 scoped checks and
19 partial items are listed in [REVIEW-STATUS.md](REVIEW-STATUS.md).

The audit request, report validator and fixture now use the same schema
version. The manuscript task rejects a report with a different version.
The WAL receipt has a separate version. The manuscript, release validation,
workflow policy, Lean replay selection, Logos fixture and model auditor
tests passed. The model auditor rejected the modified helper.

| Gap | Added evidence | Limit |
| --- | --- | --- |
| 1 | `stage2_modal_graph_transfer_uses_source_declarations` exercises the extracted transfer functions. The auditor checks the module, field, fixed point and crossing proofs against those functions. | Decoding the parser's tables and selecting all crossing sites remain open. |
| 10 | Fifteen compiler probes cover specialization and refusal. The two compiler paths each passed `arena-evidence` for the same source. The proof rejects a noninitializing register update and extra return. | The linked return check covers the supported scalar instruction sequences. It gives no general proof of lowering or work. |
| 12, 13, 20 | `shared_worker_claims_only_an_uncancelled_complete_batch` and `retry_after_failed_cancel_cannot_target_a_new_cleanup_read` passed. The second failed before the retry fix. Changing the cancellation condition in a scratch copy of the Rust policy invalidated `Worker.decoded`. | The model reads three production guards. It assumes driver events, the caller protocol and the storage representation. It does not guarantee progress. |
| 21 | `nullable_predictions_include_the_callers_suffix_and_eof` and `complete_module_trace_matches_alternatives_in_declaration_order` passed. Lean checks soundness even for a bad table. Completeness needs closure and exact prediction entries without conflicts. | Neither parser's classification or recovery follows from this result. |
| 24–30 | The independently rebuilt generations B and C and Bazel's Stage 2 artifact matched at 27,533,014 bytes, SHA-256 `5842da7334174ae4612de4694d24afe1fb80dfada9061380d4efd43050c69d7f`. | A fixed point alone does not establish compiler correctness. |

The new bootstrap command follows the shipping build. Its sole WAC plug
is the receipt checker. Earlier recipes below that name a Cranelift
component apply to the earlier revisions only. Use absolute tool paths,
the Cargo target directory for TARGET and a scratch directory for D.

```text
env WASMTIME_BIN=WASMTIME bazel build //:cli_wasm //:vesper_shipped_compiler //:vesper-port-builder.wasm
WASMTIME run --dir .::. --dir D::/out --env VESPER_STAGE2_CORE=1 bazel-bin/stage2_compiler_stage2b.wasm examples/wal /out/wal.wasm
env VESPER_FIBER_ARTIFACTS=TARGET QEMU_AARCH64=QEMU TMPDIR=D aspect manuscript bootstrap-evidence -- WASMTIME CLI.wasm LEAN D/wal.wasm bazel-bin/cli_wasm_core.wasm WAC
aspect manuscript arena-evidence -- tests/fixtures/lean_extract/arena/allocate_once.ves LEAN VESPER
aspect manuscript arena-evidence -- tests/fixtures/lean_extract/arena/allocate_once.ves LEAN WASMTIME CLI.wasm
env VESPER_FIBER_ARTIFACTS=TARGET QEMU_AARCH64=QEMU VESPER_AUDIT_REPORT=D/chapter.jsonl TMPDIR=D aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER
env VESPER_PORT_BUILDER=PORT.wasm VESPER_PORT_WASMTIME=WASMTIME VESPER_STAGE2_SERIAL=1 cargo +1.100.0 test --locked -p vesper-pulse-rt -p vesper-fiber-abi -p vesper-fiber-codegen -p vesper-loom-cas -p vesper-core -p vesper-syntax -p vesper-forge-runner -p vesper-semver --all-targets --no-fail-fast
```

The host suite passed 586 tests and a nested lifecycle probe. Both manual
timings passed separately. The AArch64 Linux guest passed 13 lifecycle
tests, including the retry regression and the nested driver check, before
integrating the new encoder sources. The host build exposed three renamed
derivation errors in the Loom codec. The generated binding and adapter now
use the new names with identical tag numbers.

The new first-root offset had pointed at the task count. Before the fix,
a named entry was treated as executable main and the WAL lost its handler
facts. After the fix, the composed CLI linked and ran both branches of
`resolve` with and without optimization. Its four WAL executables returned
zero on the original input and one on all 28 inverted assertions. The
two-task serialization probe passed, including the emit bit. The 110 Stage 2
I/O tests passed before this offset fix.

```text
aspect manuscript test
aspect ci tests release-validation
aspect ci tests lean-replay-scope
env WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-stage2-gate --test compiler_packages stage2_build_support_packages
env WASMTIME_BIN=WASMTIME VESPER_CLI_WASM=CLI.wasm cargo +1.100.0 test --locked -p vesper-cli-tests --test converted_capability_effects named_entry_preserves_failure_handler_facts
env WAL_ARM_SYSROOT=SYSROOT aspect manuscript wal-native -- WASMTIME CLI.wasm AARCH64_GCC QEMU
lean -R lean -o D/FiberLease.olean lean/FiberLease.lean
VESPER proof-audit FiberLease --root D --lean LEAN --allow-axiom propext --allow-axiom Classical.choice --allow-axiom Quot.sound --theorem Vesper.FiberLease.Worker.decoded --theorem Vesper.FiberLease.Worker.worker_policy --theorem Vesper.FiberLease.Worker.ledger --theorem Vesper.FiberLease.Worker.drain_complete --theorem Vesper.FiberLease.Worker.reuse --theorem Vesper.FiberLease.Worker.suffix_hidden
```

The initial worker audit exceeded the kernel memory budget. Scanning the
ASCII grammar over the original bytes let the native auditor replay 743
constants at the same limit. The six named proofs used only the three
listed axioms. In a scratch copy, changing `!cancelled` to `cancelled`
still failed kernel checking of `decoded`. The standalone draft check
before this scanner change passed 289 matrix theorems in 56 modules and
preserved all 206 code blocks. QPDF checked the 306-page owner draft.

The pre-push checks passed for 29 handwritten Rust files, Clippy with
warnings denied, Bazel package sync, automation policy and Vesper formatting
on 40 files. Stage 2 reported partial coverage on 34 files and 1,192
inherited diagnostics. The generated Loom binding differs from rustfmt's
preferred layout. The harness requires byte agreement with the compiler
output, which was checked separately. No exclusion was added.

### Replay of 535e78879

After the task and scanner repairs, `bootstrap-evidence` replayed 84
theorems. The stage B and C hashes still matched the Bazel compiler above.
The recomposed and supplied CLIs both hashed to
`abc3688fe4fce98f81a8a63a6cbbbe5d03c05ba7ed912f688f6d7bdb8755e418`.
The independently built front-end core and Bazel core both hashed to
`3c9f50e34184aa27f3f1fa51840399b94a6d2312308c932f3376d5a01084e4dc`.
The CLI passed `arena-evidence` and generated the five inputs for
`chapter-one`. The native proof auditor used for that run was the earlier
build. The chapter checked 216 named theorems. The full dependency traversal
of those roots reported 5,738 distinct theorems in 37 modules, no proof
aliases and only `propext`, `Classical.choice` and `Quot.sound`.

```text
TYPST compile --ignore-system-fonts --root . docs/manuscript/main.typ D/owner.pdf
qpdf --check D/owner.pdf
env VESPER_FIBER_ARTIFACTS=TARGET QEMU_AARCH64=QEMU TMPDIR=D aspect manuscript check-draft -- WASMTIME CLI.wasm LEAN TYPST D/owner.pdf
WASMTIME run --dir .::. --dir D::/out --env VESPER_STAGE2_CORE=1 bazel-bin/stage2_compiler_stage2b.wasm packages/vesper-tour /out/tour.wasm
env TYPST_BIN=TYPST VESPER_TOUR_WASM=D/tour.wasm aspect website build
aspect website check
```

The draft rerun reported 306 pages, no layout errors, 206 preserved
code blocks and 289 matrix theorems across 56 modules. The website needs
the tour package as its browser module. With that input all 18 tests
passed, with no skips. The owner draft remains separate from publication.

### Post-integration regressions

The Stage 2 I/O suite again passed all 110 tests. The new allocator fixture
was missing recorded CLI results. The recording run added 46 rows for the
fixture and its malformed variant across 22 families. No existing row
changed or disappeared. The package inventory initially missed the split
`vesper-tool-bench-kit`. The focused rerun passed the inventory and built
the separate `vesper-tool-bench` command, checking help and rejection of an
invalid flag. The timing harness imports the kit.

```text
env WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- --test-threads 4
env WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-stage2-gate --test compiler_packages -- stage2_fixed_point_lists_every_package stage2_build_support_packages
env WASMTIME_BIN=WASMTIME cargo +1.100.0 test --locked -p vesper-stage2-gate --test goldens --test cli_front --no-fail-fast -- --test-threads 2 --nocapture
cargo +1.100.0 test --locked --target aarch64-unknown-linux-gnu -p vesper-fiber-abi --all-targets --no-fail-fast -- --test-threads 1
aspect acceptance test-fiber-guest -- IMAGE BUSYBOX LIB_DIR LIFECYCLE
VESPER build --lib --target aarch64-unknown-linux-gnu --lib-name hybrid_native_backend packages/vesper-native-backend -o D/arm.o --interface D/arm.json --rust-binding D/arm.rs --target-features neon
```

With the cross linker, sysroot and QEMU runners configured, the ABI
suite passed 97 tests counting the nested probe. In a full Linux guest
the rebuilt lifecycle binary passed all 13 tests, including the nested
io_uring and epoll checks. The separate `vesper-fiber-codegen` cross-test
build still fails. Its encoder dependency rejects `aarch64::encode_pass`
at 4,616 slot bytes against a 4,096-byte limit. An isolated build from
`a873b3da0` using that revision's seed, CLI and sources reproduced exactly
the same failure. No frame limit or test was changed to bypass it.

## Chapter 1 follow-up through 96e6905dc (#7802)

**Owner review requested** for §§1.3, 2.2, 4–5, the evidence matrix and the earlier
specification changes. The checked-in publication and receipts predate
this draft. The [tracker](REVIEW-STATUS.md) distinguishes the checked
examples from the remaining general proof obligations.

### Evidence by review item

The numbering follows the [review tracker](REVIEW-STATUS.md). The source
of the claims is [Chapter 1 at the reviewed revision](https://github.com/robot-head/vesper/blob/dab991a3827711198436490c528e021ff3b64eb8/docs/manuscript/content.typ#L130).
The issue does not contain a separate list of 30 acceptance tests.
The table identifies checks actually run. See the tracker for the scope
of each theorem and the missing implementation or proof. The named tests
are filters for the Cargo commands below.

| Gap | Requirement | Regression tests or review evidence |
| --- | --- | --- |
| 1 | Usage floors | `stage2_field_floors_survive_aliases_and_combined_qualifiers`, `stage2_package_fields_follow_renamed_owner_bounds` |
| 2 | Place separation | `dynamic_slice_order_stays_in_the_proving_branch`, `matches_element_set_oracle_on_small_domain` |
| 3 | Scoped workers | `scope_checks_both_children_across_return_boundaries` |
| 4 | One-shot handlers | `product_handler_state_follows_each_resumption`, `handler_clause_still_refuses_an_inout_capture` |
| 5 | Lexical evidence | `parking_entries_reject_direct_evidence_at_either_depth`, `wrong_evidence_is_rejected_and_ownership_returned` |
| 6 | Refinement inference | `stage2_symbolic_calls_and_while_invariants`, `postconditions_on_success_do_not_hide_overflow` |
| 7 | Strong updates | `array_strong_updates_preserve_siblings_and_snapshots`, `strong_update_transitions_typestate_and_rejects_aliased` |
| 8 | Ghost erasure | `stage2_ghost_evidence_leaves_identical_executable_bytes`, `native_proof_tool_checks_before_erasure` |
| 9 | Extraction | The bootstrap compares the five emitted modules. The chapter auditor checks dependencies on the emitted handler instance and lift. |
| 10 | Tail fusion | `tail_arena_checked_source_specialization_preserves_both_observables`, `tail_arena_witness_checks_the_extracted_bump`, `checked_byte_allocator_links_as_a_native_export` |
| 11 | Research sources | Checked the OxCaml modes introduction and matched the five DOI titles against Crossref metadata. |
| 12 | Outstanding operations | `every_ticket_needs_a_distinct_terminal_completion`, `worker_barrier_covers_normal_failure_and_cancel_edges` |
| 13 | Cancellation | `dropping_a_retained_task_in_worker_callbacks_preserves_its_barrier`, `cancellation_resumes_each_parked_fiber_exactly_once` |
| 14 | Projected calls | `nested_projections_through_an_inferred_callback` |
| 15 | Build authority | `only_approved_expansions_can_delegate_to_a_private_child`, `approved_mounts_bind_host_and_guest_even_on_a_cache_hit` |
| 16 | Rust comparison | Checked the links to the Rust manuals on forgetting, pinning and borrow splitting. §1.2 also distinguishes destructor panic from a returned failure. |
| 17 | Exhaustion premises | Compared §1.3 with Theorem 2 for terminal runs, copy results and exposed effects. The open result case accounts for returned owners. |
| 18 | Compiled ownership | `linear_field_moves_account_for_the_remaining_places`, `tracked_containers_and_overwrites_preserve_obligations` |
| 19 | Ownership on failure | Compared the §1.3 reaper and stationary borrow with the caught failure and owned transaction in §1.4. |
| 20 | Fiber and driver state | `callee_saved_registers_survive_interleaved_switches`, `kernel_cancellation_during_io_on_every_host_driver` |
| 21 | Prediction tables | `bracket_predictions_agree_with_the_parser`, `prediction_replay_rejects_missing_closure_facts` |
| 22 | Macro limits | `quotation_bindings_and_runtime_caps_limit_cached_and_fresh_runs`, `a_nested_component_cannot_widen_an_ancestor_mount_grant` |
| 23 | Loom and export transport | `LoomCorrespondence.checked_complete`, `initial_rows`, `visit_complete`, `test_native_visit`, `sort_lane`, `test_native_order`, `visit_prefix`, `visit_save`, `test_visit_spans`, `visit_dependencies`, `test_dependency_selection`, `mismatch_report`, `test_version_mismatch`, `requirement_match`, `test_requirement_selection`, `test_requirement_operators`, `prerelease_order`, `test_identifier_order`, `transfer_features`, `test_feature_transfer`, `visit_requirements`, `selected_effects`, `test_selected_effects`, `visit_start`, `refresh_rows_exact`, `test_visit_refresh`, `visit_features`, `prepared_expansion`, `test_nested_feature_closure`, `validated_packages`, `manifest_total`, `test_manifest_dependencies`, `cap_total`, `test_manifest_reports`, `ordered_packages`, `test_select_winners`, `package_indices`, `package_selected`, `test_package_indices`, `prepare_indices`, `prepared_root`, `prepared_default`, `test_initialize_universes`, `dense_indices`, `numbered_features`, `test_dense_indices`, `root_request`, `default_request`, `test_request_features`, `test_initialize_rows`, `checked_foreign`, `foreign_exact`, `test_foreign_head`, `test_foreign_warning`, `test_complete_snapshot`, `test_snapshot_ranges`, `test_sorted_snapshot`, `test_final_reports`, `test_index_order_and_reuse`, `test_mask_reuse`, `test_cycle_multiple_bits_one_requeue`, `model_versions_are_part_of_the_certification_boundary`, `passing_mode_changes_never_silently_discharge_linear_obligations` |
| 24 | Compiler correspondence | The fixed point, export image checks, negative controls and chapter dependency replay are described below. |
| 25 | WAL executable | The first and final compiler generations reproduced the same program. Its entry passed all seven cases. |
| 26 | Unwind diagnostic | `chapter_one_wal_exits_preserve_ownership`, `result_propagation_stops_at_the_matching_handler` |
| 27 | Flush failure | The injected failure cases check abort, release, recycling and absence of publication. |
| 28 | Count boundary | The WAL exercises the maximum and its predecessor. The audit checks `SingleSlot.append_contract`. |
| 29 | Publication | The success cases check both fields. Each error case checks the old index and count. |
| 30 | Listing and proof | Both publication checks compare the listing with the package and audit the generated WAL bridge. |

### Compiler, runtime and proof replay after 2e5906dd6

The shipped x86-64 Linux compiler built successfully. Its SHA-256 is
`09b2310db4b79e35660604e57ca063245c44bbcca2826e1f4c93601d23c46767`.
It passed 37 capability and effect tests, both benchmark entry tests
and all eight contract tests, including building and executing the
proof tool. The earlier failure in the compiled benchmark entry test
no longer occurs. Clippy passed for the touched crates and all targets,
including a run that built the Vesper ports.

The bootstrap task reproduced the compiler and WAL hashes listed below.
All five extractions matched between the two composed CLIs, including
the new state and switch input. The bootstrap audit covered 55 theorems.
The chapter run checked 177 named theorems in 21 modules. Its 16 root
reports covered 37 distinct modules with 5,131 distinct theorem names,
zero proof aliases and only `propext`, `Classical.choice` and `Quot.sound`.
Repeating this run with the rebuilt native auditor produced byte-identical
chapter reports. The switch comparison requires both Cargo target
libraries and the commands below.

Two full `aspect ci lean` runs gave identical reports for 313 requested
modules. The 145 roots covered 315 modules including imports and 27,667
distinct theorem names. The same three permitted axioms appeared. Four
roots outside the chapter also reported kernel-checked proof aliases.
`ResourceModel42.Acceptance` reported three. The `Lean4LeanLevel42` roots
`ReconstructionFinal`, `MapTreeValueFinal` and `CompletionFinal` reported
one each. The audit checks copies of proofs of generated equations
against the original declarations. This replay is distinct from the
sealed Logos sweep. The fuel projection and execution limits described
below still apply.

```text
jq -s '[length, ([.[].modules[]] | unique | length), ([.[].theorems[]] | unique | length), ([.[].axioms[]] | unique), [.[] | select(.proof_alias_count > 0) | [.root, .proof_alias_count]]]' D/model.jsonl
```

Both publication checks accepted the same Typst 0.15.1 draft. It has
305 pages, 375 bookmarks, 776 links, 206 preserved code blocks and
eight embedded fonts. The two audits each checked 250 matrix theorems
across 56 modules. The preceding draft failed both layout checks on
a sparse last page. Tightening the vertical inset removed that page.
QPDF found no syntax or stream errors. The review PDF SHA-256 is
`2d21b6d7db98e1d3c8bde1dbabfbcd663d1f440dfc763e787c2f08a0d37169c3`.
The website rebuild and all 18 checks passed. Use the same TARGET
and QEMU as in the switch and state checks.

```text
typst compile --ignore-system-fonts --root . docs/manuscript/main.typ /tmp/draft.pdf
qpdf --check /tmp/draft.pdf
env VESPER_FIBER_ARTIFACTS=TARGET QEMU_AARCH64=QEMU TMPDIR=D aspect manuscript check-draft -- WASMTIME CLI.wasm LEAN TYPST /tmp/draft.pdf
env VESPER_FIBER_ARTIFACTS=TARGET QEMU_AARCH64=QEMU TMPDIR=D aspect manuscript verify -- --pdf /tmp/draft.pdf --typst TYPST --lean LEAN --vesper VESPER
```

The website workflow now builds both archives and sets both variables
for publication. Locally the switch comparison also passed with the
workflow's stable Rust toolchain (1.100.1). Substituting an x86-64
archive for the Arm one failed the ELF format check.

### Independent Logos replay

The sealed Logos checker completed 313 modules in 50 batches. It
checked 6,122,140 declarations across the batches, including repeated
imports. There were zero declines and no withheld root declarations.
The negative control was refused in batch 2. The exporter skipped
468 unsafe or partial declarations in the requested modules, or 68,280
across all batch closures including repeated imports. For example,
`VesperExtracted.StateExports` had 1,325 checked declarations and two
skipped recursive implementation helpers. The Lean kernel audit above
checks dependencies and axiom use separately.

Use the absolute paths of the built driver, Git, Lean, Lake and Cargo
1.99.0. SEALED must be an absent directory. The setup fetches the pinned
sources, checks them and builds and seals the independent checker.

```text
cargo build --locked -p vesper-oracles --bin logos42
aspect ci tests logos-setup
aspect maintenance logos42 setup -- --directory SEALED --driver DRIVER --lean LEAN --lake LAKE --git GIT --cargo CARGO
env VESPER_FIBER_ARTIFACTS=TARGET QEMU_AARCH64=QEMU TMPDIR=D aspect maintenance logos-sweep sweep -- --root SEALED --driver DRIVER --lean LEAN --vesper VESPER --report D/sealed.json --jobs 10 --batch-jobs 4
jq '[.status, .modules, (.batches|length), ([.batches[].logos_checked]|add), (.declined|length), ([.per_module[].withheld|length]|add), ([.per_module[].skipped_unsafe_or_partial|length]|add), .coverage_control]' D/sealed.json
```

### Linux WAL execution and controls

The native CLI's interpreter and JIT returned zero. Its diagnostic for
`examples/rejected/error_unwind.ves` was E0402 on the abortable effect,
with the owning binding as a related span. The native and composed
Wasm CLIs also emitted Linux objects for both x86-64 and AArch64.
Each compiler and target combination was tested with optimization on
and off. All eight linked executables returned zero. Inverting each
of the seven assertions separately gave 56 more executables. Each
returned one with no output. The verifier requires each assertion to
occur exactly once and records both object and executable hashes.
The object hashes differ across compilers. These are behavioral checks.
The Lean proof of the extracted transaction does not extend through the
two code generators.

```text
VESPER run examples/wal
VESPER jit examples/wal
VESPER check examples/rejected/error_unwind.ves --json
aspect manuscript wal-native -- VESPER GCC QEMU
aspect manuscript wal-native -- WASMTIME CLI.wasm GCC QEMU
```

Run on x86-64 Linux with host `cc`, an AArch64 GCC driver and the Arm
static C library. QEMU here is the user-mode AArch64 emulator. An
unconfigured host linker failed on the Arm object. The task uses
`emit --emit object` and links that object with the cross driver.
For a relocated toolchain set WAL_ARM_SYSROOT to its sysroot and
include its binaries and host libraries in PATH and LD_LIBRARY_PATH.

### Front-end corpus and additional lint checks

```text
env WASMTIME_BIN=WASMTIME TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test goldens --test cli_front --no-fail-fast -- --test-threads 2 --nocapture
env VESPER_STAGE2_LINT_CLI=COMPONENT TMPDIR=D cargo +1.100.0 test --locked -p vesper-stage2-gate --test cli_front -- --ignored typed_package_lint --nocapture
```

The first command passed. Across 1,184 sources, the front end answered
23,510 cases with zero differences and declined 545. The gate recorded
6,413 Forge comparisons. All 592 component builds and 24 verified builds
answered. The generator fixture check and eight answers-file tests passed.
The recording entry did not update the reference corpus. The separate
component test is covered by the main comparison.

The second command ran two additional tests normally ignored by Cargo.
Both failed on this branch and on `96e6905dc`. For the first test the
report includes L0601 at the requested span but does not report the
expected partial catalog. For the second, the broken graph returns
`status: invalid` before the expected `policy.unavailable` detail. The
later probes in these tests were not reached. Running those inputs
separately with the native compiler gave full coverage on the copied
encoder and partial coverage with specific detail on the backend CFG
module. Both original assertions remain in place. This is a separate
result from linting the 36 edited files.

For COMPONENT, use a wide-heap Stage B build of the uncomposed CLI
component. For the comparison, repeat with an empty BASE directory,
the same seed and these commands, using COMPONENT = BASE/cli.wasm.

```text
mkdir -p BASE/src
git archive -o BASE/src.tar 96e6905dc packages crates
tar -xf BASE/src.tar -C BASE/src
WASMTIME run --dir BASE/src::. --dir BASE::/out --env VESPER_STAGE2_HEAP_PAGES=262144 --argv0 stage2 bootstrap/stage2-seed/stage2.wasm packages/vesper-stage2 /out/A.wasm main
WASMTIME run --dir BASE/src::. --dir BASE::/out --env VESPER_STAGE2_HEAP_PAGES=262144 --argv0 stage2 BASE/A.wasm packages/vesper-stage2 /out/B.wasm main
WASMTIME run --dir BASE/src::. --dir BASE::/out --env VESPER_STAGE2_HEAP_PAGES=262144 --argv0 stage2 BASE/B.wasm packages/vesper-cli /out/cli.wasm main
```

### Linux fiber switches

**Owner review requested** for the additions to §15.5 and Appendix A.1.
The switch check assembles the two Linux definitions in
`crates/vesper-fiber-abi/src/switch.rs` with LLVM. With
`VESPER_FIBER_ARTIFACTS` set it requires exactly one defining object
in each Rust archive. It compares that object and its linked symbol
with the assembly input to Lean. This checked 33 AArch64 instructions
and 54 System V x86-64 bytes. Leave the variable set for each proof
and publication command when reproducing the archive comparison.

```text
cargo +1.100.0 build --locked -p vesper-fiber-abi --lib --target x86_64-unknown-linux-gnu --target aarch64-unknown-linux-gnu
env VESPER_FIBER_ARTIFACTS=TARGET aspect ci tests logos-sweep
env VESPER_FIBER_ARTIFACTS=TARGET QEMU_AARCH64=QEMU VESPER_LEAN=LEAN VESPER_BIN=VESPER VESPER_AUDIT_REPORT=D/model.jsonl TMPDIR=D aspect ci lean
env VESPER_FIBER_ARTIFACTS=TARGET QEMU_AARCH64=QEMU VESPER_AUDIT_REPORT=D/chapter.jsonl TMPDIR=D aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER
```

TARGET is the absolute Cargo target directory. The archive checks use
`llvm-ar` and `llvm-nm` in addition to the object tools below. The Lean
statements assume valid, separate frame ranges and a writable saved
pointer slot. The round trips require the incoming frame to remain
intact. The proofs use a decoder for the instructions in these symbols.
They do not establish the hardware semantics of the instructions,
prove valid inputs at every scheduler call or cover Windows or Darwin.

For the runtime tests, use the AArch64 GNU linker with the matching
Linux sysroot and a QEMU user-mode runner. The local run used GCC 15,
QEMU 10.2.1 and the cross libc from Ubuntu. The AArch64 escrow, fiber
lifecycle and floating-point environment suites passed seven tests.
These were emulated runs. Setting VESPER_PROBE_RUNNER for the child
processes allowed all 95 top-level fiber ABI and code generation tests
to run. The timing test also passed separately. User-mode QEMU reported
ENOSYS for io_uring, so the successful result there covers epoll only.
Both drivers passed the kernel cancellation probe on the x86-64 host.

The image check compared the proof inputs with the actual lifecycle
executables on both architectures. It used the ELF load mappings and
read the bytes with `od`. The 54 x86-64 bytes started at file offset
7,817,120 (virtual address 7,821,216). The 132 Arm bytes started at
5,478,000. Replacing the first instruction byte with zero in a copy of
the Arm image failed the comparison at offset zero within the function.
Fixtures cover a final file-backed byte, an overrun into zero-filled
memory, partial and duplicate mappings, writable code and text relocations.

The full-system task checks the copy of the executable that goes into
the initramfs before booting an isolated AArch64 guest. It checks the
actual completion messages from both drivers, the complete lifecycle
suite and a clean shutdown. All 12 lifecycle tests passed on QEMU 10.2.1
with the Ubuntu 7.0.0-14-generic kernel, including the blocked pipe read
on each driver. Substitution of the passing escrow test binary failed the
result checks and, after the image check was added, failed before boot
because the switch symbol was missing. The guest used software CPU
emulation. No physical Arm machine or storage device was tested here.

```text
env VESPER_PROBE_RUNNER='QEMU -L SYSROOT/usr/aarch64-linux-gnu' CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=GCC CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS='-C link-arg=--sysroot=SYSROOT' CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUNNER='QEMU -L SYSROOT/usr/aarch64-linux-gnu' cargo +1.100.0 test --locked --target aarch64-unknown-linux-gnu -p vesper-fiber-abi -p vesper-fiber-codegen --all-targets --no-fail-fast -- --test-threads 1
env VESPER_FIBER_ARTIFACTS=TARGET aspect acceptance test-fiber-images -- HOST_LIFECYCLE LIFECYCLE
env VESPER_FIBER_ARTIFACTS=TARGET aspect acceptance test-fiber-guest -- IMAGE BUSYBOX LIBDIR LIFECYCLE
```

Use an uncompressed arm64 Linux Image, a static AArch64 BusyBox with
init, mount and poweroff, the AArch64 runtime library directory and
the `tests/lifecycle.rs` executable printed by Cargo. HOST_LIFECYCLE
is the executable printed for the same suite on x86-64. The full-system
task uses GNU cpio and `qemu-system-aarch64`. For a local emulator set
QEMU_SYSTEM_AARCH64 to its absolute path. Reuse the cross-compilation
environment and run `cargo +1.100.0 test --locked --target aarch64-unknown-linux-gnu -p vesper-fiber-codegen --test sh7 -- --ignored --nocapture`
for the timing control.

### Ownership, arena and AArch64 replay

**Owner review requested** for the executable correspondence example in
§1.3, the prediction table in §2.2, the projected move rule in §4 and
the Appendix A.1 matrix. The state export gate combines the production
`inc` and `saturating_add_u64` definitions with `state_exports.ves`. It
compiles exactly that input to Lean and an AArch64 Linux object. The
gate checks the export ABI, reads symbol bytes by ELF section index
and compares the object with a static link containing the test caller.
Lean checks both compiler instruction selections for all register inputs.
The mapping of instruction words to operations is trusted. The memory
proof assumes a single valid, exclusive, aligned word. Neither the linker
nor the extractor has a general refinement proof.

Use LLVM 21.1.8 (`llvm-readobj`, `llvm-mc`), `ld.lld` or the copy shipped
with Rust, and QEMU user mode 10.2.1. Set QEMU_AARCH64 to the emulator
path to run the linked image as well as check its words. The emulator
exercises overflow, saturation and both sides of both branches. It ran
successfully on the standalone and native compiler outputs. Removing
stores, reversing the conditional and changing the increment each refute
agreement in Lean. The Aspect tests also reject duplicate symbols,
truncation, wrong architecture, relocation and ABI changes.

```text
aspect ci tests logos-sweep
env VESPER_LEAN=LEAN aspect ci tests model-audit
env QEMU_AARCH64=QEMU VESPER_LEAN=LEAN VESPER_BIN=VESPER VESPER_AUDIT_REPORT=D/model.jsonl TMPDIR=D aspect ci lean
env QEMU_AARCH64=QEMU VESPER_AUDIT_REPORT=D/chapter.jsonl TMPDIR=D aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER
env QEMU_AARCH64=QEMU TMPDIR=D aspect manuscript bootstrap-evidence -- WASMTIME CLI.wasm LEAN /tmp/wal-draft/wal.wasm CORE.wasm WAC CRANELIFT.wasm
cargo +1.100.0 test --locked -p vesper-syntax --all-targets
```

For gap 10 the arena proof now follows finite sequences in a fixed scope.
Requests and the final computation may depend on earlier addresses. In
the exhausted case each alignment must be positive. The proofs preserve
the charge of the successful prefix. The Stage 2 extractor still declines
`packages/vesper-optimize/src/tail_arena.ves` (#2922). The matcher and the
lowering pass remain outside this proof.

For gap 18, the indexed field model replays declaration-order updates,
cached obligations and branch joins over unbounded indices. It assumes
resolved fields with valid floors. The model audit replayed 6,992
constants for the unified module. The ticket proof also accounts for
the extra empty frame emitted by the compiler and covers values outside
the encoding of a source suspension. The trace, nested and branch
fixtures share this proof. The audit checks recursive fuel companions
separately from omitted partial executables, as discussed below.

The 201 syntax tests include right-to-left replay of all encoded
productions, missing FIRST and FOLLOW entries, nullable suffixes and
caller-dependent conflicts. `LL.verified_trace` derives uniqueness from a final unchanged pass over each table and the absence of conflicts. This models the ordered sweeps, including empty right sides and truncated prefixes. Correspondence between the Rust data structures and the Lean tables remains open. All 12 compiler package tests passed in
one run with no retries.

### Earlier replay on the compiler sources at f396e8de3

The subsequent merge of `96e6905dc` brings the Windows COFF
relocation-overflow change from main. The Linux measurements below
do not qualify the new Windows object writer.

All 109 Stage 2 package I/O tests passed. The compiler reached a
27,735,420-byte fixed point. A and C reproduced the same seven-case WAL
core. C reproduced the uncomposed CLI. After recomposition, the two
CLIs emitted the same four Lean modules. Kernel replay covered 29
bridge and WAL theorems, including `selected_clause`. This checks
repeatability of particular artifacts. General translation correctness
remains open.

The updated `chapter-one` task checked 128 named theorems across 19
matrix modules with fresh extractions. It also replayed the declarations
of the modules and their imports. The 14 root reports cover 34 distinct
modules after deduplication, including generated declarations. No proof
aliases were found. The only reported axioms were `propext`,
`Classical.choice` and `Quot.sound`. To save the detailed reports,
set VESPER_AUDIT_REPORT to a writable file path. For example,

```text
env VESPER_AUDIT_REPORT=D/chapter.jsonl TMPDIR=D aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER
```

Both publication verifiers accepted the 305-page draft with 201 matrix
theorems in 55 modules, 375 bookmarks, 776 links, eight embedded fonts
and 206 preserved code blocks, including 43 Lean listings. QPDF reported
no syntax or stream errors. This review copy has no release receipt.

| Draft replay artifact | SHA-256 |
| --- | --- |
| Stage 2, B and C | `4b617d1594e4b2998ef7f87d4108a8d1a84cfb74ed07c5b6c4648f77ac0d8a19` |
| Uncomposed CLI | `6f1fe70dfa932e435df29b671150957c8a1e491e50180d37764032a0eca998da` |
| Composed CLI | `5d1ba5fd0d9b776cf19291102dd13a8e379d6c3f4bc1b68ef152f73483c4b4b5` |
| Recomposed CLI | `6a2d8cbae77230da0b6468d546c90d7517a766bfe3d63502144732e74ef49635` |
| WAL core | `ce955486246b57ebbfacabecaff338827141de034379239013217fd45af87a35` |
| Native proof auditor | `d42b48156ff6006fd39b1ef02627a430a0b6e50eb445a92f5ec9f4e6a277fb67` |
| Owner review PDF | `227469177724f9bb3f526492df4f75a586fb2c797dfb875da4d9079369db68fc` |

### Self-hosting and executable checks

At `b09276689`, the pinned seed built A. A built B and B built C. B and C compared
identically (27,733,642 bytes, SHA-256
`ec38f9df60eeb656487e7e17f8763a3a1fd50e6383eccb8222a94b3ebde96ee5`).
The core WAL executable has SHA-256
`ce955486246b57ebbfacabecaff338827141de034379239013217fd45af87a35`.
The core and component entries returned zero. The independent
`wal-evidence` check matched the core to a fresh build and rejected
substitution of a component. The five WAL proofs passed. The bootstrap
task also rebuilds the CLI using C. Compare the uncomposed CLI bytes
before composition. WAC can order component imports differently on
successive runs. The task therefore compares the four extracted Lean
files from both composed CLIs and reports both component hashes.
If the temporary filesystem has a quota, set TMPDIR to a directory
with space for all compiler generations, CLI components and Lean files.

Use Wasmtime 51.0.1, Lean 4.35.0 and Typst 0.15.1. Substitute paths for
WASMTIME, LEAN and TYPST below. Use absolute paths for the tools and
artifacts, including PORT.wasm for `bazel-bin/vesper-port-builder.wasm`.
CLI.wasm denotes the composed
`bazel-bin/vesper-cli.wasm`, STAGE2.wasm the self-built
`bazel-bin/stage2_compiler_stage2b.wasm`. The bootstrap task uses
a scratch directory and leaves the pinned seed unchanged. Use
`bazel aquery 'outputs(".*vesper-cli.wasm", //:cli_wasm)'` to identify
the WAC executable and CRANELIFT.wasm input in the Bazel execution root.
CORE.wasm denotes the uncomposed `bazel-bin/cli_wasm_core.wasm`.

```text
bazel build //:cli_wasm //:stage2_compiler //:port_builder @wasmtime//:wasmtime
mkdir -p /tmp/wal-draft
wasmtime run --dir .::. --dir /tmp/wal-draft::/out --env VESPER_STAGE2_CORE=1 STAGE2.wasm examples/wal /out/wal.wasm
aspect manuscript wal-evidence -- WASMTIME STAGE2.wasm CLI.wasm LEAN /tmp/wal-draft/wal.wasm
aspect manuscript bootstrap-evidence -- WASMTIME CLI.wasm LEAN /tmp/wal-draft/wal.wasm CORE.wasm WAC CRANELIFT.wasm
env VESPER=VESPER WASMTIME_BIN=WASMTIME VESPER_CLI_WASM=CLI.wasm VESPER_PORT_BUILDER=PORT.wasm VESPER_PORT_WASMTIME=WASMTIME VESPER_STAGE2_SERIAL=1 cargo +1.100.0 test --locked -p vesper-cli-tests --test source_contracts_cli -- --test-threads 3
cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- stage2_package_fields_follow_renamed_owner_bounds stage2_keeps_linear_resumptions_across_owned_sequence_loops chapter_one_wal_exits_preserve_ownership nested_projections_through_an_inferred_callback result_propagation_stops_at_the_matching_handler stage2_moves_linear_generator_captures_along_selected_edges tail_arena_witness_checks_the_extracted_bump fail_effect_calls_preserve_the_enclosing_obligations stage2_fuses_linear_generator_after_consuming_its_capture_on_failure linear_field_floor_requires_consuming_the_aggregate stage2_transfers_nested_linear_generator_items dynamic_slice_order_stays_in_the_proving_branch stage2_retains_sink_owned_linear_generator_captures scope_checks_both_children_across_return_boundaries closure_creation_transfers_linear_ownership_once linear_temporaries_must_be_consumed tracked_containers_and_overwrites_preserve_obligations linear_field_moves_account_for_the_remaining_places stage2_field_floors_survive_aliases_and_combined_qualifiers stage2_ghost stage2_checks_ghost
cargo +1.100.0 test --locked -p vesper-stage2-gate --test compiler_packages -- stage2_symbolic_calls_and_while_invariants --exact
```

The initial 22 selected tests passed. The full run exposed a diagnostic
regression in `stage2_source_contracts` (107 passed, one failed).
The checker classified forcing a clock in ghost code as E1597 before
elaborating the clock contract. The fix elaborates contracts on a private
copy, leaving runtime elaboration intact. The original E1598 assertion and
an additional zero-tick guarded fix now pass. Both standalone positive
controls returned 42. The full rerun passed all 108 tests without
filtering or skipping cases. Reproduce it with the following command.

```text
cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- --test-threads 6
```

A prior run failed building A
on an unsupported projection in a new loop check. An explicit first-slot
lookup fixed the bootstrap. The source-contract test passed 11 cases,
including shadowed functions, changing arguments, inductive bounds,
zero iterations and overshoot. Five equivalent ghost programs yielded
byte-identical components. Standalone and native export-front probes
rejected runtime observations, an ill-typed ghost binding and overflow.
The native probe covered planning and lowering only. The 22 bracket
predictions agreed with the Rust parser and a standalone Stage 2 build
of the `test_bracket_predictions` expressions in `vesper-ast`.

The composed CLI initially rejected two valid cases after successful
contract checking. Refined aliases remained in the ordinary type arena,
and the effect check had lost the bound on a checked increment. All
seven CLI tests passed after projecting proved storage and separately
proving the absence of overflow. They cover alias chains, shadowing,
postconditions, strong updates, arrays and call congruence. Addition,
subtraction and multiplication passed at the exact u8 boundary. Relaxing
each bound by one produced E0401. The seven `WordOverflow` results
assume interpreted word values. Circuit correspondence remains open.

### Follow-up checks after the clock fix

Four additional regressions left a linear field in a partially moved
record. Both compilers now reject the direct and branching losses with
E0302. In particular, consuming the other fields in the same or opposite
orders on two paths does not discharge an explicitly linear sibling.
Destructuring and consuming the record returns 42. Fifteen projected
move cases agreed on the compiler built by the seed and its successor.

The new allocation test compares the checked AST before and after
optimization. It inspects both the address and the cursor, lowers each
version and evaluates the resulting IR. The nine inputs exercise zero,
the exact bound, exhaustion, wraparound, a strict guard, changed
resumption arguments, a non-tail use and an intervening statement.
Absent type rows prevent selection. The inner evaluation has a bound of
100,000 steps per call. The enclosing Wasm test runs the complete
pipeline repeatedly. It exhausted the default 200 million fuel and
finished at one billion. This budget applies only to that new test.

The first compiler package run found a stale inventory and a probe
missing its code definitions. The updated suite accounts for 16 more
packages and copies the real `src/codes.ves` into the Cranelift probe.
It also tests the B-tree snapshot, quorum revocation and layout report.
WASI cannot write a response by handle. The erasure tool reports an
I/O error there. The native stream test covers successful erasure and
rejection. The eighth CLI contract test requires VESPER even when
VESPER_CLI_WASM selects a component for the other seven.

```text
cargo +1.100.0 test --locked -p vesper-stage2-gate --test compiler_packages -- --test-threads 3
env VESPER=VESPER VESPER_PORT_BUILDER=PORT.wasm VESPER_PORT_WASMTIME=WASMTIME VESPER_STAGE2_SERIAL=1 cargo +1.100.0 test --locked -p vesper-cli-tests --test bench_kernel_cli --test converted_capability_effects --test source_contracts_cli
```

### Kernel and publication checks

The earlier chapter task read the displayed matrix, extracted four modules
afresh, compiled their proofs and checked the theorem inventory,
dependencies and axioms. The initial run with the composed CLI
`f58446eafe557b74e7dd147214849a58ad3a3ab390dc990e41b781e89e2bd736`
replayed 98 theorems. Only `propext`, `Classical.choice` and
`Quot.sound` appeared. The audit ties the proofs to the extracted
definitions. Proving correctness of the extractor and native code
remains open. The draft compiled to 304 pages and passed QPDF syntax
and stream checks. The standalone draft audit exercises the repository
kernel helper directly. The native publication check separately requires
the shipped CLI and its embedded auditor. VESPER denotes the path
`bazel-bin/shipped/vesper`. A cached December 12 binary lacked support for
bitwise Lean extraction and rejected a compiler-generated recursion
companion. Building the native executable locally resolved both errors.
The next draft replayed 103 chapter theorems and 176 matrix theorems
with the generated handler instance selected explicitly. The dependency
audit checks that Lean refers to both the emitted and modeled dictionaries.

The expanded audit on the clock fix passed all 127 chapter theorems with
the repository helper and native `vesper proof-audit`. The full
`check-lean-models` task passed. Permitted axioms were unchanged. The
modal proof uses the generated update, with comparisons and row order
represented in Lean. The loop proof requires the stated coverage and
precision conditions. The scheduling proof starts at a checked sequence
of byte accesses, before establishing correspondence to actual machines.

The first 305-page draft failed both layout checks because its final
page was sparse. After increasing the cell inset in the Chapter 1 table,
the standalone and native verifiers both passed without changes to
their layout rules. They found 375 bookmarks, 776 links, eight embedded
fonts and all 206 code blocks, including 43 Lean listings. They replayed
200 matrix theorems across 55 modules.

The first separate module audit covered the complete declaration sets of
all 15 changed Lean modules and their imported models. It reported no
proof aliases and no other axioms. To repeat it, use the freshly built
artifact directory for ARTIFACTS, a separate empty directory for HELPER
and each changed Lean module name for MODULE. The four generated bridges
require the corresponding extracted modules in ARTIFACTS.

```text
LEAN -j1 -o HELPER/Audit.olean tools/proof-audit/Audit.lean
env LEAN_PATH=HELPER VESPER_ARTIFACT_ROOT=ARTIFACTS VESPER_AUDIT_MODULE=MODULE VESPER_AUDIT_REPORT=1 LEAN -j1 tools/proof-audit/ModelAudit.lean
```

| Clock fix replay artifact | SHA-256 |
| --- | --- |
| CLI before composition | `be2021a70984c8ad1a34356499f6b60ef155acaa88b67046d6e54db6fa7a76d7` |
| Bazel CLI | `9eda48534ae66025d651e26ce9bcd8c0fbce08bfce55512a433dff8aa9a5a20d` |
| Recomposition after the fixed point | `9383f40dadf28018bddfa286cf0802edd149edf57e5d5bce3fdd343a0c2b526e` |
| Native auditor used for this replay | `d42b48156ff6006fd39b1ef02627a430a0b6e50eb445a92f5ec9f4e6a277fb67` |
| Owner review PDF, 305 pages | `4767a0cea7d2761555143fcf4eb869680b626b95f8677fb57dde1b10a0ea7991` |

```text
aspect manuscript test
aspect ci check-lean-models
aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER
typst compile --ignore-system-fonts --root . docs/manuscript/main.typ /tmp/draft.pdf
qpdf --check /tmp/draft.pdf
aspect manuscript check-draft -- WASMTIME CLI.wasm LEAN TYPST /tmp/draft.pdf
bazel build //:vesper_shipped_compiler
aspect manuscript verify -- --pdf /tmp/draft.pdf --typst TYPST --lean LEAN --vesper bazel-bin/shipped/vesper
```

### Native handler execution on Linux x86-64

The composed CLI built the exported arena package in
`checked_byte_allocator_links_as_a_native_export`. The C driver got 812,
encoding the address 8 and next state 12 separately. The simpler sum
control returned 20. The unoptimized labelled source still declines at
`Handle: shape`. The planner accepts a label only when the handled body
has no operation to dispatch. This does not establish equivalence of
unoptimized and optimized native code. The optimizer test instead
compares both checked IR executions and the selected operands.

The native benchmark originally rejected a synchronous clock import as
E0301. After that check was fixed, its nested handler still had no native
body plan. The native walk now shares the lexical handler stack with
inlined helpers. The planner passes product state through resumption
entries and handles plain borrowed operation arguments. The benchmark
and the product-state probe each emitted Linux objects with optimization
on and off. WASI cannot spawn `cc`. Each of the four resulting objects
linked with host `cc` and returned zero. These runs do not measure leaks,
prove all cleanup paths or cover unbounded resumptions.

Use the composed CLI for the native export test as follows. The test
links the object with the host compiler and checks the result directly.

```text
env WASMTIME_BIN=WASMTIME VESPER_CLI_WASM=CLI.wasm VESPER_PORT_BUILDER=PORT.wasm VESPER_PORT_WASMTIME=WASMTIME VESPER_STAGE2_SERIAL=1 cargo +1.100.0 test --locked -p vesper-cli-tests --test converted_capability_effects -- checked_byte_allocator_links_as_a_native_export --exact
```

### Runtime and export checks

With the freshly built port builder, 491 tests passed across the Linux
fiber, core, syntax, semver and Forge suites. Both ignored timing tests
passed separately. The main suites cover reentrant scheduler cleanup and
rejected Forge delegation after parent resolution failed.
The locked commands below use the same port builder
as the CLI tests.

```text
env VESPER_PORT_BUILDER=PORT.wasm VESPER_PORT_WASMTIME=WASMTIME VESPER_STAGE2_SERIAL=1 cargo +1.100.0 test --locked -p vesper-fiber-abi -p vesper-fiber-codegen -p vesper-core -p vesper-syntax -p vesper-forge-runner -p vesper-semver --all-targets
env VESPER_PORT_BUILDER=PORT.wasm VESPER_PORT_WASMTIME=WASMTIME VESPER_STAGE2_SERIAL=1 cargo +1.100.0 test --locked -p vesper-fiber-abi -p vesper-fiber-codegen -p vesper-core -p vesper-syntax -p vesper-forge-runner -p vesper-semver --all-targets -- --ignored
```

The earlier Linux fiber, core and syntax suites also passed. A direct handler in a
parking slot was accepted before the entry check and rejected afterwards.
The 51 Forge tests passed, including cache and symlink controls. The
ignored Forge benchmark passed separately. These runs used a local
bootstrap compiler with SHA-256
`831b10cfdf06557b7cd103e53fc0ebe2911b349946f980ccbbe8cb72a523987c`.
Use its path for COMPILER.

```text
env VESPER_PORT_COMPILER=COMPILER cargo +1.100.0 test --locked -p vesper-fiber-abi -p vesper-fiber-codegen -p vesper-core -p vesper-syntax
env VESPER_PORT_COMPILER=COMPILER cargo +1.100.0 test --locked -p vesper-forge-runner --all-targets
env VESPER_PORT_COMPILER=COMPILER cargo +1.100.0 test --locked -p vesper-forge-runner --lib -- --ignored
aspect ci tests release-validation
git archive -o /tmp/base.tar 13e451513 crates/vesper-forge-runner/vesper
mkdir -p /tmp/old-export
tar -xf /tmp/base.tar -C /tmp/old-export
COMPILER build --lib --target TARGET --lib-name forge_runner /tmp/old-export/crates/vesper-forge-runner/vesper -o /tmp/base.o --interface /tmp/base.json
COMPILER build --lib --target TARGET --lib-name forge_runner crates/vesper-forge-runner/vesper -o /tmp/current.o --interface /tmp/current.json
aspect ci compare-export-builds -- COMPILER TARGET forge_runner /tmp/old-export/crates/vesper-forge-runner/vesper crates/vesper-forge-runner/vesper /tmp/base.o /tmp/current.o
```

For TARGET use `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`,
`aarch64-apple-darwin`, `x86_64-apple-darwin` or `x86_64-pc-windows-msvc`.
The object and interface checks passed on all five, with 15 external
symbols each. This earlier compiler declined RV64. Negative controls rejected
field reordering, missing functions and a substituted object. The table
proof does not authenticate model identities or prove the target calling
convention. Cross-compilation leaves execution on those hosts unverified.

### Self-hosted export checks

Both the rebuilt native CLI and the composed Wasm CLI passed the six
Forge comparisons against `96e6905dc` and the Span control. These include
`riscv64gc-unknown-linux-gnu`, in addition to the five
targets above. The Forge library has 15 externals and no nominal types.
The x86-64 Linux Span control has 12 externals and seven nominal types.
The layout proof checks every field against the declared bounds and
prefix widths. Negative tests cover mismatched object architecture,
endianness, relocatability, recursive values, duplicate names, field
offsets and call and failure widths. The checker still trusts the supplied
model identities and the compiler's correspondence to actual accesses.

Substitute an absolute scratch directory for D and the absolute path of
`crates/vesper-forge-runner/vesper` for CURRENT. Use the corresponding
directory under D/main for BASE. For Span use the current
`crates/vesper-span/vesper` for both, with library name `span`.
Repeat the two builds with VESPER in place of the Wasmtime invocation
through CLI.wasm and prefix their output names with `native-`.

```text
mkdir -p D/main
git archive -o D/main.tar 96e6905dc crates/vesper-forge-runner/vesper
tar -xf D/main.tar -C D/main
WASMTIME --dir=BASE --dir=D CLI.wasm build --lib --target TARGET --lib-name forge_runner BASE -o D/base.o --interface D/base.json
WASMTIME --dir=CURRENT --dir=D CLI.wasm build --lib --target TARGET --lib-name forge_runner CURRENT -o D/current.o --interface D/current.json
env VESPER_LEAN=LEAN TMPDIR=D aspect ci compare-export-builds -- WASMTIME CLI.wasm TARGET forge_runner BASE CURRENT D/base.o D/current.o
env VESPER_LEAN=LEAN TMPDIR=D aspect ci compare-export-builds -- VESPER TARGET forge_runner BASE CURRENT D/native-base.o D/native-current.o
```

### Repository checks

The changed crates passed Rust formatting and Clippy with
warnings denied, using check-only ports for Clippy. The website build
and all 18 website tests passed. The workflow test exposed an obsolete
assumption that the tools still linked Crucible after #7800. After
checking the current dependency on Migrate separately, the suite passed.
Bazel synchronization, automation policy, release validation and
manuscript fixtures passed. Use the paths of the changed Rust files
for RUST and changed Vesper files for SOURCES. Lint takes one file per
invocation. The 36 touched Vesper files passed formatting. All lint
invocations exited zero, but 31 reported partial coverage and 1,175
diagnostics remained on inherited lines. No diagnostic pointed at an
added line after updating the three moved wrapping operations. No
exclusions were added. All 36 native reports also matched the Stage 2
Wasm reports after accounting for the different manifest root in
`policy.provenance.path`. This is not a clean whole-tree lint result.

```text
rustfmt +1.100.0 --edition 2024 --check RUST
env VESPER_PORT_CHECK_ONLY=1 cargo +1.100.0 clippy --locked -p vesper-fiber-abi -p vesper-fiber-codegen -p vesper-forge-runner -p vesper-core -p vesper-cli-tests -p vesper-stage2-gate -p vesper-syntax -p vesper-semver --all-targets -- -D warnings
vesper fmt --check SOURCES
vesper lint SOURCE --json
bazel query @vesper_cargo//:packages.bzl
aspect ci check-automation-policy -- --base origin/main
aspect ci tests release-validation
aspect ci tests workflows
env TYPST_BIN=TYPST VESPER_TOUR_WASM=TOUR.wasm aspect website build
aspect website check
```

## Earlier Chapter 1 review draft (baa3cc061)

The owner review draft compiles to 302 pages with Typst 0.15.1 and bundled
fonts. QPDF found no syntax or stream encoding errors. The manuscript
fixture tests passed. The draft has 375 bookmarks, 776 links and eight
embedded fonts. Extraction preserved 206 code blocks. The Appendix A.1
matrix resolved 130 distinct theorem references. The published PDF and publication receipts still
describe the preceding edition. Full publication verification is pending.

Lean 4.35.0 checked the changed modules. The repository's independent
kernel helper replayed the following forty-eight results with only standard
axioms in their reported dependencies.

- `WalSafety.SingleSlot` covers `append_contract` and `crc_correspondence`.
- `WalSafety.SingleSlot` also covers `emitted_append`, `emitted_handler`
  and `emitted_examples` against the newly extracted `WalExtracted` module.
- `HandlerGrades` covers `fuse_arena` and `unguarded_fusion_changes_result`.
- `AnvilIntegrationSafety` covers `permits_iff`, `transitive_confinement`
  and `empty_grant_blocks_emission`.
- `HandlerEvidence` covers `depth_in_bounds`, `lexical_load`, `untouched`,
  `spill_round_trip` and `unwound_rejected`.
- `MetatheoryUnified` covers `join_le_iff`, `aggregate_le_iff`,
  `inherited_restrictions` and `ordered_dependency_rejected`.
- `StrongUpdate.Graph` covers `update_iff`, `allocate`, `redirect_valid`
  and `incoming_required`.
- `ScopedMemory` covers `separate_bytes`, `diamond`, `covered`, `commute`
  `serializable`, `path_order`, `joined_order` and `split_access`.
- `ReleaseContract` covers `least_closed`, `ceiling_exact`, `upgrade_chain`,
  `client_transport` and `distinct_brand_rejected`.
- `GroundCalls` covers `congruence`, `extend` and `reduction_exact`.
- `FiberLease` covers `stable_lease`, `publication_safe`,
  `cancellation_preserves_publication`, `reading_requires_completion`,
  `no_resume_after_exit`, `stale_completion`, `repeated_completion`,
  `barrier_exact` and `barrier_ready`.

All seven selected `wasm_seed_package_io` tests passed with the pinned seed.
The syntax library and grammar suites passed 61 tests. Twelve bracket
predictions matched the Rust parser and the self-hosted AST probe.

Two transitive slice comparisons ran and returned 42. Reversed, cyclic,
shadowed and out-of-branch controls all returned E0301.

Stage 2 rebuilt itself byte-for-byte. For scoped siblings, the ordinary,
explicit final return and conditional return cases produced E0301 on a
conflict and returned 42 on disjoint fields.

Stage 2 Wasm probes for the ownership gate rejected eleven losses with
E0302 and ran five valid programs returning 42. The loss cases include
a two-level wrapper, wildcard patterns and writes to live owners. The
WAL entry returned zero. These are executions of test programs. The
general source-to-machine proof remains open.

Thirteen supplied export comparisons covered target signatures, field order,
model identity, size, alignment, offsets and grade changes. The Loom solver
detected a leaf's Net requirement at both ancestors and at the root edge.

Seven modal graph cases checked direct and aliased fields, alias chains,
application of generic aliases and parameter shadowing.

A Stage 2 probe called `prove_module` on seven scalar programs. Three
equal-input cases verified. All four negative controls returned
`FailedProof`, including calls on an unconstrained branch and a change
to the second argument. The `vesper-core` suite passed, including checks
for inconsistent mutable assumptions and exhausted join budgets.

The Linux x86-64 `vesper-fiber-abi` test suite passed, including the
two mismatched event tests and recovery with an outstanding escrow ticket.
The other native targets have not been run for this change.

To check a proposed WAL core Wasm artifact, run the following task with
paths to the trusted tools and the candidate. Supply ordinary Wasm files
for the Stage 2 compiler and CLI.

```text
aspect manuscript wal-evidence -- WASMTIME STAGE2.wasm CLI.wasm LEAN CANDIDATE.wasm
```

The task builds the isolated package, compares the candidate digest,
runs the fresh module and extracts Lean from the same sources. It replays
the two model results and three correspondence results, checks their
axioms and requires the expected generated definitions in the theorem
dependencies. Its JSON records the SHA-256 digests and theorem inventory.
The candidate passed and substitution of a different runnable module
failed at the digest comparison. The compiler and extractor are trusted inputs. Matching bytes and passing
the examples do not prove the compiler correct.

All names are under `Vesper`. The [review record](REVIEW-STATUS.md)
distinguishes these model checks from executable correspondence.

## Section 19.7 and Appendix B.7 publication

The rebuilt PDF has 302 pages, 375 bookmarks, 775 links and eight embedded
font subsets. QPDF found no syntax or stream encoding errors. Typst
reported 206 code blocks, including 43 Lean listings. The new Section 19.7
listing cites the fresh-spelling theorem in `SugarFoldAndClippySafety`.
The Tempest history listings now cite `TempestHistory`.

Both `aspect manuscript test` and `aspect manuscript verify` passed on
this edition. The verifier confirmed preservation of all 206 code blocks,
audited 41 cited Lean modules and 85 matrix theorems, and reported no
layout errors.

## Earlier Appendix A correspondence and publication

Both `aspect manuscript test` and `aspect manuscript verify` passed on
the expanded matrix. The 294-page PDF has eight parts, 44 chapters,
Appendices A and B, 367 bookmarks, 752 links and eight embedded font
subsets. All 202 code blocks survived PDF extraction. The layout check
reported no errors.

The 42 rendered Lean blocks in that edition matched the source fences. Forty cite 39
distinct modules, and two explain the proposed prelude and extraction
output in Chapter 9. There are no illustrative module citations. Appendix
A.1 adds `MetatheoryUnified` and `MetatheoryOpen` to the audit. Lean
4.35.0 compiled 55 modules including dependencies. Kernel replay covered
the 41 cited modules and all 85 distinct matrix theorems. Interpretation
of the proofs and their assumptions remains subject to owner review.

Lean 4.35.0 reported only standard axioms for all 36 results in
`MetatheoryOpen`. The recursive example allocates and releases two handles
per ten ticks. Reversing two marked releases fails the check, and a
positive input instead reaches an unhandled request. The return examples
distinguish a live handle transferred to the caller from a retained
affine continuation after a pre-existing guard has been released.

The Stage 2 and Rust compilers emitted identical PlaceIR JSON and Lean
text for all 33 functions in the word arithmetic fixture. Lean reported
only standard axioms for the four focused results on both outputs. The
general block result compares compositions of checked primitives. The
expression `(a + b) * (c - d)` also has a direct comparison to the emitted
byte function, including early overflow. At zero entry fuel, PlaceIR
returns no result even when adding zero to one would succeed.

Lean reported only standard axioms for 14 `CodegenImageExit` theorems.
The RV64 entry proofs use incoming register and memory facts and a checked
frame certificate to cover the prologue through return or transfer to an
uncaught failure stub. The general proofs still assume the source trace,
image bounds and floating-point sign behavior. A direct return example
discharges the image and entry checks for a concrete relocated body.
On AArch64 and x86-64 the results cover the stack projection and explicit
trap transfers.
The six `CodegenFailureEdges` results also report only standard axioms.
They locate the failing operation and branch in a checked image and
compose the resulting transfers with projected calls. Branch conditions
use abstract operation inputs.
In the compiled 89-row example, a probe of row 78 reached the handler
for 256 and fell through for 255 on both AArch64 and x86-64. A separate
synthetic probe tested 11 arithmetic conditions in both branch directions,
with both outcomes, on AArch64, System V x86-64 and Windows x86-64.

The early-return proof also checks finite branching callers built from a
three-block PlaceIR driver and the extracted `choose` callee. It covers both
mutable outputs, a later overflow and a per-call fuel budget of at least
five. The driver is synthetic. The proof does not establish correspondence
for arbitrary printed callers or writeback from a failing callee.

In the binary RUP replay model, assuming the initial clause count fits in
the word range, successful prefixes preserve strictly increasing identifiers
and slot alignment. The new lookup and deletion results use this invariant.
They cover the Lean model of the search and its updates. Native arena
representation and compiler execution remain separate obligations.

The separate guard checker accepted the original datatype projection, clause
addition, refutation and literal occurrence sources. Each used a model
and a goal, totaling eight records already counted in production coverage.
Focused tests rejected 16 source mutations, four substituted source files
and one swapped receipt. The `aspect ci verify-guard-receipts` check
also rejected all four attempts to use a valid guard for the wrong rule.
The 14 reported `GuardSource` theorems use only standard
axioms. These checks do not establish general equivalence between the
production parser and the guard grammar.

## Earlier publication check and focused proofs

Before the open effect row extension, publication verification covered
294 pages, 367 bookmarks, 744 links, 202 code blocks, eight embedded
font subsets, 40 distinct modules and 66 matrix theorems.

The expanded matrix names the source module for each theorem. It separates the modular laws from the unified execution model. The handler example checks lexical generation and runtime capture for matching contexts. The frame results check individual reads, exchanges and transferred values under the stated ownership bounds. The expanded matrix and the revised proof boundaries in Chapters 9 and 10 require owner review.

Before the dispatch extension, a focused `MetatheoryUnified` audit replayed 6,268 constants and checked the axiom dependencies of 27 theorems. These include the equivalence between a local guard certificate and order safety on typed states with no exposed user effects. The only reported axioms were `propext`, `Classical.choice` and `Quot.sound`.

Lean reported only standard axioms for the 16 dispatch results. The worked exchange has nine runtime steps and projects to three place steps. Two distinct ordered handles must already be allocated below the fresh counter. The lexical handler returns a natural value on the ordinary path and handles either a failure code or cancellation on the affine path. The model releases the displaced handle first and the incoming handle second. Negative examples reject a linear capture and the reversed guard order.

The closed variant checks all prefixes from an empty store for any assignment of guard modes. Allocation adds four runtime steps. A terminal observation exists exactly at budgets of at least 13 ticks. The universal delayed observation at an unshifted clock cannot hold for a nonempty trace. With a minimum budget, it is equivalent to a run that fits within that budget.

The Stage 2 word arithmetic fixture compares all nine combinations of overflow behavior and arithmetic operation at each of eight integer types. The focused audit replayed 2,882 constants and checked 15 theorems, including the control-flow and measured-call results, under the same axiom policy. Replacing saturating byte addition with subtraction or checked signed 64-bit multiplication with addition broke the corresponding proof.

Lean checked the quoted JSON inputs against independently generated PlaceIR terms for the early-return, recursion, word-arithmetic and signed-product fixtures. All four rejected substitution of the empty program. The early-return theorem covers both outcomes. The recursive list-length result compares the decoded tree at fuel `2k + 1` with the emitted Lean companion at fuel `k` for all finite lists.

The additional edge checker accepts a byte literal of 255 and rejects 256 and a call to an absent function. For each accepted tree, `checked_invocation_iff` relates the resulting invocation to the formal translation. This still assumes a parsed tree and covers the admitted subset.

With `VESPER_BIN` set, `aspect ci lean` includes fresh extraction fixtures. For recursive fixtures the audit uses the total `$fuel` proof projection. It retains the companion bodies, checks their names and reports omitted executable definitions and control-flow wrappers. The separate Logos sweep processes the original fixture modules and reports which declarations the exporter skips. Replay of a companion alone establishes no equivalence to an omitted implementation.

For the AArch64 and x86-64 stack projection, Lean checked entry into a non-returning callee and preservation of saved words through finite balanced calls. A nested example takes a caught overflow edge. A regression rejects a Windows frame-size mismatch of one word. The targeted audit of `CodegenCallEncoding` replayed 8,391 constants with no forbidden axioms. The scoped sealed Logos run checked all 73,762 exported declarations. The exporter skipped 601 unsafe or partial declarations in the import closure and none in the target module.

The separate `CodegenFrameImage` proof establishes uniqueness of accepted AArch64 and x86-64 body bytes for fixed inputs. In an executable comparison, the Rust compiler generated three Linux ELF files for a single 89-row program with nested calls and a caught overflow. The Lean probe accepted 556 AArch64, 589 x86-64 and 692 RV64 function-body bytes. For each target it flipped one bit in each of the 66 nonempty rows in turn. All 198 checks rejected the changed rows. The comparison excludes startup code and does not establish a general compiler translation theorem.

The subsequent `CodegenImageBranches` proofs extend uniqueness to RV64 and check individual physical branch destinations on AArch64 and x86-64. For each of the latter two images, the probe checked both outcomes of three branches with omitted reloads and the destinations of four jumps. A separate backward-branch probe used a retained load and an opposite register value on AArch64, System V x86-64 and Windows x86-64.

The independent receipt test reported the axioms of 33 theorems and compared 935 binary inputs. Both implementations accepted 51 and rejected 884, with zero differences. All five helper mutations were rejected. A fresh component build matched the checked-in checker byte for byte. The opposite-verdict theorem concerns the same parsed query in each manifest. It leaves the translation from production source to those queries as a separate obligation.

The binary reverse unit propagation model checked eight byte examples, including sparse identifiers, deleted clauses and a noncanonical integer. Lean reported only standard axioms for `NativeRUP.check_trace`, `check_sound`, `lookup_live`, `erase_spec` and `append_rup_exact`. These checks concern the modeled loop using selected extracted helpers.

The Boolean contract wrapper matches independently supplied formulas to decoded goals. The insertion tests check two matches and eight rejections against fixed production goal tables. They exercise the formula matcher separately from receipt replay. The general insertion result assumes wrapper acceptance for the caller's comparison and movement choices, a lawful comparator and an upper index that fits in 64 bits.

## Earlier proof and publication checks

An earlier full sealed Logos sweep checked 4,670,782 declarations across 262 modules and 40 batches with zero declines. The later extraction and receipt refinements have focused replays.

Lean checked the finite-classifier pruning rule and the exact ten-tag classifier extracted from Stage 2. The strict artifact audits replayed 328 constants for the arithmetic model and 255 for the cursor model under the standard axiom policy. The scoped sealed Logos replay completed 116,594 checks with zero declines. The receipt suite compared 935 binary inputs with zero discrepancies.

The sequential PlaceIR call rule and its emitted state action preserve every local whose root is outside the ordered `inout` writeback list. A worked call updates two locals and preserves an arbitrary third value. The artifact audit replayed 2,444 constants under the standard axiom policy. A scoped Logos replay of the revised extractor and total countdown projection completed 207,026 checks with zero declines.

For the recursive `inout` countdown, the sweep generates both the PlaceIR and Lean from the same Stage 2 fixture. Lean checks the compiled word comparison, branch, assignment, and recursive writeback. The exact PlaceIR fuel threshold is `2n + 3` for an initial counter `n`. At fuel `2k + 1`, PlaceIR agrees with the emitted Lean companion at fuel `k`, including both the returned value and final counter. Changing the decrement from one to two gives a concrete discrepancy for an initial counter of one. The scoped Logos replay completed 207,050 checks with zero declines. The artifact audit replayed 2,634 constants under the standard axiom policy using the Rust proof projection, whose countdown companion matches Stage 2's emitted declaration apart from the `noncomputable` modifier. The Appendix A revision is flagged for owner review.

For the early-return fixture, Lean checked that the compiler-emitted result agrees with the admitted PlaceIR interpreter on both return paths. The proof covers both mutable parameters for all input words, including the parameter left untouched by each branch. The intake rejects an exit attributed to another function. The audit replayed 2,507 constants under the standard axiom policy, and the scoped Logos replay reported 206,890 checks with zero declines. The updated 293-page PDF passed publication verification with 39 audited Lean modules and no layout errors. The Appendix A wording is flagged for owner review.

The contextual handler-entry revision passed publication verification with 293 pages, 367 bookmarks, 735 links, 202 preserved code blocks, eight embedded font subsets, 39 audited Lean modules, and no layout errors. Lean checked the pending installation rule, its freshness and store-preservation properties, the rejection of an unallocated enclosing label, and a worked affine-handler run. Terminal runs with the stated typing premises also release linear owners already live at entry. The model checks an initially held guard that the run releases without acquiring it again. The artifact audit replayed 6,154 constants under the standard axiom policy, and the scoped Logos replay reported 122,165 checks with zero declines. The Appendix A revision is flagged for manuscript owner review.

After synchronizing thirty-two Lean listings and adding the sugar model listing, the Aspect publication check passed with 292 pages, 367 bookmarks, 731 links, 202 preserved code blocks, eight embedded font subsets, and no layout errors. It matched the displayed declaration headers and replayed 39 cited Lean modules using the standard axiom policy. Two explanatory Lean blocks accompany the cited listings.

The subsequent Appendix A update passed publication verification with 292 pages, 367 bookmarks, 734 links, 202 preserved code blocks, eight embedded font subsets, and 39 audited Lean modules.

For the Appendix A handler-entry model, Lean checked that a typed fresh-label installation lifts a terminal erased execution to a clocked, typed run. The theorem accounts for the runtime ticks and proves that the run releases its linear resources and balances its ordered guard events. It uses the template's typing and order-safety premises. The artifact audit replayed 6,102 constants under the standard axiom policy. Logos accepted all 122,113 exported declarations with zero declines. The exporter skipped two compiler-generated unsafe recursion helpers in this module.

The guarded-frame revision retained those publication counts. The full Logos sweep checked 3,675,249 declarations over 249 modules with zero declines. A separate replay checked 71,600 exported declarations in the updated guarded-flow, scoped-frame, and call-encoding closure, including the rule that excludes a discriminant outside the known tag range.

For RV64 zero branches, Lean checked the decoded BNE and JAL against the certified source successor after the condition load. Both paths preserve memory, floating-point state, and observable integer registers. The artifact audit replayed 6,988 constants under the standard axiom policy, and Logos accepted all 72,359 exported declarations with zero declines.

For RV64 far calls, Lean checked that the decoded AUIPC and JALR reach the certified callee's row address and save the continuation row's address in the link register. The proof assumes an aligned code base and representable target and link addresses. The artifact audit replayed 6,996 constants under the standard axiom policy, and Logos accepted all 72,367 exported declarations with zero declines.

For RV64 framed returns, Lean executed the five decoded epilogue instructions in the ISA model. Given the saved frame pointer and continuation address in the frame header, the epilogue restores the stack and frame pointers and reaches the certified continuation while preserving memory and floating-point state. The artifact audit replayed 7,013 constants under the standard axiom policy, and Logos accepted all 72,384 exported declarations with zero declines.

For an RV64 frame with fewer than 2,048 local bytes, Lean executed the decoded entry sequence and checked that it allocates the frame, saves both caller header words at the offsets used by the epilogue, and reaches the certified next row. The proof assumes an aligned stack pointer with space for the frame. The entry and return audit replayed 7,031 constants under the standard axiom policy, and Logos accepted all 72,402 exported declarations with zero declines.

For larger RV64 frames, Lean checked that the emitted words decode to the frame-entry sequence, including the six-chunk allocation constant and the register subtraction. The row-local ISA execution saves the same header words, preserves memory outside them, and reaches the offset of the certified successor. The artifact audit replayed 7,047 constants under the standard axiom policy, and Logos accepted all 72,418 exported declarations with zero declines.

Lean composed the decoded RV64 far call with both frame-entry paths. The prologue saves the exact continuation address generated by the call and preserves the source certificate through the callee's entry step. The artifact audit replayed 7,048 constants under the standard axiom policy, and Logos accepted all 72,419 exported declarations with zero declines.

Lean checked that valid frame and heap locations are disjoint from both RV64 header words. A body trace preserves the header when its instructions leave the frame and stack pointer registers alone and each store resolves to a valid location. The body-to-return theorem carries the saved words into the decoded epilogue and reaches the certified continuation. The artifact audit replayed 7,065 constants under the standard axiom policy, and Logos accepted all 72,436 exported declarations with zero declines.

The emitted RV64 frame-store and heap-store simulations now show that the exact instruction sequences preserve both saved header words and both frame registers. The proofs cover short and wide displacements and use the existing valid-location and heap-bound premises. The artifact audit replayed 3,151 constants, and Logos accepted all 68,522 exported declarations in the RV64 semantics closure with zero declines.

Lean composed frame-header preservation across successful emitted RV64 data sequences and through the selected instructions of a certified slot-IR data row. The certificate supplies operand typing and the local edge check. The ISA proof assumes the modeled frame layout and heap bounds and reaches the assigned fallthrough address. The artifact audit replayed 7,111 constants, and Logos accepted all 72,482 exported declarations with zero declines.

Lean composed those data-row proofs over consecutive successful source rows. The concatenated RV64 code preserves the frame header and reaches the physical offset of the next row. The proof preserves ownership and certificate facts at that row and uses the modeled frame-fit and heap-index premises at each step. The artifact audit replayed 7,130 constants, and Logos accepted all 72,501 exported declarations with zero declines.

When the certified data prefix ends at a return, Lean used the prefix's final state and certificate as inputs to the decoded epilogue. The epilogue starts at the return row's text offset, restores the caller's frame, and reaches the certified continuation. The artifact audit replayed 7,133 constants, and Logos accepted all 72,504 exported declarations with zero declines.

The strengthened prefix-to-return theorem gives a single RV64 fetch-and-execute trace across both the prefix and epilogue. It places the span after text of the certified starting length and fetches the epilogue at the certified return offset. The artifact audit replayed 7,141 constants, and Logos accepted all 72,512 exported declarations with zero declines.

The full RV64 text-layout theorem derives the preceding text and the data-and-return span from the row table. It resolves row labels to their text offsets and uses supplied addresses for external labels, including trap stubs. Lean checked that execution in the complete modeled text reaches the certified continuation. The artifact audit replayed 7,152 constants, and Logos accepted all 72,523 exported declarations with zero declines.

For an RV64 unconditional jump within its displacement bounds, Lean checked the JAL encoding and its fetch from the complete modeled text. It proved that the instruction reaches the certified target row, maintains the target certificate, and preserves integer and floating-point register observations and memory. The artifact audit replayed 7,160 constants, and Logos accepted all 72,531 exported declarations with zero declines.

For a certified RV64 zero branch, Lean composed the emitted frame load with the BNE and JAL in the complete modeled text. Both outcomes reach the certified successor, carry its certificate facts, and preserve the saved frame header. The proof uses a valid frame slot and an in-range jump displacement. The artifact audit replayed 7,168 constants, and Logos accepted all 72,539 exported declarations with zero declines.

Lean composed successful data rows, labels, jumps, and zero branches into finite same-frame traces in the complete modeled RV64 text, including repeated visits through back edges. These traces preserve the frame header and carry the certificate to their endpoint under the per-step layout and memory bounds. The artifact audit replayed 7,192 constants, and Logos accepted all 72,563 exported declarations with zero declines.

When such a same-frame trace ends at a certified return, Lean uses its preserved header and endpoint certificate to fetch and execute the epilogue in the same text. The resulting trace restores the caller's stack pointer, frame pointer and link register and reaches the certified continuation. The artifact audit replayed 7,195 constants, and Logos accepted all 72,566 exported declarations with zero declines.

For a certified RV64 far call, Lean checked the fetch and execution of both call instructions in the complete text layout. The decoded instructions reach the callee and set the link register to the source continuation's text address under the address-bounds and alignment premises. The proof also establishes the guarded source-stack invariant for the pushed caller frame. The artifact audit replayed 7,201 constants, and Logos accepted all 72,572 exported declarations with zero declines.

Lean composed the full-text RV64 far call with each frame-allocation path. The resulting instruction trace saves the source continuation's exact text address in the callee's header and reaches the first certified row after entry, with the guarded caller frame still on the source stack. The artifact audit replayed 7,206 constants, and Logos accepted all 72,577 exported declarations with zero declines.

Lean joined the RV64 far call, either frame entry, the finite same-frame callee body and the return in one full-text trace. The proof derives the callee entry relation from initial agreement on local, outgoing, incoming and heap words. It shows that the epilogue restores the caller's pointers and reaches its certified continuation. The artifact audit replayed 7,214 constants, and Logos accepted all 72,585 exported declarations with zero declines.

Lean strengthened the full-text RV64 return theorem to relate final machine memory to the resumed caller at every valid modeled location. The proof carries shared outgoing and heap words through the callee and uses its write bounds to preserve the caller's private words. The Lean 4.35.0 model check passed. The artifact audit replayed 7,243 constants, and Logos accepted all 72,614 exported declarations with zero declines.
The full-text RV64 return theorem now reestablishes the caller frame relation at the certified continuation and preserves its saved header. It also preserves each address at or above the caller stack pointer outside the caller's valid modeled locations. The Lean 4.35.0 model check passed. The artifact audit replayed 7,259 constants, and Logos accepted all 72,630 exported declarations with zero declines.
The RV64 body trace simulation now covers arbitrarily nested successful calls in finite traces. A call uses the machine's private scratch words to select a callee derivation with the agreed caller result. The Lean 4.35.0 model check passed. The artifact audit replayed 7,283 constants, and Logos accepted all 72,654 exported declarations with zero declines.
A certified terminal data-row failure after a successful RV64 body trace transfers to the corresponding trap address in the full modeled text. The Lean 4.35.0 model check passed. The artifact audit replayed 7,286 constants, and Logos accepted all 72,657 exported declarations with zero declines.
The scoped RV64 text now resolves explicit caught overflow and division-by-zero traps to their lexical handlers. The decoded jump preserves the frame and resumes with the guarded handler certificate. The Lean 4.35.0 model check passed. The artifact audit replayed 7,622 constants, and Logos accepted all 72,993 exported declarations with zero declines.
Caught RV64 data-row failures now reach the lexical handler under the backward trap-address premise. The failing trace preserves all memory and both frame registers. The clean Lean 4.35.0 model check passed after compiling the scoped model before its importer. The artifact audit replayed 7,649 constants, and Logos accepted all 73,020 exported declarations with zero declines.
The RV64 arithmetic and row simulations now admit trap addresses on either side of the failing row. A forward overflow probe reached its handler at byte 72 from a jump at byte 44 and left the result slot unchanged. The Lean 4.35.0 model check passed. The artifact audit replayed 7,644 constants, and Logos accepted all 73,015 exported declarations with zero declines.
The scoped same-frame simulation composes successful data rows, labels, bounded jumps, and caught data-row failures in one RV64 text. The source trace preserves the pending continuations, and the machine trace reestablishes the active frame and certificate at the endpoint. The clean Lean 4.35.0 model check passed. The artifact audit replayed 7,680 constants, and Logos accepted all 73,051 exported declarations with zero declines.
The scoped RV64 trace now checks both zero-branch outcomes and can continue through the decoded return after a caught failure. The clean Lean 4.35.0 model check passed. The artifact audit replayed 7,686 constants, and Logos accepted all 73,057 exported declarations with zero declines.
The scoped RV64 call and either frame-allocation path now compose with the handler-capable callee trace and decoded return in one text. The composed trace reestablishes the caller frame relation and memory at its certified continuation. The clean Lean 4.35.0 model check passed. The artifact audit replayed 7,694 constants, and Logos accepted all 73,065 exported declarations with zero declines.
The nested scoped RV64 trace theorem composes completed calls and caught failures at any finite depth in one text. It carries the checked active frame and certificate through each return under the frame-layout, address, and scratch-result premises. The clean Lean 4.35.0 model check passed. The artifact audit replayed 7,701 constants, and Logos accepted all 73,072 exported declarations with zero declines.
The executable resolved-text check establishes jump, conditional-branch, and far-call displacement bounds. Checked traces execute by fetching and decoding the modeled encoder’s words. The Lean probe accepted the forward handler and rejected out-of-range jump and call fixups. The Lean 4.35.0 model check passed. The artifact audit replayed 7,725 constants, and Logos accepted all 73,096 exported declarations with zero declines.
Little-endian RV64 byte fetch preserves and reflects decoded word execution. An accepted supplied text image inherits the scoped trace theorem. The byte-fetch probe reached the forward handler and rejected short, unaligned, and non-byte input. The image check rejected a one-byte mutation. The clean Lean 4.35.0 model check passed. The artifact audit replayed 7,760 constants, and Logos accepted all 73,131 exported declarations with zero declines.
The adjacent slot-reload optimization preserves both successful results and aborts in the abstract data machine. A Rust compiler probe extracted the selected rows of a certified constant-return function and found its entry through the encoded trampoline. The 52-byte function body matched Lean’s compacted encoding, and the uncompacted image check rejected it. The clean Lean 4.35.0 model check passed. The artifact audit replayed 1,326 constants, and Logos accepted all 66,697 exported declarations with zero declines.
The row-aware RV64 compaction preserves the abstract result and resolves control transfers using compacted row offsets. The image check accepted all 692 function-body bytes for an 89-row certified Rust fixture with a nested call and a forward overflow handler. The byte trace reached the handler and returned 42, and a one-byte mutation was rejected. The clean Lean 4.35.0 model check passed. The artifact audit replayed 7,804 constants, and Logos accepted all 73,175 exported declarations with zero declines.
The optimized RV64 data-prefix proof carries the previous slot-store agreement across successful rows. Label entry resets the agreement without changing the address, and an accepted optimized image preserves and reflects instruction execution. The 89-row Rust image probe still passed and rejected its one-byte mutation. The clean Lean 4.35.0 model check passed. The artifact audit replayed 7,874 constants, and Logos accepted all 73,245 exported declarations with zero declines.
Compacted failing data rows preserve memory and frame registers and resume after the lexical handler label. Mixed traces of successful prefixes and caught data-row failures execute from an accepted optimized image. The 89-row Rust image probe still passed and rejected its one-byte mutation. The clean Lean 4.35.0 model check passed. The artifact audit replayed 7,895 constants, and Logos accepted all 73,266 exported declarations with zero declines.
Compacted labels, jumps, and both zero-branch outcomes now compose with successful data rows and caught failures from an accepted image. Byte probes exercised both outcomes with the condition load present and removed. The 89-row Rust image probe still passed and rejected a one-byte change. The clean Lean 4.35.0 model check passed. The artifact audit replayed 7,916 constants, and Logos accepted all 73,287 exported declarations with zero declines.
The optimized far-call proof reaches the callee label and saves the compacted continuation through either frame-allocation path. An optimized callee trace can recover from caught failures and execute the decoded return to that saved address. The 89-row Rust image probe still passed and rejected a one-byte mutation. The clean Lean 4.35.0 model check passed. The artifact audit replayed 7,932 constants, and Logos accepted all 73,303 exported declarations with zero declines.
The joined optimized RV64 call, callee label, frame entry, handler-capable body, and return proof preserves caller-private words and reflects updates to shared arguments and heap. The caller regains its certificate and reload agreement at the compacted continuation. The 89-row Rust image probe passed and rejected its one-byte mutation. The clean Lean 4.35.0 model check passed. The artifact audit replayed 7,941 constants, and Logos accepted all 73,312 exported declarations with zero declines.
The optimized byte-image theorem composes balanced RV64 calls at any finite depth, including bodies that reach caught failure handlers. It tracks the source stack and preserves the checked continuation, active frame header, and protected memory through each return. The result uses the stated frame, address, and scratch-result premises. The clean Lean 4.35.0 model check passed. The artifact audit replayed 7,981 constants, and Logos accepted all 73,352 exported declarations with zero declines. The 89-row Rust image probe passed and rejected a one-byte mutation.

The sequential-extraction revision passed the same publication checks after a fresh Typst 0.15.1 build. The Lean artifact audit accepted the signed and unsigned arithmetic theorems under the standard axiom policy. Logos replayed all 206,403 exported declarations in the updated extractor closure, including the measured tail-recursion model.

Lean proved that unsigned saturation after a widened multiply gives the exact product clamped to the narrow bound. It also proved the same result for the rule that saturates when the high product word is nonzero. The audit checked both word models, and Logos accepted all 206,695 declarations exported for that extractor revision. A separate audit checked the clamping theorem against the identical Lean that Rust and Stage 2 emitted for the production `saturating_mul_u8` body.

The unsigned division cutoff theorem proves strict and inclusive quotient comparisons against their unbounded scaled cutoffs for all positive word divisors. Lean audited both equivalences, and Logos replayed all 206,778 declarations in the extractor closure with zero declines.

For the sequential PlaceIR block model, Lean checked that a failed emitted action exposes the state after the successful source prefix at the first failing instruction. If all instructions succeed and assembling the return tuple fails, the emitted action exposes the final source state. The artifact audit replayed 2,399 constants for these two equivalences under the standard axiom policy. Logos replayed all 206,782 exported declarations with zero declines.

The signed wrapping subtraction theorem decodes the result as the exact difference when it fits and as the difference plus the word modulus when subtracting a nonnegative word crosses the lower bound. Lean audited the theorem, and Logos accepted all 206,777 declarations exported for its extractor closure with zero declines.

The production `u64` proof checks the Stage 2 extraction of `mul_wide` against the four 32-bit partial products, including the carry into the high word. It proves that the two returned words are the remainder and quotient of the exact product at radix `2^64`, then checks that `saturating_mul_u64` returns the product clamped to the largest `u64`. Reversing the high-word test in the production source invalidated the proof. The signed proof checks `magnitude_i64` for all inputs, including the minimum signed value, and proves that `saturating_mul_i64` clamps the exact product to the signed 64-bit range. Changing the negative overflow branch to return the positive bound invalidated the signed proof. Lean 4.35.0 audited all three theorem roots and replayed 2,821 constants. The Logos sweep compiles these proofs against a fresh extraction of the standard library module. Logos accepted all 207,204 exported declarations with zero declines.

The Lean printers and extractors now represent scalar AND, OR and XOR directly. Lean checked the bit-vector equations for the emitted unsigned mask and signed XOR and evaluated XOR inside the fuelled recursion. Changing the mask's AND to OR invalidated the proof. Logos accepted all 116,098 declarations exported for that Stage 2 fixture.

The shift model checks the count before a checked shift, and uses its nonnegative remainder modulo the word width for a wrapping shift. Lean proved agreement with its signed and unsigned 64-bit operations after count normalization. A Vesper runtime probe returned `-1` for a wrapping right shift of `-128` by `-1` and reached the `ArithOverflow` handler for the checked shift. Logos accepted all 206,744 declarations exported for that revision.

Both extractors now lower wrapping shifts by reducing the count as a mathematical integer before constructing the destination word. The Stage 2 fixture covers mixed-width operands, negative counts, and wrapping shifts inside a fuelled recursive function. Replacing the signed count with zero invalidated the fixture proof. Lean also checked the exact signed right-shift term emitted by Stage 2 against the model for every `Int64` value and `Int8` count. Logos accepted all 206,854 declarations exported for that proof.

Checked shift lowering now checks the original count before converting it to the destination word. The Stage 2 proof covers the signed right-shift and unsigned left-shift guards for all inputs of the tested widths. The fixture checks negative counts, counts at the word width, a wide count that would appear valid after truncation, and preservation of an `inout` write made before the failure. Changing the checked left shift to a wrapping shift invalidated the proof. The Lean artifact audit checked the emitted signed right shift against the shift model, and Logos accepted all 116,100 declarations exported for the updated fixture.

The heap-read revision passed publication verification with 293 pages, 367 bookmarks, 734 links, 202 preserved code blocks, eight embedded font subsets, and 39 audited Lean modules. The selection, transfer, and RV64 row simulation passed the artifact audit. Logos replayed 72,290 exported declarations with no skipped declarations at the five code-generation roots. The direct backend certified the zero-word region, repeated allocation, exhaustion, and syntax-pages fixtures. The x86-64 exhaustion executable returned 104. The repeated-allocation fixture also built for AArch64 and RV64.

After removing unreachable instructions between an unconditional transfer and the next label or scope marker, the direct backend also certified the explicit failure that exits a region.

The default-gate revision certified every code-generation fixture, including nested explicit failure. The certificate mutation that replaces interpreted failure payload reads with raw loads was rejected. The code-generation runtime suite passed 17 tests, and Rust and self-hosted Vesper agreed on the focused certificate cases and all 4,000 randomized programs. The proof auditor accepted the three-ISA branch and jump offset theorems. Logos replayed 72,322 declarations with no declarations withheld or skipped at the five code-generation roots. The final branch-address publication check retained the 293-page layout and audited all 39 cited Lean modules.

The sequential extractor audit replayed each admitted instruction's modeled state action and the function-invocation correspondence under the standard axiom policy. A concrete call with two `inout` parameters checks writeback order, and the early-return example checks that the tuple reads the updated frame. Logos checked all 206,484 declarations in the extractor closure with no withheld declarations.

The clock-indexed Appendix A semantics prove that a run spends exactly one tick per runtime action and no ticks on ghost steps. Logos checked all 122,050 declarations in the updated closure. The emitted countdown fixture also proves that its fuel companion succeeds exactly when the budget exceeds the unsigned counter and agrees with a well-founded countdown at every sufficient budget. The Rust and Stage 2 proof-mode commands replayed the countdown theorems after omitting the recursive executable definitions. Logos checked 116,165 declarations in the emitted fixture closure.

The measured tail-recursion model now characterizes successful fuelled evaluation by a trace whose cost fits the budget. Every such result tuple agrees with the well-founded model, including when the budget falls below the rank-based sufficient bound. The artifact audit replayed both theorems under the standard axiom policy. Logos checked all 206,525 exported declarations in the updated extractor closure. A recursive `inout` countdown checks the actual fuel companion emitted identically by Rust and Stage 2. Its result and final counter agree with the measured countdown when the fuel exceeds the initial counter, and its `Option` result is `none` at every other budget. Lean rejected the same proof after restoring the old counter instead of keeping the recursive writeback. The Rust CLI audited the total proof projection, and Logos checked all 116,183 declarations exported for the updated recursion fixture.

The call-encoding audit checked that all three selected machine return addresses agree with the next row in the call layout. A joint theorem connects those addresses and the decoded call target to the stack and callee state established by the guarded abstract call, under the encoding range premises. The return theorem checks each selected epilogue's terminal instruction and relates the resumed certificate state to the same continuation row. Logos checked all 71,386 declarations exported for the revised call and return closure. The artifact auditor checks the total definitions in Lean's kernel and omits only metadata-matched compiler recursion companions. Explicit partial definitions and unsafe lookalikes are rejected.

The unsampled Rust and Stage 2 certificate differential passed on all 127 corpus programs that lowered, including 118 accepted by the certificate checker. Both implementations returned the same verdict on all 9,762 validation cases, including 9,584 rejections. They also agreed on 4,000 generated programs in the separate randomized differential.

The artifact audit replayed both directions of the canonical Windows command-line round trip. It also checked output initialization in the owned-frame model, including disjointness from a live loan and a witness that initializes one linear owner alongside another. Logos checked all 65,518 exported declarations in the updated script closure and all 122,060 in the updated Appendix A closure. The revised 293-page PDF passed publication verification with 367 bookmarks, 734 links, 202 preserved code blocks, eight embedded font subsets, no layout errors, and 39 audited Lean modules.

The sequential PlaceIR model admits wrapping, saturating, and checked addition, subtraction, and multiplication at signed and unsigned 8-, 16-, 32-, and 64-bit widths after checking operand and destination types. Checked arithmetic requires an unlabelled `Fail[ArithOverflow]` row. The model proves the overflow bounds and preserves the frame at a failing instruction. Rust and Stage 2 emitted identical PlaceIR for the unsigned wrapping and saturation fixture and for the checked arithmetic fixture. Lean checked agreement with both extractors on successful and overflowing inputs in the checked fixture. It also checked the Stage 2 extraction for unsigned wrapping and saturation and for signed saturation at all four widths. The intake rejected a changed operand width, an out-of-range signed literal, and a changed effect label. Focused Logos replays checked 206,724 declarations for unsigned wrapping and saturation, 206,734 for signed wrapping and saturation, and 206,752 for checked arithmetic. Separate audits checked signed and unsigned examples printed by the Rust arithmetic term builder.

The block model returns the state at the first failed instruction. A kernel-audited witness updates a local, encounters checked addition overflow, and retains that update while skipping a later write.

A focused Logos replay checked all 212,699 declarations exported for the call-layout and block-failure developments, with zero declined declarations. The Stage 2 verified backend produced a certifiable executable for each of x86-64, AArch64, and RV64 and rejected the uncertifiable fixture on all three targets without writing an executable. The x86-64 executable returned 42. A sampled certificate run found zero Rust and Stage 2 differences on 37 corpus programs and 9,222 generated or mutated certificates. The corpus input lists were sampled with stride four.

The renewed full Logos sweep checked 3,675,553 declarations in 33 batches across 249 modules, including 21 Stage 2 extraction fixtures. It recorded zero rejections and zero declines. A subsequent kernel audit checked the proof that two disjoint output writes preserve the existing borrow slots, observations of initialized loans, and the exact owner count. Its witness initializes two sibling outputs beside a third initialized field. The same audit checked that instantiating a closed row abstraction after lexical allocation takes one silent step, preserves the value's type, and leaves the resource store unchanged. Logos replayed 122,064 declarations in that metatheory closure. A further kernel audit checked that successive exchanges in the left part of a split frame preserve stack typing, live loans, and reads in the right part. For each handle, the final frame count plus the number returned equals the initial count plus the number supplied. Logos checked all 122,085 declarations exported for that revision.

Later audits checked progress and preservation for the handler entry relation, from fresh installation through the ordinary runtime transitions. They also checked progress with a positive tick budget, preservation through a clocked run, and exact accounting of ticks and linear resources at a finished state. Logos accepted all 122,097 declarations exported for the updated metatheory module.

The supply audit checked an arbitrary sequence of handler installations. Each new signature occupies its offset from the initial counter, previously allocated signatures remain available, and the counter advances by the number of installations. Logos accepted all 122,112 declarations exported for this revision.

`verify.py` passed for the 16 November 2026 editorial revision: 223 pages, Parts I–VIII, Chapters 1–42, Appendices A and B, 294 bookmarks, 530 links, 160 preserved code blocks, and seven embedded font subsets. It found no missing text glyphs, checked-margin overflows, or sparse body pages under its current line-count and height thresholds. The verifier also checked that named theorems in explicitly cited Lean listings exist, without checking their signatures or proofs.

These are publication checks, not an audit of language rules, examples, proofs, implementations, security claims, or the completeness of spill-page detection.

## Surface syntax revision, 29 November 2026

Typst 0.15.1 compiled the revised manuscript with bundled fonts. The local Aspect publication check verified 267 pages, 43 chapters, 334 bookmarks, 672 links, 182 preserved code blocks and eight embedded font subsets. It reported no layout errors. Section 2.3 records proposed language changes for owner review.

The rebuilt PDF passed the same publication checks after Section 2.2 was updated for integer bitwise compound assignment and omitted handler return clauses.

After the core `while` grammar was added, the PDF passed publication checks with 267 pages, 334 bookmarks, 671 links and 182 preserved code blocks.

The `if let` and `while let` revision kept the same publication counts and reported no layout errors.

The `.vsys` revision for `@link_name`, omitted function results and named wire field lengths kept the same publication counts and reported no layout errors.

The `<<=` and `>>=` grammar revision passed the same publication checks.

The Boolean negation revision kept the same publication counts and reported no layout errors.

After the scripting chapter and the raw and indented multiline string rules were combined, the PDF passed publication checks with 273 pages, 348 bookmarks, 678 links and 186 preserved code blocks.

The `.vsys` target-condition revision kept those publication counts and reported no layout errors.

The shared escape grammar kept the same publication counts and reported no layout errors.

The wrapping addition, subtraction and multiplication grammar passed publication checks with the same counts.

The named region capacity grammar kept the same publication counts and reported no layout errors.

The wrapping shift grammar passed publication checks with the same counts.

The lossless, modular and checked cast grammar passed publication checks with 274 pages, 348 bookmarks, 678 links and 186 preserved code blocks.

The saturating arithmetic grammar passed publication checks with the same counts.
## Anvil insertion

Chapter 26 adds Anvil integration planning and black-box testing. Typst 0.15.1 produced a 272-page PDF with 44 chapters, 341 bookmarks, 700 links, and 187 code blocks. The Aspect verifier reported no layout errors. The insertion preserved all existing listings, manuscript anchors, and website guide URLs.

The Vesper planner and black-box suites passed 20 tests. Separate consumer packages ran the planner example and exercised live subprocess truncation and timeout cleanup on Linux.

The standalone Anvil runner discovered and executed a public-API consumer package, continued after a failed suite, and gave distinct unsupported and required-service failure statuses. The Vesper OCI verifier accepted the pinned byte sequence and rejected a changed byte sequence.

A loose integration suite used a development-only process dependency. The staged consumer rejected a private import with `E0112`, ran the next file, and removed its staging directories. The production manifest was byte-for-byte unchanged.

Six container adapter tests passed. A Vesper mock of the Podman CLI exercised service acquisition, health-check failure, loopback port export to a real consumer test, cleanup after a suite failure, and refusal of rootful operation. Podman was unavailable in the verification workspace.

The Aspect Anvil regression passed 29 package tests and ran both public consumer suites. The checked-in Podman fixture verified digest mismatch rejection, rootful refusal, service cleanup on success and failure, and strict CI refusal when a service runtime is unavailable. The strict integration command also passed for the Anvil package.

The Anvil regression emitted eight JUnit reports with valid XML and matching case counts. The reports distinguished suite failures, readiness failures, a local unsupported service, and a missing service in strict CI. A strict run continued to a successful project after an invalid project and emitted one report for each.

Anvil captured service logs before removing containers after a failed suite, health check, and startup in the compiled Podman fixture. A separate run with rootless Podman 5.4.2 and a locally built pinned image emitted a JUnit failure and the startup stderr, then removed the container. The workspace does not delegate cgroups to the rootless user, so the memory-limited service could not start.

The Vesper verdict-key tests checked the effect of each identity field, OCI digest order and count, and rejection of host-loopback, unverified isolation, and hardware-counter runs. An evaluator test and a compiled consumer matched a reference vector computed with `b3sum`. The current runner continues to disable verdict caching.

The strict Aspect command rejected a two-service plan requiring 18,433 MiB against its default 18,432 MiB ceiling and reported both values in JUnit. The compiled Podman fixture checked rejection before any runtime call, invalid budget handling, and admission of a 320 MiB project under a 320 MiB ceiling.

The compiled service fixture exercised the legacy port and two named ports, a 1,250-millicore quota, rejection of ambiguous endpoint names, and cleanup after a non-loopback mapping. Rootless Podman accepted the CPU quota and created both loopback mappings. The workspace cgroup restriction still prevents live service startup.

The native Vesper TCP probe connected to a loopback listener and matched a banner split across reads. The runner admitted a live banner, timed out a silent listener, and removed the mock container lease. The Aspect regression exercised the selected named port, missing probe, invalid port name, and failed readiness cleanup.

The Anvil fixture reaped a dead runner lease before creating services and preserved live and foreign leases. A separate rootless Podman test used an owner process terminated with SIGKILL and verified that only its tagged container was removed. The host still blocks startup of memory-limited rootless services.

The Linux watchdog survived SIGKILL of the runner process group and reaped the fixture container before another run. A separate rootless Podman test verified removal of the dead owner’s tagged container while preserving the live owner’s container.

Both Anvil planning commands produced parseable JSON without a container runtime. A two-service plan reported 1,344 MiB and `resources:memory:1344`, while malformed service port configuration produced an error and no plan.

Anvil path selection followed local transitive, development, and consumer package dependencies, including a dependency cycle and a deleted path. In a two-project Git fixture, a shared dependency change ran only its consumer. A separate root `Cargo.lock`-only commit selected no projects.

Anvil preserved two failing suites’ same-named replay capsules, their keys, and their original suite paths after staging cleanup. An unchanged capsule from a manifested suite was excluded. `vesper replay` authenticated an archived capsule and replayed all three retained records.

A staged Anvil consumer passed the compiler’s differential engine check. The direct runner and strict Aspect task both killed a mutation in a project-relative production dependency. A weaker fixture let the mutation survive and returned failure without changing the production file. Anvil rejected conflicting execution modes before project startup.

A staged Vesper consumer observed only loopback in a fresh Linux user and network namespace. A connection that succeeded in the host namespace was refused inside the launcher. Its effective and bounding capability sets were empty and `NoNewPrivs` was set. The regression also rejected missing or unconfirmed launchers and prevented Podman from starting services in this profile.

Anvil included a 32 MiB scratch quota in its 288 MiB resource plan. The workspace denied rootless tmpfs mounting. Both host-loopback and isolated-network runs failed before invoking the compiler and removed their staging directories. The regression includes an oversized-write check for hosts that allow the mount.

A compiled Anvil artifact consumer matched `b3sum` for a symlinked fixture larger than one read chunk and for the 918,404,072-byte compiler executable. The artifact API resolves an explicit binding and reports a digest for the contents it read.

A staged Anvil suite resolved absolute and project-relative artifact bindings to the same canonical executable, including a symlink and paths containing spaces. The runner rejected reserved or malformed names, missing executables, and directories before starting suites.

The Anvil verdict cache round-tripped a passing record, distinguished an absent key, and rejected a truncated entry. Eight concurrent publishers and eight readers observed complete records in a compiled Linux fixture. Linux lookup also rejected a symlink to a valid record.

A staged Vesper suite ran under Bubblewrap filesystem and network isolation. It read its declared input and could neither write it nor see an undeclared neighboring file. Its private tmpfs rejected a 2 MiB write with a 1 MiB quota. A launcher that emitted no sandbox confirmation failed before the suite ran.

A loose failure and a manifested failure produced fresh replay capsules under Bubblewrap. `vesper replay` authenticated both archives with their preserved keys. The manifested suite’s existing target symlink and stale output stayed intact. A passing suite left no replay archive.

The compiled OCI verifier accepted empty, multi-chunk, and 16,000,001-byte blobs against reference SHA-256 digests. It rejected a wrong size, tampered bytes, an invalid digest path, and a symlink at the blob path. Split SHA-256 updates matched an independent reference across a block boundary.

Anvil verified a directly pinned OCI manifest with a JSON config and tar and gzip layers in manifest order. Independent same-size changes to the config and second layer returned separate digest errors. The regression also checks duplicate required fields, a wrong layer size, and an index supplied in place of an image manifest.

The compiled Anvil bundle API ran rootless umoci inside Bubblewrap on tar and gzip layers. It applied ordinary and opaque whiteouts, released read-only tree entries, and rejected a same-size layer mutation without leaving its staging workspace.

The compiled Anvil launcher ran a pinned BusyBox command with its OCI environment and working directory. A separate Bubblewrap probe checked numeric user and group mapping and rejected a write to the image root. The launcher timed out an eight-second image command at a 150 ms deadline and released its workspace.

A compiled consumer collected a pinned BusyBox command through a running bundle lease and explicitly stopped an eight-second command. A rejected relative launcher returned its idle bundle. The three paths left no bundle workspace or BusyBox process.

A zero-wait poll observed a running BusyBox process, and repeated polls preserved a completed process's exit status. A compiled black-box consumer drained 100,000 output lines while retaining its 32-byte capture limit, then collected the already exited child.

The compiled pod launcher preserved the caller's numeric UID and GID in a separate Linux network namespace. Its child saw only active loopback, empty effective, permitted, bounding, and ambient capability sets, and `NoNewPrivs` enabled. A relative supervisor path was rejected before launch.

A compiled consumer rejected an OCI pod launch on the outside network and released its idle bundle. Two pinned BusyBox images exchanged an HTTP response across separate root filesystems on the verified private loopback. Collecting the client and stopping the server removed both bundle workspaces.

An OCI pod fixture passed TCP connection readiness, timed out waiting for an absent banner, and rejected an invalid probe path. A short-lived service reported its early exit and remained available for collection. A separate high-output run reached its probe deadline and retained exactly the 65,536-byte capture limit. Both fixtures removed the service workspaces.

The pod supervisor started two pinned BusyBox HTTP services and collected both responses from one command on their private loopback. It also reported a command deadline and a second-service readiness deadline. The fixture left no service workspaces or BusyBox processes.

The standard Anvil runner selected the Linux backend for two pinned BusyBox services, exported both named ports, and reported a passing Vesper suite in JUnit XML. A strict run without the pod helper failed before invoking the suite. Killing a live supervisor stopped its compiler command and services, produced a failed suite report, and removed the staging directories, including read-only OCI entries.

A native pod suite fetched responses from two services with scratch alone and with both filesystem and scratch isolation. Both profiles rejected a 2 MiB write against a 1 MiB quota. The filesystem profile denied writes to a declared input and hid an undeclared input. A deliberately failing property archived a capsule that authenticated with `vesper replay`.

The native runner rejected requested CPU quotas with an unset delegation, a synthetic directory, or the real cgroup v2 mount without write delegation. In each case the suite stayed stopped. The successful delegation case requires a writable delegated subtree, which this workspace lacks. The regression can exercise that case through `ANVIL_TEST_CGROUP_ROOT`.

The standalone runner cached a passing isolated suite, reused it with a passing JUnit case, and executed the suite again after a dependency change. Two failures published no verdict. A fresh pass repaired a damaged record. A launcher that failed to confirm isolation could not reuse the verdict.

A two-service suite selected its common Linux namespace backend from different preference lists and reached both pinned services over private loopback. An Aether-only suite generated a resource plan and failed before launch because no Aether runtime was available. Duplicate backend entries were rejected.

Two suites configured with `per_suite_isolated_topic` each launched a private Linux pod and reached both pinned services. Anvil generated plans for `per_test_fresh` and `aether_snapshot_fork`. Strict execution rejected both before launching a substitute backend. An unknown reuse scope produced a manifest error.

A pure suite with two pinned services reused its native pod verdict without rerunning the test command. A same-size change to one service’s OCI config caused the cached run to fail. Restoring the original bytes allowed the verdict to be reused again.

Compiled black-box callbacks wrote scratch fixtures, confirmed the child’s working directory, and removed each private directory after return or an I/O error. The package test rejected both a traversal path and a duplicate fixture name.

A compiled Linux black-box client initialized and shut down `vesper lsp --stdio`. It also timed out on a blocked write to a sleeping child and reaped it. A separate native fixture round-tripped a 1 MiB frame and two consecutive frames, then closed stdin and observed a clean exit.

Three loose Boolean functions ran in three separately launched native pods with two pinned services. Anvil selected overlapping names independently and reported a single false return as one JUnit failure. The same cases retained filesystem isolation when requested. A case-row project was rejected before starting services.

Per-test Linux pods delegated Boolean, Unit, and Result verdicts to `vesper test`. Six pods ran one compiler test each. JUnit reported four passes and two failures, including the deliberate `Err`. The generated selector avoided an existing test with the default wrapper name.

Per-test rootless Podman runs created, started, and removed three separate leases with the compiled runtime mock. The runner retained endpoint bindings and failure logs and reported two passes and one deliberate failure in JUnit. A removal failure stopped the run after one lease, and an unsupported signature prevented container creation. A live two-service Linux namespace run preserved all six compiler verdicts. The Chapter 26 backend description is flagged for manuscript owner review.

The Anvil runner rejected a manifested suite whose ceiling exceeded the configured test ceiling. The regression covered an omitted consumer ceiling, exact foreign-interface names, compatible ceilings, legacy configurations without a test ceiling, and malformed declarations. The Chapter 26 capability description is flagged for manuscript owner review.

Four named Anvil rows used separate service lifecycles with the compiled Podman mock. Both case spellings preserved their original JUnit labels, including overlapping labels and one deliberate assertion failure. Duplicate labels failed before container creation. A live Linux namespace run launched eight separate pods for ordinary tests and named rows and reported five passes and three deliberate failures. The Chapter 26 case description is flagged for manuscript owner review.

Fresh manifested Anvil suites ran six isolated cases on the Podman mock and in live Linux namespace pods. The cases covered a root consumer, a nested consumer, and a loose file. A package-local dependency and fixture, a parent-relative dependency, the native source directory, and named row verdicts survived staging. Each backend recorded one deliberate failure. An excessive capability ceiling and a linked input both blocked service startup. The Chapter 26 staging description is flagged for manuscript owner review.

The Anvil fresh runner isolated bare `@test`, `@test()`, and `// @test` declarations and reported their original names. The Podman mock recorded three separate lifecycles and one deliberate failure. The Linux namespace regression ran eleven cases, including all three marker forms. Attribute options selecting another harness were rejected before service startup. The Chapter 26 marker description is flagged for manuscript owner review.

Anvil prewarming used the compiled Podman mock to check a cold pull, a cache hit, a rootful runtime, a failed pull, and a post-pull digest mismatch. A bad manifest for the second service blocked all runtime calls. An intact native OCI layout passed verification, while a same-size corrupt layer failed. A normal suite still used `--pull=never`. The Chapter 26 prewarming description is flagged for manuscript owner review.

Anvil CI distributed five project plans across two memory-balanced shards with stable path tie-breaking. Aliases, a path containing spaces, reversed input, an empty shard, and invalid plans were checked. The public Aspect command ran only the selected project and wrote a shard-specific JUnit report. The Podman mock and a live thirteen-pod Linux run enforced a marked case deadline and continued after cleanup. The Chapter 26 sharding and deadline descriptions are flagged for manuscript owner review.

The Anvil Build Event Protocol export passed the Aspect regression and decoded against Bazel 9.3.1's published protobuf descriptors for passing, failing, and incomplete runs. The decoded graph closed with the runner's actual exit status. The Chapter 26 reporting description is flagged for manuscript owner review.

Anvil disk reclamation measured real filesystem space at a mock Podman storage root. The regression checked pressure, sufficient space, a missing storage path, and a rootful runtime. Only the stale project lease was removed. The Chapter 26 reclamation description is flagged for manuscript owner review.

Anvil native workspace reclamation preserved live, locked, unrelated, differently delegated, and unconfirmed workspaces. A live rootless pod held its workspace during a sweep. After the fixture runner was killed, a later sweep removed the abandoned workspace. A partial cleanup preserved its lease, so a retry could finish. Normal native runs still released their workspaces and continued after an expired case. The Chapter 26 native reclamation description is flagged for manuscript owner review.

Local Bazel scheduling rejected a project above its memory budget before launching Bazel. Two 256 MiB fixtures ran sequentially under 256 MiB and overlapped under 512 MiB. A scheduled Podman fixture started and released its mock service. Mixed pass and fail and shard selection preserved Anvil JUnit and native Bazel build events. The Chapter 26 scheduling description is flagged for manuscript owner review.

Heavyweight interoperability routing used real Cargo workspace metadata and Git revisions. A transitive SIMD change selected Kafka, a Pulse change selected Vulkan and GTK, and documentation and root lockfile-only changes selected none. Passing captured paths to the selector worked without access to the original revisions. Missing metadata kept the lane eligible. Workflow policy checked the merge gate and the conditions on service setup and tests. The Chapter 26 routing description is flagged for manuscript owner review.

The Vesper Loom decoder matched all 280 tracked manifests byte-for-byte. Adding inline Anvil tables preserved the production JSON for all 279 accepted manifests. The Anvil regression compared inline and overlay memory plans, prepared pinned images from inline settings, checked affected test dependencies, and rejected ambiguous or malformed configuration. The default compiler rejected the disposable probe before a service started. A fixture using the Vesper decoder for preflight also ran a manifested service suite. The Chapter 26 configuration description is flagged for manuscript owner review.

The strict Anvil runner discovered a manifested black-box suite that invoked the selected compiler with an unconsumed linear binding. It observed exit status 1 and matched the `E0302` diagnostic and its scratch-normalized source location. The JUnit report recorded the suite as passing alongside the three existing consumers.

In a live Linux network namespace, the Anvil runner reused a passing verdict with `hardware_pmu = false`. With the declaration set to `true`, two successive runs executed the suite and left the verdict directory unchanged. A quoted Boolean failed before suite execution. The Chapter 26 cache policy description is flagged for manuscript owner review.

The compiler emitted byte-identical production interfaces with and without an Anvil overlay. The focused runner regression rejected an inline development dependency that tried to replace the owning package before any runtime call. A loose consumer imported a public function successfully, and the same runner rejected a private import with `E0112`. The Chapter 26 introduction's configuration summary is flagged for manuscript owner review.

`aspect ci verify-anvil-loom-test-table` extracts the matcher used by Loom's production manifest decoder. Lean verifies that it recognizes exactly `dev-dependencies`, `test-sandbox`, `test-containers`, and `test-artifacts`. Decoder regressions check that a quoted root test-table key leaves production JSON byte-identical and that scalars, nested tables, and unknown keys still fail. The proof from TOML parsing through the published capability projection remains open. This Chapter 26 validation update is flagged for manuscript owner review.

The compiled Podman mock recorded no runtime calls when a later service manifest failed its pin in either shared or fresh execution. The regression failed against the previous runner. A valid suite still started and released its service, and the prewarming regression passed. The Chapter 26 Podman description is flagged for manuscript owner review.

A live Linux namespace pod reported a later bundle's preparation error before waiting for the first service. The previous supervisor reported readiness failure in that fixture. The revised supervisor released prepared workspaces on preparation failure and after a separate readiness failure with a third bundle still pending. The Chapter 26 native pod description is flagged for manuscript owner review.

The live Linux regression collected service output from both native OCI containers in each of three failed fresh cases. A separate failing filesystem-isolated suite recorded the two BusyBox HTTP request lines. A passing suite produced no service log file. The Chapter 26 validation update is flagged for manuscript owner review.

The Anvil workflow policy test checks that OCI tools are provisioned after the merge gate and that the regression selects the live BusyBox fixture. A focused filesystem-isolated regression used a compiler separated from its companion, checked the Cargo build request, and verified the capsule using the real replay executable. The Chapter 26 workflow description is flagged for manuscript owner review.

The KVM host probe failed on a Linux host without `/dev/kvm`. The regression checked a local skip, strict failure, rejection of a non-Boolean setting, and absence of runtime calls in those cases. A focused check covered `ROLE=CI` and used a Vesper fixture to verify admission after the expected probe confirmation. The Chapter 26 KVM requirement is flagged for manuscript owner review.

The PMU host probe could not read counters on the Linux validation host. The focused regression checked a local skip, strict failure, `ROLE=CI` failure, and rejection of a non-Boolean requirement before any runtime calls. It checked JUnit and Bazel build events and used a Vesper fixture to verify admission and cleanup after a successful probe response. The Chapter 26 PMU requirement is flagged for manuscript owner review.

The binary black-box regression exchanged raw bytes through a real child process. It checked NUL and high bytes, preservation of partial reads after a timeout, the cumulative capture limit, and end-of-stream reporting. The same regression exercised the existing compiler LSP exchange and timed-out write cleanup. The Chapter 26 process transport description is flagged for manuscript owner review.

A separate Vesper probe exchanged `ApiVersions` and authenticated with SASL PLAIN over verified TLS against Apache Kafka 4.3.2. The probe encoded the wire requests directly after the compiler reported an `Overflow` declaration collision when importing both Flux and the black-box package.

The Vesper Anvil Kafka suite uses the Flux wire codecs and the same process lease API after separating the pure LSP framing dependency. The normal Aspect task started the SHA-512-checked Kafka 4.3.2 archive in a private Linux namespace. The suite verified the TLS peer and authenticated both clients, observed that an open transaction was invisible, rejected the stale producer's commit, and checked 128 committed successor records and the aborted predecessor batch. The task wrote JUnit and retained the broker log. The Chapter 26 Kafka workflow description is flagged for manuscript owner review.

The normal Vulkan Anvil task passed against Mesa lavapipe with Khronos validation. It submitted a buffer fill, synchronized it to the host, and verified every word of the 256-byte mapping. A separate run with no Khronos layer returned failure and reported the failed prerequisite. The Chapter 26 Vulkan workflow description is flagged for manuscript owner review.

The normal GTK Anvil task passed under Xvfb and a private D-Bus session. GTK exposed the checkbox role, activated the widget, and produced different Cairo pixels when checked. The session started the accessibility bus. The task emitted JUnit and rejected a run with no display session before building or running the probe. The Chapter 26 GTK workflow description is flagged for manuscript owner review.

The Kafka OCI task passed on x86-64 Linux with the pinned Temurin base and the SHA-512-checked Kafka 4.3.2 archive. Anvil admitted one 512 MiB service, verified the OCI layers, ran the SASL/TLS fencing and 128-record case, and removed the pod workspace. Prewarming rejected a same-size modification to the broker layer before startup. An intentionally failing consumer produced a failing JUnit report and preserved the broker startup log. The archive-backed task also passed. The Chapter 26 OCI Kafka description is flagged for manuscript owner review.

Direct `vesper anvil --engines all` runs compared a nullary test and a named row on every compiler engine, with one service lease and one JUnit entry per case. The checks exercised the Podman fixture and live Linux namespace pods with a pinned Kafka image. The normal Aspect integration task also passed both cases on native pods. The Podman fixture confirmed that a fresh mutation run fails before creating a container. The Chapter 26 engine parity description is flagged for manuscript owner review.

The fresh stack-budget run checked native code for three loose cases through the Podman fixture. It passed a 4096-byte budget, rejected a 1-byte budget, preserved a separate assertion failure after passing verification, and reported each case in JUnit. A live Linux pod with `filesystem_read = []` and `--engines all` passed verification and the ordinary test within one lease. These runs used the x86-64 Linux host target. The Chapter 26 stack-budget description is flagged for manuscript owner review.

Manifested stack-budget regressions passed in both the default `src/lib.ves` and the selected `src-linux/main.ves` root. The verifier checked the root function even when a named module declared a function with the same name. A stack annotation in a named module was rejected before container creation. A live Linux pod passed the manifested platform-root case under read-only filesystem isolation with `--engines all`. The Chapter 26 scope update is flagged for manuscript owner review.

The combined budget regression accepted `max_stack` and `timeout_ms` in either order and checked a trailing comma. A one-millisecond deadline failed the stack-budgeted case and released its Podman lease. Duplicate and unsupported options failed before service startup. The Chapter 26 deadline update is flagged for manuscript owner review.

Named-module stack tests resolved exactly one compiler entry through checked HIR. The Podman regression verified a re-exported name in the presence of a same-named root function. Live Linux pods passed both a private case and a re-exported case under read-only filesystem isolation. The symbol reader rejected absent and duplicate markers. The Chapter 26 named-module update is flagged for manuscript owner review.

The loose scalar regression measured zero allocations with the bound `vesper-bench` tool, combined the measurement with a stack limit and deadline, and preserved a separate failing assertion. Missing and silent artifacts failed before assertion execution and released their service leases. The normal Aspect integration command passed the combined gate on a live Linux pod with read-only filesystem isolation. The Chapter 26 allocation update is flagged for manuscript owner review.

The cycle-budget parser regression selected the maximum among four complete single-call PMU windows. It rejected missing or multiplexed counts, the wrong source or entry, and a missing allocation observation when requested. The focused runner regression failed a budgeted case when Linux denied counter access and verified that the assertion was skipped and the Podman service lease was released. With readable hardware counters, the same regression also runs an assertion under both a measured cycle limit and a zero-allocation limit. A live Kafka OCI pod under read-only filesystem isolation confirmed the missing-counter failure and emitted a failing JUnit case after stack verification. This host could not verify the passing hardware path. The Chapter 26 cycle-budget update is flagged for manuscript owner review.

`aspect ci verify-anvil-service-gate` extracts the Vesper service gate used by the runner and checks four theorems with Lean 4.35.0. They cover service readiness, missing services in CI under either local policy, and the two developer outcomes. The hosted Anvil workflow checks the gate before its OCI regression. The capability-projection and host lease correspondence proofs remain open. This Chapter 26 validation update is flagged for manuscript owner review.

`aspect ci verify-anvil-capability-bytes` checks the extracted comparator that Anvil uses to match published capability names. The Lean model accepts only identical byte arrays and accepts identical arrays with sufficient fuel, for lengths that fit in 64 bits. The Vesper comparator splits ranges to bound native recursion depth. The hosted Anvil workflow checks both theorems.

The same task also extracts Anvil's subset check. Lean proves that each published capability in an accepted set occurs byte-for-byte in the supplied ceiling. The runner applies the same check to declared consumer capabilities. A passing result in the model requires the computation to complete within its fuel. The Vesper subset check still returns the index of the first missing capability. The proof of how Loom derives the production ceiling and published projection from manifests remains open. This Chapter 26 validation update is flagged for manuscript owner review.

## Tempest insertion: 28 November 2026

Chapter 25 adds Tempest to Part IV, including the Nightmare Mode storage model in Section 25.6. The original code listings and anchors remain in place. Typst 0.15.1 produced a 265-page PDF with 43 chapters, 329 bookmarks, 670 links, and 182 preserved code blocks. The verifier reported no layout errors. The HTML reference and all 45 guide pages also generated successfully with existing guide URLs and PDF destinations preserved.

The Tempest package suite passed 29 tests on the Vesper evaluator. A separate consumer package ran the Section 25.5 example, and the compiler rejected a second sync using the same consumed dirty lease with `E0303`.

## Editorial revision: 16 November 2026

The revision clarifies the audience and reading paths, shortens part and chapter summaries, and revises selected dense body explanations. It distinguishes proposed contracts and performance targets from implementation evidence and model proofs. The continuation-fission comparison now states its assumptions and proposal status. These edits do not resolve the open technical findings in `REVIEW-STATUS.md`.

Comparison with the pre-edit source confirmed that all 160 fenced code blocks, 36 inference-rule blocks, 288 document anchors, and 43 external URL occurrences remain unchanged. The supplementary continuation-fission source remains provenance and was not edited. The edition date, normalized source hashes, and PDF metadata in `source-manifest.json` match the revised artifacts.

Typst 0.15.1 compiled the PDF with bundled fonts. Both `test_verify.py` tests passed, and the website build and checks passed with the regenerated PDF. Full-document contact sheets and full-size samples of the introduction, continuation-fission chapter, trait chapter, extraction chapter, and realtime chapter were visually inspected for layout defects. On Windows, the Python checks ran with `-X utf8` to read the Unicode sources consistently.

Integration on 17 November 2026 retained upstream manuscript additions through `b69383e3`, including float semantics, collections, strings, standard-library packages, and builtin-trait status. The combined PDF passed publication QA with 223 pages; all fenced code listings, inference rules, and anchors match the upstream source.

## Earlier implementation and model validation

The records below describe earlier work. The editorial revision did not rerun the compiler or Lean-model suites.

Formal-model validation: Lean 4.35.0 passed `scripts/ci/check-lean-models.sh`, including the repaired ADT and capsule models and new scalar-store strong-update model. The emitted axiom reports contain no `sorryAx`; these checks do not extend the models beyond their stated scope.

The strengthened Appendix A fragment proves evaluation existence, type preservation, fresh allocation IDs, and exactly-once consumption for closed copy-result programs. Lean 4.35.0 checked the new proofs with only `propext`, `Quot.sound`, and `Classical.choice` in their reported dependencies. This is not a proof for the full compiler or surface language.

Implementation regression checks: 18 core unit tests, 16 syntax unit tests, 108 language tests, 14 LSP navigation tests, and all four self-hosted checker suites passed. The self-hosted suites include native execution and repository-wide differential checking; the new explicit-linear scalar-field fixture is rejected by both checkers. These tests are conformance evidence for the change, not an end-to-end compiler proof.

The full Lean-model CI script also passed with `GhostErasure.lean` compiled against a freshly built `MetatheoryAppendix.olean`. Erasure equivalence, non-interference, ghost termination, leak rejection, and failure rejection were kernel-checked. Their reported dependencies are within the same three-axiom allowlist.

The larger operational developments (`MetatheoryFull`, `Metatheory/Closures`, `Metatheory/Polymorphism`, and `MetatheoryPlaces`) passed their Rust-driven Lean kernel checks and exhaustive per-theorem axiom audits. The first three now reject copy typing of scalar wrappers with explicit linear floors; progress, preservation, substitution, handler-state safety, escape prevention, and exhaustion remain checked. The CI model script now includes all four developments.

The finite `ResourceModel42` suite passed fresh compilation, projection and kernel replay of its artifact closure, exhaustive axiom-policy checking, and corrupt/missing/private-constructor/forbidden-axiom controls. The resource-oracle protocol suite passed all 18 tests across the initial run and the corrected fixture rerun; the affine-branch and dynamic-growth fixtures now use copy floors for scalar fields. These results validate the finite model and its proof transport, not a production compiler refinement.

The heap-field strong-update extension and `RefinementPlaces` bridge passed Lean 4.35.0. The latter connects the snapshot postcondition to the effect-place model's `patch`, including composed lenses. Regression theorems cover stale aliases, dependent sibling facts, exact reachable post-states, and physical disjointness. Allocation and linear payload ownership remain outside this proof.

Both `refinement_places_lean` tests passed with the pinned compiler: all theorem declarations in the new refinement modules are audited, imports are freshly compiled, and axiom reports stay within the standard allowlist. The heap model additionally proves execution existence and total correctness for its finite command language.

Upstream integration: pulled `origin/main` through `7783cf2d`, preserved the upstream parser changes and added Lean models, and extended the field-floor correction to the newly added generic `mode_cross` kinding API. Core and syntax unit/integration/doc tests, all 108 language tests, and the merged Lean-model CI script passed. A follow-up pull reported already up to date.

Clock/quotient admission: core tests passed, including six new regressions for delayed linear payloads, ghost forcing, recursive capture/effect restrictions, and exact public-operation proof-status coverage. The extension audit freshly compiled `ClockQuotientSafety.lean` and checked all ten theorem reports. Clocked forcing and rejected counterexamples use no axioms; quotient lifting uses `Quot.sound`. The Rust declaration helper validates caller-supplied statuses, not kernel certificates.

Contention refinement: the heap model now proves sound weakening under arbitrary interference outside immutable locations, stable retention obligations, and the disjunction rejection case. Both extension-audit tests passed after fresh compilation of the model and lens bridge; the revised PDF passed publication QA. These predicates are not yet implemented as a general source refinement checker.

Ordered contexts: the core suite passed with nine mode-crossing tests, including permission contraction, ordinary-context LIFO rejection, shared-linear views, and ordered aggregate fields. The updated unified Lean model and the new ordered trace model passed kernel checking; extension audits cover checker/typing equivalence, prefixes and per-identity conservation. The Rust `LifoState` helper and the Lean trace model still require source-event correspondence.

Capsule admission: the Rust helper requires supplied ownership/isolation facts and rejects ordered obligations. Lean checked all five rejection cases and the strengthened successful-admission theorem, preserving usage while producing portable, uncontended, unordered output. This is an admission check, not a heap graph analysis or a transfer implementation.

Upstream FIP integration: pulled through `e9c731af`, changed the generated `Box[T]` field to inherit its payload mode, and verified affine scalar boxes and linear token boxes. All six FIP tests, 108 language tests, core/syntax suites, and the full Lean-model script passed after integration and capsule changes.

Pulled through `d59349ed` and retained upstream Prism, output-slice, grade, ghost, and SemVer changes. Resolved the Lean CI list conflict by retaining all models. Core and SemVer suites passed after repairing ghost observation, permission splitting, presence separation, and erasure admission; exhaustive cases cover all modes, permissions and presences. The added upstream Prism model also passed Lean.

Resource grades: all 39 SemVer unit tests and nine release-policy integration tests passed, including exact-cost changes, weakening, removal, malformed grades, and serialization. The extension harness freshly compiled and audited all eleven `ResourceGrades` theorems alongside the other extensions. The finite call-tree model proves peak-stack bounds, exact-time non-interference, and preservation of caller cost contracts; it does not establish processor timing or graded-handler soundness. The revised PDF passed publication QA.

All 16 compiler interface-export tests passed after adding exact-grade metadata; ordinary source exports retain the default upper-bound relation. The ghost output-observation regression also passed for both runtime and ghost presences.

Operational ghost composition: both extension audit tests passed after freshly compiling the polymorphic calculus, Appendix A core, and ghost extension. All 20 bridge theorems have standard-only axiom reports. The bridge preserves runtime traces, safety, and per-kind exhaustion while proving finite ghost-only execution; examples cover recursion, stateful handlers, divergence, and rejected ghost leaks/aborts. The manuscript PDF was rebuilt and passed QA.

Typed place composition: both extension audit tests passed with all dependencies freshly built. All 17 `TypedPlaceRefinements` theorems use only the standard axiom allowlist. They connect snapshot postconditions to actual frame/stack writes, retain borrow invariants under the existing overlap premise, and account for every linear payload identity. Regression theorems reject overwriting a live linear root and treating an uninitialized path as a lawful initialized-value lens. PDF publication QA passed.

Simultaneous updates: the fresh extension audit passed with 27 typed-place and nine refinement-lens theorems. Disjoint paired lenses give a combined snapshot postcondition; swaps preserve all identity counts and freshness and match the actual frame setter and machine transition. A two-linear-handle example passes, and aliased paired lenses are rejected. The rebuilt PDF passed publication QA.

Bounded handler grades: the core suite passed (45 unit tests plus its integration suites), including checked additive handler composition and overflow rejection. Both extension audits passed with nine new `HandlerGrades` theorem reports. The finite one-shot handler evaluator agrees with the existing CPS encoding and supports positive operation-clause overhead, early stopping, and skipped post-resumption work on abort. Source inference and combined linear-state grading remain open. The updated PDF passed publication QA.

Proof admission: all 35 CLI unit tests, eight artifact-audit tests, six publication tests, and seven extraction tests passed with Lean 4.35.0. The native-decision regression checks actual generated `_native` axioms and explicit whitelist rejection. A valid unrelated artifact deliberately published under the current source's CAS derivation is rejected; ordinary fresh compilation and cache reuse pass. Cache hits now require fresh compilation and byte equality, followed by kernel replay of the fresh artifact closure. The revised Chapter 8 and rebuilt 212-page PDF passed publication QA. Expected source-contract signatures and native executable correspondence remain open.

Pulled through `db8c0ddd`, integrated upstream public-method parsing with explicit field-floor preservation, and retained benchmark and WAL additions. The syntax suite and both upstream WAL model tests passed; the WAL model is now included in the Lean CI script.

After upstream integration, all 108 language tests, six FIP tests, and 17 interface tests passed. The opening architecture summary now uses the same explicit proof boundaries as Appendix A; the rebuilt PDF passed QA again.

The final routine pull advanced to `dfd92c1f` with non-overlapping grammar framing and Ignis barrier changes. Both affected crate suites passed after integration.

Explicit contract admission: all 35 CLI unit tests, eight standalone audit tests, the private-declaration replay test, and nine extraction tests passed. `--contract-proof` requires complete emitted-contract coverage and kernel-checked wrappers with exact closed contract types. Regressions reject unrelated theorems, changed implementations, missing/unknown bindings, and hidden section-instance hypotheses. The trusted auditor checks Lean expression structure rather than printed type strings. The rebuilt PDF passed publication QA. These checks prove requested partial-correctness propositions of the extracted model under its reported axioms; they do not establish satisfiable preconditions, extraction correctness, or native-code correspondence.

Direct-backend composition: both extension audit tests passed with fresh dependencies and all 13 `CodegenComposition` theorem reports restricted to standard axioms. All three existing verified-codegen Lean/table tests passed, including comparison with the Rust selection table. The new simulation covers finite straight-line streams, abort propagation, and abstract hardware-fault exclusion under reachable-row operand conditions. Examples establish normal addition, overflow short-circuiting, and rejection of an ill-typed continuation. Rust lowering, static discharge of the conditions, control flow/calls, byte encodings, and physical hardware remain open. The PDF passed publication QA, and the routine pull reported already up to date.

Abstract control flow: both fresh extension audits passed, including all 16 `CodegenControlFlow` theorem reports. The interpreter executes branches and jumps from the actual selection table, preserves finite execution prefixes and terminal outcomes under an explicit invariant, excludes abstract faults, and preserves/reflects divergence. A checked infinite loop and an out-of-range branch counterexample exercise the result and its premise. Calls, physical control addresses, frame management, byte encodings, and compiler discharge of the invariant remain open. The PDF passed QA and the routine pull was already current.

Place/polymorphism correspondence: both fresh extension audits passed, including all 22 `PlacePolymorphismBridge` theorem reports with standard-only axioms. The representation preserves kinds and exact handle ownership, getters/setters commute with encoding, and exchange invokes the existing polymorphic preservation theorem directly and under evaluation contexts. A two-handle example and duplicate/uninitialized rejection cases pass. Heap-stored closures, captured borrows, allocation, and source elaboration remain open. The rebuilt PDF passed QA; the routine pull was already current.

Precondition admission: `cargo check --bin vesper`, 35 CLI unit tests, 11 extraction-model tests, and eight standalone audit tests passed. All 12 extraction CLI cases passed across the initial run and corrected test reruns. The new cases cover existential witnesses over multiple parameters, contradictory preconditions, a vacuous false-postcondition proof, unrelated witnesses, hidden section-instance assumptions, missing bindings, and custom-axiom rejection. Each explicit contract proof now requires an exact closed input witness under standard axioms; the general standalone auditor retains explicit custom policies. This establishes model input inhabitation alongside partial correctness, not termination or extraction/native correspondence. The trusted helper compiled with Lean 4.35.0, and the rebuilt 212-page PDF passed QA.

Executable backend validation: both fresh extension audits passed with all 22 `CodegenValidation` and 22 `CodegenFlowValidation` theorem reports restricted to standard axioms. The first validator establishes straight-line operand obligations by propagating and replacing range facts; the second checks finite per-row certificates across branches, jumps, and loop back edges and constructs the operational invariant. Checked examples include aliased writes, frame copies, overflow, a concrete branch result, and an infinite loop. Regressions reject stale facts, unknown operands, forged Boolean ranges, invalid back edges, and invalid branch arms. These are validators of the abstract IR models, not proof of production compiler integration, calls, physical addresses, or native encodings. The rebuilt 213-page PDF passed publication QA. Routine pulls after both chunks reported already current.

Remainder-range completion: both fresh extension audits passed with 25 straight-line validator and 22 control-flow validator theorem reports, all restricted to standard axioms. Successful remainder now preserves the result kind instead of dropping its range fact. The proof handles signed and unsigned bounds; checked pipelines cover aliased destinations and the signed minimum modulo minus one. The dependent control-flow proof remains checked, and the rebuilt 213-page PDF passed QA.

Continuation-fission insertion: the supplied chapter is Chapter 6 in Part I, followed by Pact/Forge as Chapter 7 and the compiler pipeline as Chapter 8. The verifier now requires `range(1, 43)` and the shifted Part boundaries. Source checks confirmed all 156 original code blocks and anchors are preserved and displayed cross-references agree with their target headings; three supplied code blocks were added. Typst 0.15.1 compilation, both verifier unit tests, and publication QA passed after replacing the unsupported `leadsto` symbol and splitting two overwide inference-rule premises. The missing ContinuationFission source citation is explicitly illustrative; no new formal soundness claim was validated by this publication work.

Chapter integration upstream check: pulled through `2e29cd2a`, reapplied the existing Box field-floor fix and regression without conflicts, and removed the task-owned stash after validation. All 11 FIP tests, 108 language tests, eight top CLI tests, and the Chrono package suite passed. The website build and checks also passed with the updated PDF.

Saturating casts: Typst publication verification passed with 274 pages, 348 bookmarks, 678 links, and 186 preserved code blocks. The cast syntax and clamping rules are flagged for manuscript owner review.

Result propagation: seven propagation tests and 32 Wasm tests passed, including lexical failure selection, early returns in functions and closures, and rejection when an early return would drop a linear value. Typst publication verification passed with 274 pages, 348 bookmarks, 678 links, and 186 preserved code blocks. The effect selection and early-return rules are flagged for manuscript owner review.

Let-else bindings: 16 control-flow tests passed, including single evaluation, mutable success bindings, visibility of the old binding in the failure block, and rejection of a failure block that completes. Typst publication verification passed with 274 pages, 348 bookmarks, 678 links, and 186 preserved code blocks. The grammar and scoping rules are flagged for manuscript owner review.

Character and byte literals: evaluator, JIT and both native object targets agreed on Unicode scalar values, exact byte escapes and typed patterns. The rebuilt manuscript passed publication verification with 274 pages, 348 bookmarks, 678 links, and 186 preserved code blocks. The literal grammar is flagged for manuscript owner review.

Numeric suffixes: all 18 integer-width tests passed. The self-hosted parser, AST and checker comparisons covered explicit widths, signed minima, out-of-range patterns and single-rounding binary32 literals. TextMate reported zero mismatches across 1,703 files. The rebuilt manuscript passed publication verification with 274 pages, 348 bookmarks, 678 links, and 186 preserved code blocks. The suffix grammar and rounding rules are flagged for manuscript owner review.

The inherent floating-point bit methods preserved signaling NaN payloads and signed zero in the evaluator and JIT. Both native object targets compiled the same tests. The self-hosted frontend, checker and Place IR comparisons passed. The rebuilt manuscript passed publication verification with 274 pages, 348 bookmarks, 678 links, and 186 preserved code blocks. The primitive path and method rules are flagged for manuscript owner review.

Byte-string tests passed in the evaluator, JIT and Vesper Wasm backend. Both native object targets compiled the tests. The checker rejected attempts to mutate static views, and the self-hosted frontend and typing comparisons passed. TextMate reported zero mismatches across 1,703 files. The rebuilt manuscript passed publication verification with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The byte-string grammar and storage rules are flagged for manuscript owner review.

Option fallback operators passed evaluator, JIT and Wasm checks for lazy branching, plus native checks for lexical failure dispatch. All eight propagation tests and the self-hosted frontend and AST comparisons passed. Typst publication verification passed with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The fallback grammar and propagation rules are flagged for manuscript owner review.

Checked indexing passed all 11 element-borrow tests and the Vesper Wasm execution comparison. The self-hosted frontend, AST and checker agreed with Rust. The rebuilt manuscript passed publication verification with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The checked-index grammar and borrowing rules are flagged for manuscript owner review.

Scoped package paths passed all 14 package-path tests and the self-hosted AST comparison. TextMate reported zero mismatches across 1,703 files. The rebuilt manuscript passed publication verification with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The package-root grammar and examples are flagged for manuscript owner review.

The optimized Stage 2 driver matched the host checker on the element-view flag for a checked read of a copy value and for a checked write. The Stage 2 package also passed source checking.

Module aliases passed the 14 package-path tests. The Rust and Vesper assemblers agreed on qualified calls, types, constructors and patterns, private access, and duplicate aliases. The rebuilt manuscript passed publication verification with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The module alias rules are flagged for manuscript owner review.

Leading usage qualifiers passed all 68 backend tests, the bounded Stage 1 checker acceptance suite, and the frontend and AST comparisons. The checker rejected relaxing a linear function field to copy. The rebuilt manuscript passed publication verification with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The qualifier grammar is flagged for manuscript owner review.

Implicit shared sequence views passed all eight slice tests, the Vesper typing and Wasm checks, and the OS-string view regression. Tests covered generic calls, sequence methods, overlapping loans, and mutation after the call returns. The rebuilt manuscript passed publication verification with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The call-view rules are flagged for manuscript owner review.

Effect-row aliases passed the Rust syntax suite, both Vesper frontend comparisons, the AST comparison, and all nine propagation tests. The new runtime case exercised lexical dispatch in the evaluator, JIT, and native objects. The editor recovery case rebuilt a selected alias and its consuming function. The site passed its build and link checks, and the 274-page PDF passed publication verification. The effect-row grammar is flagged for manuscript owner review.

Bracketed associated types and lexical model scopes passed all 24 source-trait tests, both frontend comparisons, and the AST differential. The traits example formatted, checked, and returned its expected value under the JIT. The site checks and the 274-page PDF publication verification passed. The grammar and example changes are flagged for manuscript owner review.

Type-prefixed calls and explicit effect-row arguments passed all 112 language tests, both frontend comparisons, and the AST differential. The owner-argument example returned 42 under the JIT and emitted an AArch64 object. The rebuilt site and 274-page PDF passed publication checks. The call syntax changes are flagged for manuscript owner review.

The field-shorthand lint passed all 32 CLI tests and all 12 editor-action tests. The Rust and Vesper lint policies agreed on the focused cases and the repository manifest corpus. The fix preserved comments and an effect alias without a source mapping, and the edited example returned 42. The rebuilt site and 274-page PDF passed publication checks. The lint documentation is flagged for manuscript owner review.

Explicit value arguments passed all 10 tiled-sequence tests, 16 host vector tests, and 112 language tests. The bounded parser, both frontend comparisons, and the AST differential agreed on generic calls and ordinary indices. The standalone Stage 2 package passed source checking. The site and 274-page PDF passed publication checks. The generic-call rules are flagged for manuscript owner review.

Named-field pattern rests passed all 115 language tests, the Rust syntax suite, both frontend comparisons, and the AST differential. The evaluator and JIT preserved the borrowed linear field, the owned case discarded the omitted affine field, and both native object targets compiled the ownership case. The checker rejected an owned pattern that omitted a linear field. The standalone Stage 2 package passed source checking with its explicit syntax restriction. The rebuilt site and 275-page PDF passed publication checks. The rest-pattern rules are flagged for manuscript owner review.

Folded integer constant patterns passed all nine constant-item tests, all 15 value-enum tests, the AST differential, and the package-assembly comparison. The checks covered a constant imported from another package, an overflowing intermediate value, and a shift at the declared width. The rebuilt site and 275-page PDF passed publication checks. The constant pattern rules are flagged for manuscript owner review.

Explicit `in` on scalar and vector intrinsics passed all 20 integer-width tests, all 16 host vector tests, and the Rust and Vesper checker comparison. Exclusive and consuming operand markers still report `E0308`. The rebuilt site and 275-page PDF passed publication checks. The pass-mode documentation is flagged for manuscript owner review.

Mutable conditional patterns passed all 116 language tests, both frontend comparisons, and the AST differential. The evaluator and JIT both returned `(42, 7, 42)` for the branch and loop scope test. The rebuilt site and 275-page PDF passed publication checks. The conditional pattern rules are flagged for manuscript owner review.

The 28 migrated foreign manifests produced identical canonical bytes in all 112 before-and-after comparisons. The Rust and Vesper parsers agreed on the repository corpus and all 4,357 mutations. The filesystem, crypto and Cranelift packages passed source checks. The rebuilt site and 275-page PDF passed publication checks. The foreign declaration examples are flagged for manuscript owner review.

Constant initializer cycle diagnostics passed all 10 constant-item tests and all 15 value-enum tests. The checker rejected direct, indirect and cross-module cycles, including unused constants. The rebuilt site and 282-page PDF passed publication checks. The constant declaration rules are flagged for manuscript owner review.

Named case attributes passed their CLI execution, filtering, duplicate-label and formatter checks. Rust and Vesper agreed on discovery over 4,734 inputs and on 861,775 mutation sites across 12,512 runs. The frontend and AST comparisons and the Rust syntax suite passed. The site and 282-page PDF passed publication checks. The named case syntax is flagged for manuscript owner review.

The `@derive` attribute passed all 13 bounded-generics tests, including a generic struct instantiated in the evaluator, JIT, AArch64 object emitter and Lean extraction. Rust and Vesper agreed on the requests, diagnostics and lowered AST. The Stage 2 package passed source checking. The site and 282-page PDF passed publication checks. The derivation syntax is flagged for manuscript owner review.

Native export attributes passed all eight ABI v3 tests, the Rust syntax suite and the frontend and AST comparisons. The Rust and Vesper export readers agreed on 139 inputs. The foreign library fixture produced identical objects, interfaces and Rust bindings before and after switching to a formatted attribute. A generated Rust binding linked the native object and called the exported generic instance with 42. Both Vesper export packages passed source checks, and the site and 282-page PDF passed publication checks. The export syntax is flagged for manuscript owner review.

The Stage 2 seed runner returned 42 for a named rest that omitted a nested copy field. It rejected unknown fields, omitted linear fields, and a field with a copy qualifier and a linear payload. The rebuilt site and 282-page PDF passed publication checks. The Stage 2 rest-pattern rules are flagged for manuscript owner review.

The standalone Stage 2 compiler selected a named model through a generic call, restored canonical dispatch after the scope, and distinguished equal and unequal values through `@derive(Eq)`. An explicitly typed generic struct also passed Wasm probes for derived equality, ordering, and hashing. The updated seed rebuilt byte-for-byte, and the site and 282-page PDF passed publication checks. The Stage 2 model-scope wording is flagged for manuscript owner review.

The standalone Stage 2 Wasm probe verified that a canonical associated type makes `255 +% 3` wrap to 2 as a `u8`, while a scoped model makes the same expression return 258 as a `u64`. It also exercised unqualified projection in the local binding. The seed rebuilt byte-for-byte, and the updated site and 282-page PDF passed publication checks. The Stage 2 projection wording is flagged for manuscript owner review.

The model-method probe verified that a named model resolves the associated type in its return signature and local annotations through its own binding. The canonical method still used its own `u8` result. The updated site and 282-page PDF passed publication checks. The model-method projection wording is flagged for manuscript owner review.

Transparent type aliases matched between the Rust and Vesper ASTs and survived the word-format crossing. The host JIT and the refreshed Stage 2 seed returned 42 for nested aliases and an imported alias that uses a private type alias in its definition. Stage 2 rejected cycles, incorrect arity, and duplicate parameters. Its seed rebuilt byte-for-byte, and the site and 282-page PDF passed publication checks. The alias grammar is flagged for manuscript owner review.

The standalone Stage 2 Wasm probe returned 42 after reading escaped byte literals through immutable bindings, checked access, and a source helper with a shared slice parameter. The updated site and 282-page PDF passed publication checks. The Stage 2 read-only byte-string rules are flagged for manuscript owner review.

The schema code-generation addition compiled with Typst 0.15.1. A local Python/PyMuPDF check, adapted from the earlier publication verifier for the current 44-chapter structure, checked 290 pages, 364 bookmarks, 753 links, 196 code blocks and eight embedded font subsets, with no layout errors. The Aspect publication check was not run in this environment. The new section is flagged for manuscript owner review.

The standalone Stage 2 Wasm probe returned 42 for a generic call with an implicit shared sequence view and an exclusive argument from a separate field. Stage 2 rejected an exclusive conversion, overlapping arguments, and an exclusive sub-slice of the viewed sequence. The refreshed seed rebuilt byte-for-byte, and the site and 290-page PDF passed publication checks. The call-loan wording is flagged for manuscript owner review.

The Stage 2 borrowed-rest probe returned 42 after inspecting a copy field and then consuming the original object with its omitted linear field intact. Stage 2 rejected the same rest on an owned binding that shadowed the borrowed parameter. The refreshed seed rebuilt byte-for-byte, and the site and 290-page PDF passed publication checks. The borrowed-rest wording is flagged for manuscript owner review.

All 16 host array tests passed. The host and standalone Stage 2 probes returned 42 for a local constant length and for a nested array whose length came from another module. The Stage 2 regression rejected unknown and noninteger lengths and a nested array over the element limit. The refreshed seed rebuilt byte-for-byte, and the site and 290-page PDF passed publication checks. The symbolic array-length rules are flagged for manuscript owner review.
