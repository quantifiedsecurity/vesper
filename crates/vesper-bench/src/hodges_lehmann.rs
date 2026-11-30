//! Bounded paired Hodges–Lehmann estimation from signed differences.
//!
//! Exact signed-rank coverage requires independent identically distributed,
//! continuous differences symmetric about their population location. The API
//! neither verifies these assumptions nor treats ABBA measurements as proof
//! of them. It does not alter the existing ratio-based regression gate.

use crate::Decision;
use std::fmt;

/// Maximum number of paired differences accepted by this calculation.
pub const MAX_HODGES_LEHMANN_PAIRS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HodgesLehmannError {
    EmptyEvidence,
    TooManyPairs,
    ZeroDifference,
    TiedAbsoluteDifferences,
    TiedWalshAverages,
    AllocationFailed,
}
impl fmt::Display for HodgesLehmannError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Hodges–Lehmann: {self:?}")
    }
}
impl std::error::Error for HodgesLehmannError {}

/// An exact interval whose endpoints are twice the Walsh-average bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignedRankInterval {
    pub lower_times_two: i128,
    pub upper_times_two: i128,
    /// Inclusive signed-rank tail used for each end of the interval.
    pub critical_rank: usize,
    /// Exact nominal signed-rank coverage under the documented assumptions.
    pub covered_outcomes: u64,
    pub total_outcomes: u64,
}

/// The point estimate is four times the median of the Walsh averages, so
/// even-sized medians and half-integer Walsh averages never require rounding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HodgesLehmannEstimate {
    pub estimate_times_four: i128,
    /// None when no finite >=95% interval exists for this sample size.
    pub interval: Option<SignedRankInterval>,
}

/// Why an interval-based paired-difference gate cannot decide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairedDifferenceInconclusive {
    InsufficientPairs,
    IntervalCrossesThreshold,
}

/// The gate preserves its statistical evidence even when inconclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairedDifferenceGate {
    pub decision: Decision,
    pub reason: Option<PairedDifferenceInconclusive>,
    pub estimate: HodgesLehmannEstimate,
}

/// Compare the exact paired-difference interval with a maximum allowed
/// difference, in the same units as `differences`. A candidate-minus-baseline
/// difference above the threshold represents a regression. A missing interval
/// or one crossing the threshold is inconclusive. The caller must establish
/// the estimator's documented sampling assumptions and units; this is not the
/// existing ratio gate and does not perform or authenticate measurements.
pub fn gate_paired_difference(
    differences: &[i64],
    max_difference: i64,
) -> Result<PairedDifferenceGate, HodgesLehmannError> {
    crate::port::gate_paired_difference(differences, max_difference).map(crate::port::hl_gate)
}

/// Estimate the location of a paired-difference distribution and its exact
/// two-sided >=95% signed-rank interval. This bounded fragment rejects zeros,
/// tied absolute differences, and tied Walsh averages rather than applying an
/// untied distribution to ambiguous ranks. `differences` are caller-provided
/// signed observations; no source of measurements or units is inferred.
pub fn hodges_lehmann_paired(
    differences: &[i64],
) -> Result<HodgesLehmannEstimate, HodgesLehmannError> {
    crate::port::hodges_lehmann_paired(differences).map(crate::port::hl_estimate)
}
