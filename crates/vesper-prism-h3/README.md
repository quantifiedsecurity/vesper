# vesper-prism-h3

QPACK (RFC 9204) and HTTP/3 (RFC 9114) for Vesper Prism over Vesper Warp.

> **Vesper port** (port wave P3b lane 5, [#1067](https://github.com/robot-head/vesper/issues/1067); the only build since SH6 lane 5, [#1400](https://github.com/robot-head/vesper/issues/1400)): the protocol core and the connection, client and session state machines are the Vesper library in `vesper/`. The Rust left is the boundary to the crate's Rust users: the `Transport` trait and the loop that carries Vesper's commands out against it, the Warp adapter (`warp.rs`), the Prism bridge (`prism.rs`) and the public types. See `docs/parallel-results/port-p3b-prism-h3.md` and `docs/parallel-results/rust-exit-prism.md`.

## Builds

- `cargo test -p vesper-prism-h3`. QPACK (Huffman code, prefixed integers, static and dynamic tables, encoder, decoder), frames, priorities, capsules, the message rules and the connection, client and session state machines run in Vesper through `port/binding.rs`.
- Port checks, the tests and one divergence check per ported module: `aspect crate prism-h3 check`.
- ABBA benchmark against the last Rust builds: `aspect crate prism-h3 bench` (`CALLGRIND=1` adds instruction counts).
