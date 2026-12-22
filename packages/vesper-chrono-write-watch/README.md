# Linux asynchronous write tracking

Run `aspect acceptance test-host-packages --compiler /path/to/vesper`
on Linux x86-64. To exercise the standalone compiler, use
`aspect acceptance test-host-packages --stage2 bazel-bin/vesper-cli.wasm`
with Wasmtime on PATH. For Linux AArch64, build this package on the
target host with `vesper build packages/vesper-chrono-write-watch -o target/write-watch`
and run `target/write-watch` directly. The same collector uses the runtime
page size on both targets.

The executable uses [the same library](../vesper-chrono-watch/src/lib.ves) as
[`@vesper/chrono-tracked-async`](../vesper-chrono-tracked-async).
It registers four of its own private pages with userfaultfd
in user-mode-only mode. It arms asynchronous write protection, verifies
a clean scan, writes two disjoint pages and restores the original byte
on one. The scanner accepts up to 64 ranges per PAGEMAP_SCAN call.
The live tracked arena test writes 150 disjoint pages to exercise
continuation across three batches with both backends.

The test copies only the two dirty shards into a Vesper arena. It replays
the initial zero keyframe and the next delta into an independent arena,
compares every byte, and rolls the replica back to its first checkpoint.
Each successful scan rearms protection. A final scan checks that the
dirty set is empty. The test closes the watch, registers the same populated
range again and verifies a clean epoch before releasing the mapping.

On success the probe prints `userfaultfd dirty pages and rearm passed`
and exits 0. Exit 77 reports missing
kernel support or access. A mismatch or setup failure returns 1. The
test uses a single writer and quiesces it during collection. Concurrent
snapshot consistency, fiber stacks and delivery to the production
flight recorder are outside this probe.

Loom selects the userfaultfd syscall number from the build target. Under
QEMU user emulation the AArch64 probe exits 77 because the emulator returns
`ENOSYS`, so live AArch64 fault handling needs a native host.
The library tests cover scan alignment for 4 KiB, 16 KiB and 64 KiB
pages.
