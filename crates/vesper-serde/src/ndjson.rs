//! Fully validated immutable NDJSON batches with aggregate logical budgets.
//!
//! Each record retains a bounded JSON token tape, built by the scalar parser or
//! from the stage 1 SIMD structural index (see [`Engine`]); both engines build
//! identical tapes and statistics. This is not incremental or zero-heap
//! streaming; every record validates before any view is published.
use crate::simd::{Isa, StructuralIndex};
use crate::{IndexedJson, Limits, Node};
use std::{fmt, mem::size_of, ops::Range};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventField {
    Id,
    Topic,
    RawMeta,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    InvalidLimits,
    InputLimit,
    RecordLimit,
    TokenLimit,
    IndexLimit,
    MetadataLimit,
    WorkLimit,
    BlankLine,
    OutputTooSmall,
    Overflow,
    AllocationFailed,
    End,
    MissingField(EventField),
    Json(crate::ErrorKind),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Error {
    pub kind: ErrorKind,
    pub offset: usize,
    pub record: usize,
    pub line: usize,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} at byte {} (record {}, line {})",
            self.kind, self.offset, self.record, self.line
        )
    }
}
impl std::error::Error for Error {}
fn initial(kind: ErrorKind) -> Error {
    Error {
        kind,
        offset: 0,
        record: 0,
        line: 1,
    }
}

