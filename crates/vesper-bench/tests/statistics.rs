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
#[test]
fn width_specific_counter_model_has_explicit_wrap_and_range_limits() {
    for width in 1..=64 {
        let max = if width == 64 {
            u64::MAX
        } else {
            (1u64 << width) - 1
        };
        assert_eq!(modular_counter_delta(max, 0, width).unwrap(), 1);
        assert_eq!(modular_counter_delta(0, max, width).unwrap(), max);
    }
    assert_eq!(modular_counter_delta(65530, 4, 16).unwrap(), 10);
    assert_eq!(modular_counter_delta(u64::MAX, 3, 64).unwrap(), 4);
    assert_eq!(
        modular_counter_delta(0, 0, 0),
        Err(Error::InvalidCounterWidth)
    );
    assert_eq!(
        modular_counter_delta(0, 0, 65),
        Err(Error::InvalidCounterWidth)
    );
    assert_eq!(
        modular_counter_delta(256, 0, 8),
        Err(Error::CounterValueOutOfRange)
    );
    assert_eq!(
        modular_counter_delta(0, 256, 8),
        Err(Error::CounterValueOutOfRange)
    );
    // Endpoints cannot distinguish no progress from a full modulus of events.
    assert_eq!(modular_counter_delta(7, 7, 8).unwrap(), 0);
}
#[test]
fn deterministic_offsets_only_and_unavailable_metrics_never_pass() {
    assert_eq!(layout_offset_bytes(0, 0), 0);
    assert_eq!(layout_offset_bytes(0, 1), 3008);
    assert_eq!(layout_offset_bytes(19, 3), 1856);
    let first: Vec<_> = (0..1000).map(|i| layout_offset_bytes(19, i)).collect();
    assert_eq!(
        first,
        (0..1000)
            .map(|i| layout_offset_bytes(19, i))
            .collect::<Vec<_>>()
    );
    assert!(first.iter().all(|n| *n < 4096 && *n % 64 == 0));
    for requirement in [
        EvidenceRequirement::HardwareCycles,
        EvidenceRequirement::RetiredInstructions,
        EvidenceRequirement::L1DataMisses,
        EvidenceRequirement::LlcMisses,
        EvidenceRequirement::BranchMispredicts,
        EvidenceRequirement::SimdVectorOperations,
        EvidenceRequirement::TmaBackendSlots,
        EvidenceRequirement::ZeroAllocation,
        EvidenceRequirement::Vectorization,
    ] {
        let gate = evaluate_evidence_requirement(requirement);
        assert_eq!(gate.decision, Decision::Inconclusive);
        assert_eq!(gate.unavailable.requirement, requirement);
    }
}

#[test]
fn mann_whitney_known_rank_vectors_and_ties() {
    let ranks = mann_whitney_ranks(&[1, 3, 5], &[2, 4, 6]).unwrap();
    assert_eq!((ranks.first_count, ranks.second_count), (3, 3));
    assert_eq!(
        (ranks.twice_u_first, ranks.twice_u_second, ranks.tied_pairs),
        (6, 12, 0)
    );
    let ties = mann_whitney_ranks(&[1, 2, 2], &[2, 2, 3]).unwrap();
    assert_eq!(
        (ties.twice_u_first, ties.twice_u_second, ties.tied_pairs),
        (4, 14, 4)
    );
    let all_equal = mann_whitney_ranks(&[7; 3], &[7; 4]).unwrap();
    assert_eq!(
        (
            all_equal.twice_u_first,
            all_equal.twice_u_second,
            all_equal.tied_pairs
        ),
        (12, 12, 12)
    );
}

#[test]
fn mann_whitney_reversal_permutation_bounds_and_extremes() {
    let first = [u64::MAX, 0, 5, 5];
    let second = [u64::MAX, 5, 1];
    let forward = mann_whitney_ranks(&first, &second).unwrap();
    let reverse = mann_whitney_ranks(&second, &first).unwrap();
    assert_eq!(forward.twice_u_first, reverse.twice_u_second);
    assert_eq!(forward.twice_u_second, reverse.twice_u_first);
    assert_eq!(forward.tied_pairs, reverse.tied_pairs);
    assert_eq!(forward.twice_u_first + forward.twice_u_second, 24);
    assert_eq!(
        mann_whitney_ranks(&[5, 0, 5, u64::MAX], &second).unwrap(),
        forward
    );
    let max = mann_whitney_ranks(&[u64::MAX; MAX_EPOCHS], &[0; MAX_EPOCHS]).unwrap();
    assert_eq!(max.twice_u_first, 8192);
    assert_eq!(max.twice_u_second, 0);
    assert_eq!(mann_whitney_ranks(&[], &[1]), Err(Error::EmptyEvidence));
    assert_eq!(mann_whitney_ranks(&[1], &[]), Err(Error::EmptyEvidence));
    assert_eq!(
        mann_whitney_ranks(&[0; MAX_EPOCHS + 1], &[0]),
        Err(Error::Limit("rank sample size"))
    );
    assert_eq!(
        mann_whitney_ranks(&[0], &[0; MAX_EPOCHS + 1]),
        Err(Error::Limit("rank sample size"))
    );
}

