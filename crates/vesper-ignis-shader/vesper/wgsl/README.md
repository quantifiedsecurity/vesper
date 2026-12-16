# WGSL compiler

The tool takes WGSL source and output paths. It reads at most one byte past the 1 MiB source limit to detect oversized inputs. It resolves names and checks operand types, then writes little-endian SPIR-V 1.3. The test inputs cover the six tensor and four broadphase kernels, four Ignis Vulkan shaders and six assembled scene kernels. The acceptance task composes the same sources as `vesper-gpu-compute/src/broadphase.rs` and `vesper-ignis-vulkan/src/scene/plan.rs`.

The supported profile includes compute, vertex and fragment entries, scalar and vector arithmetic, helper functions, branches, loops and short-circuit operators. Group-zero descriptors can occupy distinct slots 0 through 15 in any declaration order. The GPU compute runtime requires a consecutive subset starting at zero. Buffers support std430 records, fixed arrays and runtime arrays. Array accesses clamp unsigned indices to the last valid element before forming a pointer. The compiler uses the declared length for workgroup, local and record arrays, and obtains storage-buffer lengths from the descriptor at dispatch. Bind at least one complete element. An undersized descriptor has no valid index and relies on the device's robust buffer access. The frontend also supports immediate parameters, workgroup memory, 2D sampled images and writable rgba8unorm images. The layout library calculates std140 and std430 offsets, alignment, array stride and tail padding. Represent a column-major matrix as an array of column vectors.

This profile has deliberately narrow entry signatures, record and vector constructors, and decimal ranges. Value-returning helpers support empty and typed argument lists, nested calls and trailing commas. The differential suite covers up to 64 arguments. It does not provide general WGSL validation, a Slang compiler or a drop-in replacement for all naga diagnostics.

## Compile in memory

The CLI calls `@vesper/ignis-wgsl` in [core](core). Pass a byte slice to
`wgsl_compile`. The returned `Compilation` owns its SPIR-V bytes and layout text.
Use `wgsl_compile_entry` to require a named entry and a SPIR-V execution model
(vertex 0, fragment 4, compute 5). A paired graphics module keeps both entries.
The `descriptors` vector indexes set-zero slots through the highest binding.
Zero marks an unbound slot, one a sampled texture, two a storage texture
and three a storage buffer. On rejection all outputs are empty.
`missing_entry` distinguishes a stage or name mismatch from a syntax error.
`error_offset` locates the token in the
source or points to the end of the source when the requested entry is absent.
The 1 MiB limit applies before the library copies the input.

Enable `vesper-wgsl` on `vesper-ignis-vulkan` to call `compile_wgsl_vesper`.
It calls `wgsl_positive_viewport`, which negates vertex position Y for the
positive-height viewport used by the ash host. `wgsl_compile_entry` leaves
Y unchanged for the standalone renderer’s negative-height viewport. Neither
entry calls naga.
The default `compile_wgsl` still uses naga. The feature selects Vesper for
all six compute scene kernels and the lavapipe, depth and barrier integration
tests. Scene pipelines use SPIR-V 1.3 even on devices supporting 1.6. Before
pipeline creation, the host compares reflection from the emitted module with
the Vesper scene planner’s expected workgroup size, descriptor access and
record layout, including unused fields. Set `VESPER_IGNIS_VULKAN_REQUIRE=1` and
`VESPER_IGNIS_VULKAN_VALIDATION=required` to require a device and validation.

The differential compares workgroup dimensions, storage binding count and
immediate size against naga for six tensor, four broadphase and three runtime
shaders. It also checks the binary for each named compute entry, 18 stage and
name combinations against naga, four rejected inputs and the live allocation count.

```
bazel test //crates/vesper-gpu-compute:wgsl_differential
bazel test -c opt //crates/vesper-gpu-compute:wgsl_differential --test_arg=--ignored --test_arg=--nocapture --test_output=all
```

On a shared Linux x86-64 host pinned to CPU 6, standalone Stage 2 native
compilation took a median 0.468× the release naga oracle time. Eleven ABBA
epochs ranged from 0.390× to 0.848×. Each timed leg compiled all 13 entries
64 times after warmup. Timing includes the in-memory interfaces and excludes
file I/O, process startup, SPIR-V validation and dispatch.

## Check a host layout

Use `--reflect` to inspect a shader's interface. Use `--check-layout` with a trusted expected layout to check the interface before writing the SPIR-V file.

```
wgsl add.wgsl add.spv --reflect observed.layout
wgsl add.wgsl add.spv --check-layout expected.layout
```

For the GPU runtime add kernel the layout is

```
compute add 64 1 1
immediate 8
  0 n u32
  4 add u32
0 read array 4 u32
1 read_write array 4 u32
```

Entry lines give stage, name and compute workgroup dimensions. A buffer line gives slot, access and record size in bytes. For runtime arrays the size is the element stride. Indented lines give member offsets, names and types, including array counts and strides. Image bindings give access and image type. Records include unused fields. The check compares the exact text, including its final newline. The declaration order of bindings can change without changing this layout.

## Function-local values

The frontend checks explicit types on scalar and vector `let` and `var` declarations.
An uninitialized typed `var` starts at zero each time execution reaches its declaration,
including on later iterations of a loop. A `let` always needs an initializer.
Boolean negation uses `!` and unsigned bitwise complement uses `~`.
The short-circuit dispatch fixture combines these declarations with a loop counter
to check initialization on the device.

## Bundled compute kernels

The `vesper-wgsl` Cargo feature on `vesper-gpu-compute` and `vesper-kinetic-gpu`
selects the six tensor and four broadphase modules in
`src/shaders/spirv/vesper/` under the compute crate. Both configurations embed
the modules at build time. The default still selects naga output.

`aspect acceptance test-wgsl` compares the ten files byte for byte with
freshly compiled and validated Vesper output. To regenerate them, set
`VESPER_WGSL_BLESS=1` when running that task and review the resulting diff.
`VESPER_SPIRV_BLESS` remains specific to the naga outputs.

## Test with a software Vulkan device

With Wasmtime and spirv-val on PATH, point `--driver` at the absolute path of the lavapipe ICD JSON. The dispatch test needs the Khronos validation layer, the Cargo port compiler or prebuilt port objects, and the repository's tensor models. Give Cargo enough scratch space through TMPDIR.

```
bazel build //:cli_wasm
aspect acceptance test-wgsl --stage2 bazel-bin/vesper-cli.wasm --driver /usr/share/vulkan/icd.d/lvp_icd.json
```

Use `--compiler /path/to/vesper` in place of the Stage 2 argument for a native build. Without a driver the task checks 27 modules with spirv-val, compares 14 reflected layouts and rejects 25 malformed or unsupported inputs and seven layout mismatches. The fixtures include standalone vertex and fragment modules, a sparse descriptor set and a three-dimensional workgroup. With a driver it first runs the GPU runtime and SPIR-V tests with naga, including the checked-in byte comparison. The second pass enables `vesper-wgsl` and runs the kernel, broadphase, generation, short-circuit, runtime and interface tests. It retains the naga byte comparison and checks the selected bytes against the Vesper modules. The deliberately unbounded shader and unsupported interface examples still come from naga. The task requires evidence of layer insertion and fails on Vulkan validation errors. The checked-in SPIR-V stays unchanged.

The short-circuit fixture counts storage writes from the right operand of `&&` and `||`. It checks skipped calls, a nested expression and the final condition of a loop. The nested-index fixture uses the maximum unsigned index for a workgroup array, a local array and two levels of a storage record, including a compound assignment. The Stage 2 dispatch check passed 12 reference and 28 candidate tests on lavapipe.
