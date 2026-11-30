//! Executing host benchmark harness, not a compiler/PMU integration. Actual
//! `std::time::Instant` elapsed nanoseconds (units, not a clock resolution or
//! accuracy guarantee) include loop/callback/black_box
//! overhead. Inputs and output capacity are prepared before timing; teardown
//! and disposal run afterward. No zero-allocation/spill, cycle, precision or
//! scheduler-isolation claim is made.
//!
//! [`layout`] randomizes heap offsets, stack padding and (through a process
//! driver) environment size per paired run and tests whether a difference
//! survives; it does not relocate machine code. [`causal`] is a Coz-style
//! virtual-speedup profiler for instrumented host threads. [`wire`] is the
//! 64-byte padding-free `PmuSampleWire` record with explicit availability.
//!
//! This package links the Vesper port in `vesper/` in every build (port wave
//! P3a lane 5, #1040): the statistics, contracts, wire format and the pure
//! folds of the drivers forward to it. The clock, the callback run loop,
//! layout shims and the causal profiler's threads stay Rust. The Rust build
//! of the same API is the frozen seed copy (`seed/`, `vesper-bench-seed`),
//! which the compiler links and the differential tests compare against.
// The port is linked through the generated binding, which calls the C ABI.
#![deny(unsafe_code)]
mod arithmetic;
pub mod causal;
pub mod contract;
pub mod contract_gate;
mod execution;
mod hodges_lehmann;
pub mod layout;
mod signed_rank;

mod paired_difference;
mod signed_rank_confidence;
mod statistics;
mod walsh;
pub mod wire;
pub use arithmetic::*;
pub use execution::*;
pub use signed_rank::*;

pub use paired_difference::*;
pub use signed_rank_confidence::*;

pub use hodges_lehmann::*;
pub use statistics::*;
pub use walsh::*;

// Generated and committed, but kept outside src/ so formatters, which
// check every file under src/, never reflow it (see the porting recipe).
#[allow(unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod port_binding;
mod port;

/// Which build this is: `"vesper"` for the port-backed package `vesper-bench`,
/// `"rust"` for the seed copy `vesper-bench-seed` that the compiler links.
pub const IMPLEMENTATION: &str = "vesper";

/// Live sequence allocations of the Vesper port (for leak tests).
#[doc(hidden)]
pub fn port_live_allocations() -> i64 {
    port_binding::live_allocations()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidConfig(&'static str),
    Limit(&'static str),
    ArithmeticOverflow,
    AllocationFailed,
    ClockOverflow,
    ZeroDuration,
    EmptyEvidence,
    NonPositiveEvidence,
    InvalidThreshold,
    InvalidCounterWidth,
    CounterValueOutOfRange,
    TiedObservations,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceRequirement {
    HardwareCycles,
    RetiredInstructions,
    L1DataMisses,
    LlcMisses,
    BranchMispredicts,
    SimdVectorOperations,
    TmaBackendSlots,
    ZeroAllocation,
    Vectorization,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnavailableReason {
    NoPmuProvider,
    NoAllocationInstrumentation,
    NoCompilerVectorizationEvidence,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnavailableEvidence {
    pub requirement: EvidenceRequirement,
    pub reason: UnavailableReason,
}
/// This backend has no hardware/static evidence provider. A requirement remains
/// inconclusive; caller assertions and wall time never authorize it to pass.
pub fn unavailable_evidence(requirement: EvidenceRequirement) -> UnavailableEvidence {
    port::unavailable_evidence(requirement)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvidenceGate {
    pub decision: Decision,
    pub unavailable: UnavailableEvidence,
}
pub fn evaluate_evidence_requirement(requirement: EvidenceRequirement) -> EvidenceGate {
    port::evaluate_evidence_requirement(requirement)
}
