//! Records the Rust Warp `StreamSet` as a golden of `calls v1` rows (see docs/maintenance/record-and-replay.md)
//! that `tests/goldens/warp-streams` replays against the Vesper package `@vesper/warp-streams`.
//!
//! A seeded generator drives a `StreamSet` through random but plausible connections: both roles, small
//! windows and buffers so that rings wrap, credit runs out, records are evicted and events are dropped, and
//! peer frames that are mostly valid and sometimes violations. Every call becomes one row: its operation, its
//! arguments, `->`, `ok` or `err`, and the tokens of the result. A `new` row starts a connection; rows are in
//! the order the calls were made.
//!
//! Usage: `oracle-record-warp-streams OUT.calls [SESSIONS] [OPS]`

use std::collections::HashMap;
use std::fmt::Write as _;

use vesper_warp::PnSpace;
use vesper_warp::frame::Frame;
use vesper_warp::stream::{
    PacketFrames, PeerParams, Priority, Role, SentFrame, StreamConfig, StreamError, StreamEvent,
    StreamSet, TransportError,
};

const DEFAULT_SESSIONS: usize = 6;
const DEFAULT_OPS: usize = 1400;
const SEED: u64 = 0x5eed_5712_ea45_0001;
/// A state row follows every this many operations.
const STATE_EVERY: usize = 9;
const TOKEN_LEN: usize = 24;
const STREAM_ID_UNI_BIT: u64 = 2;
const STREAM_ID_INDEX_SHIFT: u32 = 2;
const RESET_TOKEN_LEN: usize = 16;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { (self.next() >> 11) % n }
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len() as u64) as usize]
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

enum Tok {
    N(u64),
    W(Vec<u64>),
    S(Vec<u8>),
}

fn n(v: u64) -> Tok {
    Tok::N(v)
}

fn b(v: bool) -> Tok {
    Tok::N(u64::from(v))
}

fn text(t: &Tok, out: &mut String) {
    match t {
        Tok::N(v) => {
            let _ = write!(out, "n{v:x}");
        }
        Tok::W(ws) => {
            out.push('w');
            for (i, w) in ws.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{w:x}");
            }
        }
        Tok::S(bytes) => {
            out.push('s');
            for byte in bytes {
                let _ = write!(out, "{byte:02x}");
            }
        }
    }
}

fn tokens(ts: &[Tok]) -> String {
    let mut s = String::new();
    for t in ts {
        s.push(' ');
        text(t, &mut s);
    }
    s
}

fn stream_error(e: StreamError) -> Vec<Tok> {
    let (tag, a, c) = match e {
        StreamError::UnknownStream(id) => (0, id, 0),
        StreamError::NotWritable(id) => (1, id, 0),
        StreamError::NotReadable(id) => (2, id, 0),
        StreamError::StreamLimit { uni } => (3, u64::from(uni), 0),
        StreamError::Finished(id) => (4, id, 0),
        StreamError::Reset {
            stream_id,
            error_code,
        } => (5, stream_id, error_code),
        StreamError::BadErrorCode => (6, 0, 0),
        StreamError::BadPriority(u) => (7, u64::from(u), 0),
    };
    vec![n(tag), n(a), n(c)]
}

fn transport_error(e: TransportError) -> Vec<Tok> {
    vec![n(e.code.code()), n(e.frame_type)]
}

fn sent_words(frames: &PacketFrames) -> Vec<u64> {
    let mut w = Vec::new();
    for f in frames.frames() {
        let (tag, a, b, c, d) = match *f {
            SentFrame::Stream {
                stream_id,
                offset,
                len,
                fin,
            } => (0, stream_id, offset, u64::from(len), u64::from(fin)),
            SentFrame::Crypto { space, offset, len } => {
                (1, space.index() as u64, offset, u64::from(len), 0)
            }
            SentFrame::ResetStream { stream_id } => (2, stream_id, 0, 0, 0),
            SentFrame::StopSending { stream_id } => (3, stream_id, 0, 0, 0),
            SentFrame::MaxData => (4, 0, 0, 0, 0),
            SentFrame::MaxStreamData { stream_id } => (5, stream_id, 0, 0, 0),
            SentFrame::MaxStreams { uni } => (6, u64::from(uni), 0, 0, 0),
            SentFrame::DataBlocked { limit } => (7, limit, 0, 0, 0),
            SentFrame::StreamDataBlocked { stream_id, limit } => (8, stream_id, limit, 0, 0),
            SentFrame::StreamsBlocked { uni, limit } => (9, u64::from(uni), limit, 0, 0),
            SentFrame::HandshakeDone => (10, 0, 0, 0, 0),
            SentFrame::NewConnectionId { seq } => (11, seq, 0, 0, 0),
            SentFrame::RetireConnectionId { seq } => (12, seq, 0, 0, 0),
            SentFrame::NewToken => (13, 0, 0, 0, 0),
        };
        w.extend_from_slice(&[tag, a, b, c, d]);
    }
    w
}

