# Linux user-space performance counters

Use `aspect acceptance test-host-packages --compiler /path/to/vesper`,
or `aspect acceptance test-host-packages --stage2 bazel-bin/vesper-cli.wasm`
with Wasmtime on PATH. Both builds link libatomic.

The reusable `@vesper/bench-rdpmc` package lives in `counter/`. Call
`start(origin)` with a unique session ID to open the group and map both
cycles and instructions. Pair `before_window` and `after_window` on the
opening thread. Consume the handle with `finish` to read the group and
release both mappings and descriptors. A completed window requires
positive deltas, a positive monotonic interval and matching enabled and
running times for both events. A failed final read consumes the token.
The two counters are sampled separately. Each has its own sequence lock.

For pinned events enabled at creation use `start_x86` with the same
window calls, or `start_arm` with `arm_before_window` and
`arm_after_window` on Linux AArch64. Release these sessions with
`close`. They do not request group readback. Both paths use the host
page size and allow up to 1,024 attempts per sample. The Arm probe in
`arm/` requests long counters and user access. It accepts event indices
1 through 31 and uses the cycle register for index 32. The evaluator
compared indices 0 through 34 against the existing page reader.
Standalone Stage 2 emitted an AArch64 object with PMCCNTR_EL0 and
PMSELR_EL0/PMXEVCNTR_EL0 accesses and instruction barriers. Live Arm
counter access still requires a Linux AArch64 host with PMU access.

## Extended events

Pass one through eight resolved `ExtendedEncoding` values to
`open_extended_x86` or `open_extended_arm` with a unique session origin.
The first event leads the group. Put slots before backend-bound slots.
The opener checks nonzero, distinct IDs and validates an initial group
read. Failure releases the descriptors in reverse order.

Use `begin_extended` and `end_extended` on the opening thread. A valid
completion consumes the generation even if the disable or final read
fails. Results follow the input order, and a multiplexed window is
rejected. Consume the linear handle with `close_extended`.

The probes attempt an unpinned extended cycles and instructions group
before the pinned pair. On this host both compiler builds received
EACCES on the first open. Injected descriptor numbers exercised the
cleanup calls after failed member acquisition and ID lookup. These
checks do not establish successful counter reads.

The x86-64 probe opens a perf group through `@vesper/bench-pmu`. It samples
the mapped seqlock with acquire loads, copies the 56-byte metadata
prefix, checks user-counter access, index and width, then verifies the
sequence before and after RDPMC. A changed or odd sequence causes a
bounded retry. A successful run requires both samples to be ordered and
bounded by the subsequent group read.

Run the pure metadata comparison with
`vesper test crates/vesper-bench-pmu/vesper/rdpmc/counter --link-search /path/to/gcc/lib`.
Use the directory containing `libatomic.so` reported by
`cc -print-file-name=libatomic.so`. It compared 201 snapshots with
`read_perf_page_once`, including permissions, scheduling, widths from
0 through 65 and negative sign extension. All matched.

The reference compiler and standalone Stage 2 emitted Linux executables.
Both returned 77 on the unprivileged test host, so live counter readings
remain unverified. No kernel settings were changed. The original Stage 2
checker skipped the atomic loads in the bench-pmu dependency. With the
atomic load checks from #7890 and an explicit full slice of the mapped
page, the rebuilt CLI checked bench-pmu, rdpmc/counter and rdpmc without
diagnostics. It rejected Release and nonliteral load orders with E0820.
Exit 1 reports an inconsistent read and 0 requires the live comparison.

Both probes also open an independent paired group using
`open_x86_group` or `open_arm_group`. The initial disabled read checks the
kernel record. `begin_group` records a snapshot and enables the group.
`end_group` disables it and checks the scheduled interval before returning
counts. A rejected owner or stale token leaves the active window alone.
Any failed read, control operation or accounting check prevents reuse.
Consume the session with `close_group` even after errors. Closing from a
fork child releases its descriptors without disabling the parent's group.
The caller supplies a distinct origin for each session.
