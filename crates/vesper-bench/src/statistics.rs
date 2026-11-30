use crate::Error;
pub const MAX_EPOCHS: usize = 64;
/// Exact Mann–Whitney rank counts, multiplied by two so ties remain integral.
/// `twice_u_first` counts pairs where the first observation exceeds the second;
/// `twice_u_second` counts the reverse. Each tie contributes one to both.
/// These descriptive counts do not supply a p-value or confidence interval.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MannWhitneyRanks {
    pub first_count: usize,
    pub second_count: usize,
    pub twice_u_first: u64,
    pub twice_u_second: u64,
    pub tied_pairs: u64,
}

/// Compute rank counts for two nonempty samples, each bounded by `MAX_EPOCHS`.
/// This performs at most 4096 comparisons and does not allocate. A subsequent
/// independent-sample inference would need assumptions about independence and
/// distributions; in particular, these ranks do not make paired ABBA epochs
/// independent, and this function does not participate in the regression gate.
pub fn mann_whitney_ranks(first: &[u64], second: &[u64]) -> Result<MannWhitneyRanks, Error> {
    crate::port::mann_whitney_ranks(first, second).map_err(crate::port::error)
}

/// Exact two-sided permutation probability as an unreduced fraction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactMannWhitney {
    pub u_first: u64,
    pub numerator: u128,
    pub denominator: u128,
}

/// Exact no-ties Mann–Whitney permutation probability, with a two-sided
/// probability defined as twice the smaller inclusive tail, capped at one.
/// Each sample has at most 32 observations. Any repeated observation, including
/// repetitions within one sample, is rejected: this distribution is untied.
/// Inference assumes observations are exchangeable under the null hypothesis;
/// paired ABBA epochs do not automatically meet that assumption. This function
/// does not run the paired regression gate or produce a confidence interval.
pub fn mann_whitney_exact(first: &[u64], second: &[u64]) -> Result<ExactMannWhitney, Error> {
    crate::port::mann_whitney_exact(first, second)
        .map(|r| ExactMannWhitney {
            u_first: r.u_first,
            numerator: u128::from(r.numerator),
            denominator: u128::from(r.denominator),
        })
        .map_err(crate::port::error)
}

/// Exact two-sided permutation probability using doubled pooled midranks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactTiedMannWhitney {
    pub twice_u_first: u64,
    pub numerator: u128,
    pub denominator: u128,
}

/// Compute the exact conditional permutation probability, including tied
/// observations. Each of the at most 64 pooled observations is treated as a
/// distinguishable assignment even when values tie. Ties receive pooled
/// midranks, represented doubled. Both inclusive tails are counted separately;
/// the two-sided probability is twice the smaller tail, capped at one.
///
/// Each sample is limited to 32 observations; the bounded dynamic program uses
/// fallible scratch allocation. This inference assumes exchangeability under
/// the null. It is not a paired ABBA test, confidence interval or gate.
pub fn mann_whitney_exact_with_ties(
    first: &[u64],
    second: &[u64],
) -> Result<ExactTiedMannWhitney, Error> {
    crate::port::mann_whitney_exact_with_ties(first, second)
        .map(|r| ExactTiedMannWhitney {
            twice_u_first: r.u_first,
            numerator: u128::from(r.numerator),
            denominator: u128::from(r.denominator),
        })
        .map_err(crate::port::error)
}
/// Positive elapsed totals, with equal operation counts for the two arms.
/// This may also represent synthetic statistical test data, not measured cycles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairedSample {
    baseline: u64,
    candidate: u64,
    operations: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BasisPointBounds {
    pub floor: i128,
    pub ceil: i128,
}
impl PairedSample {
    pub fn new(
        baseline_total: u64,
        candidate_total: u64,
        operations_per_arm: u64,
    ) -> Result<Self, Error> {
        crate::port::paired_sample_new(baseline_total, candidate_total, operations_per_arm)
            .map(crate::port::paired)
            .map_err(crate::port::error)
    }
    /// A sample whose totals and count the port already checked are nonzero.
    pub(crate) fn from_validated(baseline: u64, candidate: u64, operations: u64) -> Self {
        Self {
            baseline,
            candidate,
            operations,
        }
    }
    pub fn baseline_total(self) -> u64 {
        self.baseline
    }
    pub fn candidate_total(self) -> u64 {
        self.candidate
    }
    pub fn operations_per_arm(self) -> u64 {
        self.operations
    }
    /// Directed rounding is presentation only. Gates compare exact ratios.
    pub fn regression_bp_bounds(self) -> BasisPointBounds {
        crate::port::bp_bounds(crate::port::regression_bp_bounds(crate::port::sample(self)))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Pass,
    Regression,
    Inconclusive,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InconclusiveReason {
    InsufficientEpochs,
    IntervalCrossesThreshold,
    UnavailableEvidence,
}
/// Exact nonparametric population-median order-statistic interval. Ranks are
/// 1-based; confidence numerator/denominator are exact binomial outcome counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MedianInterval {
    pub lower: PairedSample,
    pub upper: PairedSample,
    pub lower_rank: usize,
    pub upper_rank: usize,
    pub covered_outcomes: u128,
    pub total_outcomes: u128,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Analysis {
    pub decision: Decision,
    pub reason: Option<InconclusiveReason>,
    pub median_lower: PairedSample,
    pub median_upper: PairedSample,
    pub interval: Option<MedianInterval>,
}
/// Exact two-sided >=95% median interval using Binomial(n,1/2) order ranks.
/// This is NOT Mann-Whitney or Hodges-Lehmann. Coverage assumes independent,
/// identically distributed epoch ratios and a fixed population median. Ties
/// are retained; discrete distributions make coverage conservative. Adaptive
/// selection, correlated epochs, order effects and cherry-picking can invalidate
/// inference. This is per-comparison coverage, without multiplicity correction.
/// ABBA may mitigate drift; additive common drift does not cancel ratio
/// denominators, so this method assumes no automatic noise cancellation.
///
/// A finite interval needs at least six epochs. An upper bound <= threshold
/// passes; a lower bound > threshold detects regression; overlap is inconclusive.
/// No threshold is applied by the measurement runner itself.
pub fn analyze_pairs(samples: &[PairedSample], max_regression_bp: i64) -> Result<Analysis, Error> {
    crate::port::analyze_pairs(&crate::port::samples(samples), max_regression_bp)
        .map(crate::port::analysis)
        .map_err(crate::port::error)
}
