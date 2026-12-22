//! A small, synchronous Kafka wire-protocol client: request framing, the
//! classic and flexible (KIP-482) encodings, TLS 1.3 and SASL (PLAIN,
//! SCRAM-SHA-256/512) in Vesper, v2 record batches with CRC-32C and
//! gzip/snappy/lz4/zstd compression, read-committed fetches that drop
//! aborted transactions, idempotent and transactional produce, and the
//! transaction and group coordinator APIs.
//!
//! Every response is parsed with bounds checks; malformed or truncated bytes
//! are typed errors, never panics. `@vesper/flux-channel` speaks one version
//! of each API; a broker that does not offer it fails the call with
//! `Error::Kafka("unsupported api version")`.
use crate::Error;
use crate::port::channel_binding as channel;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

// ----------------------------------------------------------------------
// Public configuration
// ----------------------------------------------------------------------

/// SASL mechanism.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaslMechanism {
    Plain,
    ScramSha256,
    ScramSha512,
}

/// SASL credentials.
#[derive(Clone, PartialEq, Eq)]
pub struct KafkaSasl {
    pub mechanism: SaslMechanism,
    pub username: String,
    pub password: String,
}
impl std::fmt::Debug for KafkaSasl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KafkaSasl")
            .field("mechanism", &self.mechanism)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

/// TLS settings: the broker certificate must chain to one of `ca_pem`'s
/// certificates and name `server_name` (default: the broker's host).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KafkaTls {
    /// PEM-encoded trust anchors.
    pub ca_pem: Vec<u8>,
    pub server_name: Option<String>,
}

/// Record batch compression for produced batches. Fetched batches in any of
/// these codecs are always decoded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KafkaCompression {
    #[default]
    None,
    Gzip,
    Snappy,
    Lz4,
    Zstd,
}
/// The compression codec ids of a batch's attributes.
mod codec_id {
    pub const NONE: i16 = 0;
    pub const GZIP: i16 = 1;
    pub const SNAPPY: i16 = 2;
    pub const LZ4: i16 = 3;
    pub const ZSTD: i16 = 4;
}
impl KafkaCompression {
    pub(crate) fn code(self) -> i16 {
        match self {
            Self::None => codec_id::NONE,
            Self::Gzip => codec_id::GZIP,
            Self::Snappy => codec_id::SNAPPY,
            Self::Lz4 => codec_id::LZ4,
            Self::Zstd => codec_id::ZSTD,
        }
    }
}

/// Transport security of every broker connection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KafkaSecurity {
    pub tls: Option<KafkaTls>,
    pub sasl: Option<KafkaSasl>,
}

/// A record as read or written. Headers are kept sorted by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KafkaRecord {
    pub key: Option<Vec<u8>>,
    pub value: Option<Vec<u8>>,
    pub headers: BTreeMap<String, Vec<u8>>,
    /// Milliseconds since the Unix epoch.
    pub timestamp: i64,
}

// ----------------------------------------------------------------------
// Errors
// ----------------------------------------------------------------------

