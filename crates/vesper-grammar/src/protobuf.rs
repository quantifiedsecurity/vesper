//! Schema-driven canonical Protobuf host profile. Standard Protobuf has no
//! universal canonical encoding. This policy preserves explicit singular
//! presence/defaults and ordered repeated elements. See PROFILE and module docs.
//!
//! Fields are ascending, unknowns forbidden, singular duplicates forbidden.
//! Repeated numeric scalars have exactly one nonempty packed segment. Other
//! repeated fields have contiguous ordered unpacked occurrences. Empty repeated
//! values are represented by absence. Schemas are flat, sorted and acyclic.
//! No maps, groups, enums, floats, oneofs, extensions, source macros,
//! Regions, SIMD, constant-time or proof claims are supplied.
//!
//! PROFILE is selected out-of-band with a fixed validated schema; it is not a
//! Protobuf field or a claim that ordinary Protobuf serialization is canonical.
//! Every singular field is optional with explicit presence: absence differs
//! from present zero/false/empty bytes/string/message. One FieldValue represents
//! each repeated element; no entries represents an empty repetition. Nested
//! messages are recursively validated and exact within their declared lengths.
//! Strings use valid UTF-8 without Unicode normalization. Reserved schema field
//! numbers 19000..=19999 are unsupported. Root and length-delimited wire extents
//! cannot exceed i32::MAX bytes even if caller resource limits are increased.
//!
//! parse_exact consumes the whole supplied slice, but raw Protobuf has no
//! self-contained framing. A complete field-boundary prefix can itself be a valid
//! different optional message; use an outer length frame for transport boundaries.
//! Unknown, duplicate, out-of-order, non-minimal and alternate packed forms fail.
//!
//! Schema validation borrows descriptors and uses one fallible bounded temporary
//! metadata vector. Parse results own only bounded field metadata; strings/bytes
//! borrow actual input. Before each vector growth the cumulative requested
//! capacity bytes, relocation work and node budget are checked. Limits describe
//! requested payload, not allocator rounding, caller allocations or process RSS.
//! Encoding borrows typed values and fully preflights without metadata allocation;
//! its second pass recomputes bounded nested lengths without recursive cloning.
//! Work units are deterministic accounting, not time or CPU-instruction counts.
//!
//! ```
//! use vesper_grammar::protobuf::{Schema, MessageSchema, FieldSchema, Kind, Limits};
//! let definitions = [MessageSchema { fields: vec![FieldSchema {
//!     number: 1, kind: Kind::U64, repeated: false,
//! }] }];
//! let schema = Schema::validate(&definitions, 0, Limits::default())?;
//! let value = schema.parse_exact(&[0x08, 0x96, 0x01])?;
//! let mut output = [0; 3];
//! assert_eq!(schema.encode_into(&value, &mut output)?, 3);
//! assert_eq!(output, [0x08, 0x96, 0x01]);
//! # Ok::<(), vesper_grammar::protobuf::Error>(())
//! ```
//! Recursive logical values deliberately have no Clone implementation:
//! ```compile_fail
//! use vesper_grammar::protobuf::Value;
//! fn duplicate(value: Value<'_>) { let _copy = value.clone(); }
//! ```
use core::fmt;

use crate::port;

