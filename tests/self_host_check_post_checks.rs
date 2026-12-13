//! #1179 Stage 2 slice 4f: `post_checks_from_source` of
//! `@vesper/check-lower-input` reports the diagnostics `check::check_core`
//! adds after a clean front end (the tiled ADT, slice, string, atomics, fip
//! and IR checks, under Rust's gates), from source alone, or declines the
//! input with the reason. @vesper/cli's front end asks it when
//! `checked_fields` of `@vesper/check-diagnostics` declines with
//! "post-checks".
//!
//! - `small_sources_match_rust` pins a clean world and a few post-check
//!   errors.
//! - `str_result_sources_match_rust` pins `strings::check_world`'s body
//!   rule (E1530) for `-> Str` functions.
//! - `post_checks_match_rust` takes every single corpus file whose front
//!   end `checked_fields` finds clean, and each clean corpus file with one
//!   post-check mutant appended, and compares the answer's bytes with the
//!   hybrid's `push_diag_fields` encoding of Rust's
//!   `check::check(...).diagnostics`. It prints how many match, how many
//!   each reason declines, and asserts that none differ.

#[path = "common/check_harness.rs"]
mod check_harness;

use check_harness::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn post_entry() -> &'static Entry {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| {
        PACKAGE
            .get_or_init(|| Package::load("packages/vesper-check-lower-input"))
            .entry("post_checks_packed", true)
    })
}

fn front_entry() -> &'static Entry {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| {
        PACKAGE
            .get_or_init(|| Package::load("packages/vesper-check-diagnostics"))
            .entry("checked_fields_packed", true)
    })
}

/// The first byte of a `*_packed` answer.
const FIELDS_TAG: u8 = b'F';
const DECLINED_TAG: u8 = b'X';

/// `checked_fields`' decline for a clean front end: the post-checks are
/// left to `post_checks_from_source`.
const REASON_CLEAN: &str = "post-checks";
const REASON_CONTRACTS: &str = "source-contracts";

/// `checked_fields`' decline for a type `valid_type` rejects.
const REASON_UNKNOWN_TYPE: &str = "type-validity";

/// The fewest inputs whose post-check diagnostics match Rust's, over the
/// whole corpus (clean files and mutants).
const MIN_MATCHED: usize = 200;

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

/// A packed answer: `Ok(bytes)` for `Fields`, `Err(reason)` for `Declined`.
fn unpacked(words: &[u64]) -> Result<Vec<u8>, String> {
    let len = words[0] as usize;
    let mut bytes: Vec<u8> = words[1..].iter().flat_map(|w| w.to_le_bytes()).collect();
    bytes.truncate(len);
    match bytes.split_first() {
        Some((&FIELDS_TAG, rest)) => Ok(rest.to_vec()),
        Some((&DECLINED_TAG, rest)) => Err(String::from_utf8_lossy(rest).into_owned()),
        _ => panic!("no tag: {bytes:?}"),
    }
}

fn front(source: &str) -> Result<Vec<u8>, String> {
    unpacked(&front_entry().words(source.as_bytes()))
}

fn complete_entry() -> &'static Entry {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| {
        PACKAGE
            .get_or_init(|| Package::load("packages/vesper-check-lower-input"))
            .entry("checked_complete_packed", true)
    })
}

/// `checked_complete_of`'s answer for `source`: the front end's rows and
/// the world checks' rows after the errors.
fn complete(source: &str) -> Result<Vec<u8>, String> {
    unpacked(&complete_entry().words(source.as_bytes()))
}

fn all_entry() -> &'static Entry {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| {
        PACKAGE
            .get_or_init(|| Package::load("packages/vesper-check-lower-input"))
            .entry("checked_all_packed", true)
    })
}

/// `checked_all`'s answer for `source`: what the Rust-free CLI's `check`
/// answers (the front end's rows, the world checks after errors, or the
/// post-checks over the module the front end typed).
fn all(source: &str) -> Result<Vec<u8>, String> {
    unpacked(&all_entry().words(source.as_bytes()))
}

fn post(source: &str) -> Result<Vec<u8>, String> {
    unpacked(&post_entry().words(source.as_bytes()))
}

/// `push_diag_fields` of crates/vesper-hybrid/src/driver/front.rs, as the
/// hybrid writes Rust's diagnostics for `report_of` of @vesper/driver.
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
    // `CHECK_HARNESS_OFFSET` starts the sampling that many files in, so the
    // chunks of one stride can run side by side.
    let offset = std::env::var("CHECK_HARNESS_OFFSET")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0usize);
    paths
        .into_iter()
        .skip(offset)
        .step_by(stride)
        .filter_map(|p| {
            let source = std::fs::read_to_string(&p).ok()?;
            let name = p.strip_prefix(repo()).unwrap_or(&p).display().to_string();
            (source.len() <= MAX_SOURCE_BYTES).then_some((name, source))
        })
        .collect()
}

/// Functions and types appended to clean corpus files, one per file in
/// turn: each breaks a post-check rule (a `Slice` or `Str` where it may
/// not appear) while the front end stays clean.
const MUTANTS: &[&str] = &[
    "fn mutant_slice_nested(in s: (Slice[u64], u64)) -> u64 { 0 }",
    "fn mutant_slice_sink(s: Slice[u64]) -> u64 { 0 }",
    "struct MutantSliceField { s: Slice[u64] }",
    "fn mutant_str_inout(inout s: Str) -> u64 { 0 }",
    "fn mutant_str_sink(s: Str) -> u64 { 0 }",
    "struct MutantStrField { s: Str }",
    "fn mutant_str_tuple(in s: (Str, u64)) -> u64 { 0 }",
    "fn mutant_str_result(x: u64) -> Str { let t: Str = \"text\"; if x == 0 { return t; } t }",
    "fn mutant_const_time_branch(x: u64) -> u64 eff [ConstTime] { if x == 0 { 1 } else { 2 } }",
    "fn mutant_realtime_recursion(x: u64) -> u64 eff [Realtime] { mutant_realtime_recursion(x) }",
    "fn mutant_realtime_tiled(x: u64) -> u64 eff [Realtime] { mutant_realtime_tiled(x) }\ntiled(12) struct MutantBadTile { hot x: u64 }",
    "fn mutant_det_float(x: f64) -> f64 eff [DetFloat] { x * 2.0 }",
    "const MUTANT_CONSTANT: u64 = 7;",
    "fn mutant_value(x: u64) -> u64 { x }\nconst MUTANT_CALL: u64 = mutant_value(1);",
    "const MUTANT_LEFT: u64 = MUTANT_RIGHT;\nconst MUTANT_RIGHT: u64 = MUTANT_LEFT;",
    "struct MutantShared { x: u64 }\nconst MutantShared: u64 = 1;",
    "fn mutant_vector_width(a: Vec[u32, 8]) -> u32 { Vec::reduce_add(a) }",
    "fn mutant_vector_wide(a: Vec[u32, 8]) -> u32 eff [Isa[Avx2]] { Vec::reduce_add(a) }\nfn mutant_vector_call(a: Vec[u32, 8]) -> u32 eff [Isa[Baseline128]] { mutant_vector_wide(a) }",
    "fn mutant_vector_compare(a: Vec[u32, 4], b: Vec[u32, 4]) -> bool { a == b }",
    "struct Vec[T, U] { a: T, b: U }",
    "fn mutant_clean(x: u64) -> u64 { x }",
];

#[derive(Default)]
struct Tally {
    matched: usize,
    rows: usize,
    with_help: usize,
    declined: BTreeMap<String, usize>,
    differ: Vec<String>,
    /// Not a clean front end (`checked_fields` reports or declines
    /// otherwise), no clean parse, or a Rust panic.
    left_out: usize,
}

impl Tally {
    fn compare(&mut self, name: &str, source: &str) {
        let r = std::panic::catch_unwind(|| rust(source));
        let Ok(Some(r)) = r else {
            self.left_out += 1;
            return;
        };
        let clean = std::panic::catch_unwind(|| front(source));
        if !matches!(&clean, Ok(Err(reason)) if reason == REASON_CLEAN) {
            self.left_out += 1;
            return;
        }
        match std::panic::catch_unwind(|| post(source)) {
            Ok(Ok(fields)) if fields == hybrid_fields(&r) => {
                self.matched += 1;
                self.rows += r.len();
                self.with_help += r.iter().filter(|d| d.help.is_some()).count();
            }
            Ok(Ok(_)) => {
                let codes: Vec<_> = r
                    .iter()
                    .map(|d| format!("{} {}..{} {}", d.code, d.span.start, d.span.end, d.message))
                    .collect();
                self.differ.push(format!("{name}: rust {codes:?}"));
            }
            Ok(Err(reason)) => {
                if std::env::var("CHECK_HARNESS_VERBOSE").is_ok() {
                    eprintln!("{name}: declined {reason}; rust reports {} rows", r.len());
                }
                *self.declined.entry(reason).or_default() += 1
            }
            Err(_) => self.differ.push(format!("{name}: the Vesper chain failed")),
        }
    }

    fn report(&self, label: &str) {
        let declined: usize = self.declined.values().sum();
        eprintln!(
            "{label}: {} match ({} diagnostics, {} with help), {declined} declined, {} differ, \
             {} left out (front end not clean, no clean parse or Rust panics)",
            self.matched,
            self.rows,
            self.with_help,
            self.differ.len(),
            self.left_out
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
fn initialized_out_destinations_match_rust() {
    for source in [
        "fn init(out x:u64) {x=2;} fn main() -> u64 {let mut x:u64=1; init(out x); x}",
        "copy struct T {x:u64} fn init(out x:u64) {x=2;} fn main() -> u64 {let mut t=T{x:1}; init(out t.x); t.x}",
    ] {
        let diagnostics = rust(source).expect("feature parses");
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(diagnostics[0].code, "E1595");
        assert_eq!(all(source), Ok(hybrid_fields(&diagnostics)), "{source}");
    }
}

#[test]
fn uninit_resolves_lexical_bindings_before_storage() {
    for source in [
        "fn main() -> u64 { let uninit = 42u64; let x = uninit; x }",
        "fn get(uninit:u64)->u64 {let mut x:u64=uninit;x} fn main()->u64 {get(42)}",
        "fn main()->u64 {let (uninit,b)=(40u64,2u64);{let x=uninit;wrapping_add(x,b)}}",
        "fn main()->u64 {match 42u64 {uninit=>{let x=uninit;x}}}",
        "fn uninit()->u64 {42} fn main()->u64 {let x=uninit; x()}",
        "fn get(uninit:u64)->u64 {uninit} fn main()->u64 {let mut z:u64=uninit;z=get(42);z}",
    ] {
        let diagnostics = rust(source).expect("feature parses");
        assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
        assert_eq!(all(source), Ok(hybrid_fields(&diagnostics)), "{source}");
    }
}

#[test]
fn complete_out_destinations_match_rust() {
    for source in [
        "copy struct T {x:u64,y:u64} fn init(out r:T) {r.x=1;r.y=2;} fn main() -> u64 {let mut t:T=uninit; init(out t); t.x}",
        "copy struct T {x:u64,y:u64} copy struct U {t:T} fn init(out u:U,b:bool) {if b {u.t.x=1;} else {u.t.x=2;} u.t.y=3;}",
        "fn init(out x:u64) {x=2;} fn forward(out y:u64) {init(out y);}",
    ] {
        let diagnostics = rust(source).expect("feature parses");
        assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
        assert_eq!(all(source), Ok(hybrid_fields(&diagnostics)), "{source}");
    }
}

#[test]
fn static_string_results_reach_post_checks() {
    let source = r#"
        fn literal() -> Str { "static" }
        fn select(x: u64) -> Str {
            if x == 0 { return literal(); }
            match x { 1 => { "one" }, _ => if x == 2 { "two" } else { literal() } }
        }
    "#;
    let diagnostics = rust(source).unwrap();
    assert!(diagnostics.is_empty());
    assert_eq!(post(source), Ok(hybrid_fields(&diagnostics)));
}

/// `-> Str` functions that return text which is not static
/// (`strings::check_world`'s body rule, E1530) while the front end stays
/// clean: tails, `return` values (reported after the tail), guarded and
/// or-pattern arms, nested branches, a closure the rule skips, a method,
/// and the order beside the signature rule's diagnostics.
const STR_RESULT_SOURCES: &[&str] = &[
    r#"fn bad(x: u64) -> Str { let t: Str = "text"; t }"#,
    r#"fn bad(choose: bool) -> Str { let t: Str = "text"; if choose { return t; } "static" }"#,
    r#"fn bad(index: u64) -> Str { let t: Str = "text"; match index { 0 => "zero", _ => t } }"#,
    r#"fn bad(index: u64) -> Str { let t: Str = "text"; match index { 0 | 1 => t, _ => "many" } }"#,
    r#"fn bad(index: u64) -> Str { let t: Str = "text"; match index { i if i > 3 => t, _ => "small" } }"#,
    r#"fn bad(index: u64) -> Str { let t: Str = "text"; match index { i if i > 3 => "big", _ => t } }"#,
    r#"fn bad(choose: bool) -> Str { let t: Str = "text"; let n = if choose { return t; } else { 1 }; t }"#,
    r#"fn bad(choose: bool) -> Str { let t: Str = "text"; if choose { t } else { if !choose { t } else { "no" } } }"#,
    r#"fn bad(x: u64) -> Str { let t: Str = "text"; let f = |y: u64| y; let n = f(x); t }"#,
    r#"fn literal() -> Str { "static" }
fn bad(x: u64) -> Str { let t: Str = literal(); if x == 0 { return literal(); } t }"#,
    r#"fn first(x: u64) -> Str { let t: Str = "a"; t }
fn second(inout s: Str, x: u64) -> Str { let t: Str = "b"; if x == 0 { return t; } t }"#,
    r#"struct Label { n: u64 }
impl Label { fn text(self) -> Str { let t: Str = "x"; if self.n == 0 { "zero" } else { t } } }
fn f(l: Label) -> u64 { l.n }"#,
];

#[test]
fn str_result_sources_match_rust() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, source) in STR_RESULT_SOURCES.iter().enumerate() {
        let diagnostics = rust(source).expect("parses");
        assert!(diagnostics.iter().any(|d| d.code == "E1530"), "{source}");
        tally.compare(&format!("Str result source {i}"), source);
    }
    tally.report("Str result sources");
    assert_eq!(tally.differ.len(), 0);
    assert_eq!(
        tally.left_out, 0,
        "a Str result source did not reach the post-checks"
    );
    assert_eq!(tally.matched, STR_RESULT_SOURCES.len());
}

/// Rust's source-contract pass lays out local storage only for scalars,
/// tuples and structs of them (`out_dest::schema`); any other storage type
/// is an E1595 whose message names the resolved type. Lowering such storage
/// to an ordinary local must not answer clean. The schema covers a `let`
/// without an initializer, not an explicit `uninit`.
#[test]
fn unstorable_local_destinations_decline() {
    for source in [
        "fn main() -> u64 { let mut y: Option[u64]; y = Option::Some(3u64); y.unwrap_or(0u64) }",
        "enum E { A, B }
        fn main() -> u64 { let mut y: E; y = E::A; 0u64 }",
    ] {
        let diagnostics = rust(source).expect("parses");
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(diagnostics[0].code, "E1595", "{source}");
        assert_eq!(all(source), Err(REASON_CONTRACTS.into()), "{source}");
    }
    for source in [
        "copy struct P[T] { a: T, b: u64 }
        fn main() -> u64 { let mut y: P[u64]; y = P { a: 1u64, b: 2u64 }; y.a }",
        "fn main() -> u64 { let mut y: Option[u64] = uninit; y = Option::None; y.unwrap_or(1u64) }",
    ] {
        let diagnostics = rust(source).expect("parses");
        assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
        assert_eq!(all(source), Ok(hybrid_fields(&diagnostics)), "{source}");
    }
}

/// The sources that exercise `regions::check_world`'s rewind rule (E0796):
/// a use of a box after a rewind, and the valid programs that rewind.
const REWIND_FIXTURES: [&str; 3] = [
    "tests/fixtures/regions/reject_use_after_rewind.ves",
    "tests/fixtures/regions/accounting.ves",
    "tests/fixtures/regions/fault_stale.ves",
];

#[test]
fn output_rewinds_report_only_proven_rejections() {
    let output = include_str!("regions/reject_out.ves");
    let expected = rust(output).unwrap();
    assert_eq!(expected.len(), 1);
    assert_eq!(expected[0].code, "E0796");
    assert_eq!(all(output), Ok(hybrid_fields(&expected)));

    // No young write when the output precedes the mark. Rust then rejects
    // the RegionRef storage (E1595) from its source-contract pass, naming
    // the resolved type, so the answer is a decline, never a clean report.
    let before = output.replace(
        "let mark = r.checkpoint();\n        fill[r: Region](out value);",
        "fill[r: Region](out value);\n        let mark = r.checkpoint();",
    );
    assert_ne!(before, output);
    assert!(rust(&before).unwrap().iter().any(|d| d.code == "E1595"));
    assert_eq!(all(&before), Err(REASON_CONTRACTS.into()));

    // An otherwise valid scalar destination cannot manufacture a
    // rewind rejection or bypass the missing-initialization rule.
    let scalar = "fn fill(out dst: u64) { dst = 42u64; }
        fn main() -> u64 { region r {
            let mut value: u64;
            let mark = r.checkpoint();
            fill(out value);
            r.rewind(sink mark);
            value
        } }";
    for valid in [
        scalar.to_owned(),
        scalar.replace("rewind", "commit"),
        scalar.replace("42u64", "42"),
    ] {
        assert!(rust(&valid).unwrap().is_empty());
        assert_eq!(all(&valid), Ok(hybrid_fields(&[])), "{valid}");
    }
    let fill = "fill(out value);";
    let rewind = "r.rewind(sink mark);";
    let early = scalar.replace(fill, &format!("let early = value; {fill}"));
    for (source, code) in [
        (scalar.replace("dst = 42u64;", ""), "E1595"),
        (scalar.replace(fill, &format!("{fill} {fill}")), "E1595"),
        (early.clone(), "E1595"),
        (early.replace("rewind", "commit"), "E1595"),
        (
            early.replace("let mut value", "let earlier = 2u64; let mut value"),
            "E1595",
        ),
        (
            scalar.replace("dst = 42u64;", "dst = 42u64; let copy = dst;"),
            "E1595",
        ),
        (
            scalar.replace(rewind, &format!("{rewind} {rewind}")),
            "E0303",
        ),
    ] {
        let diagnostics = rust(&source).unwrap();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, code);
        assert_eq!(all(&source), Ok(hybrid_fields(&diagnostics)), "{source}");
    }

