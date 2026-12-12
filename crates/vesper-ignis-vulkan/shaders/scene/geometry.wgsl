struct Triangle {
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    albedo: vec4<f32>,
}

@group(0) @binding(2) var<storage, read> triangles: array<Triangle>;

// Expand boxes slightly so rounding on an edge cannot remove an intersection.
const BOX_PADDING: f32 = 1e-5;

// An orthographic camera looks along +Z. Row zero is the top of the image.
fn pixel_center(p: vec2<u32>) -> vec2<f32> {
    return (vec2<f32>(p) + 0.5) / vec2<f32>(frame.extent) * vec2(2.0, -2.0) + vec2(-1.0, 1.0);
}

const MISS: f32 = -1.0;
const PARALLEL_EPSILON: f32 = 1e-8;

// Two-sided Möller–Trumbore in meshlet-local coordinates.
fn intersect(origin: vec3<f32>, direction: vec3<f32>, tri: Triangle) -> f32 {
    let e1 = tri.b.xyz - tri.a.xyz;
    let e2 = tri.c.xyz - tri.a.xyz;
    let p = cross(direction, e2);
    let det = dot(e1, p);
    if (abs(det) < PARALLEL_EPSILON) { return MISS; }
    let offset = origin - tri.a.xyz;
    let u = dot(offset, p) / det;
    if (u < 0.0 || u > 1.0) { return MISS; }
    let q = cross(offset, e1);
    let v = dot(direction, q) / det;
    if (v < 0.0 || u + v > 1.0) { return MISS; }
    return dot(e2, q) / det;
}
