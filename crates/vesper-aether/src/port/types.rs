//! The Vesper port's boundary types: the crate's own where they match, and
//! port-only ones the binding converts.

pub(crate) use crate::devices::net::NetStats;
pub(crate) use crate::devices::vsock::{VsockHeader, VsockStats};
pub(crate) use crate::fork::{VmGenId, VmGenIdWire};
pub(crate) use crate::pvh::{BootCpuState, LoadSegment as ImageSegment, SegmentState};
pub(crate) use crate::slot_plan::{KvmHostLimits, PlannedRegion};

/// Rejected VM generation publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VmGenIdFault {
    ZeroId,
    Reused,
    Unmapped,
}

/// Errors returned before a snapshot consumes a sealer or writes guest RAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ForkFault {
    EmptyImage,
    ForkBudget,
    InvalidLayout,
    TicketMismatch,
    AlreadyReseeded,
}

impl From<ForkFault> for crate::fork::ForkError {
    fn from(error: ForkFault) -> Self {
        match error {
            ForkFault::EmptyImage => Self::EmptyImage,
            ForkFault::ForkBudget => Self::Budget,
            ForkFault::InvalidLayout => Self::InvalidLayout,
            ForkFault::TicketMismatch => Self::TicketMismatch,
            ForkFault::AlreadyReseeded => Self::AlreadyReseeded,
        }
    }
}

/// Validated snapshot address ranges used to construct a KVM slot plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SlotSource {
    pub vm_id: u64,
    pub slot: u32,
    pub guest: u64,
    pub host: u64,
    pub len: u64,
    pub shared: bool,
}

/// `PlanError` as the Vesper verifier returns it (counts as u64).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlotError {
    InvalidLimits,
    TooManyRegions {
        count: u64,
        max: u64,
    },
    ZeroSized {
        slot: u32,
    },
    Unaligned {
        slot: u32,
    },
    AddressOverflow {
        slot: u32,
    },
    NullHost {
        slot: u32,
    },
    UnknownFlags {
        slot: u32,
        flags: u32,
    },
    ReadOnlyUnsupported {
        slot: u32,
    },
    DirtyLogReadOnly {
        slot: u32,
    },
    SlotIdOutOfRange {
        slot: u32,
        max: u32,
    },
    GuestAddressTooWide {
        slot: u32,
        bits: u8,
    },
    DuplicateSlot {
        slot: u32,
    },
    GuestOverlap {
        a: u32,
        b: u32,
    },
    HostOverlap {
        a: u32,
        b: u32,
    },
    DuplicateVm {
        vm_id: u64,
    },
    CrossVmHostOverlap {
        vm_a: u64,
        slot_a: u32,
        vm_b: u64,
        slot_b: u32,
    },
    Empty,
    UnknownVm {
        vm_id: u64,
    },
}

impl From<SlotError> for crate::slot_plan::PlanError {
    fn from(e: SlotError) -> Self {
        use crate::slot_plan::PlanError as P;
        let count = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
        match e {
            SlotError::Empty => P::Empty,
            SlotError::UnknownVm { vm_id } => P::UnknownVm { vm_id },
            SlotError::InvalidLimits => P::InvalidLimits,
            SlotError::TooManyRegions { count: c, max } => P::TooManyRegions {
                count: count(c),
                max: count(max),
            },
            SlotError::ZeroSized { slot } => P::ZeroSized { slot },
            SlotError::Unaligned { slot } => P::Unaligned { slot },
            SlotError::AddressOverflow { slot } => P::Overflow { slot },
            SlotError::NullHost { slot } => P::NullHost { slot },
            SlotError::UnknownFlags { slot, flags } => P::UnknownFlags { slot, flags },
            SlotError::ReadOnlyUnsupported { slot } => P::ReadOnlyUnsupported { slot },
            SlotError::DirtyLogReadOnly { slot } => P::DirtyLogReadOnly { slot },
            SlotError::SlotIdOutOfRange { slot, max } => P::SlotIdOutOfRange { slot, max },
            SlotError::GuestAddressTooWide { slot, bits } => P::GuestAddressTooWide { slot, bits },
            SlotError::DuplicateSlot { slot } => P::DuplicateSlot { slot },
            SlotError::GuestOverlap { a, b } => P::GuestOverlap { a, b },
            SlotError::HostOverlap { a, b } => P::HostOverlap { a, b },
            SlotError::DuplicateVm { vm_id } => P::DuplicateVm { vm_id },
            SlotError::CrossVmHostOverlap {
                vm_a,
                slot_a,
                vm_b,
                slot_b,
            } => P::CrossVmHostOverlap {
                vm_a,
                slot_a,
                vm_b,
                slot_b,
            },
        }
    }
}

