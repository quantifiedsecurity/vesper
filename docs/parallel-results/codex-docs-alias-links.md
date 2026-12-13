# Stage 2 documentation for #595, #6617 and #1338

The shared command in `@vesper/cli-engine-commands` calls
`@vesper/doc-engine` directly. The native and WASI builds use the same
checker, package walker and `@vesper/doc` renderers. `@vesper/cli-commands`
handles evidence and the content-addressed store. The default switch
(#7444) builds on #7368 and was tested against `origin/main` at
`1362c02d5`.

## Using the Stage 2 CLI

Build `//:vesper_shipped` and use `bazel-bin/shipped/vesper`. The Cargo
driver passes `doc` and `proof-audit --store` arguments, streams and exit
status to this executable. Standalone audits without `--store` and their
help text still come from the Cargo compiler.
It also supports an explicit `VESPER_SHIPPED` path or a sibling
`vesper-stage2` binary. If the executable is missing, the driver prints
the build command. It never retries a declined input in the Rust checker.

- `vesper doc PACKAGE --json` checks the files and produces a package-wide
  search index. `--search NAME` matches a substring of a qualified path,
  ignoring ASCII case. Exact names and evidence determine the ranking.
- `vesper doc FILE --json --query QUERY.json` reads a structural contract.
  `--search 'in Point.{x} -> u64'` filters by types, modes, passing
  conventions, projections and effects. Repeated type parameters must have
  consistent instantiations. Search checks canonical implementations and
  their bounds recursively. Explicit models never witness implicit bounds.
  An effect ceiling can instantiate a row variable with its residual effects.
- `vesper doc PACKAGE --baseline OLD_PACKAGE --json` compares the two
  packages' public interfaces with the compiler's semver rules. Both
  directories need a Loom.toml with the same package name. The release
  decision and required bump appear under `semver` and on the bundle
  overview. A rejected bump is a comparison result. An invalid interface
  or package mismatch fails the command.
- `vesper doc PACKAGE --bundle NEW_DIR` writes the overview, pages, offline
  signature search and JSON index. The search page embeds data as escaped
  JSON and authorizes its bundled script by SHA-256. It needs no server.
  Names can refer to local declarations, imported items and module aliases,
  file stems (`[fees::charge]`) or paths (`[accounts::math::increment]`).
  Unknown and ambiguous links report source byte spans.
- `--wire LAYOUTS.json` adds nested Bridge field spans, little-endian record
  bytes and SVG rulers to file documentation. Linear state diagrams
  distinguish consuming and inout transitions. Reachability only means
  that some path reaches discharge. Mode tables enumerate accepted and
  rejected argument modes. The package summary lists declared effects,
  open rows, common badges and effects outside the manifest ceiling.
- Place `Funs.lean` and `Specs.lean` at the package root. Contents appear as
  escaped expandable source on the overview and checked pages. The renderer
  never executes this text.
- `vesper proof-audit Specs --root BUILD --theorem Ledger.charge_eq --store DIR --json`
  prints the JSON report and publishes accepted evidence to Loom CAS.
  Save stdout verbatim. `vesper doc PACKAGE --json --proof-audit REPORT
  --olean-store DIR` uses those bytes to derive the certificate keys.
  An existing report can also be published with `vesper doc store-olean
  --proof-audit REPORT --root BUILD --store DIR --json`. Use `default` for
  the normal user store. Bundle downloads come from the verified snapshot.
- Write `@proof(Ledger.charge_eq)` on a separate doc line above a declaration.
  All anchors must resolve to accepted kernel-replayed evidence. A theorem
  using policy-approved axioms earns an audited badge. A theorem with no
  axioms earns a proved badge. Methods use their own documentation. The
  report supplier and Lean toolchain are trusted. A content hash establishes
  byte identity and cannot establish provenance or implementation correctness.

## Analysis and limits

The footprint pass tracks parameter identities through local copies, shadowing,
projections and direct calls in one checked module. A bounded worklist propagates
the strongest use per path across recursive call edges. Copying an aggregate
reads its parent path. Changes to the copy do not write back to the source.
Heatmaps keep declared access separate from the inferred uses.

The reader snapshots bounded, portable paths and skips nested packages.
Packages with imports or version comparisons use the compiler's package
assembler, module bindings and merged check. Path dependencies contribute
to checking. The documented root supplies pages and exports. The command
does not download registry dependencies. Source sets without imports or
a comparison retain file-level checking and a shared declaration catalog.

`--wcsd-stack [--target TRIPLE]` uses the Cranelift host and shared backend
prologue decoders. It lowers each closed entry through the checked native
backend, checks emitted call sites, relocations and frame sizes, and
computes the longest reachable path. The compiler never runs the function.
It reports an unavailable reason for unsupported bodies, generic definitions,
cycles or unsupported prologues. On the
three-function Realtime chain the measured x86-64 path was 48 bytes and
the AArch64 path was 32 bytes. The suite also checks conditional calls,
a signed operation, a struct parameter, `impl` and `model` receivers,
a closed `Fail` row and an unhandled effect. The WASI host can supply a
default triple through `VESPER_CRANELIFT_HOST`.

## Verification

Use `aspect acceptance check-doc-stage2 -- --binary STAGE2` for native
execution. For a full WASI CLI, compose the Cranelift and receipt-checker
components with `wac plug` and use `--wasm COMPONENT` or
`--trusted-precompiled LOCAL_CWASM` with Wasmtime. Optional arguments
follow the runtime selector in this order.

- `--replay LEAN NATIVE_STAGE2_PROOF_CLI NATIVE_REFERENCE` builds the
  supplied Lean modules, replays the kernel audit, compares the audit
  bytes, exchanges CAS objects, compares downloads with the actual
  .olean files and rejects same-size corruption.
- Use a pre-switch Rust executable for `NATIVE_REFERENCE`, for example
  one built from `1362c02d5`. The comparison guard rejects the new Cargo
  wrapper to keep the two sides independent.
- `--compare NATIVE_REFERENCE` replays all three documentation families
  of `cli_front` and its `doc` option cases against a current native
  build, including generated syntax errors. The task fails on a decline,
  exit mismatch or any difference in stdout or stderr.

Both full `packages/vesper-cli` builds passed the acceptance task with
`--compare` and `--replay`. The WASI build ran with both real host components
under Wasmtime 51.0.1 (2m 47s). The Linux x86-64 executable built with
`vesper-port-build --stage2-exe` and linked against `libvesper_cranelift_sys.a`
passed in 2m 37s. Its default-target WCSD JSON for the Realtime chain
matched the native reference byte for byte. The release Cargo driver
automatically found its sibling `vesper-stage2` and passed both
`--compare` and `--replay` in 2m 28s. That run used the Cargo driver
for both `proof-audit --store` and `doc`.

Each runtime matched all 2,286 current-source cases. These include the
original 990 matches and 184 declines, the generated negative inputs and
six CLI option cases.

| Family | Matches | Declines | Differences |
| --- | ---: | ---: | ---: |
| helper-doc-json | 68 | 0 | 0 |
| doc-json | 1,106 | 0 | 0 |
| doc | 1,106 | 0 | 0 |
| doc options | 6 | 0 | 0 |

The table covers the existing standalone corpus and CLI options. Outside
that corpus, `crates/vesper-doc/examples/package` now reports the package
version and `lean_sources` and describes the expanded analysis in its
limitations. The search index for `tests/fixtures/doc_stage2/signatures.ves`
now includes the row-polymorphic `idle` function. The linked package
fixture resolves cross-file references the pre-switch CLI rejected.

The WASI comparison against recorded answers also matched all 2,286 cases.
The CLI gate now requires an answer for every `doc` case, including all
helpers in both output formats.
Two records for `examples/native-pulse/ticket_tally.ves` had become stale.
The field shorthand introduced in `f7a8f9830` shortened the file by 15
bytes. The previous source reproduces both old BLAKE3 hashes. Rust and
Stage 2 emitted identical answers for the current file. The JSON changed
only in the source lengths and the end offset of `main`. Commit
`d1c76def4` updates those two hashes.

A regression outside the corpus changes the ledger's `deposit` to write
`tx.id` through `inout tx.{total}`. Both checkers now report `E0304`
and identify the complete invalid projection. Neither command publishes
documentation for the invalid input. The accepted field update and the
linear leak and double-use errors
(`E0302` and `E0303`) are covered in the acceptance task.

Lean 4.35.0 replayed `Ledger.charge_eq` with two constants and no axioms.
The Linux run used the same full Stage 2 executable for `proof-audit`
and `doc`. Its audit report and the native reference report were
byte-identical. A native Stage 2 CLI ran `proof-audit` for the WASI
acceptance run since the WASI guest cannot start Lean. Documentation
linked both `Funs.olean` and `Specs.olean` from both stores. The synthetic
fixture separately tests audit policy and byte binding. The portable
writer uses exclusive creation and byte checks. Concurrent maintenance
and repair remain the native store's responsibility.

`aspect ci flip-gate -- doc` passed against the release build with
`RUSTFLAGS='-C target-cpu=native'`. All nine non-benchmark tests in
`self_host_doc` passed. The renderer differential found zero differences.
The render workload measured a Vesper/Rust ABBA ratio of 0.89×
[0.82×, 0.93×] over 12 pairs on this shared Linux x86-64 worker.
This gate covers the renderers. The renderer differential constructs
its single-file inputs directly from Rust library APIs, independently of
the CLI being tested.

`aspect ci doc-command-gate -- RUST_REFERENCE NATIVE_STAGE2` runs the
native link tests, repeats the 2,286-case comparison and measures whole
commands including process startup. Both runs passed with zero differences.
Each cell shows the median Vesper/Rust ratio and interval for 30 ABBA pairs
on the same shared Linux x86-64 worker. The second run followed the builds
while a single compiler test was running. All inputs are relative to
`crates/vesper-doc/examples/`.

| Input | During compiler builds | After compiler builds |
| --- | ---: | ---: |
| `api.ves` HTML | 1.31× [1.06×, 1.43×] | 1.00× [0.99×, 1.00×] |
| `api.ves --json` | 1.10× [0.82×, 1.29×] | 0.99× [0.99×, 1.00×] |
| `package --json` | 1.08× [0.99×, 1.18×] | 0.99× [0.99×, 1.00×] |

The package timing includes the new metadata described above. These small
examples include process and harness overhead. Issue #7444 tracks
performance on larger packages and the variation under load.

The Rust library passed all 66 tests in `cargo +1.100.0 test --locked -p vesper-doc`.
The Cargo driver's `doc_cli` suite passed all nine tests in debug and release
mode, including the recursive dispatch check. With no Stage 2 executable
present the driver exited with code 1 and printed the build command.

All 23 documentation cases across `codex_cli`, `codex_footprints_cli`,
`codex_rest_cli`, `doc_cli` and `doc_links_cli` in `vesper-cli-tests`
passed on Linux both directly and through the Cargo driver. These include
the badge from an actual kernel replay. The other 22 passed on WASI too.
Unrelated lint and doctest cases were excluded. The native binary also
passed all 49 commands in `aspect acceptance check-doc-links`.

The release compiler passed 136 tests in four shared compiler suites.
`self_host_backend_checks` passed five, `self_host_check_lower_input`
passed five, `self_host_checked_diagnostics` passed 124 and
`self_host_codegen_calls` passed two. The default test selection skipped
two timing tests and `optimized_package_agrees`. The latter reported zero
differences in 28 runs during initial qualification.

The native checks ran on Linux x86-64. The AArch64 stack tests inspected
cross-compiled machine code. Windows and macOS execution and the full
workspace test suite were outside this run.

The offline script passed `node --check`. Its SHA-256 matched the embedded
content security policy. Running the matcher in V8 against the embedded
indices for signatures, bounded conformances and imports gave the same
paths, links, scores, exact matches, badges and substitutions as the CLI
for 13 queries. All 12 returned links had matching destination anchors.
This was a script and HTML check without a graphical browser.

`vesper fmt --check` passed for all 72 touched Vesper files. Stage 2
`vesper lint FILE --json` reported no findings (7 checked, 65 partial).
Rustfmt and Clippy with `-D warnings` passed on the changed Rust targets
using Rust 1.100.0.
Both `aspect maintenance bazel sync-loom-files -- --check` and
`aspect maintenance bazel sync-build-files -- --check` passed.
`aspect ci check-automation-policy -- --base origin/main` passed.
