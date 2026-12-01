//! Canonical bounded VFRQ/schema1 cache records: untrusted claims only.
//! No host token, scope, nonce, resolution or approval is serialized.
use crate::wire::{
    ABSENT, BRACE_TAG, BRACKET_TAG, CLAIM_BYTES, CLOSE_TAG, ERROR_SEVERITY_TAG, IDENT_TAG,
    INT_LITERAL_TAG, KEY_BYTES, MAGIC_BYTES, NO_DELIMITER, NOTE_SEVERITY_TAG, OPEN_TAG, PAREN_TAG,
    PRESENT, PUNCT_TAG, SPAN_BYTES, STRING_LITERAL_TAG, TAG_BYTES, U32_BYTES, U64_BYTES,
    WARNING_SEVERITY_TAG,
};
use vesper_loom_sandbox::{
    quote_transport as q,
    transport::{DefId, Delimiter, Diagnostic, Severity, Span, TokenKind},
};
pub const RECORD_SCHEMA_VERSION: u32 = 1;
const MAGIC: &[u8; MAGIC_BYTES] = b"VFRQ";
/// Header counts: items, diagnostics, stdout, stderr.
const HEADER_COUNTS: usize = 4;
/// Magic, schema, key, fuel, peak memory and the header counts.
const HEADER: usize =
    MAGIC_BYTES + U32_BYTES + KEY_BYTES + U64_BYTES + U64_BYTES + HEADER_COUNTS * U32_BYTES;
/// Presence flag, then the span or claim (zeroed when absent).
const OPTIONAL_SPAN_BYTES: usize = TAG_BYTES + SPAN_BYTES;
const OPTIONAL_CLAIM_BYTES: usize = TAG_BYTES + CLAIM_BYTES;
/// Item tag and slot index.
const INPUT_SLOT_ITEM_BYTES: usize = TAG_BYTES + U32_BYTES;
/// Item tag, kind, delimiter, span, claim and text length; the text follows.
const GENERATED_ITEM_FIXED_BYTES: usize =
    TAG_BYTES + TAG_BYTES + TAG_BYTES + OPTIONAL_SPAN_BYTES + OPTIONAL_CLAIM_BYTES + U32_BYTES;
