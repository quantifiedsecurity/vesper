//! The pilot module, function by function: the Vesper word-layout table
//! (modules/layout, linked by build.rs) against the compiler's Rust table
//! (`vesper::layout::RUST_WORD_LAYOUT`) on the edge values of each
//! argument, including the ones that only overflow checks reach.
#[path = "../../../tests/common/flip_gate.rs"]
mod flip_gate;
#[path = "../src/word_layout.rs"]
mod word_layout;

use std::hint::black_box;
use std::time::{Duration, Instant};
use vesper::layout::{RUST_WORD_LAYOUT as RUST, WordLayout};

const VESPER: WordLayout = word_layout::table::<false>();

const I32: &[i32] = &[
    i32::MIN,
    i32::MIN + 1,
    -9,
    -8,
    -1,
    0,
    1,
    7,
    8,
    9,
    16,
    24,
    4096,
    i32::MAX - 8,
    i32::MAX - 1,
    i32::MAX,
];
const U32: &[u32] = &[
    0,
    1,
    7,
    8,
    9,
    24,
    4096,
    i32::MAX as u32 - 8,
    i32::MAX as u32,
    i32::MAX as u32 + 1,
    u32::MAX - 1,
    u32::MAX,
];

fn report(cases: usize) {
    println!("\nflip-gate differential differences=0 cases={cases}");
}

#[test]
fn first_offset_matches() {
    let cases = [false, true];
    for is_enum in cases {
        assert_eq!((VESPER.first_offset)(is_enum), (RUST.first_offset)(is_enum));
    }
    report(cases.len());
}

#[test]
fn next_offset_matches() {
    for &offset in I32 {
        for &size in U32 {
            assert_eq!(
                (VESPER.next_offset)(offset, size),
                (RUST.next_offset)(offset, size),
                "next_offset({offset}, {size})"
            );
        }
    }
    report(I32.len() * U32.len());
}

#[test]
fn sizes_match() {
    for &end in I32 {
        assert_eq!(
            (VESPER.product_size)(end),
            (RUST.product_size)(end),
            "product_size({end})"
        );
        for &size in U32 {
            assert_eq!(
                (VESPER.enum_size)(size, end),
                (RUST.enum_size)(size, end),
                "enum_size({size}, {end})"
            );
        }
    }
    report(I32.len() * (1 + U32.len()));
}

#[test]
fn word_offsets_match() {
    // Rust's `index * 8` overflow-checks in debug builds; layouts never
    // have more than a few hundred words.
    const LOW_INDICES: u32 = 4096;
    let high_indices = [u32::MAX / 8 - 1, u32::MAX / 8];
    for index in (0..LOW_INDICES).chain(high_indices) {
        assert_eq!(
            (VESPER.word_offset)(index),
            (RUST.word_offset)(index),
            "word_offset({index})"
        );
    }
    report(LOW_INDICES as usize + high_indices.len());
}

#[test]
fn stats_are_counted_only_when_requested() {
    let before = word_layout::calls();
    let metered = word_layout::table::<true>();
    assert_eq!((metered.next_offset)(8, 8), (VESPER.next_offset)(8, 8));
    assert_eq!(word_layout::calls() - before, 1);
}

fn word_layout_batch(table: WordLayout) -> Duration {
    const BATCH_ITERATIONS: i32 = 10_000_000;
    const OFFSET_RANGE: i32 = 128;
    const SIZE_VARIANTS: u32 = 4;
    const WORD_BYTES: u32 = 8;

    let table = black_box(table);
    let start = Instant::now();
    for i in 0..BATCH_ITERATIONS {
        let offset = black_box(i % OFFSET_RANGE);
        let size = black_box((i as u32 % SIZE_VARIANTS) * WORD_BYTES);
        black_box((table.first_offset)(offset % 2 == 0));
        black_box((table.next_offset)(offset, size));
        black_box((table.product_size)(offset));
        black_box((table.enum_size)(size, offset));
        black_box((table.word_offset)(size));
    }
    start.elapsed()
}

#[test]
#[ignore = "timing; run with FLIP_GATE=1 and --ignored"]
fn word_layout_speed() {
    if !flip_gate::on() {
        return;
    }
    flip_gate::pairs(
        "word-layout-swap-path",
        &mut || word_layout_batch(RUST),
        &mut || word_layout_batch(VESPER),
    );
}
