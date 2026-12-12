# Host frames in parked Pulse backtraces

Use `CfiTable::with_host()` to add the main executable's unwind information
to a generated table. Generated ranges take priority. The original
`unwind` API works with an owned stack snapshot and stops at the switch
trampoline. To follow the scheduler as well, enable
`fiber.capture_scheduler(true)` before starting the fiber and call
`parked.backtrace(&table, max_frames)`.

The scheduler's stack is suspended only until the park returns. During
that interval the park entry takes a bounded copy, including the switch
frame. Only the exact return site in the start trampoline connects the
two stacks. A nested switch saves and restores the current capture request.
The copy stays with the live owner and never enters a serialized
`FiberImage`. Capture is off by default. It is limited to 256 KiB, can
include sensitive stack data, and requires the host to allow self-reads.
Without a scheduler image the walk ends at the trampoline.

Linux looks up FDEs through `.eh_frame_hdr`. Darwin uses regular and
compressed arm64 compact-unwind pages and falls back to DWARF for
DWARF-mode entries. Windows reads x64 `.pdata` and version 1 and 2 unwind
codes in `.rdata`, including chained records and machine frames with or
without an error word. The PC is a suspended call site, so version 2
epilog descriptors have no prolog action to undo. Walks stop outside the
main executable and registered generated ranges. The frame image cannot
recover an unsaved link register in a Darwin frameless leaf. Symbol names
depend on the executable's symbol table.

Each `UnwoundFrame` exposes `vector` and `get_vector`. Unmodified saved
registers carry through. Save slots supply 64 bits for d8–d15 and 128 bits
for xmm6–xmm15. System V x86-64 has no callee-saved vector registers.
`Backtrace::vector` remains the switch-frame view. Single-location DWARF
expressions have a step limit. Dereferences are bounded by the supplied
stack image, including for a CFA expression.

## Checks

`crates/vesper-fiber-abi/tests/host_unwind.rs` crosses three generated
frames, the host entry and a scheduler boundary, compares scheduler PCs
with the system stack walker on glibc, macOS and Windows, checks the shared
frame limit, then resumes the fiber. Unit fixtures cover both compact page
formats, x64 vector saves and truncated slots, and DWARF dereferences.
Native host walks have been exercised on Linux x86-64. Cross-compilation
and metadata fixtures cannot establish native unwinding parity on the
other operating systems. All 82 fiber ABI tests and doctests passed on
Linux x86-64. The Linux arm64 cross-built host walk and nine lifecycle
tests also passed under QEMU user-mode emulation with epoll. Both glibc
reference walks agreed on the two scheduler callers above the switch.
The vector test writes a distinct pattern into each nonvolatile vector
register in each of three nested calls. It checks every recovered value
before resuming. Linux arm64 emulation recovered all 24 values in d8–d15
with both unoptimized and optimized test code (`-C opt-level=2`). The
Windows variant checks both halves of xmm6–xmm15. Cross-checking the
Windows and macOS test targets leaves native execution outstanding.
When an idle Unix stack starts at the requested base and covers the
checkpoint, restore keeps the address reserved and moves the guard above
the context page. Other overlapping idle stacks in that worker's slab
are evicted. The live-stack collision and image restore tests pass.

## Checkpoint sharing

`TrackedArena::checkpoint_shared` captures every shard on the first call
and reuses unchanged immutable shards thereafter. Captures survive writes
and unmapping of their source. The arena records pending dirty shards
across a failed capture. Darwin uses `mach_vm_copy` for the page-aligned
snapshot. Other hosts copy the changed shards into owned memory. The
Unix signal handler visits stable blocks of reusable slots. Blocks grow
on registration and remain allocated at the high-water mark.

Linux callers can select `new_async_wp` for tracked arenas with
`UFFD_FEATURE_WP_ASYNC`, unpopulated page tracking and `PAGEMAP_SCAN`.
Writers must be quiescent during capture. The normal Unix constructor
still uses protection faults. On Linux x86-64 the growth test held 150
regions at once. A Debian Linux 6.12.117 x86-64 kernel running under
QEMU TCG exercised the asynchronous path with 150 disjoint writes over
300 pages, exceeding two full scan batches. The test also checked
rearming and disarming. The outer host denied userfaultfd access.
