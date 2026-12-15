# HTTP/3 interop probe

The pinned `h3` 0.0.8 client uses Quinn 0.11.9 and rustls 0.23.46 on
loopback UDP. It first calls the existing Warp software NIC through a
UDP bridge. On Linux it repeats the requests against an independent
Vesper Warp server and checks every status, header and response body
against the first run. Other platforms run the reference peer only.

The Vesper server binds its own socket. It authenticates the handshake,
retains a coalesced first application packet, drives the scheduled UDP
transport and dispatches requests through the Prism router. The test
exercises decoded path parameters, a query, a missing route, an invalid
method and a malformed escape. Seven requests exceed the Vesper peer's
initial four bidirectional stream credits.

Run the probe from this directory with the Stage 2 Vesper compiler on
`PATH` or set `VESPER_PORT_COMPILER` to its absolute path.

```sh
cargo +1.100.0 run --locked
```

A passing run prints one `INTEROP OK` line per request. A timeout,
protocol error or differential mismatch exits unsuccessfully. The
embedded certificates are the public Warp test fixtures. The loopback
server handles the fixed probe routes and is not a general JSON service.

The probe has its own lockfile to keep its independent client libraries
out of the workspace and CI builds. Refreshing the existing path
dependencies pulled in the `region` closure already used by the workspace
crypto boundary and removed the obsolete Loom CAS seed closure. The
test harness reuses the same locked versions of `vesper-crypto-sys`,
`vesper-port-abi` and `vesper-port-harness`. The dependency audit reads
this lockfile.
