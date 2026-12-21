# Ignis shader compiler

Ignis runs the Slang compiler as a WASI Preview 1 command inside
[the Loom sandbox](../vesper-loom-sandbox/src/compiler.rs). The runtime
has no dependency on a system Slang installation. Only the build needs
the SDK.

Request validation and keys, SPIR-V 1.6 entry and stage checks, the assembly of the guest's bundle with its JSON reflection, wire-record verification and the cache checksum are the Vesper library `@vesper/ignis-shader` in [vesper/](vesper), linked through `port/binding.rs`. This crate runs the guest in Wasmtime through the Loom sandbox and reads and writes the cache files. The `vesper-wgsl` feature adds the Vesper [WGSL compiler](vesper/wgsl/README.md). Rust reference implementations of the same checks serve as the oracles of the differential tests under `cfg(test)`.

## Build the guest on Linux

Use Emscripten **6.0.0** for the upstream Slang archives, and a Binaryen
`wasm-opt` with `--translate-to-exnref` (tested with version 134 from
Emscripten 7.0.5). Set `EMXX` and `WASM_OPT` to their executable paths if
they are outside PATH. The task also uses curl, sha256sum and unzip.

```
aspect crate ignis slang
```

[The task](../../.aspect/ignis-shader.axl) downloads the
[Slang v2026.24 release](https://github.com/shader-slang/slang/releases/tag/v2026.24),
checks the SHA-256 of `slang-2026.24-wasm-libs.zip`, links
[the adapter](guest/compile.cpp) and converts the exception encoding for
Wasmtime. To build offline, point `VESPER_IGNIS_SLANG_SDK` at that zip.
The output is `target/ignis/slang-2026.wasm`. Retain upstream licensing
and third-party notices when redistributing a compiled guest.

Run `aspect acceptance test-slang` to rebuild the pinned guest and test the
artifact reader against it. Set
`VESPER_PORT_COMPILER` to the standalone compiler to test its generated
code. The task passes an absolute guest path so the SDK test cannot
silently skip for a missing environment variable.

To run only the default reader with an existing guest from the repository
root, use an absolute path because Cargo runs the test in the crate directory.

```
env VESPER_IGNIS_SLANG_WASM=/path/to/vesper/target/ignis/slang-2026.wasm cargo +1.100.0 test --locked -p vesper-ignis-shader
```

## Calling the compiler

Use `Compiler::from_env()` or `Compiler::open(wasm_path, store_dir)`.
Keep one compiler alive across shader builds to reuse the Wasmtime module.
Each miss starts a fresh instance with in-memory pipes, no preopened files,
no sockets, deterministic clocks, 512 MiB of linear memory, a 1 MiB source
limit, 32 MiB of bounded output and ten billion units of fuel. A request
accepts one complete source string and up to 32 distinct entry names.

| Selection | Outputs from one link |
| --- | --- |
| `Targets::Portable` | SPIR-V 1.6, Shader Model 6.9 HLSL source, Metal source and per-target reflection |
| `Targets::Vulkan` | SPIR-V 1.6 and reflection, including Vulkan-only extensions requested by the shader |
| `Targets::VulkanHeap` | Direct `SPV_EXT_descriptor_heap` access with a 128-byte descriptor stride |

Call `compile_checked` with the host's wire records to verify field order,
offsets, sizes, scalar types, vector lengths and record size on every
target. The check also runs on cache hits. See the [two-entry
example](tests/compile.rs). The adapter returns source for native Windows
and Apple toolchains. DXIL, PSDB, AIR and Metal archives require platform
build steps. The Vesper frontend does not expand a GPU attribute here.

`Artifact::reflection` is the JSON text of Slang's reflection for one target.
Every entry point in it has a `stage`: Slang leaves the key out for ray
stages, so assembly fills it from the checked SPIR-V and rejects a reported
stage that disagrees.

## Cache and trust

The default directory is `~/.vesper/store/ignis`, overridden by
`VESPER_IGNIS_STORE`. The request key includes the guest digest, target
selection, source bytes and ordered entry names. Each file contains a
BLAKE3 integrity check and a framed artifact bundle. Atomic replacement
repairs corrupt and truncated files. `fuel_consumed` is absent on a hit.

Use a trusted guest and a private cache directory. Checksums detect
corruption. They provide no authentication against a writer with access
to that directory. The loader checks SPIR-V framing, version, entry names
and stages. GPU execution still requires shaders trusted by the application.
The Vulkan renderer compiles its own embedded sources.
