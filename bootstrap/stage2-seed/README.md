# The Stage 2 seed

`stage2.wasm` is `@vesper/stage2` (packages/vesper-stage2) as a WASI 0.2
component, built by Stage 2 itself. It is the compiler the Stage 2 gate
(crates/vesper-stage2-gate, #2671) starts from, so the gate needs no Rust
compiler, as the owner's 2026-11-21 decision ("bootstraps from a committed
wasm seed") asks. It is stored in Git LFS (`.gitattributes`): run
`git lfs pull` after cloning, or `aspect ci fetch-stage2-seed`, which CI
calls. The frozen C runner in [../seed](../seed) is not involved.

The gate builds a chain from it:

1. The seed builds stage A from today's sources.
2. If A equals the seed, the seed is current and rebuilds itself.
3. Otherwise A builds B and B builds C, and B must equal C. Then every
   compiler package built by A and by B must be byte-identical.

A stale seed is not an error: it only has to build today's sources. Refresh
it when the gate reports it stale and the extra two builds start to matter,
or when today's Stage 2 uses a feature the seed cannot compile:

```sh
aspect bootstrap stage2 -- refresh-seed
```

The task runs the same chain under the pinned Wasmtime CLI and replaces
`stage2.wasm` with B. Commit the refreshed seed in its own pull request.

## Seed heap

A compiler's own heap is fixed when it is built. A seed built with the default
heap (65,535 pages, just under 4 GiB) can use only 4 GiB, and that is a limit
on what it can compile: Stage 2 reports a failed grow as a bare `unreachable`
trap (#4612), and a seed that is a few commits old can also trap on sources
that today's compiler builds (#7082). So every stage of the chain, the gate's
(`Compiler::next`) and `refresh-seed`'s alike, is built with
`VESPER_STAGE2_HEAP_PAGES=262144`, a 64-bit heap as `//:stage2_compiler` uses.
A seed refreshed by either has that heap. The committed seed was refreshed
this way on 2026-12-10 from main at 544439f9f (B == C under Wasmtime 51.0.1),
so it has the wide heap and, while it is current, rebuilds itself.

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
