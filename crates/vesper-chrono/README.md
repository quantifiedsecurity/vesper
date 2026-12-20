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
  Vesper validates each transition, classifies chain status, selects live
  and leaked obligations, and audits terminal ordering. The host keeps
  the ordered chains and lends hop slices to callers.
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

`build.rs` links the `@vesper/chrono` package in [`vesper/`](vesper) into
every build, and the modules it backs forward to Vesper, including the x86
instruction decoder, the CoreSight formatter, whole-buffer PT and ETE decoding,
the PT code-image geometry and parts of the timeline, ring and capture modules. Further Vesper paths
are opt-in through `*_vesper` functions and `vesper` submodules, described
below; the Rust versions remain the defaults there. Rust supplies file reads,
child launch and reaping, the default discovery paths, and replay callbacks.
Vesper selects replay windows and cursor positions.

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

On Linux x86-64 and AArch64, `RecordedActivation::start_vesper` and
`ActivationCheckpoint::restore_image_vesper` opt into the same Vesper
watch as the tracked arena below. `ActivationCheckpoint::restore_vesper`
also uses it when rebuilding from the journal. The registration is checked
with an empty scan before the first instruction runs or after the restored
stack image is in place. A rejected resume returns the same registration.
To require live stack tracking, set `VESPER_REQUIRE_UFFD=1` and run
`cargo test -p vesper-chrono --release --test checkpoint --test image_checkpoint`.

The kernel handles first writes. There is no servicing thread, and a
watched stack claims no signal-handler slot. Collect only while writers
are quiescent. If registration is denied or unsupported, stack collection
returns an I/O error and activation checkpoints still work.
`TrackedArena::new` uses `mprotect` faults on Linux and macOS and write
watches on Windows. `TrackedArena::new_async_wp` requests the same
asynchronous backend on Linux. On x86-64 and AArch64 the port also
offers `TrackedArena::new_vesper_async_wp(len, shard_len)`. This opt-in
constructor registers the arena with `@vesper/chrono-watch`. Vesper arms
the mapping, scans for written pages, rearms it and releases the watch
before Rust unmaps the region. Rust owns the mapping and immutable page
snapshots. All three constructors use the same epoch and replay API.
With the Vesper port linked, all three merge the sorted page indices with
pending shards from interrupted snapshots in `@vesper/chrono-arena`.
Run `aspect ci flip-gate -- chrono-dirty-shards` to compare that merge
with the Rust bitmap scan and exercise the checkpoint and replay tests.
`arena::probe_write_tracking` exercises the available mechanisms.

To require both asynchronous paths on Linux x86-64 or AArch64, set
`VESPER_REQUIRE_UFFD=1` and run
`cargo test -p vesper-chrono --release --test tracked_arena vesper_async_watch`.
The comparison includes stores that restore the original value, multiple
pages per shard, a partial last shard, shared snapshots, replay and
flight-recorder captures.

On Linux x86-64, the release `port_differential::abba_async_wp` benchmark
compares the two paths. Each operation writes eight disjoint pages of a
64-page mapping, collects and rearms the watch, then copies the dirty
shards into a delta. The benchmark excludes registration. Both paths use
64 ranges per scan.

## Decoder checks

The Vesper x86 decoder and the Rust reader in `src/x86_seed.rs`, which the
differential tests use, share the decision tables in
`vesper/src/x86_tables.ves`. The generated-stream test checks both against
the BLAKE3 digest of 20 million answers from `iced-x86` 1.21.0. The generator
and the `iced-x86` reference are in the repository history at revision
`6f8ef985a`; no build or test needs that dependency.

Seven optional ELF sweeps compare all x86-64 instructions against the same
decoder, including relative targets calculated at each library's load
address. Supply `VESPER_CHRONO_LIBC` and `VESPER_CHRONO_ELF_DIR` and run
`cargo test -p vesper-chrono --release --lib x86_decoder_matches_iced -- --ignored`
with the usual port compiler. The tests verify each section base and BLAKE3
digest before comparing decoder answers. The complete system images used
for the reference had the following SHA-256 digests.

