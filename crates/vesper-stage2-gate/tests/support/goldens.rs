//! Checked-in answers ("answers v1"): what a command printed, recorded once
//! from the Rust compiler and compared with the Stage 2 `vesper` afterwards,
//! so a gate no longer builds or runs Rust (#6801).
//!
//! One file per command family, `crates/vesper-stage2-gate/goldens/<suite>/
//! <family>.answers`, one tab-separated row per case, sorted by case:
//!
//! ```text
//! #vesper-answers v1
//! #recorded-by rust 478e7bb 2026-12-09
//! <case>\t<exit>\t<stdout>\t<stderr>
//! ```
//!
//! A stream is `=<escaped text>` when it is valid UTF-8 of at most
//! [`INLINE_MAX`] bytes (diagnostics and usage text read in review), else
//! `blake3:<hex>:<length>`. The escapes are `\\`, `\t`, `\n`, `\r` and
//! `\xNN` for other control characters. Lines that start with `#` are
//! provenance: they are kept as read.
//!
//! Three modes, chosen by the environment ([`Mode::from_env`]):
//!
//! - **check** (default): [`Goldens::expect`] compares an answer with its row.
//!   A case with no row fails, so a new fixture is a deliberate, reviewed row.
//! - **bless** (`VESPER_GOLDEN_BLESS=1`): `expect` rewrites a differing or
//!   missing row from the answer under test, and [`Goldens::finish`] saves
//!   the file and prints how many rows changed. The diff of the PR is the
//!   review.
//! - **record** (`VESPER_GOLDEN_RECORD=<reference vesper>`, with
//!   `VESPER_GOLDEN_PROVENANCE`): the suite's record test runs the reference
//!   for every case and calls [`Goldens::record`]; the file is written from
//!   scratch. The reference is the Rust compiler at the tag
//!   `rust-compiler-final`; the path goes away with it.
#![allow(dead_code)]

use crate::support::cli::Answer;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// A stream up to this many bytes (valid UTF-8) is stored as text.
pub const INLINE_MAX: usize = 1024;
/// The first line of every answers file.
const FORMAT_LINE: &str = "#vesper-answers v1";
/// A provenance line, which every recorded file carries.
const RECORDED_BY: &str = "#recorded-by ";
/// Prefix of an inline stream, and of a hashed one.
const INLINE_PREFIX: char = '=';
const DIGEST_PREFIX: &str = "blake3:";
/// Bless mode when this variable is set to anything but `0`.
pub const BLESS_ENV: &str = "VESPER_GOLDEN_BLESS";
/// Record mode: the reference `vesper` to run.
pub const RECORD_ENV: &str = "VESPER_GOLDEN_RECORD";
/// Record mode: the provenance text, for example `rust 478e7bb 2026-12-09`.
pub const PROVENANCE_ENV: &str = "VESPER_GOLDEN_PROVENANCE";
/// The goldens directory, relative to the repository.
const GOLDENS_DIR: &str = "crates/vesper-stage2-gate/goldens";
/// The file extension of a family.
const EXTENSION: &str = "answers";
/// Fields of a row: case, exit status, stdout, stderr.
const FIELDS: usize = 4;
/// How many bytes of a differing stream a mismatch report shows.
const SHOWN_BYTES: usize = 600;
/// The digits of a `\xNN` escape.
const HEX_ESCAPE_DIGITS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Check,
    Bless,
    Record,
}

impl Mode {
    pub fn from_env() -> Mode {
        if std::env::var_os(RECORD_ENV).is_some() {
            Mode::Record
        } else if std::env::var(BLESS_ENV).is_ok_and(|v| v != "0") {
            Mode::Bless
        } else {
            Mode::Check
        }
    }
}

/// What an answer must equal in its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
    /// Exit status, stdout and stderr.
    Whole,
    /// Exit status and stderr only: a case whose stdout the Rust-free
    /// `vesper` may legitimately spell differently (an equal-cost tie of the
    /// AST optimizer).
    StatusAndStderr,
}

/// One stream of a recorded answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stream {
    Inline(Vec<u8>),
    Digest { hash: String, len: usize },
}

impl Stream {
    pub fn of(bytes: &[u8]) -> Stream {
        if bytes.len() <= INLINE_MAX && std::str::from_utf8(bytes).is_ok() {
            Stream::Inline(bytes.to_vec())
        } else {
            Stream::Digest {
                hash: blake3::hash(bytes).to_hex().to_string(),
                len: bytes.len(),
            }
        }
    }

    pub fn encode(&self) -> String {
        match self {
            Stream::Inline(bytes) => {
                let text = std::str::from_utf8(bytes).expect("inline streams are UTF-8");
                format!("{INLINE_PREFIX}{}", escape(text))
            }
            Stream::Digest { hash, len } => format!("{DIGEST_PREFIX}{hash}:{len}"),
        }
    }