pub const PROFILE: &str = "vesper.protobuf.explicit-presence/1";
pub const HARD_DEPTH: usize = 64;
/// Protobuf message/length-delimited payload ceiling, independent of caller budgets.
pub const MAX_WIRE_BYTES: usize = i32::MAX as usize;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    U32,
    U64,
    Int32,
    Int64,
    Sint32,
    Sint64,
    Bool,
    Fixed32,
    Fixed64,
    Sfixed32,
    Sfixed64,
    String,
    Bytes,
    Message(usize),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldSchema {
    pub number: u32,
    pub kind: Kind,
    pub repeated: bool,
}
#[derive(Debug, Eq, PartialEq)]
pub struct MessageSchema {
    pub fields: Vec<FieldSchema>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Message<'a> {
    pub fields: Vec<FieldValue<'a>>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct FieldValue<'a> {
    pub number: u32,
    pub value: Value<'a>,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Value<'a> {
    U32(u32),
    U64(u64),
    Int32(i32),
    Int64(i64),
    Sint32(i32),
    Sint64(i64),
    Bool(bool),
    Fixed32(u32),
    Fixed64(u64),
    Sfixed32(i32),
    Sfixed64(i64),
    String(&'a str),
    Bytes(&'a [u8]),
    Message(Message<'a>),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    Schema,
    FieldNumber,
    RecursiveSchema,
    Order,
    Duplicate,
    UnknownField,
    WireType,
    NonCanonical,
    Truncated,
    Utf8,
    Overflow,
    TypeMismatch,
    InputLimit,
    OutputLimit,
    OutputTooSmall,
    PayloadLimit,
    NodeLimit,
    DepthLimit,
    WorkLimit,
    MetadataLimit,
    AllocationFailed,
}
/// Wire errors carry input byte offsets; schema errors may use a message index,
/// and direct/preflight resource errors use zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Error {
    pub kind: ErrorKind,
    pub offset: usize,
}
impl Error {
    const fn at(kind: ErrorKind, offset: usize) -> Self {
        Self { kind, offset }
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} at offset {}", self.kind, self.offset)
    }
}
impl std::error::Error for Error {}
pub type Result<T> = core::result::Result<T, Error>;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_schema_messages: usize,
    pub max_schema_fields: usize,
    pub max_fields_per_message: usize,
    pub max_depth: usize,
    pub max_input_bytes: usize,
    pub max_output_bytes: usize,
    pub max_payload_bytes: usize,
    pub max_nodes: usize,
    pub max_metadata_bytes: usize,
    pub max_work: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_schema_messages: 128,
            max_schema_fields: 1024,
            max_fields_per_message: 128,
            max_depth: 32,
            max_input_bytes: 4 * 1024 * 1024,
            max_output_bytes: 4 * 1024 * 1024,
            max_payload_bytes: 1024 * 1024,
            max_nodes: 65_536,
            max_metadata_bytes: 8 * 1024 * 1024,
            max_work: 64 * 1024 * 1024,
        }
    }
}
// Only its size is used: the Rust build's per-node metadata, which the budget
// counts and the port charges the same.
#[allow(dead_code)]
#[derive(Clone, Copy, Default)]
struct Meta {
    color: u8,
    height: usize,
}
/// Validated borrowed schema. No unvalidated recursive schema/value is cloned.
#[derive(Debug)]
pub struct Schema<'s> {
    messages: &'s [MessageSchema],
    root: usize,
    limits: Limits,
    /// The schema flattened for the port (`port::flatten_schema`).
    flat: Vec<u64>,
}
impl<'s> Schema<'s> {
    pub fn validate(messages: &'s [MessageSchema], root: usize, limits: Limits) -> Result<Self> {
        let flat = port::flatten_schema(messages);
        let lim = port::protobuf_limits(limits, size_of::<Meta>());
        port::vesper::pb_schema_validate(&flat, root as u64, &lim).map_err(protobuf_error)?;
        Ok(Self {
            messages,
            root,
            limits,
            flat,
        })
    }
    fn port_limits(&self) -> [u64; 12] {
        port::protobuf_limits(self.limits, size_of::<Meta>())
    }
    pub fn root(&self) -> usize {
        self.root
    }
    pub fn limits(&self) -> Limits {
        self.limits
    }
    pub fn messages(&self) -> &[MessageSchema] {
        self.messages
    }
    /// Parses every input byte as part of one complete message. Protobuf itself
    /// is not self-framing; use an outer length frame for concatenated messages.
    pub fn parse_exact<'a>(&self, input: &'a [u8]) -> Result<Message<'a>> {
        let words =
            port::vesper::pb_parse_exact(&self.flat, self.root as u64, &self.port_limits(), input)
                .map_err(protobuf_error)?;
        Ok(port::protobuf_message(&words, &mut 0, input))
    }
    pub fn encoded_size(&self, message: &Message<'_>) -> Result<usize> {
        let (values, _) = port::flatten_protobuf(message, false);
        let n = port::vesper::pb_encoded_size(
            &self.flat,
            self.root as u64,
            &self.port_limits(),
            &values,
        )
        .map_err(protobuf_error)?;
        Ok(n as usize)
    }
    /// Every Result failure preserves every caller output byte and all borrowed
    /// schema/message owners. No output mutation happens before full preflight.
    pub fn encode_into(&self, message: &Message<'_>, output: &mut [u8]) -> Result<usize> {
        let (values, arena) = port::flatten_protobuf(message, true);
        let n = port::vesper::pb_encode_into(
            &self.flat,
            self.root as u64,
            &self.port_limits(),
            &values,
            &arena,
            output,
        )
        .map_err(protobuf_error)?;
        Ok(n as usize)
    }
}
// These second-pass calculations cannot overflow after full bounded preflight.
// They do not allocate or clone. The depth-weighted work reservation covers
// repeated size visits by ancestors while writing nested message lengths.

fn protobuf_error(e: port::vesper::GErr) -> Error {
    const KINDS: [ErrorKind; 21] = [
        ErrorKind::Schema,
        ErrorKind::FieldNumber,
        ErrorKind::RecursiveSchema,
        ErrorKind::Order,
        ErrorKind::Duplicate,
        ErrorKind::UnknownField,
        ErrorKind::WireType,
        ErrorKind::NonCanonical,
        ErrorKind::Truncated,
        ErrorKind::Utf8,
        ErrorKind::Overflow,
        ErrorKind::TypeMismatch,
        ErrorKind::InputLimit,
        ErrorKind::OutputLimit,
        ErrorKind::OutputTooSmall,
        ErrorKind::PayloadLimit,
        ErrorKind::NodeLimit,
        ErrorKind::DepthLimit,
        ErrorKind::WorkLimit,
        ErrorKind::MetadataLimit,
        ErrorKind::AllocationFailed,
    ];
    Error::at(KINDS[e.kind as usize], e.offset as usize)
}
