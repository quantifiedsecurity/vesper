# Flux Kafka packages and verification

Flux routes Kafka request framing, response parsing, the consumer protocol and record wire formats through Vesper. Every broker connection is a `@vesper/flux-channel` channel: Vesper owns the socket, TLS 1.3, SASL, API version negotiation, framing and correlation checks, on Linux, macOS and Windows, with or without TLS. The routing table (brokers, partition leaders, coordinators), the retry decisions and the producer's sequences and transaction state are the `@vesper/flux-client` state. The channel's `Cluster` is the connection pool: it dials a node on first use, turns broker names into addresses with the system resolver (`getaddrinfo`), picks a reachable broker, and drops a connection after a transport failure or a changed address. The Rust cluster client (`src/kafka_client.rs`, `src/kafka_group.rs`) holds the group membership state and the request operations, and sends every request through the cluster. The Vesper Kafka packages under [`../vesper`](../vesper) are listed below. Production uses the cluster, routing and channel-free producer operations. The operations that send producer requests over a channel themselves, and the group and source-index operations, run only in the tests and live checks described here. The Rust binding of the channel has two committed forms: `channel_binding.rs` for Linux, where the channel holds Pulse's epoll driver, and `channel_binding_poll.rs` for macOS and Windows.

| Package | Scope |
| --- | --- |
| `@vesper/flux-wire` and `@vesper/flux-records` | Shared Kafka control messages, consumer protocol, CRC-32C, record batches and record codecs. The main Flux package keeps its own Rust binding. |
| `@vesper/flux-client` | Broker and coordinator lookup, connection caching, leader election waits, retries, per-partition idempotent sequences, transactions, read-committed filtering, group membership, assignment, heartbeats and offset commits. |
| `@vesper/flux-compression` | Pure Vesper Snappy raw decoding and Xerial framing, LZ4 frames, gzip and DEFLATE, and Zstandard frames with optional raw or trained dictionaries. All decoders take a decompressed byte limit. |
| `@vesper/flux-sasl` | Kafka PLAIN and non-channel-bound SCRAM-SHA-256/512. The caller sets the PBKDF2 work limit. |
| `@vesper/flux-auth` | Kafka SASL handshake, correlation checks, PLAIN and SCRAM exchanges, and verification of the server response. The state machine owns the nonce. Pass the complete response without the length prefix to `auth_next`. An empty next request signals success. Discard the exchange on error. |
| `@vesper/flux-tls` | Stream TLS 1.3 with X25519 and AES-128-GCM, optional ALPN, record fragmentation and key updates. Callers can pin a leaf and key or authenticate a chain against explicit trust anchors, a DNS name or IP address, and Unix time. |
| `@vesper/flux-pulse` | Sockets on Linux, macOS and Windows: dialing a broker (`tcp_open`, `tcp_close`, `tcp_now_ms`, `tcp_sleep_ms`) and transfers over a host-connected TCP descriptor. Linux moves the bytes through Pulse's epoll driver. macOS (`src-macos`) and Windows (`src-windows`) wait with `poll` and `WSAPoll` and transfer with `recv` and `send`. A Windows SOCKET is a kernel handle that fits 32 bits, so descriptors are `i32` on every system. The caller retains a borrowed descriptor and closes the handle before releasing it. |
| `@vesper/flux-channel` | TLS over `@vesper/flux-pulse` sockets for one outstanding Kafka request at a time. Vesper performs the handshake and record I/O, bounds the response and checks correlation IDs. Call `channel_negotiate` to cache broker API ranges before `channel_authenticate` drives PLAIN or SCRAM. Unsupported API versions fail before transmission. Transport errors retire the stream. |

For chain authentication, create a fresh store with `trust_store_new`, add
externally trusted DER roots with `trust_store_anchor`, and supply CRLs
with `trust_store_crl` if required. Check each insertion result. Pass the
store, original broker name and current Unix time in seconds to
`tls_client_trusted` or `channel_connect_trusted`. ClientHello construction
moves the store into the connection on success. Rebuild it for each attempt.
Warp and Aegis validate the path and broker identity before Flux verifies
the handshake signature. No system trust store is loaded. The pinned
constructors authenticate only the pinned leaf and key.

