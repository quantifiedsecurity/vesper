# Chorus session streams on Warp

`@vesper/chorus-warp` carries VCS1 on reliable unidirectional QUIC streams.
The application owns the mapping from authenticated hosts to session roles,
one monitor per local role and the bodies held for out-of-order delivery.
It is an opt-in transport for Chorus simulations; the crate's default
transport is the Rust `warpnet::WarpNet`.

## Connect

Negotiate `ALPN` (`vesper-chorus/1`) on scheduled Warp channels. Use
`channel_accept_mutual` with the server identity, `channel_verify_mutual`
with the client identity and `channel_verify_client` with the expected
client name. Both peers need a trust store and the verification time.
Call `attach` with the same encoded local parameters and the stream and
packet budgets. Reserve enough stream slots for both the advertised
incoming limits and the local writers. The adapter requires a verified
peer certificate and a client proof. It rejects resumed connections.
The HTTP/3 entry point requires `h3`.

Drive `scheduled_send`, `scheduled_receive` and `scheduled_timeout` on the
returned endpoint and its channel until `endpoint_ready`. Keep driving
them between application turns. On shutdown call `endpoint_dispose`,
`channel_dispose` and `quic_tls_close` for each connection.

## Send and receive

- Call `wire::open` once per direction. `wire::send` admits one frame,
  checks the destination role, names and body limit, and advances the
  session monitor once. When it returns `Busy`, retry after `wire::flush`
  succeeds. A short write leaves the unsent suffix staged.
- Call `wire::finish` and keep flushing through FIN. Set its abandon
  argument to queue a single abandon marker after any pending frame.
- Give each accepted unidirectional stream its own `reader::reader`.
  Pass a nonempty scratch slice to `reader::poll`. Use the direction in
  the header to look up a session already assigned to this authenticated
  host. Only a matching placement may access the session monitor.
- On `ReceivedFrame`, call `reader::deliver` with the **expected** direction
  and a free reorder slot. The frame fields remain valid until the next
  poll. Keep the body at that slot for `EpFrameStatus::Buffered`, then
  take it when `mon_ep_pre_recv` returns a hit. Discard duplicates.
  `PeerGone` follows preceding frames on an abandoned direction.
- A malformed record terminates the reader and requests STOP_SENDING
  with `ERR_MALFORMED`. The configured body limit is checked before
  accumulating body bytes. Both names are limited to 64 UTF-8 bytes.

## Role placement and mailboxes

Use `mail::configured` to check the network limits and start its virtual
clock. Call `mail::placement` with the local node and one host per role in
choreography order. Bind one `mail::inbox` per incoming direction. The
mailbox caps both record count and queued body bytes.

- On each reader result call `mail::route` with the host index of the
  authenticated connection. Keep this index independent of the VCS1
  header. An unrelated host or direction returns `OtherRoute` without
  changing the session. On `InboxFull` retry the current reader result
  after draining a message. The fields change at the next stream poll.
- For roles on the same host, call `send_local` on their shared mailbox.
  It checks for queue capacity before advancing the sender's monitor.
  Use `abandon` for a departed sender and `disconnected` for a failed
  connection. Queued messages remain readable before the terminal status.
- Use `try_receive` for a nonblocking read. For a bounded wait, capture
  `net.steps` once. Call `receive_until` with that start value each
  step and drive the network between `NoMail` results. Timeout preserves
  later arrivals. On success, pass the owned message, receiver monitor,
  expected direction and reorder slot to `mail::deliver`.

## Software network

For deterministic runs create one `link::Link` at each end of each host
pair with `new_link`.
Pass the MAC address, UDP port and IPv4 or IPv6 address concatenated in
network byte order. Frame size is 2048 or 4096 bytes and ring depth is
a power of two up to `MAX_LINK_DEPTH`. The link allocates that many
receive frames and the same number of transmit frames. Limit protected
datagrams to the smaller endpoint's `capacity`.

Pass each nonempty channel or scheduled output to `link::transfer`.
The peers must use the same address family. On success the returned
length identifies the protected payload in the receive buffer and
`peer` holds its source address. Pass exactly those bytes to the peer's
receive call. With `drop_packet` set, the software NIC consumes the
transmit descriptor, releases the lease and returns zero. Drive the
sender's normal timeout for recovery. The transport retains its own
retransmission data independently of the frame lease.

Invalid input leaves the devices untouched. After `LinkCorrupt`, discard
the affected pair. `link::audit` checks the simulated device and driver ownership
counts and verifies that every frame has returned to its idle location.