/// Severity, span and message length; the message follows.
const DIAGNOSTIC_FIXED_BYTES: usize = TAG_BYTES + OPTIONAL_SPAN_BYTES + U32_BYTES;
/// Output item tags.
const GENERATED_ITEM_TAG: u8 = 0;
const INPUT_SLOT_ITEM_TAG: u8 = 1;
/// Work charged before decoding, per record byte and per item or diagnostic.
const WORK_PER_RECORD_BYTE: usize = 4;
const WORK_PER_NODE: usize = 2;
/// A stored record is always a successful outcome.
const STORED_OUTCOME_FAILED: bool = false;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RawRecord {
    pub key: [u8; KEY_BYTES],
    pub fuel_consumed: u64,
    pub peak_memory_bytes: u64,
    pub outcome: q::Outcome,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Transport(q::Error),
    Truncated,
    Magic,
    Version,
    Tag,
    NonCanonical,
    Length,
    ErrorDiagnostic,
    Allocation,
}
impl From<q::Error> for Error {
    fn from(e: q::Error) -> Self {
        Self::Transport(e)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "structured raw record {self:?}")
    }
}
impl std::error::Error for Error {}
fn add(a: usize, b: usize) -> Result<usize, Error> {
    a.checked_add(b).ok_or(Error::Length)
}
fn bound(n: usize, cap: usize, r: q::Resource) -> Result<(), Error> {
    if n > cap {
        Err(q::Error::Budget(r).into())
    } else {
        Ok(())
    }
}
fn preflight_work(bytes: usize, nodes: usize, limits: q::Limits) -> Result<(), Error> {
    let n = bytes
        .checked_mul(WORK_PER_RECORD_BYTE)
        .and_then(|n| {
            nodes
                .checked_mul(WORK_PER_NODE)
                .and_then(|v| n.checked_add(v))
        })
        .ok_or(Error::Length)?;
    bound(n, limits.max_work, q::Resource::Work)
}
fn copy(s: &str) -> Result<String, Error> {
    let mut out = String::new();
    out.try_reserve_exact(s.len())
        .map_err(|_| Error::Allocation)?;
    out.push_str(s);
    Ok(out)
}
impl RawRecord {
    pub fn encode(
        &self,
        limits: q::Limits,
        slots: usize,
        max_stdio: usize,
    ) -> Result<Vec<u8>, Error> {
        limits.check_outcome(&self.outcome, slots, STORED_OUTCOME_FAILED)?;
        if self
            .outcome
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            return Err(Error::ErrorDiagnostic);
        }
        bound(self.stdout.len(), max_stdio, q::Resource::Record)?;
        bound(self.stderr.len(), max_stdio, q::Resource::Record)?;
        let mut n = add(HEADER, add(self.stdout.len(), self.stderr.len())?)?;
        for item in &self.outcome.items {
            n = add(
                n,
                match item {
                    q::Item::InputSlot(_) => INPUT_SLOT_ITEM_BYTES,
                    q::Item::Generated(t) => add(GENERATED_ITEM_FIXED_BYTES, t.text.len())?,
                },
            )?;
        }
        for d in &self.outcome.diagnostics {
            n = add(n, add(DIAGNOSTIC_FIXED_BYTES, d.message.len())?)?;
        }
        bound(n, limits.max_record_bytes, q::Resource::Record)?;
        preflight_work(
            n,
            self.outcome.items.len() + self.outcome.diagnostics.len(),
            limits,
        )?;
        let mut w = Writer::new(n)?;
        w.bytes(MAGIC);
        w.u32(RECORD_SCHEMA_VERSION);
        w.bytes(&self.key);
        w.u64(self.fuel_consumed);
        w.u64(self.peak_memory_bytes);
        w.count(self.outcome.items.len())?;
        w.count(self.outcome.diagnostics.len())?;
        w.count(self.stdout.len())?;
        w.count(self.stderr.len())?;
        for item in &self.outcome.items {
            match item {
                q::Item::InputSlot(n) => {
                    w.u8(INPUT_SLOT_ITEM_TAG);
                    w.u32(*n);
                }
                q::Item::Generated(t) => {
                    w.u8(GENERATED_ITEM_TAG);
                    let (k, d) = kind(t.kind);
                    w.u8(k);
                    w.u8(d);
                    w.span(t.reported_span);
                    w.claim(t.claimed_def);
                    w.string(&t.text)?;
                }
            }
        }
        for d in &self.outcome.diagnostics {
            w.u8(match d.severity {
                Severity::Error => ERROR_SEVERITY_TAG,
                Severity::Warning => WARNING_SEVERITY_TAG,
                Severity::Note => NOTE_SEVERITY_TAG,
            });
            w.span(d.span);
            w.string(&d.message)?;
        }
        w.bytes(&self.stdout);
        w.bytes(&self.stderr);
        debug_assert_eq!(w.0.len(), n);
        Ok(w.0)
    }
    pub fn decode(
        bytes: &[u8],
        limits: q::Limits,
        slots: usize,
        max_stdio: usize,
    ) -> Result<Self, Error> {
        limits.validate()?;
        bound(slots, limits.max_slots, q::Resource::Slots)?;
        bound(bytes.len(), limits.max_record_bytes, q::Resource::Record)?;
        let mut r = Reader::new(bytes);
        if r.take(MAGIC_BYTES)? != MAGIC {
            return Err(Error::Magic);
        }
        if r.u32()? != RECORD_SCHEMA_VERSION {
            return Err(Error::Version);
        }
        let key = r
            .take(KEY_BYTES)?
            .try_into()
            .map_err(|_| Error::Truncated)?;
        let fuel_consumed = r.u64()?;
        let peak_memory_bytes = r.u64()?;
        let items = r.count()?;
        let diagnostics = r.count()?;
        let stdout = r.count()?;
        let stderr = r.count()?;
        bound(items, limits.max_output_items, q::Resource::Items)?;
        bound(
            diagnostics,
            limits.max_diagnostics,
            q::Resource::Diagnostics,
        )?;
        bound(stdout, max_stdio, q::Resource::Record)?;
        bound(stderr, max_stdio, q::Resource::Record)?;
        // An input slot is the smallest item.
        let minimum = items
            .checked_mul(INPUT_SLOT_ITEM_BYTES)
            .and_then(|n| {
                diagnostics
                    .checked_mul(DIAGNOSTIC_FIXED_BYTES)
                    .and_then(|d| n.checked_add(d))
            })
            .and_then(|n| n.checked_add(stdout))
            .and_then(|n| n.checked_add(stderr))
            .ok_or(Error::Length)?;
        if minimum > r.remaining() {
            return Err(Error::Truncated);
        }
        preflight_work(bytes.len(), items + diagnostics, limits)?;
        let body = r.at;
        let (mut text, mut refs, mut diagtext) = (0usize, 0usize, 0usize);
        for _ in 0..items {
            match read_item(&mut r)? {
                BorrowedItem::Slot(n) => {
                    if n as usize >= slots {
                        return Err(q::Error::Slot.into());
                    }
                    refs = add(refs, 1)?;
                    bound(refs, limits.max_slot_occurrences, q::Resource::References)?;
                }
                BorrowedItem::Generated { kind, text: s, .. } => {
                    text = add(text, s.len())?;
                    bound(text, limits.max_copied_output_text_bytes, q::Resource::Text)?;
                    if !q::valid_token(kind, s) {
                        return Err(q::Error::Token.into());
                    }
                }
            }
        }
        for _ in 0..diagnostics {
            let d = read_diagnostic(&mut r)?;
            if d.0 == Severity::Error {
                return Err(Error::ErrorDiagnostic);
            }
            diagtext = add(diagtext, d.2.len())?;
            bound(
                diagtext,
                limits.max_diagnostic_text_bytes,
                q::Resource::DiagnosticText,
            )?;
        }
        r.take(stdout)?;
        r.take(stderr)?;
        if r.remaining() != 0 {
            return Err(Error::NonCanonical);
        }
        let mut r = Reader { bytes, at: body };
        let mut outcome = q::Outcome::default();
        outcome
            .items
            .try_reserve_exact(items)
            .map_err(|_| Error::Allocation)?;
        outcome
            .diagnostics
            .try_reserve_exact(diagnostics)
            .map_err(|_| Error::Allocation)?;
        for _ in 0..items {
            outcome.items.push(match read_item(&mut r)? {
                BorrowedItem::Slot(n) => q::Item::InputSlot(n),
                BorrowedItem::Generated {
                    kind,
                    text,
                    reported_span,
                    claimed_def,
                } => q::Item::Generated(q::GeneratedToken {
                    kind,
                    text: copy(text)?,
                    reported_span,
                    claimed_def,
                }),
            });
        }
        for _ in 0..diagnostics {
            let (severity, span, message) = read_diagnostic(&mut r)?;
            outcome.diagnostics.push(Diagnostic {
                severity,
                span,
                message: copy(message)?,
            });
        }
        let mut out = Vec::new();
        out.try_reserve_exact(stdout)
            .map_err(|_| Error::Allocation)?;
        out.extend_from_slice(r.take(stdout)?);
        let mut err = Vec::new();
        err.try_reserve_exact(stderr)
            .map_err(|_| Error::Allocation)?;
        err.extend_from_slice(r.take(stderr)?);
        Ok(Self {
            key,
            fuel_consumed,
            peak_memory_bytes,
            outcome,
            stdout: out,
            stderr: err,
        })
    }
}
pub(crate) struct Writer(pub(crate) Vec<u8>);
impl Writer {
    pub(crate) fn new(n: usize) -> Result<Self, Error> {
        let mut v = Vec::new();
        v.try_reserve_exact(n).map_err(|_| Error::Allocation)?;
        Ok(Self(v))
    }
    pub(crate) fn bytes(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b)
    }
    pub(crate) fn u8(&mut self, n: u8) {
        self.0.push(n)
    }
    pub(crate) fn u32(&mut self, n: u32) {
        self.bytes(&n.to_le_bytes())
    }
    pub(crate) fn u64(&mut self, n: u64) {
        self.bytes(&n.to_le_bytes())
    }
    pub(crate) fn count(&mut self, n: usize) -> Result<(), Error> {
        self.u32(n.try_into().map_err(|_| Error::Length)?);
        Ok(())
    }
    pub(crate) fn string(&mut self, s: &str) -> Result<(), Error> {
        self.count(s.len())?;
        self.bytes(s.as_bytes());
        Ok(())
    }
    pub(crate) fn span(&mut self, s: Option<Span>) {
        self.u8(if s.is_some() { PRESENT } else { ABSENT });
        let s = s.unwrap_or(Span {
            file: 0,
            start: 0,
            end: 0,
        });
        self.u32(s.file);
        self.u32(s.start);
        self.u32(s.end);
    }
    pub(crate) fn claim(&mut self, d: Option<DefId>) {
        self.u8(if d.is_some() { PRESENT } else { ABSENT });
        let d = d.unwrap_or(DefId {
            package: 0,
            item: 0,
        });
        self.u32(d.package);
        self.u32(d.item);
    }
}
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }
    fn remaining(&self) -> usize {
        self.bytes.len() - self.at
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.at.checked_add(n).ok_or(Error::Length)?;
        let s = self.bytes.get(self.at..end).ok_or(Error::Truncated)?;
        self.at = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(TAG_BYTES)?[0])
    }
    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(
            self.take(U32_BYTES)?
                .try_into()
                .map_err(|_| Error::Truncated)?,
        ))
    }
    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(
            self.take(U64_BYTES)?
                .try_into()
                .map_err(|_| Error::Truncated)?,
        ))
    }
    fn count(&mut self) -> Result<usize, Error> {
        Ok(self.u32()? as usize)
    }
    fn string(&mut self) -> Result<&'a str, Error> {
        let n = self.count()?;
        std::str::from_utf8(self.take(n)?).map_err(|_| q::Error::Utf8.into())
    }
    fn span(&mut self) -> Result<Option<Span>, Error> {
        let flag = self.u8()?;
        let s = Span {
            file: self.u32()?,
            start: self.u32()?,
            end: self.u32()?,
        };
        match flag {
            PRESENT => Ok(Some(s)),
            ABSENT
                if s == (Span {
                    file: 0,
                    start: 0,
                    end: 0,
                }) =>
            {
                Ok(None)
            }
            ABSENT => Err(Error::NonCanonical),
            _ => Err(Error::Tag),
        }
    }
    fn claim(&mut self) -> Result<Option<DefId>, Error> {
        let flag = self.u8()?;
        let d = DefId {
            package: self.u32()?,
            item: self.u32()?,
        };
        match flag {
            PRESENT => Ok(Some(d)),
            ABSENT
                if d == (DefId {
                    package: 0,
                    item: 0,
                }) =>
            {
                Ok(None)
            }
            ABSENT => Err(Error::NonCanonical),
            _ => Err(Error::Tag),
        }
    }
}
enum BorrowedItem<'a> {
    Slot(u32),
    Generated {
        kind: TokenKind,
        text: &'a str,
        reported_span: Option<Span>,
        claimed_def: Option<DefId>,
    },
}
fn read_item<'a>(r: &mut Reader<'a>) -> Result<BorrowedItem<'a>, Error> {
    match r.u8()? {
        INPUT_SLOT_ITEM_TAG => Ok(BorrowedItem::Slot(r.u32()?)),
        GENERATED_ITEM_TAG => {
            let kind = unkind(r.u8()?, r.u8()?)?;
            let reported_span = r.span()?;
            let claimed_def = r.claim()?;
            let text = r.string()?;
            Ok(BorrowedItem::Generated {
                kind,
                text,
                reported_span,
                claimed_def,
            })
        }
        _ => Err(Error::Tag),
    }
}
fn read_diagnostic<'a>(r: &mut Reader<'a>) -> Result<(Severity, Option<Span>, &'a str), Error> {
    let severity = match r.u8()? {
        ERROR_SEVERITY_TAG => Severity::Error,
        WARNING_SEVERITY_TAG => Severity::Warning,
        NOTE_SEVERITY_TAG => Severity::Note,
        _ => return Err(Error::Tag),
    };
    let span = r.span()?;
    Ok((severity, span, r.string()?))
}
pub(crate) fn kind(k: TokenKind) -> (u8, u8) {
    let delim = |d| match d {
        Delimiter::Paren => PAREN_TAG,
        Delimiter::Bracket => BRACKET_TAG,
        Delimiter::Brace => BRACE_TAG,
    };
    match k {
        TokenKind::Ident => (IDENT_TAG, NO_DELIMITER),
        TokenKind::Punct => (PUNCT_TAG, NO_DELIMITER),
        TokenKind::IntLiteral => (INT_LITERAL_TAG, NO_DELIMITER),
        TokenKind::StringLiteral => (STRING_LITERAL_TAG, NO_DELIMITER),
        TokenKind::Open(d) => (OPEN_TAG, delim(d)),
        TokenKind::Close(d) => (CLOSE_TAG, delim(d)),
    }
}
fn unkind(k: u8, d: u8) -> Result<TokenKind, Error> {
    let delim = match d {
        PAREN_TAG => Delimiter::Paren,
        BRACKET_TAG => Delimiter::Bracket,
        BRACE_TAG => Delimiter::Brace,
        _ => return Err(Error::Tag),
    };
    Ok(match k {
        IDENT_TAG if d == NO_DELIMITER => TokenKind::Ident,
        PUNCT_TAG if d == NO_DELIMITER => TokenKind::Punct,
        INT_LITERAL_TAG if d == NO_DELIMITER => TokenKind::IntLiteral,
        STRING_LITERAL_TAG if d == NO_DELIMITER => TokenKind::StringLiteral,
        OPEN_TAG => TokenKind::Open(delim),
        CLOSE_TAG => TokenKind::Close(delim),
        _ => return Err(Error::Tag),
    })
}
