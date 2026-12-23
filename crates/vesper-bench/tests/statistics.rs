use vesper_bench::*;
fn pair(a: u64, b: u64) -> PairedSample {
    PairedSample::new(a, b, 1).unwrap()
}
#[test]
fn independent_binomial_rank_and_coverage_vectors() {
    for (n, rank, covered, total) in [
        (6, 1, 62, 64),
        (10, 2, 1002, 1024),
        (20, 6, 1_005_176, 1_048_576),
        (
            64,
            24,
            17_842_322_501_232_739_958u128,
            18_446_744_073_709_551_616u128,
        ),
    ] {
        let samples: Vec<_> = (100..100 + n as u64).map(|b| pair(100, b)).collect();
        let a = analyze_pairs(&samples, 0).unwrap();
        let interval = a.interval.unwrap();
        assert_eq!(
            (interval.lower_rank, interval.upper_rank),
            (rank, n - rank + 1)
        );
        assert_eq!(
            (interval.covered_outcomes, interval.total_outcomes),
            (covered, total)
        );
        assert_eq!(interval.lower.candidate_total(), 100 + rank as u64 - 1);
        assert_eq!(interval.upper.candidate_total(), 100 + (n - rank) as u64);
    }
}
#[test]
fn known_regression_improvement_ties_and_mixed_results() {
    assert_eq!(
        analyze_pairs(&[pair(100, 110); 6], 500).unwrap().decision,
        Decision::Regression
    );
    assert_eq!(
        analyze_pairs(&[pair(100, 90); 6], 0).unwrap().decision,
        Decision::Pass
    );
    assert_eq!(
        analyze_pairs(&[pair(100, 100); 6], 0).unwrap().decision,
        Decision::Pass
    );
    let samples: Vec<_> = [90, 100, 110, 120, 130, 140].map(|b| pair(100, b)).into();
    let a = analyze_pairs(&samples, 0).unwrap();
    assert_eq!(a.decision, Decision::Inconclusive);
    assert_eq!(a.reason, Some(InconclusiveReason::IntervalCrossesThreshold));
    assert_eq!(a.median_lower.candidate_total(), 110);
    assert_eq!(a.median_upper.candidate_total(), 120);
    assert_eq!(
        analyze_pairs(&samples, 4000).unwrap().decision,
        Decision::Pass
    );
    assert_eq!(
        analyze_pairs(&samples, -1001).unwrap().decision,
        Decision::Regression
    );
    assert_eq!(
        analyze_pairs(&samples, -1000).unwrap().decision,
        Decision::Inconclusive
    );
}
#[test]
fn empty_invalid_and_insufficient_evidence_never_pass_as_zero() {
    assert_eq!(analyze_pairs(&[], 0), Err(Error::EmptyEvidence));
    for (a, b, n) in [(0, 1, 1), (1, 0, 1), (1, 1, 0)] {
        assert_eq!(PairedSample::new(a, b, n), Err(Error::NonPositiveEvidence));
    }
    for n in 1..6 {
        let a = analyze_pairs(&vec![pair(100, 1); n], 10000).unwrap();
        assert_eq!(a.decision, Decision::Inconclusive);
        assert!(a.interval.is_none());
    }
    assert_eq!(
        analyze_pairs(&[pair(1, 1)], -10000),
        Err(Error::InvalidThreshold)
    );
    assert_eq!(
        analyze_pairs(&[pair(1, 1); 65], 0),
        Err(Error::Limit("epochs"))
    );
}
#[test]
fn gates_use_exact_ratios_instead_of_truncated_basis_points() {
    let third = pair(3, 4);
    assert_eq!(
        third.regression_bp_bounds(),
        BasisPointBounds {
            floor: 3333,
            ceil: 3334
        }
    );
    assert_eq!(
        analyze_pairs(&[third; 6], 3333).unwrap().decision,
        Decision::Regression
    );
    assert_eq!(
        analyze_pairs(&[third; 6], 3334).unwrap().decision,
        Decision::Pass
    );
    let negative = pair(3, 2);
    assert_eq!(
        negative.regression_bp_bounds(),
        BasisPointBounds {
            floor: -3334,
            ceil: -3333
        }
    );
    assert_eq!(
        analyze_pairs(&[negative; 6], -3334).unwrap().decision,
        Decision::Regression
    );
    assert_eq!(
        analyze_pairs(&[negative; 6], -3333).unwrap().decision,
        Decision::Pass
    );
}
#[test]
fn maximal_evidence_ordering_scaling_and_thresholds_are_overflow_safe() {
    let same = pair(u64::MAX, u64::MAX);
    assert_eq!(
        same.regression_bp_bounds(),
        BasisPointBounds { floor: 0, ceil: 0 }
    );
    assert_eq!(
        analyze_pairs(&[same; 64], 0).unwrap().decision,
        Decision::Pass
    );
    let large = pair(1, u64::MAX);
    assert_eq!(
        large.regression_bp_bounds().floor,
        (i128::from(u64::MAX) - 1) * 10000
    );
    assert_eq!(
        analyze_pairs(&[large; 6], i64::MAX).unwrap().decision,
        Decision::Regression
    );
    let tiny = pair(u64::MAX, 1);
    assert_eq!(
        tiny.regression_bp_bounds(),
        BasisPointBounds {
            floor: -10000,
            ceil: -9999
        }
    );
    assert_eq!(
        analyze_pairs(&[tiny; 6], -9999).unwrap().decision,
        Decision::Pass
    );
    assert_eq!(
        analyze_pairs(&[pair(u64::MAX - 1, u64::MAX); 6], 0)
            .unwrap()
            .decision,
        Decision::Regression
    );
    let mut reverse = vec![
        pair(u64::MAX - 1, u64::MAX),
        pair(u64::MAX, u64::MAX - 1),
        same,
        large,
        tiny,
        same,
    ];
    let a = analyze_pairs(&reverse, 0).unwrap();
    reverse.reverse();
    assert_eq!(a, analyze_pairs(&reverse, 0).unwrap());
}