### Simulating mutual TLS

Build two `transport::Peer` values with initialized Warp channels. The
client uses `ALPN` and the expected server name, and the server starts
with `channel_listen`. Supply both certificate chains and their signing
algorithms as `handshake::Identity` values. Use `authenticate` with the
trust store, expected client name, borrowed signing keys, encoded server
parameters, certificate verification time and a turn budget.

Each turn drives both handshake timers and the same network impairment
model as the application. A false result indicates an exhausted budget.
The caller can continue with the same identities or dispose of both
channels. Only after success should the caller use `attach` on both sides
and drive the pair until both endpoints report ready.

### Checking credentials across a mesh

Build one `enrollment::Enrollment` with `enrollment(config, hosts, now_secs)`.
Use the number of available host credentials for `hosts`. Pass each DER
trust anchor to `anchor`. Aegis parses each root before channel creation.
The report distinguishes missing host credentials, missing roots and a
malformed root. A rejected root invalidates the setup.

For each client/server pair, call `prepare_pair` in ascending host order
with their expected names. Start the client with the same server name.
Call `confirm` with both peers, certificate chains, borrowed signing keys
and server parameters. Only `Authenticated` permits endpoint attachment.
A rejected handshake returns the Warp TLS error in `Outcome.failure`.
`HandshakeTimeout` means the configured step budget expired. The report
records both host IDs and elapsed steps. On failure discard both peers and
shut down earlier links. On success continue driving the endpoints through
QUIC confirmation as above.

### Driving an attached pair

Place each side's Warp channel, TLS state, link, outgoing lane and packet
buffer in a `transport::Peer`. Initialize `orders` with `ChunkSeq::new[u64]()`.
The first reliable send sizes the table to the endpoint's retransmit queue.
Size the buffer for the link's full receive
capacity and keep the transport MTU within both link capacities. The
endpoint returned by `attach` stays available to stream writers and readers.

Call `transport::drive` with the shared network and both peer/endpoint
pairs, lower host first. It handles due timers, sends bounded batches and
delivers both receive queues. The two return values count the datagrams
submitted in each direction. A zero count still allows deferred packets
to arrive. Call `network::tick` once after driving every pair for the step.
Use `transport::dispose` on both sides when done.
If the handshake fails before attachment, call `transport::discard` on
both peers to release the channel and TLS state.

### Driving a mesh

For two to sixteen hosts, start with `mail::configured` and authenticate
host 0 with host 1. Pass that pair and the updated network clock to
`mesh::new_mesh`. Use `mesh.net` for subsequent handshakes and pass the
confirmed pairs to `mesh::install` in ascending order of client and server
host numbers. The lower host is the client. Installation consumes the pair
and disposes it if rejected.

Use `select_pair` to make a particular link available in `mesh.current`.
The client endpoint is `left` and the server endpoint is `right`, even
when selecting by the reverse direction. `block` affects only the named
sender. `turn` visits every installed pair in host order, advances the
network clock once, and restores the selected pair. `settle` runs at most
the requested number of turns while waiting for held datagrams and stream
retirement. Call `shutdown` after use, including after an I/O failure.

### Session and connection controls

`control::link_info` selects a pair by either host order. It returns
the client and server IDs, handshake duration in steps and a snapshot
of each endpoint. This includes the peer leaf certificate, negotiated
protocol and cipher, TLS phase, key generations, close reason and event
drop counts. `key_update` and `close_link` act on the first host's side.
A key update attempted before acknowledgement returns the Warp error.

Use `open_remote` to keep the two host IDs with a unidirectional writer.
`send_remote` checks the connection before advancing the session monitor.
Call `finish_remote` when done and retry `flush_remote` on each turn
until it returns true. Route complete records into their inbox with
`mail::route`. Both `poll_mail` and `poll_until` check the receiver's
connection each time. Within the receive deadline they deliver queued
records before reporting a terminal error. A new inbox on a closed link
also sees the failure.

On receive, `incoming::accept_remote` records the local and remote
hosts together with the incoming stream ID. Call `route_next` with
the intended inbox and a scratch buffer. A full inbox or a different
route leaves the decoded record available. Retry with the right inbox
or call `discard_record` to advance past it. The peer host comes from
the authenticated pair, independently of the roles in the stream header.

For automatic dispatch, keep one `receiver::Receiver` per directed
host pair and share it across that pair's inboxes. Create it with
`receiver` using the first inbox. Each `try_recv` checks already queued
records before accepting streams and polling each active reader once.
The endpoint's stream slot count bounds the reader table. A record for
another channel remains with its reader while the requested inbox waits.
`recv` also advances the whole mesh between polls. It includes the last
poll at the configured step limit, then returns `ReceiveTimeout`.

