struct Level {
    extent: vec2<u32>,
    source: u32,
    destination: u32,
}

@group(0) @binding(0) var<storage, read> level: Level;
@group(0) @binding(1) var<storage, read_write> depth: array<f32>;

// Source and destination are disjoint regions of the same pyramid. Each
// dispatch has its own graph barrier. Odd edges participate up to the root.
@compute @workgroup_size(BLOCK, BLOCK)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let next = (level.extent + 1u) / 2u;
    if (any(id.xy >= next)) { return; }
    let lo = id.xy * 2u;
    let hi = min(lo + 1u, level.extent - 1u);
    let top = level.source + lo.y * level.extent.x;
    let bottom = level.source + hi.y * level.extent.x;
    let a = max(depth[top + lo.x], depth[top + hi.x]);
    let b = max(depth[bottom + lo.x], depth[bottom + hi.x]);
    depth[level.destination + id.y * next.x + id.x] = max(a, b);
}