`channel_connect_pem` takes a PEM bundle of trust anchors, and `channel_connect_plain` carries Kafka without TLS (SASL still applies). `channel_set_timeout` changes the wait of one connection, as a group join needs. `channel_connect` tries the resolved addresses in order under one TCP timeout, sets TCP_NODELAY, negotiates broker API versions and optionally performs SASL. TLS or Kafka setup failure closes the connection and returns the error without trying another peer.

`routes_new` creates a routing table that survives reconnects. After broker
negotiation, `channel_wait_leaders` refreshes topic metadata until the expected
partition count is available. `channel_coordinator` discovers group and transaction
coordinators. Both operations use the channel's correlation counter and retry
transient Kafka errors under a monotonic backoff budget. A zero budget allows
one attempt. Each socket operation still uses the channel's I/O timeout.
The caller selects a connection for the returned node and handles transport
failures by replacing that connection.

`channel_dial` takes a resolved IPv4 or IPv6 address, port, scope ID, timeout, server name and trusted leaf and key. Vesper owns this nonblocking socket through connection setup, TLS and retirement. `channel_open` also accepts a borrowed descriptor. After negotiation, use `channel_next_id` with a Flux encoder and `channel_request` to check its ID and receive the response body. This handles classic and flexible response headers and wraps the signed counter. The lower-level `channel_call` returns the response including its header and excluding the length prefix. The host calls `channel_close` before dropping the TCP stream. The channel makes a best-effort TLS close notification on a clean shutdown.

## Durable checkpoint policy

Vesper accumulates whole signed batches, chooses geometric merges, and
selects the next node to rewrite when a manifest would exceed the restore
limits. The Vesper accumulator charges work
before inserting each row. Its two-word weights let a subtraction negate
the minimum signed 64-bit value before cancellations. The host
validates executor identity, reads and writes CAS objects, and publishes
the checkpoint only after validation. The Rust row-at-a-time policy is the
test oracle.

Run `cargo test -p vesper-flux --release --lib --test checkpoints --test durable`.
The differential tests cover 1,500 seeded
spine states, 4,500 fold choices, and 3,960 signed-batch comparisons,
including the remaining work budget on failure. For timing, run
`cargo test -p vesper-flux --release --lib -- --ignored --nocapture --test-threads=1`.
The fold benchmark includes conversion to the Vesper word slice. The
batch benchmark adds and subtracts the same 4,096-row set with warm row
views. Neither benchmark includes CAS access.

## Durable source positions

`@vesper/flux-client` supports the group and fixed-assignment epoch index formats. The storage host creates and syncs the header, then syncs the parent directory. On reopening it passes the complete file to `group_index_open` or `source_index_open`, truncates to the returned `keep` length and syncs any change. For a new epoch, the host appends the frame at `keep`, syncs it and calls the matching `accept` function with the same bytes. A failed write requires reopening and recovery before another append.

The index tests independently build the little-endian headers, positions, ownership spans and BLAKE3 checksums. They cover every prefix of two sample files, rollback, corrupted frames, retention, rejoining with unpublished local positions and release only through a committed epoch. These tests exercise in-memory file images, not durability under power loss.

## Kafka sink batches

The sink recovers progress and groups weighted rows by output partition
in Vesper. The Vesper planner counts destinations, computes
exclusive ends and places each row in the next free slot of its partition.
It preserves input order and marks each full batch and final partial batch.
The adapter uses these indices to borrow the original cells. The host
owns transactional delivery, record encoding calls and LSN checks.

`output_plan_matches_partition_scans_and_batch_boundaries` compares 160
combinations of input size, key column, partition count and batch cap against
the independent Rust hash and scan. `output_plan_abba` times ordering
and row traversal for 4,096 rows with a batch cap of 64 at 1, 16 and 128
partitions, excluding network and encoding.

