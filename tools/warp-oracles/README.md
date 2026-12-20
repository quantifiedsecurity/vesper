# Warp test oracles

Rust peers that check the Vesper Prism HTTP/3 endpoint against independent implementations: the
Rust Warp endpoint (`vesper-warp`, `vesper-warp-shard`, `vesper-warp-umem`) and `quinn-proto`. They
run by hand. This directory is a Cargo workspace of its own, with its own `Cargo.lock`. The root
workspace does not list it, and no Bazel target, CI job, Aspect task or flip gate builds or runs
it, so the root `Cargo.lock` and the Bazel graph do not carry `quinn-proto`.

| Crate | Oracle for | Vesper implementation |
| --- | --- | --- |
| `prism-h3` (`oracle-prism-h3`) | the Rust Warp endpoint and `quinn-proto` as peers of the Prism H3 endpoint, and the adapter that serves HTTP/3 over the Rust Warp endpoint | `crates/vesper-prism-h3/vesper` (the `vesper-endpoint` feature) |
| `warp-streams` (`oracle-warp-streams`) | the Rust `StreamSet` of `vesper-warp`: a recorder that drives it with a seeded generator and writes the calls and answers | `packages/vesper-warp-streams`, replayed by `tests/goldens/warp-streams` |

| Suite | What it compares |
| --- | --- |
| `quinn_datagrams` | QUIC DATAGRAM frames (RFC 9221) and HTTP/3 datagram scheduling against `quinn-proto` |
| `warp_prism` | request, response, stream-scheduling and priority behavior against the Rust Warp endpoint |
| `warp_webtransport` | WebTransport sessions and streams against the Rust Warp endpoint |

## Run

```sh
cd tools/warp-oracles
cargo +1.100.0 test --locked
```

`vesper-prism-h3` builds its Vesper package from its build script, so `VESPER_PORT_COMPILER` must
name a `vesper` binary (for example the bootstrap compiler or `bazel build //:vesper_shipped`; see
`docs/maintenance/porting-a-crate.md`).

Run them when you change the Vesper endpoint, its HTTP/3 framing or its scheduling, and compare
the verdicts. `crates/vesper-prism-h3/interop` also depends on `oracle-prism-h3` for its Warp
software NIC peer.

## Record the stream-layer golden

```sh
cd tools/warp-oracles
cargo +1.100.0 run -p oracle-warp-streams -- ../../tests/goldens/warp-streams/data/warp-streams.calls
```

Optional arguments after the output path set the number of connections and the operations per connection (30 and 300 by default, which meet the replay's coverage floors).
`aspect acceptance test-goldens` replays the file against `@vesper/warp-streams` and requires every
recorded answer to match.

## Rules

- Do not add this workspace to the root `Cargo.toml`, and do not give a crate here a Bazel target or
  a workflow.
- Keep the fixture paths in the tests pointing at `crates/vesper-prism-h3/tests`,
  `crates/vesper-warp-tls/tests` and `crates/vesper-crypto-sys/tests`.
