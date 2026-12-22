# SPIR-V fixtures

Modules the runtime refuses, or that a caller may hand it without bounds checks. The package's
own WGSL compiler does not emit them, so they are committed as naga 30 compiled them: SPIR-V 1.3,
entry point `m` (`f` for the fragment module).

| File | Module |
| --- | --- |
| `uniform.spv` | binds a uniform buffer beside a storage buffer |
| `binding_gap.spv` | binds only binding 1 |
| `group_one.spv` | binds in descriptor set 1 |
| `descriptor_array.spv` | binds an array of two storage buffers at one binding |
| `fragment.spv` | a fragment entry point, no compute entry |
| `unchecked_writes.spv` | writes past a four-word buffer with no bounds checks |

Each corresponds to this WGSL:

```wgsl
// uniform.spv
@group(0) @binding(0) var<uniform> u: vec4<f32>;
@group(0) @binding(1) var<storage, read_write> b: array<f32>;
@compute @workgroup_size(1) fn m() { b[0] = u.x; }

// binding_gap.spv
@group(0) @binding(1) var<storage, read_write> b: array<u32>;
@compute @workgroup_size(1) fn m() { b[0] = 1u; }

// group_one.spv
@group(1) @binding(0) var<storage, read_write> b: array<u32>;
@compute @workgroup_size(1) fn m() { b[0] = 1u; }

// descriptor_array.spv
enable wgpu_binding_array;
struct B { v: array<u32> }
@group(0) @binding(0) var<storage, read_write> bs: binding_array<B, 2>;
@compute @workgroup_size(1) fn m() { bs[0].v[0] = 1u; }

// fragment.spv
@fragment fn f() -> @location(0) vec4<f32> { return vec4<f32>(0.0); }

// unchecked_writes.spv
@group(0) @binding(0) var<storage, read_write> b: array<u32>;
@compute @workgroup_size(1) fn m() { b[1000000u] = 7u; b[4u] = 9u; }
```
