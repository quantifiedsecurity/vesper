//! Bounded confidence-set inversion of an exact paired signed-rank test.
//!
//! At the true location, the coverage interpretation requires independent,
//! equiprobable signs conditional on the centered nonzero magnitudes and zero
//! pattern. This API does not establish those assumptions or measurement
//! provenance, and is separate from the benchmark regression gate.
use crate::{Decision, PairedSample};
use std::{cmp::Ordering, fmt};

/// The inversion visits at most 1057 open intervals and breakpoint atoms.
pub const MAX_SIGNED_RANK_CONFIDENCE_PAIRS: usize = 32;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignedRankConfidenceError {
    EmptyEvidence,
    TooManyPairs,
    AllocationFailed,
}
impl fmt::Display for SignedRankConfidenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "signed-rank confidence: {self:?}")
    }
}
impl std::error::Error for SignedRankConfidenceError {}

/// One connected portion of the confidence set. Finite endpoints are twice
/// the location, so integer and half-integer bounds are exact. A `None` lower
/// or upper endpoint is unbounded; unbounded endpoints are never inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignedRankConfidenceSegment {
    pub lower_times_two: Option<i128>,
    pub lower_inclusive: bool,
    pub upper_times_two: Option<i128>,
    pub upper_inclusive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairedSampleConfidenceError {
    EmptyEvidence,
    TooManySamples,
    OperationsMismatch { index: usize },
    DifferenceOutOfRange { index: usize },
    Inversion(SignedRankConfidenceError),
}
impl fmt::Display for PairedSampleConfidenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "paired sample confidence: {self:?}")
    }
}
impl std::error::Error for PairedSampleConfidenceError {}