| ELF image | Instructions | SHA-256 |
| --- | ---: | --- |
| libc.so.6 | 392,444 | `84039e504775f21108120293af37094656c586ae974c9b9b13aae26463e4a476` |
| libm.so.6 | 144,129 | `5b6e6e88a31ee02d3b4587bdfe7a116a4cb21b941b1b3af09d03ff59b2212cb0` |
| libsqlite3.so.0 | 281,493 | `2c3dd04f2f8b26884b18ca6cbca5831271412f86ba9ec1986520bc18e8ff1b40` |
| libzstd.so.1 | 169,322 | `c10ce8c1a4417fc10e1b7ac4fa1d6df16da13335f5d613d17a60253b106252a9` |
| libstdc++.so.6 | 331,036 | `131f4348936e57fe0dbc4aa5ea3cf6299795bee082349be9d5bd5adf595ca768` |
| libvulkan_lvp.so | 1,201,287 | `e50da6c31077f2f255daf5494c9bd903092b367ea1739b21cfe32469661f7c59` |
| libLLVM.so.22.1 | 17,320,409 | `ec38027999722196fd214aa7648caa5b8e27b20ee253e2ca3114d48d5f376288` |

`ipt::decode_packets` and `ete::decode_elements` use Vesper for strict
whole-buffer decoding. For incremental decoding, the Rust iterators
`PtDecoder` and `EteDecoder` yield one item at a time. To start at the
first synchronization packet, pass `true` for `resync` to
`trace::decode_packets` or `trace::decode_elements`.
The differential tests compare full results against the iterators for
every two-byte prefix, synchronized continuations and streams from the
independent encoders in `tests/ipt.rs` and `tests/ete.rs`.

