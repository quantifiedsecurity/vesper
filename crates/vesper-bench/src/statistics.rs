use crate::Error;
pub const MAX_EPOCHS: usize = 64;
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