/// Confidence-set endpoints are stored in twice-total-difference units.
/// Divide each finite endpoint by `2 * operations_per_arm` to obtain the exact
/// per-operation location; neither component is rounded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairedSampleConfidenceSet {
    operations_per_arm: u64,
    segments: Vec<SignedRankConfidenceSegment>,
}
impl PairedSampleConfidenceSet {
    pub fn operations_per_arm(&self) -> u64 {
        self.operations_per_arm
    }
    pub fn segments(&self) -> &[SignedRankConfidenceSegment] {
        &self.segments
    }
    pub fn endpoint_denominator(&self) -> u128 {
        2 * u128::from(self.operations_per_arm)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairedSampleGateInconclusive {
    EmptyConfidenceSet,
    ThresholdNotSeparated,
}

/// A decision and its complete exact per-operation confidence evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairedSampleConfidenceGate {
    pub decision: Decision,
    pub reason: Option<PairedSampleGateInconclusive>,
    pub confidence: PairedSampleConfidenceSet,
}

/// Compare an exact paired-sample confidence set against a maximum allowed
/// candidate-minus-baseline difference per operation, in the samples' common
/// unit. The entire set must be at or below the threshold to pass, or strictly
/// above it to report regression. Empty or nonseparating sets are inconclusive.
/// This inherits [`paired_samples_confidence_set`]'s restrictions and
/// assumptions, and does not change the existing ratio gate.
pub fn gate_paired_sample_confidence(
    samples: &[PairedSample],
    max_difference: i64,
) -> Result<PairedSampleConfidenceGate, PairedSampleConfidenceError> {
    let confidence = paired_samples_confidence_set(samples)?;
    let (decision, reason) = classify_paired_sample_set(
        confidence.segments(),
        confidence.operations_per_arm(),
        max_difference,
    );
    Ok(PairedSampleConfidenceGate {
        decision,
        reason,
        confidence,
    })
}

// The confidence builder returns ordered, nonempty segments and a positive
// common operation count. The full threshold product can exceed i128, so it
// is compared as a sign and u128 magnitude rather than rounded or saturated.
#[doc(hidden)]
pub fn compare_paired_endpoint(endpoint: i128, operations: u64, max_difference: i64) -> Ordering {
    crate::port::compare_endpoint(
        (endpoint as u128 >> 64) as u64,
        endpoint as u64,
        operations,
        max_difference,
    )
    .cmp(&0)
}

#[doc(hidden)]
pub fn classify_paired_sample_set(
    segments: &[SignedRankConfidenceSegment],
    operations: u64,
    max_difference: i64,
) -> (Decision, Option<PairedSampleGateInconclusive>) {
    crate::port::gate_outcome(
        crate::port::classify_samples(
            &crate::port::segments_in(segments),
            operations,
            max_difference,
        ),
        PairedSampleGateInconclusive::EmptyConfidenceSet,
        PairedSampleGateInconclusive::ThresholdNotSeparated,
    )
}

/// Build an exact per-operation confidence set from paired totals with the same
/// operation count. The common positive denominator preserves all signed-rank
/// orderings, ties and fractional endpoints. A difference outside i64 or a
/// differing operation count is rejected; no samples are silently discarded.
/// Callers must establish common units, measurement provenance, and the
/// conditional-sign assumptions of [`signed_rank_confidence_set`]. This does
/// not change the existing ratio gate.
pub fn paired_samples_confidence_set(
    samples: &[PairedSample],
) -> Result<PairedSampleConfidenceSet, PairedSampleConfidenceError> {
    crate::port::paired_samples_confidence_set(&crate::port::samples(samples))
        .map(|segments| PairedSampleConfidenceSet {
            operations_per_arm: samples[0].operations_per_arm(),
            segments: crate::port::segments_out(segments),
        })
        .map_err(crate::port::paired_conf_error)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignedRankGateInconclusive {
    EmptyConfidenceSet,
    ThresholdNotSeparated,
}

/// The complete confidence set is retained as evidence for every decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedRankConfidenceGate {
    pub decision: Decision,
    pub reason: Option<SignedRankGateInconclusive>,
    pub segments: Vec<SignedRankConfidenceSegment>,
}

/// Classify a candidate-minus-baseline difference against a maximum allowed
/// difference in the same units. Pass requires every retained location to be
/// at or below the threshold; regression requires every retained location to
/// be strictly above it. Empty and nonseparating sets are inconclusive.
/// This inherits the confidence set's assumptions and does not establish
/// measurement provenance or change the existing ratio gate.
pub fn gate_signed_rank_confidence(
    differences: &[i64],
    max_difference: i64,
) -> Result<SignedRankConfidenceGate, SignedRankConfidenceError> {
    let segments = signed_rank_confidence_set(differences)?;
    let (decision, reason) = classify_signed_rank_set(&segments, max_difference);
    Ok(SignedRankConfidenceGate {
        decision,
        reason,
        segments,
    })
}

// `signed_rank_confidence_set` returns ordered disjoint nonempty segments.
#[doc(hidden)]
pub fn classify_signed_rank_set(
    segments: &[SignedRankConfidenceSegment],
    max_difference: i64,
) -> (Decision, Option<SignedRankGateInconclusive>) {
    crate::port::gate_outcome(
        crate::port::classify_differences(&crate::port::segments_in(segments), max_difference),
        SignedRankGateInconclusive::EmptyConfidenceSet,
        SignedRankGateInconclusive::ThresholdNotSeparated,
    )
}

/// Exact non-rejection set for a two-sided 5% Wilcoxon signed-rank test,
/// returned as ordered, disjoint connected segments. Zeros are discarded and
/// tied absolute differences receive midranks. At a candidate location where
/// every centered difference is zero, the test does not reject.
///
/// The result covers the true location with probability at least 95% only
/// under the conditional independent-equiprobable-sign assumption described
/// at module level. This is not a claim about ABBA measurement provenance, a
/// rounded estimate, or the existing benchmark regression gate. Each input
/// is a caller-provided signed integer paired difference in a common unit.
pub fn signed_rank_confidence_set(
    differences: &[i64],
) -> Result<Vec<SignedRankConfidenceSegment>, SignedRankConfidenceError> {
    crate::port::signed_rank_confidence_set(differences).map(crate::port::segments_out)
}
