# Beacon Arrow IPC and OTAP adapter

Two allocating host exporters live here. The `otap` module (below) speaks the
OpenTelemetry Arrow Protocol. The original top-level API writes a complete
standard Apache Arrow IPC **stream** (schema message, one record batch including
empty batches, EOS) with a custom, versioned span schema `vesper.beacon.spans/1`;
that API is unchanged and is not OTAP. The dependency-free `no_std` Beacon core stays
separate. No zero-allocation, SIMD, fiber/evidence propagation, DMA alignment,
canonical-byte uniqueness, or performance claim is made.

Direct production dependencies are pinned Apache `arrow-array`, `arrow-schema`,
and `arrow-ipc` **56.2.0** (`arrow-buffer` 56.2.1), plus `prost` 0.14.6 for the
OTAP protobuf messages and `hmac` 0.12.1 / `sha2` 0.10.9 for PII fingerprints. `arrow-ipc` is built
with only its `zstd` feature (OTAP buffer compression; the original
top-level API writes uncompressed streams), with `zstd` 0.13.4 and
`flatbuffers` 25.12.19 for Beacon's own bounded decompression, `ciborium`
0.2.2 for structured attribute values and `loona-hpack` 0.4.3 for gRPC
headers. A different implementation, `arrow2` **0.18.0** with `io_ipc`,
is a development dependency for independent decoding and the self-checking
example. Root registration and the shared lock file are coordinator-owned.

