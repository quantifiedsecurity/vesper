@group(0) @binding(0) var<storage, read_write> counts: array<u32>;

fn tick(slot: u32) -> u32 {
    counts[slot] += 1u;
    return 1u;
}

fn next_value() -> u32 {
    counts[6u] += 1u;
    return counts[6u];
}

fn digits(a: u32, b: u32, c: u32, d: u32) -> u32 {
    return a * 1000u + b * 100u + c * 10u + d;
}

@compute @workgroup_size(1)
fn short_circuit() {
    let yes: bool = counts[0u] == 0u;
    let no = counts[0u] != 0u;
    let skipped = no && (tick(0u) != 0u);
    let taken = yes || (tick(1u) != 0u);
    if yes || (digits(next_value(), next_value(), next_value(), next_value()) != 0u) {
        counts[7u] = digits(next_value(), next_value(), next_value(), next_value());
    }
    if taken && (skipped || (tick(2u) != 0u)) {
        counts[3u] += 1u;
    }
    var round = 0u;
    loop {
        let next = round + 1u;
        if round == 1u {
            continue;
        }
        let increment = next;
        loop {
            counts[3u] += increment;
            break;
        }
        continuing {
            round = next;
            break if round >= 3u && (tick(3u) != 0u);
        }
    }
    for (var i = 0u; i < 2u && (tick(4u) != 0u); i++) {
        var each: u32;
        var pair: vec2<u32>;
        var flag: bool;
        var one: u32 = 1u;
        each += one;
        if !flag {
            counts[5u] += each + pair.x;
        }
    }
}
