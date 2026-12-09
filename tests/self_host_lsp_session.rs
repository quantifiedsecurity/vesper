//! The Rust-free `vesper lsp` session's gates (#6625 slice 2a):
//! `@vesper/lsp-session` (packages/vesper-lsp-session) against
//! src/tooling/frontend.rs.
//!
//! - `diagnostics_budget_matches_rust`: the count, byte, related-label and
//!   span budgets of a diagnostic list (`diagnostic_parts_with_origins`).
//!   Generated lists reach every refusal over several limits and sources
//!   with multi-byte characters; the real diagnostics of the corpus and of
//!   broken sources are checked as well. Each answer is the refusal's reason
//!   text, or empty when the list is within budget.
//! - `source_blake3_matches_rust`: the `source_blake3` digest of a document.
//!
//! A diagnostic of `E0143`/`E0144` is the one case the Vesper entry declines
//! (the sugar expansion's origin regions are the Rust session's): the test
//! compares every other list and counts the declines.

#[path = "common/check_harness.rs"]
mod check_harness;

use check_harness::*;
use std::sync::OnceLock;
use vesper::ast::{Diagnostic, DiagnosticLabel};
use vesper::tooling::frontend::{
    AnalysisFailure, AnalysisLimits, check_source, diagnostics_budget_reason,
};

/// What the Vesper entry answers for a case the Rust session keeps.
const DECLINED_PREFIX: &str = "declined: ";
/// The least number of lists the generated sweep must compare, so the sweep
/// cannot shrink without notice.
const MIN_COMPARED: usize = 4000;
/// The least number of refusals of each reason the sweep must reach.
const MIN_PER_REASON: usize = 100;
const REASONS: [&str; 4] = [
    "analysis diagnostic count exceeded",
    "analysis related diagnostic count exceeded",
    "analysis diagnostic metadata exceeded",
    "analysis diagnostic span metadata exceeded",
];

fn session() -> &'static Package {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    PACKAGE.get_or_init(|| Package::load("packages/vesper-lsp-session"))
}

fn optimize() -> bool {
    std::env::var_os("LSP_SESSION_NO_OPT").is_none()
}

fn budget_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| session().entry("lsp_diagnostics_budget", optimize()))
}

fn fits_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| session().entry("lsp_analysis_fits", optimize()))
}

fn blake3_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| session().entry("lsp_source_blake3", optimize()))
}

fn push_word(out: &mut Vec<u8>, w: usize) {
    out.extend_from_slice(&(w as u64).to_le_bytes());
}

fn push_text(out: &mut Vec<u8>, s: &str) {
    push_word(out, s.len());
    out.extend_from_slice(s.as_bytes());
}

/// `push_diag_fields`' layout of `diagnostics`, as @vesper/check-diagnostics
/// writes it.
fn fields(diagnostics: &[Diagnostic]) -> Vec<u8> {
    let mut out = Vec::new();
    push_word(&mut out, diagnostics.len());
    for d in diagnostics {
        push_text(&mut out, &d.code);
        push_text(&mut out, &d.message);
        push_word(&mut out, d.span.start);
        push_word(&mut out, d.span.end);
        push_word(&mut out, d.related.len());
        for label in &d.related {
            push_word(&mut out, label.span.start);
            push_word(&mut out, label.span.end);
            push_text(&mut out, &label.message);
        }
        match &d.help {
            Some(help) => {
                push_word(&mut out, 1);
                push_text(&mut out, help);
            }
            None => push_word(&mut out, 0),
        }
    }
    out
}

fn vesper_budget(diagnostics: &[Diagnostic], source: &str, limits: AnalysisLimits) -> String {
    let fields = fields(diagnostics);
    let mut input = Vec::new();
    for w in [
        limits.max_diagnostics,
        limits.max_diagnostic_bytes,
        size_of::<Diagnostic>(),
        size_of::<DiagnosticLabel>(),
        source.len(),
        diagnostics.len(),
        fields.len(),
    ] {
        push_word(&mut input, w);
    }
    input.extend_from_slice(source.as_bytes());
    input.extend_from_slice(&fields);
    budget_entry().text(&input)
}

