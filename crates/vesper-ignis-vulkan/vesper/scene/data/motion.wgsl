// Absolute simulation time keeps independently retired slots in lockstep.
@compute @workgroup_size(LANES)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= frame.count) { return; }
    let t = id.x / LANES;
    let l = id.x % LANES;
    tiles[t].world_x[l] = fma(tiles[t].vx[l], frame.time, tiles[t].x[l]);
    tiles[t].world_y[l] = fma(tiles[t].vy[l], frame.time, tiles[t].y[l]);
    tiles[t].world_z[l] = fma(tiles[t].vz[l], frame.time, tiles[t].z[l]);
    // Build a single world-space box for depth, visibility and shadow rays.
    let first = tiles[t].first[l];
    let end = first + tiles[t].count[l];
    var lo = triangles[first].a.xyz;
    var hi = lo;
    for (var j = first; j < end; j++) {
        let tri = triangles[j];
        lo = min(lo, min(tri.a.xyz, min(tri.b.xyz, tri.c.xyz)));
        hi = max(hi, max(tri.a.xyz, max(tri.b.xyz, tri.c.xyz)));
    }
    lo += position(t, l);
    hi += position(t, l);
    tiles[t].min_x[l] = lo.x;
    tiles[t].min_y[l] = lo.y;
    tiles[t].min_z[l] = lo.z;
    tiles[t].max_x[l] = hi.x;
    tiles[t].max_y[l] = hi.y;
    tiles[t].max_z[l] = hi.z;
}
