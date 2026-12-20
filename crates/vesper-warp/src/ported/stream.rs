//! [`crate::stream`]'s byte buffers, §3 state machines and stream-layer
//! checks forwarded to `packages/vesper-warp/src/stream.ves`. The wrapper owns each ring
//! and its bitmaps (one bit per ring byte) and lends them; the offsets are
//! the Vesper `SendSt` / `RecvSt` mirrors.

use super::binding::{self as b, repr};
use vesper_port_abi::Word;

use crate::TransportErrorCode;
use crate::stream::{
    MAX_FRAMES_PER_PACKET, PeerParams, RecvState, SendState, StreamConfig, WindowExceeded,
};

/// Ring bytes one bitmap word covers.
const BITS_PER_WORD: usize = u64::BITS as usize;

fn words(cap: usize) -> Box<[u64]> {
    vec![0; cap.div_ceil(BITS_PER_WORD)].into_boxed_slice()
}

/// The bytes of one stream (or CRYPTO stream) the peer has not
/// acknowledged, in a fixed ring.
///
/// Offsets: `[0, base)` acknowledged and freed; `[base, next)` sent, each
/// byte acknowledged, lost (to resend) or in flight; `[next, end)` written
/// but never sent.
#[derive(Debug, Clone)]
pub struct SendBuf {
    data: Box<[u8]>,
    acked: Box<[u64]>,
    lost: Box<[u64]>,
    st: repr::SendSt,
}

impl SendBuf {
    pub fn new(capacity: usize) -> Self {
        Self {
            data: vec![0; capacity].into_boxed_slice(),
            acked: words(capacity),
            lost: words(capacity),
            st: b::send_buf_new(capacity as u64),
        }
    }
    pub fn capacity(&self) -> usize {
        self.data.len()
    }
    /// Lowest offset not yet acknowledged.
    pub const fn acked_prefix(&self) -> u64 {
        self.st.base
    }
    /// Offset one past the highest byte ever sent.
    pub const fn sent_offset(&self) -> u64 {
        self.st.next
    }
    /// Offset one past the last byte written.
    pub const fn written(&self) -> u64 {
        self.st.end
    }
    /// Bytes buffered (unacknowledged or unsent).
    pub const fn buffered(&self) -> u64 {
        self.st.end - self.st.base
    }
    pub fn free_space(&self) -> usize {
        b::send_buf_free_space(&self.st) as usize
    }
    /// Copies as much of `data` as fits; returns the bytes accepted.
    pub fn write(&mut self, data: &[u8]) -> usize {
        b::send_buf_write(&mut self.st, &mut self.data, data) as usize
    }
    pub const fn has_lost(&self) -> bool {
        self.st.lost_hint < self.st.next
    }
    /// Takes up to `max` bytes of the lowest lost range for retransmission.
    pub fn next_lost(&mut self, max: usize) -> Option<(u64, usize)> {
        let r = b::send_buf_next_lost(&mut self.st, &mut self.lost, max as u64);
        r.has.get().then_some((r.off, r.len as usize))
    }
    /// Bytes written but never sent.
    pub const fn unsent(&self) -> u64 {
        self.st.end - self.st.next
    }
    /// Takes up to `max` never-sent bytes; returns their offset and length.
    pub fn take_new(&mut self, max: u64) -> (u64, usize) {
        let r = b::send_buf_take_new(&mut self.st, max);
        (r.off, r.len as usize)
    }
    /// Copies buffered bytes at `off` (within `[base, end)`) into `out`.
    pub fn copy_out(&self, off: u64, out: &mut [u8]) {
        debug_assert!(off >= self.st.base && off + out.len() as u64 <= self.st.end);
        b::send_buf_copy_out(&self.data, off, out);
    }
    /// The peer acknowledged `[off, off + len)`; frees the acknowledged
    /// prefix.
    pub fn on_ack(&mut self, off: u64, len: usize) {
        b::send_buf_on_ack(
            &mut self.st,
            &mut self.acked,
            &mut self.lost,
            off,
            len as u64,
        );
    }
    /// `[off, off + len)` was in a lost packet: its unacknowledged bytes
    /// are queued for retransmission.
    pub fn on_lost(&mut self, off: u64, len: usize) {
        b::send_buf_on_lost(&mut self.st, &mut self.lost, &self.acked, off, len as u64);
    }
    /// Drops every buffered byte (after RESET_STREAM); nothing more is sent.
    pub(crate) fn discard(&mut self) {
        b::send_buf_discard(&mut self.st, &mut self.acked, &mut self.lost);
    }
    /// Back to empty at offset 0, for reuse by another stream.
    pub(crate) fn reset_for_reuse(&mut self) {
        b::send_buf_reset_for_reuse(&mut self.st, &mut self.acked, &mut self.lost);
    }
}

