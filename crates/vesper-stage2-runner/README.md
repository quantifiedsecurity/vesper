# vesper-stage2-runner

A native host that runs a Stage 2 core module on shared memories and WASI
threads (#6876, slice 2 of #6872).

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

The seed can run without Vesper's native code generator. Build the runner
with `cargo build --locked -p vesper-stage2-runner --no-default-features`
to omit the `vesper-cranelift-sys` dependency and reject any builder that
still imports `vesper:cranelift/vcl`. The default `vcl-host` feature serves
these imports for the reference port and executable builders. Both builds
still use Wasmtime's own Cranelift backend to execute Wasm. The separate
[`vesper-stage2-serial`](../vesper-stage2-serial/) interpreter runs the seed
and serial builders without either Cranelift dependency.

## Threads

- memory 0 (`env.mem_world`, shared): the 4 KiB `ThreadCtl` page (`ctl`),
  then the packed sources (`sources::preload`) and frozen tables.
- memory 1 (`env.mem_slabs`, shared): the slab pool; `env.vesper_mem_decommit`
  releases a page range back to the OS (zero on the next touch).
- A module with a single shared memory imports it as `env.memory`: the runner
  treats it as the world memory (the wasm backend's layout, #6877). After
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
  module's speed (the ebpf port build: 31.4 s with them, 26.7 s without), so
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

## Builders on the runner: the `vcl` imports (#6969)

A port builder, exe builder or `vesper` itself imports the Cranelift
interface `vesper:cranelift/vcl@0.1.0` (143 functions). Under `wasmtime run`
it is composed with the Cranelift wasm component (`wac plug`); on the runner
the imports are served by the native shim (`vesper-cranelift-sys`), so
Cranelift runs as native code outside the guest's memory.

`build.rs` generates the host functions from
`packages/vesper-cranelift/cranelift.vsys`, the file the Vesper side is
generated from, so a new function cannot be forgotten
(`every_vcl_function_has_an_import` checks the list against the WIT). The
mapping is the component's: a handle is a 64-bit address (0 is none); a `u8`
slice is a pointer and length into guest memory, passed to the shim without a
copy; any other slice is a list of 64-bit words; a mutable slice comes back
through the return area (the scalar first, then a pointer/length pair per
slice); `vcl_object_publish` returns an id that `take_published` redeems.

Run a builder:

```sh
vesper-stage2-runner --report --memory-reservation 17179869184 \
  --env VESPER_STAGE2_HEAP_PAGES=131072 --dir "$OUT=/w" \
  port-builder.wasm port-builder /w/in aegis x86_64-unknown-linux-gnu \
  /w/aegis.o /w/aegis.iface /w/aegis.binding /w/vesper_aegis.status
```

`tests/builder.rs` does this for `vesper-aegis` and compares with the
component path (needs `VESPER_PORT_BUILDER`, `VESPER_PORT_BUILDER_COMPOSED`
and a `wasmtime` on the PATH or `VESPER_WASMTIME`; skipped otherwise). Under
Bazel its `test/builder` target (tag `stage2_builder`) runs the threaded
builder of `//:port_builder_threaded` against `//:port_builder` (#7080).

Epoch interruption (needed so a trap in one thread stops the others) costs
about 20% of single-threaded speed, so the engine enables it only for modules
that import `wasi.thread-spawn`.

## Building a module that uses the threads

A program asks for the threaded output at build time (#6984):

- Stage 2: `VESPER_STAGE2_THREADS=N` writes a core module with `N` workers
  beside the main thread (`Facts::threads` of `@vesper/wasm-backend`). It
  imports its shared memory, so no component wraps it: the output is the
  bare core module, as with `VESPER_STAGE2_CORE`. Up to 65536 pages the
  memory is a 32-bit shared one. Above that (the 8 GiB heap of `hybrid_driver`
  and the cli) it is a shared memory64, and the canonical ABI window each
  thread needs is a 32-bit memory of the instance itself, mirrored to and from
  the heap around every host call (#6991).
- The Rust-free `vesper build --target wasm32-wasip2`: `VESPER_WASM_THREADS=N`
  writes the same core module to `-o`.
- Bazel: `stage2_port_builder(threads = N)` builds the Stage 2 output with no
  Cranelift component composed in (`//:port_builder_threaded`).

The runner serves such a module's imports itself; pass `--max-threads` at
least `N`. A program with no `parallel_for` starts no worker.