fn peer_words(p: &PeerParams) -> Vec<u64> {
    vec![
        p.initial_max_data,
        p.initial_max_stream_data_bidi_local,
        p.initial_max_stream_data_bidi_remote,
        p.initial_max_stream_data_uni,
        p.initial_max_streams_bidi,
        p.initial_max_streams_uni,
    ]
}

fn config_words(c: &StreamConfig) -> Vec<u64> {
    vec![
        c.max_streams_bidi,
        c.max_streams_uni,
        u64::from(c.stream_window),
        u64::from(c.send_buffer),
        c.conn_window,
        u64::from(c.crypto_buffer),
        c.tracked_frames as u64,
        c.event_capacity as u64,
    ]
}

fn params_error(e: &str) -> u64 {
    match e {
        "the server reduced a remembered transport parameter" => 0,
        "peer stream limits out of range" => 1,
        "peer transport parameters after streams were opened" => 2,
        other => panic!("unknown parameter error {other}"),
    }
}

fn config_error(e: &str) -> u64 {
    match e {
        "stream buffers must be non-empty" => 0,
        "crypto_buffer must be at least 4096 bytes (RFC 9000 §7.5)" => 1,
        "stream limits out of range" => 2,
        "at most 65536 concurrent streams per direction" => 3,
        "tracked_frames must hold at least one packet's frames" => 4,
        other => panic!("unknown configuration error {other}"),
    }
}

/// What the generator knows of a stream, to make plausible frames.
#[derive(Clone, Copy, Default)]
struct Known {
    next_offset: u64,
    credit: u64,
    fin_sent: bool,
}

struct Rec {
    out: String,
    rng: Rng,
    set: Option<StreamSet>,
    server: bool,
    ids: Vec<u64>,
    known: HashMap<u64, Known>,
    outstanding: Vec<u64>,
    next_pn: u64,
    peer_data: u64,
    peer_streams: [u64; 2],
    rows: usize,
}

impl Rec {
    fn row(&mut self, op: &str, args: &[Tok], ok: bool, result: &[Tok]) {
        self.out.push_str(op);
        self.out.push_str(&tokens(args));
        self.out.push_str(if ok { " -> ok" } else { " -> err" });
        self.out.push_str(&tokens(result));
        self.out.push('\n');
        self.rows += 1;
    }

    fn set(&mut self) -> &mut StreamSet {
        self.set.as_mut().expect("a connection")
    }

    fn new_session(&mut self, cfg: StreamConfig, peer: PeerParams, server: bool) -> bool {
        self.server = server;
        self.ids.clear();
        self.known.clear();
        self.outstanding.clear();
        self.next_pn = 0;
        self.peer_data = peer.initial_max_data;
        self.peer_streams = [peer.initial_max_streams_bidi, peer.initial_max_streams_uni];
        let role = if server { Role::Server } else { Role::Client };
        let args = [
            b(server),
            Tok::W(config_words(&cfg)),
            Tok::W(peer_words(&peer)),
        ];
        match StreamSet::new(role, cfg, peer) {
            Ok(set) => {
                self.set = Some(set);
                self.row("new", &args, true, &[]);
                true
            }
            Err(e) => {
                self.set = None;
                self.row("new", &args, false, &[n(config_error(e))]);
                false
            }
        }
    }

