# The Stage 2 seed

`stage2.wasm` is `@vesper/stage2` ([packages/vesper-stage2](../../packages/vesper-stage2))
as a WASI 0.2 component, built by Stage 2 itself. It is where the build
starts: Bazel runs it under the pinned Wasmtime CLI to build
`//:stage2_compiler` from the current sources, and that compiler builds the
shipped `vesper` (see the [repository README](../../README.md)). No Rust
compiler is involved.

The seed is stored in Git LFS (`.gitattributes`). Run `git lfs pull` after
cloning, or `aspect ci fetch-stage2-seed`, which CI calls.

## Running Stage 2

```sh
aspect bootstrap stage2 -- which            # the Wasmtime CLI in use
aspect bootstrap stage2 -- run bootstrap/stage2-seed/stage2.wasm packages/vesper-stage2 target/stage2.wasm main
aspect bootstrap stage2 -- precompile target/stage2.wasm target/stage2.cwasm
aspect bootstrap stage2 -- verify --precompile target/stage2.wasm
```

`run` builds a package with a Stage 2 component. `verify` rebuilds
`packages/vesper-stage2` with the given compiler and requires the output to
equal the input byte for byte. Run `aspect bootstrap stage2` with no
arguments for the full list of subcommands. On Windows, use
[`scripts/windows/bootstrap-stage2.ps1`](../../scripts/windows/bootstrap-stage2.ps1)
with the same subcommands under PowerShell 7.

## The Stage 2 fixed point

`aspect acceptance test-stage2-fixed-point` builds a chain from the seed:

1. The seed builds stage A from the current sources.
2. If A equals the seed, the seed is current and rebuilds itself.
3. Otherwise A builds B and B builds C, and B must equal C. Then every
   compiler package built by A and by B must be byte-identical.

A stale seed is not an error: it only has to build the current sources.

## Refreshing the seed

Refresh the seed when the fixed-point check reports it stale and the extra two builds
start to matter, or when Stage 2 uses a feature the seed cannot compile:

```sh
aspect bootstrap stage2 -- refresh-seed
```

The task runs the same chain under the pinned Wasmtime CLI and replaces
`stage2.wasm` with B. Commit the refreshed seed in its own pull request.

## Seed heap

A compiler's heap size is fixed when it is built. A seed built with the
default heap (65,535 pages, just under 4 GiB) can compile only what fits in
4 GiB; Stage 2 reports a failed grow as a bare `unreachable` trap. So every
stage of the chain, in the fixed-point check and in `refresh-seed`, is built with
`VESPER_STAGE2_HEAP_PAGES=262144`, the 64-bit heap that `//:stage2_compiler`
also uses. A refreshed seed has that heap.

## Profile the native shipping build

```sh
bazel build --action_env=VESPER_STAGE2_MEMORY_PROFILE=1 //:vesper_shipped_stage2
```

The executable builder writes `stage2 memory` checkpoints to stderr as
it enters each phase. `heap_cursor_bytes` is the position of the Wasm
bump allocator. Compare adjacent checkpoints to see where the cursor
grew or where an arena reset moved it back. The last checkpoint marks
the phase in progress if the builder stopped before writing an object.
During AST construction, `functions_processed` counts function rows
visited in the current pass.

On Linux the launcher also reports sampled `host_peak_rss_kib` for
Wasmtime. This measures the process's high-water resident set, including
memory outside the guest heap. Compare it with the guest checkpoints
when diagnosing a container memory limit. For a direct Wasmtime run,
pass `--env VESPER_STAGE2_MEMORY_PROFILE=1` before the component path.