/// Internal failure: a broker error code, a transport failure, or a
/// malformed response, with a message for `last_error`.
#[derive(Clone, Debug)]
pub(crate) enum Fail {
    Code(i16, String),
    Io(String),
    Proto(&'static str),
    Local(Error),
}
impl Fail {
    pub(crate) fn message(&self) -> String {
        match self {
            Self::Code(c, what) => format!("{what}: {} ({c})", code_name(*c)),
            Self::Io(m) => format!("transport: {m}"),
            Self::Proto(m) => format!("protocol: {m}"),
            Self::Local(e) => format!("{e}"),
        }
    }
    /// Worth retrying after a metadata or coordinator refresh / reconnect.
    pub(crate) fn retriable(&self) -> bool {
        match self {
            Self::Io(_) => true,
            Self::Code(c, _) => matches!(
                *c,
                code::UNKNOWN_TOPIC_OR_PARTITION
                    | code::LEADER_NOT_AVAILABLE
                    | code::NOT_LEADER_OR_FOLLOWER
                    | code::REQUEST_TIMED_OUT
                    | code::NETWORK_EXCEPTION
                    | code::COORDINATOR_LOAD_IN_PROGRESS
                    | code::COORDINATOR_NOT_AVAILABLE
                    | code::NOT_COORDINATOR
                    | code::NOT_ENOUGH_REPLICAS
                    | code::NOT_ENOUGH_REPLICAS_AFTER_APPEND
                    | code::CONCURRENT_TRANSACTIONS
                    | code::FENCED_LEADER_EPOCH
                    | code::UNKNOWN_LEADER_EPOCH
                    | code::UNSTABLE_OFFSET_COMMIT
                    | code::THROTTLING_QUOTA_EXCEEDED
            ),
            _ => false,
        }
    }
    pub(crate) fn error(&self) -> Error {
        match self {
            Self::Local(e) => e.clone(),
            Self::Io(_) => Error::Kafka("unavailable"),
            Self::Proto(_) => Error::Kafka("malformed response"),
            Self::Code(c, _) => Error::Kafka(match *c {
                code::OFFSET_OUT_OF_RANGE => "offset out of range",
                code::CORRUPT_MESSAGE => "corrupt message",
                code::UNKNOWN_TOPIC_OR_PARTITION => "unknown topic or partition",
                code::MESSAGE_TOO_LARGE | code::RECORD_LIST_TOO_LARGE => "batch too large",
                code::ILLEGAL_GENERATION => "illegal generation",
                code::UNKNOWN_MEMBER_ID => "unknown member",
                code::REBALANCE_IN_PROGRESS => "rebalance in progress",
                code::TOPIC_AUTHORIZATION_FAILED => "topic authorization failed",
                code::GROUP_AUTHORIZATION_FAILED => "group authorization failed",
                code::CLUSTER_AUTHORIZATION_FAILED => "cluster authorization failed",
                code::UNSUPPORTED_SASL_MECHANISM => "unsupported sasl mechanism",
                code::ILLEGAL_SASL_STATE => "illegal sasl state",
                code::UNSUPPORTED_VERSION => "unsupported api version",
                code::TOPIC_ALREADY_EXISTS => "topic exists",
                code::OUT_OF_ORDER_SEQUENCE_NUMBER => "out of order sequence",
                code::INVALID_PRODUCER_EPOCH | code::PRODUCER_FENCED => "producer fenced",
                code::INVALID_TXN_STATE => "invalid transaction state",
                code::INVALID_PRODUCER_ID_MAPPING => "invalid producer id mapping",
                code::TRANSACTIONAL_ID_AUTHORIZATION_FAILED => {
                    "transactional id authorization failed"
                }
                code::SASL_AUTHENTICATION_FAILED => "sasl authentication failed",
                code::UNKNOWN_PRODUCER_ID => "unknown producer id",
                code::FENCED_INSTANCE_ID => "fenced instance id",
                c if Self::Code(c, String::new()).retriable() => "unavailable",
                _ => "broker error",
            }),
        }
    }
}
impl From<Error> for Fail {
    fn from(e: Error) -> Self {
        Self::Local(e)
    }
}
pub(crate) type KResult<T> = Result<T, Fail>;

fn code_name(c: i16) -> &'static str {
    match c {
        code::UNKNOWN_SERVER_ERROR => "UNKNOWN_SERVER_ERROR",
        code::OFFSET_OUT_OF_RANGE => "OFFSET_OUT_OF_RANGE",
        code::CORRUPT_MESSAGE => "CORRUPT_MESSAGE",
        code::UNKNOWN_TOPIC_OR_PARTITION => "UNKNOWN_TOPIC_OR_PARTITION",
        code::LEADER_NOT_AVAILABLE => "LEADER_NOT_AVAILABLE",
        code::NOT_LEADER_OR_FOLLOWER => "NOT_LEADER_OR_FOLLOWER",
        code::REQUEST_TIMED_OUT => "REQUEST_TIMED_OUT",
        code::MESSAGE_TOO_LARGE => "MESSAGE_TOO_LARGE",
        code::COORDINATOR_LOAD_IN_PROGRESS => "COORDINATOR_LOAD_IN_PROGRESS",
        code::COORDINATOR_NOT_AVAILABLE => "COORDINATOR_NOT_AVAILABLE",
        code::NOT_COORDINATOR => "NOT_COORDINATOR",
        code::RECORD_LIST_TOO_LARGE => "RECORD_LIST_TOO_LARGE",
        code::ILLEGAL_GENERATION => "ILLEGAL_GENERATION",
        code::UNKNOWN_MEMBER_ID => "UNKNOWN_MEMBER_ID",
        code::REBALANCE_IN_PROGRESS => "REBALANCE_IN_PROGRESS",
        code::UNSUPPORTED_SASL_MECHANISM => "UNSUPPORTED_SASL_MECHANISM",
        code::ILLEGAL_SASL_STATE => "ILLEGAL_SASL_STATE",
        code::UNSUPPORTED_VERSION => "UNSUPPORTED_VERSION",
        code::TOPIC_ALREADY_EXISTS => "TOPIC_ALREADY_EXISTS",
        code::OUT_OF_ORDER_SEQUENCE_NUMBER => "OUT_OF_ORDER_SEQUENCE_NUMBER",
        code::DUPLICATE_SEQUENCE_NUMBER => "DUPLICATE_SEQUENCE_NUMBER",
        code::INVALID_PRODUCER_EPOCH => "INVALID_PRODUCER_EPOCH",
        code::INVALID_TXN_STATE => "INVALID_TXN_STATE",
        code::INVALID_PRODUCER_ID_MAPPING => "INVALID_PRODUCER_ID_MAPPING",
        code::CONCURRENT_TRANSACTIONS => "CONCURRENT_TRANSACTIONS",
        code::SASL_AUTHENTICATION_FAILED => "SASL_AUTHENTICATION_FAILED",
        code::UNKNOWN_PRODUCER_ID => "UNKNOWN_PRODUCER_ID",
        code::MEMBER_ID_REQUIRED => "MEMBER_ID_REQUIRED",
        code::FENCED_INSTANCE_ID => "FENCED_INSTANCE_ID",
        code::UNSTABLE_OFFSET_COMMIT => "UNSTABLE_OFFSET_COMMIT",
        code::PRODUCER_FENCED => "PRODUCER_FENCED",
        _ => "ERROR",
    }
}