    fn state(&mut self) {
        let s = self.set();
        let st = s.stats();
        let (tx_max, tx_sent) = s.send_credit();
        let (rx_max, rx_high) = s.recv_credit();
        let (peer_limits, local_limits) = s.stream_limits();
        let words = vec![
            st.streams_opened_local,
            st.streams_opened_remote,
            st.streams_closed,
            st.stream_bytes_sent,
            st.stream_bytes_retransmitted,
            st.stream_bytes_received,
            st.stream_frames_lost,
            st.crypto_bytes_sent,
            st.control_frames_sent,
            st.control_frames_lost,
            st.blocked_frames_sent,
            st.packets_acked,
            st.packets_lost,
            st.records_evicted,
            st.events_dropped,
            tx_max,
            tx_sent,
            rx_max,
            rx_high,
            peer_limits[0],
            peer_limits[1],
            local_limits[0],
            local_limits[1],
            s.tracked_frames() as u64,
            s.len() as u64,
            u64::from(s.handshake_done_acked()),
            u64::from(s.control_outstanding()),
        ];
        self.row("state", &[], true, &[Tok::W(words)]);
    }

    fn stream_states(&mut self, id: u64) {
        let (send, recv) = {
            let s = self.set();
            (s.send_state(id), s.recv_state(id))
        };
        self.row(
            "send_state",
            &[n(id)],
            true,
            &[n(send.map_or(0, |s| s as u64 + 1))],
        );
        self.row(
            "recv_state",
            &[n(id)],
            true,
            &[n(recv.map_or(0, |s| s as u64 + 1))],
        );
    }

    fn pick_id(&mut self) -> u64 {
        if self.ids.is_empty() || self.rng.chance(4) {
            // A stream that may not exist.
            let uni = self.rng.below(2);
            let local = self.rng.below(2);
            let init = u64::from(self.server == (local == 1));
            return (self.rng.below(6) << STREAM_ID_INDEX_SHIFT) | (uni * STREAM_ID_UNI_BIT) | init;
        }
        let i = self.rng.below(self.ids.len() as u64) as usize;
        self.ids[i]
    }

    fn note(&mut self, id: u64) {
        if !self.ids.contains(&id) {
            self.ids.push(id);
        }
    }

    fn open(&mut self) {
        let uni = self.rng.chance(35);
        let r = self.set().open(uni);
        match r {
            Ok(id) => {
                self.note(id);
                self.known.entry(id).or_default();
                self.row("open", &[b(uni)], true, &[n(id)]);
            }
            Err(e) => self.row("open", &[b(uni)], false, &stream_error(e)),
        }
    }

    fn write(&mut self) {
        let id = self.pick_id();
        let len = self.rng.pick(&[1usize, 3, 8, 20, 40, 90, 200]);
        let data = self.rng.bytes(len);
        let r = self.set().write(id, &data);
        match r {
            Ok(k) => self.row("write", &[n(id), Tok::S(data)], true, &[n(k as u64)]),
            Err(e) => self.row("write", &[n(id), Tok::S(data)], false, &stream_error(e)),
        }
    }

    fn unit(&mut self, op: &str, id: u64, extra: Option<u64>, r: Result<(), StreamError>) {
        let mut args = vec![n(id)];
        if let Some(x) = extra {
            args.push(n(x));
        }
        match r {
            Ok(()) => self.row(op, &args, true, &[]),
            Err(e) => self.row(op, &args, false, &stream_error(e)),
        }
    }

    fn read(&mut self) {
        let id = self.pick_id();
        let cap = self.rng.pick(&[1usize, 4, 16, 50, 130]);
        let mut buf = vec![0u8; cap];
        let r = self.set().read(id, &mut buf);
        match r {
            Ok(o) => {
                buf.truncate(o.len);
                self.row(
                    "read",
                    &[n(id), n(cap as u64)],
                    true,
                    &[n(o.len as u64), b(o.fin), Tok::S(buf)],
                );
            }
            Err(e) => self.row("read", &[n(id), n(cap as u64)], false, &stream_error(e)),
        }
    }

    fn error_code(&mut self) -> u64 {
        if self.rng.chance(3) {
            u64::MAX
        } else {
            self.rng.below(300)
        }
    }

