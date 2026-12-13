# E5 flip checklist: `//:vesper_shipped` becomes the Rust-free `vesper`

Tracking issue #3912 (E5 of `/mnt/project-files/stage2-deletion/hybrid-deletion-plan-2026-11-28.md`), prep claim #6629. This file is the list of every file and rule the default switch changes. The draft flip pull request carries it as its body and ticks it. This pull request is the flip; it stays a draft until the owner approves and section 1 is green for Linux.

## 0. The switch

`//:shipped_vesper` (BUILD.bazel) is a string flag, `stage2` by default since this flip, or `hybrid`. `--config=shipped_hybrid` and `--config=shipped_stage2` (.bazelrc) set it. `//:vesper_shipped_unix` and `//:vesper_shipped_windows` copy `//:vesper_shipped_stage2` (`shipped-stage2/vesper`) or the hybrid accordingly:

```sh
bazel build --config=shipped_hybrid //:vesper_shipped
bazel test --config=shipped_hybrid //crates/vesper-cli-tests/...
```

To revert the flip, set `build_setting_default` back to `_SHIPPED_HYBRID`.

## 1. Preconditions (owned by other lanes, not by the flip)

Taken from `stage2-deletion/ship-blockers-2026-12-08.md`; re-measure before relying on a line.

- [ ] `.vsys` packages in the Stage 2 host: `check`, `run`, `jit`, `emit` of a package that uses `@vesper-std/fs`, `env`, `process` or `hash` (#6504). Partly landed 2026-12-08: `.vsys` libraries run in the Vesper evaluator over a dlopen host (#6674), `.vsys` programs build for every supported target (#6668). Not re-measured: `vesper check packages/vesper-cli` and `jit` of a `.vsys` package (the E5 ABBA workload `check packages/vesper-driver` needs it).
- [ ] `crates/vesper-cli-tests` (82 files) against the Stage 2 binary with a recorded pass/fail table (#6602).
- [ ] The E5 speed gate has a recorded ABBA number (#6615, `scripts/ci/flip-gate/vesper-shipped.json`). Speed is recorded, not enforced (AGENTS.md). The `build packages/vesper-cli` workload links the static `libvesper_cranelift_sys` that `packages/vesper-cranelift` declares, so both sides pass `--link-search bazel-bin/crates/vesper-cranelift-sys` (the gate builds `//crates/vesper-cranelift-sys:vesper-cranelift-sys-static` first, #6762); without it the link fails with "cannot find -lvesper_cranelift_sys" on either vesper. A first ABBA of the `check` commands showed Stage 2 answering "not yet" for both packages, so no speed number exists until those checks pass.
- [ ] Engines that still answer "not yet": `test` (#6606), `doc`, `forge`, `ebpf check --load`, `lsp`, `sim-host`, the script entry (`vesper SCRIPT.ves`, `--sandbox`). Landed 2026-12-08: `verify --extract` (#6711), `lint` in part (#6684, #6710, #6731, of #6616; re-check what it still declines), `tool-facts` publish (#6640) and chroma/shot (#6694; bench, fuzz-serve, top, lint kinds not re-checked), `vesper-tee` as a Vesper package (#6696).
- [ ] Build targets and flags: `--target bpf` (#6565), `wasm32-wasip2` (#6590), freestanding triples (#6601), `--codegen verified` (#6558, slice D1 landed in #6605), `--verify*`, `--no-ast-opt`/`--no-ir-opt`. `--tee` is routed (#6642).
- [x] Windows & macOS: the Vesper-built `vesper.exe` / `vesper` links and runs (#6595). Evidence workflows landed: `windows-vesper-cli.yml` (#6596; CI gate waits on it, #6681) and `macos-vesper-cli.yml` (#6709): a Linux job builds the target object with the Stage 2 exe builder, the host job links and runs it. Verified green receipts on `main`: Windows run [`48738945195`](https://github.com/robot-head/vesper/actions/runs/48738945195) (2026-12-11, SHA `b2819076`) and macOS run [`48745289176`](https://github.com/robot-head/vesper/actions/runs/48745289176) (2026-12-11, SHA `e967d702`). Note: the 2026-12-13 pre-Wave-41 scheduled runs (`49083276078` Windows, `49087231346` macOS, SHA `3069dafb`) failed in `stage2-cli-object`; fresher post-Wave-41 runs are pending. Linux ships first; macOS and Windows may trail.
- [ ] Checker declines that make `check` and `run` say "not yet" for valid programs (#6558, #6580).
- [ ] Install story decided by the owner (section 3, docs).

## 2. Build rules and artifacts

- [x] `BUILD.bazel`: flag default `_SHIPPED_HYBRID` to `_SHIPPED_STAGE2`; `vesper_shipped_stage2` keeps `tags = ["manual"]` (it only keeps wildcard builds from compiling it; `//:vesper_shipped` depends on it); update the comments above `_HYBRID`, `shipped_vesper` and `vesper_shipped_stage2`.
- [x] `BUILD.bazel` `vesperw_shipped_windows`: removed (#7031); `//:vesper_shipped` on Windows no longer bundles `vesperw.exe`. A Vesper-built launcher is #7036.
- [ ] `BUILD.bazel` `vesper_shipped.data` (`_TOOLS`, 20 Rust `vesper-<tool>` binaries from `crates/vesper-tools` plus `vesper-script-sandbox`): stay in the bundle until the tools are ported (#2925) and `tool-facts` exists in Vesper. They call `vesper tool-facts`, which the Rust-free CLI does not answer yet.
- [x] `tools/bazel/stage2_shipped.bzl`: the module docstring said "This manual target" succeeds only after the linker works; updated. The action needs 15 GiB (`STAGE2_SHIPPED_MEMORY_MB`) and about 48 minutes, inside BuildBuddy's one-hour cap with about 11 minutes of headroom.
- [ ] `tools/bazel/BUILD.bazel` line 48 comment ("//:vesper_shipped links every one of those objects") and the `stage2_default_objects` flag: after the flip `//:vesper_shipped` links no port objects, so the flag no longer shapes it. Decide whether the flag can go at E6.

## 3. Tests and automation that run `//:vesper_shipped`

Follow the BUILD change with no edit of their own, but check each only uses commands the Stage 2 CLI answers:

- [ ] `.aspect/lib/bazel_exec.axl` (`VESPER = "//:vesper_shipped"`, and the comment above it).
- [ ] `.aspect/native-cli-test.axl`, `.aspect/format-proof-test.axl`, `.aspect/loom-protocol-acceptance.axl`, `.aspect/bazel-cli-test.axl`: fixtures name the label; no change expected.
- [ ] `.aspect/port-regression-test.axl` drives `build --verify-policy`/`--verify-realtime`, which are "not yet" in the Rust-free CLI: gated on the `--verify*` lane.
- [ ] `.aspect/native-verifier-acceptance.axl`, `.aspect/native-verifier-sugar.axl`: use `bazel-bin/vesper-cli.wasm` (Stage 2 already); check which commands they run.
- [ ] `crates/vesper-cli-tests/BUILD.bazel` (`extra_test_path_binaries`, tag `hybrid_tests`, the comments that say it links the hybrid driver) and `src/lib.rs`/`tests/support/mod.rs` doc comments: the tests run `$VESPER`, else the Cargo-built hybrid, else `vesper` on PATH. Update the prose; keep the Cargo-hybrid fallback until E6.
- [x] `crates/vesper-oracles/BUILD.bazel`: already `//:vesper_shipped` on main (#6717, #6643); the merge here took main's side.
- [ ] `.github/workflows/linux-checks.yml`: the "Hybrid driver tests" check (tag `hybrid_tests`, a 4 vCPU / 16 GB runner, 6 hours) and the acceptance checks (`BAZEL_FLAGS` with `--//tools/bazel:stage2_default_objects=false`) build `//:vesper_shipped`; with Stage 2 they wait on a 48-minute build, so plan the prebuilt-artifact path or raise the cap, and update the comments at lines ~435 and ~653.
- [ ] `.aspect/flip-gate.axl` and `scripts/ci/flip-gate/vesper-shipped.json` (config landed, first real ABBA run left): since `crates/vesper-hybrid` is deleted on `main` and `//:vesper_shipped` is Stage 2 (`bazel-bin/shipped/vesper`), the `rust` side builds and invokes the root Rust compiler (`target/release/vesper`), while the `vesper` side invokes `bazel-bin/shipped/vesper`; record the ABBA numbers in the flip PR body and `.aspect/rust-census.axl` STATUS, and keep one speed follow-up issue open.
- [ ] `.aspect/shipped-differential.axl`: reference vs candidate paths are arguments; no change.
- [x] `.aspect/default-cli.axl`: deleted with its test in `.aspect/native-cli-test.axl` and the two workflow steps (#7031): the shipped CLI is not a Cargo crate, so there is no graph to check; its capability ceiling is the `@vesper/cli` package.

## 4. Workflows

- [ ] `.aspect/shipped-compiler.axl`, `.aspect/shipped-compiler-test.axl`, `.github/actions/shipped-compiler/action.yml`: build the hybrid with Cargo (about 45 minutes) and export `$VESPER`/`$VESPER_BIN`. Switch to the Stage 2 artifact (a `bazel build --config=shipped_stage2 //:vesper_shipped` install, cache key over `packages/**`, `crates/vesper-cranelift-sys/**`, `bootstrap/**`, `tools/**`). Used by `.github/workflows/logos-sweep.yml`; `website.yml` does not use it today (it builds a pinned plain-Rust compiler, TODO issue 4921).
- [ ] `.github/workflows/logos-sweep.yml`: path filters and the comment about a 45-minute cold build.
- [ ] `.github/workflows/hybrid.yml` (+ `.aspect/hybrid.axl`, `scripts/windows/test-hybrid-cli.ps1`): the reference workflow. Stays until E6, but must stop being the shipped-compiler check; rename its description from "the shipped compiler".
- [ ] `.github/workflows/platforms.yml`, `.github/workflows/native-checks.yml`: macOS and Windows run `aspect ci native-*` tasks through `//:vesper_shipped`; they need a Stage 2 build on those hosts (Windows #6595, #5635, #5481; macOS #5467, plan `macos/plan-2026-12-02.md`). Never start Platforms by hand (AGENTS.md).
- [ ] `.github/workflows/platform-release.yml` (`require-release-linux`, `attest-release-validation`): the release candidate it attests must be the Stage 2 binary.
- [ ] `.github/workflows/bootstrap-stage2.yml`: still builds the hybrid driver for the port and hybrid tests; stays until E6.

## 5. Windows scripts

- [ ] `scripts/windows/test-hybrid-cli.ps1`, `scripts/windows/test-native-executables.ps1`, `scripts/windows/bootstrap-stage2.ps1`: use the Cargo-built hybrid (`link-vesper-exe.ps1` and `test-native-executables.ps1` now also run the Vesper-linked `vesper.exe` for `windows-vesper-cli.yml`); point the shipped checks at the Vesper-built `vesper.exe` (#6595).

## 6. Docs

- [x] `README.md` build section: says `vesper` is `@vesper/cli`, the hybrid is the reference.
- [ ] `docs/bazel.md` (the `shipped_hybrid` paragraph is done; "Native Windows builds do not link yet" is not), `docs/ci-platforms.md` (lines ~122 to 135 "Hybrid compiler", ~218 to 250 "Hybrid driver tests", the `stage2_default_objects` paragraph), `docs/maintenance/rust-exit-plan.md`.
- [ ] `website/README.md`, `website/index.html`, `website/VALIDATION.md`, `website/docs/part-5.md` (lines 168 and 180 say "shipped hybrid compiler"). Never edit `docs/manuscript/` without flagging it for owner review.
- [ ] `.aspect/rust-census.axl` STATUS lines for the flipped surface. Never edit `docs/maintenance/rust-census.md` in the flip PR (it refreshes in a standalone pull request via `aspect maintenance rust-census`).
- [ ] An install story: there is no installer or release-asset script; install is "build with Bazel or Cargo". The owner decides the first one (Bazel target or release artifact).

## 7. Stays until E6 (do not touch in the flip)

`crates/vesper-hybrid` and its tests, `//:bin/vesper` and the port-compiler references (`VESPER_PORT_COMPILER`, `VESPER_DEFAULT_COMPILER`, `VESPER_COMPILER`, port-harness `COMPILER_ENV`, cli_front `VESPER`), the seeds' BUILD files that name `//:bin/vesper`, `.aspect/hybrid-merge-check.axl`, `src/`, `website/wasm` (the tour, #2978).

## 8. Order of the flip pull request

1. Preconditions (section 1) green for Linux.
2. Flag default and `manual` tag (section 2).
3. Sections 3 to 6 edits in one draft pull request from a fresh `origin/main` branch, ticked here.
4. `aspect ci flip-gate` for `vesper-shipped` run once by a maintainer (never start Platforms by hand); ABBA recorded.
5. Owner approves; the merge captain merges.