/// A malformed or truncated response.
pub(crate) const MALFORMED: Fail = Fail::Proto("malformed response");

/// Broker error codes.
pub(crate) mod code {
    pub const UNKNOWN_SERVER_ERROR: i16 = -1;
    pub const OFFSET_OUT_OF_RANGE: i16 = 1;
    pub const CORRUPT_MESSAGE: i16 = 2;
    pub const UNKNOWN_TOPIC_OR_PARTITION: i16 = 3;
    pub const LEADER_NOT_AVAILABLE: i16 = 5;
    pub const NOT_LEADER_OR_FOLLOWER: i16 = 6;
    pub const REQUEST_TIMED_OUT: i16 = 7;
    pub const MESSAGE_TOO_LARGE: i16 = 10;
    pub const NETWORK_EXCEPTION: i16 = 13;
    pub const COORDINATOR_LOAD_IN_PROGRESS: i16 = 14;
    pub const COORDINATOR_NOT_AVAILABLE: i16 = 15;
    pub const NOT_COORDINATOR: i16 = 16;
    pub const RECORD_LIST_TOO_LARGE: i16 = 18;
    pub const NOT_ENOUGH_REPLICAS: i16 = 19;
    pub const NOT_ENOUGH_REPLICAS_AFTER_APPEND: i16 = 20;
    pub const ILLEGAL_GENERATION: i16 = 22;
    pub const UNKNOWN_MEMBER_ID: i16 = 25;
    pub const REBALANCE_IN_PROGRESS: i16 = 27;
    pub const TOPIC_AUTHORIZATION_FAILED: i16 = 29;
    pub const GROUP_AUTHORIZATION_FAILED: i16 = 30;
    pub const CLUSTER_AUTHORIZATION_FAILED: i16 = 31;
    pub const UNSUPPORTED_SASL_MECHANISM: i16 = 33;
    pub const ILLEGAL_SASL_STATE: i16 = 34;
    pub const UNSUPPORTED_VERSION: i16 = 35;
    pub const TOPIC_ALREADY_EXISTS: i16 = 36;
    pub const OUT_OF_ORDER_SEQUENCE_NUMBER: i16 = 45;
    pub const DUPLICATE_SEQUENCE_NUMBER: i16 = 46;
    pub const INVALID_PRODUCER_EPOCH: i16 = 47;
    pub const INVALID_TXN_STATE: i16 = 48;
    pub const INVALID_PRODUCER_ID_MAPPING: i16 = 49;
    pub const CONCURRENT_TRANSACTIONS: i16 = 51;
    pub const TRANSACTIONAL_ID_AUTHORIZATION_FAILED: i16 = 53;
    pub const SASL_AUTHENTICATION_FAILED: i16 = 58;
    pub const UNKNOWN_PRODUCER_ID: i16 = 59;
    pub const FENCED_LEADER_EPOCH: i16 = 74;
    pub const UNKNOWN_LEADER_EPOCH: i16 = 75;
    pub const MEMBER_ID_REQUIRED: i16 = 79;
    pub const FENCED_INSTANCE_ID: i16 = 82;
    pub const UNSTABLE_OFFSET_COMMIT: i16 = 88;
    pub const THROTTLING_QUOTA_EXCEEDED: i16 = 89;
    pub const PRODUCER_FENCED: i16 = 90;
}

