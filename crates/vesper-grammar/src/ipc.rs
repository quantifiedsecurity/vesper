//! Actual Arrow IPC streams: metadata V4/V5, flat signed i64 fields, no
//! dictionaries, compression, nested arrays, variadic buffers or custom metadata.
//! FlatBuffer objects/offsets and stream framing are checked before borrowed
//! columns are published. Padding is opaque (Arrow IPC is not canonical).
//! Mandatory relative eight-byte IPC alignment is independent of optional
//! relative/host-address 64-byte suitability. No unsafe casts or SIMD occur.
use crate::arrow::{AlignmentProfile, I64Column};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Configuration,
    InputLimit,
    MetadataLimit,
    CountLimit,
    NameLimit,
    DepthLimit,
    WorkLimit,
    AllocationLimit,
    AllocationFailed,
    Overflow,
    UnexpectedEof,
    Framing,
    Flatbuffer,
    Alignment,
    Aliasing,
    Utf8,
    Schema,
    MissingSchema,
    UnsupportedVersion,
    UnsupportedHeader,
    UnsupportedType,
    UnsupportedEndian,
    UnsupportedDictionary,
    UnsupportedCompression,
    UnsupportedMetadata,
    UnsupportedFeature,
    UnsupportedNested,
    UnsupportedVariadic,
    Descriptor,
    NonNullable,
    TrailingBytes,
    Column(crate::ErrorKind),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub offset: usize,
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:?} at byte {}", self.kind, self.offset)
    }
}
impl std::error::Error for Error {}
pub type Result<T> = core::result::Result<T, Error>;
fn err(kind: ErrorKind, offset: usize) -> Error {
    Error { kind, offset }
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_input_bytes: usize,
    pub max_metadata_bytes: usize,
    pub max_total_metadata_bytes: usize,
    pub max_fields: usize,
    pub max_batches: usize,
    pub max_rows_per_batch: usize,
    pub max_total_rows: usize,
    pub max_name_bytes: usize,
    pub max_metadata_objects: usize,
    pub max_depth: usize,
    /// Abstract byte/element/overlap work units, not CPU instructions or time.
    pub max_work: usize,
    /// Cumulative requested metadata vector payload capacities, not exact RSS.
    pub max_allocation_bytes: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 32 * 1024 * 1024,
            max_metadata_bytes: 1024 * 1024,
            max_total_metadata_bytes: 4 * 1024 * 1024,
            max_fields: 64,
            max_batches: 256,
            max_rows_per_batch: 1_048_576,
            max_total_rows: 4_194_304,
            max_name_bytes: 256,
            max_metadata_objects: 2048,
            max_depth: 8,
            max_work: 64 * 1024 * 1024,
            max_allocation_bytes: 8 * 1024 * 1024,
        }
    }
}
/// Ceilings [`Limits::validate`] enforces.
const HARD_INPUT_BYTES: usize = 128 * 1024 * 1024;
const HARD_METADATA_BYTES: usize = 4 * 1024 * 1024;
const HARD_TOTAL_METADATA_BYTES: usize = 16 * 1024 * 1024;
const HARD_FIELDS: usize = 1024;
const HARD_BATCHES: usize = 4096;
const HARD_ROWS_PER_BATCH: usize = 8_388_608;
const HARD_TOTAL_ROWS: usize = 16_777_216;
const HARD_NAME_BYTES: usize = 4096;
const HARD_METADATA_OBJECTS: usize = 8192;
const HARD_WORK: usize = 512 * 1024 * 1024;
const HARD_ALLOCATION_BYTES: usize = 64 * 1024 * 1024;
const HARD_DEPTH: usize = 32;
impl Limits {
    pub fn validate(self) -> Result<()> {
        for (value, hard) in [
            (self.max_input_bytes, HARD_INPUT_BYTES),
            (self.max_metadata_bytes, HARD_METADATA_BYTES),
            (self.max_total_metadata_bytes, HARD_TOTAL_METADATA_BYTES),
            (self.max_fields, HARD_FIELDS),
            (self.max_batches, HARD_BATCHES),
            (self.max_rows_per_batch, HARD_ROWS_PER_BATCH),
            (self.max_total_rows, HARD_TOTAL_ROWS),
            (self.max_name_bytes, HARD_NAME_BYTES),
            (self.max_metadata_objects, HARD_METADATA_OBJECTS),
            (self.max_work, HARD_WORK),
            (self.max_allocation_bytes, HARD_ALLOCATION_BYTES),
        ] {
            if value > hard {
                return Err(err(ErrorKind::Configuration, 0));
            }
        }
        if self.max_depth == 0 || self.max_depth > HARD_DEPTH {
            return Err(err(ErrorKind::Configuration, 0));
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Field<'a> {
    name: &'a str,
    nullable: bool,
}
impl<'a> Field<'a> {
    pub fn name(self) -> &'a str {
        self.name
    }
    pub fn nullable(self) -> bool {
        self.nullable
    }
}
#[derive(Debug)]
pub struct Schema<'a> {
    fields: Vec<Field<'a>>,
    version: u16,
}
impl<'a> Schema<'a> {
    pub fn fields(&self) -> &[Field<'a>] {
        &self.fields
    }
    pub fn metadata_version(&self) -> u16 {
        self.version
    }
}
#[derive(Debug)]
pub struct Batch<'a> {
    rows: usize,
    columns: Vec<I64Column<'a>>,
    body: &'a [u8],
    version: u16,
}
impl<'a> Batch<'a> {
    pub fn rows(&self) -> usize {
        self.rows
    }
    pub fn columns(&self) -> &[I64Column<'a>] {
        &self.columns
    }
    pub fn body_bytes(&self) -> &'a [u8] {
        self.body
    }
    pub fn metadata_version(&self) -> u16 {
        self.version
    }
}
#[derive(Debug)]
pub struct Stream<'a> {
    schema: Schema<'a>,
    batches: Vec<Batch<'a>>,
    work_used: usize,
    metadata_allocation_bytes: usize,
}
impl<'a> Stream<'a> {
    pub fn schema(&self) -> &Schema<'a> {
        &self.schema
    }
    pub fn batches(&self) -> &[Batch<'a>] {
        &self.batches
    }
    pub fn work_used(&self) -> usize {
        self.work_used
    }
    pub fn metadata_allocation_bytes(&self) -> usize {
        self.metadata_allocation_bytes
    }
}
#[derive(Debug)]
pub struct Parsed<'a> {
    stream: Stream<'a>,
    consumed: usize,
    tail: &'a [u8],
}
impl<'a> Parsed<'a> {
    pub fn stream(&self) -> &Stream<'a> {
        &self.stream
    }
    pub fn into_stream(self) -> Stream<'a> {
        self.stream
    }
    pub fn consumed(&self) -> usize {
        self.consumed
    }
    pub fn tail(&self) -> &'a [u8] {
        self.tail
    }
}

