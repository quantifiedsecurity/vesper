# vesper-chrono

Vesper Chrono ([manuscript chapter 23](../../docs/manuscript/README.md)) records
effects, answers time-travel queries and tracks the provenance of linear obligations.

* `wire`: the §22.2 `ChronoEventWireHeader` (32 bytes) and companion records
  as `vesper-ffi` wire layouts.
* `ring::FlightRecorder`: bounded, always-on record ring with overwrite-oldest
  semantics and snapshot epochs over caller-provided state images. No heap
  allocation after construction.
* `timeline::ChronoTimelineIndex`: ordered `inout` write index with O(log N)
  reverse watchpoints; unordered input is rejected or sorted with a recorded
  reason.
* `lineage::ObligationLineage`: monotonic obligation ids and full provenance
  chains (mint, sink moves, projections, handoffs, discharge, leak).
* `redact` and `bundle`: secret and `@pii` scrubbing before `.vchrono`
  serialization, and a keyed-BLAKE3-authenticated bundle format.
* `replay::ReplaySession`: the linear `ChronoReplay` session: reverse watch,
  lineage queries, step-back by replay from the nearest snapshot.
* `simpulse`: recording a SimPulse session and rebuilding its journal.

* `ipt` and `ipt_flow`: Intel PT packet decoder (every packet kind the
  instruction trace uses, all IP-compression modes) and a flow reconstructor
  that walks a code image with the Vesper x86 decoder to rebuild the branch trace.
* `ete`: Arm CoreSight ETE / ETMv4 instruction-trace element decoder
  (A-Sync, trace info, timestamps, context, addresses, atoms, exceptions).
* `formatter`: CoreSight trace formatter removal (16-byte TPIU / ETF frames,
  per-source-ID streams, full-frame sync).
* `ete_flow`: AArch64 flow reconstruction from ETE atoms over a code image
  (an A64 branch classifier walks to each P0 element).
* `hwpath`: maps reconstructed branches onto effect records by TSC interval
  so a reverse watchpoint names the instruction-level path to a write.
* `capture`: gated `perf_event_open` capture (Linux, `intel_pt` / `cs_etm` /
  `arm_spe` PMU); returns `Unavailable` with the reason when there is none.
* `checkpoint`: native fiber activation checkpoints stored as snapshot
  epochs. Fibers with a fixed stack address carry a byte image (stack bytes,
  register frame, context, data frame) restored at the same address without
  re-execution, rejecting a different entry argument or code; other fibers
  are restored by deterministic re-execution of the resume journal.
* `arena` and `tracked_arena` provide shard checkpoints and incremental
  deltas. `ShardArena` tracks writes through its API. `TrackedArena` also
  catches raw pointer stores using the host MMU.

## Lens reverse watchpoints

Run `vesper replay run.vchrono --key-file key.bin --dap` as a stdio debug
adapter. Replay authenticates the bundle before reading requests. Use
Content-Length framed DAP messages. Diagnostics go to stderr.

1. Send `initialize` and `launch` or `attach`. The adapter emits `initialized`.
2. Pass a decimal or `0x` **place hash** as the `name` in `dataBreakpointInfo`.
   Use the returned string `dataId` in `setDataBreakpoints`. Each request
   replaces the full set of up to 64 unconditional write breakpoints.
3. Send `configurationDone`. Replay stops just past the last retained record.
   Use `reverseContinue` with `threadId` 1 to stop at the most recent watched
   write strictly before the cursor. Another request finds the preceding hit.
   `stepBack` moves one record. A failed search leaves the cursor unchanged.
4. A data-breakpoint `stopped` event carries `hitBreakpointIds`, `epochId`,
   `sourceSpanId` and decimal strings for `lamportSeq`, `placeHash` and
   `fiberId` to preserve all 64 bits. Use `disconnect` to end the session.

The adapter presents one logical replay thread and one sequence frame.
It searches recorded `inout` events across fibers. Page tracking alone cannot
identify a source place. Live process control, locals and forward execution
are outside this replay interface.

## Linux write tracking

On Linux, `RecordedActivation` tries asynchronous `userfaultfd` write
protection (Linux 6.7+, including unpopulated pages) and `PAGEMAP_SCAN` on
`/proc/self/pagemap`, through `vesper_fiber_abi::write_watch::AsyncRangeWatch`.
The registration follows the activation across parks and resumes. Only
the usable stack pages are watched. At a park, `take_dirty_stack_pages()`
returns ascending page indices from the stack base and starts the next
epoch for that fiber.
Restoring a byte image starts a clean epoch. Dirty indices are separate
from the checkpoint image and journal formats.

The kernel handles first writes. There is no servicing thread, and a
watched stack claims no signal-handler slot. Collect only while writers
are quiescent. If registration is denied or unsupported, stack collection
returns an I/O error and activation checkpoints still work.
`TrackedArena::new` uses `mprotect` faults on Linux and macOS and write
watches on Windows. `TrackedArena::new_async_wp` requests the same
asynchronous backend on Linux.
`arena::probe_write_tracking` exercises the available mechanisms.

## Decoder checks

The Vesper x86 decoder and the compiler's Rust bootstrap reader share the
decision tables in `vesper/src/x86_tables.ves`. The generated-stream test
checks both against the BLAKE3 digest of 20 million answers from
`iced-x86` 1.21.0. The generator and original reference are available at
revision `6f8ef985a`. No build or test needs that dependency.

Hardware decoders are tested on independently encoded streams. Byte images
restore only in the capturing process and thread. Rust ownership of
`ReplaySession` follows library conventions. `lean/ChronoReplay.lean`
proves properties of a model.