The span stream is written by the Vesper package in `vesper/` (Rust-exit
wave SH6, lane 18, #1413), linked through `port/binding.rs`. It lays the
stream out byte for byte as the pinned `arrow-ipc` 56 `StreamWriter` does
(64-byte alignment, metadata V5); `tests/span_stream_differential.rs` keeps
the arrow-rs writer as the oracle. The Rust side only plans and fills the
columns.

`export_batch(&ColumnBatch<N>, limits)` borrows and preserves its source on
success or failure. `export_ring(&mut TelemetryRing<N>, max_rows, limits)` exports
up to the requested prefix and removes it **only after** complete serialization
and EOS succeed. `plan_batch` / `plan_ring` provide checked logical reservations
without allocation. A too-small budget leaves every record queued in its
original order for retry. `max_rows` in the export function selects the prefix;
`limits.max_rows` rejects an oversized selected prefix. No automatic splitting
or dropping occurs. Empty input emits a readable zero-row batch.

The core's `records()` iterator and `try_consume_prefix` callback borrow the
actual current ring. There is no separately committed snapshot or stale prefix
token. Rust's exclusive mutable borrow prevents ring mutation between selection
and successful removal; failed callbacks leave the queue unchanged.

All twelve fields are nonnullable:

| Column | Arrow type | Meaning |
| --- | --- | --- |
| trace_id_hi, trace_id_lo | UInt64 | High/low numeric halves of the full u128 ID |
| span_id, parent_span_id | UInt64 | Full IDs; parent 0 means no parent |
| start_unix_ns, duration_ns | UInt64 | Full unsigned nanoseconds; no i64 timestamp narrowing |
| trace_flags | UInt8 | All eight bits preserved, including opaque reserved bits |
| schema | UInt8 | 0=request, 1=storage_append, 2=background |
| status | UInt8 | 0=ok, 1=error |
| error_code | UInt8 | 0=none, 1=invalid_input, 2=storage, 3=timeout, 4=cancelled |
| attribute_kind | UInt8 | 0=none, 1=item_count, 2=byte_count, 3=redacted |
| attribute_value | UInt64 | Full count value; zero for none/redacted |

Schema metadata stores the version, code mappings, and constant `[REDACTED]`
marker. No secret payload or arbitrary string is accepted or formatted. Enum
mappings are explicit matches, independent of Rust discriminant layout. Arrow
metadata V5, 64-byte **relative buffer offsets**, and no dictionaries are used.
This does not promise that an output Vec's address is 64-byte aligned.

Budgets are checked before any adapter/Arrow value buffers are constructed:

- A hard ceiling of 65,536 selected rows applies even if callers request more.
- Attribute bytes count typed logical payloads: 8 for item/byte counts, 10 for a
  redacted marker, 0 for none. Fixed attribute columns are also counted below.
- For `n` rows and `b=ceil(n/8)`, values occupy `V=61*n` logical bytes. The pinned
  writer emits twelve all-valid bitmaps, and up to 63 padding bytes for each of
  24 value/validity buffers: conservatively `B=V+12*b+1512` body bytes.
- Intermediate reservation is `V+B+b+4*65536`: values plus encoded body, one
  temporary bitmap, and four fixed metadata/control allowances for this fixed
  primitive schema. No user-controlled metadata or dynamic-width data is used.
- Output reservation is `B+2*65536+24`, including fixed schema/batch metadata and
  framing. The budget must admit this conservative reservation, which can be
  substantially larger than actual output, especially for empty/small batches.
- The output Vec is allocated once, at the stream's exact length, which must
  fit the output reservation; the writer never grows it.

These are **logical data reservations**, not allocator capacity, total heap,
RSS, or OOM guarantees. Arrow can allocate internal descriptors/buffers; allocator
rounding, spare capacities, object headers and caller-owned ring/batch storage
are outside these logical byte counters. The fixed metadata allowances apply
only to this pinned writer and twelve-column schema; library/schema changes
must revisit them. All returned errors preserve input; process abort on OOM is
not recoverable. `try_reserve_exact` failures in adapter-owned vectors are
reported, while library-returned errors retain their Arrow category.

Run:

```sh
cargo run --manifest-path crates/vesper-beacon-arrow/Cargo.toml --example bounded_export
```

The example first rejects an insufficient budget, retries the retained cancelled
span, then uses arrow2 to verify every decoded field including u64 boundary
values. Tests independently compare all columns/code metadata for success,
every error code, cancellation, every typed attribute, empty/partial batches,
bitmap boundaries and the hard row ceiling. Descriptor tests check lengths,
null counts, 64-byte offsets and body bounds. This is interoperability evidence,
not a general untrusted Arrow validator or a Grammar ([manuscript §30](../../docs/manuscript/README.md)) implementation.

## Vesper OTAP candidates

Three additional Loom packages run alongside the Rust OTAP implementation.
Rust still plans columns, manages schemas and dictionaries, and supplies the
production client and server. The following tests exercise the candidates
directly through their generated native bindings.

* `vesper/ipc` handles V5 streams with the OTAP eight-byte alignment. Keep a
  `Stream` per schema ID. Feed each complete IPC message to `stream_next`,
  advancing by the returned byte count. Zero indicates a terminal error.
  The reader verifies node lengths, validity bitmaps, offsets, dictionary
  indices and UTF-8, and decompresses Zstandard buffers with a shared 64 MiB
  budget per batch. Callers retain dictionary values between messages.
  To write batches, initialize a separate stream with the shared schema via
  `stream_next`, then pass node pairs, buffer ranges and unpadded data to
  `stream_encode`. The writer constructs FlatBuffer tables, aligns the
  buffers and optionally applies Zstandard. `:ipc_differential` compares
  uncompressed output byte for byte and decodes the compressed output with
  Arrow Rust for logs, metrics and traces.
* `vesper/values` reads and writes structured OTAP CBOR cells as preorder
  node pairs plus a byte pool. `:cbor_differential` checks the encoding
  against ciborium, including all half-precision bit patterns.
* `vesper/grpc` drives one bidirectional gRPC call per HTTP/2 connection.
  Pass received plaintext to `call_feed` and send the bytes from `call_drain`.
  Once SETTINGS are acknowledged, `call_start` opens the stream.
  `call_send` queues a protobuf message, and `call_next` and `call_status`
  expose received messages and OTAP acknowledgements. The implementation
  negotiates a zero HPACK dynamic table and sends uncompressed gRPC messages.
  Linux `:grpc_differential` supplies a connected descriptor, runs TCP I/O
  through Pulse and uses the Vesper TLS client with a pinned certificate,
  public key and ALPN `h2`. The peer is a tonic server on loopback.

Run the optional real collector test with the absolute path to an
`otelcol-contrib` binary accessible to the test. This test starts a loopback
receiver, sends a log batch rebuilt by the IPC writer and the OTAP protobuf
codec, and checks the acknowledgement and exported JSON. It was exercised
with Collector Contrib 0.165.0.

```sh
bazel test //crates/vesper-beacon-arrow:grpc_differential --test_env=VESPER_OTELCOL --test_arg=--include-ignored
```

## OTAP (`vesper_beacon_arrow::otap`)

**Messages.** `otap::proto` carries `BatchArrowRecords`, `ArrowPayload`,
`BatchStatus` and both enums of upstream `arrow_service.proto`
(`opentelemetry.proto.experimental.arrow.v1`), written as `prost` derives with
the upstream field numbers, so no `protoc` runs at build time.

**Encoding.** `TraceEncoder::encode(&[ResourceGroup<OtapSpan>])` produces one
`BatchArrowRecords` with a `SPANS` payload plus, when non-empty,
`RESOURCE_ATTRS`, `SCOPE_ATTRS`, `SPAN_ATTRS`, `SPAN_EVENTS`(+`_ATTRS`) and
`SPAN_LINKS`(+`_ATTRS`). Spans carry resource and scope (name, version,
schema URL, attributes, dropped counts), kind, W3C `trace_state` (validated by
`TraceState::parse`), events, links and dropped attribute/event/link counts.
`MetricsEncoder::encode_metrics` takes `MetricPoint`s of every OTLP kind:
gauges and sums (`NumberPoint`, int or double, temporality and
monotonicity) into `NUMBER_DATA_POINTS`, `FastLogHistogram`s
(`HistogramPoint`, with `sum`, `min`, `max`) into `HISTOGRAM_DATA_POINTS`, and
base-2 exponential histograms (`ExpHistogramPoint`, from
`vesper_beacon::ExponentialHistogram`, 160 buckets, scale 20 down to -10)
into `EXP_HISTOGRAM_DATA_POINTS`, each with `_ATTRS`, `_EXEMPLARS` and
`_EXEMPLAR_ATTRS` payloads; consecutive points with the same metric key share
one metric row (`MetricsEncoder::encode` still takes histograms only). `LogsEncoder::encode` produces `LOGS`
(+`LOG_ATTRS`) with severity, body (`AnyValue` struct), trace/span ids, flags
and event name. `encode_spans`/`encode_histograms`/`encode_logs` wrap a flat
slice in one default resource and scope. Explicit bounds are each Beacon bin's
inclusive upper end as `f64`, exact below 2^53;
`HistogramPoint::with_bin_exemplars` exports each bin's span exemplar.
Attribute values and log bodies may also be bytes, slices and maps
(`AttributeValue::{bytes, slice, map}`, at most 8 deep and 256 values, every
leaf a stored value that passed the PII boundary). Bytes go in the `bytes`
column and slices and maps in the `ser` column as CBOR, as upstream does;
the decoder bounds CBOR depth (32) and charges every decoded string against
the decoded-bytes budget.
`EncoderConfig::ipc_compression` (`IpcCompression::Zstd`) compresses Arrow
IPC buffers; the decoder decompresses them itself within
`DecodeLimits::max_decompressed_bytes` and rejects LZ4 with a typed error.
Column names and types follow the upstream Go schemas (`TracesSchema`,
`EventsSchema`, `LinksSchema`, `AttrsSchema16/32`, `MetricsSchema`,
`HistogramDataPointSchema`, `NumberDataPointSchema`,
`EHistogramDataPointSchema`, `ExemplarSchema`, `LogsSchema`); a test checks every emitted column
against a transcription of those tables.

* **Id encodings.** The upstream Go decoder ignores the `encoding` field
  metadata and always applies transport encodings, so the default
  `IdEncoding::Transport` emits them: delta `id` columns (main records,
  `resource.id`, `scope.id`, events, links, data points), row-wise delta
  `parent_id` for data points, and quasi-delta `parent_id` for attributes
  (delta while key and value repeat), events (while the name repeats) and
  links (while the trace id repeats). `IdEncoding::Plain` keeps absolute ids
  marked `encoding=plain`; the decoder reads both.
* **Splitting.** `encode_split` (and `*_split`) bisects the input until every
  batch fits the row limit, the 16-bit attribute `parent_id` space and the
  dictionary key widths, returning several batches in order.
* **Stream ids.** Each payload type has one long-lived IPC stream named by its
  `schema_id` (`spans:0`, `span_attrs:1`, ...). Its first payload carries the
  schema message; later ones carry only new messages.
* **Delta dictionaries.** String columns (`name`, `status.status_message`,
  attribute `key` and `str`, metric `name`/`unit`) are append-only
  dictionaries. Growth is sent as an IPC dictionary batch with `isDelta=true`
  holding only the new values; an unchanged dictionary sends nothing.
* **Schema reset.** A stream restarts under a new `schema_id` (schema and full
  dictionaries again) when a dictionary would exceed its key width (256 for
  `u8` keys, 65,536 for `u16`) or `EncoderConfig::max_dictionary_entries`, on
  `reset()`, and after a non-capacity encoding error. Capacity errors
  (`RowLimit`, `AttributeRowLimit`, `RelatedRowLimit`, `DictionaryOverflow`)
  are checked before any state changes and leave the streams as they were.
* Unsigned Beacon values that do not fit OTLP's signed columns (times above
  `i64::MAX`, counts above `i64::MAX`) are `EncodeError::ValueOutOfRange`.