## Kafka sink recovery

The sink validates the stable OffsetFetch result in Vesper before resuming
output. Rust passes the sorted map as partition IDs, signed
offsets, concatenated metadata and exclusive field ends. The Vesper validator
requires either an empty group or one entry for every partition. It checks
the circuit tag before the epoch and partition bounds on each row, preserving
error order. An empty group starts with zero sequence numbers and no epoch.
All other successful results append the common epoch after the sequence numbers,
so even the maximum unsigned epoch remains representable.

`sink_progress_recovery_matches_ordered_partition_map` compares one, two,
seven and 1,024 partitions with the Rust recovery loop. The mixed-error
case checks that a later foreign circuit takes precedence over the out-of-range
ID on that same row. The live `sink_progress_never_duplicates` test restarts
the sink, verifies that no epoch is published twice and rejects foreign progress.
Kafka I/O and the publication transaction use the Rust host client.

## Quarry recovery

Vesper validates recovered records. Quarry runs its own rollback and
returns the physical record IDs.
The scan borrows each record, keeps only its epoch, kind and width for
validation, then returns the commit record index and output count.
The Rust loader is the comparison oracle in tests.

Vesper also decides the write order and whether to abort, commit or
checkpoint. The final
insert or update must succeed before Vesper proposes a checkpoint count.
The host publishes that count and the new record after Quarry commits,
before it attempts the checkpoint. A checkpoint error can therefore
follow a durable commit. The host retains the database handles and I/O.

Vesper reconstructs each epoch from the
scanned records. It reads declarations before output rows, checks row
widths in scan order and consolidates weights in unsigned epoch order.
The last declaration for each epoch determines its width. Empty epochs
remain visible even when all their weights cancel.

Run `aspect ci flip-gate -- flux-quarry-scan --portable` with
`VESPER_PORT_COMPILER` pointing to the standalone compiler. The gate
checks both recovery and output reconstruction on each scan, exercises
the transaction path in the source and sink tests, and times the two
scan operations separately from database I/O.

| Check | Coverage |
| --- | --- |
| `recovery_matches_scan_order_and_error_precedence` | All 16,105 sequences of zero to four records from eleven fixtures. Checks unordered outputs, missing or duplicate declarations, duplicate commits, malformed rows, unsigned epoch limits and error precedence. |
| `quarry_sink_commits_atomically_at_every_crash_point` | 400 simulated crash points with both outcomes for unsynced writes. |
| `transaction_writes_match_epoch_and_row_order` | 442 insert and replacement plans with varying widths and row counts. |
| `only_completed_writes_advance_checkpoint_cadence` | Incomplete plans, rejected final writes and zero intervals across three checkpoint cycles. |
| `quarry_sink_recovers_across_repeated_checkpoints` | 24 commits interleaved with rejected offsets, followed by simulated crash recovery. |
| `quarry_sink_keeps_empty_epoch_deltas` | Reopens epoch declarations without output rows. |
| `end_to_end_over_files_with_kill_resume_and_rescale` | Uses the filesystem device and restores a checkpoint with a new worker count. |
| `cluster_over_a_quarry_sink_survives_faults_at_many_steps` | Checks recovery during scheduled cluster failures. |

Run `cargo test --release -p vesper-flux --lib --test sources_sinks`.
For scan timing, run `cargo test --release -p vesper-flux --lib recovery_abba -- --ignored --nocapture`.
Both timing arms operate on the same decoded database scan and exclude storage I/O.

Run `cargo test --release -p vesper-flux --lib transaction_abba -- --ignored --nocapture`
to time 32 transactions of eight rows on a fresh Quarry simulated device
per arm. Each arm checks the recovered record and all outputs outside the timer.

## Quarry database I/O