To replay a recorded Intel PT stream, set `VESPER_LLDB_INTELPT` to
[LLDB's intelpt-trace directory at llvmorg-20.1.8](https://github.com/llvm/llvm-project/tree/llvmorg-20.1.8/lldb/test/API/commands/trace/intelpt-trace)
and run `cargo test -p vesper-chrono --release --test ipt replay_recorded_intel_pt -- --ignored`.
The test pins BLAKE3 digests for `3842849.trace` and `a.out` and reads
the ELF image as data. It checks both trace intervals and the loop against
[LLDB's instruction expectations](https://github.com/llvm/llvm-project/blob/llvmorg-20.1.8/lldb/test/API/commands/trace/TestTraceDumpInstructions.py).
These external fixtures remain in LLVM's repository.

The default ETE path assumes 8-bit VMIDs. Use
`trace::decode_elements_with_vmid` for a source with wider VMIDs, such as
the [OpenCSD A57 recording](https://github.com/Linaro/OpenCSD/blob/212cb7a24992c09c591425bfb78fb09de628ede4/decoder/tests/snapshots/a57_single_step/device2.ini).
Set `VESPER_OPENCSD_SNAPSHOTS` to the pinned snapshot tree and run
`cargo test -p vesper-chrono --lib replay_recorded_coresight_frames -- --ignored`
to check the three formatted recordings and the eight ETM4.1 elements
from the A57's 32-bit VMID stream. The replay uses the first instruction
from the [captured image](https://github.com/Linaro/OpenCSD/blob/212cb7a24992c09c591425bfb78fb09de628ede4/decoder/tests/snapshots/a57_single_step/mem_Cortex-A57_0.bin)
and checks that execution advances from `0xfffeb448` to `0xfffeb44c`.
The other two recordings exercise frame removal and missing synchronization.
Live PT/ETE acquisition needs hardware qualification.

`trace::reconstruct_pt` and `trace::reconstruct_ete` take the decoded
packets or elements, a `CodeImage` and `FlowLimits`. They copy the
mapped segments into the Vesper library once per call. The Rust APIs in
`ipt_flow` and `ete_flow` remain the default. The integration tests compare
complete branch traces, timestamp intervals and errors. The generated
cases include all 65,536 combinations of four PT packets from a set of
16, bounded nested returns, 65,536 A64 instruction classifications and
140 cases involving adjacent or gapped A64 code segments.

Byte images restore only in the capturing process and thread. Rust ownership of
`ReplaySession` follows library conventions. `lean/ChronoReplay.lean`
proves properties of a model.

## Capture and checkpoint boundaries

On Linux x86-64 and AArch64, the Vesper perf package configures the event,
maps the rings, waits for data or child exit, snapshots the published
AUX head and copies directly into the caller's result. The Vesper wait
loop observes only the named child with `waitid(WNOWAIT)`. On exit,
it disables the event before the final snapshot. It closes the descriptor
on setup errors and releases both mappings before closing a successful
session. Rust launches and reaps the child. Both `capture_command` and
`capture_command_vesper` use Vesper to send the release newline, close
the pipe, grow the payload, preserve loss notifications across drains and
release the session on success or error. The data ring reader leaves an
incomplete record at the tail until its full body is published.

The differential suite uses real child processes with generated rings
and file-backed mappings to cover data-only loss events, wraps, overruns,
failed mappings, a final publication and recovery after a rejected drain.
It compares 64 child sessions with the Rust drain and checks descriptor and
mapping cleanup after release and wait failures.
Live acquisition requires a trace PMU and permission to open a perf event.
Set `VESPER_CHRONO_REQUIRE_CAPTURE=1` and run
`cargo test -p vesper-chrono --lib live_capture_agrees_with_the_rust_host -- --nocapture`
to require nonempty AUX captures from both hosts. For Intel PT the test
compares both decoders on each execution's bytes.

Without a trace PMU the required-capture test fails explicitly.
`capture_differential::abba_drain` times a 128 KiB drain from a generated
1 MiB AUX ring and its data ring. It excludes child setup, polling and
hardware acquisition.
`capture_differential::abba_collect` compares the Rust and Vesper collection
loops including anonymous ring setup, 128 KiB of payload, child launch,
release, exit, reaping and cleanup. It requires no trace PMU.

The opt-in `capture::probe_vesper` uses Vesper to choose the first
available trace device and combine its timestamp and branch format masks.
On Linux x86-64 and AArch64, the Vesper perf backend reads the type
and format attributes and, for an absent PMU, the kernel paranoid
setting. It retries interrupted reads and reads to EOF even for files
that report zero size. A missing or unreadable attribute differs from
an empty one. Rust builds the paths, validates UTF-8, trims Unicode
whitespace and translates errors to `CaptureError`. The portable
reader remains available on other targets.
The discovery test compares 117 cases with `capture::probe`, including
both SPE names, invalid type values and every subset of format files.
Additional Linux tests cover non-UTF-8 paths, malformed text, short and
multi-block reads, embedded NULs, read failures and descriptor cleanup.
On supported Linux targets, `capture_command_vesper` connects this discovery
path to Vesper page-count validation and the perf session. The capture
tests compare error precedence on 24 malformed configurations, then use
a synthetic device type to reach the kernel even on machines without a
trace PMU.

The opt-in `ring::vesper` module exposes the generated recorder bindings.
Use `new_recorder`, append with `record_effect`, and inspect `status` for
the oldest retained sequence, eviction count and ring occupancy. Export
requires an explicit redaction policy and key. Writes, obligation hops and
snapshot markers fill the reserved ring slots directly. For digest-only
outcomes each recorder owns preallocated BLAKE3 storage. A successful
reservation provides a contiguous destination for the digest. The
hasher resets after each message and clears its final block and words.
Bundle export and the enumeration of owned events allocate.

Run `bazel test --config=stage2-ports //crates/vesper-chrono:native_recording_allocation`
on Linux to count calls to `malloc`, `calloc` and `realloc` from native
code. The test checks that allocation during recorder construction is
visible, then requires zero calls while recording. It starts with a
65,537-byte digest input, followed by 20,000 rounds of six records and
313 interleaved snapshot markers. The ring suite also compares sealed
bytes against Rust after digest inputs that cross BLAKE3 block and tree
boundaries and after rejected writes.

The overwrite test compares status and sealed bytes after each of 10,000
writes. Another 512 steps include snapshots, clock regression, rejection
and recovery. A separate case checks parented obligation creation, hops,
writes, digest and redaction of fields, images and values. The recorder
must encode creation as Mint even when a parent exists.

The opt-in `checkpoint::vesper::{encode, decode}` adapter passes parked
frames, journal entries, stack offsets and optional byte images to Vesper.
Vesper writes version 2 and reads both versions, verifies the BLAKE3
trailer, and returns the field and requested size on limit errors.
`tests/checkpoint.rs` and `tests/image_checkpoint.rs` compare bytes and
errors against Rust before restoring real fibers from the Vesper result.
`vesper test crates/vesper-chrono/vesper/src/checkpoint.ves` exercises
capture, eviction and Lamport position lookup in the Vesper recorder.
`ActivationCheckpoint::restore_vesper` validates journal requests, data
frame sizes, the rebuilt park and stack words, then checks relocation.
The native fiber ABI owns parking, stack reservation, cancellation
and resumption. `restore` uses the Rust checks.

## Replay from checkpoints

`ReplaySession` accepts a sealed recording or an in-memory `Bundle`.
Vesper checks seek bounds, selects snapshot epochs and plans step-back.
For reverse watches the session indexes sequence numbers by place. Vesper
binary-searches the selected place's writes and the snapshot epochs,
counting comparisons in both searches. A failed lookup leaves the cursor
unchanged.
The host lends event payloads and image bytes to the caller's callbacks
directly from the original bundle. The session exposes the full timeline
and obligation ancestry and returns the original bundle on close.

Replay lends the validated mint parents and sorted truncated IDs to Vesper.
Lineage queries borrow the original hop slices. Provenance lists the oldest
retained ancestor first and identifies an evicted ancestor when present.
The wire encoder checks capacity for the entire chain before writing
batches of up to 64 hops, leaving a short destination untouched.

`replay::vesper::ReplaySession::open_bundle` authenticates the recording,
builds the timeline and indexes obligation chains in Vesper. Pass the
sealed bytes, the 32-byte bundle key and `replay::vesper::bundle_limits()`
or narrower limits. Call `close()` when done. The session owns the decoded
recording and drops it on close.

Use `seek`, `reverse_watch_inout` and `query_linear_lineage_into` to navigate
the recording. `state_at` restores the nearest usable snapshot and runs the
caller's `Replayer` callbacks. `state_at_from` can instead start at sequence
one. `step_back` commits the cursor move only after successful callbacks.
The native bridge transfers up to 64 events and 64 KiB per batch, or one
larger record within the configured payload limit. Rust dispatches the
callbacks in sequence and stops before applying a redacted or digest-only
event for an effect the caller models.

The SimPulse differential compares both replay strategies at every cursor
position, including reverse writes, lineage and step-back. The regression
suite checks history gaps, redaction, malformed images, callback failure,
payload boundaries and authentication failures.

`port_differential::abba_checkpoint_replay` restores 32 snapshots and
replays 64 events of 32 bytes after each snapshot. It includes transfer to
the Rust callbacks and excludes authentication and index construction.
`port_differential::abba_borrowed_replay` measures the same workload
with borrowed event and snapshot bytes.

## Write tracking

The [write-watch host](vesper/write-watch/README.md) uses the same Linux
registration and scan code as the opt-in tracked arena. The shared
`@vesper/chrono-arena` library merges pending and newly dirty shards and
provides the arena operations used by that host. Default fiber and
arena constructors use `vesper-fiber-abi`.
