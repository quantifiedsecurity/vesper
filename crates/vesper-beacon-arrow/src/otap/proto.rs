//! Messages of `opentelemetry.proto.experimental.arrow.v1` (the OTel Arrow
//! protocol service file `arrow_service.proto`). Field numbers, types and
//! enum values follow the upstream file; this module carries no gRPC service
//! stubs.
//!
//! The protobuf wire codec is the Vesper port (`vesper/src/proto.ves`,
//! Rust-exit SH6 lane 18, #1413): it writes the bytes prost writes and
//! accepts what prost accepts. This module only sizes buffers and copies the
//! scanned fields out.

use crate::binding;

/// Return codes of the `otap_pb_scan_*` functions.
const PB_OK: u64 = 0;
const PB_INVALID_VARINT: u64 = 1;
const PB_INVALID_KEY: u64 = 2;
const PB_INVALID_WIRE_TYPE: u64 = 3;
const PB_INVALID_TAG: u64 = 4;
const PB_BUFFER_UNDERFLOW: u64 = 5;
const PB_UNEXPECTED_WIRE_TYPE: u64 = 6;
const PB_UNEXPECTED_END_GROUP: u64 = 7;
const PB_RECURSION_LIMIT: u64 = 8;
const PB_INVALID_STRING: u64 = 9;

/// Words per payload range (start, end) that `otap_pb_scan_batch` writes.
const RANGE_WORDS: usize = 2;
/// Payload ranges the first `otap_pb_scan_batch` call has room for; a batch
/// carries one payload per OTAP table, so this rarely needs a second call.
const INITIAL_PAYLOAD_SLOTS: usize = 16;

/// Why bytes are not a valid encoding of a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtoDecodeError {
    InvalidVarint,
    /// A field key above `u32::MAX`.
    InvalidKey,
    /// Wire type 6 or 7.
    InvalidWireType,
    /// Field number 0.
    InvalidTag,
    /// A length or fixed-width field runs past the end of the message.
    BufferUnderflow,
    /// A known field with the wrong wire type.
    UnexpectedWireType,
    /// An end-group key without its start-group key.
    UnexpectedEndGroup,
    /// Groups nested deeper than prost's recursion limit.
    RecursionLimit,
    /// A string field that is not UTF-8.
    InvalidString,
}
impl ProtoDecodeError {
    fn from_code(code: u64) -> Result<(), Self> {
        Err(match code {
            PB_OK => return Ok(()),
            PB_INVALID_VARINT => Self::InvalidVarint,
            PB_INVALID_KEY => Self::InvalidKey,
            PB_INVALID_WIRE_TYPE => Self::InvalidWireType,
            PB_INVALID_TAG => Self::InvalidTag,
            PB_BUFFER_UNDERFLOW => Self::BufferUnderflow,
            PB_UNEXPECTED_WIRE_TYPE => Self::UnexpectedWireType,
            PB_UNEXPECTED_END_GROUP => Self::UnexpectedEndGroup,
            PB_RECURSION_LIMIT => Self::RecursionLimit,
            PB_INVALID_STRING => Self::InvalidString,
            _ => unreachable!("unexpected protobuf scan code {code}"),
        })
    }
}
impl std::fmt::Display for ProtoDecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidVarint => "invalid varint",
            Self::InvalidKey => "invalid key value",
            Self::InvalidWireType => "invalid wire type value",
            Self::InvalidTag => "invalid tag value: 0",
            Self::BufferUnderflow => "buffer underflow",
            Self::UnexpectedWireType => "invalid wire type for a known field",
            Self::UnexpectedEndGroup => "unexpected end group tag",
            Self::RecursionLimit => "recursion limit reached",
            Self::InvalidString => "invalid string value: data is not UTF-8 encoded",
        })
    }
}
impl std::error::Error for ProtoDecodeError {}

/// A message with a protobuf wire encoding.
pub trait ProtoMessage: Sized {
    /// The exact length of [`ProtoMessage::encode_to_vec`]'s output.
    fn encoded_len(&self) -> usize;
    fn encode_to_vec(&self) -> Vec<u8>;
    fn decode(bytes: &[u8]) -> Result<Self, ProtoDecodeError>;
}

/// One message of the `ArrowTraces`/`ArrowMetrics`/`ArrowLogs` bidirectional
/// stream: a batch id and the Arrow IPC bytes of each payload stream.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BatchArrowRecords {
    pub batch_id: i64,
    pub arrow_payloads: Vec<ArrowPayload>,
    /// HPACK-encoded headers in upstream; Beacon always sends it empty and
    /// rejects nonempty headers on receipt (no HPACK decoder is provided).
    pub headers: Vec<u8>,
}

