# Building with Bazel

Bazel builds the bootstrap, the shipped `vesper`, the Vesper packages and the
Rust crates under `crates/`, and CI runs its tests, Clippy and rustfmt
through it. For Rust, `Cargo.toml` and `Cargo.lock` are the single source of
truth for dependencies: Bazel reads them through
[rules_rs](https://github.com/hermeticbuild/rules_rs), so there is no second
dependency list to keep in sync.

## Everyday commands

Install [Bazelisk](https://github.com/bazelbuild/bazelisk) as `bazel`; it
downloads the Bazel version pinned in `.bazelversion`. Bazel also downloads
the Rust toolchain (pinned in `MODULE.bazel`) and the C/C++ toolchain, so no
local `rustup` or system compiler is needed.

```sh
bazel build //:vesper_shipped && bazel-bin/shipped/vesper --help
bazel test //crates/vesper-oracles/...            # one crate, with its lints
bazel test --test_tag_filters=rustfmt //...       # formatting only
bazel test --test_tag_filters=clippy //...        # Clippy only
bazel run @rules_rust//:rustfmt                   # reformat every Rust target
```

`//:vesper_shipped` is the Stage 2-built `@vesper/cli` with its tools and the
receipt checker beside it. `//:vesper_shipped_compiler` is the same compiler
without the tools; it builds the tools and the port objects. Every compiler
stage (the Stage 2 bootstrap, the port and executable builders, the WASI
command and the CLI) is built from the packages in the working tree with the
Vesper backend, `@vesper/cranelift-native`.

```sh
bazel build //:vesper_shipped_compiler
bazel build //:port_builder //:exe_builder //:cli_wasm
aspect ci check-sh7-compiler
```

Each action receives its package inputs. The raw builders run under the
pinned Wasmtime CLI. Only the WASI command has the receipt checker composed
into it. Port actions fail if the raw builder declines under
`VESPER_STAGE2_BACKEND=sh7`. `aspect ci check-sh7-compiler` verifies that no
stage reaches a Cranelift package.

### Checking that the compiler still builds

`//:vesper_shipped_compiler` takes more than an hour to build, and its native
build refuses some definitions that `vesper check` accepts. This check finds
them in about 15 minutes, using about 12 GiB of memory on 4 cores:

```sh
aspect ci check-native-build
```

It builds `//:exe_builder` and runs its `refusals` phase over
`packages/vesper-cli`. It fails with the builder's own messages: a program the
front end or the library IR pipeline declines (such as a type with no native
layout), and every definition with no body plan. `--target` checks another
triple and `--package` another executable package.

The run also fails when the builder needs more than 13 GiB of memory
(`_MEMORY_LIMIT_GIB` in `.aspect/native-refusals.axl`), with Wasmtime's
`forcing trap when growing memory` in the output. This catches a change that
makes compiling the package need much more memory before it lands. Raise the
limit when the growth is intended. The limit covers the front end, the library
IR pipeline and planning, not the code generation steps of the shipped build.

The phase plans without optimization and makes no code, which has two limits:

- It is stricter than the shipped build in places: indexing a slice or
  `get` on a sequence can plan only with optimization. Write such a definition
  with `try_get` or a loop over the elements.
- It does not see what only optimization or code emission finds, such as a
  failing optimization pass or a branch out of range.

Tests that run Lean use `VESPER_LEAN` when it is set. Give it the real binary
(`VESPER_LEAN=$(elan which lean) bazel test //...`), because Bazel runs tests
with a temporary `HOME` where the elan proxy cannot find its toolchains.

CI runs the Windows checks with Cargo, not Bazel. Bazel on Windows first asks
you to accept the
[Visual Studio license](https://visualstudio.microsoft.com/license-terms) with
`common --repo_env=BAZEL_MSVC_RUNTIME_VISUAL_STUDIO_EULA=1` in `user.bazelrc`.

`tools/bazel/llvm-msvc-host.patch` changes the `llvm` module so that C and C++
targets can be analyzed on a Windows host that targets MSVC: without it, the
toolchain depends on a tool that it compiles itself. On such a host, `clang-cl`
takes every assembly action, so a MASM (`.asm`) source in a C or C++ target
does not assemble. The workspace has none.

`tools/bazel/rules_rust-msvc-linker.patch` links MSVC Rust with `lld-link`
where the C toolchain's linker is `clang-cl`, which does not read the
`link.exe` arguments that `rustc` writes.

On Windows the Stage 2 driver links the shipped compiler and tools with the
installed Visual Studio (C++ x64 tools), not a toolchain that Bazel downloads.
`//:vesper_shipped` leaves out `vesper-anvil`, `vesper-bench`, `vesper-fetch`
and `vesper-shot` there.

### Continuation workers on real hardware

On Linux x86-64 with io_uring enabled, run
`aspect acceptance test-fission-hardware`. The checkout filesystem must
support `O_TMPFILE` and `O_DIRECT`. Install `cc` on `PATH`. The task builds the
standalone CLI, compiles the three continuation examples to Wasm components and checks
that each returns 42. It then runs the continuation-fission suite in
`tests/vesper/continuation_fission` on every engine.

### Profiling the standalone semantic checker

On Linux with GNU `nm` and `cmp`, run
`aspect bootstrap check-profile -- packages/vesper-native-lib 420`.
The package and sampling deadline in seconds are optional and default to the
values shown. The task builds `//:cli_wasm` and verifies that the compiler's
symbol map belongs to a byte-identical CLI core; this setup time is outside
the sampling deadline. Increase the deadline to 2400 seconds to capture later
passes and the final checker result on large graphs.

The task writes the check's JSON to stdout and a summary to stderr. It enables
`VESPER_DECLINE_WHY` so a checker decline includes the reason. Each ten-second
window shows the innermost function common to all samples, the most frequent
leaf functions (self), and the most frequent functions on some stacks
(inclusive). Inclusive counts overlap, and recursive calls count once per
sample. Unmapped leaves include host calls and code outside the CLI core. A
sampling timeout returns 124 and leaves the semantic result unknown; a
completed check returns the check's exit code. For ownership call and move
declines, the profiler includes the enclosing function, byte range in the
joined source and expression text.

`aspect acceptance test-native-lib-check` is the pass/fail regression test.
It requires the standalone CLI to exit successfully with an empty diagnostic
array within the default 420-second guest budget, excluding build time.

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

Adding a test file, an example, a dependency or a feature to a crate needs no
Bazel change.

### Adding a new crate

Add it to `[workspace].members`, then run

```sh
aspect maintenance bazel sync-build-files
```

which writes the crate's one-line `BUILD.bazel`. Bazel stops with the same
instruction if a member has none, and CI checks it too.

### Adding or changing a Loom package

Edit `Loom.toml` for local package dependencies, `.vsys` libraries and native
objects. After adding, moving or editing a manifest, regenerate the build
files; the check form reports stale generated files.

```sh
aspect maintenance bazel sync-loom-files
aspect maintenance bazel sync-loom-files -- --check
```

Commit the generated `BUILD.bazel` and `BUCK` files and the generated Bazel
indexes. The generator covers `packages/` and the Loom sources of the crates.
Both Bazel and Buck2 expose `//packages/<directory>:package` with its source
files, platform variants, declared native inputs and transitive package
inputs. The Bazel port and Stage 2 rules compile from these inputs.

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
- `test_target_compatible_with`: platform constraints for one test.
- `test_timeouts`: a Bazel timeout per target, for example `"long"` (900 s).
  Unlisted tests keep their size's default.
- `test_env_inherit`: environment variables passed to one test only. Avoid
  global `--test_env` entries for inputs that one test uses, because they
  change every test's cache key.
- `integration_compile_data`, `test_data_by_target` and `test_path_binaries`:
  narrow the compile-time and runtime inputs of individual targets.

### How tests see their environment

Tests run through a small launcher (`tools/bazel/test_launcher`) that does
what `cargo test` does: it starts the test in its package directory and puts
the package's binaries on `PATH`. In integration tests:

- `env!("CARGO_MANIFEST_DIR")` is `.` (the package directory, which is the
  working directory), so paths relative to it work as under Cargo.
- `env!("CARGO_BIN_EXE_<name>")` is the bare binary name, found on `PATH`,
  even after `Command::current_dir`.
- Bazel's sandbox contains only declared inputs, so a test that reads files
  outside its crate must list them in `extra_test_data`.

rules_rs rejects compiled outputs that embed the absolute build directory, so
library code must not keep `env!("CARGO_MANIFEST_DIR")` or `env!("OUT_DIR")`
values at run time.

## Testing in a cloud session

Cloud sessions and other small machines (4 CPUs, about 15.7 GiB of RAM, no
swap) build and test with `--config=cloud`. Without it Bazel ignores the
`resources:memory:*` tags and runs as many heavy tests at once as there are
CPUs, until the kernel kills one, or the Bazel server itself.

Once per session, install Bazelisk as `bazel`, fetch the Stage 2 seed and seed
Bazel's repository cache:

```sh
mkdir -p ~/bin && curl -fsSL -o ~/bin/bazel \
  https://github.com/bazelbuild/bazelisk/releases/download/v1.25.0/bazelisk-linux-amd64
chmod +x ~/bin/bazel && export PATH=~/bin:$PATH
aspect ci fetch-stage2-seed
aspect maintenance bazel seed-github-archives
```

A cloud session's egress proxy refuses GitHub source archives
(`github.com/<owner>/<repo>/archive/...`). `--config=cloud` fetches them from
mirror.bazel.build (`tools/bazel/cloud-downloader.cfg`), and
`seed-github-archives` rebuilds the ones the mirror lacks from Git with
`git archive`, which gives GitHub's exact bytes, and files them in the
repository cache. Bazel still checks every archive against the hash its
module pins. Pass targets (`-- //crates/vesper-oracles/...`) to check only their
downloads; the default is `//...`.

Every configuration also reads `tools/bazel/downloader.cfg`, which tries
mirror.bazel.build's copy of musl before musl.libc.org. `.bazelrc` scales the
HTTP timeouts by 3 and allows 8 download retries.

`--config=cloud` gives local actions 4 CPUs and 11,264 MiB and leaves the rest
to the Bazel server and the session. Tests reserve what their
`resources:memory:*` tag says, or 3,072 MiB untagged, so heavy tests wait for
each other; a test that reserves more than the budget runs alone. Add
`--config=ci_opt` for optimized test binaries:

```sh
bazel test --config=cloud //crates/vesper-oracles/...
bazel test --config=cloud --config=ci_opt //crates/vesper-codegen-verified/...
```

### Which checks to run locally

Before pushing, run the parts of each Linux check that the change can affect.
These runs add to the CI checks; they do not replace them. On 4 CPUs with no
remote cache, run targets, not `//...`:

| Changed paths | Run locally | Linux check |
| --- | --- | --- |
| a crate `crates/<name>/` | `bazel test --config=cloud //crates/<name>/...` (its tests, Clippy and rustfmt) and the crates that depend on it (`bazel query 'rdeps(//..., //crates/<name>)'`) | Test all targets |
| Vesper sources | `vesper fmt --check`, `aspect acceptance test-lint`, and the package's own tests (`vesper test <package>`) | Native and acceptance scripts |
| `.aspect/`, acceptance fixtures, CLI output | the matching `aspect acceptance test-<name>` tasks and `aspect ci check-automation-policy -- --base origin/main` | Native and acceptance scripts |
| Lean-facing paths (`.aspect/lean-replay-scope.axl`) | `aspect ci check-lean-models`; the Lean replays (`aspect ci test-lean-replay`) need Lean and several 6 GiB slots, so run one target at a time | Lean replay, Lean replay 2 |
| `Cargo.toml`, `Cargo.lock`, new crates | `aspect maintenance bazel sync-build-files -- --check` and the crates whose dependencies changed | Test all targets |

`AGENTS.md` lists the formatting and lint commands every pull request needs.

## CI configurations

The Linux checks run on GitHub-hosted runners (see
[CI platform lanes](ci-platforms.md)). They use BuildBuddy's remote cache when
the repository secret `BUILDBUDDY_API_KEY` is set
(`.github/actions/bazel`), and a GitHub Actions disk cache otherwise.

`.bazelrc` configurations:

| Config | Effect |
| --- | --- |
| `ci` | CI output settings and `--keep_going` |
| `gha` | Resource-based local test scheduling for a GitHub-hosted runner: 4 CPUs and 11,264 MiB, nothing remote |
| `gha_all` | Fewer parallel jobs, for `Test all targets`, which builds every optimized binary |
| `ci_opt` | Optimized Rust builds with debug assertions and overflow checks on |
| `cloud` | Resource-based local scheduling and mirrored GitHub archives for 4 CPU / 15.7 GiB machines |
| `ci_tests` | Resource-based local test scheduling for an 8 CPU / 28 GB machine |
| `buildbuddy` | BuildBuddy remote cache and build event upload |
| `rbe` | Also execute every action on BuildBuddy's Linux executors |
| `rbe_build` | Remote builds and audited tests, other Rust tests local |
| `stage2-ports` | Every port object tries the Stage 2 port builder first |

The `buildbuddy` config writes remote RPC diagnostics to
`bazel-remote-grpc.log` and compact execution diagnostics to
`execution_log.binpb.zst`. Git ignores both files, and package input globs
exclude them. To use BuildBuddy locally, put your API key in `user.bazelrc`
(Git ignores it):

```
common --config=buildbuddy
common --remote_header=x-buildbuddy-api-key=<your key>
```

Under `rbe_build`, Rust test wrappers and doctests default to
`no-remote-exec`; `remote_tests` in `vesper_crate()` opts audited tests into
remote execution. Lean, QEMU, system-tool and other unaudited tests run
locally.

Tests reserve memory through `resources:memory:*` tags. These are scheduling
estimates, not enforced limits. With `--local_test_jobs=0` Bazel uses the
estimates; a positive test-count limit bypasses them. The Lean replay checks
override the budget with `VESPER_REPLAY_LOCAL_RESOURCES` and split the
replays with `VESPER_REPLAY_PART`.

Regression checks for environment scope and compiler inputs:

```sh
bazel test //:bazel_ci_tests //tools/bazel/tests:all
```

## Not committed

`MODULE.bazel.lock` is ignored by Git: rules_rs records facts about
`Cargo.lock` there, and Bazel regenerates it locally.
