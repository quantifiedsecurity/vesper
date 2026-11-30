//! Strict, bounded DER profile. This is not an ASN.1 SET, X.509, PKCS#8,
//! secret/constant-time parser, or a generic ASN.1 schema compiler.
//!
//! Supported: primitive BOOLEAN, arbitrary minimal signed two's-complement
//! INTEGER bytes, BIT STRING (preserving bit length), OCTET STRING, UTF8String,
//! IA5String, PrintableString, NULL, OID,
//! SEQUENCE, and explicitly schema-typed SET OF. [`Schema::Any`] never infers
//! SET OF from tag 17; ASN.1 SET is unsupported. All non-universal tags and
//! unimplemented universal strings/times/types return an explicit unsupported
//! error. OID subidentifiers, including the combined first two arcs, fit u64;
//! larger legal ASN.1 OIDs are outside this profile and return overflow.
//!
//! Parsing borrows payloads and uses a bounded flat node index after validation.
//! Schema and value visits count every shared DAG occurrence, not just distinct
//! references. Depth has a hard ceiling of 64. Direct typed encoding validates
//! before allocation, sorts SET OF by complete canonical child DER octets, and
//! retains duplicates as an unordered multiset. The conservative intermediate
//! reservation sums every node's complete encoded length: this bounds retained
//! child buffers plus parent output during construction. Metadata separately
//! reserves two Vec controls plus two usize per encoded node. These are logical
//! payload reservations, excluding allocator rounding, capacity overhead and
//! caller-owned schema/value memory; not RSS or general OOM guarantees.
//!
//! Encoders use private scratch and copy to the caller only after success. All
//! returned failures preserve caller output, source owners and output suffixes.
//! Prefix parsing returns the exact consumed extent; only [`parse_exact`] rejects
//! trailing bytes. No cryptographic authenticity or formal bijection proof is
//! inferred from accepted canonical encodings.
#![forbid(unsafe_code)]

/// ITU-T X.690 (BER/DER) identifier and length octets.
mod x690 {
    /// DER encodes TRUE as all ones (X.690 §11.1).
    pub const TRUE: u8 = 0xff;
}
use x690::*;

