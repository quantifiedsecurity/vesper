//! Exact bounded Walsh pseudomedians for paired integer differences.
use std::fmt;

pub const MAX_WALSH_PAIRS: usize = 32;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalshEstimateError {
    EmptyEvidence,
    TooManyPairs,
}
impl fmt::Display for WalshEstimateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Walsh estimate: {self:?}")
    }
}
impl std::error::Error for WalshEstimateError {}

/// Four times the median Walsh average, with no rounding even when both the
/// average and the median fall between integers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalshEstimate {
    pub pairs: usize,
    pub walsh_averages: usize,
    pub estimate_times_four: i128,
}

/// Compute the Hodges–Lehmann point estimate from caller-supplied paired
/// differences, including zeros and ties with their full multiplicity. This
/// bounded calculation allocates no heap storage. It supplies no confidence
/// interval, gate decision, or evidence of measurement provenance.
pub fn walsh_pseudomedian(differences: &[i64]) -> Result<WalshEstimate, WalshEstimateError> {
    crate::port::walsh_pseudomedian(differences).map(crate::port::walsh)
}
