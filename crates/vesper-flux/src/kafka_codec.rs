//! What `@vesper/flux-channel` hands back that the client still builds in
//! Rust: the records of a decoded Fetch, committed offsets, and the failures
//! of the operations. The requests and replies are the Vesper libraries'.
use super::client::{Committed, Fetched};
use super::wire::{Fail, KResult, KafkaRecord, MALFORMED, channel_fail};
use crate::Error;
use crate::port::binding::{self as port, KwErr};
use crate::port::channel_binding as channel;
use std::collections::BTreeMap;

fn fail(e: KwErr, what: &str) -> Fail {
    match e {
        KwErr::KwMalformed => MALFORMED,
        KwErr::Overflow => Fail::Local(Error::Overflow),
        KwErr::Proto(_) => MALFORMED,
        KwErr::Code { code, .. } => Fail::Code(code as i16, what.to_string()),
    }
}

/// A channel-library wire error as the codec port names it.
fn port_error(e: channel::vesper__flux_2wire__KwErr) -> KwErr {
    use channel::vesper__flux_2wire__KwErr as E;
    match e {
        E::InvalidFrame => KwErr::KwMalformed,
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
const ZSTD_ENCODE: u64 = 16;

/// Why a reply the broker accepted cannot be read, by the reasons the Vesper
/// decoders raise.
const CORRUPT_COMPRESSION: u64 = 20;
const EXPANSION_LIMIT: u64 = 21;
const UNKNOWN_CODEC: u64 = 22;
const BATCH_LENGTH: u64 = 23;
const LEGACY_FORMAT: u64 = 24;
const BATCH_CHECKSUM: u64 = 25;
const BATCH_HEADER: u64 = 26;
const BATCH_OFFSET: u64 = 27;
const NO_PARTITION: u64 = 28;
const RECORD_LENGTH: u64 = 31;
const RECORD_HEADERS: u64 = 32;
const TRAILING_BYTES: u64 = 33;
const RECORD_OFFSET: u64 = 34;
const CONTROL_RECORD: u64 = 35;

/// The failure of a reply that cannot be read.
pub(crate) fn reply_fail(e: channel::vesper__flux_2wire__KwErr) -> Fail {
    use channel::vesper__flux_2wire__KwErr as E;
    let E::WireProtocol(why) = e else {
        return MALFORMED;
    };
    Fail::Proto(match why {
        PRODUCE_RESPONSE => "produce response",
        CORRUPT_COMPRESSION => "corrupt compressed batch",
        EXPANSION_LIMIT => "decompressed batch too large",
        UNKNOWN_CODEC => "unknown compression codec",
        BATCH_LENGTH => "batch length",
        LEGACY_FORMAT => "legacy message format",
        BATCH_CHECKSUM => "batch checksum",
        BATCH_HEADER => "batch header",
        BATCH_OFFSET => "batch offset",
        NO_PARTITION => "fetch response",
        RECORD_LENGTH => "record length",
        RECORD_HEADERS => "record headers",
        TRAILING_BYTES => "record trailing bytes",
        RECORD_OFFSET => "record offset",
        CONTROL_RECORD => "control record",
        _ => return MALFORMED,
    })
}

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
        E::WireProtocol(ZSTD_ENCODE) => local("zstd"),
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

// The words of the decoders below.

/// OffsetFetch: per partition its id, offset and metadata span.
const OFFSET_FETCH_WORDS: usize = 4;
/// Words per record of a decoded Fetch (offset, timestamp, key start and
/// length, value start and length, header count) and per header (key start
/// and length, value start and length), spanning its payload.
const RECORD_WORDS: usize = 7;
const HEADER_WORDS: usize = 4;

/// The records of a Fetch the Vesper client decoded.
pub(crate) fn fetched(reply: &channel::vesper__flux_2client__Fetched) -> Fetched {
    let reply = reply.decode();
    let body = reply.payload.as_slice();
    let field = |at: i64, len: i64| (len >= 0).then(|| span(body, at, len).to_vec());
    let mut headers = reply.headers.as_chunks::<HEADER_WORDS>().0.iter();
    let records = reply
        .records
        .as_chunks::<RECORD_WORDS>()
        .0
        .iter()
        .map(
            |&[
                offset,
                timestamp,
                key_at,
                key_len,
                value_at,
                value_len,
                count,
            ]| {
                let headers = headers
                    .by_ref()
                    .take(count as usize)
                    .map(|&[key_at, key_len, value_at, value_len]| {
                        let value = span(body, value_at as i64, value_len as i64);
                        (text(body, key_at as i64, key_len as i64), value.to_vec())
                    })
                    .collect();
                let record = KafkaRecord {
                    key: field(key_at, key_len),
                    value: field(value_at, value_len),
                    headers,
                    timestamp,
                };
                (offset, record)
            },
        )
        .collect();
    Fetched {
        high_watermark: reply.high_watermark,
        last_stable: reply.last_stable,
        log_start: reply.log_start,
        records,
        end: reply.has_end.then_some(reply.end),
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
