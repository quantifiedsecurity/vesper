//! Vesper Warp (design §35) QUIC packet core: sans-IO, no sockets, no crypto.
//!
//! * [`varint`]: RFC 9000 §16 variable-length integers.
//! * [`packet_number`]: RFC 9000 Appendix A.2 encoding and A.3 decoding
//!   (§35.5 `decode_quic_packet_number_rfc9000`).
//! * [`header`]: short (§35.2 `QuicShortHdrWire`, configured DCID length) and
//!   long (RFC 9000 §17.2) headers, parsed in place up to the
//!   header-protection boundary.
//! * [`frame`]: zero-copy frame parse/encode with per-packet-type permissions.
//! * [`ack`]: per-space received-packet tracking, duplicate detection and
//!   bounded ACK generation.
//! * [`recovery`]: RFC 9002 RTT estimation, loss detection, PTO and
//!   persistent congestion, emitting congestion-control-agnostic events.
//! * [`stream`]: RFC 9000 §2-4 streams: bounded send and receive buffers,
//!   the §3 state machines, connection and stream flow control, stream
//!   limits, CRYPTO buffers per packet-number space, and §13.3
//!   retransmission of lost frames.
//! * [`lifecycle`]: address-validation and Retry tokens, stateless reset
//!   tokens, connection-ID tables and path state.
//!
//! Receive order (Warp contract): [`header::parse`] reports the protected
//! packet-number offset; packet protection (vesper-warp-crypto) removes
//! header protection in place; [`header::ProtectedHeader::packet_number_field`]
//! reads the now-unprotected length and truncated value and
//! [`packet_number::decode_quic_packet_number_rfc9000`] reconstructs the full
//! packet number, which vesper-warp-crypto's AEAD open takes for the
//! RFC 9001 §5.3 nonce.
//! Frames are parsed only from the opened payload.
//!
//! Integration: [`endpoint`] assembles the end-to-end §35.3 path across
//! every Warp crate, and [`cc`] holds the congestion-control event adapters
//! (recovery → BBRv3 for QUIC, and vesper-warp-tcp's controller trait →
//! BBRv3).
//!
//! Vesper: [`varint`], [`packet_number`], [`header`],
//! [`frame`], [`ack`], [`recovery`], [`stream`] and the keyed token part of
//! [`lifecycle`] forward to the Vesper package in `packages/vesper-warp` through the
//! committed binding (`port/binding.rs`). The Vesper build is the only
//! implementation; the `vesper-port` feature is a no-op kept for callers.
#![deny(unsafe_code)]

/// The wrappers over the Vesper package (`packages/vesper-warp/src/*.ves`).
mod ported;
use ported as imp;

/// The generated binding over `@vesper/warp-streams` (`packages/vesper-warp-streams`).
#[allow(unsafe_code, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/streams_binding.rs"]
pub(crate) mod port_streams;

pub mod ack;
pub mod cc;
pub mod endpoint;
pub mod frame;
pub mod handshake;
pub mod header;
pub mod lifecycle;
pub mod packet_number;
pub mod recovery;
pub mod stream;
pub mod varint;

use std::fmt;

/// Packet-number spaces (RFC 9000 §12.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PnSpace {
    Initial,
    Handshake,
    ApplicationData,
}

/// Number of packet-number spaces (RFC 9000 §12.3).
pub(crate) const PN_SPACES: usize = 3;

impl PnSpace {
    pub const ALL: [PnSpace; PN_SPACES] = [Self::Initial, Self::Handshake, Self::ApplicationData];
    pub const fn index(self) -> usize {
        match self {
            Self::Initial => 0,
            Self::Handshake => 1,
            Self::ApplicationData => 2,
        }
    }
}

/// Packet types that carry frames; they decide frame permissions (RFC 9000
/// §12.4 Table 3). 0-RTT and 1-RTT share the application-data space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PacketType {
    Initial,
    ZeroRtt,
    Handshake,
    OneRtt,
}

impl PacketType {
    pub const fn space(self) -> PnSpace {
        match self {
            Self::Initial => PnSpace::Initial,
            Self::Handshake => PnSpace::Handshake,
            Self::ZeroRtt | Self::OneRtt => PnSpace::ApplicationData,
        }
    }
}

/// Bits of a packet number or varint value: both stay below 2^62.
pub(crate) const PN_LIMIT_BITS: u32 = 62;

/// Largest packet number plus one, and largest varint plus one (2^62).
pub const PN_LIMIT: u64 = 1 << PN_LIMIT_BITS;

/// RFC 9000 §20.1 transport error codes used by this crate's typed errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportErrorCode {
    FrameEncodingError,
    ProtocolViolation,
    FlowControlError,
    StreamLimitError,
    StreamStateError,
    FinalSizeError,
    CryptoBufferExceeded,
    /// 0x09: more connection IDs than `active_connection_id_limit`.
    ConnectionIdLimitError,
}

impl TransportErrorCode {
    pub const fn code(self) -> u64 {
        match self {
            Self::FlowControlError => 0x03,
            Self::StreamLimitError => 0x04,
            Self::StreamStateError => 0x05,
            Self::FinalSizeError => 0x06,
            Self::FrameEncodingError => 0x07,
            Self::ProtocolViolation => 0x0a,
            Self::CryptoBufferExceeded => 0x0d,
            Self::ConnectionIdLimitError => 0x09,
        }
    }
}

/// Union of the module errors, for callers that want one type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuicError {
    VarInt(varint::VarIntError),
    PacketNumber(packet_number::PnError),
    Header(header::HeaderError),
    Frame(frame::FrameError),
    Ack(ack::AckError),
    Recovery(recovery::RecoveryError),
}

impl fmt::Display for QuicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::VarInt(e) => write!(f, "varint: {e:?}"),
            Self::PacketNumber(e) => write!(f, "packet number: {e:?}"),
            Self::Header(e) => write!(f, "header: {e:?}"),
            Self::Frame(e) => write!(f, "frame: {e:?}"),
            Self::Ack(e) => write!(f, "ack: {e:?}"),
            Self::Recovery(e) => write!(f, "recovery: {e:?}"),
        }
    }
}
impl std::error::Error for QuicError {}

macro_rules! from_error {
    ($($variant:ident($ty:ty)),*) => {$(
        impl From<$ty> for QuicError {
            fn from(e: $ty) -> Self { Self::$variant(e) }
        }
    )*};
}
from_error!(
    VarInt(varint::VarIntError),
    PacketNumber(packet_number::PnError),
    Header(header::HeaderError),
    Frame(frame::FrameError),
    Ack(ack::AckError),
    Recovery(recovery::RecoveryError)
);