    // The aliases at a lifted handler boundary include the outer slot
    // even if the body shadows it. Passing it to fill adds a separate
    // error in the lifted body, which Rust reports first.
    let nested = scalar.replace(fill, &format!("region s {{ {fill} }};"));
    let captured = scalar
        .replace("region r {", "")
        .replace("let mark =", "region r { let mark =");
    let unused = scalar.replace(fill, &format!("region s {{ 0u64 }}; {fill}"));
    let shadowed = scalar.replace(
        fill,
        &format!("{fill} region s {{ let mut value: u64; {fill} value }};"),
    );
    for (source, errors) in [(nested, 2), (captured, 2), (unused, 1), (shadowed, 1)] {
        let diagnostics = rust(&source).unwrap();
        assert_eq!(diagnostics.len(), errors, "{source}");
        assert!(diagnostics.iter().all(|d| d.code == "E1595"));
        assert_eq!(all(&source), Ok(hybrid_fields(&diagnostics)), "{source}");
    }
    // A mark in the outer scope does not capture the inner destination.
    let inner = scalar.replace("let mut value: u64;", "").replace(
        fill,
        &format!("let value = region s {{ let mut value: u64; {fill} value }};"),
    );
    assert!(rust(&inner).unwrap().is_empty());
    assert_eq!(all(&inner), Ok(hybrid_fields(&[])));

    // The front end's errors precede the source-contract pass, which Rust
    // then skips; the lowered destinations reach the same rows.
    for invalid in [
        scalar.replace("42u64", "42u8"),
        scalar.replace("let mark =", "let r = 3u64; let mark ="),
    ] {
        let diagnostics = rust(&invalid).unwrap();
        assert!(!diagnostics.is_empty());
        assert_eq!(all(&invalid), Ok(hybrid_fields(&diagnostics)), "{invalid}");
    }
}

#[test]
fn committed_marks_retire_without_discarding_their_handles() {
    let fresh = r#"fn main() -> u64 {
    region r {
        let m = r.checkpoint();
        let a = r.ref(40u64);
        r.commit(sink m);
        let m = r.checkpoint();
        let b = r.ref(2u64);
        let x = r.get(b);
        r.rewind(sink m);
        r.get(a) +% x
    }
}"#;
    let stale = fresh.replace("r.get(a) +% x", "r.get(b) +% x");
    let nested = stale
        .replace("r.commit(sink m);\n        let m", "let n")
        .replace(
            "r.rewind(sink m);",
            "r.commit(sink n);\n        r.rewind(sink m);",
        );
    let reuse = fresh.replace(
        "r.commit(sink m);\n        let m = r.checkpoint();",
        "r.commit(sink m);",
    );
    for (source, code) in [
        (fresh, None),
        (&stale, Some("E0796")),
        (&nested, Some("E0796")),
        (&reuse, Some("E0303")),
    ] {
        let diagnostics = rust(source).unwrap();
        assert_eq!(
            diagnostics.first().map(|d| d.code.as_str()),
            code,
            "{source}"
        );
        assert_eq!(all(source), Ok(hybrid_fields(&diagnostics)), "{source}");
    }
}

#[test]
fn region_rewinds_match_rust() {
    let _quiet = quiet_panics();
    let consumed = include_str!("regions/consumed.ves");
    assert_eq!(rust(consumed).unwrap(), vec![]);
    assert_eq!(front(consumed), Err(REASON_CLEAN.into()));
    assert_eq!(post(consumed), Ok(hybrid_fields(&[])));
    for source in [
        include_str!("regions/reject_state.ves"),
        include_str!("regions/reject_growth.ves"),
        include_str!("regions/reject_publication.ves"),
        include_str!("regions/reject_tuple_generic.ves"),
    ] {
        let expected = rust(source).unwrap();
        assert!(!expected.is_empty() && expected.iter().all(|d| d.code == "E0796"));
        assert_eq!(front(source), Err(REASON_CLEAN.into()), "{source}");
        assert_eq!(post(source), Ok(hybrid_fields(&expected)), "{source}");
    }
    let mut tally = Tally::default();
    for path in REWIND_FIXTURES {
        let source = std::fs::read_to_string(repo().join(path)).unwrap();
        tally.compare(path, &source);
    }
    tally.report("rewind fixtures");
    assert_eq!(tally.matched, REWIND_FIXTURES.len(), "{:?}", tally.differ);
    for path in REWIND_FIXTURES {
        let source = std::fs::read_to_string(repo().join(path)).unwrap();
        let diagnostics = rust(&source).unwrap();
        assert_eq!(
            diagnostics.iter().any(|d| d.code == "E0796"),
            !path.ends_with("accounting.ves"),
            "{path}"
        );
    }
}

#[test]
fn boxed_stream_item_is_the_trait_argument() {
    const SOURCE: &str = r#"affine struct Source { ready: bool }
trait Stream[T] { fn next(inout self) -> Option[T]; }
impl Stream[i64] for Source {
    fn next(inout self) -> Option[i64] {
        if !self.ready { return Option::None; }
        self.ready = false;
        Option::Some(42)
    }
}
fn main() -> i64 {
    let source: Box[dyn Stream[i64]] = Box::new(Source { ready: true });
    let mut total = 0;
    for item in source { total = wrapping_add(total, item); }
    total
}"#;
    for source in [SOURCE.to_owned(), SOURCE.replace("i64", "u64")] {
        let diagnostics = rust(&source).unwrap();
        assert!(diagnostics.is_empty());
        assert_eq!(all(&source), Ok(hybrid_fields(&diagnostics)));
    }
    for source in [
        SOURCE.replace("dyn Stream[i64]", "dyn Stream[bool]"),
        SOURCE
            .replace("main() -> i64", "main() -> u64")
            .replace("total = 0;", "total = 0u64;"),
    ] {
        let diagnostics = rust(&source).unwrap();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, "E0200");
        assert_eq!(all(&source), Ok(hybrid_fields(&diagnostics)));
    }
}

#[test]
fn small_sources_match_rust() {
    let sources = [
        "fn f(x: u64) -> u64 { x }",
        "struct S { s: Str } fn f(x: u64) -> u64 { x }",
        "fn g(inout s: Str) -> u64 { 0 }",
        "fn h(in s: (Slice[u64], u64)) -> u64 { 0 }",
    ];
    for source in sources {
        let r = rust(source).expect("parses");
        assert_eq!(front(source), Err(REASON_CLEAN.into()), "{source}");
        assert_eq!(post(source), Ok(hybrid_fields(&r)), "{source}");
    }
}

/// `yield from` generators: the lowered `next` polls its delegate through a
/// receiver written with a pass (`(inout $delegate).next()`). The lowering reads
/// the call as `$delegate.next()` (`check_core` strips the marker), so the
/// delegate is borrowed, not moved, and the IR check is clean as Rust's is.
const YIELD_FROM_SOURCES: [&str; 3] = [
    "gen fn values() -> u64 { yield 20; yield 21; }
gen fn delegated() -> u64 { yield from values(); yield 100; }
fn main() -> u64 {
    let mut source = delegated();
    match (inout source).next() { Option::Some(v) => v, Option::None => 0 }
}",
    "gen fn values() -> u64 { yield 1; }
gen fn twice() -> u64 { yield from values(); yield from values(); }
fn main() -> u64 {
    let mut source = twice();
    let first = (inout source).next();
    let second = (inout source).next();
    match second { Option::Some(v) => v, Option::None => 0 }
}",
    "gen fn values() -> u64 { yield 7; }
gen fn nested() -> u64 { yield from values(); yield 8; }
gen fn outer() -> u64 { yield from nested(); yield 9; }
fn main() -> u64 {
    let mut source = outer();
    match (inout source).next() { Option::Some(v) => v, Option::None => 0 }
}",
];

#[test]
fn yield_from_generators_answer_rust_rows() {
    let _quiet = quiet_panics();
    for source in YIELD_FROM_SOURCES {
        let r = rust(source).expect("parses");
        assert!(r.is_empty(), "{source}");
        assert_eq!(all(source), Ok(hybrid_fields(&r)), "{source}");
    }
}