pub fn parse_exact(input: &[u8], limits: Limits) -> Result<Stream<'_>> {
    parse_exact_with_alignment(input, limits, AlignmentProfile::Relative8)
}
pub fn parse_prefix(input: &[u8], limits: Limits) -> Result<Parsed<'_>> {
    parse_prefix_with_alignment(input, limits, AlignmentProfile::Relative8)
}
pub fn parse_exact_with_alignment(
    input: &[u8],
    limits: Limits,
    profile: AlignmentProfile,
) -> Result<Stream<'_>> {
    let parsed = parse_prefix_with_alignment(input, limits, profile)?;
    if !parsed.tail.is_empty() {
        return Err(err(ErrorKind::TrailingBytes, parsed.consumed));
    }
    Ok(parsed.stream)
}
pub fn parse_prefix_with_alignment(
    input: &[u8],
    limits: Limits,
    profile: AlignmentProfile,
) -> Result<Parsed<'_>> {
    let words = crate::port::vesper::ipc_parse_prefix(input, &port::limits(limits, input, profile))
        .map_err(port::error)?;
    Ok(port::parsed(&words, input))
}

/// The port-backed build's IPC glue: limits, failures and the result
/// stream of `vesper/src/ipc.ves`.
mod port {
    use super::{
        AlignmentProfile, Batch, Error, ErrorKind, Field, I64Column, Limits, Parsed, Schema, Stream,
    };
    use crate::port_binding::{ArCol, GErr};
    use core::mem::size_of;

