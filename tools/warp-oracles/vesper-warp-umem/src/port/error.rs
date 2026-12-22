//! The port's error types: `UmemError` and `ConservationError` without their
//! `&'static str` payloads, which do not cross the Vesper boundary, and their
//! conversions to the crate's errors.

use crate::accounting::ConservationError;
use crate::config::{
    BACKEND_GEOMETRY_MESSAGE, FILL_RING_MESSAGE, FRAME_COUNT_MESSAGE, FRAME_SIZE_MESSAGE,
    HEADROOM_MESSAGE, RING_SIZE_MESSAGE, UMEM_OVERFLOW_MESSAGE,
};
use crate::driver::DriverLoc;
use crate::error::{RingError, UmemError};
use crate::trace::{FREE_LIST_SIDE, KERNEL_RX_SIDE, KERNEL_TX_SIDE, LOCATIONS, Location};

/// `UmemError` with `InvalidUmemConfig` as a message code ([`config_message`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortError {
    InvalidUmemConfig(u32),
    WrongLocation {
        chunk: u32,
    },
    TxRingFull,
    NoFreeFrame,
    LengthOutOfFrame {
        offset: u32,
        len: u32,
        frame_size: u32,
    },
    HeadroomOverlap {
        offset: u32,
        headroom: u32,
    },
    TxPacketNumberOutOfRange {
        pn: u64,
    },
    Ring(RingError),
}

/// `XdpUmemAccounting::counts` as a struct, in `Location` order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocationCounts {
    pub free: u32,
    pub fill: u32,
    pub nic_rx: u32,
    pub rx: u32,
    pub app_rx: u32,
    pub app_tx: u32,
    pub tx: u32,
    pub nic_tx: u32,
    pub comp: u32,
    pub in_flight: u32,
    pub leaked: u32,
}

/// `ConservationError` with the side and the device location as codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditError {
    TotalMismatch {
        expected: u32,
        actual: u64,
    },
    Leaked {
        count: u32,
        first_chunk: Option<u32>,
    },
    SideMismatch {
        side: u32,
        driver: u32,
        device: u32,
    },
    DuplicateChunk {
        chunk: u32,
    },
    MissingChunk {
        chunk: u32,
    },
    Misplaced {
        chunk: u32,
        device: u32,
        driver: DriverLoc,
    },
}

/// Port wire enum for `Location` (prefixed variants avoid Vesper's shared
/// package-wide variant namespace).
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceLocation {
    LocFree,
    LocFillRing,
    LocNicRx,
    LocRxRing,
    LocAppRx,
    LocAppTx,
    LocTxRing,
    LocNicTx,
    LocCompletionRing,
    LocInFlight,
    LocLeaked,
}

/// Source and destination locations returned by `binding::transition_endpoints`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceEndpoints {
    pub from: TraceLocation,
    pub to: TraceLocation,
}

impl From<Location> for TraceLocation {
    fn from(loc: Location) -> Self {
        match loc {
            Location::Free => Self::LocFree,
            Location::FillRing => Self::LocFillRing,
            Location::NicRx => Self::LocNicRx,
            Location::RxRing => Self::LocRxRing,
            Location::AppRx => Self::LocAppRx,
            Location::AppTx => Self::LocAppTx,
            Location::TxRing => Self::LocTxRing,
            Location::NicTx => Self::LocNicTx,
            Location::CompletionRing => Self::LocCompletionRing,
            Location::InFlight => Self::LocInFlight,
            Location::Leaked => Self::LocLeaked,
        }
    }
}

impl From<TraceLocation> for Location {
    fn from(loc: TraceLocation) -> Self {
        match loc {
            TraceLocation::LocFree => Self::Free,
            TraceLocation::LocFillRing => Self::FillRing,
            TraceLocation::LocNicRx => Self::NicRx,
            TraceLocation::LocRxRing => Self::RxRing,
            TraceLocation::LocAppRx => Self::AppRx,
            TraceLocation::LocAppTx => Self::AppTx,
            TraceLocation::LocTxRing => Self::TxRing,
            TraceLocation::LocNicTx => Self::NicTx,
            TraceLocation::LocCompletionRing => Self::CompletionRing,
            TraceLocation::LocInFlight => Self::InFlight,
            TraceLocation::LocLeaked => Self::Leaked,
        }
    }
}

