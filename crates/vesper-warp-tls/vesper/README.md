# Warp TLS candidate

[Issue #7823](https://github.com/robot-head/vesper/issues/7823) tracks this Vesper implementation. The Rust crate still drives shipping connections. Its public API and tests are unchanged.

## Profile and ownership

This package exchanges TLS 1.3 handshake messages on QUIC v1 CRYPTO streams. It uses X25519, AES-128-GCM and SHA-256. The server signs with Ed25519. The client accepts Ed25519 or P-256 signatures.

The client caller must supply a leaf DER certificate and its matching public key that it has already authenticated for the requested server name and time. Never take these credentials from the received flight. The pinned pair is compared with the leaf and used for CertificateVerify. The package does not build a certificate chain, check hostname or expiry, or implement resumption, early data or HelloRetryRequest.

Keep one FlightReader per incoming encryption level. Pass the sender role and whether the level is Initial when constructing it. The reader appends exactly one complete flight to the output. Discard the connection on error and call `quic_tls_close` to erase retained secrets.

Retain separate sealer and opener states for each packet number space. Use `quic_tls_one_rtt` once per connection and keep the returned state across key updates. Pass only acknowledgments of packets actually sent. Call `close_data_keys` on teardown. Client confirmation follows HANDSHAKE_DONE or acknowledgment of a 1-RTT packet. Confirmation discards the Handshake keys.

## QUIC v1 transport

Use `boundary` to split a coalesced datagram at each packet end and check the destination connection ID. Keep a `ReceiveSpace` and a `Receiver` per encryption level. The receive path reconstructs truncated packet numbers, rejects replays and verifies packet protection before committing received ranges. Pass only authenticated plaintext to the frame decoder. A protocol violation on authenticated input terminates the connection.

Once confirmed, `quic_tls_first_stream` allocates one locally initiated bidirectional stream using the peer's authenticated transport parameters. This path owns the entire connection send credit and the application packet number sequence. Its first packet number is zero. Use it before sending any application packets. Keep at least three history slots so the path can reserve two for probes.

* Queue bytes with `stream_path_offer`. Send each nonempty datagram from `stream_path_send` immediately. A zero length means the sender is idle or blocked.
* Feed each incoming application packet to `stream_path_receive`. It processes stream bytes, credit grants and ACKs. Loss queues the affected byte ranges for retransmission with fresh packet numbers.
* Use `stream_path_ack` for ACK-only packets. On timer expiry call `stream_path_timeout` and use `stream_path_probe` for the indicated probes. Use a monotonic nanosecond clock throughout. If repeated timeouts fill the history, `stream_path_probe` returns `TooManyTracked` without consuming a number. A delayed ACK can still release the outstanding packets. An endpoint with no further input must apply its idle timeout.

The recovery driver reuses the Warp RTT and loss kernels for all three packet number spaces and applies NewReno congestion control. The integrated stream path starts after confirmation. Handshake retransmission, multi-stream scheduling, Retry, migration, connection ID management and the production UDP/XDP endpoint still require the existing stack.

## Verification

```
bazel test --config=sh7-compiler //crates/vesper-warp-tls:tls_differential --test_output=errors
```

The native test target links the generated Vesper object and bindings only into the differential. It compares parameter wire bytes and errors, replays fragmented CRYPTO input, drives both sides against rustls and exercises key updates. The Quinn tests compare protected packets and exchange a bidirectional stream with an in-memory server endpoint. The harness drops the first request packet and reorders the others. Quinn's ACK triggers a congestion-window reduction and retransmission. The response arrives in reverse order, including a replay. The harness supplies datagram delivery, time and transitions between encryption levels. It uses no network interface. A separate probe test supplies a synthetic ACK after opening both encrypted probes.

The package checker needs `warp_keys.vsys` to match the lifecycle declarations in `crates/vesper-warp/vesper/src/lib.ves`. Only the sans-I/O functions are reachable in the generated object. The reference evaluator loads both WarpKeys and Crypto even when lifecycle functions are unused.

The optional `parameter_round_trip_abba` test times decode and canonical re-encode on client and server fixtures. Run it with `-c opt --test_arg=--ignored --test_arg=parameter_round_trip_abba --test_arg=--nocapture --test_output=all` on the same target. Two optimized native runs on 2026-12-15 measured median Vesper/Rust ratios of 1.033× and 1.143× on one CPU. Each run used seven samples of 100,000 client and server pairs per leg. The census records the final run. This measurement excludes the handshake and packet processing.

The test-only self-signed Ed25519 certificate is for `warp.test` at the fixed fixture time. Its seed is public test data. Keep the Rust implementation and all Rust tests until the remaining profiles and error paths have matching differential coverage.