/// Reassembles one stream's (or CRYPTO stream's) data. Holds exactly one
/// window: offsets `[read, read + capacity)`.
#[derive(Debug, Clone)]
pub struct RecvBuf {
    data: Box<[u8]>,
    have: Box<[u64]>,
    st: repr::RecvSt,
}

impl RecvBuf {
    pub fn new(capacity: usize) -> Self {
        Self {
            data: vec![0; capacity].into_boxed_slice(),
            have: words(capacity),
            st: b::recv_buf_new(capacity as u64),
        }
    }
    pub fn capacity(&self) -> usize {
        self.data.len()
    }
    /// Offset the application has read up to.
    pub const fn read_offset(&self) -> u64 {
        self.st.read
    }
    /// One past the highest offset received.
    pub const fn highest(&self) -> u64 {
        self.st.highest
    }
    /// Contiguous bytes ready to read.
    pub const fn readable(&self) -> u64 {
        self.st.contig - self.st.read
    }
    /// One past the last contiguously received byte.
    pub const fn contiguous(&self) -> u64 {
        self.st.contig
    }
    /// Stores `data` at `off`. Bytes already read are ignored, duplicates
    /// overwrite (RFC 9000 §2.2 lets an endpoint assume they are equal).
    pub fn insert(&mut self, off: u64, data: &[u8]) -> Result<(), WindowExceeded> {
        if b::recv_buf_insert(&mut self.st, &mut self.data, &mut self.have, off, data) {
            Ok(())
        } else {
            Err(WindowExceeded)
        }
    }
    /// Reads contiguous bytes into `out`; returns the count.
    pub fn read(&mut self, out: &mut [u8]) -> usize {
        b::recv_buf_read(&mut self.st, &self.data, &mut self.have, out) as usize
    }
    pub(crate) fn reset_for_reuse(&mut self) {
        b::recv_buf_reset_for_reuse(&mut self.st, &mut self.have);
    }
}

// ---------------------------------------------------------------------------
// The §3 state machines and stream-layer checks (`stream.ves`).

/// [`SendStream::state`](crate::stream::SendStream::state) of a send half
/// with these flags over `buf`.
pub(crate) fn send_state(flags: &repr::SendFlags, buf: &SendBuf) -> SendState {
    match b::send_stream_state(flags, &buf.st) {
        b::SendState::Ready => SendState::Ready,
        b::SendState::Send => SendState::Send,
        b::SendState::DataSent => SendState::DataSent,
        b::SendState::DataRecvd => SendState::DataRecvd,
        b::SendState::ResetSent => SendState::ResetSent,
        b::SendState::ResetRecvd => SendState::ResetRecvd,
    }
}

/// New bytes of `buf` sendable under the peer's `max_data`.
pub(crate) fn send_credit(max_data: u64, buf: &SendBuf) -> u64 {
    b::send_stream_credit(max_data, &buf.st)
}

/// Whether the FIN of a send half with these flags is due.
pub(crate) fn send_fin_due(flags: &repr::SendFlags, buf: &SendBuf) -> bool {
    b::send_stream_fin_due(flags, &buf.st)
}

/// [`RecvStream::state`](crate::stream::RecvStream::state) of a receive
/// half with these flags over `buf`.
pub(crate) fn recv_state(flags: &repr::RecvFlags, buf: &RecvBuf) -> RecvState {
    match b::recv_stream_state(flags, &buf.st) {
        b::RecvState::Recv => RecvState::Recv,
        b::RecvState::SizeKnown => RecvState::SizeKnown,
        b::RecvState::DataRecvd => RecvState::DataRecvd,
        b::RecvState::DataRead => RecvState::DataRead,
        b::RecvState::ResetRecvd => RecvState::ResetRecvd,
        b::RecvState::ResetRead => RecvState::ResetRead,
    }
}

