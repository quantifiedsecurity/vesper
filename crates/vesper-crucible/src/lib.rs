#![cfg_attr(not(vesper_port), forbid(unsafe_code))]
#![cfg_attr(vesper_port, deny(unsafe_code))]
//! Vesper Crucible (design §29, excluding §29.3 `vesper migrate`).
//!
//! * [`ChoiceTape`] / [`Source`]: one monotone 64-bit choice tape drives both
//!   structured input generation and SimPulse scheduling decisions; saved
//!   tapes replay deterministically.
//! * [`shrink`]: the shortlex tape reducer. It re-runs the unmodified
//!   property and keeps only valid, still-failing, strictly `(len, sum)`-
//!   smaller tapes, so generators that only build legal protocol sequences
//!   stay legal while shrinking, with no type-specific shrinkers.
//!   `lean/CrucibleShrink.lean` proves the order well-founded and the
//!   modelled loop terminating.
//! * [`fuzz`]: coverage-guided fuzzing fed by the [`Probe`] API, with a
//!   bounded comparison-operand (input-to-state) solver step.
//! * [`run_fibers`]: concolic SimPulse schedule exploration on the real
//!   `vesper-simpulse` simulator.
//! * [`explore_random`], [`explore_exhaustive`], [`explore_dpor`]: schedule
//!   exploration of [`SimFiber`] step machines that drive SimPulse timers,
//!   scheduled I/O and externally delivered I/O completions; DPOR is
//!   persistent-set DPOR with sleep sets over declared footprints. Both take
//!   a preemption bound, [`explore_cached`] adds state caching, fibers can
//!   spawn fibers and request cancellation, and the explorer chooses
//!   external I/O results from declared [`IoChoices`] sets.
//!   `lean/CrucibleDpor.lean` proves trace coverage in a model of sleep sets
//!   and backtracking under a sufficient persistence condition.
//! * [`VirtualArena`]: a 64 KiB `vesper-alloc` region reset per execution,
//!   with [`ArbitraryIn`] generators; warmed-up executions do not allocate.
//! * [`refute`]: counterexample search for a predicate with a minimal
//!   deterministic reproduction.
//!
//! Scope and honesty notes: Cranelift edge/comparison instrumentation of
//! Vesper source, MPK differential shadowing, the `vesper fuzz` / `vesper
//! verify --refute` CLI, and the source-level `FuzzSource` linear effect are
//! not implemented here. The solver is bounded operand replacement, not SMT.
//! Rust ownership in this crate is not evidence that Vesper's source typing
//! rules (Theorem 2's obligation validity) are implemented.

// The Rust build is the default: the seed package (seed/) and every
// dependent use it. The package `vesper-crucible` is the port-backed build,
// whose build script links the Vesper port in vesper/ and sets
// cfg(vesper_port); see "Crates the compiler links" in
// docs/maintenance/porting-a-crate.md and docs/parallel-results/port-p1-crucible.md.
#[cfg(vesper_port)]
#[allow(clippy::all, dead_code, unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod binding;

/// Which build this is: `"vesper"` for the port, `"rust"` for the seed.
pub const IMPLEMENTATION: &str = if cfg!(vesper_port) { "vesper" } else { "rust" };

/// Sequences the Vesper library holds now (leak tests only).
#[cfg(vesper_port)]
#[doc(hidden)]
pub fn port_live_allocations() -> i64 {
    binding::live_allocations()
}

#[cfg(not(vesper_port))]
#[path = "../seed/src/engine/mod.rs"]
mod engine;

mod arena;
mod dpor;
mod exec;
mod explore;
mod fuzz;
mod refute;
mod rng;
mod shrink;
mod sim;
mod source;
mod tape;

pub use arena::{
    ARBITRARY_IN_MAX_LEN, ARENA_LINEAR_LEAK_KIND, ArbitraryIn, ArenaSetupError, ArenaStats,
    VIRTUAL_ARENA_BYTES, VIRTUAL_ARENA_MAX_ALLOCATIONS, VirtualArena, draw_region_bytes,
    draw_region_vec,
};
pub use dpor::{Exploration, Outcome, Search, explore_cached, explore_dpor, explore_exhaustive};
pub use exec::{PANIC_KIND, Verdict};
#[cfg(vesper_port)]
pub use explore::run_workers;
pub use explore::{
    Access, EXPLORE_KIND, ExploreConfig, ExploreError, Footprint, IoChoices, IoChoicesError,
    IoRequest, MAX_IO_CHOICES, ObjId, Proc, SimFiber, SimStep, SimTrace, StepCx, Wake,
    explore_random, format_schedule, replay_schedule,
};
pub use fuzz::{Counterexample, FuzzConfig, FuzzReport, NONDETERMINISTIC_KIND, Strategy, fuzz};
pub use refute::{REFUTED_KIND, Refutation, refute};
pub use rng::SplitMix64;
pub use shrink::{DoesNotFail, ShrinkConfig, ShrinkStats, Shrunk, replay, shrink};
pub use sim::{Fiber, FiberStep, SimConfig, SimRun, replay_fibers, run_fibers};
pub use source::{
    Arbitrary, CmpKind, CmpOperands, CmpRecord, DEFAULT_MAX_DRAWS, DrawKind, Failure, Invalid,
    MAX_CMP_BYTES, MAX_CMP_RECORDS, Probe, PropError, Source, check,
};
pub use tape::{ChoiceTape, MAX_TAPE_LEN, ShrinkKey, TAPE_HEADER, TapeError};
pub use vesper_alloc::{Region, RegionBytes, RegionVec};
pub use vesper_simpulse::{IoResult, Journal, WakeReason};
