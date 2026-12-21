# @vesper/chrono-capture

The raw hardware branch trace of one child process, through `perf_event_open`
on Linux.

`probe(root)` reads the perf PMUs under a sysfs directory (normally
`SYSFS_PMU_ROOT`) and answers the first of `intel_pt`, `cs_etm`, `arm_spe_0`
and `arm_spe`, with its event type and the `config` bits of its timestamp and
branch formats. `capture_command(root, program, args, config)` traces
`program` from its `exec` to its exit and answers the AUX bytes, whether trace
data was lost, and the exit code.

Without a trace PMU, or when the kernel refuses the event, the answer is
`CaptureError::Unavailable` with the reason. Live capture needs a trace PMU and
`CAP_PERFMON` or `perf_event_paranoid <= 1`.

The child starts as `sh -c 'read _ ; exec "$0" "$@"'`, so that the event is
armed on its pid before the program's `exec`. The ring mappings and drains are
[`@vesper/chrono-perf`](../vesper-chrono-perf).

`tests/executable/chrono-capture` covers discovery, the order of the checks and
the ring drains on temporary sysfs trees and memory files.
