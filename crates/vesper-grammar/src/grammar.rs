//! Executable acyclic byte-FIRST grammar subset, not a source or general PEG
//! compiler. FIRST/nullable information is derived from actual rules. Choices
//! require nonnullable, disjoint alternatives; FOLLOW-dependent epsilon choices
//! are explicitly unsupported. All rule references, including unreachable ones,
//! are validated. Shared DAG rules are legal; recursion is not.
pub mod codec;

use crate::Result;
use crate::framing::Remainder;
use crate::port;
use core::ops::Range;

pub const HARD_MAX_REPETITIONS: usize = 4096;
/// FIRST sets are 256-bit byte sets in four `u64` words.
const SET_WORD_BITS: usize = u64::BITS as usize;
/// The port's per-rule metadata (vesper/src/grammar.ves): the four FIRST-set
/// words, then nullable, color and height.
const PORT_META_WORDS: usize = 7;
const PORT_META_NULLABLE: usize = 4;

#[derive(Clone, Debug)]
pub struct Branch {
    pub id: u16,
    pub rule: usize,
}
#[derive(Clone, Debug)]
pub enum Rule {
    Empty,
    Byte(u8),
    Literal(Vec<u8>),
    Uleb128,
    /// Canonical length + opaque payload.
    Blob,
    /// Canonical length + exact child-rule payload, enabling bounded nesting.
    Frame(usize),
    /// Three-byte big-endian length plus an exact child-rule payload.
    U24Frame(usize),
    Sequence(Vec<usize>),
    Choice(Vec<Branch>),
    /// Exactly `count` child parses; no count bytes are present on the wire.
    Repeat {
        rule: usize,
        count: usize,
    },
    /// A canonical unsigned ULEB128 count followed by that many child parses.
    Counted(usize),
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_rules: usize,
    pub max_edges: usize,
    pub max_literal_bytes: usize,
    pub max_total_literal_bytes: usize,
    pub max_depth: usize,
    pub max_input_bytes: usize,
    pub max_frame_bytes: usize,
    pub max_events: usize,
    pub max_metadata_bytes: usize,
    pub max_capture_bytes: usize,
    pub max_work: usize,
    /// Bounds each fixed or wire-supplied repetition count. Zero permits zero
    /// counts only; values above HARD_MAX_REPETITIONS are invalid settings.
    pub max_repetitions: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_rules: 256,
            max_edges: 1024,
            max_literal_bytes: 4096,
            max_total_literal_bytes: 65_536,
            max_depth: 32,
            max_input_bytes: 1024 * 1024,
            max_frame_bytes: 1024 * 1024,
            max_events: 4096,
            max_metadata_bytes: 64 * 1024,
            max_capture_bytes: 256 * 1024,
            max_work: 4 * 1024 * 1024,
            max_repetitions: 1024,
        }
    }
}
// Only its size is used: the Rust build's per-rule metadata, which the budget
// counts and the port charges the same.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default)]
struct Meta {
    first: [u64; 4],
    nullable: bool,
    color: u8,
    height: usize,
}

#[derive(Debug)]
pub struct Grammar<'g> {
    rules: &'g [Rule],
    root: usize,
    /// The port's metadata: seven words per rule (vesper/src/grammar.ves).
    meta: Vec<u64>,
    limits: Limits,
    /// The rules flattened for the port (`port::flatten_rules`).
    flat: Vec<u64>,
    lits: Vec<u8>,
}
impl<'g> Grammar<'g> {
    /// Borrows rule owners, and allocates one bounded metadata vector. Invalid
    /// rules never consume or modify the caller's rule definitions.
    pub fn validate(rules: &'g [Rule], root: usize, limits: Limits) -> Result<Self> {
        let (flat, lits) = port::flatten_rules(rules);
        let lim = port::grammar_limits(limits, size_of::<Meta>());
        let meta =
            port::vesper::gr_validate(&flat, &lits, root as u64, &lim).map_err(port::error)?;
        Ok(Self {
            rules,
            root,
            meta,
            limits,
            flat,
            lits,
        })
    }
    /// The port's view of this grammar: flattened rules, literal bytes,
    /// metadata and the root.
    pub(crate) fn port_parts(&self) -> (&[u64], &[u8], &[u64], u64) {
        (&self.flat, &self.lits, &self.meta, self.root as u64)
    }
    pub(crate) fn port_limits(&self) -> [u64; 14] {
        port::grammar_limits(self.limits, size_of::<Meta>())
    }
    pub fn nullable(&self, rule: usize) -> Option<bool> {
        (rule < self.rules.len())
            .then(|| self.meta[rule * PORT_META_WORDS + PORT_META_NULLABLE] != 0)
    }
    pub fn first_contains(&self, rule: usize, byte: u8) -> Option<bool> {
        (rule < self.rules.len()).then(|| {
            self.meta[rule * PORT_META_WORDS + usize::from(byte) / SET_WORD_BITS]
                & (1 << (byte as usize % SET_WORD_BITS))
                != 0
        })
    }
    pub fn parse_prefix<'a>(&self, input: &'a [u8]) -> Result<Parsed<'a>> {
        let (flat, lits, meta, root) = self.port_parts();
        let words =
            port::vesper::gr_parse_prefix(flat, lits, meta, root, &self.port_limits(), input)
                .map_err(port::error)?;
        let (pos, captures) = words
            .split_last()
            .expect("the port returns the end position");
        Ok(Parsed {
            captures: port::captures(captures),
            tail: Remainder::at(input, *pos as usize),
        })
    }
    pub fn parse_exact(&self, input: &[u8]) -> Result<Vec<Capture>> {
        let parsed = self.parse_prefix(input)?;
        parsed.tail.assert_exact_eof().map_err(|e| e.error)?;
        Ok(parsed.captures)
    }
}

// Decode within the caller's current frame and charge every header byte.

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Capture {
    pub rule: usize,
    pub branch: Option<u16>,
    pub range: Range<usize>,
    pub number: Option<u64>,
    pub payload: Option<Range<usize>>,
}
#[derive(Debug)]
pub struct Parsed<'a> {
    pub captures: Vec<Capture>,
    pub tail: Remainder<'a>,
}
