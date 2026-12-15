@group(0) @binding(0) var<storage, read_write> counts: array<u32>;

fn tick(slot: u32) -> u32 {
    counts[slot] += 1u;
    return 1u;
}

@compute @workgroup_size(1)
fn short_circuit() {
    let yes = counts[0u] == 0u;
    let no = counts[0u] != 0u;
    let skipped = no && (tick(0u) != 0u);
    let taken = yes || (tick(1u) != 0u);
    if taken && (skipped || (tick(2u) != 0u)) {
        counts[3u] += 1u;
    }
    for (var i = 0u; i < 2u && (tick(4u) != 0u); i++) {
        counts[5u] += 1u;
    }
}
