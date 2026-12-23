//! Executing host benchmark harness, not a compiler/PMU integration. Actual
//! `std::time::Instant` elapsed nanoseconds (units, not a clock resolution or
//! accuracy guarantee) include loop/callback/black_box
//! overhead. Inputs and output capacity are prepared before timing; teardown
//! and disposal run afterward. No zero-allocation/spill, cycle, precision or
//! scheduler-isolation claim is made.
//!
//! The crate is the callback runner that Rust crates measure with. The clock
//! and the run loop are Rust; the configuration check, the epoch fold and the
//! median-ratio analysis are the Vesper package `@vesper/bench` in
//! `packages/vesper-bench`, linked through `port/runner/`. Vesper programs use that package directly, with
//! `@vesper/bench-layout` for layout randomization and `@vesper/bench-causal`
//! for causal profiling.
// The port is linked through the generated binding, which calls the C ABI.
#![deny(unsafe_code)]
mod execution;
mod statistics;
pub use execution::*;
pub use statistics::*;

// Generated and committed, but kept outside src/ so formatters, which
// check every file under src/, never reflow it (see the porting recipe).
#[allow(unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod port_binding;
mod port;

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
