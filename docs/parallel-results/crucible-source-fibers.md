# Checked source fibers on Crucible

Work for [#7371](https://github.com/robot-head/vesper/issues/7371) continues the source fiber work described in [#596](https://github.com/robot-head/vesper/issues/596). Verification used `codex/sim-mpk-migrate-7371` on top of `6a091156d`.

## Running a test

Build `vesper-sim` from `vesper-sim-session` and install it beside the compiler or on `PATH`. It uses the compiler's existing `sim-host` evaluator protocol. The file can define several zero-argument `test_*` functions or a single `main`. Use `--entry` to choose a function by name. A fiber succeeds by returning `()` or `true`. A false result or evaluator failure fails the test.

```text
vesper test --sim tests/fixtures/sim_fibers/cancel.ves --seed 42 --workers 3 --compare
vesper test --sim tests/fixtures/sim_fibers/cancel.ves --entry main --seed 42 --replay 0,0,0,1,1,1,0
```

The fixture intentionally fails. Task 1 checks its cancellation flag before task 0 cancels it. The second command reproduces that failure in seven steps. A task step is a zero-based ID. A clock advance is `tick:TASK:SEQUENCE` and an external completion is `io:TASK:SEQUENCE:CHOICE`. Sequence numbers count each kind of request from zero per task. Disabled tasks, trailing steps and incomplete schedules are errors. Replay uses the current source and compiler. Keep both fixed to reproduce a finding.

| Fixture at seed 42 | DPOR executions | Exhaustive executions | Distinct outcomes in both |
| --- | ---: | ---: | ---: |
| [Cancellation](../../tests/fixtures/sim_fibers/cancel.ves) | 4 | 10 | 2 |
| [Publication](../../tests/fixtures/sim_fibers/shared.ves) | 2 | 3 | 2 |
| [Independent writes](../../tests/fixtures/sim_fibers/independent.ves) | 1 | 10 | 1 |
| [Nested spawn, cancellation and publication](../../tests/fixtures/sim_fibers/nested.ves) | 6 | 26 | 2 |
| [Read, modify and write the same key](../../tests/fixtures/sim_fibers/update.ves) | 4 | 35 | 2 |
| [Read, modify and write distinct keys](../../tests/fixtures/sim_fibers/update.ves) | 1 | 35 | 1 |
| [Timer and I/O completions](../../tests/fixtures/sim_fibers/park.ves) | 2 | 18 | 1 |

`--compare` checks equality of the two outcome sets. `--workers 3` also runs a seeded worker schedule and checks its outcome against DPOR. The cancellation example transfers three tasks across workers, counting repeated steals. `--max-depth`, `--max-executions` and evaluator `--fuel` bound a run.

## Execution model

Each task owns one evaluator continuation. Its first step enters the checked function. Each subsequent step handles one suspended operation and resumes to completion or the next suspension. Re-executing a prefix starts fresh continuations. Crucible sees the pending operation's footprint before choosing the next process. A failing resume still commits its preceding scheduler operation. At a leaf the observer reports the lowest failing task ID, or the final map of shared words.

The source declares linear effects as shown in the fixtures. `Sched::spawn` takes a function name and optionally one `u64` argument, then returns its task ID. `cancel` requests cooperative cancellation. `cancelled` observes the request and `yield_now` yields. `Shared::read` and `Shared::write` use `u64` keys and values. Unwritten cells read as zero.

The SimPulse worker model uses a seeded worker chooser, per-worker victim streams, an injector, local and pinned FIFOs and a bounded last-in-first-out slot. An idle worker scans peers from a randomized start, takes the oldest half rounded up, capped at 32, runs the first task and keeps the rest. Pinned jobs and occupied slots stay private. The source runner records actual task steps, so idle picks do not change the replay format. These are simulated workers. The scheduler parks the current task without consuming its continuation. Each completion can enqueue that task exactly once. Portable tasks return to the injector and pinned tasks return to their home queue. A separate seeded draw selects a task step or an enabled external event. A clock advance is eligible only when no task is ready.

`Sched::sleep(ns)` parks for a positive virtual delay. `Sched::io(bytes)` declares an external success with that byte count. `Sched::io_after(ns, bytes)` declares a scheduled completion. Both return the delivered `u64` byte count. The source interface models success only. It does no host I/O. Cancellation is a cooperative flag and does not itself complete a wait.

## Verification and limits

Run these commands with a working bootstrap compiler in `VESPER_PORT_COMPILER`. Make the same `vesper-sim` available beside each CLI or on `PATH`. The compiler path passed by the CLI determines which evaluator serves the session.

```text
cargo +1.100.0 build --locked -p vesper-sim-session --bin vesper-sim -p vesper-tools --bin vesper-fuzz
cargo +1.100.0 test --locked -p vesper --test sim_fibers
cargo +1.100.0 test --locked -p vesper-simpulse --test host_workers --test workers
bazel build //:vesper_shipped_stage2
env VESPER_SIM_TEST_CLI="$PWD/bazel-bin/shipped-stage2/vesper" PATH="$PWD/target/debug:$PATH" cargo +1.100.0 test --locked -p vesper --test sim_fibers -- --skip live_native_shadow
env VESPER_LEAN=lean cargo +1.100.0 test --locked -p vesper-crucible --test lean_model
```

The native Stage 2 CLI passed all seven source simulation tests. The Rust CLI passed those same tests and the separate native shadow test. At seed 42 with three workers and `--compare`, exit codes and both output streams matched byte for byte across the six source fixture files above. The seven entries explored 20 DPOR schedules and 137 exhaustive schedules. Both CLIs replayed the same cancellation failure. On Linux the following trace showed the Stage 2 CLI spawning the sibling tool, then the tool spawning that same Stage 2 executable with `sim-host`.

```text
strace -f -e trace=execve target/sim-stage2/vesper test --sim tests/fixtures/sim_fibers/cancel.ves --seed 42 --workers 3 --compare
```

The host comparison drives `Pool::run_seeded` and SimPulse with the same pinned root, 93 children, 12 injected jobs and seven yields per job. It compares the running fiber, worker, victim and total stolen count across 16 seeds, one, two, five or eight workers, with the hot slot enabled and disabled. All 128 configurations matched. Separate tests check half-batch limits, private slots, injectors under load, pinning across wakes, duplicate wake rejection and lost tasks. This tests the host scheduler's deterministic interleaving. It cannot establish fairness under every operating-system thread schedule.

Lean 4.35 checks `CrucibleDpor.backtrack_complete` in [the model](../../lean/CrucibleDpor.lean). The proof moves a selected action across an independent prefix and reuses the sleep-set proof. It requires a commuting independence relation and a completed backtracking list with the stated persistence property at each prefix. Connecting that condition to the runtime's race discovery, checking dynamic footprints against the declared ones and proving refinement for timers, preemption bounds and caching remain open. The [explorer differential](../../crates/vesper-crucible/tests/lean_model.rs) checks examples of the model against the executable explorers.

## Native Stage 2 without Bazel

These are the equivalent Linux x86-64 build steps used here. The standalone WASI CLI cannot spawn the sibling tool. Use the native executable for this test. The commands assume a clean output directory, a checkout at `/workspace/vesper`, the bootstrap compiler and sibling tool from above, and the versions pinned in [wasmtime.bzl](../../tools/bazel/wasmtime.bzl) and [wac.bzl](../../tools/bazel/wac.bzl) installed as `/opt/wasmtime` and `/opt/wac`. Adjust those paths for your installation. Supply the [full LFS seed](../../bootstrap/stage2-seed/README.md) with SHA-256 `b9e69f7a5f9290d1a1b1ccc3fd747c57a0c8349ccf0caa2dc03e35045e2ed2d3`. The first two Wasmtime runs rebuild the compiler from source. That compiler then builds the native executable builder.

```text
mkdir -p target/sim-stage2
rustup target add wasm32-wasip2 --toolchain 1.100.0
cargo +1.100.0 build --locked -p vesper-port-harness --bin vesper-port-build
cargo +1.100.0 build --locked -p vesper-cranelift-sys --lib
cargo +1.100.0 build --locked --release -p vesper-cranelift-component --target wasm32-wasip2
/opt/wasmtime run -W max-memory-size=12884901888 --dir /workspace/vesper::. --dir /workspace/vesper/target/sim-stage2::/out --env VESPER_STAGE2_HEAP_PAGES=262144 --argv0 stage2 bootstrap/stage2-seed/stage2.wasm packages/vesper-stage2 /out/stage2_a.wasm main
/opt/wasmtime run -W max-memory-size=12884901888 --dir /workspace/vesper::. --dir /workspace/vesper/target/sim-stage2::/out --env VESPER_STAGE2_HEAP_PAGES=262144 --argv0 stage2 target/sim-stage2/stage2_a.wasm packages/vesper-stage2 /out/stage2_b.wasm main
/opt/wasmtime run -W max-memory-size=12884901888 --dir /workspace/vesper::. --dir /workspace/vesper/target/sim-stage2::/out --env VESPER_STAGE2_HEAP_PAGES=262144 --argv0 stage2 target/sim-stage2/stage2_b.wasm packages/vesper-exe-builder /out/builder.wasm main
/opt/wac plug --plug target/wasm32-wasip2/release/vesper_cranelift_component.wasm target/sim-stage2/builder.wasm -o target/sim-stage2/exe-builder.wasm
target/debug/vesper-port-build --stage2-object /opt/wasmtime target/sim-stage2/exe-builder.wasm packages/vesper-cli x86_64-unknown-linux-gnu target/sim-stage2/main.o target/sim-stage2/plan
env LIBRARY_PATH=/workspace/vesper/target/debug target/debug/vesper-port-build --stage2-link /workspace/vesper target/sim-stage2/main.o target/sim-stage2/plan target/sim-stage2/vesper
ln -s ../debug/vesper-sim target/sim-stage2/vesper-sim
env VESPER_SIM_TEST_CLI=/workspace/vesper/target/sim-stage2/vesper cargo +1.100.0 test --locked -p vesper --test sim_fibers -- --skip live_native_shadow --test-threads=1
```

## Other local checks

For the session tests set `VESPER_COMPILER` to the Rust CLI and `VESPER_LEAN` to Lean 4.35. Keep `VESPER_PORT_COMPILER` set to the bootstrap compiler for builds. The [migration verification commands](../../crates/vesper-migrate/README.md) include the release gate and the separate hardware-required run.

```text
cargo +1.100.0 test --locked -p vesper-migrate -p vesper-ffi -p vesper-simpulse -p vesper-crucible -p vesper-sim-session --tests --no-fail-fast
env VESPER=/workspace/vesper/target/debug/vesper cargo +1.100.0 test --locked -p vesper-cli-tests --test fuzz_cli --test migrate_cli --test test_runner_cli
cargo +1.100.0 clippy --locked -p vesper-simpulse -p vesper-crucible -p vesper-migrate -p vesper-tools -p vesper-sim-session -p vesper-ffi --all-targets -- -D warnings
cargo +1.100.0 clippy --locked -p vesper --bin vesper --test sim_fibers -- -D warnings
aspect ci check-automation-policy -- --base origin/main
aspect maintenance bazel sync-build-files -- --check
```

Run `rustfmt +1.100.0 --edition 2024 --check` on changed Rust sources and `target/sim-stage2/vesper fmt --check` on changed Vesper sources. Run `target/sim-stage2/vesper lint FILE --json` for each changed Vesper file. Stage 2 ran typed lint on all seven fixtures and syntax-only lint on the seven package files. Both reported zero diagnostics.
