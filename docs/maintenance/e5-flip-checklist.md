# E5 flip checklist: `//:vesper_shipped` becomes the Rust-free `vesper`

Tracking issue #3912 (E5 of `/mnt/project-files/stage2-deletion/hybrid-deletion-plan-2026-11-28.md`), prep claim #6629. This file is the list of every file and rule the default switch changes. The draft flip pull request carries it as its body and ticks it. Nothing here is flipped until the owner approves.

## 0. The switch

`//:shipped_vesper` (BUILD.bazel) is a string flag, `hybrid` by default or `stage2`. `--config=shipped_stage2` (.bazelrc) sets it. With it, `//:vesper_shipped_unix` and `//:vesper_shipped_windows` copy `//:vesper_shipped_stage2` (`shipped-stage2/vesper`) instead of the hybrid, so every target that depends on `//:vesper_shipped` runs the Stage 2-built `@vesper/cli`:

```sh
bazel build --config=shipped_stage2 //:vesper_shipped
bazel test --config=shipped_stage2 //crates/vesper-cli-tests/...
```

The flip is the default in two places: the flag's `build_setting_default` in BUILD.bazel (`_SHIPPED_STAGE2`) and the `manual` tag of `:vesper_shipped_stage2`.

## 1. Preconditions (owned by other lanes, not by the flip)

Taken from `stage2-deletion/ship-blockers-2026-12-08.md`; re-measure before relying on a line.

