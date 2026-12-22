# Vesper Chrono

Vesper Chrono ([manuscript chapter 23](../../docs/manuscript/README.md)) records
effects, answers time-travel queries and tracks the provenance of linear
obligations.

`@vesper/chrono`, in this directory, is portable:

* `wire`: the §22.2 `ChronoEventWireHeader` (32 bytes) and companion records.
* `ring`: the bounded, always-on flight recorder with overwrite-oldest
  semantics and snapshot epochs over caller-provided state images. It does not
  allocate after construction.
* `timeline`: the ordered index of `inout` writes, with O(log N) reverse
  watchpoints.
* `lineage` and `mutable_lineage`: monotonic obligation ids and full provenance
  chains (mint, sink moves, projections, handoffs, discharge, leak).
* `redact` and `bundle`: secret and `@pii` scrubbing before `.vchrono`
  serialization, and a keyed-BLAKE3-authenticated bundle format.
* `replay`: the linear `ReplaySession`: reverse watch, lineage queries and
  step-back by replay from the nearest snapshot. A caller rebuilds state from a
  snapshot and applies records, and `record_is_opaque` names the records that
  hold no bytes to apply.
* `simpulse`: recording SimPulse events into a flight recorder, and the
  recording's seed metadata.
* `ipt` and `ipt_flow`: the Intel PT packet decoder (every packet kind the
  instruction trace uses, all IP-compression modes) and the flow reconstructor,
  which walks a code image with the `x86` decoder.
* `ete`, `formatter` and `ete_flow`: the Arm CoreSight ETE / ETMv4 element
  decoder, trace formatter removal and AArch64 flow reconstruction.
* `hwpath`: maps reconstructed branches onto effect records by TSC interval, so
  a reverse watchpoint names the instruction-level path to a write.
* `checkpoint`: the format of activation checkpoints and their verification.
* `arena`: checkpoint arenas, keyframes and incremental deltas.

The packages around it hold the parts that call an operating system, and the
parts with other dependencies:

| Package | What it does |
| --- | --- |
| [`@vesper/chrono-bundle`](../vesper-chrono-bundle) | wire records, recorder, redaction and bundles |
| [`@vesper/chrono-arena`](../vesper-chrono-arena) | dirty shard arithmetic |
| [`@vesper/chrono-simpulse`](../vesper-chrono-simpulse) | drains a SimPulse kernel's journal into a recorder and rebuilds it |
| [`@vesper/chrono-region`](../vesper-chrono-region) | memory whose written pages the machine records |
| [`@vesper/chrono-tracked`](../vesper-chrono-tracked) | the tracked arena |
| [`@vesper/chrono-tracked-async`](../vesper-chrono-tracked-async) | the tracked arena over Linux asynchronous write protection |
| [`@vesper/chrono-watch`](../vesper-chrono-watch) | Linux `userfaultfd` write protection and `PAGEMAP_SCAN` |
| [`@vesper/chrono-probe`](../vesper-chrono-probe), [`-probe-os`](../vesper-chrono-probe-os) | which write-tracking mechanisms the host offers |
| [`@vesper/chrono-activation`](../vesper-chrono-activation) | native activation checkpoints of parked fibers |
| [`@vesper/chrono-activation-watch`](../vesper-chrono-activation-watch) | the stack pages each activation writes (Linux) |
| [`@vesper/chrono-capture`](../vesper-chrono-capture), [`-perf`](../vesper-chrono-perf) | live hardware branch capture through `perf_event_open` |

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

## Decoders

`ipt::decode_packets` and `ete::decode_elements` decode a whole buffer and fail
on the first malformed or truncated packet. `ipt::next_packet` and
`ete::next_elements` decode one packet at a time, so a caller keeps everything
before it. To start at the first synchronization packet, use
`ipt::pt_decoder_from_psb` or `ete::ete_decoder_from_sync`. The ETE default
assumes 8-bit VMIDs; a `VmidWidth` selects wider ones.

The x86 decoder's decision tables are in
[`src/x86_tables.ves`](src/x86_tables.ves).

## Checks

