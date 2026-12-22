# Transport comparison inventory

The Prism endpoint and the installed QUIC endpoint share Vesper
wire codecs. The Rust Warp endpoint in `tools/warp-oracles` drives
TLS, streams and I/O from Rust. The Vesper application entry point is the default
`vesper-endpoint` feature of `vesper-prism-h3`.
The Rust Warp endpoint and Quinn comparisons of the H3 suites are the manual
oracle workspace `tools/warp-oracles/prism-h3`.
Rustls and Quinn are independent peers in that test build. A passing
comparison tests only the named behavior.

For direct QUIC TLS use, the default features of `vesper-warp-tls`
build the same Vesper channel without Rust Warp or Prism. Its
`packages/vesper-prism-warp-live-check` checks Initial loss recovery,
server-only and mutual handshakes and protected confirmation across the
three ciphers.
The `rustls-compat` feature adds the rustls API.

## Callers and contracts

| Rust caller | Vesper surface | Remaining dependency |
| --- | --- | --- |
| `vesper-warp::handshake` and its TLS setup, identity, secrets and packet spaces | `@vesper/warp-tls`, `channel`, `authenticate`, `resumption`, `update` | Warp's Rust endpoint exposes rustls setup types. Users of the Vesper surface pass a trust store or pinned identity, parameters and an explicit clock. |
| `vesper-warp::endpoint` and `stream::StreamSet` | `channel`, `listener`, `route`, `mux`, `recovery`, `@vesper/prism-h3-warp::streams` | The application endpoint implements reliable stream and datagram delivery. `raw.ves` handles the unreliable Echo and Discard modes with a paced FIFO. The mapped XDP adapter can hold raw frames through ACK or loss. `launch.ves` shares raw launch reservations and listener turns across connections. The Rust endpoint also stages reliable sends and owns NIC submissions. |
| Prism `Transport`, `ClientConnection`, `ServerConnection`, Prism services and WebTransport | `ScheduledTransport`, `@vesper/prism-h3-warp`, `@vesper/prism-h3-linux` | The standalone feature removes the installed Warp adapter. The default feature offers that adapter. The public Rust API retains its trait and host adapters. |
| `packages/vesper-sim-driver/src/umem.ves` | `@vesper/warp-xdp` exercises mapped queues | The simulation uses SoftXsk, conservation accounting and fault injection. Mapped queue replay does not replace that API. |

## TLS and QUIC

The left column names the Rust tests under each crate's `tests/`
unless a different directory is shown. Vesper files ending in
`.ves` are in the corresponding Loom package. `port/` here means
the suites in `tools/warp-oracles/warp-tls/tests/`, which run by
hand like the rest of the Warp crates. H3 comparisons below use
`tools/warp-oracles/prism-h3/tests/`.

