# vesper-warp-bbr

Sans-IO BBRv3 congestion control and earliest-departure-time pacing for
Vesper Warp (design §35). The crate documentation (`src/lib.rs`) describes
the API and what the crate does and does not claim.

**Flipped (2026-11-30):** the implementation is the Vesper package in
`vesper/` (port wave P1 lane 10,
[#907](https://github.com/robot-head/vesper/issues/907)), reached through the
generated binding `port/binding.rs`; the Rust implementation is deleted. The
`vesper-port` feature is a no-op kept for callers.