**Decoding.** `OtapDecoder` keys streams by `schema_id`, replaces a stream of
the same payload type when a new id arrives, and resolves attributes and
data points against their parents. It bounds payload count, stream count,
schema-id length, payload bytes, lifetime stream bytes and rows. Its own IPC
reader validates every message (framing, V5, zstd-only compression, a whitelist of
field types, exact node/buffer counts, aligned in-body buffers, bitmap
lengths) before calling `arrow-ipc`, because `arrow-ipc` 56 panics on several
inconsistent inputs; a `catch_unwind` guard remains as defense in depth. A
3,000,000-case mutation run reached it zero times. Any error drops all stream
state.

**Transport.** `BatchTransport::exchange` sends a batch and returns its
`BatchStatus`. `FramedTransport<S: Read + Write>` uses gRPC's length-prefixed
message framing over any byte stream, and `OtapReceiver::serve` is the
matching server. `TraceExporter` and `MetricsExporter` reset their encoder
after a failed send or a non-OK status; `TraceExporter::export_ring` removes
ring records only after an OK status.

## gRPC (`vesper_beacon_arrow::grpc`, feature `grpc`, on by default)

HTTP/2 gRPC over `tonic` 0.14.9 with hand-written service stubs under the
upstream names. Clients send zstd-compressed requests by default
(`GrpcCompression::{None, Zstd, Gzip}`); servers accept zstd, gzip and
upstream's `zstdarrow1`-`zstdarrow10` encodings, with decompression bounded
by `max_message_bytes`. `ClientTls`/`ServerTls` configure rustls (tonic's
`tls-ring`), including client certificates; `BearerToken` (RFC 6750) is sent
on every call, only over TLS unless `allow_insecure_auth`, and
`ServerConfig::bearer_tokens` makes the server answer `UNAUTHENTICATED`
without one of them (constant-time comparison). The services:

