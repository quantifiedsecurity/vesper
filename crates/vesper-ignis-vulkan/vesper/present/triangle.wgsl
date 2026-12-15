// Evaluate the three edges of shaders/triangle.wgsl at pixel centers
// on the 64 x 64 viewport. The swapchain consumes BGRA8.
@group(0) @binding(0) var<storage, read_write> pixels: array<u32>;

@compute @workgroup_size(64)
fn triangle(@builtin(global_invocation_id) gid: vec3<u32>) {
    let x = gid.x;
    let y = gid.y;
    // The ash renderer uses a negative-height viewport.
    let row = 63u - y;
    let left = x * 4u + row * 2u;
    let right = x * 4u + 1u;
    let i = y * 64u + x;
    if row < 56u && left >= 141u && right <= 112u + row * 2u {
        pixels[i] = 0xffff4000u;
    } else {
        pixels[i] = 0xff0000ffu;
    }
}
