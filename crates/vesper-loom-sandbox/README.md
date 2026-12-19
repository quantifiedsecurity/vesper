# vesper-loom-sandbox

Hermetic Wasmtime host for `wasm32-wasip2` build steps and Forge macros. A step is a component exporting `vesper:sandbox/step@0.1.0` ([wit/sandbox.wit](wit/sandbox.wit)). It runs with fuel and aggregate memory limits, read-only input mounts, one empty writable `/out`, no environment/arguments/sockets, a fixed clock and seeded randomness.

The validation logic (resource limits, guest paths, transport tokens, delimiters, arguments and diagnostics, quotation lexical checks and invocation sizes) is the Vesper package `@vesper/loom-sandbox` in `vesper/`, called through `port/binding.rs`. The Wasmtime host, the cap-std filesystem determinism layer and the quotation runtime are Rust in `src/`.

```sh
cargo test                                       # uses the committed fixtures in fixtures/bin
aspect crate loom-sandbox build                  # rebuild the step fixtures (needs wasm32-wasip2 and wasm32-wasip1 targets)
aspect crate loom-sandbox build-quotation        # rebuild the quotation fixture
```
