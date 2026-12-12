#![doc = include_str!("../README.md")]
#![deny(unsafe_code)]

pub mod arena;
pub mod bundle;
pub mod capture;
pub mod checkpoint;
pub mod ete;
pub mod ete_flow;
pub mod formatter;
pub mod hwpath;
pub mod ipt;
pub mod ipt_flow;
pub mod lineage;
// The modules the Vesper port (vesper/, the Loom package @vesper/chrono)
// backs forward to it through the generated binding (Rust-exit SH6 lane
// 14 part 7a, #1409); the seed copy builds without cfg(vesper_port).
#[cfg(all(test, vesper_perf))]
mod capture_differential;
#[cfg(vesper_port)]
mod port;
#[cfg(all(test, vesper_port))]
mod port_differential;
pub mod redact;
pub mod replay;
pub mod ring;
pub mod simpulse;
pub mod timeline;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub mod tracked_arena;
pub mod wire;
mod x86;

pub use arena::{ArenaCheckpoint, ArenaDelta, ArenaError, ShardArena};
pub use bundle::{Bundle, BundleError, BundleKey, BundleLimits, RecordedEvent, RecordedSnapshot};
pub use checkpoint::{
    ActivationCheckpoint, AddressPolicy, CheckpointError, CheckpointLimits, JournalEntry,
    ParkPoint, ResumeTag, StackShape,
};
pub use hwpath::{BranchTimeline, EffectAnchor, InstructionPath, PathError, TraceStep};
pub use lineage::{
    HopKind, LineageError, ObligationHop, ObligationId, ObligationLineage, ObligationStatus,
    Provenance,
};
pub use redact::{
    FieldRule, ImageRegion, RedactionEntry, RedactionError, RedactionPolicy, RedactionTarget,
};
pub use replay::{ReplayError, ReplaySession, Replayer, leaked_sessions};
pub use ring::{FlightEvent, FlightRecorder, RecordError, RecorderConfig, SnapshotImage};
pub use timeline::{
    ChronoError, ChronoTimelineIndex, InOutWriteEvent, IngestOrder, OrderingNote, SnapshotEpoch,
};
pub use wire::{ChronoLayouts, EventHeader, TraceCursor};

/// Parts of §31 this crate does not implement or has not exercised; each
/// reports why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    /// Intel PT / CoreSight capture on real hardware (§31.1 item 3). The
    /// decoders (`ipt`, `ipt_flow`, `ete`) and the gated `capture` module
    /// exist; no hardware trace has been captured or decoded.
    HardwareBranchTrace,
    /// Optional kernel facilities vary by host. See `arena::probe_write_tracking`.
    KernelWriteTracking,
    /// `vesper replay` CLI and Lens DAP surfaces (integration B, #136).
    ReplayCli,
    /// Interposition on the native EvidenceVector (r15/x28) by compiled code.
    EvidenceVectorInterposition,
}

impl Unavailable {
    pub const ALL: [Self; 4] = [
        Self::HardwareBranchTrace,
        Self::KernelWriteTracking,
        Self::ReplayCli,
        Self::EvidenceVectorInterposition,
    ];
    pub fn reason(self) -> &'static str {
        match self {
            Self::HardwareBranchTrace => {
                "Intel PT / CoreSight decoding is tested only on independently encoded streams; capture needs an intel_pt, cs_etm or arm_spe PMU, which the development and CI hosts lack"
            }
            Self::KernelWriteTracking => {
                "The portable backend uses mprotect or Windows write watches. Linux async WP needs kernel support and permission. Mach page snapshots require macOS. Probe each host before use."
            }
            Self::ReplayCli => "the vesper replay CLI is integration B (#136)",
            Self::EvidenceVectorInterposition => {
                "compiled code does not call the recorder; embedders record effect outcomes explicitly"
            }
        }
    }
}