/// PVH parser and loader errors. Segment indices cross the ABI as u64.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PvhFault {
    Truncated,
    BadMagic,
    NotElf64LittleEndian,
    NotX86_64Executable,
    BadProgramHeaders,
    NoLoadSegment,
    SegmentFileRange { index: u64 },
    SegmentOverflow { index: u64 },
    SegmentOutsideRam { index: u64 },
    SegmentsOverlap { a: u64, b: u64 },
    SegmentOverBootData { index: u64 },
    MalformedNote,
    MissingPvhNote,
    DuplicatePvhNote,
    EntryAbove4G,
    EntryNotExecutable { entry: u32 },
    CmdlineTooLong,
    CmdlineNul,
    TooManyMemmapEntries,
    BootDataOutsideRam,
    Memory { gpa: u64, len: u64 },
}

impl From<PvhFault> for crate::pvh::PvhError {
    fn from(e: PvhFault) -> Self {
        use crate::pvh::PvhError as P;
        // The parser bounds indices by MAX_PHDRS. The loader also accepts
        // segments from a caller-provided Vec.
        let ix = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
        match e {
            PvhFault::Truncated => P::Truncated,
            PvhFault::BadMagic => P::BadMagic,
            PvhFault::NotElf64LittleEndian => P::NotElf64LittleEndian,
            PvhFault::NotX86_64Executable => P::NotX86_64Executable,
            PvhFault::BadProgramHeaders => P::BadProgramHeaders,
            PvhFault::NoLoadSegment => P::NoLoadSegment,
            PvhFault::SegmentFileRange { index } => P::SegmentFileRange { index: ix(index) },
            PvhFault::SegmentOverflow { index } => P::SegmentOverflow { index: ix(index) },
            PvhFault::SegmentOutsideRam { index } => P::SegmentOutsideRam { index: ix(index) },
            PvhFault::SegmentsOverlap { a, b } => P::SegmentsOverlap { a: ix(a), b: ix(b) },
            PvhFault::SegmentOverBootData { index } => P::SegmentOverBootData { index: ix(index) },
            PvhFault::MalformedNote => P::MalformedNote,
            PvhFault::MissingPvhNote => P::MissingPvhNote,
            PvhFault::DuplicatePvhNote => P::DuplicatePvhNote,
            PvhFault::EntryAbove4G => P::EntryAbove4G,
            PvhFault::EntryNotExecutable { entry } => P::EntryNotExecutable { entry },
            PvhFault::CmdlineTooLong => P::CmdlineTooLong,
            PvhFault::CmdlineNul => P::CmdlineNul,
            PvhFault::TooManyMemmapEntries => P::TooManyMemmapEntries,
            PvhFault::BootDataOutsideRam => P::BootDataOutsideRam,
            PvhFault::Memory { gpa, len } => {
                P::Memory(crate::guest_mem::MemError::OutOfBounds { gpa, len })
            }
        }
    }
}

/// `HotSetError` as the Vesper code returns it (the index as u64).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HotFault {
    OutOfRange { index: u64 },
    TooMany,
    BadBatch,
    TruncatedHotSet,
    BadHotSetMagic,
    TrailingBytes,
    NotCanonical,
}

