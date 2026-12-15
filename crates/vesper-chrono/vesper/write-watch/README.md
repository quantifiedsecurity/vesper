# Linux asynchronous write tracking

Run `aspect acceptance test-host-packages --compiler /path/to/vesper`
on Linux x86-64. To exercise the standalone compiler, use
`aspect acceptance test-host-packages --stage2 bazel-bin/vesper-cli.wasm`
with Wasmtime on PATH.

The executable registers four of its own private pages with userfaultfd
in user-mode-only mode. It arms asynchronous write protection, verifies
a clean scan, writes two disjoint pages and restores the original byte
on one. A one-entry PAGEMAP_SCAN output buffer forces the scanner to
continue until both pages have been accounted for.

The test copies only the two dirty shards into a Vesper arena. It replays
the initial zero keyframe and the next delta into an independent arena,
compares every byte, and rolls the replica back to its first checkpoint.
It then rearms protection, checks the dirty set is empty and releases
the mapping.

Both native reference and standalone Stage 2 builds passed this live
test on Linux x86-64 and printed
`userfaultfd dirty pages and rearm passed`. Exit 77 reports missing
kernel support or access. A mismatch or setup failure returns 1. The
test uses a single writer and quiesces it during collection. Concurrent
snapshot consistency, fiber stacks and delivery to the production
flight recorder are outside this probe.
