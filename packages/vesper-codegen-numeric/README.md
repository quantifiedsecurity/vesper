# @vesper/codegen-numeric

Native lowering of the numeric and memory families: the runtimes that AOT
executables link (regions, `TiledSeq`, `Box`), vector and float operations,
atomics, region sequences, and allocation counters. It emits through the
builder API of [`@vesper/cranelift-native`](../vesper-cranelift-native/README.md).

| File | Contents |
| --- | --- |
| `src/rt.ves` | Helpers shared by the generated runtimes: signatures, imports, locals, calls, fault messages |
| `src/regions.ves` | The region runtime of AOT executables (`define_region_runtime`) |
| `src/tiled.ves` | The `TiledSeq` runtime |
| `src/boxes.ves` | The `Box` runtime: `vesper_box_alloc`, `vesper_box_free` (`define_box_runtime`) |
| `src/shapes.ves` | Vector lane shapes, profiles, conversions and intrinsic properties, and the chunk types of the native vector lowering, as tables over small codes |
| `src/vector.ves` | Vector operations and request dispatch |
| `src/floats.ves` | Float math intrinsics, float conversions and the subnormal flush |
| `src/atomic_ops.ves` | Atomic loads, stores, read-modify-write and compare-and-swap |
| `src/region_ops.ves` | Region sequence creation and reservation |
| `src/alloc_stats.ves` | The cumulative allocation counters of a library built with `vesper build --lib --alloc-stats` |
| `src/lib.ves` | The runtime family codes (`RT_REGIONS`, `RT_TILED`, `RT_BOX_ALLOC`, `RT_BOX_FREE`) |

The generated runtimes are whole functions defined into a module
by `define_region_runtime`, `define_tiled_runtime` and
`define_box_runtime`.