impl From<HotFault> for crate::hotset::HotSetError {
    fn from(e: HotFault) -> Self {
        use crate::hotset::HotSetError as H;
        match e {
            HotFault::OutOfRange { index } => H::OutOfRange {
                index: usize::try_from(index).unwrap_or(usize::MAX),
            },
            HotFault::TooMany => H::TooMany,
            HotFault::BadBatch => H::BadBatch,
            HotFault::TruncatedHotSet => H::Truncated,
            HotFault::BadHotSetMagic => H::BadMagic,
            HotFault::TrailingBytes => H::TrailingBytes,
            HotFault::NotCanonical => H::NotCanonical,
        }
    }
}

/// The `QueueError`s the Vesper packed-ring walk raises.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PackedFault {
    Limit,
    RingOverflow,
    Full,
    NotAvailable,
    IncompleteChain,
    UnsupportedFlags,
    EmptyBuffer,
    ReadAfterWrite,
    UnauthorizedRange,
}

impl From<PackedFault> for crate::virtio::QueueError {
    fn from(e: PackedFault) -> Self {
        use crate::virtio::QueueError as Q;
        match e {
            PackedFault::Limit => Q::Limit,
            PackedFault::RingOverflow => Q::Overflow,
            PackedFault::Full => Q::Full,
            PackedFault::NotAvailable => Q::NotAvailable,
            PackedFault::IncompleteChain => Q::IncompleteChain,
            PackedFault::UnsupportedFlags => Q::UnsupportedFlags,
            PackedFault::EmptyBuffer => Q::EmptyBuffer,
            PackedFault::ReadAfterWrite => Q::ReadAfterWrite,
            PackedFault::UnauthorizedRange => Q::UnauthorizedRange,
        }
    }
}

/// The `QueueError`s the Vesper virtqueue walks raise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VqFault {
    Limit,
    RingOverflow,
    Full,
    IncompleteChain,
    UnsupportedFlags,
    EmptyBuffer,
    ReadAfterWrite,
    UnauthorizedRange,
    InvalidBufferId,
    BufferIdInUse,
    IndirectNotNegotiated,
    IndirectPlacement,
    IndirectNested,
    IndirectTableLength,
    AvailOverrun,
    InvalidNext,
    ChainLoop,
    DescriptorInUse,
}

impl From<VqFault> for crate::virtio::QueueError {
    fn from(e: VqFault) -> Self {
        use crate::virtio::QueueError as Q;
        match e {
            VqFault::Limit => Q::Limit,
            VqFault::RingOverflow => Q::Overflow,
            VqFault::Full => Q::Full,
            VqFault::IncompleteChain => Q::IncompleteChain,
            VqFault::UnsupportedFlags => Q::UnsupportedFlags,
            VqFault::EmptyBuffer => Q::EmptyBuffer,
            VqFault::ReadAfterWrite => Q::ReadAfterWrite,
            VqFault::UnauthorizedRange => Q::UnauthorizedRange,
            VqFault::InvalidBufferId => Q::InvalidBufferId,
            VqFault::BufferIdInUse => Q::BufferIdInUse,
            VqFault::IndirectNotNegotiated => Q::IndirectNotNegotiated,
            VqFault::IndirectPlacement => Q::IndirectPlacement,
            VqFault::IndirectNested => Q::IndirectNested,
            VqFault::IndirectTableLength => Q::IndirectTableLength,
            VqFault::AvailOverrun => Q::AvailOverrun,
            VqFault::InvalidNext => Q::InvalidNext,
            VqFault::ChainLoop => Q::ChainLoop,
            VqFault::DescriptorInUse => Q::DescriptorInUse,
        }
    }
}