#[test]
fn exact_mann_whitney_matches_independent_enumeration() {
    // Enumerate every assignment of ordered distinct ranks to the first arm.
    for n in 1..=4usize {
        for m in 1..=4usize {
            let size = n + m;
            let mut cases = Vec::new();
            let mut histogram = vec![0u128; n * m + 1];
            for mask in 0u32..(1u32 << size) {
                if mask.count_ones() as usize != n {
                    continue;
                }
                let first: Vec<u64> = (0..size)
                    .filter(|i| mask & (1 << i) != 0)
                    .map(|i| i as u64)
                    .collect();
                let second: Vec<u64> = (0..size)
                    .filter(|i| mask & (1 << i) == 0)
                    .map(|i| i as u64)
                    .collect();
                let u = first
                    .iter()
                    .flat_map(|x| second.iter().map(move |y| usize::from(x > y)))
                    .sum::<usize>();
                histogram[u] += 1;
                cases.push((first, second, u));
            }
            let total: u128 = histogram.iter().sum();
            for (first, second, u) in cases {
                let tail: u128 = histogram[..=u.min(n * m - u)].iter().sum();
                let result = mann_whitney_exact(&first, &second).unwrap();
                assert_eq!(result.u_first, u as u64);
                assert_eq!(
                    (result.numerator, result.denominator),
                    ((2 * tail).min(total), total)
                );
                let reverse = mann_whitney_exact(&second, &first).unwrap();
                assert_eq!(
                    (reverse.numerator, reverse.denominator),
                    (result.numerator, result.denominator)
                );
            }
        }
    }
}

#[test]
fn exact_mann_whitney_refuses_all_ties_and_bounds_work() {
    assert_eq!(mann_whitney_exact(&[], &[1]), Err(Error::EmptyEvidence));
    assert_eq!(mann_whitney_exact(&[1], &[]), Err(Error::EmptyEvidence));
    assert_eq!(
        mann_whitney_exact(&[1, 1], &[2]),
        Err(Error::TiedObservations)
    );
    assert_eq!(
        mann_whitney_exact(&[1], &[2, 2]),
        Err(Error::TiedObservations)
    );
    assert_eq!(
        mann_whitney_exact(&[1, 2], &[2, 3]),
        Err(Error::TiedObservations)
    );
    assert_eq!(
        mann_whitney_exact(&[0; 33], &[1]),
        Err(Error::Limit("exact rank sample size"))
    );
    assert_eq!(
        mann_whitney_exact(&[0], &[1; 33]),
        Err(Error::Limit("exact rank sample size"))
    );
    let first: Vec<u64> = (0..32).collect();
    let second: Vec<u64> = (32..64).collect();
    let result = mann_whitney_exact(&first, &second).unwrap();
    assert_eq!(result.u_first, 0);
    assert_eq!(result.numerator, 2);
    assert_eq!(result.denominator, 1_832_624_140_942_590_534);
    let extremes = mann_whitney_exact(&[u64::MAX], &[0]).unwrap();
    assert_eq!(
        (extremes.u_first, extremes.numerator, extremes.denominator),
        (1, 2, 2)
    );
}

