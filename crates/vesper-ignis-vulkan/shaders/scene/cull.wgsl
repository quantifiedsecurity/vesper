@group(0) @binding(2) var<storage, read> depth: array<f32>;

const DEPTH_BIAS: f32 = 1e-5;

fn visible(t: u32, l: u32) -> bool {
    let lo = lower(t, l);
    let hi = upper(t, l);
    if (any(hi < vec3(-1.0, -1.0, 0.0)) || any(lo > vec3(1.0))) { return false; }

    // Clip first, then choose the finest mip spanning at most two cells
    // per axis. Testing all four corners covers the entire projected box.
    var size = frame.extent;
    let scale = vec2<f32>(size) * 0.5;
    let a = clamp(vec2(lo.x, -hi.y), vec2(-1.0), vec2(1.0));
    let b = clamp(vec2(hi.x, -lo.y), vec2(-1.0), vec2(1.0));
    var left = min(vec2<u32>((a + 1.0) * scale), size - 1u);
    var right = min(vec2<u32>((b + 1.0) * scale), size - 1u);
    var base = 0u;
    while (any(right - left > vec2(1u))) {
        base += size.x * size.y;
        size = (size + 1u) / 2u;
        left /= 2u;
        right /= 2u;
    }
    let top = base + left.y * size.x;
    let bottom = base + right.y * size.x;
    let u = max(depth[top + left.x], depth[top + right.x]);
    let v = max(depth[bottom + left.x], depth[bottom + right.x]);
    // Equal depth is visible. In particular the prepass never rejects its
    // own nearest surface.
    return lo.z <= max(u, v) + DEPTH_BIAS;
}

@compute @workgroup_size(LANES)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= frame.count) { return; }
    let t = id.x / LANES;
    let l = id.x % LANES;
    tiles[t].visible[l] = select(0u, 1u, visible(t, l));
}
