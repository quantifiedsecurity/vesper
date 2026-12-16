# Pinned Linux hardware counter comparison

This test runs one warmed workload under the Rust, standalone Stage 2 and
reference-compiled Vesper observers. All three call the same system zlib
`crc32_z` function with seed zero on 8 MiB filled with byte 83. Each process
first checks the checksum without an observer, then measures the call once
with paired perf events and once with RDPMC. The checksum must equal
3,897,872,461 every time.

## Reproduce the run

Use Linux x86-64 with permission to open user-space cycles and instructions
events and read mapped PMU counters. The comparison needs zlib development
files, libatomic, taskset and GNU od. Both compilers must be native
executables. Set `VESPER_PORT_COMPILER` to the standalone compiler before
building the Rust oracle. The repository uses it for the existing Vesper
ports in the benchmark crates. From the repository root, run each command
separately. Replace the compiler paths and select an allowed logical CPU.

```
cargo +1.100.0 build --release --locked -p vesper-bench-pmu --example pmu_compare
aspect acceptance compare-pmu --stage2 /path/to/standalone/vesper --reference /path/to/reference/vesper --oracle target/release/examples/pmu_compare --cpu 6 --output target/pmu-compare.csv
```

The task checks and builds the Vesper package with both compilers. It
requires successful processes, complete output, identical checksums and
positive counter values. An unavailable PMU fails this hardware-only task.
Each Vesper record has three little-endian u64 fields for the checksum,
cycles and instructions. The Rust example prints the same fields in decimal.

Each compiler gets twelve ABBA rounds. Every four consecutive rows of its
CSV contain Rust, candidate, candidate and Rust in that order. The compiler
that runs first alternates each round. For each counter, divide the sum of
the two candidate values by the sum of the two Rust values in the round.
The table reports the median of those twelve ratios.

## AMD EPYC 4344P measurements

Both runs used logical CPU 6 on Linux 7.0.0-44-generic, with
`perf_event_paranoid=1`, Rust 1.100.0 release mode and the providers from
`e081c0978`. The SHA-256 digest of the linked system libz.so was
`27fa6c6cb94fb5b099ead61758a300dbc392d1dbf307fff6c16a9b8e57fdc9de`.
Each run produced 96 successful processes and 192 measured windows.

| Capture | Compiler | Provider | Instructions | Cycles |
| --- | --- | --- | ---: | ---: |
| [Qualification](epyc-4344p.csv) | Stage 2 | perf group | 0.9999973 | 0.9984092 |
| Qualification | Stage 2 | RDPMC | 1.0000450 | 1.0013324 |
| Qualification | Reference | perf group | 0.9999946 | 0.9972132 |
| Qualification | Reference | RDPMC | 1.0000259 | 0.9974229 |
| [Initial probe](epyc-4344p-initial.csv) | Stage 2 | perf group | 1.0000056 | 0.9637804 |
| Initial probe | Stage 2 | RDPMC | 1.0000535 | 0.9956901 |
| Initial probe | Reference | perf group | 1.0000030 | 0.9972743 |
| Initial probe | Reference | RDPMC | 1.0000344 | 0.9963565 |

The initial local probe supplied zero in the Rust completion record's
unused elapsed-time field. The committed example measures elapsed time
with `Instant`, adding clock reads to the Rust window. The qualification
CSV was recorded with that example and the Aspect task. The initial
CSV preserves the earlier measurements with the same column headings.

These observations establish real group reads and mapped RDPMC on this
host. Each counter includes the caller and observer instructions around
the common workload. Paired cycle ratios ranged from 0.824 to 1.300 in
the qualification run. Scheduling and clock variation make those ratios
unsuitable for estimating the cost of the observer itself. This comparison
does not qualify other processors, macOS KPC or a default switch.
