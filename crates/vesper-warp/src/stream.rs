//! RFC 9000 §2-4 streams with §13.3 retransmission.
//!
//! Sans-IO and allocation-free once a connection's streams are warm:
//!
//! * [`SendBuf`] keeps a stream's unacknowledged bytes in a fixed ring,
//!   with per-byte "acknowledged" and "lost" bitmaps. Acknowledged prefixes
//!   free ring space; lost ranges are retransmitted as *ranges*, not
//!   packets, and never re-send bytes already acknowledged.
//! * [`RecvBuf`] reassembles out-of-order and duplicate data into a fixed
//!   ring of exactly the advertised window, with a per-byte "received"
//!   bitmap. Memory is bounded by the window whatever the peer's
//!   fragmentation; data past the window is a flow-control violation.
//! * [`SendStream`] and [`RecvStream`] are the RFC 9000 §3.1 and §3.2
//!   state machines (FIN, RESET_STREAM, STOP_SENDING, final size).
//! * [`StreamSet`] is one connection's stream layer: stream IDs and
//!   MAX_STREAMS limits per direction (§2.1, §4.6), connection and stream
//!   credit (§4.1-4.5), *_BLOCKED signalling, CRYPTO buffers per
//!   packet-number space (§19.6), packet building ([`StreamSet::fill`]),
//!   and the per-packet frame record that turns RFC 9002 acknowledgement
//!   and loss events into §13.3 repairs: lost STREAM and CRYPTO ranges are
//!   requeued, RESET_STREAM and STOP_SENDING are resent while still
//!   relevant, and MAX_DATA, MAX_STREAM_DATA, MAX_STREAMS and *_BLOCKED are
//!   resent with their *current* values.
//!
//! Peer violations are [`TransportError`]s carrying the RFC 9000 §20.1
//! code (FLOW_CONTROL_ERROR, STREAM_LIMIT_ERROR, STREAM_STATE_ERROR,
//! FINAL_SIZE_ERROR, CRYPTO_BUFFER_EXCEEDED) for the CONNECTION_CLOSE the
//! endpoint sends. There is no TLS here: the peer's transport parameters
//! are supplied by the caller ([`PeerParams`]); integration A replaces them
//! with the ones the handshake negotiates.
//!
//! Rust ownership in this module is not evidence that Vesper's source-level
//! typing rules are implemented; it is host code.

use vesper_port_abi::Word;

use crate::frame::{self, Frame};
use crate::port_streams as ps;
use crate::ported::binding::repr;
use crate::ported::stream as imp;
use crate::{PnSpace, TransportErrorCode};

/// A peer protocol violation, for CONNECTION_CLOSE.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportError {
    pub code: TransportErrorCode,
    /// The type of the frame that triggered the error.
    pub frame_type: u64,
}

/// Errors from the local stream API (never caused by the peer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamError {
    /// No such stream: never opened, or already closed and forgotten.
    UnknownStream(u64),
    /// The stream has no send half (a peer-initiated unidirectional one).
    NotWritable(u64),
    /// The stream has no receive half (a locally initiated unidirectional one).
    NotReadable(u64),
    /// The peer's MAX_STREAMS limit, or our own concurrency limit, is
    /// reached; a STREAMS_BLOCKED frame was queued when the peer's was.
    StreamLimit { uni: bool },
    /// The send half was already finished.
    Finished(u64),
    /// The stream was reset (by us, or by the peer for a receive half),
    /// with this application error code.
    Reset { stream_id: u64, error_code: u64 },
    /// The error code does not fit a varint.
    BadErrorCode,
    /// An RFC 9218 urgency above 7.
    BadPriority(u8),
}

/// Who opened the connection; decides which stream IDs are ours (§2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Role {
    #[default]
    Client,
    Server,
}

impl Role {
    const fn initiator_bit(self) -> u64 {
        match self {
            Self::Client => 0,
            Self::Server => STREAM_ID_INITIATOR_BIT,
        }
    }
}

/// The low two bits of a stream ID (RFC 9000 §2.1): who opened it, and
/// whether it is unidirectional; the stream's index is above them.
const STREAM_ID_INITIATOR_BIT: u64 = 0x01;
const STREAM_ID_UNI_BIT: u64 = 0x02;
const STREAM_ID_INDEX_SHIFT: u32 = 2;

/// Bit 1 of a stream ID: unidirectional.
pub const fn is_uni(stream_id: u64) -> bool {
    stream_id & STREAM_ID_UNI_BIT != 0
}

/// The stream ID of the `index`-th stream of a kind (§2.1).
pub const fn stream_id(initiator: Role, uni: bool, index: u64) -> u64 {
    index << STREAM_ID_INDEX_SHIFT
        | if uni { STREAM_ID_UNI_BIT } else { 0 }
        | initiator.initiator_bit()
}

/// Transport parameters that govern streams (RFC 9000 §18.2). Without a
/// handshake they are supplied by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerParams {
    pub initial_max_data: u64,
    pub initial_max_stream_data_bidi_local: u64,
    pub initial_max_stream_data_bidi_remote: u64,
    pub initial_max_stream_data_uni: u64,
    pub initial_max_streams_bidi: u64,
    pub initial_max_streams_uni: u64,
}

