# WGSL compute compiler

The tool takes source and output paths. It reads one scalar WGSL compute module, checks names and operand types, and writes little-endian SPIR-V 1.3. It supports the operations used by the six tensor and four broadphase entry points in `vesper-gpu-compute/src/shaders`. For broadphase concatenate the common prelude and the corresponding stage exactly as the Rust caller does.

The profile uses group zero with consecutive storage bindings, u32 and f32 scalars, fixed workgroup arrays, invocation builtins, scalar immediate parameters, helper calls, structured branches and loops. The layout library calculates member offsets, aggregate alignment, array stride and tail padding for std140 and std430. Represent a column-major matrix as an array of column vectors. The compiler does not implement general WGSL, graphics stages, Slang or full WebGPU validation.

## Test with a software Vulkan device

With Wasmtime and spirv-val on PATH, point `--driver` at the absolute path of the lavapipe ICD JSON. The dispatch test needs the Khronos validation layer, the Cargo port compiler or prebuilt port objects, and the repository's tensor models. Give Cargo enough scratch space through TMPDIR.

```
bazel build //:cli_wasm
aspect acceptance test-wgsl --stage2 bazel-bin/vesper-cli.wasm --driver /usr/share/vulkan/icd.d/lvp_icd.json
```

Use `--compiler /path/to/vesper` in place of the Stage 2 argument for a native build. Without a driver the task checks the ten kernels and a short-circuit fixture with spirv-val and rejects eight malformed inputs. With a driver it deletes the embedded shader directory in a private copy, installs only the new modules and runs the kernel, broadphase, generation and short-circuit tests. The task requires evidence of layer insertion and fails on Vulkan validation errors. The checked-in SPIR-V stays unchanged.

The short-circuit fixture counts storage writes from the right operand of `&&` and `||`. It checks skipped calls, a nested expression and the final condition of a loop. All sixteen tests ran on lavapipe.