/// A deterministic generator: the sweep must be the same on every run.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Sources of ASCII, two-, three- and four-byte characters.
const SOURCES: [&str; 4] = [
    "fn main() -> i64 { 0 }\n",
    "// héllo wörld\nfn f() -> i64 { 1 }\n",
    "// 日本語のコメント\nfn g() -> i64 { 2 }\n",
    "// 😀🎉 emoji\nfn h() -> i64 { 3 }\n",
];

fn text_of(rng: &mut Lcg, max: usize) -> String {
    let n = rng.below(max + 1);
    (0..n).map(|_| 'x').collect()
}

fn offset(rng: &mut Lcg, source: &str) -> usize {
    // Mostly inside the source, sometimes past its end.
    rng.below(source.len() + 3)
}

fn diagnostic(rng: &mut Lcg, source: &str, sugar: bool) -> Diagnostic {
    let a = offset(rng, source);
    let b = offset(rng, source);
    // Mostly ordered spans.
    let (start, end) = if rng.below(8) == 0 || a <= b {
        (a, b)
    } else {
        (b, a)
    };
    let code = if sugar {
        "E0143".to_string()
    } else {
        format!("E{:04}", rng.below(1000))
    };
    let related = match rng.below(6) {
        0 => rng.below(12),
        1 | 2 => rng.below(3),
        _ => 0,
    };
    Diagnostic {
        code,
        message: text_of(rng, 600),
        span: start..end,
        related: (0..related)
            .map(|_| {
                let a = offset(rng, source);
                let b = offset(rng, source);
                DiagnosticLabel {
                    span: if a <= b { a..b } else { b..a },
                    message: text_of(rng, 300),
                }
            })
            .collect(),
        help: (rng.below(3) == 0).then(|| text_of(rng, 400)),
    }
}

fn limits_of(rng: &mut Lcg) -> AnalysisLimits {
    AnalysisLimits {
        max_diagnostics: [1, 2, 3, 5, 8, 16, 64][rng.below(7)],
        max_diagnostic_bytes: [112, 200, 400, 1000, 2500, 6000, 20000, 65536][rng.below(8)],
        ..AnalysisLimits::default()
    }
}

#[test]
fn diagnostics_budget_matches_rust() {
    let mut rng = Lcg(0x6625);
    let mut compared = 0;
    let mut declined = 0;
    let mut refused = [0usize; 4];
    let mut within = 0;
    for case in 0..6000 {
        let source = SOURCES[rng.below(SOURCES.len())];
        let limits = limits_of(&mut rng);
        let n = [0, 1, 1, 2, 3, 6, 20, 70][rng.below(8)];
        let sugar = case % 97 == 0;
        let diagnostics: Vec<_> = (0..n)
            .map(|i| diagnostic(&mut rng, source, sugar && i == n / 2))
            .collect();
        let rust = diagnostics_budget_reason(&diagnostics, source, limits).unwrap_or_default();
        let ours = vesper_budget(&diagnostics, source, limits);
        if ours.starts_with(DECLINED_PREFIX) {
            // The list has a sugar diagnostic the checks reached; every
            // earlier refusal is the Rust one.
            assert!(
                diagnostics
                    .iter()
                    .any(|d| matches!(d.code.as_str(), "E0143" | "E0144")),
                "declined without a sugar diagnostic: case {case}"
            );
            declined += 1;
            continue;
        }
        assert_eq!(
            ours,
            rust,
            "case {case}: {} diagnostics, limits {limits:?}, source {source:?}",
            diagnostics.len()
        );
        compared += 1;
        match REASONS.iter().position(|r| *r == ours) {
            Some(k) => refused[k] += 1,
            None => {
                assert!(ours.is_empty(), "unexpected reason {ours:?}");
                within += 1;
            }
        }
    }
    eprintln!("compared {compared}, declined {declined}, within {within}, refused {refused:?}");
    assert!(compared >= MIN_COMPARED, "only {compared} lists compared");
    assert!(
        within >= MIN_PER_REASON,
        "only {within} lists within budget"
    );
    for (k, count) in refused.iter().enumerate() {
        assert!(
            *count >= MIN_PER_REASON,
            "only {count} refusals: {}",
            REASONS[k]
        );
    }
    assert!(declined > 0, "no sugar diagnostic was generated");
}

