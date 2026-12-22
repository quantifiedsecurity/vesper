# Beacon Arrow IPC and OTAP adapter

Two allocating host exporters live here. The `otap` module (below) speaks the
OpenTelemetry Arrow Protocol. The top-level API writes a complete
standard Apache Arrow IPC **stream** (schema message, one record batch including
empty batches, EOS) with a custom, versioned span schema `vesper.beacon.spans/1`;
that API is not OTAP. The Beacon core (`vesper-beacon`) stays separate. No zero-allocation, SIMD, fiber/evidence propagation, DMA alignment,
canonical-byte uniqueness, or performance claim is made.

Direct production dependencies are pinned Apache `arrow-array`, `arrow-schema`,
and `arrow-ipc` **56.2.0** (`arrow-buffer` 56.2.1), plus `prost` 0.14.6 for the
OTAP protobuf messages and `hmac` 0.12.1 / `sha2` 0.10.9 for PII fingerprints. `arrow-ipc` is built
with only its `zstd` feature (OTAP buffer compression; the
top-level API writes uncompressed streams), with `zstd` 0.13.4 and
`flatbuffers` 25.12.19 for Beacon's own bounded decompression, `ciborium`
0.2.2 for structured attribute values and `loona-hpack` 0.4.3 for gRPC
headers. A different implementation, `arrow2` **0.18.0** with `io_ipc`,
is a development dependency for independent decoding and the self-checking
example. The OTAP encoders write their IPC streams with the Vesper package in
`vesper/ipc`, linked through `port/ipc_binding.rs`; arrow-rs serves the
decoder and the tests.

The span stream is written by the Vesper package in `vesper/`, linked through
`port/binding.rs`. It lays the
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
not a general untrusted Arrow validator or a Grammar ([manuscript §33](../../docs/manuscript/README.md)) implementation.

## Vesper OTAP packages

The receiver uses Vesper to track the main signal and related records in a
single pass. It checks the final signal after reading the IPC records so
record errors take precedence. Vesper charges each stream for incoming
bytes and expanded compressed buffers. Decoded strings, binary cells and
repeated groups share a separate per-batch copy budget.

The `vesper/ipc` writer produces every OTAP encoder stream: Rust maps the
telemetry model to column cells and names the stream generations, and the
writer lays out schemas, dictionaries and record batches. The reader in the
same package, `vesper/otlp` and the gRPC package run alongside the Rust
decoder, `prost` messages and `tonic` client and server. The following tests
exercise the Vesper packages through their generated native bindings.

* `vesper/ipc` handles V5 streams with the OTAP eight-byte alignment. Keep a
  `Stream` per schema ID. Feed each complete IPC message to `stream_next`,
  advancing by the returned byte count. Zero indicates a terminal error.
  The reader verifies node lengths, validity bitmaps, offsets, dictionary
  indices and UTF-8, and decompresses Zstandard buffers with a shared 64 MiB
  budget per batch. Use `reader_new` and `reader_next` to retain dictionary
  values across batches. Keep one reader per schema ID and replace the
  reader when the writer changes generations. For complete OTAP payloads
  call `reader_payload` instead of feeding individual messages. It requires
  one record batch, rejects in-band EOS, applies the caller's row limit
  and shares the decompression budget across all messages. Each stream
  accumulates both compressed-buffer expansion and wire bytes. A failed
  payload clears both output arrays and terminates the reader.
  `reader_bounded` accepts a
  smaller logical budget than the default 64 MiB. Each dictionary key costs
  16 bytes plus its decoded value length. Replacement releases the prior
  dictionary's charge. Invalid input or budget exhaustion ends the stream.
  For the current record, `reader_cell` takes a preorder column index and
  row and clears the output. It returns 0 for an invalid coordinate or
  structure column, 1 for null and 2 for a value, including empty strings.
  Numeric cells use little-endian bytes and booleans use one byte. Lists of
  64-bit values return the packed items. A list's child uses its own row
  coordinates. `reader_columns` builds the column-major lengths and data
  for `writer_batch`. It rejects null structures or null list elements
  that the writer cannot represent. For span events, links and metric
  exemplars, `child_parents` converts the parent column between absolute
  IDs and wire IDs. Transport encoding uses differences within runs of
  equal event names, link trace IDs or typed exemplar values. Plain
  encoding leaves the IDs unchanged. The function rejects invalid keys
  or unrepresentable differences and clears the output on failure.
  Tests rebuild logs, metrics including
  empty and populated histograms, and traces from resolved values and
  compare every decoded Arrow batch. The lower-level `stream_next`
  remains available to consumers that manage their own dictionary storage.
  `stream_schema` initializes a stream from its payload type and ID policy.
  For prebuilt arrays pass node pairs, ranges and unpadded data to
  `stream_encode`. For scalar input use `writer_new` and `writer_batch`.
  Each length describes a scalar or list in column order, with -1 for
  null. Provide little-endian numbers, raw ID bytes and concatenated list
  items. The writer generates validity bitmaps, offsets and dictionary
  indices. A generation change requires a new schema ID for that payload.
  `writer_rows` accepts those scalar and list cells in row order with
  absolute IDs. It derives the column count from the stream schema, skips
  struct parents and keeps list elements together. It applies nullable
  deltas to primary, resource and scope IDs, row deltas to point parents
  and typed quasi-deltas to attribute, event, link and exemplar parents.
  Plain IDs pass through unchanged. An invalid row shape or a decreasing
  ID within a delta run fails the writer and clears its wire output.
  `:ipc_differential` compares all 23 emitted schemas under both ID policies
  with Arrow Rust, tests dictionary deltas and rollover, compares uncompressed
  payload bytes and independently decodes compressed logs, metrics and traces.
  `tests/otap_stream_golden.rs` compares the encoders with recorded arrow-rs
  `StreamWriter` output: byte for byte when uncompressed, and by decoded
  record batches under Zstandard.
