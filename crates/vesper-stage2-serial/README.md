# Serial Stage 2 host

`vesper-stage2-serial` uses Wasmi to interpret a Stage 2 core module or the
lowered program inside a Stage 2 WASI command. It validates the component,
checks its imports, forwarding tables and lifted entry points, and rejects
unrecognized compositions before instantiation. It shares the threaded runner's
lowered WASI 0.2 imports, including the environment, preopened directories,
files and streams. It supports the 32-bit import window and memory64 heap.
Only trusted Stage 2 programs should be run this way. This host does not
implement the general Wasm component model or the Loom sandbox policy.

Build with `cargo build --locked --release -p vesper-stage2-serial`.
Set `VESPER_STAGE2_SERIAL` to the resulting executable to select it in
`aspect bootstrap stage2`, `aspect bootstrap sh7` and the `--native-component`
mode of `aspect acceptance test-simd-x86-64` and `test-simd-aarch64`. The command
`aspect bootstrap stage2 -- which-host` verifies and prints the selected host.
An invalid path, mismatched executable or request for precompiled Wasmtime
artifacts fails. With the variable unset the reference engine is Wasmtime.

Run the seed directly against a Vesper package using

```text
target/release/vesper-stage2-serial run --dir .::. --argv0 stage2 bootstrap/stage2-seed/stage2.wasm packages/vesper-stage2 stage2.wasm main
```

Repeat `--dir HOST::GUEST` and `--env KEY=VALUE` for additional preopens and
guest environment variables. Use `-W max-memory-size=BYTES` for a limit
on each linear memory. The interpreter has a separate 16 MiB value stack
limit for compiling Stage 2 packages. With no `--argv0`, the guest sees the module
path as its first argument. Stage 2 can report compilation errors in an
`.err.txt` file next to the requested output even when it exits successfully.

The interpreter rejects shared memory, thread imports and
`vesper:cranelift/vcl` imports. It never switches engines. The threaded
runner and composed Wasmtime components remain available separately while
those paths are being qualified.

For SH7 qualification set `VESPER_STAGE2_BACKEND=sh7` and point
`VESPER_STAGE2_SERIAL` to the absolute path of the interpreter. The port
and executable builders, including the individual object phases, and
`aspect ci sh7-qualification -- verifiers` then use the interpreter.
The harness checks the host path and version before each builder run.
An invalid host or a failed run stops qualification. Leave the separate
Wasmtime settings in place for the composed CLI and reference commands.

On Linux, `aspect ci qualify-stage2-serial` compares compiled bytes and
missing-package diagnostics against the pinned Wasmtime component. The
reference CLI is invoked only by the differential. The interpreter and
its Cargo tests build independently of Wasmtime and Cranelift.
