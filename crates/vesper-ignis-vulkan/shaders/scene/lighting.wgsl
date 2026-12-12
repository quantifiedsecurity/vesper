@group(0) @binding(3) var<storage, read> hits: array<Hit>;
@group(0) @binding(4) var output_image: texture_storage_2d<rgba8unorm, write>;

const BACKGROUND: vec3<f32> = vec3(0.02, 0.04, 0.08);
const AMBIENT: f32 = 0.15;
const RAY_BIAS: f32 = 1e-4;
const LIGHT_DIRECTION: vec3<f32> = vec3(-0.5, 0.75, -1.0);

fn shadowed(point: vec3<f32>, light: vec3<f32>) -> bool {
    // The directional light has a nonzero component on every axis.
    let inverse = 1.0 / light;
    // A meshlet hidden from the camera can still occlude the light.
    for (var i = 0u; i < frame.count; i++) {
        let t = i / LANES;
        let l = i % LANES;
        let a = (lower(t, l) - BOX_PADDING - point) * inverse;
        let b = (upper(t, l) + BOX_PADDING - point) * inverse;
        let near = min(a, b);
        let far = max(a, b);
        let entry = max(max(near.x, near.y), max(near.z, RAY_BIAS));
        if (entry > min(min(far.x, far.y), far.z)) { continue; }
        let local = point - position(t, l);
        let first = tiles[t].first[l];
        let end = first + tiles[t].count[l];
        for (var j = first; j < end; j++) {
            if (intersect(local, light, triangles[j]) > RAY_BIAS) { return true; }
        }
    }
    return false;
}

@compute @workgroup_size(BLOCK, BLOCK)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= frame.extent)) { return; }
    let hit = hits[id.y * frame.extent.x + id.x];
    var color = BACKGROUND;
    if (hit.primitive != NO_HIT) {
        let tri = triangles[hit.primitive];
        let normal = normalize(cross(tri.b.xyz - tri.a.xyz, tri.c.xyz - tri.a.xyz));
        let light = normalize(LIGHT_DIRECTION);
        let point = vec3(pixel_center(id.xy), hit.depth);
        let diffuse = select(abs(dot(normal, light)), 0.0, shadowed(point, light));
        color = tri.albedo.rgb * (AMBIENT + (1.0 - AMBIENT) * diffuse);
    }
    textureStore(output_image, vec2<i32>(id.xy), vec4(color, 1.0));
}
