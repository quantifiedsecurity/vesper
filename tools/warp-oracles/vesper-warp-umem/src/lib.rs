//! Vesper Warp UMEM: linear AF_XDP frames, the four-ring model, a
//! deterministic software NIC and frame-conservation accounting (design §35.1
//! item 1, §35.2 `XdpNic`/`UmemFrame`, §35.4 theorem 1, §35.5
//! `XdpUmemAccounting`).
//!
//! What this crate is:
//! * [`XdpDesc`]: the decoded 16-byte `struct xdp_desc`.
//! * [`UmemFrame`] typestate owners ([`RxHarvested`], [`TxStaged`],
//!   [`Submitted`]) and [`InFlightQuicPkt`] leases: non-Clone, `#[must_use]`,
//!   consumed only by [`XdpNic`] calls; dropped owners are detected, counted
//!   and quarantined, never recycled.
//! * [`Ring`]: an SPSC ring with libxdp's cached-index, wrapping-`u32`,
//!   batch reserve/submit/peek/release semantics.
//! * [`Xsk`]: the application-side driver implementing [`XdpNic`], over any
//!   [`XskBackend`]: the [`SoftNic`] model.
//! * [`XdpUmemAccounting`] and [`UmemAuditor`]: exact per-location
//!   conservation, cross-checked chunk by chunk.
//!
//! What it is not: Rust ownership here is host-library discipline, not an
//! implementation of the Vesper source typing rules for `linear`. The
//! software NIC validates the modelled protocol only; it says nothing about
//! NIC zero-copy, DMA isolation or line rate. The live Linux AF_XDP socket is
//! the Vesper package `@vesper/warp-xdp`.

//!
//! # Vesper implementation
//!
//! The rings, the software NIC, the driver, the config validator and the
//! auditor run in the Vesper build of `packages/vesper-warp-umem/src/` through
//! the committed `port/binding.rs`; the wrappers in `src/port/` keep the UMEM
//! bytes (lent to Vesper in place on every call that touches them) and the
//! linear owners with their drop ledger. The `vesper-port` feature is a no-op
//! kept for callers.

#![deny(unsafe_code)]

#[path = "port/accounting.rs"]
mod accounting;
mod config;
#[path = "port/driver.rs"]
mod driver;
mod error;
mod frame;
#[path = "port/ring.rs"]
mod ring;
#[path = "port/soft.rs"]
mod soft;
mod trace;
mod wire;

// Generated and committed, kept outside src/ so formatters never reflow it
// (see tools/warp-oracles/port-harness/src/lib.rs).
#[rustfmt::skip]
#[allow(unsafe_code, missing_docs)]
#[path = "../port/binding.rs"]
mod binding;
#[path = "port/error.rs"]
mod port_error;
pub(crate) use port_error::{AuditError, LocationCounts, PortError, TraceEndpoints, TraceLocation};

/// Live Vesper sequence and box allocations of the Vesper build (for leak
/// tests; the Rust allocator never sees them).
#[doc(hidden)]
pub fn port_live_allocations() -> i64 {
    binding::live_allocations()
}

/// Which implementation this build runs.
pub const IMPLEMENTATION: &str = "vesper";

pub use accounting::{ConservationError, UmemAuditor, XdpUmemAccounting, audit_driver};
pub use config::{
    MAX_FRAME_SIZE, MAX_FRAMES, MAX_RING_SIZE, MIN_FRAME_PAYLOAD, MIN_FRAME_SIZE, UmemConfig,
};
pub use driver::{
    CompletionReport, DriverCensus, DriverLoc, DriverStats, LeaseMark, MAX_PACKET_NUMBER_EXCLUSIVE,
    RetireOutcome, XdpNic, Xsk, XskBackend,
};
pub use error::{DescError, Refused, RingError, RxRejected, UmemError};
pub use frame::{FrameState, InFlightQuicPkt, RxHarvested, Submitted, TxStaged, UmemFrame};
pub use ring::{ConsumerRing, ProducerRing, Ring, pop_one, push_one};
pub use soft::{
    DeliverOutcome, Fault, KernelCensus, SoftNic, SoftNicMode, SoftNicStats, SoftStepReport,
    SoftXsk,
};
pub use trace::{LOCATIONS, Location, Transition, TransitionKind};
pub use wire::XdpDesc;