/// Ceilings [`Limits`] may not exceed.
const ENCODE_METADATA: usize =
    2 * core::mem::size_of::<Vec<u8>>() + 2 * core::mem::size_of::<usize>();
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_input_bytes: usize,
    pub max_value_bytes: usize,
    pub max_nodes: usize,
    pub max_schema_nodes: usize,
    pub max_depth: usize,
    pub max_work: usize,
    pub max_metadata_bytes: usize,
    pub max_output_bytes: usize,
    pub max_intermediate_bytes: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 1024 * 1024,
            max_value_bytes: 1024 * 1024,
            max_nodes: 4096,
            max_schema_nodes: 1024,
            max_depth: 32,
            max_work: 16 * 1024 * 1024,
            max_metadata_bytes: 512 * 1024,
            max_output_bytes: 1024 * 1024,
            max_intermediate_bytes: 8 * 1024 * 1024,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    InvalidLimits,
    InputLimit,
    ValueLimit,
    NodeLimit,
    SchemaLimit,
    DepthLimit,
    WorkLimit,
    MetadataLimit,
    OutputLimit,
    IntermediateLimit,
    AllocationFailed,
    Overflow,
    UnexpectedEof,
    TrailingBytes,
    IndefiniteLength,
    NonCanonicalTag,
    NonCanonicalLength,
    Constructed,
    Boolean,
    Integer,
    BitString,
    ObjectIdentifier,
    Utf8String,
    Ia5String,
    PrintableString,
    Null,
    SetOrder,
    SchemaMismatch,
    SetSchemaRequired,
    EndOfContents,
    OutputTooSmall,
    UnsupportedTag { class: u8, number: u64 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub offset: usize,
}
pub type Result<T> = core::result::Result<T, Error>;
fn error(kind: ErrorKind, offset: usize) -> Error {
    Error { kind, offset }
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:?} at byte {}", self.kind, self.offset)
    }
}
impl std::error::Error for Error {}
/// Borrowed schema: Sequence is an exact ordered field list; SequenceOf is
/// homogeneous repetition. Tag 17 requires SetOf explicitly; ASN.1 SET is absent.
/// Any accepts only supported primitives and recursively untyped SEQUENCE.
pub enum Schema<'s> {
    Any,
    Boolean,
    Integer,
    BitString,
    OctetString,
    Null,
    ObjectIdentifier,
    Utf8String,
    Ia5String,
    PrintableString,
    Sequence(&'s [Schema<'s>]),
    SequenceOf(&'s Schema<'s>),
    SetOf(&'s Schema<'s>),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Boolean,
    Integer,
    BitString,
    OctetString,
    Null,
    ObjectIdentifier,
    Utf8String,
    Ia5String,
    PrintableString,
    Sequence,
    SetOf,
}
#[derive(Debug)]
struct Record {
    kind: Kind,
    start: usize,
    content: usize,
    end: usize,
    next: usize,
    depth: usize,
}
#[derive(Debug)]
pub struct Document<'a> {
    input: &'a [u8],
    records: Vec<Record>,
}
impl<'a> Document<'a> {
    pub fn raw(&self) -> &'a [u8] {
        self.input
    }
    pub fn node_count(&self) -> usize {
        self.records.len()
    }
    /// Requested flat node-record payload, excluding allocator overhead/capacity.
    pub fn metadata_bytes(&self) -> usize {
        self.records.len() * core::mem::size_of::<Record>()
    }

    pub fn root(&self) -> Node<'_, 'a> {
        Node {
            doc: self,
            index: 0,
        }
    }
    pub fn nodes(&self) -> impl ExactSizeIterator<Item = Node<'_, 'a>> {
        (0..self.records.len()).map(|index| Node { doc: self, index })
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Node<'d, 'a> {
    doc: &'d Document<'a>,
    index: usize,
}
impl<'d, 'a> Node<'d, 'a> {
    pub fn kind(self) -> Kind {
        self.doc.records[self.index].kind
    }
    pub fn raw(self) -> &'a [u8] {
        let r = &self.doc.records[self.index];
        &self.doc.input[r.start..r.end]
    }
    pub fn content(self) -> &'a [u8] {
        let r = &self.doc.records[self.index];
        &self.doc.input[r.content..r.end]
    }
    pub fn children(self) -> Children<'d, 'a> {
        Children {
            doc: self.doc,
            index: self.index + 1,
            end: self.doc.records[self.index].next,
        }
    }
    pub fn boolean(self) -> Option<bool> {
        (self.kind() == Kind::Boolean).then(|| self.content()[0] == TRUE)
    }
    pub fn integer_bytes(self) -> Option<&'a [u8]> {
        (self.kind() == Kind::Integer).then(|| self.content())
    }
    pub fn as_i64(self) -> Result<i64> {
        let bytes = self
            .integer_bytes()
            .ok_or(error(ErrorKind::SchemaMismatch, 0))?;
        let value = crate::port::vesper::der_as_i64(bytes).map_err(port::error)?;
        Ok(value as i64)
    }
    pub fn bit_string(self) -> Option<(u8, &'a [u8])> {
        (self.kind() == Kind::BitString).then(|| (self.content()[0], &self.content()[1..]))
    }
    pub fn octets(self) -> Option<&'a [u8]> {
        (self.kind() == Kind::OctetString).then(|| self.content())
    }
    pub fn utf8_string(self) -> Option<&'a str> {
        (self.kind() == Kind::Utf8String)
            .then(|| core::str::from_utf8(self.content()).expect("validated UTF8String"))
    }
    pub fn ia5_string(self) -> Option<&'a str> {
        (self.kind() == Kind::Ia5String)
            .then(|| core::str::from_utf8(self.content()).expect("validated IA5String"))
    }
    pub fn printable_string(self) -> Option<&'a str> {
        (self.kind() == Kind::PrintableString)
            .then(|| core::str::from_utf8(self.content()).expect("validated PrintableString"))
    }
    pub fn oid_bytes(self) -> Option<&'a [u8]> {
        (self.kind() == Kind::ObjectIdentifier).then(|| self.content())
    }
}
pub struct Children<'d, 'a> {
    doc: &'d Document<'a>,
    index: usize,
    end: usize,
}
impl<'d, 'a> Iterator for Children<'d, 'a> {
    type Item = Node<'d, 'a>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.end {
            return None;
        }
        let node = Node {
            doc: self.doc,
            index: self.index,
        };
        self.index = self.doc.records[self.index].next;
        Some(node)
    }
}
/// Exact DER prefix extent, with a document borrowing only that validated prefix.
/// The caller retains input and can inspect/parse `&input[consumed..]` explicitly.
pub fn parse_prefix<'a>(
    input: &'a [u8],
    schema: &Schema<'_>,
    limits: Limits,
) -> Result<(Document<'a>, usize)> {
    let sch = port::flatten_schema(schema);
    let words = crate::port::vesper::der_parse_prefix(input, &sch, &port::limits(limits))
        .map_err(port::error)?;
    let (consumed, recs) = words.split_last().expect("consumed length");
    let consumed = *consumed as usize;
    let records = recs
        .as_chunks::<6>()
        .0
        .iter()
        .map(|r| Record {
            kind: port::KINDS[r[0] as usize],
            start: r[1] as usize,
            content: r[2] as usize,
            end: r[3] as usize,
            next: r[4] as usize,
            depth: r[5] as usize,
        })
        .collect();
    Ok((
        Document {
            input: &input[..consumed],
            records,
        },
        consumed,
    ))
}
pub fn parse_exact<'a>(
    input: &'a [u8],
    schema: &Schema<'_>,
    limits: Limits,
) -> Result<Document<'a>> {
    let (document, consumed) = parse_prefix(input, schema, limits)?;
    if consumed != input.len() {
        return Err(error(ErrorKind::TrailingBytes, consumed));
    }
    Ok(document)
}
/// Primitive bytes must be canonical for their declared type. SET OF input order
/// is arbitrary: the encoder sorts complete canonical child encodings. Duplicates
/// are retained (multiset semantics). No ASN.1 SET variant is provided.
pub enum Value<'a> {
    Boolean(bool),
    Integer(&'a [u8]),
    BitString { unused_bits: u8, bytes: &'a [u8] },
    OctetString(&'a [u8]),
    Null,
    ObjectIdentifier(&'a [u8]),
    Utf8String(&'a str),
    Ia5String(&'a str),
    PrintableString(&'a str),
    Sequence(&'a [Value<'a>]),
    SetOf(&'a [Value<'a>]),
}
impl Value<'_> {
    fn kind(&self) -> Kind {
        match self {
            Self::Boolean(_) => Kind::Boolean,
            Self::Integer(_) => Kind::Integer,
            Self::BitString { .. } => Kind::BitString,
            Self::OctetString(_) => Kind::OctetString,
            Self::Null => Kind::Null,
            Self::ObjectIdentifier(_) => Kind::ObjectIdentifier,
            Self::Utf8String(_) => Kind::Utf8String,
            Self::Ia5String(_) => Kind::Ia5String,
            Self::PrintableString(_) => Kind::PrintableString,
            Self::Sequence(_) => Kind::Sequence,
            Self::SetOf(_) => Kind::SetOf,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EncodingPlan {
    pub encoded_bytes: usize,
    pub nodes: usize,
    pub metadata_bytes: usize,
    pub intermediate_bytes: usize,
}
pub fn encoding_plan(
    value: &Value<'_>,
    schema: &Schema<'_>,
    limits: Limits,
) -> Result<EncodingPlan> {
    let (vals, arena) = port::flatten_value(value);
    let sch = port::flatten_schema(schema);
    let p = crate::port::vesper::der_encoding_plan(&vals, &arena, &sch, &port::limits(limits))
        .map_err(port::error)?;
    Ok(EncodingPlan {
        encoded_bytes: p.a as usize,
        nodes: p.b as usize,
        metadata_bytes: p.c as usize,
        intermediate_bytes: p.d as usize,
    })
}
pub fn encoded_len(value: &Value<'_>, schema: &Schema<'_>, limits: Limits) -> Result<usize> {
    Ok(encoding_plan(value, schema, limits)?.encoded_bytes)
}
/// All validation, size/work/schema/node/metadata/intermediate limits and output
/// capacity checks precede allocation. All returned failures leave output intact.
pub fn encode_into(
    value: &Value<'_>,
    schema: &Schema<'_>,
    output: &mut [u8],
    limits: Limits,
) -> Result<usize> {
    let (vals, arena) = port::flatten_value(value);
    let sch = port::flatten_schema(schema);
    let n =
        crate::port::vesper::der_encode_into(&vals, &arena, &sch, &port::limits(limits), output)
            .map_err(port::error)?;
    Ok(n as usize)
}
/// Reconstructs canonical tags/lengths and recursively re-encodes the validated
/// node tree. Typed SET OF evidence is retained by Document; no schema is newly
/// supplied or walked here. Budgets apply again before allocation/output writes.
pub fn reencode_into(document: &Document<'_>, output: &mut [u8], limits: Limits) -> Result<usize> {
    let mut recs = Vec::with_capacity(document.records.len() * 6);
    for r in &document.records {
        recs.extend([
            r.kind as u64,
            r.start as u64,
            r.content as u64,
            r.end as u64,
            r.next as u64,
            r.depth as u64,
        ]);
    }
    let n = crate::port::vesper::der_reencode_into(
        &recs,
        document.input,
        &port::limits(limits),
        output,
    )
    .map_err(port::error)?;
    Ok(n as usize)
}

/// The port-backed build's DER glue: schema and value graphs (shared nodes
/// once, node 0 the root), limits and failures. See `vesper/src/der.ves`.
mod port {
    use super::{ENCODE_METADATA, Error, ErrorKind, Kind, Limits, Record, Schema, Value};
    use crate::port_binding::GErr;
    use std::collections::HashMap;

    pub(super) const KINDS: [Kind; 11] = [
        Kind::Boolean,
        Kind::Integer,
        Kind::BitString,
        Kind::OctetString,
        Kind::Null,
        Kind::ObjectIdentifier,
        Kind::Utf8String,
        Kind::Ia5String,
        Kind::PrintableString,
        Kind::Sequence,
        Kind::SetOf,
    ];

    const ERRORS: [ErrorKind; 31] = [
        ErrorKind::InvalidLimits,
        ErrorKind::InputLimit,
        ErrorKind::ValueLimit,
        ErrorKind::NodeLimit,
        ErrorKind::SchemaLimit,
        ErrorKind::DepthLimit,
        ErrorKind::WorkLimit,
        ErrorKind::MetadataLimit,
        ErrorKind::OutputLimit,
        ErrorKind::IntermediateLimit,
        ErrorKind::AllocationFailed,
        ErrorKind::Overflow,
        ErrorKind::UnexpectedEof,
        ErrorKind::TrailingBytes,
        ErrorKind::IndefiniteLength,
        ErrorKind::NonCanonicalTag,
        ErrorKind::NonCanonicalLength,
        ErrorKind::Constructed,
        ErrorKind::Boolean,
        ErrorKind::Integer,
        ErrorKind::BitString,
        ErrorKind::ObjectIdentifier,
        ErrorKind::Utf8String,
        ErrorKind::Ia5String,
        ErrorKind::PrintableString,
        ErrorKind::Null,
        ErrorKind::SetOrder,
        ErrorKind::SchemaMismatch,
        ErrorKind::SetSchemaRequired,
        ErrorKind::EndOfContents,
        ErrorKind::OutputTooSmall,
    ];

    pub(super) fn error(e: GErr) -> Error {
        let kind = match ERRORS.get(e.kind as usize) {
            Some(kind) => *kind,
            None => ErrorKind::UnsupportedTag {
                class: e.a as u8,
                number: e.b,
            },
        };
        super::error(kind, e.offset as usize)
    }

    pub(super) fn limits(l: Limits) -> [u64; 11] {
        [
            l.max_input_bytes as u64,
            l.max_value_bytes as u64,
            l.max_nodes as u64,
            l.max_schema_nodes as u64,
            l.max_depth as u64,
            l.max_work as u64,
            l.max_metadata_bytes as u64,
            l.max_output_bytes as u64,
            l.max_intermediate_bytes as u64,
            core::mem::size_of::<Record>() as u64,
            ENCODE_METADATA as u64,
        ]
    }

    /// Numbers nodes by address in discovery order (iteratively, so deep
    /// caller graphs cannot exhaust the stack) and writes each record.
    fn graph<'n, T>(
        root: &'n T,
        mut record: impl FnMut(&'n T, &mut Vec<&'n T>, &mut Vec<u64>),
    ) -> Vec<u64> {
        let mut ids: HashMap<*const T, u64> = HashMap::new();
        let mut order: Vec<&'n T> = vec![root];
        ids.insert(root, 0);
        let mut bodies: Vec<u64> = Vec::new();
        let mut offsets: Vec<u64> = Vec::new();
        let mut children: Vec<&'n T> = Vec::new();
        let mut i = 0;
        while i < order.len() {
            let node = order[i];
            offsets.push(bodies.len() as u64);
            children.clear();
            let at = bodies.len();
            record(node, &mut children, &mut bodies);
            // Child ids follow the record's operand words in order.
            let first = bodies.len() - children.len();
            debug_assert!(first >= at);
            for (slot, child) in bodies[first..].iter_mut().zip(children.drain(..)) {
                let next = order.len() as u64;
                let id = *ids.entry(child as *const T).or_insert(next);
                if id == next {
                    order.push(child);
                }
                *slot = id;
            }
            i += 1;
        }
        let n = order.len();
        let mut words = Vec::with_capacity(1 + n + bodies.len());
        words.push(n as u64);
        words.extend(offsets.iter().map(|o| o + 1 + n as u64));
        words.extend(bodies);
        words
    }

    pub(super) fn flatten_schema(schema: &Schema<'_>) -> Vec<u64> {
        graph(schema, |s, children, out| match s {
            Schema::Sequence(fields) => {
                out.extend([10, fields.len() as u64]);
                for f in *fields {
                    out.push(0);
                    children.push(f);
                }
            }
            Schema::SequenceOf(child) | Schema::SetOf(child) => {
                out.push(if matches!(s, Schema::SetOf(_)) {
                    12
                } else {
                    11
                });
                out.push(0);
                children.push(child);
            }
            other => out.push(match other {
                Schema::Any => 0,
                Schema::Boolean => 1,
                Schema::Integer => 2,
                Schema::BitString => 3,
                Schema::OctetString => 4,
                Schema::Null => 5,
                Schema::ObjectIdentifier => 6,
                Schema::Utf8String => 7,
                Schema::Ia5String => 8,
                _ => 9,
            }),
        })
    }

    /// The value graph and the arena of its primitive payloads.
    pub(super) fn flatten_value(value: &Value<'_>) -> (Vec<u64>, Vec<u8>) {
        // Shared payload slices are copied once.
        let mut arena = crate::port::Arena::new(true);
        let words = graph(value, |v, children, out| {
            out.push(v.kind() as u64);
            let mut bytes = |out: &mut Vec<u64>, b: &[u8]| out.extend(arena.put(b));
            match v {
                Value::Boolean(b) => out.push(u64::from(*b)),
                Value::Null => {}
                Value::BitString {
                    unused_bits,
                    bytes: b,
                } => {
                    out.push(u64::from(*unused_bits));
                    bytes(out, b);
                }
                Value::Integer(b) | Value::OctetString(b) | Value::ObjectIdentifier(b) => {
                    bytes(out, b)
                }
                Value::Utf8String(t) | Value::Ia5String(t) | Value::PrintableString(t) => {
                    bytes(out, t.as_bytes())
                }
                Value::Sequence(items) | Value::SetOf(items) => {
                    out.push(items.len() as u64);
                    for item in *items {
                        out.push(0);
                        children.push(item);
                    }
                }
            }
        });
        (words, arena.bytes)
    }
}
