//! The Kafka replies the client reads in Rust, decoded by the Vesper port
//! (`vesper/src/kafka_api.ves`): Fetch, Produce and OffsetFetch, and the
//! failures of the `@vesper/flux-channel` operations. The requests and the
//! other replies are `@vesper/flux-channel`'s.
use super::client::{Committed, Fetched};
use super::wire::{
    Fail, KResult, MALFORMED, channel_fail, code, committed_records, decode_batches,
};
use crate::Error;
use crate::port::binding::{self as port, KwErr};
use crate::port::channel_binding as channel;
use std::collections::BTreeMap;

fn fail(e: KwErr, what: &str) -> Fail {
    match e {
        KwErr::Malformed => MALFORMED,
        KwErr::Overflow => Fail::Local(Error::Overflow),
        KwErr::Proto(_) => MALFORMED,
        KwErr::Code { code, .. } => Fail::Code(code as i16, what.to_string()),
    }
}

/// A channel-library wire error as the codec port names it.
fn port_error(e: channel::vesper__flux_2wire__KwErr) -> KwErr {
    use channel::vesper__flux_2wire__KwErr as E;
    match e {
        E::InvalidFrame => KwErr::Malformed,
        E::WireOverflow => KwErr::Overflow,
        E::WireProtocol(i) => KwErr::Proto(i),
        E::BrokerCode { code, at, len } => KwErr::Code { code, at, len },
    }
}

/// The producer's refusals, by the reasons `@vesper/flux-client` raises.
const EMPTY_BATCH: u64 = 10;
const NOT_TRANSACTIONAL: u64 = 11;
const TRANSACTION_OPEN: u64 = 12;
const NO_TRANSACTION: u64 = 13;
const PRODUCE_RESPONSE: u64 = 15;

/// A producer operation's failure; `what` names the request a broker
/// refused.
pub(crate) fn producer_fail(
    e: channel::vesper__flux_2wire__KwErr,
    body: &[u8],
    what: &str,
) -> Fail {
    use channel::vesper__flux_2wire__KwErr as E;
    let local = |m| Fail::Local(Error::Kafka(m));
    match e {
        E::WireProtocol(EMPTY_BATCH) => local("empty batch"),
        E::WireProtocol(NOT_TRANSACTIONAL) => local("not a transactional producer"),
        E::WireProtocol(TRANSACTION_OPEN) => local("transaction already open"),
        E::WireProtocol(NO_TRANSACTION) => local("no open transaction"),
        E::WireProtocol(PRODUCE_RESPONSE) => Fail::Proto("produce response"),
        other => coded(port_error(other), body, |_| what.to_string()),
    }
}

/// The group protocol's refusals, by the reasons `@vesper/flux-client` raises.
const WRONG_ASSIGNOR: u64 = 41;
const SUBSCRIPTION_MISMATCH: u64 = 44;
const OUTSIDE_BINDINGS: u64 = 45;

/// A group request's failure; `what` names the request a broker refused.
pub(crate) fn group_fail(e: channel::ChannelError, what: &str) -> Fail {
    use channel::vesper__flux_2wire__KwErr as E;
    let local = |m| Fail::Local(Error::Kafka(m));
    if let channel::ChannelError::ChannelWire {
        error: E::WireProtocol(why),
    } = &e
    {
        match *why {
            WRONG_ASSIGNOR => return local("group assignor"),
            SUBSCRIPTION_MISMATCH => {
                return local("group members subscribe to different bindings");
            }
            OUTSIDE_BINDINGS => return local("assignment outside the bindings"),
            _ => {}
        }
    }
    match channel_fail(e) {
        Fail::Code(code, _) => Fail::Code(code, what.to_string()),
        other => other,
    }
}

/// A span of `body` from a decoder (start, length); a negative length is
/// empty.
fn span(body: &[u8], at: i64, len: i64) -> &[u8] {
    let (Ok(at), Ok(len)) = (usize::try_from(at), usize::try_from(len)) else {
        return &[];
    };
    body.get(at..at.saturating_add(len)).unwrap_or(&[])
}

/// A string span (checked as UTF-8 by the decoder).
fn text(body: &[u8], at: i64, len: i64) -> String {
    String::from_utf8_lossy(span(body, at, len)).into_owned()
}

/// A broker error with its message: `what` and the message, as the Rust
/// client formatted it.
fn coded(e: KwErr, body: &[u8], what: impl FnOnce(String) -> String) -> Fail {
    match e {
        KwErr::Code { code, at, len } => Fail::Code(
            code as i16,
            what(text(body, i64::try_from(at).unwrap_or(-1), len)),
        ),
        e => fail(e, ""),
    }
}

// ----------------------------------------------------------------------
// Responses
// ----------------------------------------------------------------------

// The response decoders' words. A span of the body is two words, its start
// and its length.

