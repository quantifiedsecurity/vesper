//! The Vesper `.maps` BTF writer against the Rust writer it replaced, byte
//! for byte: random map sets with repeated values (shared pointer types),
//! ring buffers, flags, repeated and empty names. L5 lane (#3915).

mod common;

use common::Rng;
use vesper_ebpf::elf::{maps_btf_reference, maps_btf_vesper as maps_btf};
use vesper_ebpf::program::{MapDef, MapKind};

const CASES: u64 = 4_000;
const MAX_MAPS: u64 = 6;
const KINDS: [MapKind; 7] = [
    MapKind::Hash,
    MapKind::Array,
    MapKind::PerCpuHash,
    MapKind::PerCpuArray,
    MapKind::LruHash,
    MapKind::RingBuf,
    MapKind::ProgArray,
];
/// Small pools so values and names repeat across maps.
const SIZES: [u32; 5] = [0, 4, 8, 16, 65_536];
const NAMES: [&str; 5] = ["", "events", "counts", "int", "type"];

fn random_map(rng: &mut Rng) -> MapDef {
    MapDef {
        name: rng.pick(&NAMES).to_owned(),
        kind: rng.pick(&KINDS),
        key_size: rng.pick(&SIZES),
        value_size: rng.pick(&SIZES),
        max_entries: rng.pick(&SIZES),
        flags: if rng.chance(30) { rng.pick(&SIZES) } else { 0 },
    }
}

#[test]
fn maps_btf_matches_the_rust_writer() {
    let mut rng = Rng(0x51ce_b7f0);
    for case in 0..CASES {
        let maps: Vec<MapDef> = (0..rng.below(MAX_MAPS + 1))
            .map(|_| random_map(&mut rng))
            .collect();
        assert_eq!(
            maps_btf(&maps),
            maps_btf_reference(&maps),
            "case {case}: {maps:?}"
        );
    }
}

/// Interleaved (ABBA) timing of the two writers on a three-map set; run
/// with `--release -- --ignored --nocapture`.
#[test]
#[ignore]
fn maps_btf_abba() {
    const EPOCHS: usize = 30;
    const ITERS: usize = 20_000;
    let maps = vec![
        MapDef {
            name: "syn_counts".into(),
            kind: MapKind::PerCpuHash,
            key_size: 4,
            value_size: 8,
            max_entries: 65_536,
            flags: 0,
        },
        MapDef {
            name: "syn_alerts".into(),
            kind: MapKind::RingBuf,
            key_size: 0,
            value_size: 0,
            max_entries: 4096,
            flags: 0,
        },
        MapDef {
            name: "cfg".into(),
            kind: MapKind::Array,
            key_size: 4,
            value_size: 16,
            max_entries: 8,
            flags: 1,
        },
    ];
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        for _ in 0..ITERS {
            f();
        }
        t.elapsed().as_secs_f64()
    };
    let port = || {
        std::hint::black_box(maps_btf(std::hint::black_box(&maps)));
    };
    let rust = || {
        std::hint::black_box(maps_btf_reference(std::hint::black_box(&maps)));
    };
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "maps_btf port/rust median {:.2}x [{:.2}, {:.2}]",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}
