@group(0) @binding(3) var<storage, read_write> depth: array<f32>;

@compute @workgroup_size(BLOCK, BLOCK)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= frame.extent)) { return; }
    depth[id.y * frame.extent.x + id.x] = trace_primary(id.xy, true).depth;
}
