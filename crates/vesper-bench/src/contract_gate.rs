//! Exact arithmetic for numerical `@bench` limits over one supplied sample.
//!
//! These are caller-provided values, not authenticated measurement evidence.
//! This module does not instrument allocations, prove vectorization or verify
//! layout configuration. Requested requirements without evidence remain
//! inconclusive; it does not execute benchmarks or attach source attributes.

use crate::contract::BenchContract;
use crate::wire::{PmuField, PmuSample};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unavailable {
    Counter(PmuField),
    InputBytes,
    Operations,
    ZeroInputBytes,
    ZeroOperations,
    AllocationEvidence,
    VectorizationEvidence,
    LayoutEvidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateStatus {
    NotRequested,
    Pass,
    Fail,
    Inconclusive(Unavailable),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overall {
    NotRequested,
    Pass,
    Fail,
    Inconclusive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GateReport {
    pub instructions_per_byte: GateStatus,
    pub l1d_misses_per_op: GateStatus,
    pub zero_alloc: GateStatus,
    pub expect_vectorized: GateStatus,
    pub stabilizer_pages: GateStatus,
    pub overall: Overall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateError {
    /// Public programmatic contracts may contain a scale outside the parser's
    /// supported range. Refuse it even if measurement evidence is unavailable.
    InvalidDecimalScale,
}
impl std::fmt::Display for GateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidDecimalScale => f.write_str("decimal scale exceeds 18"),
        }
    }
}
impl std::error::Error for GateError {}

/// Counts refer to the same caller-defined sample window. `None` is unknown,
/// not zero. The caller is responsible for obtaining and associating values.
#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub input_bytes: Option<u64>,
    pub operations: Option<u64>,
}

/// Evaluate the documented fields against one caller-supplied sample.
/// A known numerical failure wins over inconclusive requirements. Without any
/// requested requirement, the overall status is `NotRequested`, not a pass.
/// `false` boolean flags impose no requirement. `true` requires evidence that
/// this arithmetic-only API cannot supply and therefore remains inconclusive.
pub fn evaluate(
    contract: &BenchContract,
    sample: &PmuSample,
    counts: Counts,
) -> Result<GateReport, GateError> {
    crate::port::gate_evaluate(crate::port::gate_in(contract, sample, counts))
        .map(crate::port::gate_report)
}