* `vesper/spans` exports the completed records of `@vesper/beacon`, a batch or
  the oldest rows of its telemetry ring, as the `vesper.beacon.spans/1` stream
  within the row, attribute and byte limits above. A ring keeps every record
  unless the whole stream is written. `tests/executable/beacon-core` replays
  recorded calls on the beacon histograms, traceparent codec, span pool, ring
  and these exports.
* `vesper/otlp` reads and writes OTLP export requests and partial-success
  responses. Start a message at node zero with `otlp_new` and add typed
  fields using `otlp_child`, `otlp_number` and `otlp_bytes`. The field
  schema controls packing, presence, oneofs and merge behavior.
  `otlp_log_rows` projects an OTLP log request into OTAP log, resource
  attribute, scope attribute and log attribute tables. Each contains a row
  count, signed cell lengths and concatenated bytes in row order with
  absolute IDs. Nonempty groups receive IDs in encounter order. Nested
  arrays and maps use the Vesper CBOR encoder. Zero timestamps and empty
  optional text or IDs map to null, while an empty string body remains
  a string. Missing bodies carry the OTAP empty type.
  The row limit applies to log records. Each table holds at most 65,536
  rows and the shared byte budget charges eight bytes per length plus
  cell data. Invalid ID widths, out-of-range times and severities, and
  missing attribute values fail the projection without returning tables.
  `:otlp_differential` compares the codec with prost across traces, logs,
  all four supported metric families, nested values and exemplars. It also
  checks every truncated prefix and two bit flips at every byte position.
  Its grouped log fixture compares all four tables with Rust Arrow cells.
* `vesper/values` reads and writes structured OTAP CBOR cells as preorder
  node pairs plus a byte pool. `:cbor_differential` checks the encoding
  against ciborium, including all half-precision bit patterns.