/// One connection's stream-layer limits (what we advertise, and how much
/// we buffer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamConfig {
    /// Concurrent streams of each kind the peer may open, and that we open.
    pub max_streams_bidi: u64,
    pub max_streams_uni: u64,
    /// Per-stream receive window and ring size (initial_max_stream_data_*).
    pub stream_window: u32,
    /// Per-stream send ring: unacknowledged plus unsent bytes.
    pub send_buffer: u32,
    /// Connection receive window (initial_max_data).
    pub conn_window: u64,
    /// CRYPTO buffer per packet-number space, each direction (RFC 9000
    /// §7.5: at least 4096 bytes).
    pub crypto_buffer: u32,
    /// Frame records kept for packets in flight; past this the oldest
    /// packet's frames are treated as lost (a spurious retransmission,
    /// never a lost byte).
    pub tracked_frames: usize,
    /// Stream events queued for the application; past this they are
    /// counted and dropped (reads and writes still work).
    pub event_capacity: usize,
}

impl Default for StreamConfig {
    fn default() -> Self {
        Self {
            max_streams_bidi: 8,
            max_streams_uni: 4,
            stream_window: 64 * 1024,
            send_buffer: 64 * 1024,
            conn_window: 256 * 1024,
            crypto_buffer: 4096,
            tracked_frames: 1024,
            event_capacity: 64,
        }
    }
}

impl StreamConfig {
    /// The transport parameters this configuration advertises.
    pub const fn local_params(&self) -> PeerParams {
        let w = self.stream_window as u64;
        PeerParams {
            initial_max_data: self.conn_window,
            initial_max_stream_data_bidi_local: w,
            initial_max_stream_data_bidi_remote: w,
            initial_max_stream_data_uni: w,
            initial_max_streams_bidi: self.max_streams_bidi,
            initial_max_streams_uni: self.max_streams_uni,
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        imp::config_check(self)
    }
}

/// Data received past the buffer's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowExceeded;

pub use crate::ported::stream::{RecvBuf, SendBuf};

// ---------------------------------------------------------------------------
// Stream state machines.

/// RFC 9000 §3.1 sending-part states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendState {
    Ready,
    Send,
    DataSent,
    DataRecvd,
    ResetSent,
    ResetRecvd,
}

/// RFC 9000 §3.2 receiving-part states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecvState {
    Recv,
    SizeKnown,
    DataRecvd,
    DataRead,
    ResetRecvd,
    ResetRead,
}

/// The sending part of a stream.
#[derive(Debug)]
pub struct SendStream {
    buf: SendBuf,
    /// The peer's MAX_STREAM_DATA.
    max_data: u64,
    fin: Option<u64>,
    fin_sent: bool,
    fin_pending: bool,
    fin_acked: bool,
    reset: Option<(u64, u64)>,
    reset_acked: bool,
}

impl SendStream {
    /// The FIN and reset flags the Vesper state machine reads.
    fn flags(&self) -> repr::SendFlags {
        repr::SendFlags {
            has_fin: Word::new(self.fin.is_some()),
            fin: self.fin.unwrap_or(0),
            fin_sent: Word::new(self.fin_sent),
            fin_pending: Word::new(self.fin_pending),
            fin_acked: Word::new(self.fin_acked),
            reset: Word::new(self.reset.is_some()),
            reset_acked: Word::new(self.reset_acked),
        }
    }
    pub fn state(&self) -> SendState {
        imp::send_state(&self.flags(), &self.buf)
    }
    pub const fn buffer(&self) -> &SendBuf {
        &self.buf
    }
    /// The peer's current credit for this stream.
    pub const fn max_data(&self) -> u64 {
        self.max_data
    }
}

/// The receiving part of a stream.
#[derive(Debug)]
pub struct RecvStream {
    buf: RecvBuf,
    final_size: Option<u64>,
    /// The MAX_STREAM_DATA we advertised.
    max_data: u64,
    reset: Option<(u64, u64)>,
    reset_read: bool,
    all_read: bool,
}

impl RecvStream {
    /// The final size and reset flags the Vesper state machine and checks
    /// read.
    fn flags(&self) -> repr::RecvFlags {
        repr::RecvFlags {
            has_final_size: Word::new(self.final_size.is_some()),
            final_size: self.final_size.unwrap_or(0),
            reset: Word::new(self.reset.is_some()),
            reset_read: Word::new(self.reset_read),
            all_read: Word::new(self.all_read),
        }
    }
    pub fn state(&self) -> RecvState {
        imp::recv_state(&self.flags(), &self.buf)
    }
    pub const fn buffer(&self) -> &RecvBuf {
        &self.buf
    }
    /// The credit we advertised for this stream.
    pub const fn max_data(&self) -> u64 {
        self.max_data
    }
    pub const fn final_size(&self) -> Option<u64> {
        self.final_size
    }
}

// ---------------------------------------------------------------------------
// CRYPTO streams.

/// One packet-number space's CRYPTO data (RFC 9000 §19.6): ordered,
/// reliable, no flow control, bounded buffering.
#[derive(Debug)]
pub struct CryptoStream {
    send: SendBuf,
    recv: RecvBuf,
}