/// ListOffsets' timestamps for the latest and the earliest offset.
pub(crate) const LATEST_TIMESTAMP: i64 = -1;
pub(crate) const EARLIEST_TIMESTAMP: i64 = -2;
/// The generation of offsets committed outside a group generation.
pub(crate) const NO_GENERATION: i32 = -1;
/// A null key, value or string length on the wire.
pub(crate) const NULL_LENGTH: i64 = -1;

// ----------------------------------------------------------------------
// Connections
// ----------------------------------------------------------------------

/// Settings every connection shares.
#[derive(Clone)]
pub(crate) struct ConnSettings {
    pub(crate) client_id: String,
    pub(crate) timeout_ms: i32,
    pub(crate) max_response: usize,
    /// The PEM trust anchors and the name the broker certificate must carry.
    pub(crate) tls: Option<(Arc<Vec<u8>>, Option<String>)>,
    pub(crate) sasl: Option<KafkaSasl>,
}
impl ConnSettings {
    pub(crate) fn new(
        client_id: &str,
        timeout: Duration,
        max_response: usize,
        security: &KafkaSecurity,
    ) -> Result<Self, Error> {
        let tls = match &security.tls {
            None => None,
            Some(t) => Some((trust_anchors(&t.ca_pem)?, t.server_name.clone())),
        };
        let timeout_ms =
            i32::try_from(timeout.as_millis()).map_err(|_| Error::Kafka("configuration"))?;
        Ok(Self {
            client_id: client_id.to_string(),
            timeout_ms,
            max_response,
            tls,
            sasl: security.sasl.clone(),
        })
    }
}

/// The trust anchors of a PEM bundle: at least one certificate.
fn trust_anchors(ca_pem: &[u8]) -> Result<Arc<Vec<u8>>, Error> {
    if channel::pem_anchors(ca_pem) == 0 {
        return Err(Error::Kafka("tls trust anchors"));
    }
    Ok(Arc::new(ca_pem.to_vec()))
}

