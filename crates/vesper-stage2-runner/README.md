# vesper-stage2-runner

A native host that runs a Stage 2 core module on shared memories and WASI
threads.

## How Stage 2 runs as a core module

Stage 2 is a WASI 0.2 component, and `wasmtime run -S threads` forces
preview2 off, so the pinned CLI cannot run it with threads. But the first core
module of a component needs nothing from the component model. The seed's
(`bootstrap/stage2-seed/stage2.wasm`) imports exactly 22 functions, all
canonical-ABI-lowered WASI 0.2 calls (`wasi:cli/environment`, `wasi:cli/stdout`,
`wasi:cli/stderr`, `wasi:io/streams`, `wasi:filesystem/preopens` and
`wasi:filesystem/types`), plain core functions that write results through a
return pointer. `src/wasi.rs` serves them natively, so the runner takes the
core module out of the component (`component::first_core_module`) or a bare
core module (`VESPER_STAGE2_CORE=1`) and runs it itself.

`tests/seed_core.rs` runs the seed both ways, as a component under
`wasmtime-wasi` and as a core module here, and compares the bytes it writes.
With `VESPER_STAGE2_RUNNER_FULL=1` it builds `@vesper/stage2` itself both
ways: identical.

The runner links no Vesper native code generator: Stage 2 builders generate
code with the SH7 backend inside the guest, and a module that imports
`vesper:cranelift/vcl` fails to link. Wasmtime's own Cranelift backend
executes the Wasm. The separate
[`vesper-stage2-serial`](../vesper-stage2-serial/) interpreter runs the seed
and serial builders without either Cranelift dependency.

## Threads

- memory 0 (`env.mem_world`, shared): the 4 KiB `ThreadCtl` page (`ctl`),
  then the packed sources (`sources::preload`) and frozen tables.
- memory 1 (`env.mem_slabs`, shared): the slab pool; `env.vesper_mem_decommit`
  releases a page range back to the OS (zero on the next touch).