    /// A frame from the peer.
    fn peer_frame(&mut self) {
        let server = self.server;
        let tag = self.rng.below(100);
        // Peer-initiated ids mostly, some of ours.
        let mut id = self.pick_id();
        if self.rng.chance(60) {
            let uni = self.rng.below(2);
            let index = self.rng.below(7);
            id = (index << STREAM_ID_INDEX_SHIFT) | (uni * STREAM_ID_UNI_BIT) | u64::from(!server);
        }
        let (words, data): (Vec<u64>, Vec<u8>) = match tag {
            0..=44 => {
                let k = self.known.get(&id).copied().unwrap_or_default();
                let len = self.rng.pick(&[0usize, 1, 5, 12, 30, 70]);
                let mut offset = k.next_offset;
                if self.rng.chance(15) {
                    offset = offset.saturating_sub(self.rng.below(20));
                } else if self.rng.chance(10) {
                    offset += self.rng.below(60);
                }
                let fin = self.rng.chance(12);
                let has_length = !self.rng.chance(10);
                (
                    vec![0, id, offset, u64::from(fin) | (u64::from(has_length) << 1)],
                    self.rng.bytes(len),
                )
            }
            45..=52 => (
                vec![1, id, self.error_code(), self.rng.below(300)],
                Vec::new(),
            ),
            53..=58 => (vec![2, id, self.error_code()], Vec::new()),
            59..=68 => {
                let k = self.known.get(&id).copied().unwrap_or_default();
                (vec![3, id, k.credit + self.rng.below(200)], Vec::new())
            }
            69..=71 => (vec![4, id, self.rng.below(500)], Vec::new()),
            72..=79 => {
                self.peer_data += self.rng.below(400);
                (vec![5, self.peer_data], Vec::new())
            }
            80..=86 => {
                let uni = self.rng.below(2);
                self.peer_streams[uni as usize] += self.rng.below(3);
                (vec![6, uni, self.peer_streams[uni as usize]], Vec::new())
            }
            87..=89 => (vec![7, self.rng.below(900)], Vec::new()),
            90..=92 => (vec![8, self.rng.below(2), self.rng.below(12)], Vec::new()),
            93..=96 => (vec![9, self.rng.below(40)], {
                let k = self.rng.pick(&[1usize, 9, 33]);
                self.rng.bytes(k)
            }),
            _ => (vec![10], Vec::new()),
        };
        let frame = match words[0] {
            0 => Frame::Stream(vesper_warp::frame::StreamFrame {
                stream_id: words[1],
                offset: words[2],
                data: &data,
                fin: words[3] & 1 != 0,
                has_length: words[3] & 2 != 0,
            }),
            1 => Frame::ResetStream {
                stream_id: words[1],
                error_code: words[2],
                final_size: words[3],
            },
            2 => Frame::StopSending {
                stream_id: words[1],
                error_code: words[2],
            },
            3 => Frame::MaxStreamData {
                stream_id: words[1],
                max: words[2],
            },
            4 => Frame::StreamDataBlocked {
                stream_id: words[1],
                limit: words[2],
            },
            5 => Frame::MaxData(words[1]),
            6 => Frame::MaxStreams {
                uni: words[1] == 1,
                max: words[2],
            },
            7 => Frame::DataBlocked(words[1]),
            8 => Frame::StreamsBlocked {
                uni: words[1] == 1,
                limit: words[2],
            },
            9 => Frame::Crypto {
                offset: words[1],
                data: &data,
            },
            _ => Frame::HandshakeDone,
        };
        let r = self.set().on_frame(&frame);
        let args = [Tok::W(words.clone()), Tok::S(data.clone())];
        match r {
            Ok(()) => {
                self.row("on_frame", &args, true, &[]);
                self.learn(&words, data.len() as u64);
            }
            Err(e) => self.row("on_frame", &args, false, &transport_error(e)),
        }
    }

    /// Remembers what an accepted frame told about a stream.
    fn learn(&mut self, words: &[u64], len: u64) {
        match words[0] {
            0 => {
                let id = words[1];
                self.note(id);
                let k = self.known.entry(id).or_default();
                if words[2] == k.next_offset {
                    k.next_offset += len;
                }
                if words[3] & 1 != 0 {
                    k.fin_sent = true;
                }
            }
            1 | 2 | 4 => self.note(words[1]),
            3 => {
                let id = words[1];
                self.note(id);
                let k = self.known.entry(id).or_default();
                k.credit = k.credit.max(words[2]);
            }
            _ => {}
        }
    }