    const KINDS: [ErrorKind; 31] = [
        ErrorKind::Configuration,
        ErrorKind::InputLimit,
        ErrorKind::MetadataLimit,
        ErrorKind::CountLimit,
        ErrorKind::NameLimit,
        ErrorKind::DepthLimit,
        ErrorKind::WorkLimit,
        ErrorKind::AllocationLimit,
        ErrorKind::AllocationFailed,
        ErrorKind::Overflow,
        ErrorKind::UnexpectedEof,
        ErrorKind::Framing,
        ErrorKind::Flatbuffer,
        ErrorKind::Alignment,
        ErrorKind::Aliasing,
        ErrorKind::Utf8,
        ErrorKind::Schema,
        ErrorKind::MissingSchema,
        ErrorKind::UnsupportedVersion,
        ErrorKind::UnsupportedHeader,
        ErrorKind::UnsupportedType,
        ErrorKind::UnsupportedEndian,
        ErrorKind::UnsupportedDictionary,
        ErrorKind::UnsupportedCompression,
        ErrorKind::UnsupportedMetadata,
        ErrorKind::UnsupportedFeature,
        ErrorKind::UnsupportedNested,
        ErrorKind::UnsupportedVariadic,
        ErrorKind::Descriptor,
        ErrorKind::NonNullable,
        ErrorKind::TrailingBytes,
    ];

    pub(super) fn error(e: GErr) -> Error {
        let kind = match KINDS.get(e.kind as usize) {
            Some(kind) => *kind,
            None => ErrorKind::Column(crate::port::kind(e.a)),
        };
        Error {
            kind,
            offset: e.offset as usize,
        }
    }

    /// The vectors the Rust parser reserves: Region (start, end, role).
    #[allow(dead_code)]
    struct Region {
        start: usize,
        end: usize,
        role: (u8, usize),
    }

    pub(super) fn limits(l: Limits, input: &[u8], profile: AlignmentProfile) -> [u64; 19] {
        [
            l.max_input_bytes as u64,
            l.max_metadata_bytes as u64,
            l.max_total_metadata_bytes as u64,
            l.max_fields as u64,
            l.max_batches as u64,
            l.max_rows_per_batch as u64,
            l.max_total_rows as u64,
            l.max_name_bytes as u64,
            l.max_metadata_objects as u64,
            l.max_depth as u64,
            l.max_work as u64,
            l.max_allocation_bytes as u64,
            size_of::<Region>() as u64,
            size_of::<Field<'_>>() as u64,
            size_of::<I64Column<'_>>() as u64,
            size_of::<core::ops::Range<usize>>() as u64,
            size_of::<Batch<'_>>() as u64,
            input.as_ptr() as usize as u64,
            profile as u64,
        ]
    }

    pub(super) fn parsed<'a>(w: &[u64], input: &'a [u8]) -> Parsed<'a> {
        let version = w[0] as u16;
        let nf = w[1] as usize;
        let mut at = 2;
        let mut fields = Vec::with_capacity(nf);
        for _ in 0..nf {
            let (start, len) = (w[at] as usize, w[at + 1] as usize);
            fields.push(Field {
                name: core::str::from_utf8(&input[start..start + len]).expect("validated name"),
                nullable: w[at + 2] != 0,
            });
            at += 3;
        }
        let count = w[at] as usize;
        at += 1;
        let mut batches = Vec::with_capacity(count);
        for _ in 0..count {
            let rows = w[at] as usize;
            let (start, len) = (w[at + 1] as usize, w[at + 2] as usize);
            let body = &input[start..start + len];
            let batch_version = w[at + 3] as u16;
            at += 4;
            let mut columns = Vec::with_capacity(nf);
            for _ in 0..nf {
                let c = ArCol {
                    values_start: w[at],
                    values_end: w[at + 1],
                    has_validity: w[at + 2] != 0,
                    validity_start: w[at + 3],
                    validity_end: w[at + 4],
                    rows: w[at + 5],
                    nulls: w[at + 6],
                };
                columns.push(I64Column::from_parts(body, c));
                at += 7;
            }
            batches.push(Batch {
                rows,
                columns,
                body,
                version: batch_version,
            });
        }
        let consumed = w[at + 2] as usize;
        Parsed {
            stream: Stream {
                schema: Schema { fields, version },
                batches,
                work_used: w[at] as usize,
                metadata_allocation_bytes: w[at + 1] as usize,
            },
            consumed,
            tail: &input[consumed..],
        }
    }
}
