struct Block { lanes: array<u32, 2> }
@group(0) @binding(0) var<storage, read_write> data: array<Block>;
var<workgroup> scratch: array<u32, 3>;

@compute @workgroup_size(1)
fn nested() {
    let i = data[0u].lanes[0u];
    var pairs = array<vec2<f32>, 2>(vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0));
    scratch[2u] = 19u;
    scratch[i] += data[i].lanes[i];
    if pairs[i].x > 0.0 {
        data[0u].lanes[1u] = scratch[i];
    }
    data[i].lanes[i] += 4u;
}