impl CryptoStream {
    /// Queues handshake bytes; returns how many fit.
    pub fn write(&mut self, data: &[u8]) -> usize {
        self.send.write(data)
    }
    /// Reads in-order handshake bytes.
    pub fn read(&mut self, out: &mut [u8]) -> usize {
        self.recv.read(out)
    }
    pub fn readable(&self) -> u64 {
        self.recv.readable()
    }
    /// A received CRYPTO frame.
    pub fn on_frame(&mut self, offset: u64, data: &[u8]) -> Result<(), TransportErrorCode> {
        self.recv
            .insert(offset, data)
            .map_err(|_| TransportErrorCode::CryptoBufferExceeded)
    }
    pub fn has_data(&self) -> bool {
        self.send.has_lost() || self.send.unsent() > 0
    }
    /// Writes one CRYPTO frame (lost bytes first) into `out`; returns its
    /// length and the range it carries.
    pub fn write_frame(&mut self, out: &mut [u8]) -> Option<(usize, u64, usize)> {
        let room = out.len().checked_sub(crypto_header_max())?;
        if room == 0 {
            return None;
        }
        let (off, len) = match self.send.next_lost(room) {
            Some(r) => r,
            None => {
                let r = self.send.take_new(room as u64);
                if r.1 == 0 {
                    return None;
                }
                r
            }
        };
        let h = frame::encode_crypto_header(out, off, len).ok()?;
        self.send.copy_out(off, &mut out[h..h + len]);
        Some((h + len, off, len))
    }
    pub fn on_ack(&mut self, off: u64, len: usize) {
        self.send.on_ack(off, len);
    }
    pub fn on_lost(&mut self, off: u64, len: usize) {
        self.send.on_lost(off, len);
    }
    pub const fn send_buffer(&self) -> &SendBuf {
        &self.send
    }
    pub const fn recv_buffer(&self) -> &RecvBuf {
        &self.recv
    }
}

const fn crypto_header_max() -> usize {
    1 + 8 + 4
}

// ---------------------------------------------------------------------------
// Frame records.

/// An RFC 9218 stream priority. Lower urgency is sent first; streams of one
/// urgency that are not incremental are sent one at a time in stream-ID
/// order, incremental ones are interleaved round-robin after them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Priority {
    /// 0 (most urgent) to 7.
    pub urgency: u8,
    pub incremental: bool,
}

impl Priority {
    /// RFC 9218 §4 default urgency.
    const DEFAULT_URGENCY: u8 = 3;

    pub const DEFAULT: Priority = Priority {
        urgency: Self::DEFAULT_URGENCY,
        incremental: false,
    };
}

impl Default for Priority {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Longest NEW_TOKEN token the stream layer carries.
pub const MAX_NEW_TOKEN_LEN: usize = 128;
/// NEW_CONNECTION_ID and RETIRE_CONNECTION_ID frames queued at once.
pub const MAX_CID_FRAMES: usize = 8;

/// A retransmittable frame recorded against the packet that carried it
/// (§13.3). Values that must be sent *current* are not stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SentFrame {
    Stream {
        stream_id: u64,
        offset: u64,
        len: u32,
        fin: bool,
    },
    Crypto {
        space: PnSpace,
        offset: u64,
        len: u32,
    },
    ResetStream {
        stream_id: u64,
    },
    StopSending {
        stream_id: u64,
    },
    MaxData,
    MaxStreamData {
        stream_id: u64,
    },
    MaxStreams {
        uni: bool,
    },
    DataBlocked {
        limit: u64,
    },
    StreamDataBlocked {
        stream_id: u64,
        limit: u64,
    },
    StreamsBlocked {
        uni: bool,
        limit: u64,
    },
    /// HANDSHAKE_DONE (server only, RFC 9001 §4.1.2): resent until
    /// acknowledged.
    HandshakeDone,
    /// NEW_CONNECTION_ID with this sequence number: resent
    /// until acknowledged.
    NewConnectionId {
        seq: u64,
    },
    /// RETIRE_CONNECTION_ID: resent until acknowledged.
    RetireConnectionId {
        seq: u64,
    },
    /// NEW_TOKEN (server): resent until acknowledged or replaced.
    NewToken,
}

/// Most retransmittable frames one packet carries.
pub const MAX_FRAMES_PER_PACKET: usize = 16;

/// The frames of one packet being built.
#[derive(Debug, Clone, Copy)]
pub struct PacketFrames {
    frames: [SentFrame; MAX_FRAMES_PER_PACKET],
    len: usize,
}

impl Default for PacketFrames {
    fn default() -> Self {
        Self {
            frames: [SentFrame::MaxData; MAX_FRAMES_PER_PACKET],
            len: 0,
        }
    }
}

impl PacketFrames {
    pub fn frames(&self) -> &[SentFrame] {
        &self.frames[..self.len]
    }
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
    const fn is_full(&self) -> bool {
        self.len == MAX_FRAMES_PER_PACKET
    }
    fn push(&mut self, f: SentFrame) {
        self.frames[self.len] = f;
        self.len += 1;
    }
    pub fn clear(&mut self) {
        self.len = 0;
    }
}

// ---------------------------------------------------------------------------
// Connection stream layer.

/// What happened on a stream, for the application to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamEvent {
    /// The peer opened this stream.
    Opened(u64),
    /// New in-order data (or the end of the stream) can be read.
    Readable(u64),
    /// Buffer space or credit opened up after a short write.
    Writable(u64),
    /// The peer reset its sending part (RESET_STREAM).
    Reset { stream_id: u64, error_code: u64 },
    /// The peer asked us to stop sending (STOP_SENDING); the sending part
    /// was reset with the same code.
    StopSending { stream_id: u64, error_code: u64 },
    /// Every byte we sent, and the FIN, was acknowledged.
    Finished(u64),
}