/// Exercise the complete checker. Neither a decline nor an empty report
/// in place of a write error is an answer to the differential.
#[test]
fn checked_guard_reads_and_shared_writes_match_rust() {
    const ELEMENT_READS: &str = "fn inspect(in bytes: Slice[u8]) -> bool { let Option::Some(first) = bytes[? 0] else { return false; }; first == bytes.last().unwrap_or(0u8) }";
    const FIELD_READ: &str = "struct Header { values: ChunkSeq[u8] } fn size(in header: Header) -> u64 { header.values.as_slice().len() }";
    const OWNED_GUARD: &str = "fn width() -> u64 { let data = ChunkSeq::new[u64](); let value: Result[ChunkSeq[u64], bool] = Result::Ok(data); match value { Result::Ok(items) if items.len() > 2 => 2, Result::Ok(items) => items.len(), _ => 0, } }";
    const VIEW_GUARD: &str = "struct Line { tag: u64, text: ChunkSeq[u8] } fn matches(in lines: ChunkSeq[Line]) -> u64 { match lines.try_get(0) { Option::Some(line) if line.tag == 3 && line.text.len() > 0 => 1, _ => 0, } }";
    const WRITE_AFTER_READ: &str = "fn bad(in data: ChunkSeq[u64]) { let previous = data.last(); data = ChunkSeq::new[u64](); }";
    const SHARED_WRITE: &str = "E0307";
    for source in [ELEMENT_READS, FIELD_READ, OWNED_GUARD, VIEW_GUARD] {
        let expected = rust(source).expect("parses");
        assert!(expected.is_empty(), "{source}");
        assert_eq!(all(source), Ok(hybrid_fields(&expected)), "{source}");
    }
    let expected = rust(WRITE_AFTER_READ).expect("parses");
    assert_eq!(expected.len(), 1);
    assert_eq!(expected[0].code, SHARED_WRITE);
    assert_eq!(all(WRITE_AFTER_READ), Ok(hybrid_fields(&expected)));
}

/// A projected loan may share one field with a second argument while
/// reserving a sibling. The projection order in the call is irrelevant.
#[test]
fn mixed_projection_loans_match_rust() {
    for (source, code) in [
        (
            "copy struct Bounds { n: u64 } copy struct Pair { used: u64, max: Bounds } fn bump(p.{inout used, max}: Pair, m: Bounds) -> u64 { p.used = p.used +% 1; p.used +% p.max.n +% m.n } fn run(inout p: Pair) -> u64 { bump(p.{max, inout used}, p.max) }",
            None,
        ),
        (
            "copy struct Bounds { n: u64 } copy struct Pair { used: u64, max: Bounds } fn bump(p.{inout used, max}: Pair, m: Bounds) -> u64 { p.used = p.used +% 1; p.used +% p.max.n +% m.n } fn run(inout p: Pair) -> u64 { bump(inout p, p.max) }",
            None,
        ),
        (
            "copy struct Pair[T: copy] { a: u64, b: T } fn bump[T: copy](p.{inout a, b}: Pair[T]) { p.a = p.a +% 1; } fn run(inout p: Pair[u64]) { bump[u64](p.{b, inout a}); }",
            None,
        ),
        (
            "copy struct Bounds { n: u64 } copy struct Pair { used: u64, max: Bounds } fn bad(p.{inout used, max}: Pair) { p.max.n = 2; }",
            Some("E0307"),
        ),
    ] {
        let rows = rust(source).expect("parses");
        assert_eq!(rows.first().map(|row| row.code.as_str()), code, "{source}");
        assert_eq!(all(source), Ok(hybrid_fields(&rows)), "{source}");
    }
}

/// Compare complete diagnostics, including field names, related source
/// locations and help for loans of aggregate fields.
#[test]
fn mixed_projection_conflicts_match_rust() {
    let mut differences = Vec::new();
    for (source, code) in [
        (
            "copy struct Pair { a: u64, b: u64 } fn f(p.{inout a, b}: Pair) {} fn bad(inout p: Pair) { f(p.{a, inout b}); }",
            "E0308",
        ),
        (
            "copy struct Pair { a: u64, b: u64 } fn f(p.{inout a, b}: Pair) {} fn bad(inout p: Pair) { f(p.{inout a, inout a}); }",
            "E0308",
        ),
        (
            "copy struct Pair { a: u64, b: u64 } fn f(inout p: Pair) {} fn bad(inout p: Pair) { f(p.{inout a, b}); }",
            "E0308",
        ),
        (
            "copy struct Bounds { n: u64 } copy struct Pair { used: u64, max: Bounds } fn bump(p.{inout max, used}: Pair, m: Bounds) -> u64 { p.used +% m.n } fn run(inout p: Pair) -> u64 { bump(p.{inout max, used}, p.max) }",
            "E0301",
        ),
        (
            "copy struct Pair { a: u64, b: u64 } fn change(inout n: u64) { n = 4; } fn bad(p.{inout a, b}: Pair) { change(inout p.b); }",
            "E0307",
        ),
        (
            "copy struct Triple { a: u64, b: u64, c: u64 } fn bad(p.{inout a, b}: Triple) -> u64 { p.c }",
            "E0304",
        ),
    ] {
        let rows = rust(source).expect("parses");
        assert_eq!(rows[0].code, code, "{source}");
        let actual = all(source);
        let expected = hybrid_fields(&rows);
        if actual.as_ref().ok() != Some(&expected) {
            differences.push((source, actual, expected));
        }
    }
    assert!(differences.is_empty(), "{differences:?}");
}

/// `use` imports outside a package: `check::check` reports each as E0110
/// after the post-checks' own rows, so the chain answers them once the front
/// end is clean.
const USE_IMPORT: &str = "use self::util::abs;\n";

#[test]
fn use_imports_answer_e0110_after_the_post_checks() {
    let _quiet = quiet_panics();
    let fixture =
        std::fs::read_to_string(repo().join("tests/fixtures/packages/use_outside_package.ves"))
            .expect("fixture");
    let sources = [
        fixture,
        format!("{USE_IMPORT}fn f(x: u64) -> u64 {{ x }}"),
        format!("{USE_IMPORT}use self::util::max;\nfn f(x: u64) -> u64 {{ x }}"),
        format!("{USE_IMPORT}{}", MUTANTS[1]),
        format!("{USE_IMPORT}{}\n{}", MUTANTS[4], MUTANTS[8]),
        format!("{}\n{USE_IMPORT}", MUTANTS[12]),
    ];
    for source in &sources {
        let r = rust(source).expect("parses");
        assert!(r.iter().any(|d| d.code == "E0110"), "{source}");
        assert_eq!(front(source), Err(REASON_CLEAN.into()), "{source}");
        assert_eq!(post(source), Ok(hybrid_fields(&r)), "{source}");
    }
}

/// Sources for the vector rules (`vector::check_world`): dispatch, closures,
/// function values, methods, widening, aggregates holding vectors and a
/// reserved ADT name.
const VECTOR_SOURCES: &[&str] = &[
    "fn f(a: VVec[Rvv1, u8]) -> u8 eff [Isa[Sve2]] { VVec::reduce_xor(a) }",
    "fn f() -> VMask[Sve2, u8] { Sve2::active_mask[u8](1, 8) }",
    "fn f(a: VVec[Avx2, u32]) -> u32 eff [Isa[Baseline128]] { VVec::reduce_add(a) }",
    "fn f(a: VMask[Avx512, u8]) -> u64 { VMask::count_ones(a) }",
    "fn f() -> VMask[Avx2, u64] { Avx2::active_mask[u64](1, 8) }",
    "fn f() -> u32 eff [Isa[Avx2]] { let v = VVec::splat[Avx2, u32](1); VVec::reduce_add(v) }",
    "fn f(a: Vec[u32, 8]) -> u32 { if Isa::supported[Avx2]() { Vec::reduce_add(a) } else { 0 } }",
    "fn f(a: Vec[u32, 8]) -> u32 eff [Isa[Avx2]] { let g = |v: Vec[u32, 8]| Vec::reduce_add(v); g(a) }",
    "fn wide(a: Vec[u32, 8]) -> u32 eff [Isa[Avx2]] { Vec::reduce_add(a) }\nfn f(a: Vec[u32, 8]) -> u32 eff [Isa[Baseline128]] { wide(a) }",
    "struct P { v: Vec[u32, 4] }\nimpl P { fn sum(self) -> u32 eff [Isa[Avx2]] { Vec::reduce_add(self.v) } }\nfn f(p: P) -> u32 { p.sum() }",
    "fn wide(a: Vec[u32, 8]) -> u32 eff [Isa[Avx512]] { Vec::reduce_add(a) }\nfn f(a: Vec[u32, 8], g: fn(Vec[u32, 8]) -> u32 eff [Isa[Avx2]]) -> u32 { g(a) }",
    "copy struct P[T] { v: T }\nfn f(a: P[Vec[u32, 4]], b: P[Vec[u32, 4]]) -> bool { a == b }",
    "fn f(a: (Vec[u32, 4], u64), b: (Vec[u32, 4], u64)) -> bool { a != b }",
    "fn f(a: Vec[f32, 4]) -> Vec[f64, 4] eff [Isa[Baseline128]] { Vec::widen_f64(a) }",
    "fn f(a: Vec[u32, 16]) -> u32 eff [Isa[Avx2]] { Vec::extract(a, 3) }",
    "struct Vec[T, U] { a: T, b: U }\nfn f() -> u64 { 0 }",
    "fn f(a: Vec[u32, 8]) -> u32 eff [Isa[Sve2], Isa[Baseline128]] { Vec::reduce_add(a) }",
    "fn f(a: Vec[u32, 8], b: bool) -> u32 { match b { true => Vec::reduce_add(a), false => 0 } }",
    "fn f(a: Vec[u32, 8]) -> Vec[u32, 8] { Vec::add(a, a) }",
    "fn f(a: Mask[u32, 8]) -> bool { Mask::any(a) }",
];

/// A vector source Rust rejects with E0305 (a non-`copy` aggregate moved
/// through an `in` parameter): the front end answers Rust's rows instead of
/// declining on the ownership rule, and never as "type-validity".
const OWNERSHIP_REJECTED_VECTOR_SOURCES: &[&str] =
    &["struct P[T] { v: T }\nfn f(a: P[Vec[u32, 4]], b: P[Vec[u32, 4]]) -> bool { a == b }"];

#[test]
fn vector_sources_match_rust() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, source) in VECTOR_SOURCES.iter().enumerate() {
        tally.compare(&format!("vector source {i}"), source);
    }
    tally.report("vector sources");
    assert_eq!(tally.differ.len(), 0);
    assert_eq!(
        tally.left_out, 0,
        "a vector source did not reach the post-checks"
    );
    assert_eq!(tally.matched, VECTOR_SOURCES.len());
}

#[test]
fn vector_ownership_errors_answer_rust_rows() {
    let _quiet = quiet_panics();
    for source in OWNERSHIP_REJECTED_VECTOR_SOURCES {
        let rows = rust(source).expect("Rust rejects the source");
        assert_eq!(front(source), Ok(hybrid_fields(&rows)), "{source}");
    }
}

/// Vector spellings of no valid shape at declared type sites (E1401).
const INVALID_VECTOR_TYPES: &[&str] = &[
    "fn f(a: VVec[Rvv1, bool]) {}",
    "fn f(a: Vec[u32, 3]) -> u64 { 0 }",
    "fn f(a: Vec[bool, 4]) -> u64 { 0 }",
    "fn f(a: Mask[u8, 99999]) -> u64 { 0 }",
    "fn f(a: Vec[u8, 8]) -> u64 { 0 }",
    "fn f(a: Mask[f64, 3]) -> u64 { 0 }",
    "fn f(a: Vec[(u8, u8), 4]) -> u64 { 0 }",
    "fn f() -> Vec[u16, 8] { 0 }",
    "struct S { v: Mask[f32, 2] }\nfn f(s: S) -> u64 { 0 }",
    "fn f(a: Vec[u64, 2], b: Vec[u64, 3]) -> u64 { 0 }",
    "fn f() -> u64 { let v: Vec[u8, 7] = 0; 0 }",
    "fn f(a: ChunkSeq[Vec[i64, 3]]) -> u64 { 0 }",
];

/// Invalid vector spellings answer Rust's E1401 rows; a bare lane count
/// stays declined by the front end as "type-validity".
#[test]
fn invalid_vector_types_answer_rust_rows() {
    let _quiet = quiet_panics();
    let mut answered = 0;
    for source in INVALID_VECTOR_TYPES {
        let rows = rust(source).expect("Rust rejects the source");
        let got = front(source);
        if got == Ok(hybrid_fields(&rows)) {
            answered += 1;
        } else {
            assert!(
                matches!(&got, Err(reason) if reason == REASON_UNKNOWN_TYPE),
                "{source}: {got:?}"
            );
        }
    }
    assert!(answered >= INVALID_VECTOR_TYPES.len() - 2, "{answered}");
    assert_eq!(
        front("fn f(a: 8) -> u64 { 0 }"),
        Err(REASON_UNKNOWN_TYPE.into())
    );
}

/// `Isa` row entries that are no profile, and `Isa::supported` of one,
/// answer E1404.
#[test]
fn isa_entries_answer_rust_rows() {
    let _quiet = quiet_panics();
    for source in [
        "fn f() -> u64 eff [Isa[Neon]] { 0 }",
        "fn f() -> u64 eff [Isa] { 0 }",
        "fn f() -> u64 eff [Isa[Avx2, Avx512]] { 0 }",
        "fn f() -> bool { Isa::supported[Neon]() }",
        "fn f() -> u64 { handle Isa[Avx2] in { 1 } with { return x => x } }",
    ] {
        let rows = rust(source).expect("Rust rejects the source");
        assert_eq!(front(source), Ok(hybrid_fields(&rows)), "{source}");
    }
}

#[test]
fn post_checks_match_rust() {
    let _quiet = quiet_panics();
    let files = single_files();
    let mut corpus = Tally::default();
    for (name, source) in &files {
        corpus.compare(name, source);
    }
    corpus.report("corpus files");
    let mut mutants = Tally::default();
    for (i, (name, source)) in files.iter().enumerate() {
        let mutant = MUTANTS[i % MUTANTS.len()];
        let source = format!("{source}\n{mutant}\n");
        mutants.compare(&format!("{name} + {mutant}"), &source);
    }
    mutants.report("corpus files with a post-check mutant");
    assert_eq!(corpus.differ.len() + mutants.differ.len(), 0);
    let matched = corpus.matched + mutants.matched;
    if !sampled() {
        assert!(
            matched >= MIN_MATCHED,
            "{matched} match, fewer than {MIN_MATCHED}"
        );
    }
}

/// The valid tensor programs: the chain lowers each like `tensor_types` does and
/// runs the post-checks on the result, which Rust finds clean.
const TENSOR_FIXTURES: &str = "tests/fixtures/tensor_types";

