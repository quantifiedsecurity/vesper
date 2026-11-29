//! #1179 Stage 2 slice 4f, part 1: `@vesper/check-diagnostics` reports
//! `check::check`'s diagnostics from source alone (collect, check-world,
//! core typing), or declines the input with the reason
//! (packages/vesper-check-diagnostics).
//!
//! - `small_sources_match_rust` pins a few errors.
//! - `diagnostics_match_rust` compares every field of every diagnostic
//!   (code, message, span, related labels and help), in order, with Rust's
//!   `check::check(...).diagnostics` over the clean corpus files, the
//!   fixture and example files that fail to check, and each clean corpus
//!   file with one erroneous function appended. It also checks that
//!   `checked_fields` gives the bytes the hybrid's `push_diag_fields`
//!   encoding gives for Rust's diagnostics, and declines what
//!   `checked_diagnostics` declines. It prints how many match, how many
//!   each reason declines, and asserts that none differ.

#[path = "common/check_harness.rs"]
mod check_harness;

use check_harness::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn package() -> &'static Package {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    PACKAGE.get_or_init(|| Package::load("packages/vesper-check-diagnostics"))
}

fn text_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| package().entry("checked_diagnostics", true))
}

fn fields_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| package().entry("checked_fields_packed", true))
}

/// The answer's first line when the chain computed the diagnostics.
const ANSWER_OK: &str = "ok";
/// The prefix of the answer's first line when it declined.
const ANSWER_DECLINED: &str = "declined ";
/// The prefixes of a diagnostic's related-label and help lines.
const LINE_RELATED: &str = "  related ";
const LINE_HELP: &str = "  help ";

/// The first byte of `checked_fields_packed`'s answer.
const FIELDS_TAG: u8 = b'F';
const DECLINED_TAG: u8 = b'X';

/// The fewest inputs whose every diagnostic matches Rust's, over the whole
/// corpus (failing files and mutants).
const MIN_MATCHED: usize = 112;

/// Whether `CHECK_HARNESS_STRIDE` samples the corpus: the coverage floor
/// counts the whole corpus.
fn sampled() -> bool {
    std::env::var("CHECK_HARNESS_STRIDE")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .is_some_and(|n| n > 1)
}

/// Sources past this size are left out, as the harness corpus does.
const MAX_SOURCE_BYTES: usize = 1 << 20;

/// One diagnostic, every field compared.
#[derive(Debug, PartialEq)]
struct Diag {
    code: String,
    message: String,
    start: usize,
    end: usize,
    related: Vec<(usize, usize, String)>,
    help: Option<String>,
}

/// What the Vesper chain answered for a source.
#[derive(Debug, PartialEq)]
enum Answer {
    Rows(Vec<Diag>),
    Declined(String),
}

fn number(s: &str) -> usize {
    s.parse().unwrap_or_else(|_| panic!("not a number: {s:?}"))
}

fn vesper(source: &str) -> Answer {
    let text = text_entry().text(source.as_bytes());
    let mut lines = text.lines();
    let head = lines.next().unwrap_or_default();
    if let Some(reason) = head.strip_prefix(ANSWER_DECLINED) {
        return Answer::Declined(reason.to_string());
    }
    assert_eq!(head, ANSWER_OK, "{text}");
    let mut rows: Vec<Diag> = vec![];
    for line in lines {
        if let Some(rest) = line.strip_prefix(LINE_RELATED) {
            let mut parts = rest.splitn(3, ' ');
            let start = number(parts.next().unwrap_or_default());
            let end = number(parts.next().unwrap_or_default());
            let label = parts.next().unwrap_or_default().to_string();
            rows.last_mut()
                .expect(line)
                .related
                .push((start, end, label));
        } else if let Some(help) = line.strip_prefix(LINE_HELP) {
            rows.last_mut().expect(line).help = Some(help.to_string());
        } else {
            let mut parts = line.splitn(4, ' ');
            let code = parts.next().unwrap_or_default().to_string();
            let start = number(parts.next().unwrap_or_default());
            let end = number(parts.next().unwrap_or_default());
            let message = parts.next().unwrap_or_default().to_string();
            rows.push(Diag {
                code,
                message,
                start,
                end,
                related: vec![],
                help: None,
            });
        }
    }
    Answer::Rows(rows)
}

