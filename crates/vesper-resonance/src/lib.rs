//! Vesper Resonance (design §32): host-library slice of hard-realtime DSP and
//! control loops.
//!
//! What this crate implements:
//!
//! * [`confine`]: the §32.5 realtime confinement verifier. A `@realtime` root
//!   may not *transitively* reach a forbidden effect (allocation, blocking
//!   locks, blocking syscalls, async, I/O, unwinding, ...), an unknown or
//!   unresolved indirect callee, a loop the policy does not bound, recursion,
//!   or a worst-case stack depth over its budget. It is a reachability
//!   analysis over declared effects, not a callee-name allowlist.
//! * `clif` (feature `clif-call-graph`): builds the same [`confine::CallGraph`] from real Cranelift
//!   `ir::Function`s (calls, indirect calls, loops, stack slots) plus a
//!   symbol-effect table, so integration can run the verifier on emitted code.
//! * [`pdc`]: the delay-compensated DAG compiler (topological schedule,
//!   automatic compensation delay lines, explicit delayed feedback edges,
//!   buffer liveness reuse) and an allocation-free block executor.
//! * [`spsc`]: wait-free SPSC handoff built on the `rtrb` ring:
//!   [`spsc::RtRetirementSink`] / [`spsc::RtJanitor`] retire values off the
//!   realtime thread, [`spsc::RtMailbox`] swaps in new state.
//! * [`lease`]: the linear [`lease::RtBufferLease`] output lease.
//! * [`events`]: the 16-byte `RtParamEventWire` codec and sample-accurate
//!   block splitting with parameter ramps.
//! * [`kernels`]: the §32.3 state-variable-filter voice bank, the realtime
//!   quantum and a 1 kHz PID torque controller.
//! * [`simd`]: `std::arch` SIMD paths (SSE2, AVX, NEON) for the 16-lane SVF
//!   tile, bit-identical to the scalar reference.
//! * [`slab`]: the TiledSeq-style slab that packs every graph block buffer
//!   into one 64-byte-aligned allocation.
//! * [`denorm`]: the `ConstDenorm` scope (x86_64 MXCSR FTZ|DAZ, AArch64 FPCR
//!   FZ). It and [`simd`] are the only modules allowed to use `unsafe`
//!   (control-register asm; vector loads/stores and the AVX call).
//!
//! Linear owners (`RtBufferLease`) are non-Clone, non-Copy `#[must_use]`
//! values whose only exits are consuming calls; a dropped one is counted as a
//! leak by its auditor. That is host-library discipline enforced by Rust
//! ownership; it is **not** an implementation of Vesper's source typing rules
//! for `linear` or `eff [Realtime]`.

#![deny(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "clif-call-graph")]
pub mod clif;
pub mod confine;
pub mod denorm;
pub mod events;
pub mod kernels;
pub mod lease;
pub mod pdc;
pub mod simd;
pub mod slab;
pub mod spsc;

// Generated and committed, but kept outside src/ so formatters, which check
// every file under src/, never reflow it (see the porting recipe).
#[cfg(vesper_port)]
#[allow(unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod port_binding;
#[cfg(vesper_port)]
mod port;

/// Which build this is: `"vesper"` for the port-backed package
/// `vesper-resonance`, `"rust"` for the Rust seed copy `vesper-resonance-seed`
/// that the compiler links.
pub const IMPLEMENTATION: &str = if cfg!(vesper_port) { "vesper" } else { "rust" };

/// One verifier diagnostic (wave-five shared vocabulary).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifierFinding {
    /// Function the finding is reported against (the realtime root's callee
    /// where the problem is, or the root itself).
    pub function: String,
    /// Cranelift instruction index (layout order) when there is one.
    pub inst: Option<u32>,
    /// Stable rule identifier, e.g. `rt-forbidden-effect`.
    pub rule: &'static str,
    /// Human-readable explanation, including the call path from the root.
    pub message: String,
}
