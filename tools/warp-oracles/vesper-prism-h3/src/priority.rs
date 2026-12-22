//! Extensible priorities for HTTP/3 (RFC 9218).
//!
//! A request carries its priority in the `priority` field (a Structured
//! Field Dictionary, RFC 8941) and a client may change it later with a
//! PRIORITY_UPDATE frame on its control stream (§7.2). Two parameters are
//! defined: urgency `u` (0 highest to 7 lowest, default 3) and incremental
//! `i` (default false).
//!
//! The scheduler order used by [`crate::connection::Core::flush`] follows
//! §10: lower urgency values first; within one urgency, non-incremental
//! responses one at a time in stream order, then incremental responses
//! sharing the remaining capacity round-robin in fixed quanta.

use crate::frame::FrameError;

/// PRIORITY_UPDATE for a request stream and for a push (RFC 9218 §7.2).
pub const PRIORITY_UPDATE_REQUEST: u64 = 0xf0700;
pub const PRIORITY_UPDATE_PUSH: u64 = 0xf0701;
/// SETTINGS_NO_RFC7540_PRIORITIES (RFC 9218 §2.1).
pub const SETTINGS_NO_RFC7540_PRIORITIES: u64 = 0x09;

pub const DEFAULT_URGENCY: u8 = 3;
/// The least urgent level (RFC 9218 §4.1: urgency is 0 to 7).
pub const MAX_URGENCY: u8 = 7;

/// Words per stream handed to the port's scheduler: id, urgency,
/// incremental.
const STREAM_WORDS: usize = 3;

/// One response's priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Priority {
    /// 0 (most urgent) to 7.
    pub urgency: u8,
    pub incremental: bool,
}

impl Default for Priority {
    fn default() -> Self {
        Self {
            urgency: DEFAULT_URGENCY,
            incremental: false,
        }
    }
}

impl Priority {
    pub fn new(urgency: u8, incremental: bool) -> Self {
        Self {
            urgency: urgency.min(MAX_URGENCY),
            incremental,
        }
    }

    /// Parses a `priority` field value (the Vesper build).
    pub fn parse(value: &[u8]) -> Self {
        port::h3_priority_parse(value)
    }

    /// The field value (the Vesper build).
    pub fn serialize(&self) -> String {
        String::from_utf8(port::h3_priority_serialize(*self)).expect("the value is ASCII")
    }
}

/// A parsed PRIORITY_UPDATE frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PriorityUpdate {
    /// True for a push (0xf0701), false for a request stream.
    pub push: bool,
    pub element_id: u64,
    pub priority: Priority,
}

impl PriorityUpdate {
    /// Parses a PRIORITY_UPDATE payload (the Vesper build).
    pub fn parse(frame_type: u64, payload: &[u8]) -> Result<Self, FrameError> {
        port::h3_priority_update_parse(frame_type, payload).map_err(Into::into)
    }

    /// The PRIORITY_UPDATE frame (the Vesper build).
    pub fn encode(&self, out: &mut Vec<u8>) {
        crate::frame::written(out, port::h3_priority_update_encode(*self));
    }
}

/// The order in which streams with queued bytes are offered to the
/// transport (RFC 9218 §10), in the Vesper build.
pub fn schedule(streams: &[(u64, Priority)], rotate: usize) -> Vec<Vec<u64>> {
    let mut flat = Vec::with_capacity(streams.len() * STREAM_WORDS);
    for (id, p) in streams {
        flat.extend_from_slice(&[*id, u64::from(p.urgency), u64::from(p.incremental)]);
    }
    let words = port::h3_schedule(&flat, rotate as u64);
    let mut groups = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let n = words[at] as usize;
        groups.push(words[at + 1..at + 1 + n].to_vec());
        at += 1 + n;
    }
    groups
}

use crate::qpack::port::binding as port;
