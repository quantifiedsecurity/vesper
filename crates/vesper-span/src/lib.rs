//! Safe bounded source coordinates. Labels are supplied data, not proof of causality.
//! No I/O, compiler execution, or clamping is performed.
// The seed build (the compiler's copy) stays safe. The port-backed build
// links the Vesper port through the generated binding, which calls the C ABI.
#![cfg_attr(vesper_port, deny(unsafe_code))]

use std::{fmt, mem::size_of, sync::Arc};

// Generated and committed, but kept outside src/ so formatters, which check
// every file under src/, never reflow it (see the porting recipe).
#[cfg(vesper_port)]
#[allow(unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod port_binding;
#[cfg(vesper_port)]
mod port;

/// Which build this is: `"vesper"` for the port-backed package
/// `vesper-span`, `"rust"` for the seed copy `vesper-span-seed` that the
/// compiler links.
pub const IMPLEMENTATION: &str = if cfg!(vesper_port) { "vesper" } else { "rust" };

/// Live allocations of the port's runtime, for leak tests.
#[cfg(vesper_port)]
#[doc(hidden)]
pub fn port_live_allocations() -> i64 {
    port::live_allocations()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ByteSpan {
    pub start: usize,
    pub end: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resource {
    Source,
    Lines,
    Metadata,
    Work,
    Edits,
    Output,
    Diagnostics,
    Labels,
    Fixes,
    Text,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidLimits,
    Budget(Resource),
    LineOutOfBounds,
    CharacterOutOfBounds,
    ByteOutOfBounds,
    Utf8Boundary,
    SurrogateInterior,
    LineEndingInterior,
    ReversedRange,
    OverlappingEdits,
    SourceMismatch,
    InvalidDiagnostic,
    Allocation,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

/// Logical budgets, not allocator/RSS or elapsed-time guarantees. Configurations
/// exceeding these same fields in `Limits::HARD` fail before traversal/allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_source_bytes: usize,
    pub max_lines: usize,
    pub max_metadata_bytes: usize,
    pub max_work: usize,
    pub max_edits: usize,
    pub max_output_bytes: usize,
    pub max_diagnostics: usize,
    pub max_labels: usize,
    pub max_fixes: usize,
    pub max_text_bytes: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_source_bytes: 128 * 1024,
            max_lines: 32769,
            max_metadata_bytes: 1024 * 1024,
            max_work: 2 * 1024 * 1024,
            max_edits: 256,
            max_output_bytes: 256 * 1024,
            max_diagnostics: 256,
            max_labels: 1024,
            max_fixes: 256,
            max_text_bytes: 128 * 1024,
        }
    }
}
impl Limits {
    pub const HARD: Self = Self {
        max_source_bytes: 1024 * 1024,
        max_lines: 262145,
        max_metadata_bytes: 16 * 1024 * 1024,
        max_work: 64 * 1024 * 1024,
        max_edits: 4096,
        max_output_bytes: 2 * 1024 * 1024,
        max_diagnostics: 4096,
        max_labels: 16384,
        max_fixes: 4096,
        max_text_bytes: 2 * 1024 * 1024,
    };
    pub fn validate(self) -> Result<(), Error> {
        let a = [
            self.max_source_bytes,
            self.max_lines,
            self.max_metadata_bytes,
            self.max_work,
            self.max_edits,
            self.max_output_bytes,
            self.max_diagnostics,
            self.max_labels,
            self.max_fixes,
            self.max_text_bytes,
        ];
        let b = [
            Self::HARD.max_source_bytes,
            Self::HARD.max_lines,
            Self::HARD.max_metadata_bytes,
            Self::HARD.max_work,
            Self::HARD.max_edits,
            Self::HARD.max_output_bytes,
            Self::HARD.max_diagnostics,
            Self::HARD.max_labels,
            Self::HARD.max_fixes,
            Self::HARD.max_text_bytes,
        ];
        if a.iter().zip(b).any(|(a, b)| *a > b) {
            return Err(Error::InvalidLimits);
        }
        Ok(())
    }
}
#[cfg_attr(vesper_port, allow(dead_code))]
fn bound(n: usize, cap: usize, resource: Resource) -> Result<(), Error> {
    if n > cap {
        Err(Error::Budget(resource))
    } else {
        Ok(())
    }
}
#[cfg_attr(vesper_port, allow(dead_code))]
fn add(a: usize, b: usize, r: Resource) -> Result<usize, Error> {
    a.checked_add(b).ok_or(Error::Budget(r))
}
#[cfg_attr(vesper_port, allow(dead_code))]
fn mul(a: usize, b: usize, r: Resource) -> Result<usize, Error> {
    a.checked_mul(b).ok_or(Error::Budget(r))
}
#[cfg_attr(vesper_port, allow(dead_code))]
struct Work {
    used: usize,
    cap: usize,
}
#[cfg_attr(vesper_port, allow(dead_code))]
impl Work {
    fn charge(&mut self, n: usize) -> Result<(), Error> {
        self.used = add(self.used, n, Resource::Work)?;
        bound(self.used, self.cap, Resource::Work)
    }
}
#[derive(Debug)]
#[cfg_attr(vesper_port, allow(dead_code))]
struct Line {
    start: usize,
    end: usize,
}

