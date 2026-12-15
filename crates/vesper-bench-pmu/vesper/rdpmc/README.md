# Linux x86-64 RDPMC smoke test

Use `aspect acceptance test-host-packages --compiler /path/to/vesper`,
or `aspect acceptance test-host-packages --stage2 bazel-bin/vesper-cli.wasm`
with Wasmtime on PATH. Both builds link libatomic. The private linear
page owner keeps the perf mapping alive until the group has been read.

The probe opens a perf group through `@vesper/bench-pmu`. It samples
the mapped seqlock with acquire loads, copies the 56-byte metadata
prefix, checks user-counter access, index and width, then verifies the
sequence before and after RDPMC. A changed or odd sequence causes a
bounded retry. A successful run requires both samples to be ordered and
bounded by the subsequent group read.

Run the pure metadata comparison with
`vesper test crates/vesper-bench-pmu/vesper/rdpmc --link-search /path/to/gcc/lib`.
Use the directory containing `libatomic.so` reported by
`cc -print-file-name=libatomic.so`. It compared 201 snapshots with
`read_perf_page_once`, including permissions, scheduling, widths from
0 through 65 and negative sign extension. All matched.

The reference compiler and standalone Stage 2 emitted Linux executables.
Both returned 77 on the unprivileged test host, so live counter readings
remain unverified. No kernel settings were changed. Stage 2 package
checking declines a function in the existing bench-pmu dependency
(graph analysis is partial in lint). Native object emission succeeds.
Exit 1 reports an inconsistent read and 0 requires the live comparison.