/// The corpus and broken sources, with their real diagnostics.
#[test]
fn real_diagnostics_match_rust() {
    let mut sources: Vec<String> = Vec::new();
    for dir in ["examples", "tests/fixtures"] {
        collect(std::path::Path::new(dir), &mut sources);
    }
    sources.sort();
    // Broken ones: a truncation of each source, and the source with a stray
    // token appended.
    let broken: Vec<String> = sources
        .iter()
        .flat_map(|s| {
            let mut cut = s.len() / 2;
            while !s.is_char_boundary(cut) {
                cut -= 1;
            }
            [s[..cut].to_string(), format!("{s}\n)(\n")]
        })
        .collect();
    let mut compared = 0;
    let mut with_diagnostics = 0;
    for source in sources.iter().chain(&broken) {
        let wide = AnalysisLimits {
            max_diagnostics: 256,
            max_diagnostic_bytes: 262_144,
            ..AnalysisLimits::default()
        };
        let diagnostics = match check_source(source, wide) {
            Err(AnalysisFailure::Parse { diagnostics })
            | Err(AnalysisFailure::Semantic { diagnostics }) => diagnostics,
            _ => Vec::new(),
        };
        if !diagnostics.is_empty() {
            with_diagnostics += 1;
        }
        for limits in [
            AnalysisLimits::default(),
            AnalysisLimits {
                max_diagnostics: 1,
                ..AnalysisLimits::default()
            },
            AnalysisLimits {
                max_diagnostic_bytes: 300,
                ..AnalysisLimits::default()
            },
        ] {
            let rust = diagnostics_budget_reason(&diagnostics, source, limits).unwrap_or_default();
            let ours = vesper_budget(&diagnostics, source, limits);
            if ours.starts_with(DECLINED_PREFIX) {
                continue;
            }
            assert_eq!(ours, rust, "limits {limits:?}, source {source:.200}");
            compared += 1;
        }
    }
    eprintln!("compared {compared} real lists, {with_diagnostics} with diagnostics");
    assert!(
        with_diagnostics >= 100,
        "only {with_diagnostics} broken sources"
    );
}

fn collect(dir: &std::path::Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|e| e == "ves") {
            let text = std::fs::read_to_string(&path).unwrap();
            // The editor's source budget, so the corpus programs are the ones
            // the session can see.
            if text.len() <= AnalysisLimits::default().max_source_bytes {
                out.push(text);
            }
        }
    }
}

#[test]
fn source_blake3_matches_rust() {
    let mut sources: Vec<String> = SOURCES.iter().map(|s| s.to_string()).collect();
    sources.push(String::new());
    // Lengths around the block (64) and chunk (1,024) boundaries.
    for len in [1, 63, 64, 65, 1023, 1024, 1025, 2048, 4097, 100_000] {
        sources.push("a".repeat(len));
    }
    for dir in ["examples", "tests/fixtures"] {
        collect(std::path::Path::new(dir), &mut sources);
    }
    for source in &sources {
        let rust = blake3::hash(source.as_bytes()).to_hex().to_string();
        assert_eq!(
            blake3_entry().text(source.as_bytes()),
            rust,
            "source {source:.80}"
        );
    }
}