/// How each record is indexed. Tapes, statistics and accept/reject decisions
/// are identical; only error offsets may differ on malformed records.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Engine {
    /// Byte-at-a-time recursive descent.
    Scalar,
    /// Stage 1 SIMD structural index on the given path, then the stage 2
    /// tape builder. The stage 1 buffers are reused across records.
    Simd(Isa),
}
impl Engine {
    /// SIMD on the fastest path this CPU supports.
    pub fn detect() -> Self {
        Engine::Simd(Isa::detect())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BatchLimits {
    pub max_input_bytes: usize,
    pub max_records: usize,
    pub max_tokens: usize,
    pub max_index_bytes: usize,
    pub max_metadata_bytes: usize,
    pub max_work: usize,
    pub record: Limits,
}
impl Default for BatchLimits {
    fn default() -> Self {
        Self {
            max_input_bytes: 1024 * 1024,
            max_records: 1024,
            max_tokens: 65_536,
            max_index_bytes: 4 * 1024 * 1024,
            max_metadata_bytes: 256 * 1024,
            max_work: 32 * 1024 * 1024,
            record: Limits {
                max_input_bytes: 64 * 1024,
                max_depth: 64,
                max_tokens: 65_536,
                max_string_bytes: 64 * 1024,
                max_total_string_bytes: 64 * 1024,
                max_work: 16 * 1024 * 1024,
                max_index_bytes: 4 * 1024 * 1024,
            },
        }
    }
}
impl BatchLimits {
    pub const HARD: Self = Self {
        max_input_bytes: 16 * 1024 * 1024,
        max_records: 16_384,
        max_tokens: 1_048_576,
        max_index_bytes: 64 * 1024 * 1024,
        max_metadata_bytes: 4 * 1024 * 1024,
        max_work: 512 * 1024 * 1024,
        record: Limits {
            max_input_bytes: 1024 * 1024,
            max_depth: 128,
            max_tokens: 1_048_576,
            max_string_bytes: 1024 * 1024,
            max_total_string_bytes: 1024 * 1024,
            max_work: 512 * 1024 * 1024,
            max_index_bytes: 64 * 1024 * 1024,
        },
    };
    pub fn validate(self) -> Result<(), Error> {
        crate::port::batch_validate(&self).map_err(fault)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BatchStats {
    pub records: usize,
    pub tokens: usize,
    pub index_bytes: usize,
    pub metadata_bytes: usize,
    pub work: usize,
}
#[derive(Debug)]
struct Record<'a> {
    json: IndexedJson<'a>,
    payload: Range<usize>,
    line: usize,
}
#[derive(Debug)]
pub struct NdjsonBatch<'a> {
    records: Vec<Record<'a>>,
    input_len: usize,
    eof_line: usize,
    stats: BatchStats,
}

/// A port `Fault` in `ndjson::ErrorKind` terms (vesper/src/records.ves).
fn fault(f: crate::port::Fault) -> Error {
    let kind = match f.code {
        0 => ErrorKind::InvalidLimits,
        1 => ErrorKind::InputLimit,
        2 => ErrorKind::RecordLimit,
        3 => ErrorKind::TokenLimit,
        4 => ErrorKind::IndexLimit,
        5 => ErrorKind::MetadataLimit,
        6 => ErrorKind::WorkLimit,
        7 => ErrorKind::BlankLine,
        _ => ErrorKind::Overflow,
    };
    Error {
        kind,
        offset: f.offset,
        record: f.record,
        line: f.line,
    }
}

fn relocate(error: crate::Error, payload: &Range<usize>, record: usize, line: usize) -> Error {
    let Some(offset) = payload
        .start
        .checked_add(error.offset)
        .filter(|n| *n <= payload.end)
    else {
        return Error {
            kind: ErrorKind::Overflow,
            offset: payload.start,
            record,
            line,
        };
    };
    Error {
        kind: ErrorKind::Json(error.kind),
        offset,
        record,
        line,
    }
}

impl<'a> NdjsonBatch<'a> {
    /// Parse with [`Engine::detect`]: the stage 1 SIMD index when available.
    pub fn parse(input: &'a [u8], limits: BatchLimits) -> Result<Self, Error> {
        Self::parse_with(input, limits, Engine::detect())
    }

    pub fn parse_with(input: &'a [u8], limits: BatchLimits, engine: Engine) -> Result<Self, Error> {
        Self::port_parse_with(input, limits, engine)
    }

    /// The port's admission, framing and accounting around the per-record
    /// parse (itself the port's).
    fn port_parse_with(
        input: &'a [u8],
        limits: BatchLimits,
        engine: Engine,
    ) -> Result<Self, Error> {
        crate::port::batch_validate(&limits).map_err(fault)?;
        if let Engine::Simd(isa) = engine
            && !isa.is_available()
        {
            return Err(initial(ErrorKind::Json(crate::ErrorKind::IsaUnavailable)));
        }
        let mut index = StructuralIndex::new();
        let plan =
            crate::port::batch_admit(input, &limits, size_of::<Record<'a>>()).map_err(fault)?;
        let count = plan.count;
        let mut records = Vec::new();
        records
            .try_reserve_exact(count)
            .map_err(|_| initial(ErrorKind::AllocationFailed))?;
        let mut cursor = crate::port::batch_cursor(plan.work);
        while (cursor.start as usize) < input.len() {
            crate::port::batch_frame(input, &mut cursor, &limits).map_err(fault)?;
            let (ordinal, start) = (cursor.ordinal as usize, cursor.start as usize);
            let line = ordinal + 1;
            let span = start..cursor.payload_end as usize;
            let payload = &input[span.clone()];
            let record_limits = Limits {
                max_input_bytes: cursor.max_input_bytes as usize,
                max_tokens: cursor.max_tokens as usize,
                max_index_bytes: cursor.max_index_bytes as usize,
                max_work: cursor.max_work as usize,
                ..limits.record
            };
            let json = match engine {
                Engine::Scalar => IndexedJson::parse(payload, record_limits),
                Engine::Simd(isa) => {
                    IndexedJson::parse_with_index(payload, record_limits, isa, &mut index)
                }
            }
            .map_err(|error| relocate(error, &span, ordinal, line))?;
            crate::port::batch_account(
                &mut cursor,
                json.token_count(),
                json.index_bytes(),
                json.work_used(),
            )
            .map_err(fault)?;
            if records.len() >= count {
                return Err(Error {
                    kind: ErrorKind::Overflow,
                    offset: start,
                    record: ordinal,
                    line,
                });
            }
            records.push(Record {
                json,
                payload: span,
                line,
            });
        }
        if records.len() != count || cursor.start as usize != input.len() {
            return Err(initial(ErrorKind::Overflow));
        }
        let stats = BatchStats {
            records: records.len(),
            tokens: cursor.tokens as usize,
            index_bytes: cursor.index_bytes as usize,
            metadata_bytes: plan.metadata_bytes,
            work: cursor.work as usize,
        };
        Ok(Self {
            records,
            input_len: input.len(),
            eof_line: plan.eof_line,
            stats,
        })
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
    pub fn get(&self, ordinal: usize) -> Option<RecordRef<'_, 'a>> {
        self.records.get(ordinal).map(|_| RecordRef {
            batch: self,
            ordinal,
        })
    }
    pub fn cursor(&self) -> NdjsonCursor<'_, 'a> {
        NdjsonCursor {
            batch: self,
            next: 0,
        }
    }
    pub fn stats(&self) -> BatchStats {
        self.stats
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RecordRef<'d, 'a> {
    batch: &'d NdjsonBatch<'a>,
    ordinal: usize,
}
impl<'d, 'a> RecordRef<'d, 'a> {
    pub fn root(self) -> Node<'d, 'a> {
        self.batch.records[self.ordinal].json.root()
    }
    pub fn ordinal(self) -> usize {
        self.ordinal
    }
    pub fn line(self) -> usize {
        self.batch.records[self.ordinal].line
    }
    pub fn payload_span(self) -> Range<usize> {
        self.batch.records[self.ordinal].payload.clone()
    }
    /// Relocate diagnostic data only. This cannot construct a validated view.
    pub fn json_error(self, error: crate::Error) -> Error {
        relocate(error, &self.payload_span(), self.ordinal, self.line())
    }
}

#[derive(Debug)]
pub struct NdjsonCursor<'d, 'a> {
    batch: &'d NdjsonBatch<'a>,
    next: usize,
}
impl<'d, 'a> NdjsonCursor<'d, 'a> {
    pub fn position(&self) -> usize {
        self.next
    }
    pub fn remaining(&self) -> usize {
        self.batch()
            .len()
            .checked_sub(self.next)
            .expect("cursor stays in batch bounds")
    }
    pub fn peek(&self) -> Option<RecordRef<'d, 'a>> {
        self.batch().get(self.next)
    }
    pub fn read_raw(&mut self) -> Result<RecordRef<'d, 'a>, Error> {
        let record = self.peek().ok_or_else(|| self.end_error())?;
        let next = self
            .next
            .checked_add(1)
            .ok_or_else(|| self.current_error(ErrorKind::Overflow))?;
        self.commit_to(next);
        Ok(record)
    }
    pub(crate) fn batch(&self) -> &'d NdjsonBatch<'a> {
        self.batch
    }
    pub(crate) fn end_error(&self) -> Error {
        Error {
            kind: ErrorKind::End,
            offset: self.batch().input_len,
            record: self.next,
            line: self.batch().eof_line,
        }
    }
    pub(crate) fn current_error(&self, kind: ErrorKind) -> Error {
        if let Some(record) = self.peek() {
            Error {
                kind,
                offset: record.payload_span().start,
                record: record.ordinal(),
                line: record.line(),
            }
        } else {
            Error {
                kind,
                ..self.end_error()
            }
        }
    }
    pub(crate) fn commit_to(&mut self, end: usize) {
        assert!(
            self.next <= end && end <= self.batch().len(),
            "prevalidated cursor commit stays monotonic and in bounds"
        );
        self.next = end;
    }
}
