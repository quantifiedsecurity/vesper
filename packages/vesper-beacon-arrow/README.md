# Beacon Arrow IPC and OTAP

`@vesper/beacon-arrow` and the packages under this directory export the records
of [`@vesper/beacon`](../vesper-beacon/README.md) and speak the OpenTelemetry
Arrow Protocol (OTAP) and OTLP. They are written for hosts: they allocate, and
they make no zero-allocation, SIMD, fiber or evidence propagation, DMA
alignment or performance claim.

## The span stream

`spans` (`@vesper/beacon-arrow-spans`) writes a complete Apache Arrow IPC
stream: a schema message, one record batch (empty batches included) and the end
of stream, with the versioned span schema `vesper.beacon.spans/1`. This stream
is not OTAP. `export_batch` takes records and leaves them as they are.
`export_ring` takes the oldest records of a telemetry ring and removes them only
after the whole stream is written, so a call that fails keeps every record.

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

Schema metadata stores the version, the code mappings and the constant
`[REDACTED]` marker. No secret payload or arbitrary string is formatted. The
stream uses Arrow metadata V5, 64-byte relative buffer offsets and no
dictionaries.

`plan_rows` and `plan_ring` check the limits before anything is allocated:

- At most 65,536 rows go in one stream, whatever a caller's limits allow. The
  default limit is 4096 rows.
- Attribute bytes count logical payloads: 8 for an item or byte count, 10 for a
  redacted marker and 0 for none. The default limit is 40,960.
- The intermediate and output reservations are conservative bounds on the array,
  body and metadata bytes, so they can be far larger than the stream of a small
  batch. The default limits are 2 MiB and 1 MiB.

The limits bound logical data, not heap use.

## Redaction

`telemetry` lets sensitive bytes leave `Pii` and `Secret` only as the redaction
marker or a keyed fingerprint. [`lean/BeaconRedaction.lean`](../../lean/BeaconRedaction.lean)
models that rule. `aspect ci check-beacon-lean-model` checks the model and
compares it with `tests/executable/beacon-redaction/data`, whose cases the
`beacon-redaction` replay runs through the exporter. The model is not a proof
about the Vesper code.

## Packages

* `ipc` handles V5 streams with the OTAP eight-byte alignment. Keep a
  `Stream` per schema ID. Feed each complete IPC message to `stream_next`,
  advancing by the returned byte count. Zero indicates a terminal error.
  The reader verifies FlatBuffers alignment, node lengths, buffer element
  widths, validity bitmaps, offsets, dictionary indices and UTF-8. As in
  Arrow, buffers may overlap and a node without nulls ignores its bitmap.
  Every column of a record batch, structs included, has the batch's length.
  It decompresses Zstandard buffers with a shared 64 MiB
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
  `reader_table` returns the columns of the current record with their
  names, types and resolved values.
* `otap` decodes a `BatchArrowRecords` into spans, metrics and logs
  with their resources, scopes and attributes, on the `ipc` reader.
  `tests/executable/beacon-otap` replays recorded batches and compares each
  decoded record and error. Its `data/differences.sessions` holds damaged
  batches on which the decoder and arrow-rs disagree, each with the reason.
* `export` exports a batch held in the `otap` model, the model
  the decoder fills. Its `otap` module writes `BatchArrowRecords` on
  `ipc` streams, with `encode_split` for input that is past a row or
  dictionary limit; keep one `Encoder` for each signal's stream. Its
  `traces_request`, `metrics_request` and `logs_request` write OTLP requests.
  `tests/executable/beacon-otap-encode` and `tests/executable/beacon-otlp`
  check the bytes of each.
* `spans` exports the completed records of `@vesper/beacon`, a batch or
  the oldest rows of its telemetry ring, as the `vesper.beacon.spans/1` stream
  within the row, attribute and byte limits above. A ring keeps every record
  unless the whole stream is written. `tests/executable/beacon-core` replays
  recorded calls on the beacon histograms, traceparent codec, span pool, ring
  and these exports.
* `telemetry` (`@vesper/beacon-arrow-telemetry`) builds the batch that
  `export` writes: resources and scopes, spans from `@vesper/beacon`
  records with their events, links and `tracestate`, log records, and gauge,
  sum, histogram and exponential histogram points with exemplars. Attribute
  keys, names and string values come from a `Vocabulary` of static words, and
  sensitive bytes leave `Pii` and `Secret` only as the redaction marker or a
  keyed fingerprint. `tests/executable/beacon-telemetry` compares the OTLP
  requests and OTAP batches of what it builds with recorded ones. `ring`
  encodes the oldest records of a telemetry ring as one OTAP trace batch, for
  a caller to drop from the ring once the receiver accepts it.