| Rust suite | Vesper coverage and remaining checks |
| --- | --- |
| Warp TLS `src/varint.rs`, `params.rs` | `params.ves` and `port/params.rs` compare complete lists, unknown fields, encodings, CID limits, truncation and bit mutations. Handshake validation binds CIDs. `port/endpoint.rs` compares six invalid rustls server parameter lists with Rust and authenticates the resulting Handshake close, including its transport code and CRYPTO frame type. |
| Warp TLS `src/reassembly.rs`, `handshake.rs` | `flights.ves`, `receive.ves`, `space.ves`, `update.ves`, `port/differential.rs`, `port/quinn.rs`, `port/retry.rs` and `port/udp.rs` exercise reordered CRYPTO, key discard, key updates, all three suites, identity, time, ALPN, Retry and independent Finished/key agreement. |
| Warp TLS `zero_rtt.rs` | `port/resumption.rs`, `port/retry.rs`, H3 `warp_prism.rs::zero_rtt` and `quinn_datagrams.rs` cover fresh and consumed tickets, full fallback, rejection, replay and both early-data directions with the Vesper pair. |
| Warp `src/packet_number.rs`, `src/varint.rs`, `packet_number.rs`, `headers.rs`, `frames.rs`, `lifecycle_frames.rs`, `lean_model.rs` | The installed build calls the Vesper packet-number, varint, header and frame kernels. Keep the Rust randomized, malformed, truncation, permission and executable-model tests. `packet.ves`, `space.ves` and `port/quinn.rs` also cover protected packet boundaries. |
| Warp `src/cc.rs`, `ack_tracking.rs`, `recovery.rs`, `pacing_lead.rs` | Installed ACK and recovery kernels plus `recovery.ves`, `congestion.ves`, `delivery.ves` and `port/bbr.rs` for RTT, ACK ranges, duplicate packets, timer loss, PTO, ECN, migration and BBR state. The raw tests check pacing and recovery accounting. `launch.ves` and `port/endpoint.rs` test shared capacity, deferred ACK pacing, early send suppression, connection fairness and epoch reuse. Compare live NIC lease scheduling independently. |
| Warp `src/stream.rs`, `stream_limits.rs`, `streams.rs`, `stream_endpoint.rs` | Vesper stream kernels, `sender.ves`, `receive.ves`, H3 `vesper/warp/src/lib.ves`, `warp_prism.rs` and `packages/vesper-prism-warp-live-check` exercise partial I/O, priorities, limits, resets, stop, FIN, event ordering, credit renewal, slot reuse, reordering and retransmission. Protected packet tests check the local and peer close codes and frame types for invalid direction, limits, final size and malformed frames. The stream tests check all three BLOCKED notifications and their limits. The separate `RawPath` API exposes overlapping STREAM ranges without reassembly and suppresses automatic retransmission. |
| Warp `handshake_endpoint.rs` | H3 `quinn_datagrams.rs`, `vesper-prism-h3/tests/support/endpoint.rs` and `packages/vesper-prism-warp-live/src/loss.ves` (run by `packages/vesper-prism-warp-live-check`) cover protected flights, short Initials, unequal CID lengths, anti-amplification, negotiation errors, buffered packets and deterministic packet loss. Allocation parity remains open. |
| Warp `src/lifecycle.rs`, `lifecycle_endpoint.rs`, `lifecycle_rest.rs` | `port/endpoint.rs`, `port/resumption.rs`, `port/udp.rs`, H3 `warp_prism.rs` and `quinn_datagrams.rs` cover Retry, versions, token binding, CID turnover, validated paths, idle timers, draining, preferred addresses, resumed loss, coalesced writes and closes. The rebinding tests cover stale migration packets, unknown server addresses, retained BBR state and address validation followed by a full MTU probe. |
| Warp `quinn_interop.rs` | `port/udp.rs`, `port/quinn.rs` and H3 `quinn_datagrams.rs` exercise both handshake roles, loss, Retry, resumption with early stream data, close, version negotiation and preferred addresses. The UDP tests restart each peer to check stateless reset, validate a second connection with NEW_TOKEN in each direction, and test Quinn stream replay after Vesper rejects 0-RTT. Quinn accepts the server’s preferred address and additional CIDs while continuing to use the original address. |
| Warp `src/endpoint.rs`, `endpoint.rs`, `review_fixes.rs` | `port/endpoint.rs` covers CID lookup and stale slots, ACK fallback, PTO and close. H3 and raw tests cover explicit and automatic key updates and receive key retirement. The listener tests compare 257 slots against a stable deadline sort, then release and reuse slots. `raw.ves` with `port/endpoint.rs` exercises protected raw echo, ACK fallback, 300 paced packets, a saturated two-slot queue and lost echo recovery with PING. `warp_prism.rs` checks listener dispatch before and after slot reuse across every CID width against hash, SIMD and scalar lookups. The live harness verifies raw echo, both release orders, a dropped frame and per-packet TX and RX counts in mapped queue replay. Keep live NIC lease and cleanup comparisons open. |
| Warp `zero_alloc.rs`, `stream_zero_alloc.rs`, `endpoint_zero_alloc.rs` | `warmed_raw_endpoint_allocation_count` measures ordinary raw calls. `cache_differential` measures prepared packet keys against the same one-shot control for all three ciphers on Linux. Keep the separate reliable stream and installed endpoint checks. |
| Warp `tcp_bbr.rs` | TCP is a different transport. Keep its Rust integration tests when changing the shared congestion controller. |

The Linux differential binary wraps malloc, calloc and realloc and arms a
thread-local counter only for the measured calls. Constructing a raw path
must allocate. The test excludes the harness, handshake, key changes,
NIC setup and retransmitting stream adapter. On AES-256, reusing the
1-RTT scratch space and inspecting each protected header once keeps send
and receive to two allocations each. The standalone H3 process separately checks that live Vesper objects
return to baseline after HTTP requests, migration, resumption and disposal
for each cipher. This checks for leaks independently of allocation frequency.