/// Every valid tensor fixture is computed.
const MIN_TENSOR_MATCHED: usize = 8;

#[test]
fn tensor_module_keeps_constant_adapters() {
    let fixture = include_str!("fixtures/tensor_types/generic.ves");
    let source = format!("{fixture}\nconst COUNT: u64 = 7;\nfn count() -> u64 {{ COUNT }}");
    let rows = rust(&source).expect("tensor program with a constant");
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(all(&source), Ok(hybrid_fields(&rows)));
}

#[test]
fn tensor_programs_reach_clean_post_checks() {
    let _quiet = quiet_panics();
    let mut paths: Vec<PathBuf> = std::fs::read_dir(repo().join(TENSOR_FIXTURES))
        .expect("fixture directory")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "ves"))
        .collect();
    paths.sort();
    let mut tally = Tally::default();
    for p in &paths {
        let name = p.strip_prefix(repo()).unwrap_or(p).display().to_string();
        tally.compare(&name, &std::fs::read_to_string(p).expect("fixture"));
    }
    tally.report("tensor fixtures");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= MIN_TENSOR_MATCHED,
        "{} match: {:?}, {} left out",
        tally.matched,
        tally.declined,
        tally.left_out
    );
}

/// `Trace` programs for the Beacon rules (E0750-E0754) the chain follows once
/// the front end is clean (`trace_effects::rules`): each is computed with
/// Rust's diagnostics, or declined, and never differs.
const TRACE_SOURCES: &[&str] = &[
    // Plain span discipline: clean.
    "fn finish(sink s: ActiveSpan) -> u64 eff [Trace] { Trace::emit_ok(sink s, 1); 1 } fn main() -> u64 eff [Trace] { let s = Trace::start_span(1, \"a\"); finish(sink s) }",
    // E0753: a discarded context, one bound to `_`, an unused binding and
    // an unused parameter.
    "fn main() -> u64 eff [Trace] { Trace::current_ctx(); 0 }",
    "fn main() -> u64 eff [Trace] { let _ = Trace::current_ctx(); 0 }",
    "fn main() -> u64 eff [Trace] { let c = Trace::current_ctx(); 0 }",
    "fn helper(ctx: SpanContext) -> u64 eff [Trace] { 0 } fn main() -> u64 eff [Trace] { let c = Trace::current_ctx(); helper(c) }",
    "fn main() -> u64 eff [Trace] { let c: SpanContext = Trace::current_ctx(); let s = Trace::start_child(c, 1, \"a\"); Trace::emit_ok(sink s, 1); 0 }",
    // E0750: a result that leaves the function, and the call that returns it.
    "fn make() -> ActiveSpan eff [Trace] { Trace::start_span(1, \"a\") } fn main() -> u64 eff [Trace] { let s = make(); Trace::emit_ok(sink s, 1); 0 }",
    // E0751 and E0752 outside a handler clause.
    "fn main() -> u64 eff [Trace] { let c = Trace::current_ctx(); let s = ActiveSpan { ctx: c, parent_span_id: 0, start_mono_ns: 0, schema_id: 1 }; Trace::emit_ok(sink s, 1); 0 }",
    "fn main() -> u64 eff [Trace] { let s = Trace::start_span(1, \"a\"); let ActiveSpan { ctx, parent_span_id, start_mono_ns, schema_id } = s; 0 }",
    // E0750: a span wrapped in a value.
    "fn main() -> u64 eff [Trace] { let s = Trace::start_span(1, \"a\"); let w = Option::Some(s); 0 }",
    // A handler beside the same rules: a nested handler that propagates and
    // one that does not (E0754).
    "fn inner() -> u64 eff [Trace] { let s = Trace::start_span(1, \"a\"); Trace::emit_ok(sink s, 1); 1 } fn outer(sink p: SpanContext) -> u64 eff [Trace] { handle Trace in { inner() } with { return v => v, current_ctx(resume) => resume(p), start_span(schema, name, resume) => resume(Trace::start_child(p, schema, name)), start_child(q, schema, name, resume) => resume(Trace::start_child(q, schema, name)), emit_ok(span, attr, resume) => { Trace::emit_ok(sink span, attr); resume(()) }, emit_err(span, code, msg, resume) => { Trace::emit_err(sink span, code, msg); resume(()) }, emit_attr(span, attr, resume) => { Trace::emit_attr(sink span, attr); resume(()) }, } } fn main() -> u64 eff [Trace] { let c = Trace::current_ctx(); outer(c) }",
    // The Beacon rules and the Telemetrable rules in one program: both sets
    // sort into one list by (start, end, code), the Beacon rows first on a tie.
    "struct Order { id: u64 } impl Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Count(self.id) } } model Dup: Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::NoAttr } } fn main() -> u64 eff [Trace] { let c = Trace::current_ctx(); 0 }",
    "fn main() -> u64 eff [Trace] { let c = Trace::current_ctx(); 0 } struct Order { id: u64 } impl Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Count(self.id) } } model Dup: Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::NoAttr } }",
    "struct Order { id: u64 } impl Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Count(self.id) } } fn main() -> u64 eff [Trace] { let c = Trace::current_ctx(); 0 }",
    "struct Order { id: u64 } impl Telemetrable for Order { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Count(self.id) } } linear struct Hold { s: ActiveSpan } fn main() -> u64 eff [Trace] { let o = Order { id: 1 }; let a = o.telemetry_attr(); 0 }",
];

#[test]
fn trace_text_does_not_request_the_beacon_prelude() {
    let source = r#"// Trace is the spelling emitted by the backend.
fn name() -> Str { "Trace" }
fn main() -> u64 { 0 }
"#;
    let rows = rust(source).expect("ordinary text");
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(all(source), Ok(hybrid_fields(&rows)));
}

#[test]
fn trace_rules_match_rust_after_the_front_end() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, source) in TRACE_SOURCES.iter().enumerate() {
        tally.compare(&format!("trace source {i}"), source);
    }
    for dir in ["accept", "reject"] {
        let root = repo().join("tests/fixtures/trace_effects").join(dir);
        let mut paths: Vec<PathBuf> = std::fs::read_dir(root)
            .expect("fixture directory")
            .flatten()
            .map(|e| e.path())
            .collect();
        paths.sort();
        for p in paths {
            let name = p.strip_prefix(repo()).unwrap_or(&p).display().to_string();
            if std::env::var("CHECK_HARNESS_ONLY").is_ok_and(|only| !name.contains(&only)) {
                continue;
            }
            tally.compare(&name, &std::fs::read_to_string(&p).expect("fixture"));
        }
    }
    tally.report("trace sources and fixtures");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    // The Telemetrable fixtures are typed with the prelude trait appended to
    // their text, their trait calls answered by the Pact session: the post-checks
    // follow them, and the rules' rows (E0756-E0758, with the Beacon rules')
    // come out of that typed module.
    let declined: usize = tally.declined.values().sum();
    assert_eq!(declined, INJECTED_TRACE_DECLINES, "{:?}", tally.declined);
}

const INJECTED_TRACE_DECLINES: usize = 0;

/// Core errors appended to a clean file, one per file in turn: the front end
/// reports them and `check_core` still runs the world checks.
const CORE_ERRORS: &[&str] = &[
    "fn mutant_bool() -> u64 { true }",
    "fn mutant_arity(x: u64) -> u64 { mutant_arity(x, x) }",
    "enum MutantE { A, B } fn mutant_match(e: MutantE) -> u64 { match e { MutantE::A => 1 } }",
    "fn mutant_widths() -> u64 { 1u32 + 2u64 }",
];

/// How many sources the error path answers with Rust's exact rows.
const MIN_ERROR_PATH_MATCHED: usize = 30;

#[test]
fn world_checks_after_errors_match_rust() {
    let _quiet = quiet_panics();
    let files = single_files();
    let mut tally = Tally::default();
    for (i, (name, source)) in files.iter().enumerate() {
        let clean = std::panic::catch_unwind(|| front(source));
        if !matches!(&clean, Ok(Err(reason)) if reason == REASON_CLEAN) {
            continue;
        }
        let error = CORE_ERRORS[i % CORE_ERRORS.len()];
        let post_mutant = MUTANTS[i % MUTANTS.len()];
        for source in [
            format!("{source}\n{error}\n"),
            format!("{source}\n{error}\n{post_mutant}\n"),
        ] {
            let Ok(Some(r)) = std::panic::catch_unwind(|| rust(&source)) else {
                tally.left_out += 1;
                continue;
            };
            match std::panic::catch_unwind(|| complete(&source)) {
                Ok(Ok(fields)) if fields == hybrid_fields(&r) => {
                    tally.matched += 1;
                    tally.rows += r.len();
                    tally.with_help += r.iter().filter(|d| d.help.is_some()).count();
                }
                Ok(Ok(_)) => {
                    let codes: Vec<_> = r
                        .iter()
                        .map(|d| {
                            format!("{} {}..{} {}", d.code, d.span.start, d.span.end, d.message)
                        })
                        .collect();
                    tally
                        .differ
                        .push(format!("{name} + {error} + {post_mutant}: rust {codes:?}"));
                }
                Ok(Err(reason)) => *tally.declined.entry(reason).or_default() += 1,
                Err(_) => tally
                    .differ
                    .push(format!("{name}: the Vesper chain failed")),
            }
        }
    }
    tally.report("files with a core error and a post-check mutant");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    if !sampled() {
        assert!(
            tally.matched >= MIN_ERROR_PATH_MATCHED,
            "{} match, fewer than {MIN_ERROR_PATH_MATCHED}",
            tally.matched
        );
    }
}

/// Programs with a core error and a rule the world checks after it report
/// too (`Str` and `Slice` placement, constants, atomics): the answer is
/// Rust's rows, in its order, or a decline.
const ERROR_WORLD_SOURCES: &[&str] = &[
    "fn bad() -> u64 { true } fn takes(s: Str) -> u64 { 0 } fn main() -> u64 { 0 }",
    "fn bad(s: Str) -> u64 { s } fn main() -> u64 { 0 }",
    "fn bad() -> u64 { true } fn takes(in s: (Slice[u64], u64)) -> u64 { 0 } fn main() -> u64 { 0 }",
    "const A: u64 = 1; fn bad() -> u64 { true } fn main() -> u64 { A }",
    "fn bad() -> u64 { true } struct S { s: Str } fn main() -> u64 { 0 }",
    "fn bad(x: u64) -> u64 { x(1) } fn takes(inout s: Str) -> u64 { 0 } fn main() -> u64 { 0 }",
    "fn takes(s: Str) -> u64 { 0 } fn bad() -> u64 { true } const A: u64 = 2; fn main() -> u64 { 0 }",
];

#[test]
fn error_world_sources_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, source) in ERROR_WORLD_SOURCES.iter().enumerate() {
        let Ok(Some(r)) = std::panic::catch_unwind(|| rust(source)) else {
            tally.left_out += 1;
            continue;
        };
        match std::panic::catch_unwind(|| complete(source)) {
            Ok(Ok(fields)) if fields == hybrid_fields(&r) => tally.matched += 1,
            Ok(Ok(_)) => tally.differ.push(format!("{i}: rust {:?}", r)),
            Ok(Err(reason)) => *tally.declined.entry(reason).or_default() += 1,
            Err(_) => tally.differ.push(format!("{i}: the Vesper chain failed")),
        }
    }
    tally.report("error world sources");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(tally.matched >= 3, "{} match", tally.matched);
}

/// Or-patterns: each alternative opens a secret's payload on its own (E0707
/// once per alternative) and binds the same types (E0763 for tensor shapes).
/// The CLI path answers Rust's rows for every one (#6998), valid or not.
const OR_PATTERN_SOURCES: &[&str] = &[
    "copy struct Secret[T] { value: T } fn f(s: Option[Secret[u64]]) -> u64 { match s { Option::Some(Secret { value }) | Option::Some(Secret { value }) => value, Option::None => 0 } } fn main() -> u64 { 0 }",
    "fn f(s: Option[u64]) -> u64 { match s { Option::Some(x) | Option::None => 0 } } fn main() -> u64 { 0 }",
    "copy struct Secret[T] { value: T } fn f(s: Option[Secret[u64]]) -> u64 { match s { Option::Some(Secret { value }) => value, Option::None => 0 } } fn main() -> u64 { 0 }",
    "enum Shape { A(Tensor[F32, [2]]), B(Tensor[F32, [3]]) } fn select(sink value: Shape) -> Tensor[F32, [2]] { match value { Shape::A(t) | Shape::B(t) => t } } fn main() -> u64 { 0 }",
    "enum Shape { A(Tensor[F32, [2]]), B(Tensor[F32, [2]]) } fn select(sink value: Shape) -> Tensor[F32, [2]] { match value { Shape::A(t) | Shape::B(t) => t } } fn main() -> u64 { 0 }",
    "enum Shape { A(Tensor[F32, [2]]), B(Tensor[F32, [3]]) } fn select(sink value: Shape) -> u64 { match value { Shape::A(_) | Shape::B(_) => 1 } } fn main() -> u64 { 0 }",
    "enum E { A(u64), B(bool) } fn f(e: E) -> u64 { match e { E::A(x) | E::B(x) => 0 } } fn main() -> u64 { 0 }",
    "enum E { A(u64), B(u64), C } fn f(e: E) -> u64 { match e { E::A(x) | E::B(x) => x, E::C => 0 } } fn main() -> u64 { 0 }",
    "fn f(p: (Option[u64], Option[u64])) -> u64 { match p { (Option::Some(x), _) | (_, Option::Some(x)) => x, _ => 0 } } fn main() -> u64 { 0 }",
    "fn f(s: Option[u64]) -> u64 { match s { Option::Some(x) | Option::None => x } } fn main() -> u64 { 0 }",
    "fn f(s: Option[u64]) -> u64 { match s { Option::Some(x) | Option::Some(y) => x, Option::None => 0 } } fn main() -> u64 { 0 }",
    "enum Shape { A(Tensor[F32, [2]]), B(Tensor[F32, [3]]), C } fn select(sink value: Shape) -> u64 { match value { Shape::A(t) | Shape::C => 1, Shape::B(u) => 2 } } fn main() -> u64 { 0 }",
];

