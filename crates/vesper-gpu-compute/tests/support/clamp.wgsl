@group(0) @binding(0) var<storage, read_write> b: array<u32>;
@compute @workgroup_size(1) fn m() { b[1000000u] = 7u; }
