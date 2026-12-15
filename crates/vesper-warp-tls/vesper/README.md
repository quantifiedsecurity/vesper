# Warp TLS candidate

[Issue #7823](https://github.com/robot-head/vesper/issues/7823) tracks this Vesper implementation. Warp's installed Rust endpoint keeps the default `rustls-compat` API until differential testing covers all profiles.

## Direct use

Loom consumers import `@vesper/warp-tls`. Cargo consumers can enable `vesper-endpoint` on `vesper-warp-tls` and import `vesper_warp_tls::endpoint`. Disable default features to omit rustls and the Rust Warp crypto crate. The standalone build links the Vesper implementation to `vesper-crypto-sys` through the generated ABI. Bazel consumers can depend on `//crates/vesper-warp-tls:standalone_port`. Both builds check the committed binding against compiler output.

[The direct consumer test](../tests/endpoint_standalone.rs) drives both peers with an explicit clock, drops the first Initial, wakes the sender at the probe timeout, authenticates the server certificate and confirms the handshake with a protected packet. It runs each supported cipher and checks cleanup after each connection.

```text
cargo test -p vesper-warp-tls --no-default-features --features vesper-endpoint --test endpoint_standalone
bazel test --config=stage2-ports //crates/vesper-warp-tls:endpoint_standalone
```

## Profile and ownership

This package exchanges TLS 1.3 handshake messages on QUIC v1 CRYPTO streams. The client sends an initial X25519 key share and defaults to AES-128-GCM with SHA-256. Select AES-256-GCM with SHA-384 or ChaCha20-Poly1305 with SHA-256 using `quic_tls_client_with_cipher` or `quic_tls_server_with_cipher`. Pass the same suite to `crypto_path_with_cipher` and `receive_space_with_cipher`. Initial packets always use AES-128-GCM.

The server accepts X25519, secp256r1, secp384r1 and X25519MLKEM768 shares. The low-level single-flight API requires a usable first share. The channel scheduler can request a new share. The client supports a single TLS HelloRetryRequest, including cookie-only retries. To handle it, call `wire::is_retry` on the received Initial CRYPTO message before `quic_tls_server_hello`. On a retry, call `retry::begin` with the elapsed milliseconds since sending the first ClientHello. Send its second ClientHello at the next CRYPTO offset, retaining the Initial keys. Consume the linear `RetryKey` with `retry::finish` when ServerHello arrives or `retry::abandon` if the connection fails. Close the failed connection with `quic_tls_close`. A retry updates the resumption binder, disables 0-RTT and returns queued early stream data to the 1-RTT sender after confirmation. QUIC Retry uses the separate `crypto_path_retry` API.

To negotiate a list create `preferences_new()`, then call `preferences_cipher` and `preferences_protocol` in order of preference. Add at least one of each. The list accepts 4096 encoded ALPN bytes. Use `quic_tls_negotiate_client` or `quic_tls_negotiate_server`. The server picks its first mutually supported suite and protocol. On the client read the selected cipher after processing ServerHello, then call `crypto_path_select` before the first Handshake send. Construct the Handshake receive space with this cipher. Read the selected ALPN after processing the authenticated server flight.

Both peers support Ed25519, ECDSA P-256 and P-384, and RSA-PSS signatures using RSA encryption keys and SHA-256, SHA-384 or SHA-512. The default server accepts a leaf certificate and raw Ed25519 seed. For other keys or intermediate certificates, use `server_chain_new` and `server_chain_add` with the leaf first, then intermediates in order. Check each insertion. Supply this chain and the matching key to `quic_tls_server_with_chain`. ECDSA and RSA private keys use DER PKCS #8. The caller retains the private key and handles its erasure.

The RSA and P-384 test certificates for `warp.test` share a synthetic RSA test root. Both leaf keys are public test data. The RSA key comes from the crypto-sys fixtures. Use these credentials only in tests.

Use `quic_tls_verified_server_flight` with a trusted DER root and current Unix time in seconds. It validates the server chain through Aegis, checks the server identity and digitalSignature usage, then verifies CertificateVerify with the leaf key. This profile accepts up to 32 presented certificates.

Pass an ASCII DNS name or an unbracketed IPv4 or IPv6 address to the client constructor. The client removes a terminal DNS root dot for SNI and matches DNS subject alternative names case-insensitively. For IP addresses it omits SNI and compares the address octets only with iPAddress entries. A numeric dNSName cannot authenticate an IP address. The `ip-san.der` fixture exercises both name types using the existing P-384 test key and synthetic RSA test root.

After Finished, use `quic_tls_peer_certificate_count` and `quic_tls_peer_certificate` to read copies of the authenticated DER entries in wire order. Index zero is the leaf. Missing entries yield empty bytes. The client ticket cache retains this chain for a resumed handshake. A full handshake after a rejected PSK replaces the chain. The default server authenticates only itself.

For multiple roots or revocation checking use `quic_tls_verified_with_store`. Create a store with `trust_store_new(require_crls)` and populate it from trusted local configuration using `trust_store_anchor` and `trust_store_crl`. Check each return value. The store allows 256 roots and 64 CRLs within a combined 4 MiB. With revocation enabled each non-root certificate needs exactly one current, signed, authoritative CRL. Replace the store when updating lists. Missing, ambiguous, expired and future lists fail verification. Without revocation the store rejects CRL additions.

The pinned `quic_tls_server_flight` API accepts a leaf DER certificate and matching public key already authenticated by the caller for the requested server name and time. Never take these credentials from the received flight.

Keep one FlightReader per incoming encryption level. Pass the sender role and whether the level is Initial when constructing it. The reader appends exactly one complete flight to the output. Discard the connection on error and call `quic_tls_close` to erase retained secrets.

Retain separate sealer and opener states for each packet number space. Use `quic_tls_one_rtt` once per connection and keep the returned state across key updates. Pass only acknowledgments of packets actually sent. Call `close_data_keys` on teardown. Client confirmation follows HANDSHAKE_DONE or acknowledgment of a 1-RTT packet. Confirmation discards the Handshake keys.

## Mutual TLS

For a required client certificate, use `quic_tls_mutual_server` to issue a
CertificateRequest in the first handshake. On the client pass the server
trust store, personal certificate chain, signature scheme and key to
`quic_tls_mutual_server_flight`. This mode requires a request and signs the
client proof only after authenticating the server's Finished. A client
without credentials answers a request with an empty certificate list.
The server requires a nonempty chain and verifies the client-auth EKU,
reference name, validity, signing usage, CertificateVerify and Finished
with `quic_tls_verified_client_flight`. Obtain the expected name from
trusted application configuration, independently of the wire data.
Use `quic_tls_handshake_reader` to reassemble the requested client flight.

For protected packets, call `channel_accept_mutual` on the server and
`channel_verify_mutual` on the client. The server pauses at
`Progress::VerifyClient`. Pass the client's trust store, expected name,
Unix time in seconds and local monotonic time in nanoseconds to
`channel_verify_client`. Confirmation and peer certificate access follow
successful verification. A missing certificate closes with the TLS
certificate_required alert. These APIs require a fresh handshake because
the ticket format carries no verified client identity. The test oracle
in `port/mutual.rs` borrows Chorus's test credentials and exercises
rustls independently in each peer role.

## Session tickets

With a `Mux`, call `mux_enable_tickets` on each side before receiving 1-RTT packets. Keep the TLS state alive until ticket processing finishes. On a confirmed server `mux_issue_ticket` returns the server cache entry and queues the encoded NewSessionTicket for reliable delivery. `mux_open` and `route_open` collect authenticated CRYPTO frames. Drain complete tickets with `mux_take_ticket` while `mux_ticket_ready` is true. The receiver allocates a bounded reassembly window on first use. Treat a post-handshake framing or buffer error as terminal.

For a caller-managed CRYPTO stream use `quic_tls_issue_ticket`, `handshake_message_len` and `quic_tls_store_ticket`. Scope each cache to a single TLS configuration, including its trust policy. A ticket is single use. Serialize access to each stored ticket, discard it on use or expiry and call `ticket_close` on eviction.

`quic_tls_resume_client` binds a ticket to its original reference name or address, ALPN, cipher and lifetime. `quic_tls_resume_server` verifies its binder and performs a fresh X25519 exchange. The server may answer an unknown or expired identity with a full handshake using `quic_tls_server_with_cipher`. After processing ServerHello use `quic_tls_handshake_reader` so the client accepts the matching flight shape. Use the original certificate verification policy for a full-handshake fallback.

0-RTT is opt-in on both peers. Limit use to replay-safe application data. Compare the remembered server limits with fresh transport parameters before accepting early data. Pass the same application `ReceiveSpace` to `quic_tls_open_early` and subsequent 1-RTT receives so packet number reconstruction, ACKs and replay checks span both key levels. The raw sender continues packet numbering from `quic_tls_seal_early`. Applications using this raw API must schedule rejected early bytes again after negotiation.

For the first client bidirectional stream, call `quic_tls_begin_early` before processing ServerHello. Use `early_stream_offer` and `quic_tls_send_early_stream` with the same connection IDs as the Initial. The sender enforces the remembered credits, datagram limit, congestion window and bounded history. After confirmation, call `quic_tls_finish_early` once to obtain a `StreamPath`. Accepted packets enter ACK and loss recovery at their original send times. Rejection requeues all bytes and FIN under the new transport limits. Both outcomes continue the application packet numbers. Use the raw packet API or this stream API exclusively on a connection.

For an accepting server, supply a client-originated stream-zero `Receiver` in `ZeroRtt` and the application's `OneRtt` receive space to `quic_tls_receive_early_stream`. After confirmation, call `quic_tls_promote_early` and retain both objects. This preserves out-of-order ranges, final size and duplicate suppression across the transition.

## Protected handshake scheduling

`@vesper/warp-tls::channel` pairs a `Channel` with one `QuicTls`.
Start with a client hello from `quic_tls_client_with_cipher` or the
server placeholder from `channel_listen`. Give `channel_new` the initial
destination ID, local source ID, MTU, initial RTT and packet history size.
On the server the caller's listener supplies the destination ID from
the first Initial. Use one monotonic clock in nanoseconds.

To use BBRv3, call `channel_bbr` before the first send on each channel.
Supply the allowed lead over the current monotonic clock and the current
time, both in nanoseconds. Initial and Handshake packets count towards
the window. The handshake bypasses the departure timer. Retry clears
old flight state and keeps this selection. After confirmation and key
discard, `recovery_inherit` carries the model into an application recovery
instance with the same MTU. The scheduled Prism endpoint automatically
performs this handoff.

- Before server admission, call `admission::admit_version` with the
  incoming datagram and a response buffer. Send a nonempty result
  directly to its source and skip connection allocation. The client
  ignores Version Negotiation after a Retry or authenticated response,
  or when the list includes v1. A matching response without v1 returns
  `ChannelVersion` and terminates the handshake silently.
- Feed each datagram to `channel_receive`. It authenticates long-header
  packets, learns the peer source ID, validates client-side QUIC Retry
  and returns the number of bytes consumed. It discards repeated Retry
  packets and skips duplicate or retired long-header packet numbers
  while processing the rest of the datagram. Preserve any remaining
  short-header packet for the application path. Low-level receive calls
  report replay-window misses through `SpaceError::Tracking`. Use
  `stale_packet` to distinguish them from other receive errors.
  The client can hold up to eight distinct Handshake packets of at most
  one MTU each before ServerHello. It authenticates them after key
  installation, dropping duplicates and failed tags. Excess packets
  rely on normal retransmission. An accepted Retry clears the queue.
  Once TLS moves to the next level, repeated CRYPTO bytes remain valid
  until key discard. Fresh bytes at the old level cause a protocol close.
- At `AcceptClient`, call `channel_accept` with the local transport
  parameters, ALPN, certificate chain, signature scheme and signing key.
  To use server preferences instead of a fixed cipher and ALPN,
  call `channel_negotiate` with the ordered suites and protocols.
  At `VerifyServer`, call `channel_verify` with the trusted root and
  current Unix time in seconds. Use `channel_verify_with_store` with a
  borrowed `TrustStore` for multiple roots or required CRLs. Only successful
  verification queues client Finished. Scope
  the client ticket cache to that trust policy, including the revocation
  lists. A resumed handshake authenticates by PSK without a fresh chain.
- Drain `channel_send` into an MTU-sized buffer until it returns zero.
  Call `channel_timeout` at `channel_deadline` and drain again.
  Initial and Handshake have distinct reassembly, ACK and packet number
  state. Server sends before address validation reserve up to one MTU
  against a budget of three times the authenticated bytes received.
- On `ChannelFailed`, read the channel's `failure` record. Never attach
  application keys. Negotiation and verification errors retain their typed
  result and queue a protected CONNECTION_CLOSE. Use
  `closing::channel_close` for an explicit transport failure. Keep servicing
  sends, receives and the timer until `failure.phase` is `Terminated`.
  A closing peer answers authenticated retransmissions at most once per
  PTO, without granting credit for duplicates. A draining peer stays
  silent. Both states expire after three PTOs. Dispose of the channel
  and TLS state at expiry.
- At `AttachApplication` on the client, retain the channel and TLS
  state while installing 1-RTT keys. Continue to schedule Handshake
  retransmissions until the client receives HANDSHAKE_DONE or an ACK
  for a packet sent under 1-RTT keys. ACKs for 0-RTT do not qualify.
  Then call `channel_confirm`. The server reaches `ChannelDone` after verifying
  client Finished. Dispose of the channel with `channel_dispose` and
  release the TLS state with `quic_tls_close` at teardown.

For resumption, start with `quic_tls_resume_client`. Leave early data
disabled unless the operation is safe to replay.
At `AcceptClient`, `channel_identity` provides an untrusted lookup key for
the server ticket cache. With a matching ticket call `channel_resume`.
A false result permits certificate negotiation with `channel_negotiate`.
An error terminates the attempt. Ticket binders are verified in Vesper.

For 0-RTT, issue a single-use ticket with early data enabled. Take it
exclusively from the server cache before enabling `channel_allow_early`
on the first `AcceptClient`. A server that skips this call can still
resume the session while rejecting early data. `channel_receive` leaves a
coalesced 0-RTT suffix unconsumed during ticket lookup and while early
keys are active. After acceptance, open it with `quic_tls_open_early`
and preserve its application packet numbers through confirmation. On
rejection, pass it back to `channel_receive` to skip rejected packets.
The Prism H3 endpoint manages this transition with `early_start` and
`scheduled_attach_early`.

To request address validation before allocating server state, use
`admission::admit_initial` on the entire Initial datagram with the token
key, source address and lifetimes below. A refused Retry token fails
admission. An invalid NEW_TOKEN removes the validation shortcut. If
`validated` is false and policy requires Retry, reply with `admit_retry`
and a fresh source ID. Otherwise use `channel_admitted` in place of
`channel_new` and feed the datagram to `channel_receive` on this same
address. Use `admit_parameters` to set the original and retry IDs in
the encoded server parameter template. The client can use a cached
NEW_TOKEN with `channel_use_token` before its first send.

If the server sends TLS HelloRetryRequest, `channel_receive` stops at
`RetryRequested`. Call `channel_begin_retry` to queue the second
ClientHello. Hold its linear key while servicing the normal timer and
packet loop. Consume the key at `RetryReady` with `channel_finish_retry`,
supplying the current time for any buffered packets, or on abandonment with `retry::abandon`. Feed any coalesced suffix
through `channel_receive` after installing the new keys.

Hosts using export ABI v4 can instead drive the client with
`channel_receive_client`. Lend one empty `EcdhSlot` for this handshake
and call `ecdh_clear` on teardown. The host stores only the opaque
NIST private key across calls because the ABI cannot export a linear
extern field inside a key owner. The remaining retry state belongs to
the Vesper channel.

On the server, `channel_accept` and `channel_negotiate` request a
new share if the client supports a common group but supplied no usable
share. Use `channel_group` before receiving the first packet to restrict
selection to one group. A queued retry returns to `PollHandshake` without
installing handshake keys. At the next `AcceptClient`, repeat the same
selection procedure, including the ticket lookup. The retry transcript
contains the synthetic message hash. The server rejects changes to the
original parameters and verifies the updated binder before consuming a
ticket. HelloRetryRequest always rejects early data.

## QUIC v1 transport

Use `boundary` to split a coalesced datagram at each packet end and check the destination connection ID. Keep a `ReceiveSpace` and a `Receiver` per encryption level. The receive path reconstructs truncated packet numbers, rejects replays and verifies packet protection before committing received ranges. Pass only authenticated plaintext to the frame decoder. A protocol violation on authenticated input terminates the connection.

Use one `CryptoPath` for both Initial and Handshake. Queue each TLS flight once with `crypto_path_offer` and transmit with `crypto_path_send`. Feed incoming packets to `crypto_path_receive`, send acknowledgments with `crypto_path_ack` and call `crypto_path_timeout` on timer expiry. The path uses independent packet number spaces with shared congestion control. Retire each space with `crypto_path_discard` when its keys are discarded.

For an incoming Retry, call `crypto_path_retry` before processing any authenticated server packets. On success use the returned Initial keys, the stored Retry SCID and token for the next Initial and the original destination plus Retry SCID when validating the peer parameters. The path resends the original CRYPTO bytes with new packet numbers.

Servers use `address_token` with a dedicated 32-byte random key, IP octets, UDP port and issuance time. For Retry include the original destination ID and pass the result to `retry_packet`. For NEW_TOKEN omit the ID and pass the result to `new_token_frame` and `mux_offer`. Validate incoming tokens with `address_validate` using the same clock and separate lifetimes in nanoseconds. A client route retains the most recent authenticated NEW_TOKEN of up to 128 bytes in `saved_token`. Scope any longer-lived cache to the server identity. Use `reset_secret` and `stateless_reset` with a separate random reset key for local IDs and unknown short-header destinations.

Once confirmed, `quic_tls_first_stream` allocates one locally initiated bidirectional stream using the peer's authenticated transport parameters. This path owns the entire connection send credit and the application packet number sequence. Its first packet number is zero. Use it before sending any application packets. Keep at least three history slots so the path can reserve two for probes.

* Queue bytes with `stream_path_offer`. Send each nonempty datagram from `stream_path_send` immediately. A zero length means the sender is idle or blocked.
* Feed each incoming application packet to `stream_path_receive`. It processes stream bytes, credit grants and ACKs. Loss queues the affected byte ranges for retransmission with fresh packet numbers.
* Use `stream_path_ack` for ACK-only packets. On timer expiry call `stream_path_timeout` and use `stream_path_probe` for the indicated probes. Use a monotonic nanosecond clock throughout. If repeated timeouts fill the history, `stream_path_probe` returns `TooManyTracked` without consuming a number. A delayed ACK can still release the outstanding packets. An endpoint with no further input must apply its idle timeout.

For the raw responder interface create a `RawPath` on an established
connection before sending any application packet. Each path exclusively
owns its packet numbers, recovery history and pacing. Supply its 1-RTT
keys on each operation. Raw mode exposes overlapping STREAM ranges in
arrival order and leaves stream flow control and retransmission to the
application. Use the reliable Prism adapter for HTTP/3.

* `raw_offer` queues one STREAM. A full queue returns false. An invalid
  ID, offset or oversize frame raises a frame error.
* `raw_open` authenticates the packet and returns the plaintext span in
  the input buffer. `Responder::Discard` acknowledges and counts streams.
  `Responder::Echo` also queues a reply preserving the stream IDs,
  offsets, FIN flags and bytes. A reply that cannot fit with its ACK
  falls back to the ACK alone.
* For a custom responder, select `Responder::Discard` and pass the
  authenticated plaintext to `raw_next`. Start at zero and resume at
  each returned `end` until the result is empty. Read the STREAM bytes
  from `payload[start..end]`. Overlaps and empty FINs are preserved.
  Build replies with `raw_encode` in successive slices of a scratch
  buffer. A zero return means the next frame did not fit. Submit the
  written prefix with `raw_reply` to queue all responses together.
  A full queue refuses the reply. An empty, malformed or non-STREAM
  submission raises a frame error without queuing a partial response.
* Drain `raw_send` until it returns zero. Use `raw_deadline` and
  `raw_timeout` to resume deferred BBR departures and send PING probes.
  Read `raw_event` after receive and timeout for each loss or ACK. Its
  batch lasts until the next receive or timeout. The report counts
  packets tracked by recovery. The socket owner maintains descriptor
  ownership and completion separately.
* The default send key budget is 4,194,304 packets. Use
  `raw_set_key_interval` to change it. A queued STREAM or probe can
  start an update once the peer has acknowledged this generation.
  `raw_update_keys` requests an immediate update under the same ACK
  rule. Peer updates reset the send count. Continue polling
  `raw_deadline` while idle so `raw_timeout` erases the previous
  receive key when its retention window ends.

### Reuse expanded packet keys in Vesper

For a long-lived raw path, call `update::prepare(sink keys)` once with the
confirmed 1-RTT keys. Use `raw::raw_send_prepared` and
`raw::raw_open_prepared` in place of the ordinary send and receive calls.
The linear `Prepared` value retains the current AEADs and AES header keys.
Keep it with the same path. Pass `inout prepared.keys` to `raw_timeout`.
If you call `raw_update_keys` directly, follow it with
`update::refresh(inout prepared)`. The prepared packet calls refresh
automatically as generations change.

On every exit, including a failed exchange, call
`update::close_prepared(sink prepared)` to free the handles and erase
the keys. To continue with the ordinary API, use `update::release`
instead and retain the returned `OneRtt` until closing it. The prepared
path uses the existing crypto interface. Setup, generation changes,
previous-generation packets and connection close can still allocate.
The regular generated host bindings continue to take ordinary keys.

### Shared raw launch queue

For multiple raw paths, create one `launch_new` queue with the connection
count, fixed local CID width and shared packet budget. Use
`launch_register` with an empty raw FIFO. Keep the returned slot, path and
keys together until `launch_release`. The queue reserves space across all
connections. Each path holds its own payloads and the listener maintains
one pending wake per owner.

With prepared keys use `launch::launch_open_prepared` for incoming
packets and `launch::launch_send_prepared` for departures. Both use the
same reservations, owner checks and timers as the ordinary queue.
Hold one `Prepared` value for each registered connection.

* Submit application data through `launch_offer` or `launch_reply`. A
  false result leaves the packet number and queue untouched. Use
  `launch_dispatch` to identify the owner of an incoming datagram, then
  `launch_open` with that owner's path and keys. Automatic echo replies
  share the budget. A refused echo still leaves its ACK pending.
* Drain `launch_poll` with a monotonic time. If the result indicates a
  timeout, call `raw_timeout` on that owner and consume its recovery
  events first. Call `launch_send` once on the selected connection.
  Send a nonempty result immediately. Preserve the packet outside the
  queue if the socket blocks. Each call rearms the owner for pending work.
  Sleep until `launch_deadline` when no other input is available.
* Sealing at departure preserves packet numbers across pacing waits.
  With a full queue an ACK waits behind its connection's paced data.
  Probes, idle expiry and key retirement still run. Closing a slot
  cancels its wake and returns unsent reservations. Destroy the old
  path and keys and keep the replacement slot's new epoch.

For multiple streams use `Mux` in place of the single-stream path. A scheduler such as the Prism H3 adapter queues retransmittable frame payloads with `mux_offer` up to `mux_capacity`. Use `mux_open`, `mux_send` and `mux_timeout` to drive authenticated input, ACKs, loss recovery and probes. The recovery driver reuses Warp RTT and loss kernels for all three packet number spaces and applies NewReno congestion control by default.

The low-level recovery driver also supports the Vesper BBRv3 controller.
Call `recovery_bbr` once before sending, supplying the launch queue's
maximum lead and current monotonic time in nanoseconds. Packet snapshots
share the bounded indexing of the recovery rings. Loss and ECN events
reach BBR before the ACK frame's delivery batch. Dropping handshake keys
releases that space's flight without recording a loss or RTT sample.
Use `recovery_can_send` for the window, `recovery_stats` for the next
departure time and controller counters, and `recovery_schedule` once per
paced packet. `recovery_limited` marks the application as out of data.
With `Mux`, the sender paces reliable data and DATAGRAM frames directly.
A zero result can indicate a deferred departure. Resume at `mux_deadline`
and keep processing incoming packets. ACK-only packets, PTO probes and
path validation bypass pacing. Moving to a new network clears the rate
estimates. Port-only rebinding preserves them.
The `:bbr_differential` test compares these outputs with Warp's
`QuicBbr` through overlapping number spaces, key discard, timer expiry,
congestion marks, packet loss and repeated ring reuse.

Install the idle policy with `mux_idle` before application traffic. The two timeout inputs are milliseconds from the local and authenticated peer parameters. Clock timestamps and `mux_deadline` are monotonic nanoseconds. The deadline includes delayed ACKs, recovery and connection shutdown. An idle timeout never sends a packet. Call `mux_close` for a transport or application close, then poll `mux_send` immediately. Keep receiving until expiry. An authenticated packet arriving during local close can schedule a rate-limited reply and reports `SpaceError::ConnectionEnded`. A peer close delivers the close frame alone, records its details in `numbers.peer_close` and starts silent draining. Release the path and erase the keys on `TimedOut` or `Terminated`.

To enable RFC 9221 include `max_datagram_frame_size` in the local transport parameters. Use `canonical_parameters_rfc9221` to retain the extension during canonicalization. The base `canonical_parameters` API keeps the RFC 9000 profile. After confirmation pass `quic_tls_datagram_limit` to `mux_datagram` for congestion-controlled unreliable sends. The limit includes frame overhead. DATAGRAM shares packet numbers and recovery but never enters the retransmission queue. A probe timeout sends a PING if no reliable payload is outstanding. Applications receiving raw payloads must check the negotiated local limit before delivering `datagram_at` spans.

The handshake's `channel_event` reports acceptance, Retry, 0-RTT decisions, completion, confirmation and termination. The Prism scheduler transfers any unread events into the route when attaching the channel. For routes used directly, drain `route_event` after receives, validation polls and timeouts to observe token storage, peer migration, validation success or failure and moves to a preferred address. Each connection retains its oldest 32 unread events, counts additional notifications in `events.dropped`, and delivers `ConnectionClosed` once after the queue drains on termination.

For migration create a `Route` with `quic_tls_route` after confirmation, supplying the original local transport parameters. Use one stable handle per local and remote address pair. Keep one `Mux` across all addresses. Pass authenticated payloads already received before confirmation to `route_feedback`, including any NEW_CONNECTION_ID coalesced with the handshake. For subsequent datagrams use `route_open` in place of `mux_open`. When packet authentication fails, check `route_stateless_reset` against the original wire bytes before discarding them.

Use `listener_new` for a bounded connection table with one fixed local ID length. Reserve alias space for all simultaneous local IDs and the original destination of each unconfirmed server connection. `listener_dispatch` parses one packet of a coalesced datagram. It identifies a connection or a candidate for Initial processing or a stateless reset. Check token validity, packet protection and admission policy before accepting a new Initial. Use `listener_register` to reserve the local ID and optionally the original destination for Initial and 0-RTT packets. Keep connection state at the returned slot and verify the epoch with `listener_live` on delayed work. Use `listener_release` after draining.

Schedule multiple connections with the same listener. A preallocated
indexed heap holds at most one wakeup per live slot. After registration
or a change to its state, call `listener_arm` with the current deadline
in monotonic nanoseconds and a flag indicating immediate work. Use
`channel_deadline` during the handshake and the data path's deadline
afterwards. Setting the deadline to `NO_DEADLINE` from the mux module
with no immediate work cancels the wakeup. Releasing a slot also cancels it.

Wait for I/O or `listener_deadline`. Call `listener_poll` with a
nondecreasing clock to take one due connection. A wakeup can report
both a timeout and pending work. Handle the timeout first, run a bounded
turn, then rearm with the updated deadline. Equal wake times use FIFO
order. An immediately rearmed slot follows the other due connections.
While a socket is blocked, leave the timer armed and enable immediate
work only after write readiness returns.

Servers can advertise one IPv4 and one IPv6 socket with `params_with_preferred`. Pass an empty slice and port zero to omit a family. Supply a fresh CID of the listener's configured length and its reset token. The route reserves sequence 1 for this ID, counting it against the active CID limit. `route_preferred` returns the address octets and port, preferring the current address family. A zero port means no address is available. After confirmation, use `route_preferred_path` on the server to identify the address pair containing the advertised local socket. On the client this call starts path validation, even if the server disabled general migration. Both peers continue using their original path for application sends until each validates its new path.

Call `listener_sync` at confirmation, after each `route_issue` before sending its announcement, and after processing a retirement. It checks for conflicts and capacity before replacing the slot's aliases. Active IDs are bounded by the negotiated limit and 16 slots per side. Use `route_migrate` on the client to start validation with a spare peer ID. Call `route_poll` before every send and on validation timer expiry. Send a nonempty result on the exact returned path. A zero length permits normal traffic with `route_destination` on the current validated path. A failed validation keeps the old path. The server distinguishes port changes from active migration using the caller's address comparison. If a new port sends too few bytes for a padded probe, the server can first validate the address with a short PATH_CHALLENGE under the amplification limit. A fresh 1200-byte challenge verifies the path MTU before the server moves traffic. Rebinding retains the congestion controller.

On Linux, `@vesper/warp-udp` can borrow a connected host socket for `udp_send` and `udp_receive`, or open an unconnected listener. Build the bind address with `udp_peer` using four or sixteen IP octets, a host-order port (zero chooses an ephemeral port) and an IPv6 scope ID, or zero for IPv4. `udp_bind` creates a linear socket with close-on-exec and optional nonblocking mode. Borrow `udp_descriptor` for polling and packet I/O. Use `udp_local` to discover the assigned address. Release the owner with `udp_close`.

For each `udp_receive_from`, dispatch exactly the received bytes through `listener_dispatch`. Use `udp_same_peer` to compare the IP, port and scope ID and `udp_ip` to extract the address octets for validation. Keep the peer address with the path being validated. Route a reply to that peer using `udp_send_to`. A truncated datagram returns its original length in an error and must be discarded. Applications own readiness and the mapping between path handles and socket addresses.

For AF_XDP, `@vesper/warp-udp` also exports `xdp_slot`, `xdp_receive` and `xdp_transmit` on caller-owned descriptor and UMEM slices. The [mapped socket driver](../../vesper-warp-umem/vesper/xdp/README.md) owns the Linux socket, queue mappings and frame accounting. The UDP migration test sends protected Quinn traffic through the descriptor codec in both directions. It uses deterministic ring memory and real UDP loopback, so live XDP redirection requires separate device testing.

## Verification

```
bazel test --config=stage2-ports //crates/vesper-warp-tls:tls_differential --test_output=errors
```

The native test target links the generated Vesper object and bindings only into the differential. It compares parameter wire bytes and errors, replays fragmented CRYPTO input, drives both sides against rustls and exercises key updates. The Quinn tests compare protected packets and exchange a bidirectional stream with an in-memory server endpoint. The harness drops the first request packet and reorders the others. Quinn's ACK triggers a congestion-window reduction and retransmission. The response arrives in reverse order, including a replay. A separate probe test supplies a synthetic ACK after opening both encrypted probes.

On Linux, `//crates/vesper-warp-tls:retry_differential` forces rustls to request each alternate group with each supported cipher. It also exercises a repeated retry and resumption with a new share while the Vesper client owns the ephemeral key.

On Linux, loopback tests use real UDP with an independent Quinn endpoint. They drop the first Initial and Finished, recover by timer, validate the server certificate chain and deliver application data. Each cipher is also exercised with Quinn's Retry, checking that the server accepts the echoed address token. The migration test rebinds to a new UDP port, drops a probe, validates the replacement path, changes IDs and checks the old reset token is retired. Socket tests deliver two independent protected connections to one listener on both IPv4 and IPv6. They cover conflicting binds, close and rebind, truncation, zero-length datagrams and nonblocking reads.

The package checker needs `warp_keys.vsys` to match the lifecycle declarations in `crates/vesper-warp/vesper/src/lib.ves`. Only the sans-I/O functions are reachable in the generated object. The reference evaluator loads both WarpKeys and Crypto even when lifecycle functions are unused.

The optional `parameter_round_trip_abba` test times decode and canonical re-encode on client and server fixtures. Run it with `-c opt --test_arg=--ignored --test_arg=parameter_round_trip_abba --test_arg=--nocapture --test_output=all` on the same target. Two optimized native runs on 2026-12-15 measured median Vesper/Rust ratios of 1.033× and 1.143× on one CPU. Each run used seven samples of 100,000 client and server pairs per leg. The census records the final run. This measurement excludes the handshake and packet processing.

The test-only self-signed Ed25519 certificate is for `warp.test` at the fixed fixture time. Its seed is public test data. Keep the Rust implementation and all Rust tests until the remaining profiles and error paths have matching differential coverage.