const MIN_OR_PATTERN_MATCHED: usize = 9;

#[test]
fn or_pattern_rows_match_rust() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, source) in OR_PATTERN_SOURCES.iter().enumerate() {
        let Ok(Some(r)) = std::panic::catch_unwind(|| rust(source)) else {
            tally.left_out += 1;
            continue;
        };
        match std::panic::catch_unwind(|| all(source)) {
            Ok(Ok(fields)) if fields == hybrid_fields(&r) => tally.matched += 1,
            Ok(Ok(_)) => tally.differ.push(format!("{i}: rust {:?}", r)),
            Ok(Err(reason)) => *tally.declined.entry(reason).or_default() += 1,
            Err(_) => tally.differ.push(format!("{i}: the Vesper chain failed")),
        }
    }
    tally.report("or-pattern sources");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= MIN_OR_PATTERN_MATCHED,
        "{} match",
        tally.matched
    );
}

/// The valid corpus files the CLI's `check` still declines, each with the
/// cause and the lane that owns it. The test fails when a file leaves the list
/// (delete its line) or joins it, so the list only shrinks.
const VALID_DECLINES: &[&str] = &[];

/// Every valid program (Rust finds no diagnostic) certifies on the path the
/// CLI's `check` takes, and whatever that path answers for any corpus file
/// or mutant equals Rust's rows. A valid program must never decline.
#[test]
fn valid_programs_certify_on_the_cli_path() {
    let _quiet = quiet_panics();
    let only = std::env::var("CHECK_HARNESS_ONLY").unwrap_or_default();
    let files: Vec<_> = single_files()
        .into_iter()
        .filter(|(name, _)| name.contains(&only))
        .collect();
    let mut declined: Vec<String> = vec![];
    let mut certified = 0usize;
    let mut differ: Vec<String> = vec![];
    let mut compare = |name: &str, source: &str, valid_only: bool| {
        let Ok(Some(r)) = std::panic::catch_unwind(|| rust(source)) else {
            return;
        };
        let valid = r.is_empty();
        if valid_only && !valid {
            return;
        }
        match std::panic::catch_unwind(|| all(source)) {
            Ok(Ok(fields)) if fields == hybrid_fields(&r) => {
                if valid {
                    certified += 1;
                }
            }
            Ok(Ok(fields)) => {
                eprintln!(
                    "  ours {:?}\n  rust {:?}",
                    String::from_utf8_lossy(&fields),
                    String::from_utf8_lossy(&hybrid_fields(&r))
                );
                differ.push(format!("{name}: rust has {} rows", r.len()))
            }
            Ok(Err(reason)) => {
                if valid {
                    declined.push(format!("{name} | {reason}"));
                }
            }
            Err(_) => differ.push(format!("{name}: the Vesper chain failed")),
        }
    };
    for (name, source) in &files {
        compare(name, source, false);
    }
    for (i, (name, source)) in files.iter().enumerate() {
        let mutant = MUTANTS[i % MUTANTS.len()];
        compare(
            &format!("{name} + {mutant}"),
            &format!("{source}\n{mutant}\n"),
            false,
        );
    }
    eprintln!(
        "{certified} valid programs certify, {} decline",
        declined.len()
    );
    for d in &declined {
        eprintln!("  declined {d}");
    }
    for d in &differ {
        eprintln!("  differs {d}");
    }
    assert!(differ.is_empty(), "{differ:#?}");
    let unexpected: Vec<_> = declined
        .iter()
        .filter(|d| !VALID_DECLINES.iter().any(|known| d.starts_with(known)))
        .collect();
    assert!(
        unexpected.is_empty(),
        "valid programs decline: {unexpected:#?}"
    );
    if !sampled() && only.is_empty() {
        let fixed: Vec<_> = VALID_DECLINES
            .iter()
            .filter(|known| !declined.iter().any(|d| d.starts_with(**known)))
            .collect();
        assert!(
            fixed.is_empty(),
            "now certify, remove from VALID_DECLINES: {fixed:#?}"
        );
    }
}

/// The shapes Rust's check rejected in the `@vesper/cli` and
/// `@vesper/port-builder` sources (#6695): an argument of the wrong width, a
/// handler arm whose literal block defaulted to another width, a string view
/// used as a receiver (E1531), and a method on a generic call's result
/// (E0202, then E0206 for calling `_`).
const CLI_SOURCE_ERRORS: &[(&str, &str)] = &[
    (
        "u32 argument for a u64 parameter",
        "fn append_decimal(inout r#out: ChunkSeq[u8], n: u64) {}
fn pid() -> u32 { 1 }
fn path() -> ChunkSeq[u8] {
    let mut p: ChunkSeq[u8] = ChunkSeq::new[u8]();
    append_decimal(inout p, pid());
    p
}",
    ),
    (
        "handler arm of another width than the block",
        "fn code() -> u32 { 1 }
fn word() -> u64 { 2 }
fn run() -> i64 {
    let failed = handle Fail[ArithOverflow] in {
        0
    } with {
        return v => v,
        raise(e, _) => if code() == 1 { 0 } else { word() },
    };
    failed
}",
    ),
    (
        "string view as a receiver",
        "fn dir(o: Option[String]) -> ChunkSeq[u8] {
    let mut d: ChunkSeq[u8] = ChunkSeq::new[u8]();
    match o {
        Option::Some(v) => d.extend(in v.as_str().as_bytes()),
        Option::None => d.extend(in \"x\".as_bytes()),
    }
    d
}",
    ),
    (
        "method on a generic call's result",
        "fn write_path(in path: Slice[u8], in data: Slice[u8]) {}
fn run(instances: Slice[u8]) {
    write_path(in instances, in ChunkSeq::new[u8]().as_slice());
}",
    ),
    (
        "sequence methods on call results",
        "fn takeb(in b: Slice[u8]) -> u64 { b.len() }
fn mk() -> ChunkSeq[u8] { ChunkSeq::new[u8]() }
fn f() -> u64 { takeb(in mk().as_slice()) }
fn g() -> u64 { mk().len() }
fn h() -> u64 { let n = ChunkSeq::new[u8]().len(); n }",
    ),
];

#[test]
fn cli_source_errors_match_rust() {
    for (name, source) in CLI_SOURCE_ERRORS {
        let rows = rust(source).expect("parses");
        assert!(!rows.is_empty(), "{name}: Rust accepts it");
        assert_eq!(complete(source), Ok(hybrid_fields(&rows)), "{name}");
    }
}

/// A file with integer literals past `u64::MAX` and a core error: the world
/// checks after the error never read a literal's value, so the answer is
/// Rust's rows, not a decline.
#[test]
fn wide_literals_with_a_core_error_match_rust() {
    let source = format!(
        "{}\n{}\n",
        include_str!("fixtures/wide_literals.ves"),
        "fn mutant_arity(x: u64) -> u64 { mutant_arity(x, x) }"
    );
    let rows = rust(&source).expect("parses");
    assert!(rows.iter().any(|d| d.code == "E0207"));
    assert_eq!(complete(&source), Ok(hybrid_fields(&rows)));
}

/// A text view no `let` binds as a view is E1531 where it is typed: the view
/// of a call result, which is no place that outlives the binding, and a view
/// bound by `let mut`.
const LET_VIEW_SOURCES: &[(&str, &str)] = &[
    (
        "view of a call result",
        "fn mk() -> String { String::new() }
fn f() -> u64 { let a = mk().as_str().as_bytes(); a.len() }",
    ),
    (
        "mutable view of a local",
        "fn mk() -> String { String::new() }
fn f() -> u64 { let s = mk(); let mut a = s.as_str(); a.len() }",
    ),
    (
        "mutable byte view of a local",
        "fn mk() -> String { String::new() }
fn f() -> u64 { let s = mk(); let mut a = s.as_bytes(); a.len() }",
    ),
    (
        "two views of call results",
        "fn mk() -> String { String::new() }
fn f() -> u64 { let a = mk().as_str(); let b = mk().as_bytes(); a.len() + b.len() }",
    ),
    (
        "byte view of a call result",
        "fn mk() -> String { String::new() }
fn f() -> u64 { let a = mk().as_bytes(); a.len() }",
    ),
];

#[test]
fn let_bound_text_views_match_rust() {
    for (name, source) in LET_VIEW_SOURCES {
        let rows = rust(source).expect("parses");
        assert!(!rows.is_empty(), "{name}: Rust accepts it");
        assert_eq!(complete(source), Ok(hybrid_fields(&rows)), "{name}");
    }
}

/// A string view used as a receiver of a by-value `String` parameter: the
/// parameter is read, not written, so Rust's E1531 rows are answered rather
/// than declined as `ownership-shared`.
const STRING_RECEIVER_SOURCES: &[(&str, &str)] = &[
    ("view length", "fn f(v: String) -> u64 { v.as_str().len() }"),
    (
        "view bytes as an in argument",
        "fn takeb(in b: Slice[u8]) -> u64 { b.len() }
fn f(v: String) -> u64 { takeb(in v.as_str().as_bytes()) }",
    ),
    (
        "view of an in parameter",
        "fn f(in v: String) -> u64 { v.as_str().len() }",
    ),
    (
        "view beside another read",
        "fn f(v: String) -> u64 { let n = v.as_str().len(); n + v.len() }",
    ),
];

#[test]
fn string_receiver_views_match_rust() {
    for (name, source) in STRING_RECEIVER_SOURCES {
        let rows = rust(source).expect("parses");
        assert!(!rows.is_empty(), "{name}: Rust accepts it");
        assert_eq!(complete(source), Ok(hybrid_fields(&rows)), "{name}");
    }
}

/// Untyped value enums (`enum E: _ { A = 1 }`): duplicate members (E0100), a
/// type and an enum of one name (E1542), a non-literal member (E1541) and its
/// uses (E0201/E0206) answer Rust's rows; valid enums certify (#6998).
const UNTYPED_ENUM_SOURCES: &[(&str, bool)] = &[
    (
        "enum E: _ { A = 1, B, C = 6 } fn main() -> u64 { E::B }",
        true,
    ),
    ("enum E: _ { A = 1 } fn main() -> u64 { E::A }", true),
    (
        "enum E: _ { A = 1, A = 2 } fn main() -> u64 { E::A }",
        false,
    ),
    (
        "struct E { x: u64 } enum E: _ { A = 1 } fn main() -> u64 { 0 }",
        false,
    ),
    (
        "fn f() -> u64 { 3 } enum E: _ { A = f() } fn main() -> u64 { 0 }",
        false,
    ),
    (
        "fn f() -> u64 { 3 } enum E: _ { A = f() } fn main() -> u64 { E::A }",
        false,
    ),
    (
        "fn f() -> u64 { 3 } enum E: _ { A = f(), B = 2 } fn main() -> u64 { E::B + E::A }",
        false,
    ),
    (
        "enum E: _ { A = 1, B = 2 } fn main() -> u64 { E::A + E::B + 1 }",
        true,
    ),
    ("enum E: _ { A = 1 } fn main() -> u64 { E::Z }", false),
];

const MIN_UNTYPED_ENUM_MATCHED: usize = 6;

#[test]
fn untyped_enum_rows_match_rust() {
    let _quiet = quiet_panics();
    let mut tally = Tally::default();
    for (i, (source, valid)) in UNTYPED_ENUM_SOURCES.iter().enumerate() {
        let Ok(Some(r)) = std::panic::catch_unwind(|| rust(source)) else {
            tally.left_out += 1;
            continue;
        };
        match std::panic::catch_unwind(|| all(source)) {
            Ok(Ok(fields)) if fields == hybrid_fields(&r) => tally.matched += 1,
            Ok(Ok(_)) => tally.differ.push(format!("{i}: rust {:?}", r)),
            Ok(Err(reason)) if *valid => tally.differ.push(format!("{i}: declined {reason}")),
            Ok(Err(reason)) => *tally.declined.entry(reason).or_default() += 1,
            Err(_) => tally.differ.push(format!("{i}: the Vesper chain failed")),
        }
    }
    tally.report("untyped enum sources");
    assert!(tally.differ.is_empty(), "{:#?}", tally.differ);
    assert!(
        tally.matched >= MIN_UNTYPED_ENUM_MATCHED,
        "{} match",
        tally.matched
    );
}

/// All #6946 whole-program rejections must match the Rust checker,
/// including messages, related labels, help and source spans.
const REJECT_FIXTURES: [&str; 29] = [
    "dyn_box/boxed_calls_use_the_boxed_trait_arguments_rej1",
    "dyn_box/elements_are_not_lent_to_replace_their_box_rej1",
    "dyn_box/rejected_boxed_objects_rej10",
    "dyn_box/rejected_boxed_objects_rej5",
    "dyn_box/rejected_boxed_objects_rej7",
    "dyn_box/rejected_boxed_objects_rej8",
    "dyn_fn/rejected_function_objects_rej1",
    "dyn_fn/rejected_function_objects_rej2",
    "dyn_fn/rejected_function_objects_rej3",
    "dyn_fn/rejected_function_objects_rej4",
    "dyn_fn/rejected_function_objects_rej5",
    "dyn_fn/rejected_function_objects_rej6",
    "dyn_fn/rejected_function_objects_rej7",
    "dyn_fn/rejected_function_objects_rej8",
    "dyn_fn/rejected_function_objects_rej9",
    "dyn_fn/review_fixes_for_function_objects_rej1",
    "dyn_fn/review_fixes_for_function_objects_rej2",
    "dyn_fn/review_fixes_for_function_objects_rej3",
    "dyn_fn/review_fixes_for_function_objects_rej4",
    "dyn_trait/function_values_in_slots_are_refused_rej1",
    "dyn_trait/function_values_in_slots_are_refused_rej2",
    "source_models/explicit_model_paths_check_their_brand_rej1",
    "source_models/explicit_model_paths_check_their_brand_rej3",
    "source_traits/obligations_report_no_solution_ambiguity_and_overflow_rej3",
    "source_traits/qualified_projection_arguments_constrain_selection_rej1",
    "source_traits/unresolved_projections_cannot_escape_rej1",
    "source_traits/unresolved_projections_cannot_escape_rej2",
    "source_traits/unresolved_projections_cannot_escape_rej3",
    "source_traits/unresolved_projections_cannot_escape_rej4",
];

