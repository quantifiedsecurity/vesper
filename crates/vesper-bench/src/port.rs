//! The Rust side of the boundary with `port/runner/`, the Vesper library the
//! callback runner calls: the records that cross it and the conversions to the
//! crate's public types. The generated binding (`port/binding.rs`) names the
//! records as `crate::port::vesper__bench__*`, after their `@vesper/bench`
//! declarations.
//!
//! Vesper has no `i128`, so 128-bit values cross as `W` word pairs, and the
//! crate's `&'static str` error messages cross as codes (`LIMITS`,
//! `CONFIG_MESSAGES`).
use crate::{Analysis, BasisPointBounds, Error, InconclusiveReason, MedianInterval, PairedSample};

pub use self::{
    AnalysisOut as vesper__bench__AnalysisOut, BpBounds as vesper__bench__BpBounds,
    PortError as vesper__bench__PortError, Sample as vesper__bench__Sample, W as vesper__bench__W,
};
pub use crate::Decision as vesper__bench__Decision;
pub use crate::port_binding::{
    analyze_pairs, fold_epoch, layout_offset_bytes, paired_sample_new, regression_bp_bounds,
    validate_config,
};

/// A 128-bit two's-complement value as (high, low) words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct W {
    pub hi: u64,
    pub lo: u64,
}
impl W {
    pub fn signed(self) -> i128 {
        (((self.hi as u128) << 64) | self.lo as u128) as i128
    }
    pub fn unsigned(self) -> u128 {
        ((self.hi as u128) << 64) | self.lo as u128
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BpBounds {
    pub floor: W,
    pub ceil: W,
}
pub fn bp_bounds(b: BpBounds) -> BasisPointBounds {
    BasisPointBounds {
        floor: b.floor.signed(),
        ceil: b.ceil.signed(),
    }
}

/// `PairedSample`, whose fields are private.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub baseline: u64,
    pub candidate: u64,
    pub operations: u64,
}
pub fn sample(s: PairedSample) -> Sample {
    Sample {
        baseline: s.baseline_total(),
        candidate: s.candidate_total(),
        operations: s.operations_per_arm(),
    }
}
pub fn samples(s: &[PairedSample]) -> Vec<Sample> {
    s.iter().map(|&s| sample(s)).collect()
}
/// A sample the port validated (every total and the count are nonzero).
pub fn paired(s: Sample) -> PairedSample {
    PairedSample::from_validated(s.baseline, s.candidate, s.operations)
}

/// The crate's [`Error`] with each message as a code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortError {
    InvalidConfig { code: u64 },
    Limit { code: u64 },
    ArithmeticOverflow,
    OutOfMemory,
    ClockOverflow,
    ZeroDuration,
    EmptyEvidence,
    NonPositiveEvidence,
    InvalidThreshold,
    InvalidCounterWidth,
    CounterValueOutOfRange,
    TiedObservations,
}

/// `Error::Limit` messages by code (`Limit` in packages/vesper-bench/src/stats.ves).
const LIMITS: [&str; 6] = [
    "rank sample size",
    "exact rank sample size",
    "epochs",
    "layouts",
    "body calls",
    "elapsed run budget",
];
/// `Error::InvalidConfig` messages by code (`ConfigCode` in packages/vesper-bench/src/plan.ves).
const CONFIG_MESSAGES: [&str; 11] = [
    "epochs must be 1..=64",
    "warmup epochs exceed 64",
    "operations must be 1..=65536",
    "total call budget must be 1..=10000000",
    "elapsed budget must be 1ns..=600s",
    "causal names must be 1..=64",
    "causal names must be unique and nonempty",
    "speedups must be 1..=21 values in 1..=100",
    "repetitions must be 1..=15",
    "page offset must be below 4096",
    "layouts must be 1..=64",
];
pub fn error(e: PortError) -> Error {
    match e {
        PortError::InvalidConfig { code } => Error::InvalidConfig(CONFIG_MESSAGES[code as usize]),
        PortError::Limit { code } => Error::Limit(LIMITS[code as usize]),
        PortError::ArithmeticOverflow => Error::ArithmeticOverflow,
        PortError::OutOfMemory => Error::AllocationFailed,
        PortError::ClockOverflow => Error::ClockOverflow,
        PortError::ZeroDuration => Error::ZeroDuration,
        PortError::EmptyEvidence => Error::EmptyEvidence,
        PortError::NonPositiveEvidence => Error::NonPositiveEvidence,
        PortError::InvalidThreshold => Error::InvalidThreshold,
        PortError::InvalidCounterWidth => Error::InvalidCounterWidth,
        PortError::CounterValueOutOfRange => Error::CounterValueOutOfRange,
        PortError::TiedObservations => Error::TiedObservations,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnalysisOut {
    pub decision: crate::Decision,
    pub reason: u64,
    pub median_lower: Sample,
    pub median_upper: Sample,
    pub has_interval: bool,
    pub lower: Sample,
    pub upper: Sample,
    pub lower_rank: usize,
    pub upper_rank: usize,
    pub covered_outcomes: W,
    pub total_outcomes: W,
}
pub fn analysis(a: AnalysisOut) -> Analysis {
    Analysis {
        decision: a.decision,
        reason: match a.reason {
            0 => None,
            1 => Some(InconclusiveReason::InsufficientEpochs),
            _ => Some(InconclusiveReason::IntervalCrossesThreshold),
        },
        median_lower: paired(a.median_lower),
        median_upper: paired(a.median_upper),
        interval: a.has_interval.then(|| MedianInterval {
            lower: paired(a.lower),
            upper: paired(a.upper),
            lower_rank: a.lower_rank,
            upper_rank: a.upper_rank,
            covered_outcomes: a.covered_outcomes.unsigned(),
            total_outcomes: a.total_outcomes.unsigned(),
        }),
    }
}
