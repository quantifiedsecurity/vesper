//! A small, synchronous Kafka wire-protocol client: request framing, the
//! classic and flexible (KIP-482) encodings, TLS 1.3 and SASL (PLAIN,
//! SCRAM-SHA-256/512) in Vesper, v2 record batches with CRC-32C and
//! gzip/snappy/lz4/zstd compression, read-committed fetches that drop
//! aborted transactions, idempotent and transactional produce, and the
//! transaction and group coordinator APIs.
//!
//! Every response is parsed with bounds checks; malformed or truncated bytes
//! are typed errors, never panics. Only the API versions listed in
//! [`VERSIONS`] are spoken; a broker that does not offer one of them fails
//! the call with `Error::Kafka("unsupported api version")`.
use super::codec::{self, Head};
use crate::Error;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
impl SaslMechanism {
    fn name(self) -> &'static str {
        match self {
            Self::Plain => "PLAIN",
            Self::ScramSha256 => "SCRAM-SHA-256",
            Self::ScramSha512 => "SCRAM-SHA-512",
        }
    }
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
    pub(crate) fn code(&self) -> Option<i16> {
        match self {
            Self::Code(c, _) => Some(*c),
            _ => None,
        }
    }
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
    /// The coordinator moved or is not ready: look it up again.
    pub(crate) fn coordinator_moved(&self) -> bool {
        matches!(
            self.code(),
            Some(
                code::COORDINATOR_LOAD_IN_PROGRESS
                    | code::COORDINATOR_NOT_AVAILABLE
                    | code::NOT_COORDINATOR
            )
        )
    }
    pub(crate) fn fenced(&self) -> bool {
        matches!(
            self.code(),
            Some(code::INVALID_PRODUCER_EPOCH | code::PRODUCER_FENCED | code::FENCED_INSTANCE_ID)
        )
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
    pub const NONE: i16 = 0;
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
// API keys and versions
// ----------------------------------------------------------------------

pub(crate) mod api {
    pub const PRODUCE: i16 = 0;
    pub const FETCH: i16 = 1;
    pub const LIST_OFFSETS: i16 = 2;
    pub const METADATA: i16 = 3;
    pub const OFFSET_COMMIT: i16 = 8;
    pub const OFFSET_FETCH: i16 = 9;
    pub const FIND_COORDINATOR: i16 = 10;
    pub const JOIN_GROUP: i16 = 11;
    pub const HEARTBEAT: i16 = 12;
    pub const LEAVE_GROUP: i16 = 13;
    pub const SYNC_GROUP: i16 = 14;
    pub const SASL_HANDSHAKE: i16 = 17;
    pub const API_VERSIONS: i16 = 18;
    pub const CREATE_TOPICS: i16 = 19;
    pub const DELETE_RECORDS: i16 = 21;
    pub const INIT_PRODUCER_ID: i16 = 22;
    pub const ADD_PARTITIONS_TO_TXN: i16 = 24;
    pub const ADD_OFFSETS_TO_TXN: i16 = 25;
    pub const END_TXN: i16 = 26;
    pub const TXN_OFFSET_COMMIT: i16 = 28;
    pub const SASL_AUTHENTICATE: i16 = 36;
}

/// The (api key, version, flexible) this client speaks. Transactions use
/// the KIP-98 / KIP-447 protocol (explicit AddPartitionsToTxn, EndTxn below
/// v5), which brokers keep serving next to the KIP-890 one.
pub(crate) const VERSIONS: &[(i16, i16, bool)] = &[
    (api::PRODUCE, 8, false),
    (api::FETCH, 11, false),
    (api::LIST_OFFSETS, 5, false),
    (api::METADATA, 8, false),
    (api::OFFSET_COMMIT, 7, false),
    (api::OFFSET_FETCH, 7, true),
    (api::FIND_COORDINATOR, 2, false),
    (api::JOIN_GROUP, 5, false),
    (api::HEARTBEAT, 3, false),
    (api::LEAVE_GROUP, 3, false),
    (api::SYNC_GROUP, 3, false),
    (api::SASL_HANDSHAKE, 1, false),
    (api::API_VERSIONS, 0, false),
    (api::CREATE_TOPICS, 4, false),
    (api::DELETE_RECORDS, 1, false),
    (api::INIT_PRODUCER_ID, 1, false),
    (api::ADD_PARTITIONS_TO_TXN, 2, false),
    (api::ADD_OFFSETS_TO_TXN, 2, false),
    (api::END_TXN, 2, false),
    (api::TXN_OFFSET_COMMIT, 3, true),
    (api::SASL_AUTHENTICATE, 1, false),
];
fn version_of(key: i16) -> KResult<(i16, bool)> {
    VERSIONS
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|(_, v, f)| (*v, *f))
        .ok_or(Fail::Proto("unknown api"))
}

// ----------------------------------------------------------------------
// Connections
// ----------------------------------------------------------------------

enum Stream {
    Plain(TcpStream),
    Tls(Box<TlsStream>),
}
impl Stream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Self::Plain(s) => s,
            Self::Tls(s) => &s.tcp,
        }
    }
}
impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
}
impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

/// Bytes read from the socket per TLS record batch.
const TLS_READ_BYTES: usize = 16 * 1024;

