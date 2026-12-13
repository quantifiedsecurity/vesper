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
/// Set to print each declined source's reason beside Rust's rows.
const HARNESS_VERBOSE: &str = "CHECK_HARNESS_VERBOSE";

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
const MIN_MATCHED: usize = 340;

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

/// A newline inside a message travels as this character, since a row ends at
/// the first newline.
const WIRE_NEWLINE: char = '\u{1}';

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
            let message = parts.next().unwrap_or_default().replace(WIRE_NEWLINE, "\n");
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
    /// Whether a decline that calls the world clean (`CERTIFIED`) while Rust
    /// reports diagnostics counts as a difference.
    clean_means_clean: bool,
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
            if std::env::var(HARNESS_VERBOSE).is_ok() {
                let reason = if r.is_err() {
                    "Rust panic"
                } else {
                    "parse diagnostics"
                };
                eprintln!("{name}: left out ({reason})");
            }
            self.unparsed += 1;
            return;
        };
        let v = std::panic::catch_unwind(|| (vesper(source), vesper_fields(source)));
        let rows = rows_of(&r);
        if self.clean_means_clean
            && !rows.is_empty()
            && matches!(&v, Ok((Answer::Declined(reason), _)) if reason == CERTIFIED)
        {
            self.differ.push(format!(
                "{name}: the chain calls the world clean, rust reports {rows:?}"
            ));
            return;
        }
        match v {
            Ok((Answer::Declined(reason), Err(fields_reason))) if reason == fields_reason => {
                if std::env::var(HARNESS_VERBOSE).is_ok() {
                    eprintln!("{name}: declined {reason}; rust reports {rows:?}");
                }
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
fn missing_traits_on_function_bounds_match_rust() {
    for source in [
        include_str!("fixtures/bounded_generics/reject/unknown_trait.ves"),
        "fn f[T: Missing + Other](x: T) -> u64 { false }",
    ] {
        let ds = rust(source).unwrap();
        assert!(!ds.is_empty() && ds.iter().all(|d| d.code == "E0601"));
        assert_eq!(vesper_fields(source), Ok(hybrid_fields(&ds)));
    }
    let invalid_parameter = "fn f[T](x: T) -> u64 where X: Missing { 0 }";
    let ds = rust(invalid_parameter).unwrap();
    assert_eq!(ds.len(), 1);
    assert_eq!(ds[0].code, "E0607");
    assert_eq!(vesper_fields(invalid_parameter), Ok(hybrid_fields(&ds)));
    let mut injected_traits = vec![
        "Eq".to_owned(),
        "Ord".to_owned(),
        "Hash".to_owned(),
        "IsaProfile".to_owned(),
    ];
    for prelude in [
        include_str!("../packages/vesper-preludes/preludes/streaming.ves"),
        include_str!("../packages/vesper-preludes/preludes/telemetrable.ves"),
    ] {
        let parsed = vesper::parser::parse(prelude);
        assert!(parsed.diagnostics.is_empty());
        injected_traits.extend(
            parsed
                .module
                .items
                .into_iter()
                .filter_map(|item| match item {
                    vesper::ast::Item::Trait(t) => Some(t.name),
                    _ => None,
                }),
        );
    }
    for name in injected_traits {
        let source = format!("fn f[T: {name}](x: T) -> u64 {{ 0 }}");
        // `Telemetrable` is appended to the text like the builtin items, so the
        // bounded module reaches the trace gate, which declines it.
        let expected = match name.as_str() {
            "Telemetrable" => "trace",
            // The builtin traits are certified once pass 2 is clean.
            "Eq" | "Ord" | "Hash" => CERTIFIED,
            _ => "frontend",
        };
        assert_eq!(vesper_fields(&source), Err(expected.to_owned()), "{name}");
    }
    // A clean bounded module certifies once pass 2 (monomorphization, under
    // the plan encoded from core typing) is clean too.
    assert_eq!(
        vesper_fields("trait Present {} fn f[T: Present](x: T) -> u64 { 0 }"),
        Err(CERTIFIED.to_owned())
    );
    // A bound on a name that is no parameter, beside a builtin bound: Pact's
    // own rows, the same as Rust's.
    let unknown_param =
        "fn f[T](x: T) -> u64 where X: Missing { 0 } fn g[T: Eq](x: T) -> u64 { 0 }";
    let reference = rust(unknown_param).unwrap();
    assert!(!reference.is_empty());
    assert_eq!(vesper_fields(unknown_param), Ok(hybrid_fields(&reference)));
    assert_eq!(
        vesper_fields("use model Ghost; fn f[T: Missing](x: T) -> u64 { 0 }"),
        Err("frontend".to_owned())
    );
}

#[test]
fn explicit_local_trait_declarations_match_rust_rejections() {
    let rejected = [
        "trait Show[Format] { fn show(in self) -> i64; }
         fn show_value[T: Show](in x: T) -> i64 { 0 }",
        "trait Show { fn show(in self) -> i64; }
         impl Show for i64 { fn show(in self) -> bool { true } }
         fn show_value[T: Show](in x: T) -> i64 { x.show() }",
        "trait Show { fn show(in self) -> i64; }
         fn show_value[T: Missing](in x: T) -> i64 { 0 }",
    ];
    for source in rejected {
        let reference = rust(source).unwrap();
        assert!(!reference.is_empty(), "{source}");
        assert_eq!(vesper_fields(source), Ok(hybrid_fields(&reference)));
    }
    let valid = "trait Show { fn show(in self) -> i64; }
         impl Show for i64 { fn show(in self) -> i64 { self } }
         fn show_value[T: Show](in x: T) -> i64 { x.show() }";
    assert!(rust(valid).unwrap().is_empty());
    assert_eq!(vesper_fields(valid), Err(CERTIFIED.to_owned()));
    let builtin_bound = "trait Show { fn show(in self) -> i64; } fn f[T: Eq](in x: T) -> i64 { 0 }";
    assert!(rust(builtin_bound).unwrap().is_empty());
    assert_eq!(vesper_fields(builtin_bound), Err(CERTIFIED.to_owned()));
    assert_eq!(
        vesper_fields(
            "trait Show { fn show(in self) -> i64; } type Alias = i64; fn f[T: Show](x: T) -> Alias { 0 }"
        ),
        Err("type-validity".to_owned())
    );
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
        include_str!("../examples/rejected/error_unwind.ves"),
        "linear struct L {} fn step() -> Result[u64, u64] { Err(1) }
         fn f(sink z: L, sink a: L) eff [Fail[u64]] {
             step()?; let L {} = a; step()?; let L {} = z;
         }",
    ];
    for source in sources {
        let r = rust(source).expect("parses");
        assert!(!r.is_empty(), "{source}");
        assert_eq!(vesper(source), Answer::Rows(rows_of(&r)), "{source}");
        assert_eq!(vesper_fields(source), Ok(hybrid_fields(&r)), "{source}");
    }
    // A Result operand can consume the last obligation before it raises.
    let moved = "linear struct L {} fn step(sink x: L) -> Result[u64, u64] {
        let L {} = x; Err(1)
    } fn f(sink x: L) eff [Fail[u64]] { step(sink x)?; }";
    assert!(rust(moved).unwrap().is_empty());
    assert_eq!(vesper_fields(moved), Err("post-checks".into()));
    // A clean world needs the checks the chain does not run yet.
    assert_eq!(
        vesper("fn f(x: u64) -> u64 { x }"),
        Answer::Declined("post-checks".into())
    );
    assert_eq!(
        vesper_fields("fn f(x: u64) -> u64 { x }"),
        Err("post-checks".into())
    );
}

#[test]
fn source_contracts_match_rust() {
    let reason = "post-checks";
    let mut mismatches = vec![];
    for (source, code) in [
        ("fn update(inout value: u64 ~> u8) {}", Some("E1599")),
        ("fn refine(value: { n: u8 | n > 0 }) {}", None),
        ("fn init(out result: u64) {}", Some("E1595")),
        ("fn init(out result: u64) { result = 1; }", None),
        (
            "fn init(out result[1..3]: [u8; 3]) { result[1] = 2; result[2] = 3; }",
            None,
        ),
        (
            "fn init(out x: u64) { x = 4; } fn main() -> u64 { let mut x: u64; init(out x); x }",
            None,
        ),
    ] {
        let diagnostics = rust(source).expect("feature parses");
        assert_eq!(
            diagnostics.first().map(|d| d.code.as_str()),
            code,
            "{source}"
        );
        let expected = if code.is_some() {
            (
                Answer::Rows(rows_of(&diagnostics)),
                Ok(hybrid_fields(&diagnostics)),
            )
        } else {
            (Answer::Declined(reason.into()), Err(reason.into()))
        };
        let actual = (vesper(source), vesper_fields(source));
        if actual != expected {
            mismatches.push(format!("{source}: {actual:?}, expected {expected:?}"));
        }
    }
    let valid = "fn bump(inout x: u8 ~> { n: u8 | n == x +% 1 }) { x = wrapping_add(x, 1); }";
    let answer = vesper_fields(valid);
    if answer != Err(reason.into()) {
        mismatches.push(format!("{valid}: {answer:?}"));
    }
    let invalid = valid.replace("wrapping_add(x, 1)", "0");
    let bad_argument = "fn read(x: { n: u8 | n < 5 }) -> u8 { x }
                        fn main() -> u8 { read(7) }";
    for source in [invalid.as_str(), bad_argument] {
        let err = vesper(source);
        if !matches!(&err, Answer::Rows(rows) if rows.first().is_some_and(|d| d.code == "E1599")) {
            mismatches.push(format!("{source}: {err:?}"));
        }
    }
    // The portable checker must not evaluate a word operation at byte
    // width, or apply a byte result type to an unrelated narrow local.
    let mixed = "fn f() -> { n: u8 | n == 1 } {
        let x: u16 = 65535;
        if wrapping_add(x, 1) == 0 { 0 } else { 1 }
    }";
    if vesper_fields(mixed) != Err("source-contracts".into()) {
        mismatches.push(format!("expected an unsupported width in {mixed}"));
    }
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

#[test]
fn part_one_feature_rejection_matches_rust() {
    for (source, code) in [
        ("fn refine(x: u8) -> u8 ensures x > 0 { x }", "E1599"),
        ("fn refine(x: u8) where x > 0 {}", "E1599"),
        ("fn refine(value: Option[u8] is Some(_)) {}", "E1599"),
        ("fn budget() eff [Stack @ <= base + 8] {}", "E1594"),
        (
            "fn bad(n: u32) eff [Fuel @ <= n] { for i in 0..n { let x = i +% 1 +% 1; } }",
            "E1594",
        ),
        ("fn f() eff [Fuel @ <= 1] { f(); }", "E1594"),
        (
            "fn f() eff [Fuel @ <= 0] { let mut n: u64 = 0; n += 1; }",
            "E1594",
        ),
        (
            "fn id(n: u64) -> u64 { n } fn bad[k: clock](id: copy fn(u64) -> u64) -> u64 { guarded_fix[k](1, 2, |p: Later[k, u64]| id(force_tick[k](p))) } pub fn main() -> u64 { 42 }",
            "E1598",
        ),
        (
            "fn id(n: u64) -> u64 { n } fn bad[k: clock](f: copy fn(u64) -> u64) -> u64 { let id = f; guarded_fix[k](1, 2, |p: Later[k, u64]| id(force_tick[k](p))) } pub fn main() -> u64 { 42 }",
            "E1598",
        ),
        (
            "linear effect Ask { fn ask() -> u64; } fn unused() -> u64 eff [outer: Ask @ <= 1] { outer.ask() +% outer.ask() } pub fn main() -> u64 { 42 }",
            "E1594",
        ),
        (
            "fn f(x: bool) -> u64 eff [ConstTime @ exact] { if x { 1 } else { 1 +% 1 } }",
            "E1594",
        ),
        (
            "fn same(x: u8, y: u8) -> bool { (x & 7) == (y & 7) } copy quotient K = repr u8 modulo same { @respects pub fn leak(in self) -> u8 { self.repr } }",
            "E1598",
        ),
        ("fn delayed(value: Later[k, u64]) {}", "E1598"),
        ("fn delayed[k: clock](value: Later[j, u64]) {}", "E1598"),
        (
            "fn step(n: u64) -> u64 { step(n) } fn bad[k: clock]() -> u64 { guarded_fix[k](1, 2, |p: Later[k, u64]| step(force_tick[k](p))) } pub fn main() -> u64 { 42 }",
            "E1598",
        ),
        (
            "fn bad[k: clock](f: copy fn(u64) -> u64) -> u64 { guarded_fix[k](1, 2, |p: Later[k, u64]| f(force_tick[k](p))) } pub fn main() -> u64 { 42 }",
            "E1598",
        ),
        ("quotient Key = repr u8 modulo same {}", "E1598"),
        ("fn init(out result: u64) {}", "E1595"),
        ("fn init(out result: u64) {result = result;}", "E1595"),
        ("fn init(out result: u64) {result=1; result=2;}", "E1595"),
        (
            "fn init(out x:u64, b:bool) { if b {return;} x=1; }",
            "E1595",
        ),
        ("copy struct T {x:u64} fn init(out r:T) {r.x=r.x;}", "E1595"),
        (
            "copy struct T {x:u64, y:u64} fn init(out r:T) {r.x=1;}",
            "E1595",
        ),
        ("fn init(out result[0..4]: [u8; 4]) {}", "E1595"),
        ("fn proof() { ghost true }", "E1597"),
    ] {
        let diagnostics = rust(source).expect("feature parses");
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(diagnostics[0].code, code, "{source}");
        assert_eq!(
            vesper(source),
            Answer::Rows(rows_of(&diagnostics)),
            "{source}"
        );
        assert_eq!(
            vesper_fields(source),
            Ok(hybrid_fields(&diagnostics)),
            "{source}"
        );
    }
}

const MODAL_ACCEPT: &[&str] = &[
    "ghost linear struct Ticket {} @proof fn release(sink t:Ticket){let Ticket {}=t;} fn f(@0 sink t:Ticket) {ghost {release(sink t);};}",
    "ghost linear struct Ticket {} @proof fn release(sink t:Ticket){let Ticket {}=t;} fn main()->bool {ghost {let t=Ticket {};release(sink t);};true}",
    "@proof fn identity(in proof: bool) -> bool { proof } fn f(){let @0 witness = identity(in true);}",
    "fn proof() -> bool { true } fn main()->bool { proof() }",
    "fn f(in x:u64 @ pinned)->u64 @ pinned { let a = if true { |in y:u64 @ pinned|{y} } else { |in y:u64 @ pinned|{y} }; a(in x)}",
    "fn give()->u64 {1} fn call(sink f:fn()->u64 @ pinned) -> u64 @ pinned {f()} fn main()->u64 @ pinned{call(sink give)}",
    "struct C { items: ChunkSeq[u64] } fn f(inout c: C){c.items.push(1);}",
    "struct Pair[T] { v: T } fn f(in p: Pair[u64 @ pinned]) -> u64 @ pinned { p.v }",
    "fn f(in s:ChunkSeq[u64 @ pinned])->u64 {s.len()}",
    "fn f(@0 sink n: u64 @ linear) { let @0 x = n; }",
    "fn f(@0 sink n: u64 @ linear, b: bool) { if b { let @0 x = n; } else { let @0 y = n; }; }",
    "fn f(@0 sink n: u64 @ affine) {}",
    "struct Pair[T] { v: T @ portable } fn f(in p: Pair[u64]) {}",
    "fn f[@n: u32]() {} fn main(){f[@(2+1)]();}",
    "fn f(in x:u64 @ pinned) {let k = || {x};}",
    "fn id[@n: u32](v: u64) -> u64 {v} fn main() -> u64 {let @0 k: u32 = 2; id[@k](42)}",
    "ghost measure next(in n: u32) -> u32 { wrapping_add(n, 1) }",
    "ghost measure pick(in n: u32) -> u32 { if n == 0 { return 1; }; n }",
    "pinned struct Arena { edges: ChunkSeq[u64] } fn main() -> u64 { let mut items = ChunkSeq::new[u64](); items.push(1); items.push(0); let a = Arena { edges: items }; let cap = Capsule::seal(sink a); let b = Capsule::open(sink cap); b.edges.len() }",
    "fn f(sink s: ChunkSeq[u64]) -> Capsule[ChunkSeq[u64]] { { let alias = s.as_slice(); }; Capsule::seal(sink s) }",
    "fn f(in n: u64) -> u64 { let @0 x = n; let @0 y = x; n }",
    "struct P[@slot: u32] {} fn f[@i: u32](in p: P[@(i+1)]) {}",
    "ghost measure size(in n: u32) -> u32 { n } struct P[@n: u32] {} fn f(in x: u32, in p: P[@(size(in x))]) {}",
    "ghost measure size(in n: u32) -> u32 { n } fn main() -> u64 { let @0 p = size(in 42); 42 }",
    "fn f[@n: u32]() {} fn main() { f[@(1 + 1)](); }",
    "linear + lifo struct G {} fn consume(sink g: G) { let G {} = g; } fn f(sink g: G, b: bool) { if b { consume(sink g); return; }; consume(sink g); }",
    "ghost measure size(in value: u8) -> u64 { 0 }",
    "struct Proof[@slot: u32] {}",
    "ghost measure size(in value: u64) -> u64 { value }
     fn main() -> u64 { let @0 k = size(in 7); 42 }",
    "fn id[@n: u32](x: u64) -> u64 { let @0 witness = n; x }
     fn main() -> u64 { id[@5](42) }",
    "ghost linear struct Perm[@slot: u32] {}
     fn use_perm[@n: u32](@0 sink p: Perm[@n]) { let @0 Perm {} = p; }
     fn main() { let @0 p: Perm[@2] = Perm {}; use_perm[@2](@0 sink p); }",
    "fn observe[@n: usize](in xs: Slice[u8, @n]) { let @0 size = n; }",
    "fn relay[T: portable](in x: T) {} fn f[V: portable](in v: V) { relay(in v); }",
    "fn f(in x: u64 @ pinned) -> u64 @ pinned { x }",
    "lifo struct G {} fn f(sink g: G) { loop { break; }; let G {} = g; }",
    "pinned struct Arena { edges: ChunkSeq[u64] }
     fn pack(sink a: Arena) -> Capsule[Arena] { Capsule::seal(sink a) }",
    "linear + portable struct Handle {}",
    "fn isolate[T: portable](value: T) {}",
    "ghost struct Proof {}",
    "fn proof() { let ghost value = true; }",
    "fn main() -> bool { let @0 witness = true; let ghost b = witness; false }",
    "fn keep(@0 proof: bool, x: bool) -> bool { x } fn main() -> bool { keep(@0 false, true) }",
    "linear + lifo struct Guard {} fn release(sink g: Guard) { let Guard {} = g; }
     fn main() { let a = Guard {}; let b = Guard {}; release(sink b); release(sink a); }",
    "pinned struct Graph { n: u64 } fn pack(sink x: Graph) -> Capsule[Graph] { Capsule::seal(sink x) }",
    "fn main() { let @0 n: u64 = 1 + 2; }",
    "ghost linear struct Proof {} fn keep(@0 sink p: Proof, x: u64) -> u64 { let ghost Proof {} = p; x }
     fn main() -> u64 { let @0 p = Proof {}; keep(@0 sink p, 42) }",
    "struct Pair { @0 proof: bool, n: u64 }
     fn main() -> u64 { let p = Pair { proof: true, n: 42 }; p.n }",
    "contended struct Cell { n: u64 } fn observe(in c: Cell) -> u64 { c.n }",
];

const MODAL_REJECT: &[(&str, &str)] = &[
    (
        "ghost linear struct Ticket {} @proof fn release(sink t:Ticket){let Ticket {}=t;} fn main(b:bool)->bool {ghost {if b {let t=Ticket {};release(sink t);}};true}",
        "E1597",
    ),
    (
        "@proof fn p() -> bool { true } fn main() -> bool { p() }",
        "E1597",
    ),
    ("@proof fn p() { p(); }", "E1597"),
    ("@proof fn p() eff [Fail[RuntimeError]] {}", "E1597"),
    (
        "ghost linear struct Ticket {} @proof fn leak(sink t: Ticket) {}",
        "E0302",
    ),
    (
        "ghost linear struct Ticket {} @proof fn release(sink t: Ticket) { let Ticket {} = t; } fn f(){ ghost { let t = Ticket {}; release(sink t); release(sink t); }; }",
        "E0303",
    ),
    (
        "fn give()->u64 @ pinned {1} fn call(sink f:fn()->u64) -> u64{f()} fn main()->u64{call(sink give)}",
        "E1596",
    ),
    (
        "fn give()->u64 @ pinned {1} fn main()->u64{let k:fn()->u64=give;k()}",
        "E1596",
    ),
    (
        "fn give()->u64 @ pinned {1} fn f()->fn()->u64 {give}",
        "E1596",
    ),
    (
        "fn f(in x:u64 @ pinned)->u64 { let a = if true { |in y:u64 @ pinned|{y} } else { |in y:u64 @ pinned|{0} }; a(in x)}",
        "E1596",
    ),
    (
        "fn deliver(sink arg: u64 @ portable) {} fn call(sink f:fn(u64 @ pinned),in x:u64 @ pinned){ f(x); } fn main(){call(sink deliver,in 3);}",
        "E1596",
    ),
    (
        "fn f(in x:u64 @ pinned)->u64 { let a = if true { |in y:u64 @ pinned|{1u64} } else { |in y:u64 @ pinned|{y} }; a(in x)}",
        "E1596",
    ),
    (
        "struct Pair[T] { v: T } fn f(in p: Pair[u64 @ pinned]) -> u64 { p.v }",
        "E1596",
    ),
    (
        "struct Pair[T] { v: T } fn f(sink p: Pair[u64 @ pinned]) -> u64 { let Pair{v}=p; v }",
        "E1596",
    ),
    (
        "struct C { items: ChunkSeq[u64] } fn f(inout c: C @ contended){c.items.push(1);}",
        "E1596",
    ),
    (
        "struct C { items: ChunkSeq[u64] } fn f(inout c: C, in n:u64 @ pinned){c.items.push(n);}",
        "E0105",
    ),
    (
        "struct C { v: u64 } impl C {fn put(in self, in x:u64 @ portable) {}} struct Holder {inner:C} fn f(in h:Holder,in x:u64 @ pinned){h.inner.put(in x);}",
        "E1596",
    ),
    (
        "fn f(in s:ChunkSeq[u64 @ pinned])->Option[u64] {s.try_get(0)}",
        "E1596",
    ),
    (
        "fn f(in x:u64 @ pinned) -> u64 {let v = Option::Some(x);match v {Option::Some(z)=>z,Option::None=>0,}}",
        "E1596",
    ),
    (
        "fn f(in x:u64 @ pinned)->u64 {let v:Option[u64] = Option::Some(x);match v {Option::Some(z)=>z,Option::None=>0,}}",
        "E1596",
    ),
    (
        "fn f(in x:u64 @ pinned)->u64 { let r = Result::Ok[u64,bool](x);match r { Result::Ok(n)=>n, Result::Err(b)=>0,}}",
        "E1596",
    ),
    (
        "fn f(in s:ChunkSeq[u64 @ pinned])->u64 eff [Fail[RuntimeError]] {s[0]}",
        "E1596",
    ),
    (
        "linear + lifo struct G {} fn f(sink g:G) { let x = Option::Some(g); }",
        "E0105",
    ),
    (
        "struct Pair[T] { v: T @ portable } pinned struct L {} fn f(in p: Pair[L]) {}",
        "E0105",
    ),
    (
        "struct Pair[T] { v: T @ uncontended } contended struct L {} fn f(in p: Pair[L]) {}",
        "E0105",
    ),
    ("fn f(@0 sink n: u64 @ linear) {}", "E0302"),
    ("fn f() { let @0 x: u64 @ linear = 1; }", "E0302"),
    (
        "fn f(@0 sink n: u64 @ linear) { let @0 x = n; let @0 y = n; }",
        "E0303",
    ),
    (
        "fn f(@0 sink n: u64 @ linear, b: bool) { if b { return; }; let @0 x = n; }",
        "E0302",
    ),
    (
        "fn f(@0 sink n: u64 @ linear, b: bool) { if b { let @0 x = n; }; }",
        "E0302",
    ),
    (
        "fn f(@0 sink n: u64 @ affine) { let @0 x = n; let @0 y = n; }",
        "E0303",
    ),
    (
        "fn f(@0 sink n: u64 @ linear) { loop { let @0 x = n; }; }",
        "E0303",
    ),
    (
        "fn f(inout seq: ChunkSeq[u64] @ contended) { seq.push(1); }",
        "E1596",
    ),
    (
        "fn f(in x: u64 @ pinned) {let mut seq = ChunkSeq::new[u64](); seq.push(x);}",
        "E0105",
    ),
    (
        "fn f(in x: u64 @ pinned) -> u64 {let mut y: u64 = 0; let mut z = x; swap(inout y, inout z); y}",
        "E1596",
    ),
    (
        "fn f[r: Region](in x: RegionBox[r, u64] @ portable) {}",
        "E1596",
    ),
    (
        "fn f(in x: u64 @ pinned) -> u64 { loop { break x; } }",
        "E1596",
    ),
    (
        "struct P[@n: u32] {} fn f[@n: u32](in x:P[@(n+1)]) {} fn g[@n: u32](in x:P[@(n+2)]) { f[@n](in x); }",
        "E1597",
    ),
    (
        "struct Pair[T] { v: T } lifo struct G {} fn f(in p: Pair[G]) {}",
        "E0105",
    ),
    (
        "struct Pair[T: portable] { v: T } pinned struct L {} fn f(in p: Pair[L]) {}",
        "E1596",
    ),
    (
        "fn f(in x: u64 @ pinned) { let k = |in a: u64 @ portable| { true }; k(in x); }",
        "E1596",
    ),
    (
        "fn f(in x: u64 @ pinned) -> u64 { let k = || { x }; k() }",
        "E1596",
    ),
    (
        "fn f(in x: u64 @ pinned) -> u64 { let k = if true { x } else { 1 }; k }",
        "E1596",
    ),
    (
        "fn f(in x: u64 @ pinned) -> u64 { if true { return x; }; 1 }",
        "E1596",
    ),
    (
        "fn f(in x: u64 @ contended) { let mut n: u64 @ uncontended = 0; n = x; }",
        "E1596",
    ),
    (
        "fn f(in s: Slice[u64]) -> Capsule[Slice[u64]] { Capsule::seal(sink s) }",
        "E1596",
    ),
    (
        "fn f[r: Region](sink a: RegionBox[r, u64]) -> Capsule[RegionBox[r, u64]] { Capsule::seal(sink a) }",
        "E1596",
    ),
    (
        "fn f(sink s: ChunkSeq[u64]) -> Capsule[ChunkSeq[u64]] { let alias = s.as_slice(); Capsule::seal(sink s) }",
        "E1531",
    ),
    (
        "ghost linear struct Token {} fn f(@0 sink t: Token, b: bool) { if b { return; }; let @0 Token {} = t; }",
        "E0302",
    ),
    (
        "fn f(in n: u64) -> u64 { let @0 x = n; let k = || { x }; k() }",
        "E1597",
    ),
    (
        "fn bad(in n: u64)->u64 {bad(in n)} fn f(){let @0 k = bad(in 1);}",
        "E1597",
    ),
    ("struct P[@slot: u8] {} fn f(in p: P[@257]){}", "E1597"),
    (
        "fn f(in x: u64 @ pinned)->u64 { let id = |y: u64| {y}; id(x) }",
        "E1596",
    ),
    (
        "pinned struct S {} struct Boxed { n: u64 } fn bad(in x: u64 @ pinned) -> Boxed { Boxed { n: x } }",
        "E0105",
    ),
    (
        "pinned struct G { n: u64 } fn open(sink c: Capsule[G]) -> G @ portable { Capsule::open(sink c) }",
        "E1596",
    ),
    (
        "fn f(in x: u64 @ pinned) -> u64 { let mut y = 0; y = x; y }",
        "E1596",
    ),
    ("fn f[@i: u32](in xs: Slice[u8, @i]) {}", "E1597"),
    (
        "struct P[@i: u32] {} fn bad(in p: P[@1]) -> P[@2] { p }",
        "E1597",
    ),
    ("ghost measure bad(in n: u32) -> u32 { bad(in n) }", "E1597"),
    (
        "ghost measure bad(in n: u32) -> u32 eff [Fail[RuntimeError]] { n }",
        "E1597",
    ),
    (
        "ghost measure size(in n: u32) -> u32 { n } fn f() -> u32 { size(in 1) }",
        "E1597",
    ),
    ("fn leak[@n: u32]() -> u32 { n }", "E1597"),
    (
        "struct Proof[@slot: u32] {} fn f(in p: Proof[@missing]) {}",
        "E1597",
    ),
    ("struct Proof[@slot: u32] {} fn f(in p: Proof) {}", "E1597"),
    (
        "struct Proof[@slot: u32] {} fn f(in p: Proof[@1]) {} fn g(in q: Proof[@2]) { f(in q); }",
        "E1597",
    ),
    ("fn f[@n: u32]() {} fn g() { f[@missing](); }", "E1597"),
    ("fn f(in x: u64 @ pinned) -> u64 { x }", "E1596"),
    (
        "fn f(in x: u64 @ pinned) { let mut y: u64 @ portable = 1; y = x; }",
        "E1596",
    ),
    (
        "fn send(in x: u64 @ portable) {} fn f(in x: u64 @ pinned) { let k = send; k(in x); }",
        "E1596",
    ),
    (
        "fn send[T: portable](in x: T) {} fn f[V](in v: V) { send(in v); }",
        "E1596",
    ),
    (
        "fn send[T: portable](in x: Box[T]) {} pinned struct Local {} fn f(in x: Box[Local]) { send(in x); }",
        "E1596",
    ),
    (
        "struct S {} impl S { fn put(in self, in n: u64 @ portable) {} }
      fn f(in s: S, in n: u64 @ pinned) { s.put(in n); }",
        "E1596",
    ),
    (
        "lifo struct G {} fn f() { loop { let g = G {}; break; }; }",
        "E0306",
    ),
    ("lifo struct G {} fn f(sink g: G) { return; }", "E0306"),
    (
        "lifo struct G {} fn f(sink g: G) { let p = (g, true); }",
        "E0105",
    ),
    ("fn f[T: portable + pinned](in x: T) {}", "E1596"),
    (
        "fn f(in x: u64 @ pinned) { let send = || @ portable { x }; }",
        "E1596",
    ),
    ("fn f(inout x: u64 @ contended) { x = 1; }", "E1596"),
    (
        "ghost linear struct Proof {} fn f() { let @0 p = Proof {}; }",
        "E0302",
    ),
    (
        "fn f(n: u64) eff [Fail[RuntimeError]] { let @0 x: u64 = 1 / n; }",
        "E1597",
    ),
    ("fn f() { let mut a: u64 @ lifo = 1; }", "E0306"),
    ("fn f(sink x: u64 @ lifo) { let @0 y = x; }", "E1597"),
    (
        "lifo struct Guard {} fn observe(in x: Guard) {}
         fn f(sink x: Guard) { let Guard {} = x; observe(in x); }",
        "E0306",
    ),
    (
        "struct Pair { @0 proof: bool, n: u64 } fn f(in p: Pair) -> bool { p.proof }",
        "E1597",
    ),
    (
        "pinned struct Local {} portable struct Bad { local: Local }",
        "E0105",
    ),
    (
        "linear + lifo struct Guard {} struct Bad { g: Guard }",
        "E0105",
    ),
    (
        "contended struct Cell {} fn f(x: Cell @ uncontended) {}",
        "E1596",
    ),
    (
        "pinned struct Local {} fn send[T: portable](in x: T) {} fn f(in x: Local) { send(in x); }",
        "E1596",
    ),
    (
        "linear + lifo struct G {} fn release(sink g: G) { let G {} = g; }
      fn f(sink a: G, sink b: G) { release(sink a); release(sink b); }",
        "E0306",
    ),
    ("lifo struct G {} fn f(sink a: G) {}", "E0306"),
    (
        "lifo struct G {} fn f(sink a: G, p: bool) { if p { let G {} = a; }; }",
        "E0306",
    ),
    (
        "fn f() -> bool { let @0 x = true; if x { true } else { false } }",
        "E1597",
    ),
    ("fn f(ghost x: bool) -> bool { x }", "E1597"),
    ("fn f() { let ghost x = loop {}; }", "E1597"),
    ("fn f(inout n: u64) { ghost { n = 1; }; }", "E1597"),
    (
        "pinned struct UiThread {} struct Nested { h: UiThread }
      fn f(sink n: Nested) -> Capsule[Nested] { Capsule::seal(sink n) }",
        "E1596",
    ),
    (
        "struct G { n: u64 } fn f(in g: G) -> Capsule[G] { Capsule::seal(sink g) }",
        "E1596",
    ),
    (
        "contended struct G { n: u64 } fn f(sink g: G) -> Capsule[G] { Capsule::seal(sink g) }",
        "E1596",
    ),
];

#[test]
fn source_modal_rust() {
    for source in MODAL_ACCEPT {
        let ds = rust(source).unwrap_or_else(|| panic!("parse: {source}"));
        assert!(ds.is_empty(), "{source}: {ds:?}");
    }
    for &(source, code) in MODAL_REJECT {
        let ds = rust(source).unwrap_or_else(|| panic!("parse: {source}"));
        assert!(ds.iter().any(|d| d.code == code), "{source}: {ds:?}");
    }
}

#[test]
fn source_modal_stage_two() {
    let mut failures = vec![];
    for source in MODAL_ACCEPT {
        let answer = vesper(source);
        if answer != Answer::Declined("post-checks".into()) {
            failures.push(format!("{source}: {answer:?}"));
        }
    }
    for &(source, code) in MODAL_REJECT {
        let answer = vesper(source);
        let ds = rust(source).expect("modal fixture parses");
        let expected = Answer::Rows(rows_of(&ds));
        if !ds.iter().any(|d| d.code == code) || answer != expected {
            failures.push(format!("{source}: expected {expected:?}, got {answer:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn break_and_continue_outside_loop_match_rust() {
    for source in [
        "fn f() -> i64 { break; 0 }",
        "fn f() -> i64 { break 1; }",
        "fn f() -> i64 { continue; 0 }",
    ] {
        let ds = rust(source).unwrap();
        assert!(
            !ds.is_empty() && ds.iter().all(|d| d.code == "E0213"),
            "{source}"
        );
        assert_eq!(vesper_fields(source), Ok(hybrid_fields(&ds)), "{source}");
    }
}

#[test]
fn sequence_loop_sink_arguments_match_rust() {
    for (source, codes) in [
        (
            "fn consume(sink seq: ChunkSeq[u64]) -> u64 { seq.len() }
             fn check() -> u64 {
                 let xs: ChunkSeq[u64] = ChunkSeq::new();
                 let mut n = 0;
                 for item in xs { n = consume(xs); }
                 n
             }",
            &["E0301", "E0312"][..],
        ),
        (
            "fn consume(sink text: String) -> u64 { text.len() }
             fn check() -> u64 {
                 let xs: ChunkSeq[String] = ChunkSeq::new();
                 let mut n = 0;
                 for item in xs { n = consume(item); }
                 n
             }",
            &["E0305"][..],
        ),
    ] {
        let rows = rust(source).unwrap();
        assert_eq!(
            rows.iter().map(|d| d.code.as_str()).collect::<Vec<_>>(),
            codes
        );
        assert_eq!(vesper_fields(source), Ok(hybrid_fields(&rows)), "{source}");
    }
}

#[test]
fn shared_slice_loops_borrow_the_iterable() {
    let valid = "fn check(in bytes: Slice[u8], start: u64) -> u64 {
        let mut total: u64 = 0;
        for x in bytes[start..bytes.len()] { total = wrapping_add(total, widen_u64(x)); }
        wrapping_add(total, widen_u64(bytes.try_get(start).unwrap_or(0)))
    }";
    assert!(rust(valid).unwrap().is_empty());
    assert_eq!(vesper_fields(valid), Err("post-checks".into()));

    let writes = "fn check(in bytes: Slice[u8]) {
        for x in bytes { let _ = bytes.try_set(0, x); }
    }";
    assert!(rust(writes).unwrap().iter().any(|d| d.code == "E0307"));
    assert_eq!(vesper_fields(writes), Err("ownership-shared".into()));

    let changes_length = "fn check(inout bytes: ChunkSeq[u8]) {
        for x in bytes { bytes.push(x); }
    }";
    let ds = rust(changes_length).unwrap();
    assert!(ds.iter().any(|d| d.code == "E0301"));
    // The for-body writes of the iterated sequence answer Rust's E0301
    // (#6760), or decline.
    let got = vesper_fields(changes_length);
    assert!(
        got == Ok(hybrid_fields(&ds)) || got == Err("ownership-loop-place".into()),
        "{got:?}"
    );
}

/// `for x in v` over a `ChunkSeq` place of copy elements iterates it by
/// index without moving it. Each case is (body, Rust accepts it): an
/// accepted source must certify, a rejected one must match Rust or decline.
const SEQ_FOR_SOURCES: &[(&str, bool)] = &[
    (
        "fn total(v: ChunkSeq[u64]) -> u64 { let mut t: u64 = 0; for x in v { t = wrapping_add(t, x); } t }",
        true,
    ),
    (
        "fn total(in v: ChunkSeq[u64]) -> u64 { let mut t: u64 = 0; for x in v { t = wrapping_add(t, x); } t }",
        true,
    ),
    (
        "fn total() -> u64 { let mut v: ChunkSeq[u64] = ChunkSeq::new[u64](); v.push(1); v.push(2); let mut t: u64 = 0; for x in v { t = wrapping_add(t, x); } wrapping_add(t, widen_u64(v.len())) }",
        true,
    ),
    (
        "fn total() -> u64 { let mut v: ChunkSeq[u64] = ChunkSeq::new[u64](); v.push(1); let mut t: u64 = 0; for x in v { t = wrapping_add(t, x); } for y in v { t = wrapping_add(t, y); } t }",
        true,
    ),
    (
        "fn total(sink v: ChunkSeq[u64]) -> u64 { let w = v; let mut t: u64 = 0; for x in w { t = wrapping_add(t, x); } t }",
        true,
    ),
    (
        "fn total(v: ChunkSeq[u64]) -> u64 { let mut t: u64 = 0; for _ in v { t = wrapping_add(t, 1); } t }",
        true,
    ),
    (
        "fn total(sink v: ChunkSeq[u64]) -> u64 { let mut t: u64 = 0; for x in v { t = wrapping_add(t, x); } let w = v; wrapping_add(t, widen_u64(w.len())) }",
        true,
    ),
    // The body reads the place: Rust accepts it, the proof declines.
    (
        "fn total(v: ChunkSeq[u64]) -> u64 { let mut t: u64 = 0; for x in v { t = wrapping_add(t, wrapping_add(x, widen_u64(v.len()))); } t }",
        false,
    ),
    // The body writes, lends `inout` or moves the iterated place (E0301).
    (
        "fn grow(inout v: ChunkSeq[u64]) { for x in v { v.push(x); } }",
        false,
    ),
    (
        "fn grow(sink v: ChunkSeq[u64]) -> u64 { let mut t: u64 = 0; for x in v { let w = v; t = wrapping_add(t, x); } t }",
        false,
    ),
    (
        "fn take(sink v: ChunkSeq[u64]) {}\nfn grow(v: ChunkSeq[u64]) { for x in v { take(v); } }",
        false,
    ),
    (
        "fn grow(inout v: ChunkSeq[u64]) { for x in v { v.clear(); } }",
        false,
    ),
    // The sequence moved before the loop (E0303).
    (
        "fn total(sink v: ChunkSeq[u64]) -> u64 { let w = v; let mut t: u64 = 0; for x in v { t = wrapping_add(t, x); } wrapping_add(t, widen_u64(w.len())) }",
        false,
    ),
    // The sequence moved after the loop, then used (E0303).
    (
        "fn total(sink v: ChunkSeq[u64]) -> u64 { let mut t: u64 = 0; for x in v { t = wrapping_add(t, x); } let w = v; wrapping_add(t, widen_u64(v.len()) + widen_u64(w.len())) }",
        false,
    ),
    // Non-copy elements bind an element view (not typed yet).
    (
        "fn total(v: ChunkSeq[String]) -> u64 { let mut t: u64 = 0; for s in v { t = wrapping_add(t, 1); } t }",
        false,
    ),
    // A tuple pattern over a place of copy elements.
    (
        "fn total(v: ChunkSeq[(u64, u64)]) -> u64 { let mut t: u64 = 0; for (a, b) in v { t = wrapping_add(t, wrapping_add(a, b)); } t }",
        false,
    ),
];

const MIN_SEQ_FOR_CERTIFIED: usize = 5;

/// `for x in a` over an array place or literal and `for x in v[a..b]` over a
/// view of a sequence place, with copy elements. Each case is (source, Rust
/// accepts it): an accepted source must certify, a rejected one must match
/// Rust or decline.
const ARRAY_FOR_SOURCES: &[(&str, bool)] = &[
    (
        "fn total() -> u64 { let mut t: u64 = 0; for x in [1u64, 2u64, 3u64] { t = wrapping_add(t, x); } t }",
        true,
    ),
    (
        "fn total() -> u64 { let a: [u64; 3] = [1, 2, 3]; let mut t: u64 = 0; for x in a { t = wrapping_add(t, x); } t }",
        true,
    ),
    (
        "fn total() -> u64 { let a: [u64; 3] = [1, 2, 3]; let mut t: u64 = 0; for x in a { t = wrapping_add(t, x); } for y in a { t = wrapping_add(t, y); } wrapping_add(t, widen_u64(a.len())) }",
        true,
    ),
    (
        "fn total() -> u64 { let mut t: u64 = 0; for p in [(1u64, 2u64), (3u64, 4u64)] { let (a, b) = p; t = wrapping_add(t, wrapping_add(a, b)); } t }",
        true,
    ),
    (
        "fn total(v: ChunkSeq[u64]) -> u64 { let mut t: u64 = 0; for x in v[1..3] { t = wrapping_add(t, x); } t }",
        true,
    ),
    (
        "fn total(v: ChunkSeq[u64]) -> u64 { let mut t: u64 = 0; for x in v[1..v.len()] { t = wrapping_add(t, x); } wrapping_add(t, widen_u64(v.len())) }",
        true,
    ),
    // The body reads the iterated place: Rust accepts it, the proof declines.
    (
        "fn total() -> u64 { let a: [u64; 3] = [1, 2, 3]; let mut t: u64 = 0; for x in a { t = wrapping_add(t, wrapping_add(x, widen_u64(a.len()))); } t }",
        false,
    ),
    // The body writes the iterated place or a sequence it views (E0301).
    (
        "fn total() -> u64 { let mut a: [u64; 3] = [1, 2, 3]; for x in a { a[0] = x; } 0 }",
        false,
    ),
    (
        "fn grow(inout v: ChunkSeq[u64]) { for x in v[0..1] { v.push(x); } }",
        false,
    ),
    (
        "fn grow(inout v: ChunkSeq[u64]) { for x in v[0..v.len()] { v.clear(); } }",
        false,
    ),
    // Unsuffixed literals take their kind from the uses (not typed yet).
    (
        "fn total() -> u64 { let mut t: u64 = 0; for x in [1, 2, 3] { t = wrapping_add(t, x); } t }",
        false,
    ),
    // Not an array: a tuple of two types (E0213).
    (
        "fn total() -> u64 { let mut t: u64 = 0; for x in (1u64, true) { t = wrapping_add(t, 1); } t }",
        false,
    ),
    // An interval of an array (E1525).
    (
        "fn total() -> u64 { let a: [u64; 3] = [1, 2, 3]; let mut t: u64 = 0; for x in a[0..2] { t = wrapping_add(t, x); } t }",
        false,
    ),
];

const MIN_ARRAY_FOR_CERTIFIED: usize = 6;

#[test]
fn array_and_view_for_loops_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (body, valid)) in ARRAY_FOR_SOURCES.iter().enumerate() {
        let name = format!("array for {i}");
        tally.compare(&name, body);
        let Some(rows) = rust(body) else { continue };
        let answer = vesper(body);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {body}: {rows:?}");
            assert_eq!(answer, Answer::Declined(CERTIFIED.into()), "{name}: {body}");
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {body}"
            );
        }
    }
    tally.report("array and view for sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        certified >= MIN_ARRAY_FOR_CERTIFIED,
        "{certified} certified"
    );
}

/// `for` over an integer, boolean, struct, string, option or mixed tuple
/// place is Rust's E0213; the body is still checked.
const NOT_ITERABLE_SOURCES: &[&str] = &[
    "fn total(n: u64) -> u64 { let mut t: u64 = 0; for x in n { t = wrapping_add(t, 1); } t }",
    "fn total(n: u64) -> u64 { let mut t: u64 = 0; for x in n { t = wrapping_add(t, x); } t }",
    "fn total() -> u64 { let n: u32 = 4; let mut t: u64 = 0; for _ in n { t = wrapping_add(t, 1); } t }",
    "fn total(n: u64) -> u64 { let mut t: u64 = 0; for x in n { let y: bool = x; } t }",
    "fn total(flag: bool) -> u64 { let mut t: u64 = 0; for x in flag { t = wrapping_add(t, 1); } t }",
    "struct P { a: u64 } fn total(p: P) -> u64 { let mut t: u64 = 0; for x in p { t = wrapping_add(t, 1); } t }",
    "copy struct P { a: u64 } fn total(p: P) -> u64 { let mut t: u64 = 0; for x in p { t = wrapping_add(t, 1); } t }",
    "fn total(s: String) -> u64 { let mut t: u64 = 0; for x in s { t = wrapping_add(t, 1); } t }",
    "fn total(o: Option[u64]) -> u64 { let mut t: u64 = 0; for x in o { t = wrapping_add(t, 1); } t }",
    "fn total() -> u64 { let pair = (1u64, true); let mut t: u64 = 0; for x in pair { t = wrapping_add(t, 1); } t }",
    "struct P { a: u64 } fn total() -> u64 { let p = P { a: 3 }; let mut t: u64 = 0; for x in p { let y: bool = x; } t }",
    "fn total() -> u64 { let t = 1u64; let mut n: u64 = 0; for x in 0..4 { for y in t { n = wrapping_add(n, x); } } n }",
];

/// How many of `NOT_ITERABLE_SOURCES` answer with Rust's exact rows.
const NOT_ITERABLE_MIN_MATCHED: usize = 11;

#[test]
fn non_iterable_for_iterables_answer_e0213() {
    let mut tally = Tally::default();
    for (i, source) in NOT_ITERABLE_SOURCES.iter().enumerate() {
        tally.compare(&format!("not iterable {i}"), source);
    }
    tally.report("integer for iterables");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= NOT_ITERABLE_MIN_MATCHED,
        "{} match",
        tally.matched
    );
}

/// An owned linear stream iterated by value needs an exhaustion witness
/// (Rust's E0302); a stream type that lacks one must never certify.
const WITNESS_PRELUDE: &str = "linear struct Src { n: u64 }
impl Src { fn next(inout self) -> Option[u64] { Option::None } }
";

#[test]
fn linear_stream_without_witness_never_certifies() {
    let _quiet = quiet_panics();
    let source = format!(
        "{WITNESS_PRELUDE}fn run(sink s: Src) -> u64 {{ let mut t: u64 = 0; for x in s {{ t = wrapping_add(t, x); }} t }}"
    );
    let rows = rust(&source).expect(&source);
    assert!(rows.iter().any(|d| d.code == "E0302"), "{rows:?}");
    let answer = vesper(&source);
    assert!(
        matches!(answer, Answer::Declined(ref why) if why.as_str() != CERTIFIED)
            || answer == Answer::Rows(rows_of(&rows)),
        "{answer:?}"
    );
    // Iterated with `inout`, the stream is consumed by the destructure.
    let inout = format!(
        "{WITNESS_PRELUDE}fn run(sink s: Src) -> u64 {{ let mut t: u64 = 0; for x in inout s {{ t = wrapping_add(t, x); }} let Src {{ n }} = s; t }}"
    );
    assert!(rust(&inout).expect(&inout).is_empty());
    assert_eq!(vesper(&inout), Answer::Declined(CERTIFIED.into()));
}

/// A by-value `for` over an owned linear stream without an exhaustion witness
/// answers Rust's two rows: the witness E0302 at the iterable, then the
/// stream left unconsumed. Each source must match Rust or decline.
const WITNESS_ROW_SOURCES: &[&str] = &[
    "fn run(sink s: Src) -> u64 { let mut t: u64 = 0; for x in s { t = wrapping_add(t, x); } t }",
    "fn run(sink s: Src) -> u64 { let mut t: u64 = 0; for x in s { let y: bool = x; } t }",
    "fn run() -> u64 { let s = Src { n: 1 }; let mut t: u64 = 0; for x in s { t = wrapping_add(t, x); } t }",
    "fn run(sink s: Src) -> u64 { let mut t: u64 = 0; for x in s { t = wrapping_add(t, x); } for x in s { t = x; } t }",
    "fn run(sink s: Src) -> u64 { let mut t: u64 = 0; for x in s { t = wrapping_add(t, x); break; } t }",
    "fn run(sink s: Src) -> u64 { let mut t: u64 = 0; for x in s { t = wrapping_add(t, x); } t } fn other(sink s: Src) -> u64 { let mut t: u64 = 0; for x in s { t = x; } t }",
];

/// How many of `WITNESS_ROW_SOURCES` answer with Rust's exact rows.
const WITNESS_ROW_MIN_MATCHED: usize = 5;

#[test]
fn linear_stream_without_witness_answers_rust_rows_or_declines() {
    let mut tally = Tally::default();
    for (i, body) in WITNESS_ROW_SOURCES.iter().enumerate() {
        let source = format!("{WITNESS_PRELUDE}{body}");
        tally.compare(&format!("witness row {i}"), &source);
    }
    tally.report("witness row sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= WITNESS_ROW_MIN_MATCHED,
        "{} match",
        tally.matched
    );
}

/// `for x in g.ops` over a field path of a binding: the field is iterated in
/// place, and the body may touch other fields but not the iterated one.
const FIELD_PLACE_PRELUDE: &str = "struct G { ops: ChunkSeq[u64], extra: ChunkSeq[u64], name: u64 }
struct H { g: G }
impl G { fn bump(inout self) { self.name = wrapping_add(self.name, 1); } }
fn grow(inout g: G) { g.name = 0; }
";

const FIELD_PLACE_SOURCES: &[(&str, bool)] = &[
    (
        "fn sum(g: G) -> u64 { let mut t: u64 = 0; for x in g.ops { t = wrapping_add(t, x); } t }",
        true,
    ),
    (
        "fn sum(g: G) -> u64 { let mut t: u64 = 0; for x in g.ops { t = wrapping_add(t, wrapping_add(x, g.name)); } t }",
        true,
    ),
    (
        "fn run(inout g: G) { for x in g.ops { g.name = x; } }",
        true,
    ),
    (
        "fn run(inout g: G) { for x in g.ops { g.extra.push(x); } }",
        true,
    ),
    (
        "fn sum(h: H) -> u64 { let mut t: u64 = 0; for x in h.g.ops { t = wrapping_add(t, x); } t }",
        true,
    ),
    (
        "fn run(inout h: H) { for x in h.g.ops { h.g.name = x; } }",
        true,
    ),
    (
        "fn run(inout h: H) { for x in h.g.ops { h.g.extra.push(x); } }",
        true,
    ),
    // The body reads the iterated field: Rust accepts it, the proof declines.
    (
        "fn sum(g: G) -> u64 { let mut t: u64 = 0; for x in g.ops { t = wrapping_add(t, wrapping_add(x, widen_u64(g.ops.len()))); } t }",
        false,
    ),
    // The body writes, lends or moves the iterated field or its owner (E0301).
    (
        "fn run(inout g: G) { for x in g.ops { g.ops.push(x); } }",
        false,
    ),
    (
        "fn run(inout g: G) { for x in g.ops { grow(inout g); } }",
        false,
    ),
    ("fn run(inout g: G) { for x in g.ops { g.bump(); } }", false),
    (
        "fn run(inout h: H) { for x in h.g.ops { h.g.ops.push(x); } }",
        false,
    ),
    (
        "fn run(inout h: H) { for x in h.g.ops { h.g.bump(); } }",
        false,
    ),
    (
        "fn run(inout h: H) { for x in h.g.ops { grow(inout h.g); } }",
        false,
    ),
    (
        "fn run(inout g: G) { for x in g.ops { g.ops.clear(); } }",
        false,
    ),
];

const MIN_FIELD_PLACE_CERTIFIED: usize = 5;

#[test]
fn field_place_for_loops_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (body, valid)) in FIELD_PLACE_SOURCES.iter().enumerate() {
        let source = format!("{FIELD_PLACE_PRELUDE}{body}");
        let name = format!("field place for {i}");
        tally.compare(&name, &source);
        let Some(rows) = rust(&source) else { continue };
        let answer = vesper(&source);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}: {rows:?}");
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
        }
    }
    tally.report("field place for sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        certified >= MIN_FIELD_PLACE_CERTIFIED,
        "{certified} certified"
    );
}

/// `for x in v.as_slice()` / `for b in s.as_bytes()`: a shared whole view of a
/// place, with copy elements. Each case is (source, Rust accepts it).
const VIEW_METHOD_SOURCES: &[(&str, bool)] = &[
    (
        "fn total(v: ChunkSeq[u64]) -> u64 { let mut t: u64 = 0; for x in v.as_slice() { t = wrapping_add(t, x); } t }",
        true,
    ),
    (
        "fn total(in s: Str) -> u64 { let mut t: u64 = 0; for b in s.as_bytes() { t = wrapping_add(t, widen_u64(b)); } t }",
        true,
    ),
    (
        "fn total(s: String) -> u64 { let mut t: u64 = 0; for b in s.as_bytes() { t = wrapping_add(t, widen_u64(b)); } t }",
        true,
    ),
    (
        "fn total() -> u64 { let mut v: ChunkSeq[u64] = ChunkSeq::new[u64](); v.push(1); let mut t: u64 = 0; for x in v.as_slice() { t = wrapping_add(t, x); } wrapping_add(t, widen_u64(v.len())) }",
        true,
    ),
    (
        "struct G { ops: ChunkSeq[u64], name: u64 }\nfn total(g: G) -> u64 { let mut t: u64 = 0; for x in g.ops.as_slice() { t = wrapping_add(t, x); } t }",
        true,
    ),
    // The body reads the viewed place: Rust accepts it, the proof declines.
    (
        "fn total(v: ChunkSeq[u64]) -> u64 { let mut t: u64 = 0; for x in v.as_slice() { t = wrapping_add(t, widen_u64(v.len())); } t }",
        false,
    ),
    // The body writes the viewed place (E0301).
    (
        "fn grow(inout v: ChunkSeq[u64]) { for x in v.as_slice() { v.push(x); } }",
        false,
    ),
    (
        "fn grow(inout v: ChunkSeq[u64]) { for x in v.as_slice() { v.clear(); } }",
        false,
    ),
    // A mutable view is a loan, not a view.
    (
        "fn grow(inout v: ChunkSeq[u64]) { for x in v.as_slice_mut() { } }",
        false,
    ),
    // Non-copy elements cannot be viewed yet (E0213).
    (
        "fn total(v: ChunkSeq[String]) -> u64 { let mut t: u64 = 0; for s in v.as_slice() { t = wrapping_add(t, 1); } t }",
        false,
    ),
];

const MIN_VIEW_METHOD_CERTIFIED: usize = 4;

#[test]
fn view_method_for_loops_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (body, valid)) in VIEW_METHOD_SOURCES.iter().enumerate() {
        let name = format!("view method for {i}");
        tally.compare(&name, body);
        let Some(rows) = rust(body) else { continue };
        let answer = vesper(body);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {body}: {rows:?}");
            assert_eq!(answer, Answer::Declined(CERTIFIED.into()), "{name}: {body}");
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {body}"
            );
        }
    }
    tally.report("view method for sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        certified >= MIN_VIEW_METHOD_CERTIFIED,
        "{certified} certified"
    );
}

/// `for x in v` over a sequence place of non-copy elements lends each one to
/// a name or `_` as an `in` element view: the body may read it but not move
/// or lend it `inout`.
const LENT_PRELUDE: &str = "struct Item { name: String, size: u64 }
impl Item { fn big(in self) -> bool { self.size > 9 } fn grow(inout self) { self.size = wrapping_add(self.size, 1); } fn take(sink self) -> u64 { self.size } }
fn weigh(in item: Item) -> u64 { item.size }
fn keep(sink item: Item) -> u64 { item.size }
struct Bag { items: ChunkSeq[Item], count: u64 }
";

const LENT_SOURCES: &[(&str, bool)] = &[
    (
        "fn total(v: ChunkSeq[Item]) -> u64 { let mut t: u64 = 0; for x in v { t = wrapping_add(t, x.size); } t }",
        true,
    ),
    (
        "fn total(v: ChunkSeq[Item]) -> u64 { let mut t: u64 = 0; for _ in v { t = wrapping_add(t, 1); } t }",
        true,
    ),
    (
        "fn total(v: ChunkSeq[Item]) -> u64 { let mut t: u64 = 0; for x in v { t = wrapping_add(t, weigh(x)); } t }",
        true,
    ),
    (
        "fn total(v: ChunkSeq[Item]) -> u64 { let mut t: u64 = 0; for x in v { if x.big() { t = wrapping_add(t, 1); } } t }",
        true,
    ),
    (
        "fn total(b: Bag) -> u64 { let mut t: u64 = 0; for x in b.items { t = wrapping_add(t, x.size); } t }",
        true,
    ),
    (
        "fn total(b: Bag) -> u64 { let mut t: u64 = 0; for x in b.items { t = wrapping_add(t, wrapping_add(x.size, b.count)); } t }",
        true,
    ),
    // The body moves the element view (a sink argument, a sink method, a
    // binding, a non-copy field read).
    (
        "fn total(v: ChunkSeq[Item]) -> u64 { let mut t: u64 = 0; for x in v { t = wrapping_add(t, keep(x)); } t }",
        false,
    ),
    (
        "fn total(v: ChunkSeq[Item]) -> u64 { let mut t: u64 = 0; for x in v { t = wrapping_add(t, x.take()); } t }",
        false,
    ),
    (
        "fn total(v: ChunkSeq[Item]) -> u64 { let mut t: u64 = 0; for x in v { let y = x; t = wrapping_add(t, 1); } t }",
        false,
    ),
    (
        "fn total(v: ChunkSeq[Item]) -> u64 { let mut t: u64 = 0; for x in v { let n = x.name; t = wrapping_add(t, 1); } t }",
        false,
    ),
    // The body lends the element view `inout`.
    (
        "fn run(v: ChunkSeq[Item]) { for x in v { x.grow(); } }",
        false,
    ),
    // The body writes or moves the iterated sequence (E0301).
    (
        "fn run(inout v: ChunkSeq[Item]) { for x in v { v.clear(); } }",
        false,
    ),
    // A tuple pattern or a linear element needs more than a view.
    (
        "fn total(v: ChunkSeq[(String, u64)]) -> u64 { let mut t: u64 = 0; for (n, s) in v { t = wrapping_add(t, s); } t }",
        false,
    ),
];

const MIN_LENT_CERTIFIED: usize = 5;

#[test]
fn lent_element_for_loops_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (body, valid)) in LENT_SOURCES.iter().enumerate() {
        let source = format!("{LENT_PRELUDE}{body}");
        let name = format!("lent for {i}");
        tally.compare(&name, &source);
        let Some(rows) = rust(&source) else { continue };
        let answer = vesper(&source);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}: {rows:?}");
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
        }
    }
    tally.report("lent element for sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(certified >= MIN_LENT_CERTIFIED, "{certified} certified");
}

/// A linear handle live across builtin calls that have no effect row of
/// their own (sequence and slice methods, integer conversions), as the
/// generated FFI code of `@vesper-std/fs` holds a directory handle: the body
/// goes where `BODY` stands. The flag says whether the program is valid.
const LINEAR_BUILTIN_PREFIX: &str = "linear struct Dir { fd: u64 }
linear effect Sys {
    fn fdopendir(fd: u64) -> Option[Dir];
    fn readdir(inout d: Dir) -> u64;
    fn closedir(sink d: Dir) -> u64;
    fn fill(address: u64, inout dst: Slice[u8]) -> u64;
}
// A frozen `bytes` elsewhere must not make `inout bytes[a..b]` look frozen.
fn other() -> u64 {
    let bytes: ChunkSeq[u8] = ChunkSeq::new[u8]();
    bytes.len()
}
fn tree(fd: u64, in prefix: Slice[u8], inout bytes: ChunkSeq[u8]) -> u64 eff [Sys] {
    let opened = Sys::fdopendir(fd);
    let mut d = match opened {
        Option::Some(d) => d,
        Option::None => return 1,
    };
    let p = Sys::readdir(inout d);
";

const LINEAR_BUILTIN_SUFFIX: &str = "    let _ = Sys::closedir(sink d);
    0
}
";

const LINEAR_BUILTIN_BODIES: &[(&str, bool)] = &[
    ("let t = wrapping_u8(p);", true),
    ("let t = widen_u64(wrapping_u8(p));", true),
    ("let t = prefix.len();", true),
    ("let t = prefix.try_get(0);", true),
    ("bytes.extend(in prefix);", true),
    ("bytes.push(47); let k = bytes.len();", true),
    ("bytes.resize(3, 0); bytes.truncate(1);", true),
    (
        "if prefix.len() > 0 { bytes.extend(in prefix); bytes.push(47); }
    let at = bytes.len();
    let end = wrapping_add(at, p);
    bytes.resize(end, 0);
    let k = wrapping_u8(end);",
        true,
    ),
    (
        "bytes.resize(8, 0); let n = Sys::fill(p, inout bytes[0..8]);",
        true,
    ),
    (
        "let cap = prefix.len(); let mut scratch: ChunkSeq[u8] = ChunkSeq::with_capacity[u8](cap); scratch.push(1);",
        true,
    ),
    // A failing call still discards the handle (E0402): Rust rejects it.
    ("let y = may(p);", false),
    // The handle moved before the builtin call: E0303 or a decline.
    ("let moved = d; let k = bytes.len();", false),
];

const MIN_LINEAR_BUILTIN_CERTIFIED: usize = 10;

#[test]
fn linear_across_builtin_calls_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (body, valid)) in LINEAR_BUILTIN_BODIES.iter().enumerate() {
        let source = format!(
            "copy struct E {{ code: u64 }}
fn may(x: u64) -> u64 eff [Fail[E]] {{
    if x == 0 {{ Fail::raise(E {{ code: 1 }}) }} else {{ x }}
}}
{LINEAR_BUILTIN_PREFIX}    {body}
{LINEAR_BUILTIN_SUFFIX}"
        );
        let name = format!("linear across builtin {i}");
        tally.compare(&name, &source);
        let Some(rows) = rust(&source) else { continue };
        let answer = vesper(&source);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}: {rows:?}");
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
            certified += 1;
        } else {
            assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
        }
    }
    tally.report("linear across builtin sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        certified >= MIN_LINEAR_BUILTIN_CERTIFIED,
        "{certified} certified"
    );
}

/// `for t in ["a", "bc"]` binds a `Str` selected from the literals
/// (`Plan::StaticText`): the body may use it like any `Str` binding.
const STATIC_TEXT_SOURCES: &[(&str, bool)] = &[
    (
        "fn total() -> u64 {
    let mut n: u64 = 0;
    for t in [\"--emit\", \"hir\", \"-o\"] { n = wrapping_add(n, t.len()); }
    n
}",
        true,
    ),
    (
        "fn width(in s: Str) -> u64 { s.len() }
fn nested(k: u64) -> u64 {
    let mut n: u64 = 0;
    for i in 0..k {
        for a in [\"x\", \"yz\"] {
            let copy = a;
            n = wrapping_add(n, wrapping_add(width(copy), i));
        }
    }
    n
}",
        true,
    ),
    (
        "fn first_long() -> u64 {
    let mut n: u64 = 0;
    for a in [\"x\", \"yz\", \"w\"] {
        if a.len() > 1 { break; }
        n = wrapping_add(n, 1);
    }
    n
}",
        true,
    ),
    (
        "fn only() -> u64 {
    let mut n: u64 = 0;
    for a in [\"only\"] { n = wrapping_add(n, a.len()); }
    n
}",
        true,
    ),
    // The loop variable moved twice (Rust rejects it).
    (
        "fn width(sink s: Str) -> u64 { s.len() }
fn twice() -> u64 {
    let mut n: u64 = 0;
    for a in [\"x\", \"yz\"] {
        n = wrapping_add(n, width(a));
        n = wrapping_add(n, width(a));
    }
    n
}",
        false,
    ),
    // A linear value consumed in the loop body repeats (E0312).
    (
        "linear struct Token { n: u64 }
fn take(sink t: Token) -> u64 { t.n }
fn run() -> u64 {
    let t = Token { n: 1 };
    let mut n: u64 = 0;
    for a in [\"x\", \"yz\"] { n = wrapping_add(n, take(t)); }
    n
}",
        false,
    ),
    // Items that are not all literals are not static text.
    (
        "fn pick(in s: String) -> u64 {
    let mut n: u64 = 0;
    for a in [\"x\", s] { n = wrapping_add(n, 1); }
    n
}",
        false,
    ),
];

const MIN_STATIC_TEXT_CERTIFIED: usize = 4;

#[test]
fn static_text_for_loops_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (body, valid)) in STATIC_TEXT_SOURCES.iter().enumerate() {
        let name = format!("static text for {i}");
        tally.compare(&name, body);
        let Some(rows) = rust(body) else { continue };
        let answer = vesper(body);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {body}: {rows:?}");
            assert_eq!(answer, Answer::Declined(CERTIFIED.into()), "{name}: {body}");
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {body}"
            );
        }
    }
    tally.report("static text for sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        certified >= MIN_STATIC_TEXT_CERTIFIED,
        "{certified} certified"
    );
}

#[test]
fn sequence_for_loops_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (body, valid)) in SEQ_FOR_SOURCES.iter().enumerate() {
        let name = format!("seq for {i}");
        tally.compare(&name, body);
        let Some(rows) = rust(body) else { continue };
        let answer = vesper(body);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {body}: {rows:?}");
            assert_eq!(answer, Answer::Declined(CERTIFIED.into()), "{name}: {body}");
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {body}"
            );
        }
    }
    tally.report("sequence for sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(certified >= MIN_SEQ_FOR_CERTIFIED, "{certified} certified");
}

#[test]
fn operations_on_declared_capability_labels_reach_post_checks() {
    let effect = "linear effect Counter { fn next() -> i64; }";
    for body in [
        "fn tick() -> i64 eff [c: Counter] { c.next() }",
        "fn tick() -> i64 eff [a: Counter, b: Counter] { wrapping_add(a.next(), b.next()) }",
    ] {
        let source = format!("{effect}\n{body}");
        assert!(rust(&source).unwrap().is_empty());
        assert_eq!(vesper_fields(&source), Err("post-checks".into()));
    }
    let unhandled = format!(
        "{effect}\nfn tick() -> i64 eff [c: Counter] {{ c.next() }}\nfn bad() -> i64 {{ tick() }}"
    );
    assert!(rust(&unhandled).unwrap().iter().any(|d| d.code == "E0401"));
    assert_eq!(vesper_fields(&unhandled), Err("effects".into()));
    // A capability with other arguments is Rust's E0400 at the call, answered.
    let mismatch = "linear effect Counter[T] { fn get() -> T; }\nfn tick() -> u64 eff [c: Counter[u64]] { c.get() }\nfn bad() -> u64 eff [c: Counter[bool]] { tick() }";
    let rows = rust(mismatch).unwrap();
    assert!(
        rows.iter().all(|d| d.code == "E0400") && !rows.is_empty(),
        "{rows:?}"
    );
    let mut tally = Tally::default();
    tally.compare("labeled capability mismatch", mismatch);
    assert_eq!(tally.matched, 1, "{:#?}", tally.differ);
}

#[test]
fn scalar_handler_state_preserves_linear_obligations() {
    // The copy handle passes the ownership check. Its use as state is a
    // publication for the subsequent region rewind check (E0796).
    let region_state = include_str!("regions/reject_state.ves");
    assert_eq!(vesper_fields(region_state), Err("post-checks".into()));
    let counting = include_str!("fixtures/packages/workspace/geometry/src/counting.ves");
    let initialized = "linear struct Ticket { id: i64 }
        fn spend(sink t: Ticket) -> i64 { let Ticket { id } = t; id }
        linear effect Counter { fn next() -> i64; }
        fn count(sink t: Ticket) -> i64 {
            let value = handle c: Counter state count = spend(sink t) in { c.next() } with {
                return (v, count) => wrapping_add(v, count),
                next(count, resume) => resume(count, 1),
            }; value
        }";
    let owned_result = "linear struct Ticket { id: i64 }
        linear effect Get { fn next() -> Ticket; }
        fn count() -> i64 { handle c: Get state ready = true in { c.next() } with {
            return (t, ready) => { let Ticket { id } = t; if ready { id } else { 0 } },
            next(ready, resume) => resume(Ticket { id: 1 }, ready),
        } }";
    for source in [counting, initialized, owned_result] {
        assert!(rust(source).unwrap().is_empty(), "{source}");
        assert_eq!(vesper_fields(source), Err("post-checks".into()), "{source}");
    }
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (source, code) in [
        (initialized.replace("resume(count, 1)", "count"), "E0302"),
        (
            initialized.replace(
                "resume(count, 1)",
                "wrapping_add(resume(count, 1), resume(count, 2))",
            ),
            "E0303",
        ),
        (
            initialized.replace("}; value", "}; let _ = spend(sink t); value"),
            "E0303",
        ),
        (
            initialized
                .replace(
                    "fn count(sink t: Ticket)",
                    "fn count(sink t: Ticket, inout captured: i64)",
                )
                .replace("wrapping_add(v, count)", "wrapping_add(v, captured)"),
            "E0404",
        ),
        (
            owned_result.replace(
                "(t, ready) => { let Ticket { id } = t; if ready { id } else { 0 } }",
                "(_, ready) => 0",
            ),
            "E0302",
        ),
    ] {
        assert!(
            rust(&source).unwrap().iter().any(|d| d.code == code),
            "{source}"
        );
        // Either declined, or the diagnostics are Rust's exactly.
        tally.compare("scalar handler state", &source);
        assert_ne!(
            vesper_fields(&source),
            Err("post-checks".into()),
            "{source}"
        );
    }
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    let linear_state = "linear struct Ticket { id: i64 }
        linear effect Read { fn next() -> i64; }
        fn count(sink seed: Ticket) -> i64 { handle c: Read state t = seed in { c.next() } with {
            return (value, t) => { let Ticket { id } = t; wrapping_add(value, id) },
            next(t, resume) => resume(1, sink t),
        } }";
    assert!(rust(linear_state).unwrap().is_empty());
    // The state guard follows an owned value into both clauses (#7434).
    assert_eq!(vesper_fields(linear_state), Err(CERTIFIED.into()));
    for (source, code) in [
        (
            linear_state.replace("let Ticket { id } = t; wrapping_add(value, id)", "value"),
            "E0302",
        ),
        (
            linear_state.replace(
                "resume(1, sink t)",
                "{ let Ticket { id } = t; resume(id, sink t) }",
            ),
            "E0303",
        ),
    ] {
        let expected = rust(&source).unwrap();
        assert_eq!(expected.len(), 1);
        assert_eq!(expected[0].code, code);
        assert_eq!(vesper_fields(&source), Ok(hybrid_fields(&expected)));
    }
    // A non-resuming exit can abandon the owner even with valid clauses.
    let abandoned = linear_state
        .replace("i64 { handle", "i64 eff [Fail[i64]] { handle")
        .replace(
            "in { c.next() }",
            "in { if true { Fail[i64]::raise(1) } else { c.next() } }",
        );
    let check_abort = |source: &str, count: usize| {
        let expected = rust(source).unwrap();
        assert_eq!(expected.len(), count, "{source}: {expected:?}");
        assert!(expected.iter().all(|d| d.code == "E0402"), "{expected:?}");
        assert_eq!(
            vesper_fields(source),
            Ok(hybrid_fields(&expected)),
            "{source}"
        );
    };
    check_abort(&abandoned, 1);
    check_abort(
        &abandoned
            .replace("Fail[i64]::raise(1)", "1 / 0")
            .replace("Fail[i64]", "Fail[RuntimeError]"),
        1,
    );
    check_abort(
        &abandoned
            .replace("fn count", "effect Stop { fn halt() -> i64; } fn count")
            .replace("Fail[i64]::raise(1)", "Stop::halt()")
            .replace("eff [Fail[i64]]", "eff [Stop]"),
        1,
    );
    // Compare the complete branded type, including the lexical or generic
    // capability, and the related span of the state initializer.
    let taking = abandoned.replace(
        "let Ticket { id } = t;",
        "let Ticket { id } = r.take(sink t);",
    );
    let local = taking
        .replace("handle c:", "region r { let a = r.ref(seed); handle c:")
        .replace("t = seed in", "t = a in");
    check_abort(&format!("{local} }}"), 1);
    check_abort(
        &taking.replace(
            "fn count(sink seed: Ticket) -> i64 eff [Fail[i64]]",
            "fn count[r: eff](sink seed: RegionRef[r, Ticket]) -> i64 eff [r: Region, Fail[i64]]",
        ),
        1,
    );
    // The state row precedes live locals at the same checkpoint.
    let with_local = abandoned
        .replace("sink seed: Ticket", "sink seed: Ticket, sink other: Ticket")
        .replace("handle c", "let val = handle c");
    let body = with_local.strip_suffix("} }").unwrap();
    check_abort(
        &format!("{body}}}; let Ticket {{ id }} = other; wrapping_add(val, id) }}"),
        2,
    );

    // Two state guards at the request, then just the outer one at resume.
    let nested = "linear struct Ticket { id: i64 }
        linear struct Stamp { id: i64 }
        linear effect Read { fn next() -> i64; }
        fn count(sink seed: Ticket, sink other: Stamp) -> i64 eff [Fail[i64]] {
            handle c: Read state t = seed in {
                handle d: Read state t = other in {
                    if true { Fail[i64]::raise(1) } else { d.next() }
                } with {
                    return (value, t) => { let Stamp { id } = t; wrapping_add(value, id) },
                    next(t, resume) => resume(1, sink t),
                }
            } with {
                return (value, t) => { let Ticket { id } = t; wrapping_add(value, id) },
                next(t, resume) => resume(1, sink t),
            }
        }";
    check_abort(nested, 3);
    let caught = linear_state.replace(
        "in { c.next() }",
        "in { handle Fail[i64] in {
            if true { Fail[i64]::raise(1) } else { c.next() }
        } with { return v => v, raise(e, _k) => e, } }",
    );
    assert!(rust(&caught).unwrap().is_empty());
    assert_eq!(vesper_fields(&caught), Err(CERTIFIED.into()));
}

/// A Rust-rejected source: Vesper declines with `reason` or answers with
/// Rust's diagnostics exactly (never `post-checks`).
fn assert_rejected_exactly_or_declined(source: &str, reason: &str) {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    tally.compare("rejected source", source);
    assert_eq!(tally.unparsed, 0, "{source}");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    if let Err(declined) = vesper_fields(source) {
        assert_eq!(declined, reason, "{source}");
    }
}

#[test]
fn ownership_respects_each_checked_functions_mode_bounds() {
    let option_methods = "fn read(values: Option[u8]) -> u8 {
        values.unwrap_or(0)
    }";
    let copy = "fn discard_copy[T: mod copy](sink value: Option[T]) {
        match value { Option::Some(_) => (), Option::None => () }
    }";
    let linear = "fn discard_linear[T: mod linear](sink value: Option[T]) {
        match value { Option::Some(_) => (), Option::None => () }
    }";
    let affine = "fn discard_affine[T: mod affine](sink value: T) {}
        fn use_twice[T: mod affine](sink value: T) {
            discard_affine[T](sink value);
            discard_affine[T](sink value);
        }";
    for source in [option_methods, copy] {
        assert!(rust(source).unwrap().is_empty(), "{source}");
        assert_eq!(vesper_fields(source), Err("post-checks".into()), "{source}");
    }
    for (source, code, reason) in [
        (format!("{copy}\n{linear}"), "E0302", "ownership-linear"),
        (format!("{linear}\n{copy}"), "E0302", "ownership-linear"),
        (affine.into(), "E0303", "ownership-move"),
    ] {
        assert!(
            rust(&source).unwrap().iter().any(|d| d.code == code),
            "{source}"
        );
        assert_rejected_exactly_or_declined(&source, reason);
    }
}

#[test]
fn stateful_handler_captures_only_proven_scalar_copies() {
    let local = "linear effect Counter { fn next() -> i64; }
        fn count() -> i64 {
            let step: i64 = 3;
            handle c: Counter state n = 5 in { c.next() } with {
                return (value, n) => wrapping_add(value, n),
                next(n, resume) => resume(n, wrapping_add(n, step)),
            }
        }";
    let parameter = |pass: &str| {
        local
            .replace("fn count()", &format!("fn count({pass} step: i64)"))
            .replace("let step: i64 = 3;", "")
    };
    for source in [local.to_owned(), parameter("in"), parameter("sink")] {
        assert!(rust(&source).unwrap().is_empty(), "{source}");
        assert_eq!(
            vesper_fields(&source),
            Err("post-checks".into()),
            "{source}"
        );
    }
    let affine = format!(
        "affine struct Cell {{ n: i64 }}\n{}",
        local
            .replace("let step: i64 = 3;", "let step = Cell { n: 3 };")
            .replace("wrapping_add(n, step)", "wrapping_add(n, step.n)")
    );
    for source in [parameter("inout"), affine] {
        assert!(rust(&source).unwrap().iter().any(|d| d.code == "E0404"));
        assert_eq!(
            vesper_fields(&source),
            Err("ownership-linear".into()),
            "{source}"
        );
    }
}

#[test]
fn ownership_allows_a_scalar_read_from_a_sibling_record_field() {
    let fields = "struct Args { values: ChunkSeq[u8], ends: ChunkSeq[u64] }";
    let disjoint = format!(
        "{fields} fn append_end(inout args: Args) {{ args.ends.push(args.values.len()); }}"
    );
    assert!(rust(&disjoint).unwrap().is_empty());
    assert_eq!(vesper_fields(&disjoint), Err("post-checks".into()));

    let overlap = format!(
        "{fields} fn append_end(inout args: Args) {{ args.ends.extend(in args.ends.as_slice()); }}"
    );
    let rows = rust(&overlap).unwrap();
    assert!(rows.iter().any(|d| d.code == "E0301"));
    assert_eq!(vesper_fields(&overlap), Ok(hybrid_fields(&rows)));
}

#[test]
fn ownership_uses_the_resolved_loan_of_whole_sequence_views() {
    let args = "struct Args { ends: ChunkSeq[u64] }";
    let shared = format!(
        "{args}
         fn read(in ends: Slice[u64], in other: Slice[u64]) -> u64 {{ ends.len() }}
         fn good(in a: Args) -> u64 {{ read(in a.ends.as_slice(), in a.ends.as_slice()) }}"
    );
    let write = format!("{args} fn write(inout ends: Slice[u64]) {{}}");
    let mutable =
        format!("{write} fn good(inout a: Args) {{ write(inout a.ends.as_slice_mut()); }}");
    for good in [shared, mutable] {
        assert!(rust(&good).unwrap().is_empty(), "{good}");
        assert_eq!(vesper_fields(&good), Err("post-checks".into()), "{good}");
    }

    for method in ["as_slice", "as_slice_mut"] {
        let bad = format!("{write} fn bad(in a: Args) {{ write(inout a.ends.{method}()); }}");
        assert!(rust(&bad).unwrap().iter().any(|d| d.code == "E0307"));
        assert_eq!(vesper_fields(&bad), Err("ownership-shared".into()), "{bad}");
    }

    let overlap = format!(
        "{args}
         fn combine(in first: Slice[u64], inout second: Slice[u64]) {{}}
         fn bad(inout a: Args) {{ combine(in a.ends.as_slice(), inout a.ends.as_slice_mut()); }}"
    );
    assert!(rust(&overlap).unwrap().iter().any(|d| d.code == "E0301"));
    assert_eq!(vesper_fields(&overlap), Err("ownership-call".into()));
}

#[test]
fn ownership_keeps_bound_str_byte_views_read_only_and_in_scope() {
    let read = "fn count(in bytes: Slice[u8]) -> u64 { bytes.len() }";
    let good = format!(
        "{read}
         fn view(in s: Str, lo: u64) -> u64 {{
             let bytes = s.as_bytes();
             let tail = bytes[lo..bytes.len()];
             wrapping_add(count(in tail), count(in bytes[lo..bytes.len()]))
         }}"
    );
    assert!(rust(&good).unwrap().is_empty());
    assert_eq!(vesper_fields(&good), Err("post-checks".into()));

    let direct = format!("{read} fn view(in s: Str) -> u64 {{ count(in s.as_bytes()) }}");
    assert!(rust(&direct).unwrap().is_empty());
    assert_eq!(vesper_fields(&direct), Err("post-checks".into()));

    let escaped = "fn view(in s: Str) -> Slice[u8] {
        let bytes = s.as_bytes();
        let tail = bytes[0..bytes.len()];
        tail
    }";
    let capture = format!(
        "{read}
         fn view(in s: Str) -> fn() -> u64 {{
             let bytes = s.as_bytes();
             || count(in bytes)
         }}"
    );
    let overlap = "fn both(in a: Slice[u8], inout b: Slice[u8]) {}
        fn view(in s: Str) {
            let bytes = s.as_bytes();
            both(in bytes, inout bytes[0..bytes.len()]);
        }";
    for (bad, code) in [(escaped, "E0305"), (&capture, "E0310"), (overlap, "E0301")] {
        assert!(rust(bad).unwrap().iter().any(|d| d.code == code), "{bad}");
        assert_eq!(vesper_fields(bad), Err("skipped-function".into()), "{bad}");
    }

    let mutable = good.replace("let bytes", "let mut bytes");
    assert!(rust(&mutable).unwrap().iter().any(|d| d.code == "E1531"));
    assert!(vesper_fields(&mutable).is_err());
}

#[test]
fn checked_byte_index_is_a_shared_copy_read() {
    for read in ["bytes[? 1]", "bytes.try_get(1)"] {
        let source = format!(
            "fn check(in bytes: Slice[u8]) -> bool {{
                let Option::Some(high) = {read} else {{ return false; }};
                high == 255u8
             }}
             fn main() -> u64 {{ 0 }}"
        );
        assert!(rust(&source).unwrap().is_empty());
        assert_eq!(vesper_fields(&source), Err(CERTIFIED.into()), "{read}");
    }
    // A confirmed mutation of a shared sequence answers Rust's E0307 row.
    let shared = "fn bad(in bytes: ChunkSeq[u8]) { bytes.try_set(0, 1u8); } fn main() -> u64 { 0 }";
    let rows = rust(shared).unwrap();
    assert!(rows.iter().any(|d| d.code == "E0307"));
    assert_eq!(vesper_fields(shared), Ok(hybrid_fields(&rows)), "{shared}");
}

#[test]
fn ownership_recognizes_shared_view_operands_of_sequence_builtins() {
    let header = "fn banner(in arch: Str) -> ChunkSeq[u8] {
        let mut text = ChunkSeq::new[u8]();";
    let direct = format!("{header} text.extend(in arch.as_bytes()); text }}");
    let bound = format!(
        "{header} let bytes = arch.as_bytes(); text.extend(in bytes[0..bytes.len()]); text }}"
    );
    for good in [direct, bound] {
        assert!(rust(&good).unwrap().is_empty(), "{good}");
        assert_eq!(vesper_fields(&good), Err("post-checks".into()), "{good}");
    }

    // `s.extend(s)`: core typing's E0301 row is Rust's whole answer.
    let extend_self = "fn bad(inout text: ChunkSeq[u8]) { text.extend(in text.as_slice()); }";
    let rows = rust(extend_self).unwrap();
    assert!(rows.iter().any(|d| d.code == "E0301"), "{extend_self}");
    assert_eq!(
        vesper_fields(extend_self),
        Ok(hybrid_fields(&rows)),
        "{extend_self}"
    );

    // The write is to `text`, not to the shared view of `arch`. Ownership
    // answers it with an E0307 row, after which the chain cannot run the
    // world checks of a source that names `Str`, so it declines.
    let shared = "fn bad(in text: ChunkSeq[u8], in arch: Str) { text.extend(in arch.as_bytes()); }";
    assert!(
        rust(shared).unwrap().iter().any(|d| d.code == "E0307"),
        "{shared}"
    );
    assert_eq!(vesper_fields(shared), Err("str-slice".into()), "{shared}");
}

#[test]
fn frozen_binding_guard_respects_resolved_mutable_places() {
    let sources = [
        (
            "fn observe() -> u64 { let count: u64 = 5; count }
             fn acc() -> u64 {
                 let mut count: u64 = 0;
                 count = wrapping_add(count, 1);
                 count
             }",
            "let mut count: u64 = 0",
            "let count: u64 = 0",
        ),
        (
            "fn change(inout count: u64) { count = wrapping_add(count, 1); }
             fn observe() -> u64 {
                 let count: u64 = 2;
                 let inner = { let mut count: u64 = 1; change(inout count); count };
                 count
             }",
            "let mut count: u64 = 1",
            "let count: u64 = 1",
        ),
        (
            "struct Counter { n: u64 }
             impl Counter {
                 fn bump(inout self) { self.n = wrapping_add(self.n, 1); }
             }
             fn observe() -> u64 { let tally = Counter { n: 5 }; tally.n }
             fn acc() -> u64 { let mut tally = Counter { n: 0 }; tally.bump(); tally.n }",
            "let mut tally",
            "let tally",
        ),
    ];
    for (good, mutable, frozen) in sources {
        assert!(rust(good).unwrap().is_empty(), "{good}");
        assert_eq!(vesper_fields(good), Err("post-checks".into()), "{good}");
        let bad = good.replace(mutable, frozen);
        assert!(rust(&bad).unwrap().iter().any(|d| d.code == "E0313"));
        assert_rejected_exactly_or_declined(&bad, "frozen-binding");
    }
}

#[test]
fn frozen_binding_guard_respects_resolved_numeric_intrinsics() {
    for source in [
        "fn read() -> u32 { let byte: u8 = 5; widen_u32(byte) }",
        "fn read() -> u64 {
            let word: u64 = 5;
            let shift: u64 = 1;
            rotate_left(word, shift)
        }",
    ] {
        assert!(rust(source).unwrap().is_empty());
        assert_eq!(vesper_fields(source), Err("post-checks".into()));
    }

    let shadowed = "fn widen_u32(inout byte: u8) -> u32 { byte = 5; 32 }
        fn read() -> u32 { let byte: u8 = 5; widen_u32(inout byte) }";
    let local = "fn mutate(inout byte: u8) -> u32 { byte = 5; 32 }
        fn read() -> u32 {
            let mut widen_u32 = mutate;
            let byte: u8 = 5;
            widen_u32(byte)
        }";
    for source in [shadowed, local] {
        assert!(rust(source).unwrap().iter().any(|d| d.code == "E0313"));
        assert_rejected_exactly_or_declined(source, "frozen-binding");
    }
}

#[test]
fn frozen_binding_guard_respects_owned_constructor_operands() {
    let declarations = "struct Payload { bytes: ChunkSeq[u8] }
        enum Packet { Value(Payload) }";
    let binding = "let payload = Payload { bytes: ChunkSeq::new[u8]() };";
    let good =
        format!("{declarations} fn packet() -> Packet {{ {binding} Packet::Value(payload) }}");
    assert!(rust(&good).unwrap().is_empty());
    assert_eq!(vesper_fields(&good), Err("post-checks".into()));

    let reused = format!(
        "{declarations} fn packet() -> u64 {{
            {binding} let packet = Packet::Value(payload); payload.bytes.len()
        }}"
    );
    // The use is a place of the moved binding: the row names `payload.bytes`.
    let rows = rust(&reused).unwrap();
    assert!(rows.iter().any(|d| d.code == "E0303"));
    assert_eq!(vesper(&reused), Answer::Rows(rows_of(&rows)));
}

#[test]
fn ownership_recognizes_terminal_returns_of_affine_values() {
    let source = "struct Args { values: ChunkSeq[u8] }
        fn discard(sink value: Args) {}
        fn choose(sink value: Args, limit: u64) -> Args {
            for i in 0..limit {
                if i == 0 { return value; }
            }
            value
        }";
    assert!(rust(source).unwrap().is_empty());
    assert_eq!(vesper_fields(source), Err("post-checks".into()));

    for (bad, code) in [
        (
            source.replace("return value;", "discard(sink value);"),
            "E0312",
        ),
        (
            source.replace("    for i", "    discard(sink value);\n    for i"),
            "E0303",
        ),
        (
            source.replace("choose(sink value", "choose(in value"),
            "E0305",
        ),
    ] {
        assert!(rust(&bad).unwrap().iter().any(|d| d.code == code), "{bad}");
        assert_eq!(vesper_fields(&bad), Err("ownership-move".into()), "{bad}");
    }
}

#[test]
fn ownership_follows_disjoint_sink_arguments_in_returned_calls() {
    let source = "struct Args { values: ChunkSeq[u8] }
        fn consume(sink value: Args) {}
        fn choose(sink value: Args, limit: u64) {
            for i in 0..limit {
                if i == 0 { return consume(sink value); }
            }
            consume(sink value);
        }";
    assert!(rust(source).unwrap().is_empty());
    assert_eq!(vesper_fields(source), Err("post-checks".into()));

    let prior_move = source.replace("for i", "consume(sink value);\n            for i");
    assert!(rust(&prior_move).unwrap().iter().any(|d| d.code == "E0303"));
    assert_rejected_exactly_or_declined(&prior_move, "ownership-move");

    for (params, args) in [
        ("sink first: Args, in second: Args", "sink value, in value"),
        ("in first: Args, sink second: Args", "in value, sink value"),
    ] {
        let bad = format!(
            "struct Args {{ values: ChunkSeq[u8] }}
             fn consume({params}) {{}}
             fn choose(sink value: Args) {{ return consume({args}); }}"
        );
        assert!(rust(&bad).unwrap().iter().any(|d| d.code == "E0301"));
        assert_rejected_exactly_or_declined(&bad, "ownership-move");
    }
}

#[test]
fn ownership_follows_unique_affine_fields_in_returned_records() {
    let source = "struct Args { values: ChunkSeq[u8] }
        struct Parsed { value: Args, flag: bool }
        fn choose(sink value: Args, limit: u64) -> Parsed {
            for i in 0..limit {
                if i == 0 { return Parsed { value: value, flag: true }; }
            }
            Parsed { value: value, flag: false }
        }";
    assert!(rust(source).unwrap().is_empty());
    assert_eq!(vesper_fields(source), Err("post-checks".into()));

    let overlap = "struct Args { values: ChunkSeq[u8] }
        struct Parsed { first: Args, second: Args }
        fn choose(sink value: Args) -> Parsed {
            return Parsed { first: value, second: value };
        }";
    let borrowed = source.replace("choose(sink value", "choose(in value");
    let incomplete = source.replace("value: value, flag: true", "value: value");
    for (bad, code) in [
        (overlap, "E0303"),
        (&borrowed, "E0305"),
        (&incomplete, "E0204"),
    ] {
        assert!(rust(bad).unwrap().iter().any(|d| d.code == code), "{bad}");
        assert_rejected_exactly_or_declined(bad, "ownership-move");
    }
}

/// Sources where an `ok` once held fewer diagnostics than Rust's, or a
/// different message: each must match Rust or decline in both entries.
const REVIEW_SOURCES: &[&str] = &[
    "fn bad(in x: T) -> u64 { true }",
    "enum O[T] { S(T) } fn bad(in x: T) -> u64 { true }",
    "fn bad(in x: Option[T]) -> u64 { true }",
    "fn bad(in x: u64[bool]) -> u64 { true }",
    "fn bad(in x: bool[u64]) -> u64 { true }",
    "fn bad() -> u64 eff [Ghost] { true }",
    "effect G[T] { fn g() -> u64; } fn bad() -> u64 eff [G] { true }",
    "fn bad() -> u64 eff [Fail[u64] | e] { true }",
    "fn bad(a: u64, b: u64) -> bool { a / b }",
    "fn bad(a: u64, b: u64) -> bool { a + b }",
    "linear struct L {} fn bad(sink x: L) -> u64 { true }",
    "struct A { v: u64 } fn bad(in x: A) -> u64 { let y = x; true }",
    "fn bad(f: fn(u64) -> u64) -> u64 { f() }",
];

#[test]
fn review_sources_match_or_decline() {
    let mut tally = Tally::default();
    for (i, source) in REVIEW_SOURCES.iter().enumerate() {
        tally.compare(&format!("review {i}"), source);
    }
    tally.report("review sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// Linear bodies (E0302, E0309, E0402 and the moves around them), each
/// checked with an erroneous function added. These break a linear rule
/// core typing does not write, so each must decline.
const LINEAR_REJECTED: &[&str] = &[
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f() -> u64 { let x = L {}; 0 }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f(c: bool) -> u64 { let x = L {}; if c { eat(x); } 0 }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn g() -> u64 eff [Fail[u64]] { Fail::raise(1) } fn f() -> u64 eff [Fail[u64]] { let x = L {}; let n = g(); eat(x); n }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f() -> u64 { let x = L {}; let x = L {}; eat(x); 0 }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f() -> u64 { let _ = L {}; 0 }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f() -> u64 { L {}; 0 }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f() { let x = L {}; loop { eat(x); } }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f(sink t: L) -> u64 { 0 }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f(x: L) { eat(x) }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn peek(x: L) -> u64 { 0 } fn f() -> u64 { peek(L {}) }",
    "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { Ask::ask() } with { return x => x, ask(k) => 0, } }",
    "linear struct L {} impl L { fn done(sink self) { let L {} = self; } } fn f() { let x = L {}; x.done(); x.done(); }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f(c: bool) -> u64 { let x = L {}; if c { return 1; } eat(x); 0 }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f(c: bool) -> u64 { let x = L {}; match c { true => { eat(x); 1 }, false => 0 } }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f() -> u64 { let x = L {}; let y = x; eat(x); 0 }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn two(sink a: L, b: L) { eat(a) } fn f() { let x = L {}; two(x, x) }",
    "linear struct L { v: u64 } fn f() -> u64 { let x = L { v: 1 }; x.v }",
    "linear effect Ask { fn ask() -> i64; } linear struct L {} fn main() -> i64 { handle Ask in { Ask::ask() } with { return x => { let t = L {}; x }, ask(k) => k(1), } }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn g() -> u64 eff [Fail[u64]] { Fail::raise(1) } fn f() -> u64 { let x = L {}; handle Fail[u64] in { let n = g(); eat(x); n } with { return v => v, raise(e, k) => 0, } }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } linear enum T { A(L), B } fn f(sink t: T) -> u64 { match t { T::A(l) => 0, T::B => 1 } }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f(sink x: L) -> u64 { let t = (x, 1); let (_, b) = t; b }",
    "linear effect Ask { fn ask() -> i64; } linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f() -> i64 { let x = L {}; handle Ask in { return 1; } with { return v => v, ask(k) => k(1), } }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f() -> u64 { region r(64) { let b = r.box(L {}); 0 } }",
];

/// Linear bodies that keep every rule: each must match Rust or decline.
const LINEAR_ACCEPTED: &[&str] = &[
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f() -> u64 { let x = L {}; let n = 1 + 2; eat(x); n }",
    "linear struct L { v: u64 } fn f(sink x: L) -> u64 { let L { v } = x; v }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn mk() -> L { L {} } fn f() { eat(mk()) }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f(c: bool) { let x = L {}; if c { eat(x) } else { eat(x) } }",
    "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { Ask::ask() } with { return x => x, ask(k) => { let a = k(1); a }, } }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } linear enum T { A(L), B } fn f(sink t: T) -> u64 { match t { T::A(l) => { eat(l); 0 }, T::B => 1 } }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f(c: bool) -> u64 { let x = L {}; let y = L {}; if c { eat(x); eat(y) } else { eat(y); eat(x) } 0 }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f(sink x: L, c: bool) -> u64 { if c { eat(x); return 1; } eat(x); 0 }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f(sink x: L) -> u64 { let t = (x, 1); let (a, b) = t; eat(a); b }",
    "linear effect Ask { fn ask() -> i64; } linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f() -> i64 { let x = L {}; handle Ask in { eat(x); return 1; } with { return v => v, ask(k) => k(1), } }",
    "fn g() -> u64 eff [Fail[u64]] { Fail::raise(1) } fn f() -> u64 { handle Fail[u64] in { g() } with { return v => v, raise(e, _) => 0, } }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f() -> u64 { let x = L {}; let c = |n: u64| n; eat(x); c(1) }",
    "linear struct L {} fn eat(sink x: L) { let L {} = x; } fn f() -> u64 { let x = L {}; loop { eat(x); break; } 0 }",
    "fn f() -> u64 { region r(64) { let b = r.box(5); r.get(b) } }",
];

/// How many of `LINEAR_REJECTED` match Rust's rows exactly.
const LINEAR_REJECTED_MATCHED: usize = 5;

/// How many of `LINEAR_ACCEPTED` the linear proof follows to a match.
const LINEAR_MIN_MATCHED: usize = 11;

#[test]
fn linear_sources_match_or_decline() {
    let mutant = "fn mutant_bool() -> u64 { true }";
    let mut rejected = Tally::default();
    for (i, source) in LINEAR_REJECTED.iter().enumerate() {
        rejected.compare(&format!("rejected {i}"), &format!("{source}\n{mutant}\n"));
    }
    rejected.report("linear rule broken");
    assert_eq!(rejected.unparsed, 0);
    assert!(rejected.differ.is_empty(), "{:#?}", rejected.differ);
    // Sources whose rows are core typing's own (the lent linear temporary)
    // or moved uses placed among them answer; the rest decline.
    assert_eq!(rejected.matched, LINEAR_REJECTED_MATCHED);
    let mut accepted = Tally::default();
    for (i, source) in LINEAR_ACCEPTED.iter().enumerate() {
        accepted.compare(&format!("accepted {i}"), &format!("{source}\n{mutant}\n"));
    }
    accepted.report("linear rules kept");
    assert_eq!(accepted.unparsed, 0);
    assert!(accepted.differ.is_empty(), "{:#?}", accepted.differ);
    assert!(
        accepted.matched >= LINEAR_MIN_MATCHED,
        "{} match",
        accepted.matched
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

/// Programs around a handler clause's continuation, whose effectful function
/// type core typing makes itself: calling it (the rule `Checker::handle`
/// checks) must match Rust, and every other use must match Rust or decline.
const CONTINUATION_SOURCES: &[&str] = &[
    "fn main() -> i64 { handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { let a = -9223372036854775807 - 1; let b = -1; a / b } with { return v => v, raise(e, _) => -2, } } with { return v => v, raise(e, _) => -1, } }",
    "fn main() -> i64 { handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { let a = -9223372036854775807 - 1; let b = -1; a / b } with { return v => v, raise(e, r) => -2, } } with { return v => v, raise(e, r) => -1, } }",
    "fn main() -> i64 { handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { let a = -9223372036854775807 - 1; let b = -1; a / b } with { return v => v, raise(e, r) => { let j = r; -2 }, } } with { return v => v, raise(e, r) => -1, } }",
    "fn main() -> i64 { handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { let a = -9223372036854775807 - 1; let b = -1; a / b } with { return v => v, raise(e, r) => { let t = (r, 1); -2 }, } } with { return v => v, raise(e, r) => -1, } }",
    "fn take(f: fn(i64) -> i64) -> i64 { 0 } fn main() -> i64 { handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { let a = -9223372036854775807 - 1; let b = -1; a / b } with { return v => v, raise(e, r) => take(r), } } with { return v => v, raise(e, r) => -1, } }",
    "fn main() -> i64 { handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { let a = -9223372036854775807 - 1; let b = -1; a / b } with { return v => v, raise(e, r) => { let c = |n: i64| r(n); -2 }, } } with { return v => v, raise(e, r) => -1, } }",
    "fn main() -> i64 { handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { let a = -9223372036854775807 - 1; let b = -1; a / b } with { return v => v, raise(e, r) => { let f = if true { r } else { r }; -2 }, } } with { return v => v, raise(e, r) => -1, } }",
    "fn main() -> i64 { handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { let a = -9223372036854775807 - 1; let b = -1; a / b } with { return v => v, raise(e, r) => r(1), } } with { return v => v, raise(e, r) => -1, } }",
    "fn main() -> i64 { handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { let a = -9223372036854775807 - 1; let b = -1; a / b } with { return v => v, raise(e, r) => { let j = r; j(1) }, } } with { return v => v, raise(e, r) => -1, } }",
];

#[test]
fn continuation_uses_match_or_decline() {
    let mut tally = Tally::default();
    for (i, source) in CONTINUATION_SOURCES.iter().enumerate() {
        tally.compare(&format!("continuation {i}"), source);
    }
    tally.report("continuation sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// What the chain answers for a clean world, up to the post-checks.
const CERTIFIED: &str = "post-checks";

/// Programs that call function values, join them, and pass them on, each with
/// whether Rust accepts it: the accepted ones the chain must certify (their
/// requirements are followed to a clean answer), and the rejected ones it
/// must not certify: the function value rules of `Checker::apply` (E0401 on
/// the value's effects and on a parameter's closed row, E0403 on a captured
/// capability) decline, and the rest answer Rust's diagnostics.
const FUNCTION_VALUE_SOURCES: &[(&str, bool)] = &[
    // Calling a parameter whose row the function declares.
    (
        "fn run(sink f: fn() -> i64 eff [Fail[i64]]) -> i64 eff [Fail[i64]] { f() }",
        true,
    ),
    (
        "fn run(sink f: fn() -> i64 eff [Fail[i64]]) -> i64 { f() }",
        false,
    ),
    // A named function and a closure called under a handler.
    (
        "fn e() -> i64 eff [Fail[i64]] { 1 } fn main() -> i64 { handle Fail[i64] in { let h = e; h() } with { return v => v, raise(x, k) => x, } }",
        true,
    ),
    (
        "fn e() -> i64 eff [Fail[i64]] { 1 } fn main() -> i64 { let h = e; h() }",
        false,
    ),
    (
        "fn main() -> i64 { let c = |x: i64| -> i64 eff [Fail[i64]] { x }; c(1) }",
        false,
    ),
    // A function value returned and then called.
    (
        "fn e() -> i64 eff [Fail[i64]] { 1 } fn pick() -> fn() -> i64 eff [Fail[i64]] { e } fn main() -> i64 { handle Fail[i64] in { let g = pick(); g() } with { return v => v, raise(x, k) => x, } }",
        true,
    ),
    (
        "fn e() -> i64 eff [Fail[i64]] { 1 } fn pick() -> fn() -> i64 eff [Fail[i64]] { e } fn main() -> i64 { let g = pick(); g() }",
        false,
    ),
    // Joins of function values with different rows.
    (
        "fn e() eff [Fail[i64]] {} fn p() {} fn good(b: bool) eff [Fail[i64]] { let h = if b { p } else { e }; h(); }",
        true,
    ),
    (
        "fn e() eff [Fail[i64]] {} fn p() {} fn bad(b: bool) { let h = if b { p } else { e }; h(); }",
        false,
    ),
    (
        "fn e() eff [Fail[i64]] {} fn p() {} fn bad(b: bool) { let h = if b { e } else { p }; h(); }",
        false,
    ),
    // Arguments against a parameter's closed row.
    (
        "fn p() {} fn accept(sink f: fn() eff [Fail[i64]]) {} fn main() { accept(p); }",
        true,
    ),
    (
        "fn e() eff [Fail[i64]] {} fn accept(sink f: fn()) {} fn main() { accept(e); }",
        false,
    ),
    (
        "fn e() eff [Fail[i64]] {} fn accept(sink f: fn() eff [Fail[bool]]) {} fn main() { accept(e); }",
        false,
    ),
    // One E0401 for each effect the parameter's closed row lacks.
    (
        "fn e() eff [Fail[i64], Fail[bool]] {} fn accept(sink f: fn()) {} fn main() { accept(e); }",
        false,
    ),
    // A captured capability passed to a callee that does or does not take it.
    (
        "fn accept(sink f: fn() eff [Fail[i64]]) eff [Fail[i64]] { f() } fn good(sink f: fn() eff [Fail[i64]]) eff [Fail[i64]] { accept(sink f); }",
        true,
    ),
    (
        "fn accept(sink f: fn() eff [Fail[i64]]) {} fn bad(sink f: fn() eff [Fail[i64]]) eff [Fail[i64]] { accept(sink f); }",
        false,
    ),
    // Closures passed on and composed.
    (
        "fn apply(sink f: fn(i64) -> i64 eff [Fail[ArithOverflow]], x: i64) -> i64 eff [Fail[ArithOverflow]] { f(x) } fn main() -> i64 { handle Fail[ArithOverflow] in { apply(|v| v + 1, 2) } with { return v => v, raise(e, k) => 0, } }",
        true,
    ),
    (
        "fn apply(sink f: fn(i64) -> i64 eff [Fail[ArithOverflow]], x: i64) -> i64 { 0 } fn main() -> i64 { apply(|v| v + 1, 2) }",
        true,
    ),
];

#[test]
fn function_value_requirements_certify_or_decline() {
    let mut tally = Tally::default();
    for (i, (source, accepted)) in FUNCTION_VALUE_SOURCES.iter().enumerate() {
        let name = format!("function value {i}");
        tally.compare(&name, source);
        let rows = rust(source).expect(source);
        assert_eq!(rows.is_empty(), *accepted, "{name}: {rows:?}");
        let answer = vesper(source);
        let certified = answer == Answer::Declined(CERTIFIED.into());
        assert_eq!(certified, *accepted, "{name}: {source}: {answer:?}");
    }
    tally.report("function value sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// Programs that keep a handler clause's continuation in a binding or a
/// tuple and call it from there, as Rust accepts them: the chain follows the
/// function value to a clean answer (`post-checks`).
const CONTINUATION_ALIASES: &[&str] = &[
    "fn main() -> i64 { handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { let a = -9223372036854775807 - 1; let b = -1; a / b } with { return v => v, raise(e, r) => { let j = r; -2 }, } } with { return v => v, raise(e, r) => -1, } }",
    "fn main() -> i64 { handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { let a = -9223372036854775807 - 1; let b = -1; a / b } with { return v => v, raise(e, r) => { let t = (r, 1); -2 }, } } with { return v => v, raise(e, r) => -1, } }",
    "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { Ask::ask() } with { return x => x, ask(k) => { let j = k; j(7) }, } }",
    "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { Ask::ask() } with { return x => x, ask(k) => { let j = k; let m = j; m(7) }, } }",
    "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { Ask::ask() } with { return x => x, ask(k) => { let t = (k, 1); let (a, b) = t; a(7) }, } }",
];

#[test]
fn continuation_aliases_certify() {
    let mut tally = Tally::default();
    for (i, source) in CONTINUATION_ALIASES.iter().enumerate() {
        let name = format!("continuation alias {i}");
        tally.compare(&name, source);
        let rows = rust(source).expect(source);
        assert!(rows.is_empty(), "{name}: {rows:?}");
        assert_eq!(
            vesper(source),
            Answer::Declined(CERTIFIED.into()),
            "{name}: {source}"
        );
    }
    tally.report("continuation alias sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// The marker of a source that declares a generator.
const GENERATOR_KEYWORD: &str = "gen fn";
/// A suspension, whose item the mutant replaces.
const GENERATOR_YIELD: &str = "yield ";
/// Limits the generator test to the files whose path contains this text.
const GENERATOR_ONLY: &str = "GENERATOR_SOURCES_ONLY";

/// The generator fixtures the chain certifies (a clean answer up to the
/// post-checks) rather than declines; a fixture that stops certifying fails
/// the test.
const CERTIFIED_GENERATORS: &[&str] = &[
    "failing_generator",
    "generator_division",
    "generator_integer_casts",
    "generator_narrowing",
    "generator_negation",
    "generator_overflow",
    "generator_saturating_casts",
];

/// Programs that declare generators, clean or failing: the Vesper chain
/// types the deferred shells, lowers them and checks the lowered module
/// (#5756), or declines the program.
#[test]
fn generator_sources_match_or_decline() {
    let _quiet = quiet_panics();
    let only = std::env::var(GENERATOR_ONLY).unwrap_or_default();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut mutants = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (name, source) in single_files() {
        if !source.contains(GENERATOR_KEYWORD) || !name.contains(&only) {
            continue;
        }
        let answer = std::panic::catch_unwind(|| vesper(&source));
        eprintln!("{name}: {answer:?}");
        if CERTIFIED_GENERATORS
            .iter()
            .any(|fixture| name.ends_with(&format!("{fixture}.ves")))
        {
            assert_eq!(
                answer.ok(),
                Some(Answer::Declined(CERTIFIED.into())),
                "{name} must stay certified"
            );
        }
        tally.compare(&name, &source);
        // Erroneous functions appended, and a wrong item type yielded.
        for mutant in MUTANTS {
            mutants.compare(
                &format!("{name} + {mutant}"),
                &format!("{source}\n{mutant}\n"),
            );
        }
        if let Some(at) = source.find(GENERATOR_YIELD) {
            let rest = &source[at + GENERATOR_YIELD.len()..];
            if let Some(end) = rest.find(';') {
                let mutated = format!("{}{}false{}", &source[..at], GENERATOR_YIELD, &rest[end..]);
                mutants.compare(&format!("{name} with a wrong yield"), &mutated);
            }
        }
    }
    tally.report("generator sources");
    mutants.report("generator sources with an erroneous function");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(mutants.differ.is_empty(), "{:#?}", mutants.differ);
}

/// Calls whose callee row has an effect with arguments the caller's row
/// declares differently, each with whether Rust accepts it. A request with
/// function-typed arguments resolves to the innermost capability of its
/// effect, whose arguments must be compatible with the request's (a `copy`
/// function where a `linear` one is declared, not the reverse); a request
/// with closed arguments prefers the innermost capability with exactly them.
/// The accepted ones the chain must certify, and the rejected ones it must
/// answer with Rust's E0400 row at the call.
const EFFECT_ARGUMENT_SOURCES: &[(&str, bool)] = &[
    (
        "fn effectful() eff [Fail[fn @copy()]] {} fn main() eff [Fail[fn @linear()]] { effectful(); }",
        true,
    ),
    (
        "fn effectful() eff [Fail[fn @copy()]] {} fn main() eff [Fail[fn @copy()], Fail[fn @linear()]] { effectful(); }",
        true,
    ),
    (
        "fn effectful() eff [Fail[fn @linear()]] {} fn main() eff [Fail[fn @copy()]] { effectful(); }",
        false,
    ),
    (
        "fn effectful() eff [Fail[fn @linear()]] {} fn main() eff [Fail[fn @linear()], Fail[fn @copy()]] { effectful(); }",
        false,
    ),
    (
        "fn effectful() eff [Fail[fn @linear()]] {} fn main() eff [Fail[fn @linear()], Fail[i64]] { effectful(); }",
        false,
    ),
    (
        "fn callee() eff [Fail[u64]] {} fn main() eff [Fail[i64]] { callee(); }",
        false,
    ),
    (
        "fn callee() eff [Fail[i64]] {} fn main() eff [Fail[u64], Fail[i64]] { callee(); }",
        true,
    ),
    (
        "fn callee() eff [Fail[i64]] {} fn main() eff [Fail[i64], Fail[u64]] { callee(); }",
        true,
    ),
    (
        "fn callee() eff [Fail[fn() -> i64]] {} fn main() eff [Fail[fn() -> i64], Fail[i64]] { callee(); }",
        false,
    ),
    (
        "fn callee() eff [Fail[fn() -> i64]] {} fn main() eff [Fail[i64], Fail[fn() -> i64]] { callee(); }",
        true,
    ),
    (
        "fn callee() eff [Fail[fn() -> i64]] {} fn main() eff [Fail[fn() -> u64]] { callee(); }",
        false,
    ),
    // Each callee effect and each call reports its own row.
    (
        "fn callee() eff [Fail[u64], Fail[bool]] {} fn main() eff [Fail[i64]] { callee(); }",
        false,
    ),
    (
        "fn callee() eff [Fail[u64]] {} fn main() eff [Fail[i64]] { callee(); callee(); }",
        false,
    ),
    // The right operand of `false && _` and `true || _` is dead: Rust reports
    // nothing there.
    (
        "fn callee() eff [Fail[u64]] {} fn main() eff [Fail[i64]] { let a = false && { callee(); true }; }",
        true,
    ),
    (
        "fn callee() eff [Fail[u64]] {} fn main() eff [Fail[i64]] { let a = true || { callee(); true }; }",
        true,
    ),
    (
        "fn callee() eff [Fail[u64]] {} fn main() eff [Fail[i64]] { let a = true && { callee(); true }; }",
        false,
    ),
];

/// The code of a capability whose arguments differ from the request's.
const EFFECT_ARGUMENT_CODE: &str = "E0400";
/// How many `EFFECT_ARGUMENT_SOURCES` Rust rejects.
const EFFECT_ARGUMENT_REJECTED: usize = 9;

#[test]
fn effect_argument_resolution_certifies_or_declines() {
    let mut tally = Tally::default();
    let mut answered = 0;
    for (i, (source, accepted)) in EFFECT_ARGUMENT_SOURCES.iter().enumerate() {
        let name = format!("effect argument {i}");
        tally.compare(&name, source);
        let rows = rust(source).expect(source);
        assert_eq!(rows.is_empty(), *accepted, "{name}: {rows:?}");
        let answer = vesper(source);
        if *accepted {
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
        } else {
            assert!(matches!(answer, Answer::Rows(_)), "{name}: {answer:?}");
            assert!(
                rows.iter().all(|d| d.code == EFFECT_ARGUMENT_CODE),
                "{name}: {rows:?}"
            );
            answered += 1;
        }
    }
    assert_eq!(answered, EFFECT_ARGUMENT_REJECTED, "rows answered");
    tally.report("effect argument sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// Programs with a name, duplicate or field-modality error that core typing
/// or the declaration rules answer (E0201, E0100, E0105): Rust's rows come
/// back as the answer, not a decline. Each is `(source, answered)`; an
/// unanswered one must still match Rust or decline.
const DECLARATION_SOURCES: &[(&str, bool)] = &[
    ("fn main() { missing; }", true),
    ("fn main() -> i64 { y }", true),
    ("fn main() -> i64 { let a = nope; let b = other; 0 }", true),
    (
        "fn first() -> i64 { missing } fn second() -> i64 { absent }",
        true,
    ),
    ("fn main() -> i64 { loop { break; } missing }", true),
    ("fn main() -> i64 { self::helper() }", false),
    ("copy struct Pair { x: i64, x: i64 }", true),
    ("copy enum Flag { Off, Off }", true),
    ("copy enum Flag { On(i64), On(i64) }", true),
    ("fn bad(x: i64, x: i64) {}", true),
    ("fn bad(x: i64, y: i64, x: i64, y: i64) {}", true),
    (
        "copy struct Zed { a: i64, a: i64 } copy struct Alpha { b: i64, b: i64 }",
        true,
    ),
    (
        "copy struct Pair { x: i64, x: i64 } fn bad(x: i64, x: i64) {}",
        true,
    ),
    (
        "fn bad(x: i64, x: i64) {} fn worse(y: i64, y: i64) {}",
        false,
    ),
    (
        "linear struct Ticket {} copy struct Hidden { ticket: Ticket @@copy }",
        true,
    ),
    (
        "linear struct Ticket {} affine struct Held { ticket: Ticket @@affine }",
        true,
    ),
    (
        "affine struct Cell {} copy struct Hidden { cell: Cell @@copy }",
        true,
    ),
    (
        "linear struct Ticket {} copy struct Hidden { pair: (i64, Ticket) @@copy }",
        true,
    ),
    ("copy struct Fine { n: i64 @@copy }", false),
    (
        "linear struct Ticket {} linear struct Held { ticket: Ticket @@linear }",
        false,
    ),
    (
        "linear struct Ticket {} copy struct Hidden { ticket: Ticket @@copy } fn main() -> i64 { missing }",
        false,
    ),
    (
        "copy struct Pair { x: i64, x: i64 } fn main() -> i64 { missing }",
        false,
    ),
];

/// The least of [`DECLARATION_SOURCES`] the chain answers.
const MIN_DECLARATION_ANSWERED: usize = 16;

#[test]
fn name_and_declaration_rows_match_rust() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, (source, answered)) in DECLARATION_SOURCES.iter().enumerate() {
        let name = format!("declaration {i}");
        tally.compare(&name, source);
        let rows = rust(source).expect(source);
        assert!(
            !rows.is_empty() || !answered,
            "{name}: Rust accepts {source}"
        );
        if *answered {
            assert!(
                matches!(vesper(source), Answer::Rows(_)),
                "{name}: not answered: {source}"
            );
        }
    }
    tally.report("declaration sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= MIN_DECLARATION_ANSWERED,
        "{} match",
        tally.matched
    );
}

/// Programs whose declared types name an unknown type (E0101), a region
/// handle without a capability (E0797) or handle a capability effect
/// (E0701). Each is `(source, answered)`: an answered one comes back as
/// Rust's rows; an unanswered one must match Rust or decline, because the
/// name is also written where `valid_type` checks a type the declared sites
/// do not model, or the order of the rows needs more than one function.
const UNKNOWN_TYPE_SOURCES: &[(&str, bool)] = &[
    ("fn main(x: Absent) {}", true),
    (
        "fn f(x: Absent, y: Missing) {} fn main() -> i64 { 0 }",
        true,
    ),
    ("fn f(x: Absent) -> Gone {} fn main() -> i64 { 0 }", false),
    (
        "copy struct Bad { a: Missing, b: Gone } fn main() -> i64 { 0 }",
        true,
    ),
    (
        "copy struct Zed { a: Q } copy struct Alpha { b: R } fn main() -> i64 { 0 }",
        true,
    ),
    ("copy struct Bad { f: Missing } fn bad(x: Absent) {}", true),
    ("fn main(x: (Absent, i64)) {}", true),
    ("fn main(f: fn(Missing) -> Gone) {}", true),
    ("fn main(sink cb: fn() eff [Fail[Unknown]]) {}", true),
    ("fn main(x: ChunkSeq[Absent]) {}", true),
    (
        "effect E { fn op(x: Nope) -> u64; fn two(y: u64) -> Nope2; } fn main() -> i64 { 0 }",
        true,
    ),
    (
        "fn leak() -> RegionBox[r, i64] { leak() } fn main() -> i64 { 0 }",
        true,
    ),
    (
        "fn main() -> u64 { handle Realtime in { 1 } with { return value => value, } }",
        true,
    ),
    (
        "fn main() -> u64 { handle ConstDenorm in { 1 } with { return v => v, } }",
        true,
    ),
    // The name is also written at a site the declared types do not model.
    ("fn main() { let x: Absent = 1; }", true),
    // Rows of `let` annotations come where the body is typed.
    ("fn main() { let x: Absent = 1; let y: Missing = 2; }", true),
    (
        "fn f(a: Gone) -> i64 { let x: Absent = 1; let y: u64 = 2; 0 } fn g(b: Gone2) { let z: Absent2 = 3; }",
        true,
    ),
    (
        "fn f[T](a: T) -> i64 { let x: T = a; let y: Absent = 3; 0 }",
        true,
    ),
    // Closure results and parameters: the closure's span, then each
    // parameter's, where the closure is typed.
    ("fn main() { let f = |q: Absent| 1; }", true),
    (
        "fn apply(g: fn(i64) -> i64, x: i64) -> i64 { g(x) } fn main() -> i64 { apply(|q: i64| -> Absent { q }, 1) }",
        true,
    ),
    ("fn main() -> i64 { let f = |q: Nope, r: Gone| 1; 0 }", true),
    ("fn main() -> i64 { let f: Missing = |q: i64| q; 0 }", true),
    (
        "fn f[T](a: T) -> i64 { let g = |q: T, r: Absent| 1; 0 }",
        true,
    ),
    (
        "fn main() -> i64 { let x: Absent = 1; let f = |q: Gone| 2; 0 }",
        true,
    ),
    (
        "fn main() -> i64 { let f = |q: i64| q; let g = |r: Absent| f(1); 0 }",
        true,
    ),
    ("fn main() -> i64 { let x = Absent { a: 1 }; 0 }", false),
    ("fn main(y: Absent) -> i64 { let z: Absent = y; 0 }", true),
    // A generic of another declaration, a wrong arity or shape.
    ("fn id[T](x: T) -> T { x } fn main(y: T) {}", true),
    // A generic name a body error leaves outside its declaration (`T` is also
    // the generic of the builtin `Option`), and one declared by another item.
    ("fn bad(in x: T) -> u64 { true }", true),
    ("enum O[T] { S(T) } fn bad(in x: T) -> u64 { true }", true),
    ("fn bad(in x: Option[T]) -> u64 { true }", true),
    ("fn main(x: ChunkSeq[Absent, i64]) {}", false),
    ("fn main(x: i64[u8]) {}", false),
    ("fn main(x: Vec[u8, 3]) {}", false),
    // Rows of several functions come in name order.
    ("fn f(x: Absent) {} fn g(y: Absent2) {}", false),
    // An unknown type has no mode of its own: Rust treats it as linear.
    (
        "fn f(x: Absent) -> i64 { let y = x; 0 } fn main() -> i64 { 0 }",
        false,
    ),
    ("fn f(sink s: Absent) {} fn main() -> i64 { 0 }", false),
];

/// The least of [`UNKNOWN_TYPE_SOURCES`] the chain answers.
const MIN_UNKNOWN_TYPE_ANSWERED: usize = 34;

#[test]
fn unknown_type_rows_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, (source, answered)) in UNKNOWN_TYPE_SOURCES.iter().enumerate() {
        let name = format!("unknown type {i}");
        tally.compare(&name, source);
        let rows = rust(source).expect(source);
        assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
        if *answered {
            assert!(
                matches!(vesper(source), Answer::Rows(_)),
                "{name}: not answered: {source}"
            );
        }
    }
    tally.report("unknown type sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= MIN_UNKNOWN_TYPE_ANSWERED,
        "{} match",
        tally.matched
    );
}

/// `break`, `continue` and `return` that leave a closure, a handled body or a
/// handler clause (E0213): each must match Rust or decline, and the first
/// [`MIN_CONTROL_ANSWERED`] must be answered.
const CONTROL_SOURCES: &[&str] = &[
    "fn main() -> i64 { loop { let f = || { break; }; break; } 0 }",
    "fn main() -> i64 { loop { let f = || { continue; }; break; } 0 }",
    "fn main() -> i64 { let f = || { break; }; 0 }",
    "fn main() -> i64 { let f = || { continue; }; 0 }",
    "fn main() -> i64 { loop { let f = || { break 1; }; break; } 0 }",
    "fn main() -> i64 { loop { let f = || { loop { break; } break; }; break; } 0 }",
    "effect Ask { fn ask() -> i64; } fn main() -> i64 { loop { handle Ask in { break; } with { return v => v, ask(resume) => 1, } } 0 }",
    "effect Ask { fn ask() -> i64; } fn main() -> i64 { loop { handle Ask in { Ask::ask() } with { return v => v, ask(resume) => { break; }, } } 0 }",
    "effect Ask { fn ask() -> i64; } fn main() -> i64 { loop { handle Ask in { Ask::ask() } with { return v => v, ask(resume) => { continue; }, } } 0 }",
    "effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { Ask::ask() } with { return v => v, ask(resume) => { return 3; }, } }",
    "effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { Ask::ask() } with { return v => v, ask(resume) => { let f = || { return 3; }; 4 }, } }",
];

/// The least of [`CONTROL_SOURCES`] the chain answers.
const MIN_CONTROL_ANSWERED: usize = 4;

#[test]
fn control_exit_rows_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, source) in CONTROL_SOURCES.iter().enumerate() {
        tally.compare(&format!("control {i}"), source);
    }
    tally.report("control sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= MIN_CONTROL_ANSWERED,
        "{} match",
        tally.matched
    );
}

/// The sources of [`UNUSED_TRAIT_SOURCES`] that name no trait and have no error
/// of their own to skip: the chain computes them.
const MIN_UNUSED_TRAIT_COMPUTED: usize = 4;

/// Trait declarations nothing names: `check::check` checks the module
/// without them, so the chain certifies it. Every use of a trait, and a
/// declaration the pass rejects, matches Rust or declines.
const UNUSED_TRAIT_SOURCES: &[&str] = &[
    "trait Score { fn score(in self) -> i64; } fn main() -> i64 { 42 }",
    "trait Score { fn score(in self) -> i64; } fn main() -> i64 { true }",
    "trait Score { fn score(in self) -> i64; } trait Other[T] { fn other(in self, x: T) -> T; } fn main() -> i64 { let a = 1; a }",
    "trait Score { fn score(in self) -> i64; } fn main() -> i64 { let a = 1; a.score() }",
    "trait Score { fn score(in self) -> i64; } fn main() -> i64 { Score::score(1) }",
    "trait Score { fn score(in self) -> i64; } fn score(x: i64) -> i64 { x } fn main() -> i64 { score(1) }",
    "trait Score { fn score(in self) -> i64; } fn f[T: Score](x: T) -> i64 { 0 } fn main() -> i64 { 0 }",
    "trait Score { fn score(in self) -> i64; } impl Score for i64 { fn score(in self) -> i64 { self } } fn main() -> i64 { 0 }",
    "trait Pair[A, B] { fn first(in self) -> A; fn second(in self) -> B; } fn main() -> i64 { let a = 1; a }",
    "trait Score { fn score(in self) -> Missing; } fn main() -> i64 { 0 }",
    "trait Score { fn score(in self) -> i64; } trait Score { fn score(in self) -> i64; } fn main() -> i64 { 0 }",
    "trait Score { type Out; fn score(in self) -> i64; } fn main() -> i64 { 0 }",
    "trait Score { fn score(in self) -> i64; } fn main() -> i64 { let x: Score = 1; 0 }",
];

#[test]
fn unused_trait_declarations_match_rust_or_decline() {
    let mut tally = Tally::default();
    for (i, source) in UNUSED_TRAIT_SOURCES.iter().enumerate() {
        tally.compare(&format!("unused trait {i}"), source);
    }
    tally.report("unused trait sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    // The first three and the generic trait have no use of a trait: the chain
    // computes them (the clean ones decline only at the post-checks).
    let computed = tally.matched + tally.declined.get("post-checks").copied().unwrap_or(0);
    assert!(computed >= MIN_UNUSED_TRAIT_COMPUTED, "{computed} computed");
}

/// The fixtures a tensor module must check clean, and the rejected ones: the
/// chain lowers a tensor module like `tensor_types` does and types the result.
const TENSOR_FIXTURES: &str = "tests/fixtures/tensor_types";

/// The tensor programs the chain computes (the clean ones decline only at the
/// post-checks): every valid fixture.
const MIN_TENSOR_COMPUTED: usize = 7;

fn ves_files(dir: &str) -> Vec<(String, String)> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(repo().join(dir))
        .expect("fixture directory")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "ves"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|p| {
            let name = p.strip_prefix(repo()).unwrap_or(&p).display().to_string();
            (name, std::fs::read_to_string(&p).expect("fixture"))
        })
        .collect()
}

#[test]
fn tensor_programs_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut valid = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (name, source) in ves_files(TENSOR_FIXTURES) {
        valid.compare(&name, &source);
    }
    valid.report("tensor fixtures");
    let mut rejected = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (name, source) in ves_files(&format!("{TENSOR_FIXTURES}/reject")) {
        rejected.compare(&name, &source);
    }
    rejected.report("rejected tensor fixtures");
    assert_eq!(valid.unparsed + rejected.unparsed, 0);
    assert!(valid.differ.is_empty(), "{:#?}", valid.differ);
    assert!(rejected.differ.is_empty(), "{:#?}", rejected.differ);
    let computed = valid.matched + valid.declined.get(CERTIFIED).copied().unwrap_or(0);
    assert!(
        computed >= MIN_TENSOR_COMPUTED,
        "{computed} computed: {:?}",
        valid.declined
    );
}

/// Tensor programs with an error the core checker finds in the lowered module
/// (the shape pass has none): its diagnostics match Rust's or the chain declines.
const TENSOR_SOURCES: &[&str] = &[
    "fn id[M: dim](x: Tensor[F32, [M]]) -> Tensor[F32, [M]] { x }",
    "fn wrong(x: Tensor[F32, [2]]) -> u64 { true }",
    "fn wrong[M: dim](x: Tensor[F32, [M]]) -> u64 { true }",
    "fn wrong[M: dim](x: Tensor[F32, [M]]) -> u64 { missing }",
    "fn g[M: dim](x: Tensor[F32, [M]]) -> u64 { 0 } fn h(x: Tensor[F32, [3]]) -> u64 { g(x) }",
    "fn g[M: dim](x: Tensor[F32, [M]]) -> u64 { 0 } fn h(x: Tensor[F32, [3]]) -> u64 { g(x, x) }",
    "fn g[M: dim](x: Tensor[F32, [M]]) -> u64 { 0 } fn h(x: Tensor[F32, [3]]) -> bool { g(x) }",
    "fn r(x: Tensor[F32, [2, 3]]) -> Tensor[F32, [3, 2]] eff [Tensor] { Tensor::transpose(x) } fn s() -> u64 { false }",
    "fn r(x: Tensor[F32, [6]]) -> Tensor[F32, [2, 3]] eff [Tensor] { Tensor::reshape(x) }",
    "struct Pair[T, N: dim] { a: T, b: u64 } fn first[N: dim](p: Pair[u64, N]) -> bool { p.a }",
    "fn twice[M: dim](x: Tensor[F32, [M]]) -> (Tensor[F32, [M]], Tensor[F32, [M]]) { (x, x) } fn bad() -> u64 { twice }",
    // Traits, conformances and bounds beside tensor types and wire structs
    // are carried through the lowering unchanged.
    "wire struct Pkt { a: u8 } trait Width { fn width(in self) -> u64; } impl Width for Pkt { fn width(in self) -> u64 { 1 } } fn main() -> u64 { let p = Pkt { a: 1 }; p.width() }",
    "wire struct Pkt { a: u8 } trait Width { fn width(in self) -> u64; } impl Width for Pkt { fn width(in self) -> u64 { true } } fn main() -> u64 { 0 }",
    "wire struct Pkt { a: u8 } trait Width { fn width(in self) -> u64; } impl Width for Pkt { fn width(in self) -> u64 { 1 } } fn main() -> u64 { let p = Pkt { a: 1 }; p.missing() }",
    "wire struct Pkt { a: u8 } fn same[T: Eq](a: T, b: T) -> bool { a == b } fn main() -> bool { same(1, 2) }",
    "wire struct Pkt { a: u8 } fn same[T: Eq](a: T, b: T) -> bool { a == b } fn main() -> u64 { same(1, 2) }",
    "trait Norm { fn norm(in self) -> u64; } impl Norm for Tensor[F32, [2]] { fn norm(in self) -> u64 { 1 } } fn main() -> u64 { 0 }",
    "trait Norm { fn norm(in self) -> u64; } struct Holder { n: u64 } impl Norm for Holder { fn norm(in self) -> u64 { self.n } } fn id[M: dim](x: Tensor[F32, [M]]) -> Tensor[F32, [M]] { x } fn main() -> u64 { Holder { n: 1 }.norm() }",
];

#[test]
fn tensor_sources_with_core_errors_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in TENSOR_SOURCES.iter().enumerate() {
        tally.compare(&format!("tensor source {i}"), source);
    }
    tally.report("tensor sources");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// The sources of [`PLAIN_CONFORMANCE_SOURCES`] the chain computes: no error
/// of their own to skip, and every trait call resolved to one conformance.
const MIN_PLAIN_CONFORMANCE_COMPUTED: usize = 6;

/// `impl Trait for T` of a trait of bare signatures to an ADT, both without
/// type parameters: the chain checks the conformances as `impl` blocks. Every
/// way a call or declaration could stop meaning that matches Rust or declines.
const PLAIN_CONFORMANCE_SOURCES: &[&str] = &[
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn main() -> i64 { let c = Circle { r: 3 }; c.area() }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn main() -> i64 { let c = Circle { r: 3 }; let a = c.area(); c.area() }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { true } } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn main() -> i64 { let c = Circle { r: 3 }; let a: bool = c.area(); 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; fn scaled(in self, k: i64) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } fn scaled(in self, k: i64) -> i64 { self.area() } } fn main() -> i64 { let c = Circle { r: 3 }; c.scaled(2) }",
    "struct Circle { r: i64 } struct Square { s: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } impl Shape for Square { fn area(in self) -> i64 { self.s } } fn main() -> i64 { let c = Circle { r: 3 }; let s = Square { s: 4 }; let a = c.area(); s.area() }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } trait Named { fn id(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } impl Named for Circle { fn id(in self) -> i64 { 7 } } fn main() -> i64 { let c = Circle { r: 3 }; let a = c.area(); c.id() }",
    "enum Color { Red, Green } trait Code { fn code(in self) -> i64; } impl Code for Color { fn code(in self) -> i64 { match self { Color::Red => 1, Color::Green => 2 } } } fn main() -> i64 { let c = Color::Green; c.code() }",
    "struct Counter { n: i64 } trait Bump { fn bump(inout self) -> i64; } impl Bump for Counter { fn bump(inout self) -> i64 { self.n = 5; self.n } } fn main() -> i64 { let mut c = Counter { n: 0 }; c.bump(); c.bump() }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn main() -> i64 { let c = Circle { r: 3 }; c.perimeter() }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn main() -> i64 { let x = 5; x.area() }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn main() -> i64 { let c = Circle { r: 3 }; Shape::area(c) }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn main() -> i64 { let c = Circle { r: 3 }; Circle::area(c) }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } fn extra(in self) -> i64 { 0 } } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> bool { true } } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Missing { fn area(in self) -> i64 { 0 } } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } impl Shape for Circle { fn area(in self) -> i64 { 0 } } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Circle { fn area(in self) -> i64 { 1 } } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn main() -> i64 { let c = Circle { r: 3 }; c.area() }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } trait Sized2 { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { 1 } } impl Sized2 for Circle { fn area(in self) -> i64 { 2 } } fn main() -> i64 { let c = Circle { r: 3 }; c.area() }",
    "struct Pair[A] { a: A } trait Show { fn show(in self) -> i64; } impl Show for Pair[i64] { fn show(in self) -> i64 { self.a } } fn main() -> i64 { let p = Pair { a: 1 }; p.show() }",
    "trait Show { fn show(in self) -> i64; } impl Show for i64 { fn show(in self) -> i64 { self } } fn main() -> i64 { let x = 5; x.show() }",
    "struct Circle { r: i64 } trait Shape { fn make() -> Self; } impl Shape for Circle { fn make() -> Circle { Circle { r: 1 } } } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn total[T](x: T) -> i64 { x.area() } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn make() -> Circle { Circle { r: 2 } } fn main() -> i64 { make().area() }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn main() -> i64 { let c = Circle { r: 3 }; let moved = c; c.area() }",
];

/// Conformances the plain rewrite declines (to a primitive type, or beside an
/// inherent method of the same name) whose trait calls Pact resolves through
/// the answer loop (#5785): single calls, chains that need one run per link,
/// and calls Pact reports on, which stay with Rust.
const RESOLVED_CONFORMANCE_SOURCES: &[&str] = &[
    "trait Show { fn show(in self) -> i64; } impl Show for i64 { fn show(in self) -> i64 { self } } fn main() -> i64 { let x = 5; x.show() }",
    "trait Show { fn show(in self) -> i64; } impl Show for i64 { fn show(in self) -> i64 { self } } fn main() -> i64 { let x: i64 = 5; x.show() }",
    "trait Show { fn show(in self) -> i64; } impl Show for i64 { fn show(in self) -> i64 { true } } fn main() -> i64 { 0 }",
    "trait Show { fn show(in self) -> i64; } impl Show for i64 { fn show(in self) -> i64 { self } } fn main() -> i64 { let x: i64 = 5; let y: bool = x.show(); 0 }",
    "trait Double { fn double(in self) -> i64; } trait Show { fn show(in self) -> i64; } impl Double for i64 { fn double(in self) -> i64 { self } } impl Show for i64 { fn show(in self) -> i64 { self.double() } } fn main() -> i64 { let x: i64 = 5; x.double().show() }",
    "trait Show { fn show(in self) -> i64; } impl Show for bool { fn show(in self) -> i64 { 1 } } fn main() -> i64 { let b = true; b.show() }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Circle { fn area(in self) -> i64 { 1 } } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn main() -> i64 { let c = Circle { r: 3 }; c.area() }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } trait Sized2 { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { 1 } } impl Sized2 for Circle { fn area(in self) -> i64 { 2 } } fn main() -> i64 { let c = Circle { r: 3 }; c.area() }",
    "trait Show { fn show(in self) -> i64; } impl Show for i64 { fn show(in self) -> i64 { self } } fn main() -> i64 { let b = true; b.show() }",
    "trait Show { fn show(in self) -> i64; } impl Show for i64 { fn show(in self) -> i64 { self } } fn total[T](x: T) -> i64 { x.show() } fn main() -> i64 { 0 }",
    "trait Show { fn show(in self) -> i64; } impl Show for i64 { fn show(in self) -> i64 { self } } fn make() -> i64 { 2 } fn main() -> i64 { make().show() }",
    "trait Show { fn show(in self) -> i64; } impl Show for i64 { fn show(in self) -> i64 { self } } fn main() -> i64 { let x: i64 = 5; Show::show(x) }",
    "trait Show { fn show(in self) -> i64; } impl Show for i64 { fn show(in self) -> i64 { self } } fn main() -> i64 { let x: i64 = 5; let y: bool = Show::show(x); 0 }",
    "trait Show { fn show(in self) -> i64; } impl Show for i64 { fn show(in self) -> i64 { self } } fn main() -> i64 { let x: i64 = 5; Show::missing(x) }",
    "trait Show { fn show(in self) -> i64; } impl Show for bool { fn show(in self) -> i64 { 1 } } fn main() -> i64 { let x: i64 = 5; Show::show(x) }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } trait Sized2 { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { 1 } } impl Sized2 for Circle { fn area(in self) -> i64 { 2 } } fn main() -> i64 { let c = Circle { r: 3 }; Shape::area(c) }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Circle { fn area(in self) -> i64 { 1 } } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn main() -> i64 { let c = Circle { r: 3 }; Shape::area(c) }",
];

/// Bounded and generic functions whose trait calls Pact resolves in their
/// scope (#5785): a bound stub answers a call on a bounded parameter, an
/// unbounded one is E0607. Pass 2 (monomorphization) is Rust's yet, so a
/// module whose first pass is clean stays declined; the first pass's
/// diagnostics are certified.
const BOUNDED_SOURCES: &[&str] = &[
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn total[T: Shape](x: T) -> i64 { x.area() } fn main() -> i64 { let c = Circle { r: 3 }; total(c) }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn total[T: Shape](x: T) -> i64 { true } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn total[T: Shape](x: T) -> i64 { let a: bool = x.area(); 0 } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn total[T](x: T) -> i64 { x.area() } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn total[T: Shape](x: T) -> i64 { Shape::area(x) } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn total[T: Shape](x: T) -> i64 { x.area() } fn main() -> i64 { true }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn total[T: Shape](x: T) -> i64 { Shape::missing(x) } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } trait Named { fn id(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn total[T: Shape](x: T) -> i64 { x.id() } fn main() -> i64 { 0 }",
    "struct Circle { r: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { self.r } } fn total[T: Shape](x: T) -> i64 { x.area() } fn main() -> i64 { let c = Circle { r: 3 }; total(5) }",
];

#[test]
fn bounded_functions_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in BOUNDED_SOURCES.iter().enumerate() {
        tally.compare(&format!("bounded {i}"), source);
    }
    tally.report("bounded sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= MIN_BOUNDED_MATCHED,
        "{} matched",
        tally.matched
    );
    // The valid sources certify: pass 2 runs under the plan encoded from
    // core typing (#5807), so they no longer decline `pact-monomorphization`.
    let certified = tally.declined.get(CERTIFIED).copied().unwrap_or(0);
    assert!(
        certified >= MIN_BOUNDED_CERTIFIED,
        "{certified} bounded sources certified clean"
    );
}

const MIN_BOUNDED_MATCHED: usize = 5;

/// The valid bounded sources (`total(c)` and its generic-call variants).
const MIN_BOUNDED_CERTIFIED: usize = 2;

#[test]
fn resolved_conformances_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in RESOLVED_CONFORMANCE_SOURCES.iter().enumerate() {
        tally.compare(&format!("resolved conformance {i}"), source);
    }
    tally.report("resolved conformance sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    let computed = tally.matched + tally.declined.get("post-checks").copied().unwrap_or(0);
    assert!(
        computed >= MIN_RESOLVED_CONFORMANCE_COMPUTED,
        "{computed} computed"
    );
}

const MIN_RESOLVED_CONFORMANCE_COMPUTED: usize = 17;

/// Named models and `use model` scopes of a trait of bare signatures (D2 of
/// #5843): Pact resolves each trait call under the models in scope at the call
/// (the generated `model$Name$method` answers it), and reports the brand and
/// ambiguity errors itself. Calls the first pass cannot resolve stay with Rust.
const MODEL_SOURCES: &[&str] = &[
    "struct Point { x: i64, y: i64 } trait Score { fn score(in self) -> i64; } impl Score for Point { fn score(in self) -> i64 { self.x } } model ByY: Score for Point { fn score(in self) -> i64 { self.y } } fn main() -> i64 { let p = Point { x: 1, y: 2 }; let canonical = p.score(); let chosen = { use model ByY; p.score() }; canonical + chosen }",
    "struct Point { x: i64, y: i64 } trait Score { fn score(in self) -> i64; } impl Score for Point { fn score(in self) -> i64 { self.x } } model ByX: Score for Point { fn score(in self) -> i64 { self.x } } model ByY: Score for Point { fn score(in self) -> i64 { self.y } } fn main() -> i64 { let p = Point { x: 1, y: 2 }; let a = { use model ByX; let inner = { use model ByY; p.score() }; inner + p.score() }; a + p.score() }",
    "struct Point { x: i64, y: i64 } trait Score { fn score(in self) -> i64; } impl Score for Point { fn score(in self) -> i64 { self.x } } model ByY: Score for Point { fn score(in self) -> i64 { self.y } } fn main() -> i64 { let p = Point { x: 1, y: 2 }; ByY::score(p) }",
    "struct Point { x: i64, y: i64 } trait Score { fn score(in self) -> i64; } model ByY: Score for Point { fn score(in self) -> i64 { self.y } } fn main() -> i64 { let p = Point { x: 1, y: 2 }; use model ByY; p.score() }",
    "struct Point { x: i64, y: i64 } trait Score { fn score(in self) -> i64; } model ByY: Score for Point { fn score(in self) -> i64 { true } } fn main() -> i64 { 0 }",
    "struct Point { x: i64, y: i64 } trait Score { fn score(in self) -> i64; } impl Score for Point { fn score(in self) -> i64 { self.x } } fn main() -> i64 { let p = Point { x: 1, y: 2 }; use model Missing; p.score() }",
    "struct Point { x: i64, y: i64 } trait Score { fn score(in self) -> i64; } trait Rank { fn rank(in self) -> i64; } impl Score for Point { fn score(in self) -> i64 { self.x } } model ByY: Rank for Point { fn rank(in self) -> i64 { self.y } } fn main() -> i64 { let p = Point { x: 1, y: 2 }; ByY::score(p) }",
    "struct Point { x: i64, y: i64 } trait Score { fn score(in self) -> i64; } model ByX: Score for Point { fn score(in self) -> i64 { self.x } } model ByY: Score for Point { fn score(in self) -> i64 { self.y } } fn main() -> i64 { let p = Point { x: 1, y: 2 }; p.score() }",
    "struct Point { x: i64, y: i64 } struct Other { z: i64 } trait Score { fn score(in self) -> i64; } model ByY: Score for Point { fn score(in self) -> i64 { self.y } } fn main() -> i64 { let o = Other { z: 1 }; ByY::score(o) }",
    "trait Show { fn show(in self) -> i64; } model Loud: Show for i64 { fn show(in self) -> i64 { self } } fn main() -> i64 { let x: i64 = 5; use model Loud; x.show() }",
    "trait Show { fn show(in self) -> i64; } model Loud: Show for i64 { fn show(in self) -> i64 { self } } fn main() -> i64 { let x: i64 = 5; x.show() }",
    "struct Point { x: i64, y: i64 } trait Score { fn score(in self) -> i64; } impl Score for Point { fn score(in self) -> i64 { self.x } } model ByY: Score for Point { fn score(in self) -> i64 { self.y } } model ByY: Score for Point { fn score(in self) -> i64 { self.x } } fn main() -> i64 { 0 }",
    "struct Point { x: i64, y: i64 } trait Score { fn score(in self) -> i64; } impl Score for Point { fn score(in self) -> i64 { self.x } } model ByY: Score for Point { fn score(in self) -> bool { true } } fn main() -> i64 { 0 }",
    "struct Point { x: i64, y: i64 } trait Score { fn score(in self) -> i64; } impl Score for Point { fn score(in self) -> i64 { self.x } } model ByY: Score for Point { fn score(in self) -> i64 { self.y } } fn total[T: Score](v: T) -> i64 { v.score() } fn main() -> i64 { let p = Point { x: 1, y: 2 }; use model ByY; total(p) }",
    "copy struct Secret[T] { v: T } trait Show { fn show(in self) -> i64; } model Hidden: Show for Secret[i64] { fn show(in self) -> i64 { 0 } } fn main() -> i64 { let s = Secret { v: 9 }; use model Hidden; s.show() }",
    "struct Point { x: i64, y: i64 } trait Score { fn score(in self) -> i64; } impl Score for Point { fn score(in self) -> i64 { self.x } } model ByY: Score for Point { fn score(in self) -> i64 { self.y } } fn main() -> i64 { let p = Point { x: 1, y: 2 }; let a = { use model ByY; 1 }; p.score() }",
];

/// Traits with associated types (D2b of #5897): the conformances bind them, the
/// first pass replaces `Self::A`, `T::A` and `[T as Trait]::A` on concrete types
/// by the bound type, and every projection it cannot resolve (an unknown trait or
/// name, an ambiguous shorthand, a type parameter, a model that binds another
/// type) stays with Rust.
const ASSOC_SOURCES: &[&str] = &[
    include_str!("../examples/traits/shapes.ves"),
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } } fn main() -> i64 { let a = A { n: 1 }; a.get() }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> Self::Item { self.n } } fn main() -> i64 { let a = A { n: 1 }; a.get() }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } } fn first(in a: A) -> A::Item { a.get() } fn main() -> i64 { let a = A { n: 1 }; first(a) }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } } fn first(in a: A) -> [A as Src]::Item { a.get() } fn main() -> i64 { let a = A { n: 1 }; let x: [A as Src]::Item = first(a); x }",
    "struct A { n: i64 } trait Src { type Item: mod copy; type Other: mod copy; fn get(in self) -> Self::Item; fn other(in self) -> Self::Other; } impl Src for A { type Item = i64; type Other = bool; fn get(in self) -> i64 { self.n } fn other(in self) -> Self::Other { true } } fn main() -> i64 { let a = A { n: 1 }; let b: A::Other = a.other(); a.get() }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { fn get(in self) -> i64 { self.n } } fn main() -> i64 { 0 }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; type Extra = bool; fn get(in self) -> i64 { self.n } } fn main() -> i64 { 0 }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = bool; fn get(in self) -> i64 { self.n } } fn main() -> i64 { 0 }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> Self::Item { true } } fn main() -> i64 { 0 }",
    "linear struct L {} struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> i64; } impl Src for A { type Item = L; fn get(in self) -> i64 { self.n } } fn main() -> i64 { 0 }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } } fn bad(in a: A) -> A::Nope { 0 } fn main() -> i64 { 0 }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } } fn bad(in a: A) -> [A as Missing]::Item { 0 } fn main() -> i64 { 0 }",
    "struct A { n: i64 } struct B { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } } fn bad(in b: B) -> B::Item { 0 } fn main() -> i64 { 0 }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } trait Other { type Item: mod copy; fn put(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } } impl Other for A { type Item = i64; fn put(in self) -> i64 { self.n } } fn bad(in a: A) -> A::Item { 0 } fn good(in a: A) -> [A as Src]::Item { 0 } fn main() -> i64 { 0 }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } } fn bad[T: Src](in x: T) -> T::Item { x.get() } fn main() -> i64 { 0 }",
    "trait Src { type Item: mod copy; type Item: mod copy; fn get(in self) -> i64; } fn main() -> i64 { 0 }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } } model Loud: Src for A { type Item = bool; fn get(in self) -> bool { true } } fn pick(in a: A) -> A::Item { 0 } fn main() -> i64 { 0 }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } model Loud: Src for A { type Item = i64; fn get(in self) -> i64 { 1 } } fn pick(in a: A) -> A::Item { 0 } fn main() -> i64 { 0 }",
    "struct A { n: i64 } trait Src { type Left: mod copy; type Right: mod copy; fn get(in self) -> i64; } impl Src for A { type Left = Self::Right; type Right = Self::Left; fn get(in self) -> i64 { self.n } } fn main() -> i64 { 0 }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } } fn bad(in a: A) -> [A as Src]::Item { true } fn main() -> i64 { 0 }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } } struct W { v: A::Item } fn main() -> i64 { let w = W { v: 1 }; w.v }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } } fn main() -> i64 { let a = A { n: 1 }; let f = |x: A::Item| -> A::Item { x }; f(a.get()) }",
    "struct A { n: i64 } trait Src { type Item: mod copy; fn get(in self) -> Self::Item; } impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } } fn main() -> i64 { let a = A { n: 1 }; let t: (A::Item, bool) = (a.get(), true); 1 }",
    "struct A { n: i64 } trait Src { type Item: mod copy; type Other: mod copy; fn get(in self) -> Self::Item; fn other(in self) -> Self::Other; } impl Src for A { type Item = i64; type Other = (i64, bool); fn get(in self) -> i64 { self.n } fn other(in self) -> Self::Other { (self.n, true) } } model Loud: Src for A { type Item = i64; type Other = (i64, bool); fn get(in self) -> Self::Item { 0 } fn other(in self) -> (i64, bool) { (0, false) } } fn pair(in a: A) -> A::Other { a.other() } fn main() -> i64 { let a = A { n: 1 }; let p = pair(a); 1 }",
];

/// The associated type sources the chain computes.
const MIN_ASSOC_COMPUTED: usize = 8;

#[test]
fn associated_types_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in ASSOC_SOURCES.iter().enumerate() {
        tally.compare(&format!("assoc {i}"), source);
    }
    tally.report("associated type sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    let computed = tally.matched + tally.declined.get(CERTIFIED).copied().unwrap_or(0);
    assert!(computed >= MIN_ASSOC_COMPUTED, "{computed} computed");
}

/// `Telemetrable` programs (D2 of #5843): the prelude trait is appended to the
/// module like the builtin items, the instances resolve through Pact, and the
/// rules E0756 to E0758 decline a module whose rows the front end would not
/// carry.
const TELEMETRY_SOURCES: &[&str] = &[
    include_str!("fixtures/trace_effects/accept/telemetry.ves"),
    include_str!("fixtures/trace_effects/reject/telemetry_duplicate.ves"),
    include_str!("fixtures/trace_effects/reject/telemetry_reads_secret.ves"),
    include_str!("fixtures/trace_effects/reject/telemetry_secret_impl.ves"),
    "struct Order { id: u64 } impl Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Count(self.id) } } fn main() -> u64 { 0 }",
    "struct Order { id: u64 } impl Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::NoAttr } } fn main() -> u64 { let o = Order { id: 3 }; let a = o.telemetry_attr(); 1 }",
    "struct Order { id: u64 } struct Item { qty: u64 } impl Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Count(self.id) } } impl Telemetrable for Item { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Bytes(self.qty) } } fn main() -> u64 { 0 }",
    "struct Order { id: u64 } model Hidden: Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Redacted } } fn main() -> u64 { let o = Order { id: 3 }; use model Hidden; let a = o.telemetry_attr(); 1 }",
    "copy struct Secret[T] { value: T } struct Login { user_id: u64, password: Secret[u64] } impl Telemetrable for Login { fn telemetry_attr(in self) -> TelemetryAttr { let s = self.password; TelemetryAttr::NoAttr } } fn main() -> u64 { 0 }",
    "copy struct Secret[T] { value: T } struct Login { user_id: u64, password: Secret[u64] } impl Telemetrable for Login { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Count(self.password.value) } } fn main() -> u64 { 0 }",
    "struct Order { id: u64 } model ByTotal: Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Count(self.id) } } model ByCount: Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::NoAttr } } fn main() -> u64 { 0 }",
    "struct Order { id: u64 } trait Telemetrable { fn telemetry_attr(in self) -> i64; } impl Telemetrable for Order { fn telemetry_attr(in self) -> i64 { 1 } } fn main() -> u64 { 0 }",
    "struct Order { id: u64 } impl Telemetrable for Order { fn telemetry_attr(in self) -> bool { true } } fn main() -> u64 { 0 }",
    "struct Order { id: u64 } fn emit[T: Telemetrable](x: T) -> u64 { 0 } fn main() -> u64 { 0 }",
    "fn main() -> u64 eff [Trace] { let s = Trace::start_span(0, \"x\"); Trace::emit_ok(sink s, 1); 1 }",
    // The Beacon rules beside the Telemetrable rules: both reach the post-checks.
    "struct Order { id: u64 } impl Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Count(self.id) } } model Dup: Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::NoAttr } } fn main() -> u64 eff [Trace] { let c = Trace::current_ctx(); 0 }",
    "struct Order { id: u64 } impl Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Count(self.id) } } fn main() -> u64 eff [Trace] { let c = Trace::current_ctx(); 0 }",
];

/// The `Telemetrable` sources the chain computes (valid ones certify; a row of
/// the rules stays declined).
const MIN_TELEMETRY_COMPUTED: usize = 5;

/// The sources of `TELEMETRY_SOURCES` whose only diagnostics are the
/// `Telemetrable` rules E0756 to E0758: the chain calls their front end clean
/// (the rows come from `post_checks_from_source`, which
/// tests/self_host_check_post_checks.rs compares with Rust) rather than
/// declining them as `trace`.
const MIN_TELEMETRY_RULE_SOURCES: usize = 7;

#[test]
fn telemetrable_programs_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut rules = 0;
    for (i, source) in TELEMETRY_SOURCES.iter().enumerate() {
        let name = format!("telemetry {i}");
        let only_rules = rust(source).is_some_and(|ds| {
            !ds.is_empty()
                && ds.iter().all(|d| {
                    matches!(
                        d.code.as_str(),
                        "E0750" | "E0753" | "E0756" | "E0757" | "E0758"
                    )
                })
        });
        if only_rules {
            // Rust's rows come after every other check: the front end is clean.
            let answer = vesper(source);
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
            rules += 1;
        } else {
            tally.compare(&name, source);
        }
    }
    assert!(rules >= MIN_TELEMETRY_RULE_SOURCES, "{rules} rule sources");
    tally.report("telemetrable sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    let computed = tally.matched + tally.declined.get(CERTIFIED).copied().unwrap_or(0);
    assert!(computed >= MIN_TELEMETRY_COMPUTED, "{computed} computed");
}

/// The model sources the chain computes: no error of Rust's it skips, and every
/// trait call resolved under the models in scope.
const MIN_MODEL_COMPUTED: usize = 12;

#[test]
fn models_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in MODEL_SOURCES.iter().enumerate() {
        tally.compare(&format!("model {i}"), source);
    }
    tally.report("model sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    let computed = tally.matched + tally.declined.get(CERTIFIED).copied().unwrap_or(0);
    assert!(computed >= MIN_MODEL_COMPUTED, "{computed} computed");
}

#[test]
fn plain_conformances_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in PLAIN_CONFORMANCE_SOURCES.iter().enumerate() {
        tally.compare(&format!("plain conformance {i}"), source);
    }
    tally.report("plain conformance sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    let computed = tally.matched + tally.declined.get("post-checks").copied().unwrap_or(0);
    assert!(
        computed >= MIN_PLAIN_CONFORMANCE_COMPUTED,
        "{computed} computed"
    );
}

/// Row-generic functions (`fn apply[e: eff]`): the source, whether Rust
/// accepts it, and whether the Vesper chain certifies it. A valid program may
/// still decline, a failing one must not certify.
const ROW_GENERIC_SOURCES: &[(&str, bool, bool)] = &[
    (
        "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn main() -> u64 { apply(|x: u64| x, 1) }",
        true,
        true,
    ),
    (
        "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn pure(x: u64) -> u64 { x } fn good() -> u64 { apply(pure, 1) }",
        true,
        true,
    ),
    (
        "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn good() -> u64 eff [Fail[u64]] { apply(|x: u64| -> u64 eff [Fail[u64]] { Fail::raise(x) }, 1) }",
        true,
        true,
    ),
    (
        "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn good() -> u64 eff [Fail[u64]] { let f = |x: u64| -> u64 eff [Fail[u64]] { Fail::raise(x) }; apply(f, 1) }",
        true,
        true,
    ),
    (
        "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn good() -> u64 eff [Fail[i64]] { apply(|x: u64| -> u64 eff [Fail[i64]] { Fail::raise(1) }, 1) }",
        true,
        true,
    ),
    (
        "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn good() -> u64 eff [Fail[u64], Fail[i64]] { apply(|x: u64| -> u64 eff [Fail[u64]] { Fail::raise(x) }, 1) }",
        true,
        true,
    ),
    (
        "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn good() -> u64 eff [Fail[i64], Fail[u64]] { apply(|x: u64| -> u64 eff [Fail[i64]] { Fail::raise(1) }, 1) }",
        true,
        true,
    ),
    (
        "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn bad() -> u64 { apply(|x: u64| -> u64 eff [Fail[u64]] { Fail::raise(x) }, 1) }",
        false,
        false,
    ),
    (
        "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn bad() -> u64 eff [Fail[i64]] { apply(|x: u64| -> u64 eff [Fail[u64]] { Fail::raise(x) }, 1) }",
        false,
        false,
    ),
    (
        "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn bad() -> u64 { apply(|x: u64| -> u64 eff [Fail[u64]] { Fail::raise(x) }, 1) }",
        false,
        false,
    ),
    (
        "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn eff1(x: u64) -> u64 eff [Fail[u64]] { x } fn bad() -> u64 { apply(eff1, 1) }",
        false,
        false,
    ),
    (
        "fn bad[a: eff, b: eff](sink f: fn(u64) -> u64 eff [a], sink g: fn(u64) -> u64 eff [b], x: u64) -> u64 eff [a] { g(x) }",
        false,
        false,
    ),
    (
        "fn relay[r: eff](value: i64) -> i64 eff [r] { value } fn pure() -> i64 { relay[eff []](1) } fn open[r: eff](value: i64) -> i64 eff [r] { relay[eff [r]](value) }",
        true,
        true,
    ),
    (
        "effect Offset { fn offset() -> i64; } fn relay[r: eff](value: i64) -> i64 eff [r] { value } fn good() -> i64 eff [Offset] { relay[eff [Offset]](1) }",
        true,
        true,
    ),
    (
        "effect Offset { fn offset() -> i64; } fn relay[r: eff](value: i64) -> i64 eff [r] { value } fn bad() -> i64 { relay[eff [Offset]](1) }",
        false,
        false,
    ),
    (
        "linear effect Read { fn read() -> i64; } fn relay[r: eff](value: i64) -> i64 eff [r] { value } gen fn readings[r: eff]() -> i64 eff [Read | r] { yield relay[eff [r]](Read::read()); yield Read::read(); } gen fn single[r: eff](value: i64) -> i64 eff [r] { yield relay[eff [r]](value); } fn main() -> i64 { let mut source = readings[eff []](); let mut plain = single[eff []](2); let initial = plain.next(); let base = initial.unwrap_or(0); let observed = handle Read in { let a = source.next(); let b = source.next(); wrapping_add(a.unwrap_or(0), b.unwrap_or(0)) } with { return value => value, read(k) => k(20), }; wrapping_add(base, observed) }",
        true,
        true,
    ),
    (
        "linear effect Read { fn adjust(value: i64) -> i64; } linear effect Offset { fn offset() -> i64; } fn supplied() -> i64 eff [Offset] { Offset::offset() } gen fn readings[r: eff](source: copy fn() -> i64 eff [r]) -> i64 eff [Read | r] { yield Read::adjust(source()); } fn main() -> i64 { let mut cursor = readings[eff [Offset]](supplied); let first = handle Read in { handle Offset in { cursor.next() } with { return value => value, offset(k) => k(10), } } with { return value => value, adjust(value, k) => k(value), }; first.unwrap_or(0) }",
        true,
        true,
    ),
    (
        "linear effect Read[T: mod copy] { fn read() -> T; } fn read_value[T: mod copy]() -> T eff [Read[T]] { Read::read() } fn good() -> i64 eff [Read[i64]] { read_value[i64]() } fn inferred() -> i64 eff [Read[i64]] { let x: i64 = read_value(); x }",
        true,
        true,
    ),
    (
        "linear effect Read[T: mod copy] { fn read() -> T; } fn read_value[T: mod copy]() -> T eff [Read[T]] { Read::read() } fn bad() -> i64 { read_value[i64]() }",
        false,
        false,
    ),
    (
        "linear effect Read[T: mod copy] { fn read() -> T; } fn read_value[T: mod copy]() -> T eff [Read[T]] { Read::read() } fn bad() -> i64 eff [Read[u64]] { read_value[i64]() }",
        false,
        false,
    ),
];

#[test]
fn row_generic_calls_certify_or_decline() {
    let mut tally = Tally::default();
    for (i, (source, accepted, certified)) in ROW_GENERIC_SOURCES.iter().enumerate() {
        let name = format!("row generic {i}");
        tally.compare(&name, source);
        let rows = rust(source).expect(source);
        assert_eq!(rows.is_empty(), *accepted, "{name}: {rows:?}");
        let answer = vesper(source);
        assert_eq!(
            answer == Answer::Declined(CERTIFIED.into()),
            *certified,
            "{name}: {source}: {answer:?}"
        );
    }
    tally.report("row generic sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// Sources that spell bounded ADT instances, region handles and lane counts
/// in types: the `type-validity` guards of `checked_of`. `true` is a source
/// the chain must certify; `false` one it may certify or decline, as long as
/// it never calls clean a source Rust rejects.
const TYPE_VALIDITY_SOURCES: &[(&str, bool)] = &[
    // A bounded ADT with closed arguments, with a variable of the same bound,
    // inside another type, and in a field.
    (
        "copy struct Pair[T: mod copy] { a: T, b: T }\nfn f(p: Pair[i64]) -> i64 { p.a }",
        true,
    ),
    (
        "copy struct Pair[T: mod copy] { a: T, b: T }\nfn first[T: mod copy](p: Pair[T]) -> T { p.a }",
        true,
    ),
    (
        "copy struct Pair[T: mod copy] { a: T, b: T }\nfn nest(p: Pair[Pair[u8]]) -> u8 { p.a.a }",
        true,
    ),
    (
        "copy struct Pair[T: mod copy] { a: T, b: T }\ncopy struct Wrap[T: mod copy] { p: Pair[T] }\nfn f(w: Wrap[bool]) -> bool { w.p.a }",
        true,
    ),
    (
        "copy struct Pair[T: mod copy] { a: T, b: T }\nfn id[T](sink x: T) -> T { x }\nfn first[T: mod copy](p: Pair[T]) -> T { p.a }",
        true,
    ),
    // The same, with an argument above the bound: a parameter, a result, a
    // `let` annotation, a field, an unbounded variable and a nested instance.
    (
        "copy struct Pair[T: mod copy] { a: T, b: T }\nfn f(p: Pair[String]) -> u64 { 0 }",
        false,
    ),
    (
        "copy struct Pair[T: mod copy] { a: T, b: T }\nfn f(sink s: String) -> Pair[String] { Pair { a: s, b: s } }",
        false,
    ),
    (
        "copy struct Pair[T: mod copy] { a: T, b: T }\nfn f(sink s: String) -> u64 { let p: Pair[String] = Pair { a: s, b: s }; 0 }",
        false,
    ),
    (
        "copy struct Pair[T: mod copy] { a: T, b: T }\nstruct W { p: Pair[String] }\nfn f(w: W) -> u64 { 0 }",
        false,
    ),
    (
        "copy struct Pair[T: mod copy] { a: T, b: T }\nfn f[T](p: Pair[T]) -> u64 { 0 }",
        false,
    ),
    (
        "copy struct Pair[T: mod copy] { a: T, b: T }\nfn f(p: Pair[Pair[String]]) -> u64 { 0 }",
        false,
    ),
    (
        "copy struct Pair[T: mod copy] { a: T, b: T }\nstruct W[T] { p: Pair[T] }\nfn f(w: W[u64]) -> u64 { 0 }",
        false,
    ),
    (
        "copy struct Pair[T: mod copy] { a: T, b: T }\nfn f(p: Pair) -> u64 { 0 }",
        false,
    ),
    // Region handles: a label in scope, and handles with the wrong arity, an
    // unknown label, a label outside its block or a non-label argument.
    (
        "fn put(x: i64) -> RegionBox[r, i64] eff [r: Region] { r.box(x) }\nfn main() -> i64 { region r(64) { let b = put(1); r.get(b) } }",
        false,
    ),
    ("fn f(b: RegionBox[r]) -> u64 eff [r: Region] { 0 }", false),
    (
        "fn f(b: RegionBox[r, i64, i64]) -> u64 eff [r: Region] { 0 }",
        false,
    ),
    ("fn f(b: RegionBox[i64, i64]) -> u64 { 0 }", false),
    (
        "fn f(b: RegionBox[q, i64]) -> u64 eff [r: Region] { 0 }",
        false,
    ),
    ("fn f(w: Watermark[q]) -> u64 eff [r: Region] { 0 }", false),
    ("fn f(w: Watermark) -> u64 eff [r: Region] { 0 }", false),
    ("fn f(b: RegionBox[r, i64]) -> u64 { 0 }", false),
    (
        "struct S { b: RegionBox[r, i64] }\nfn f(s: S) -> u64 { 0 }",
        false,
    ),
    (
        "fn f() -> u64 { let x = region r(64) { 1 }; let y: Option[RegionBox[r, i64]] = Option::None; 0 }",
        false,
    ),
    (
        "fn f(t: TiledSeq[u64, r]) -> u64 eff [r: Region] { 0 }",
        false,
    ),
    // Lane counts: the shapes of vector spellings and intrinsic calls, and
    // numbers written as types anywhere else.
    (
        "fn k(s: String, o: u64) -> u64 eff [Isa[Baseline128]] { let b = Vec::load_masked[u8, 16](s, o); Mask::count(Mask::in_bounds[u8, 16](s, o)) }",
        false,
    ),
    (
        "fn k(s: String, o: u64) -> u64 eff [Isa[Baseline128]] { Mask::count(Mask::in_bounds[u8, 3](s, o)) }",
        false,
    ),
    (
        "fn k(s: String, o: u64) -> u64 eff [Isa[Baseline128]] { Mask::count(Mask::in_bounds[u8, 99999](s, o)) }",
        false,
    ),
    ("fn f(a: Option[8]) -> u64 { 0 }", false),
    (
        "fn g[T, U](a: T, b: U) -> u64 { 0 }\nfn h() -> u64 { g[u8, 16](1, 2) }",
        false,
    ),
];

#[test]
fn bounded_instances_region_handles_and_lane_counts_certify_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, (source, certified)) in TYPE_VALIDITY_SOURCES.iter().enumerate() {
        let name = format!("type validity {i}");
        tally.compare(&name, source);
        let answer = vesper(source);
        if *certified {
            assert!(
                rust(source).expect(source).is_empty(),
                "{name}: Rust rejects {source}"
            );
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
        }
    }
    tally.report("type validity sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// The corpus programs whose types the guards used to decline.
#[test]
fn bounded_generic_programs_certify() {
    let _quiet = quiet_panics();
    for source in [
        include_str!("fixtures/scoped_workers/parallel_sum.ves"),
        include_str!("fixtures/verified_codegen/generics.ves"),
    ] {
        assert!(rust(source).expect(source).is_empty());
        assert_eq!(vesper(source), Answer::Declined(CERTIFIED.into()));
    }
}

/// Programs for the scope-aware and builtin-aware ownership rules, each with
/// whether Rust accepts it: the accepted ones the chain must certify, the
/// rejected ones it must not (it answers Rust's diagnostics or declines).
const OWNERSHIP_RULE_SOURCES: &[(&str, bool)] = &[
    // Handler clauses of one function bind separate continuations that share
    // a name: a later clause's `k` is not a use after the move of this one.
    (
        "linear effect Ask { fn ask() -> i64; }
         linear effect Tell { fn tell(sink v: i64) -> i64; }
         fn main() -> i64 {
             handle Ask in {
                 handle Tell in { Tell::tell(Ask::ask()) } with {
                     return v => v,
                     tell(v, k) => k(v),
                 }
             } with {
                 return v => v,
                 ask(k) => k(1),
             }
         }",
        true,
    ),
    // Branches of one `if` resume once each.
    (
        "linear effect Ask { fn ask() -> i64; }
         fn main() -> i64 {
             handle Ask in { Ask::ask() } with {
                 return v => v,
                 ask(k) => if true { k(1) } else { k(2) },
             }
         }",
        true,
    ),
    // Two resumes in sequence move the continuation twice.
    (
        "linear effect Ask { fn ask() -> i64; }
         fn main() -> i64 {
             handle Ask in { Ask::ask() } with {
                 return v => v,
                 ask(k) => { let a = k(1); k(2) },
             }
         }",
        false,
    ),
    // A nested clause's own `k` is not the outer `k` used after it.
    (
        "linear effect Ask { fn ask() -> i64; }
         linear effect Tell { fn tell(sink v: i64) -> i64; }
         fn main() -> i64 {
             handle Tell in {
                 handle Ask in { Ask::ask() } with {
                     return v => v,
                     ask(k) => {
                         let a = handle Tell in { Tell::tell(1) } with {
                             return v => v,
                             tell(v, k) => k(v),
                         };
                         k(a)
                     },
                 }
             } with {
                 return v => v,
                 tell(v, k) => k(v),
             }
         }",
        true,
    ),
    // The outer `k` moved before the nested clause is used again after it.
    (
        "linear effect Ask { fn ask() -> i64; }
         linear effect Tell { fn tell(sink v: i64) -> i64; }
         fn main() -> i64 {
             handle Tell in {
                 handle Ask in { Ask::ask() } with {
                     return v => v,
                     ask(k) => {
                         let b = k(1);
                         let a = handle Tell in { Tell::tell(1) } with {
                             return v => v,
                             tell(v, k) => k(v),
                         };
                         k(a)
                     },
                 }
             } with {
                 return v => v,
                 tell(v, k) => k(v),
             }
         }",
        false,
    ),
    // A reserved receiver may read its own scalar element, including
    // through the conversions and arithmetic used in the audio mixer.
    (
        "fn run(inout s: Slice[u32], in x: Slice[u32], k: u64, gain: f32)
             eff [Fail[RuntimeError]] {
             s.set(k, s[k]);
             s.set(k, to_bits_f32((from_bits_f32(s[k]) + from_bits_f32(x[k])) * gain));
         }",
        true,
    ),
    // A conditional expression also reads through the receiver.
    (
        "fn run(inout s: ChunkSeq[u32], k: u64) eff [Fail[RuntimeError]] {
             s.set(k, if k == 0 { s[k] } else { 0 });
         }",
        true,
    ),
    // The same read is permitted after reserving an ordinary argument.
    (
        "fn put(inout s: Slice[u32], value: u32) {}
         fn run(inout s: Slice[u32]) eff [Fail[RuntimeError]] {
             put(inout s, s[0]);
         }",
        true,
    ),
    // An element read does not excuse a nested loan in its index.
    (
        "fn index(inout s: Slice[u32]) -> u64 { 0 }
         fn run(inout s: Slice[u32]) eff [Fail[RuntimeError]] {
             s.set(0, s[index(inout s)]);
         }",
        false,
    ),
    // Nor can another operand upgrade the reserved receiver to a write.
    (
        "fn value(inout s: Slice[u32]) -> u32 { 0 }
         fn run(inout s: Slice[u32]) eff [Fail[RuntimeError]] {
             s.set(0, wrapping_add(s[0], value(inout s)));
         }",
        false,
    ),
    // Disjoint views of one sequence split at a shared bound.
    (
        "fn split(inout low: Slice[u64], inout high: Slice[u64]) {}
         fn run() {
             let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
             let mid: u64 = 1;
             let n = s.len();
             split(inout s[0..mid], inout s[mid..n]);
         }",
        true,
    ),
    // Every pair involving an exclusive loan must be disjoint, including
    // non-neighbors. The two shared intervals may overlap.
    (
        "fn partition(inout left: Slice[u32], in a: Slice[u32], in b: Slice[u32], inout right: Slice[u32]) {}
         fn run(inout s: Slice[u32]) {
             partition(inout s[0..4], in s[4..9], in s[8..12], inout s[12..16]);
         }",
        true,
    ),
    // A gap in reverse argument order.
    (
        "fn split(inout a: Slice[u64], inout b: Slice[u64]) {}
         fn run(inout s: Slice[u64]) {
             split(inout s[8..10], inout s[0..2]);
         }",
        true,
    ),
    // A shared view that reaches into an exclusive one.
    (
        "fn split(inout a: Slice[u64], in b: Slice[u64]) {}
         fn run(inout s: Slice[u64]) {
             split(inout s[0..9], in s[8..10]);
         }",
        false,
    ),
    // Unrelated dynamic bounds do not prove an ordering.
    (
        "fn split(inout a: Slice[u64], inout b: Slice[u64]) {}
         fn run(inout s: Slice[u64], a: u64, b: u64) {
             split(inout s[0..a], inout s[b..10]);
         }",
        false,
    ),
    // Equal segments still name the same place, even when empty.
    (
        "fn split(inout a: Slice[u64], inout b: Slice[u64]) {}
         fn run(inout s: Slice[u64]) {
             split(inout s[4..4], inout s[4..4]);
         }",
        false,
    ),
    // Disjointness cannot authorize writes through a shared parameter.
    (
        "fn split(inout a: Slice[u64], inout b: Slice[u64]) {}
         fn run(in s: Slice[u64]) {
             split(inout s[0..8], inout s[9..10]);
         }",
        false,
    ),
    // Overlapping intervals.
    (
        "fn split(inout low: Slice[u64], inout high: Slice[u64]) {}
         fn run() {
             let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
             let mid: u64 = 1;
             let n = s.len();
             split(inout s[0..mid], inout s[0..n]);
         }",
        false,
    ),
    // The shared bound is itself lent `inout` by the call.
    (
        "fn three(inout low: Slice[u64], inout high: Slice[u64], inout bound: u64) {}
         fn run() {
             let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
             let mut mid: u64 = 1;
             let n = s.len();
             three(inout s[0..mid], inout s[mid..n], inout mid);
         }",
        false,
    ),
    // Byte reads of a text or a byte slice read the receiver.
    (
        "fn last(in s: Str) -> u64 {
             match s.try_byte_at(s.len()) {
                 Option::Some(b) => 1,
                 Option::None => 2,
             }
         }",
        true,
    ),
    (
        "fn word(in s: Slice[u8], at: u64) -> u64 {
             match s.try_read_u32_be(at) {
                 Option::Some(v) => 1,
                 Option::None => 2,
             }
         }",
        true,
    ),
    // A write through a shared slice parameter.
    (
        "fn poke(in s: Slice[u8], at: u64) -> bool { s.try_write_u32_be(at, 1) }",
        false,
    ),
    // A comparison with a text operand borrows both operands.
    (
        "fn same(sink a: String, in b: Str) -> u64 {
             let x: u64 = if a == b { 1 } else { 2 };
             let y: u64 = if a == b { 3 } else { 4 };
             wrapping_add(x, y)
         }",
        true,
    ),
    // Region operations take their operands as values.
    (
        "fn main() -> i64 { region r(40) { let x = r.box(5); r.get(x) } }",
        true,
    ),
    (
        "fn main() -> i64 { region r(40) { let x = r.box(5); r.set(inout x, 6); 0 } }",
        false,
    ),
    // A projected parameter lends only its declared paths: `config` is free.
    (
        "copy struct Broker {
             index: u64,
             metrics: u64,
             config: u64
         }
         fn append(inout broker.{index, metrics}: Broker, in config: u64) {
             broker.index = wrapping_add(broker.index, config);
             broker.metrics = wrapping_add(broker.metrics, 1);
         }
         fn main() -> u64 {
             let mut broker = Broker { index: 1, metrics: 0, config: 41 };
             append(inout broker, in broker.config);
             broker.index
         }",
        true,
    ),
    // E0300: a projection that is not a field of the parameter.
    (
        "copy struct Broker {
             index: u64,
             metrics: u64,
             config: u64
         }
         fn append(inout broker.{index, nope}: Broker) {
             broker.index = wrapping_add(broker.index, 1);
         }
         fn main() -> u64 {
             let mut broker = Broker { index: 1, metrics: 0, config: 41 };
             append(inout broker);
             broker.index
         }",
        false,
    ),
    // E0301: overlapping projections.
    (
        "copy struct Broker {
             index: u64,
             metrics: u64,
             config: u64
         }
         fn append(inout broker.{index, index}: Broker) {
             broker.index = wrapping_add(broker.index, 1);
         }
         fn main() -> u64 {
             let mut broker = Broker { index: 1, metrics: 0, config: 41 };
             append(inout broker);
             broker.index
         }",
        false,
    ),
    // E0304: a use of the parameter outside its declared paths.
    (
        "copy struct Broker {
             index: u64,
             metrics: u64,
             config: u64
         }
         fn append(inout broker.{index}: Broker) {
             broker.index = wrapping_add(broker.index, broker.config);
         }
         fn main() -> u64 {
             let mut broker = Broker { index: 1, metrics: 0, config: 41 };
             append(inout broker);
             broker.index
         }",
        false,
    ),
    // Two arguments lend one place through the same projected path.
    (
        "copy struct Broker {
             index: u64,
             metrics: u64,
             config: u64
         }
         fn bump(inout a.{index}: Broker, inout b.{index}: Broker) {
             a.index = wrapping_add(a.index, 1);
             b.index = wrapping_add(b.index, 1);
         }
         fn main() -> u64 {
             let mut broker = Broker { index: 1, metrics: 0, config: 41 };
             bump(inout broker, inout broker);
             broker.index
         }",
        false,
    ),
    // Two arguments lend one place through disjoint projected paths.
    (
        "copy struct Broker {
             index: u64,
             metrics: u64,
             config: u64
         }
         fn bump(inout a.{index}: Broker, inout b.{metrics}: Broker) {
             a.index = wrapping_add(a.index, 1);
             b.metrics = wrapping_add(b.metrics, 1);
         }
         fn main() -> u64 {
             let mut broker = Broker { index: 1, metrics: 0, config: 41 };
             bump(inout broker, inout broker);
             broker.index
         }",
        true,
    ),
    // A watermark is consumed by rewind.
    (
        "         fn main() -> i64 {
             region r(64) {
                 let m = r.checkpoint();
                 let b = r.box(2);
                 r.rewind(sink m);
                 7
             }
         }",
        true,
    ),
    // A linear payload moved into a box and taken back out.
    (
        "linear struct Cell {
             v: i64
         }
         fn main() -> i64 {
             region r(64) {
                 let b = r.box(Cell { v: 4 });
                 let Cell { v } = r.take(sink b);
                 v
             }
         }",
        true,
    ),
    // A watermark that is never consumed.
    (
        "         fn main() -> i64 {
             region r(64) {
                 let m = r.checkpoint();
                 7
             }
         }",
        false,
    ),
    // A watermark consumed twice.
    (
        "         fn main() -> i64 {
             region r(64) {
                 let m = r.checkpoint();
                 r.rewind(sink m);
                 r.commit(sink m);
                 7
             }
         }",
        false,
    ),
    // A linear payload moved into two boxes.
    (
        "linear struct Cell {
             v: i64
         }
         fn main() -> i64 {
             region r(64) {
                 let c = Cell { v: 4 };
                 let a = r.box(c);
                 let b = r.box(c);
                 let Cell { v } = r.take(sink a);
                 let Cell { v: w } = r.take(sink b);
                 wrapping_add(v, w)
             }
         }",
        false,
    ),
    // A taken linear payload that is dropped.
    (
        "linear struct Cell {
             v: i64
         }
         fn main() -> i64 {
             region r(64) {
                 let a = r.box(Cell { v: 4 });
                 r.take(sink a);
                 7
             }
         }",
        false,
    ),
    // A sequence of linear elements, drained.
    (
        "linear struct Ticket {
             id: u64
         }
         fn redeem(sink t: Ticket) -> u64 {
             let Ticket { id } = t;
             id
         }
         fn run() -> u64 eff [Fail[RuntimeError]] {
             let mut s: ChunkSeq[Ticket] = ChunkSeq::new[Ticket]();
             s.push(Ticket { id: 3 });
             let mut spare: ChunkSeq[u64] = ChunkSeq::new[u64]();
             spare.push(1);
             let n = match s.pop() {
                 Option::Some(t) => redeem(sink t),
                 Option::None => 0,
             };
             ChunkSeq::finish(sink s);
             wrapping_add(n, spare.len())
         }
         fn main() -> u64 {
             handle Fail[RuntimeError] in {
                 run()
             } with {
                 return x => x,
                 raise(e, k) => 0,
             }
         }",
        true,
    ),
    // A sequence of linear elements that is dropped.
    (
        "linear struct Ticket {
             id: u64
         }
         fn main() -> u64 {
             let mut s: ChunkSeq[Ticket] = ChunkSeq::new[Ticket]();
             s.push(Ticket { id: 3 });
             0
         }",
        false,
    ),
    // A popped linear element that is dropped.
    (
        "linear struct Ticket {
             id: u64
         }
         fn main() -> u64 {
             let mut s: ChunkSeq[Ticket] = ChunkSeq::new[Ticket]();
             s.push(Ticket { id: 3 });
             let n = match s.pop() {
                 Option::Some(t) => 1,
                 Option::None => 0,
             };
             ChunkSeq::finish(sink s);
             n
         }",
        false,
    ),
    // A linear element pushed twice.
    (
        "linear struct Ticket {
             id: u64
         }
         fn main() -> u64 {
             let mut s: ChunkSeq[Ticket] = ChunkSeq::new[Ticket]();
             let t = Ticket { id: 3 };
             s.push(t);
             s.push(t);
             ChunkSeq::finish(sink s);
             0
         }",
        false,
    ),
    // Vector intrinsics borrow their text operand: it can be read again.
    (
        "         fn count(s: String, offset: u64) -> u64 eff [Isa[Baseline128]] {
             let bytes = Vec::load_masked[u8, 16](s, offset);
             let live = Mask::in_bounds[u8, 16](s, offset);
             wrapping_add(Mask::count(live), Mask::count(Vec::lt(bytes, Vec::splat[u8, 16](32))))
         }
         fn main() -> u64 {
             0
         }",
        true,
    ),
    // A text operand moved before the intrinsic that borrows it.
    (
        "         fn count(sink s: String, offset: u64) -> u64 eff [Isa[Baseline128]] {
             let kept = s;
             let live = Mask::in_bounds[u8, 16](s, offset);
             Mask::count(live)
         }
         fn main() -> u64 {
             0
         }",
        false,
    ),
    // A vector store lends a `mut` sequence.
    (
        "         fn fill(offset: u64) -> u64 eff [Isa[Baseline128], Fail[RuntimeError]] {
             let mut buffer: ChunkSeq[u8] = ChunkSeq::new[u8]();
             Vec::store(inout buffer, offset, Vec::splat[u8, 16](1));
             0
         }
         fn main() -> u64 {
             0
         }",
        true,
    ),
    // A vector store into a sequence bound without `mut`.
    (
        "         fn fill(offset: u64) -> u64 eff [Isa[Baseline128], Fail[RuntimeError]] {
             let buffer: ChunkSeq[u8] = ChunkSeq::new[u8]();
             Vec::store(inout buffer, offset, Vec::splat[u8, 16](1));
             0
         }
         fn main() -> u64 {
             0
         }",
        false,
    ),
    // A linear continuation resumed twice.
    (
        "linear effect Ask {
             fn ask() -> i64;
         }
         fn main() -> i64 {
             handle Ask in {
                 Ask::ask()
             } with {
                 return v => v,
                 ask(k) => wrapping_add(k(1), k(2)),
             }
         }",
        false,
    ),
    // A linear continuation never resumed.
    (
        "linear effect Ask {
             fn ask() -> i64;
         }
         fn main() -> i64 {
             handle Ask in {
                 Ask::ask()
             } with {
                 return v => v,
                 ask(k) => 5,
             }
         }",
        false,
    ),
    // The outer continuation resumed twice around an inner handler.
    (
        "linear effect Ask {
             fn ask() -> i64;
         }
         linear effect Tell {
             fn tell(sink v: i64) -> i64;
         }
         fn main() -> i64 {
             handle Ask in {
                 handle Tell in {
                     Tell::tell(Ask::ask())
                 } with {
                     return v => v,
                     tell(v, k) => k(v),
                 }
             } with {
                 return v => v,
                 ask(k) => wrapping_add(k(1), k(2)),
             }
         }",
        false,
    ),
    // A binding shadowed inside the argument that moves it (E0302, E0301).
    (
        "linear struct Ticket {
             id: u64
         }
         fn lend(in t: Ticket, sink u: Ticket) -> u64 {
             let Ticket { id } = u;
             id
         }
         fn main() -> u64 {
             let t = Ticket { id: 1 };
             let n = lend(t, {
                 let t = Ticket { id: 2 };
                 t
             });
             let Ticket { id } = t;
             wrapping_add(n, id)
         }",
        false,
    ),
    // The same binding lent and moved by one call.
    (
        "linear struct Ticket {
             id: u64
         }
         fn lend(in t: Ticket, sink u: Ticket) -> u64 {
             let Ticket { id } = u;
             id
         }
         fn main() -> u64 {
             let t = Ticket { id: 1 };
             lend(t, t)
         }",
        false,
    ),
];

#[test]
fn ownership_rules_certify_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, (source, accepted)) in OWNERSHIP_RULE_SOURCES.iter().enumerate() {
        let name = format!("ownership rule {i}");
        tally.compare(&name, source);
        let rows = rust(source).expect(source);
        assert_eq!(rows.is_empty(), *accepted, "{name}: {rows:?}");
        let answer = vesper(source);
        let certified = answer == Answer::Declined(CERTIFIED.into());
        assert_eq!(certified, *accepted, "{name}: {source}: {answer:?}");
    }
    tally.report("ownership rule sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// Specialization errors preserve the original source span and help text.
#[test]
fn region_argument_diagnostics_match_rust() {
    for source in [
        include_str!("regions/reject_capture.ves"),
        include_str!("regions/reject_repeated.ves"),
    ] {
        let expected = rust(source).unwrap();
        assert_eq!(expected.len(), 1);
        assert_eq!(expected[0].code, "E0799");
        assert_eq!(vesper(source), Answer::Rows(rows_of(&expected)), "{source}");
        assert_eq!(
            vesper_fields(source).unwrap(),
            hybrid_fields(&expected),
            "{source}"
        );
    }
}

// Require both the rendered rows and the exact byte encoding used by
// the driver. In particular, a bad read precedes the unconsumed-binding
// diagnostic, and multiple live handles are reported in name order.
#[test]
fn region_ownership_diagnostics_match_rust() {
    let sources = [
        include_str!("regions/reject_live.ves"),
        // A region body forbids jumps. It does not create an argument
        // loan that would make a shadowing diagnostic ambiguous.
        "fn main() -> i64 { region r { let m = r.checkpoint(); let n = r.checkpoint(); let m = n; r.rewind(sink m); 0 } }",
        "fn main() -> i64 { region r { let m = r.checkpoint(); let m = r.checkpoint(); r.rewind(sink m); 0 } }",
        "fn main() -> i64 { region r { let m = r.checkpoint(); let n = r.checkpoint(); let m = n; 0 } }",
        "linear struct T { v: i64 }
         fn main() -> i64 { region r {
             let z = r.ref(T { v: 9 }); let a = r.box(T { v: 33 });
             let mark = r.checkpoint(); r.rewind(sink mark);
             let T { v: x } = r.take(sink z); let T { v: y } = r.take(sink a); x +% y
         } }",
        "linear struct T { v: i64 }
         fn main() -> i64 { region r {
             let b = r.box(T { v: 1 }); let T { v } = r.get(b); v
         } }",
        "linear struct T { v: i64 }
         fn main() -> i64 { region r {
             let b = r.box(T { v: 1 }); let T { v } = *b;
             let T { v: _ } = r.take(sink b); v
         } }",
        "affine struct A { v: i64 }
         fn main() -> i64 { region r {
             let b = r.box(A { v: 1 }); let c = b; let A { v } = r.take(sink b); v
         } }",
        "fn main() -> i64 { region r { let m = r.checkpoint(); m }; 0 }",
        "fn main() -> i64 { let x = region r { 1 }; region q { r.box(1); 0 } }",
        "fn leak() -> RegionBox[r, i64] { 0 } fn main() -> i64 { 0 }",
        "fn main() -> (i64, Watermark[r]) { region r { (1, r.checkpoint()) } }",
        "fn main() -> i64 { handle r: Region in { 1 } with { return x => x, } }",
        "fn main() -> i64 { region r { r.frob(1); 0 } }",
        "fn main() -> i64 { region r { r.box(1, 2); 0 } }",
    ];
    let mut tally = Tally::default();
    for (i, source) in sources.iter().enumerate() {
        tally.compare(&format!("region diagnostic {i}"), source);
    }
    tally.report("region ownership");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert_eq!(tally.matched, sources.len(), "{:?}", tally.declined);
}

/// Corpus programs with `inout` projections, linear region handles or linear
/// sequence elements that Rust accepts certify.
const OWNERSHIP_PROGRAMS: &[&str] = &[
    "tests/fixtures/lean_extract/generator_captured_callback.ves",
    "tests/fixtures/lean_extract/generator_residual_callback.ves",
    "tests/fixtures/vector/json_escape.ves",
    "tests/fixtures/regions/commit_reclaim.ves",
    "tests/fixtures/regions/accounting.ves",
    "tests/fixtures/regions/linear_take.ves",
    "tests/fixtures/seq/linear_elements.ves",
    "examples/projections.ves",
    "tests/fixtures/highlight/abort_across_inout.ves",
    "tests/fixtures/highlight/wal_txn.ves",
    "tests/fixtures/verified_codegen/projections.ves",
];

#[test]
fn ownership_programs_certify() {
    // Read the named files directly: `single_files` thins the corpus by
    // CHECK_HARNESS_STRIDE (4 under Bazel), which can drop any of them.
    for wanted in OWNERSHIP_PROGRAMS {
        let source = std::fs::read_to_string(repo().join(wanted))
            .unwrap_or_else(|e| panic!("{wanted} is not readable: {e}"));
        assert_eq!(rust(&source).expect(wanted), vec![], "{wanted}");
        assert_eq!(
            vesper(&source),
            Answer::Declined(CERTIFIED.into()),
            "{wanted}"
        );
    }
}

/// `Trace` programs: the source and whether the front end follows it. The
/// chain answers a module that names `Trace` with `post-checks` when the walk
/// of the Beacon rules (E0750-E0754) follows every construct: the rules'
/// diagnostics then join the world's in `post_checks_from_source`
/// (tests/self_host_check_post_checks.rs compares those with Rust). A module
/// the walk cannot follow stays declined as `trace`.
const TRACE_SOURCES: &[(&str, bool)] = &[
    (
        "fn finish(sink s: ActiveSpan) -> u64 eff [Trace] { Trace::emit_ok(sink s, 1); 1 } fn main() -> u64 eff [Trace] { let s = Trace::start_span(1, \"a\"); finish(sink s) }",
        true,
    ),
    // The wrapped span is never finished: the ownership walk declines first.
    (
        "fn main() -> u64 eff [Trace] { let s = Trace::start_span(1, \"a\"); let w = Option::Some(s); 0 }",
        false,
    ),
    (
        "fn main() -> u64 eff [Trace] { let c = Trace::current_ctx(); 0 }",
        true,
    ),
    // A span stored in an ADT is E0750 at the item's span, which the walk
    // writes: followed.
    (
        "linear struct Hold { s: ActiveSpan } fn main() -> u64 eff [Trace] { 0 }",
        true,
    ),
    // A closure beside a span: its captures and result are not followed.
    (
        "fn main() -> u64 eff [Trace] { let s = Trace::start_span(1, \"a\"); let f = |x: u64| x; Trace::emit_ok(sink s, f(1)); 0 }",
        false,
    ),
];

#[test]
fn trace_programs_reach_post_checks_only_when_the_rules_are_followed() {
    let mut tally = Tally::default();
    for (i, (source, certified)) in TRACE_SOURCES.iter().enumerate() {
        let name = format!("trace {i}");
        tally.compare(&name, source);
        let answer = vesper(source);
        assert_eq!(
            answer == Answer::Declined(CERTIFIED.into()),
            *certified,
            "{name}: {source}: {answer:?}"
        );
    }
    for dir in ["accept", "reject"] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/trace_effects")
            .join(dir);
        for entry in std::fs::read_dir(root).unwrap() {
            let path = entry.unwrap().path();
            let source = std::fs::read_to_string(&path).unwrap();
            let answer = vesper(&source);
            let certified = answer == Answer::Declined(CERTIFIED.into());
            if path
                .file_name()
                .is_some_and(|n| n == "nested_calls.ves" || n == "with_parent.ves")
            {
                assert!(certified, "{}: {answer:?}", path.display());
            }
        }
    }
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

const TICKET_PRELUDE: &str = "linear struct Ticket {}
         fn consume(sink ticket: Ticket) {
             let Ticket {} = ticket;
         }
         fn peek(in ticket: Ticket) {}
         fn make() -> Ticket {
             Ticket {}
         }
         fn main() -> u64 {
             0
         }
         ";

/// Rust-rejected linear programs: the flag says whether Vesper must answer
/// with Rust's diagnostics (E0302 and E0303 with labels) instead of declining.
const OWNERSHIP_FINDING_SOURCES: &[(&str, bool)] = &[
    // A linear parameter dropped at the end of the function (E0302).
    ("fn drop_it(sink ticket: Ticket) {}", true),
    // Two dropped parameters report in name order, not declaration order.
    (
        "fn drop_both(sink zed: Ticket, sink alpha: Ticket) {}",
        true,
    ),
    // One of two parameters consumed.
    (
        "fn drop_one(sink zed: Ticket, sink alpha: Ticket) {
             consume(sink zed);
         }",
        true,
    ),
    // A linear local dropped at the end of its function body.
    (
        "fn drop_local() {
             let t = make();
         }",
        true,
    ),
    // A linear local dropped at the end of an inner block, with the outer
    // parameter consumed.
    (
        "fn drop_inner(sink ticket: Ticket) {
             {
                 let inner = make();
             };
             consume(sink ticket);
         }",
        true,
    ),
    // A linear binding moved twice (E0303).
    (
        "fn twice(sink ticket: Ticket) {
             consume(sink ticket);
             consume(sink ticket);
         }",
        true,
    ),
    // Moved, then borrowed.
    (
        "fn moved_then_peeked(sink ticket: Ticket) {
             consume(sink ticket);
             peek(in ticket);
         }",
        true,
    ),
    // Moved three times: two reports, both labelled with the first move.
    (
        "fn thrice(sink ticket: Ticket) {
             consume(sink ticket);
             consume(sink ticket);
             consume(sink ticket);
         }",
        true,
    ),
    // A linear local moved twice.
    (
        "fn local_twice() {
             let t = make();
             consume(sink t);
             consume(sink t);
         }",
        true,
    ),
    // Consumed on the then-branch only (E0309).
    (
        "fn one_branch(sink ticket: Ticket, flag: bool) {
             if flag {
                 consume(sink ticket);
             }
         }",
        true,
    ),
    // Consumed on the else-branch only.
    (
        "fn else_branch(sink ticket: Ticket, flag: bool) {
             if flag {
             } else {
                 consume(sink ticket);
             }
         }",
        true,
    ),
    // Consumed on one branch, then used again (E0309, then E0303).
    (
        "fn used_after(sink ticket: Ticket, flag: bool) {
             if flag {
                 consume(sink ticket);
             }
             consume(sink ticket);
         }",
        true,
    ),
    // Two bindings disagreeing at one `if` report in name order.
    (
        "fn two(sink zed: Ticket, sink alpha: Ticket, flag: bool) {
             if flag {
                 consume(sink zed);
                 consume(sink alpha);
             }
         }",
        true,
    ),
    // Both branches consume, then a use: the earlier causes are two (declines).
    (
        "fn both_then_use(sink ticket: Ticket, flag: bool) {
             if flag {
                 consume(sink ticket);
             } else {
                 consume(sink ticket);
             }
             consume(sink ticket);
         }",
        false,
    ),
    // A moved binding used again inside a branch (declines).
    (
        "fn inside(sink ticket: Ticket, flag: bool) {
             consume(sink ticket);
             if flag {
                 consume(sink ticket);
             }
         }",
        false,
    ),
    // A nested `if`.
    (
        "fn nested(sink ticket: Ticket, a: bool, b: bool) {
             if a {
                 if b {
                     consume(sink ticket);
                 }
             } else {
                 consume(sink ticket);
             }
         }",
        true,
    ),
    // A local consumed on one branch.
    (
        "fn local(flag: bool) {
             let t = make();
             if flag {
                 consume(sink t);
             }
         }",
        true,
    ),
    // Consumed on some arms of a `match` only (not modelled: declines).
    (
        "fn arms(sink ticket: Ticket, n: u64) {
             match n {
                 0 => consume(sink ticket),
                 _ => {},
             }
         }",
        false,
    ),
    // A correct program next to a dropped one.
    (
        "fn fine(sink ticket: Ticket) {
             consume(sink ticket);
         }
         fn dropped(sink ticket: Ticket) {}",
        true,
    ),
];

#[test]
fn ownership_findings_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, (body, answered)) in OWNERSHIP_FINDING_SOURCES.iter().enumerate() {
        let source = format!("{TICKET_PRELUDE}{body}");
        let name = format!("ownership finding {i}");
        tally.compare(&name, &source);
        let rows = rust(&source).expect(&source);
        assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
        let answer = vesper(&source);
        if *answered {
            assert_eq!(answer, Answer::Rows(rows_of(&rows)), "{name}: {source}");
        } else {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        }
    }
    tally.report("ownership finding sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

const TOKEN_PRELUDE: &str = "struct Token { id: i64 }
         fn take(sink token: Token) {}
         fn peek(in token: Token) {}
         fn make() -> Token {
             Token { id: 1 }
         }
         fn call(sink f: fn() -> i64) -> i64 {
             f()
         }
         fn main() {}
         ";

/// Rust-rejected affine programs: the flag says whether Vesper must answer
/// with Rust's diagnostics (E0303 with labels) instead of declining.
const AFFINE_FINDING_SOURCES: &[(&str, bool)] = &[
    // A binding moved twice.
    (
        "fn twice(sink token: Token) {
             take(sink token);
             take(sink token);
         }",
        true,
    ),
    // A local moved twice.
    (
        "fn local_twice() {
             let token = make();
             take(sink token);
             take(sink token);
         }",
        true,
    ),
    // Moved, then borrowed.
    (
        "fn moved_then_peeked(sink token: Token) {
             take(sink token);
             peek(in token);
         }",
        true,
    ),
    // Borrowed, then moved twice.
    (
        "fn peeked_then_twice(sink token: Token) {
             peek(in token);
             take(sink token);
             take(sink token);
         }",
        true,
    ),
    // Moved three times: both later uses name the first move.
    (
        "fn thrice(sink token: Token) {
             take(sink token);
             take(sink token);
             take(sink token);
         }",
        true,
    ),
    // Two bindings, reports interleaved in source order.
    (
        "fn pair(sink a: Token, sink b: Token) {
             take(sink a);
             take(sink b);
             take(sink b);
             take(sink a);
         }",
        true,
    ),
    // A function value called twice.
    (
        "fn bad(sink f: fn() -> i64) {
             let first = f();
             let second = f();
         }",
        true,
    ),
    // A moved binding read through a field.
    (
        "fn field(sink token: Token) -> i64 {
             take(sink token);
             token.id
         }",
        true,
    ),
    // Moved in one branch, used after the branches.
    (
        "fn branch(sink token: Token, flag: bool) {
             if flag {
                 take(sink token);
             }
             peek(in token);
         }",
        false,
    ),
    // Moved inside a loop.
    (
        "fn looped(sink token: Token) {
             for i in 0..2 {
                 take(sink token);
             }
         }",
        true,
    ),
    // The same binding as two arguments of one call (E0301 first).
    (
        "fn both(sink first: Token, sink second: Token) {}
         fn overlap(sink token: Token) {
             both(sink token, sink token);
         }",
        false,
    ),
    // A move and a borrow in one call.
    (
        "fn mixed(sink first: Token, in second: Token) {}
         fn overlap(sink token: Token) {
             mixed(sink token, in token);
         }",
        false,
    ),
    // Moved twice in one function and again in another.
    (
        "fn first(sink token: Token) {
             take(sink token);
             take(sink token);
         }
         fn second(sink token: Token) {
             take(sink token);
             peek(in token);
         }",
        true,
    ),
];

#[test]
fn suspended_linear_local_matches_rust() {
    let source = "linear struct Token {}
        fn finish(sink token: Token) { let Token {} = token; }
        gen fn items() -> u64 {
            let token: Token = Token {};
            yield 1;
            finish(sink token);
        }";
    let rows = rust(source).expect(source);
    assert!(rows.iter().any(|d| d.code == "E0321"));
    assert_eq!(vesper(source), Answer::Rows(rows_of(&rows)));
}

#[test]
fn affine_findings_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, (body, answered)) in AFFINE_FINDING_SOURCES.iter().enumerate() {
        let source = format!("{TOKEN_PRELUDE}{body}");
        let name = format!("affine finding {i}");
        tally.compare(&name, &source);
        let rows = rust(&source).expect(&source);
        assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
        let answer = vesper(&source);
        if *answered {
            assert_eq!(answer, Answer::Rows(rows_of(&rows)), "{name}: {source}");
        } else {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        }
    }
    tally.report("affine finding sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// Rust-rejected programs that mutate a `let` binding without `mut` (E0313):
/// the flag says whether Vesper must answer with Rust's rows.
const FROZEN_FINDING_SOURCES: &[(&str, bool)] = &[
    // An assignment.
    (
        "fn main() -> i64 {
             let total = 0;
             total = wrapping_add(total, 1);
             total
         }",
        true,
    ),
    // An assignment in a loop.
    (
        "fn main() -> i64 {
             let total = 0;
             for i in 0..3 {
                 total = wrapping_add(total, i);
             }
             total
         }",
        true,
    ),
    // An explicit `inout` argument.
    (
        "fn bump(inout x: i64) {
             x = wrapping_add(x, 1);
         }
         fn main() -> i64 {
             let x = 1;
             bump(inout x);
             x
         }",
        true,
    ),
    // Two mutations, in source order.
    (
        "fn bump(inout x: i64) {
             x = wrapping_add(x, 1);
         }
         fn main() -> i64 {
             let a = 1;
             let b = 2;
             bump(inout b);
             a = 3;
             wrapping_add(a, b)
         }",
        true,
    ),
    // A shadowed mutable binding next to a frozen one of the same name.
    (
        "fn main() -> i64 {
             let x = 1;
             {
                 let mut x = 2;
                 x = 3;
             };
             x = 4;
             x
         }",
        true,
    ),
    // A field of a frozen record.
    (
        "copy struct P { a: i64 }
         fn main() -> i64 {
             let p = P { a: 1 };
             p.a = 2;
             p.a
         }",
        true,
    ),
    // A method that lends its receiver `inout` (not modelled: declines).
    (
        "fn main() -> u64 {
             let v: ChunkSeq[u8] = ChunkSeq::new[u8]();
             v.push(1);
             v.len()
         }",
        false,
    ),
    // A mutation next to a use of an unrelated mutable binding.
    (
        "fn main() -> i64 {
             let mut n = 0;
             n = 1;
             let k = 2;
             k = n;
             k
         }",
        true,
    ),
];

#[test]
fn frozen_findings_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, (source, answered)) in FROZEN_FINDING_SOURCES.iter().enumerate() {
        let name = format!("frozen finding {i}");
        tally.compare(&name, source);
        let rows = rust(source).expect(source);
        assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
        let answer = vesper(source);
        if *answered {
            assert_eq!(answer, Answer::Rows(rows_of(&rows)), "{name}: {source}");
        } else {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        }
    }
    tally.report("frozen finding sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

const LOAN_PRELUDE: &str = "struct Pair { a: u64 }
fn pair(inout a: u64, inout b: u64) {}
fn pair_struct(inout a: Pair, inout b: Pair) {}
fn bump(inout a: u64) -> u64 { a }
fn mix(inout a: u64, b: u64) {}
";

/// `f(in x)` for an `inout` parameter: Rust reports E0308 and, for a frozen
/// `let`, E0313 right after it. One pair answers; several interleave and
/// decline.
const MISMATCH_PRELUDE: &str = "fn target(inout x: i64) {}\n";

const MISMATCH_FINDING_SOURCES: &[(&str, bool)] = &[
    ("fn main() { let x = 1; target(in x); }", true),
    ("fn main() { let mut x = 1; target(in x); }", false),
    (
        "fn main() { let x = 1; target(in x); target(in x); }",
        false,
    ),
    ("fn main() { let x = 1; target(inout x); }", true),
    ("fn run(inout x: i64) { target(in x); }", false),
];

const LOAN_FINDING_SOURCES: &[(&str, bool)] = &[
    ("fn run(sink a: u64) { pair(inout a, inout a); }", true),
    ("fn run(inout a: u64) { pair(inout a, inout a); }", true),
    (
        "fn run(sink a: Pair) { pair_struct(inout a, inout a); }",
        true,
    ),
    (
        "fn run(sink a: u64, sink b: u64) { pair(inout a, inout b); }",
        false,
    ),
    (
        "fn run(sink a: u64) { pair(inout a, bump(inout a)); }",
        false,
    ),
    ("fn run(sink a: u64) { mix(inout a, bump(inout a)); }", true),
    (
        "fn run(inout a: u64) { mix(inout a, bump(inout a)); }",
        true,
    ),
    (
        "fn run(sink a: u64, sink b: u64) { mix(inout a, bump(inout b)); }",
        false,
    ),
    (
        "fn run(sink a: u64) { let x = bump(inout a); mix(inout a, x); }",
        false,
    ),
    (
        "fn run(sink a: u64) { mix(inout a, bump(inout a)); mix(inout a, bump(inout a)); }",
        false,
    ),
];

/// A record of fields a method call can read, write and view, for
/// [`FIELD_LOAN_SOURCES`]: the body of each case goes after it.
const FIELD_LOAN_PRELUDE: &str = "copy enum Mode { Idle, Busy }
enum Kind { Plain, Fancy }
struct Rig {
    mode: Mode,
    kind: Kind,
    count: u64,
    src: ChunkSeq[u8],
    dst: ChunkSeq[u8],
    name: Option[String],
}
impl Rig {
    fn peek(in self, i: u64) -> u8 { self.src.try_get(i).unwrap_or(0) }
    fn bump(inout self) -> u64 { self.count = wrapping_add(self.count, 1); self.count }
    fn total(in self) -> u64 { self.count }
}
";

/// Loans on field places, each with whether Rust accepts it (the accepted ones
/// must certify): an `inout` receiver reserves its place while the arguments
/// evaluate, so an argument that only reads, or views a disjoint field, is
/// fine; a match borrows a non-copy scrutinee place of a borrowed parameter (its
/// arms may still read the rest of the record), not a copy one.
const FIELD_LOAN_SOURCES: &[(&str, bool)] = &[
    ("fn run(inout r: Rig) { r.dst.push(r.peek(0)); }", true),
    (
        "fn run(inout r: Rig) { r.dst.push(r.peek(r.total())); }",
        true,
    ),
    (
        "fn run(inout r: Rig) { let _ = r.dst.try_copy_from(0, in r.src[0..2]); }",
        true,
    ),
    (
        "fn run(inout r: Rig) { match r.mode { Mode::Idle => { r.dst.push(1); }, Mode::Busy => { let _ = r.bump(); } } }",
        true,
    ),
    (
        "fn run(inout r: Rig) { match r.dst.try_get(0) { Option::Some(x) => { r.dst.push(x); }, Option::None => {} } }",
        true,
    ),
    (
        "fn run(inout r: Rig) { match r.kind { Kind::Plain => { r.src.push(1); }, Kind::Fancy => { r.dst.push(2); } } }",
        true,
    ),
    (
        "fn run(in r: Rig) -> u64 { match r.kind { Kind::Plain => r.count, Kind::Fancy => r.total() } }",
        true,
    ),
    (
        "fn run(sink r: Rig) { match r.kind { Kind::Plain => { r.src.push(1); }, Kind::Fancy => { let _ = r.total(); } } }",
        false,
    ),
    // A local shadowing a borrowed parameter is not that parameter.
    (
        "fn run(in r: Kind) { let r = Kind::Plain; match r { Kind::Plain => {}, Kind::Fancy => {} }; match r { Kind::Plain => {}, Kind::Fancy => {} }; }",
        false,
    ),
    (
        "fn run(sink r: Rig) { match r.kind { Kind::Plain => { r.src.push(1); }, Kind::Fancy => { r.dst.push(2); } } }",
        true,
    ),
    (
        "fn run(sink r: Rig) { match r.kind { Kind::Plain => { r.src.push(1); }, Kind::Fancy => { let _ = r.total(); } } }",
        false,
    ),
    (
        "fn run(sink r: Rig) { let k = r.kind; r.dst.push(1); match k { Kind::Plain => {}, Kind::Fancy => {} } }",
        true,
    ),
    (
        "fn run(sink r: Rig) { let k = r.kind; match r.kind { Kind::Plain => {}, Kind::Fancy => {} } }",
        false,
    ),
    (
        "fn run(sink r: Rig) { let k = r.kind; let g = |x: u64| r.count; }",
        false,
    ),
    (
        "fn run(inout r: Rig) { r.dst.push(wrapping_u8(r.bump())); }",
        false,
    ),
    (
        "fn run(inout r: Rig) { r.dst.push(r.peek(r.bump())); }",
        false,
    ),
    (
        "fn run(inout r: Rig) { let _ = r.dst.try_copy_from(0, in r.dst[0..2]); }",
        false,
    ),
    (
        "fn run(inout r: Rig) { match r.name { Option::Some(n) => { let _ = r.bump(); }, Option::None => {} } }",
        false,
    ),
    (
        "fn run(inout r: Rig) { match r.kind { Kind::Plain => { let _ = r.bump(); }, Kind::Fancy => {} } }",
        false,
    ),
    (
        "fn run(inout r: Rig) { match r.dst.try_get_mut(0) { Option::Some(x) => { r.dst.push(1); }, Option::None => {} } }",
        false,
    ),
];

#[test]
fn field_loans_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, (body, accepted)) in FIELD_LOAN_SOURCES.iter().enumerate() {
        let source = format!("{FIELD_LOAN_PRELUDE}{body}");
        let name = format!("field loan {i}");
        tally.compare(&name, &source);
        let rows = rust(&source).expect(&source);
        assert_eq!(rows.is_empty(), *accepted, "{name}: {rows:?}");
        let answer = vesper(&source);
        if *accepted {
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
        }
    }
    tally.report("field loan sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

#[test]
fn loan_findings_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, (body, answered)) in LOAN_FINDING_SOURCES.iter().enumerate() {
        let source = format!("{LOAN_PRELUDE}{body}");
        let name = format!("loan finding {i}");
        tally.compare(&name, &source);
        let rows = rust(&source).expect(&source);
        let answer = vesper(&source);
        if *answered {
            assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
            assert_eq!(answer, Answer::Rows(rows_of(&rows)), "{name}: {source}");
        } else if rows.is_empty() {
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?}"
            );
        }
    }
    tally.report("loan finding sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

#[test]
fn pass_mismatch_findings_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, (body, answered)) in MISMATCH_FINDING_SOURCES.iter().enumerate() {
        let source = format!("{MISMATCH_PRELUDE}{body}");
        let name = format!("pass mismatch {i}");
        tally.compare(&name, &source);
        let rows = rust(&source).expect(&source);
        let answer = vesper(&source);
        if *answered {
            assert_eq!(answer, Answer::Rows(rows_of(&rows)), "{name}: {source}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
        }
    }
    tally.report("pass mismatch sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// The sources of [`BUILTIN_TRAIT_SOURCES`] the chain computes (rows or a clean
/// world): a derive request that fails, an error of its own, or a call every
/// builtin conformance of which is concrete.
const MIN_BUILTIN_COMPUTED: usize = 32;

/// Programs that name the builtin `Eq`/`Ord`/`Hash`/`Ordering` (D of #5785):
/// derive requests that pass and fail, calls on scalars and derived structs,
/// user conformances beside the builtin ones, and user declarations of the
/// builtin names. Each matches Rust or declines; none may be called clean when
/// Rust reports an error.
const BUILTIN_TRAIT_SOURCES: &[&str] = &[
    "copy struct Point { x: i64, y: i64 } impl Ord for Point {} fn main() -> i64 { let a = Point { x: 1, y: 2 }; let b = Point { x: 1, y: 3 }; match Ord::cmp(a, b) { Less => 1, _ => 0 } }",
    "copy struct Span[K: Ord] { lo: K, hi: K } fn main() -> i64 { let s = Span { lo: 1, hi: 2 }; s.lo }",
    "copy struct Span[K: Ord] { lo: K, hi: K } fn main() -> f64 { let s = Span { lo: 1.0, hi: 2.0 }; s.lo }",
    "copy struct Span[K: Ord] { lo: K, hi: K } fn low(s: Span[f64]) -> f64 { s.lo } fn main() -> i64 { 0 }",
    "copy struct Span[K: Ord] { lo: K, hi: K } fn low[T: mod copy](s: Span[T]) -> T where T: Ord { s.lo } fn main() -> i64 { low(Span { lo: 1, hi: 2 }) }",
    "copy struct Span[K: Ord] { lo: K, hi: K } fn low[T: mod copy](s: Span[T]) -> T { s.lo } fn main() -> i64 { 0 }",
    "copy struct Span[K: Ord] { lo: K, hi: K } copy struct Both { s: Span[f64] } fn main() -> i64 { 0 }",
    "copy struct Point { x: i64, y: i64 } impl Ord for Point {} fn main() -> i64 { let a = Point { x: 1, y: 2 }; let b = Point { x: 1, y: 3 }; match a.cmp(b) { Less => 1, _ => 0 } }",
    "copy struct Point { x: i64, y: i64 } impl Eq for Point {} fn main() -> bool { let a = Point { x: 1, y: 2 }; a.eq(a) }",
    "copy struct Point { x: i64, y: i64 } impl Eq for Point {} impl Hash for Point {} fn main() -> u64 { let a = Point { x: 1, y: 2 }; if a.eq(a) { a.hash() } else { 0 } }",
    "copy struct Point { x: i64, y: i64 } impl Ord for Point {} fn main() -> i64 { let a = Point { x: 1, y: 2 }; Ord::cmp(a, 3) }",
    "copy struct Point { x: i64, y: i64 } fn main() -> i64 { let a = Point { x: 1, y: 2 }; match Ord::cmp(a, a) { Less => 1, _ => 0 } }",
    "fn main() -> i64 { let x: u64 = 3; match Ord::cmp(x, true) { Less => 1, _ => 0 } }",
    "fn main() -> bool { let x: u64 = 3; Eq::eq(x, 4) }",
    "fn main() -> u64 { Hash::hash(true) }",
    "fn main() -> u64 { let x: u8 = 3; Hash::hash(x) }",
    "fn main() -> u64 { let x: i64 = 0 - 3; Hash::hash(x) }",
    "fn main() -> bool { Eq::eq((), ()) }",
    "fn f() -> Ordering { Equal } fn main() -> i64 { match f() { Less => 1, _ => 0 } }",
    "fn f() -> Ordering { Equal } fn main() -> i64 { match f() { Less => 1 } }",
    "fn main() -> bool { let x: u64 = 3; Eq::eq(x, 4) } fn bad() -> u64 { true }",
    "copy struct Inner { v: i64 } impl Eq for Inner {} copy struct Outer { inner: Inner } impl Eq for Outer {} fn main() -> bool { let o = Outer { inner: Inner { v: 1 } }; o.eq(o) }",
    "copy struct Inner { v: i64 } copy struct Outer { inner: Inner } impl Eq for Outer {} fn main() -> bool { true }",
    "copy struct Reading { at: i64, value: f64 } impl Ord for Reading {} fn main() -> i64 { 0 }",
    "copy struct P { a: i64 } impl Ord for P {} impl Ord for P {} fn main() -> i64 { 0 }",
    "copy struct P { a: i64 } impl Ord for P {} impl Ord for P { fn cmp(in self, in other: P) -> Ordering { Equal } } fn main() -> i64 { 0 }",
    "copy struct P { a: i64 } impl Ord for P { fn cmp(in self, in other: P) -> Ordering { Equal } } fn main() -> i64 { let p = P { a: 1 }; match Ord::cmp(p, p) { Equal => 1, _ => 0 } }",
    "copy struct P { a: i64 } impl Ord for P { fn cmp(in self, in other: P) -> Ordering { true } } fn main() -> i64 { 0 }",
    "@derive(Eq, Ord, Hash) copy struct P { a: i64, b: bool } fn main() -> bool { let p = P { a: 1, b: true }; Eq::eq(p, p) }",
    "@derive(Ord) copy struct P { a: i64, b: f64 } fn main() -> i64 { 0 }",
    "copy struct Pair[T: mod copy] { a: T, b: T } impl Eq for Pair[i64] {} fn main() -> i64 { 0 }",
    "copy struct Pair[T: mod copy] { a: T, b: T } impl[T: mod copy] Eq for Pair[T] where T: Eq {} fn main() -> i64 { 0 }",
    "copy struct Pair[T: mod copy] { a: T, b: T } impl[T: mod copy] Eq for Pair[T] {} fn main() -> i64 { 0 }",
    "copy struct Pair[T: mod copy, U: mod copy] { a: T, b: U } impl[U: mod copy, T: mod copy] Eq for Pair[T, U] {} fn main() -> i64 { 0 }",
    "impl Eq for i64 {} fn main() -> i64 { 0 }",
    "impl Eq for (u8, u8) {} fn main() -> i64 { 0 }",
    "copy struct A { v: u8 } copy struct B { a: A, w: (u8, u32) } impl Eq for A {} impl Eq for B {} fn main() -> i64 { 0 }",
    "copy struct A { v: u8 } copy struct B { a: A, w: (u8, u32) } impl Eq for A {} impl Eq for B {} fn main() -> bool { let b = B { a: A { v: 1 }, w: (1, 2) }; Eq::eq(b, b) }",
    "copy struct A { v: u8 } copy struct B { a: A, w: (u8, u32) } impl Eq for A {} impl Eq for B {} fn main() -> bool { let b = B { a: A { v: 1 }, w: (1, 2) }; b.eq(b) } fn bad() -> u64 { true }",
    "copy struct A { v: u8 } impl Hash for A {} fn main() -> u64 { let a = A { v: 9 }; a.hash() }",
    "copy struct E0 { } impl Eq for E0 {} impl Ord for E0 {} impl Hash for E0 {} fn main() -> i64 { 0 }",
    "copy struct A { v: u8 } impl Eq for A {} fn main() -> bool { let a = A { v: 9 }; let b = a; a.eq(b) }",
    "struct A { v: String } impl Eq for A { fn eq(in self, in other: A) -> bool { true } } fn main() -> i64 { 0 }",
    "trait Ord { fn cmp(in self, in other: Self) -> bool; } impl Ord for u64 { fn cmp(in self, in other: u64) -> bool { true } } fn main() -> bool { let x: u64 = 3; x.cmp(4) }",
    "enum Ordering { Less, More } fn main() -> i64 { 0 }",
    "copy struct P { a: i64 } impl Ord for P {} fn same(in p: P, in q: P) -> bool { match Ord::cmp(p, q) { Equal => true, _ => false } } fn main() -> bool { let p = P { a: 1 }; same(p, p) }",
    "fn same[T: mod copy](in a: T, in b: T) -> bool where T: Eq { a.eq(b) } fn main() -> bool { same((1, 2), (1, 2)) }",
    "fn lt[T: mod copy](in a: T, in b: T) -> bool where T: Ord { match a.cmp(b) { Less => true, _ => false } } fn main() -> bool { lt((1, true, 3), (1, true, 4)) }",
    "fn lt[T: mod copy](in a: T, in b: T) -> bool where T: Ord { match a.cmp(b) { Less => true, _ => false } } fn main() -> bool { lt((1, 2.0), (1, 3.0)) }",
    "fn digest[T: mod copy](in x: T) -> u64 where T: Hash { x.hash() } fn main() -> u64 { digest(((1, 2), 3)) }",
    "fn digest[T: mod copy](in x: T) -> u64 where T: Hash { x.hash() } fn main() -> u64 { digest((1, 2, 3, 4)) } fn bad() -> u64 { true }",
    "copy struct P { a: i64 } impl Ord for P {} fn lt[T: mod copy](in a: T, in b: T) -> bool where T: Ord { match a.cmp(b) { Less => true, _ => false } } fn main() -> bool { lt((P { a: 1 }, 2), (P { a: 1 }, 3)) }",
    "fn digest[T: mod copy](in x: T) -> u64 where T: Hash { x.hash() } fn main() -> u64 { let t = (1, 2); wrapping_add(digest(7), t.hash()) }",
    "fn same[T: mod copy](in a: T, in b: T) -> bool where T: Eq { a.eq(b) } fn main() -> bool { same((1, 2), (1, true)) }",
    "fn main() -> i64 { let s = \"Ord::cmp\"; 0 }",
    "fn main() -> i64 { 0 }",
];

#[test]
fn builtin_trait_programs_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in BUILTIN_TRAIT_SOURCES.iter().enumerate() {
        tally.compare(&format!("builtin source {i}"), source);
    }
    tally.report("builtin trait sources");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    let computed = tally.matched + tally.declined.get(CERTIFIED).copied().unwrap_or(0);
    assert!(
        computed >= MIN_BUILTIN_COMPUTED,
        "{computed} computed: {:?}",
        tally.declined
    );
}

/// The fixtures that use the builtin traits: every rejection matches Rust
/// exactly.
#[test]
fn builtin_trait_fixtures_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut valid = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (name, source) in ves_files("tests/fixtures/bounded_generics") {
        valid.compare(&name, &source);
    }
    valid.report("bounded generics fixtures");
    let mut rejected = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (name, source) in ves_files("tests/fixtures/bounded_generics/reject") {
        rejected.compare(&name, &source);
    }
    rejected.report("rejected bounded generics fixtures");
    assert_eq!(valid.unparsed + rejected.unparsed, 0);
    assert!(valid.differ.is_empty(), "{:#?}", valid.differ);
    assert!(rejected.differ.is_empty(), "{:#?}", rejected.differ);
    let certified = valid.matched + valid.declined.get(CERTIFIED).copied().unwrap_or(0);
    assert!(
        certified >= MIN_BOUNDED_FIXTURES_CERTIFIED,
        "{certified} certified: {:?}",
        valid.declined
    );
    assert!(
        rejected.matched >= MIN_DERIVE_REJECTS_MATCHED,
        "{} matched: {:?}",
        rejected.matched,
        rejected.declined
    );
}

/// `max`, `sorted` and `hash`: bounds over the builtin traits, a derived
/// conformance, and the tuples' generic conformances; `generator_scoped_pair`,
/// `_rows` and `_shadow`: row generics on traits and scoped capability rows.
const MIN_BOUNDED_FIXTURES_CERTIFIED: usize = 8;

/// Every fixture of `bounded_generics/reject`: the derive rejections and the
/// monomorphization errors (E0607 function value and uninferable argument,
/// E0608 missing bound, conformance or derive, E0615 polymorphic recursion).
const MIN_DERIVE_REJECTS_MATCHED: usize = 15;

const PARAM_PRELUDE: &str = "linear struct Ticket {}
struct Point { a: i64 }
fn take(sink ticket: Ticket) { let Ticket {} = ticket; }
";

const PARAM_FINDING_SOURCES: &[(&str, bool)] = &[
    ("fn bad(x: i64) { x = 1; }", true),
    ("fn bad(x: i64) { x += 1; }", false),
    ("fn bad(x: i64) -> i64 { x = 1; x }", true),
    ("fn bad(x: i64) { x = 1; x = 2; }", true),
    ("fn bad(p: Point) { p.a = 1; }", false),
    ("fn bad(ticket: Ticket) -> Ticket { ticket }", true),
    ("fn bad(inout ticket: Ticket) -> Ticket { ticket }", true),
    ("fn bad(ticket: Ticket) { take(sink ticket); }", true),
    (
        "fn bad(ticket: Ticket) { take(sink ticket); take(sink ticket); }",
        false,
    ),
    (
        "fn bad(ticket: Ticket, c: bool) { if c { take(sink ticket); } }",
        false,
    ),
];

#[test]
fn param_findings_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, (body, answered)) in PARAM_FINDING_SOURCES.iter().enumerate() {
        let source = format!("{PARAM_PRELUDE}{body}");
        let name = format!("param finding {i}");
        tally.compare(&name, &source);
        let rows = rust(&source).expect(&source);
        assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
        let answer = vesper(&source);
        if *answered {
            assert_eq!(answer, Answer::Rows(rows_of(&rows)), "{name}: {source}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?}"
            );
        }
    }
    tally.report("param finding sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

const ABORT_PRELUDE: &str = "linear struct Ticket {}
         fn consume(sink ticket: Ticket) {
             let Ticket {} = ticket;
         }
         fn make() -> Ticket {
             Ticket {}
         }
         effect Log {
             fn log(n: u64);
         }
         fn effectful() eff [Fail[i64]] {}
         fn may(n: u64) -> u64 eff [Fail[u32]] {
             if n == 0 { Fail::raise(7) } else { n }
         }
         fn both() eff [Fail[i64], Log] {}
         fn main() {}
         ";

/// Rust-rejected programs with an abortable checkpoint over a live linear
/// value (E0402): the flag says whether Vesper must answer with Rust's rows.
const ABORT_FINDING_SOURCES: &[(&str, bool)] = &[
    // A call that may fail while a parameter is live.
    (
        "fn bad(sink ticket: Ticket) eff [Fail[i64]] {
             effectful();
             consume(sink ticket);
         }",
        true,
    ),
    // Two live bindings report in name order.
    (
        "fn two(sink zed: Ticket, sink alpha: Ticket) eff [Fail[i64]] {
             effectful();
             consume(sink zed);
             consume(sink alpha);
         }",
        true,
    ),
    // A local, and a call whose result is used.
    (
        "fn local() -> u64 eff [Fail[u32]] {
             let t = make();
             let n = may(1);
             consume(sink t);
             n
         }",
        true,
    ),
    // Two checkpoints over one live binding.
    (
        "fn twice(sink ticket: Ticket) eff [Fail[i64]] {
             effectful();
             effectful();
             consume(sink ticket);
         }",
        true,
    ),
    // The raise operation itself.
    (
        "fn raise(sink ticket: Ticket) -> u64 eff [Fail[u32]] {
             let n = Fail::raise(1);
             consume(sink ticket);
             n
         }",
        true,
    ),
    // No checkpoint while the binding is live: accepted shape next to a bad one.
    (
        "fn fine(sink ticket: Ticket) eff [Fail[i64]] {
             consume(sink ticket);
             effectful();
         }
         fn bad(sink ticket: Ticket) eff [Fail[i64]] {
             effectful();
             consume(sink ticket);
         }",
        true,
    ),
    // A branch that raises (type `Never`) does not disagree with the other.
    (
        "fn branch(sink ticket: Ticket, flag: bool) -> u64 eff [Fail[u32]] {
             if flag {
                 Fail::raise(0)
             } else {
                 consume(sink ticket);
                 1
             }
         }",
        true,
    ),
    // A callee with two abortable effects (declines).
    (
        "fn two_effects(sink ticket: Ticket) eff [Fail[i64], Log] {
             both();
             consume(sink ticket);
         }",
        false,
    ),
];

#[test]
fn generator_abort_matches_rust() {
    let source = "linear struct Ticket {}
        fn finish(sink ticket: Ticket) { let Ticket {} = ticket; }
        linear gen fn items(sink ticket: Ticket, abort: bool) -> u64 eff [Fail[RuntimeError]] {
            yield 1;
            if abort { Fail::raise(RuntimeError::DivisionByZero); }
            finish(sink ticket);
        }";
    let rows = rust(source).expect(source);
    assert!(rows.iter().any(|d| d.code == "E0402"));
    assert_eq!(vesper(source), Answer::Rows(rows_of(&rows)));
}

#[test]
fn abort_findings_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, (body, answered)) in ABORT_FINDING_SOURCES.iter().enumerate() {
        let source = format!("{ABORT_PRELUDE}{body}");
        let name = format!("abort finding {i}");
        tally.compare(&name, &source);
        let rows = rust(&source).expect(&source);
        assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
        let answer = vesper(&source);
        if *answered {
            assert_eq!(answer, Answer::Rows(rows_of(&rows)), "{name}: {source}");
        } else {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        }
    }
    tally.report("abort finding sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

const CALLEE_FINDING_SOURCES: &[(&str, bool)] = &[
    ("fn bad(sink f: fn @linear()) { f(); f(); }", true),
    ("fn bad(sink f: fn @linear()) { f(); f(); f(); }", false),
    (
        "fn bad(sink f: fn @linear(), c: bool) { f(); if c { f(); } }",
        false,
    ),
    (
        "fn bad(sink f: fn @linear() -> i64) -> i64 { f() + f() }",
        false,
    ),
];

#[test]
fn callee_findings_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, (source, answered)) in CALLEE_FINDING_SOURCES.iter().enumerate() {
        let name = format!("callee finding {i}");
        tally.compare(&name, source);
        let rows = rust(source).expect(source);
        assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
        let answer = vesper(source);
        if *answered {
            assert_eq!(answer, Answer::Rows(rows_of(&rows)), "{name}: {source}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?}"
            );
        }
    }
    tally.report("callee finding sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// Second-class `dyn` parameters (#5986, D3c of #5978): `dyn_trait::lower`
/// turns each `p: dyn Trait` into a hidden bounded type parameter whose calls
/// name `vtable$Trait$method` stubs, and no `dyn` generic is monomorphized.
/// Valid sources certify (`post-checks`); every rejected use matches Rust or
/// declines.
const DYN_TRAITS: &str = "struct Circle { r: i64 } struct Rect { w: i64, h: i64 } trait Shape { fn area(in self) -> i64; fn sides(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { wrapping_mul(wrapping_mul(self.r, self.r), 3) } fn sides(in self) -> i64 { 0 } } impl Shape for Rect { fn area(in self) -> i64 { wrapping_mul(self.w, self.h) } fn sides(in self) -> i64 { 4 } } impl Shape for i64 { fn area(in self) -> i64 { self } fn sides(in self) -> i64 { 1 } } ";

const DYN_SOURCES: &[&str] = &[
    // Valid: one body, several implementing types, forwarding and trait paths.
    "{T}fn describe(in s: dyn Shape) -> i64 { wrapping_add(wrapping_mul(s.area(), 10), s.sides()) } fn twice(in s: dyn Shape) -> i64 { wrapping_add(describe(in s), Shape::area(s)) } fn main() -> i64 { let c = Circle { r: 2 }; let r = Rect { w: 3, h: 5 }; let n: i64 = 7; wrapping_add(wrapping_add(describe(in c), describe(in r)), twice(in n)) }",
    "struct Counter { n: i64, steps: i64 } trait Bump { fn bump(inout self, by: i64); fn get(in self) -> i64; } impl Bump for Counter { fn bump(inout self, by: i64) { self.n = wrapping_add(self.n, by); self.steps = wrapping_add(self.steps, 1); } fn get(in self) -> i64 { wrapping_add(wrapping_mul(self.n, 100), self.steps) } } fn twice(inout b: dyn Bump) { b.bump(5); b.bump(7); } fn thrice(inout b: dyn Bump) { twice(inout b); b.bump(1); } fn main() -> i64 { let mut c = Counter { n: 1, steps: 0 }; thrice(inout c); c.get() }",
    "struct Circle { r: i64 } struct Square { s: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for Circle { fn area(in self) -> i64 { wrapping_mul(self.r, 3) } } impl Shape for Square { fn area(in self) -> i64 { wrapping_mul(self.s, self.s) } } fn scaled[T](in k: T, in s: dyn Shape) -> i64 where T: Shape { wrapping_mul(k.area(), s.area()) } fn pick[T: Shape](in a: T, in b: T) -> i64 { wrapping_add(scaled(in a, in b), scaled(in b, in a)) } fn main() -> i64 { let c = Circle { r: 2 }; let q = Square { s: 3 }; wrapping_add(wrapping_mul(scaled(in c, in q), 1000), pick(in q, in q)) }",
    // A shadowing binding is an ordinary local.
    "struct P { x: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for P { fn area(in self) -> i64 { self.x } } fn f(in s: dyn Shape) -> i64 { let s = 4; wrapping_add(s, 1) } fn main() -> i64 { let p = P { x: 1 }; f(in p) }",
    // Rejected: `dyn` outside parameter position (E0632).
    "struct P { x: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for P { fn area(in self) -> i64 { self.x } } fn f(in s: dyn Shape) -> dyn Shape { s } fn main() -> i64 { 0 }",
    "struct P { x: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for P { fn area(in self) -> i64 { self.x } } struct Holder { s: dyn Shape } fn main() -> i64 { 0 }",
    "struct P { x: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for P { fn area(in self) -> i64 { self.x } } fn f(in p: P) -> i64 { let s: dyn Shape = p; 0 } fn main() -> i64 { 0 }",
    "struct P { x: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for P { fn area(in self) -> i64 { self.x } } fn f(in s: Option[dyn Shape]) -> i64 { 0 } fn main() -> i64 { 0 }",
    // Rejected: escaping values (E0631) and mismatches.
    "struct P { x: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for P { fn area(in self) -> i64 { self.x } } fn f(in s: dyn Shape) -> i64 { let t = s; 0 } fn main() -> i64 { 0 }",
    "struct P { x: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for P { fn area(in self) -> i64 { self.x } } fn f(in s: dyn Shape) -> i64 { let t = (s, 1); 0 } fn main() -> i64 { 0 }",
    "struct P { x: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for P { fn area(in self) -> i64 { self.x } } fn f(in s: dyn Shape) -> i64 { return s; } fn main() -> i64 { 0 }",
    "struct P { x: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for P { fn area(in self) -> i64 { self.x } } fn id[T](in x: T) -> i64 { 0 } fn f(in s: dyn Shape) -> i64 { id(in s) } fn main() -> i64 { 0 }",
    "struct P { x: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for P { fn area(in self) -> i64 { self.x } } fn g(in p: P) -> i64 { p.x } fn f(in s: dyn Shape) -> i64 { g(in s) } fn main() -> i64 { 0 }",
    // Rejected: not object safe (E0630), no conformance (E0608), a generic
    // type coerced before instantiation (E0633).
    "trait T1 { fn m[U](in self, in u: U) -> i64; } fn f(in x: dyn T1) -> i64 { 0 } fn main() -> i64 { 0 }",
    "trait T1 { fn make() -> i64; } fn f(in x: dyn T1) -> i64 { 0 } fn main() -> i64 { 0 }",
    "trait T1 { fn dup(in self) -> Self; } fn f(in x: dyn T1) -> i64 { 0 } fn main() -> i64 { 0 }",
    "struct P { x: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for P { fn area(in self) -> i64 { self.x } } fn f(in s: dyn Shape) -> i64 { s.area() } fn main() -> i64 { f(in true) }",
    "struct P { x: i64 } trait Shape { fn area(in self) -> i64; } impl Shape for P { fn area(in self) -> i64 { self.x } } fn f(in s: dyn Shape) -> i64 { s.area() } fn g[T](in x: T) -> i64 { f(in x) } fn main() -> i64 { g(in P { x: 1 }) }",
];

#[test]
fn dyn_parameters_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in DYN_SOURCES.iter().enumerate() {
        tally.compare(&format!("dyn {i}"), &source.replace("{T}", DYN_TRAITS));
    }
    tally.report("dyn sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// The sources of [`GENERIC_TRAIT_SOURCES`] the chain computes (rows or a clean
/// world).
const MIN_GENERIC_TRAIT_COMPUTED: usize = 16;

/// Traits with type parameters (#5978): conformances that name their
/// arguments, bounds `T: Trait[Arg]` on functions, calls that pick the
/// conformance by the argument, and the declarations Rust rejects. Each matches
/// Rust or declines; none may be called clean when Rust reports an error.
const GENERIC_TRAIT_SOURCES: &[&str] = &[
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like[i64] for i64 { fn like(in self, in u: i64) -> bool { self == u } }
     fn alike[T: mod copy + Like[T]](a: T, b: T) -> bool { a.like(b) }
     fn main() -> i64 { if alike(3, 3) { 1 } else { 0 } }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like[i64] for i64 { fn like(in self, in u: i64) -> bool { self == u } }
     fn main() -> i64 { if 3.like(3) { 1 } else { 0 } }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like[i64] for i64 { fn like(in self, in u: i64) -> bool { self == u } }
     impl Like[bool] for i64 { fn like(in self, in u: bool) -> bool { u } }
     fn main() -> i64 { if 3.like(true) { 1 } else { 0 } }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like[i64] for i64 { fn like(in self, in u: i64) -> bool { self == u } }
     fn alike[T: mod copy + Like[T]](a: T, b: T) -> bool { a.like(b) }
     fn main() -> i64 { if alike(true, true) { 1 } else { 0 } }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like[i64] for i64 { fn like(in self, in u: i64) -> bool { self == u } }
     fn main() -> i64 { if 3.like(true) { 1 } else { 0 } }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like[i64] for i64 { fn like(in self, in u: i64) -> bool { self == u } }
     fn f[T: mod copy + Like[i64]](a: T) -> bool { a.like(3) }
     fn main() -> i64 { if f(3) { 1 } else { 0 } }",
    "trait Conv[A, B] { fn conv(in self, in a: A, in b: B) -> i64; }
     impl Conv[i64, bool] for i64 { fn conv(in self, in a: i64, in b: bool) -> i64 { if b { a } else { 0 } } }
     fn g[T: mod copy + Conv[i64, bool]](x: T) -> i64 { x.conv(1, true) }
     fn main() -> i64 { g(5) }",
    "copy struct P { v: i64 }
     trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like[P] for P { fn like(in self, in u: P) -> bool { self.v == u.v } }
     fn same[T: mod copy + Like[T]](a: T, b: T) -> bool { a.like(b) }
     fn main() -> i64 { if same(P { v: 1 }, P { v: 1 }) { 1 } else { 0 } }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like[i64] for i64 { fn like(in self, in u: i64) -> bool { self == u } }
     fn main() -> i64 { if Like::like(3, 3) { 1 } else { 0 } }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like[Missing] for i64 { fn like(in self, in u: i64) -> bool { true } }
     fn main() -> i64 { 0 }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     fn f[T: mod copy + Like[Missing]](a: T) -> bool { true }
     fn main() -> i64 { 0 }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     fn f[T: mod copy + Like](a: T) -> bool { true }
     fn main() -> i64 { 0 }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like for i64 { fn like(in self, in u: i64) -> bool { true } }
     fn main() -> i64 { 0 }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like[i64] for i64 { fn like(in self, in u: bool) -> bool { true } }
     fn main() -> i64 { 0 }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like[i64] for i64 { fn like(in self, in u: i64) -> bool { true } }
     impl Like[i64] for i64 { fn like(in self, in u: i64) -> bool { false } }
     fn main() -> i64 { 0 }",
    "trait Keep[T: mod copy] { fn keep(in self, in t: T) -> i64; }
     impl Keep[i64] for bool { fn keep(in self, in t: i64) -> i64 { t } }
     fn main() -> i64 { true.keep(4) }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like[i64] for i64 { fn like(in self, in u: i64) -> bool { self == u } }
     fn alike[T: mod copy + Like[T]](a: T, b: T) -> bool { a.like(b) }
     fn twice[T: mod copy + Like[T]](a: T) -> bool { alike(a, a) }
     fn main() -> i64 { if twice(3) { 1 } else { 0 } }",
    "trait Like[U] { fn like(in self, in u: U) -> bool; }
     impl Like[i64] for i64 { fn like(in self, in u: i64) -> bool { self == u } }
     fn alike[T: mod copy + Like[T]](a: T, b: T) -> bool { a.like(b) }
     fn main() -> i64 { if alike(3, true) { 1 } else { 0 } }",
];

#[test]
fn generic_trait_sources_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in GENERIC_TRAIT_SOURCES.iter().enumerate() {
        tally.compare(&format!("generic trait source {i}"), source);
    }
    tally.report("generic trait sources");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    let computed = tally.matched + tally.declined.get(CERTIFIED).copied().unwrap_or(0);
    assert!(
        computed >= MIN_GENERIC_TRAIT_COMPUTED,
        "{computed} computed: {:?}",
        tally.declined
    );
}

/// Boxed trait objects (#5986, D3c of #5978): `Box[dyn Trait]` is a value
/// whose calls go through the trait's vtable stubs, and `Box::new[dyn
/// Trait](x)` is the coercion.
const DYN_BOX_SOURCES: &[&str] = &[
    // Valid: boxed values, a boxed parameter, two types behind one object type.
    "{T}fn main() -> i64 { let b: Box[dyn Shape] = Box::new[dyn Shape](Circle { r: 2 }); b.area() }",
    "{T}fn total(in b: Box[dyn Shape]) -> i64 { wrapping_add(b.area(), b.sides()) } fn main() -> i64 { let b: Box[dyn Shape] = Box::new[dyn Shape](Rect { w: 3, h: 5 }); let c: Box[dyn Shape] = Box::new[dyn Shape](7); wrapping_add(total(in b), total(in c)) }",
    // Rejected: no conformance, boxing a `dyn` value, a missing method.
    "{T}fn main() -> i64 { let b: Box[dyn Shape] = Box::new[dyn Shape](true); b.area() }",
    "{T}fn f(in s: dyn Shape) -> i64 { let b: Box[dyn Shape] = Box::new[dyn Shape](s); b.area() } fn main() -> i64 { f(in 3) }",
    "{T}fn main() -> i64 { let b: Box[dyn Shape] = Box::new[dyn Shape](Circle { r: 1 }); b.volume() }",
    // Lending a boxed object to a `dyn` parameter keeps its vtable (#6954):
    // valid for the same trait, E0608 for another.
    "{T}fn describe(in s: dyn Shape) -> i64 { wrapping_mul(s.area(), 10) } fn main() -> i64 { let b: Box[dyn Shape] = Box::new[dyn Shape](Circle { r: 2 }); describe(in b) }",
    "{T}fn pump(inout s: dyn Shape) { } fn main() -> i64 { let mut b: Box[dyn Shape] = Box::new[dyn Shape](Rect { w: 3, h: 5 }); pump(inout b); b.area() }",
    "{T}trait Named { fn id(in self) -> i64; } impl Named for i64 { fn id(in self) -> i64 { self } } fn describe(in s: dyn Named) -> i64 { s.id() } fn main() -> i64 { let b: Box[dyn Shape] = Box::new[dyn Shape](Circle { r: 2 }); describe(in b) }",
];

#[test]
fn dyn_boxed_objects_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in DYN_BOX_SOURCES.iter().enumerate() {
        tally.compare(&format!("dyn box {i}"), &source.replace("{T}", DYN_TRAITS));
    }
    tally.report("dyn boxed sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// Inherent impls whose methods carry the impl's bounds
/// (`impl [T: mod copy + Show] P[T] { .. }`): checked once generically, then
/// instantiated like bounded functions, a method call naming the instance.
const INHERENT_IMPL_SOURCES: &[&str] = &[
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct P[T] { a: T, b: T }
     impl [T: mod copy + Show] P[T] { fn total(in self) -> i64 { wrapping_add(self.a.show(), self.b.show()) } }
     fn main() -> i64 { let p = P { a: 1, b: 2 }; p.total() }",
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct P[T] { a: T, b: T }
     impl [T: mod copy + Show] P[T] {
         fn first(in self) -> i64 { self.a.show() }
         fn total(in self) -> i64 { wrapping_add(self.first(), self.b.show()) }
     }
     fn main() -> i64 { let p = P { a: 1, b: 2 }; wrapping_add(p.total(), p.first()) }",
    "trait Show { fn show(in self) -> i64; }
     copy struct W { v: i64 }
     impl Show for W { fn show(in self) -> i64 { self.v } }
     copy struct P[T] { a: T, b: T }
     impl [T: mod copy + Show] P[T] { fn total(in self) -> i64 { wrapping_add(self.a.show(), self.b.show()) } }
     fn main() -> i64 { let p = P { a: W { v: 1 }, b: W { v: 2 } }; p.total() }",
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct W { v: i64 }
     impl Show for W { fn show(in self) -> i64 { self.v } }
     copy struct P[T] { a: T, b: T }
     impl [T: mod copy + Show] P[T] { fn total(in self) -> i64 { wrapping_add(self.a.show(), self.b.show()) } }
     fn main() -> i64 {
         let x = P { a: 1, b: 2 };
         let y = P { a: W { v: 3 }, b: W { v: 4 } };
         wrapping_add(x.total(), y.total())
     }",
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct P[T] { a: T }
     impl [T: mod copy + Show] P[T] { fn with[U: mod copy + Show](in self, in u: U) -> i64 { wrapping_add(self.a.show(), u.show()) } }
     fn main() -> i64 { let p = P { a: 1 }; p.with(2) }",
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct P[T] { a: T }
     impl [T: mod copy + Show] P[T] { fn get(in self) -> i64 { self.a.show() } }
     impl [T: mod copy + Show] P[T] { fn twice(in self) -> i64 { wrapping_add(self.get(), self.get()) } }
     fn main() -> i64 { let p = P { a: 4 }; p.twice() }",
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct P[T] { a: T }
     impl [T: mod copy + Show] P[T] { fn get(in self) -> i64 { self.a.show() } }
     fn use_it[T: mod copy + Show](p: P[T]) -> i64 { p.get() }
     fn main() -> i64 { use_it(P { a: 7 }) }",
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct P[T] { a: T }
     copy struct Q { p: P[i64] }
     impl [T: mod copy + Show] P[T] { fn get(in self) -> i64 { self.a.show() } }
     fn main() -> i64 { let q = Q { p: P { a: 9 } }; q.p.get() }",
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct P[T] { a: T }
     impl [T: mod copy + Show] P[T] { fn get(in self) -> i64 { self.a.show() } }
     fn main() -> i64 { let p = P { a: 2 }; (in p).get() }",
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct P[T] { a: T }
     impl [T: mod copy] P[T] { fn raw(in self) -> T { self.a } }
     fn main() -> i64 { let p = P { a: 2 }; p.raw() }",
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct W { v: i64 }
     impl W { fn get(in self) -> i64 { self.v } }
     fn main() -> i64 { let w = W { v: 1 }; w.get() }",
    "copy struct Square { side: i64 }
     impl Ord for Square {}
     copy struct Pair[T] { a: T, b: T }
     impl [T: mod copy + Ord] Pair[T] {
         fn larger(in self) -> T { match self.a.cmp(self.b) { Less => self.b, _ => self.a } }
     }
     fn main() -> i64 { let p = Pair { a: Square { side: 2 }, b: Square { side: 5 } }; p.larger().side }",
    "copy struct Pair[T] { a: T, b: T }
     impl [T: mod copy + Ord] Pair[T] {
         fn larger(in self) -> T { match self.a.cmp(self.b) { Less => self.b, _ => self.a } }
     }
     fn main() -> i64 { let p = Pair { a: 1, b: 9 }; p.larger() }",
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct P[T] { a: T, b: T }
     impl [T: mod copy + Show] P[T] { fn total(in self) -> i64 { wrapping_add(self.a.show(), self.b.show()) } }
     fn main() -> i64 { let p = P { a: true, b: false }; p.total() }",
    "trait Show { fn show(in self) -> i64; }
     copy struct P[T] { a: T }
     impl [T: mod copy + Show] P[T] { fn get(in self) -> i64 { self.a.show() } }
     fn main() -> i64 { 0 }",
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct P[T] { a: T }
     impl [T: mod copy + Missing] P[T] { fn get(in self) -> i64 { 0 } }
     fn main() -> i64 { 0 }",
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct P[T] { a: T }
     impl [T: mod copy + Show] P[T] { fn get(in self) -> i64 { self.a.show() } }
     fn main() -> i64 { let p = P { a: 1 }; p.nope() }",
    "trait Show { fn show(in self) -> i64; }
     impl Show for i64 { fn show(in self) -> i64 { self } }
     copy struct P[T] { a: T }
     impl [T: mod copy + Show] P[T] { fn get(in self) -> i64 { self.a.show() } }
     fn main() -> i64 { let p = P { a: 1 }; p.get(1) }",
];

/// The sources of [`INHERENT_IMPL_SOURCES`] the chain computes (rows or a
/// clean front end).
const MIN_INHERENT_IMPL_COMPUTED: usize = 12;

#[test]
fn inherent_impl_sources_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in INHERENT_IMPL_SOURCES.iter().enumerate() {
        tally.compare(&format!("inherent impl source {i}"), source);
    }
    tally.report("inherent impl sources");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    let computed = tally.matched + tally.declined.get(CERTIFIED).copied().unwrap_or(0);
    assert!(
        computed >= MIN_INHERENT_IMPL_COMPUTED,
        "{computed} computed: {:?}",
        tally.declined
    );
}

const SCOPED_ROW_PRELUDE: &str = "linear effect Offset { fn offset() -> i64; }
     trait Source[r: eff] { fn value(in self) -> i64 eff [r]; }
     copy struct Sensor {}
     copy struct Other {}
     impl Source[eff [left: Offset]] for Sensor {
         fn value(in self) -> i64 eff [left: Offset] { left.offset() }
     }
     gen fn readings[r: eff, S: mod copy + Source[eff r]](source: S) -> i64 eff [r] {
         yield source.value();
     }
     fn fetch[r: eff, S: mod copy + Source[eff r]](in source: S) -> i64 eff [r] {
         source.value()
     }\n";

/// Programs over a trait with a row generic and generator streams. Valid ones
/// certify; the mutants (an unmet bound, a different row, a wrong `next`
/// call, a shadowed `Stream`) must never certify against Rust's diagnostics.
const SCOPED_ROW_BODIES: &[&str] = &[
    "fn main() -> i64 {
         handle left: Offset in {
             let mut a = readings[eff [left: Offset], Sensor](Sensor {});
             a.next().unwrap_or(0)
         } with { return x => x, offset(k) => k(1) }
     }",
    "fn main() -> i64 {
         handle left: Offset in {
             let mut a = readings[eff [left: Offset], Sensor](Sensor {});
             EffStream::next(inout a).unwrap_or(0)
         } with { return x => x, offset(k) => k(1) }
     }",
    "fn main() -> i64 {
         handle left: Offset in { fetch[eff [left: Offset], Sensor](in Sensor {}) }
         with { return x => x, offset(k) => k(1) }
     }",
    "fn main() -> i64 {
         handle left: Offset in {
             let mut a = readings[eff [left: Offset], Other](Other {});
             a.next().unwrap_or(0)
         } with { return x => x, offset(k) => k(1) }
     }",
    "fn main() -> i64 {
         handle left: Offset in { fetch[eff [left: Offset], Other](in Other {}) }
         with { return x => x, offset(k) => k(1) }
     }",
    "fn main() -> i64 {
         handle right: Offset in {
             let mut a = readings[eff [right: Offset], Sensor](Sensor {});
             a.next().unwrap_or(0)
         } with { return x => x, offset(k) => k(1) }
     }",
    "fn main() -> i64 {
         handle left: Offset in {
             let mut a = readings[eff [left: Offset], Sensor](Sensor {});
             EffStream::next(a).unwrap_or(0)
         } with { return x => x, offset(k) => k(1) }
     }",
    "fn main() -> i64 {
         handle left: Offset in {
             let a = readings[eff [left: Offset], Sensor](Sensor {});
             EffStream::next(inout a).unwrap_or(0)
         } with { return x => x, offset(k) => k(1) }
     }",
    "struct Counter { n: i64 }
     fn main() -> i64 {
         let mut c = Counter { n: 1 };
         EffStream::next(inout c).unwrap_or(0)
     }",
];

#[test]
fn scoped_row_programs_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, body) in SCOPED_ROW_BODIES.iter().enumerate() {
        tally.compare(
            &format!("scoped row program {i}"),
            &format!("{SCOPED_ROW_PRELUDE}{body}"),
        );
    }
    tally.compare(
        "shadowed Stream",
        &format!(
            "trait Stream {{ fn next(inout self) -> i64; }}\n{SCOPED_ROW_PRELUDE}{}",
            SCOPED_ROW_BODIES[0]
        ),
    );
    tally.report("scoped row programs");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    let computed = tally.matched + tally.declined.get(CERTIFIED).copied().unwrap_or(0);
    assert!(
        computed >= MIN_SCOPED_ROW_COMPUTED,
        "{computed} computed: {:?}",
        tally.declined
    );
}

/// The valid programs of [`SCOPED_ROW_BODIES`] (certified) plus the mutants
/// that reproduce Rust's rows.
const MIN_SCOPED_ROW_COMPUTED: usize = 3;

/// Generator programs whose suspension sits inside a `?` operand or whose
/// effect rows carry labels: Rust accepts them and the chain certifies.
const GENERATOR_PROGRAMS: &[&str] = &[
    "tests/fixtures/lean_extract/generator_try.ves",
    "tests/fixtures/lean_extract/generator_labeled_row.ves",
    "tests/fixtures/lean_extract/owned_effect_branch.ves",
    "tests/fixtures/lean_extract/owned_effect_nested.ves",
    "tests/fixtures/lean_extract/owned_effect_trace.ves",
];

#[test]
fn residual_generator_effects_match_rust() {
    let source = include_str!(
        "reject/for_sequences/generator_polls_the_residual_effect_via_callback_and_bounded_helper.ves"
    );
    let rows = rust(source).expect(source);
    assert!(rows.iter().any(|d| d.code == "E0403"));
    assert_eq!(vesper(source), Answer::Rows(rows_of(&rows)));
}

#[test]
fn generator_try_and_labeled_row_certify() {
    for wanted in GENERATOR_PROGRAMS {
        let source = std::fs::read_to_string(repo().join(wanted))
            .unwrap_or_else(|e| panic!("{wanted} is not readable: {e}"));
        assert_eq!(rust(&source).expect(wanted), vec![], "{wanted}");
        assert_eq!(
            vesper(&source),
            Answer::Declined(CERTIFIED.into()),
            "{wanted}"
        );
    }
}

const LINEAR_GENERATOR_PRELUDE: &str = "linear struct Ticket { value: u64 }
     effect Measure { fn read(sink input: u64) -> u64; }
     effect Check { fn validate(sink input: u64) -> u64; }\n";

/// Bodies of `linear gen fn observed(...)`: a valid one certifies; each
/// mutant breaks a linear rule or writes a match that does not cover its
/// scrutinee, and must never certify where Rust rejects it. A generated
/// trap match must not hide a user's non-exhaustive match.
const LINEAR_GENERATOR_SOURCES: &[&str] = &[
    "linear gen fn observed(sink ticket: Ticket) -> Ticket eff [Measure, Check] {
         let Ticket { value } = ticket;
         let measured = Measure::read(value);
         yield Ticket { value: Check::validate(measured) };
     }",
    "linear gen fn observed(sink ticket: Ticket) -> Ticket eff [Measure, Check] {
         let Ticket { value } = ticket;
         let measured = Measure::read(value);
         yield Ticket { value: Check::validate(measured) };
         yield Ticket { value: 1 };
     }",
    "linear gen fn observed(sink ticket: Ticket) -> Ticket eff [Measure, Check] {
         let value = 1;
         let measured = Measure::read(value);
         yield Ticket { value: Check::validate(measured) };
     }",
    "linear gen fn observed(sink ticket: Ticket) -> Ticket eff [Measure, Check] {
         let Ticket { value } = ticket;
         let Ticket { value: again } = ticket;
         let measured = Measure::read(value);
         yield Ticket { value: Check::validate(measured) };
     }",
    "linear gen fn observed(sink ticket: Ticket) -> Ticket eff [Measure, Check] {
         let Ticket { value } = ticket;
         let measured = match value { 0 => Measure::read(value), 1 => 2 };
         yield Ticket { value: Check::validate(measured) };
     }",
    "linear gen fn observed(ticket: Ticket) -> Ticket eff [Measure, Check] {
         let Ticket { value } = ticket;
         let measured = Measure::read(value);
         yield Ticket { value: Check::validate(measured) };
     }",
    "linear gen fn observed(sink ticket: Ticket) -> Ticket eff [Measure, Check] {
         let Ticket { value } = ticket;
         let measured = Measure::read(value);
         let leak = Ticket { value: 5 };
         yield Ticket { value: Check::validate(measured) };
     }",
    "linear gen fn observed(sink ticket: Ticket) -> Ticket eff [Measure, Check] {
         yield Ticket { value: 20 };
         yield ticket;
     }",
    "linear gen fn observed(sink ticket: Ticket) -> Ticket eff [Measure, Check] {
         yield Ticket { value: 20 };
         yield Ticket { value: 21 };
     }",
];

/// The valid sources (the first two and the pass-through of a `sink`
/// parameter after an earlier `yield`) certify.
const MIN_LINEAR_GENERATORS_COMPUTED: usize = 3;

#[test]
fn suspended_integer_widths_match_rust() {
    for ordinary in [
        "fn add(left: u32, right: u64) -> u64 { left +% right }",
        "fn mul(left: u64, right: u32) -> u64 { left *% right }",
    ] {
        let rows = rust(ordinary).expect(ordinary);
        assert_eq!(rows.len(), 1);
        assert_eq!(vesper(ordinary), Answer::Rows(rows_of(&rows)));
    }
    let source = "gen fn items(left: u32, right: u64) -> u64 {
        yield { yield 0; left } +% { yield 0; right };
    }";
    let rows = rust(source).expect(source);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].code, "E0200");
    assert_eq!(vesper(source), Answer::Rows(rows_of(&rows)));
}

#[test]
fn linear_generator_sources_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, body) in LINEAR_GENERATOR_SOURCES.iter().enumerate() {
        tally.compare(
            &format!("linear generator source {i}"),
            &format!("{LINEAR_GENERATOR_PRELUDE}{body}"),
        );
    }
    tally.report("linear generator sources");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    let computed = tally.matched + tally.declined.get(CERTIFIED).copied().unwrap_or(0);
    assert!(
        computed >= MIN_LINEAR_GENERATORS_COMPUTED,
        "{computed} computed: {:?}",
        tally.declined
    );
}

/// The tensor shape errors in `tests/fixtures/tensor_types/reject` the chain
/// reports exactly as Rust does, the wire layout rejects (`wire_*`) included.
const MIN_TENSOR_REJECTS_MATCHED: usize = 45;

#[test]
fn tensor_shape_errors_match_rust() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (name, source) in ves_files("tests/fixtures/tensor_types/reject") {
        tally.compare(&name, &source);
    }
    tally.report("tensor reject fixtures");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= MIN_TENSOR_REJECTS_MATCHED,
        "{} matched: {:?}",
        tally.matched,
        tally.declined
    );
}

/// Rejected region operations must preserve the complete diagnostic sequence,
/// including discarded linear results and unconsumed owners at block exit.
const REGION_OPERATION_SOURCES: &[&str] = &[
    "fn f() -> i64 eff [r: Region] { r.get(r.box(1)) } fn main() -> i64 { f() }",
    "fn f() -> i64 eff [r: Region] { r.get(r.box(1)) } fn g() -> i64 eff [s: Region] { f() }",
    "fn f() -> i64 eff [r: Region] { r.get(r.box(1)) } fn main() -> i64 { region s { f() } }",
    "fn f[r: Region]() -> i64 { r.get(r.box(1)) } fn main() -> i64 { f[absent: Region]() }",
    "fn f[r: Region, s: Region]() -> u64 { r.used() +% s.used() } fn main() -> u64 { f[first: Region, second: Region]() }",
    "fn f[r: Region, s: Region]() -> u64 { r.used() +% s.used() } fn g() -> u64 eff [a: Region] { f[a: Region]() }",
    "fn f[r: Region]() -> RegionRef[r, u64] { r.ref(2u64) } fn main() -> u64 { let _ = f[miss: Region](); 3u64 }",
    "fn f[r: Region]() -> RegionRef[r, u64] { r.ref(2u64) } fn main() -> u64 { region q { let _ = f[miss : Region](); 3u64 } }",
    "fn f() -> u64 { region a(64) { region b(64) { let p = a.box(5); b.get(p) } } }",
    "fn f() -> u64 { region a(64) { region b(64) { let p = a.box(5); b.set(p, 6); 0 } } }",
    "fn f() -> u64 { region a(64) { region b(64) { let m = a.checkpoint(); b.rewind(m); 0 } } }",
    "fn f() -> u64 { region a(64) { region b(64) { let m = a.checkpoint(); b.commit(m); 0 } } }",
    "struct P { v: u64 } fn f() -> u64 { region r(64) { let b = r.box(P { v: 1 }); r.get(b); 0 } }",
    "fn f() -> u64 { region r(64) { let b = r.box(5); r.take(b) } }",
    "fn f() -> u64 { region r(64) { r.get(5) } }",
    "fn f() -> u64 { region r(64) { r.rewind(5); 0 } }",
    "linear struct L {} fn f() -> u64 { region r(64) { let b = r.box(L {}); r.get(b); 0 } }",
];

#[test]
fn region_operation_errors_match_rust() {
    for source in REGION_OPERATION_SOURCES {
        let expected = rust(source).unwrap();
        assert!(!expected.is_empty(), "{source}");
        assert_eq!(vesper(source), Answer::Rows(rows_of(&expected)), "{source}");
        assert_eq!(
            vesper_fields(source).unwrap(),
            hybrid_fields(&expected),
            "{source}"
        );
    }
}

#[test]
fn a_missing_region_at_a_call_does_not_bind_the_name_in_a_type() {
    let source = "fn f[r: Region]() -> RegionRef[r, u64] { r.ref(2u64) }
        fn main() -> u64 { let _ = f[miss: Region](); let a: RegionRef[miss, u64] = 0; 3u64 }";
    let expected = rust(source).unwrap();
    assert!(expected.iter().any(|d| d.code == "E0401"));
    assert!(expected.iter().any(|d| d.code == "E0797"));
    match vesper_fields(source) {
        Ok(fields) => assert_eq!(fields, hybrid_fields(&expected)),
        Err(reason) => assert_eq!(reason, "type-validity"),
    }
}

/// A call with more arguments than parameters: Rust reports the arity and
/// checks only the arguments that pair with a parameter, so a `let` binding
/// passed past them lends nothing.
const EXTRA_ARGUMENT_SOURCES: &[&str] = &[
    "fn one(a: u64) -> u64 { a } fn f() -> u64 { let x = 5; one(x, x) }",
    "fn one(a: u64) -> u64 { a } fn f() -> u64 { let x = 5; one(x, inout x) }",
    "fn one(inout a: u64) -> u64 { a } fn f() -> u64 { let x = 5; one(inout x, x) }",
    "fn one(a: u64) -> u64 { a } fn f() -> u64 { let mut x = 5; one(x, x) }",
];

/// How many of `EXTRA_ARGUMENT_SOURCES` answer with Rust's exact rows.
const EXTRA_ARGUMENT_MIN_MATCHED: usize = 2;

#[test]
fn extra_call_arguments_match_rust_or_decline() {
    let mut tally = Tally::default();
    for (i, source) in EXTRA_ARGUMENT_SOURCES.iter().enumerate() {
        tally.compare(&format!("extra argument {i}"), source);
    }
    tally.report("extra arguments");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= EXTRA_ARGUMENT_MIN_MATCHED,
        "{} match",
        tally.matched
    );
}

/// Rust-rejected linear programs about control flow (`return`, `break`,
/// `continue`, loops, shadowing and temporaries): the flag says whether
/// Vesper must answer with Rust's diagnostics instead of declining.
const FLOW_FINDING_SOURCES: &[(&str, bool)] = &[
    // A `return` drops a live linear local (E0302 at the `return`).
    (
        "fn early(flag: bool) -> u64 {
             let t = make();
             if flag { return 0; }
             consume(sink t);
             1
         }",
        true,
    ),
    // A `return` drops a `sink` parameter.
    (
        "fn early(sink t: Ticket, flag: bool) -> u64 {
             if flag { return 0; }
             consume(sink t);
             1
         }",
        true,
    ),
    // A `return` inside a block with its own linear local reports twice: at
    // the `return` and at the block's end.
    (
        "fn early(flag: bool) -> u64 {
             let outer = make();
             if flag { let inner = make(); return 1; }
             consume(sink outer);
             0
         }",
        true,
    ),
    // `break` and `continue` drop a loop-local linear value.
    (
        "fn f() -> u64 {
             loop { let t = make(); break; }
             0
         }",
        true,
    ),
    ("fn f() { loop { let t = make(); continue; } }", true),
    // A move in one iteration is a move in the next (E0312), at the loop end
    // or at a `continue`.
    (
        "fn f() -> u64 {
             let t = make();
             let mut n = 0;
             loop {
                 consume(sink t);
                 n = 1;
                 if n > 0 { break; }
             }
             n
         }",
        true,
    ),
    (
        "fn f(sink t: Ticket) {
             loop { consume(sink t); continue; }
         }",
        true,
    ),
    // A `for` loop may also end at its header: the move is reported and the
    // binding stays owed after the loop.
    (
        "fn f(sink t: Ticket) {
             for i in 0..3 { consume(sink t); }
         }",
        true,
    ),
    // A loop nothing leaves keeps the bindings its body ended with.
    (
        "fn f(sink t: Ticket, flag: bool) -> u64 {
             loop {
                 if flag { consume(sink t); return 1; }
                 continue;
             }
         }",
        true,
    ),
    // Shadowing an unconsumed linear value (E0302).
    (
        "fn f(sink ticket: Ticket) {
             let ticket = 1;
         }",
        true,
    ),
    (
        "fn f() {
             let t = make();
             let t = make();
             consume(sink t);
         }",
        true,
    ),
    // A linear temporary lent to a call (E0302).
    ("fn f() { peek(in make()); }", true),
    ("fn f() { peek(make()); }", true),
    // A moved arm binding used again.
    (
        "linear enum Slot { Full(Ticket), Empty }
         fn f(sink s: Slot) {
             match s {
                 Slot::Full(t) => { consume(sink t); consume(sink t); },
                 Slot::Empty => {},
             }
         }",
        true,
    ),
    // An outer binding used again inside a branch: Rust's join adds E0309.
    (
        "fn f(sink t: Ticket, flag: bool) {
             consume(sink t);
             if flag { consume(sink t); }
         }",
        false,
    ),
];

#[test]
fn flow_findings_match_rust_or_decline() {
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut wrong = vec![];
    for (i, (body, answered)) in FLOW_FINDING_SOURCES.iter().enumerate() {
        let source = format!("{TICKET_PRELUDE}{body}");
        let name = format!("flow finding {i}");
        tally.compare(&name, &source);
        let rows = rust(&source).expect(&source);
        assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
        let answer = vesper(&source);
        let right = if *answered {
            answer == Answer::Rows(rows_of(&rows))
        } else {
            matches!(answer, Answer::Declined(_))
        };
        if !right {
            wrong.push(format!("{name}: {answer:?}\nRust: {rows:?}\n{body}"));
        }
    }
    tally.report("flow finding sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// Linear programs with the same control flow that Rust accepts: Vesper
/// certifies them or declines, and never reports a row.
const FLOW_ACCEPTED_SOURCES: &[&str] = &[
    "fn f(flag: bool) -> u64 {
         let t = make();
         if flag { consume(sink t); return 0; }
         consume(sink t);
         1
     }",
    "fn f() -> u64 {
         let t = make();
         loop { consume(sink t); break; }
         0
     }",
    "fn f() -> u64 {
         let mut n = 0;
         loop {
             let t = make();
             consume(sink t);
             n = 1;
             if n > 0 { break; }
         }
         n
     }",
    "fn f(sink t: Ticket) {
         for i in 0..3 { let s = make(); consume(sink s); }
         consume(sink t);
     }",
    "fn f(sink t: Ticket) -> u64 {
         loop { consume(sink t); return 1; }
     }",
    "fn f() { let t = make(); let u = 1; consume(sink t); }",
];

#[test]
fn flow_accepted_sources_never_report() {
    let mut tally = Tally::default();
    for (i, body) in FLOW_ACCEPTED_SOURCES.iter().enumerate() {
        let source = format!("{TICKET_PRELUDE}{body}");
        let rows = rust(&source).expect(&source);
        assert!(rows.is_empty(), "flow accepted {i}: Rust rejects {source}");
        tally.compare(&format!("flow accepted {i}"), &source);
        assert!(
            !matches!(vesper(&source), Answer::Rows(_)),
            "flow accepted {i}: {source}"
        );
    }
    tally.report("flow accepted sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// Corpus programs that break a linear rule through control flow: Vesper
/// answers with Rust's diagnostics exactly (#6494).
const FLOW_FIXTURES: &[&str] = &[
    "tests/fixtures/loops/reject/break_drops_linear.ves",
    "tests/fixtures/loops/reject/return_drops_linear.ves",
    "tests/fixtures/loops/reject/moved_in_loop.ves",
    "tests/fixtures/self_host_check/linear_temporary.ves",
    "tests/fixtures/self_host_check/shadow_linear.ves",
    "tests/fixtures/tensor_types/reject/lease_twice.ves",
];

#[test]
fn flow_fixtures_answer_rust_rows() {
    // Read the named files directly: `single_files` thins the corpus by
    // CHECK_HARNESS_STRIDE, which can drop any of them.
    for wanted in FLOW_FIXTURES {
        let source = std::fs::read_to_string(repo().join(wanted))
            .unwrap_or_else(|e| panic!("{wanted}: {e}"));
        let rows = rust(&source).expect(wanted);
        assert!(!rows.is_empty(), "{wanted}: Rust accepts it");
        assert_eq!(vesper(&source), Answer::Rows(rows_of(&rows)), "{wanted}");
    }
}

/// A closure that names no linear binding beside one certifies; one that
/// captures it stays declined.
#[test]
fn closures_beside_linear_values_certify_unless_they_capture_them() {
    let beside = format!(
        "{TICKET_PRELUDE}fn f() -> u64 {{
             let t = make();
             let g = |x: u64| x;
             consume(sink t);
             g(1)
         }}"
    );
    assert!(rust(&beside).unwrap().is_empty());
    assert_eq!(vesper(&beside), Answer::Declined(CERTIFIED.into()));
    let capturing = format!(
        "{TICKET_PRELUDE}fn f() -> u64 {{
             let t = make();
             let g = |x: u64| {{ peek(in t); x }};
             consume(sink t);
             g(1)
         }}"
    );
    assert!(matches!(
        vesper(&capturing),
        Answer::Declined(reason) if reason != CERTIFIED
    ));
}

#[test]
fn unhandled_failure_effects_match_rust() {
    for source in [
        include_str!("fixtures/lockstep/reject_unhandled_overflow.ves"),
        include_str!("fixtures/lockstep/reject_neg_overflow.ves"),
        include_str!("fixtures/lockstep/reject_division_unknown_divisor.ves"),
        "fn f(a: i64, b: i64) -> i64 { a + b }",
    ] {
        let ds = rust(source).unwrap();
        assert!(
            !ds.is_empty() && ds.iter().all(|d| d.code == "E0401"),
            "{source}"
        );
        assert_eq!(vesper_fields(source), Ok(hybrid_fields(&ds)), "{source}");
    }
}

/// Failing operators in a function that declares `Fail` of another error:
/// Rust reports the lexical capability mismatch (E0400), not E0401.
const FAIL_ARGUMENT_SOURCES: &[&str] = &[
    "fn d(a: i64, b: i64) -> i64 eff [Fail[RuntimeError]] { a / b }",
    "fn d(a: i64, b: i64) -> i64 eff [Fail[RuntimeError]] { a + b }",
    "fn d(a: i64) -> i64 eff [Fail[RuntimeError]] { -a }",
    "fn d(a: i64, b: i64) -> i64 eff [Fail[RuntimeError]] { a % b }",
    "fn d(a: i64, b: i64) -> i64 eff [Fail[ArithOverflow]] { a / b }",
    "fn d(a: i64, b: i64) -> i64 eff [Fail[ArithOverflow]] { a + b }",
    "fn d(a: i64, b: i64) -> i64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { a / b }",
    "fn d(a: i64, b: i64) -> i64 eff [Fail[ParseError]] { a / b }",
    "fn d(a: i64, b: i64) -> i64 eff [Fail[ParseError]] { wrapping_add(a, b) }",
    "fn d(a: i64, b: i64, c: i64) -> i64 eff [Fail[RuntimeError]] { (a + b) / c }",
];

/// How many of `FAIL_ARGUMENT_SOURCES` answer with Rust's exact rows.
const FAIL_ARGUMENT_MIN_MATCHED: usize = 6;

#[test]
fn operators_under_other_fail_arguments_match_rust_or_decline() {
    let mut matched = 0;
    for source in FAIL_ARGUMENT_SOURCES {
        let Some(rows) = rust(source) else { continue };
        let answer = vesper(source);
        if rows.is_empty() {
            assert!(
                matches!(answer, Answer::Declined(_)),
                "{answer:?} for {source}"
            );
        } else if answer == Answer::Rows(rows_of(&rows)) {
            matched += 1;
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)),
                "{answer:?} for {source}: {rows:?}"
            );
        }
    }
    assert!(matched >= FAIL_ARGUMENT_MIN_MATCHED, "{matched} matched");
}

/// Overlapping canonical impls (PACT0102, E0605 from the Pact session) and
/// near misses: each must match Rust's rows or decline.
const OVERLAP_SOURCES: &[&str] = &[
    "copy struct Box[T: mod copy] { v: T } trait Show { fn show(in self) -> i64; } impl [T: mod copy] Show for Box[T] { fn show(in self) -> i64 { 1 } } impl Show for Box[i64] { fn show(in self) -> i64 { 2 } } fn main() -> i64 { 0 }",
    "copy struct Box[T: mod copy] { v: T } trait Show { fn show(in self) -> i64; } impl Show for Box[i64] { fn show(in self) -> i64 { 2 } } impl [T: mod copy] Show for Box[T] { fn show(in self) -> i64 { 1 } } fn main() -> i64 { 0 }",
    "copy struct Box[T: mod copy] { v: T } trait Show { fn show(in self) -> i64; } impl [T: mod copy] Show for Box[T] { fn show(in self) -> i64 { 1 } } impl [U: mod copy] Show for Box[U] { fn show(in self) -> i64 { 2 } } fn main() -> i64 { 0 }",
    "copy struct Box[T: mod copy] { v: T } trait Show { fn show(in self) -> i64; } impl Show for Box[i64] { fn show(in self) -> i64 { 1 } } impl Show for Box[bool] { fn show(in self) -> i64 { 2 } } fn main() -> i64 { 0 }",
    "copy struct Box[T: mod copy] { v: T } trait Show { fn show(in self) -> i64; } impl [T: mod copy] Show for Box[T] { fn show(in self) -> i64 { 1 } } fn main() -> i64 { 0 }",
];

/// How many of `OVERLAP_SOURCES` answer with Rust's exact rows.
const OVERLAP_MIN_MATCHED: usize = 3;

#[test]
fn overlapping_canonical_impls_match_rust_or_decline() {
    let mut tally = Tally::default();
    for (i, source) in OVERLAP_SOURCES.iter().enumerate() {
        tally.compare(&format!("overlap {i}"), source);
    }
    tally.report("overlapping impls");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= OVERLAP_MIN_MATCHED,
        "{} match",
        tally.matched
    );
}

/// Calls of a callee whose effect the checked function's closed row lacks,
/// each with whether the chain answers Rust's E0401 row (a function with a
/// row tail may provide the effect through it: declined).
const MISSING_EFFECT_SOURCES: &[(&str, bool)] = &[
    // An undeclared effect, or one given no type arguments, in a checked
    // function's row: Rust's E0400 at the function, before the body's rows.
    ("fn bad() -> u64 eff [Ghost] { true }", true),
    ("fn bad() eff [Ghost] {}", true),
    (
        "effect G[T] { fn g() -> u64; } fn bad() -> u64 eff [G] { true }",
        true,
    ),
    ("fn bad(a: u64, b: u64) -> u64 eff [Ghost] { a + b }", true),
    (
        "effect G[T] { fn g() -> u64; } fn bad() eff [Ghost, G] {}",
        true,
    ),
    ("fn bad() eff [Fail[u64], Ghost] { Fail::raise(1) }", true),
    // Arguments of the wrong count keep their own checks: declined.
    (
        "effect G[T] { fn g() -> u64; } fn bad() eff [G[u64, u64]] {}",
        false,
    ),
    (
        "struct Shared { hits: Atomic[u64] }\neffect Log { fn log(x: u64); }\nfn body(in s: Shared, i: u64) eff [Log] { Log::log(i) }\nfn main() -> u64 { let s = Shared { hits: Atomic::new(0) }; parallel_for(in s, 8, body); 0 }",
        false,
    ),
    (
        "fn effectful() eff [Fail[i64]] {} fn main() { effectful(); }",
        true,
    ),
    (
        "linear effect Ask { fn ask() -> i64; } fn g() -> i64 eff [Ask] { Ask::ask() } fn main() -> i64 { g() }",
        true,
    ),
    (
        "fn effectful() eff [Fail[i64]] {} fn other() eff [Fail[i64]] {} fn main() { effectful(); other(); }",
        true,
    ),
    (
        "fn effectful() eff [Fail[i64]] {} fn main() { let a = false && { effectful(); true }; }",
        true,
    ),
    (
        "effect Log { fn log(n: i64); } fn effectful() eff [Fail[i64], Log] {} fn main() eff [Log] { effectful(); }",
        true,
    ),
    (
        "fn effectful() eff [Fail[i64]] {} fn main() eff [Fail[i64]] { effectful(); }",
        false,
    ),
    // Failing operations report in the order of Rust's walk.
    ("fn f(a: i64, b: i64) -> i64 { let c = a + b; c + a }", true),
    ("fn f(a: u64, b: u64) -> u64 { a / b + a + b }", true),
    ("fn f(a: u64, b: u64) -> u64 { (a + b) / (a - b) }", true),
    // With another error the function is checked again, and each failing
    // operation reports where it is typed (`failure_here`).
    ("fn f(a: u64, b: u64) -> bool { a / b }", true),
];

#[test]
fn missing_effect_rows_match_rust() {
    let mut tally = Tally::default();
    for (i, (source, answered)) in MISSING_EFFECT_SOURCES.iter().enumerate() {
        let name = format!("missing effect {i}");
        tally.compare(&name, source);
        let rows = rust(source).expect(source);
        let reached = matches!(vesper(source), Answer::Rows(_));
        if rows.is_empty() {
            assert_eq!(vesper(source), Answer::Declined(CERTIFIED.into()), "{name}");
        } else {
            assert_eq!(reached, *answered, "{name}: {rows:?}");
        }
    }
    tally.report("missing effect sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

#[test]
fn unresolved_method_preserves_the_linear_receiver() {
    for source in [
        "linear struct Ticket {} linear gen fn tickets() -> Ticket { yield Ticket {}; }
         fn main() { let cursor = tickets(); (sink cursor).drain(); }",
        "linear struct Ticket {} fn main() { let t = Ticket {}; (sink t).missing(); }",
    ] {
        let rows = rust(source).expect(source);
        assert!(rows.iter().any(|d| d.code == "E0302"));
        assert_eq!(vesper(source), Answer::Rows(rows_of(&rows)), "{source}");
    }
}

/// A call on a boxed object resolves to the trait's vtable stub: the stub's
/// receiver pass lends or moves the box, as the method's own does.
#[test]
fn boxed_object_receivers_follow_the_methods_pass() {
    for source in [
        "{T}fn total(in b: Box[dyn Shape]) -> i64 { wrapping_add(b.area(), b.sides()) } fn main() -> i64 { 0 }",
        "{T}struct W { b: Box[dyn Shape] } fn total(in w: W) -> i64 { w.b.area() } fn main() -> i64 { 0 }",
    ] {
        let source = source.replace("{T}", DYN_TRAITS);
        assert!(rust(&source).unwrap().is_empty(), "{source}");
        assert_eq!(
            vesper_fields(&source),
            Err("post-checks".into()),
            "{source}"
        );
    }
    // A method taking `self` by value moves the box out of a borrowed parameter.
    let moving = "trait Eat { fn eat(sink self) -> i64; } impl Eat for i64 { fn eat(sink self) -> i64 { self } } fn total(in b: Box[dyn Eat]) -> i64 { b.eat() } fn main() -> i64 { 0 }";
    assert!(!rust(moving).unwrap().is_empty());
    assert_rejected_exactly_or_declined(moving, "ownership-move");
}

/// Moves of a non-copy value into a call inside a loop: Rust accepts them
/// when every path that moves leaves the loop (`break` of that loop or
/// `return`) before its next iteration.
const AFFINE_LOOP_PRELUDE: &str = "struct Token { id: i64 }
         fn take(sink t: Token) {}
         fn peek(in t: Token) {}
         ";

const AFFINE_LOOP_ACCEPTED: &[&str] = &[
    "fn f(sink t: Token) { loop { take(sink t); break; } }",
    "fn f(sink t: Token, c: bool) { loop { if c { take(sink t); break; } } }",
    "fn f(sink t: Token, c: bool) -> i64 { loop { if c { take(sink t); return 1; } } }",
    // The `break` follows the `if`: the move is never followed by the back edge.
    "fn f(sink t: Token, c: bool) { loop { if c { take(sink t); } break; } }",
    "fn f(sink t: Token, c: bool) { loop { if c { take(sink t); } else { take(sink t); } break; } }",
];

/// Each of these brings a path that moved the binding back to the loop's
/// start (E0312), or uses it after the loop (E0303): Vesper answers Rust's
/// rows or declines, and never certifies.
const AFFINE_LOOP_REJECTED: &[&str] = &[
    "fn f(sink t: Token) { for i in 0..3 { take(sink t); } }",
    "fn f(sink t: Token) { loop { take(sink t); continue; } }",
    "fn f(sink t: Token) { loop { take(sink t); } }",
    // A `continue` brings a moving path back.
    "fn f(sink t: Token, c: bool) { loop { take(sink t); if c { continue; } break; } }",
    // The `break` only leaves the inner loop.
    "fn f(sink t: Token) { loop { for j in 0..2 { take(sink t); break; } } }",
    "fn f(sink t: Token) { for i in 0..3 { loop { take(sink t); break; } } }",
    // The exit is conditional.
    "fn f(sink t: Token, c: bool) { loop { take(sink t); if c { break; } } }",
    "fn f(sink t: Token, c: bool) { loop { take(sink t); let x = 1; if c { return; } } }",
    // The binding is used after the loop that moved it.
    "fn f(sink t: Token) { loop { take(sink t); break; } peek(in t); }",
    "fn f(sink t: Token) { loop { take(sink t); break; } loop { take(sink t); break; } }",
];

#[test]
fn affine_moves_in_loops_certify_only_when_every_path_exits() {
    for body in AFFINE_LOOP_ACCEPTED {
        let source = format!("{AFFINE_LOOP_PRELUDE}{body} fn main() -> i64 {{ 0 }}");
        assert!(rust(&source).unwrap().is_empty(), "{source}");
        assert_eq!(
            vesper_fields(&source),
            Err("post-checks".into()),
            "{source}"
        );
    }
    for body in AFFINE_LOOP_REJECTED {
        let source = format!("{AFFINE_LOOP_PRELUDE}{body} fn main() -> i64 {{ 0 }}");
        assert!(!rust(&source).unwrap().is_empty(), "{source}");
        assert_rejected_exactly_or_declined(&source, "ownership-move");
    }
}

/// The fixtures checked without their `.vsys`: unknown effects, handles and
/// types make Rust's rows a cascade (E0400 for `Ffi`, an E0201/E0206 pair per
/// call, E0211/E0212, E0208, E0202 and E0302) interleaved with typing and
/// ownership rows per function. Each must answer with Rust's exact rows.
const FFI_CASCADE_FIXTURES: &[&str] = &[
    "tests/fixtures/ffi_handles/aead.ves",
    "tests/fixtures/ffi_lowering/bridge.ves",
    "tests/fixtures/ffi_lowering/sandbox.ves",
    "tests/fixtures/foreign_memory/xsk.ves",
];

#[test]
fn ffi_cascade_fixtures_match_rust() {
    let mut tally = Tally::default();
    for file in FFI_CASCADE_FIXTURES {
        let source = std::fs::read_to_string(repo().join(file)).unwrap();
        tally.compare(file, &source);
    }
    tally.report("ffi cascade fixtures");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert_eq!(tally.matched, FFI_CASCADE_FIXTURES.len());
}

/// A projected copy write borrows the record even when a sibling may be
/// linear. The proof must still reject discarding a linear field, mutation
/// through a shared borrow and writes outside the declared projection.
#[test]
fn inout_copy_field_of_generic_record_preserves_ownership() {
    let source = "struct Tagged[T] { payload:T, tag:u64 }
        fn bump[T](inout cell.{tag}: Tagged[T]) -> u64 {
            let old = cell.tag;
            cell.tag = wrapping_add(old,1);
            old
        }
        fn main() -> u64 { 0 }";
    assert!(rust(source).unwrap().is_empty());
    assert_eq!(vesper(source), Answer::Declined(CERTIFIED.into()));
    assert_eq!(vesper_fields(source), Err(CERTIFIED.into()));

    for (source, code) in [
        (
            "struct Tagged[T] { payload:T, tag:u64 } fn overwrite[T](inout cell:Tagged[T], sink value:T) {cell.payload=value;} fn main()->u64 {0}",
            "E0302",
        ),
        (
            "struct Tagged[T] { payload:T, tag:u64 } fn shared[T](in cell:Tagged[T]) {cell.tag=1;} fn main()->u64 {0}",
            "E0307",
        ),
        (
            "struct Tagged[T] { payload:T, tag:u64 } fn wrong[T](inout cell.{payload}:Tagged[T]) {cell.tag=1;} fn main()->u64 {0}",
            "E0304",
        ),
        (
            "linear struct Token { raw:u64 } struct Tagged[T] { payload:T, tag:u64 } fn overwrite(inout cell:Tagged[Token], sink value:Token) {cell.payload=value;} fn main()->u64 {0}",
            "E0302",
        ),
    ] {
        let diagnostics = rust(source).unwrap();
        assert!(diagnostics.iter().any(|d| d.code == code));
        match vesper(source) {
            Answer::Rows(rows) => assert_eq!(rows, rows_of(&diagnostics)),
            Answer::Declined(reason) => assert_ne!(reason, CERTIFIED),
        }
    }
}

/// A field with a modality beside no declaration error is the ownership
/// walk's: a `@@linear` field makes its struct linear (E0302 when dropped),
/// and an argument past a callee's parameters (E0207) is never typed, so it
/// consumes nothing.
const LINEAR_FIELD_SOURCES: &[&str] = &[
    "copy struct OwnedFd { raw: i64 @@linear } fn main() -> i64 { let fd = OwnedFd { raw: 7 }; 0 }",
    "copy struct OwnedFd { raw: i64 @@linear } fn main() -> i64 { let fd = OwnedFd { raw: 7 }; let OwnedFd { raw } = fd; raw }",
    "copy struct OwnedFd { raw: i64 @@linear } fn close(sink fd: OwnedFd) -> i64 { let OwnedFd { raw } = fd; raw } fn main() -> i64 { close(OwnedFd { raw: 7 }) }",
    "copy struct OwnedFd { raw: i64 @@linear } fn main() -> i64 { let fd = OwnedFd { raw: 7 }; let g = fd; 0 }",
    "linear enum Ticket { Empty, Full(i64) } fn f(sink t: Ticket) -> i64 { match t { Ticket::Empty => 0, Ticket::Full(id) => id } } fn g(x: u64) -> u64 { g(x, x) }",
    "linear enum Ticket { Empty, Full(i64) } fn f(sink t: Ticket) -> i64 { match t { Ticket::Empty => 0, Ticket::Full(id) => id } } fn g(sink t: Ticket) -> i64 { f(t, t) }",
    "linear enum Ticket { Empty, Full(i64) } fn f(sink t: Ticket) -> i64 { match t { Ticket::Empty => 0, Ticket::Full(id) => id } } fn g(sink a: Ticket, sink b: Ticket) -> i64 { f(a, b) }",
    "linear enum Ticket { Empty, Full(i64) } fn f(sink t: Ticket) -> i64 { match t { Ticket::Empty => 0, Ticket::Full(id) => id } } fn g(x: u64) -> u64 { let h = |y: u64| y; h(x, x) }",
];

/// The fewest of [`LINEAR_FIELD_SOURCES`] answered with Rust's rows.
const MIN_LINEAR_FIELD_ANSWERED: usize = 5;

#[test]
fn projection_from_linear_temporaries_matches_rust() {
    for source in [
        "linear struct Ticket { value: u64 } fn read() -> u64 { Ticket { value: 42 }.value }",
        "linear struct Ticket { value: u64 } gen fn items() -> u64 {
            yield ({ yield 0; Ticket { value: 42 } }).value;
        }",
    ] {
        let rows = rust(source).expect(source);
        assert!(rows.iter().any(|d| d.code == "E0306"), "{source}");
        assert_eq!(vesper(source), Answer::Rows(rows_of(&rows)), "{source}");
    }
}

#[test]
fn linear_fields_and_extra_arguments_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, source) in LINEAR_FIELD_SOURCES.iter().enumerate() {
        tally.compare(&format!("linear field {i}"), source);
    }
    tally.report("linear field sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= MIN_LINEAR_FIELD_ANSWERED,
        "{} match",
        tally.matched
    );
}
/// The fewest of [`FAILING_OPERATION_SOURCES`] the chain answers with Rust's
/// rows (all of them today).
const MIN_FAILING_OPERATION_ANSWERED: usize = 9;

/// Failing operations (checked arithmetic, division, indexing) of a function
/// that declares no `Fail`, beside other errors: Rust reports each E0401 where
/// it types the operation, between the rows of its operands and the row of
/// its result.
const FAILING_OPERATION_SOURCES: &[&str] = &[
    "fn f() -> u64 { 1u32 + 2u64 }",
    "fn f() -> u64 { true + 1 }",
    "fn f(a: u64, b: u64) -> u64 { let x: bool = a + b; 0 }",
    "fn f(a: u64, b: u64) -> u64 { wrapping_add(a + b, missing) }",
    "fn f(a: u64, b: u64) -> u64 { let x = a + b; let y = x * b; false }",
    "fn f(a: u64, b: u64) -> u64 { a / b + true }",
    "fn f(a: i64, b: i64) -> i64 { missing + a / b }",
    "fn f(a: u64, b: u64) -> bool { a + b }",
    "fn f(a: f64, b: u64) -> f64 { a + b }",
    "fn f(a: u64, b: u64) -> u64 eff [Fail[ArithOverflow]] { a + b + true }",
    "fn f(a: u64) -> u64 { let g = |x: u64| x + a; g(1) + true }",
];

#[test]
fn failing_operations_beside_errors_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, source) in FAILING_OPERATION_SOURCES.iter().enumerate() {
        tally.compare(&format!("failing operation {i}"), source);
    }
    tally.report("failing operation sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= MIN_FAILING_OPERATION_ANSWERED,
        "{} match",
        tally.matched
    );
}

const STREAM_PRELUDE: &str = "gen fn nums() -> u64 { yield 1; yield 2; }
linear struct Ticket { amount: u64 }
fn consume(sink ticket: Ticket) -> u64 { let Ticket { amount } = ticket; amount }
linear gen fn tickets(sink last: Ticket) -> Ticket {
    yield Ticket { amount: 20 };
    yield last;
}
affine struct Cur { value: u64 }
impl Cur {
    fn next(inout self) -> Option[u64] {
        let value = self.value;
        self.value = 0;
        if value == 0 { Option::None } else { Option::Some(value) }
    }
}
";

/// `for x in source` over an owned generator: `true` sources are valid (Rust
/// reports nothing and the chain certifies); the others break an ownership
/// rule and must match Rust or decline, never certify.
const STREAM_FOR_SOURCES: &[(&str, bool)] = &[
    (
        "fn main() -> u64 { let mut source = nums(); let mut t: u64 = 0; for n in source { t = wrapping_add(t, n); } t }",
        true,
    ),
    (
        "fn main() -> u64 { let mut source = nums(); let mut t: u64 = 0; for n in source { t = wrapping_add(t, n); break; } t }",
        true,
    ),
    (
        "fn main() -> u64 { let mut source = nums(); let mut t: u64 = 0; for n in inout source { t = n; } for n in source { t = wrapping_add(t, n); } t }",
        true,
    ),
    (
        "fn main() -> u64 { let mut source = nums(); let mut t: u64 = 0; for n in source { t = n; } for n in source { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let mut t: u64 = 0; for n in nums() { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let mut source = tickets(sink Ticket { amount: 22 }); let mut t: u64 = 0; for k in source { t = wrapping_add(t, consume(sink k)); } t }",
        true,
    ),
    (
        "fn main() -> u64 { let mut source = tickets(sink Ticket { amount: 22 }); let mut t: u64 = 0; for k in inout source { t = consume(sink k); break; } for k in source { t = wrapping_add(t, consume(sink k)); } t }",
        true,
    ),
    (
        "fn main() -> u64 { let mut source = tickets(sink Ticket { amount: 22 }); let mut t: u64 = 0; for k in source { t = 1; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let mut source = tickets(sink Ticket { amount: 22 }); let mut t: u64 = 0; for k in source { t = consume(sink k); break; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let mut source = tickets(sink Ticket { amount: 22 }); let mut t: u64 = 0; for k in source { t = consume(sink k); } for k in source { t = consume(sink k); } t }",
        false,
    ),
    (
        "linear gen fn relay(sink last: Ticket) -> Ticket { yield from tickets(sink last); } fn main() -> u64 { 0 }",
        true,
    ),
    (
        "fn main() -> u64 { let c = Cur { value: 3 }; let mut t: u64 = 0; for n in c { t = wrapping_add(t, n); } t }",
        true,
    ),
    (
        "fn main() -> u64 { let c = Cur { value: 3 }; let mut t: u64 = 0; for n in c { t = n; } for n in c { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let c = Cur { value: 3 }; let mut t: u64 = 0; for n in c { t = n; break; } for n in c { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let c = Cur { value: 3 }; let mut t: u64 = 0; for n in c { t = n; } let d = c; t }",
        false,
    ),
    (
        "fn main() -> u64 { let c = Cur { value: 3 }; let mut t: u64 = 0; for n in c { t = n; } for n in c { t = n; } for n in c { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let c = Cur { value: 3 }; let flag = true; let mut t: u64 = 0; if flag { for n in c { t = n; } } for n in c { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let c = Cur { value: 3 }; let mut t: u64 = 0; for _ in 0..2 { for n in c { t = n; } } t }",
        false,
    ),
];

#[test]
fn owned_generator_loop_diagnostics_match_rust() {
    for source in [
        "linear struct Ticket {} gen fn tickets() -> Ticket { yield Ticket {}; } fn main() { for _ in tickets() {} }",
        "linear struct Ticket {} linear gen fn tickets() -> Ticket { yield Ticket {}; } fn main() { for _ in tickets() {} }",
        "linear gen fn items() -> u64 { yield 1; } fn main() { for _ in items() { break; } }",
    ] {
        let rows = rust(source).expect(source);
        assert!(!rows.is_empty(), "{source}");
        assert_eq!(vesper(source), Answer::Rows(rows_of(&rows)), "{source}");
    }
    let nested = "linear gen fn items() -> u64 { yield 1; } fn main() { for _ in items() { for _ in 0..1 { break; } } }";
    assert!(rust(nested).expect(nested).is_empty());
    assert_eq!(vesper(nested), Answer::Declined(CERTIFIED.into()));
}

#[test]
fn stream_for_loops_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (body, valid)) in STREAM_FOR_SOURCES.iter().enumerate() {
        let source = format!("{STREAM_PRELUDE}{body}");
        let name = format!("stream for {i}");
        tally.compare(&name, &source);
        let rows = rust(&source).expect(&source);
        let answer = vesper(&source);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}");
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
        }
    }
    let fixture = include_str!("fixtures/lean_extract/linear_generator.ves");
    tally.compare("linear_generator fixture", fixture);
    assert_eq!(vesper(fixture), Answer::Declined(CERTIFIED.into()));
    tally.report("stream for sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        certified >= MIN_STREAM_FOR_CERTIFIED,
        "{certified} certified"
    );
    assert!(
        tally.matched >= MIN_STREAM_FOR_MATCHED,
        "{} match",
        tally.matched
    );
}

/// The valid sources of [`STREAM_FOR_SOURCES`].
const MIN_STREAM_FOR_CERTIFIED: usize = 7;

/// How many of `STREAM_FOR_SOURCES` answer with Rust's exact rows.
const MIN_STREAM_FOR_MATCHED: usize = 7;

const INTO_STREAM_PRELUDE: &str = "affine struct Cursor { value: u64 }
impl Cursor {
    fn next(inout self) -> Option[u64] {
        let value = self.value;
        self.value = 0;
        if value == 0 { Option::None } else { Option::Some(value) }
    }
}
affine struct Source { value: u64 }
impl Source {
    fn into_stream(sink self) -> Cursor { Cursor { value: self.value } }
}
fn make() -> Source { Source { value: 4 } }
linear struct Pipe { value: u64 }
impl Pipe {
    fn next(inout self) -> Option[u64] { Option::None }
}
affine struct Open { value: u64 }
impl Open {
    fn into_stream(sink self) -> Pipe { Pipe { value: self.value } }
}
copy struct Plain { value: u64 }
impl Plain {
    fn into_stream(sink self) -> Cursor { Cursor { value: self.value } }
}
affine struct Bare { value: u64 }
impl Bare {
    fn into_stream(sink self) -> Plain { Plain { value: self.value } }
}
";

/// `for x in source` where the type converts with `into_stream(sink self)`
/// and the stream has `next(inout self) -> Option[T]`: `true` sources are
/// valid (Rust reports nothing and the chain certifies); the others must
/// match Rust or decline, never certify.
const INTO_STREAM_SOURCES: &[(&str, bool)] = &[
    (
        "fn main() -> u64 { let source = Source { value: 5 }; let mut t: u64 = 0; for n in source { t = wrapping_add(t, n); } t }",
        true,
    ),
    (
        "fn main() -> u64 { let source = Source { value: 5 }; let mut t: u64 = 0; for n in source { t = n; break; } t }",
        true,
    ),
    (
        "fn total(sink source: Source) -> u64 { let mut t: u64 = 0; for n in source { t = wrapping_add(t, n); } t } fn main() -> u64 { total(sink make()) }",
        true,
    ),
    (
        "fn main() -> u64 { let mut t: u64 = 0; for n in make() { t = wrapping_add(t, n); } t }",
        true,
    ),
    (
        "fn main() -> u64 { let source = Source { value: 5 }; let mut t: u64 = 0; for n in source { t = n; } for n in source { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let source = Source { value: 5 }; let mut t: u64 = 0; for n in source { t = n; } t + source.value }",
        false,
    ),
    (
        "fn main() -> u64 { let source = Source { value: 5 }; let mut t: u64 = 0; for n in source { let m: bool = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let source = Open { value: 5 }; let mut t: u64 = 0; for n in source { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let source = Plain { value: 5 }; let mut t: u64 = 0; for n in source { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let source = Bare { value: 5 }; let mut t: u64 = 0; for n in source { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let source = Source { value: 5 }; let mut t: u64 = 0; let mut i: u64 = 0; while i < 2 { for n in source { t = n; } i = i + 1; } t }",
        false,
    ),
];

#[test]
fn into_stream_for_loops_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (body, valid)) in INTO_STREAM_SOURCES.iter().enumerate() {
        let source = format!("{INTO_STREAM_PRELUDE}{body}");
        let name = format!("into_stream for {i}");
        tally.compare(&name, &source);
        let rows = rust(&source).expect(&source);
        let answer = vesper(&source);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}");
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
        }
    }
    tally.report("into_stream for sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        certified >= MIN_INTO_STREAM_CERTIFIED,
        "{certified} certified"
    );
}

/// The valid sources of [`INTO_STREAM_SOURCES`].
const MIN_INTO_STREAM_CERTIFIED: usize = 4;

/// Moves out of a borrowed parameter (E0305): Rust records the place moved
/// without a cause, so a later use is E0303 with only the binding label and a
/// later move is refused again. Each must match Rust's rows or decline.
const BORROWED_MOVE_SOURCES: &[&str] = &[
    "struct L { a: u64 } fn f(v: L) -> u64 { let a = v; let b = v; 0 }",
    "struct L { a: u64 } fn f(v: L) -> u64 { let a = v; 0 }",
    "struct L { a: u64 } fn f(inout v: L) -> u64 { let a = v; 0 }",
    "struct L { a: u64 } fn f(v: L) -> u64 { let a = v; let b = v; let c = v; 0 }",
    "struct L { a: u64 } fn read(x: L) -> u64 { 0 } fn f(v: L) -> u64 { let a = v; read(v) }",
    "struct L { a: u64 } fn read(x: L) -> u64 { 0 } fn f(v: L) -> u64 { read(v); let a = v; 0 }",
    "struct L { a: u64 } fn f(v: L) -> u64 { let a = v; v.a }",
    "struct L { a: u64 } fn f(v: L, c: bool) -> u64 { if c { let a = v; } 0 }",
    "struct L { a: u64 } fn f(sink v: L) -> u64 { let a = v; 0 }",
    "struct L { a: u64 } fn f(sink v: L) -> u64 { let a = v; let b = v; 0 }",
];

/// How many of `BORROWED_MOVE_SOURCES` answer with Rust's exact rows.
const BORROWED_MOVE_MIN_MATCHED: usize = 8;

#[test]
fn borrowed_parameter_moves_match_rust_or_decline() {
    let mut tally = Tally::default();
    for (i, source) in BORROWED_MOVE_SOURCES.iter().enumerate() {
        tally.compare(&format!("borrowed move {i}"), source);
    }
    tally.report("borrowed parameter moves");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= BORROWED_MOVE_MIN_MATCHED,
        "{} match",
        tally.matched
    );
}

/// A borrowed-parameter move appended to files whose generated code (a
/// generator's lowered frame, a bound stub) spans the appended function, and
/// to a Pact module the first pass types clean: the ownership rows are the
/// module's, found before pass 2.
const MOVE_ERROR: &str =
    "struct MutantL { a: u64 } fn mutant_move(v: MutantL) -> u64 { let a = v; let b = v; 0 }";

const GENERATED_SPAN_SOURCES: &[(&str, &str)] = &[
    (
        "failing_generator",
        include_str!("fixtures/lean_extract/failing_generator.ves"),
    ),
    (
        "generator_residual_callback",
        include_str!("fixtures/lean_extract/generator_residual_callback.ves"),
    ),
    (
        "owned_effect_branch",
        include_str!("fixtures/lean_extract/owned_effect_branch.ves"),
    ),
    (
        "bounded max",
        include_str!("fixtures/bounded_generics/max.ves"),
    ),
];

#[test]
fn moves_beside_generated_code_and_bounds_match_rust() {
    let mut tally = Tally::default();
    for (name, source) in GENERATED_SPAN_SOURCES {
        tally.compare(name, &format!("{source}\n{MOVE_ERROR}\n"));
    }
    tally.report("moves beside generated code");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert_eq!(tally.matched, GENERATED_SPAN_SOURCES.len());
}

/// A struct and a function that consume it, then a `main` whose body is
/// `HANDLER_HEAD` + the line + `HANDLER_TAIL`.
const HANDLER_PRELUDE: &str = "linear struct Token { id: i64 }
fn spend(sink t: Token) -> i64 { let Token { id } = t; id }
fn main() -> i64 {
    handle Fail[ArithOverflow] in {
";

const HANDLER_TAIL: &str = "
    } with {
        return v => v,
        raise(e, _) => -7,
    }
}";

/// Bodies of the handled block of [`HANDLER_PRELUDE`]: a linear binding made
/// inside the body is live at the overflow of `m + 1`.
const HANDLED_BODIES: &[&str] = &[
    "let t = Token { id: 1 }; let m = 9223372036854775807; let w = m + 1; spend(sink t) + w",
    "let t = Token { id: 1 }; let u = Token { id: 2 }; let m = 9223372036854775807; let w = m + 1; let a = spend(sink t); let b = spend(sink u); a + b + w",
    "let m = 9223372036854775807; let t = Token { id: 1 }; let w = m + 1; spend(sink t) + w",
    "let m = 9223372036854775807; let w = m + 1; let t = Token { id: 1 }; spend(sink t) + w",
    "let t = Token { id: 1 }; let a = spend(sink t); let m = 9223372036854775807; a + (m + 1)",
    "let t = Token { id: 1 }; let u = Token { id: 2 }; spend(sink t) + spend(sink u)",
    "let t = Token { id: 1 }; let u = Token { id: 2 }; let m = 9223372036854775807; let w = m + 1; spend(sink t) + spend(sink u) + w",
];

/// Whole programs: a clause that overflows while it holds the continuation of
/// a linear effect (E0402), and clauses for an operation the effect does not
/// declare (E0405).
const HANDLER_CLAUSE_SOURCES: &[&str] = &[
    include_str!("fixtures/lockstep/reject_abort_with_live_continuation.ves"),
    include_str!("fixtures/lockstep/reject_unknown_operation.ves"),
    "linear effect Ask { fn ask() -> i64; }
fn main() -> i64 {
    handle Ask in { Ask::ask() } with {
        return x => x,
        ask(k) => k(1),
        bogus(k) => k(7),
    }
}",
    "linear effect Ask { fn ask() -> i64; }
fn main() -> i64 {
    handle Ask in { Ask::ask() } with {
        return x => x,
        bogus(k) => { let t = 9223372036854775807; k(t + 1) },
    }
}",
    "effect Ask { fn ask() -> i64; }
fn main() -> i64 {
    handle Ask in { Ask::ask() } with {
        return x => x,
        ask(k) => 1,
        other(k) => 2,
    }
}",
];

/// The least of the handler sources the chain answers with Rust's rows.
const MIN_HANDLER_ANSWERED: usize = 9;

#[test]
fn handler_abort_and_unknown_operation_rows_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, body) in HANDLED_BODIES.iter().enumerate() {
        let source = format!("{HANDLER_PRELUDE}{body}{HANDLER_TAIL}");
        tally.compare(&format!("handled body {i}"), &source);
    }
    for (i, source) in HANDLER_CLAUSE_SOURCES.iter().enumerate() {
        tally.compare(&format!("handler clause {i}"), source);
    }
    tally.report("handler sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= MIN_HANDLER_ANSWERED,
        "{} match",
        tally.matched
    );
}

/// The shared start of [`KEPT_BODIES`]: a linear struct, its consumer and an
/// abortable function.
const KEPT_PRELUDE: &str = "linear struct L {}
fn eat(sink x: L) { let L {} = x; }
fn g() -> u64 eff [Fail[u64]] { Fail::raise(1) }
";

/// The clauses of the handler of [`KEPT_BODIES`].
const KEPT_CLAUSES: &str = "with { return v => v, raise(e, k) => 0, }";

/// Functions of [`KEPT_PRELUDE`] whose handler catches an abort that crosses
/// a linear binding made before its body: the body must not consume it (E0402
/// at the first checkpoint), and a body that leaves it alone is valid.
const KEPT_BODIES: &[&str] = &[
    "let x = L {}; handle Fail[u64] in { let n = g(); eat(sink x); n } KEPT",
    "let x = L {}; let r = handle Fail[u64] in { g() } KEPT; eat(sink x); r",
    "let y = L {}; let x = L {}; handle Fail[u64] in { let n = g(); eat(sink x); eat(sink y); n } KEPT",
    "let x = L {}; let r = handle Fail[u64] in { let z = L {}; let n = g(); eat(sink z); n } KEPT; eat(sink x); r",
    "let x = L {}; handle Fail[u64] in { eat(sink x); g() } KEPT",
    "let x = L {}; handle Fail[u64] in { handle Fail[u64] in { let n = g(); eat(sink x); n } KEPT } with { return v => v, raise(e, k) => 1, }",
    "let x = L {}; handle Fail[ArithOverflow] in { let m = 18446744073709551615; let w = m + 1; eat(sink x); w } with { return v => v, raise(e, _) => 0, }",
    "let x = L {}; let r = handle Fail[u64] in { handle Fail[u64] in { g() } KEPT } with { return v => v, raise(e, k) => 1, }; eat(sink x); r",
    "let x = L {}; handle Fail[u64] in { let y = L {}; let r = handle Fail[u64] in { let n = g(); eat(sink y); n } KEPT; eat(sink x); r } with { return v => v, raise(e, k) => 1, }",
    "let x = L {}; handle Fail[u64] in { handle Fail[bool] in { let n = g(); eat(sink x); n } KEPT } with { return v => v, raise(e, k) => 1, }",
    "let x = L {}; handle c: Fail[u64] in { let n = g(); eat(sink x); n } KEPT",
    "let x = L {}; handle Fail[u64] in { handle b: Fail[u64] in { let n = g(); eat(sink x); n } KEPT } with { return v => v, raise(e, k) => 1, }",
];

/// The least of [`KEPT_BODIES`] the chain answers with Rust's rows or as clean.
const MIN_KEPT_ANSWERED: usize = 12;

#[test]
fn bindings_kept_by_a_catching_handler_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, body) in KEPT_BODIES.iter().enumerate() {
        let body = body.replace("KEPT", KEPT_CLAUSES);
        let source = format!("{KEPT_PRELUDE}fn f() -> u64 {{ {body} }}\n");
        tally.compare(&format!("kept body {i}"), &source);
    }
    tally.report("kept bodies");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    let answered = tally.matched + tally.declined.get(CERTIFIED).copied().unwrap_or(0);
    assert!(answered >= MIN_KEPT_ANSWERED, "{answered} answered");
}

/// Types that mention region handles in a mismatch: Rust's
/// `regions::mismatch` message, E0792 across regions and E0200 within one.
const REGION_MISMATCH_SOURCES: &[&str] = &[
    "fn f() -> i64 { region a { let p = a.box(1); let q: i64 = p; 0 } }",
    "fn f() -> i64 { region a { region b { let p = a.box(1); let q: RegionBox[b, i64] = p; 0 } } }",
    "fn f() -> i64 { region a { let p = a.box(1); let q: RegionBox[a, bool] = p; 0 } }",
    "fn f() -> i64 { region a { let p = a.box(1); let q: (i64, RegionBox[a, i64]) = (1, p); let r: RegionBox[a, i64] = q; 0 } }",
    "fn f() -> i64 { region a { region b { let m = a.checkpoint(); let n: Watermark[b] = m; 0 } } }",
    "fn f() -> i64 { region a { let m = a.checkpoint(); let n: RegionBox[a, i64] = m; 0 } }",
];

#[test]
fn region_type_mismatches_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, source) in REGION_MISMATCH_SOURCES.iter().enumerate() {
        tally.compare(&format!("region mismatch {i}"), source);
    }
    tally.report("region mismatch sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// A row variable's word is a value elsewhere: a parameter or a scrutinee named
/// like a generic of another function neither makes it unscoped nor hides a
/// real unscoped row.
const ROW_NAME_SOURCES: &[&str] = &[
    "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } enum Mutant { A, B } fn m(e: Mutant) -> u64 { match e { Mutant::A => 1 } }",
    "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn m(e: u64) -> u64 { true }",
    "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn m(e: u64) -> u64 eff [e] { 1 }",
    "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) } fn m(sink g: fn(u64) -> u64 eff [e]) -> u64 { 1 }",
];

#[test]
fn row_variable_words_outside_brackets_are_values() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, source) in ROW_NAME_SOURCES.iter().enumerate() {
        tally.compare(&format!("row name {i}"), source);
    }
    tally.report("row name sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    // The first two are answered; an undeclared `e` inside a row declines.
    assert_eq!(tally.matched, 2);
    assert_eq!(tally.declined.values().sum::<usize>(), 2);
}

// ------------------------------------------------------------------ markers

/// `@vesper/check-lower-input`'s `checked_markers_text`: the missing passing
/// markers `vesper migrate --call-modes` writes (src/check/call_markers.rs).
fn markers_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| {
        Package::load("packages/vesper-check-lower-input").entry("checked_markers_text", true)
    })
}

/// The pass number `checked_markers_text` prints for each pass.
const PASS_INOUT: usize = 1;
const PASS_SINK: usize = 2;

/// What `migrate`'s `checked` (src/migrate_commands.rs) answers for the
/// parsed `source`, in `checked_markers_text`'s layout, or `None` when the
/// source does not parse cleanly.
fn rust_markers(source: &str) -> Option<String> {
    use vesper::ast::Pass;
    let parsed = vesper::parser::parse_for_compilation(source, true);
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let (checked, markers) =
        vesper::check::call_markers::collect(|| vesper::check::check(&parsed.module));
    if let Some(d) = checked.diagnostics.first() {
        return Some(format!("error {}: {}\n", d.code, d.message));
    }
    let mut text = String::from("ok");
    for m in markers {
        let pass = match m.pass {
            Pass::Inout => PASS_INOUT,
            Pass::Sink => PASS_SINK,
            Pass::Escrow => Pass::ESCROW_WIRE_TAG as _,
            Pass::Out => Pass::OUT_WIRE_TAG as _,
            Pass::In => unreachable!(),
        };
        text.push_str(&format!(
            "\nM {pass} {} {} {} {}",
            m.argument.start, m.argument.end, m.call.start, m.call.end
        ));
    }
    text.push('\n');
    Some(text)
}

/// `source` with the `inout`/`sink` marker of each plain call argument
/// removed: the markers a migration writes back. A marker is removed when a
/// name or field path follows it, then `,` or `)` (not a parameter's `:`).
fn without_markers(source: &str) -> String {
    let bytes = source.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut out = String::new();
    let mut at = 0;
    while at < bytes.len() {
        let keyword = ["inout ", "sink "]
            .into_iter()
            .find(|k| source[at..].starts_with(k) && (at == 0 || !word(bytes[at - 1])));
        if let Some(keyword) = keyword {
            let mut end = at + keyword.len();
            while end < bytes.len() && (word(bytes[end]) || bytes[end] == b'.') {
                end += 1;
            }
            let named = end > at + keyword.len();
            if named && matches!(bytes.get(end), Some(b',' | b')')) {
                at += keyword.len();
                continue;
            }
        }
        let ch = source[at..].chars().next().unwrap();
        out.push(ch);
        at += ch.len_utf8();
    }
    out
}

/// Marker sources that name the shapes `migrate_commands`' tests pin.
const MARKER_SOURCES: &[&str] = &[
    "linear struct Ticket { id: u64 }
fn close(sink ticket: Ticket) -> u64 { let Ticket { id } = ticket; id }
fn add(inout n: u64, sink delta: u64) { n = n +% delta; }
fn main() -> u64 {
    let mut n = 0;
    let one = Ticket { id: 19 };
    let two = 2;
    add((n), two);
    close(/* owned */ (one)) +% close(Ticket { id: 21 }) +% n
}",
    "linear struct Ticket { id: u64 }
fn main() -> u64 {
    region r {
        let checkpoint = r.checkpoint();
        r.commit(checkpoint);
        let old = r.checkpoint();
        r.rewind(old);
        let ticket = Ticket { id: 42 };
        let boxed = r.box(ticket);
        let Ticket { id } = r.take(boxed);
        id
    }
}",
    "linear struct Ticket { id: u64 }
trait Redeem { fn redeem(sink self) -> u64; }
impl Redeem for Ticket {
    fn redeem(sink self) -> u64 { let Ticket { id } = self; id }
}
fn main() -> u64 { let ticket = Ticket { id: 42 }; ticket.redeem() }",
    "fn fill(inout v: ChunkSeq[u8], b: u8) { v.push(b); }
fn main() -> u64 {
    let mut v: ChunkSeq[u8] = ChunkSeq::new[u8]();
    fill(v, 1);
    v.len()
}",
    "linear struct Ticket { id: u64 }
fn main() -> u64 {
    let mut slot = Ticket { id: 1 };
    let fresh = Ticket { id: 2 };
    let old = replace(inout slot, fresh);
    let Ticket { id } = old;
    let Ticket { id: other } = slot;
    id +% other
}",
    "fn main() -> u64 {
    let mut a = 1;
    let mut b = 2;
    swap(inout a, inout b);
    a +% b
}",
    "fn main() -> u64 {
    let mut text = String::new();
    let fresh = String::new();
    let old = replace(inout text, fresh);
    old.len()
}",
    "fn take(inout slot: String, sink fresh: String) -> String { replace(inout slot, fresh) }
fn main() -> u64 {
    let mut text = String::new();
    let old = take(inout text, String::new());
    old.len()
}",
];

#[test]
fn missing_markers_match_rust() {
    let _quiet = std::env::var(HARNESS_VERBOSE).is_err().then(quiet_panics);
    let mut sources: Vec<(String, String)> = MARKER_SOURCES
        .iter()
        .enumerate()
        .map(|(i, s)| (format!("marker source {i}"), (*s).to_owned()))
        .collect();
    for (name, source) in single_files() {
        let stripped = without_markers(&source);
        if stripped != source {
            sources.push((format!("{name} (markers removed)"), stripped));
        }
        sources.push((name, source));
    }
    let (mut matched, mut with_markers, mut left_out) = (0, 0, 0);
    let mut declined: BTreeMap<String, usize> = BTreeMap::new();
    let mut differ = vec![];
    for (name, source) in &sources {
        let reference = std::panic::catch_unwind(|| rust_markers(source));
        let Ok(Some(reference)) = reference else {
            left_out += 1;
            continue;
        };
        let answer = std::panic::catch_unwind(|| markers_entry().text(source.as_bytes()));
        match answer {
            Ok(text) if text == reference => {
                matched += 1;
                with_markers += usize::from(reference.contains("\nM "));
            }
            Ok(text) => match text.strip_prefix(ANSWER_DECLINED) {
                Some(reason) => {
                    let reason = reason.trim_end().to_owned();
                    if std::env::var(HARNESS_VERBOSE).is_ok() {
                        eprintln!("{name}: declined {reason}; rust {reference:?}");
                    }
                    *declined.entry(reason).or_default() += 1;
                }
                None => differ.push(format!("{name}: rust {reference:?}, vesper {text:?}")),
            },
            Err(_) => differ.push(format!("{name}: the Vesper chain failed")),
        }
    }
    let declined_total: usize = declined.values().sum();
    eprintln!(
        "markers: {matched} match ({with_markers} with markers), {declined_total} declined, \
         {} differ, {left_out} left out",
        differ.len()
    );
    for (reason, n) in &declined {
        eprintln!("  declined {reason}: {n}");
    }
    for d in differ.iter().take(24) {
        eprintln!("  {d}");
    }
    assert!(differ.is_empty(), "{} markers differ", differ.len());
    assert!(with_markers > 0, "no source exercised a marker");
}

/// `for b in [97, 255]`: unsuffixed elements take the kind of the loop
/// variable's uses, else the default kind.
const LITERAL_ARRAY_SOURCES: &[(&str, bool)] = &[
    (
        "fn sum() -> u64 {
    let mut n: u64 = 0;
    for b in [97, 255, 195] { n = wrapping_add(n, b); }
    n
}",
        true,
    ),
    (
        "fn signed() -> i64 {
    let mut n: i64 = 0;
    for i in [1, 0, 0, -1, 0] { n = wrapping_add(n, i); }
    n
}",
        true,
    ),
    (
        "fn count() -> u64 {
    let mut n: u64 = 0;
    for b in [1, 2, 3] { n = wrapping_add(n, 1); }
    n
}",
        true,
    ),
    (
        "fn pick(x: u8) -> u8 {
    let mut m: u8 = 0;
    for b in [97, 255] { if b == x { m = b; } }
    m
}",
        true,
    ),
    // A literal outside the use's kind, and a negative one for an unsigned
    // use (Rust rejects both).
    (
        "fn wide() -> u8 {
    let mut m: u8 = 0;
    for b in [97, 300] { m = b; }
    m
}",
        false,
    ),
    (
        "fn negative() -> u64 {
    let mut m: u64 = 0;
    for b in [1, -1] { m = b; }
    m
}",
        false,
    ),
    // A linear value consumed in the body repeats (E0312).
    (
        "linear struct Token { n: u64 }
fn take(sink t: Token) -> u64 { t.n }
fn run() -> u64 {
    let t = Token { n: 1 };
    let mut n: u64 = 0;
    for a in [1, 2] { n = wrapping_add(n, take(t)); }
    n
}",
        false,
    ),
];

const MIN_LITERAL_ARRAY_CERTIFIED: usize = 4;

#[test]
fn literal_array_for_loops_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (body, valid)) in LITERAL_ARRAY_SOURCES.iter().enumerate() {
        let name = format!("literal array for {i}");
        tally.compare(&name, body);
        let Some(rows) = rust(body) else { continue };
        let answer = vesper(body);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {body}: {rows:?}");
            assert_eq!(answer, Answer::Declined(CERTIFIED.into()), "{name}: {body}");
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {body}"
            );
        }
    }
    tally.report("literal array for sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        certified >= MIN_LITERAL_ARRAY_CERTIFIED,
        "{certified} certified"
    );
}

/// Calls with an `inout` field argument and another argument that evaluates a
/// read of the same binding: Rust reserves the loan, so reads (`in`, copy
/// field reads) are accepted and a write, move or `inout` lend is E0301.
const READ_IN_ARGUMENT_PRELUDE: &str = "pub struct Db { pub a: ChunkSeq[u64], pub b: ChunkSeq[u64], pub rev: u64 } fn word_at(in s: ChunkSeq[u64], i: u64) -> u64 { match s.try_get(i) { Option::Some(x) => x, Option::None => 0 } } fn set_word(inout s: ChunkSeq[u64], i: u64, x: u64) { } fn bump(inout db: Db) -> u64 { 1 } fn eat(sink db: Db) -> u64 { 1 } fn peek(in db: Db) -> u64 { db.rev }";

const READ_IN_ARGUMENT_SOURCES: &[(&str, bool)] = &[
    (
        "fn t(inout db: Db, r: u64) { set_word(inout db.a, r, db.rev); }",
        true,
    ),
    (
        "fn t(inout db: Db, r: u64) { set_word(inout db.a, r, wrapping_add(word_at(in db.a, r), 1)); }",
        true,
    ),
    (
        "fn t(inout db: Db, r: u64) { set_word(inout db.a, r, word_at(in db.b, r)); }",
        true,
    ),
    (
        "fn t(inout db: Db, r: u64) { set_word(inout db.a, r, peek(in db)); }",
        true,
    ),
    (
        "fn t(inout db: Db, r: u64) { set_word(inout db.a, r, wrapping_add(peek(in db), word_at(in db.b, r))); }",
        true,
    ),
    (
        "fn t(inout db: Db, r: u64) { set_word(inout db.a, r, bump(inout db)); }",
        false,
    ),
    (
        "fn t(sink db: Db, r: u64) { set_word(inout db.a, r, eat(sink db)); }",
        false,
    ),
    (
        "fn t(inout db: Db, r: u64) { set_word(inout db.a, r, wrapping_add(bump(inout db), 1)); }",
        false,
    ),
];

/// How many of `READ_IN_ARGUMENT_SOURCES` must certify (valid ones).
const READ_IN_ARGUMENT_MIN_CERTIFIED: usize = 3;

#[test]
fn reads_in_arguments_of_an_inout_call_match_rust_or_decline() {
    let mut certified = 0;
    for (i, (body, valid)) in READ_IN_ARGUMENT_SOURCES.iter().enumerate() {
        let source = format!("{READ_IN_ARGUMENT_PRELUDE} {body}");
        let Some(rows) = rust(&source) else { continue };
        let answer = vesper(&source);
        if *valid {
            assert!(rows.is_empty(), "read {i}: Rust rejects {body}: {rows:?}");
            if answer == Answer::Declined(CERTIFIED.into()) {
                certified += 1;
            }
        } else if rows.is_empty() {
            assert!(
                matches!(answer, Answer::Declined(_)),
                "read {i}: {answer:?}"
            );
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "read {i}: {answer:?} for {body}: {rows:?}"
            );
        }
    }
    assert!(
        certified >= READ_IN_ARGUMENT_MIN_CERTIFIED,
        "{certified} certified"
    );
}

const LOOP_WRITE_PRELUDE: &str = "fn grow(inout w: ChunkSeq[u64]) { w.push(1); }
fn eat(sink w: ChunkSeq[u64]) -> u64 { widen_u64(w.len()) }
fn fresh() -> ChunkSeq[u64] { let mut v: ChunkSeq[u64] = ChunkSeq::new[u64](); v.push(1); v }
";

/// A `for` over a `ChunkSeq` name whose body writes, lends `inout` or moves
/// it is Rust's E0301 (one row per access); reads are fine. `true` sources
/// are valid; the others must match Rust or decline, never certify.
const LOOP_WRITE_SOURCES: &[(&str, bool)] = &[
    (
        "fn f() -> u64 { let v = fresh(); let mut t: u64 = 0; for x in v { t = wrapping_add(t, wrapping_add(x, widen_u64(v.len()))); } t }",
        true,
    ),
    (
        "fn f() -> u64 { let v = fresh(); let mut t: u64 = 0; for x in v { t = wrapping_add(t, x); if v.try_get(0).unwrap_or(0) == 1 { t = 2; } } t }",
        true,
    ),
    (
        "fn f() -> u64 { let mut v = fresh(); let mut t: u64 = 0; for x in v { v.push(x); t = x; } t }",
        false,
    ),
    (
        "fn f(inout v: ChunkSeq[u64]) -> u64 { let mut t: u64 = 0; for x in v { v.push(x); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut v = fresh(); let mut t: u64 = 0; for x in v { grow(inout v); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut v = fresh(); let mut t: u64 = 0; for x in v { v = fresh(); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut v = fresh(); let mut t: u64 = 0; for x in v { v.push(x); v.push(x); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut v = fresh(); let mut t: u64 = 0; for x in v { t = wrapping_add(t, widen_u64(v.len())); v.push(x); } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut v = fresh(); let mut t: u64 = 0; for x in v { if x == 1 { v.push(x); } t = x; } t }",
        false,
    ),
    (
        "fn f(sink v: ChunkSeq[u64]) -> u64 { let mut v = v; let mut t: u64 = 0; for x in v { v.push(x); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let v = fresh(); let mut t: u64 = 0; for x in v { t = eat(sink v); } t }",
        false,
    ),
    (
        "fn f(v: ChunkSeq[u64]) -> u64 { let mut t: u64 = 0; for x in v { v.push(x); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut v = fresh(); let mut t: u64 = 0; for x in v { for y in v { v.push(y); } t = x; } t }",
        false,
    ),
];

/// The valid sources of [`LOOP_WRITE_SOURCES`] and how many answer Rust's rows.
const MIN_LOOP_WRITE_CERTIFIED: usize = 2;
const MIN_LOOP_WRITE_MATCHED: usize = 8;

#[test]
fn for_body_writes_of_the_iterated_sequence_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (body, valid)) in LOOP_WRITE_SOURCES.iter().enumerate() {
        let source = format!("{LOOP_WRITE_PRELUDE}{body}");
        let name = format!("loop write {i}");
        tally.compare(&name, &source);
        let Some(rows) = rust(&source) else { continue };
        let answer = vesper(&source);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}: {rows:?}");
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
        }
    }
    tally.report("loop write sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        certified >= MIN_LOOP_WRITE_CERTIFIED,
        "{certified} certified"
    );
    assert!(
        tally.matched >= MIN_LOOP_WRITE_MATCHED,
        "{} match",
        tally.matched
    );
}

const LOOP_PLACE_PRELUDE: &str =
    "pub struct G { pub ops: ChunkSeq[u64], pub names: ChunkSeq[String], pub n: u64 }
fn grow(inout w: ChunkSeq[u64]) { w.push(1); }
fn bump(inout g: G) { g.n = 1; }
fn peek(in g: G) -> u64 { g.n }
fn fresh() -> ChunkSeq[u64] { let mut v: ChunkSeq[u64] = ChunkSeq::new[u64](); v.push(1); v }
fn mk() -> G { G { ops: fresh(), names: ChunkSeq::new[String](), n: 0 } }
";

/// A `for` over a field path, a view or an array place whose body writes,
/// lends `inout` or moves an overlapping place is Rust's E0301 at that
/// place; a disjoint field and reads are fine. `true` sources are valid;
/// the others must match Rust or decline, never certify.
const LOOP_PLACE_SOURCES: &[(&str, bool)] = &[
    (
        "fn f() -> u64 { let mut g = mk(); let mut t: u64 = 0; for x in g.ops { g.n = x; t = x; } t }",
        true,
    ),
    (
        "fn f() -> u64 { let g = mk(); let mut t: u64 = 0; for x in g.ops { t = wrapping_add(wrapping_add(t, x), widen_u64(g.ops.len())); } t }",
        true,
    ),
    (
        "fn f() -> u64 { let g = mk(); let mut t: u64 = 0; for x in g.ops { t = wrapping_add(x, peek(g)); } t }",
        true,
    ),
    (
        "fn f() -> u64 { let mut v = fresh(); let mut t: u64 = 0; for x in v[0..1] { t = wrapping_add(x, widen_u64(v.len())); } t }",
        true,
    ),
    (
        "fn f() -> u64 { let mut g = mk(); let mut t: u64 = 0; for x in g.ops[0..1] { g.n = x; t = wrapping_add(t, x); } t }",
        true,
    ),
    (
        "fn f() -> u64 { let g = mk(); let mut t: u64 = 0; for x in g.ops.as_slice() { t = wrapping_add(x, peek(g)); } t }",
        true,
    ),
    (
        "fn f() -> u64 { let mut g = mk(); let mut t: u64 = 0; for x in g.ops { g.ops.push(x); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut g = mk(); let mut t: u64 = 0; for x in g.ops { grow(inout g.ops); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut g = mk(); let mut t: u64 = 0; for x in g.ops { g.ops = fresh(); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut g = mk(); let mut t: u64 = 0; for x in g.ops { bump(inout g); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut g = mk(); let mut t: u64 = 0; for x in g.ops { g.n = 1; g.ops.push(x); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut v = fresh(); let mut t: u64 = 0; for x in v[0..1] { v.push(x); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut v = fresh(); let mut t: u64 = 0; for x in v.as_slice() { v.push(x); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut g = mk(); let mut t: u64 = 0; for x in g.ops[0..1] { g.ops.push(x); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut g = mk(); let mut t: u64 = 0; for x in g.ops.as_slice() { g.ops.push(x); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut a = [1_u64, 2_u64]; let mut t: u64 = 0; for x in a { a[0] = x; t = x; } t }",
        false,
    ),
    (
        "fn f(inout g: G) -> u64 { let mut t: u64 = 0; for x in g.ops { g.ops.push(x); t = x; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut names: ChunkSeq[String] = ChunkSeq::new[String](); let mut t: u64 = 0; for s in names { names.push(String::new()); t = 1; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut names: ChunkSeq[String] = ChunkSeq::new[String](); let mut t: u64 = 0; for s in names { names.push(String::new()); names.push(String::new()); t = 1; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut names: ChunkSeq[String] = ChunkSeq::new[String](); let mut t: u64 = 0; for s in names { t = widen_u64(names.len()); } t }",
        true,
    ),
    (
        "fn f() -> u64 { let mut g = mk(); let mut t: u64 = 0; for s in g.names { g.names.push(String::new()); t = 1; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut g = mk(); let mut t: u64 = 0; for s in g.names { g.n = 1; t = widen_u64(g.names.len()); } t }",
        true,
    ),
    (
        "fn f() -> u64 { let v = fresh(); let mut names: ChunkSeq[String] = ChunkSeq::new[String](); let mut t: u64 = 0; for x in v { t = wrapping_add(t, x); } for s in names { names.push(String::new()); t = 1; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let v = fresh(); let mut names: ChunkSeq[String] = ChunkSeq::new[String](); let mut t: u64 = 0; for x in v { for s in names { names.push(String::new()); } t = wrapping_add(t, x); } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut names: ChunkSeq[String] = ChunkSeq::new[String](); let v = fresh(); let mut t: u64 = 0; for s in names { names.push(String::new()); t = 1; } for x in v { t = wrapping_add(t, x); } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut names: ChunkSeq[String] = ChunkSeq::new[String](); let mut t: u64 = 0; for i in 0..3 { t = wrapping_add(t, i); } for s in names { names.push(String::new()); t = 1; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let a = [1_u64, 2_u64]; let mut names: ChunkSeq[String] = ChunkSeq::new[String](); let mut t: u64 = 0; for y in a { t = wrapping_add(t, y); } for s in names { names.push(String::new()); t = 1; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut g = mk(); let mut t: u64 = 0; for x in g.ops { t = wrapping_add(t, x); } for s in g.names { g.names.push(String::new()); t = 1; } t }",
        false,
    ),
    (
        "fn f() -> u64 { let mut names: ChunkSeq[String] = ChunkSeq::new[String](); let mut t: u64 = 0; for s in names { names.push(String::new()); } for u in names { names.push(String::new()); t = 1; } t }",
        false,
    ),
    (
        "fn g(inout names: ChunkSeq[String]) -> u64 { let v = fresh(); let mut t: u64 = 0; for x in v { t = wrapping_add(t, x); } for s in names { names.push(String::new()); } t }\nfn f() -> u64 { let mut names: ChunkSeq[String] = ChunkSeq::new[String](); let mut t: u64 = 0; for s in names { names.push(String::new()); t = 1; } t }",
        false,
    ),
];

/// The valid sources of [`LOOP_PLACE_SOURCES`] and how many answer Rust's rows.
const MIN_LOOP_PLACE_CERTIFIED: usize = 7;
const MIN_LOOP_PLACE_MATCHED: usize = 12;

#[test]
fn for_body_writes_of_iterated_field_and_view_places_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (body, valid)) in LOOP_PLACE_SOURCES.iter().enumerate() {
        let source = format!("{LOOP_PLACE_PRELUDE}{body}");
        let name = format!("loop place {i}");
        tally.compare(&name, &source);
        let Some(rows) = rust(&source) else { continue };
        let answer = vesper(&source);
        eprintln!("{name}: {answer:?} rust {rows:?}");
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}: {rows:?}");
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
        }
    }
    tally.report("loop place sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        certified >= MIN_LOOP_PLACE_CERTIFIED,
        "{certified} certified"
    );
    assert!(
        tally.matched >= MIN_LOOP_PLACE_MATCHED,
        "{} match",
        tally.matched
    );
}

/// Element writes `a[i] op= v` on an array place type like Rust: the
/// bounds failure, the value's type and a compound operator's overflow.
/// `true` sources are valid; the others must match Rust or decline.
const ARRAY_WRITE_SOURCES: &[(&str, bool)] = &[
    (
        "fn f() -> u64 { let mut a = [1_u64, 2_u64]; a[0] = 5; a[1] }",
        true,
    ),
    (
        "fn f(i: u64) -> u64 eff [Fail[RuntimeError]] { let mut a = [1_u64, 2_u64]; a[i] = 5; a[0] }",
        true,
    ),
    (
        "fn f() -> u64 { let mut a = [1_u64, 2_u64]; let mut i: u64 = 0; while i < 2 { a[i] = i; i = wrapping_add(i, 1); } a[0] }",
        true,
    ),
    (
        "pub struct G { pub a: (u64, u64) } fn f() -> u64 { let mut g = G { a: (1, 2) }; g.a[0] = 3; g.a[1] }",
        true,
    ),
    (
        "fn f() -> u64 { let mut a = [1_u64, 2_u64]; a[0] = a[1]; a[0] <<= 2; a[1] }",
        true,
    ),
    (
        "fn f() -> u64 { let mut a = [1_u64, 2_u64]; a[1] += 5; a[1] }",
        false,
    ),
    (
        "fn f(i: u64) -> u64 { let mut a = [1_u64, 2_u64]; a[i] = 5; a[0] }",
        false,
    ),
    (
        "fn f() -> u64 { let mut a = [1_u64, 2_u64]; a[2] = 5; a[0] }",
        false,
    ),
    (
        "fn f() -> u64 { let mut a = [1_u64, 2_u64]; a[0] = true; a[0] }",
        false,
    ),
    (
        "fn f() -> u64 { let a = [1_u64, 2_u64]; a[0] = 5; a[1] }",
        false,
    ),
    (
        "fn f() -> u64 { let mut a = [[1_u64, 2_u64], [3_u64, 4_u64]]; a[0][1] = 9; a[1][0] }",
        false,
    ),
];

/// The valid sources of [`ARRAY_WRITE_SOURCES`] and how many answer Rust's rows.
const MIN_ARRAY_WRITE_CERTIFIED: usize = 5;
const MIN_ARRAY_WRITE_MATCHED: usize = 3;

#[test]
fn array_element_writes_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (source, valid)) in ARRAY_WRITE_SOURCES.iter().enumerate() {
        let name = format!("array write {i}");
        tally.compare(&name, source);
        let Some(rows) = rust(source) else { continue };
        let answer = vesper(source);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}: {rows:?}");
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
        }
    }
    tally.report("array write sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        certified >= MIN_ARRAY_WRITE_CERTIFIED,
        "{certified} certified"
    );
    assert!(
        tally.matched >= MIN_ARRAY_WRITE_MATCHED,
        "{} match",
        tally.matched
    );
}

const TRAIT_STREAM_PRELUDE: &str = "trait Pull { fn next(inout self) -> Option[u64]; }
trait Convert { fn into_stream(sink self) -> Tape; }
affine struct Tape { value: u64 }
impl Pull for Tape {
    fn next(inout self) -> Option[u64] {
        let value = self.value;
        self.value = 0;
        if value == 0 { Option::None } else { Option::Some(value) }
    }
}
affine struct Reel { value: u64 }
impl Convert for Reel {
    fn into_stream(sink self) -> Tape { Tape { value: self.value } }
}
fn make() -> Reel { Reel { value: 4 } }
affine struct Idle { value: u64 }
trait Peek { fn next(in self) -> Option[u64]; }
impl Peek for Idle {
    fn next(in self) -> Option[u64] { Option::None }
}
affine struct Bare { value: u64 }
";

/// `for x in source` where the stream's `next(inout self)` or the
/// iterable's `into_stream(sink self)` comes from a trait: `true` sources
/// are valid; the others must match Rust or decline, never certify.
const TRAIT_STREAM_SOURCES: &[(&str, bool)] = &[
    (
        "fn main() -> u64 { let source = Tape { value: 5 }; let mut t: u64 = 0; for n in source { t = wrapping_add(t, n); } t }",
        true,
    ),
    (
        "fn main() -> u64 { let source = Reel { value: 5 }; let mut t: u64 = 0; for n in source { t = wrapping_add(t, n); } t }",
        true,
    ),
    (
        "fn main() -> u64 { let mut t: u64 = 0; for n in make() { t = wrapping_add(t, n); } t }",
        true,
    ),
    (
        "fn main() -> u64 { let source = Tape { value: 5 }; let mut t: u64 = 0; for n in source { t = n; } for n in source { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let source = Reel { value: 5 }; let mut t: u64 = 0; for n in source { t = n; } for n in source { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let source = Tape { value: 5 }; let mut t: u64 = 0; for n in source { let m: bool = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let source = Idle { value: 5 }; let mut t: u64 = 0; for n in source { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let source = Bare { value: 5 }; let mut t: u64 = 0; for n in source { t = n; } t }",
        false,
    ),
    (
        "fn main() -> u64 { let v: ChunkSeq[u64] = ChunkSeq::new[u64](); let mut t: u64 = 0; for n in v { t = n; } t }",
        true,
    ),
];

#[test]
fn trait_stream_for_loops_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (body, valid)) in TRAIT_STREAM_SOURCES.iter().enumerate() {
        let source = format!("{TRAIT_STREAM_PRELUDE}{body}");
        let name = format!("trait stream for {i}");
        tally.compare(&name, &source);
        let Some(rows) = rust(&source) else { continue };
        let answer = vesper(&source);
        eprintln!("{name}: {answer:?} rust {rows:?}");
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}: {rows:?}");
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
        }
    }
    tally.report("trait stream for sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        certified >= MIN_TRAIT_STREAM_CERTIFIED,
        "{certified} certified"
    );
}

/// The valid sources of [`TRAIT_STREAM_SOURCES`].
const MIN_TRAIT_STREAM_CERTIFIED: usize = 4;

/// `for x in v` over a slice local bound by an immutable `let` of a view
/// (`let v = s.as_slice();`, `s.as_bytes()`, `s[a..b]`, `g.ops.as_slice()`).
/// `true` sources are valid; the others must match Rust or decline, never
/// certify: Rust's E1531 rejects a write or move of the viewed place while
/// the view is in scope.
const LET_VIEW_SOURCES: &[(&str, bool)] = &[
    (
        "fn f(in s: String) -> u64 { let v = s.as_bytes(); let mut t: u64 = 0; for b in v { t = wrapping_add(t, widen_u64(b)); } t }",
        true,
    ),
    (
        "fn f(in s: ChunkSeq[u8]) -> u64 { let v = s.as_slice(); let mut t: u64 = 0; for b in v { t = wrapping_add(t, widen_u64(b)); } t }",
        true,
    ),
    (
        "fn f(in s: ChunkSeq[u8]) -> u64 { let v = s[1..s.len()]; let mut t: u64 = 0; for b in v { t = wrapping_add(t, widen_u64(b)); } t }",
        true,
    ),
    (
        "fn f() -> u64 { let s = ChunkSeq::new[u8](); let v = s.as_slice(); let mut t: u64 = 0; for b in v { t = wrapping_add(t, widen_u64(b)); } t }",
        true,
    ),
    (
        "pub struct G { pub ops: ChunkSeq[u64] } fn f(in g: G) -> u64 { let v = g.ops.as_slice(); let mut t: u64 = 0; for b in v { t = wrapping_add(t, b); } t }",
        true,
    ),
    (
        "fn f(in s: ChunkSeq[u8]) -> u64 { let v = s[0..2]; let mut t: u64 = 0; for b in v { for c in v { t = wrapping_add(t, widen_u64(wrapping_add(b, c))); } } t }",
        true,
    ),
    (
        "fn f(inout s: ChunkSeq[u8]) -> u64 { let k = { let v = s.as_slice(); let mut t: u64 = 0; for b in v { t = wrapping_add(t, widen_u64(b)); } t }; s.push(1); k }",
        true,
    ),
    (
        "fn f(inout s: ChunkSeq[u8]) -> u64 { let v = s.as_slice(); let mut t: u64 = 0; for b in v { s.push(b); t = 1; } t }",
        false,
    ),
    (
        "fn f(inout s: ChunkSeq[u8]) -> u64 { let v = s.as_slice(); s.push(1); v.len() }",
        false,
    ),
    (
        "fn f(inout s: ChunkSeq[u8]) -> u64 { let v = s[0..1]; s.push(1); v.len() }",
        false,
    ),
    (
        "fn f(inout s: ChunkSeq[u8]) -> u64 { let v = s.as_slice(); let n = v.len(); s.push(1); n }",
        false,
    ),
    (
        "fn f(in s: ChunkSeq[ChunkSeq[u8]]) -> u64 { let v = s.as_slice(); let mut t: u64 = 0; for b in v { t = 1; } t }",
        true,
    ),
];

/// The valid sources of [`LET_VIEW_SOURCES`].
const MIN_LET_VIEW_CERTIFIED: usize = 8;

#[test]
fn let_bound_view_for_loops_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (source, valid)) in LET_VIEW_SOURCES.iter().enumerate() {
        let name = format!("let view {i}");
        tally.compare(&name, source);
        let Some(rows) = rust(source) else { continue };
        let answer = vesper(source);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}: {rows:?}");
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
            certified += 1;
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
            assert_ne!(answer, Answer::Declined(CERTIFIED.into()), "{name}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
            assert_ne!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
        }
    }
    tally.report("let view sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(certified >= MIN_LET_VIEW_CERTIFIED, "{certified} certified");
}

/// Writes and `inout` loans of the place a bound view reads, while the view
/// is in scope: Rust's E1531 at the place written. `true` sources are valid
/// (a disjoint field); the others must answer Rust's rows.
const VIEW_SOURCE_ROW_SOURCES: &[(&str, bool)] = &[
    (
        "fn f(inout s: ChunkSeq[u8]) -> u64 { let v = s.as_slice(); s.push(1); v.len() }",
        false,
    ),
    (
        "fn f(inout s: ChunkSeq[u8]) -> u64 { let v = s[0..1]; s.push(1); v.len() }",
        false,
    ),
    (
        "pub struct G { pub ops: ChunkSeq[u64], pub n: u64 } fn f(inout g: G) -> u64 { let v = g.ops.as_slice(); g.ops.push(1); v.len() }",
        false,
    ),
    (
        "pub struct G { pub ops: ChunkSeq[u64], pub n: u64 } fn f(inout g: G) -> u64 { let v = g.ops.as_slice(); g.n = 1; v.len() }",
        true,
    ),
    (
        "fn f(inout s: ChunkSeq[u8]) -> u64 { let v = s.as_slice(); s.push(1); s.push(2); v.len() }",
        false,
    ),
    (
        "fn f() -> u64 { let mut s = ChunkSeq::new[u8](); let v = s.as_slice(); s.push(1); v.len() }",
        false,
    ),
    (
        "fn g(inout x: ChunkSeq[u8]) { x.push(1); } fn f(inout s: ChunkSeq[u8]) -> u64 { let v = s.as_slice(); g(inout s); v.len() }",
        false,
    ),
    (
        "fn f(inout s: ChunkSeq[u8], c: bool) -> u64 { let v = s.as_slice(); if c { s.push(1); } v.len() }",
        false,
    ),
    (
        "pub struct G { pub ops: ChunkSeq[u64], pub n: u64 } fn f(inout g: G) -> u64 { let v = g.ops.as_slice(); g.ops.push(1); g.n = 2; v.len() }",
        false,
    ),
    (
        "fn f(inout s: ChunkSeq[u8]) -> u64 { let v = s.as_slice(); s = ChunkSeq::new[u8](); v.len() }",
        false,
    ),
    (
        "fn f(inout s: ChunkSeq[u8]) -> u64 { let v = s.as_slice(); s.clear(); v.len() }",
        false,
    ),
    (
        "fn f(inout s: ChunkSeq[u8]) -> u64 { let v = s.as_slice(); let k = s.len(); s.push(1); wrapping_add(k, v.len()) }",
        false,
    ),
    (
        "fn f(inout s: ChunkSeq[u8]) -> u64 { let v = s.as_slice(); let n = v.len(); s.push(1); n }",
        false,
    ),
];

#[test]
fn writes_of_a_viewed_place_answer_e1531() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, (source, valid)) in VIEW_SOURCE_ROW_SOURCES.iter().enumerate() {
        let name = format!("view source {i}");
        tally.compare(&name, source);
        let Some(rows) = rust(source) else { continue };
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}: {rows:?}");
            assert_eq!(
                vesper(source),
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
        } else {
            assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
            assert_eq!(
                vesper(source),
                Answer::Rows(rows_of(&rows)),
                "{name}: {source}"
            );
        }
    }
    tally.report("view source rows");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// Sources with `?` on `Result` (and `Option`) that returns early, `?` in
/// Pact modules, and indexed copy-element paths (#6882). They are inline: as
/// corpus files their `T` rows (typed over the unrewritten module, where Rust
/// types the rewritten one) would differ in the typing-input differentials,
/// and they would shift the mutant assignment of the corpus tests. `true`: Rust
/// accepts the source and the chain must certify it.
const TRY_SOURCES: &[(&str, bool)] = &[
    (
        r##"// `?` on `Result` that returns the error early, whose rewrite
// (`try_option::desugar`: `match e { Result::Ok($tryK) => $tryK,
// Result::Err($try_errorK) => return Result::Err($try_errorK) }`) checks
// clean. The Rust-free chain declined every module with one (reason
// `early-try`).
struct Failure {
    code: u64,
}

fn parse(in v: Slice[u64], at: u64) -> Result[u64, Failure] {
    match v.try_get(at) {
        Option::Some(x) => Result::Ok(x),
        Option::None => Result::Err(Failure { code: at }),
    }
}

fn sum_two(in v: Slice[u64]) -> Result[u64, Failure] {
    let a = parse(in v, 0)?;
    let b = parse(in v, 1)?;
    Result::Ok(wrapping_add(a, b))
}

fn collect(in v: Slice[u64]) -> Result[u64, Failure] {
    let mut seen = ChunkSeq::new[u64]();
    let a = parse(in v, 0)?;
    seen.push(a);
    let b = parse(in v, 1)?;
    seen.push(b);
    Result::Ok(seen.len())
}

fn scan(in v: Slice[u64]) -> Result[u64, Failure] {
    let mut total: u64 = 0;
    for i in 0..v.len() {
        let x = parse(in v, i)?;
        total = wrapping_add(total, x);
    }
    Result::Ok(total)
}

fn nested(in v: Slice[u64]) -> Result[u64, Failure] {
    Result::Ok(wrapping_add(parse(in v, 0)?, parse(in v, 1)?))
}

fn pushed(inout acc: ChunkSeq[u64], in v: Slice[u64]) -> Result[u64, Failure] {
    acc.push(parse(in v, 0)?);
    Result::Ok(acc.len())
}

fn counted(in v: Slice[u64]) -> Result[u64, u64] {
    let first = v.try_get(0);
    match first {
        Option::Some(x) => Result::Ok(x),
        Option::None => Result::Err(0),
    }
}

fn relay(in v: Slice[u64]) -> Result[u64, u64] {
    let n = counted(in v)?;
    Result::Ok(n)
}
"##,
        true,
    ),
    (
        r##"// `?` on `Result` next to type errors: the rows must be Rust's (the first
// round's rows are dropped when a `?` returns early).
fn first(in v: Slice[u64]) -> Result[u64, u64] {
    match v.try_get(0) {
        Option::Some(x) => Result::Ok(x),
        Option::None => Result::Err(1),
    }
}

fn wrong(in v: Slice[u64]) -> u64 {
    first(in v)?
}

fn mismatch(in v: Slice[u64]) -> Result[u64, u64] {
    let a = first(in v)?;
    let b: bool = a;
    Result::Ok(a)
}

fn other_error(in v: Slice[u64]) -> Result[u64, bool] {
    let a = first(in v)?;
    Result::Ok(a)
}
"##,
        false,
    ),
    (
        r##"// `?` on `Result` inside the arguments of a call that already holds an
// `inout` argument loan: Rust's rewrite returns across it (E0402).
fn first(in v: Slice[u64]) -> Result[u64, u64] {
    match v.try_get(0) {
        Option::Some(x) => Result::Ok(x),
        Option::None => Result::Err(1),
    }
}

fn put(inout acc: ChunkSeq[u64], x: u64) {
    acc.push(x);
}

fn explicit(in v: Slice[u64]) -> Result[u64, u64] {
    let mut acc = ChunkSeq::new[u64]();
    put(inout acc, first(in v)?);
    Result::Ok(acc.len())
}
"##,
        false,
    ),
    (
        r##"// `?` in a module Pact checks in two passes (a bounded generic and a trait
// call beside it): Rust's first pass runs the rewrite loop and hands the
// rewritten module to pass 2 (`check_core_for_pact`). The Rust-free chain
// declined every such module (reason `option-try`).
copy struct Point {
    x: i64,
    y: i64
}

impl Ord for Point {}

fn max[T: mod copy](in a: T, in b: T) -> T where T: Ord {
    match a.cmp(b) {
        Less => b,
        _ => a
    }
}

fn first(in v: Slice[i64]) -> Option[i64] {
    v.try_get(0)
}

fn second(in v: Slice[i64]) -> Option[i64] {
    v.try_get(1)
}

fn larger(in v: Slice[i64]) -> Option[i64] {
    let a = first(in v)?;
    let b = second(in v)?;
    Option::Some(max(a, b))
}

fn parse(in v: Slice[i64], at: u64) -> Result[i64, u64] {
    match v.try_get(at) {
        Option::Some(x) => Result::Ok(x),
        Option::None => Result::Err(at),
    }
}

fn farthest(in v: Slice[i64]) -> Result[Point, u64] {
    let x = parse(in v, 0)?;
    let y = parse(in v, 1)?;
    Result::Ok(max(Point { x: x, y: y }, Point { x: y, y: x }))
}
"##,
        true,
    ),
    (
        r##"// The same shapes next to a type error: Rust's rows are those of the
// rewritten module.
copy struct Point {
    x: i64,
    y: i64
}

impl Ord for Point {}

fn max[T: mod copy](in a: T, in b: T) -> T where T: Ord {
    match a.cmp(b) {
        Less => b,
        _ => a
    }
}

fn first(in v: Slice[i64]) -> Option[i64] {
    v.try_get(0)
}

fn larger(in v: Slice[i64]) -> Option[i64] {
    let a = first(in v)?;
    let b: bool = a;
    Option::Some(max(a, a))
}
"##,
        false,
    ),
    (
        r##"// Reads of a field through an element of a sequence or slice whose elements
// are copy: Rust's `element_paths` leaves them as they are (no element view),
// so the module is checked once. The Rust-free chain declined every module
// with one (reason `element-path`).
copy struct Pair {
    left: u64,
    right: u64
}

struct Table {
    rows: ChunkSeq[Pair],
    base: u64
}

impl Table {
    fn left_of(in self, at: u64) -> u64 eff [Fail[RuntimeError]] {
        self.rows[at].left
    }

    fn total(in self) -> u64 eff [Fail[RuntimeError]] {
        let mut sum = self.base;
        for i in 0..self.rows.len() {
            sum = wrapping_add(sum, self.rows[i].left);
            sum = wrapping_add(sum, self.rows[i].right);
        }
        sum
    }
}

fn sum_slice(in v: Slice[Pair]) -> u64 eff [Fail[RuntimeError]] {
    let mut sum: u64 = 0;
    for i in 0..v.len() {
        sum = wrapping_add(sum, v[i].right);
    }
    sum
}
"##,
        true,
    ),
    (
        r##"// A copy-element read next to a type error: the rows must be Rust's.
copy struct Pair {
    left: u64,
    right: u64
}

fn first_left(in v: Slice[Pair]) -> u64 eff [Fail[RuntimeError]] {
    let flag: bool = v[0].left;
    v[0].right
}
"##,
        false,
    ),
    (
        r##"// `?` whose operand leaves its payload or error open: Rust annotates it
// (`let $try_valueK: Result[default(T), E] = e`, E the function's error) before
// the match. The Rust-free chain declined every such `?` (reason `early-try`).
struct Failure {
    code: u64,
}

fn open_error(n: u64) -> Result[u64, u64] {
    let a = Result::Ok(n)?;
    Result::Ok(a)
}

fn literal_err() -> Result[u64, u64] {
    Result::Err(3)?;
    Result::Ok(1)
}

fn failing() -> Result[u64, Failure] {
    Result::Err(Failure { code: 7 })?;
    Result::Ok(2)
}

fn pair(n: u64) -> Result[(u64, bool), u64] {
    let p = Result::Ok((n, true))?;
    Result::Ok(p)
}
"##,
        true,
    ),
    (
        r##"// An annotated `?` next to type errors: Rust's rows are those of the
// rewritten module.
fn open_error(n: u64) -> Result[u64, u64] {
    let a = Result::Ok(n)?;
    let b: bool = a;
    Result::Ok(a)
}

fn narrow(n: u64) -> Result[u8, u64] {
    let a = Result::Ok(n)?;
    Result::Ok(a)
}
"##,
        false,
    ),
    (
        r##"// A literal payload takes its type from later uses in Rust (`u8` here, not
// the default `i64`): the chain declines it rather than guess.
fn literal() -> Result[u8, u64] {
    let a = Result::Ok(5)?;
    Result::Ok(a)
}
"##,
        true,
    ),
    (
        r##"// `?` in a region block: the rewrite's `return` is E0213.
fn first(in v: Slice[u64]) -> Result[u64, u64] {
    match v.try_get(0) {
        Option::Some(x) => Result::Ok(x),
        Option::None => Result::Err(1),
    }
}

fn arena_sum(in v: Slice[u64]) -> Result[u64, u64] {
    region arena(4096) {
        let a = first(in v)?;
        Result::Ok(a)
    }
}
"##,
        false,
    ),
    (
        r##"// `?` in a handled body whose handler does not take the error: it returns from the function.
fn first(in v: Slice[u64]) -> Result[u64, u64] {
    match v.try_get(0) {
        Option::Some(x) => Result::Ok(x),
        Option::None => Result::Err(1),
    }
}

fn guarded(in v: Slice[u64]) -> Result[u64, u64] {
    handle Fail[bool] in {
        let a = first(in v)?;
        Result::Ok(a)
    } with {
        return value => value,
        raise(error, resume) => Result::Err(2),
    }
}
"##,
        true,
    ),
    (
        r##"// `?` in a handler clause: E0213 (and E0404 for the captured slice).
fn first(in v: Slice[u64]) -> Result[u64, u64] {
    match v.try_get(0) {
        Option::Some(x) => Result::Ok(x),
        Option::None => Result::Err(1),
    }
}

fn guarded(in v: Slice[u64]) -> Result[u64, u64] {
    handle Fail[bool] in {
        Result::Ok(3)
    } with {
        return value => value,
        raise(error, resume) => {
            let a = first(in v)?;
            Result::Ok(a)
        },
    }
}
"##,
        false,
    ),
    (
        r##"// `?` while an owned linear binding is live: the rewrite's `return` leaves
// it unconsumed (E0302).
linear struct Token {
    id: u64,
}

fn first(in v: Slice[u64]) -> Result[u64, u64] {
    match v.try_get(0) {
        Option::Some(x) => Result::Ok(x),
        Option::None => Result::Err(1),
    }
}

fn holds(in v: Slice[u64]) -> Result[u64, u64] {
    let t = Token { id: 1 };
    let a = first(in v)?;
    let Token { id } = t;
    Result::Ok(wrapping_add(a, id))
}
"##,
        false,
    ),
    (
        r##"// `?` in a closure with a declared result: the rewrite's `return` leaves the
// closure, not the function.
fn first(n: u64) -> Result[u64, u64] {
    if n == 0 { Result::Err(1) } else { Result::Ok(n) }
}

fn apply(f: fn(u64) -> Result[u64, u64], n: u64) -> Result[u64, u64] {
    f(n)
}

fn run(in v: Slice[u64], n: u64) -> Result[u64, u64] {
    let f = |k: u64| -> Result[u64, u64] {
        let a = first(k)?;
        Result::Ok(a)
    };
    let g = apply(|m: u64| -> Result[u64, u64] {
        let a = first(m)?;
        Result::Ok(wrapping_add(a, n))
    }, 3);
    f(n)
}
"##,
        true,
    ),
    (
        r##"// `?` in a closure whose result is inferred, and a closure `?` with a type
// error: Rust's rows.
fn first(n: u64) -> Result[u64, u64] {
    if n == 0 { Result::Err(1) } else { Result::Ok(n) }
}

fn infer(n: u64) -> Result[u64, u64] {
    let g = |k: u64| {
        let a = first(k)?;
        Result::Ok(a)
    };
    g(n)
}

fn wrong(n: u64) -> Result[u64, u64] {
    let h = |k: u64| -> Result[u64, u64] {
        let a = first(k)?;
        let b: bool = a;
        Result::Ok(a)
    };
    h(n)
}
"##,
        false,
    ),
    (
        r##"// `break`, `continue` and `return` inside the arguments of a call that holds
// an `inout` loan: E0402 each, as in Rust.
fn put(inout acc: ChunkSeq[u64], x: u64) {
    acc.push(x);
}

fn jumps(in v: Slice[u64]) -> u64 {
    let mut acc = ChunkSeq::new[u64]();
    for i in 0..v.len() {
        put(inout acc, if i == 0 { break } else { i });
        put(inout acc, if i == 1 { continue } else { i });
    }
    put(inout acc, if v.len() == 0 { return 0 } else { 1 });
    acc.len()
}
"##,
        false,
    ),
    (
        r##"// `?` inside a bounded generic function and its instances (Pact pass 2).
copy struct Point {
    x: i64,
    y: i64
}

impl Ord for Point {}

fn first(in v: Slice[i64]) -> Option[i64] {
    v.try_get(0)
}

fn parse(in v: Slice[i64], at: u64) -> Result[i64, u64] {
    match v.try_get(at) {
        Option::Some(x) => Result::Ok(x),
        Option::None => Result::Err(at),
    }
}

fn larger[T: mod copy](in a: T, in b: T, in v: Slice[i64]) -> Option[T] where T: Ord {
    let x = first(in v)?;
    match a.cmp(b) {
        Less => Option::Some(b),
        _ => Option::Some(a)
    }
}

fn parsed[T: mod copy](in a: T, in b: T, in v: Slice[i64]) -> Result[T, u64] where T: Ord {
    let x = parse(in v, 0)?;
    match a.cmp(b) {
        Less => Result::Ok(b),
        _ => Result::Ok(a)
    }
}

fn use_it(in v: Slice[i64]) -> Option[Point] {
    larger(Point { x: 1, y: 2 }, Point { x: 3, y: 4 }, in v)
}

fn use_parsed(in v: Slice[i64]) -> Result[Point, u64] {
    parsed(Point { x: 1, y: 2 }, Point { x: 3, y: 4 }, in v)
}
"##,
        true,
    ),
    (
        include_str!("fixtures/option_try/question_mark_errors.ves"),
        false,
    ),
    (
        include_str!("fixtures/option_try/question_marks_over_loans_rejected.ves"),
        false,
    ),
    (
        include_str!("fixtures/option_try/question_marks_over_loans.ves"),
        true,
    ),
    (
        r##"fn first(in v: Slice[u64]) -> Option[u64] {
    v.try_get(0)
}

fn wrong(in v: Slice[u64]) -> u64 {
    first(in v)?
}
"##,
        false,
    ),
    (
        r##"fn first(in v: Slice[u64]) -> Option[u64] {
    v.try_get(0)
}

fn mismatch(in v: Slice[u64]) -> Option[u64] {
    let a = first(in v)?;
    let b: bool = a;
    Option::Some(a)
}
"##,
        false,
    ),
];

/// How many of `TRY_SOURCES` the chain must certify.
const MIN_TRY_CERTIFIED: usize = 9;

/// How many of `TRY_SOURCES` answer with Rust's exact rows.
const MIN_TRY_MATCHED: usize = 10;

#[test]
fn early_returning_question_marks_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (source, valid)) in TRY_SOURCES.iter().enumerate() {
        let name = format!("question mark {i}");
        tally.compare(&name, source);
        let Some(rows) = rust(source) else { continue };
        let answer = vesper(source);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}: {rows:?}");
            if answer == Answer::Declined(CERTIFIED.into()) {
                certified += 1;
            }
        } else if rows.is_empty() {
            assert!(matches!(answer, Answer::Declined(_)), "{name}: {answer:?}");
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} vs Rust {rows:?} for {source}"
            );
        }
    }
    tally.report("question mark sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(certified >= MIN_TRY_CERTIFIED, "{certified} certified");
    assert!(tally.matched >= MIN_TRY_MATCHED, "{} match", tally.matched);
}

/// `for x in v` where `v` is an `in` slice binding or a `.as_slice()` view
/// of an `in` parameter's place, with affine elements lent as `in` views, and
/// bounded byte views and interval views of slice locals. `true` sources are
/// valid; the others must match Rust or decline, never certify.
const LENT_VIEW_SOURCES: &[(&str, bool)] = &[
    (
        "pub affine struct EnvG { pub name: String, pub row: bool } pub struct Env { pub generics: ChunkSeq[EnvG] } fn f(in env: Env) -> u64 { let mut t: u64 = 0; for g in env.generics.as_slice() { if g.row { t = wrapping_add(t, 1); } } t }",
        true,
    ),
    (
        "pub affine struct V { pub name: String, pub number: u64 } pub struct S { pub vals: ChunkSeq[V] } fn f(in s: S) -> u64 { let retained = s.vals.as_slice(); let mut t: u64 = 0; for current in retained { t = wrapping_add(t, current.number); } t }",
        true,
    ),
    (
        "pub affine struct V { pub name: String, pub number: u64 } fn f(in vs: Slice[V]) -> u64 { let mut t: u64 = 0; for v in vs { t = wrapping_add(t, v.number); } t }",
        true,
    ),
    (
        "pub affine struct V { pub name: String, pub number: u64 } fn keep(in v: V) -> u64 { v.number } fn f(in vs: Slice[V]) -> u64 { let mut t: u64 = 0; for v in vs { t = wrapping_add(t, keep(in v)); } t }",
        true,
    ),
    (
        "fn f(in name: Str) -> bool { let bytes = name.as_bytes(); if bytes.len() == 0 { return false; } for byte in bytes { if byte == 1 { return false; } } true }",
        true,
    ),
    (
        "pub copy struct Blk { p: u32, n: u32 } pub struct S { pub blks: ChunkSeq[Blk] } fn f(in s: S, b: u64) -> u32 { if b < s.blks.len() { let view = s.blks.as_slice(); for row in view[b..wrapping_add(b, 1)] { return row.p; } } 0 }",
        true,
    ),
    (
        "pub struct S { pub paths: ChunkSeq[u8] } fn f(in s: S, a: u64, b: u64) -> u64 { let path = s.paths[a..b]; let mut t: u64 = 0; for byte in path[1..path.len()] { t = wrapping_add(t, widen_u64(byte)); } t }",
        true,
    ),
    (
        "fn f(in pointer: ChunkSeq[u8], prefix: Str) -> bool { let suffix = pointer[prefix.len()..pointer.len()]; let mut empty = true; for byte in suffix { if byte == 47 { empty = false; } } empty }",
        true,
    ),
    (
        "pub affine struct V { pub name: String, pub number: u64 } pub struct S { pub vals: ChunkSeq[V] } fn take(sink v: V) {} fn f(in s: S) -> u64 { let retained = s.vals.as_slice(); for current in retained { take(current); } 0 }",
        false,
    ),
    (
        "pub affine struct V { pub name: String, pub number: u64 } fn f(inout s: ChunkSeq[V]) -> u64 { let mut t: u64 = 0; for v in s.as_slice() { s.clear(); t = wrapping_add(t, v.number); } t }",
        false,
    ),
];

/// The valid sources of [`LENT_VIEW_SOURCES`].
const MIN_LENT_VIEW_CERTIFIED: usize = 8;

#[test]
fn lent_slice_and_byte_view_for_loops_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (source, valid)) in LENT_VIEW_SOURCES.iter().enumerate() {
        let name = format!("lent view {i}");
        tally.compare(&name, source);
        let Some(rows) = rust(source) else { continue };
        let answer = vesper(source);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}: {rows:?}");
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
            certified += 1;
        } else {
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
            assert_ne!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
        }
    }
    tally.report("lent view sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        certified >= MIN_LENT_VIEW_CERTIFIED,
        "{certified} certified"
    );
}

/// Match arms and `?` that bind a non-copy payload out of a borrowed
/// (`in`) parameter. `true` sources only read or borrow the binding and are
/// valid; the others move it out (Rust: E0305) and must match Rust or
/// decline, never certify.
const ARM_MOVE_SOURCES: &[(&str, bool)] = &[
    (
        "pub affine struct V { pub name: String, pub number: u64 } fn keep(in v: V) -> u64 { v.number } fn f(in o: Option[V]) -> u64 { match o { Option::Some(v) => v.number, Option::None => 0 } }",
        true,
    ),
    (
        "pub affine struct V { pub name: String, pub number: u64 } fn keep(in v: V) -> u64 { v.number } fn f(in o: Option[V]) -> Option[u64] { let v = match o { Option::Some(x) => x, Option::None => return Option::None }; Option::Some(v.number) }",
        false,
    ),
    (
        "pub affine struct V { pub name: String, pub number: u64 } fn keep(in v: V) -> u64 { v.number } fn f(in o: Option[V]) -> Option[u64] { let v = o?; Option::Some(v.number) }",
        false,
    ),
    (
        "pub affine struct V { pub name: String, pub number: u64 } fn keep(in v: V) -> u64 { v.number } fn f(in o: Option[V]) -> u64 { match o { Option::Some(v) => keep(in v), Option::None => 0 } }",
        true,
    ),
    (
        "pub affine struct V { pub name: String, pub number: u64 } fn keep(in v: V) -> u64 { v.number } fn f(sink o: Option[V]) -> Option[u64] { let v = o?; Option::Some(v.number) }",
        true,
    ),
    (
        "pub affine struct V { pub name: String, pub number: u64 } fn keep(in v: V) -> u64 { v.number } fn f(in o: Option[u64]) -> Option[u64] { let v = o?; Option::Some(v) }",
        true,
    ),
    (
        "pub affine struct V { pub name: String, pub number: u64 } fn keep(in v: V) -> u64 { v.number } pub struct S { pub o: Option[V] } fn f(in s: S) -> u64 { match s.o { Option::Some(v) => v.number, Option::None => 0 } }",
        true,
    ),
    (
        "pub affine struct V { pub name: String, pub number: u64 } fn keep(in v: V) -> u64 { v.number } fn f(in o: Option[V]) -> u64 { match o { Option::Some(v) => { let k = v; k.number }, Option::None => 0 } }",
        false,
    ),
];

/// The valid sources of [`ARM_MOVE_SOURCES`].
const MIN_ARM_MOVE_CERTIFIED: usize = 4;

#[test]
fn borrowed_arm_bindings_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    let mut certified = 0;
    for (i, (source, valid)) in ARM_MOVE_SOURCES.iter().enumerate() {
        let name = format!("arm move {i}");
        tally.compare(&name, source);
        let Some(rows) = rust(source) else { continue };
        let answer = vesper(source);
        if *valid {
            assert!(rows.is_empty(), "{name}: Rust rejects {source}: {rows:?}");
            assert_eq!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
            certified += 1;
        } else {
            assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
            assert!(
                matches!(answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
                "{name}: {answer:?} for {source}"
            );
            assert_ne!(
                answer,
                Answer::Declined(CERTIFIED.into()),
                "{name}: {source}"
            );
        }
    }
    tally.report("arm move sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(certified >= MIN_ARM_MOVE_CERTIFIED, "{certified} certified");
}

/// `for` over a view of non-copy elements of a place the function may change
/// (`inout`/`sink` parameters, `let mut` locals, their fields and intervals):
/// Rust answers one E0213 and checks no more of the loop.
const NON_COPY_VIEW_SOURCES: &[&str] = &[
    "pub affine struct V { pub name: String, pub number: u64 } fn f(inout s: ChunkSeq[V]) -> u64 { let mut t: u64 = 0; for v in s.as_slice() { t = wrapping_add(t, v.number); } t }",
    "pub affine struct V { pub name: String, pub number: u64 } fn f(sink s: ChunkSeq[V]) -> u64 { let mut t: u64 = 0; for v in s.as_slice() { t = wrapping_add(t, v.number); } t }",
    "pub affine struct V { pub name: String, pub number: u64 } fn f() -> u64 { let mut s = ChunkSeq::new[V](); let mut t: u64 = 0; for v in s.as_slice() { t = wrapping_add(t, v.number); } t }",
    "pub affine struct V { pub name: String, pub number: u64 } pub struct S { pub vals: ChunkSeq[V] } fn f(inout g: S) -> u64 { let mut t: u64 = 0; for v in g.vals.as_slice() { t = wrapping_add(t, v.number); } t }",
    "pub affine struct V { pub name: String, pub number: u64 } pub struct S { pub vals: ChunkSeq[V] } fn f(sink g: S) -> u64 { let mut t: u64 = 0; for v in g.vals.as_slice() { t = wrapping_add(t, v.number); } t }",
    "pub affine struct V { pub name: String, pub number: u64 } fn f(inout s: ChunkSeq[V]) -> u64 { let mut t: u64 = 0; for v in s[0..1] { t = wrapping_add(t, v.number); } t }",
    "pub affine struct V { pub name: String, pub number: u64 } fn f(inout s: ChunkSeq[V]) -> u64 { let mut t: u64 = 0; for v in s.as_slice() { t = wrapping_add(t, v.number); s.clear(); } t }",
    "pub affine struct V { pub name: String, pub number: u64 } fn f(inout s: ChunkSeq[V]) -> u64 { let mut t: u64 = 0; for v in s.as_slice() { let k: bool = v.number; } t }",
];

#[test]
fn views_of_changeable_places_with_non_copy_elements_answer_e0213() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in NON_COPY_VIEW_SOURCES.iter().enumerate() {
        let name = format!("non-copy view {i}");
        tally.compare(&name, source);
        let Some(rows) = rust(source) else { continue };
        assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
        assert_eq!(vesper(source), Answer::Rows(rows_of(&rows)), "{name}");
    }
    tally.report("non-copy view sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert_eq!(tally.matched, NON_COPY_VIEW_SOURCES.len());
}

/// Moves out of `match` arm bindings of a borrowed parameter's place: Rust's
/// E0305 (at the move, related at the binding), and E0303 for later uses.
const ARM_MOVE_ROW_SOURCES: &[&str] = &[
    "pub affine struct V { pub name: String, pub number: u64 } fn f(in o: Option[V]) -> Option[u64] { let v = match o { Option::Some(x) => x, Option::None => return Option::None }; Option::Some(v.number) }",
    "pub affine struct V { pub name: String, pub number: u64 } fn f(in o: Option[V]) -> u64 { match o { Option::Some(v) => { let k = v; k.number }, Option::None => 0 } }",
    "pub affine struct V { pub name: String, pub number: u64 } fn take(sink v: V) -> u64 { v.number } fn f(in o: Option[V]) -> u64 { match o { Option::Some(v) => take(sink v), Option::None => 0 } }",
    "pub affine struct V { pub name: String, pub number: u64 } fn f(in o: Option[V]) -> Option[V] { match o { Option::Some(v) => Option::Some(v), Option::None => Option::None } }",
    "pub affine struct V { pub name: String, pub number: u64 } pub struct S { pub o: Option[V] } fn f(in s: S) -> u64 { match s.o { Option::Some(v) => { let k = v; k.number }, Option::None => 0 } }",
    "pub affine struct V { pub name: String, pub number: u64 } fn f(inout o: Option[V]) -> u64 { match o { Option::Some(v) => { let k = v; k.number }, Option::None => 0 } }",
    "pub affine struct V { pub name: String, pub number: u64 } fn f(in o: Option[V]) -> u64 { match o { Option::Some(v) => { let k = v; let j = v; k.number }, Option::None => 0 } }",
    "pub affine struct V { pub name: String, pub number: u64 } fn f(in o: Option[V]) -> Option[u64] { let v = o?; Option::Some(v.number) }",
];

#[test]
fn arm_binding_moves_answer_e0305() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in ARM_MOVE_ROW_SOURCES.iter().enumerate() {
        let name = format!("arm move row {i}");
        tally.compare(&name, source);
        let Some(rows) = rust(source) else { continue };
        assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
        assert_eq!(
            vesper(source),
            Answer::Rows(rows_of(&rows)),
            "{name}: {source}"
        );
    }
    tally.report("arm move rows");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// Sources whose handler clause holds a `return` core typing refuses (E0213),
/// beside captures E0404 also reports.
const CLAUSE_RETURN_SOURCES: &[&str] = &[
    include_str!("fixtures/loops/reject/return_in_clause.ves"),
    "effect Ask { fn ask() -> i64; }
fn main(in v: Slice[u64]) -> i64 {
    handle Ask in { Ask::ask() } with {
        return value => value,
        ask(resume) => { let n = v.len(); return 3; },
    }
}",
    "effect Ask { fn ask() -> i64; }
fn main() -> i64 {
    let k = 7;
    handle Ask in { Ask::ask() } with {
        return value => value,
        ask(resume) => { return k; },
    }
}",
];

#[test]
fn returns_refused_in_clauses_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, source) in CLAUSE_RETURN_SOURCES.iter().enumerate() {
        tally.compare(&format!("clause return {i}"), source);
    }
    tally.report("clause return sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

/// Lent `for` loops whose body writes the iterated sequence, in modules that
/// also hold a rewrite Rust applies after the loops (`?`, a boxed object):
/// the second E0301 row's span is the loops' own, from the module as it was
/// before the rewrite.
const LENT_REWRITE_SOURCES: &[&str] = &[
    "pub affine struct V { pub name: String, pub number: u64 } fn g(in o: Option[u64]) -> Option[u64] { let v = o?; Option::Some(v) } fn f(inout s: ChunkSeq[V]) -> u64 { let mut t: u64 = 0; for v in s { t = wrapping_add(t, v.number); s.clear(); } t }",
    "pub affine struct V { pub name: String, pub number: u64 } fn f(inout s: ChunkSeq[V], o: Option[u64]) -> Option[u64] { let x = o?; for v in s { s.clear(); } Option::Some(x) }",
    "pub affine struct V { pub name: String, pub number: u64 } fn f(inout s: ChunkSeq[V], o: Option[u64]) -> Option[u64] { let x = o?; let mut t: u64 = 0; for v in s { t = wrapping_add(t, v.number); s.clear(); } Option::Some(wrapping_add(x, t)) }",
    "pub affine struct V { pub name: String, pub number: u64 } fn f(inout s: ChunkSeq[V], o: Option[u64]) -> Option[u64] { for v in s { s.clear(); } let x = o?; for w in s { s.clear(); } Option::Some(x) }",
    "pub affine struct V { pub name: String, pub number: u64 } pub trait Shape { fn area(in self) -> u64; } pub struct Sq { pub side: u64 } impl Shape for Sq { fn area(in self) -> u64 { self.side } } fn f(inout s: ChunkSeq[V]) -> u64 { let b: Box[dyn Shape] = Box::new[dyn Shape](Sq { side: 2 }); for v in s { s.clear(); } b.area() }",
];

#[test]
fn lent_loops_beside_later_rewrites_match_rust() {
    let _quiet = quiet_panics();
    let mut tally = Tally {
        clean_means_clean: true,
        ..Tally::default()
    };
    for (i, source) in LENT_REWRITE_SOURCES.iter().enumerate() {
        let name = format!("lent rewrite {i}");
        tally.compare(&name, source);
        let Some(rows) = rust(source) else { continue };
        assert!(!rows.is_empty(), "{name}: Rust accepts {source}");
        assert_eq!(
            vesper(source),
            Answer::Rows(rows_of(&rows)),
            "{name}: {source}"
        );
    }
    tally.report("lent rewrite sources");
    assert_eq!(tally.unparsed, 0);
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
}

#[test]
fn noncopy_sequence_reads_match_rust() {
    for binding in ["", "let xs = values();"] {
        let iterable = if binding.is_empty() { "values()" } else { "xs" };
        let source = format!(
            "affine struct Item {{ value: u64 }}
            fn values() -> ChunkSeq[Item] {{
                let mut items = ChunkSeq::new[Item]();
                items.push(sink Item {{ value: 42 }});
                items
            }}
            gen fn items() -> u64 {{
                {binding}
                for item in {iterable} {{ yield item.value; }}
            }}"
        );
        let rows = rust(&source).expect(&source);
        assert!(!rows.is_empty(), "{source}");
        assert_eq!(vesper(&source), Answer::Rows(rows_of(&rows)), "{source}");
    }
}

/// Wrong answers of the Rust-free `check` on tests/reject fixtures (#7212):
/// the text of E0210 for a `for` over a sequence, an array or a slice (the
/// rewritten `let`'s, but the range form keeps the `for`'s), and a generator
/// that takes a borrowed non-copy parameter (E0320, E0305), which Stage 2
/// would inline at its calls but must not accept. The bool is whether the
/// answer must be Rust's rows exactly.
const LOOP_REJECT_SOURCES: &[(&str, bool)] = &[
    (
        "gen fn lengths(in items: ChunkSeq[u64]) -> u64 { yield items.len(); } fn main() -> u64 { 0 }",
        true,
    ),
    (
        "fn f() -> u64 { let mut q: ChunkSeq[Option[u64]] = ChunkSeq::new(); q.push(Option::None); for Option::Some(x) in q {} 0 } fn main() -> u64 { 0 }",
        true,
    ),
    (
        "fn f() -> u64 { let a: [Option[u64]; 2] = [Option::None, Option::None]; for Option::Some(x) in a {} 0 } fn main() -> u64 { 0 }",
        true,
    ),
    (
        "fn f(in s: Slice[Option[u64]]) -> u64 { for Option::Some(x) in s {} 0 } fn main() -> u64 { 0 }",
        true,
    ),
    (
        "fn f() -> u64 { for Option::Some(x) in 0..3 {} 0 } fn main() -> u64 { 0 }",
        true,
    ),
];

#[test]
fn literal_constants_match_rust_and_others_decline() {
    let bad = "fn bad() -> u64 { true }";
    // Literal constants alone raise nothing of `arrays::check_world`: the
    // rows of the erroneous function are Rust's.
    for constants in [
        "const LIMIT: u64 = 8;",
        "const LIMIT: u64 = 8; const NAME: Str = \"x\";",
    ] {
        let source = format!("{constants} {bad}");
        let rows = rust(&source).expect(&source);
        assert!(!rows.is_empty(), "{source}");
        assert_eq!(vesper(&source), Answer::Rows(rows_of(&rows)), "{source}");
    }
    // A computed initializer, a constant named like a type and a cycle are
    // `arrays::check_world`'s: Vesper matches Rust or declines.
    for constants in [
        "const A: u64 = B; const B: u64 = A;",
        "struct Limit { n: u64 } const Limit: u64 = 1;",
        "const SUM: u64 = 1 + 2;",
    ] {
        let source = format!("{constants} {bad}");
        let rows = rust(&source).expect(&source);
        assert!(!rows.is_empty(), "{source}");
        let answer = vesper(&source);
        assert!(
            matches!(&answer, Answer::Declined(_)) || answer == Answer::Rows(rows_of(&rows)),
            "{answer:?} for {source}"
        );
    }
}

#[test]
fn invalid_widening_matches_rust() {
    for source in [
        "gen fn items(value: u64) -> u64 { let _bad = { yield 0; value } :> u8; }",
        "fn too_small(x: i64) -> i16 { widen_i16(x) }",
        "fn wrong_sign(x: i32) -> u64 { widen_u64(x) }",
    ] {
        let rows = rust(source).expect(source);
        assert!(!rows.is_empty(), "{source}");
        assert_eq!(vesper(source), Answer::Rows(rows_of(&rows)), "{source}");
    }
}

#[test]
fn loop_rejections_match_rust_or_decline() {
    let _quiet = quiet_panics();
    for (i, (source, exact)) in LOOP_REJECT_SOURCES.iter().enumerate() {
        let rows = rust(source).expect(source);
        assert!(!rows.is_empty(), "loop reject {i}: Rust accepts {source}");
        let answer = vesper(source);
        if *exact {
            assert_eq!(
                answer,
                Answer::Rows(rows_of(&rows)),
                "loop reject {i}: {source}"
            );
        } else {
            assert!(
                matches!(&answer, Answer::Declined(reason) if reason != CERTIFIED)
                    || answer == Answer::Rows(rows_of(&rows)),
                "loop reject {i}: {answer:?} for {source}"
            );
        }
    }
}

#[test]
fn droppable_handle_abort_matches_rust() {
    let drop_entry = package().entry("checked_fields_with_drop", true);
    let prelude = "
        affine struct Probe { id: u64 }
        fn drop_probe(sink p: Probe) {}
        fn close_probe(sink p: Probe) -> u64 { p.id }
        fn read_probe(in p: Probe) -> u64 { p.id }
        copy struct Bad { n: u64 }
        fn risky(n: u64) -> u64 eff [Fail[Bad]] {
            if n > 3 { Fail::raise(Bad { n: n }) } else { n }
        }
    ";
    let error_cases = [
        // Live droppable handle across an abortable effect -> E0402.
        format!(
            "{prelude}
             fn bad(sink p: Probe) -> u64 eff [Fail[Bad]] {{
                 let n = risky(4);
                 wrapping_add(read_probe(in p), n)
             }}"
        ),
        // Live droppable handle inside an Option across an abortable effect -> E0402.
        format!(
            "{prelude}
             fn bad(sink p: Option[Probe]) -> u64 eff [Fail[Bad]] {{
                 let n = risky(4);
                 match p {{ Option::Some(x) => wrapping_add(x.id, n), Option::None => n }}
             }}"
        ),
        // Droppable handle consumed inside a handled body that may abort -> E0402 (kept).
        format!(
            "{prelude}
             fn bad(sink p: Probe) -> u64 {{
                 handle Fail[Bad] in {{
                     let n = risky(4);
                     wrapping_add(close_probe(sink p), n)
                 }} with {{
                     return v => v,
                     raise(e, k) => 0,
                 }}
             }}"
        ),
    ];
    let check_drop = |source: &str| {
        let parsed = vesper::parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let mut module = parsed.module;
        for item in &mut module.items {
            if let vesper::ast::Item::Function(f) = item
                && f.name == "drop_probe"
            {
                f.name = "$drop$Probe".to_string();
            }
        }
        let diags = vesper::check::check(&module).diagnostics;
        let words = drop_entry.words(source.as_bytes());
        let len = words[0] as usize;
        let mut bytes: Vec<u8> = words[1..].iter().flat_map(|w| w.to_le_bytes()).collect();
        bytes.truncate(len);
        let got = match bytes.split_first() {
            Some((&FIELDS_TAG, rest)) => Ok(rest.to_vec()),
            Some((&DECLINED_TAG, rest)) => Err(String::from_utf8_lossy(rest).into_owned()),
            _ => panic!("no tag: {bytes:?}"),
        };
        (diags, got)
    };
    for source in &error_cases {
        let (diags, got) = check_drop(source);
        assert!(!diags.is_empty(), "{source}");
        assert_eq!(got, Ok(hybrid_fields(&diags)), "{source}");
    }
    // Consumed or borrowed before the checkpoint -> clean (declines at post-checks).
    for clean in [
        format!(
            "{prelude}
             fn ok(sink p: Probe) -> u64 eff [Fail[Bad]] {{
                 let m = close_probe(sink p);
                 wrapping_add(risky(4), m)
             }}"
        ),
        format!(
            "{prelude}
             fn ok(in p: Probe) -> u64 eff [Fail[Bad]] {{
                 let n = risky(4);
                 wrapping_add(read_probe(in p), n)
             }}"
        ),
    ] {
        let (diags, got) = check_drop(&clean);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(got, Err(CERTIFIED.into()), "{clean}");
    }
    // Moved into an affine closure before the checkpoint -> clean in Rust,
    // declined (not a spurious E0402) in Stage 2.
    let closure_clean = format!(
        "{prelude}
         fn ok(sink p: Probe) -> u64 eff [Fail[Bad]] {{
             let f = || close_probe(sink p);
             let m = f();
             wrapping_add(risky(4), m)
         }}"
    );
    let (diags, got) = check_drop(&closure_clean);
    assert!(diags.is_empty(), "{diags:?}");
    assert!(got.is_err(), "{got:?}");
}