/// A status word of a decoder that reads entries: the end, one more entry,
/// or a broker error code in the next word.
const STATUS_END: i64 = 0;
const STATUS_ENTRY: i64 = 1;
const STATUS_CODE: i64 = 2;
/// Words of a found flag and its value; a found flag of 0 is none.
const NOT_FOUND: i64 = 0;
/// Fetch: per entry its status, high watermark, last stable offset, log
/// start, records span and aborted count, then (producer id, first offset)
/// per aborted transaction; after the last entry the status and its code.
mod fetch_w {
    pub const HIGH_WATERMARK: usize = 1;
    pub const LAST_STABLE: usize = 2;
    pub const LOG_START: usize = 3;
    pub const RECORDS_AT: usize = 4;
    pub const RECORDS_LEN: usize = 5;
    pub const ABORTED: usize = 6;
    pub const ENTRY_WORDS: usize = 7;
    pub const ABORTED_WORDS: usize = 2;
    pub const CODE: usize = 1;
}
/// Produce: found, the error code, the base offset and the message span.
mod produce_w {
    pub const FOUND: usize = 0;
    pub const CODE: usize = 1;
    pub const BASE_OFFSET: usize = 2;
    pub const MESSAGE_AT: usize = 3;
    pub const MESSAGE_LEN: usize = 4;
}
/// The base offset Produce reports for a duplicate sequence.
const DUPLICATE_OFFSET: i64 = -1;
/// OffsetFetch: per partition its id, offset and metadata span.
const OFFSET_FETCH_WORDS: usize = 4;

/// Fetch: the last entry of `partition`; each entry's batches are decoded
/// before the next is read, as the Rust client did.
pub(crate) fn fetch(
    body: &[u8],
    partition: i32,
    max_decoded: usize,
    committed: bool,
) -> KResult<Fetched> {
    let w = port::kw_resp_fetch(body, i64::from(partition));
    let mut out = None;
    let mut i = 0;
    while w[i] == STATUS_ENTRY {
        let na = usize::try_from(w[i + fetch_w::ABORTED]).unwrap_or(0);
        let next = i + fetch_w::ENTRY_WORDS + fetch_w::ABORTED_WORDS * na;
        let aborted: Vec<(i64, i64)> = w[i + fetch_w::ENTRY_WORDS..next]
            .as_chunks::<{ fetch_w::ABORTED_WORDS }>()
            .0
            .iter()
            .map(|a| (a[0], a[1]))
            .collect();
        let batches = decode_batches(
            span(
                body,
                w[i + fetch_w::RECORDS_AT],
                w[i + fetch_w::RECORDS_LEN],
            ),
            max_decoded,
        )?;
        let (records, end) = committed_records(batches, &aborted, committed);
        out = Some(Fetched {
            high_watermark: w[i + fetch_w::HIGH_WATERMARK],
            last_stable: w[i + fetch_w::LAST_STABLE],
            log_start: w[i + fetch_w::LOG_START],
            records,
            end,
        });
        i = next;
    }
    match w[i] {
        STATUS_END => {}
        STATUS_CODE => {
            return Err(Fail::Code(w[i + fetch_w::CODE] as i16, "fetch".to_string()));
        }
        _ => return Err(MALFORMED),
    }
    out.ok_or(Fail::Proto("fetch response"))
}

/// Produce: the base offset; a duplicate sequence (an idempotent retry the
/// broker already appended) is offset -1.
pub(crate) fn produce(body: &[u8], topic: &str, partition: i32) -> KResult<i64> {
    let w = port::kw_resp_produce(body, i64::from(partition)).map_err(|e| fail(e, ""))?;
    if w[produce_w::FOUND] == NOT_FOUND {
        return Err(Fail::Proto("produce response"));
    }
    match w[produce_w::CODE] {
        c if c == i64::from(code::NONE) => Ok(w[produce_w::BASE_OFFSET]),
        c if c == i64::from(code::DUPLICATE_SEQUENCE_NUMBER) => Ok(DUPLICATE_OFFSET),
        c => Err(Fail::Code(
            c as i16,
            format!(
                "produce {topic}/{partition}: {}",
                text(body, w[produce_w::MESSAGE_AT], w[produce_w::MESSAGE_LEN])
            ),
        )),
    }
}

pub(crate) fn offset_fetch(body: &[u8]) -> KResult<BTreeMap<i32, Committed>> {
    let w = port::kw_resp_offset_fetch(body).map_err(|e| fail(e, "offset fetch"))?;
    let mut out = BTreeMap::new();
    for e in w.as_chunks::<OFFSET_FETCH_WORDS>().0 {
        out.insert(
            e[0] as i32,
            Committed {
                offset: e[1],
                metadata: text(body, e[2], e[3]),
            },
        );
    }
    Ok(out)
}
