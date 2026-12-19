# Linux AF_XDP transport

`transport` provides the Vesper package `@vesper/warp-xdp`. Call
`xdp_open` with an interface name and queue number. A successful
linear `Socket` owns the fd, UMEM and four mappings. The driver attempts
zero-copy first and records the selected mode in `zero_copy`. It uses
64 aligned 4096-byte frames by default. The caller supplies an XDP
redirect program and registers the fd in its socket map.

For a different geometry, pass a `UmemConfig` to
`xdp_open_configured(in interface, queue, config)` or
`xdp_replay_configured(config)`. Start with `xdp_defaults()` and check
`xdp_valid(config)` before opening. The shared UMEM validator bounds
each ring to a power of two and requires the fill ring to cover every
frame. The frame count itself can be any value from 1 through 1,048,576.
The mapped transport supports 2048- and 4096-byte aligned chunks.
TX starts at the configured headroom. RX replay reserves another 256
bytes for Linux XDP headroom. Live registration and binding remain
subject to kernel resource limits and the device's capabilities.

The socket builds a free stack and a state table at setup. Reserving
and recycling a frame take constant time. Counting frames, looking up a
lease and retiring an owner scan the table.

After a live bind, `socket.binding` holds the interface index, queue ID
and the zero-copy refusal errno when copy mode was needed. Replay
sockets have no binding. If both attempts fail, `OpenError::BindFailed`
retains the two errors and the driver releases all mappings and the fd.

- Reserve receive frames with `xdp_fill`. Leave some free for transmission.
  Call `xdp_wake_rx` after posting. It reads the fill ring flag with acquire
  ordering and issues a zero-length nonblocking receive only on request.
- Pass a local address to `xdp_read`. It fills the peer address and datagram
  buffers and recycles the frame. Zero bytes indicate an empty ring or a
  discarded frame.
- Call `xdp_send` with the local address, destination and QUIC packet.
  A true result publishes the descriptor. Use `xdp_wake` to notify the
  driver and drain `xdp_complete` to release transmitted frames.
  `xdp_wake_tx` exposes the detailed result. EAGAIN, EBUSY, ENETDOWN and ENOBUFS return `Wake::Deferred(errno)`
  and count as success for `xdp_wake`. A descriptor is already published
  at this point. Retrying the wakeup does not require queueing it again.
  `Wake::WakeFailed(errno)` reports any other failure.
- For a QUIC application packet tracked by recovery, call `xdp_submit`
  with a `Lease` containing the connection owner and packet number.
  Give each connection incarnation a distinct owner for the socket's
  lifetime. The owner and packet number pair must never be reused.
  Duplicate active leases and a full ring return false. Call `xdp_retire`
  on ACK or loss, and `xdp_retire_owner` when closing a connection.
  A leased frame becomes available after both retirement and completion,
  in either order.
- Inspect ownership with `xdp_counts`. The `tx` count includes every
  frame awaiting completion. The `held` count covers completed frames
  still awaiting retirement. The `rx` count includes the fill ring and
  unread RX descriptors. Check that `free + rx + tx + held` equals
  `config.frame_count`. The separate `leased` count spans both `tx` and `held`.
- Remove the redirect entry and consume the socket with `xdp_close`.

Each address is six MAC octets, two network-order UDP port octets and
four IPv4 or sixteen IPv6 octets. This path handles untagged Ethernet and
single-buffer, unfragmented UDP with fixed IP headers. It verifies IP
lengths, checksums and destination addresses before delivering the payload.
The Vesper driver copies data between caller buffers and mapped UMEM.

The `codec` package also supports caller-owned descriptor and UMEM slices.
Use `xdp_slot` after acquiring the peer counter. An available slot is a
byte offset relative to the first descriptor. The all-ones sentinel means
the ring is unavailable. Release the local counter only after calling
`xdp_transmit` or `xdp_receive`. Both accept aligned chunks of 2048 or
4096 bytes.

For a deterministic fixture, create two `xdp_replay_socket` instances.
Each owns anonymous mappings and follows the normal fill, transmit,
receive and completion paths. `queue::replay_forward` moves one frame
from the first TX queue into a buffer on the second fill queue and
publishes a completion and an RX descriptor. It rejects live sockets.
Use this operation in place of the driver wake. Close both instances
with `xdp_close`. The Prism H3 `:live_differential` target exercises this
path alongside real Linux UDP with IPv4 and IPv6.

## Smoke test

Run `aspect acceptance test-host-packages --compiler /path/to/vesper` on
Linux x86-64. For the standalone compiler, use
`aspect acceptance test-host-packages --stage2 bazel-bin/vesper-cli.wasm`
with Wasmtime on PATH, or pass `--wasmtime /path/to/wasmtime`.
The linker needs libatomic for acquire and release on the mapped ring
counters. The Vesper `XdpRing` owner releases each successful mapping
exactly once, including partial setup failures.

The executable first encodes an AF_XDP descriptor into a page, copies
the bytes into an anonymous mapping, publishes the producer counter and
reads it back before checking both descriptor words. It also rejects an
overrun and replays address and datagram queue operations against anonymous
mappings. A configured pair exercises frames across the 64-frame boundary,
unequal chunk sizes and headroom, independent TX, completion and RX
backpressure, automatic refill and both lease release orders.
It checks fallback metadata and transient errors, toggles the
fill ring wakeup flag, and verifies EBADF from nonblocking receive, send
and both bind attempts on the invalid replay descriptor.
Run `vesper test crates/vesper-warp-umem/vesper/xdp/codec` for
ring alignment, counter wrap, descriptor and datagram tests.

The device probe uses loopback queue 0. It registers UMEM, maps the RX,
TX, fill and completion rings and attempts zero-copy binding with copy
fallback. It attaches no XDP program and transmits no packets.

After the replay checks the executable prints
`AF_XDP descriptor replay passed`. Exit 0 requires a successful live bind.
Exit 77 means the live AF_XDP socket is unavailable, for example when
`socket(AF_XDP, ...)` returns `EPERM` without privileges. Exit 1 reports a
replay or setup error.
The replay cannot establish live queue behavior or throughput.