    pub fn parse(field: &str) -> Result<Stream, String> {
        if let Some(text) = field.strip_prefix(INLINE_PREFIX) {
            return Ok(Stream::Inline(unescape(text)?.into_bytes()));
        }
        let rest = field
            .strip_prefix(DIGEST_PREFIX)
            .ok_or_else(|| format!("stream `{field}` is neither inline nor a digest"))?;
        let (hash, len) = rest
            .split_once(':')
            .ok_or_else(|| format!("digest `{field}` has no length"))?;
        Ok(Stream::Digest {
            hash: hash.to_string(),
            len: len
                .parse()
                .map_err(|e| format!("digest length `{len}`: {e}"))?,
        })
    }

    /// Whether `bytes` is what this stream recorded.
    pub fn matches(&self, bytes: &[u8]) -> bool {
        match self {
            Stream::Inline(text) => text == bytes,
            Stream::Digest { hash, len } => {
                *len == bytes.len() && *hash == blake3::hash(bytes).to_hex().as_str()
            }
        }
    }

    fn describe(&self) -> String {
        match self {
            Stream::Inline(text) => clip(&String::from_utf8_lossy(text)),
            Stream::Digest { hash, len } => format!("{len} bytes, {DIGEST_PREFIX}{hash}"),
        }
    }
}

fn clip(text: &str) -> String {
    let mut end = text.len().min(SHOWN_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    if end < text.len() {
        format!("{}... ({} bytes)", &text[..end], text.len())
    } else {
        text.to_string()
    }
}

/// What a command answered, as recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub code: u64,
    pub stdout: Stream,
    pub stderr: Stream,
}

impl Row {
    pub fn of(answer: &Answer) -> Row {
        Row {
            code: answer.code,
            stdout: Stream::of(&answer.stdout),
            stderr: Stream::of(&answer.stderr),
        }
    }

    pub fn matches(&self, answer: &Answer) -> bool {
        self.matches_as(answer, Compare::Whole)
    }

    pub fn matches_as(&self, answer: &Answer, compare: Compare) -> bool {
        self.code == answer.code
            && (compare == Compare::StatusAndStderr || self.stdout.matches(&answer.stdout))
            && self.stderr.matches(&answer.stderr)
    }
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn unescape(text: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('x') => {
                let hex: String = chars.by_ref().take(HEX_ESCAPE_DIGITS).collect();
                let value = Some(&hex)
                    .filter(|h| h.len() == HEX_ESCAPE_DIGITS)
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .and_then(char::from_u32)
                    .ok_or_else(|| format!("bad escape `\\x{hex}` in `{text}`"))?;
                out.push(value);
            }
            other => return Err(format!("bad escape `\\{other:?}` in `{text}`")),
        }
    }
    Ok(out)
}

/// The answers of one command family.
pub struct Goldens {
    path: PathBuf,
    mode: Mode,
    header: Vec<String>,
    rows: BTreeMap<String, Row>,
    seen: BTreeSet<String>,
    changed: usize,
    added: usize,
    dirty: bool,
}

impl Goldens {
    /// The family `family` of suite `suite` under the repository's goldens
    /// directory, read in check and bless mode and empty in record mode.
    pub fn open(suite: &str, family: &str) -> Goldens {
        let path = crate::support::repo()
            .join(GOLDENS_DIR)
            .join(suite)
            .join(format!("{family}.{EXTENSION}"));
        Goldens::open_at(path, Mode::from_env(), std::env::var(PROVENANCE_ENV).ok())
    }

    pub fn open_at(path: PathBuf, mode: Mode, provenance: Option<String>) -> Goldens {
        let mut goldens = Goldens {
            path,
            mode,
            header: vec![FORMAT_LINE.to_string()],
            rows: BTreeMap::new(),
            seen: BTreeSet::new(),
            changed: 0,
            added: 0,
            dirty: false,
        };
        if mode == Mode::Record {
            let provenance =
                provenance.unwrap_or_else(|| panic!("record mode needs {PROVENANCE_ENV}"));
            goldens.header.push(format!("{RECORDED_BY}{provenance}"));
            goldens.dirty = true;
        } else if let Ok(text) = std::fs::read_to_string(&goldens.path) {
            let (header, rows) =
                parse(&text).unwrap_or_else(|e| panic!("{}: {e}", goldens.path.display()));
            goldens.header = header;
            goldens.rows = rows;
        }
        goldens
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// The recorded row of `case`.
    pub fn row(&self, case: &str) -> Option<&Row> {
        self.rows.get(case)
    }

    /// Every recorded case, in order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.rows.keys().map(String::as_str)
    }

    /// Compares `ours` with the recorded row of `case`. `Some(report)` is a
    /// mismatch; in bless mode a differing or missing row is rewritten
    /// instead and the answer is `None`.
    pub fn expect(&mut self, case: &str, ours: &Answer) -> Option<String> {
        self.expect_as(case, ours, Compare::Whole)
    }