/// The bytes of `checked_fields`: `Ok(bytes)` for `Fields`, `Err(reason)`
/// for `Declined`.
fn vesper_fields(source: &str) -> Result<Vec<u8>, String> {
    let words = fields_entry().words(source.as_bytes());
    let len = words[0] as usize;
    let mut bytes: Vec<u8> = words[1..].iter().flat_map(|w| w.to_le_bytes()).collect();
    bytes.truncate(len);
    match bytes.split_first() {
        Some((&FIELDS_TAG, rest)) => Ok(rest.to_vec()),
        Some((&DECLINED_TAG, rest)) => Err(String::from_utf8_lossy(rest).into_owned()),
        _ => panic!("no tag: {bytes:?}"),
    }
}

/// `push_diag_fields` of crates/vesper-hybrid/src/driver/front.rs after
/// the count (a u64 LE), as the hybrid writes Rust's diagnostics for
/// `report_of` of @vesper/driver.
fn hybrid_fields(ds: &[vesper::ast::Diagnostic]) -> Vec<u8> {
    let push_u64 = |buf: &mut Vec<u8>, v: u64| buf.extend_from_slice(&v.to_le_bytes());
    let push_str = |buf: &mut Vec<u8>, s: &str| {
        buf.extend_from_slice(&(s.len() as u64).to_le_bytes());
        buf.extend_from_slice(s.as_bytes());
    };
    let mut out = vec![];
    push_u64(&mut out, ds.len() as u64);
    for d in ds {
        push_str(&mut out, &d.code);
        push_str(&mut out, &d.message);
        push_u64(&mut out, d.span.start as u64);
        push_u64(&mut out, d.span.end as u64);
        push_u64(&mut out, d.related.len() as u64);
        for r in &d.related {
            push_u64(&mut out, r.span.start as u64);
            push_u64(&mut out, r.span.end as u64);
            push_str(&mut out, &r.message);
        }
        match &d.help {
            Some(h) => {
                push_u64(&mut out, 1);
                push_str(&mut out, h);
            }
            None => push_u64(&mut out, 0),
        }
    }
    out
}

/// Rust's diagnostics of the parsed `source`, or `None` when it does not
/// parse cleanly.
fn rust(source: &str) -> Option<Vec<vesper::ast::Diagnostic>> {
    let parsed = vesper::parser::parse(source);
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    Some(vesper::check::check(&parsed.module).diagnostics)
}

fn rows_of(ds: &[vesper::ast::Diagnostic]) -> Vec<Diag> {
    ds.iter()
        .map(|d| Diag {
            code: d.code.clone(),
            message: d.message.clone(),
            start: d.span.start,
            end: d.span.end,
            related: d
                .related
                .iter()
                .map(|r| (r.span.start, r.span.end, r.message.clone()))
                .collect(),
            help: d.help.clone(),
        })
        .collect()
}

/// The single-file corpus: every `.ves` file under the harness's corpus
/// roots outside a package, in path order, with its text.
fn single_files() -> Vec<(String, String)> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                if !p.join("Loom.toml").exists() {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|e| e == "ves") {
                out.push(p);
            }
        }
    }
    let mut paths = vec![];
    for d in ["tests/fixtures", "examples"] {
        walk(&repo().join(d), &mut paths);
    }
    let stride = std::env::var("CHECK_HARNESS_STRIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1usize)
        .max(1);
    paths
        .into_iter()
        .step_by(stride)
        .filter_map(|p| {
            let source = std::fs::read_to_string(&p).ok()?;
            let name = p.strip_prefix(repo()).unwrap_or(&p).display().to_string();
            (source.len() <= MAX_SOURCE_BYTES).then_some((name, source))
        })
        .collect()
}

/// Erroneous functions appended to clean corpus files, one per file in
/// turn: each makes `check::check` report at least one error.
const MUTANTS: &[&str] = &[
    "fn mutant_bool() -> u64 { true }",
    "fn mutant_name() -> u64 { mutant_missing }",
    "fn mutant_arity(x: u64) -> u64 { mutant_arity(x, x) }",
    "enum MutantE { A, B } fn mutant_match(e: MutantE) -> u64 { match e { MutantE::A => 1 } }",
    "struct MutantS { a: u64 } fn mutant_field(s: MutantS) -> u64 { s.b }",
    "struct MutantL { a: u64 } fn mutant_move(v: MutantL) -> u64 { let a = v; let b = v; 0 }",
    "fn mutant_dup() -> u64 { 1 } fn mutant_dup() -> u64 { 2 }",
    "fn mutant_widths() -> u64 { 1u32 + 2u64 }",
    "fn mutant_if(c: bool) -> u64 { if c { 1 } else { false } }",
    "fn mutant_call() -> u64 { mutant_absent(1) }",
];

#[derive(Default)]
struct Tally {
    matched: usize,
    rows: usize,
    with_help: usize,
    declined: BTreeMap<String, usize>,
    differ: Vec<String>,
    unparsed: usize,
}