`@vesper/flux-quarry` is the sink with its database in Vesper: it opens and
recovers, commits, reads outputs and simulates crashes over
`@vesper/quarry-durable`, using the record scan, write order and checkpoint
cadence of `@vesper/flux`. It runs on the systems `@vesper/quarry-device` has a
disk binding for. Rust callers use the Rust `QuarrySink`.

`tests/executable/flux-quarry` is a script of sink calls and the transcript of
the Rust sink for it, which `aspect acceptance test-goldens` replays.
`tests/vesper_quarry_sink.rs` records that transcript (`VESPER_BLESS=1`
rewrites it) and compares the two sinks on random scripts. Both need the
shipped compiler, named by `VESPER_COMPILER` or on `PATH`. Run
`cargo test --release -p vesper-flux --test vesper_quarry_sink sink_abba -- --ignored --nocapture`
to time 256 commits of eight rows on a simulated device and on files; the
Vesper arm includes process start.

## Replay

`kafka-4.3.2.wire` contains one real PLAINTEXT exchange recorded on loopback from the SHA-512-verified Apache Kafka 4.3.2 release used by the Flux workflow. It contains 12 alternating request and response pairs, each frame including its big-endian signed 32-bit Kafka length. It contains no passwords or private keys.

`replay_apache_kafka_4_3_2` in `src/kafka_compression_tests.rs` rebuilds all requests byte for byte. It checks API versions, topic creation, metadata, one Produce and Fetch pair per codec, and the final offset. To refresh the fixture, pass a recorder to `exercise_broker` against a fresh one-node KRaft broker and concatenate each request followed by its complete response. Preserve the fixture topic, client ID, timestamps and codec order. The Pulse tests serve the same responses over plain TCP and a rustls TLS 1.3 loopback connection.

## Local checks

The source and sink use the same Vesper batch codecs as the standalone client. The Xerial decoder distinguishes truncated framing from corrupt Snappy blocks and preserves the expansion limit when a prior block exceeds it.

The codec and SASL packages are checked by replay executables, which hold the answers of independent implementations as data:

- `tests/executable/flux-compression`: gzip, Snappy and LZ4 against flate2, snap and lz4_flex.
- `tests/executable/flux-zstd`: zstd frames, levels and dictionaries against libzstd.
- `tests/executable/flux-sasl`: SASL PLAIN and SCRAM against rsasl.

`aspect acceptance test-goldens` builds and runs them. The crate's unit tests cover the Rust record path and the recorded broker exchange, and `tests/kafka.rs` checks interoperation with a live broker.

```
cargo test -p vesper-flux --lib
cargo test --release -p vesper-flux --test kafka -- --test-threads=1
```

The standalone Bazel targets compare TLS with rustls and the Pulse TCP exchanges with the recording. The client suite replays broker metadata and Fetch responses, checks truncated replies, exercises all signed 16-bit broker error codes and tests membership, sequence wraparound and fencing.

```
bazel test --config=stage2-ports //crates/vesper-flux:stream_tls_differential
bazel test --config=stage2-ports //crates/vesper-flux:pulse_differential
bazel test --config=stage2-ports //crates/vesper-flux:client_differential
bazel test --config=stage2-ports //crates/vesper-flux:native_kafka_interop --test_env=VESPER_KAFKA_HOME
```

The last command requires Linux, a local JVM and `VESPER_KAFKA_HOME` pointing to Apache Kafka 4.3.2. It provisions a temporary KRaft broker on loopback. Under PLAIN, SCRAM-SHA-256 and SCRAM-SHA-512 over TLS, the test waits for an elected leader, drops its bootstrap connection and reconnects to the advertised endpoint. Each run checks the four compression codecs, finds both coordinators, joins and syncs a group, heartbeats, initializes a transactional producer, registers partitions, retries identical batches and adds the group's offsets. It aborts one transaction and commits the next. Stable OffsetFetch and Fetch responses check the atomic visibility of offsets and records, including advancement past control batches.

