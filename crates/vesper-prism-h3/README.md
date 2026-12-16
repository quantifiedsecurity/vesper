# vesper-prism-h3

QPACK (RFC 9204) and HTTP/3 (RFC 9114) for Vesper Prism over Vesper Warp.

> **Vesper port** (port wave P3b lane 5, [#1067](https://github.com/robot-head/vesper/issues/1067); the only build since SH6 lane 5, [#1400](https://github.com/robot-head/vesper/issues/1400)): the protocol core and the connection, client and session state machines are the Vesper library in `vesper/`. The Rust left is the boundary to the crate's Rust users: the `Transport` trait and the loop that carries Vesper's commands out against it, the Warp adapter (`warp.rs`), the Prism bridge (`prism.rs`) and the public types. See `docs/parallel-results/port-p3b-prism-h3.md` and `docs/parallel-results/rust-exit-prism.md`.

## Vesper Warp adapter

`vesper/warp` connects the Vesper role cores directly to Warp. Use
`driver_attach` after the QUIC TLS handshake confirms ALPN `h3`, before
opening any application streams. Supply the local transport parameters,
a bounded stream slot count and the same H3 configuration as the role core.
The adapter reads the peer's negotiated transport parameters.

For a client that has sent Finished and is awaiting HANDSHAKE_DONE, use
`packet_io_pending` before attaching the driver. Install the idle policy,
take the TLS 1-RTT keys once, and pass server 1-RTT packets to
`packet_confirm`. Preserve any application data from the returned payload
spans. At confirmation, attach the driver and pass those payloads through
`warp_receive`. Keep the original `PacketIo` and keys throughout. A server
can queue HANDSHAKE_DONE with `mux_handshake_done` after verifying Finished.

For protected packets, create a `PacketIo` with `packet_io_new`. Keep the
1-RTT keys, connection IDs and packet history for the life of the connection.
Pass each datagram to `packet_receive` and use `packet_server_poll` or
`packet_client_poll` to write protected packets. Poll until the byte count
is zero. Call `packet_timeout` when the recovery deadline expires. The
adapter authenticates packets before processing ACKs or application frames.
Lost frames and probes use fresh packet numbers and retain stream offsets.
The caller supplies the monotonic clock and datagram I/O.

The packet driver enables authenticated session tickets when negotiated.
Keep the TLS state until ticket processing finishes. Use the Warp TLS
`mux_issue_ticket` and `mux_take_ticket` calls on `PacketIo.path`. The Linux
loopback test repeats its HTTP and WebTransport exchange after resuming
with a ticket from the first connection.

Use `packet_idle` before application traffic to install the negotiated idle
timeout. Schedule `packet_timeout` and a role poll at `packet_deadline`.
For graceful connection shutdown call `packet_close` with the HTTP/3
application error and reason, then poll immediately. The packet driver
suppresses new stream traffic during closing and draining.

For multiple addresses pair the same `PacketIo` and keys with a Warp
`Route` created by `quic_tls_route`. Use `packet_receive_from` for incoming
datagrams. Before each role poll call `packet_route_poll` and send any
nonempty validation datagram on its indicated path. A zero length permits
the role poll to send on that path. Stream offsets and HTTP/3 state
survive validation, connection ID rotation and port rebinding.

For an existing QUIC packet driver, feed authenticated 1-RTT payloads to
`warp_receive`, then call `warp_server_poll` or `warp_client_poll` with a
payload buffer. Both paths replenish connection and stream receive credit
as the application consumes bytes. The advertised limits advance when
MAX_DATA and MAX_STREAM_DATA fit in the output buffer. Peer credit updates
can unblock writes. Reserve enough slots for both local concurrency and
the sum of the two initial peer stream limits. Implicitly opened streams
also consume slots. Once the application drains incoming data or observes
a reset and the outgoing side finishes, the adapter recycles the slot.
Continue polling to send MAX_STREAMS and let the peer open more streams.
When an open or write exhausts peer credit, the scheduler reports the
current limit once with STREAMS_BLOCKED, STREAM_DATA_BLOCKED or
DATA_BLOCKED. A local slot shortage alone sends no such frame. The
protected scheduler retains these frames for ACK and loss recovery.

Build a header list with `headers_new` and `headers_add`. Queue a request
with `warp_request`, passing an empty protocol for HTTP or a negotiated
protocol for extended CONNECT. Streaming requests use the client core's
body and FIN operations after the initial headers. Reply with
`warp_response` or accept a CONNECT with `warp_accept_session`.

For whole HTTP requests, `prism_start` drains the server events into a
service batch. Call `prism_next` until it returns no request. Each request
has the original target and the single decoded Prism target, plus its
method, headers and body. The authority supplies the first host header.
Middleware can use `prism_respond` directly. Otherwise call `prism_route`
with a Prism router and use the returned route index and captures to
select a handler. The batch automatically answers invalid targets,
missing routes, method mismatches, work-limit failures and unsupported
CONNECT requests. `prism_respond` filters hop-by-hop fields and starts
GOAWAY when the handler requests a close. Advancing the batch resets an
unanswered request. Inspect `batch.report` after draining, then poll the
server to transmit the queued replies. For streaming or WebTransport
applications use the event API directly.

Both the Vesper service and the Rust handler bridge use the same Vesper
header rules. The request bridge omits the original host field after
converting authority. The response bridge lowercases ASCII field names
and skips connection-specific fields and the supplied content length.
The HTTP/3 layer computes the body length. The bridge tests exercise
all 108,160 ASCII case combinations of the six filtered names and check
that similarly named fields, repeated values and their order survive.

After polling, call `warp_events` on the role's connection and iterate
`next_event` until `EventKind::NoEvent`. The batch owns its HTTP and
session bytes, so subsequent polls leave the prior batch intact. Use
`event_bytes` for a span and `next_field` on a copy of the headers or
trailers cursor. Repeated names keep their wire order.

Open a WebTransport stream with `warp_wt_open`. The first write flushes
the queued stream header through the HTTP scheduler. Both `packet_wt_write` and
`warp_wt_write` can consume zero application bytes under backpressure.
For `warp_wt_write`, deliver all `wire` bytes even when `bytes` is zero.
Retry only the unconsumed payload. Read with `warp_wt_read` and end the sending half with
`warp_wt_finish`. To cancel, pass a 32-bit application code to
`warp_wt_reset` for the sending half or `warp_wt_stop_sending` for the
receiving half. Poll to send the resulting QUIC control frames.
`warp_wt_session_of` returns the associated session until both halves
finish and any buffered data is consumed. The protected loopback test
checks distinct reset and stop codes on either side of a reserved code.
It exercises both QUIC DATAGRAM and capsule delivery on fresh and resumed
connections, rejects a non-UTF-8 close reason and verifies the code and
reason in the peer's `SessionClosed` event.

For HTTP datagrams over QUIC, advertise `max_datagram_frame_size` during
TLS, enable `h3_datagram` and use `driver_attach_params` with the original
local transport parameter bytes. Call `packet_datagram` on an established
session. A positive length is a protected, unreliable packet. A successful
zero length means the capsule fallback queued the data on the CONNECT
stream. Both paths deliver `SessionDatagram` events. The receive queue
holds up to 64 datagrams and 256 KiB between driver polls. Excess
datagrams count toward the session's dropped total.

## Scheduled HTTP/3 in Vesper

Use `@vesper/prism-h3-endpoint::service` to drive the Vesper HTTP and
WebTransport APIs on a scheduled Warp connection. This path retains
the channel's recovery, key updates, connection IDs and path selection.
It needs no Rust transport adapter.

1. Call `scheduled_attach`, then pass the resulting endpoint to
   `service_new` with the same HTTP configuration as the client or server
   core. Keep both the service and core for the connection's lifetime.
2. Run `scheduled_receive_from`, `scheduled_send_to` and the usual
   deadline handling on `service.endpoint`. The Linux queue helpers
   accept this same endpoint.
3. After receiving packets or when the application has work, call
   `service_begin` with the current time. It returns false until handshake
   confirmation, on a nested call or after closure. While it is active,
   use `service.driver` for requests, WebTransport streams and Prism
   dispatch. Both sides share a single stream table. Wait until the
   application returns it before polling the transport again.
4. Finish this turn with `service_client_poll` or `service_server_poll`.
   The poll processes incoming streams and schedules outgoing frames
   up to the available packet budget. It restores stream ownership before
   returning. For a handler failure, `service_pause` restores ownership
   without polling. Read the events with `warp_events` and start another
   turn to answer a request. Run the scheduler until idle.
5. Between turns call `service_datagram` for a WebTransport message.
   A queued QUIC datagram makes a second offer return `NotReady`. Capsule
   delivery uses the CONNECT stream and the regular HTTP poll. On teardown
   call `endpoint_dispose` and release the channel and TLS state.

## Opt-in transport for existing applications

Enable the Cargo feature `vesper-endpoint` to use
`endpoint::ScheduledTransport` with the existing `ClientConnection`,
`ServerConnection` and `prism::serve` APIs. The default remains
`warp::WarpTransport`. The new adapter forwards the Rust trait calls to
`@vesper/prism-h3-endpoint`. Vesper owns the protected packet path,
stream storage, credit updates, loss recovery and QUIC DATAGRAM queue.
The Rust wrapper pairs the handshake and endpoint handles, converts
trait results and erases the keys on drop.

To build only the Vesper transport, set `default-features = false` and
`features = ["vesper-endpoint"]` on the Cargo dependency. This omits
the Rust Warp adapter and its TLS dependency. The host links the existing
`vesper-crypto-sys` boundary for Vesper's crypto imports. Use
`cargo tree -p vesper-prism-h3 --no-default-features --features vesper-endpoint -e normal,build`
to inspect the dependency graph. Keep the default `warp-compat` feature
enabled when comparing both adapters in one process.

Bazel applications can depend on `//crates/vesper-prism-h3:standalone_port`.
Its build script checks both generated bindings and links the Vesper HTTP/3
and Warp endpoint libraries. The `:endpoint_standalone` test uses the same
target without extra linker flags.

1. Use `endpoint::binding` to encode transport parameters. Start the
   client with `quic_tls_client_with_cipher` and the server with
   `channel_listen`. Use ALPN `h3`. For each peer, call `channel_new`
   with the chosen Initial destination ID and the local source ID.
   Before allocating server state, use `binding::admit_version` to answer
   unsupported versions. Send a nonempty response back to the source
   and skip the remaining steps for that datagram.
2. Exchange protected datagrams with `channel_send`, using `channel_receive`
   on the server. Create one `endpoint::ClientHandshake::default()` per
   connection and use its `receive` on the client to handle TLS
   HelloRetryRequest and QUIC Retry. Keep it through `VerifyServer` and
   drop it on cancellation. The client holds up to eight reordered
   Handshake packets until ServerHello makes their keys available.
   Service `channel_timeout` at `channel_deadline`. At `AcceptClient` call
   `channel_accept` with the certificate chain and signing key, or
   `channel_negotiate` to select the server's first supported cipher and
   ALPN from its preferences. A server requesting a new key share
   returns to `AcceptClient` when the second ClientHello arrives. Repeat
   the ticket lookup and negotiation then. At `VerifyServer` call
   `channel_verify` with a trusted root and Unix time in seconds. For
   multiple roots or revocation checks, use `channel_verify_with_store`
   with a store created by `binding::trust_store_new(require_crls)`.
   Load trusted DER via `trust_store_anchor` and `trust_store_crl`, checking
   each result. With revocation enabled every non-root certificate needs
   one current signed issuer CRL.
3. At `AttachApplication` on the client or `ChannelDone` on the server, call
   `ScheduledTransport::from_channel` with the TLS state, channel, exact
   local parameter bytes, `EndpointConfig` and monotonic time in nanoseconds.
   Supply each subsequent datagram to `receive`. The transport retains the
   loss timer for client Finished and buffers authenticated stream data
   until HANDSHAKE_DONE or an acknowledgment of a 1-RTT packet. Poll
   the application once `ready()` is true. A client sending the server-only
   HANDSHAKE_DONE or NEW_TOKEN frame triggers a transport protocol close.
4. Drain `send` into an MTU-sized buffer until it returns zero. Service
   `timeout` at `deadline()` and drain again. Keep draining after an
   application close to deliver CONNECTION_CLOSE.

After authenticating the server, clients can opt into 1-RTT writes
before handshake confirmation with `enable_unconfirmed_writes()`. This
permits opening, writing and finishing streams. Read and migration
operations still require confirmation. The scheduler appends a short
packet after Finished when the complete stream frame fits. A larger
frame remains queued for the next datagram. Closing at this point sends
a Handshake transport close and a 1-RTT close in one datagram so a peer
that has yet to receive Finished can still read the error.

On a failed handshake check `channel.as_ref().progress()` before cleanup.
For `Progress::ChannelFailed`, read `channel.as_ref().failure()` for the
transport code, offending frame type and closing or draining state. Drain
`channel_send` even when negotiation or verification returned an error.
Continue processing datagrams and call `channel_timeout` at
`channel_deadline` until the state is `ConnectionPhase::Terminated`.
Release the failed channel with `channel_dispose` and `quic_tls_close`.
A failed handshake cannot be attached.

The client helper only lends storage for a non-exportable P-256 or P-384
key between calls. Export ABI v4 permits a borrowed extern handle but
cannot export a struct that owns it. Vesper processes the retry, updates
the binder and transcript, and schedules the second ClientHello.
The Quinn test requests P-256, P-384 and X25519MLKEM768 in fresh and
resumed handshakes, dropping the first packet of the second ClientHello.
The reverse exchange checks the Vesper server's `channel_group` policy
against a Quinn client, dropping the first HelloRetryRequest.

For BBRv3 call `binding::channel_bbr` with the channel, maximum launch
lead and current time in nanoseconds before sending any handshake
packets. Use the same MTU in `EndpointConfig`. This choice survives
QUIC Retry. On confirmation the scheduler carries the delivery model
into the application packet space unless that space already tracks
0-RTT or unconfirmed stream writes with its own BBR state. The transport's `bbr` method reports
the window, flight, rate, RTT and next departure. After a zero-length
send, include `deadline` in the poll timeout to wake for queued traffic.
The default remains NewReno.

The endpoint starts a 1-RTT key update after 2²² packets under one
send key, once the handshake is confirmed and a packet under the current
key has been acknowledged. Use `set_key_update_interval` to change the
packet count. For an explicit update, check `key_update_permitted` and
call `initiate_key_update`. Both local and peer updates reset the count.
The endpoint reports `send_generation` and `recv_generation`. It accepts
reordered packets under the previous receive key for `retire_window_ns`
and includes key retirement in `deadline()`.

Each stream may stage up to one packet of application bytes. A blocked
write returns zero so the application can drain and retry. Priorities
apply to staged bytes, including changes made after writing. Within
one urgency level the sender drains non-incremental streams by ID and
round-robins incremental streams. The endpoint releases a stream slot
after the receive side has finished and its reliable data and FIN or
RESET_STREAM have been acknowledged. The differential test in
`tests/warp_prism.rs` compares scheduling against Warp's `StreamSet`
and checks retirement after a lost FIN.

For server address validation, call `binding::admit_initial` on the
first complete UDP datagram. Supply a dedicated 32-byte random key,
source IP octets, source port, monotonic time and the Retry and NEW_TOKEN
lifetimes in nanoseconds. If the address is unvalidated and you require
Retry, send `admit_retry` with a fresh source CID and wait for another
Initial. Otherwise call `channel_admitted` in place of `channel_new`
on the server. Derive the server parameter bytes from `admit_parameters`
using the same local source CID and your encoded server parameter template.
Pass that first datagram to `channel_receive` on the admitted address.

Once confirmed, the server can queue a reliable NEW_TOKEN with
`issue_token`. Cache the client's `take_token` result under its authenticated
server name and use `binding::channel_use_token` before the next client's
first send. An expired or mismatched NEW_TOKEN falls back to ordinary
address validation. An invalid Retry token fails admission.

For multi-address routing, allocate a `binding::listener_new` table with
the endpoint's local CID length. Reserve the local ID and original
destination with `listener_register`. Use `listener_dispatch` before
decrypting each packet. Check that the slot and epoch still match the
owner. After confirmation, call `sync_listener` to drop the original
destination alias. Call it again after `issue_id` before sending the
new ID and after receiving retirements. Release the slot when the
connection finishes draining.

To share a readiness loop, call `binding::listener_arm` with the
registered owner, `ScheduledTransport::deadline()` and whether the
connection can make progress immediately. Wait for I/O or
`listener_deadline`. Take a due turn with `listener_poll` at the current
monotonic time. Service a reported timeout before polling for sends.
Rearm after each bounded turn and when external input changes readiness.
Equal wake times preserve queue order. Releasing a slot cancels its timer.

Identify each local and remote address pair by a stable number, starting
at zero. Feed datagrams through `receive_from` with this number and indicate
whether only the port changed. Drain `send_to` using the returned path to
select the socket and destination. Once the peer has supplied a spare
ID, a client may call `migrate`. Keep both paths available during
validation. Warp retransmits lost challenges and updates `current_path`
and `destination_sequence` after a matching response. Only after packet
authentication fails, pass the original wire bytes to `accept_reset`.
A matching peer token immediately terminates the connection in silence.
`matches_reset` checks the token without changing the connection.

To offer a preferred server socket, call `binding::params_with_preferred`
before accepting the handshake. Use empty octets and port zero for an
absent family. After confirmation, reserve the additional listener alias
with `sync_listener` and associate the advertised socket with its path
using `bind_preferred_path`. Clients can look up `preferred_address` and
call `bind_preferred_path` to probe it or ignore the offer. Continue using
both sockets for `send_to` and `receive_from` until validation completes.
If probing times out the original path stays active. After a move, a
client continues to accept replies from the server's original address.

Use `binding::channel_event` before attaching to observe acceptance,
Retry and handshake progress. Attachment moves unread notifications to
the endpoint. Drain `poll_connection_event()` after each receive, timeout
and send. The stream of events includes the early-data decision, TLS
completion, handshake confirmation, token storage, migration and path
validation. The endpoint retains 32 unread events. Additional events
increment `dropped_connection_events()`. After draining, a terminated
connection reports `ConnectionClosed` exactly once even if the queue
filled.

Drain `poll_stream_event()` separately. It reports implicitly opened
streams, readable bytes or FIN, renewed write credit after short writes,
peer resets, requests to stop sending and delivery of all bytes and FIN.
A read rearms the readable notification. Accepting or reading a stream
does not consume earlier events. The endpoint preserves its oldest 64
unread stream notifications and counts overflow in `dropped_stream_events()`.

Use `connection_phase` and `close_reason` after receive and timeout
events. The reason distinguishes idle expiry, reset, application codes
and transport errors, including the offending frame type. A malformed
authenticated frame or stream limit violation starts transport closing
automatically. The receive call still returns its typed error. For a
failure detected by the caller, use `transport_close` with the code and
frame type.
For an HTTP/3 failure use the transport trait's `close`. Keep processing
packets and timeouts through closing and draining. The original reason
remains available after termination. The differential suite compares
stream events and six concurrent HTTP echoes under 5% packet loss with
Warp, then checks the HTTP/3 close code for a duplicate control stream.

### Protected stream timing

The [transport comparison inventory](../vesper-warp-tls/vesper/TRANSPORT_TESTS.md)
maps the original suites to their Vesper coverage and lists open cases.
To compare application round trips, set `VESPER_PORT_COMPILER` to the
native Stage 2 compiler and run this command on an available Linux CPU.

```text
taskset -c 6 cargo +1.100.0 test --release --locked --jobs 1 -p vesper-prism-h3 --features vesper-endpoint --test warp_prism -- --ignored --exact protected_stream_round_trip_abba --nocapture
```

Each leg verifies 512 round trips of 512 bytes per direction on a
single established bidirectional stream. Both arms use a 1 KiB stream
window and 16 KiB connection window. The installed Warp endpoint
transfers protected packets through SoftNic. The Vesper endpoint passes
protected datagrams directly between the two schedulers. The timings
include packet I/O in memory, protection, recovery, credit and stream
events. They exclude handshake setup and kernel network I/O.

Two nine-epoch ABBA runs on CPU 6 produced paired median Vesper/Rust
ratios of 1.399× and 1.411×. The second run measured median round trips
of 41,882 ns for installed Warp and 60,232 ns for Vesper. The paired
median divides the two arms' totals within each epoch before taking
the median.

### Linux packet I/O

`@vesper/prism-h3-linux` connects the scheduler to either a nonblocking
`@vesper/warp-udp` socket or `@vesper/warp-xdp` queues. The caller owns
the readiness loop, clock and mapping from path IDs to addresses.

For a dedicated socket or queue, use `@vesper/prism-h3-linux::turn`
between application turns after `scheduled_attach`. Pass the service's
endpoint, channel and TLS state. Keep one `pending_new(mtu)` per connection.

- For UDP, put the current path ID and its `UdpPeer` in `Targets.first`.
  An optional second binding supports migration and NAT rebinding. Keep
  the old binding while validating a new address or retrying a blocked
  send. Path IDs must be unique and stay bound to their peer. Only
  protected short headers can arrive on the alternate path.
- On read readiness call `receive_udp` or `receive_xdp`. The latter
  checks the complete remote MAC, port and IP address against the
  queue's configured peer using caller-supplied scratch space. Continue
  on `Rx::Read` or `Rx::Ignored`. A result of `Rx::Idle` ends the current poll.
- Call `send_udp` or `send_xdp` after application or receive work,
  on write readiness and when `scheduled_deadline` is due. Each call
  services up to one timer. Continue on `Tx::Sent`. For `Tx::Blocked`
  retry after write readiness or a completion, still servicing deadlines.
  `Tx::Idle` means there is no packet ready. Call `xdp_wake` once after
  each published batch. A failed wake leaves published frames in the queue.

For shared sockets use `@vesper/prism-h3-linux::shared` with Warp's
`Listener`. Allocate one `inbox_new(mtu, link_bytes)` per queue. Use
zero link bytes for UDP and the encoded peer address size for AF_XDP.
`read_udp` and `read_xdp` store the entire datagram and return a CID
dispatch. Handle new Initials and reset candidates before the next read
replaces the inbox. On `DeliverPacket`, select the registered connection
and call `deliver_udp` or `deliver_xdp` with its slot. Delivery consumes
the dispatch once and checks the slot's epoch before touching the keys.

Keep a `sender_new(listener, owner, mtu)` for each registered connection.
Use `rearm` to signal application writes or renewed socket readiness.
Take one slot at a time from `listener_poll` and call `write_udp` or
`write_xdp`. A successful write gives the next ready slot a turn.
A blocked writer retains its datagram and stays armed for deadlines.
After a protocol error, rearm the affected slot for any pending close.
Publish local CID changes with `endpoint_sync` after confirmation.
Release the slot before disposing its sender and connection.

For the handshake before attachment, use the individual packet operations.

1. Allocate one `pending_new(mtu)` per connection. Call `prepare_handshake`
   before attaching the endpoint and `prepare_packet` afterwards. A zero
   length means no work. For a packet, select the returned path and call
   `flush_udp` or `flush_xdp` with the corresponding address pair.
2. A false result retains the sealed packet. Retry after write readiness
   or a TX completion. The recovery timer starts at sealing. After a
   receive, a timer or a local close, call the appropriate prepare
   function again before flushing. It suppresses application packets
   on closure, keeps a blocked CONNECTION_CLOSE through retries and
   suppresses all sends while draining. `pending.suppressed` counts
   these cancellations. Use `discard` to abandon a packet explicitly.
   For AF_XDP reserve RX buffers with `xdp_fill` and leave space
   for TX. After a batch call `xdp_wake`. Retry a failed wake without
   resubmitting the packet. `flush_xdp` recycles completed frames.
3. Drain reads with `poll_udp` (none means would block) or `poll_xdp`
   (zero indicates empty or discarded). Check the source address and
   dispatch by CID before passing a complete, nonempty datagram to
   `channel_receive`, `channel_receive_client` or `scheduled_receive_from`.
   Continue driving scheduler deadlines while waiting for I/O.

To keep a scheduled endpoint's XDP frames through recovery, assign a
unique owner per connection on the socket. Use `turn::send_xdp_leased`
or `prepare_packet_leased` and `flush_xdp`. Call `retire_packet` with
the same pending buffer, channel, endpoint, socket and owner after each
receive, explicit timeout or close, before the next recovery event batch.
The leased send turn handles its own timers. Blocked retries reuse the
sealed packet number. A retransmission receives a fresh packet number
and lease. Only in-flight application packets need leases. Acknowledgments
and loss retire them, and closing retires all remaining leases for that
owner. Frame reuse also requires TX completion. Leave capacity for probes
even when all outstanding packets are lost, or send probes from a
separate buffer. When abandoning a connection, discard pending output
and call `xdp_retire_owner` before disposing the endpoint.

For the direct HTTP/3 driver, use `prepare_h3_client` or `prepare_h3_server`
with the connection's `PacketIo`, keys, driver and HTTP core. These helpers
return the outstanding packet until it is flushed or discarded. Use
`prepare_h3_datagram` to offer a new WebTransport message. It returns
`NotReady` if a previous packet awaits transmission. A successful zero
length means the capsule was queued on CONNECT. Resume polling the HTTP
core to send that stream. Pass checked inbound packets to `packet_receive`.

For Warp's separate raw STREAM mode use `prepare_raw` with a `RawPath`,
its 1-RTT keys, destination CID and path ID. Flush and retry the pending
packet as above. The application owns its raw frame dispatch and calls
`raw_open` on the authenticated connection's incoming datagrams.

To share a launch budget across raw paths use Warp TLS's `launch_new`,
`launch_register` and `launch_offer`. Dispatch receives with
`launch_dispatch` and `launch_open`. For each `launch_poll` turn, process
due timeouts and call `prepare_launch` on the returned slot. Supply a
unique lease owner for XDP or `None` for UDP. Keep one pending buffer per
connection. A repeated call for the same slot and path returns the same
sealed bytes. Flush or discard pending data before releasing the slot.

To keep the raw packet keys expanded, create one
`@vesper/warp-tls::update::Prepared` per connection with `prepare`.
Use `prepare_raw_cached` for an individual path or `prepare_launch_cached`
for the shared queue. Both take a lease owner for XDP or `None` for UDP.
Receive with `raw::raw_open_prepared` or `launch::launch_open_prepared`
respectively. Finish recovery and release the slot before calling
`close_prepared`. The loopback and mapped tests switch from ordinary
to prepared keys on the same connection and retry a staged departure
without consuming another packet number.

To retain XDP frames through loss recovery, use `prepare_raw_leased`
with a unique connection owner and submit with `flush_xdp`. Call
`retire_raw` after each successful `raw_open`, `launch_open` and `raw_timeout` before
the next operation replaces the event batch. This releases leases on
ACK and loss and discards a blocked packet if it expired before submit.
ACK-only packets use ordinary TX completion. At teardown discard any
pending packet and call `xdp_retire_owner` on the socket. Never reuse
the owner ID on that socket.

The Linux `:live_differential` test runs both IP families over loopback
UDP and separately over mapped AF_XDP replay sockets. Both paths carry
a certificate-verified handshake and 64 protected datagram echoes. The
mapped case starts with TX blocked and wraps the ring indices. It uses
anonymous mappings and emulates the NIC side of the four queues.
The HTTP/3 test uses UDP for its handshake and ticket exchanges, then
tests HTTP and WebTransport application packets over each transport.
For each mapped packet the test occupies the only free TX slot, checks
that the stalled packet stays pending and delivers it after completion.
The scheduled test continues on the connection used for the 64 echoes.
It runs the dedicated transport turns, checks that foreign UDP and
mapped sources are ignored and retries a blocked send on the same packet
number. Mapped replay verifies both lease retirement orders and drops a
request packet. The original frame stays held until the peer acknowledges
the retransmission. The shared listener test duplicates an encrypted datagram, then
reuses its destination CID and slot before dispatching the second copy.
The stale copy cannot wake the new owner.
It rotates the traffic keys, routes a POST larger than the initial
stream window through Prism and opens a WebTransport session. A truncated
quarter stream ID checks that the HTTP/3 error reaches the peer. Each
peer has one ready STREAM packet when it closes. The test checks that
neither leaves the queue and the close retry preserves its packet number.
A separate pair of raw connections shares one launch reservation and
uses fresh test keys for 65 STREAM echoes through the same socket path.
Each direction reserves one queued STREAM per round. The test checks
that all 130 reservations return and the listener has no remaining wake
after slot release. On mapped queues each send starts
with the TX slot occupied. The test checks that retry preserves the
packet number and the frame remains unavailable until both completion
and ACK. It exercises each release order, fills all 64 frames across
two owners, checks stale and duplicate releases and closes a socket
with work outstanding. Dropping a protected STREAM packet leaves its
completed frame parked through a probe timeout. An ACK of the probe
triggers loss detection and releases that frame. The final BBR samples
must agree with the loss report and show zero bytes in flight on both
paths. The test checks the generated object's live allocation count
before and after each address family and transport combination. Only
this test takes exclusive access to that process-wide counter.

A separate deterministic Vesper harness in this target runs the packet
loss cases from Warp's `handshake_endpoint` suite. It drops each of the
first six datagrams in turn and exercises 40 seeds at 40% loss with 20%
reordering. Four more seeds transfer 60,000 bytes each way under 10–30%
loss. Each case authenticates the server, confirms the handshake, then
checks every byte and FIN on a bidirectional stream. The 256-byte stream
window forces credit updates. Seed 130 exercises a lost credit grant when
an earlier grant is still unacknowledged.

The same harness drives Warp's 12 lifecycle seeds with 5–25% loss and
5–20% reordering. Each seed establishes a connection, obtains a ticket,
then resumes and sends the first stream frame with 0-RTT. Even seeds
require Retry on both handshakes. Each connection transfers 8,000 bytes
in each direction, with matching bytes and FIN required within 3,000
turns per phase. Adjacent long-header packets share a datagram when
both fit the MTU.

### Resumption

For resumption, keep the server's `issue_ticket` result in a cache keyed
by `SessionTicket::identity`. On the client, call `take_ticket` when
`ticket_ready()` is true. Use `resume_client` for the next connection
and ask the server cache for `binding::channel_identity`. Pass the matching
ticket to `resume_server`. On a cache miss or a false return, use normal
certificate negotiation. Treat an error as terminal. Each successful
resume consumes the stored ticket.
Resumed sessions use the original authentication, so discard cached
tickets on changes to roots, CRLs or server verification policy. Use
`peer_certificate_count()` and `peer_certificate(index)` to inspect the
authenticated peer DER chain on either a full or a resumed client connection.
The leaf is entry zero. Missing entries return an empty vector.

### Replay-safe 0-RTT streams

The default ticket and resume APIs disable early data. Enable it only
for operations the application can safely replay.

1. Issue a ticket with `issue_early_ticket`. Keep it under exclusive
   ownership across server workers. On the next connection use
   `resume_early_client` and call `binding::early_start` with the same
   channel, local parameters and slot budget used for the handshake.
2. Open streams with `early_open`, stage bytes with `early_write` and
   request FIN with `early_finish`. Drain `early_send` after sending
   Initial. Each stream can stage one frame at a time. The scheduler
   checks remembered flow limits and caps datagrams at 1,200 bytes.
3. At the server's first `AcceptClient`, take the matching ticket and
   call `channel_allow_early` before `resume_server`. If
   `tls.as_ref().session().accepted()` is true, call `early_start` and
   pass any unconsumed 0-RTT suffix from `channel_receive` to
   `early_receive`. Otherwise pass the suffix through `channel_receive`
   after making the ticket decision.
4. Each side that called `early_start` uses `ScheduledTransport::from_early`
   in place of `from_channel`. On acceptance the server receives the
   streams after Finished and the sender retransmits lost data under
   application keys. On rejection `early_accepted()` is false and the
   client can open streams afresh, starting at ID zero for bidirectional
   requests. The application decides what to resend. Both outcomes
   preserve packet number continuity.

Applications already managing the handshake packet transport can use
`VesperTransport::attach` directly. The tests in `tests/support/endpoint.rs`
use loopback UDP and lose the first Initial, client Finished and
HANDSHAKE_DONE flights. They recover using the Vesper timers and retain
the packet state through subsequent 1-RTT traffic. Run `cargo test -p vesper-prism-h3 --features vesper-endpoint`
or select `:endpoint_warp_prism`, `:endpoint_warp_webtransport` and
`:endpoint_quinn_datagrams` under Bazel. The last target connects both
Vesper roles to a Quinn peer over UDP and checks an 8192-byte request
and 50,000-byte response despite handshake and application packet loss. These cases cover Prism routing, QPACK, WebTransport streams,
session close, unreliable datagrams, STOP_SENDING and repeated reuse of
bounded stream slots. Resumed sessions also change loopback ports and rotate
both connection IDs despite losing their first validation probe.

## Builds

- `cargo test -p vesper-prism-h3`. QPACK (Huffman code, prefixed integers, static and dynamic tables, encoder, decoder), frames, priorities, capsules, the message rules and the connection, client and session state machines run in Vesper through `port/binding.rs`.
- `cargo test -p vesper-prism-h3 --no-default-features --features vesper-endpoint --test endpoint_standalone` or `bazel test //crates/vesper-prism-h3:endpoint_standalone` sends an 8 KiB HTTP/3 echo over a fresh loopback connection and then a resumed connection after path validation. The three suites that import the Rust Warp oracle (`quinn_datagrams`, `warp_prism` and `warp_webtransport`) run with `cargo test -p vesper-prism-h3 --features vesper-endpoint`.
- Port checks, the tests and one divergence check per ported module: `aspect crate prism-h3 check`.
- `bazel test //crates/vesper-prism-h3:h3_peer_differential` checks fragmented CONNECT requests, negotiated settings, accepted responses and truncated inputs against `wtransport-proto`. The test supplies fixed post-handshake secrets and sends every fragment through authenticated Vesper 1-RTT packets with independent packet number spaces.
- On Linux, `bazel test //crates/vesper-prism-h3:live_differential` runs both Vesper peers over IPv4 and IPv6 loopback. Vesper binds nonblocking UDP sockets, checks source addresses and dispatches packets by destination connection ID. It exchanges protected CRYPTO flights, verifies the server certificate, drops HANDSHAKE_DONE once, echoes HTTP bodies larger than the initial flow-control window, and sends WebTransport datagrams on a second request stream. The Rust test supplies fixture bytes and assertions and calls the Vesper bind and close routines.
- ABBA benchmark against the last Rust builds: `aspect crate prism-h3 bench` (`CALLGRIND=1` adds instruction counts).
