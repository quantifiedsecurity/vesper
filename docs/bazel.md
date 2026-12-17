# Building with Bazel

All CI builds, tests, Clippy and rustfmt checks run through Bazel. Cargo still
works locally, and `Cargo.toml`/`Cargo.lock` remain the single source of truth
for dependencies: Bazel reads them directly through
[rules_rs](https://github.com/hermeticbuild/rules_rs), so there is no second
dependency list to keep in sync.

## Everyday commands

Install [Bazelisk](https://github.com/bazelbuild/bazelisk) as `bazel`; it
downloads the Bazel version pinned in `.bazelversion`. The Rust toolchain
(pinned in `MODULE.bazel`) and the C/C++ toolchain are downloaded by Bazel, so
no local `rustup` or system compiler is needed.

```sh
bazel test //...                                  # everything CI checks
bazel test //crates/vesper-core/...               # one crate, with its lints
bazel test //:test/lint_cli                       # one integration test
bazel test --test_tag_filters=rustfmt //...       # formatting only
bazel test --test_tag_filters=clippy //...        # Clippy only
bazel build //:vesper_shipped && bazel-bin/shipped/vesper --help
bazel run @rules_rust//:rustfmt                   # reformat every Rust target
```

`//:vesper_shipped` is the Rust-free `@vesper/cli` that Stage 2 builds
(`//:vesper_shipped_stage2`, about an hour and 15 GiB). Every compiler stage
(the Stage 2 bootstrap, the port and executable builders, the WASI command
and the CLI) is built from the packages in the working tree with the Vesper
backend, `@vesper/cranelift-native` (#2216). No stage composes a Cranelift
component or links a Cranelift archive, and the Cranelift shim crates are
not inputs of any of them.

```sh
bazel build //:vesper_shipped_compiler
bazel build //:port_builder //:exe_builder //:cli_wasm
aspect ci check-sh7-compiler
```

Each action receives its package inputs. The raw builders run under the pinned
Wasmtime CLI. Only the WASI command needs the receipt checker composed into it.
The native executable has no Cranelift archive on its link line. Port actions
fail if the raw builder declines under `VESPER_STAGE2_BACKEND=sh7`, which the
Stage 2 builder and executable tests set. The graph check
(`aspect ci check-sh7-compiler`) verifies that no stage reaches a Cranelift
package. Workspace dependency audits and the behavioral flip gate run
separately.

The checklist of what the default switch changes is
[e5-flip-checklist.md](maintenance/e5-flip-checklist.md).

Native Windows builds do not link yet: the hermetic toolchain links MSVC
binaries through `clang-cl`, and rustc passes it `link.exe`-style arguments
(rules_rs 0.2.4 with llvm 0.8.26). Use Cargo on Windows for now; CI does the
same. Bazel first asks you to accept the
[Visual Studio license](https://visualstudio.microsoft.com/license-terms) with
`common --repo_env=BAZEL_MSVC_RUNTIME_VISUAL_STUDIO_EULA=1` in `user.bazelrc`.

Tests that run Lean use `VESPER_LEAN` when it is set; give it the real binary
(`VESPER_LEAN=$(elan which lean) bazel test //...`), because Bazel runs tests
with a temporary `HOME` where the elan proxy cannot find its toolchains.

### Continuation workers on real hardware

On Linux x86-64 with io_uring enabled, run
`aspect acceptance test-fission-hardware`. The checkout filesystem must
support `O_TMPFILE` and `O_DIRECT`. Install `cc` on PATH. Put Bitwuzla
on PATH or set `BITWUZLA` to its absolute path. The task builds the standalone
CLI, compiles all three continuation examples to Wasm components and checks
that each returns 42. It then runs the continuation-fission suite in
`tests/vesper/continuation_fission` on every engine.

### Profiling the standalone semantic checker

On Linux with GNU `nm` and `cmp`, run
`aspect bootstrap check-profile -- packages/vesper-native-lib 420`.
The package and sampling deadline in seconds are optional and default to
the values shown. The task builds `//:cli_wasm` and verifies that the
compiler's symbol map belongs to a byte-identical CLI core. This setup
time is outside the sampling deadline. Increase the deadline to 2400
seconds to capture later passes and the final checker result on large graphs.

The task writes the check's JSON to stdout and a summary to stderr.
It enables `VESPER_DECLINE_WHY` so a checker decline includes the reason.
Each ten-second window shows the innermost function common to all samples,
the most frequent leaf functions (self), and the most frequent functions
on some stacks (inclusive). Inclusive counts overlap. Recursive calls
count once per sample. Unmapped leaves include host calls and code outside
the CLI core. A sampling timeout returns 124 and leaves the semantic
result unknown. A completed check returns the check's exit code.

Run `aspect acceptance test-native-lib-check` for a pass/fail regression
test. It requires the standalone CLI to exit successfully with an empty
diagnostic array within the default 420-second guest budget. Build time is
excluded. For ownership call and move declines, the profiler includes the
enclosing function, byte range in the joined source and expression text.

## How targets are derived from Cargo

Every Cargo workspace member has a `BUILD.bazel` that calls `vesper_crate()`
(`tools/bazel/defs.bzl`). A module extension (`tools/bazel/cargo_workspace.bzl`)
runs `cargo metadata --no-deps` and records each member's targets: library,
binaries, integration tests, examples and build script, with their entry
points, editions and required features. rules_rs supplies the resolved
dependencies and features of each member, including path dependencies on
other members. `vesper_crate()` declares, per package:

| Target | Cargo equivalent |
| --- | --- |
| `:<dir>` | the library (`<dir>` is the member's directory name) |
| `:<dir>_unit_test`, `:<dir>_doc_test` | `cargo test --lib`, `cargo test --doc` |
| `:bin/<name>`, `:bin/<name>_unit_test` | each binary and its unit tests |
| `:test/<name>` | each file in `tests/` |
| `:example/<name>` | each example (built, as `cargo test` does) |
| `:clippy`, `:rustfmt` | `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` |

So adding a test file, an example, a dependency or a feature to a crate needs no
Bazel change.

### Adding a new crate

Add it to `[workspace].members` as usual, then run

```sh
aspect maintenance bazel sync-build-files
```

which writes the crate's one-line `BUILD.bazel`. Bazel stops with the same
instruction if a member has none, and CI checks it too.

### Adding or changing a Loom package

Edit `Loom.toml` for local package dependencies, `.vsys` libraries and native
objects. After adding, moving or editing a manifest, run the regeneration
command. The check form reports stale generated files.

```sh
aspect maintenance bazel sync-loom-files
aspect maintenance bazel sync-loom-files -- --check
```

Commit the generated `BUILD.bazel` and `BUCK` files and the generated Bazel
indexes. The generator covers `packages/` and the Loom sources of Rust ports
and hybrid modules. Both engines expose `//packages/<directory>:package` with
its source files, platform variants, declared native inputs and transitive
package inputs. The Bazel port and Stage 2 rules use these inputs for compilation.
Buck2 can query and build the package input targets directly.

```sh
bazel build //packages/vesper-std/fs:package
buck2 build //packages/vesper-std/fs:package
```

### When a crate needs more than the default

Edit the crate's `BUILD.bazel` (see existing ones for examples):

- `extra_compile_data` / `extra_test_data`: files outside the crate directory
  that `include_str!`/`include_bytes!` or tests read, for example
  `["//packages/vesper-loom-trust:files"]` or `["//:lean"]`. Every package
  exports its files as `:files`; the root package also has `//:examples` and
  `//:lean`.
- `build_script_data` / `build_script_env`: inputs of `build.rs`.
- `copy_test_cwd`: tests that must see regular files instead of runfiles
  symlinks (Lean's `--root`, code that rejects symlinked inputs).
- `test_tags`: extra tags per test, for example `no-remote-exec`.
- `test_target_compatible_with`: platform constraints for one test, for
  example to skip `//:test/proof_audit_cli` on macOS, where it is too slow.
- `test_timeouts`: a Bazel timeout per target, for example `"long"` (900s)
  for `//:test/format_proof_cli`, whose real Lean audits run serially. Unlisted
  tests keep their size's default; this setting does not skip any test.

### GTK builds on Linux

On Linux, `//crates/vesper-aura-gtk` enables the crate's `gtk` feature and
builds GTK 4's X11 backend and its native dependencies from pinned Bazel
Central Registry sources. The sys crates use those C libraries directly,
with their `pkg-config` build scripts disabled. macOS and Windows keep the
portable helpers without the GTK feature.

To build and test native linking without host GTK development packages:

```sh
bazel test //crates/vesper-aura-gtk:vesper-aura-gtk_unit_test
```

The Cargo/Xvfb workflow still tests widgets and accessibility against the
distribution's GTK. Cargo builds with `--features gtk` continue to require
system GTK development libraries; the hermetic dependency wiring is in
`MODULE.bazel`.

### How tests see their environment

Tests run through a small launcher (`tools/bazel/test_launcher`) that does
what `cargo test` does: it starts the test in its package directory and puts
the package's binaries on `PATH`. Consequently, in integration tests:

- `env!("CARGO_MANIFEST_DIR")` is `.` (the package directory, which is the
  working directory), so paths relative to it work as under Cargo.
- `env!("CARGO_BIN_EXE_<name>")` is the bare binary name, found on `PATH`,
  even after `Command::current_dir`.
- Bazel's sandbox only contains declared inputs, so a test that reads files
  outside its crate must list them in `extra_test_data`.

rules_rs also rejects compiled outputs that embed the absolute build
directory, so library code must not keep `env!("CARGO_MANIFEST_DIR")` or
`env!("OUT_DIR")` values at run time.

## Testing in a cloud session

Claude cloud sessions (and other small machines: 4 CPUs, about 15.7 GiB of RAM,
no swap) build and test with `--config=cloud`. Without it Bazel ignores the
`resources:memory:*` tags in `BUILD.bazel` and runs as many heavy tests at
once as there are CPUs, until the kernel kills one, or the Bazel server
itself.

Once per session, install Bazelisk as `bazel`, fetch the Stage 2 seed and
seed Bazel's repository cache:

```sh
mkdir -p ~/bin && curl -fsSL -o ~/bin/bazel \
  https://github.com/bazelbuild/bazelisk/releases/download/v1.25.0/bazelisk-linux-amd64
chmod +x ~/bin/bazel && export PATH=~/bin:$PATH
aspect ci fetch-stage2-seed
aspect maintenance bazel seed-github-archives
```

The session's egress proxy refuses GitHub source archives
(`github.com/<owner>/<repo>/archive/...`). `--config=cloud` fetches them from
mirror.bazel.build (`tools/bazel/cloud-downloader.cfg`), and
`seed-github-archives` rebuilds the ones the mirror lacks (aws-lc and the GTK
stack's X11, ICU, expat, libtiff and libpng) from Git with `git archive`,
which gives GitHub's exact bytes, and files them in the repository cache. Bazel
still checks every archive against the hash its module pins. Pass targets
(`-- //crates/vesper-core/...`) to check only their downloads; the default is
`//...`, about two minutes on a fresh session.

Every configuration also reads `tools/bazel/downloader.cfg`. The hermetic LLVM
module fetches musl from one URL on musl.libc.org, which is slow and has timed
out Bazel's load phase in CI (#8284). The config tries mirror.bazel.build's
byte-identical copy first and falls back to the origin, and `.bazelrc` scales
the HTTP timeouts by 3 and allows 8 download retries.

`--config=cloud` gives local actions 4 CPUs and 11,264 MiB and leaves the rest
to the Bazel server (about 1.6 GiB), the session itself and the tags'
underestimates: at 12,288 MiB, two `test/self_host_swap_inputs` shards
(tagged 6,144 MiB, 6.8 GiB measured) ran together and the kernel killed one. Tests reserve what their
`resources:memory:*` tag says, or 3,072 MiB untagged, so heavy tests wait
for each other; one that reserves more than the budget, such as
`test/self_host_run`, runs alone. Combine it with `--config=ci_opt` for
anything that runs the corpus differentials, which are about 3.4 times slower
unoptimized:

```sh
bazel test --config=cloud //crates/vesper-core/...
bazel test --config=cloud --config=ci_opt //:test/self_host_front_end
```

### Which required checks to run locally

Before pushing, run the parts of each required check that the change can
affect. These local runs add to the required checks; they do not replace
them, and merging still waits for the checks `AGENTS.md` lists unless a
maintainer decides otherwise (for example during a BuildBuddy outage). With
no remote cache, a cold build of the root crate and its tests
takes a long time on 4 CPUs, so run targets, not `//...`:

| Changed paths | Run locally | Required check it stands in for |
| --- | --- | --- |
| any crate `crates/<name>/` | `bazel test --config=cloud //crates/<name>/...` (its tests, Clippy and rustfmt) and the crates that depend on it (`bazel query 'rdeps(//..., //crates/<name>)'`) | Test all targets |
| root crate `src/`, `tests/<name>.rs` | `bazel test --config=cloud --config=ci_opt //:test/<name>` for the tests touched, plus `//:vesper_unit_test`, `//:clippy`, `//:rustfmt` | Test all targets |
| `packages/vesper-<area>/` (a ported module) | `bazel test --config=cloud --config=ci_opt //:test/self_host_<area>` (and its `_jit`, `_pass`, ... siblings) | Self-host differentials (`self_host_part2` for `backend_checks`, `check*`; `self_host_part6` for `check_pact`, `check_effects`, `check_data`, `check_fip`, `checked_*`; `self_host_part3` for `ir_*`, `lean_extract`, `proof_*`, `stage2_*`, `verif*`; `self_host_part4` for `proof_lens`; `self_host_part5` for `lsp_*`, `native_*`, `place_ir*`) |
| codegen or backend packages (`bounds_hoist`, `codegen_*`, `ebpf_backend`, `ffi_*`, `freestanding`, `native_walk*`, `walk_state`, `wasm_backend`) | `bazel test --config=cloud --config=ci_opt //:test/self_host_<area>` | Self-host codegen differentials (`self_host_codegen2`, in "Self-host codegen differentials 2", for `bounds_hoist*`, `ebpf_backend`, `ffi_*`, `freestanding`, `wasm_backend`; `self_host_codegen3` for the `codegen_*` tests of `crates/vesper-codegen-swap-test`; `self_host_codegen4` for `native_walk*`, `walk_state`; the root package's `codegen_*` stay in the first) |
| `.aspect/`, acceptance fixtures, CLI output | the matching `aspect acceptance test-<name>` tasks (`aspect acceptance --help`) and `aspect ci check-automation-policy -- --base origin/main` | Native and acceptance scripts |
| Lean-facing paths (`.aspect/lean-replay-scope.axl`) | `aspect ci check-lean-models`; the Lean replays (`aspect ci test-lean-replay`) need Lean and several 6 GiB slots, so run one target at a time | Lean replay, Lean replay 2 |
| Windows-only code (`scripts/windows/`, `cfg(windows)` Rust) | nothing runs Windows here; `cargo check --target x86_64-pc-windows-msvc -p <crate>` type-checks pure-Rust crates when that target's standard library is installed | Windows (x86_64 MSVC) |
| `Cargo.toml`, `Cargo.lock`, new crates | `aspect maintenance bazel sync-build-files -- --check` and the crates whose dependencies changed | Test all targets |

Every pull request also needs `vesper fmt --check`, `rustfmt +1.100.0
--edition 2024 --check` and `cargo +1.100.0 clippy -D warnings` on what it
touches (`AGENTS.md`).

## CI

| Where | What |
| --- | --- |
| GitHub Actions (`.github/workflows/linux-checks.yml`) | Linux: `bazel test //...` (all tests, Clippy, rustfmt), Lean models, AArch64 QEMU checks, native executables, every acceptance script, on GitHub-hosted runners (`--config=gha`, #6781). Ran on BuildBuddy Workflows until #6781 |
| GitHub Actions (`.github/workflows/platforms.yml`) | macOS: `bazel test //...`, Lean models, acceptance scripts. Windows: `cargo clippy`, `cargo test`, Lean models (see above). BuildBuddy's hosted workflows are Linux-only |

The Linux jobs run on GitHub-hosted runners (4 vCPUs, 16 GB, about 30 GB of
freed disk and a swap file; `aspect ci prepare-runner`), and every action
executes there: BuildBuddy's hosted runners ran out of quota and its
self-hosted executors went offline (#6759), so `rbe` and `rbe_build` are no
longer used by CI. Each job installs Lean and QEMU where it needs them.

The GitHub lanes use BuildBuddy's remote cache when the repository secret
`BUILDBUDDY_API_KEY` is set (`.github/actions/bazel`), and fall back to a
GitHub Actions disk cache otherwise, for example on pull requests from forks.

`.bazelrc` configurations:

| Config | Effect |
| --- | --- |
| `ci` | CI output settings and `--keep_going` |
| `buildbuddy` | BuildBuddy remote cache and build event upload |
| `rbe` | also execute every action on BuildBuddy's Linux executors |
| `rbe_build` | remote builds and audited tests, other Rust tests local |
| `ci_tests` | resource-based local test scheduling for an 8 CPU / 28GB VM (the Lean replay step and `aspect ci test-lean-replay` still pass it, then override it with `VESPER_REPLAY_LOCAL_RESOURCES`) |
| `gha` | resource-based local test scheduling for a GitHub-hosted runner: 4 CPUs, 11 GiB, one test at a time past that; nothing remote (#6781) |
| `cloud` | resource-based local scheduling and mirrored GitHub archives for 4 CPU / 15.7 GiB cloud sessions (see "Testing in a cloud session") |
| `ci_opt` | optimized Rust builds with debug assertions and overflow checks on, for `Test all targets`, the three `Self-host ...` checks, `Stage 2 builder differentials` and the executables `Native and acceptance scripts` runs |

The `buildbuddy` config also writes remote RPC diagnostics to
`bazel-remote-grpc.log` and compact execution diagnostics to
`execution_log.binpb.zst`. Git ignores both files, and package input globs
exclude them. The pinned Bazel 9.3.1
supports the enabled remote cache chunking flag; BuildBuddy's
[content-defined chunking support](https://www.buildbuddy.io/blog/content-defined-chunking/)
uses SplitBlob/SpliceBlob for large artifacts. These settings apply when
`buildbuddy` is selected, including through `rbe` and `rbe_build`.

To use BuildBuddy locally, put your personal API key in `user.bazelrc` (git
ignores it):

```
common --config=buildbuddy
common --remote_header=x-buildbuddy-api-key=<your key>
```

## Not committed

`MODULE.bazel.lock` is git-ignored: rules_rs records facts about `Cargo.lock`
there, and concurrent lanes change `Cargo.lock` often, so a committed copy
would conflict constantly. Bazel regenerates it locally.

## Test throughput and cache keys

The Linux jobs use `--config=gha` (#6781): local tests share a four-CPU, 11,264 MiB
scheduling budget on the 4 CPU / 16 GB runner, and the remaining 5 GiB is for
Bazel (its server alone is about 5 GiB), downloads and the runner agent. The
Lean replay jobs pass `cpu=4 memory=11264` through `VESPER_REPLAY_LOCAL_RESOURCES`,
over `ci_tests`' defaults. `--local_test_jobs=0` lets Bazel use test resource
estimates; a positive test-count limit bypasses those estimates. Unclassified
tests reserve 3,072 MiB, and the large Lean replays and CLI audits reserve 9,216
MiB. A test that reserves more than the budget runs alone, and the swap file
`aspect ci prepare-runner` adds is what lets one that peaks past the runner's
16 GB finish. These are scheduling estimates, not enforced process memory
limits. The first GitHub runs must confirm each job's peak memory and duration
before the splits change; the `memory:` lines `aspect ci bazel-tests` prints
every 30 seconds name the processes that held it.

`rbe_build` allows remote test execution with a local fallback. Rust test
wrappers and doctests default to `no-remote-exec`. `remote_tests` in
`vesper_crate()` opts audited tests into remote execution; currently these are
the core, syntax and semver crates and the self-hosted frontend corpus. Lean,
QEMU, system-tool and other unaudited tests retain local execution. Lints use
their hermetic toolchains and can execute remotely.

The frontend corpus uses four Bazel shards. Each shard requests four CPUs and
5 GiB from BuildBuddy. Its four workers take the next available case as they
finish. Four-source blocks distribute JIT samples across shards. The global
corpus index still determines JIT sampling, preserving the exact set of
comparisons. Every shard checks the original whole-corpus coverage floors
using the seed and verifies the exact totals assigned to that shard. The fixed
edge-case suite runs on shard zero. Without Bazel's shard variables, Cargo
runs all cases and the fixed suite. Bazel requires a shard status file; the
test acknowledges it and rejects invalid shard configurations. For per-case
timings, use:

```sh
SELF_HOST_TRACE=1 bazel test --test_output=all //:test/self_host_front_end
```

Avoid global `--test_env` entries for inputs used by one test. In particular,
`test_env_inherit` passes the freshly prepared `VESPER_LOGOS42_ROOT` only to
`logos42_acceptance`. That target continues to replay its actual external
checker on every CI run; its random directory no longer invalidates every
other test's cache key. Do not replace it with a fixed path unless the checker
contents and tools also become declared inputs.

Library compilation defaults exclude integration tests, examples and benches;
integration compilation excludes other Cargo test entrypoints. Shared nested
Rust modules stay declared. Root compiler compilation lists only embedded
assets and models. The `*42` oracles in `crates/vesper-oracles` embed their
source identities through the root's `oracle_sources` filegroup, without
becoming compiler inputs. Integration-only
embedded fixtures use `integration_compile_data` and
`extra_integration_compile_data`. Runtime data remains separate;
`test_data_by_target` supplies a complete replacement for one target's runtime
inputs. `test_path_binaries` similarly narrows its runtime executables. The
frontend corpus uses these to avoid depending on unrelated docs and website
pages. The thirteen fixed proof packets also use a restricted runtime
filegroup containing their Lean sources, provenance, snapshot tool and
negative controls. Generated CI path files and the Bazel module lockfile are
excluded from package input globs.

Regression checks for environment scope and compiler inputs run with:

```sh
bazel test //:bazel_ci_tests //tools/bazel/tests:all
```

When evaluating changes, compare BuildBuddy test cache hits, total local test
time, frontend shard durations, peak VM memory and end-to-end check time.
Compilation cache hits alone do not measure test-cache reuse. Keep `//...`
coverage, proof budgets and negative controls enabled.