/// Sources a clean front end used to accept: an effect operation called
/// where the function's row (or no row at all) does not declare it,
/// arguments that need `inout` or `sink` markers, and a trait impl whose
/// parameter mode differs from the trait's (E0603) in a module with constants.
const WHOLE_PROGRAM_SOURCES: &[&str] = &[
    "effect Log {\n    fn note(v: i64) -> i64;\n}\nfn g(x: i64) -> i64 { Log::note(x) }\nfn main() -> i64 { 0 }\n",
    "linear effect Log {\n    fn note(v: i64) -> i64;\n}\nfn g(x: i64) -> i64 eff [] { Log::note(x) }\nfn main() -> i64 { g(1) }\n",
    "linear effect Log {\n    fn note(v: i64) -> i64;\n}\nstruct S { k: i64 }\ntrait Cb { fn call(in self, x: i64) -> i64 eff [Log]; }\nimpl Cb for S {\n    fn call(in self, x: i64) -> i64 eff [] { Log::note(x) }\n}\nfn main() -> i64 { 0 }\n",
    "fn bump(inout n: u64) { n = n + 1; }\nfn main() -> u64 { let mut x: u64 = 1; bump(x); x }\n",
    "affine struct P { a: u64 }\nfn take(sink p: P) -> u64 { p.a }\nfn main() -> u64 { let p = P { a: 1 }; take(p) }\n",
    "struct C { n: i64 }\ntrait Next { fn next(inout self) -> i64; }\nimpl Next for C { fn next(in self) -> i64 { self.n } }\nconst LIMIT: u64 = 7;\nfn main() -> i64 { 0 }\n",
    "struct C { n: i64 }\ntrait Next { fn next(inout self) -> i64; }\nimpl Next for C { fn next(in self) -> i64 { self.n } }\nstruct Shared { x: u64 }\nconst Shared: u64 = 1;\nfn main() -> i64 { 0 }\n",
];

/// Use the full CLI chain here. The front-end-only differential hands
/// Str placement to the world checks before it can report the loop error.
#[test]
fn invalid_iterables_match_rust() {
    let dir = check_harness::repo().join("tests/reject/for_sequences");
    for fixture in [
        "rejected_loops_7.ves",
        "rejected_loops_8.ves",
        "rejected_loops_9.ves",
    ] {
        let source = std::fs::read_to_string(dir.join(fixture)).unwrap();
        let expected = rust(&source).expect(fixture);
        assert!(expected.iter().any(|d| d.code == "E0213"), "{fixture}");
        assert_eq!(all(&source), Ok(hybrid_fields(&expected)), "{fixture}");
    }
}

#[test]
fn whole_program_rejections_match_rust() {
    let mut sources: Vec<(String, String)> = REJECT_FIXTURES
        .iter()
        .map(|name| {
            let path = check_harness::repo()
                .join("tests/reject")
                .join(format!("{name}.ves"));
            (name.to_string(), std::fs::read_to_string(path).unwrap())
        })
        .collect();
    sources.extend(
        WHOLE_PROGRAM_SOURCES
            .iter()
            .enumerate()
            .map(|(i, s)| (format!("source {i}"), s.to_string())),
    );
    let mut differ = vec![];
    for (name, source) in &sources {
        let Ok(Some(r)) = std::panic::catch_unwind(|| rust(source)) else {
            differ.push(format!("{name}: Rust does not check it"));
            continue;
        };
        assert!(!r.is_empty(), "{name}: Rust accepts it");
        match std::panic::catch_unwind(|| all(source)) {
            Ok(Ok(fields)) if fields == hybrid_fields(&r) => {}
            Ok(Ok(_)) => differ.push(format!("{name}: rows differ from Rust's {r:?}")),
            Ok(Err(reason)) => differ.push(format!("{name}: declined {reason}")),
            Err(_) => differ.push(format!("{name}: the Vesper chain failed")),
        }
    }
    assert!(differ.is_empty(), "{differ:#?}");
}

// A store into a shared slice whose offset reads the slice adds an E0301 loan
// row to Rust's E0308 + E0307 that the Vesper walk does not model: it declines
// the combination instead of answering the incomplete pair.
#[test]
fn shared_slice_store_beside_a_loan_read_declines() {
    let _quiet = quiet_panics();
    let source = "fn f(in s: Slice[u32]) eff [Isa[Baseline128], Fail[RuntimeError]] {\n    Vec::store(s, s.len(), Vec::splat[u32, 4](1))\n}";
    let rows = rust(source).expect("rejected");
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert_eq!(rows[2].code, "E0301");
    assert!(all(source).is_err(), "answered an incomplete row set");
}

// A string operand of a vector intrinsic is borrowed without an argument loan
// (only slice I/O installs one), so a later mutation is Rust's IR overlap row,
// never an E0301 from the checker walk.
#[test]
fn string_vector_operands_install_no_argument_loan() {
    let _quiet = quiet_panics();
    for source in [
        "fn change(inout s: String) -> u64 { 0 }\nfn f(inout s: String) -> u64 eff [Isa[Baseline128], Fail[RuntimeError]] {\n    Mask::count(Mask::in_bounds[u8, 16](in s, change(inout s)))\n}",
        "fn change(inout s: String) -> u64 { 0 }\nfn f(inout s: String) -> u64 eff [Isa[Baseline128], Fail[RuntimeError]] {\n    let v = Vec::load_masked[u8, 16](in s, change(inout s));\n    0\n}",
    ] {
        let rows = rust(source).expect("rejected");
        assert_eq!(all(source), Ok(hybrid_fields(&rows)), "{source}");
    }
}

// A later argument that consumes a borrowed sequence adds Rust's E0305 to the
// E0301 of the argument loan; the walk declines instead of answering the
// loan row alone.
#[test]
fn argument_loan_beside_a_borrowed_move_declines() {
    let _quiet = quiet_panics();
    let source = "fn take(sink s: ChunkSeq[u32]) -> u64 { 0 }\nfn f(inout s: ChunkSeq[u32]) -> u64 eff [Isa[Baseline128], Fail[RuntimeError]] {\n    let v = Vec::load_masked[u32, 4](in s, take(sink s));\n    0\n}";
    let rows = rust(source).expect("rejected");
    let codes: Vec<&str> = rows.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["E0301", "E0305"]);
    assert!(all(source).is_err(), "answered an incomplete row set");
}

/// Valid programs whose lowered function objects pass generated places to
/// calls: those arguments are outside the source and need no marker.
const FUNCTION_OBJECT_ACCEPT_SOURCES: &[&str] = &[
    "affine struct Payload { amount: u64 }\nfn run(sink payload: Payload, inout f: dyn FnMut() -> u64) -> u64 { payload.amount +% f() }\nfn main() -> u64 { run(Payload { amount: 40 }, inout || 2) }\n",
];

#[test]
fn function_object_calls_need_no_markers() {
    let _quiet = quiet_panics();
    for source in FUNCTION_OBJECT_ACCEPT_SOURCES {
        let Ok(Some(r)) = std::panic::catch_unwind(|| rust(source)) else {
            panic!("Rust does not check {source}");
        };
        assert!(r.is_empty(), "Rust rejects {source}: {r:?}");
        match std::panic::catch_unwind(|| all(source)) {
            Ok(Ok(fields)) => assert_eq!(fields, hybrid_fields(&r), "{source}"),
            Ok(Err(reason)) => panic!("declined {reason}: {source}"),
            Err(_) => panic!("the Vesper chain failed: {source}"),
        }
    }
}

// Rust records the move after reporting E0301, so a later use of the consumed
// sequence adds E0303; the walk declines instead of answering the loan alone.
#[test]
fn argument_loan_beside_a_later_use_of_the_moved_binding_declines() {
    let _quiet = quiet_panics();
    let source = "fn take(sink s: ChunkSeq[u32]) -> u64 { 0 }\nfn f(sink s: ChunkSeq[u32]) -> u64 eff [Isa[Baseline128], Fail[RuntimeError]] {\n    let v = Vec::load_masked[u32, 4](in s, take(sink s));\n    s.len()\n}";
    let rows = rust(source).expect("rejected");
    let codes: Vec<&str> = rows.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["E0301", "E0303"]);
    assert!(all(source).is_err(), "answered an incomplete row set");
}