/// Result of a read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadOutcome {
    pub len: usize,
    /// The final byte was read (the stream's receiving part is done).
    pub fin: bool,
}

/// Stream-layer counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StreamStats {
    pub streams_opened_local: u64,
    pub streams_opened_remote: u64,
    pub streams_closed: u64,
    pub stream_bytes_sent: u64,
    pub stream_bytes_retransmitted: u64,
    pub stream_bytes_received: u64,
    pub stream_frames_lost: u64,
    pub crypto_bytes_sent: u64,
    pub control_frames_sent: u64,
    pub control_frames_lost: u64,
    pub blocked_frames_sent: u64,
    pub packets_acked: u64,
    pub packets_lost: u64,
    /// Frame records evicted because `tracked_frames` was reached; their
    /// frames were treated as lost.
    pub records_evicted: u64,
    pub events_dropped: u64,
}

/// Bidirectional and unidirectional stream kinds.
const STREAM_KINDS: usize = 2;

/// One connection's streams. See the module docs.
pub struct StreamSet {
    inner: ps::StreamSet,
    scratch: ps::PacketFrames,
    role: Role,
    cfg: StreamConfig,
    peer: PeerParams,
}

impl std::fmt::Debug for StreamSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamSet")
            .field("role", &self.role)
            .field("streams", &self.len())
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

fn to_set_config(cfg: StreamConfig) -> ps::SetConfig {
    ps::SetConfig {
        max_streams_bidi: cfg.max_streams_bidi,
        max_streams_uni: cfg.max_streams_uni,
        stream_window: cfg.stream_window as u64,
        send_buffer: cfg.send_buffer as u64,
        conn_window: cfg.conn_window,
        crypto_buffer: cfg.crypto_buffer as u64,
        tracked_frames: cfg.tracked_frames as u64,
        event_capacity: cfg.event_capacity as u64,
    }
}

fn to_peer_params(peer: PeerParams) -> ps::vesper__warp__PeerParams {
    ps::vesper__warp__PeerParams {
        initial_max_data: peer.initial_max_data,
        initial_max_stream_data_bidi_local: peer.initial_max_stream_data_bidi_local,
        initial_max_stream_data_bidi_remote: peer.initial_max_stream_data_bidi_remote,
        initial_max_stream_data_uni: peer.initial_max_stream_data_uni,
        initial_max_streams_bidi: peer.initial_max_streams_bidi,
        initial_max_streams_uni: peer.initial_max_streams_uni,
    }
}

fn from_cfg_err(e: ps::vesper__warp__CfgErr) -> &'static str {
    match e {
        ps::vesper__warp__CfgErr::EmptyBuffers => "stream_window and send_buffer must be positive",
        ps::vesper__warp__CfgErr::CryptoBufferTooSmall => {
            "crypto_buffer must be at least 4096 bytes"
        }
        ps::vesper__warp__CfgErr::LimitsOutOfRange => "stream limits must be <= 2^60",
        ps::vesper__warp__CfgErr::TooManyStreams => {
            "max_streams_bidi + max_streams_uni is too large"
        }
        ps::vesper__warp__CfgErr::TooFewTrackedFrames => "tracked_frames must be positive",
    }
}

fn from_params_err(e: ps::ParamsError) -> &'static str {
    match e {
        ps::ParamsError::PeReduced => "the server reduced a remembered transport parameter",
        ps::ParamsError::PeLimitsOutOfRange => "peer stream limits out of range",
        ps::ParamsError::PeStreamsOpen => "cannot reset streams while streams are open",
    }
}

fn from_stream_err(e: ps::StreamError) -> StreamError {
    match e {
        ps::StreamError::SeUnknownStream { id } => StreamError::UnknownStream(id),
        ps::StreamError::SeNotWritable { id } => StreamError::NotWritable(id),
        ps::StreamError::SeNotReadable { id } => StreamError::NotReadable(id),
        ps::StreamError::SeStreamLimit { uni } => StreamError::StreamLimit { uni },
        ps::StreamError::SeFinished { id } => StreamError::Finished(id),
        ps::StreamError::SeReset {
            stream_id,
            error_code,
        } => StreamError::Reset {
            stream_id,
            error_code,
        },
        ps::StreamError::SeBadErrorCode => StreamError::BadErrorCode,
        ps::StreamError::SeBadPriority { urgency } => StreamError::BadPriority(urgency as u8),
    }
}

fn transport_error_code(code: u64) -> TransportErrorCode {
    if code == TransportErrorCode::FlowControlError.code() {
        TransportErrorCode::FlowControlError
    } else if code == TransportErrorCode::StreamLimitError.code() {
        TransportErrorCode::StreamLimitError
    } else if code == TransportErrorCode::StreamStateError.code() {
        TransportErrorCode::StreamStateError
    } else if code == TransportErrorCode::FinalSizeError.code() {
        TransportErrorCode::FinalSizeError
    } else if code == TransportErrorCode::FrameEncodingError.code() {
        TransportErrorCode::FrameEncodingError
    } else if code == TransportErrorCode::ConnectionIdLimitError.code() {
        TransportErrorCode::ConnectionIdLimitError
    } else if code == TransportErrorCode::CryptoBufferExceeded.code() {
        TransportErrorCode::CryptoBufferExceeded
    } else {
        TransportErrorCode::ProtocolViolation
    }
}