    /// [`Goldens::expect`] with a weaker comparison. Bless mode keeps a row
    /// that matches under `compare`.
    pub fn expect_as(&mut self, case: &str, ours: &Answer, compare: Compare) -> Option<String> {
        self.seen.insert(case.to_string());
        let fresh = Row::of(ours);
        match self.rows.get(case) {
            Some(row) if row.matches_as(ours, compare) => None,
            known if self.mode == Mode::Bless => {
                if known.is_some() {
                    self.changed += 1;
                } else {
                    self.added += 1;
                }
                self.rows.insert(case.to_string(), fresh);
                self.dirty = true;
                None
            }
            Some(row) => Some(format!(
                "{case}\n  recorded: exit {}, stdout {}, stderr {}\n  answered: exit {}, stdout {}, stderr {}",
                row.code,
                row.stdout.describe(),
                row.stderr.describe(),
                fresh.code,
                fresh.stdout.describe(),
                fresh.stderr.describe(),
            )),
            None => Some(format!(
                "{case}\n  no recorded answer (run with {BLESS_ENV}=1 to record it); answered: exit {}, stdout {}, stderr {}",
                fresh.code,
                fresh.stdout.describe(),
                fresh.stderr.describe(),
            )),
        }
    }

    /// The case ran but the Rust-free `vesper` declined it: its row stays.
    pub fn declined(&mut self, case: &str) {
        self.seen.insert(case.to_string());
    }

    /// Record mode: stores the reference's answer for `case`.
    pub fn record(&mut self, case: &str, reference: &Answer) {
        assert_eq!(self.mode, Mode::Record, "record needs {RECORD_ENV}");
        assert!(
            self.rows
                .insert(case.to_string(), Row::of(reference))
                .is_none(),
            "case `{case}` is recorded twice"
        );
        self.seen.insert(case.to_string());
    }

    /// Rows no case of this run named: a case that was removed. Only
    /// meaningful for a run of every case.
    pub fn unseen(&self) -> Vec<&str> {
        self.rows
            .keys()
            .filter(|k| !self.seen.contains(*k))
            .map(String::as_str)
            .collect()
    }

    /// Ends a run of every case: saves in bless and record mode (dropping
    /// the rows of removed cases), and in check mode fails on a stale row.
    pub fn finish(&mut self) {
        match self.mode {
            Mode::Check => {
                let stale = self.unseen();
                assert!(
                    stale.is_empty(),
                    "{}: rows of cases that no longer exist (run with {BLESS_ENV}=1): {stale:?}",
                    self.path.display()
                );
            }
            Mode::Bless => {
                let stale: Vec<String> = self.unseen().iter().map(|s| s.to_string()).collect();
                for case in &stale {
                    self.rows.remove(case);
                    self.dirty = true;
                }
                eprintln!(
                    "{}: {} changed, {} new, {} removed",
                    self.path.display(),
                    self.changed,
                    self.added,
                    stale.len()
                );
                self.save();
            }
            Mode::Record => self.save(),
        }
    }

    fn save(&mut self) {
        if !self.dirty {
            return;
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).expect("create the goldens directory");
        }
        std::fs::write(&self.path, render(&self.header, &self.rows))
            .unwrap_or_else(|e| panic!("write {}: {e}", self.path.display()));
        self.dirty = false;
    }
}

pub fn render(header: &[String], rows: &BTreeMap<String, Row>) -> String {
    let mut out = String::new();
    for line in header {
        out.push_str(line);
        out.push('\n');
    }
    for (case, row) in rows {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            escape(case),
            row.code,
            row.stdout.encode(),
            row.stderr.encode()
        ));
    }
    out
}

pub fn parse(text: &str) -> Result<(Vec<String>, BTreeMap<String, Row>), String> {
    let mut lines = text.lines().peekable();
    if lines.peek() != Some(&FORMAT_LINE) {
        return Err(format!("the first line must be `{FORMAT_LINE}`"));
    }
    let mut header = Vec::new();
    while let Some(line) = lines.next_if(|l| l.starts_with('#')) {
        header.push(line.to_string());
    }
    let mut rows = BTreeMap::new();
    for (number, line) in lines.enumerate() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != FIELDS {
            return Err(format!(
                "row {}: {} fields, not {FIELDS}",
                number + 1,
                fields.len()
            ));
        }
        let case = unescape(fields[0])?;
        let row = Row {
            code: fields[1]
                .parse()
                .map_err(|e| format!("row {}: exit `{}`: {e}", number + 1, fields[1]))?,
            stdout: Stream::parse(fields[2])?,
            stderr: Stream::parse(fields[3])?,
        };
        if rows.insert(case.clone(), row).is_some() {
            return Err(format!("case `{case}` appears twice"));
        }
    }
    Ok((header, rows))
}
