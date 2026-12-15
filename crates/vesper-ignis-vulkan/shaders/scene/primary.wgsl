const NO_HIT: u32 = 0xffffffffu;
const FAR: f32 = 1.0;
struct Hit {
    primitive: u32,
    depth: f32,
}

fn trace_primary(pixel: vec2<u32>, depth_only: bool) -> Hit {
    let origin = vec3(pixel_center(pixel), 0.0);
    let direction = vec3(0.0, 0.0, 1.0);
    // Hit also describes a storage-buffer element. Keep the mutable
    // locals scalar so Naga emits no Offset-decorated Function variable.
    var primitive = NO_HIT;
    var depth = FAR;
    for (var i = 0u; i < frame.count; i++) {
        let t = i / LANES;
        let l = i % LANES;
        if (depth_only) {
            if (tiles[t].occluder[l] == 0u) { continue; }
        } else if (tiles[t].visible[l] == 0u) { continue; }
        let lo = lower(t, l) - BOX_PADDING;
        let hi = upper(t, l) + BOX_PADDING;
        if (any(origin.xy < lo.xy) || any(origin.xy > hi.xy) ||
            lo.z > depth || hi.z < 0.0) { continue; }
        let local = origin - position(t, l);
        let first = tiles[t].first[l];
        let end = first + tiles[t].count[l];
        for (var j = first; j < end; j++) {
            let d = intersect(local, direction, triangles[j]);
            if (d >= 0.0 && d <= depth) {
                primitive = j;
                depth = d;
            }
        }
    }
    return Hit(primitive, depth);
}