* **OTAP.** `ArrowTracesService/ArrowTraces`, `ArrowMetricsService/ArrowMetrics`
  and `ArrowLogsService/ArrowLogs`, bidirectional `BatchArrowRecords` →
  `BatchStatus`. `OtapStream` pipelines batches with at most `max_in_flight`
  unacknowledged and waits for acknowledgements when the window is full
  (back-pressure). `GrpcTransport` is a blocking `BatchTransport` for the
  exporters; it reopens the stream after any failure or non-OK status.
  `OtapService` + `serve_otap` decode each stream with its own decoder and
  admit decoded batches into a bounded queue: `INVALID_ARGUMENT` for a batch
  the decoder rejects, `RESOURCE_EXHAUSTED` (retryable) when the queue stays
  full for `admission_timeout`.
* **OTLP.** `otlp::{traces,metrics,logs}_request` build the collector export
  requests from the same grouped data and exported attributes (`otlp::proto`
  holds hand-written `prost` messages). `OtlpClient`/`BlockingOtlpClient`
  call `TraceService/Export`, `MetricsService/Export` and `LogsService/Export`;
  `OtlpService` + `serve_otlp` receive them with the same admission control.

`tests/grpc.rs` runs all of this over 127.0.0.1 in CI. `tests/collector.rs`
runs against a real OpenTelemetry Collector when `VESPER_OTELCOL` names an
`otelcol-contrib` binary (it bundles the `otelarrow` receiver and exporter):
Beacon OTAP and OTLP into the collector, and the collector's `otelarrow`
exporter into Beacon's server, with default compression, every metric kind,
exemplars and structured attributes, then both directions again over TLS
with `bearertokenauth`. Without the variable it is skipped. All of it
passed against OpenTelemetry Collector Contrib 0.165.0. The gRPC server
HPACK-decodes each batch's `headers` in stream order with one dynamic table
per stream (`HeaderPolicy::Decode`, bounded table and decoded size) into
`DecodedBatch::header_fields`; `HeaderPolicy::KeepRaw` keeps them raw, and
the plain decoder still rejects them by default.

**PII redaction (§31.4).** `SpanAttributes::insert` (alias `Attributes`, used for resource, scope,
event, link, data-point and log attributes and log bodies) accepts only
`vesper_beacon::Telemetrable` values: scalars, `&'static str` vocabulary and
`Redacted`. `Secret<T>`, `Pii<T>` and runtime strings are not `Telemetrable`
(compile-fail doctests). `insert_pii(key, value, &PiiPolicy)` consumes a
`Secret`/`Pii` and stores only the policy's output: `Redact` stores the
constant `[REDACTED]`; `Fingerprint(key)` stores the first 8 bytes of
HMAC-SHA256 as `[REDACTED:hmac-sha256:<16 hex>]`, a deliberate keyed
declassification. Tests search every encoded byte for the raw values and check
that redacted output is byte-identical for different PII inputs.
`lean/BeaconRedaction.lean` proves non-interference for a model of this
boundary and of the dictionary stream (see the report).

Source `Trace` effect propagation (§31.2) remains a compiler step; nothing here
reads the evidence vector or fiber context.

```sh
cargo run -p vesper-beacon-arrow --example otap_export -- /tmp/otap-streams
```

The example exports spans with a redacted e-mail over loopback TCP, checks the
receiver saw no `@`, encodes a histogram, and optionally writes each payload
stream to `<schema_id>.arrows` for another Arrow reader. PyArrow 26.0.1
(Arrow C++) read all four streams, including the delta dictionaries.
