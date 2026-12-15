# Kafka port verification

Flux already routes Kafka request framing, response parsing, consumer protocol and record wire formats through Vesper. The Rust client still selects the production compression, TLS and SASL implementations. The candidate tests exercise the following packages.

| Package | Scope |
| --- | --- |
| `@vesper/flux-compression` | Pure Vesper Snappy raw decoding and Xerial framing, LZ4 frames, gzip and DEFLATE, and Zstandard frames without external dictionaries. All decoders take a decompressed byte limit. |
| `@vesper/flux-sasl` | Kafka PLAIN and non-channel-bound SCRAM-SHA-256/512. The caller sets the PBKDF2 work limit. |
| `@vesper/flux-auth` | Kafka SASL handshake, correlation checks, PLAIN and SCRAM exchanges, and verification of the server response. The state machine owns the nonce. Pass the complete response without the length prefix to `auth_next`. An empty next request signals success. Discard the exchange on error. |
| `@vesper/flux-tls` | Stream TLS 1.3 with X25519 and AES-128-GCM, optional ALPN, record fragmentation and key updates. Callers supply an authenticated leaf DER and its P-256 or Ed25519 public key for the requested host. This profile has no CA chain or hostname validator. |
| `@vesper/flux-pulse` | Linux epoll I/O through Pulse on a host-connected TCP descriptor. The caller retains the descriptor and closes the Pulse handle before releasing it. |
| `@vesper/flux-channel` | TLS over Pulse for one outstanding Kafka request at a time. Vesper performs the handshake and record I/O, bounds the response, checks correlation IDs, and closes the channel on any exchange failure. |

The Rust test host opens the TCP connection and supplies the descriptor, trusted leaf and public key to `channel_open`. For each complete length-prefixed request, `channel_call` returns the Kafka response including its header and excluding the length prefix. The host calls `channel_close` before dropping the TCP stream. The channel makes a best-effort TLS close notification on a clean shutdown.

## Replay

`kafka-4.3.2.wire` contains one real PLAINTEXT exchange recorded on loopback from the SHA-512-verified Apache Kafka 4.3.2 release used by the Flux workflow. It contains 12 alternating request and response pairs, each frame including its big-endian signed 32-bit Kafka length. It contains no passwords or private keys.

`replay_apache_kafka_4_3_2` in `src/kafka_compression_tests.rs` rebuilds all requests byte for byte. It checks API versions, topic creation, metadata, one Produce and Fetch pair per codec, and the final offset. To refresh the fixture, pass a recorder to `exercise_broker` against a fresh one-node KRaft broker and concatenate each request followed by its complete response. Preserve the fixture topic, client ID, timestamps and codec order. The Linux Pulse tests serve the same responses over plain TCP and a rustls TLS 1.3 loopback connection.

## Local checks

Run the crate unit tests for compression differentials and replay. The opt-in timing test measures encode plus decode on the same deterministic payload in Rust, Vesper, Vesper, Rust order.

```
cargo test -p vesper-flux --lib
cargo test --release -p vesper-flux --lib compression_abba -- --ignored --nocapture
```

The standalone Bazel targets compare SASL with rsasl, TLS with rustls, and the Pulse TCP exchanges with the recording. The last command requires a local JVM and `VESPER_KAFKA_HOME` pointing to the Apache Kafka distribution. It provisions a temporary broker on loopback, authenticates all three mechanisms, and checks compressed record batches under each one.

```
bazel test //crates/vesper-flux:sasl_differential
bazel test //crates/vesper-flux:stream_tls_differential
bazel test //crates/vesper-flux:pulse_differential
bazel test //crates/vesper-flux:native_kafka_interop --test_env=VESPER_KAFKA_HOME
```
