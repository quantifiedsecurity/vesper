# @vesper/chrono-perf

The Linux `perf_event_open` edge of
[`@vesper/chrono-capture`](../vesper-chrono-capture): the system call, the data
and AUX mappings, the ring header and the drains, through direct C library
imports. The syscall number of each architecture is in
`perf-linux-x86_64.vsys` and `perf-linux-aarch64.vsys`.

`perf_start` opens and maps the event of a child, and `perf_drain_child` copies
the trace out until the child exits, then releases the mappings and the
descriptor. The wait observes only the named child (`waitid` with `WNOWAIT`),
so its exit status stays with the caller. A data record stays in the ring until
all of it is published.

`tests/executable/chrono-capture` replays the drains on memory files laid out
like the kernel's rings.
