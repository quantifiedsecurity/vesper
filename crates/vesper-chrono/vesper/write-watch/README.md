# Linux asynchronous write tracking

Run `aspect acceptance test-host-packages --compiler /path/to/vesper`
on Linux x86-64. To exercise the standalone compiler, use
`aspect acceptance test-host-packages --stage2 bazel-bin/vesper-cli.wasm`
with Wasmtime on PATH. For Linux AArch64, build this package on the
target host with `vesper build crates/vesper-chrono/vesper/write-watch -o target/write-watch`
and run `target/write-watch` directly. The same collector uses the runtime
page size on both targets.

The executable uses [the same library](../watch/src/lib.ves) as
`TrackedArena::new_vesper_async_wp` in the port-backed Chrono crate.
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

Both native reference and standalone Stage 2 builds passed this live
test on Linux x86-64 and printed
`userfaultfd dirty pages and rearm passed`. Exit 77 reports missing
kernel support or access. A mismatch or setup failure returns 1. The
test uses a single writer and quiesces it during collection. Concurrent
snapshot consistency, fiber stacks and delivery to the production
flight recorder are outside this probe.

Loom selects the userfaultfd syscall number from the build target.
Both compilers produced the same watch binding for Linux x86-64 and
AArch64. A cross-linked AArch64 Stage 2 probe reached `userfaultfd`
under QEMU user emulation and exited 77 because the emulator returned
`ENOSYS`. Live AArch64 fault handling still needs a supported host.
The library tests cover scan alignment for 4 KiB, 16 KiB and 64 KiB
pages.
