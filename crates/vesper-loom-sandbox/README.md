# vesper-loom-sandbox

The two native Wasmtime hosts of `vesper run`, and the Loom sandbox's Vesper library.

- `vesper-script-sandbox` runs a single-file script component with the authority its flags grant.
- `vesper-wasi-host` runs a WASI command component and serves its foreign calls (`wit/run-foreign`, implemented by `src/foreign.rs`).
- `vesper/` is the Vesper package `@vesper/loom-sandbox`: resource limits, guest paths, transport and quotation checks. `@vesper/loom-host` (`packages/vesper-loom-host`), the sandbox that runs build steps and Forge macros, uses it, and `src/foreign.rs` calls it through `port/binding.rs`.
- `wit/` declares the sandbox's interfaces and `fixtures/` holds the guest components that exercise them.

```sh
aspect crate loom-sandbox build                  # rebuild the step fixtures (needs wasm32-wasip2 and wasm32-wasip1 targets)
aspect crate loom-sandbox build-quotation        # rebuild the quotation fixture
```