- [ ] `.vsys` packages in the Stage 2 host: `check`, `run`, `jit`, `emit` of a package that uses `@vesper-std/fs`, `env`, `process` or `hash` (#6504). Today `vesper check packages/vesper-cli` says "not yet".
- [ ] `crates/vesper-cli-tests` (82 files) against the Stage 2 binary with a recorded pass/fail table (#6602).
- [ ] The E5 speed gate has a recorded ABBA number (#6615, `scripts/ci/flip-gate/vesper-shipped.json`). Speed is recorded, not enforced (AGENTS.md). The `build packages/vesper-cli` workload links the static `libvesper_cranelift_sys` that `packages/vesper-cranelift` declares, so both sides pass `--link-search bazel-bin/crates/vesper-cranelift-sys` (the gate builds `//crates/vesper-cranelift-sys:vesper-cranelift-sys-static` first, #6762); without it the link fails with "cannot find -lvesper_cranelift_sys" on either vesper. A first ABBA of the `check` commands showed Stage 2 answering "not yet" for both packages, so no speed number exists until those checks pass.
- [ ] Engines that still answer "not yet": `test` (#6606), `doc`, `lint`, `forge`, `verify --extract`, `ebpf check --load`, `lsp`, `sim-host`, `tool-facts`, the script entry (`vesper SCRIPT.ves`, `--sandbox`).
- [ ] Build targets and flags: `--target bpf` (#6565), `wasm32-wasip2` (#6590), freestanding triples (#6601), `--codegen verified` (#6558), `--verify*`, `--tee`, `--no-ast-opt`/`--no-ir-opt`.
- [ ] Windows: the Vesper-built `vesper.exe` links and runs (#6595). Linux ships first; macOS and Windows may trail.
- [ ] Checker declines that make `check` and `run` say "not yet" for valid programs (#6558, #6580).
- [ ] Install story decided by the owner (section 3, docs).

## 2. Build rules and artifacts

- [ ] `BUILD.bazel`: flag default `_SHIPPED_HYBRID` to `_SHIPPED_STAGE2`; drop `tags = ["manual"]` from `vesper_shipped_stage2`; update the comments above `_HYBRID`, `shipped_vesper` and `vesper_shipped_stage2`.
- [ ] `BUILD.bazel` `vesperw_shipped_windows` (`:bin/vesperw`, the Rust windowed launcher): needs a Vesper-built counterpart, or is removed with the Windows `vesperw` convention, owner's call.
- [ ] `BUILD.bazel` `vesper_shipped.data` (`_TOOLS`, 20 Rust `vesper-<tool>` binaries from `crates/vesper-tools` plus `vesper-script-sandbox`): stay in the bundle until the tools are ported (#2925) and `tool-facts` exists in Vesper. They call `vesper tool-facts`, which the Rust-free CLI does not answer yet.
- [ ] `tools/bazel/stage2_shipped.bzl`: the module docstring says "This manual target"; update it. The action needs 15 GiB (`STAGE2_SHIPPED_MEMORY_MB`) and about 48 minutes, inside BuildBuddy's one-hour cap with about 11 minutes of headroom.
- [ ] `tools/bazel/BUILD.bazel` line 48 comment ("//:vesper_shipped links every one of those objects") and the `stage2_default_objects` flag: after the flip `//:vesper_shipped` links no port objects, so the flag no longer shapes it. Decide whether the flag can go at E6.

## 3. Tests and automation that run `//:vesper_shipped`

Follow the BUILD change with no edit of their own, but check each only uses commands the Stage 2 CLI answers:

- [ ] `.aspect/lib/bazel_exec.axl` (`VESPER = "//:vesper_shipped"`, and the comment above it).
- [ ] `.aspect/native-cli-test.axl`, `.aspect/format-proof-test.axl`, `.aspect/loom-protocol-acceptance.axl`, `.aspect/bazel-cli-test.axl`: fixtures name the label; no change expected.
- [ ] `.aspect/port-regression-test.axl` drives `build --verify-policy`/`--verify-realtime`, which are "not yet" in the Rust-free CLI: gated on the `--verify*` lane.
- [ ] `.aspect/native-verifier-acceptance.axl`, `.aspect/native-verifier-sugar.axl`: use `bazel-bin/vesper-cli.wasm` (Stage 2 already); check which commands they run.
- [ ] `crates/vesper-cli-tests/BUILD.bazel` (`extra_test_path_binaries`, tag `hybrid_tests`, the comments that say it links the hybrid driver) and `src/lib.rs`/`tests/support/mod.rs` doc comments: the tests run `$VESPER`, else the Cargo-built hybrid, else `vesper` on PATH. Update the prose; keep the Cargo-hybrid fallback until E6.
- [ ] `crates/vesper-oracles/BUILD.bazel`: `extra_test_path_binaries = ["//:bin/vesper"]` (Rust compiler) to `//:vesper_shipped`.
- [ ] `.github/workflows/linux-checks.yml`: the "Hybrid driver tests" check (tag `hybrid_tests`, a 4 vCPU / 16 GB runner, 6 hours) and the acceptance checks (`BAZEL_FLAGS` with `--//tools/bazel:stage2_default_objects=false`) build `//:vesper_shipped`; with Stage 2 they wait on a 48-minute build, so plan the prebuilt-artifact path or raise the cap, and update the comments at lines ~435 and ~653.
- [ ] `.aspect/flip-gate.axl` and `scripts/ci/flip-gate/vesper-shipped.json`: the `rust` side is `bazel-bin/shipped/vesper`, which becomes Stage 2 after the flip. Re-point the `rust` side at the hybrid (`--//:shipped_vesper=hybrid`, or `//crates/vesper-hybrid:bin/vesper-hybrid`) so the ABBA keeps a reference; record the number in the flip PR body and `.aspect/rust-census.axl` STATUS, keep one speed follow-up issue open.
- [ ] `.aspect/shipped-differential.axl`: reference vs candidate paths are arguments; no change.
- [ ] `.aspect/default-cli.axl`: checks the Cargo dependency graph of `vesper` and `vesper-hybrid` for `wasmtime`, `wasmtime-wasi`, `vesper-loom-sandbox`. After the flip the shipped CLI is not a Cargo crate; replace the check with the `@vesper/cli` capability ceiling (what `@vesper/cli` may link) or keep it for the reference until E6. `.aspect/native-cli-test.axl` tests it (`_TREE_PACKAGES`).

## 4. Workflows

- [ ] `.aspect/shipped-compiler.axl`, `.aspect/shipped-compiler-test.axl`, `.github/actions/shipped-compiler/action.yml`: build the hybrid with Cargo (about 45 minutes) and export `$VESPER`/`$VESPER_BIN`. Switch to the Stage 2 artifact (a `bazel build --config=shipped_stage2 //:vesper_shipped` install, cache key over `packages/**`, `crates/vesper-cranelift-sys/**`, `bootstrap/**`, `tools/**`). Used by `.github/workflows/logos-sweep.yml`; `website.yml` does not use it today (it builds a pinned plain-Rust compiler, TODO issue 4921).
- [ ] `.github/workflows/logos-sweep.yml`: path filters and the comment about a 45-minute cold build.
- [ ] `.github/workflows/hybrid.yml` (+ `.aspect/hybrid.axl`, `scripts/windows/test-hybrid-cli.ps1`): the reference workflow. Stays until E6, but must stop being the shipped-compiler check; rename its description from "the shipped compiler".
- [ ] `.github/workflows/platforms.yml`, `.github/workflows/native-checks.yml`: macOS and Windows run `aspect ci native-*` tasks through `//:vesper_shipped`; they need a Stage 2 build on those hosts (Windows #6595, #5635, #5481; macOS #5467, plan `macos/plan-2026-12-02.md`). Never start Platforms by hand (AGENTS.md).
- [ ] `.github/workflows/platform-release.yml` (`require-release-linux`, `attest-release-validation`): the release candidate it attests must be the Stage 2 binary.
- [ ] `.github/workflows/bootstrap-stage2.yml`: still builds the hybrid driver for the port and hybrid tests; stays until E6.

## 5. Windows scripts

- [ ] `scripts/windows/test-hybrid-cli.ps1`, `scripts/windows/test-native-executables.ps1`, `scripts/windows/bootstrap-stage2.ps1`: use the Cargo-built hybrid; point the shipped checks at the Vesper-built `vesper.exe` (#6595).

## 6. Docs

- [ ] `README.md` lines 29 to 37: "build `vesper-hybrid --features gated-default`" and "This `vesper` is the compiler hybrid".
- [ ] `docs/bazel.md` (the `shipped_stage2` paragraph added here; "Native Windows builds do not link yet"), `docs/ci-platforms.md` (lines ~122 to 135 "Hybrid compiler", ~218 to 250 "Hybrid driver tests", the `stage2_default_objects` paragraph), `docs/maintenance/rust-exit-plan.md`.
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
