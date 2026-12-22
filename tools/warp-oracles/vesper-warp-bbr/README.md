# vesper-warp-bbr

Sans-IO BBRv3 congestion control and earliest-departure-time pacing for
Vesper Warp (design §35). The crate documentation (`src/lib.rs`) describes
the API and what the crate does and does not claim.

The implementation is the Vesper package in `packages/vesper-warp-bbr`, reached through the
generated binding `port/binding.rs`; the Rust in `src/` is the public API.
The `vesper-port` feature changes nothing and is kept for callers.