    fn fill(&mut self) {
        let cap = self.rng.pick(&[12usize, 20, 40, 64, 100, 160, 400]);
        let mut buf = vec![0u8; cap];
        let mut rec = PacketFrames::default();
        let len = self.set().fill(&mut buf, &mut rec);
        buf.truncate(len);
        let words = sent_words(&rec);
        let count = rec.frames().len() as u64;
        self.row(
            "fill",
            &[n(cap as u64)],
            true,
            &[n(len as u64), Tok::S(buf), n(count), Tok::W(words.clone())],
        );
        if count == 0 {
            return;
        }
        if self.rng.chance(92) {
            self.next_pn += 1 + self.rng.below(3);
            let pn = self.next_pn;
            self.set().commit(pn, &rec);
            self.outstanding.push(pn);
            self.row("commit", &[n(pn), Tok::W(words)], true, &[]);
        } else {
            self.set().requeue(&rec);
            self.row("requeue", &[Tok::W(words)], true, &[]);
        }
    }

    fn ack_or_lose(&mut self) {
        let lose = self.rng.chance(40);
        let pn = if !self.outstanding.is_empty() && self.rng.chance(92) {
            let i = self.rng.below(self.outstanding.len() as u64) as usize;
            self.outstanding.remove(i)
        } else {
            self.rng.below(self.next_pn + 3)
        };
        if lose {
            self.set().on_packet_lost(pn);
            self.row("lost", &[n(pn)], true, &[]);
        } else {
            self.set().on_packet_acked(pn);
            self.row("acked", &[n(pn)], true, &[]);
        }
    }

    fn poll_event(&mut self) {
        let ev = self.set().poll_event();
        let (kind, a, c) = match ev {
            None => (0, 0, 0),
            Some(StreamEvent::Opened(id)) => (1, id, 0),
            Some(StreamEvent::Readable(id)) => (2, id, 0),
            Some(StreamEvent::Writable(id)) => (3, id, 0),
            Some(StreamEvent::Reset {
                stream_id,
                error_code,
            }) => (4, stream_id, error_code),
            Some(StreamEvent::StopSending {
                stream_id,
                error_code,
            }) => (5, stream_id, error_code),
            Some(StreamEvent::Finished(id)) => (6, id, 0),
        };
        self.row("poll_event", &[], true, &[n(kind), n(a), n(c)]);
    }

    fn control(&mut self) {
        match self.rng.below(7) {
            0 => {
                let seq = self.rng.below(12);
                let retire = self.rng.below(seq + 2);
                let len = self.rng.pick(&[0usize, 4, 8, 20, 21]);
                let cid = self.rng.bytes(len);
                let token = self.rng.bytes(RESET_TOKEN_LEN);
                let mut t = [0u8; RESET_TOKEN_LEN];
                t.copy_from_slice(&token);
                let ok = self.set().queue_new_connection_id(seq, retire, &cid, t);
                self.row(
                    "queue_new_connection_id",
                    &[n(seq), n(retire), Tok::S(cid), Tok::S(token)],
                    true,
                    &[b(ok)],
                );
            }
            1 => {
                let seq = self.rng.below(12);
                let ok = self.set().queue_retire_connection_id(seq);
                self.row("queue_retire_connection_id", &[n(seq)], true, &[b(ok)]);
            }
            2 => {
                let len = self.rng.pick(&[0usize, 5, TOKEN_LEN, 128, 129]);
                let token = self.rng.bytes(len);
                let ok = self.set().queue_new_token(&token);
                self.row("queue_new_token", &[Tok::S(token)], true, &[b(ok)]);
            }
            3 => {
                self.set().queue_handshake_done();
                self.row("queue_handshake_done", &[], true, &[]);
            }
            4 => {
                let space = self.rng.below(3);
                let k = self.rng.pick(&[1usize, 7, 40]);
                let data = self.rng.bytes(k);
                let offset = self.rng.below(60);
                let r = self
                    .set()
                    .on_crypto_frame(PnSpace::ALL[space as usize], offset, &data);
                let args = [n(space), n(offset), Tok::S(data)];
                match r {
                    Ok(()) => self.row("on_crypto_frame", &args, true, &[]),
                    Err(e) => self.row("on_crypto_frame", &args, false, &transport_error(e)),
                }
            }
            5 => {
                let space = self.rng.below(3);
                let k = self.rng.pick(&[1usize, 9, 30]);
                let data = self.rng.bytes(k);
                let k = self
                    .set()
                    .crypto_mut(PnSpace::ALL[space as usize])
                    .write(&data);
                self.row(
                    "crypto_write",
                    &[n(space), Tok::S(data)],
                    true,
                    &[n(k as u64)],
                );
            }
            _ => {
                let space = self.rng.below(3);
                let cap = self.rng.pick(&[1usize, 8, 32]);
                let mut buf = vec![0u8; cap];
                let c = self.set().crypto_mut(PnSpace::ALL[space as usize]);
                let readable = c.readable();
                let k = c.read(&mut buf);
                buf.truncate(k);
                self.row(
                    "crypto_read",
                    &[n(space), n(cap as u64)],
                    true,
                    &[n(readable), n(k as u64), Tok::S(buf)],
                );
            }
        }
    }