/// A TLS 1.3 client over a socket Rust owns. Vesper builds and reads every
/// record; this moves the bytes.
struct TlsStream {
    tcp: TcpStream,
    client: crate::port::tls_binding::TlsClient,
    /// Decrypted bytes not yet read.
    plain: Vec<u8>,
    plain_at: usize,
}
impl TlsStream {
    /// Run the handshake, so a bad certificate fails when the connection opens.
    fn connect(tcp: TcpStream, host: &str, pem: &[u8]) -> KResult<Self> {
        use crate::port::tls_binding as port;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Fail::Local(Error::Kafka("clock")))?
            .as_secs();
        let client = port::tls_client_pem(host.as_bytes(), pem, now)
            .map_err(|e| Fail::Io(format!("tls: {e:?}")))?;
        let mut stream = Self {
            tcp,
            client,
            plain: Vec::new(),
            plain_at: 0,
        };
        stream.send_pending().map_err(io_fail)?;
        while !port::tls_connected(&stream.client) {
            if stream.receive().map_err(io_fail)? {
                return Err(Fail::Io("tls handshake: connection closed".into()));
            }
        }
        stream.send_pending().map_err(io_fail)?;
        Ok(stream)
    }

    /// Write the records Vesper has queued.
    fn send_pending(&mut self) -> std::io::Result<()> {
        let out = crate::port::tls_binding::tls_drain(&mut self.client);
        if out.is_empty() {
            return Ok(());
        }
        self.tcp.write_all(&out)
    }

    /// Feed one socket read to Vesper; true at end of stream.
    fn receive(&mut self) -> std::io::Result<bool> {
        let mut buf = [0u8; TLS_READ_BYTES];
        let n = self.tcp.read(&mut buf)?;
        if n == 0 {
            return Ok(true);
        }
        let data = crate::port::tls_binding::tls_feed(&mut self.client, &buf[..n])
            .map_err(|e| std::io::Error::other(format!("tls: {e:?}")))?;
        self.plain.extend_from_slice(&data);
        // Key updates and alerts queue replies of their own.
        self.send_pending()?;
        Ok(false)
    }
}
impl Read for TlsStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        use crate::port::tls_binding as port;
        loop {
            let ready = &self.plain[self.plain_at..];
            if !ready.is_empty() {
                let n = ready.len().min(buf.len());
                buf[..n].copy_from_slice(&ready[..n]);
                self.plain_at += n;
                if self.plain_at == self.plain.len() {
                    self.plain.clear();
                    self.plain_at = 0;
                }
                return Ok(n);
            }
            if buf.is_empty() || port::tls_closed(&self.client) || self.receive()? {
                return Ok(0);
            }
        }
    }
}
impl Write for TlsStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        crate::port::tls_binding::tls_send(&mut self.client, buf)
            .map_err(|e| std::io::Error::other(format!("tls: {e:?}")))?;
        self.send_pending()?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.tcp.flush()
    }
}
impl Drop for TlsStream {
    fn drop(&mut self) {
        // Best effort: a close_notify for the broker.
        if crate::port::tls_binding::tls_close(&mut self.client).is_ok() {
            let _ = self.send_pending();
        }
    }
}

fn io_fail(e: std::io::Error) -> Fail {
    Fail::Io(e.to_string())
}

/// Settings every connection shares.
#[derive(Clone)]
pub(crate) struct ConnSettings {
    pub(crate) client_id: String,
    pub(crate) timeout: Duration,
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
        Ok(Self {
            client_id: client_id.to_string(),
            timeout,
            max_response,
            tls,
            sasl: security.sasl.clone(),
        })
    }
}

/// The trust anchors of a PEM bundle: at least one certificate.
fn trust_anchors(ca_pem: &[u8]) -> Result<Arc<Vec<u8>>, Error> {
    if crate::port::tls_binding::tls_anchors(ca_pem) == 0 {
        return Err(Error::Kafka("tls trust anchors"));
    }
    Ok(Arc::new(ca_pem.to_vec()))
}

/// The most PBKDF2 iterations a SCRAM challenge may ask for. Kafka brokers
/// accept 4,096 to 16,384.
const MAX_SCRAM_ROUNDS: u64 = 100_000;

/// One authenticated broker connection.
pub(crate) struct Conn {
    stream: Stream,
    corr: i32,
    versions: BTreeMap<i16, (i16, i16)>,
    settings: ConnSettings,
}
impl Conn {
    pub(crate) fn open(addr: &str, settings: &ConnSettings) -> KResult<Self> {
        let deadline = Instant::now() + settings.timeout;
        let addrs: Vec<_> = addr
            .to_socket_addrs()
            .map_err(|e| Fail::Io(format!("resolve {addr}: {e}")))?
            .collect();
        let mut last = Fail::Io(format!("no address for {addr}"));
        let mut tcp = None;
        for a in addrs {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match TcpStream::connect_timeout(&a, left) {
                Ok(s) => {
                    tcp = Some(s);
                    break;
                }
                Err(e) => last = Fail::Io(format!("connect {addr}: {e}")),
            }
        }
        let tcp = tcp.ok_or(last)?;
        tcp.set_nodelay(true).map_err(io_fail)?;
        tcp.set_read_timeout(Some(settings.timeout))
            .map_err(io_fail)?;
        tcp.set_write_timeout(Some(settings.timeout))
            .map_err(io_fail)?;
        let stream = match &settings.tls {
            None => Stream::Plain(tcp),
            Some((pem, name)) => {
                let host = name.clone().unwrap_or_else(|| host_of(addr).to_string());
                Stream::Tls(Box::new(TlsStream::connect(tcp, &host, pem)?))
            }
        };
        let mut conn = Self {
            stream,
            corr: 0,
            versions: BTreeMap::new(),
            settings: settings.clone(),
        };
        conn.api_versions()?;
        if let Some(sasl) = settings.sasl.clone() {
            conn.authenticate(&sasl)?;
        }
        Ok(conn)
    }

    fn api_versions(&mut self) -> KResult<()> {
        let body = self.call(api::API_VERSIONS, codec::api_versions_request)?;
        for (key, min, max) in codec::api_versions(&body)? {
            self.versions.insert(key, (min, max));
        }
        Ok(())
    }