fn from_transport_err(e: ps::TransportError) -> TransportError {
    TransportError {
        code: transport_error_code(e.code),
        frame_type: e.frame_type,
    }
}

fn from_stream_event(e: ps::StreamEvent) -> StreamEvent {
    match e {
        ps::StreamEvent::EvOpened { id } => StreamEvent::Opened(id),
        ps::StreamEvent::EvReadable { id } => StreamEvent::Readable(id),
        ps::StreamEvent::EvWritable { id } => StreamEvent::Writable(id),
        ps::StreamEvent::EvReset {
            stream_id,
            error_code,
        } => StreamEvent::Reset {
            stream_id,
            error_code,
        },
        ps::StreamEvent::EvStopSending {
            stream_id,
            error_code,
        } => StreamEvent::StopSending {
            stream_id,
            error_code,
        },
        ps::StreamEvent::EvFinished { id } => StreamEvent::Finished(id),
    }
}

fn from_send_state(s: ps::vesper__warp__SendState) -> SendState {
    match s {
        ps::vesper__warp__SendState::Ready => SendState::Ready,
        ps::vesper__warp__SendState::Send => SendState::Send,
        ps::vesper__warp__SendState::DataSent => SendState::DataSent,
        ps::vesper__warp__SendState::DataRecvd => SendState::DataRecvd,
        ps::vesper__warp__SendState::ResetSent => SendState::ResetSent,
        ps::vesper__warp__SendState::ResetRecvd => SendState::ResetRecvd,
    }
}

fn from_recv_state(s: ps::vesper__warp__RecvState) -> RecvState {
    match s {
        ps::vesper__warp__RecvState::Recv => RecvState::Recv,
        ps::vesper__warp__RecvState::SizeKnown => RecvState::SizeKnown,
        ps::vesper__warp__RecvState::DataRecvd => RecvState::DataRecvd,
        ps::vesper__warp__RecvState::DataRead => RecvState::DataRead,
        ps::vesper__warp__RecvState::ResetRecvd => RecvState::ResetRecvd,
        ps::vesper__warp__RecvState::ResetRead => RecvState::ResetRead,
    }
}

fn from_stats(s: ps::StreamStats) -> StreamStats {
    StreamStats {
        streams_opened_local: s.streams_opened_local,
        streams_opened_remote: s.streams_opened_remote,
        streams_closed: s.streams_closed,
        stream_bytes_sent: s.stream_bytes_sent,
        stream_bytes_retransmitted: s.stream_bytes_retransmitted,
        stream_bytes_received: s.stream_bytes_received,
        stream_frames_lost: s.stream_frames_lost,
        crypto_bytes_sent: s.crypto_bytes_sent,
        control_frames_sent: s.control_frames_sent,
        control_frames_lost: s.control_frames_lost,
        blocked_frames_sent: s.blocked_frames_sent,
        packets_acked: s.packets_acked,
        packets_lost: s.packets_lost,
        records_evicted: s.records_evicted,
        events_dropped: s.events_dropped,
    }
}

const PN_SPACE_INITIAL: u64 = PnSpace::Initial.index() as u64;
const PN_SPACE_HANDSHAKE: u64 = PnSpace::Handshake.index() as u64;

fn pn_space_from_u64(space: u64) -> PnSpace {
    match space {
        PN_SPACE_INITIAL => PnSpace::Initial,
        PN_SPACE_HANDSHAKE => PnSpace::Handshake,
        _ => PnSpace::ApplicationData,
    }
}

fn from_sent_frame(f: ps::SentFrame) -> SentFrame {
    match f {
        ps::SentFrame::SfStream {
            stream_id,
            offset,
            len,
            fin,
        } => SentFrame::Stream {
            stream_id,
            offset,
            len: len as u32,
            fin,
        },
        ps::SentFrame::SfCrypto { space, offset, len } => SentFrame::Crypto {
            space: pn_space_from_u64(space),
            offset,
            len: len as u32,
        },
        ps::SentFrame::SfResetStream { stream_id } => SentFrame::ResetStream { stream_id },
        ps::SentFrame::SfStopSending { stream_id } => SentFrame::StopSending { stream_id },
        ps::SentFrame::SfMaxData => SentFrame::MaxData,
        ps::SentFrame::SfMaxStreamData { stream_id } => SentFrame::MaxStreamData { stream_id },
        ps::SentFrame::SfMaxStreams { uni } => SentFrame::MaxStreams { uni },
        ps::SentFrame::SfDataBlocked { limit } => SentFrame::DataBlocked { limit },
        ps::SentFrame::SfStreamDataBlocked { stream_id, limit } => {
            SentFrame::StreamDataBlocked { stream_id, limit }
        }
        ps::SentFrame::SfStreamsBlocked { uni, limit } => SentFrame::StreamsBlocked { uni, limit },
        ps::SentFrame::SfHandshakeDone => SentFrame::HandshakeDone,
        ps::SentFrame::SfNewConnectionId { seq } => SentFrame::NewConnectionId { seq },
        ps::SentFrame::SfRetireConnectionId { seq } => SentFrame::RetireConnectionId { seq },
        ps::SentFrame::SfNewToken => SentFrame::NewToken,
    }
}