/// The most PBKDF2 iterations a SCRAM challenge may ask for. Kafka brokers
/// accept 4,096 to 16,384.
const MAX_SCRAM_ROUNDS: u64 = 100_000;

/// The broker connections of a client with `settings`: Vesper dials, speaks
/// TLS and SASL, and frames the requests.
pub(crate) fn new_cluster(settings: &ConnSettings) -> channel::Cluster {
    let (mechanism, user, password) = match &settings.sasl {
        None => (None, &[][..], &[][..]),
        Some(sasl) => (
            Some(match sasl.mechanism {
                SaslMechanism::Plain => channel::vesper__flux_2auth__Mechanism::Plain,
                SaslMechanism::ScramSha256 => channel::vesper__flux_2auth__Mechanism::Scram256,
                SaslMechanism::ScramSha512 => channel::vesper__flux_2auth__Mechanism::Scram512,
            }),
            sasl.username.as_bytes(),
            sasl.password.as_bytes(),
        ),
    };
    let mut cluster = channel::cluster_new(
        settings.client_id.as_bytes(),
        settings.timeout_ms,
        mechanism,
        user,
        password,
        MAX_SCRAM_ROUNDS,
        u64::try_from(settings.max_response).unwrap_or(u64::MAX),
    );
    if let Some((pem, name)) = &settings.tls {
        let name = name.as_deref().unwrap_or("");
        channel::cluster_secure(&mut cluster, pem, name.as_bytes());
    }
    cluster
}

/// Failures of the channel as the client reports them.
pub(crate) fn channel_fail(e: channel::ChannelError) -> Fail {
    use channel::ChannelError as E;
    use channel::vesper__flux_2auth__AuthError as A;
    use channel::vesper__flux_2pulse__SocketError as S;
    use channel::vesper__flux_2wire__KwErr as W;
    match e {
        E::UnsupportedApiVersion { .. } => Fail::Local(Error::Kafka("unsupported api version")),
        // The broker refused a request (a rejected SASL exchange, say).
        E::ChannelWire {
            error: W::BrokerCode { code, .. },
        }
        | E::ChannelAuth {
            error: A::BrokerError {
                error: W::BrokerCode { code, .. },
            },
        } => match i16::try_from(code) {
            Ok(code) => Fail::Code(code, String::new()),
            Err(_) => Fail::Proto("broker code"),
        },
        E::NoBroker => Fail::Io("no bootstrap broker".into()),
        E::UnknownBroker => Fail::Io("unknown broker".into()),
        E::InvalidAddress => Fail::Io("invalid broker address".into()),
        E::Unresolved { status } => {
            Fail::Io(format!("resolve a broker name: resolver error {status}"))
        }
        E::ChannelWire { .. } => Fail::Proto("response"),
        E::ChannelReply { error } => super::codec::reply_fail(error),
        // A length, size or correlation the broker got wrong is a protocol
        // failure, not a transport one: retrying cannot fix it.
        E::ChannelTransport {
            error: S::BadResponse | S::OversizedResponse,
        } => Fail::Proto("response"),
        other => Fail::Io(format!("{other:?}")),
    }
}

// ----------------------------------------------------------------------
// Record batches
// ----------------------------------------------------------------------

/// Bytes of a varint at most.
const MAX_VARINT_BYTES: usize = 10;
/// Encoded bytes a record takes at most beyond its key, value and header
/// bytes: six varints (length, timestamp, offset, key, value and header
/// count) and the attributes byte; and two varints per header.
const RECORD_OVERHEAD_BYTES: usize = 6 * MAX_VARINT_BYTES + 1;
const HEADER_OVERHEAD_BYTES: usize = 2 * MAX_VARINT_BYTES;
/// `kw_encode_records`' words per record: timestamp, key length, value
/// length and header count.
const META_WORDS: usize = 4;

/// The attribute bit of a transactional batch.
const ATTR_TRANSACTIONAL: i16 = 1 << 4;

