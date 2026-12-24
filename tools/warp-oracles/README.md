# Warp test oracles

The Rust Warp stack and the Rust peers that check the Vesper Warp and Prism HTTP/3 libraries against
independent implementations. They run by hand. This directory is a Cargo workspace of its own, with
its own `Cargo.lock`. The root workspace does not list it, and no Bazel target, CI job or flip gate
builds or runs it, so the root `Cargo.lock` and the Bazel graph do not carry `quinn-proto`. The one
crate it takes from `crates/` is `vesper-crypto-sys`.

## Crates

| Crate | What it is |
| --- | --- |
| `vesper-warp` | the Rust Warp QUIC endpoint and its packet, recovery and stream layers over `packages/vesper-warp` and `packages/vesper-warp-streams` |
| `vesper-warp-bbr`, `-crypto`, `-tls`, `-umem` | the Rust hosts of the Vesper packages of the same names |
| `vesper-warp-shard`, `-tcp`, `-wheel` | connection tiles and RSS steering, the sans-I/O TCP endpoint and the timing wheel; their Vesper sources are in `packages/`, under the same names, where `tests/executable/warp-*` test them in CI |
| `port-abi` (`oracle-port-abi`) | the runtime of the generated Rust bindings, under the library name `vesper_port_abi` |
| `port-harness` (`oracle-port-harness`) | the build-script helper that builds a Vesper library with `vesper build --lib`, links it and checks its committed binding; `tools/cranelift-oracles` uses both |
| `vesper-prism`, `vesper-prism-h3` | the Rust hosts of the Vesper Prism HTTP/1.1 and HTTP/3 packages |
| `prism-h3` (`oracle-prism-h3`) | the Rust Warp endpoint and `quinn-proto` as peers of the Prism H3 endpoint, the adapter that serves HTTP/3 over the Rust Warp endpoint, and `wtransport-proto` as a peer of the Vesper server |
| `warp-tls` (`oracle-warp-tls`) | rustls, `quinn-proto` and the Rust Warp stack as peers of the Vesper TLS, BBR, cache and retry libraries |

## Suites

| Suite | What it compares |
| --- | --- |
| `oracle-prism-h3` `quinn_datagrams` | QUIC DATAGRAM frames (RFC 9221) and HTTP/3 datagram scheduling against `quinn-proto` |
| `oracle-prism-h3` `warp_prism` | request, response, stream-scheduling and priority behavior against the Rust Warp endpoint |
| `oracle-prism-h3` `warp_webtransport` | WebTransport sessions and streams against the Rust Warp endpoint |
| `oracle-prism-h3` `warp_peer` | the Vesper server of `packages/vesper-prism-warp-peer` against `wtransport-proto` |
| `vesper-prism-h3` `wtransport_interop` | the HTTP/3 server over an in-memory transport against `wtransport-proto` |
| `vesper-prism-h3` `port_differential` | the connection, client and session state machines against recorded digests |
| `oracle-warp-tls` `differential` | the Vesper TLS 1.3 handshake and QUIC packet paths against rustls and `quinn-proto` |
| `oracle-warp-tls` `bbr` | the Vesper scheduler against Warp's `QuicBbr` adapter |
| `oracle-warp-tls` `cache` | allocations of the Vesper packet loop (Linux) |
| `oracle-warp-tls` `retry` | Retry and resumption with a rustls server (Linux) |

The tests of each Warp crate are its own checks. The divergence tests (`tests/divergence.rs`) run
when their variables name a test binary built with `--features vesper-port-divergent`.

## Run

```sh
cd tools/warp-oracles
cargo +1.101.0 test --locked
```

The build scripts compile the Vesper packages, so `VESPER_PORT_COMPILER` must name a `vesper` binary
(for example the bootstrap compiler or `bazel build //:vesper_shipped`; see
`tools/warp-oracles/port-harness/src/lib.rs`). The committed bindings are the shipped compiler's. With another
compiler, set `VESPER_PORT_BLESS=1` and discard the rewritten `port/*.rs` files afterwards.

Run the suites when you change the Vesper libraries they cover, and compare the verdicts.
`vesper-prism-h3/interop` also uses `oracle-prism-h3` for its Warp software NIC peer.

## Rules

- Do not add this workspace to the root `Cargo.toml`, and do not give a crate here a Bazel target or
  a workflow.
- Keep the fixture paths in the tests pointing at `vesper-warp-tls/tests`, `vesper-prism-h3/tests`,
  `tests/executable/chorus-warp/data/pki` and `crates/vesper-crypto-sys/tests`.