* `otlp` reads and writes OTLP export requests and partial-success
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
  `tests/executable/beacon-otlp-codec` checks the codec and the log tables
  against recorded bytes.
* `values` reads and writes structured OTAP CBOR cells as preorder
  node pairs plus a byte pool. `tests/executable/beacon-cbor` checks the
  encoding against recorded bytes, half-precision values included.
* `grpc` drives sequential bidirectional gRPC calls on one HTTP/2 connection.
  Use `call_reopen` after both directions close and all messages have been
  consumed. A GOAWAY covering the active stream lets it finish. If the
  server excludes that stream, `call_feed` returns `RECONNECT`. After
  GOAWAY, opening the next stream also returns `RECONNECT`. Create a new
  call on a fresh TLS connection in either case. The caller owns replay
  decisions. A client has one stream open at a time. A server made with
  `call_serve` takes up to 100 at once: `call_stream_ids` lists the open
  ones, `call_select` picks the one that the other calls act on, and
  `call_close_stream` forgets it once both sides have ended it. A reset
  drops that stream alone.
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
  `otlp_read_export_result` returns the same result straight from the
  response bytes, without building the message.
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
  produces `UNKNOWN` with the decoded byte offset.
  If the latter returns `WAIT_CREDIT`, drain pending frames and process
  window updates before trying again. The first request can arrive before
  the settings acknowledgment if it uses literal and static fields only.
  Application routing, authentication and TLS termination belong to the host.
* `tls` (`@vesper/tls-server`) is a sans-I/O TLS 1.3 server for TCP,
  with optional client certificates: TLS_AES_128_GCM_SHA256 with x25519, no
  resumption and no HelloRetryRequest. Its client is `@vesper/flux-tls`, which
  answers a certificate request through `tls_feed_identified`. Keys are
  PKCS#8 PEM. `tests/executable/beacon-tls` runs the two ends against each
  other, checks that each refuses a certificate its roots did not sign or one
  outside its validity period, and that the client refuses a certificate for
  another name, and feeds the server hellos recorded from OpenSSL. The server
  takes a client certificate under any name.
* `transport` runs `grpc` over TCP on Linux and macOS, in
  cleartext or over TLS 1.3. `server` has a receiver: `receiver_listen`, then
  `receiver_step` in a loop and `receiver_take` for what arrived, a decoded
  batch for each OTAP stream message and the request bytes for each OTLP
  export. Its `ReceiverConfig` sets the message limit, the queue depth, the
  admission timeout, the bearer tokens and the response compression.
  `receiver_secure` makes it serve TLS with `tls`, and
  `receiver_require_clients` makes it demand a client certificate. It serves
  the streams a client opens side by side on one connection; a batch that
  waits for queue space holds the whole connection back. `client` has a
  `Sender` for the OTAP stream of one signal and an `Exporter` for OTLP
  requests, each with a connection of its own, a blocking call and a step
  that does not block and answers `SEND_PENDING` until the call is done. `sender_secure`,
  `sender_identify` and `sender_authorize`, and their `exporter_` forms, set
  the trusted roots and server name, the client certificate and the bearer
  token before the first call. A token goes over cleartext only when the
  caller allows it. `tests/executable/beacon-transport` runs both ends over
  loopback, in cleartext and over TLS with client certificates and a token,
  and replays recorded client bytes, one stream at a time and several at
  once.
  `framed` carries the same batches over any byte stream, each as one
  length-prefixed message answered with a status, and does no I/O of its own.
  `tests/executable/beacon-framed` replays a recorded stream through it.

## Tests

The replays under `tests/executable/beacon-*` compare the packages with
recorded bytes and records, and `aspect acceptance test-goldens` builds and
runs them. A package's `mutants.json` names changes that its replay catches.

`tests/executable/beacon-collector` checks the transport against the
OpenTelemetry Collector (contrib distribution, tested with 0.165.0): the
collector takes Beacon's OTAP and OTLP calls, and Beacon's receiver decodes
what the collector's `otelarrow` exporter sends, in cleartext and over TLS with
a bearer token. It runs only when `VESPER_OTELCOL` names an `otelcol-contrib`
binary, so CI passes over it. To run it, build it and start it with the
variable set:

```
vesper build tests/executable/beacon-collector -o beacon-collector \
  --link-search <directory of libvesper_crypto_sys.a> \
  --link-search <directory of libvesper_warp_keys.a>
VESPER_OTELCOL=<path to otelcol-contrib> ./beacon-collector
```

The warp keys library only satisfies the linker, so an empty archive does.