// The refused-config message codes of `packages/vesper-warp-umem/src/config.ves`; the last one,
// 6 (backend geometry differs), is every other code.
const CONFIG_FRAME_COUNT: u32 = 0;
const CONFIG_FRAME_SIZE: u32 = 1;
const CONFIG_HEADROOM: u32 = 2;
const CONFIG_RING_SIZE: u32 = 3;
const CONFIG_FILL_RING: u32 = 4;
const CONFIG_UMEM_OVERFLOW: u32 = 5;

/// The messages of `UmemConfig::validate` and `Xsk::new`, by the codes of
/// `packages/vesper-warp-umem/src/config.ves`.
pub(crate) fn config_message(code: u32) -> &'static str {
    match code {
        CONFIG_FRAME_COUNT => FRAME_COUNT_MESSAGE,
        CONFIG_FRAME_SIZE => FRAME_SIZE_MESSAGE,
        CONFIG_HEADROOM => HEADROOM_MESSAGE,
        CONFIG_RING_SIZE => RING_SIZE_MESSAGE,
        CONFIG_FILL_RING => FILL_RING_MESSAGE,
        CONFIG_UMEM_OVERFLOW => UMEM_OVERFLOW_MESSAGE,
        _ => BACKEND_GEOMETRY_MESSAGE,
    }
}

impl From<PortError> for UmemError {
    fn from(e: PortError) -> Self {
        match e {
            PortError::InvalidUmemConfig(code) => UmemError::InvalidConfig(config_message(code)),
            PortError::WrongLocation { chunk } => UmemError::WrongLocation { chunk },
            PortError::TxRingFull => UmemError::TxRingFull,
            PortError::NoFreeFrame => UmemError::NoFreeFrame,
            PortError::LengthOutOfFrame {
                offset,
                len,
                frame_size,
            } => UmemError::LengthOutOfFrame {
                offset,
                len,
                frame_size,
            },
            PortError::HeadroomOverlap { offset, headroom } => {
                UmemError::HeadroomOverlap { offset, headroom }
            }
            PortError::TxPacketNumberOutOfRange { pn } => UmemError::PacketNumberOutOfRange { pn },
            PortError::Ring(e) => UmemError::Ring(e),
        }
    }
}

// The `SideMismatch` side codes of `packages/vesper-warp-umem/src/audit.ves`; the kernel
// transmit side, 2, is every other code.
const SIDE_FREE_LIST: u32 = 0;
const SIDE_KERNEL_RX: u32 = 1;

fn side_name(side: u32) -> &'static str {
    match side {
        SIDE_FREE_LIST => FREE_LIST_SIDE,
        SIDE_KERNEL_RX => KERNEL_RX_SIDE,
        _ => KERNEL_TX_SIDE,
    }
}

fn location(index: u32) -> Location {
    LOCATIONS
        .get(index as usize)
        .copied()
        .unwrap_or(Location::Free)
}

impl From<AuditError> for ConservationError {
    fn from(e: AuditError) -> Self {
        match e {
            AuditError::TotalMismatch { expected, actual } => {
                ConservationError::TotalMismatch { expected, actual }
            }
            AuditError::Leaked { count, first_chunk } => {
                ConservationError::Leaked { count, first_chunk }
            }
            AuditError::SideMismatch {
                side,
                driver,
                device,
            } => ConservationError::SideMismatch {
                side: side_name(side),
                driver,
                device,
            },
            AuditError::DuplicateChunk { chunk } => ConservationError::Duplicate { chunk },
            AuditError::MissingChunk { chunk } => ConservationError::Missing { chunk },
            AuditError::Misplaced {
                chunk,
                device,
                driver,
            } => ConservationError::Misplaced {
                chunk,
                device: location(device),
                driver,
            },
        }
    }
}