The second live test starts two brokers with one KRaft controller. It
creates two partitions with different leaders. `partition_endpoint`
fetches missing metadata and returns the node, host and port for each
partition. A cached lookup leaves the correlation ID unchanged. The test
uses SCRAM-SHA-256 over TLS to produce, fetch and query offsets on each
leader, then sends a ListOffsets request to the wrong broker. Vesper
invalidates the routes on NOT_LEADER_OR_FOLLOWER and rediscovers the
remote endpoint.

The same test creates a second topic with two replicas. The second broker
acknowledges a compressed record before the harness kills it. On the surviving
broker, `wait_successor` retries Metadata through the election. The test reads
back the same bytes at the original high watermark and appends at the next
offset. The sole KRaft controller stays online.

The Vesper channel refreshes the coordinator before joining a group or
initializing a transactional producer. If the broker changes, the caller
must reconnect. Discovery and retries share a deadline. The channel
handles JoinGroup challenges, SyncGroup, heartbeat, leave, partition
registration and prepared batch delivery. Keep the prepared bytes when
retrying delivery so the partition sequence stays unchanged.

For colocated coordinators, `finish_offsets` retries only the current
step of group registration, offset commit and transaction completion.
Transport failures propagate to the caller. OffsetFetch returns metadata
spans into the successful response and clears stale bytes on failure.
The Rust test host selects the connection, supplies timestamps and
checks visibility. It kills the broker
after the SCRAM-SHA-512 transaction, verifies that the old connection
fails, then starts Kafka again on the same storage. The Vesper channel
fetches committed and uncommitted records separately before and after
restart, checking the abort marker, stable offset and high watermark.
The live tests do not cover controller failover, coordinator migration, CA trust, application configuration, checkpoint publication or full source and sink recovery; the production tests in `tests/kafka.rs` cover the Rust driver against a real broker.

The live channel test creates each topic through Vesper. After transaction
verification it deletes the prefix before the first transactional batch,
checks both isolation levels with ListOffsets and reads the retained
transactions again. A negative deletion offset fails locally without
advancing the correlation ID. SCRAM-SHA-512 runs this check after restart.
The test reopens a synced two-epoch source index and releases only
the checkpointed first epoch. Torn, missing and out-of-range positions
fail before network I/O. The Vesper client is not connected to the
production checkpoint or source bindings.

## Coverage compared with the production tests

The Vesper client has 13 client tests and two live tests. The 11 production
Kafka tests in `tests/kafka.rs` run the Rust driver and cover behavior the
Vesper client is not tested on:

| Production tests in `tests/kafka.rs` | Not covered by the Vesper client tests |
| --- | --- |
| `tls_and_sasl_mechanisms`, `compression_interop`, `kafka_source_and_sink_round_trip_over_tls_and_scram` | Full source and sink jobs, including configuration, bootstrap and version negotiation, CA and hostname verification, invalid credentials, peer codec reads and timeout and error mapping. |
| `flux_crash_and_restart_against_a_real_broker`, `broker_crash_and_restart` | Real reconnects, coordinator migration, metadata refresh, retry deadlines and recovery of on-disk indices across process and broker restarts. |
| `transactions_fence_zombies_and_delayed_requests`, `sink_progress_never_duplicates` | Failure between output and offsets, and publication replay from Quarry. The live tests do cover producer fencing: Kafka rejects a superseded producer's delayed registration with PRODUCER_FENCED and a replaced batch with INVALID_PRODUCER_EPOCH, the Vesper channel rejects the next attempt, redelivery and commit locally, and both isolation levels exclude the delayed batch, including after restart. |
| `release_deletes_only_committed_records`, `malformed_records_gaps_and_index_recovery`, `malformed_records_go_to_the_dead_letter_topic` | Release through the production checkpoint and source bindings, and replay of bounded source epochs, CDC gaps and dead-letter publication under truncation and restart. |
| `consumer_group_rebalances_at_checkpoints` | Multiple members through ownership transfer and checkpoint publication with both output and input progress in the same transaction. |

The Rust host owns durable I/O, Quarry transactions, source caching and job
orchestration.