    /// One SaslAuthenticate exchange: send `message`, return the broker's bytes.
    fn sasl_round(&mut self, message: &[u8]) -> KResult<Vec<u8>> {
        let body = self.call(api::SASL_AUTHENTICATE, |h| {
            codec::sasl_authenticate_request(h, message)
        })?;
        codec::sasl_authenticate(&body)
    }

    fn authenticate(&mut self, sasl: &KafkaSasl) -> KResult<()> {
        use crate::port::sasl_binding::{self as port, SaslError};
        let body = self.call(api::SASL_HANDSHAKE, |h| {
            codec::sasl_handshake_request(h, sasl.mechanism.name())
        })?;
        codec::sasl_handshake(&body)?;
        let failed = |e: SaslError| Fail::Io(format!("sasl: {e:?}"));
        let (user, password) = (sasl.username.as_bytes(), sasl.password.as_bytes());
        match sasl.mechanism {
            SaslMechanism::Plain => {
                let message = port::plain(user, password).map_err(failed)?;
                self.sasl_round(&message)?;
            }
            SaslMechanism::ScramSha256 | SaslMechanism::ScramSha512 => {
                let nonce = port::scram_nonce().map_err(failed)?;
                let first = port::scram_first(user, &nonce).map_err(failed)?;
                let challenge = self.sasl_round(&first)?;
                let proof = port::scram_respond(
                    sasl.mechanism == SaslMechanism::ScramSha512,
                    user,
                    password,
                    &nonce,
                    &challenge,
                    MAX_SCRAM_ROUNDS,
                )
                .map_err(failed)?;
                let server_final = self.sasl_round(&proof.as_ref().client_final().to_vec())?;
                port::scram_verify(&proof, &server_final).map_err(failed)?;
            }
        }
        Ok(())
    }

    /// Encode a request frame for `key` (header plus body): `encode` is
    /// one of the request functions of `kafka_codec`.
    pub(crate) fn frame(
        &mut self,
        key: i16,
        encode: impl FnOnce(&Head) -> KResult<Vec<u8>>,
    ) -> KResult<(Vec<u8>, i32, bool)> {
        let (version, flex) = version_of(key)?;
        if key != api::API_VERSIONS
            && let Some(&(min, max)) = self.versions.get(&key)
            && !(min..=max).contains(&version)
        {
            return Err(Fail::Local(Error::Kafka("unsupported api version")));
        }
        if key != api::API_VERSIONS && !self.versions.contains_key(&key) {
            return Err(Fail::Local(Error::Kafka("unsupported api version")));
        }
        self.corr = self.corr.wrapping_add(1);
        let frame = encode(&Head {
            version,
            corr: self.corr,
            cid: &self.settings.client_id,
        })?;
        Ok((frame, self.corr, flex && key != api::API_VERSIONS))
    }

    pub(crate) fn send_frame(&mut self, frame: &[u8]) -> KResult<()> {
        self.stream.write_all(frame).map_err(io_fail)?;
        self.stream.flush().map_err(io_fail)
    }

    pub(crate) fn recv(&mut self, corr: i32, flex_header: bool) -> KResult<Vec<u8>> {
        let mut len = [0u8; size_of::<i32>()];
        self.stream.read_exact(&mut len).map_err(io_fail)?;
        let len = i32::from_be_bytes(len);
        let len = usize::try_from(len).map_err(|_| MALFORMED)?;
        // A response holds at least its correlation id.
        if len < size_of::<i32>() || len > self.settings.max_response {
            return Err(Fail::Proto("response size"));
        }
        let mut body = vec![0u8; len];
        self.stream.read_exact(&mut body).map_err(io_fail)?;
        codec::response_body(body, corr, flex_header)
    }

    /// Send one request and read its response body (after the header).
    pub(crate) fn call(
        &mut self,
        key: i16,
        encode: impl FnOnce(&Head) -> KResult<Vec<u8>>,
    ) -> KResult<Vec<u8>> {
        let (frame, corr, flex) = self.frame(key, encode)?;
        self.send_frame(&frame)?;
        self.recv(corr, flex)
    }

    /// Change the read timeout (group joins block for the rebalance).
    pub(crate) fn set_read_timeout(&self, t: Duration) -> KResult<()> {
        self.stream.tcp().set_read_timeout(Some(t)).map_err(io_fail)
    }
}

fn host_of(addr: &str) -> &str {
    if let Some(rest) = addr.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        return &rest[..end];
    }
    addr.rsplit_once(':').map_or(addr, |(h, _)| h)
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

/// A batch's bytes before its body (base offset and length), and its
/// header size.
const BATCH_LOG_OVERHEAD: usize = 12;
const BATCH_HEADER_BYTES: usize = 61;
/// Attribute bits: the codec, a transactional batch, a control batch.
const ATTR_CODEC_MASK: i64 = 0x7;
const ATTR_TRANSACTIONAL: i16 = 1 << 4;
const ATTR_CONTROL: i64 = 1 << 5;