* `vesper/grpc` drives sequential bidirectional gRPC calls on one HTTP/2 connection.
  Use `call_reopen` after both directions close and all messages have been
  consumed. A GOAWAY covering the active stream lets it finish. If the
  server excludes that stream, `call_feed` returns `RECONNECT`. After
  GOAWAY, opening the next stream also returns `RECONNECT`. Create a new
  call on a fresh TLS connection in either case. The caller owns replay
  decisions. Concurrent streams are unsupported.
  Pass received plaintext to `call_feed` and send the bytes from `call_drain`.
  For a protected server, use `call_feed_authorized` on every read with
  the same nonempty comma-separated list of validated RFC 6750 tokens.
  The server checks the first authorization field against every configured
  token. On denial, drain the queued status 16 response and continue
  reading through the end of the stream. No request message is delivered.
  Switching back to anonymous reads latches `BAD_STATE`.
  For unary OTLP use `call_export_request` with the service, authority and
  serialized request after SETTINGS. It opens and half-closes the stream.
  Poll `call_export_response` after feeding each fragment. `WAIT_STATUS`
  means trailers are outstanding. On `RPC_FAILED` inspect `status` and
  `reason` before reopening. On `OK`, decode `message` with `otlp_read`
  and `Signal::Response`. Use `otlp_export_result` for partial-success
  presence, the signed rejection count and UTF-8 warning bytes.
  For streaming calls, `call_start` opens the stream after SETTINGS.
  For bearer metadata, use `call_start_bearer` with the raw token and the
  negotiated TLS state. It rejects plaintext unless explicitly enabled for
  loopback tests. Invalid tokens and oversized headers leave the call
  unopened. The authorization field uses an HPACK never-indexed literal.
  Pass the token again after `call_reopen`. For OTAP over authenticated
  TLS use `exchange_step_bearer` on each step, including after reconnect.
  Supply the token from the host and treat queued HTTP/2 frames as sensitive.
  `call_send` queues a protobuf message, and `call_next` and `call_status`
  expose received messages and OTAP acknowledgements. The implementation
  defaults to a zero HPACK table and identity compression.
  `call_dynamic(max_message, server)` opts either peer into the default
  4 KiB receive table across calls. The separate send table indexes
  only the fixed gRPC content type when peer capacity permits. A size
  reduction takes effect at the next header block, including trailers.
  Until the peer acknowledges SETTINGS, the server accepts references
  to the initial 4 KiB dynamic table. Each OTAP batch stream has a
  separate context. Create one with `batch_headers_new` and call
  `batch_headers_decode` in stream order. The result exposes contiguous
  name and value bytes with two end offsets per field. Values may be
  binary. Discard the stream on error.
  Select gzip or zstd with `call_compression` before starting a request or
  reply. The receiver limits both wire and expanded message sizes.
  The server accepts upstream `zstdarrow1` through `zstdarrow10` requests
  as zstd frames. These aliases do not change response negotiation.
  For a sequential OTAP exporter, create `exchange_new` for one Arrow
  service and set the TLS authority and compression with `exchange_configure`.
  Pump authenticated bytes with `exchange_feed` and `exchange_drain`.
  Submit one encoded batch with `exchange_submit` and pass elapsed
  nanoseconds to `exchange_poll` until it stops returning `WAIT_STATUS`.
  On `OK` inspect the batch ID, status code, message and `exchange_retryable`.
  A nonzero batch status retires the stream even when the batch can be retried.
  Report a lost socket with `exchange_disconnect`. After establishing new TLS,
  `exchange_reconnect` starts fresh compression and flow-control state without
  resending the previous batch. The owner must rebuild any dependent Arrow
  dictionary state for the new stream.

  For OTAP streaming use `call_batch` with the configured in-flight limit.
  `WAIT_CREDIT` requires draining DATA and processing window updates.
  `WAIT_STATUS` requires reading a reply with `call_ack`, which consumes
  one status and removes the matching ID even for a nonzero status code.
  Do not also consume those messages with `call_next`. After the last
  batch, use `call_half_close` and wait until the pending list is empty.
  A closed stream with outstanding IDs has missing acknowledgements.
  Use `call_wait_ack` with monotonic elapsed nanoseconds for a timed
  receive. A buffered result wins even when the timeout is zero. The
  I/O owner wakes the call on input or expiry. On the server, pass the
  decoder error or sink reservation result to `call_admission`. A full
  queue returns `WAIT_ADMISSION` until the timeout, then sends a retryable
  status. A closed queue sends an unavailable status.
  For the server, create a peer with `call_listen` after negotiating TLS
  with ALPN `h2`. Drain its settings, feed client bytes, and read `route`
  after request headers have been validated. `call_service` distinguishes
  the three OTAP and three OTLP routes from unknown services. Use `call_next`
  for each request message. For unary OTLP, decode exactly one request and
  pass the sink reservation result to `call_unary` after the stream ends.
  Retry on `WAIT_ADMISSION`. A closed or timed-out sink queues terminal
  trailers. On admission drain the empty response and call `call_finish`
  with `OK`. For streaming replies use `call_reply`, queue response messages
  with `call_send` and `last = false`, then send trailers with `call_finish`.
  Use `call_finish_reason` to include a UTF-8 status message. The client
  exposes the decoded bytes in `reason` until `call_reopen`. Invalid UTF-8
  produces `UNKNOWN` with the decoded byte offset, as in tonic.
  If the latter returns `WAIT_CREDIT`, drain pending frames and process
  window updates before trying again. The first request can arrive before
  the settings acknowledgment if it uses literal and static fields only.
  Application routing, authentication and TLS termination belong to the host.
  Linux `:grpc_differential` supplies a connected descriptor, runs TCP I/O
  through Pulse and uses the Vesper TLS client with a pinned certificate,
  public key and ALPN `h2`. The tonic loopback peers receive OTAP logs and
  OTLP traces, metrics and logs.

