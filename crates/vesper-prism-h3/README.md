# vesper-prism-h3

QPACK (RFC 9204) and HTTP/3 (RFC 9114) for Vesper Prism over Vesper Warp.

> **Vesper port** (port wave P3b lane 5, [#1067](https://github.com/robot-head/vesper/issues/1067); the only build since SH6 lane 5, [#1400](https://github.com/robot-head/vesper/issues/1400)): the protocol core and the connection, client and session state machines are the Vesper library in `vesper/`. The Rust left is the boundary to the crate's Rust users: the `Transport` trait and the loop that carries Vesper's commands out against it, the Warp adapter (`warp.rs`), the Prism bridge (`prism.rs`) and the public types. See `docs/parallel-results/port-p3b-prism-h3.md` and `docs/parallel-results/rust-exit-prism.md`.

## Vesper Warp adapter

`vesper/warp` connects the Vesper role cores directly to Warp. Use
`driver_attach` after the QUIC TLS handshake confirms ALPN `h3`, before
opening any application streams. Supply the local transport parameters,
a bounded stream slot count and the same H3 configuration as the role core.
The adapter reads the peer's negotiated transport parameters.

Feed authenticated 1-RTT payloads to `warp_receive`, then call
`warp_server_poll` or `warp_client_poll` with a packet payload buffer.
The returned byte count covers the frames to send. The caller owns packet
protection, ACK processing, retransmission and socket I/O. Poll again
while the core produces frames. Receive windows stay fixed at the advertised
offsets. Peer credit updates can unblock writes. Both local and peer streams
consume slots, including implicitly opened streams.

WebTransport uses the HTTP scheduler for stream headers. Drain them before
writing opaque bytes with `warp_wt_write`. HTTP datagrams use capsules on
the CONNECT stream. The Rust-facing `Transport` adapter remains in use.

## Builds

- `cargo test -p vesper-prism-h3`. QPACK (Huffman code, prefixed integers, static and dynamic tables, encoder, decoder), frames, priorities, capsules, the message rules and the connection, client and session state machines run in Vesper through `port/binding.rs`.
- Port checks, the tests and one divergence check per ported module: `aspect crate prism-h3 check`.
- `bazel test //crates/vesper-prism-h3:h3_peer_differential` checks fragmented CONNECT requests, negotiated settings, accepted responses and truncated inputs against `wtransport-proto`. The test supplies fixed post-handshake secrets and sends every fragment through authenticated Vesper 1-RTT packets with independent packet number spaces.
- ABBA benchmark against the last Rust builds: `aspect crate prism-h3 bench` (`CALLGRIND=1` adds instruction counts).
