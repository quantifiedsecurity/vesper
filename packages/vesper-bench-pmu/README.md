# Hardware performance counters

`@vesper/bench-pmu` and the packages under this directory observe real
hardware counters around benchmark windows. `vesper bench` uses them through
`@vesper/bench-run`. Nothing falls back to a clock: a counter that can't be
read is reported as unavailable, with a reason.

| Provider | Mechanism | Targets |
| --- | --- | --- |
| Group read (`.`) | `perf_event_open` group, enable, disable and read system calls per window | Linux little-endian x86_64 and AArch64 |
| RDPMC (`.`, `rdpmc/counter`) | pinned events read in user space under the perf mmap page sequence lock | Linux x86_64 and AArch64 |
| KPC (`kpc/provider`) | kperf fixed thread counters through `dlopen`; root only | macOS AArch64 |

## Packages

- `@vesper/bench-pmu` ([`src`](src), with the Linux implementation in
  [`src-linux`](src-linux)): hardware-counter math, event encoding, sysfs
  format parsing, perf group-read decoding, extended event groups and the
  perf mmap sequence lock.
- `@vesper/bench-pmu-events` ([`events`](events)): event names, encodings and
  `perf_event_attr` records, group-read decoding, and counter window and
  allocation accounting. [`tests/goldens/bench-pmu`](../../tests/goldens/bench-pmu)
  replays its recorded answers.
- `@vesper/bench-alloc` ([`alloc`](alloc)): folds counting-allocator evidence
  for the measuring thread.
- [`rdpmc`](rdpmc/README.md) and [`kpc`](kpc/README.md): Linux RDPMC and macOS
  kperf counter windows, exercised by `aspect acceptance test-host-packages`.
- [`probe`](probe): measures one bounded workload with the group provider.

## Group reads

The group provider opens cycles and instructions as one pinned group on the
current thread and excludes kernel and hypervisor execution. A read is checked
for its exact size, both event IDs, the enabled and running times and every
delta. A window is usable only with positive counts and equal, positive
enabled and running intervals. Partly scheduled counts are refused and never
scaled.

Counts include the observer's own boundary instructions, so they aren't a
measurement of the workload alone. A successful read on one host says nothing
about another host, about allocation or about SIMD.

Run the probe on Linux:

```
vesper build packages/vesper-bench-pmu/probe -o pmu-probe
./pmu-probe
```

It exits 0 after a measured window with positive counts, 2 when the host
doesn't provide the counters, and 1 on any other failure.
