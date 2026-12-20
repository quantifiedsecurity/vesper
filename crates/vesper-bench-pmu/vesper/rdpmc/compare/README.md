# Pinned Linux hardware counter comparison

This test runs one warmed workload under the Rust host observer and the Vesper
observer built by two Vesper compilers: the standalone Stage 2 compiler and a
second reference compiler. All three call the same system zlib
`crc32_z` function with seed zero on 8 MiB filled with byte 83. Each process
first checks the checksum without an observer, then measures the call once
with paired perf events and once with RDPMC. The checksum must equal
3,897,872,461 every time.

The current Rust host observer calls Vesper for Linux group decoding.
For an independent comparison of the decoder itself, run the
[`live_group_parity` test](../../../README.md#group-read-provider), which
passes identical kernel bytes to Vesper and the Rust test oracle.

## Run the comparison

Use Linux x86-64 with permission to open user-space cycles and instructions
events and read mapped PMU counters. The comparison needs zlib development
files, libatomic, taskset and GNU od. Both compilers must be native
executables. Set `VESPER_PORT_COMPILER` to the standalone compiler before
building the Rust oracle; the benchmark crates use it to build their Vesper
code. From the repository root, run each command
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

## Recorded measurement

[epyc-4344p.csv](epyc-4344p.csv) holds a run on logical CPU 6 of an AMD EPYC
4344P (Linux, `perf_event_paranoid=1`, Rust release mode): 96 successful
processes and 192 measured windows. The median Vesper/Rust ratios were:

| Compiler | Provider | Instructions | Cycles |
| --- | --- | ---: | ---: |
| Stage 2 | perf group | 0.9999973 | 0.9984092 |
| Stage 2 | RDPMC | 1.0000450 | 1.0013324 |
| Reference | perf group | 0.9999946 | 0.9972132 |
| Reference | RDPMC | 1.0000259 | 0.9974229 |

Each counter includes the caller and observer instructions around the
common workload. Paired cycle ratios ranged from 0.824 to 1.300, so
scheduling and clock variation make them unsuitable for estimating the cost
of the observer itself. The comparison does not qualify other processors or
macOS KPC.