### Monitored sessions

Use `monitored::bind` with a projected or type-checked Chorus monitor
and a shared auditor. To compare a local type with a parsed role, construct
the expected local node in the same Chorus arena and call
`monitored::bind_local`. A mismatched shape returns
`MailError::TypestateMismatch` before the auditor opens a session.
Each session has one channel. It can use different
writers and inboxes for its peers. `send` checks the channel and advances
the monitor when it stages a record. Flush the writer before sending
another record. `poll` and `receive` also check role IDs, retain records
that arrive out of sequence, and count duplicate records. `action`
handles a local action in the projected protocol.

Call `close` at the protocol end. Use `fault` when aborting after a
transport error and `abandoned` to report a dropped session. Terminal
states count once. Stream FIN and mesh shutdown remain explicit.

After a successful receive, decode the selected message with
`payload::decode_unit`, `payload::decode_u64` or `payload::decode_string`.
These mirror the three standard Chorus message encodings. Invalid bytes
return `MailStatus::DecodeFailed` and fault the session once. A VCS1
record with invalid framing returns `BadRecord` for its direction.
If the header itself cannot be decoded, the reader stops that stream
without failing any session. `Mesh.malformed_streams` counts both kinds
of framing error.

### Replicated log

Give `replica::replicate` an authenticated mesh and `replica::defaults`
with the same network configuration. Reserve the mesh for the duration
of the run. The driver serializes RPCs, consumes readiness events and
discards unfinished streams on timeout. Allow at least 44 bytes plus 16
bytes per entry in `Config.max_body` for an Append batch. The default of
32 entries needs 556 bytes.

Each vote and append uses projected Chorus roles and distinct request
and reply streams. The follower performs its persist action before
responding. After the partitioned terms, the driver heals the mesh,
checks convergence and drains remaining streams within a step budget.
Inspect `LogRun.core` for the replicated logs and invariant checks,
`audit` for the session outcomes and `settled` for network cleanup.
Use `mesh::activity` to inspect stream counts and dropped events across
all links. The network's `stream_bytes_retransmitted` counts STREAM
payload bytes sent again after loss or a probe, excluding control frames,
ACKs and padding. Shut down the mesh after success or failure.

### Reproducible network steps

For direct access to the network model, use one `network::Network`
per simulation and one `link::Lane` per
direction. Rates are probabilities per million. For compatibility with
WarpNet, call `simulated_cid` once before each simulated handshake. Keep
the seeded generator separate from live connection IDs and key material.

1. Visit host pairs in order, starting with the lower-numbered sender.
   Set `blocked` on each lane to simulate directed partitions. For each
   protected datagram call `link::submit`. A batch holds up to the sender's
   ring depth. On `LinkBatchFull`, retain the packet for the next step.
2. Call `link::advance` once per direction, including idle steps. The
   previous step's held packets follow fresh packets in submission order.
   Blocking a lane affects only newly submitted traffic.
3. Drain each `link::receive` into a buffer at least as large as the local
   link's capacity until it returns zero. Pass each nonempty datagram to
   Warp and drive timers at `now_ns`. Call `network::tick` once after
   visiting all pairs.

The network tracks random loss, partition loss, reordering, duplication
and receive-ring pressure separately. A duplicate uses a second RX
descriptor. A held frame lives in the lane's bounded storage so the sender
can reclaim its transmit lease immediately.

## Verification

[Coverage by reference test](TRANSPORT_TESTS.md) maps the Rust WarpNet and
replicated-log tests to their Vesper counterparts.

`//crates/vesper-chorus:warp_differential` passes public test certificates
and independent wire examples to two Vesper peers. The test drops the
first Initial and a protected stream packet. A 4 KiB body crosses a
256-byte credit window in both the transport and the session monitor.
It also checks exact wire bytes, duplicate suppression, truncation,
invalid UTF-8 and delivery of STOP_SENDING for invalid open streams.
Each protected datagram crosses two Vesper software NICs via the same
Ethernet, IP and UDP codec as the mapped XDP transport. The test checks
both completion orders and audits ownership after each transfer. It also
checks IPv6 at the receiver's exact capacity, a short buffer, mismatched
address families and an oversized packet. The seeded decision trace
covers 32 packets, with independent checks for a full RX ring, a full send
batch and traffic delayed across a partition. No physical NIC is required.