/// `SeccompError` as the Vesper seccomp compiler/validator/evaluator returns it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SeccompFault {
    TooLong,
    EmptyProgram,
    JumpOutOfRange { at: u64 },
    BadLoad { at: u64 },
    UnsupportedInstruction { at: u64, code: u16 },
    NoTerminatingReturn,
    FellOff,
}

impl From<SeccompFault> for crate::seccomp::SeccompError {
    fn from(e: SeccompFault) -> Self {
        use crate::seccomp::SeccompError as S;
        let ix = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
        match e {
            SeccompFault::TooLong => S::TooLong,
            SeccompFault::EmptyProgram => S::EmptyProgram,
            SeccompFault::JumpOutOfRange { at } => S::JumpOutOfRange { at: ix(at) },
            SeccompFault::BadLoad { at } => S::BadLoad { at: ix(at) },
            SeccompFault::UnsupportedInstruction { at, code } => {
                S::UnsupportedInstruction { at: ix(at), code }
            }
            SeccompFault::NoTerminatingReturn => S::NoTerminatingReturn,
            SeccompFault::FellOff => S::FellOff,
        }
    }
}

/// `MemError` as the Vesper guest-memory planner/locator returns it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemFault {
    NoRegions,
    MemTooManyRegions,
    EmptyRegion,
    MemUnaligned,
    MemOverflow,
    Overlap,
    TooLarge,
    OutOfBounds { gpa: u64, len: u64 },
}

impl From<MemFault> for crate::guest_mem::MemError {
    fn from(e: MemFault) -> Self {
        use crate::guest_mem::MemError as M;
        match e {
            MemFault::NoRegions => M::NoRegions,
            MemFault::MemTooManyRegions => M::TooManyRegions,
            MemFault::EmptyRegion => M::EmptyRegion,
            MemFault::MemUnaligned => M::Unaligned,
            MemFault::MemOverflow => M::Overflow,
            MemFault::Overlap => M::Overlap,
            MemFault::TooLarge => M::TooLarge,
            MemFault::OutOfBounds { gpa, len } => M::OutOfBounds { gpa, len },
        }
    }
}

/// The Vesper MMIO register file's counters (same fields as the Rust
/// transport's).
pub(crate) use crate::devices::mmio::TransportStats as MmioStats;

/// One queue's registers as the Vesper MMIO register file holds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MmioQueue {
    pub max: u16,
    pub num: u16,
    pub ready: bool,
    pub desc: u64,
    pub driver: u64,
    pub device: u64,
}

/// A Vesper vsock connection as the port's device state holds it (read only
/// through the state's views).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VsockConn {
    pub kind: u16,
    pub connected: bool,
    pub peer_buf_alloc: u32,
    pub peer_fwd_cnt: u32,
    pub tx_cnt: u32,
    pub rx_cnt: u32,
    pub fwd_cnt: u32,
    pub messages: u64,
    pub peer_shutdown: u32,
}

/// `BlockStats` as the Vesper block device keeps it (`per_queue` as eight
/// fields).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BlkStats {
    pub reads: u64,
    pub writes: u64,
    pub flushes: u64,
    pub io_errors: u64,
    pub unsupported: u64,
    pub discards: u64,
    pub write_zeroes: u64,
    pub q0: u64,
    pub q1: u64,
    pub q2: u64,
    pub q3: u64,
    pub q4: u64,
    pub q5: u64,
    pub q6: u64,
    pub q7: u64,
}

use crate::{CasPage, PageMapping, Permission, SlotSnapshot};
use vesper_loom_cas::{Domain, ObjectKind};

impl From<CasPage> for SnapshotBlob {
    fn from(page: CasPage) -> Self {
        let digest = page.object.digest.as_bytes();
        let [a, b, c, d] = digest.as_chunks::<{ size_of::<u64>() }>().0 else {
            unreachable!("BLAKE3 identity has four words")
        };
        Self {
            artifact_blob: page.object.domain == Domain::Artifact
                && page.object.kind == ObjectKind::Blob,
            length: page.object_len,
            offset: page.offset,
            digest0: u64::from_le_bytes(*a),
            digest1: u64::from_le_bytes(*b),
            digest2: u64::from_le_bytes(*c),
            digest3: u64::from_le_bytes(*d),
        }
    }
}