fn to_sent_frame(f: SentFrame) -> ps::SentFrame {
    match f {
        SentFrame::Stream {
            stream_id,
            offset,
            len,
            fin,
        } => ps::SentFrame::SfStream {
            stream_id,
            offset,
            len: len as u64,
            fin,
        },
        SentFrame::Crypto { space, offset, len } => ps::SentFrame::SfCrypto {
            space: space.index() as u64,
            offset,
            len: len as u64,
        },
        SentFrame::ResetStream { stream_id } => ps::SentFrame::SfResetStream { stream_id },
        SentFrame::StopSending { stream_id } => ps::SentFrame::SfStopSending { stream_id },
        SentFrame::MaxData => ps::SentFrame::SfMaxData,
        SentFrame::MaxStreamData { stream_id } => ps::SentFrame::SfMaxStreamData { stream_id },
        SentFrame::MaxStreams { uni } => ps::SentFrame::SfMaxStreams { uni },
        SentFrame::DataBlocked { limit } => ps::SentFrame::SfDataBlocked { limit },
        SentFrame::StreamDataBlocked { stream_id, limit } => {
            ps::SentFrame::SfStreamDataBlocked { stream_id, limit }
        }
        SentFrame::StreamsBlocked { uni, limit } => ps::SentFrame::SfStreamsBlocked { uni, limit },
        SentFrame::HandshakeDone => ps::SentFrame::SfHandshakeDone,
        SentFrame::NewConnectionId { seq } => ps::SentFrame::SfNewConnectionId { seq },
        SentFrame::RetireConnectionId { seq } => ps::SentFrame::SfRetireConnectionId { seq },
        SentFrame::NewToken => ps::SentFrame::SfNewToken,
    }
}

fn fill_port_rec(dst: &mut ps::PacketFrames, src: &PacketFrames) {
    ps::frames_clear(dst);
    for &f in src.frames() {
        ps::frames_push(dst, to_sent_frame(f));
    }
}

fn span_of(len: usize) -> ps::vesper__warp__Sp {
    ps::vesper__warp__Sp {
        start: 0,
        len: len as u64,
    }
}