The `cache_differential` harness compares complete 100- and 1,300-round
Vesper runs. Both include setup, expansion and teardown of two peers.
It checks that each run frees as many allocations as it makes.
Each extra round sends, authenticates and checks a 512-byte STREAM,
its echo and an ACK. The additional 1,200 rounds allocate zero times
with prepared keys. Ordinary operations allocate 14,400 times for
AES-128 or AES-256 and 7,200 times for ChaCha20. Separate traces mix
prepared and ordinary peers, rotate traffic keys and check that a
damaged packet leaves the valid packet deliverable.

Warp's custom raw `Responder::on_stream` is exposed as an iterator over
the authenticated payload and a bounded reply encoder. The protected
`raw_custom_dispatch` test checks overlapping STREAMs, an empty FIN,
ACK skipping and transformed replies in one packet. Loss notifications
remain available through `raw_event`. The host supplies connection and
address metadata when observing protected sends.

## Prism H3 and UMEM

The scheduled Vesper service in `packages/vesper-prism-h3-endpoint/src/service.ves`
uses the same connection and stream offsets as Warp. Two tests cover the
boundary between HTTP and the reliable transport.

- `test_scheduled_direct_delivery_waits_for_data_and_fin` checks both ACK
  orders for the frames produced by the HTTP driver. A single ACK must
  leave the stream live and the last ACK reports `Finished` exactly once.
- The scheduled-channels check in `packages/vesper-prism-warp-live-check` covers Warp's
  `stream_endpoint.rs::closing_suppresses_queued_packets`. Each peer has
  a protected STREAM packet waiting on TX when an invalid HTTP datagram
  causes closure. The local peer sends only CONNECTION_CLOSE, its retry
  keeps the same packet number and the draining peer sends nothing.
  This runs over IPv4 and IPv6 UDP and mapped AF_XDP replay.

| Rust suite | Vesper coverage and remaining checks |
| --- | --- |
| H3 `src/{error,frame,message,priority,capsule}.rs`, `src/qpack/{huffman,prefix}.rs`, `frame_codec.rs`, `message_rules.rs`, `qpack_{encode_golden,qifs,rfc,tables}.rs`, `robustness.rs` | Run unchanged against the Vesper core in both builds, including malformed and golden inputs. |
| H3 `h3_mem.rs`, `webtransport_mem.rs`, `priority_bodies.rs`, `wtransport_interop.rs`, `port_differential.rs`, `divergence.rs` | Both builds use the Vesper session and message cores. Keep the negative divergence build distinct from positive tests. `packages/vesper-prism-warp-live-check` runs the exchanges and error paths of `h3_mem.rs`, the WebTransport scenarios of `webtransport_mem.rs` and the priority and streaming-body scenarios of `priority_bodies.rs` over the Vesper Warp transport (`h3_mem.ves`, `h3_mem_errors.ves`, `h3_wt.ves`, `h3_sched.ves`). |
| H3 `warp_prism.rs`, `warp_webtransport.rs`, `quinn_datagrams.rs` | They are in `tools/warp-oracles/prism-h3` and compare both transports by hand (`cargo test`). `packages/vesper-prism-warp-live-check` checks the Vesper endpoint without Rust Warp, including UDP and mapped-queue replay, as a Vesper executable, and `packages/vesper-prism-warp-endpoint-check` checks handshakes, migration and the blocks left allocated (both in `aspect acceptance test-host-packages`). On Linux, `interop/` uses independent Quinn and h3 clients over UDP and compares seven responses from both Warp servers, including headers, routing errors and stream credit renewal. |
| Warp UMEM `rings.rs`, `lean_model.rs` | Run both UMEM feature configurations. The XDP codec tests additionally check Linux descriptor bytes against the recorded Rust encoding, mapped extents, wraparound, invalid windows and the redirect program's instruction bytes. |
| Warp UMEM `soft_nic.rs`, `zero_alloc.rs`, `abba.rs` | Keep the Rust scripted and loopback fault traces, owner accounting, allocation checks and timing in the UMEM feature comparison. The standalone XDP queue supplies a distinct mapped-descriptor replay. |
| Warp UMEM live AF_XDP (`xdp/live`) | Require actual socket open, redirect attach, RX, turn-around TX, fresh TX, completion and the pass-through of IPv4 options and fragments on Linux for a live result. A denied AF_XDP socket or BPF load exits 77 and counts as skipped; a replay never counts as live coverage. |
