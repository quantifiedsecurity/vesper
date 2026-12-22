# vesper-warp-tcp

Sans-IO RFC 9293 TCP endpoint for Vesper Warp (manuscript §35): wire format,
connection state machine, SACK loss recovery, NewReno, and a deterministic
lossy two-endpoint test harness.

The implementation is the Vesper library in `packages/vesper-warp-tcp/src/`. `build.rs` joins its
files into one library and compiles it; the Rust modules in `src/` (`wire`,
`seq`, `rtt`, `cc`, `conn`) are the public API and forward to it through
`src/ported/` and the generated binding `port/binding.rs`. The deterministic
test harness (`src/harness.rs`) is Rust. The `vesper-port` feature changes
nothing and is kept for callers.

See [fixtures/README.md](fixtures/README.md) for the interop fixtures.
