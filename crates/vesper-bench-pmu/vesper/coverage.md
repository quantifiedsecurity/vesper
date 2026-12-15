# Counter provider coverage

The production consumer in `crates/vesper-tools/src/bench.rs` installs
`CountingAllocator`, chooses a core provider and optionally opens an
extended event set. The Vesper benchmark runner can probe Linux events.
It does not yet replace those observers. The Rust crate still needs the
benchmark observer traits, libc, the port ABI and the build harness.

The Linux release suite has 45 tests with ignored tests enabled. The
groups below partition that suite. Counts include hardware tests which
accept an explicit unavailable result. They cannot establish live parity.

| Rust tests | Count | Vesper comparisons and remaining work |
| --- | ---: | --- |
| `events::tests` | 11 | Generic encodings, format parsing and bit placement have differential tests and an ABBA measurement. The Vesper parser matches all seven event names, ordered alias lists and core-device classification on fixtures and available sysfs entries. The opt-in resolver matches all fields and unavailable reasons over 637 fixture cases and seven host sysfs requests. |
| `delta_tests` including `windows` | 5 | Shared delta, busy, exhaustion, ownership, rejected and stale token behavior, failed reads and timing. The scoped gate compares 6,250 boundaries. |
| `linux::tests` | 5 | The Linux group, RDPMC and extended providers share Vesper builders that matched all 64 bytes on 168 attribute fixtures per compiler. The test packs the fields from the binding. Compare the syscall wire layout, independent read fixtures, full-width accounting and partial descriptor cleanup through the provider. |
| `linux::authority_tests` | 3 | Session guards cover thread ownership, exhaustion and stale authority for direct counters. Paired perf sessions reject reuse on six injected edge failures including disable errors. Actual failed ioctl cleanup still requires a host comparison. |
| `linux::extended_tests` | 6 | The two decoder and delta comparisons exercise the original read ordering and scheduling rules. Unresolvable event handling and set-bound tokens still need observer integration. |
| `rdpmc::tests` | 4 | Metadata comparisons exercise denied, unscheduled and malformed pages, width and offset arithmetic. Window tests reject multiplexing. The scripted Vesper retry check covers a stable sequence, five changes, success on attempt 1,024, full contention and odd sequence refusal on both architectures. Live mapping remains unverified. |
| Allocation unit and integration tests | 2 | The Vesper allocation observer passed three evaluator tests for installation, window ordering, replay, missing evidence, regression and overflow. The host allocator and live thread accounting remain Rust. |
| Provider integration tests | 4 | Perf group, extended events, RDPMC and KPC require live same-host comparisons, including typed reasons when unavailable. |
| Compile-fail examples | 5 | Linear resources and owner checks cover part of the contract. Verify transfer rejection for PerfGroup, Snapshot, CounterDelta, RdpmcCounters and KpcCounters separately. |

## Sysfs encoding

The candidate resolves terms against parsed format rows and packs both
configuration words. Each compiler passed 1,053 comparisons including
Unicode whitespace, bare terms, decimal and hexadecimal overflow, full
width values, split fields and malformed input. Failures returned matching
reasons and no partial configuration. The opt-in `resolve_event_vesper` requests one file at a time in device and alias order. It returns the first present alias or its metadata error. Rust provides device I/O and builds the public source string. Vesper parses the format rows into an owned table and looks up the most recently accepted value for a duplicate name. A malformed replacement returns its parsing error before changing the table. The default resolver still runs in Rust.

The release `abba_sysfs_resolution` benchmark used nine ABBA rounds on CPU 6
with 4,096 fixture lookups per arm. Standalone Stage 2 took 2.259× the default
resolver time for Intel slots, 2.777× for Arm backend-bound slots and 2.649×
for Arm SIMD. These compare resolver paths including table construction.
Both use the existing Vesper format parser. The benchmark opens no counters.

## Extended events

The Vesper decoder accepts the kernel group header and one through eight
value/ID pairs. It checks the full input before writing caller storage.
For every group size the comparison rotates kernel order, checks every
prefix including the full read, flips every individual bit and appends a
trailing byte. Including the empty request gives 37,225 comparisons.
The delta suite crosses 54 snapshots with each other, including zero
counts, regressions, partial scheduling and different vector lengths.
Both compilers matched Rust on all 2,916 combinations. Neither test
opens a hardware counter.