    fn priority(&mut self) {
        let id = self.pick_id();
        let urgency = if self.rng.chance(5) {
            9
        } else {
            self.rng.below(8)
        };
        let incremental = self.rng.chance(50);
        let r = self.set().set_priority(
            id,
            Priority {
                urgency: urgency as u8,
                incremental,
            },
        );
        let args = [n(id), n(urgency), b(incremental)];
        match r {
            Ok(()) => self.row("set_priority", &args, true, &[]),
            Err(e) => self.row("set_priority", &args, false, &stream_error(e)),
        }
        let p = self.set().priority(id);
        let result = match p {
            Some(p) => vec![b(true), n(u64::from(p.urgency)), b(p.incremental)],
            None => vec![b(false), n(0), b(false)],
        };
        self.row("priority", &[n(id)], true, &result);
    }

    fn peer_params(&mut self, base: &PeerParams) -> PeerParams {
        let grow = self.rng.chance(70);
        let delta = |r: &mut Rng, v: u64| {
            if grow {
                v + r.below(300)
            } else {
                v.saturating_sub(r.below(40))
            }
        };
        let mut p = *base;
        p.initial_max_data = delta(&mut self.rng, p.initial_max_data);
        p.initial_max_stream_data_bidi_local =
            delta(&mut self.rng, p.initial_max_stream_data_bidi_local);
        p.initial_max_stream_data_bidi_remote =
            delta(&mut self.rng, p.initial_max_stream_data_bidi_remote);
        p.initial_max_stream_data_uni = delta(&mut self.rng, p.initial_max_stream_data_uni);
        p.initial_max_streams_bidi = delta(&mut self.rng, p.initial_max_streams_bidi);
        p.initial_max_streams_uni = delta(&mut self.rng, p.initial_max_streams_uni);
        if self.rng.chance(4) {
            p.initial_max_streams_bidi = 1 << 61;
        }
        p
    }

    fn params(&mut self, base: &PeerParams) {
        let p = self.peer_params(base);
        let which = self.rng.below(3);
        let (op, r) = match which {
            0 => ("reset_streams", self.set().reset_streams(p)),
            1 => ("raise_peer_params", self.set().raise_peer_params(p)),
            _ => ("set_peer_params", self.set().set_peer_params(p)),
        };
        let args = [Tok::W(peer_words(&p))];
        match r {
            Ok(()) => {
                if which == 0 {
                    self.ids.clear();
                    self.known.clear();
                }
                self.row(op, &args, true, &[]);
            }
            Err(e) => self.row(op, &args, false, &[n(params_error(e))]),
        }
    }