/// `ANALYSIS_BOUND_BYTES` of the package: the largest document whose
/// metadata and type-node budgets the session does not check.
const ANALYSIS_BOUND_BYTES: usize = 4096;

/// Item number `i` of a generated family, as source text.
type ItemSource = Box<dyn Fn(usize) -> String>;

/// Generated sources whose items repeat until the source is `target` bytes.
fn families(target: usize) -> Vec<(String, String)> {
    let items: Vec<(&str, ItemSource)> = vec![
        ("fns", Box::new(|i| format!("fn f{i}() -> i64 {{ {i} }}\n"))),
        (
            "structs",
            Box::new(|i| format!("struct S{i} {{ a: i64, b: i64, c: i64 }}\n")),
        ),
        (
            "enums",
            Box::new(|i| format!("enum E{i} {{ A, B(i64), C(i64, i64) }}\n")),
        ),
        (
            "generic-fns",
            Box::new(|i| format!("fn g{i}[T: copy](x: T) -> T {{ x }}\n")),
        ),
        (
            "impls",
            Box::new(|i| {
                format!(
                    "struct P{i} {{ v: i64 }}\nimpl P{i} {{ fn get(in self) -> i64 {{ self.v }} }}\n"
                )
            }),
        ),
        (
            "tuple-params",
            Box::new(|i| {
                format!(
                    "fn t{i}(a: (i64, (i64, i64)), b: [i64; 4]) -> (i64, i64) {{ (a.0, b[0]) }}\n"
                )
            }),
        ),
        (
            "option-results",
            Box::new(|i| {
                format!(
                    "fn o{i}(x: Option[Result[i64, i64]]) -> Option[Option[i64]] {{ Option::None }}\n"
                )
            }),
        ),
    ];
    let mut out: Vec<(String, String)> = items
        .into_iter()
        .map(|(name, item)| {
            let mut s = String::new();
            let mut i = 0;
            while s.len() < target {
                s.push_str(&item(i));
                i += 1;
            }
            (name.to_string(), s)
        })
        .collect();
    let mut lets = String::from("fn main() -> i64 {\n");
    let mut i = 0;
    while lets.len() < target {
        lets.push_str(&format!("    let x{i} = (1, (2, 3));\n"));
        i += 1;
    }
    lets.push_str("    0\n}\n");
    out.push(("lets".to_string(), lets));
    out
}

/// No source within the bound is refused for the metadata or type-node
/// budgets, at the editor limits: the claim `lsp_analysis_fits` rests on.
#[test]
fn analysis_bound_holds() {
    let mut sources: Vec<(String, String)> = Vec::new();
    let mut corpus = Vec::new();
    for dir in ["examples", "tests/fixtures"] {
        collect(std::path::Path::new(dir), &mut corpus);
    }
    sources.extend(corpus.into_iter().map(|s| ("corpus".to_string(), s)));
    for target in [200, 500, 1000, 2000, 3000, ANALYSIS_BOUND_BYTES - 100] {
        sources.extend(families(target));
    }
    let mut checked = 0;
    let mut passed = 0;
    for (name, source) in &sources {
        if source.len() > ANALYSIS_BOUND_BYTES {
            assert_eq!(fits_entry().word(source.as_bytes()), 0);
            continue;
        }
        assert_eq!(fits_entry().word(source.as_bytes()), 1, "{name}");
        checked += 1;
        match check_source(source, AnalysisLimits::default()) {
            Ok(_) => passed += 1,
            Err(AnalysisFailure::Resource { reason }) => assert!(
                !reason.contains("metadata byte budget") && !reason.contains("type node budget"),
                "{name} ({} bytes): {reason}",
                source.len()
            ),
            Err(_) => {}
        }
    }
    eprintln!("{checked} sources within the bound, {passed} analyzed");
    assert!(passed >= 100, "only {passed} sources were analyzed");
}