- A module with a single shared memory imports it as `env.memory`: the runner
  treats it as the world memory (the wasm backend's layout). After
  thread 0's entry returns, the runner calls the module's `vesper_pool_stop`
  export, if any, before it shuts the workers down.
- A module-local, non-shared memory is fresh in every thread's instance:
  lock-free per-thread scratch.
- `wasi.thread-spawn(start_arg) -> tid` starts a worker: a new `Store` and a
  new instance, which calls `wasi_thread_start(tid, start_arg)`. Because each
  thread instantiates the module again, the module must use no start function
  that is not idempotent, and passive data segments for the shared memories.
- Trap protocol: any trap sets `CTL_TRAP_FLAG`, notifies the barrier and epoch
  futex words and increments the engine epoch, so a thread 0 parked in
  `memory.atomic.wait32` wakes and every thread running Wasm stops. The host
  repeats the wake-up until thread 0 returns, so a notify that lands just
  before thread 0 parks is not lost. Guest code that parks on any other
  address must use a finite timeout.
- The epoch checks that make the stop possible cost about a fifth of the
  module's speed, so
  `--no-epoch-interrupts` (`RunOptions::epoch_interrupts = false`) compiles
  the module without them. A trap then still wakes thread 0 and fails the run,
  but threads that are running Wasm stop only when their current job returns. The
  host also sets the pool's stop word and bumps the epoch word at shutdown, as
  `vesper_pool_stop` does, so parked pool workers leave after a trap too.
- When thread 0 returns, the host sets `CTL_SHUTDOWN`, wakes the futex words
  and waits `SHUTDOWN_GRACE_MS` for workers to return before interrupting them.

```sh
vesper-stage2-runner --report --dir "$PWD=." --dir /tmp/out=/out \
  bootstrap/stage2-seed/stage2.wasm packages/vesper-stage2 /out/stage2.wasm main
```

## Running a builder

Run a builder:

```sh
vesper-stage2-runner --report --memory-reservation 17179869184 \
  --env VESPER_STAGE2_HEAP_PAGES=131072 --dir "$OUT=/w" \
  port-builder.wasm port-builder /w/in aegis x86_64-unknown-linux-gnu \
  /w/aegis.o /w/aegis.iface /w/aegis.binding /w/vesper_aegis.status
```

`tests/builder.rs` does this for `packages/vesper-aegis` and compares with the
component path (needs `VESPER_PORT_BUILDER`, `VESPER_PORT_BUILDER_COMPOSED`
and a `wasmtime` on the PATH or `VESPER_WASMTIME`; skipped otherwise). Under
Bazel its `test/builder` target (tag `stage2_builder`) runs the threaded
builder of `//:port_builder_threaded` against `//:port_builder`.

Epoch interruption (needed so a trap in one thread stops the others) costs
about 20% of single-threaded speed, so the engine enables it only for modules
that import `wasi.thread-spawn`.

## Checking compiler bootstrap across worker counts

From the repository root with Wasmtime on PATH and the seed materialized
by Git LFS, run

```sh
cargo build --locked --release -p vesper-stage2-runner
aspect bootstrap stage2 -- worker-bootstrap bootstrap/stage2-seed/stage2.wasm 4 target/bootstrap-four
```

The count (1, 2 or 4) includes the calling thread. The seed builds
`stage2_a.wasm`, whose backend emits `builder.wasm` with room for three
background workers. The runner uses the requested count for both builds.
The builder writes `stage2.wasm`, which builds `stage3.wasm`. The command
checks that these three threaded core modules and their symbol files
are byte-identical. Keep the seed outside the work directory.

Use `all` as the count to check the same builder with 1, 2 and 4 threads.
This requires the worker host. The task compares Wasm and symbols across
counts as well as between stages. Results go in `threads-1`, `threads-2`
and `threads-4` under the work directory. Set `VESPER_STAGE2_SAMPLE_MS` to
a positive interval in milliseconds to record CPU and memory samples.

The worker bootstrap passes `--cache` to the runner to use Wasmtime's
local compilation cache. Set `VESPER_STAGE2_CACHE=0` for a cold run of
the worker host. Direct runner invocations opt in with `--cache`. Use
a trusted cache directory. Cache hits reuse machine code only. Every
invocation still runs the compiler on the current sources.

For another local check, use the trusted `builder.wasm` in the same work
directory to skip both serial setup builds.

```sh
aspect bootstrap stage2 -- worker-bootstrap --reuse 4 target/bootstrap-four
VESPER_STAGE2_SAMPLE_MS=150 aspect bootstrap stage2 -- worker-bootstrap --reuse all target/bootstrap-four
```

This requires the runner. It keeps the builder intact and replaces the
two stage outputs. Stage 2 may differ from the builder after source edits.
The task requires identical Wasm and symbol files from Stages 2 and 3.
After a backend change that affects the fixed point, bootstrap from the
seed to rebuild the builder.

`VESPER_STAGE2_JOBS` controls how many threads run the compiler, including
the main thread. Its range is 1 through the compiler's built-in capacity.
`VESPER_STAGE2_THREADS` sets the background worker count of the generated
module. Leaving it unset produces an ordinary component even when a
threaded compiler builds it.

Workers scan and expand modules, parse them, resolve names and check
function bodies. They also lower syntax, infer integer facts, check ownership, lower
place IR and emit Wasm. The caller participates in each phase. Workers
read frozen inputs, keep private mutable tables and publish results in
distinct slots. Each rename job takes ownership of its parsed trees. A
conflicting rename rebuilds them for ordered diagnostics. The
coordinator merges names, types and effect rows in
declaration order. Wasm workers claim functions as they finish. The
coordinator defines them in plan order and resolves literal addresses and
helper references. Nested work stays local. Small inputs, insufficient
arena space and incomplete jobs use the direct path.

`VESPER_STAGE2_RUNNER` selects a runner executable by path. When the
runner is absent or `VESPER_STAGE2_SERIAL` is set, the command builds and
checks ordinary components serially. Compilation failures, missing output
and mismatches fail the check. The worker path retains epoch interruption
for trap handling.

Stage 2 writes errors to `.err.txt` even when the WASI entry point
returns success. This includes invalid values of `VESPER_STAGE2_JOBS`.
Heap measurements vary by worker count and appear in the `.stage`
progress log when symbols are enabled.

The runner accepts `--rebuild HOST_MODULE GUEST_OUTPUT` before the module
and `PACKAGE OUTPUT ENTRY` after it. `HOST_MODULE` names the first build's
output on the host. The runner compares that entire file with its input
before reusing the compiled code. Stage 3 starts with fresh memories,
stores and workers and writes to `GUEST_OUTPUT` in the guest filesystem.
With `--next-stage` in place of `--rebuild`, a mismatch causes the
runner to compile the new file and run it with the same engine settings.
Only use this option with a trusted compiler and build directory.
The bootstrap task checks both the Wasm and the symbol files.

On Linux, `worker-bootstrap` passes `--huge-pages` to request transparent
huge pages as the shared heap grows. The kernel can decline the request.
This can reduce page faults and increase resident memory. Set
`VESPER_STAGE2_HUGE_PAGES=0` to disable it. The flag has no effect on
other platforms.

`--report` prints one record per execution. `elapsed_ms` includes engine
setup and JIT compilation or cache loading (`compile_ms`). The second record includes a
new compilation only when `--next-stage` reads different bytes. On Unix,
`compile_cpu_ms` and `execution_cpu_ms` count process
CPU time for compilation and execution separately. Divide
`execution_cpu_ms` by `elapsed_ms - compile_ms` for average cores used.
Peak RSS is the process high-water mark across both builds.
`--sample-ms 150` reports cumulative execution time and CPU time about
every 150 ms, plus current RSS on Linux. Differences between consecutive
samples within a build show how core use varies during execution.

## Building a module that uses the threads

A program asks for the threaded output at build time:

- Stage 2: `VESPER_STAGE2_THREADS=N` writes a core module with `N` workers
  beside the main thread (`Facts::threads` of `@vesper/wasm-backend`). It
  imports its shared memory, so no component wraps it: the output is the
  bare core module, as with `VESPER_STAGE2_CORE`. Up to 65536 pages the
  memory is a 32-bit shared one. Above that (the 8 GiB heap of the CLI) it
  is a shared memory64, and the canonical ABI window each
  thread needs is a 32-bit memory of the instance itself, mirrored to and from
  the heap around every host call.
- `vesper build --target wasm32-wasip2`: `VESPER_WASM_THREADS=N`
  writes the same core module to `-o`.
- Bazel: `stage2_port_builder(threads = N)` builds the Stage 2 output with no
  Cranelift component composed in (`//:port_builder_threaded`).

The runner serves such a module's imports itself; pass `--max-threads` at
least `N`. The pool starts on its first parallel job.
