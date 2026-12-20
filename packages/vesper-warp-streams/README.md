# @vesper/warp-streams

One QUIC connection's stream layer, without I/O (RFC 9000 sections 2 to 4 and 13.3). It holds the
stream table, the send and receive rings, RFC 9218 priority scheduling, the three crypto streams, the
control-frame queues (NEW_CONNECTION_ID, RETIRE_CONNECTION_ID, NEW_TOKEN, HANDSHAKE_DONE), the frame
records of sent packets and the event queue. The byte rings, bitmaps, state machines and checks are
`@vesper/warp`'s.

| Function | Role |
| --- | --- |
| `set_new` | Builds the layer from a `SetConfig` and the peer's transport parameters; a refused configuration raises `CfgErr`. |
| `set_open`, `set_write`, `set_finish`, `set_reset`, `set_stop_sending`, `set_read` | The application side of a stream. |
| `set_on_frame`, `set_on_crypto_frame` | One validated frame from the peer; a violation raises a `TransportError` with its RFC code. |
| `set_fill` | Fills a packet payload with pending control, crypto and stream frames and records them against the packet number. |
| `set_commit`, `set_requeue` | Records or returns the frames of a packet that was built elsewhere. |
| `set_on_packet_acked`, `set_on_packet_lost`, `set_on_all_packets_lost` | Loss recovery's verdict on a packet. |
| `set_poll_event` | Pops one `StreamEvent`. |

A full frame table treats the oldest packet's frames as lost, so a connection that never hears about its
packets keeps sending.

## Tests

`tests/goldens/warp-streams` replays the calls and answers recorded from the Rust `StreamSet` of
`vesper-warp` (`tools/warp-oracles/warp-streams` records them). `aspect acceptance test-goldens` runs it
and the mutants in its `mutants.json`.
