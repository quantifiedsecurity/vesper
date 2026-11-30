//! Which build ran the other tests, and that the port leaks nothing: the
//! port-backed package `vesper-bench` says "vesper", the seed package
//! `vesper-bench-seed` says "rust".
use vesper_bench::{
    IMPLEMENTATION, PairedSample, analyze_pairs, hodges_lehmann_paired, port_live_allocations,
    signed_rank_confidence_set,
};

// The port-backed package says "vesper"; the seed package, the frozen Rust
// build, says "rust" and has no sequences to leak.
#[test]
fn the_package_names_its_build() {
    assert!(matches!(IMPLEMENTATION, "vesper" | "rust"));
    if IMPLEMENTATION == "rust" {
        assert_eq!(port_live_allocations(), 0);
    }
}

#[test]
fn statistics_free_every_sequence() {
    let before = port_live_allocations();
    let differences: Vec<i64> = (1..=24).map(|i| i * 7 - 60).collect();
    assert!(!signed_rank_confidence_set(&differences).unwrap().is_empty());
    // Distinct powers of two: no tied magnitudes or Walsh sums.
    let untied: Vec<i64> = (1..=20).map(|i| 1 << i).collect();
    assert!(hodges_lehmann_paired(&untied).unwrap().interval.is_some());
    let samples: Vec<PairedSample> = (1..=12)
        .map(|i| PairedSample::new(1000 + i, 1010 + 2 * i, 4).unwrap())
        .collect();
    analyze_pairs(&samples, 50).unwrap();
    assert_eq!(port_live_allocations(), before);
}