/// Calls whose `inout` receiver or argument is a field place, with another
/// argument that only reads the binding (a struct literal, a method call on
/// a sibling field, a copy field of a call result, a conditional, a view of a
/// disjoint field): Rust accepts them, so the check must not decline them
/// as `ownership-call` (#7255).
const INOUT_CALL_READ_SOURCES: &[&str] = &[
    // A method returning static Str does not lend the receiver to put.
    r#"struct Gen { bytes: ChunkSeq[u8], flag: bool }
fn put(inout bytes: ChunkSeq[u8], in text: Str) { bytes.extend(in text.as_bytes()); }
impl Gen {
    fn test(in self, n: u64) -> Str {
        if self.flag && n == 0 { "yes" } else { "no" }
    }
    fn emit(inout self) { put(inout self.bytes, self.test(1)); }
}
fn main() -> u64 { 0 }
"#,
    r#"struct Row { end: u64, ra: u32 }
struct Diags { rows: ChunkSeq[Row], text: ChunkSeq[u8], rel: ChunkSeq[u64] }
fn n32(x: u64) -> u32 { wrapping_u32(x) }
impl Diags {
    pub fn close(inout self, a: u64) {
        let h = self.text.len();
        self.rows.push(Row { end: self.text.len(), ra: n32(self.rel.len()) });
    }
}
fn main() -> u64 { 0 }
"#,
    r#"struct W { names: ChunkSeq[u64], effects: ChunkSeq[u64] }
fn put(inout m: ChunkSeq[u64], k: u64, v: u64) { m.push(v); }
fn n32(x: u64) -> u32 { wrapping_u32(x) }
fn inc32(x: u32) -> u64 { widen_u64(x) }
fn load(inout world: W, name: u64) {
    put(inout world.names, name, inc32(n32(world.effects.len())));
}
fn main() -> u64 { 0 }
"#,
    r#"struct Db { in_state: ChunkSeq[u64], rev: u64 }
struct Buf { dst: ChunkSeq[u8], section: ChunkSeq[u8], n: u64 }
fn set_word(inout s: ChunkSeq[u64], i: u64, v: u64) { s.push(v); }
fn word_at(in s: Slice[u64], i: u64) -> u64 { 0 }
fn st(inout s: ChunkSeq[u64], i: u64, v: u64) { s.push(v); }
fn g(in s: Slice[u64], i: u64) -> u64 { 0 }
fn input_set(inout db: Db, row: u64) {
    set_word(inout db.in_state, row, wrapping_add(word_at(in db.in_state.as_slice(), row), 1));
    st(inout db.in_state, row, g(in db.in_state.as_slice(), row) | db.rev);
}
impl Buf {
    fn flush(inout self) {
        self.dst.extend(in self.section.as_slice());
    }
}
fn main() -> u64 { 0 }
"#,
    r#"struct Names { n: ChunkSeq[u64] }
struct Report { text: ChunkSeq[u8] }
struct World { f: ChunkSeq[u64] }
struct Types { t: ChunkSeq[u64] }
struct Ctx { names: Names, report: Report, world: World, types: Types, o: ChunkSeq[u8], flag: u64 }
impl Names {
    fn intern(inout self, in s: Slice[u8]) -> u32 { self.n.push(1); 0 }
    fn write(in self, sym: u64, inout o: ChunkSeq[u8]) { o.push(wrapping_u8(sym)); }
}
impl World { fn field(in self, i: u64) -> Fld { Fld { ty: i } } }
copy struct Fld { ty: u64 }
fn substitute(inout t: Types, x: u64, in v: Slice[u64]) -> u64 { t.t.push(x); 0 }
fn a(inout ctx: Ctx, at: u64) -> u32 {
    ctx.names.intern(in ctx.report.text[at..ctx.report.text.len()])
}
fn c(inout ctx: Ctx, i: u64, in vars: Slice[u64]) -> u64 {
    substitute(inout ctx.types, ctx.world.field(i).ty, in vars)
}
fn e(inout ctx: Ctx) {
    ctx.names.write(ctx.flag, inout ctx.o);
}
struct Prog { ops: ChunkSeq[u64] }
impl Prog { fn op(in self, i: u64) -> u64 { 0 } }
fn f(inout prog: Prog, has: u64, at: u64) {
    prog.ops.push(if has != 0 { wrapping_add(prog.op(at), 1) } else { prog.op(at) });
}
fn main() -> u64 { 0 }
"#,
    r#"copy struct Inst { dest: u32, ty: u32, flags: u32 }
struct Prog { insts: ChunkSeq[u32], unit_ty: u32, opaque: u32 }
fn new_inst(inout prog: Prog, i: Inst) -> u32 { prog.insts.push(i.dest); 0 }
fn go(inout prog: Prog) -> u32 {
    new_inst(inout prog, Inst { dest: 1, ty: prog.unit_ty, flags: prog.opaque })
}
fn main() -> u64 { 0 }
"#,
    r#"struct W { n: u64, m: u64 }
fn bump(inout x: u64, y: u64) { x = wrapping_add(x, y); }
fn same(inout w: W) { bump(inout w.n, w.n); }
fn whole(inout w: W) { bump(inout w.n, w.m); }
fn lend_whole(inout w: W) { take(inout w, w.n); }
fn take(inout w: W, y: u64) { w.n = y; }
fn main() -> u64 { 0 }
"#,
    // An `inout` receiver whose argument reads a copy field of it, and an
    // argument that calls an `in` method of it.
    r#"struct Tarjan { visit_index: u64, root: ChunkSeq[u64] }
fn add(a: u64, b: u64) -> u64 { wrapping_add(a, b) }
fn inc(a: u64) -> u64 { wrapping_add(a, 1) }
impl Tarjan {
    fn set_root(inout self, node: u32, root: u64) {
        self.root.push(add(widen_u64(node), root));
    }
}
fn visit(inout scc: Tarjan, node: u32) {
    scc.set_root(node, scc.visit_index);
    scc.visit_index = inc(scc.visit_index);
}
fn main() -> u64 { 0 }
"#,
    r#"struct Rr { a: u64 }
struct Program { ops: ChunkSeq[u64], tags: ChunkSeq[u8] }
fn inc(a: u64) -> u64 { wrapping_add(a, 1) }
fn u64_at(in xs: ChunkSeq[u64], i: u64) -> u64 { match xs.try_get(i) { Option::Some(v) => v, Option::None => 0 } }
impl Program {
    pub fn op(in self, i: u64) -> u64 { u64_at(in self.ops, i) }
    pub fn put(inout self, x: u64, tag: u8) { self.ops.push(x); self.tags.push(tag); }
}
fn f(inout p: Program, rr: Rr) {
    p.put(inc(p.op(rr.a)), 3);
    p.put(p.op(inc(rr.a)), 4);
}
fn main() -> u64 { 0 }
"#,
    // Two methods named alike on different types: the callee is the one of the
    // receiver's type.
    r#"struct Program { ops: ChunkSeq[u64] }
struct Enc { words: ChunkSeq[u64] }
impl Program {
    pub fn op(in self, i: u64) -> u64 {
        match self.ops.try_get(i) { Option::Some(x) => x, Option::None => 0 }
    }
    pub fn put(inout self, x: u64) { self.ops.push(x); }
}
impl Enc {
    pub fn op(inout self, p: Program, i: u64) { self.words.push(p.op(i)); }
}
fn f(inout p: Program) {
    p.put(p.op(0));
}
fn main() -> u64 { 0 }
"#,
    // A frozen `let` named like a parameter, an `inout` method named like an
    // `in` one of another type, and a slice read: no lend of a frozen binding.
    r#"struct Names { n: u64 }
struct Out { msg: ChunkSeq[u8] }
impl Names {
    pub fn size(in self, s: u32) -> u64 { widen_u64(s) }
}
impl Out {
    pub fn size(inout self, s: u32) -> u64 {
        self.msg.push(1);
        widen_u64(s)
    }
}
fn word(in b: Slice[u8], pos: u64) -> u64 {
    b.try_read_u64_le(pos).unwrap_or(0)
}
fn reads(in names: Names, in b: Slice[u8]) -> u64 {
    let w = word(in b, 0);
    wrapping_add(names.size(3), w)
}
fn owner() -> u64 {
    let names = Names { n: 1 };
    let b = ChunkSeq::new[u8]();
    let mut outp = Out { msg: ChunkSeq::new[u8]() };
    wrapping_add(reads(in names, in b.as_slice()), wrapping_add(outp.size(2), names.n))
}
fn main() -> u64 { owner() }
"#,
    // Moves that reach only a `return`, a local shadowing a parameter, and a
    // byte search of a slice view: no later use, no write of a parameter.
    r#"struct Folded { live: ChunkSeq[u8], jumps: ChunkSeq[u8] }
fn consume(sink f: Folded) -> u64 { f.live.len() }
fn pick(inout acc: ChunkSeq[u8], inout have: bool, sink branch: ChunkSeq[u8]) {
    if !have {
        acc = branch;
        have = true;
        return;
    }
    acc.extend(in branch.as_slice());
}
fn build(n: u64) -> Folded {
    let mut round: u64 = 0;
    loop {
        let current = Folded { live: ChunkSeq::new[u8](), jumps: ChunkSeq::new[u8]() };
        if round == n {
            return Folded { live: current.live, jumps: current.jumps };
        }
        round = wrapping_add(round, 1);
        let k = consume(sink current);
        if k > n {
            break;
        }
    }
    Folded { live: ChunkSeq::new[u8](), jumps: ChunkSeq::new[u8]() }
}
fn refuse(sink o: ChunkSeq[u8], flag: bool) -> Option[ChunkSeq[u8]] {
    match flag {
        true => {
            return Option::Some(o);
        },
        _ => (),
    }
    o.push(1);
    Option::None
}
fn trim(a: u64, b: u64) -> u64 {
    let mut b = b;
    loop {
        if b <= a {
            break;
        }
        b = wrapping_sub(b, 1);
    }
    b
}
fn line(in b: Slice[u8], at: u64, end: u64) -> u64 {
    match b[at..end].find_byte(10) {
        Option::Some(o) => o,
        Option::None => 0,
    }
}
fn main() -> u64 { 0 }
"#,
    // A `for` over a view of non-copy elements of an immutable `let` is bound
    // and lends (Rust's `bind_view`).
    r#"struct Node { id: u64, kids: ChunkSeq[u64] }
fn make() -> ChunkSeq[Node] {
    let mut v: ChunkSeq[Node] = ChunkSeq::new[Node]();
    v.push(Node { id: 1, kids: ChunkSeq::new[u64]() });
    v
}
fn total() -> u64 {
    let rows = make();
    let mut t: u64 = 0;
    for row in rows.as_slice() {
        t = wrapping_add(t, row.id);
    }
    t
}
fn main() -> u64 { total() }
"#,
    // The view of a lent element, passed `in`, only borrows it.
    r#"struct Node { name: ChunkSeq[u8], id: u64 }
fn make() -> ChunkSeq[Node] {
    let mut v: ChunkSeq[Node] = ChunkSeq::new[Node]();
    v.push(Node { name: ChunkSeq::new[u8](), id: 1 });
    v
}
fn same(in a: Slice[u8], in b: Slice[u8]) -> bool { a.len() == b.len() }
fn has(in key: Slice[u8]) -> bool {
    let rows = make();
    for row in rows.as_slice() {
        if same(row.name.as_slice(), key) {
            return true;
        }
    }
    false
}
fn main() -> u64 {
    let key: ChunkSeq[u8] = ChunkSeq::new[u8]();
    if has(key.as_slice()) { 1 } else { 0 }
}
"#,
    // Whole views of disjoint fields lent in one call (blake3 `compress_block`).
    r#"struct Hasher { cv: ChunkSeq[u32], words: ChunkSeq[u32], r#out: ChunkSeq[u32], chunk: u64 }
fn compress(in cv: Slice[u32], in m: Slice[u32], counter: u64, block_len: u32, inout r#out: Slice[u32]) {
    r#out.try_set(0, 1);
}
impl Hasher {
    fn block(inout self) {
        compress(
            in self.cv.as_slice(),
            in self.words.as_slice(),
            self.chunk,
            64,
            inout self.r#out.as_slice_mut()
        );
    }
}
fn main() -> u64 {
    let mut h = Hasher { cv: ChunkSeq::new[u32](), words: ChunkSeq::new[u32](), r#out: ChunkSeq::new[u32](), chunk: 0 };
    h.r#out.push(0);
    h.block();
    0
}
"#,
    // A scalar computed before the `inout` view holds no loan (blake3 parent).
    r#"struct Hasher { key: ChunkSeq[u32], r#out: ChunkSeq[u32], flags: u32 }
fn flag() -> u32 { 4 }
fn compress(in key: Slice[u32], flags: u32, inout r#out: Slice[u32]) {
    r#out.try_set(0, flags);
}
impl Hasher {
    fn block(inout self) {
        compress(
            in self.key.as_slice(),
            self.flags | flag(),
            inout self.r#out.as_slice_mut()
        );
    }
}
fn main() -> u64 {
    let mut h = Hasher { key: ChunkSeq::new[u32](), r#out: ChunkSeq::new[u32](), flags: 0 };
    h.r#out.push(0);
    h.block();
    0
}
"#,
    // A non-copy element of an `in` slice viewed by `try_get` is no write of it.
    r#"fn same(in a: Slice[u8], in b: Slice[u8]) -> bool { a.len() == b.len() }
fn has(in names: Slice[ChunkSeq[u8]], in needle: Slice[u8], start: u64) -> bool {
    match names.try_get(start) {
        Option::Some(name) => same(in name.as_slice(), in needle),
        Option::None => false,
    }
}
fn main() -> u64 {
    let mut v: ChunkSeq[ChunkSeq[u8]] = ChunkSeq::new[ChunkSeq[u8]]();
    v.push(ChunkSeq::new[u8]());
    let n: ChunkSeq[u8] = ChunkSeq::new[u8]();
    if has(v.as_slice(), n.as_slice(), 0) { 1 } else { 0 }
}
"#,
    // A whole view of an `in` parameter is a shared read of it.
    r#"fn same_bytes(in a: ChunkSeq[u8], in b: ChunkSeq[u8]) -> bool {
    a.as_slice().eq(in b.as_slice())
}
fn main() -> u64 {
    let x: ChunkSeq[u8] = ChunkSeq::new[u8]();
    let y: ChunkSeq[u8] = ChunkSeq::new[u8]();
    if same_bytes(x, y) { 1 } else { 0 }
}
"#,
    // A builtin text method is no checkpoint while a linear handle is live.
    r#"const HPACK_LITERAL_NEW_NAME: u8 = 0;
const TRAILER_PREFIX_BYTES: u64 = 3;
const STATUS_NAME: Str = "grpc-status";
const MAX_GRPC_STATUS: u32 = 16;
const DECIMAL_RADIX: u32 = 10;
const ASCII_ZERO: u8 = 48;
const FRAME_HEADER_BYTES: u64 = 9;
const HEADERS_FRAME: u8 = 1;
const END_STREAM: u8 = 1;
const END_HEADERS: u8 = 4;
pub linear struct GrpcHttp2Response {
    stream_id: u32,
}
fn frame_header(inout output: ChunkSeq[u8], stream_id: u32, length: u64, kind: u8, flags: u8) {
    output.push(kind);
    output.push(flags);
}
fn decimal_digit(value: u32) -> u8 {
    wrapping_add(ASCII_ZERO, wrapping_u8(value))
}
pub fn finish_grpc_http2_response(
    sink response: GrpcHttp2Response,
    status: u32,
    max_output_bytes: u64
) -> Result[ChunkSeq[u8], GrpcHttp2Response] {
    let length = wrapping_add(wrapping_add(TRAILER_PREFIX_BYTES, STATUS_NAME.len()), 1);
    if status > MAX_GRPC_STATUS {
        return Result::Err(response);
    }
    let GrpcHttp2Response { stream_id } = response;
    let mut output = ChunkSeq::new[u8]();
    Result::Ok(output)
}
fn main() -> u64 { 0 }
"#,
    // A copy field of a field of a lent element is a borrow (`prior.name.start`).
    r#"pub copy struct ByteRange { start: u64, end: u64 }
pub struct Decl { name: ByteRange, values: ChunkSeq[u64] }
pub struct Enums { names: ChunkSeq[u8], declarations: ChunkSeq[Decl] }
fn unique(inout result: Enums, inout work: u64, in full: ChunkSeq[u8]) -> bool {
    for prior in result.declarations {
        if work == 0 {
            return false;
        }
        work = wrapping_sub(work, 1);
        if result.names[prior.name.start..prior.name.end].eq(in full.as_slice()) {
            return false;
        }
    }
    true
}
fn main() -> u64 { 0 }
"#,
    // A view of a field of a lent element, iterated in the body, is read in place.
    r#"pub copy struct Member { number: u32 }
pub struct Decl { values: ChunkSeq[Member], tag: u64 }
pub struct Enums { declarations: ChunkSeq[Decl] }
fn total(in enums: Enums) -> u64 {
    let mut t: u64 = 0;
    for declaration in enums.declarations {
        for member in declaration.values.as_slice() {
            t = wrapping_add(t, widen_u64(member.number));
        }
        t = wrapping_add(t, declaration.tag);
    }
    t
}
fn main() -> u64 { 0 }
"#,
    // Moves of two sibling fields of a `sink` parameter inside one call.
    r#"pub struct Mapped { source: ChunkSeq[u8], map: ChunkSeq[u8] }
pub struct Output { source: ChunkSeq[u8], source_map: ChunkSeq[u8] }
fn bounded(sink generated: Mapped, limit: u64) -> Result[Output, u64] {
    if generated.source.len() > limit
        || generated.map.len() > wrapping_sub(limit, generated.source.len())
    {
        return Result::Err(1);
    }
    Result::Ok(Output { source: generated.source, source_map: generated.map })
}
fn main() -> u64 { 0 }
"#,
];

/// The same shapes, but the argument reads the sequence the receiver writes:
/// Rust rejects them (E0301), so the answer is Rust's rows or a decline.
const INOUT_CALL_CONFLICT_SOURCES: &[&str] = &[
    r#"struct W { n: u64 }
fn overlap(inout x: u64, inout y: u64) {}
fn bad(inout w: W) { overlap(inout w.n, inout w.n); }
fn main() -> u64 { 0 }
"#,
    // A whole text view remains borrowed for the duration of the call.
    r#"fn put(inout dst: String, in text: Str) { dst.push_str(in text); }
fn bad(inout dst: String) { put(inout dst, in dst.as_str()); }
fn main() -> u64 { 0 }
"#,
    r#"struct Buf { dst: ChunkSeq[u8], section: ChunkSeq[u8], n: u64 }
impl Buf {
    fn bad(inout self) {
        self.dst.extend(in self.dst.as_slice());
    }
}
fn main() -> u64 { 0 }
"#,
    // A real E0313: an `inout` method on a `let` without `mut`.
    r#"struct Out { msg: ChunkSeq[u8] }
impl Out {
    pub fn size(inout self, s: u32) -> u64 {
        self.msg.push(1);
        widen_u64(s)
    }
}
fn owner() -> u64 {
    let outp = Out { msg: ChunkSeq::new[u8]() };
    outp.size(2)
}
fn main() -> u64 { owner() }
"#,
    // A use that follows the move before any `return` is still E0303.
    r#"fn bad(sink o: ChunkSeq[u8]) -> u64 {
    let a = o;
    let n = o.len();
    return wrapping_add(n, a.len());
}
fn main() -> u64 { 0 }
"#,
    // A copy aggregate field is no scalar: `update(inout o, in o.p)` stays E0301.
    r#"copy struct Pair { left: i64, right: i64 }
struct Outer { p: Pair, n: i64 }
fn update(inout o: Outer, in q: Pair) {}
fn bad(inout o: Outer) { update(inout o, in o.p); }
fn main() -> i64 { 0 }
"#,
    // Two explicit `inout` field arguments overlap.
    r#"struct Outer { n: u64 }
fn two(inout a: u64, inout b: u64) {}
fn bad(inout w: Outer) { two(inout w.n, inout w.n); }
fn main() -> i64 { 0 }
"#,
    // A read before the reserved `inout` loan is E0301 too.
    r#"struct Outer { n: u64 }
fn first(in a: u64, inout b: u64) {}
fn bad(inout w: Outer) { first(in w.n, inout w.n); }
fn main() -> i64 { 0 }
"#,
    // A `break` before the `return` lets the later use see the moved value.
    r#"fn bad(sink o: ChunkSeq[u8], flag: bool) -> u64 {
    loop {
        let a = o;
        if flag {
            break;
        }
        return a.len();
    }
    o.len()
}
fn main() -> u64 { 0 }
"#,
    // The same view of a `let mut` place is not bound: E0213.
    r#"struct Node { id: u64, kids: ChunkSeq[u64] }
