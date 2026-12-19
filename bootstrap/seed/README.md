# The seed runner

[`runner/vwasm.c`](runner/vwasm.c) is a small interpreter for core WebAssembly,
written in C11 with no dependencies beyond the C standard library. Any machine
with a C compiler can build it and run what the Vesper Wasm backend emits,
with no Rust toolchain and no Wasmtime.

The committed compiler seed itself is in [`../stage2-seed`](../stage2-seed/README.md)
and runs under the pinned Wasmtime CLI. `vwasm` is an independent second
runner that the Stage 2 gate (`crates/vesper-stage2-gate`) checks Wasmtime
against.

## What it runs

- The core MVP instruction set, with sign extension, saturating truncation,
  bulk memory, multi-value blocks, reference instructions for funcref tables,
  and tail calls.
- One memory, one funcref table, mutable globals.
- A `wasm32-wasip2` component: the runner takes its first core module and
  serves the WASI 0.2 functions the backend imports, lowered by the canonical
  ABI as `wit-component` lowers them.

SIMD, threads, memory64, multiple memories, exception handling and stack
switching are rejected at load with a message, never run wrongly. Programs
built for the runner use the portable effect lowering.

## Checks that use it

The gate's tests build the runner from source with the host C compiler
(`$CC`, else `cc`; MSVC's `cl.exe` on Windows) and run it on what the current
`@vesper/stage2` builds:

- `tests/seed_runner.rs` runs every single-file corpus program (from
  `tests/fixtures` and `examples`) with a parameterless `main` in both
  Wasmtime and `vwasm`. They must agree on trap or return, the result bits,
  stdout, and a digest of the whole linear memory. The same file builds the
  Stage 1 front end (`packages/vesper-compiler`) and checks that `vwasm`
  reproduces every result in [`bootstrap/stage1.lock`](../stage1.lock).
- `tests/wasm_seed_package_io.rs` runs the standard I/O libraries over WASI
  under both runners.

## Build and run

```sh
cc -std=c11 -O2 -o vwasm bootstrap/seed/runner/vwasm.c -lm
cl /nologo /O2 /std:c11 bootstrap\seed\runner\vwasm.c   # MSVC
vwasm --dump program.wasm                 # imports and exports
vwasm --invoke 'vesper:program/entry@0.1.0#main' --print program.wasm
vwasm --arg vesper --arg build --env MODE=release --cwd /src program.wasm
```

The WASI environment starts with an empty argument list, an empty
environment, and no initial working directory. Each `--arg` adds one guest
argument in order, including the executable name if the program expects it.
Each `--env` adds a key/value pair. `--cwd` supplies a guest directory name.
Place these options before the module path. Positional arguments after the
path supply flat numeric parameters to the invoked core export.

The runner exposes a virtual `/` containing the guest paths named by
`--input GUEST HOST` and `--output GUEST HOST`. Inputs can be read. Outputs
can be created or written. For example, `--input /src/main.ves main.ves`
makes the host's `main.ves` available as `/src/main.ves`. The runner reports
file type and length. Directory enumeration and timestamps are unavailable.

Other options: `--fuel N` traps after N instructions, `--stack N` sets the
value stack size, and `--report FILE` writes the outcome, the flat results
and a memory digest for the differential. The header comment in `vwasm.c`
lists every option.

Exit status: the invoked function's result for `wasi:cli/run` (0 on success,
else 1), 0 for other exports, 2 for a usage or load error, 3 for a trap.
