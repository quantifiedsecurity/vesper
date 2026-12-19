# @vesper/cranelift-native

The Vesper native backend's builder API: the function builder, optimization edits, machine lowering, module declarations and object serialization, with no Rust and no Cranelift. It keeps the Cranelift instruction and call vocabulary, so the same emitters can target it or the Cranelift shim (`@vesper/cranelift`, `crates/vesper-cranelift-sys`). The implementation in `src/api.ves` uses Vesper values and the encoders in `@vesper/native-backend`.

SH7 is the qualification of this backend against the Cranelift reference path. Switching a product to it requires both the SH7 differential and a separate dependency audit. Passing an individual builder test only establishes coverage of its inputs.

## Calling both backends

Shared emitters can call methods on `Module` and `Builder` to let the compiler select the receiver borrow. For example, write `m.import_function(inout b, func)` and `b.current_block()`. The Cranelift component needs an exclusive borrow for these operations. The native implementation reads the module when importing a function and reads the builder when looking up the current block.

The same convention applies to `m.import_function_colocated(inout b, func, colocated)`, `m.get_function(in name)`, `m.get_data(in name)`, `m.function_at(index)`, `m.data_at(index)`, `m.function_linkage(func)`, `m.data_linkage(data)` and `m.function_signature(func)`. The free functions keep the same names. The native free functions take that receiver with `in`; the component's free functions take it with `inout`.

## Build a candidate

Run `aspect bootstrap sh7` in a checkout with the pinned Stage 2 seed, the receipt checker component and `wac` on PATH. The `WAC` variable can select an installed executable. The task stages sources in `target/sh7`, builds three generations of Stage 2, checks that B and C are byte-identical, then uses B to build both builders and the WASI CLI. The CLI's only composition input is the receipt checker.

The staging task rewrites imports, effects, loaned builder hooks, batching and publication in a private copy so that the independent reference remains buildable. It excludes the VCL system declarations, Wasm host calls and WIT bindings. The receipt checker uses shared ABI staging. Inspect the copy with `aspect bootstrap sh7 -- stage`. A fresh staging run replaces the packages and crates in that directory. Keep the staged tree and the generated components together during testing. Use `stage-check` for a second source snapshot in `target/sh7-check`.

The self-host check also uses generation B to compile a memory64 test that reads unaligned slices across the inline length limit. Replay it with `aspect ci check-wide-views -- target/sh7/stage2-b.wasm`. Compiler-sized checkpoints can exceed one GiB during bounds hoisting.

To debug one product, pass `self`, `port`, `exe` or `cli` after `--`. The single-product commands use generation A. They do not qualify the fixed point. Wasmtime is the default runtime. A serial Wasmi host can execute the supported uncomposed commands, but cannot execute the composed CLI.

## Compare against the reference

Set these variables to absolute paths before running `aspect ci flip-gate -- sh7-backend`.

| Variable | Input |
| --- | --- |
| `VESPER_PORT_BUILDER` | `target/sh7/vesper-port-builder.wasm` |
| `VESPER_EXE_BUILDER` | `target/sh7/vesper-exe-builder.wasm` |
| `VESPER_STAGE2_CLI` | `target/sh7/vesper-cli.wasm` |
| `VESPER_PORT_COMPILER` | Independent reference compiler |
| `VESPER_PUBLISHED_STAGE2` | Published native Stage 2 CLI for three-way package JIT comparisons |
| `VESPER_SCRIPT_SANDBOX_HOST` | Script sandbox host |
| `VESPER_LEAN` | Lean 4.35.0 |
| `WASMTIME_BIN` | Pinned Wasmtime executable |

The native CLI comparison runs before port acceptance. It publishes the executable under `target/flip-gate` only after the comparisons pass. On Linux, keep symbols in both the compiler and its generated Fibonacci executable for the artifact audit before timing. Inspect `target/flip-gate/sh7-coverage.tsv` for per-library reasons. An interrupted report is incomplete. The exact test requires the complete Stage 2 list and rejects sharding, skipping, precompiled builders and fallback.

For a direct build of the native executable, run `aspect bootstrap sh7 -- native` after building the executable component. The task stages current sources, runs the production phased emitter and host linker, and invokes `target/sh7/vesper --version`. Set `VESPER_EXE_BUILDER` to select a different raw SH7 executable component. This diagnostic build does not publish a gate result.

For the package JIT corpus run `aspect ci sh7-jit -- CANDIDATE PUBLISHED_STAGE2 RUST_REFERENCE`. The candidate can be the native executable or the raw WASI component. The full gate requires both. The command compares entry values and rejected inputs across optimizer settings. The candidate evaluates checked IR in process. It uses `@vesper/run-host` for checked foreign calls on supported native hosts. The WASI and Windows implementations decline native library calls. Those refusals count as differences when the reference supports a call. A crash of the published CLI (a signal exit) is not a difference when the candidate and the Rust reference agree; a crash of the candidate or of the Rust reference fails.

## Release checks

The SH7 gate compares behavior. Run `aspect ci check-cranelift-dependencies` and `aspect ci check-cranelift-bazel` to check the remaining dependency paths. The regression checks permit the recorded remaining paths. Require `aspect ci check-cranelift-retirement` and `aspect ci check-cranelift-artifact -- PATH` on the shipped products before declaring retirement. Cross-object inspection cannot substitute for executing the supported targets.