impl StreamSet {
    pub fn new(role: Role, cfg: StreamConfig, peer: PeerParams) -> Result<Self, &'static str> {
        let server = role == Role::Server;
        let inner =
            ps::set_new(server, to_set_config(cfg), to_peer_params(peer)).map_err(from_cfg_err)?;
        Ok(Self {
            inner,
            scratch: ps::frames_new(),
            role,
            cfg,
            peer,
        })
    }

    pub const fn role(&self) -> Role {
        self.role
    }
    pub const fn config(&self) -> &StreamConfig {
        &self.cfg
    }
    pub fn stats(&self) -> StreamStats {
        from_stats(ps::set_stats(&self.inner))
    }
    /// Live streams.
    pub fn len(&self) -> usize {
        ps::set_len(&self.inner) as usize
    }
    pub fn is_empty(&self) -> bool {
        ps::set_len(&self.inner) == 0
    }
    /// The peer's MAX_DATA and the bytes we have counted against it.
    pub fn send_credit(&self) -> (u64, u64) {
        ps::set_send_credit(&self.inner)
    }
    /// Our MAX_DATA and the peer's bytes counted against it.
    pub fn recv_credit(&self) -> (u64, u64) {
        ps::set_recv_credit(&self.inner)
    }
    /// The peer's MAX_STREAMS for (bidi, uni) and our MAX_STREAMS for it.
    pub fn stream_limits(&self) -> ([u64; STREAM_KINDS], [u64; STREAM_KINDS]) {
        let (pb, pu, lb, lu) = ps::set_stream_limits(&self.inner);
        ([pb, pu], [lb, lu])
    }
    /// Frame records held for packets in flight.
    pub fn tracked_frames(&self) -> usize {
        ps::set_tracked_frames(&self.inner) as usize
    }
    pub fn crypto_has_data(&self, space: PnSpace) -> bool {
        ps::set_crypto_has_data(&self.inner, space.index() as u64)
    }
    pub fn crypto_on_ack(&mut self, space: PnSpace, off: u64, len: usize) {
        ps::set_crypto_on_ack(&mut self.inner, space.index() as u64, off, len as u64);
    }
    pub fn crypto_on_lost(&mut self, space: PnSpace, off: u64, len: usize) {
        ps::set_crypto_on_lost(&mut self.inner, space.index() as u64, off, len as u64);
    }
    pub fn crypto_read(&mut self, space: PnSpace, out: &mut [u8]) -> usize {
        ps::set_crypto_read(&mut self.inner, space.index() as u64, out) as usize
    }
    pub fn crypto_readable(&self, space: PnSpace) -> u64 {
        ps::set_crypto_readable(&self.inner, space.index() as u64)
    }
    pub fn crypto_write(&mut self, space: PnSpace, data: &[u8]) -> usize {
        ps::set_crypto_write(&mut self.inner, space.index() as u64, data) as usize
    }
    pub fn crypto_write_frame(
        &mut self,
        space: PnSpace,
        out: &mut [u8],
    ) -> Option<(usize, u64, usize)> {
        let (ok, n, off, len) = ps::crypto_write_frame(&mut self.inner, space.index() as u64, out);
        if ok {
            Some((n as usize, off, len as usize))
        } else {
            None
        }
    }
    pub fn send_state(&self, id: u64) -> Option<SendState> {
        ps::set_send_state(&self.inner, id).map(from_send_state)
    }
    pub fn recv_state(&self, id: u64) -> Option<RecvState> {
        ps::set_recv_state(&self.inner, id).map(from_recv_state)
    }
    /// The peer's MAX_STREAM_DATA limit for the send half of `id`, if live.
    pub fn send_max_data(&self, id: u64) -> Option<u64> {
        let n = ps::set_len(&self.inner);
        for i in 0..n {
            let s = ps::stream_at(&self.inner, i);
            if s.id == id && s.has_send {
                return Some(s.s_max);
            }
        }
        None
    }
    pub fn poll_event(&mut self) -> Option<StreamEvent> {
        ps::set_poll_event(&mut self.inner).map(from_stream_event)
    }
    pub fn set_priority(&mut self, id: u64, priority: Priority) -> Result<(), StreamError> {
        ps::set_set_priority(
            &mut self.inner,
            id,
            priority.urgency as u64,
            priority.incremental,
        )
        .map_err(from_stream_err)
    }
    pub fn priority(&self, id: u64) -> Option<Priority> {
        ps::set_priority(&self.inner, id).map(|(u, incremental)| Priority {
            urgency: u as u8,
            incremental,
        })
    }
    pub fn queue_new_connection_id(
        &mut self,
        seq: u64,
        retire_prior_to: u64,
        cid: &[u8],
        reset_token: [u8; frame::RESET_TOKEN_LEN],
    ) -> bool {
        ps::set_queue_new_connection_id(&mut self.inner, seq, retire_prior_to, cid, &reset_token)
    }
    pub fn queue_retire_connection_id(&mut self, seq: u64) -> bool {
        ps::set_queue_retire_connection_id(&mut self.inner, seq)
    }
    pub fn queue_new_token(&mut self, token: &[u8]) -> bool {
        ps::set_queue_new_token(&mut self.inner, token)
    }
    pub fn control_outstanding(&self) -> bool {
        ps::set_control_outstanding(&self.inner)
    }
    pub fn reset_streams(&mut self, peer: PeerParams) -> Result<(), &'static str> {
        ps::set_reset_streams(&mut self.inner, to_peer_params(peer)).map_err(from_params_err)?;
        self.peer = peer;
        Ok(())
    }
    pub fn raise_peer_params(&mut self, peer: PeerParams) -> Result<(), &'static str> {
        ps::set_raise_peer_params(&mut self.inner, to_peer_params(peer))
            .map_err(from_params_err)?;
        self.peer = peer;
        Ok(())
    }
    pub fn open(&mut self, uni: bool) -> Result<u64, StreamError> {
        ps::set_open(&mut self.inner, uni).map_err(from_stream_err)
    }
    pub fn write(&mut self, id: u64, data: &[u8]) -> Result<usize, StreamError> {
        ps::set_write(&mut self.inner, id, data)
            .map(|n| n as usize)
            .map_err(from_stream_err)
    }
    pub fn write_space(&self, id: u64) -> Result<usize, StreamError> {
        ps::set_write_space(&self.inner, id)
            .map(|n| n as usize)
            .map_err(from_stream_err)
    }
    pub fn finish(&mut self, id: u64) -> Result<(), StreamError> {
        ps::set_finish(&mut self.inner, id).map_err(from_stream_err)
    }
    pub fn reset(&mut self, id: u64, error_code: u64) -> Result<(), StreamError> {
        ps::set_reset(&mut self.inner, id, error_code).map_err(from_stream_err)
    }
    pub fn stop_sending(&mut self, id: u64, error_code: u64) -> Result<(), StreamError> {
        ps::set_stop_sending(&mut self.inner, id, error_code).map_err(from_stream_err)
    }
    pub fn read(&mut self, id: u64, out: &mut [u8]) -> Result<ReadOutcome, StreamError> {
        ps::set_read(&mut self.inner, id, out)
            .map(|o| ReadOutcome {
                len: o.len as usize,
                fin: o.fin,
            })
            .map_err(from_stream_err)
    }
    pub fn readable(&self, id: u64) -> Result<u64, StreamError> {
        ps::set_readable(&self.inner, id).map_err(from_stream_err)
    }
    pub fn on_frame(&mut self, f: &Frame<'_>) -> Result<(), TransportError> {
        let (fw, buf): (ps::vesper__warp__FrameW, &[u8]) = match f {
            Frame::Stream(sf) => (
                ps::vesper__warp__FrameW::Stream {
                    stream_id: sf.stream_id,
                    offset: sf.offset,
                    data: span_of(sf.data.len()),
                    fin: sf.fin,
                    has_length: sf.has_length,
                },
                sf.data,
            ),
            Frame::Crypto { offset, data } => (
                ps::vesper__warp__FrameW::Crypto {
                    offset: *offset,
                    data: span_of(data.len()),
                },
                data,
            ),
            Frame::MaxData(max) => (ps::vesper__warp__FrameW::MaxData { max: *max }, &[]),
            Frame::MaxStreamData { stream_id, max } => (
                ps::vesper__warp__FrameW::MaxStreamData {
                    stream_id: *stream_id,
                    max: *max,
                },
                &[],
            ),
            Frame::MaxStreams { uni, max } => (
                ps::vesper__warp__FrameW::MaxStreams {
                    uni: *uni,
                    max: *max,
                },
                &[],
            ),
            Frame::ResetStream {
                stream_id,
                error_code,
                final_size,
            } => (
                ps::vesper__warp__FrameW::ResetStream {
                    stream_id: *stream_id,
                    error_code: *error_code,
                    final_size: *final_size,
                },
                &[],
            ),
            Frame::StopSending {
                stream_id,
                error_code,
            } => (
                ps::vesper__warp__FrameW::StopSending {
                    stream_id: *stream_id,
                    error_code: *error_code,
                },
                &[],
            ),
            Frame::DataBlocked(limit) => {
                (ps::vesper__warp__FrameW::DataBlocked { limit: *limit }, &[])
            }
            Frame::StreamDataBlocked { stream_id, limit } => (
                ps::vesper__warp__FrameW::StreamDataBlocked {
                    stream_id: *stream_id,
                    limit: *limit,
                },
                &[],
            ),
            Frame::StreamsBlocked { uni, limit } => (
                ps::vesper__warp__FrameW::StreamsBlocked {
                    uni: *uni,
                    limit: *limit,
                },
                &[],
            ),
            Frame::HandshakeDone => (ps::vesper__warp__FrameW::HandshakeDone, &[]),
            _ => return Ok(()),
        };
        ps::set_on_frame(&mut self.inner, fw, buf).map_err(from_transport_err)
    }
    pub fn set_peer_params(&mut self, peer: PeerParams) -> Result<(), &'static str> {
        ps::set_set_peer_params(&mut self.inner, to_peer_params(peer)).map_err(from_params_err)?;
        self.peer = peer;
        Ok(())
    }
    pub const fn peer_params(&self) -> &PeerParams {
        &self.peer
    }
    pub fn queue_handshake_done(&mut self) {
        ps::set_queue_handshake_done(&mut self.inner);
    }
    pub fn handshake_done_acked(&self) -> bool {
        ps::set_handshake_done_acked(&self.inner)
    }
    pub fn on_crypto_frame(
        &mut self,
        space: PnSpace,
        offset: u64,
        data: &[u8],
    ) -> Result<(), TransportError> {
        ps::set_on_crypto_frame(&mut self.inner, space.index() as u64, offset, data)
            .map_err(from_transport_err)
    }
    pub fn has_pending(&mut self) -> bool {
        ps::set_has_pending(&mut self.inner)
    }
    pub fn fill(&mut self, out: &mut [u8], record: &mut PacketFrames) -> usize {
        ps::frames_clear(&mut self.scratch);
        let n = ps::set_fill(&mut self.inner, out, &mut self.scratch) as usize;
        record.clear();
        let count = ps::frames_len(&self.scratch);
        for i in 0..count {
            if !record.is_full() {
                record.push(from_sent_frame(ps::frames_at(&self.scratch, i)));
            }
        }
        n
    }
    pub fn commit(&mut self, pn: u64, record: &PacketFrames) {
        fill_port_rec(&mut self.scratch, record);
        ps::set_commit(&mut self.inner, pn, &self.scratch);
    }
    pub fn requeue(&mut self, record: &PacketFrames) {
        fill_port_rec(&mut self.scratch, record);
        ps::set_requeue(&mut self.inner, &self.scratch);
    }
    pub fn on_all_packets_lost(&mut self) {
        ps::set_on_all_packets_lost(&mut self.inner);
    }
    pub fn on_packet_acked(&mut self, pn: u64) {
        ps::set_on_packet_acked(&mut self.inner, pn);
    }
    pub fn on_packet_lost(&mut self, pn: u64) {
        ps::set_on_packet_lost(&mut self.inner, pn);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_buf_retransmits_only_unacked_lost_bytes() {
        let mut s = SendBuf::new(16);
        assert_eq!(s.write(&[1; 20]), 16);
        assert_eq!(s.take_new(10), (0, 10));
        s.on_ack(4, 2);
        s.on_lost(0, 10);
        assert_eq!(s.next_lost(100), Some((0, 4)));
        assert_eq!(s.next_lost(100), Some((6, 4)));
        assert_eq!(s.next_lost(100), None);
        s.on_ack(0, 10);
        assert_eq!(s.acked_prefix(), 10);
        assert_eq!(s.free_space(), 10);
    }

    #[test]
    fn recv_buf_reassembles_with_wrap() {
        let mut r = RecvBuf::new(8);
        r.insert(4, b"efgh").unwrap();
        assert_eq!(r.readable(), 0);
        r.insert(0, b"abcd").unwrap();
        let mut out = [0u8; 6];
        assert_eq!(r.read(&mut out), 6);
        assert_eq!(&out, b"abcdef");
        r.insert(8, b"ijkl").unwrap();
        assert_eq!(r.insert(12, b"xxxx"), Err(WindowExceeded));
        let mut out = [0u8; 8];
        assert_eq!(r.read(&mut out), 6);
        assert_eq!(&out[..6], b"ghijkl");
    }
}