/// Producer identity stamped on a batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProducerStamp {
    pub(crate) id: i64,
    pub(crate) epoch: i16,
    pub(crate) sequence: i32,
    pub(crate) transactional: bool,
}
impl ProducerStamp {
    pub(crate) const NONE: Self = Self {
        id: -1,
        epoch: -1,
        sequence: -1,
        transactional: false,
    };
}

/// The records of one batch in the v2 record format, offset deltas
/// `0..records.len()`: packed here and encoded by the Vesper port
/// (`kw_encode_records`, vesper/src/kafka_wire.ves).
pub(crate) fn encode_records(records: &[KafkaRecord], base_ts: i64) -> KResult<Vec<u8>> {
    let mut data = Vec::new();
    let mut meta = Vec::with_capacity(records.len() * META_WORDS);
    let mut hdr = Vec::new();
    // Every varint takes at most 10 bytes: per record the length,
    // timestamp, offset, key, value and header-count varints and the
    // attributes byte, and two varints per header.
    let mut bound = 0usize;
    let len_of = |b: &[u8]| i64::try_from(b.len()).map_err(|_| Fail::Local(Error::Overflow));
    for r in records {
        meta.push(r.timestamp);
        for field in [&r.key, &r.value] {
            match field {
                None => meta.push(NULL_LENGTH),
                Some(b) => {
                    meta.push(len_of(b)?);
                    data.extend_from_slice(b);
                }
            }
        }
        meta.push(r.headers.len() as i64);
        for (k, v) in &r.headers {
            hdr.push(len_of(k.as_bytes())?);
            hdr.push(len_of(v)?);
            data.extend_from_slice(k.as_bytes());
            data.extend_from_slice(v);
        }
        bound += RECORD_OVERHEAD_BYTES + HEADER_OVERHEAD_BYTES * r.headers.len();
    }
    let mut out = vec![0u8; bound + data.len()];
    let n = crate::port::binding::kw_encode_records(
        &data,
        &meta,
        &hdr,
        records.len() as u64,
        base_ts,
        &mut out,
    );
    let n = usize::try_from(n).map_err(|_| Fail::Local(Error::Overflow))?;
    if n > out.len() {
        return Err(Fail::Local(Error::Overflow));
    }
    out.truncate(n);
    Ok(out)
}

/// Encode a v2 record batch (base offset 0).
pub(crate) fn encode_batch(
    records: &[KafkaRecord],
    compression: KafkaCompression,
    stamp: ProducerStamp,
) -> KResult<Vec<u8>> {
    if records.is_empty() {
        return Err(Fail::Local(Error::Kafka("empty batch")));
    }
    let count = i32::try_from(records.len()).map_err(|_| Fail::Local(Error::Overflow))?;
    let base_ts = records.iter().map(|r| r.timestamp).min().unwrap_or(0);
    let max_ts = records.iter().map(|r| r.timestamp).max().unwrap_or(0);
    let raw = encode_records(records, base_ts)?;
    let payload = compress(compression, &raw)?;
    let mut attributes = compression.code();
    if stamp.transactional {
        attributes |= ATTR_TRANSACTIONAL;
    }
    // The frame carries its CRC-32C, computed in the port.
    crate::port::binding::kw_batch_frame(
        &payload,
        i64::from(attributes),
        i64::from(count),
        base_ts,
        max_ts,
        stamp.id,
        i64::from(stamp.epoch),
        i64::from(stamp.sequence),
    )
    .map_err(|_| Fail::Local(Error::Overflow))
}

// ----------------------------------------------------------------------
// Compression
// ----------------------------------------------------------------------

