# vesper-loom-sandbox

The Loom sandbox's Vesper library, the sandbox's interfaces and the guest components that exercise them.

- `vesper/` is the Vesper package `@vesper/loom-sandbox`: resource limits, guest paths, transport and quotation checks. `@vesper/loom-host` (`packages/vesper-loom-host`), the sandbox that runs build steps and Forge macros, uses it.
- `wit/` declares the sandbox's interfaces. `wit/run-foreign` is served by `vesper-wasi-host` (`packages/vesper-tool-wasi-host`).
- `fixtures/` holds the guest components, written in Vesper: `guest/` is the step probe and `quotation/guest/` the quotation component. `wasi/` declares the WASI imports they call (`sys/*.vsys`, typed by `wit/imports.wit`), and `step-abi/` holds the types of the step world.

`vesper build --target wasm32-wasip2` writes a component of a WIT world when `VESPER_WASM_WORLD` names the world's WIT file and `VESPER_WASM_WORLD_IMPORTS` the WIT of the imported interfaces. The package exports the functions of the world's one interface, under the same names with `_` for `-`, and reaches the host through `link wasm_import` `.vsys` modules.

```sh
aspect crate loom-sandbox build                  # rebuild the step fixture
aspect crate loom-sandbox build-quotation        # rebuild the quotation fixture
```