/// `kw_batch_head`'s words: the kind, then for a batch the base offset,
/// body start and end, stored CRC, attributes, last offset delta, base
/// timestamp, producer id, record count, the failure to raise after the
/// CRC check, and the CRC-32C the port computed over the body.
mod head {
    pub const KIND: usize = 0;
    pub const BASE_OFFSET: usize = 1;
    pub const START: usize = 2;
    pub const END: usize = 3;
    pub const CRC: usize = 4;
    pub const ATTRIBUTES: usize = 5;
    pub const LAST_DELTA: usize = 6;
    pub const BASE_TS: usize = 7;
    pub const PRODUCER_ID: usize = 8;
    pub const COUNT: usize = 9;
    pub const FAILURE: usize = 10;
    /// The CRC-32C of the body from the attributes on, to match `CRC`.
    pub const CRC_COMPUTED: usize = 11;
    /// Kinds: no whole batch left, a batch, a negative batch length, a
    /// legacy magic.
    pub const KIND_END: i64 = 0;
    pub const KIND_BATCH: i64 = 1;
    pub const KIND_BAD_LENGTH: i64 = 2;
    pub const KIND_LEGACY: i64 = 4;
    /// Failures: none, malformed.
    pub const FAILURE_NONE: i64 = 0;
    pub const FAILURE_MALFORMED: i64 = 1;
}

/// `kw_decode_records`' results: success, the failures, and a header
/// buffer too short.
mod decoded {
    pub const OK: u64 = 0;
    pub const RECORD_LENGTH: u64 = 1;
    pub const RECORD_HEADERS: u64 = 2;
    pub const TRAILING_BYTES: u64 = 3;
    pub const RECORD_OFFSET: u64 = 4;
    pub const CONTROL_RECORD: u64 = 5;
    pub const HEADERS_FULL: u64 = 7;
    /// Its cursor words.
    pub const CURSOR_WORDS: usize = 3;
    /// Words per record: offset, timestamp, key start and length, value
    /// start and length, header count.
    pub const RECORD_WORDS: usize = 7;
    pub const OFFSET: usize = 0;
    pub const TIMESTAMP: usize = 1;
    pub const KEY_AT: usize = 2;
    pub const KEY_LEN: usize = 3;
    pub const VALUE_AT: usize = 4;
    pub const VALUE_LEN: usize = 5;
    pub const HEADERS: usize = 6;
    /// Words per header: key start and length, value start and length.
    pub const HEADER_WORDS: usize = 4;
    pub const HEADER_KEY_AT: usize = 0;
    pub const HEADER_KEY_LEN: usize = 1;
    pub const HEADER_VALUE_AT: usize = 2;
    pub const HEADER_VALUE_LEN: usize = 3;
    /// Headers per record the header buffer first has room for, and its
    /// most words per raw byte (a header takes two bytes at least).
    pub const FIRST_HEADERS_PER_RECORD: usize = 4;
    pub const HEADER_WORDS_PER_BYTE: usize = 2;
    /// The control marker: a commit (else an abort; negative is none).
    pub const COMMIT: i64 = 1;
}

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

/// One decoded batch.
#[derive(Clone, Debug)]
pub(crate) struct Batch {
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) base_offset: i64,
    pub(crate) last_offset: i64,
    pub(crate) producer_id: i64,
    pub(crate) transactional: bool,
    /// `Some(commit)` for a control batch (commit or abort marker).
    pub(crate) control: Option<bool>,
    pub(crate) records: Vec<(i64, KafkaRecord)>,
}

/// Decode concatenated v2 batches; a truncated final batch (the broker cuts
/// at the size limit) is dropped. Records are only decompressed and decoded
/// for batches `keep` accepts (by base offset and producer id).
pub(crate) fn decode_batches(bytes: &[u8], max_decoded: usize) -> KResult<Vec<Batch>> {
    let mut out = Vec::new();
    let mut at = 0u64;
    loop {
        // The header reads are the port's (`kw_batch_head`); see there for
        // the words.
        let h = crate::port::binding::kw_batch_head(bytes, at);
        match h[head::KIND] {
            head::KIND_END => break,
            head::KIND_BATCH => {}
            head::KIND_BAD_LENGTH => return Err(Fail::Proto("batch length")),
            head::KIND_LEGACY => return Err(Fail::Proto("legacy message format")),
            _ => return Err(MALFORMED),
        }
        let (start, end) = (h[head::START] as usize, h[head::END] as usize);
        let body = &bytes[start..end];
        if h[head::CRC_COMPUTED] != h[head::CRC] {
            return Err(Fail::Proto("batch checksum"));
        }
        match h[head::FAILURE] {
            head::FAILURE_NONE => {}
            head::FAILURE_MALFORMED => return Err(MALFORMED),
            _ => return Err(Fail::Proto("batch header")),
        }
        let (base_offset, attributes, last_delta) = (
            h[head::BASE_OFFSET],
            h[head::ATTRIBUTES],
            h[head::LAST_DELTA],
        );
        let (base_ts, producer_id, count) = (
            h[head::BASE_TS],
            h[head::PRODUCER_ID],
            h[head::COUNT] as i32,
        );
        let transactional = attributes & i64::from(ATTR_TRANSACTIONAL) != 0;
        let is_control = attributes & ATTR_CONTROL != 0;
        let codec = (attributes & ATTR_CODEC_MASK) as i16;
        let raw = decompress(
            codec,
            &body[BATCH_HEADER_BYTES - BATCH_LOG_OVERHEAD..],
            max_decoded,
        )?;
        let (control, records) = decode_records(&raw, count, base_offset, base_ts, is_control)?;
        out.push(Batch {
            base_offset,
            last_offset: base_offset
                .checked_add(last_delta)
                .ok_or(Fail::Proto("batch offset"))?,
            producer_id,
            transactional,
            control,
            records,
        });
        at = end as u64;
    }
    Ok(out)
}

