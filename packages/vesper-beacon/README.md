# Beacon core

`@vesper/beacon` is the bounded host tracing library of
[manuscript §34](../../docs/manuscript/README.md): W3C `traceparent`, a span
pool, a telemetry ring and two fixed-size histograms. It does not integrate
compiler effects, Pulse, Prism, fibers, the evidence vector or Forge schemas.
[`@vesper/beacon-arrow`](../vesper-beacon-arrow/README.md) exports its records
as Arrow IPC and OTLP.

The caller owns every piece of state: fixed-size arrays and `copy` structs that
it passes to each function. Nothing in the package allocates. Vesper has no
`u128`, so 128-bit trace ids and sums are (high, low) word pairs. A call that
raises an error leaves the state unchanged.

## Trace context

`parse_traceparent_55` accepts exactly the v00 field value: lowercase hex, three
hyphens, and nonzero trace and span ids. It rejects whitespace, repeated header
values, appended extensions, other versions and truncated input, and its errors
carry byte offsets. Reserved flag bits are kept as opaque values; `sampled`
reads bit 0. `span_context_new` validates ids and `format_traceparent` writes
the canonical 55 bytes. The package has no `tracestate` or HTTP header
normalization, and neither parsing nor formatting has a timing guarantee.

## Spans

A pool is a `PoolState` with one byte per live span. `pool_start_span` takes an
explicit parent and the caller's Unix and monotonic timestamps, and returns an
`OpenSpan`. `span_finish` enqueues one record in the ring and frees the slot. It
raises for a full ring or a clock that runs backwards, and the span stays live,
so the caller can retry or finish it as cancelled. `pool_unclosed_count` counts
the live slots; a span that is never finished keeps its slot.

Span ids are unique within a pool's lifetime and an exhausted id space does not
wrap. A child never takes its imported parent's id. The package supplies no
entropy and no globally unique ids, so callers coordinate namespaces between
pools and with remote producers.

The ring is a FIFO that never overwrites. `ring_drain` moves the oldest records
into the caller's array. `ring_prefix_len`, `ring_record` and `ring_pop_front`
let an exporter read a prefix and remove it only once it is written. Records
hold fixed enums and numbers, never strings or secret payloads.

## Histograms

`histogram_record` accepts every `u64` value:

- 0 to 15 have exact singleton bins.
- Each octave from 2^4 to 2^63 has eight equal-width bins.
- `bin_range` gives a bin's inclusive interval; the last ends at the largest
  `u64`. Nothing is clamped.
- The lower end of a bin is within 12.5% of every value in it.
- Each bin keeps the last span id recorded in it as an exemplar.
- A count that would overflow raises before anything changes.

`exp_record` fills a base-2 exponential histogram of at most 160 buckets. It
starts at scale 20 and halves the resolution when a value does not fit.

## Tests

`tests/executable/beacon-core` replays recorded calls on the histograms, the
`traceparent` codec, the span pool and the ring. `aspect acceptance
test-goldens` builds and runs it with the other replays.