#[test]
fn tied_mann_whitney_matches_exhaustive_physical_assignments() {
    for values in [&[0u64, 0, 0, 1][..], &[0, 1, 1, 2, 2], &[0, 0, 1, 1, 2, 3]] {
        let size = values.len();
        for n in 1..size {
            let m = size - n;
            let mut cases = Vec::new();
            let mut histogram = vec![0u128; 2 * n * m + 1];
            for mask in 0u32..(1u32 << size) {
                if mask.count_ones() as usize != n {
                    continue;
                }
                let first: Vec<u64> = values
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| mask & (1 << i) != 0)
                    .map(|(_, &v)| v)
                    .collect();
                let second: Vec<u64> = values
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| mask & (1 << i) == 0)
                    .map(|(_, &v)| v)
                    .collect();
                let twice_u: usize = first
                    .iter()
                    .flat_map(|x| {
                        second.iter().map(move |y| {
                            if x > y {
                                2
                            } else if x == y {
                                1
                            } else {
                                0
                            }
                        })
                    })
                    .sum();
                histogram[twice_u] += 1;
                cases.push((first, second, twice_u));
            }
            let total: u128 = histogram.iter().sum();
            for (first, second, twice_u) in cases {
                let lower: u128 = histogram[..=twice_u].iter().sum();
                let upper: u128 = histogram[twice_u..].iter().sum();
                let actual = mann_whitney_exact_with_ties(&first, &second).unwrap();
                assert_eq!(actual.twice_u_first, twice_u as u64);
                assert_eq!(
                    (actual.numerator, actual.denominator),
                    ((2 * lower.min(upper)).min(total), total),
                    "{values:?}, n={n}, u={twice_u}"
                );
                let reverse = mann_whitney_exact_with_ties(&second, &first).unwrap();
                assert_eq!(
                    (reverse.numerator, reverse.denominator),
                    (actual.numerator, actual.denominator)
                );
            }
        }
    }
}

#[test]
fn tied_mann_whitney_handles_asymmetric_tails_limits_and_untied_inputs() {
    let low = mann_whitney_exact_with_ties(&[0], &[0, 0, 1]).unwrap();
    let high = mann_whitney_exact_with_ties(&[1], &[0, 0, 0]).unwrap();
    assert_eq!((low.numerator, low.denominator), (4, 4));
    assert_eq!((high.numerator, high.denominator), (2, 4));
    for (a, b) in [(&[1, 3][..], &[2, 4][..]), (&[1, 2, 4][..], &[3, 5][..])] {
        let untied = mann_whitney_exact(a, b).unwrap();
        let tied = mann_whitney_exact_with_ties(a, b).unwrap();
        assert_eq!(tied.twice_u_first, untied.u_first * 2);
        assert_eq!(
            (tied.numerator, tied.denominator),
            (untied.numerator, untied.denominator)
        );
    }
    let all_tied = mann_whitney_exact_with_ties(&[7; 32], &[7; 32]).unwrap();
    assert_eq!(all_tied.twice_u_first, 1024);
    assert_eq!(
        (all_tied.numerator, all_tied.denominator),
        (1_832_624_140_942_590_534, 1_832_624_140_942_590_534)
    );
    assert_eq!(
        mann_whitney_exact_with_ties(&[], &[0]),
        Err(Error::EmptyEvidence)
    );
    assert_eq!(
        mann_whitney_exact_with_ties(&[0], &[]),
        Err(Error::EmptyEvidence)
    );
    assert_eq!(
        mann_whitney_exact_with_ties(&[0; 33], &[0]),
        Err(Error::Limit("exact rank sample size"))
    );
    assert_eq!(
        mann_whitney_exact_with_ties(&[0], &[0; 33]),
        Err(Error::Limit("exact rank sample size"))
    );
}

/// The basis-point bounds against `u128` arithmetic on the values where the
/// quotient and the remainder of `|candidate - baseline| * 10000 / baseline`
/// are exact or not: zero, ties, one apart and the largest words.
const BP_SCALE_CHECK: u128 = 10_000;
const BP_EDGE_WORDS: [u64; 8] = [1, 2, 3, 7, 10_000, u64::MAX - 1, u64::MAX, 1 << 63];

#[test]
fn regression_bp_bounds_match_exact_u128_division() {
    for baseline in BP_EDGE_WORDS {
        for candidate in [0u64].into_iter().chain(BP_EDGE_WORDS).chain([
            baseline,
            baseline.wrapping_add(1),
            baseline.wrapping_sub(1),
        ]) {
            // A sample the contract refuses (a zero word) has no bounds.
            let Ok(sample) = PairedSample::new(baseline, candidate, 1) else {
                continue;
            };
            let up = candidate >= baseline;
            let magnitude = u128::from(candidate.abs_diff(baseline)) * BP_SCALE_CHECK;
            let q = magnitude / u128::from(baseline);
            let exact = magnitude.is_multiple_of(u128::from(baseline));
            let down = q as i128;
            let away = if exact { down } else { down + 1 };
            let expected = if up {
                BasisPointBounds {
                    floor: down,
                    ceil: away,
                }
            } else {
                BasisPointBounds {
                    floor: -away,
                    ceil: -down,
                }
            };
            assert_eq!(
                sample.regression_bp_bounds(),
                expected,
                "baseline {baseline}, candidate {candidate}"
            );
        }
    }
}
