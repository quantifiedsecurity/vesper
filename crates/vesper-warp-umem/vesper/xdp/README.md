# Linux AF_XDP smoke test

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
overrun. Run `vesper test crates/vesper-warp-umem/vesper/xdp/codec` for
the two pure tests of ring alignment, bounds and descriptor round trips.

The device probe uses loopback queue 0. It registers UMEM, maps the RX,
TX, fill and completion rings and attempts zero-copy binding with copy
fallback. It attaches no XDP program and transmits no packets.

In the unprivileged Linux test both compilers printed
`AF_XDP descriptor replay passed`, then returned 77 because the socket
was unavailable. Both codec tests passed in the evaluator. Exit 0
requires a successful live bind, and 1 reports a replay or setup error.
The replay cannot establish live queue behavior or throughput.