Run the optional real collector test with the absolute path to an
`otelcol-contrib` binary accessible to the test. This test starts a loopback
receiver, sends an OTAP log built from scalar cells and three OTLP exports,
and checks the acknowledgements and exported JSON for all four records.
It targets Collector Contrib 0.165.0.

```sh
bazel test --config=stage2-ports //crates/vesper-beacon-arrow:ipc_differential //crates/vesper-beacon-arrow:otlp_differential
bazel test --config=stage2-ports //crates/vesper-beacon-arrow:grpc_differential --test_env=VESPER_OTELCOL --test_arg=--include-ignored
```

The production Rust path maps application models to columns and OTLP
fields, coordinates generation IDs across payload streams and implements the
general gRPC client and server. The differential tests do not cover full
record construction and dictionary reconstruction across the application
corpus, server admission and response streaming, concurrent streams, TLS trust
and authentication, or reconnection and deadlines.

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
one metric row (`MetricsEncoder::encode` takes histograms only). `LogsEncoder::encode` produces `LOGS`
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
  (`RowLimit`, `AttributeRowLimit`, `RelatedRowLimit`, `DictionaryOverflow`,
  and `PayloadTooLarge` for a payload that can exceed the writer's 64 MiB
  message body) are checked before any state changes and leave the streams as
  they were.
* Unsigned Beacon values that do not fit OTLP's signed columns (times above
  `i64::MAX`, counts above `i64::MAX`) are `EncodeError::ValueOutOfRange`.

**Identifier columns.** Vesper encodes and reconstructs nullable delta, quasi-delta and row-wise
delta identifiers directly in a typed column. A null preserves the previous
identifier. A new quasi-delta group starts with an absolute identifier.
The Rust adapter supplies the Arrow validity and group masks and maps
width overflow to the column's `IdOverflow` error.

`OtapDecoder` keys streams by `schema_id`, replaces a stream of
the same payload type when a new id arrives, and resolves attributes and
data points against their parents. It bounds payload count, stream count,
schema-id length, payload bytes, lifetime stream bytes and rows. Its own IPC
reader validates every message (framing, V5, zstd-only compression, a whitelist of
field types, exact node/buffer counts, aligned in-body buffers, bitmap
lengths) before calling `arrow-ipc`, because `arrow-ipc` 56 panics on several
inconsistent inputs; a `catch_unwind` guard remains as defense in depth. A
3,000,000-case mutation run reached it zero times. Any error drops all stream
state.

The opt-in Vesper IPC `Receiver` consumes the payload types, UTF-8 schema IDs
and record fragments of one batch in wire order. The caller supplies byte
lengths for the concatenated IDs and records. Each output end indexes the
cell-length vector for the corresponding payload. The receiver keeps one
dictionary stream per payload type, replaces it on schema rollover and
clears all streams and outputs on rejection. This covers framing, column
materialization and signal selection. Header decoding and reconstruction
of parent and child telemetry records remain separate.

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
with `bearertokenauth`. Without the variable it is skipped. It targets
OpenTelemetry Collector Contrib 0.165.0. The gRPC server
HPACK-decodes each batch's `headers` in stream order with one dynamic table
per stream (`HeaderPolicy::Decode`, bounded table and decoded size) into
`DecodedBatch::header_fields`; `HeaderPolicy::KeepRaw` keeps them raw, and
the plain decoder still rejects them by default.

**PII redaction (§34.4).** `SpanAttributes::insert` (alias `Attributes`, used for resource, scope,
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
boundary and of the dictionary stream.

Source `Trace` effect propagation (§34.2) is a compiler step; nothing here
reads the evidence vector or fiber context.

```sh
cargo run -p vesper-beacon-arrow --example otap_export -- /tmp/otap-streams
```

The example exports spans with a redacted e-mail over loopback TCP, checks the
receiver saw no `@`, encodes a histogram, and optionally writes each payload
stream to `<schema_id>.arrows` for another Arrow reader, such as PyArrow.
