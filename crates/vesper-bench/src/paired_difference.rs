//! Exact integer conversion of paired measurement totals.
//!
//! This is arithmetic over caller-provided `PairedSample`s. It does not
//! establish measurement provenance, common units, or statistical assumptions.
use crate::PairedSample;
use std::fmt;

/// Maximum sample count for the paired-difference analysis bridge.
pub const MAX_EXACT_DIFFERENCE_SAMPLES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairedDifferenceError {
    EmptyEvidence,
    TooManySamples,
    NonIntegral { index: usize },
    OutOfRange { index: usize },
    AllocationFailed,
}
impl fmt::Display for PairedDifferenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "paired difference: {self:?}")
    }
}
impl std::error::Error for PairedDifferenceError {}

/// Convert each sample into the exact integer candidate-minus-baseline
/// difference per operation, in the totals' common unit. Fractional or
/// out-of-range values are rejected rather than rounded. Returns no partial
/// vector on error; samples are unchanged. The caller must establish that all
/// totals share a unit and that any downstream inference's assumptions hold.
/// This does not run or change the existing ratio-based regression gate.
pub fn exact_paired_differences(
    samples: &[PairedSample],
) -> Result<Vec<i64>, PairedDifferenceError> {
    crate::port::exact_paired_differences(&crate::port::samples(samples))
}
