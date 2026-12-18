# Cargo in CI and Aspect tasks (R13 prep, 2026-12-18)

Issue #8341. What still needs a Rust toolchain in `.github/` and `.aspect/`,
what dropped it in that pull request, and what each remaining use waits for.
Cargo itself goes last (R13 of the Rust-left survey), after the crates it
builds are gone or replayed.

## Dropped in #8341

| Where | What it installed | Why it was not needed |
| --- | --- | --- |
| `anvil.yml` | `dtolnay/rust-toolchain` | The shipped-compiler step ran `cargo build -p vesper-tools`, and that crate has no binary since #7765. `.aspect/shipped-compiler.axl` now only installs what Bazel built. |
| `actions/stage2-cli-object` | `rustup toolchain install`, `rust-cache` | Its steps are `prepare-runner`, `install-wasmtime`, Bazel, `sh7-bazel` and the exe builder under Wasmtime. Checked by running them with no `cargo`, `rustc` or `rustup` on `PATH`. The `cache-key` input went with it. |
| `macos-vesper-cli.yml` (link job) | `rustup toolchain install`, `rust-cache` | `link-stage2-cli` only runs the host `cc`. |
| `macos-vesper-cli.yml`, `windows-vesper-cli.yml`, `platforms.yml` (`stage2-objects`) | `RUSTUP_TOOLCHAIN`, `CARGO_*` variables | Only read by the steps above. |

`shipped-compiler.axl` also lacked `fuzz`, `migrate` and `refute` in its tool
list, so the shipped directory had no `vesper-fuzz`, `vesper-migrate` or
`vesper-refute`. They are in the list now (the Bazel aliases already existed).

`website.yml` and `scalable-vectors.yml` are not in that table: both run
`cargo` for real (see below).

## Workflows that still use cargo (14)

