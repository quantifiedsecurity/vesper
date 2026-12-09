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

The seed does not import `vesper:cranelift/vcl`. The port and exe builders do:
they are composed with the Cranelift component today. Serving those imports
natively (the frozen-ISA path of `vesper-cranelift-sys`) is not in this crate
yet.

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
- When thread 0 returns, the host sets `CTL_SHUTDOWN`, wakes the futex words
  and waits `SHUTDOWN_GRACE_MS` for workers to return before interrupting them.

```sh
vesper-stage2-runner --report --dir "$PWD=." --dir /tmp/out=/out \
  bootstrap/stage2-seed/stage2.wasm packages/vesper-stage2 /out/stage2.wasm main
```