/// CRLF is one terminator. Its CR offset is the preceding content end; the
/// interior LF offset is unrepresentable. Lone CR/LF also terminate a line.
/// A trailing terminator creates an empty final line; EOF is always addressable.
#[derive(Debug)]
pub struct LineIndex {
    text: Arc<str>,
    #[cfg(not(vesper_port))]
    lines: Vec<Line>,
    /// The port's line table: start and content end of each line.
    #[cfg(vesper_port)]
    lines: Vec<u64>,
    limits: Limits,
}
#[cfg(vesper_port)]
impl LineIndex {
    pub fn new(text: Arc<str>, limits: Limits) -> Result<Self, Error> {
        let lines = port::line_table(&text, limits, size_of::<Line>())?;
        Ok(Self {
            text,
            lines,
            limits,
        })
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn offset(&self, p: Position) -> Result<usize, Error> {
        port::offset(&self.text, &self.lines, self.limits.max_work, p)
    }
    pub fn position(&self, offset: usize) -> Result<Position, Error> {
        port::position(&self.text, &self.lines, self.limits.max_work, offset)
    }
    pub fn range(&self, span: ByteSpan) -> Result<Range, Error> {
        port::range(&self.text, &self.lines, self.limits.max_work, span)
    }
    pub fn span(&self, range: Range) -> Result<ByteSpan, Error> {
        port::span(&self.text, &self.lines, self.limits.max_work, range)
    }
}

/// Expected bytes must match the replaced span. An empty insertion has no old
/// bytes to compare; the validated batch always retains its constructor snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceEdit {
    pub span: ByteSpan,
    pub expected: String,
    pub replacement: String,
}
/// Validated immutable edits tied to an exact immutable source snapshot.
#[derive(Debug)]
pub struct SourceEdits {
    source: Arc<str>,
    edits: Vec<SourceEdit>,
    output_bytes: usize,
    /// The port's replacement list (span start, end, replacement length per
    /// edit, in span order) and the replacements in that order.
    #[cfg(vesper_port)]
    replace: (Vec<u64>, String),
}
impl SourceEdits {
    #[cfg(vesper_port)]
    pub fn new(index: &LineIndex, edits: &[SourceEdit], limits: Limits) -> Result<Self, Error> {
        // The checks that come before any edit is read, so that a rejected
        // batch is not encoded first.
        limits.validate()?;
        bound(index.text.len(), limits.max_source_bytes, Resource::Source)?;
        bound(edits.len(), limits.max_edits, Resource::Edits)?;
        let (words, pool) = port::encode_edits(index.text.len(), edits, limits);
        let output_bytes = port::edits_check(
            &index.text,
            &index.lines,
            &words,
            pool.as_bytes(),
            limits,
            size_of::<SourceEdit>(),
        )?;
        let owned = copy_edits(edits)?;
        let replace = port::encode_replacements(&owned);
        Ok(Self {
            source: Arc::clone(&index.text),
            edits: owned,
            output_bytes,
            replace,
        })
    }
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn edits(&self) -> &[SourceEdit] {
        &self.edits
    }
    #[cfg(vesper_port)]
    pub fn apply(&self) -> Result<String, Error> {
        // Whole edits of valid UTF-8 at char boundaries: the port builds a
        // `String`, which the binding does not validate again (#1502).
        Ok(port::edits_apply(
            &self.source,
            &self.replace.0,
            &self.replace.1,
            self.output_bytes,
        ))
    }
}
fn copy_string(s: &str) -> Result<String, Error> {
    let mut out = String::new();
    out.try_reserve_exact(s.len())
        .map_err(|_| Error::Allocation)?;
    out.push_str(s);
    Ok(out)
}
fn copy_edits(edits: &[SourceEdit]) -> Result<Vec<SourceEdit>, Error> {
    let mut owned = Vec::new();
    owned
        .try_reserve_exact(edits.len())
        .map_err(|_| Error::Allocation)?;
    for e in edits {
        owned.push(SourceEdit {
            span: e.span,
            expected: copy_string(&e.expected)?,
            replacement: copy_string(&e.replacement)?,
        });
    }
    owned.sort_unstable_by_key(|e| (e.span.start, e.span.end));
    Ok(owned)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Information,
    Hint,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub span: ByteSpan,
    pub message: String,
    pub primary: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub id: String,
    pub title: String,
    pub edits: Vec<SourceEdit>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticData {
    pub code: String,
    pub message: String,
    pub severity: Severity,
    pub labels: Vec<Label>,
    pub help: Option<String>,
    pub fixes: Vec<Fix>,
}
/// Checked transport data for one exact source snapshot. It does not establish
/// compiler provenance, causality, or the semantic correctness of fixes.
#[derive(Debug)]
pub struct Diagnostics {
    source: Arc<str>,
    data: Vec<DiagnosticData>,
}
impl Diagnostics {
    pub fn new(index: &LineIndex, data: &[DiagnosticData], limits: Limits) -> Result<Self, Error> {
        Self::check(index, data, limits)?;
        // All checks precede clones; fallible bounded copies preserve the input.
        let mut owned = Vec::new();
        owned
            .try_reserve_exact(data.len())
            .map_err(|_| Error::Allocation)?;
        for d in data {
            let mut ls = Vec::new();
            ls.try_reserve_exact(d.labels.len())
                .map_err(|_| Error::Allocation)?;
            for l in &d.labels {
                ls.push(Label {
                    span: l.span,
                    message: copy_string(&l.message)?,
                    primary: l.primary,
                });
            }
            let mut fs = Vec::new();
            fs.try_reserve_exact(d.fixes.len())
                .map_err(|_| Error::Allocation)?;
            for f in &d.fixes {
                let edits = copy_edits(&f.edits)?;
                fs.push(Fix {
                    id: copy_string(&f.id)?,
                    title: copy_string(&f.title)?,
                    edits,
                });
            }
            owned.push(DiagnosticData {
                code: copy_string(&d.code)?,
                message: copy_string(&d.message)?,
                severity: d.severity,
                labels: ls,
                help: d.help.as_deref().map(copy_string).transpose()?,
                fixes: fs,
            });
        }
        Ok(Self {
            source: Arc::clone(&index.text),
            data: owned,
        })
    }
    #[cfg(vesper_port)]
    fn check(index: &LineIndex, data: &[DiagnosticData], limits: Limits) -> Result<(), Error> {
        // The checks that come before any diagnostic is read, so that a
        // rejected set is not encoded first.
        limits.validate()?;
        bound(index.text.len(), limits.max_source_bytes, Resource::Source)?;
        bound(data.len(), limits.max_diagnostics, Resource::Diagnostics)?;
        let (words, pool) = port::encode_diagnostics(index.text.len(), data, limits);
        port::diagnostics_check(
            &index.text,
            &index.lines,
            &words,
            data.len() as u64,
            pool.as_bytes(),
            limits,
            port::Sizes {
                line: size_of::<Line>(),
                edit: size_of::<SourceEdit>(),
                label: size_of::<Label>(),
                fix: size_of::<Fix>(),
                diagnostic: size_of::<DiagnosticData>(),
            },
        )
    }
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn data(&self) -> &[DiagnosticData] {
        &self.data
    }
}