/// The next bytes of one Arrow IPC stream. `schema_id` names the stream:
/// a new id starts a new IPC stream (schema reset); the same id continues it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArrowPayload {
    pub schema_id: String,
    /// An [`ArrowPayloadType`] value.
    pub r#type: i32,
    pub record: Vec<u8>,
}

/// Acknowledgement returned on the response stream for one batch id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BatchStatus {
    pub batch_id: i64,
    /// A [`StatusCode`] value.
    pub status_code: i32,
    pub status_message: String,
}

/// An `i32` that names no variant of a protobuf enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownEnumValue(pub i32);
impl std::fmt::Display for UnknownEnumValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unknown enum value {}", self.0)
    }
}
impl std::error::Error for UnknownEnumValue {}

/// A protobuf enum: its variants with their wire values, `TryFrom<i32>` and
/// `From<Self> for i32`. The first variant is the default.
macro_rules! wire_enum {
    ($(#[$meta:meta])* $name:ident { $first:ident = $first_value:literal, $($variant:ident = $value:literal,)* }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(i32)]
        pub enum $name {
            #[default]
            $first = $first_value,
            $($variant = $value,)*
        }
        impl TryFrom<i32> for $name {
            type Error = UnknownEnumValue;
            fn try_from(value: i32) -> Result<Self, UnknownEnumValue> {
                match value {
                    $first_value => Ok(Self::$first),
                    $($value => Ok(Self::$variant),)*
                    _ => Err(UnknownEnumValue(value)),
                }
            }
        }
        impl From<$name> for i32 {
            fn from(value: $name) -> i32 {
                value as i32
            }
        }
    };
}

wire_enum!(ArrowPayloadType {
    Unknown = 0,
    ResourceAttrs = 1,
    ScopeAttrs = 2,
    UnivariateMetrics = 10,
    NumberDataPoints = 11,
    SummaryDataPoints = 12,
    HistogramDataPoints = 13,
    ExpHistogramDataPoints = 14,
    NumberDpAttrs = 15,
    SummaryDpAttrs = 16,
    HistogramDpAttrs = 17,
    ExpHistogramDpAttrs = 18,
    NumberDpExemplars = 19,
    HistogramDpExemplars = 20,
    ExpHistogramDpExemplars = 21,
    NumberDpExemplarAttrs = 22,
    HistogramDpExemplarAttrs = 23,
    ExpHistogramDpExemplarAttrs = 24,
    MultivariateMetrics = 25,
    MetricAttrs = 26,
    Logs = 30,
    LogAttrs = 31,
    Spans = 40,
    SpanAttrs = 41,
    SpanEvents = 42,
    SpanLinks = 43,
    SpanEventAttrs = 44,
    SpanLinkAttrs = 45,
});

wire_enum!(StatusCode {
    Ok = 0,
    Canceled = 1,
    InvalidArgument = 3,
    DeadlineExceeded = 4,
    PermissionDenied = 7,
    ResourceExhausted = 8,
    Aborted = 10,
    Internal = 13,
    Unavailable = 14,
    Unauthenticated = 16,
});

impl BatchStatus {
    pub fn ok(batch_id: i64) -> Self {
        Self {
            batch_id,
            status_code: StatusCode::Ok as i32,
            status_message: String::new(),
        }
    }
    pub fn is_ok(&self) -> bool {
        self.status_code == StatusCode::Ok as i32
    }
}

/// `bytes[start..end]` of a range a scanner returned.
fn range(bytes: &[u8], start: u64, end: u64) -> &[u8] {
    &bytes[start as usize..end as usize]
}

/// A string field a scanner already checked as UTF-8.
fn checked_string(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("the scanner checks string fields are UTF-8")
}

impl ArrowPayload {
    fn entry_len(&self) -> u64 {
        binding::otap_pb_payload_entry_len(
            self.schema_id.len() as u64,
            i64::from(self.r#type),
            self.record.len() as u64,
        )
    }
    fn decode_body(bytes: &[u8]) -> Result<Self, ProtoDecodeError> {
        let (mut schema_start, mut schema_end) = (0, 0);
        let mut payload_type = 0;
        let (mut record_start, mut record_end) = (0, 0);
        ProtoDecodeError::from_code(binding::otap_pb_scan_payload(
            bytes,
            &mut schema_start,
            &mut schema_end,
            &mut payload_type,
            &mut record_start,
            &mut record_end,
        ))?;
        Ok(Self {
            schema_id: checked_string(range(bytes, schema_start, schema_end)),
            // An `int32` field keeps the low 32 bits of its varint.
            r#type: payload_type as i32,
            record: range(bytes, record_start, record_end).to_vec(),
        })
    }
}

impl ProtoMessage for BatchArrowRecords {
    fn encoded_len(&self) -> usize {
        let payloads: u64 = self
            .arrow_payloads
            .iter()
            .map(ArrowPayload::entry_len)
            .sum();
        (binding::otap_pb_batch_id_len(self.batch_id)
            + payloads
            + binding::otap_pb_batch_headers_len(self.headers.len() as u64)) as usize
    }
    fn encode_to_vec(&self) -> Vec<u8> {
        let mut out = vec![0; self.encoded_len()];
        let mut pos = binding::otap_pb_batch_id_into(self.batch_id, &mut out) as usize;
        for p in &self.arrow_payloads {
            pos += binding::otap_pb_payload_entry_into(
                p.schema_id.as_bytes(),
                i64::from(p.r#type),
                &p.record,
                &mut out[pos..],
            ) as usize;
        }
        pos += binding::otap_pb_batch_headers_into(&self.headers, &mut out[pos..]) as usize;
        assert_eq!(pos, out.len(), "BatchArrowRecords encoded length");
        out
    }
    fn decode(bytes: &[u8]) -> Result<Self, ProtoDecodeError> {
        let mut ranges = vec![0u64; INITIAL_PAYLOAD_SLOTS * RANGE_WORDS];
        let mut scan = scan_batch(bytes, &mut ranges)?;
        let slots = scan.payload_count as usize;
        if slots * RANGE_WORDS > ranges.len() {
            ranges.resize(slots * RANGE_WORDS, 0);
            scan = scan_batch(bytes, &mut ranges)?;
        }
        let (pairs, _) = ranges[..slots * RANGE_WORDS].as_chunks::<RANGE_WORDS>();
        let arrow_payloads = pairs
            .iter()
            .map(|&[start, end]| ArrowPayload::decode_body(range(bytes, start, end)))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            batch_id: scan.batch_id as i64,
            arrow_payloads,
            headers: range(bytes, scan.headers_start, scan.headers_end).to_vec(),
        })
    }
}

/// The fields `otap_pb_scan_batch` returns besides the payload ranges.
struct BatchScan {
    batch_id: u64,
    headers_start: u64,
    headers_end: u64,
    payload_count: u64,
}

fn scan_batch(bytes: &[u8], ranges: &mut [u64]) -> Result<BatchScan, ProtoDecodeError> {
    let mut scan = BatchScan {
        batch_id: 0,
        headers_start: 0,
        headers_end: 0,
        payload_count: 0,
    };
    ProtoDecodeError::from_code(binding::otap_pb_scan_batch(
        bytes,
        &mut scan.batch_id,
        &mut scan.headers_start,
        &mut scan.headers_end,
        ranges,
        &mut scan.payload_count,
    ))?;
    Ok(scan)
}

impl ProtoMessage for BatchStatus {
    fn encoded_len(&self) -> usize {
        binding::otap_pb_status_len(
            self.batch_id,
            i64::from(self.status_code),
            self.status_message.len() as u64,
        ) as usize
    }
    fn encode_to_vec(&self) -> Vec<u8> {
        let mut out = vec![0; self.encoded_len()];
        let written = binding::otap_pb_status_into(
            self.batch_id,
            i64::from(self.status_code),
            self.status_message.as_bytes(),
            &mut out,
        ) as usize;
        assert_eq!(written, out.len(), "BatchStatus encoded length");
        out
    }
    fn decode(bytes: &[u8]) -> Result<Self, ProtoDecodeError> {
        let (mut batch_id, mut status_code) = (0, 0);
        let (mut message_start, mut message_end) = (0, 0);
        ProtoDecodeError::from_code(binding::otap_pb_scan_status(
            bytes,
            &mut batch_id,
            &mut status_code,
            &mut message_start,
            &mut message_end,
        ))?;
        Ok(Self {
            batch_id: batch_id as i64,
            // An `int32` field keeps the low 32 bits of its varint.
            status_code: status_code as i32,
            status_message: checked_string(range(bytes, message_start, message_end)),
        })
    }
}