| Check | Command | What it covers |
| --- | --- | --- |
| [`tests/goldens/chrono`](../../tests/goldens/chrono) | `aspect acceptance test-goldens` | recorded calls of the package's exports |
| [`tests/executable/chrono-x86-iced`](../../tests/executable/chrono-x86-iced) | `aspect acceptance test-goldens` | 20 million x86 cases against the digest of iced-x86 1.21.0 |
| [`tests/executable/chrono-lineage-model`](../../tests/executable/chrono-lineage-model) | `aspect acceptance test-goldens` | lineage verdicts on generated logs |
| [`tests/executable/chrono-capture`](../../tests/executable/chrono-capture) | `aspect acceptance test-goldens` | PMU discovery, capture order and ring drains |
| [`tests/native/chrono-record-alloc`](../../tests/native/chrono-record-alloc) | `aspect acceptance test-chrono-record-alloc` | recording allocates nothing once the recorder is warm |
| [`tests/executable/chrono-recorded-traces`](../../tests/executable/chrono-recorded-traces) | `aspect acceptance test-goldens` | published recordings and pinned library sweeps, described below |
| [Lean models](../../lean/ChronoReplay.lean) | `aspect ci check-chrono-lean-models` | replay and lineage models, and their verdicts on generated logs |
| [host checks](../../.aspect/host-packages.axl) | `aspect acceptance test-host-packages` | the tracked arenas, region faults, checkpoints and library operations on a live host |

## Recorded traces and library sweeps

`tests/executable/chrono-recorded-traces` reads files that are not kept in this
repository. Each variable names one set, and an unset variable skips its set:

```sh
vesper build tests/executable/chrono-recorded-traces -o target/chrono-recorded-traces
VESPER_LLDB_INTELPT=path/to/intelpt-trace target/chrono-recorded-traces
```

| Variable | Contents |
| --- | --- |
| `VESPER_LLDB_INTELPT` | [LLDB's intelpt-trace directory at llvmorg-20.1.8](https://github.com/llvm/llvm-project/tree/llvmorg-20.1.8/lldb/test/API/commands/trace/intelpt-trace) |
| `VESPER_OPENCSD_SNAPSHOTS` | [OpenCSD's `decoder/tests/snapshots`](https://github.com/Linaro/OpenCSD/tree/212cb7a24992c09c591425bfb78fb09de628ede4/decoder/tests/snapshots) at that revision |
| `VESPER_CHRONO_LIBC` | the glibc image below |
| `VESPER_CHRONO_ELF_DIR` | a directory holding the other images below |

The sweeps compare the x86 decoder with iced-x86 1.21.0 on the `.text` section
of these images, identified by their SHA-256 digests:

| ELF image | Instructions | SHA-256 |
| --- | ---: | --- |
| libc.so.6 | 392,444 | `84039e504775f21108120293af37094656c586ae974c9b9b13aae26463e4a476` |
| libm.so.6 | 144,129 | `5b6e6e88a31ee02d3b4587bdfe7a116a4cb21b941b1b3af09d03ff59b2212cb0` |
| libsqlite3.so.0 | 281,493 | `2c3dd04f2f8b26884b18ca6cbca5831271412f86ba9ec1986520bc18e8ff1b40` |
| libzstd.so.1 | 169,322 | `c10ce8c1a4417fc10e1b7ac4fa1d6df16da13335f5d613d17a60253b106252a9` |
| libstdc++.so.6 | 331,036 | `131f4348936e57fe0dbc4aa5ea3cf6299795bee082349be9d5bd5adf595ca768` |
| libvulkan_lvp.so | 1,201,287 | `e50da6c31077f2f255daf5494c9bd903092b367ea1739b21cfe32469661f7c59` |
| libLLVM.so.22.1 | 17,320,409 | `ec38027999722196fd214aa7648caa5b8e27b20ee253e2ca3114d48d5f376288` |

The Platforms workflow runs the tracked arena, checkpoint and library checks on
macOS and Windows. Activation byte images restore only in the capturing process
and thread. Live PT and ETE acquisition needs hardware qualification.
