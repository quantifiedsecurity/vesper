// The host writes the first nine columns. Every dispatch uses the same
// 16-lane, structure-of-arrays tile, including the partial final tile.
struct Frame {
    extent: vec2<u32>,
    count: u32,
    time: f32,
}

struct Tile {
    x: array<f32, LANES>,
    y: array<f32, LANES>,
    z: array<f32, LANES>,
    vx: array<f32, LANES>,
    vy: array<f32, LANES>,
    vz: array<f32, LANES>,
    first: array<u32, LANES>,
    count: array<u32, LANES>,
    occluder: array<u32, LANES>,
    world_x: array<f32, LANES>,
    world_y: array<f32, LANES>,
    world_z: array<f32, LANES>,
    min_x: array<f32, LANES>,
    min_y: array<f32, LANES>,
    min_z: array<f32, LANES>,
    max_x: array<f32, LANES>,
    max_y: array<f32, LANES>,
    max_z: array<f32, LANES>,
    visible: array<u32, LANES>,
}

@group(0) @binding(0) var<storage, read> frame: Frame;

fn position(t: u32, l: u32) -> vec3<f32> {
    return vec3(tiles[t].world_x[l], tiles[t].world_y[l], tiles[t].world_z[l]);
}

fn lower(t: u32, l: u32) -> vec3<f32> {
    return vec3(tiles[t].min_x[l], tiles[t].min_y[l], tiles[t].min_z[l]);
}

fn upper(t: u32, l: u32) -> vec3<f32> {
    return vec3(tiles[t].max_x[l], tiles[t].max_y[l], tiles[t].max_z[l]);
}
