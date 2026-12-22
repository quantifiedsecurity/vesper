# Ignis shader compiler

Ignis runs the Slang compiler as a WASI Preview 1 command in Wasmtime. The
runtime has no dependency on a system Slang installation. Only the build of
the guest needs the SDK.

| Package | What it holds |
| --- | --- |
| [`@vesper/ignis-shader`](vesper) | Request validation and keys, SPIR-V 1.6 entry and stage checks, the assembly of the guest's bundle with its JSON reflection, wire-record verification, and the cache file name and checksum. It runs no guest and touches no file. |
| [`@vesper/ignis-slang`](vesper/slang) | The compiler: it runs the guest through the Wasmtime C API, keeps the cache and returns bundles. |
| [`@vesper/ignis-wgsl`](vesper/wgsl/README.md) | The WGSL compiler. |

## Build the guest on Linux

Use Emscripten **6.0.0** for the upstream Slang archives, and a Binaryen
`wasm-opt` with `--translate-to-exnref` (tested with versions 130 and 134). Set
`EMXX` and `WASM_OPT` to their executable paths if they are outside PATH. The
task also uses curl, sha256sum and unzip.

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

## Test

`aspect acceptance test-slang-host` runs the compiler over small guests written
in WebAssembly text: the cache, its repair, the guest's arguments and streams,
and the limits on fuel, imports and output. `aspect acceptance test-slang` also
builds the pinned guest and compiles the shaders in
[vesper/slang-probe/data](vesper/slang-probe/data) with it. Both run on Linux
x86-64, against the pinned Wasmtime C API, with the compiler
`VESPER_PORT_COMPILER` names or else the workspace compiler.

## Calling the compiler

Open a `Compiler` with `open_compiler(wasm_path, store_dir)` or
`compiler_from_env()`, then call `compile` with one source and the entry names
collected by `new_entries` and `add_entry`. Keep one compiler alive across
shader builds: it compiles the guest once. Each miss starts a fresh instance
with in-memory streams, no files, no sockets, clocks fixed at zero, 512 MiB of
linear memory, a 1 MiB source limit, 32 MiB of output and ten billion units of
fuel. A request takes up to 32 distinct entry names.

A program that uses the package links `libwasmtime`, so build it with
`--link-search` naming the `lib` directory of the Wasmtime C API.

| Selection | Outputs from one link |
| --- | --- |
| `SELECT_PORTABLE` | SPIR-V 1.6, Shader Model 6.9 HLSL source, Metal source and per-target reflection |
| `SELECT_VULKAN` | SPIR-V 1.6 and reflection, including Vulkan-only extensions requested by the shader |
| `SELECT_VULKAN_HEAP` | Direct `SPV_EXT_descriptor_heap` access with a 128-byte descriptor stride |

`compile_checked` also verifies a host record (field order, offsets, sizes,
scalar types, vector lengths and record size, built with `new_wire_record` and
`add_field`) on every target, cache hits included. `code`, `spirv` and
`reflection` read a bundle. The guest returns source for native Windows and
Apple toolchains. DXIL, PSDB, AIR and Metal archives require platform build
steps.

`reflection` is the JSON text of Slang's reflection for one target. Every entry
point in it has a `stage`: Slang leaves the key out for ray stages, so assembly
fills it from the checked SPIR-V and rejects a reported stage that disagrees.

## Cache and trust

The default directory is `~/.vesper/store/ignis`, overridden by
`VESPER_IGNIS_STORE`. The request key includes the guest digest, target
selection, source bytes and ordered entry names. Each file contains a BLAKE3
integrity check and a framed artifact bundle, and is readable by its owner
alone. Atomic replacement repairs corrupt and truncated files. A bundle's
`fuel_consumed` is `None` when it came from the store.

Use a trusted guest and a private cache directory. Checksums detect
corruption. They provide no authentication against a writer with access
to that directory. The loader checks SPIR-V framing, version, entry names
and stages. GPU execution still requires shaders trusted by the application.
The Vulkan renderer compiles its own embedded sources.
