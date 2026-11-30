//! Exact bounded paired signed-rank inference.
//!
//! The null interpretation requires independent, equiprobable signs
//! conditional on the nonzero magnitudes and zero pattern. No measurement
//! provenance, confidence interval, or regression-gate decision is inferred.

use crate::PairedSample;
use std::fmt;

/// Maximum number of paired differences, including zeros, accepted at once.
pub const MAX_SIGNED_RANK_PAIRS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignedRankError {
    EmptyEvidence,
    TooManyPairs,
    NoNonzeroDifferences,
}
impl fmt::Display for SignedRankError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "signed-rank: {self:?}")
    }
}
impl std::error::Error for SignedRankError {}

/// Exact sign-randomization result; doubled ranks represent midranks exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignedRankProbability {
    pub nonzero_pairs: usize,
    pub discarded_zero_pairs: usize,
    pub tied_magnitude_groups: usize,
    pub twice_w_positive: u64,
    /// Twice the smaller inclusive tail, capped at one, as an unreduced fraction.
    pub numerator: u64,
    pub denominator: u64,
}

/// Exact two-sided Wilcoxon signed-rank permutation probability for caller-
/// supplied paired differences. Zeros are discarded (the Wilcoxon convention),
/// and tied absolute differences receive doubled midranks. All scratch storage
/// and work are bounded; no allocation or floating-point rounding is used.
///
/// The null interpretation assumes independent, equiprobable signs conditional
/// on the observed nonzero magnitudes and zero pattern. Paired ABBA measurements
/// do not automatically establish those assumptions. This function does not
/// produce a confidence interval or change the existing regression gate.
pub fn signed_rank_exact(differences: &[i64]) -> Result<SignedRankProbability, SignedRankError> {
    crate::port::signed_rank_exact(differences)
}

/// Exact signed-rank probability for per-operation candidate-minus-baseline
/// differences in existing paired samples. Fractional magnitudes are compared
/// as rational values using u128 cross-products; no conversion or rounding is
/// required. Zero differences are discarded, and equal fractions share ranks.
/// The caller must establish common units, provenance, and the conditional
/// sign assumptions documented for [`signed_rank_exact`]. This does not change
/// the existing ratio-based regression gate or produce a confidence interval.
pub fn signed_rank_exact_paired_samples(
    samples: &[PairedSample],
) -> Result<SignedRankProbability, SignedRankError> {
    crate::port::signed_rank_exact_paired_samples(&crate::port::samples(samples))
}