impl Tally {
    fn compare(&mut self, name: &str, source: &str) {
        let r = std::panic::catch_unwind(|| rust(source));
        let Ok(Some(r)) = r else {
            self.unparsed += 1;
            return;
        };
        let v = std::panic::catch_unwind(|| (vesper(source), vesper_fields(source)));
        let rows = rows_of(&r);
        match v {
            Ok((Answer::Declined(reason), Err(fields_reason))) if reason == fields_reason => {
                *self.declined.entry(reason).or_default() += 1
            }
            Ok((Answer::Rows(v), Ok(fields))) if v == rows && fields == hybrid_fields(&r) => {
                self.matched += 1;
                self.rows += v.len();
                self.with_help += v.iter().filter(|d| d.help.is_some()).count();
            }
            Ok((Answer::Rows(v), Ok(_))) if v == rows => self
                .differ
                .push(format!("{name}: the fields differ from push_diag_fields'")),
            Ok((Answer::Rows(v), _)) => self
                .differ
                .push(format!("{name}: rust {rows:?}, vesper {v:?}")),
            Ok((text, fields)) => self.differ.push(format!(
                "{name}: the answers disagree: text {text:?}, fields {fields:?}"
            )),
            Err(_) => self.differ.push(format!("{name}: the Vesper chain failed")),
        }
    }

    fn report(&self, label: &str) {
        let declined: usize = self.declined.values().sum();
        eprintln!(
            "{label}: {} match ({} diagnostics, {} with help), {declined} declined, {} differ, \
             {} left out (no clean parse or Rust panics)",
            self.matched,
            self.rows,
            self.with_help,
            self.differ.len(),
            self.unparsed
        );
        let mut reasons: Vec<_> = self.declined.iter().collect();
        reasons.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (reason, n) in reasons {
            eprintln!("  declined {reason}: {n}");
        }
        for d in self.differ.iter().take(16) {
            eprintln!("  {d}");
        }
    }
}

#[test]
fn small_sources_match_rust() {
    let sources = [
        "fn f() -> u64 { true }",
        "enum E { A, B } fn h(e: E) -> u64 { match e { E::A => 1 } }",
        "fn d() -> u64 { 1 } fn d() -> u64 { 2 }",
        "fn k(c: bool) -> u64 { if c { 1 } else { false } }",
        "fn nb(a: bool) -> bool { a < a }",
        "fn bx(a: u32, b: u64) -> u64 { a & b }",
        "fn invert(x: u64) -> u64 { !x }",
        "fn a(x: u64) -> u64 { a(x, x) }",
        "struct S { a: u64 } fn g(s: S) -> u64 { s.b }",
    ];
    for source in sources {
        let r = rust(source).expect("parses");
        assert!(!r.is_empty(), "{source}");
        assert_eq!(vesper(source), Answer::Rows(rows_of(&r)), "{source}");
        assert_eq!(vesper_fields(source), Ok(hybrid_fields(&r)), "{source}");
    }
    // A clean world needs the checks the chain does not run yet.
    assert_eq!(
        vesper("fn f(x: u64) -> u64 { x + 1 }"),
        Answer::Declined("post-checks".into())
    );
    assert_eq!(
        vesper_fields("fn f(x: u64) -> u64 { x + 1 }"),
        Err("post-checks".into())
    );
}

#[test]
fn diagnostics_match_rust() {
    let _quiet = quiet_panics();
    let files = single_files();
    let mut fixtures = Tally::default();
    let mut clean = vec![];
    for (name, source) in &files {
        let failing = std::panic::catch_unwind(|| rust(source))
            .ok()
            .flatten()
            .is_some_and(|r| !r.is_empty());
        if failing {
            fixtures.compare(name, source);
        } else {
            clean.push((name, source));
        }
    }
    fixtures.report("failing files");
    let mut corpus = Tally::default();
    for (name, source) in &clean {
        corpus.compare(name, source);
    }
    corpus.report("clean files");
    let mut mutants = Tally::default();
    for (i, (name, source)) in clean.iter().enumerate() {
        let mutant = MUTANTS[i % MUTANTS.len()];
        let source = format!("{source}\n{mutant}\n");
        mutants.compare(&format!("{name} + {mutant}"), &source);
    }
    mutants.report("clean files with an erroneous function");
    let differ = fixtures.differ.len() + corpus.differ.len() + mutants.differ.len();
    assert_eq!(differ, 0);
    let matched = fixtures.matched + mutants.matched;
    assert!(matched > 0);
    if !sampled() {
        assert!(
            matched >= MIN_MATCHED,
            "{matched} match, fewer than {MIN_MATCHED}"
        );
    }
}