pub(crate) const fn recv_error(e: b::RecvErr) -> TransportErrorCode {
    match e {
        b::RecvErr::FrameEncoding => TransportErrorCode::FrameEncodingError,
        b::RecvErr::FinalSize => TransportErrorCode::FinalSizeError,
        b::RecvErr::FlowControl => TransportErrorCode::FlowControlError,
    }
}

/// A STREAM frame's checks; its end offset.
pub(crate) fn recv_check_data(
    off: u64,
    len: u64,
    fin: bool,
    flags: &repr::RecvFlags,
    highest: u64,
    max_data: u64,
) -> Result<u64, TransportErrorCode> {
    b::recv_stream_check_data(off, len, fin, flags, highest, max_data).map_err(recv_error)
}

/// A RESET_STREAM's final-size and flow-control checks.
pub(crate) fn recv_check_reset(
    final_size: u64,
    flags: &repr::RecvFlags,
    highest: u64,
    max_data: u64,
) -> Result<(), TransportErrorCode> {
    b::recv_stream_check_reset(final_size, flags, highest, max_data).map_err(recv_error)
}

/// [`StreamConfig::validate`].
pub(crate) fn config_check(cfg: &StreamConfig) -> Result<(), &'static str> {
    let c = repr::StreamCfg {
        max_streams_bidi: cfg.max_streams_bidi,
        max_streams_uni: cfg.max_streams_uni,
        stream_window: Word::new(cfg.stream_window),
        send_buffer: Word::new(cfg.send_buffer),
        conn_window: cfg.conn_window,
        crypto_buffer: Word::new(cfg.crypto_buffer),
        tracked_frames: cfg.tracked_frames as u64,
    };
    b::stream_config_check(&c, MAX_FRAMES_PER_PACKET as u64).map_err(|e| match e {
        b::CfgErr::EmptyBuffers => "stream buffers must be non-empty",
        b::CfgErr::CryptoBufferTooSmall => {
            "crypto_buffer must be at least 4096 bytes (RFC 9000 §7.5)"
        }
        b::CfgErr::LimitsOutOfRange => "stream limits out of range",
        b::CfgErr::TooManyStreams => "at most 65536 concurrent streams per direction",
        b::CfgErr::TooFewTrackedFrames => "tracked_frames must hold at least one packet's frames",
    })
}

const fn peer_params(p: &PeerParams) -> repr::PeerParams {
    repr::PeerParams {
        initial_max_data: p.initial_max_data,
        initial_max_stream_data_bidi_local: p.initial_max_stream_data_bidi_local,
        initial_max_stream_data_bidi_remote: p.initial_max_stream_data_bidi_remote,
        initial_max_stream_data_uni: p.initial_max_stream_data_uni,
        initial_max_streams_bidi: p.initial_max_streams_bidi,
        initial_max_streams_uni: p.initial_max_streams_uni,
    }
}

const fn peer_error(e: b::PeerErr) -> &'static str {
    match e {
        b::PeerErr::Reduced => "the server reduced a remembered transport parameter",
        b::PeerErr::LimitsOutOfRange => "peer stream limits out of range",
    }
}

/// The peer's stream limits fit a MAX_STREAMS frame.
pub(crate) fn peer_limits_check(peer: &PeerParams) -> Result<(), &'static str> {
    b::stream_peer_limits_check(&peer_params(peer)).map_err(peer_error)
}

/// 0-RTT accepted: `new` may not reduce `old` (RFC 9000 §7.4.1).
pub(crate) fn peer_raise_check(old: &PeerParams, new: &PeerParams) -> Result<(), &'static str> {
    b::stream_peer_raise_check(&peer_params(old), &peer_params(new)).map_err(peer_error)
}

/// The peer's initial credit for a send half: `local` when we opened the
/// stream, `uni` when it is unidirectional.
pub(crate) fn send_credit_for(peer: &PeerParams, local: bool, uni: bool) -> u64 {
    b::stream_send_credit(&peer_params(peer), local, uni)
}
