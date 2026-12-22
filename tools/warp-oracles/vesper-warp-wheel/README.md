# vesper-warp-wheel

The Vesper Warp timing wheel (design §35): a hierarchical hashed timing
wheel, the PTO lease table and the EDT launch queue. See the crate docs in
`src/lib.rs`.

The wheel, leases, EDT queue and clock are implemented in Vesper in
`vesper/`; the Rust in `src/` is the public API and forwards to it through
`src/port/`. The `vesper-port` feature changes nothing and is kept for
callers.