/// The records of one decompressed batch (`kw_decode_records`): the
/// control marker (`Some(commit)`) of a control batch, else the records.
#[allow(clippy::type_complexity)]
pub(crate) fn decode_records(
    raw: &[u8],
    count: i32,
    base_offset: i64,
    base_ts: i64,
    is_control: bool,
) -> KResult<(Option<bool>, Vec<(i64, KafkaRecord)>)> {
    let n_rec = count as usize;
    if n_rec > raw.len() {
        return Err(MALFORMED);
    }
    let mut cur = [0u64; decoded::CURSOR_WORDS];
    let mut out_rec = vec![0i64; n_rec * decoded::RECORD_WORDS];
    let max_hdr = raw.len() * decoded::HEADER_WORDS_PER_BYTE;
    let mut out_hdr = vec![
        0u64;
        (n_rec * decoded::FIRST_HEADERS_PER_RECORD * decoded::HEADER_WORDS)
            .min(max_hdr)
    ];
    let mut out_ctrl = [-1i64; 1];
    let mut status = crate::port::binding::kw_decode_records(
        raw,
        n_rec as u64,
        base_offset,
        base_ts,
        u32::from(is_control),
        &mut cur,
        &mut out_rec,
        &mut out_hdr,
        &mut out_ctrl,
    );
    if status == decoded::HEADERS_FULL {
        out_hdr.resize(max_hdr, 0);
        status = crate::port::binding::kw_decode_records(
            raw,
            n_rec as u64,
            base_offset,
            base_ts,
            u32::from(is_control),
            &mut cur,
            &mut out_rec,
            &mut out_hdr,
            &mut out_ctrl,
        );
    }
    match status {
        decoded::OK => {}
        decoded::RECORD_LENGTH => return Err(Fail::Proto("record length")),
        decoded::RECORD_HEADERS => return Err(Fail::Proto("record headers")),
        decoded::TRAILING_BYTES => return Err(Fail::Proto("record trailing bytes")),
        decoded::RECORD_OFFSET => return Err(Fail::Proto("record offset")),
        decoded::CONTROL_RECORD => return Err(Fail::Proto("control record")),
        _ => return Err(MALFORMED),
    }
    let control = if is_control {
        if out_ctrl[0] < 0 {
            return Err(Fail::Proto("control record"));
        }
        Some(out_ctrl[0] == decoded::COMMIT)
    } else {
        None
    };
    let mut records = Vec::with_capacity(if is_control { 0 } else { n_rec });
    if !is_control {
        let mut h_idx = 0usize;
        for i in 0..n_rec {
            let rb = i * decoded::RECORD_WORDS;
            let offset = out_rec[rb + decoded::OFFSET];
            let timestamp = out_rec[rb + decoded::TIMESTAMP];
            let key = if out_rec[rb + decoded::KEY_LEN] < 0 {
                None
            } else {
                let s = out_rec[rb + decoded::KEY_AT] as usize;
                Some(raw[s..s + out_rec[rb + decoded::KEY_LEN] as usize].to_vec())
            };
            let value = if out_rec[rb + decoded::VALUE_LEN] < 0 {
                None
            } else {
                let s = out_rec[rb + decoded::VALUE_AT] as usize;
                Some(raw[s..s + out_rec[rb + decoded::VALUE_LEN] as usize].to_vec())
            };
            let nh = out_rec[rb + decoded::HEADERS] as usize;
            let mut headers = BTreeMap::new();
            for _ in 0..nh {
                let hb = h_idx * decoded::HEADER_WORDS;
                let ks = out_hdr[hb + decoded::HEADER_KEY_AT] as usize;
                let kl = out_hdr[hb + decoded::HEADER_KEY_LEN] as usize;
                let k = std::str::from_utf8(&raw[ks..ks + kl])
                    .map_err(|_| Fail::Proto("record headers"))?
                    .to_string();
                let vs = out_hdr[hb + decoded::HEADER_VALUE_AT] as usize;
                let vl = out_hdr[hb + decoded::HEADER_VALUE_LEN] as usize;
                headers.insert(k, raw[vs..vs + vl].to_vec());
                h_idx += 1;
            }
            records.push((
                offset,
                KafkaRecord {
                    key,
                    value,
                    headers,
                    timestamp,
                },
            ));
        }
    }
    Ok((control, records))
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

pub(crate) fn decompress(codec: i16, payload: &[u8], max: usize) -> KResult<Vec<u8>> {
    use crate::port::binding::{
        self as port, vesper__flux_2compression__CompressionError as CodecError,
    };
    let limit = u64::try_from(max).map_err(|_| Fail::Local(Error::Overflow))?;
    match codec {
        codec_id::NONE => return Ok(payload.to_vec()),
        codec_id::GZIP => port::kw_gzip_decode(payload, limit),
        codec_id::SNAPPY => port::kw_snappy_decode(payload, limit),
        codec_id::LZ4 => port::kw_lz4_decode(payload, limit),
        codec_id::ZSTD => port::kw_zstd_decode(payload, limit),
        _ => return Err(Fail::Proto("unknown compression codec")),
    }
    .map_err(|error| match error {
        CodecError::ExpansionLimit => Fail::Proto("decompressed batch too large"),
        CodecError::CorruptBatch => Fail::Proto("corrupt compressed batch"),
        CodecError::TruncatedXerial => MALFORMED,
    })
}

// The Rust crates stay as independent oracles for the differential and
// timing tests.
#[cfg(test)]
mod rust_codecs {
    use super::*;
    const XERIAL_MAGIC: [u8; 8] = [0x82, b'S', b'N', b'A', b'P', b'P', b'Y', 0];
    const XERIAL_BLOCK: usize = 32 * 1024;
    /// The xerial framing's version and minimum compatible version after its
    /// magic, and each block's length prefix.
    const XERIAL_VERSION: i32 = 1;
    const XERIAL_COMPATIBLE: i32 = 1;
    const XERIAL_VERSIONS_BYTES: usize = 2 * size_of::<i32>();
    const XERIAL_LEN_BYTES: usize = size_of::<i32>();
    /// Room reserved beyond half the input when snappy-framing it.
    const SNAPPY_SLACK: usize = 32;
    /// The zstd compression level.
    const ZSTD_LEVEL: i32 = 3;

    pub(crate) fn compress(codec: KafkaCompression, raw: &[u8]) -> KResult<Vec<u8>> {
        let io = |e: std::io::Error| Fail::Io(format!("compress: {e}"));
        Ok(match codec {
            KafkaCompression::None => raw.to_vec(),
            KafkaCompression::Gzip => {
                let mut e =
                    flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(raw).map_err(io)?;
                e.finish().map_err(io)?
            }
            KafkaCompression::Snappy => {
                // The Java client's (xerial snappy-java) framing.
                let mut out = Vec::with_capacity(raw.len() / 2 + SNAPPY_SLACK);
                out.extend_from_slice(&XERIAL_MAGIC);
                out.extend_from_slice(&XERIAL_VERSION.to_be_bytes());
                out.extend_from_slice(&XERIAL_COMPATIBLE.to_be_bytes());
                let mut enc = snap::raw::Encoder::new();
                for chunk in raw.chunks(XERIAL_BLOCK) {
                    let block = enc
                        .compress_vec(chunk)
                        .map_err(|_| Fail::Local(Error::Kafka("snappy")))?;
                    out.extend_from_slice(
                        &i32::try_from(block.len())
                            .map_err(|_| Fail::Local(Error::Overflow))?
                            .to_be_bytes(),
                    );
                    out.extend_from_slice(&block);
                }
                out
            }
            KafkaCompression::Lz4 => {
                let mut e = lz4_flex::frame::FrameEncoder::new(Vec::new());
                e.write_all(raw).map_err(io)?;
                e.finish().map_err(|_| Fail::Local(Error::Kafka("lz4")))?
            }
            KafkaCompression::Zstd => zstd::bulk::compress(raw, ZSTD_LEVEL).map_err(io)?,
        })
    }

    fn read_bounded(mut r: impl Read, max: usize) -> KResult<Vec<u8>> {
        let mut out = Vec::new();
        let limit = u64::try_from(max).map_err(|_| Fail::Local(Error::Overflow))? + 1;
        (&mut r)
            .take(limit)
            .read_to_end(&mut out)
            .map_err(|_| Fail::Proto("corrupt compressed batch"))?;
        if out.len() > max {
            return Err(Fail::Proto("decompressed batch too large"));
        }
        Ok(out)
    }

    pub(crate) fn decompress(codec: i16, payload: &[u8], max: usize) -> KResult<Vec<u8>> {
        match codec {
            codec_id::NONE => Ok(payload.to_vec()),
            codec_id::GZIP => read_bounded(flate2::read::GzDecoder::new(payload), max),
            codec_id::SNAPPY => {
                let mut dec = snap::raw::Decoder::new();
                let mut one = |block: &[u8], out: &mut Vec<u8>| -> KResult<()> {
                    let n = snap::raw::decompress_len(block)
                        .map_err(|_| Fail::Proto("corrupt compressed batch"))?;
                    if out.len().saturating_add(n) > max {
                        return Err(Fail::Proto("decompressed batch too large"));
                    }
                    let start = out.len();
                    out.resize(start + n, 0);
                    dec.decompress(block, &mut out[start..])
                        .map_err(|_| Fail::Proto("corrupt compressed batch"))?;
                    Ok(())
                };
                let mut out = Vec::new();
                if payload.starts_with(&XERIAL_MAGIC) {
                    // Two i32 versions, then length-prefixed raw blocks.
                    let mut rest = payload
                        .get(XERIAL_MAGIC.len() + XERIAL_VERSIONS_BYTES..)
                        .ok_or(MALFORMED)?;
                    while !rest.is_empty() {
                        let (len, tail) = rest
                            .split_first_chunk::<XERIAL_LEN_BYTES>()
                            .ok_or(MALFORMED)?;
                        let n = usize::try_from(i32::from_be_bytes(*len))
                            .map_err(|_| Fail::Proto("corrupt compressed batch"))?;
                        let block = tail.get(..n).ok_or(MALFORMED)?;
                        one(block, &mut out)?;
                        rest = &tail[n..];
                    }
                } else {
                    one(payload, &mut out)?;
                }
                Ok(out)
            }
            codec_id::LZ4 => read_bounded(lz4_flex::frame::FrameDecoder::new(payload), max),
            codec_id::ZSTD => read_bounded(
                zstd::stream::read::Decoder::new(payload)
                    .map_err(|_| Fail::Proto("corrupt compressed batch"))?,
                max,
            ),
            _ => Err(Fail::Proto("unknown compression codec")),
        }
    }
}

// ----------------------------------------------------------------------
// Fetch filtering
// ----------------------------------------------------------------------

/// Data records of `batches` a read-committed consumer sees, given the
/// fetch response's aborted transactions `(producer id, first offset)`, in
/// offset order; and the offset after the last batch (control and aborted
/// batches included), if any batch was returned.
pub(crate) fn committed_records(
    batches: Vec<Batch>,
    aborted: &[(i64, i64)],
    read_committed: bool,
) -> (Vec<(i64, KafkaRecord)>, Option<i64>) {
    let mut aborted: Vec<(i64, i64)> = aborted.to_vec();
    aborted.sort_by_key(|(_, first)| *first);
    let mut pending = aborted.into_iter().peekable();
    let mut open: std::collections::BTreeSet<i64> = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    let mut end = None;
    for batch in batches {
        end = Some(batch.last_offset + 1);
        while let Some(&(pid, first)) = pending.peek() {
            if first <= batch.last_offset {
                open.insert(pid);
                pending.next();
            } else {
                break;
            }
        }
        if let Some(commit) = batch.control {
            if !commit {
                open.remove(&batch.producer_id);
            }
            continue;
        }
        if read_committed && batch.transactional && open.contains(&batch.producer_id) {
            continue;
        }
        out.extend(batch.records);
    }
    (out, end)
}

#[cfg(test)]
#[path = "kafka_compression_tests.rs"]
mod compression_tests;

#[cfg(test)]
mod tests {
    use super::super::codec::reference::{R, W};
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

    /// A Rust record encoder, kept as the differential reference.
    fn reference_record(out: &mut W, delta: i64, r: &KafkaRecord, base_ts: i64) -> KResult<()> {
        let mut body = W::new(false);
        body.i8(0);
        body.varint(r.timestamp.saturating_sub(base_ts));
        body.varint(delta);
        match &r.key {
            None => body.varint(-1),
            Some(k) => {
                body.varint(k.len() as i64);
                body.buf.extend_from_slice(k);
                &mut body
            }
        };
        match &r.value {
            None => body.varint(-1),
            Some(v) => {
                body.varint(v.len() as i64);
                body.buf.extend_from_slice(v);
                &mut body
            }
        };
        body.varint(r.headers.len() as i64);
        for (k, v) in &r.headers {
            body.varint(k.len() as i64);
            body.buf.extend_from_slice(k.as_bytes());
            body.varint(v.len() as i64);
            body.buf.extend_from_slice(v);
        }
        out.varint(body.buf.len() as i64);
        out.buf.extend_from_slice(&body.buf);
        Ok(())
    }

    fn reference_records(records: &[KafkaRecord], base_ts: i64) -> Vec<u8> {
        let mut raw = W::new(false);
        for (i, r) in records.iter().enumerate() {
            reference_record(&mut raw, i as i64, r, base_ts).unwrap();
        }
        raw.buf
    }

    /// A deterministic pseudo-random record set: absent and empty keys,
    /// values and header values, long fields (multi-byte varints) and
    /// timestamps at both ends of i64 (saturating deltas).
    fn random_records(seed: u64, n: usize) -> Vec<KafkaRecord> {
        let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let field = |next: &mut dyn FnMut() -> u64| -> Option<Vec<u8>> {
            match next() % 6 {
                0 => None,
                1 => Some(Vec::new()),
                2 => Some(vec![
                    (next() & 0xff) as u8;
                    200 + (next() % 20_000) as usize
                ]),
                _ => Some((0..(next() % 70)).map(|_| (next() & 0xff) as u8).collect()),
            }
        };
        (0..n)
            .map(|_| {
                let key = field(&mut next);
                let value = field(&mut next);
                let mut headers = BTreeMap::new();
                for h in 0..(next() % 5) {
                    let v = field(&mut next).unwrap_or_default();
                    headers.insert(format!("h{h}-{}", next() % 300), v);
                }
                let timestamp = match next() % 8 {
                    0 => i64::MIN + (next() % 3) as i64,
                    1 => i64::MAX - (next() % 3) as i64,
                    2 => -((next() % 1_000_000) as i64),
                    _ => 1_700_000_000_000 + (next() % 1_000_000) as i64,
                };
                KafkaRecord {
                    key,
                    value,
                    headers,
                    timestamp,
                }
            })
            .collect()
    }

    #[test]
    fn record_encoder_matches_the_rust_encoder() {
        let mut cases = vec![vec![KafkaRecord::default()], (0..40).map(rec).collect()];
        for seed in 0..200u64 {
            cases.push(random_records(seed, 1 + (seed % 37) as usize));
        }
        cases.push(random_records(9_999, 3_000));
        for (c, records) in cases.iter().enumerate() {
            for base_ts in [
                records.iter().map(|r| r.timestamp).min().unwrap(),
                0,
                i64::MIN,
                i64::MAX,
            ] {
                assert_eq!(
                    encode_records(records, base_ts).unwrap(),
                    reference_records(records, base_ts),
                    "case {c}, base_ts {base_ts}"
                );
            }
        }
    }

    /// Where a v2 batch's magic, stored CRC-32C and the attributes it
    /// covers sit in the frame.
    const TEST_MAGIC_AT: usize = 16;
    const TEST_CRC_AT: std::ops::Range<usize> = 17..21;
    const TEST_ATTRIBUTES_AT: usize = 21;
    /// Body lengths for the CRC differential: every length through a few
    /// slicing-by-8 steps, then longer pseudo-random ones.
    const CRC_SHORT_LENGTHS: usize = 70;
    const CRC_LONG_CASES: u64 = 200;
    const CRC_LONG_MAX: u64 = 70_000;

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
            assert_eq!(h[head::KIND], head::KIND_BATCH, "length {}", tail.len());
            assert_eq!(
                h[head::CRC_COMPUTED] as u32,
                crc32c::crc32c(&frame[TEST_ATTRIBUTES_AT..]),
                "length {}",
                tail.len()
            );
        }
    }

    #[test]
    fn encoded_batches_carry_the_crc32c_and_a_flipped_byte_fails_it() {
        let records: Vec<_> = (0..40).map(rec).collect();
        let batch = encode_batch(&records, KafkaCompression::None, ProducerStamp::NONE).unwrap();
        let stored = u32::from_be_bytes(batch[TEST_CRC_AT].try_into().unwrap());
        assert_eq!(stored, crc32c::crc32c(&batch[TEST_ATTRIBUTES_AT..]));
        assert_eq!(decode_batches(&batch, usize::MAX).unwrap().len(), 1);
        let mut bad = batch.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert!(matches!(
            decode_batches(&bad, usize::MAX),
            Err(Fail::Proto("batch checksum"))
        ));
    }

    #[test]
    fn batches_round_trip_in_every_codec() {
        let records: Vec<_> = (0..40).map(rec).collect();
        for codec in [
            KafkaCompression::None,
            KafkaCompression::Gzip,
            KafkaCompression::Snappy,
            KafkaCompression::Lz4,
            KafkaCompression::Zstd,
        ] {
            let stamp = ProducerStamp {
                id: 7,
                epoch: 2,
                sequence: 11,
                transactional: true,
            };
            let mut bytes = encode_batch(&records, codec, stamp).unwrap();
            // Rebase to offset 100 as a broker would.
            bytes[..8].copy_from_slice(&100i64.to_be_bytes());
            let batches = decode_batches(&bytes, 1 << 20).unwrap();
            assert_eq!(batches.len(), 1, "{codec:?}");
            let b = &batches[0];
            assert_eq!((b.base_offset, b.last_offset), (100, 139));
            assert!(b.transactional && b.control.is_none());
            assert_eq!(b.producer_id, 7);
            let got: Vec<_> = b.records.iter().map(|(_, r)| r.clone()).collect();
            assert_eq!(got, records, "{codec:?}");
            assert_eq!(b.records[5].0, 105);
            // A bounded decoder refuses an oversized expansion.
            if codec != KafkaCompression::None {
                assert!(decode_batches(&bytes, 100).is_err(), "{codec:?}");
            }
            // Any flipped payload byte fails the checksum.
            let mut bad = bytes.clone();
            let n = bad.len();
            bad[n - 3] ^= 0x40;
            assert!(decode_batches(&bad, 1 << 20).is_err(), "{codec:?}");
            // A truncated tail batch is dropped, not an error.
            let mut two = bytes.clone();
            two.extend_from_slice(&bytes[..bytes.len() - 5]);
            assert_eq!(decode_batches(&two, 1 << 20).unwrap().len(), 1);
        }
    }

    #[test]
    fn raw_snappy_blocks_decode_too() {
        let raw = vec![9u8; 1000];
        let block = snap::raw::Encoder::new().compress_vec(&raw).unwrap();
        assert_eq!(decompress(2, &block, 4096).unwrap(), raw);
        assert!(decompress(2, &block, 999).is_err());
        assert!(decompress(9, &block, 4096).is_err());
    }

    #[test]
    fn malformed_bytes_are_errors_not_panics() {
        let good = encode_batch(&[rec(3)], KafkaCompression::None, ProducerStamp::NONE).unwrap();
        for cut in 0..good.len() {
            let _ = decode_batches(&good[..cut], 1 << 20);
        }
        let mut x: u64 = 0x1234_5678;
        for _ in 0..2000 {
            let mut b = good.clone();
            for _ in 0..3 {
                x = x
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let i = (x >> 33) as usize % b.len();
                b[i] ^= (x >> 13) as u8;
            }
            let _ = decode_batches(&b, 1 << 20);
        }
        // Readers reject hostile lengths without allocating.
        let mut r = R::new(&[0x7f, 0xff, 0xff, 0xff], false);
        assert!(r.array().is_err());
        let mut r = R::new(
            &[
                0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1,
            ],
            true,
        );
        assert!(r.uvarint().is_err());
    }

    #[test]
    fn aborted_transactions_are_filtered() {
        let mk = |base: i64, pid: i64, txn: bool, control: Option<bool>, n: i64| Batch {
            base_offset: base,
            last_offset: base + n - 1,
            producer_id: pid,
            transactional: txn,
            control,
            records: if control.is_some() {
                Vec::new()
            } else {
                (0..n).map(|i| (base + i, rec(i as u8))).collect()
            },
        };
        let batches = vec![
            mk(0, 1, true, None, 2),        // aborted
            mk(2, 2, true, None, 2),        // committed
            mk(4, 1, true, Some(false), 1), // abort marker for 1
            mk(5, 2, true, Some(true), 1),  // commit marker for 2
            mk(6, 1, true, None, 1),        // a later, committed txn of 1
            mk(7, 1, true, Some(true), 1),
            mk(8, -1, false, None, 1), // non-transactional
        ];
        let (recs, end) = committed_records(batches.clone(), &[(1, 0)], true);
        let offsets: Vec<i64> = recs.iter().map(|(o, _)| *o).collect();
        assert_eq!(offsets, vec![2, 3, 6, 8]);
        assert_eq!(end, Some(9));
        let (recs, _) = committed_records(batches, &[(1, 0)], false);
        assert_eq!(recs.len(), 6);
    }

    #[test]
    fn varints_and_compact_strings_round_trip() {
        let mut w = W::new(true);
        for v in [0i64, 1, -1, 63, -64, 300, i64::MAX, i64::MIN] {
            w.varint(v);
        }
        w.str("héllo")
            .unwrap()
            .nstr(None)
            .unwrap()
            .bytes(&[1, 2])
            .unwrap()
            .tags();
        let mut r = R::new(&w.buf, true);
        for v in [0i64, 1, -1, 63, -64, 300, i64::MAX, i64::MIN] {
            assert_eq!(r.varint().unwrap(), v);
        }
        assert_eq!(r.str().unwrap(), "héllo");
        assert_eq!(r.nstr().unwrap(), None);
        assert_eq!(r.bytes().unwrap(), &[1, 2]);
        r.tags().unwrap();
        assert_eq!(r.rest(), 0);
        assert_eq!(host_of("127.0.0.1:9092"), "127.0.0.1");
        assert_eq!(host_of("[::1]:9092"), "::1");
        assert_eq!(host_of("broker"), "broker");
    }
}