fn make() -> ChunkSeq[Node] {
    let mut v: ChunkSeq[Node] = ChunkSeq::new[Node]();
    v.push(Node { id: 1, kids: ChunkSeq::new[u64]() });
    v
}
fn total() -> u64 {
    let mut rows = make();
    let mut t: u64 = 0;
    for row in rows.as_slice() {
        t = wrapping_add(t, row.id);
    }
    rows.push(Node { id: 2, kids: ChunkSeq::new[u64]() });
    t
}
fn main() -> u64 { total() }
"#,
    // Moving a field of a lent element is rejected (Rust E0305).
    r#"struct Node { name: ChunkSeq[u8], id: u64 }
fn make() -> ChunkSeq[Node] {
    let mut v: ChunkSeq[Node] = ChunkSeq::new[Node]();
    v.push(Node { name: ChunkSeq::new[u8](), id: 1 });
    v
}
fn eat(sink a: ChunkSeq[u8]) -> bool { a.len() == 0 }
fn has() -> bool {
    let rows = make();
    for row in rows.as_slice() {
        if eat(sink row.name) {
            return true;
        }
    }
    false
}
fn main() -> u64 { if has() { 1 } else { 0 } }
"#,
    // A view of the field the call also lends `inout`: E0301.
    r#"struct Hasher { cv: ChunkSeq[u32], words: ChunkSeq[u32], r#out: ChunkSeq[u32], chunk: u64 }
fn compress(in cv: Slice[u32], in m: Slice[u32], counter: u64, block_len: u32, inout r#out: Slice[u32]) {
    r#out.try_set(0, 1);
}
impl Hasher {
    fn block(inout self) {
        compress(
            in self.r#out.as_slice(),
            in self.words.as_slice(),
            self.chunk,
            64,
            inout self.r#out.as_slice_mut()
        );
    }
}
fn main() -> u64 {
    let mut h = Hasher { cv: ChunkSeq::new[u32](), words: ChunkSeq::new[u32](), r#out: ChunkSeq::new[u32](), chunk: 0 };
    h.r#out.push(0);
    h.block();
    0
}
"#,
    // A place argument read before the `inout` one stays lent: E0301.
    r#"struct W { n: u64, m: u64 }
fn first(in a: u64, inout b: u64) { b = a; }
fn go(inout w: W) {
    first(in w.n, inout w.n);
}
fn main() -> u64 { 0 }
"#,
    // A write inside the match of an element view of the same place: E0301.
    r#"fn bad(inout names: ChunkSeq[ChunkSeq[u8]]) -> bool {
    match names.try_get(0) {
        Option::Some(name) => {
            names.push(ChunkSeq::new[u8]());
            name.len() == 0
        },
        Option::None => false,
    }
}
fn main() -> u64 { 0 }
"#,
    // Moving a non-copy field out of a lent element: E0305.
    r#"pub copy struct ByteRange { start: u64, end: u64 }
pub struct Decl { name: ByteRange, values: ChunkSeq[u64] }
pub struct Enums { names: ChunkSeq[u8], declarations: ChunkSeq[Decl] }
fn eat(sink v: ChunkSeq[u64]) -> u64 { v.len() }
fn bad(inout result: Enums) -> u64 {
    let mut total: u64 = 0;
    for prior in result.declarations {
        total = wrapping_add(total, eat(sink prior.values));
    }
    total
}
fn main() -> u64 { 0 }
"#,
    // Moving the immutable source of a view the loop lends from: E1531.
    r#"struct Node { id: u64, kids: ChunkSeq[u64] }
fn make() -> ChunkSeq[Node] {
    let mut v: ChunkSeq[Node] = ChunkSeq::new[Node]();
    v.push(Node { id: 1, kids: ChunkSeq::new[u64]() });
    v
}
fn eat(sink rows: ChunkSeq[Node]) -> u64 { rows.len() }
fn total() -> u64 {
    let rows = make();
    for row in rows.as_slice() {
        let n = eat(sink rows);
        return wrapping_add(n, row.id);
    }
    0
}
fn main() -> u64 { total() }
"#,
    // An `inout` method on a nested copy field of a lent element: E0307.
    r#"pub copy struct Counter { n: u64 }
impl Counter {
    fn bump(inout self) { self.n = wrapping_add(self.n, 1); }
}
pub copy struct Inner { counter: Counter }
pub struct Row { inner: Inner, name: ChunkSeq[u8] }
fn bad(inout rows: ChunkSeq[Row]) -> u64 {
    for row in rows {
        row.inner.counter.bump();
    }
    0
}
fn main() -> u64 { 0 }
"#,
    // An earlier closure argument borrows the whole binding: E0301.
    r#"pub struct Mapped { source: ChunkSeq[u8], map: ChunkSeq[u8] }
fn take(f: fn() -> u64, sink a: ChunkSeq[u8]) -> u64 { wrapping_add(f(), a.len()) }
fn both(sink g: Mapped) -> u64 {
    take(|| g.map.len(), sink g.source)
}
fn main() -> u64 { 0 }
"#,
    // Moving one field twice inside a call: E0301 and E0303.
    r#"pub struct Mapped { source: ChunkSeq[u8], map: ChunkSeq[u8] }
fn eat(sink a: ChunkSeq[u8], sink b: ChunkSeq[u8]) -> u64 { wrapping_add(a.len(), b.len()) }
fn both(sink g: Mapped) -> u64 {
    eat(sink g.source, sink g.source)
}
fn main() -> u64 { 0 }
"#,
    // Writing a nested copy field of a lent element: E0307.
    r#"pub copy struct Inner { value: u64 }
pub struct Row { inner: Inner, name: ChunkSeq[u8] }
fn make() -> ChunkSeq[Row] {
    let mut v: ChunkSeq[Row] = ChunkSeq::new[Row]();
    v.push(Row { inner: Inner { value: 0 }, name: ChunkSeq::new[u8]() });
    v
}
fn bad(inout rows: ChunkSeq[Row]) -> u64 {
    for row in rows {
        row.inner.value = 1;
    }
    0
}
fn main() -> u64 { 0 }
"#,
    // Writing a copy field of a lent element: E0307.
    r#"pub struct Row { id: u64, name: ChunkSeq[u8] }
fn bad(inout rows: ChunkSeq[Row]) -> u64 {
    for row in rows {
        row.id = 1;
    }
    0
}
fn main() -> u64 { 0 }
"#,
    // A failing text method is an abortable checkpoint for a live linear handle.
    r#"pub linear struct Handle { id: u32 }
fn finish(sink h: Handle, in s: Str, i: u64) -> Result[u64, Handle] {
    let c = s.char_at(i);
    let Handle { id } = h;
    Result::Ok(widen_u64(id))
}
fn main() -> u64 { 0 }
"#,
    // A field moved beside the whole binding in a call: E0301 and E0303.
    r#"pub struct Mapped { source: ChunkSeq[u8], map: ChunkSeq[u8] }
fn eat(sink a: ChunkSeq[u8], sink b: Mapped) -> u64 { a.len() }
fn both(sink g: Mapped) -> u64 {
    eat(sink g.source, sink g)
}
fn main() -> u64 { 0 }
"#,
    // A user method named `as_slice` is not the builtin view: its own pass counts.
    r#"struct Node { id: u64 }
impl Node {
    fn as_slice(inout self) -> u64 { self.id = wrapping_add(self.id, 1); self.id }
}
fn observe(in v: u64) -> u64 { v }
fn make() -> ChunkSeq[Node] {
    let mut v: ChunkSeq[Node] = ChunkSeq::new[Node]();
    v.push(Node { id: 1 });
    v
}
fn run() -> u64 {
    let nodes = make();
    let mut t: u64 = 0;
    for row in nodes.as_slice() {
        t = wrapping_add(t, observe(row.as_slice()));
    }
    t
}
fn main() -> u64 { run() }
"#,
];

#[test]
fn let_else_transfers_owned_payload_once() {
    let good = "fn fetch() -> Result[ChunkSeq[u64], u64] { Result::Ok(ChunkSeq::new[u64]()) }
        fn main() -> u64 {
            let Result::Ok(items) = fetch() else { return 0; };
            items.len()
        }";
    let rows = rust(good).expect("owned payload");
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(all(good), Ok(hybrid_fields(&rows)));

    let bad = good.replace("items.len()", "let taken = items; items.len()");
    let rows = rust(&bad).expect("later use of a moved payload");
    assert!(rows.iter().any(|row| row.code == "E0303"));
    assert_eq!(all(&bad), Ok(hybrid_fields(&rows)));
}

#[test]
fn tuple_returns_exit_the_loop_but_repeated_moves_still_conflict() {
    let good = "fn gather(sink items: ChunkSeq[u64], stop: bool) -> (bool, ChunkSeq[u64]) {
        for i in 0..items.len() {
            if stop { return (false, items); }
        }
        (true, items)
    }
    fn main() -> u64 { 0 }";
    let rows = rust(good).expect("valid return");
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(all(good), Ok(hybrid_fields(&rows)));

    let bad = "fn duplicate(sink items: ChunkSeq[u64]) -> (ChunkSeq[u64], ChunkSeq[u64]) {
        return (items, items);
    }
    fn main() -> u64 { 0 }";
    let rows = rust(bad).expect("duplicate move");
    assert!(rows.iter().any(|row| row.code == "E0303"));
    if let Ok(fields) = all(bad) {
        assert_eq!(fields, hybrid_fields(&rows));
    }
}

// Span blocks can cross function boundaries. Use the same binding name
// throughout and reverse symbol order to exercise the package-size paths.
#[test]
fn indexed_ownership_matches_rust_across_bodies() {
    use std::fmt::Write;
    const BODIES: usize = 65;
    let mut source = String::from(
        "struct W { n: u64, m: u64 }\n\
         fn bump(inout x: u64, y: u64) { x = wrapping_add(x, y); }\n\
         fn main() -> u64 { 0 }\n",
    );
    for id in (0..BODIES).rev() {
        writeln!(
            source,
            "fn update{id:03}(inout w: W) {{ bump(inout w.n, w.m); }}"
        )
        .unwrap();
    }
    let rows = rust(&source).expect("valid module");
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(all(&source), Ok(hybrid_fields(&rows)));

    source.push_str(
        "fn overlap(inout x: u64, inout y: u64) {}\n\
                     fn bad(inout w: u64) { overlap(inout w, inout w); }\n",
    );
    let rows = rust(&source).expect("invalid loan");
    assert!(rows.iter().any(|row| row.code == "E0301"));
    assert_eq!(all(&source), Ok(hybrid_fields(&rows)));
}

#[test]
fn inout_call_arguments_that_read_certify() {
    let _quiet = quiet_panics();
    for source in INOUT_CALL_READ_SOURCES {
        let Ok(Some(r)) = std::panic::catch_unwind(|| rust(source)) else {
            panic!("Rust does not check {source}");
        };
        assert!(r.is_empty(), "Rust rejects {source}: {r:?}");
        match std::panic::catch_unwind(|| all(source)) {
            Ok(Ok(fields)) => assert_eq!(fields, hybrid_fields(&r), "{source}"),
            Ok(Err(reason)) => panic!("declined {reason}: {source}"),
            Err(_) => panic!("the Vesper chain failed: {source}"),
        }
    }
    for source in INOUT_CALL_CONFLICT_SOURCES {
        let Ok(Some(r)) = std::panic::catch_unwind(|| rust(source)) else {
            panic!("Rust does not check {source}");
        };
        assert!(!r.is_empty(), "Rust accepts {source}");
        match std::panic::catch_unwind(|| all(source)) {
            Ok(Ok(fields)) => assert_eq!(fields, hybrid_fields(&r), "{source}"),
            Ok(Err(_)) => {}
            Err(_) => panic!("the Vesper chain failed: {source}"),
        }
    }
}