pub(crate) fn compress(codec: KafkaCompression, raw: &[u8]) -> KResult<Vec<u8>> {
    use crate::port::binding as port;
    Ok(match codec {
        KafkaCompression::None => raw.to_vec(),
        KafkaCompression::Gzip => port::kw_gzip_encode(raw),
        KafkaCompression::Snappy => port::kw_snappy_encode(raw),
        KafkaCompression::Lz4 => port::kw_lz4_encode(raw),
        KafkaCompression::Zstd => {
            port::kw_zstd_encode(raw).map_err(|_| Fail::Local(Error::Kafka("zstd")))?
        }
    })
}

// ----------------------------------------------------------------------
// Fetch filtering
// ----------------------------------------------------------------------

#[cfg(test)]
#[path = "kafka_compression_tests.rs"]
mod compression_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(i: u8) -> KafkaRecord {
        let mut headers = BTreeMap::new();
        headers.insert("h".to_string(), vec![i; 3]);
        KafkaRecord {
            key: i.is_multiple_of(2).then(|| vec![i]),
            value: Some(vec![i; usize::from(i) * 50]),
            headers,
            timestamp: 1_000 + i64::from(i),
        }
    }

    /// Where a v2 batch's length ends, and where its magic, stored CRC-32C
    /// and the attributes it covers sit in the frame.
    const BATCH_LOG_OVERHEAD: usize = 12;
    const TEST_MAGIC_AT: usize = 16;
    const TEST_CRC_AT: std::ops::Range<usize> = 17..21;
    const TEST_ATTRIBUTES_AT: usize = 21;
    /// Body lengths for the CRC differential: every length through a few
    /// slicing-by-8 steps, then longer pseudo-random ones.
    const CRC_SHORT_LENGTHS: usize = 70;
    const CRC_LONG_CASES: u64 = 200;
    const CRC_LONG_MAX: u64 = 70_000;

    /// `kw_batch_head`'s words for a whole batch: its kind, and the CRC-32C
    /// computed over the body.
    const HEAD_KIND: usize = 0;
    const HEAD_CRC_COMPUTED: usize = 11;
    const HEAD_KIND_BATCH: i64 = 1;

    /// A frame whose header reads as a v2 batch, with `tail` after the CRC.
    fn crc_frame(tail: &[u8]) -> Vec<u8> {
        let mut frame = vec![0u8; TEST_ATTRIBUTES_AT];
        let length = (TEST_ATTRIBUTES_AT - BATCH_LOG_OVERHEAD + tail.len()) as u32;
        frame[8..BATCH_LOG_OVERHEAD].copy_from_slice(&length.to_be_bytes());
        frame[TEST_MAGIC_AT] = 2;
        frame.extend_from_slice(tail);
        frame
    }

    #[test]
    fn batch_crc32c_matches_the_crc32c_crate() {
        let mut x: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let mut tails: Vec<Vec<u8>> = (0..CRC_SHORT_LENGTHS)
            .map(|n| (0..n).map(|_| (next() & 0xff) as u8).collect())
            .collect();
        for _ in 0..CRC_LONG_CASES {
            let n = (next() % CRC_LONG_MAX) as usize;
            tails.push((0..n).map(|_| (next() & 0xff) as u8).collect());
        }
        tails.push(vec![0xff; 4_096]);
        for tail in &tails {
            let frame = crc_frame(tail);
            let h = crate::port::binding::kw_batch_head(&frame, 0);
            assert_eq!(h[HEAD_KIND], HEAD_KIND_BATCH, "length {}", tail.len());
            assert_eq!(
                h[HEAD_CRC_COMPUTED] as u32,
                crc32c::crc32c(&frame[TEST_ATTRIBUTES_AT..]),
                "length {}",
                tail.len()
            );
        }
    }

    #[test]
    fn encoded_batches_carry_the_crc32c() {
        let records: Vec<_> = (0..40).map(rec).collect();
        let batch = encode_batch(&records, KafkaCompression::None, ProducerStamp::NONE).unwrap();
        let stored = u32::from_be_bytes(batch[TEST_CRC_AT].try_into().unwrap());
        assert_eq!(stored, crc32c::crc32c(&batch[TEST_ATTRIBUTES_AT..]));
    }
}