| Workflow | Cargo use | Waits for |
| --- | --- | --- |
| `aura-gtk.yml` | `fmt`, `clippy`, `test -p vesper-aura-gtk` | The GTK replacement (#7772) |
| `bootstrap-stage1.yml` | Pinned `rustup`, `test -p vesper-codegen-verified` (two-seed model) | `vesper-codegen-verified` is one of the four allowed Rust crates |
| `bootstrap-stage2.yml` | `test -p vesper-nexus`, `-p vesper-stage2-gate` | `stage2-gate` conversion (lane 4), nexus Vesper wasm host |
| `cranelift-replacements.yml` | `clippy -p vesper-nexus`, `test -p vesper-stage2-runner` | SH7 qualification (#7356) |
| `flux-kafka.yml` | `test -p vesper-flux` | Pure-Vesper Kafka |
| `gpu-compute.yml` | `fmt`, `clippy`, `test -p vesper-gpu-compute -p vesper-kinetic-gpu` | GPU crates replay or port |
| `ignis-vulkan.yml` | `test -p vesper-ignis-vulkan -p vesper-ignis-shader -p vesper-ignis` | Pure-Vesper Vulkan |
| `logos-sweep.yml` | `build -p vesper-oracles --bin logos42`, `install-logos-rust` | `vesper-oracles` is an allowed Rust crate |
| `native-handlers.yml` | `test -p vesper-fiber-abi` | Session runtime port (#8316) |
| `platforms.yml` | `test -p vesper-fiber-abi`, `-p vesper-pulse`, `-p vesper-pulse-rt`, `-p vesper-alloc`, `-p vesper-loom-tuf`, port shards | Session runtime port (#8316), loom-tuf replacement, alloc recording |
| `scalable-vectors.yml` | `test -p vesper-simd --test vvec` through `hardware-ci.axl` | Recording `vesper-simd` |
| `source-macros.yml` | `fmt --all`, `test -p vesper-forge -p vesper-syntax -p vesper-cli-tests`, `clippy` | Forge detach (#7776), `cli-tests` recording (lanes 1 to 3) |
| `stylus.yml` | `fmt --all`, `test -p vesper-cli-tests` | `cli-tests` recording |
| `website.yml` | `build` and `test -p vesper-fiber-abi` to compare park objects with the Lean inputs | Session runtime port (#8316) |

Workflows with no cargo: `linux-checks.yml`, `ci-gate.yml`,
`automation-policy.yml`, `platform-release.yml`, `windows-vesper-cli.yml`,
`anvil.yml`, `macos-vesper-cli.yml`. `linux-checks.yml` builds with Bazel's
hermetic toolchain.

## Aspect tasks that still call cargo, rustc or rustup

Grouped by what they wait for. A "toolchain query" only asks `rustc` for a host
triple or version.

- **Port harness** (`port-abi`, `port-divergent-features`, `port-harness-selection`,
  `port-special-checks`, `lib/port_checks`, `lib/cargo`, `platform-profile`):
  `cargo metadata` and `cargo test` over the workspace. They go when the port
  crates do (lane 5 and the #7820 deletions).
- **Crates that stay or wait on a port**: `benchmarks` (ABBA examples),
  `fixtures` (`vesper-oracles`), `hardware-ci` (`vesper-simd`), `ignis-shader`,
  `wgsl`, `manuscript` (fiber-abi objects), `native-verifier-refinements`,
  `scanner-vc-coverage`, `sh7-qualification`, `wasm-fixtures` (guest crates).
- **Logos** (`lean-ci` installs rustup, `logos-ci`, `logos-setup`, `logos-pins`,
  `logos-sweep`, `lib/logos-sources`): build the `vesper-oracles` kernel and driver.
- **Stage 0 and 1 bootstrap** (`bootstrap`): `cargo build` of
  `vesper-codegen-verified` and the `vesper` bin. Line 101 builds a
  `--bin vesper` that no longer exists; the task is only reachable through
  the pinned `rust-compiler-final` tag.
- **Cranelift audit** (`cranelift-dependencies`, `cranelift-replacements`):
  `cargo metadata` and `cargo tree`. They go with the last Cranelift crate.
- **Toolchain queries** (`sh7-jit`, `sh7-verifiers`: `rustc --print host-tuple`;
  `release-validation`: records the rustc version): `sh7-jit` and `sh7-verifiers`
  could use `host_target` from `lib/stage2_exe_builder.axl` instead, but SH7
  qualification (#7356) owns both and `sh7-jit` still compares against Rust.
- **Optional cargo** (`bazel-maintenance`, `interop-ci`): fall back to Bazel or
  skip when `cargo` is missing. `ci` has the `pulse` task, `cargo test -p
  vesper-pulse-seed`.
- **Test fixtures** (`hosted-sequence` runs `rustc` on a fixture,
  `lib/task-fixture` compiles `.aspect/fixtures/tool-launcher.rs`): replace the
  fixture source before removing `rustc`.

Not cargo despite the name: `anvil.axl` (`_cargo_debug` is a directory name),
`flip-gate.axl` (reads `CARGO_TARGET_DIR`), `automation-policy.axl` (fixture text).

## Aspect tasks that had never run in CI

Run on a Linux x86-64 box (4 cores, 15 GB, 24 GB swap, no `cargo` on `PATH`)
for #8341.

| Task | Result |
| --- | --- |
| `ci install-wasmtime`, `ci prepare-runner`, `bootstrap sh7-bazel`, `ci bundle-stage2-cli` | Pass. |
| `bazel build //:vesper-exe-builder.wasm` | Passes with no Rust toolchain on `PATH` (5 minutes cold). |
| `ci build-stage2-cli-object` for `packages/vesper-cli`, target `x86_64-unknown-linux-gnu`, with the precompile of #8340 | Passes in 85 minutes (the arm64 object takes 54 minutes in CI). The precompile step works: `vesper-exe-builder.cwasm` is 98 MB and every phase loads it. The second `generics` batch alone takes about an hour. |
| `ci link-stage2-cli` | Passes (5 s). The linked 208 MB `vesper` runs `--version`. A small package with C objects (`vesper-tool-cas`, BLAKE3) also links and runs. |
| `acceptance test-goldens` with `VESPER_GOLDEN_BINARY` set to that `vesper` | Runs, and found one stale mutant, fixed here (below). The other failures are the Stage 2 `vesper`, not the task. |

`test-goldens` on 18 replay packages with the linked `vesper`:

- 9 pass with every mutant caught, including `silicon` after the fix.
- `crates/vesper-silicon/replay` mutant `dma-aarch64-loop-runs-one-line-long`
  named `wrapping_sub(U64_MAX, line)`, which `dma.ves` has spelled
  `(U64_MAX -% line)` since #8203, so the task refused it ("`from` must occur
  exactly once"). `mutants.json` now matches the source and the mutant is caught.
- 7 packages fail because the Stage 2 `vesper test` answers "`vesper test` is not
  available in the Rust-free vesper yet" (the engine's `declined` run, #6606):
  `crates/vesper-kinetic/replay`, `crates/vesper-span/replay` (its `vesper check`
  also stops with "not yet in the Rust-free vesper (#2922)"),
  `packages/vesper-fusion-api`, `packages/vesper-serde`, `tests/goldens/fusion`,
  `tests/goldens/semver` and `tests/goldens/serde`. `vesper check` accepts
  `packages/vesper-serde` and `tests/goldens/semver`, so the test engine is what
  declines there.
- `tests/cli/recorded` fails on its first recorded rows (for example row 2:
  `define_function: unsupported signature or control flow (declined at check 5)`;
  row 23: `not yet in the Rust-free vesper (#2922)`). These are the
  expected-declines of the recorded CLI replay, not a task fault.

The `ci tests aspect-tasks` suite could not run here (it needs `lz4`); `ci tests
workflows` and `ci tests shipped-compiler` pass.
