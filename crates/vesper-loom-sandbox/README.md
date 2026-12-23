# vesper-loom-sandbox

The Loom sandbox's Vesper library, the sandbox's interfaces and the guest components that exercise them.

- `vesper/` is the Vesper package `@vesper/loom-sandbox`: resource limits, guest paths, transport and quotation checks. `@vesper/loom-host` (`packages/vesper-loom-host`), the sandbox that runs build steps and Forge macros, uses it.
- `wit/` declares the sandbox's interfaces. `wit/run-foreign` is served by `vesper-wasi-host` (`packages/vesper-tool-wasi-host`).
- `fixtures/` holds the guest components.

```sh
aspect crate loom-sandbox build                  # rebuild the step fixtures (needs wasm32-wasip2 and wasm32-wasip1 targets)
aspect crate loom-sandbox build-quotation        # rebuild the quotation fixture
```