    fn session(&mut self, ops: usize) {
        let server = self.rng.chance(50);
        let small = self.rng.chance(50);
        let cfg = StreamConfig {
            max_streams_bidi: self.rng.pick(&[2, 3, 4, 6]),
            max_streams_uni: self.rng.pick(&[1, 2, 3]),
            stream_window: if small { 64 } else { 160 },
            send_buffer: if small { 48 } else { 200 },
            conn_window: if small { 160 } else { 400 },
            crypto_buffer: 4096,
            tracked_frames: self.rng.pick(&[16, 24, 40, 200]),
            event_capacity: self.rng.pick(&[2, 4, 8, 64]),
        };
        let peer = PeerParams {
            initial_max_data: self.rng.pick(&[100, 240, 600]),
            initial_max_stream_data_bidi_local: self.rng.pick(&[30, 80, 200]),
            initial_max_stream_data_bidi_remote: self.rng.pick(&[30, 80, 200]),
            initial_max_stream_data_uni: self.rng.pick(&[30, 80, 200]),
            initial_max_streams_bidi: self.rng.pick(&[1, 3, 5]),
            initial_max_streams_uni: self.rng.pick(&[1, 2, 4]),
        };
        if !self.new_session(cfg, peer, server) {
            return;
        }
        // Refused configurations and parameters first.
        let mut base = peer;
        // A lazy connection never learns the fate of its packets, so its frame table fills.
        let lazy = self.rng.chance(25);
        for step in 0..ops {
            let roll = self.rng.below(100);
            let roll = if lazy && (ACK_ROLLS).contains(&roll) {
                FILL_ROLL
            } else {
                roll
            };
            match roll {
                0..=9 => self.open(),
                10..=24 => self.write(),
                25..=29 => {
                    let id = self.pick_id();
                    let r = self.set().finish(id);
                    self.unit("finish", id, None, r);
                }
                30..=31 => {
                    let id = self.pick_id();
                    let code = self.error_code();
                    let r = self.set().reset(id, code);
                    self.unit("reset", id, Some(code), r);
                }
                32..=33 => {
                    let id = self.pick_id();
                    let code = self.error_code();
                    let r = self.set().stop_sending(id, code);
                    self.unit("stop_sending", id, Some(code), r);
                }
                34..=43 => self.read(),
                44..=45 => {
                    let id = self.pick_id();
                    let r = self.set().write_space(id);
                    match r {
                        Ok(k) => self.row("write_space", &[n(id)], true, &[n(k as u64)]),
                        Err(e) => self.row("write_space", &[n(id)], false, &stream_error(e)),
                    }
                }
                46 => {
                    let id = self.pick_id();
                    let r = self.set().readable(id);
                    match r {
                        Ok(k) => self.row("readable", &[n(id)], true, &[n(k)]),
                        Err(e) => self.row("readable", &[n(id)], false, &stream_error(e)),
                    }
                }
                47..=48 => self.priority(),
                49..=64 => self.peer_frame(),
                65..=74 => self.fill(),
                75..=84 => self.ack_or_lose(),
                85..=89 => self.poll_event(),
                90..=94 => self.control(),
                95 => {
                    let pending = self.set().has_pending();
                    self.row("has_pending", &[], true, &[b(pending)]);
                }
                96 => {
                    self.set().on_all_packets_lost();
                    self.outstanding.clear();
                    self.row("on_all_packets_lost", &[], true, &[]);
                }
                97 => {
                    let id = self.pick_id();
                    self.stream_states(id);
                }
                _ => {
                    if step % 5 == 0 {
                        base = self.peer_params(&base);
                        self.params(&base);
                    }
                }
            }
            if step % STATE_EVERY == 0 {
                self.state();
            }
        }
        self.state();
    }
}

const ACK_ROLLS: std::ops::RangeInclusive<u64> = 75..=84;
const FILL_ROLL: u64 = 65;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .expect("usage: oracle-record-warp-streams OUT.calls [SESSIONS] [OPS]");
    let sessions = args
        .next()
        .map_or(DEFAULT_SESSIONS, |s| s.parse().expect("SESSIONS"));
    let ops = args.next().map_or(DEFAULT_OPS, |s| s.parse().expect("OPS"));
    let mut rec = Rec {
        out: String::new(),
        rng: Rng(SEED),
        set: None,
        server: false,
        ids: Vec::new(),
        known: HashMap::new(),
        outstanding: Vec::new(),
        next_pn: 0,
        peer_data: 0,
        peer_streams: [0; 2],
        rows: 0,
    };
    rec.out.push_str("#golden calls v1 warp-streams\n");
    rec.out.push_str(
        "#provenance oracle-warp-streams (vesper-warp StreamSet) seed 5eed5712ea450001\n",
    );
    // Configurations the validation refuses.
    for (window, send, crypto, tracked) in [
        (0u32, 48u32, 4096u32, 24usize),
        (64, 48, 100, 24),
        (64, 48, 4096, 3),
    ] {
        let cfg = StreamConfig {
            max_streams_bidi: 2,
            max_streams_uni: 2,
            stream_window: window,
            send_buffer: send,
            conn_window: 100,
            crypto_buffer: crypto,
            tracked_frames: tracked,
            event_capacity: 4,
        };
        let peer = PeerParams {
            initial_max_data: 100,
            initial_max_stream_data_bidi_local: 50,
            initial_max_stream_data_bidi_remote: 50,
            initial_max_stream_data_uni: 50,
            initial_max_streams_bidi: 2,
            initial_max_streams_uni: 2,
        };
        rec.new_session(cfg, peer, false);
    }
    for _ in 0..sessions {
        rec.session(ops);
    }
    std::fs::write(&path, rec.out).expect("write the golden");
    eprintln!("{} rows", rec.rows);
}