impl From<PageMapping> for SnapshotPage {
    fn from(page: PageMapping) -> Self {
        match page {
            PageMapping::Zero => Self::Zero,
            PageMapping::PrivateCow(page) => Self::PrivateCow(page.into()),
            PageMapping::ReadOnlyCas(page) => Self::ReadOnly(page.into()),
        }
    }
}

impl From<&SlotSnapshot> for SnapshotSlot {
    fn from(entry: &SlotSnapshot) -> Self {
        let s = entry.slot;
        Self {
            vm_id: s.vm_id,
            slot_id: s.slot_id,
            guest: s.guest_start,
            host: s.host_virtual_start,
            length: s.byte_len,
            pages: entry.pages.len() as u64,
            shared: match s.permission {
                Permission::Private => None,
                Permission::ReadOnlyCas {
                    object,
                    object_len,
                    offset,
                } => Some(
                    CasPage {
                        object,
                        object_len,
                        offset,
                    }
                    .into(),
                ),
            },
        }
    }
}

// Bounded snapshot metadata. Every digest word crosses the ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SnapshotFault {
    Budget,
    EmptyLayout,
    EmptyRange,
    Unaligned,
    Overflow,
    DuplicateSlot,
    GuestOverlap,
    HostOverlap,
    IncompleteMappings,
    InvalidIdentity,
    InvalidPageRange,
    PermissionMismatch,
    UnknownFault,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SnapshotBlob {
    pub(crate) artifact_blob: bool,
    pub(crate) length: u64,
    pub(crate) offset: u64,
    pub(crate) digest0: u64,
    pub(crate) digest1: u64,
    pub(crate) digest2: u64,
    pub(crate) digest3: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SnapshotLimits {
    pub(crate) slots: u64,
    pub(crate) pages: u64,
    pub(crate) guest_bytes: u64,
    pub(crate) blob_bytes: u64,
    pub(crate) pair_checks: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SnapshotSlot {
    pub(crate) vm_id: u64,
    pub(crate) slot_id: u32,
    pub(crate) guest: u64,
    pub(crate) host: u64,
    pub(crate) length: u64,
    pub(crate) pages: u64,
    pub(crate) shared: Option<SnapshotBlob>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SnapshotPage {
    Zero,
    PrivateCow(SnapshotBlob),
    ReadOnly(SnapshotBlob),
}

impl From<SnapshotFault> for crate::Error {
    fn from(fault: SnapshotFault) -> Self {
        match fault {
            SnapshotFault::Budget => Self::Budget,
            SnapshotFault::EmptyLayout => Self::EmptyLayout,
            SnapshotFault::EmptyRange => Self::EmptyRange,
            SnapshotFault::Unaligned => Self::Unaligned,
            SnapshotFault::Overflow => Self::Overflow,
            SnapshotFault::DuplicateSlot => Self::DuplicateSlot,
            SnapshotFault::GuestOverlap => Self::GuestOverlap,
            SnapshotFault::HostOverlap => Self::HostOverlap,
            SnapshotFault::IncompleteMappings => Self::IncompleteMappings,
            SnapshotFault::InvalidIdentity => Self::InvalidIdentity,
            SnapshotFault::InvalidPageRange => Self::InvalidPageRange,
            SnapshotFault::PermissionMismatch => Self::PermissionMismatch,
            SnapshotFault::UnknownFault => Self::UnknownFault,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SnapshotQuery {
    SlotId(u32),
    Fault(u64),
}

/// Errors when validating a snapshot hot-set tree child or recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BundleFault {
    UnexpectedEntry,
    UnknownSlot(u32),
    PageCount(u32),
    Oversized,
}
