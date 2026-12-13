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

// -------------------------------------------------- publishDiagnostics (2b)

/// The notification before its params, as `Envelope` writes it.
const PUBLISH_PREFIX: &str =
    r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":"#;
/// `Publication` flags of the package.
const PUBLICATION_RELATED: u64 = 1;
const PUBLICATION_HELP_DATA: u64 = 2;
/// The packed answers of `lsp_publish_params`.
const PUBLISH_DECLINED: char = 'D';
const PUBLISH_PARAMS: char = 'P';
/// The least number of documents of each kind the sweep must publish, so it
/// cannot shrink without notice.
const MIN_CHECKED: usize = 500;
const MIN_SEMANTIC: usize = 800;
/// The most documents on which the Vesper checker may differ from the Rust
/// one before the sweep fails: the checker lanes own them.
const MAX_CHECKER_DIFFERS: usize = 10;
/// The editor's document bound of the package.
const DOCUMENT_BOUND_BYTES: usize = 4096;

fn publish_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| session().entry("lsp_publish_params", optimize()))
}

/// What `lsp_publish_params` answers for a document: the params text, or
/// `None` when the session declines it.
fn vesper_publish(uri: &str, version: i64, text: &str, flags: u64) -> Option<String> {
    let mut input = Vec::new();
    input.extend_from_slice(&flags.to_le_bytes());
    input.extend_from_slice(&version.to_le_bytes());
    push_text(&mut input, uri);
    push_text(&mut input, text);
    let answer = publish_entry().text(&input);
    match answer.chars().next() {
        Some(PUBLISH_DECLINED) => None,
        Some(PUBLISH_PARAMS) => Some(answer[1..].to_string()),
        other => panic!("unexpected answer {other:?}"),
    }
}

/// A message body of the protocol.
fn message(value: serde_json::Value) -> Vec<u8> {
    value.to_string().into_bytes()
}

/// The bodies of the frames `bytes` holds.
fn frame_bodies(mut bytes: &[u8]) -> Vec<String> {
    let mut bodies = Vec::new();
    while !bytes.is_empty() {
        let text = std::str::from_utf8(bytes).unwrap();
        let (header, rest) = text.split_once("\r\n\r\n").expect("a frame header");
        let len: usize = header
            .strip_prefix("Content-Length: ")
            .expect("a length")
            .parse()
            .unwrap();
        bodies.push(rest[..len].to_string());
        bytes = &bytes[header.len() + 4 + len..];
    }
    bodies
}

/// The frames the Rust server writes for `didOpen` of a document, after an
/// `initialize` that negotiates the publication capabilities in `flags`.
fn rust_open(uri: &str, version: i64, text: &str, flags: u64) -> Vec<String> {
    use serde_json::json;
    let config = vesper::lsp::LensConfig {
        auditor: None,
        background: None,
        ..vesper::lsp::LensConfig::default()
    };
    let mut engine = vesper::lsp::Engine::new(config).unwrap();
    let publishes = json!({
        "relatedInformation": flags & PUBLICATION_RELATED != 0,
        "dataSupport": flags & PUBLICATION_HELP_DATA != 0,
    });
    let (_, _, error) = engine.frame(&message(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize",
        "params":{"capabilities":{"textDocument":{"publishDiagnostics":publishes}}}}),
    ));
    assert!(error.is_empty(), "{error}");
    engine.frame(&message(
        json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
    ));
    let (frames, _, error) = engine.frame(&message(json!({"jsonrpc":"2.0",
        "method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":uri,"version":version,"text":text}}})));
    assert!(error.is_empty(), "{error}");
    frame_bodies(&frames)
}

/// What the sweep saw of the documents the Rust server publishes for.
#[derive(Default)]
struct Publications {
    checked: usize,
    semantic: usize,
    with_related: usize,
    with_help: usize,
    declined: std::collections::BTreeMap<String, usize>,
    rust_refused: usize,
    /// Documents on which the Vesper checker's diagnostics are not the Rust
    /// checker's: the checker lanes' differences, not the session's.
    checker_differs: Vec<String>,
}

impl Publications {
    /// Compare the session's params for one document with the Rust frames.
    fn compare(&mut self, uri: &str, version: i64, text: &str, flags: u64) {
        let rust = rust_open(uri, version, text, flags);
        let ours = vesper_publish(uri, version, text, flags);
        let publish: Vec<&String> = rust
            .iter()
            .filter(|b| b.contains("textDocument/publishDiagnostics"))
            .collect();
        if publish.len() != 1 {
            self.rust_refused += 1;
            assert!(ours.is_none(), "answered a refused document {uri:?}");
            return;
        }
        let expected = publish[0];
        let status = serde_json::from_str::<serde_json::Value>(expected).unwrap()["params"]
            ["vesper"]["status"]
            .as_str()
            .unwrap()
            .to_string();
        match ours {
            None => *self.declined.entry(status).or_default() += 1,
            Some(params) => {
                let frame = format!("{PUBLISH_PREFIX}{params}}}");
                if frame != *expected {
                    // The same diagnostics in another rendering is the
                    // session's difference; other diagnostics are the
                    // checker's.
                    let diagnostics = |body: &str| {
                        serde_json::from_str::<serde_json::Value>(body).unwrap()["params"]
                            ["diagnostics"]
                            .clone()
                    };
                    let (ours, theirs) = (diagnostics(&frame), diagnostics(expected));
                    assert_ne!(
                        ours, theirs,
                        "flags {flags}, uri {uri:?}, source {text:?}\n{frame}\n{expected}"
                    );
                    self.checker_differs.push(format!("{text:.200}"));
                    return;
                }
                assert_eq!(rust.len(), 1, "extra frames for {uri:?}");
                match status.as_str() {
                    "checked" => self.checked += 1,
                    "semantic_error" => {
                        self.semantic += 1;
                        self.with_related += usize::from(expected.contains("relatedInformation"));
                        self.with_help += usize::from(expected.contains("\"help\""));
                    }
                    other => panic!("answered a {other} document {uri:?}"),
                }
            }
        }
    }
}

/// Documents of the corpus that fit the session's bound.
fn publish_corpus() -> Vec<String> {
    let mut sources = Vec::new();
    for dir in ["examples", "tests/fixtures"] {
        collect(std::path::Path::new(dir), &mut sources);
    }
    sources.retain(|s| s.len() <= DOCUMENT_BOUND_BYTES);
    sources.sort();
    sources
}

/// Documents with semantic errors: the checker's own rows with labels, help,
/// several diagnostics and multi-byte characters.
const SEMANTIC: [&str; 14] = [
    "fn main() -> i64 { missing }\n",
    "fn main() -> i64 { true }\n",
    "fn main() -> bool { 1 }\n",
    "fn f(x: i64) -> i64 { x }\nfn main() -> i64 { f(true) }\n",
    "fn main() -> i64 { let x: bool = 1; 0 }\n",
    "// 日本語 😀\nfn main() -> i64 { missing + other }\n",
    "fn main() -> i64 { let a = 1; let a = 2; a }\n",
    "struct S { a: i64 }\nfn main() -> i64 { S { b: 1 }.a }\n",
    "fn f() -> i64 { 1 }\nfn f() -> i64 { 2 }\nfn main() -> i64 { f() }\n",
    "fn main() -> i64 { let v = vec_of(1); v }\n",
    "enum E { A, B }\nfn main() -> i64 { match E::A { E::A => 1 } }\n",
    "fn take(sink s: String) {}\nfn main() { let s = String::new(); take(s); take(s); }\n",
    "fn main() -> i64 { let mut x = 1; let y = in x; x = 2; y }\n",
    "fn main() { f(); g(); h(); }\n",
];

/// Every flag combination the client negotiates.
const FLAG_SETS: [u64; 4] = [0, PUBLICATION_RELATED, PUBLICATION_HELP_DATA, 3];

/// A mutation of `source`: the token `from` replaced by `to` at a random
/// occurrence, or a line removed.
fn mutate(rng: &mut Lcg, source: &str, words: &[&str]) -> String {
    match rng.below(4) {
        0 => {
            let lines: Vec<&str> = source.lines().collect();
            if lines.len() < 2 {
                return source.to_string();
            }
            let skip = rng.below(lines.len());
            lines
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != skip)
                .map(|(_, l)| format!("{l}\n"))
                .collect()
        }
        _ => {
            let from = words[rng.below(words.len())];
            let to = words[rng.below(words.len())];
            let hits: Vec<usize> = source.match_indices(from).map(|(i, _)| i).collect();
            if hits.is_empty() {
                return source.to_string();
            }
            let at = hits[rng.below(hits.len())];
            format!("{}{to}{}", &source[..at], &source[at + from.len()..])
        }
    }
}

/// The session's params for every document it answers are the Rust
/// server's, byte for byte, and everything else is declined: the corpus, its
/// mutations and the hand-written semantic errors, over every negotiated
/// capability and URIs that need escaping.
#[test]
fn publish_diagnostics_matches_rust() {
    let corpus = publish_corpus();
    let mut documents: Vec<String> = SEMANTIC.iter().map(|s| s.to_string()).collect();
    documents.extend(SOURCES.iter().map(|s| s.to_string()));
    documents.extend(corpus.iter().cloned());
    let words = [
        "i64", "bool", "u64", "String", "true", "0", "1", "main", "x", "let", "fn", "return",
        "mut", "in", "(", ")", "{", "}", ";", ",", "+", "==", "->",
    ];
    let mut rng = Lcg(0x2b);
    let bases: Vec<String> = corpus
        .iter()
        .cloned()
        .chain(SEMANTIC.iter().map(|s| s.to_string()))
        .collect();
    for source in &bases {
        for _ in 0..4 {
            documents.push(mutate(&mut rng, source, &words));
        }
    }
    let uris = [
        "file:///work/a.ves",
        "file:///w k/ü\"x\\y.ves",
        "untitled:Untitled-1",
    ];
    let mut seen = Publications::default();
    for (n, text) in documents.iter().enumerate() {
        let flags = FLAG_SETS[n % FLAG_SETS.len()];
        let uri = uris[n % uris.len()];
        seen.compare(uri, 1 + (n as i64 % 7), text, flags);
    }
    // Every flag set over the hand-written errors.
    for text in SEMANTIC {
        for flags in FLAG_SETS {
            seen.compare("file:///work/b.ves", 3, text, flags);
        }
    }
    eprintln!(
        "published {} checked and {} semantic ({} with related, {} with help); declined {:?}; \
         refused by Rust {}; {} documents where the Vesper checker's diagnostics differ",
        seen.checked,
        seen.semantic,
        seen.with_related,
        seen.with_help,
        seen.declined,
        seen.rust_refused,
        seen.checker_differs.len()
    );
    for source in seen.checker_differs.iter().take(5) {
        eprintln!("checker differs: {source:?}");
    }
    assert!(seen.checked >= MIN_CHECKED, "only {} checked", seen.checked);
    assert!(
        seen.semantic >= MIN_SEMANTIC,
        "only {} semantic",
        seen.semantic
    );
    assert!(seen.with_related > 0 && seen.with_help > 0);
    assert!(
        seen.checker_differs.len() <= MAX_CHECKER_DIFFERS,
        "{} documents where the checker differs",
        seen.checker_differs.len()
    );
}

/// The constants `publish.ves` mirrors from Rust.
#[test]
fn publish_constants_match_rust() {
    let limits = AnalysisLimits::default();
    assert_eq!(limits.max_diagnostics, 64);
    assert_eq!(limits.max_diagnostic_bytes, 65_536);
    assert_eq!(size_of::<Diagnostic>(), 112);
    assert_eq!(size_of::<DiagnosticLabel>(), 40);
    let diagnostics = vesper_diagnostics::Limits::default();
    let span = diagnostics.span;
    assert_eq!(
        [
            span.max_source_bytes,
            span.max_lines,
            span.max_metadata_bytes,
            span.max_work,
            span.max_edits,
            span.max_output_bytes,
            span.max_diagnostics,
            span.max_labels,
            span.max_fixes,
            span.max_text_bytes,
            diagnostics.max_name_bytes,
        ],
        [
            131072, 32769, 1048576, 67108864, 0, 262144, 256, 1024, 0, 131072, 4096
        ]
    );
    assert_eq!(size_of::<vesper_span::DiagnosticData>(), 128);
    assert_eq!(size_of::<vesper_span::Label>(), 48);
    assert_eq!(size_of::<serde_json::Value>(), 32);
}

// ------------------------------------------------------ requests (4 to 8)

/// The packed answers of `lsp_request_run`.
const REQUEST_DECLINED: char = 'D';
const REQUEST_RESULT: char = 'R';
const REQUEST_ERROR: char = 'E';
/// The id every request of the sweep carries.
const REQUEST_ID: u64 = 2;

fn request_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| session().entry("lsp_request_run", optimize()))
}

/// An open document of a request sweep.
struct Open<'a> {
    uri: &'a str,
    version: i64,
    text: &'a str,
}

/// How a request ended on one side.
#[derive(Debug, PartialEq)]
enum Reply {
    Result(String),
    Error(String),
    Declined,
}

/// The `Reply` of the Rust server to `method` with `params`, after
/// `initialize` with the client `capabilities` and `didOpen` of `docs`.
fn rust_request(
    capabilities: serde_json::Value,
    docs: &[Open],
    method: &str,
    params: serde_json::Value,
) -> Reply {
    rust_session(capabilities, docs, &[(method, params)]).remove(0)
}

/// The `Reply` to each request of `requests`, in order, of one Rust server
/// session after `initialize` with the client `capabilities` and `didOpen` of
/// `docs`.
fn rust_session(
    capabilities: serde_json::Value,
    docs: &[Open],
    requests: &[(&str, serde_json::Value)],
) -> Vec<Reply> {
    use serde_json::json;
    let config = vesper::lsp::LensConfig {
        auditor: None,
        background: None,
        ..vesper::lsp::LensConfig::default()
    };
    let mut engine = vesper::lsp::Engine::new(config).unwrap();
    let (_, _, error) = engine.frame(&message(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":capabilities}}),
    ));
    assert!(error.is_empty(), "{error}");
    engine.frame(&message(
        json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
    ));
    for d in docs {
        let (_, _, error) = engine.frame(&message(json!({"jsonrpc":"2.0",
            "method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":d.uri,"version":d.version,"text":d.text}}})));
        assert!(error.is_empty(), "{error}");
    }
    let mut replies = Vec::new();
    for (method, params) in requests {
        let (frames, _, error) = engine.frame(&message(
            json!({"jsonrpc":"2.0","id":REQUEST_ID,"method":method,"params":params}),
        ));
        assert!(error.is_empty(), "{error}");
        let answers: Vec<String> = frame_bodies(&frames)
            .into_iter()
            .filter(|b| {
                serde_json::from_str::<serde_json::Value>(b).unwrap()["id"] == json!(REQUEST_ID)
            })
            .collect();
        if answers.is_empty() {
            // A proof job runs off the request path: no answer yet, and the
            // session is not compared further.
            replies.push(Reply::Declined);
            break;
        }
        assert_eq!(answers.len(), 1, "{method}: {answers:?}");
        let body = &answers[0];
        let value: serde_json::Value = serde_json::from_str(body).unwrap();
        replies.push(if value.get("error").is_some() {
            Reply::Error(body.clone())
        } else {
            Reply::Result(body.clone())
        });
    }
    replies
}

/// The `Reply` of `lsp_request_run`, written as the frame body the loop
/// would write for it.
fn vesper_request(flags: u64, docs: &[Open], method: &str, params: serde_json::Value) -> Reply {
    vesper_request_in(flags, docs, &[], method, params).0
}

/// `vesper_request` over the proof `ledger` the session recorded so far, and
/// the record the request added to it (empty when it added none).
fn vesper_request_in(
    flags: u64,
    docs: &[Open],
    ledger: &[u8],
    method: &str,
    params: serde_json::Value,
) -> (Reply, Vec<u8>) {
    use serde_json::json;
    let mut table = Vec::new();
    push_word(&mut table, docs.len());
    for d in docs {
        push_text(&mut table, d.uri);
        table.extend_from_slice(&d.version.to_le_bytes());
        push_text(&mut table, d.text);
    }
    let request =
        json!({"jsonrpc":"2.0","id":REQUEST_ID,"method":method,"params":params}).to_string();
    let mut input = Vec::new();
    input.extend_from_slice(&flags.to_le_bytes());
    push_word(&mut input, table.len());
    push_word(&mut input, ledger.len());
    input.extend_from_slice(&table);
    input.extend_from_slice(ledger);
    input.extend_from_slice(request.as_bytes());
    let words = request_entry().words(&input);
    let len = words[0] as usize;
    let mut answer = Vec::with_capacity(len + 8);
    for w in &words[1..] {
        answer.extend_from_slice(&w.to_le_bytes());
    }
    answer.truncate(len);
    let tag = answer.first().map(|b| *b as char);
    if tag == Some(REQUEST_DECLINED) {
        return (Reply::Declined, Vec::new());
    }
    let record_len = u64::from_le_bytes(answer[1..9].try_into().unwrap()) as usize;
    let record = answer[9..9 + record_len].to_vec();
    let rest = String::from_utf8_lossy(&answer[9 + record_len..]).into_owned();
    let reply = match tag {
        Some(REQUEST_RESULT) => Reply::Result(format!(
            r#"{{"jsonrpc":"2.0","id":{REQUEST_ID},"result":{rest}}}"#
        )),
        Some(REQUEST_ERROR) => Reply::Error(format!(
            r#"{{"jsonrpc":"2.0","id":{REQUEST_ID},"error":{rest}}}"#
        )),
        other => panic!("unexpected answer {other:?}"),
    };
    (reply, record)
}

#[test]
fn structural_query_errors_match_rust() {
    use serde_json::json;
    const METHOD: &str = "vesper/signatureSearch";
    const OVER_LIMIT: usize = 65;
    const QUERY_BYTES: usize = 32_768;
    const QUERY_NODES: usize = 8192;
    const OVER_NAME_LIMIT: usize = 257;
    let overhead = serde_json::to_vec_pretty(&json!({"x":""})).unwrap().len();
    let fill = QUERY_BYTES - overhead;
    for query in [
        json!({"x":"a".repeat(QUERY_BYTES)}),
        json!({"x":"a".repeat(fill + 1)}),
        json!({"x":"a".repeat(fill)}),
        json!({"x":"a".repeat(fill - 1)}),
        json!({"x":vec![false; QUERY_NODES]}),
        json!({}),
        json!({"parameters":[]}),
        json!({"parameters":[],"result":{"Tuple":[]}}),
        json!({"parameters":[],"result":{"Tuple":[]},"result_max_mode":"Linear"}),
        json!({"parameters":null}),
        json!({"parameters":42}),
        json!({"parameters":false}),
        json!({"parameters":"a"}),
        json!({"parameters":{}}),
        json!({"effect_ceiling":{"instances":42}}),
        json!({"parameters":[{"mode":42}]}),
        json!({"parameters":[{"pass":null}]}),
        json!({"result_max_mode":null}),
        json!({"effect_ceiling":{}}),
        json!({"effect_ceiling":{"instances":null}}),
        json!({"parameters":[],"result":{"Tuple":[]},"result_max_mode":"Other","effect_ceiling":{"instances":[]}}),
        json!({"parameters":[],"result":"Infer","result_max_mode":"Copy","effect_ceiling":{"instances":[]}}),
        json!({"parameters":[],"result":{"IntLiteral":-1},"result_max_mode":"Copy","effect_ceiling":{"instances":[]}}),
        json!({"parameters":[],"result":{"Row":{"instances":[]}},"result_max_mode":"Copy","effect_ceiling":{"instances":[]}}),
        json!({"parameters":[],"result":{"Named":["x".repeat(OVER_NAME_LIMIT),[]]},"result_max_mode":"Copy","effect_ceiling":{"instances":[]}}),
        json!({"z":true, "a":false}),
        json!({"parameters":[null]}),
        json!({"parameters":[{}]}),
        json!({"parameters":[{"pass":"In"}]}),
        json!({"parameters":[{"pass":"In","mode":"Copy"}]}),
        json!({"parameters":[{"pass":"In","mode":"Copy","ty":{"Tuple":[]}}]}),
        json!({"parameters":[{"mode":"Other","pass":"Other"}]}),
        json!({"parameters":[{"pass":"Other"}]}),
        json!({"parameters":[{"selector":null}]}),
        json!({"parameters":[{"selector":{}}]}),
        json!({"parameters":[{"selector":{"kind":"Other"}}]}),
        json!({"parameters":[{"selector":{"kind":"Paths"}}]}),
        json!({"parameters":[{"selector":{"kind":"Paths","paths":null}}]}),
        json!({"parameters":[{"selector":{"kind":"All","paths":[]}}]}),
        json!({"parameters":[{"extra":0}]}),
        json!({"parameters":[{"ty":{"Named":["List",[false]]}}]}),
        json!({"parameters":vec![json!({}); OVER_LIMIT]}),
        json!({"result":{}}),
        json!({"result":{"Tuple":[],"Named":[]}}),
        json!({"result":{"Tuple":["Infer",{"Unknown":null}]}}),
        json!({"result":{"Function":{"params":[["In",42]]}}}),
        json!({"result":{"Function":{"effects":{"bad":null}}}}),
        json!({"result":{"Row":{"instances":[{"unexpected":1}]}}}),
        json!({"effect_ceiling":false}),
        json!({"effect_ceiling":{"instances":vec![json!({}); OVER_LIMIT]}}),
        json!({"effect_ceiling":{"instances":[{"args":[{"bad'\"λ":true}]}]}}),
    ] {
        let params = json!({"uri":false, "query":query});
        let expected = rust_request(json!({}), &[], METHOD, params.clone());
        assert!(matches!(expected, Reply::Error(_)));
        assert_eq!(
            vesper_request(0, &[], METHOD, params.clone()),
            expected,
            "{params}"
        );
    }
}

#[test]
fn nested_signature_contracts_match_rust() {
    use serde_json::json;
    const METHOD: &str = "vesper/signatureSearch";
    const TOO_LONG: usize = 257;
    const TOO_MANY: usize = 65;
    let empty = json!({"instances":[]});
    let unit = json!({"Tuple":[]});
    let row = json!({"Row":empty});
    let effect = json!({"name":"Log","args":[{"Tuple":["Infer"]}]});
    let arrow = json!({"Function":{"params":[["In",row]],"result":"Infer",
        "effects":{"instances":[effect]},"mode":"Affine"}});
    let base =
        json!({"parameters":[],"result":unit,"result_max_mode":"Linear","effect_ceiling":empty});
    let mut cases = Vec::new();
    for result in [
        json!({"Named":[]}),
        json!({"Named":null}),
        json!({"Named":["T"]}),
        json!({"Named":[false, []]}),
        json!({"Named":["N",null]}),
        json!({"Named":["N",[],0]}),
        json!({"Tuple":{}}),
        json!({"IntLiteral":false}),
        json!({"Tuple":["Infer",row,{"IntLiteral":123}]}),
        json!({"Named":["N",[{"Named":["a".repeat(TOO_LONG),[]]}]]}),
        json!({"Named":["Box",[{"Tuple":["Infer"]}]]}),
        json!({"Row":{"instances":[effect]}}),
        json!({"Row":{"instances":[],"tail":""}}),
        json!({"Function":{}}),
        json!({"Function":{"params":[]}}),
        json!({"Function":{"params":[],"result":unit}}),
        json!({"Function":{"params":[],"result":unit,"effects":empty}}),
        json!({"Function":{"mode":"Unknown","effects":{"instances":[{}]}}}),
        json!({"Function":{"mode":"Other","params":false}}),
        json!({"Function":{"params":[false]}}),
        json!({"Function":{"params":[[]]}}),
        json!({"Function":{"params":[["In"]]}}),
        json!({"Function":{"params":[["Other",unit]]}}),
        json!({"Function":{"params":[["In",unit,3]]}}),
        json!({"Function":{"params":vec![json!(["In",unit]); TOO_MANY],"result":unit,"effects":empty,"mode":"Copy"}}),
        arrow.clone(),
    ] {
        let mut query = base.clone();
        query["result"] = result;
        cases.push(query);
    }
    for ceiling in [
        json!({"tail":true}),
        json!({"tail":"e"}),
        json!({"instances":[{}]}),
        json!({"instances":[{"name":"Log"}]}),
        json!({"instances":[{"name":false,"label":0,"args":null}]}),
        json!({"instances":[{"name":false,"label":0,"args":[]}]}),
        json!({"instances":[{"name":false,"args":[]}]}),
        json!({"instances":[{"name":"","args":[]}]}),
        json!({"instances":[{"name":"Log","label":"","args":[]}]}),
        json!({"instances":[{"name":"Log","args":vec![unit.clone(); TOO_MANY]}]}),
        json!({"instances":[effect]}),
        json!({"instances":[effect],"tail":"e"}),
    ] {
        let mut query = base.clone();
        query["effect_ceiling"] = ceiling;
        cases.push(query);
    }
    for selector in [
        json!(false),
        json!({"kind":42}),
        json!({"paths":3}),
        json!({"kind":"Other","paths":[]}),
        json!({"kind":"All","paths":true}),
        json!({"kind":"Paths","paths":[false]}),
        json!({"kind":"Paths","paths":[["a",42]]}),
        json!({"kind":"Paths","paths":[[null]]}),
        json!({"kind":"Paths","paths":[[]]}),
        json!({"kind":"All"}),
        json!({"kind":"Paths","paths":[["x"]]}),
    ] {
        cases.push(
            json!({"parameters":[{"pass":"In","ty":arrow,"selector":selector,"mode":"Copy"}],
            "result":row,"result_max_mode":"Linear","effect_ceiling":{"instances":[effect]}}),
        );
    }
    cases.push(json!({"parameters":[{"ty":"Infer","pass":"Sink","mode":"Linear","selector":{"kind":"All"}}],"result":row,"result_max_mode":"Bad","effect_ceiling":empty}));
    cases.push(json!({"parameters":[{"ty":"Infer"}],"effect_ceiling":{"instances":[effect]}}));
    for query in cases {
        let params = json!({"uri":false,"query":query});
        let expected = rust_request(json!({}), &[], METHOD, params.clone());
        assert!(matches!(expected, Reply::Error(_)));
        assert_eq!(
            vesper_request(0, &[], METHOD, params.clone()),
            expected,
            "{params}"
        );
    }
}

#[test]
fn signature_variant_representations_match_rust() {
    use serde_json::json;
    const METHOD: &str = "vesper/signatureSearch";
    let unit = json!({"Tuple":[]});
    let base = json!({"parameters":[],"result":unit,"result_max_mode":"Copy","effect_ceiling":{"instances":[]}});
    let mut queries = Vec::new();
    for selector in [
        json!([]),
        json!(["All"]),
        json!(["All", null]),
        json!(["All", []]),
        json!(["All", null, 2]),
        json!(["Paths"]),
        json!(["Paths", []]),
        json!(["Paths", [["x"]]]),
        json!(["Paths", [["x"]], 3]),
        json!(["Paths", false]),
        json!(["Other"]),
        json!([null]),
        json!([1]),
        json!([{"All":null},null]),
        json!({"kind":"All","other":3}),
        json!({"kind":"Paths","paths":[],"other":"x"}),
        json!({"other":3}),
        json!({"kind":{"Paths":null},"paths":[]}),
        json!({"kind":{"All":null}}),
        json!({"kind":"Other","abc":2}),
        json!({"kind":"Other","xxx":2}),
        json!({"kind":"Paths","paths":false,"foo":2}),
        json!({"kind":"Paths","paths":false,"zzz":2}),
        json!({"kind":"All","paths":null}),
        json!({"kind":{},"paths":3}),
        json!({"kind":{"All":true}}),
        json!({"kind":{"Other":null}}),
        json!({"kind":"All","a":"a","b":false}),
    ] {
        let mut query = base.clone();
        query["parameters"] =
            json!([{"pass":{"In":null},"ty":unit,"mode":{"Copy":null},"selector":selector}]);
        queries.push(query);
    }
    for mode in [
        json!({}),
        json!({"Copy":null}),
        json!({"Copy":"aaa"}),
        json!({"Copy":[]}),
        json!({"Copy":5,"Other":true}),
        json!({"Other":12}),
        json!(u64::MAX),
        json!(i64::MIN),
        json!({"Copy":"\0\n\r\t\u{3}\u{8}\u{c}\u{7f}\\\""}),
    ] {
        let mut query = base.clone();
        query["result_max_mode"] = mode;
        queries.push(query);
    }
    for value in [json!(u64::MAX), json!(i64::MIN)] {
        let mut query = base.clone();
        query["result"] = json!({"IntLiteral":value});
        queries.push(query);
    }
    for query in queries {
        let params = json!({"query":query});
        let expected = rust_request(json!({}), &[], METHOD, params.clone());
        let actual = vesper_request(0, &[], METHOD, params.clone());
        assert_eq!(actual, expected, "{params}");
    }
}

#[test]
fn checked_signature_matches_equal_rust() {
    use serde_json::json;
    const METHOD: &str = "vesper/signatureSearch";
    let docs = [
        Open {
            uri: "file:///a.ves",
            version: 1,
            text: "fn zero() -> u64 { 0 } fn another() -> u64 { 1 } fn other() -> bool { false }",
        },
        Open {
            uri: "file:///b.ves",
            version: 2,
            text: "fn echo(x: u64) -> u64 { x } fn fallible() -> u64 eff [Fail[bool]] { 3 }",
        },
    ];
    let mut query = json!({"parameters": [], "result": {"Named":["u64",[]]},
        "result_max_mode":"Copy", "effect_ceiling":{"instances":[],"tail":null}});
    let mut cases = vec![
        json!({"query":query}),
        json!({"query":query,"uri":docs[0].uri}),
    ];
    const OVER_ITEM_LIMIT: usize = 257;
    let arrow = json!({"Function":{"params":[["In",{"Named":["u64",[]]}]],
        "result":{"Named":["Unit",[]]},"effects":{"instances":[],"tail":null},"mode":"Copy"}});
    let mut returning = query.clone();
    returning["result"] = arrow.clone();
    cases.push(json!({"query":returning}));
    returning["result"]["Function"]["effects"]["tail"] = json!("r");
    let effectful_arrow = json!({"query":returning});
    let expected = rust_request(json!({}), &docs, METHOD, effectful_arrow.clone());
    assert!(matches!(expected, Reply::Error(_)), "{expected:?}");
    assert_eq!(vesper_request(0, &docs, METHOD, effectful_arrow), expected);
    let mut accepting = query.clone();
    accepting["parameters"] =
        json!([{"ty":arrow,"mode":"Copy","pass":"In","selector":{"kind":"All"}}]);
    cases.push(json!({"query":accepting}));
    const ABOVE_REPORT_LIMIT: usize = 33;
    let functions: String = (0..ABOVE_REPORT_LIMIT)
        .map(|i| format!("fn f{i}() -> u64 {{ {i} }}"))
        .collect();
    const EMPTY_STRUCT_LIMIT: usize = 128;
    let types: String = (0..EMPTY_STRUCT_LIMIT)
        .map(|i| format!("struct D{i}{{}}"))
        .collect();
    for text in ["", functions.as_str(), types.as_str()] {
        let checked = [Open {
            uri: "file:///checked.ves",
            version: 1,
            text,
        }];
        let params = json!({"query":query});
        let expected = rust_request(json!({}), &checked, METHOD, params.clone());
        assert!(matches!(expected, Reply::Result(_)), "{expected:?}");
        assert_eq!(vesper_request(0, &checked, METHOD, params), expected);
    }
    let excess_members = format!("{types}struct Extra{{}}");
    let declarations = [Open {
        uri: "file:///members.ves",
        version: 1,
        text: &excess_members,
    }];
    let params = json!({"query":query});
    let error = rust_request(json!({}), &declarations, METHOD, params.clone());
    assert!(matches!(error, Reply::Error(_)), "{error:?}");
    assert_eq!(vesper_request(0, &declarations, METHOD, params), error);
    let metadata: String = (0..OVER_ITEM_LIMIT)
        .map(|i| format!("struct D{i}{{}}"))
        .collect();
    let oversized = [Open {
        uri: "opaque:metadata",
        version: 1,
        text: &metadata,
    }];
    let params = json!({"query":query});
    let error = rust_request(json!({}), &oversized, METHOD, params.clone());
    assert!(matches!(error, Reply::Error(_)), "{error:?}");
    assert_eq!(vesper_request(0, &oversized, METHOD, params), error);
    query["result_max_mode"] = json!("Linear");
    cases.push(json!({"query":query}));
    let mut effectful = query.clone();
    effectful["result_max_mode"] = json!("Copy");
    let instance = json!({"label":null,"name":"Fail","args":[{"Named":["bool",[]]}]});
    effectful["effect_ceiling"]["instances"] = json!([instance, instance]);
    cases.push(json!({"query":effectful}));
    effectful["effect_ceiling"]["tail"] = json!("e");
    let open = json!({"query":effectful,"uri":false});
    let error = rust_request(json!({}), &docs, METHOD, open.clone());
    assert!(matches!(error, Reply::Error(_)));
    assert_eq!(vesper_request(0, &docs, METHOD, open), error);
    query["parameters"] =
        json!([{"ty":{"Named":["u64",[]]},"mode":"Copy","pass":"In","selector":{"kind":"All"}}]);
    cases.push(json!({"query":query,"uri":docs[1].uri}));
    let mut output = query.clone();
    output["parameters"][0]["pass"] = json!("Out");
    cases.push(json!({"query":output}));
    let mut projected = query.clone();
    projected["parameters"][0]["selector"] = json!({"kind":"Paths","paths":[["a","b"],["c"]]});
    cases.push(json!({"query":projected}));
    const TOO_MANY_SEGMENTS: usize = 33;
    const TOO_MANY_PATHS: usize = 65;
    const TOO_MANY_NAME_BYTES: usize = 130;
    for paths in [
        json!([]),
        json!([[]]),
        json!([["a"], [""]]),
        json!([vec!["a"; TOO_MANY_SEGMENTS]]),
        json!(vec![["a"]; TOO_MANY_PATHS]),
        json!([["a".repeat(TOO_MANY_NAME_BYTES)]]),
    ] {
        projected["parameters"][0]["selector"]["paths"] = paths;
        let params = json!({"query":projected, "uri":false});
        let expected = rust_request(json!({}), &docs, METHOD, params.clone());
        assert!(matches!(expected, Reply::Error(_)));
        assert_eq!(
            vesper_request(0, &docs, METHOD, params.clone()),
            expected,
            "{params}"
        );
    }
    query["parameters"][0]["mode"] = json!("Affine");
    cases.push(json!({"query":query}));
    query["result"] = json!({"Tuple":[{"Named":["ChunkSeq",[{"Named":["bool",[]]}]]}]});
    cases.push(json!({"query":query}));
    for params in cases {
        let expected = rust_request(json!({}), &docs, METHOD, params.clone());
        assert!(matches!(expected, Reply::Result(_)), "{expected:?}");
        assert_eq!(
            vesper_request(0, &docs, METHOD, params.clone()),
            expected,
            "{params}"
        );
    }
}

#[test]
fn signature_unavailable_snapshots_match_rust() {
    use serde_json::json;
    const METHOD: &str = "vesper/signatureSearch";
    const ABOVE_EDITOR_COUNT: usize = 65;
    const ABOVE_IDENTIFIER_BYTES: usize = 257;
    const ABOVE_PREFLIGHT_DEPTH: usize = 96;
    const ABOVE_PARSE_DEPTH: usize = 24;
    const NEEDS_RAISED_DEPTH: usize = 14;
    let params = json!({"query":{"parameters": [], "result": {"Named":["u64",[]]},
        "result_max_mode":"Copy", "effect_ceiling":{"instances":[],"tail":null}}});
    let nested = |n| format!("fn f() -> u64 {{ {}0{} }}", "(".repeat(n), ")".repeat(n));
    for (text, reason) in [
        ("fn f() -> u64 {".into(), "parse failed"),
        ("fn f(){ let a = ; let b = ; }".into(), "parse failed"),
        ("fn f(){ ` }".into(), "parse failed"),
        ("/* unterminated".into(), "parse failed"),
        ("fn f( { ` ".into(), "parse failed"),
        (
            format!("fn {}() {{}}", "x".repeat(ABOVE_IDENTIFIER_BYTES)),
            "analysis identifier byte budget exceeded",
        ),
        (
            nested(ABOVE_PREFLIGHT_DEPTH),
            "source nesting limit exceeded",
        ),
        (nested(ABOVE_PARSE_DEPTH), "analysis parser limits exceeded"),
        (
            "`".repeat(ABOVE_EDITOR_COUNT),
            "analysis lexical limits exceeded",
        ),
        (
            "} ".repeat(ABOVE_EDITOR_COUNT),
            "analysis parser limits exceeded",
        ),
        (
            format!("fn f(){{ {} }}", " x;".repeat(ABOVE_EDITOR_COUNT)),
            "analysis diagnostic count exceeded",
        ),
        (nested(NEEDS_RAISED_DEPTH), ""),
    ] {
        let docs = [Open {
            uri: "file:///snapshot.ves",
            version: 7,
            text: &text,
        }];
        let expected = rust_request(json!({}), &docs, METHOD, params.clone());
        match &expected {
            Reply::Result(_) => assert!(reason.is_empty(), "{text}: {expected:?}"),
            Reply::Error(body) => assert!(
                !reason.is_empty() && body.contains(reason),
                "{text}: {expected:?}"
            ),
            Reply::Declined => panic!("Rust declined {text}"),
        }
        assert_eq!(
            vesper_request(0, &docs, METHOD, params.clone()),
            expected,
            "{text}"
        );
    }
}

#[test]
fn signature_snapshot_precedence_matches_rust() {
    use serde_json::json;
    const METHOD: &str = "vesper/signatureSearch";
    const PUBLICATION_BOUND: usize = 4096;
    const ABOVE_MEMBER_LIMIT: usize = 129;
    let params = json!({"query":{"parameters": [], "result": {"Named":["u64",[]]},
        "result_max_mode":"Copy", "effect_ceiling":{"instances":[],"tail":null}}});
    let padded = format!("{}fn large() -> u64 {{ 4 }}", " ".repeat(PUBLICATION_BOUND));
    let large = [Open {
        uri: "file:///large.ves",
        version: 1,
        text: &padded,
    }];
    let expected = rust_request(json!({}), &large, METHOD, params.clone());
    assert!(matches!(expected, Reply::Result(_)), "{expected:?}");
    assert_eq!(vesper_request(0, &large, METHOD, params.clone()), expected);
    let types: String = (0..ABOVE_MEMBER_LIMIT)
        .map(|i| format!("struct D{i}{{}}"))
        .collect();
    let docs = [
        Open {
            uri: "file:///a.ves",
            version: 1,
            text: &types,
        },
        Open {
            uri: "file:///b.ves",
            version: 2,
            text: "fn bad() -> bool { 1 }",
        },
    ];
    let error = rust_request(json!({}), &docs, METHOD, params.clone());
    assert!(matches!(error, Reply::Error(_)), "{error:?}");
    assert_eq!(vesper_request(0, &docs, METHOD, params), error);
}

#[test]
fn signature_projection_coverage_matches_rust() {
    use serde_json::json;
    const METHOD: &str = "vesper/signatureSearch";
    let docs = [Open {
        uri: "file:///projections.ves",
        version: 1,
        text: "copy struct Pair { left: u64, right: u64 }
              fn left(in p.{left}: Pair) -> u64 { p.left }
              fn right(in p.{right}: Pair) -> u64 { p.right }
              fn both(in p.{right, left}: Pair) -> u64 { wrapping_add(p.left,p.right) }
              fn either(in p: Pair) -> u64 { p.left }
              fn keep[T](sink x: T) -> T { x }
              fn succeed[T: mod copy](in x: T) -> Option[T] { Some(x) }
              fn two(in p.{left}: Pair, in q.{right}: Pair) -> u64 { wrapping_add(p.left, q.right) }",
    }];
    let arrow = "fn apply[e: eff](sink f: fn(u64) -> u64 eff [e], x: u64) -> u64 eff [e] { f(x) }";
    let combined = format!("{}\n{arrow}", docs[0].text);
    // A generic callback is individually searchable. Putting it in the
    // constructor-inference buffer trips the editor tuple-growth guard.
    for (text, checked) in [(arrow, true), (combined.as_str(), false)] {
        let snapshot = [Open {
            uri: docs[0].uri,
            version: 1,
            text,
        }];
        let params = json!({"query":{"parameters":[],"result":{"Tuple":[]},
            "result_max_mode":"Copy","effect_ceiling":{"instances":[]}}});
        let expected = rust_request(json!({}), &snapshot, METHOD, params.clone());
        if checked {
            assert!(matches!(expected, Reply::Result(_)), "{expected:?}");
        } else {
            assert!(
                matches!(&expected, Reply::Error(e) if e.contains("uncertain tuple inference")),
                "{expected:?}"
            );
        }
        assert_eq!(
            vesper_request(0, &snapshot, METHOD, params),
            expected,
            "{text}"
        );
    }
    let all = json!({"kind":"All"});
    let left = json!({"kind":"Paths","paths":[["left"]]});
    let right = json!({"kind":"Paths","paths":[["right"]]});
    let both = json!({"kind":"Paths","paths":[["left"],["right"]]});
    for selectors in [
        vec![all.clone()],
        vec![left.clone()],
        vec![right.clone()],
        vec![both.clone()],
        vec![json!({"kind":"Paths","paths":[["left","child"]]})],
        vec![json!({"kind":"Paths","paths":[["lef"]]})],
        vec![json!({"kind":"Paths","paths":[["left"],["left"]]})],
        vec![left.clone(), right.clone()],
        vec![right, left],
        vec![all, both],
    ] {
        let parameters: Vec<_> = selectors.into_iter().map(|selector|
            json!({"ty":{"Named":["Pair",[]]},"mode":"Copy","pass":"In","selector":selector})).collect();
        let params = json!({"query":{"parameters":parameters,"result":{"Named":["u64",[]]},
            "result_max_mode":"Copy","effect_ceiling":{"instances":[]}}});
        let expected = rust_request(json!({}), &docs, METHOD, params.clone());
        assert!(matches!(expected, Reply::Result(_)), "{expected:?}");
        assert_eq!(
            vesper_request(0, &docs, METHOD, params.clone()),
            expected,
            "{params}"
        );
    }
}

#[test]
fn checked_signature_arrows_and_sums_match_rust() {
    use serde_json::json;
    const METHOD: &str = "vesper/signatureSearch";
    // Build the search contract from the checked Rust document, so this
    // tests actual matches and not just equal empty responses.
    for text in [
        "fn id(sink f: fn(u64) -> u64) -> fn(u64) -> u64 { f }",
        "fn apply(f: fn(u64) -> u64, x: u64) -> u64 { f(x) }",
        "fn echo(x: Option[u64]) -> Option[u64] { x }",
        "fn echo(x: Result[u64,u64]) -> Result[u64,u64] { x }",
        "fn echo(sink x: String) -> String { x }",
        "fn echo(sink f: fn(Unit) -> Unit) -> fn(Unit) -> Unit { f }",
        "fn echo(sink x: Option[String]) -> Option[String] { x }",
        "fn echo(sink x: Result[u64,String]) -> Result[u64,String] { x }",
        // Applied modes follow the actual fields. Tag does not store T.
        "copy struct Cell[T] { value: T } fn echo(x: Cell[u64]) -> Cell[u64] { x }",
        "copy struct Cell[T] { value: T } fn echo(sink x: Cell[String]) -> Cell[String] { x }",
        "copy struct Tag[T] { n: u64 } fn echo(x: Tag[String]) -> Tag[String] { x }",
        "copy struct Record[A, B] { first: A, second: B } fn echo(sink x: Record[u64, String]) -> Record[u64, String] { x }",
        "copy struct Cell[T] { value: T } fn echo(sink x: Cell[Cell[String]]) -> Cell[Cell[String]] { x }",
        "copy enum Choice[T] { Present(T), Missing } fn echo(sink x: Choice[String]) -> Choice[String] { x }",
        "affine struct Cell[T] { value: T } fn echo(sink x: Cell[u64]) -> Cell[u64] { x }",
        "copy struct Cell[T] { value: T } fn bare[T](sink x: Cell[T]) -> Cell[T] { x } fn echo(x: u64) -> u64 { x }",
        "fn echo(sink x: fn(u64) -> u64) -> fn(u64) -> u64 { x }",
        "fn echo(sink x: fn(inout u64) -> Unit) -> fn(inout u64) -> Unit { x }",
        "fn echo(in x: Str) -> u64 { 0 }",
        "fn echo(x: u64) -> u64 eff [Fail[Unit]] { x }",
        "fn echo(x: u64) -> u64 eff [a: Fail[u64], b: Fail[Unit]] { x }",
        "fn echo(x: u64) -> u64 eff [Fail[Option[String]]] { x }",
        "fn echo(x: u64) -> u64 eff [Fail[fn(u64) -> Unit]] { x }",
        "effect Log { fn log(x: u64) -> u64; } fn echo(x: u64) -> u64 eff [a: Log] { x }",
        "fn apply(f: fn(u64) -> u64, x: u64) -> u64 { f(x) } fn accepts(f: fn(u64) -> u64 eff [Fail[u64]]) -> u64 { 0 } fn fail[T](x: T) -> u64 eff [Fail[T]] { 0 }",
    ] {
        let snapshot = check_source(text, AnalysisLimits::default()).unwrap();
        let document =
            vesper::tooling::doc::document_checked(&snapshot, vesper_doc::Limits::default())
                .unwrap();
        let f = document
            .functions
            .iter()
            .find(|f| matches!(f.name.as_str(), "apply" | "id" | "echo"))
            .unwrap();
        let parameters: Vec<_> = f
            .parameters
            .iter()
            .map(|p| json!({"ty":p.ty,"pass":p.pass,"mode":p.mode,"selector":p.selector}))
            .collect();
        let query = json!({"parameters":parameters, "result":f.result, "result_max_mode":f.result_mode,"effect_ceiling":f.effects});
        let mut different = query.clone();
        different["parameters"][0]["ty"] = json!({"Named":["bool",[]]});
        let docs = [Open {
            uri: "file:///arrows.ves",
            version: 1,
            text,
        }];
        for (contract, matches) in [(query, true), (different, false)] {
            let params = json!({"query":contract});
            let expected = rust_request(json!({}), &docs, METHOD, params.clone());
            let Reply::Result(ref body) = expected else {
                panic!("{text}: {expected:?}")
            };
            assert_eq!(
                body.contains(&format!(r#""function":"{}""#, f.name)),
                matches,
                "{text}: {body}"
            );
            assert_eq!(vesper_request(0, &docs, METHOD, params), expected, "{text}");
        }
        if !f.effects.instances.is_empty() {
            let params = json!({"query":{"parameters":parameters,"result":f.result,"result_max_mode":f.result_mode,"effect_ceiling":{"instances":[]}}});
            let expected = rust_request(json!({}), &docs, METHOD, params.clone());
            assert!(
                matches!(&expected, Reply::Result(body) if body.contains(r#""matches":[]"#)),
                "{text}: {expected:?}"
            );
            assert_eq!(vesper_request(0, &docs, METHOD, params), expected, "{text}");
        }
    }
}

#[test]
fn signature_local_modes_match_rust() {
    use serde_json::json;
    const METHOD: &str = "vesper/signatureSearch";
    let docs = [Open {
        uri: "file:///types.ves",
        version: 1,
        text: "copy struct Pair { left: u64, right: u64 }
              affine struct Ticket { value: u64 }
              fn left(in pair: Pair) -> u64 { pair.left }
              fn issue() -> Ticket { Ticket { value: 4 } }
              fn both() -> (Pair, Ticket) { (Pair { left: 1, right: 2 }, issue()) }",
    }];
    let pair = json!({"Named":["Pair",[]]});
    let ticket = json!({"Named":["Ticket",[]]});
    let input = json!({"ty":pair,"mode":"Copy","pass":"In","selector":{"kind":"All"}});
    for (parameters, result, mode) in [
        (json!([input]), json!({"Named":["u64",[]]}), "Copy"),
        (json!([]), ticket.clone(), "Copy"),
        (json!([]), ticket.clone(), "Affine"),
        (json!([]), json!({"Tuple":[pair,ticket]}), "Linear"),
    ] {
        let params = json!({"query":{"parameters":parameters,"result":result,
            "result_max_mode":mode,"effect_ceiling":{"instances":[],"tail":null}}});
        let expected = rust_request(json!({}), &docs, METHOD, params.clone());
        assert!(matches!(expected, Reply::Result(_)), "{expected:?}");
        assert_eq!(vesper_request(0, &docs, METHOD, params), expected);
    }
}

/// What a sweep of one request kind saw.
#[derive(Default)]
struct Sweep {
    results: usize,
    /// Results that are neither `[]` nor `null`.
    nonempty: usize,
    errors: usize,
    declined: usize,
    differ: Vec<String>,
    /// Requests whose only difference is the diagnostics of a rejected
    /// buffer: the Vesper checker's rows are not Rust's, which the checker
    /// lanes own.
    checker_differs: Vec<String>,
}

/// `body` without the diagnostics an analysis error carries and the count
/// its reason names.
fn without_diagnostics(body: &str) -> serde_json::Value {
    let mut value: serde_json::Value = serde_json::from_str(body).unwrap();
    if let Some(data) = value
        .pointer_mut("/error/data")
        .and_then(|d| d.as_object_mut())
    {
        data.remove("diagnostics");
        data.remove("reason");
    }
    value
}

impl Sweep {
    /// Compare the session's reply with Rust's for one request.
    fn compare(
        &mut self,
        capabilities: serde_json::Value,
        flags: u64,
        docs: &[Open],
        method: &str,
        params: serde_json::Value,
    ) {
        let rust = rust_request(capabilities, docs, method, params.clone());
        let ours = vesper_request(flags, docs, method, params.clone());
        self.judge(method, &params, ours, rust);
    }

    /// Count the session's reply against Rust's for one request.
    fn judge(&mut self, method: &str, params: &serde_json::Value, ours: Reply, rust: Reply) {
        match (ours, rust) {
            (Reply::Declined, _) => self.declined += 1,
            (ours, theirs) if ours == theirs => match ours {
                Reply::Result(body) => {
                    self.results += 1;
                    if body != "[]" && body != "null" {
                        self.nonempty += 1;
                    }
                }
                _ => self.errors += 1,
            },
            (Reply::Error(ours), Reply::Error(theirs))
                if without_diagnostics(&ours) == without_diagnostics(&theirs) =>
            {
                self.checker_differs.push(format!("{method} {params}"));
            }
            (ours, theirs) => self.differ.push(format!(
                "{method} {params}\nvesper {ours:?}\nrust   {theirs:?}"
            )),
        }
    }

    fn report(&self, name: &str) {
        eprintln!(
            "{name}: {} results ({} not empty), {} errors, {} declined, {} differ, {} with other diagnostics",
            self.results,
            self.nonempty,
            self.errors,
            self.declined,
            self.differ.len(),
            self.checker_differs.len()
        );
        assert!(self.differ.is_empty(), "{}", self.differ.join("\n"));
        assert!(
            self.checker_differs.len() <= MAX_CHECKER_DIFFERS,
            "{} requests where the checker differs: {:?}",
            self.checker_differs.len(),
            self.checker_differs
        );
    }
}

/// `textDocument/formatting` over the corpus, its mutations (which include
/// syntax errors, recovered or refused) and bad parameters.
#[test]
fn formatting_matches_rust() {
    use serde_json::json;
    let mut documents: Vec<String> = SEMANTIC.iter().map(|s| s.to_string()).collect();
    documents.extend(SOURCES.iter().map(|s| s.to_string()));
    let corpus = publish_corpus();
    documents.extend(corpus.iter().cloned());
    let words = [
        "i64", "bool", "u64", "String", "true", "0", "1", "main", "x", "let", "fn", "return",
        "mut", "in", "(", ")", "{", "}", ";", ",", "+", "==", "->",
    ];
    let mut rng = Lcg(0x8f);
    for source in corpus.iter().chain(
        SEMANTIC
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
            .iter(),
    ) {
        for _ in 0..3 {
            documents.push(mutate(&mut rng, source, &words));
        }
    }
    // Badly indented copies the formatter changes.
    let messy: Vec<String> = corpus
        .iter()
        .map(|s| s.replace("    ", "  ").replace(" {\n", "{\n"))
        .collect();
    documents.extend(messy);
    let uris = [
        "file:///work/a.ves",
        "file:///w k/ü\"x\\y.ves",
        "untitled:Untitled-1",
    ];
    let mut sweep = Sweep::default();
    for (n, text) in documents.iter().enumerate() {
        let uri = uris[n % uris.len()];
        let docs = [Open {
            uri,
            version: 1 + (n as i64 % 9),
            text,
        }];
        sweep.compare(
            json!({}),
            0,
            &docs,
            "textDocument/formatting",
            json!({"textDocument":{"uri":uri},"options":{"tabSize":4,"insertSpaces":true}}),
        );
    }
    let text = "fn main() -> i64 {   0 }\n";
    let docs = [Open {
        uri: "file:///a.ves",
        version: 3,
        text,
    }];
    for params in [
        json!({}),
        json!({"textDocument":1}),
        json!({"textDocument":{}}),
        json!({"textDocument":{"uri":1}}),
        json!({"textDocument":{"uri":"file:///other.ves"}}),
        json!({"textDocument":{"uri":"file:///a.ves"}}),
    ] {
        sweep.compare(json!({}), 0, &docs, "textDocument/formatting", params);
    }
    sweep.report("formatting");
    assert!(
        sweep.results >= MIN_FORMATTED,
        "only {} results",
        sweep.results
    );
    assert!(sweep.errors >= 5, "only {} errors", sweep.errors);
}

/// The fewest formatting answers the sweep must compare.
const MIN_FORMATTED: usize = 500;

/// `textDocument/documentSymbol`, `textDocument/definition` and
/// `workspace/symbol` over documents the checker rejects (their error is
/// the session's), documents it accepts (the loop's result, declined here)
/// and bad parameters.
#[test]
fn navigation_errors_match_rust() {
    use serde_json::json;
    let mut documents: Vec<String> = SEMANTIC.iter().map(|s| s.to_string()).collect();
    let corpus = publish_corpus();
    documents.extend(corpus.iter().step_by(4).cloned());
    let words = [
        "i64", "bool", "u64", "true", "0", "1", "main", "x", "let", "fn", "return", "mut", "in",
        "(", ")", "{", "}", ";", "+", "==",
    ];
    let mut rng = Lcg(0x4d);
    for source in corpus.iter().step_by(8) {
        for _ in 0..3 {
            documents.push(mutate(&mut rng, source, &words));
        }
    }
    let uris = [
        "file:///work/a.ves",
        "file:///w k/ü\"x\\y.ves",
        "untitled:Untitled-1",
    ];
    let mut sweep = Sweep::default();
    for (n, text) in documents.iter().enumerate() {
        let uri = uris[n % uris.len()];
        let version = 1 + (n as i64 % 9);
        let docs = [Open { uri, version, text }];
        for method in ["textDocument/documentSymbol", "textDocument/definition"] {
            sweep.compare(
                json!({"textDocument":{"documentSymbol":{"hierarchicalDocumentSymbolSupport":n % 2 == 0}}}),
                if n % 2 == 0 { SESSION_HIERARCHICAL } else { 0 },
                &docs,
                method,
                json!({"textDocument":{"uri":uri},"position":{"line":0,"character":3}}),
            );
        }
        sweep.compare(json!({}), 0, &docs, "workspace/symbol", json!({"query":""}));
    }
    // Several documents: the first rejected one in order answers.
    let (ok, bad_a, bad_b) = (
        "fn main() -> i64 { wrapping_add(1, 2) }\n",
        "fn main() -> i64 { missing }\n",
        "fn main() -> bool { 1 }\n",
    );
    let many = [
        Open {
            uri: "file:///1.ves",
            version: 1,
            text: ok,
        },
        Open {
            uri: "file:///2.ves",
            version: 4,
            text: bad_a,
        },
        Open {
            uri: "file:///3.ves",
            version: 2,
            text: bad_b,
        },
    ];
    sweep.compare(
        json!({}),
        0,
        &many,
        "workspace/symbol",
        json!({"query":"main"}),
    );
    let docs = [Open {
        uri: "file:///a.ves",
        version: 3,
        text: bad_a,
    }];
    let at = |l: serde_json::Value, c: serde_json::Value| json!({"textDocument":{"uri":"file:///a.ves"},"position":{"line":l,"character":c}});
    for params in [
        json!({}),
        json!({"textDocument":1}),
        json!({"textDocument":{}}),
        json!({"textDocument":{"uri":1}}),
        json!({"textDocument":{"uri":"file:///other.ves"}}),
        json!({"textDocument":{"uri":"file:///a.ves"}}),
        at(json!(0), json!(0)),
        at(json!(-1), json!(0)),
        at(json!(0), json!("x")),
        at(json!(4294967296u64), json!(0)),
        json!({"textDocument":{"uri":"file:///a.ves"},"position":1}),
        json!({"textDocument":{"uri":"file:///a.ves"},"position":{"line":0}}),
        json!({"textDocument":{"uri":"file:///a.ves"},"position":{"character":0}}),
    ] {
        for method in ["textDocument/documentSymbol", "textDocument/definition"] {
            sweep.compare(json!({}), 0, &docs, method, params.clone());
        }
    }
    for params in [
        json!({}),
        json!({"query":1}),
        json!({"query":"x".repeat(5000)}),
        json!({"query":"main"}),
    ] {
        sweep.compare(json!({}), 0, &docs, "workspace/symbol", params);
    }
    let query = json!({"parameters": [], "result": {"Named": ["u64", []]},
        "result_max_mode": "Copy", "effect_ceiling": {"instances": [], "tail": null}});
    let before = sweep.results;
    sweep.compare(
        json!({}),
        0,
        &[],
        "vesper/signatureSearch",
        json!({"query":query}),
    );
    assert_eq!(sweep.results, before + 1);
    for params in [
        json!({}),
        json!({"query":null}),
        json!({"query":{}, "uri":false}),
        json!({"query":query, "uri":false}),
        json!({"query":query, "uri":"file:///unknown.ves"}),
        json!({"query":query, "uri":"file:///a.ves"}),
        json!({"query":query}),
        json!({"query":[], "uri":false}),
        json!({"query":"main"}),
    ] {
        let before = sweep.errors;
        sweep.compare(json!({}), 0, &docs, "vesper/signatureSearch", params);
        assert_eq!(sweep.errors, before + 1);
    }
    sweep.report("navigation errors");
    assert!(
        sweep.errors >= MIN_NAVIGATION_ERRORS,
        "only {} errors",
        sweep.errors
    );
}

/// The fewest navigation errors the sweep must compare.
const MIN_NAVIGATION_ERRORS: usize = 80;
/// `Session`'s negotiated bit of hierarchical document symbols.
const SESSION_HIERARCHICAL: u64 = 4;

// -------------------------------------------- completion and inlay hints

/// The effect, linear transaction and methods the Lens documents use.
const LENS_PREFIX: &str = "effect Storage {
    fn write(slot: u64) -> Unit;
}

linear struct WriteTxn {
    wal_slot: u64
}

impl WriteTxn {
    fn commit(sink self) -> u64 {
        let WriteTxn {
            wal_slot
        }
        = self;
        wal_slot
    }
    fn abort(sink self) {
        let WriteTxn {
            wal_slot
        }
        = self;
    }
    fn slot(self) -> u64 {
        self.wal_slot
    }
    fn persist(self) -> u64 eff [Storage] {
        Storage::write(self.wal_slot);
        self.wal_slot
    }
}

fn open_txn(slot: u64) -> WriteTxn {
    WriteTxn {
        wal_slot: slot
    }
}
";

/// `main` bodies over `LENS_PREFIX`: linear bindings consumed, branched,
/// shadowed and returned early.
const LENS_BODIES: [&str; 6] = [
    "    let tx = open_txn(1);\n    let other = open_txn(2);\n    other.abort();\n    tx.commit()\n",
    "    let tx = open_txn(1);\n    let n = if tx.slot() > 0 { tx.commit() } else { tx.commit() };\n    n\n",
    "    let WriteTxn { wal_slot } = open_txn(4);\n    wal_slot\n",
    "    let tx = open_txn(1);\n    let kept = tx;\n    let tx = open_txn(2);\n    kept.abort();\n    tx.commit()\n",
    "    let tx = open_txn(1);\n    let n = tx.slot();\n    if n > 3 {\n        tx.abort();\n        0\n    } else {\n        tx.commit()\n    }\n",
    "    let tx = open_txn(1);\n    if tx.slot() > 9 {\n        return tx.commit();\n    }\n    tx.commit()\n",
];

/// The (line, UTF-16 character) of byte `at` of `text`.
fn lsp_position(text: &str, at: usize) -> (u64, u64) {
    let before = &text[..at];
    let line = before.matches('\n').count() as u64;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (line, text[start..at].encode_utf16().count() as u64)
}

/// Documents the Lens requests run over: checked programs with and without
/// linear bindings, rejected ones and mutations.
fn lens_documents() -> Vec<String> {
    let mut documents: Vec<String> = LENS_BODIES
        .iter()
        .map(|body| format!("{LENS_PREFIX}\nfn main() -> u64 eff [Storage] {{\n{body}}}\n"))
        .collect();
    documents.extend(SEMANTIC.iter().map(|s| s.to_string()));
    documents.extend(SOURCES.iter().map(|s| s.to_string()));
    let corpus = publish_corpus();
    documents.extend(corpus.iter().cloned());
    let words = [
        "i64", "bool", "u64", "true", "0", "1", "main", "tx", "let", "fn", "return", "mut", "in",
        "(", ")", "{", "}", ";", "+", "==", ".", "slot", "commit",
    ];
    let mut rng = Lcg(0x6c);
    let seeds: Vec<String> = documents.clone();
    for source in seeds
        .iter()
        .take(LENS_BODIES.len())
        .chain(seeds.iter().step_by(9))
    {
        for _ in 0..3 {
            documents.push(mutate(&mut rng, source, &words));
        }
    }
    documents
}

/// Completion positions of `text`: just after and one character after every
/// `.`, then line starts, the end of the text and past it.
fn completion_positions(text: &str) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    for (i, _) in text.match_indices('.') {
        out.push(lsp_position(text, i + 1));
        if let Some(c) = text[i + 1..].chars().next() {
            out.push(lsp_position(text, i + 1 + c.len_utf8()));
        }
    }
    for (i, _) in text.match_indices('\n').step_by(5) {
        out.push(lsp_position(text, i));
    }
    out.push(lsp_position(text, text.len()));
    out.push((text.matches('\n').count() as u64 + 3, 0));
    out.push((0, 9_999));
    out
}

/// Inlay ranges of `text`: all of it, its halves, past its end, and one
/// the index refuses.
fn inlay_ranges(text: &str) -> Vec<((u64, u64), (u64, u64))> {
    let mid = text
        .char_indices()
        .map(|(i, _)| i)
        .find(|i| *i >= text.len() / 2)
        .unwrap_or(0);
    let end = lsp_position(text, text.len());
    vec![
        ((0, 0), end),
        ((0, 0), lsp_position(text, mid)),
        (lsp_position(text, mid), end),
        ((0, 0), (end.0 + 50, 0)),
        ((0, 0), (0, 0)),
        ((end.0 + 50, 0), (end.0 + 60, 0)),
    ]
}

/// Completion at every position of `completion_positions` and inlay hints
/// over every range of `inlay_ranges`, for each of `documents` (opened under
/// rotating URIs and versions).
fn sweep_lens_documents(documents: &[String], completion: &mut Sweep, inlay: &mut Sweep) {
    use serde_json::json;
    let uris = [
        "file:///work/a.ves",
        "file:///w k/ü\"x\\y.ves",
        "untitled:Untitled-1",
    ];
    for (n, text) in documents.iter().enumerate() {
        let uri = uris[n % uris.len()];
        let docs = [Open {
            uri,
            version: 1 + (n as i64 % 9),
            text,
        }];
        for (line, character) in completion_positions(text) {
            completion.compare(
                json!({}),
                0,
                &docs,
                "textDocument/completion",
                json!({"textDocument":{"uri":uri},"position":{"line":line,"character":character}}),
            );
        }
        for (start, end) in inlay_ranges(text) {
            inlay.compare(
                json!({}),
                0,
                &docs,
                "textDocument/inlayHint",
                json!({"textDocument":{"uri":uri},"range":{
                    "start":{"line":start.0,"character":start.1},
                    "end":{"line":end.0,"character":end.1}}}),
            );
        }
    }
}

/// The fewest member completions and inlay hint lists the sweep must
/// compare.
const MIN_LENS_RESULTS: usize = 150;

/// `textDocument/completion` and `textDocument/inlayHint` over the Lens
/// documents, their mutations and bad parameters.
#[test]
fn completion_and_inlay_hints_match_rust() {
    use serde_json::json;
    let mut completion = Sweep::default();
    let mut inlay = Sweep::default();
    sweep_lens_documents(&lens_documents(), &mut completion, &mut inlay);
    let text = "fn main() -> u64 { 0 }\n";
    let docs = [Open {
        uri: "file:///a.ves",
        version: 3,
        text,
    }];
    let doc = json!({"uri":"file:///a.ves"});
    let at = |l: serde_json::Value, c: serde_json::Value| json!({"textDocument":doc,"position":{"line":l,"character":c}});
    for params in [
        json!({}),
        json!({"textDocument":1}),
        json!({"textDocument":{}}),
        json!({"textDocument":{"uri":1}}),
        json!({"textDocument":{"uri":"file:///other.ves"},"position":{"line":0,"character":0}}),
        json!({"textDocument":doc}),
        json!({"textDocument":doc,"position":1}),
        json!({"textDocument":doc,"position":{"line":0}}),
        json!({"textDocument":doc,"position":{"character":0}}),
        at(json!(-1), json!(0)),
        at(json!(0), json!("x")),
        at(json!(4294967296u64), json!(0)),
        at(json!(0), json!(0)),
        at(json!(1), json!(0)),
        at(json!(2), json!(0)),
    ] {
        completion.compare(json!({}), 0, &docs, "textDocument/completion", params);
    }
    let range = |a: serde_json::Value, b: serde_json::Value| json!({"textDocument":doc,"range":{"start":a,"end":b}});
    let zero = json!({"line":0,"character":0});
    for params in [
        json!({}),
        json!({"textDocument":doc}),
        json!({"textDocument":doc,"range":1}),
        json!({"textDocument":doc,"range":{}}),
        json!({"textDocument":doc,"range":{"start":zero}}),
        json!({"textDocument":doc,"range":{"end":zero}}),
        json!({"textDocument":doc,"range":{"start":1,"end":zero}}),
        json!({"textDocument":doc,"range":{"start":zero,"end":{"line":0}}}),
        json!({"textDocument":{"uri":"file:///other.ves"},"range":{"start":zero,"end":zero}}),
        range(zero.clone(), zero.clone()),
        range(zero.clone(), json!({"line":1,"character":0})),
        range(zero.clone(), json!({"line":9,"character":0})),
        range(json!({"line":9,"character":0}), zero.clone()),
        range(json!({"line":0,"character":99}), zero),
    ] {
        inlay.compare(json!({}), 0, &docs, "textDocument/inlayHint", params);
    }
    completion.report("completion");
    inlay.report("inlay hints");
    assert!(
        completion.results >= MIN_LENS_RESULTS && inlay.results >= MIN_LENS_RESULTS,
        "only {} completion and {} inlay results",
        completion.results,
        inlay.results
    );
}

/// Rejected variants of the Lens documents: each body with a type error
/// before it, with a linear binding left unconsumed, and with a function the
/// checker rejects after it, so the partial world still holds the linear
/// bindings, their methods and the effect.
fn rejected_lens_documents() -> Vec<String> {
    let mut documents = Vec::new();
    for body in LENS_BODIES {
        let tail = format!("{body}}}\n");
        let head = format!("{LENS_PREFIX}\nfn main() -> u64 eff [Storage] {{\n");
        documents.push(format!("{head}    let oops: bool = 1;\n{tail}"));
        documents.push(format!("{head}    let leaked = open_txn(9);\n{tail}"));
        documents.push(format!("{head}{tail}fn broken() -> bool {{ 1 }}\n"));
        documents.push(format!(
            "{head}{tail}fn broken2() -> u64 {{ missing_name(1) }}\n"
        ));
        documents.push(format!("{head}    let x = open_txn(1).nothing();\n{tail}"));
    }
    documents
}

/// The fewest completion and inlay results the rejected buffers must
/// compare identical, so they stay answered.
const MIN_REJECTED_LENS_RESULTS: usize = 100;

/// Completion and inlay hints over rejected buffers: the session builds the
/// partial world of the buffer the checker rejects, as `View::semantic` does.
#[test]
fn rejected_buffer_lens_matches_rust() {
    let mut completion = Sweep::default();
    let mut inlay = Sweep::default();
    sweep_lens_documents(&rejected_lens_documents(), &mut completion, &mut inlay);
    completion.report("rejected completion");
    inlay.report("rejected inlay hints");
    assert_eq!(completion.declined, 0);
    assert_eq!(inlay.declined, 0);
    assert!(
        completion.results >= MIN_REJECTED_LENS_RESULTS
            && inlay.results >= MIN_REJECTED_LENS_RESULTS,
        "only {} completion and {} inlay results",
        completion.results,
        inlay.results
    );
}

/// Semantic refusals must retain the exact checker diagnostics and any
/// live obligations at each position, including invalid positions.
#[test]
fn rejected_buffer_hover_matches_rust() {
    use serde_json::json;
    let mut hover = Sweep::default();
    let uri = "file:///rejected.ves";
    for text in rejected_lens_documents() {
        let docs = [Open {
            uri,
            version: 1,
            text: &text,
        }];
        for (line, character) in hover_positions(&text) {
            hover.compare(
                json!({}),
                0,
                &docs,
                "textDocument/hover",
                json!({"textDocument":{"uri":uri},"position":{"line":line,"character":character}}),
            );
        }
    }
    for (n, text) in ["fn main( -> {\n", "fn (\n", "struct {\n"]
        .iter()
        .enumerate()
    {
        let docs = [Open {
            uri,
            version: 2 + n as i64,
            text,
        }];
        hover.compare(
            json!({}),
            0,
            &docs,
            "textDocument/hover",
            json!({"textDocument":{"uri":uri},"position":{"line":0,"character":3}}),
        );
    }
    hover.report("rejected hover");
    assert_eq!(hover.declined, 0);
    assert!(hover.checker_differs.is_empty());
    assert!(hover.errors > 0);
}

/// Syntax-damaged variants of the Lens documents: each body cut after an
/// unfinished member access or call, a truncated document, and a damaged
/// header or member beside a complete `main`.
fn damaged_lens_documents() -> Vec<String> {
    let mut documents = Vec::new();
    let head = format!("{LENS_PREFIX}\nfn main() -> u64 eff [Storage] {{\n");
    for body in LENS_BODIES {
        let tail = format!("{body}}}\n");
        documents.push(format!(
            "{head}    let tx = open_txn(1);\n    let n = tx.\n    tx.commit()\n}}\n"
        ));
        documents.push(format!("{head}{body}    let q = open_txn(\n}}\n"));
        documents.push(format!(
            "{head}{tail}fn broken(a: u64, b: ) -> u64 {{ a }}\n"
        ));
        documents.push(format!("{head}{tail}struct Half {{ a: u64, b: }}\n"));
        let whole = format!("{head}{tail}");
        let cut = whole.len() * 2 / 3;
        let at = (cut..whole.len())
            .find(|i| whole.is_char_boundary(*i))
            .unwrap_or(whole.len());
        documents.push(whole[..at].to_string());
    }
    documents
}

/// The fewest completion and inlay results the damaged buffers must compare
/// identical, so they stay answered.
const MIN_DAMAGED_LENS_RESULTS: usize = 50;

/// Completion and inlay hints over syntax-damaged buffers: the session
/// repairs the buffer and runs the request layer over its regions, as
/// `View::recovered` does.
#[test]
fn damaged_buffer_lens_matches_rust() {
    let mut completion = Sweep::default();
    let mut inlay = Sweep::default();
    sweep_lens_documents(&damaged_lens_documents(), &mut completion, &mut inlay);
    completion.report("damaged completion");
    inlay.report("damaged inlay hints");
    assert_eq!(completion.declined, 0);
    assert_eq!(inlay.declined, 0);
    assert!(
        completion.results >= MIN_DAMAGED_LENS_RESULTS && inlay.results >= MIN_DAMAGED_LENS_RESULTS,
        "only {} completion and {} inlay results",
        completion.results,
        inlay.results
    );
}

/// `textDocument/codeAction` answered by the session: the negotiation error,
/// every parameter error, empty answers (a kind filter selecting nothing, or
/// a document with no lint finding) and the error of a rejected buffer. A
/// document with a finding is declined (its candidate is the lint autofix's).
#[test]
fn code_actions_match_rust() {
    use serde_json::json;
    // The `initialize` capabilities and the session flag bit that negotiates
    // literal actions with versioned document changes.
    const SESSION_CODE_ACTIONS: u64 = 8;
    let supported = json!({"workspace":{"workspaceEdit":{"documentChanges":true}},
        "textDocument":{"codeAction":{"codeActionLiteralSupport":{}}}});
    let uris = [
        "file:///work/a.ves",
        "file:///w k/ü\"x\\y.ves",
        "untitled:Untitled-1",
    ];
    let contexts = [
        json!({"diagnostics":[]}),
        json!({"diagnostics":[],"only":["quickfix"]}),
        json!({"diagnostics":[],"only":["source"]}),
        json!({"diagnostics":[],"only":["source.fixAll.vesper","quickfix"]}),
        json!({"diagnostics":[],"only":["refactor"]}),
        json!({"diagnostics":[],"only":[""]}),
    ];
    let mut sweep = Sweep::default();
    for (n, text) in lens_documents().iter().enumerate() {
        let uri = uris[n % uris.len()];
        let docs = [Open {
            uri,
            version: 1 + (n as i64 % 9),
            text,
        }];
        let end = lsp_position(text, text.len());
        for (start, stop) in [((0, 0), end), ((0, 0), (0, 0)), (end, end)] {
            for context in &contexts {
                sweep.compare(
                    supported.clone(),
                    SESSION_CODE_ACTIONS,
                    &docs,
                    "textDocument/codeAction",
                    json!({"textDocument":{"uri":uri},"context":context,"range":{
                        "start":{"line":start.0,"character":start.1},
                        "end":{"line":stop.0,"character":stop.1}}}),
                );
            }
        }
    }
    let text = "fn main() -> u64 { 0 }\n";
    let docs = [Open {
        uri: "file:///a.ves",
        version: 3,
        text,
    }];
    let doc = json!({"uri":"file:///a.ves"});
    let zero = json!({"line":0,"character":0});
    let range = json!({"start":zero,"end":zero});
    let context = json!({"diagnostics":[]});
    let only = |kinds: serde_json::Value| json!({"diagnostics":[],"only":kinds});
    let many: Vec<String> = (0..17).map(|i| format!("k{i}")).collect();
    let long = "x".repeat(129);
    let with_range = |r: serde_json::Value| json!({"textDocument":doc,"range":r,"context":context});
    let at = |l: serde_json::Value, c: serde_json::Value| {
        with_range(json!({"start":{"line":l,"character":c},"end":zero}))
    };
    for params in [
        json!({}),
        json!({"textDocument":1}),
        json!({"textDocument":{}}),
        json!({"textDocument":{"uri":1}}),
        json!({"textDocument":doc}),
        json!({"textDocument":doc,"range":1}),
        json!({"textDocument":doc,"range":{}}),
        json!({"textDocument":doc,"range":{"start":zero}}),
        json!({"textDocument":doc,"range":range}),
        json!({"textDocument":doc,"range":range,"context":1}),
        json!({"textDocument":{"uri":"file:///other.ves"},"range":range,"context":context}),
        json!({"textDocument":doc,"range":range,"context":only(json!("quickfix"))}),
        json!({"textDocument":doc,"range":range,"context":only(json!(many))}),
        json!({"textDocument":doc,"range":range,"context":only(json!([1]))}),
        json!({"textDocument":doc,"range":range,"context":only(json!([long]))}),
        json!({"textDocument":doc,"range":range,"context":only(json!(["quickfix.x","source.fixAll"]))}),
        json!({"textDocument":doc,"range":range,"context":only(json!([]))}),
        at(json!(-1), json!(0)),
        at(json!(0), json!("x")),
        at(json!(1), json!(0)),
        at(json!(2), json!(0)),
        at(json!(0), json!(9999)),
        with_range(json!({"start":{"line":0,"character":5},"end":zero})),
        with_range(json!({"start":{"line":1,"character":0},"end":zero})),
        with_range(json!({"start":zero,"end":{"line":0,"character":9999}})),
    ] {
        sweep.compare(
            supported.clone(),
            SESSION_CODE_ACTIONS,
            &docs,
            "textDocument/codeAction",
            params,
        );
    }
    // A client without literal actions or versioned edits gets the
    // negotiation error whatever the parameters.
    for capabilities in [
        json!({}),
        json!({"workspace":{"workspaceEdit":{"documentChanges":true}}}),
        json!({"textDocument":{"codeAction":{"codeActionLiteralSupport":{}}}}),
    ] {
        for params in [json!({}), at(json!(0), json!(0))] {
            sweep.compare(
                capabilities.clone(),
                0,
                &docs,
                "textDocument/codeAction",
                params,
            );
        }
    }
    sweep.report("code actions");
    assert!(
        sweep.results >= MIN_ACTION_RESULTS,
        "{} code action results",
        sweep.results
    );
}

/// The least number of identical code action results the sweep must see.
const MIN_ACTION_RESULTS: usize = 100;

/// The most hover positions tried in one document.
const MAX_HOVER_POSITIONS: usize = 60;

/// Hover positions of `text`: the start and the middle of every word, the
/// ends of lines, the end of the text and past it.
fn hover_positions(text: &str) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    let mut previous_word = false;
    let mut word_start = 0;
    for (i, c) in text.char_indices() {
        let word = c.is_alphanumeric() || c == '_';
        if word && !previous_word {
            word_start = i;
            out.push(lsp_position(text, i));
        } else if word && i == word_start + c.len_utf8() {
            out.push(lsp_position(text, i));
        }
        previous_word = word;
    }
    for (i, _) in text.match_indices('\n').step_by(7) {
        out.push(lsp_position(text, i));
    }
    let stride = out.len().div_ceil(MAX_HOVER_POSITIONS).max(1);
    let mut out: Vec<_> = out.into_iter().step_by(stride).collect();
    out.push(lsp_position(text, text.len()));
    out.push((text.matches('\n').count() as u64 + 3, 0));
    out.push((0, 9_999));
    out
}

/// The fewest hover answers (a hover or null) the sweep must compare.
const MIN_HOVERS: usize = 400;

/// `textDocument/hover` over the Lens documents, their mutations and bad
/// parameters.
#[test]
fn hover_matches_rust() {
    use serde_json::json;
    let uris = [
        "file:///work/a.ves",
        "file:///w k/ü\"x\\y.ves",
        "untitled:Untitled-1",
    ];
    let mut hover = Sweep::default();
    for (n, text) in lens_documents().iter().enumerate() {
        let uri = uris[n % uris.len()];
        let docs = [Open {
            uri,
            version: 1 + (n as i64 % 9),
            text,
        }];
        for (line, character) in hover_positions(text) {
            hover.compare(
                json!({}),
                0,
                &docs,
                "textDocument/hover",
                json!({"textDocument":{"uri":uri},"position":{"line":line,"character":character}}),
            );
        }
    }
    let text = "fn id(x: u64) -> u64 { x }\nfn main() -> u64 { id(1) }\n";
    let docs = [Open {
        uri: "file:///a.ves",
        version: 3,
        text,
    }];
    let doc = json!({"uri":"file:///a.ves"});
    let at = |l: serde_json::Value, c: serde_json::Value| json!({"textDocument":doc,"position":{"line":l,"character":c}});
    for params in [
        json!({}),
        json!({"textDocument":1}),
        json!({"textDocument":{}}),
        json!({"textDocument":{"uri":1}}),
        json!({"textDocument":{"uri":"file:///other.ves"},"position":{"line":0,"character":0}}),
        json!({"textDocument":doc}),
        json!({"textDocument":doc,"position":1}),
        json!({"textDocument":doc,"position":{"line":0}}),
        json!({"textDocument":doc,"position":{"character":0}}),
        at(json!(-1), json!(0)),
        at(json!(0), json!("x")),
        at(json!(4294967296u64), json!(0)),
        at(json!(0), json!(3)),
        at(json!(0), json!(6)),
        at(json!(0), json!(8)),
        at(json!(0), json!(16)),
        at(json!(1), json!(4)),
        at(json!(1), json!(20)),
        at(json!(2), json!(0)),
        at(json!(9), json!(0)),
    ] {
        hover.compare(json!({}), 0, &docs, "textDocument/hover", params);
    }
    hover.report("hover");
    assert!(
        hover.results >= MIN_HOVERS,
        "only {} hover results",
        hover.results
    );
}

/// `textDocument/codeLens` answered by the session: the parameter errors, a
/// buffer the checker rejects and a checked module with no function give the
/// Rust server's answer; a module with functions is declined.
#[test]
fn code_lenses_match_rust() {
    use serde_json::json;
    let uris = [
        "file:///work/a.ves",
        "file:///w k/ü\"x\\y.ves",
        "untitled:Untitled-1",
    ];
    let mut sweep = Sweep::default();
    for (n, text) in lens_documents().iter().enumerate() {
        let uri = uris[n % uris.len()];
        let docs = [Open {
            uri,
            version: 1 + (n as i64 % 9),
            text,
        }];
        sweep.compare(
            json!({}),
            0,
            &docs,
            "textDocument/codeLens",
            json!({"textDocument":{"uri":uri}}),
        );
    }
    // Modules that reach prelude functions: the lens cannot place them.
    for (n, text) in PRELUDE_LENS_DOCUMENTS.iter().enumerate() {
        let docs = [Open {
            uri: "file:///a.ves",
            version: 1 + n as i64,
            text,
        }];
        sweep.compare(
            json!({}),
            0,
            &docs,
            "textDocument/codeLens",
            json!({"textDocument":{"uri":"file:///a.ves"}}),
        );
    }
    let types_only = "struct Point { x: u64, y: u64 }\neffect Log { fn note(n: u64) -> u64; }\n";
    let docs = [Open {
        uri: "file:///a.ves",
        version: 3,
        text: types_only,
    }];
    for params in [
        json!({}),
        json!({"textDocument":1}),
        json!({"textDocument":{}}),
        json!({"textDocument":{"uri":1}}),
        json!({"textDocument":{"uri":"file:///other.ves"}}),
        json!({"textDocument":{"uri":"file:///a.ves"}}),
        json!({"textDocument":{"uri":"file:///a.ves"},"extra":1}),
    ] {
        sweep.compare(json!({}), 0, &docs, "textDocument/codeLens", params);
    }
    // Damaged / parse-error buffers also answer `[]` without declining.
    for (n, damaged) in [
        "fn broken( -> {\n",
        "fn main() -> u64 { 1 }\nfn damaged(",
        "fn f() -> u64 { 0 }\nstruct {",
    ]
    .iter()
    .enumerate()
    {
        let docs = [Open {
            uri: "file:///damaged.ves",
            version: 1 + n as i64,
            text: damaged,
        }];
        sweep.compare(
            json!({}),
            0,
            &docs,
            "textDocument/codeLens",
            json!({"textDocument":{"uri":"file:///damaged.ves"}}),
        );
    }
    sweep.report("code lenses");
    assert!(
        sweep.results >= MIN_LENS_ANSWERS && sweep.nonempty >= MIN_LENS_NONEMPTY,
        "{} code lens results, {} with lenses",
        sweep.results,
        sweep.nonempty
    );
}

/// The least number of identical code lens results the sweep must see.
const MIN_LENS_ANSWERS: usize = 500;

/// The least number of identical code lens results that hold a lens.
const MIN_LENS_NONEMPTY: usize = 500;

/// Checked modules whose functions include prelude functions.
const PRELUDE_LENS_DOCUMENTS: [&str; 13] = [
    "fn f(s: Str) -> u64 {\n    s.len()\n}\n",
    "fn f(x: Option[u64]) -> u64 {\n    match x {\n        Option::Some(v) => v,\n        Option::None => 0,\n    }\n}\n",
    "fn f() -> u64 {\n    let s = String::new();\n    s.len()\n}\n",
    "fn f(a: u64) -> u64 {\n    wrapping_add(a, 1)\n}\n",
    "fn f(a: u64) -> u64 {\n    a\n}\nfn g(s: Str) -> u64 {\n    s.len()\n}\n",
    "struct P { x: u64 }\nfn f(s: Str) -> bool {\n    s.is_empty()\n}\n",
    // Trailing text past the module's last item: the prelude may start inside
    // the document, so the lens may be placed.
    "fn f(s: Str) -> u64 {\n    s.len()\n}\n// a long trailing comment, so the document runs on well past the last item of the module and the string prelude's functions start inside it\n",
    "fn f(s: Str) -> u64 {\n    s.len()\n}\n                                                                                                                                                                                                                                                        \n",
    "fn f(s: Str) -> u64 {\n    s.len()\n}\n// \u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\n",
    // The headerless secret prelude starts at the module's end plus one: the
    // document ends exactly there, one byte earlier, or runs on.
    "copy struct SecU64 {\n    value: u64\n}\nfn open(s: SecU64) -> u64 eff [ConstTime] {\n    let SecU64 { value } = s;\n    value\n}\nfn f(b: (u8, u8, u8, u8, u8, u8, u8, u8)) -> u64 eff [ConstTime] {\n    open(load_sec_u64le(b))\n}",
    "copy struct SecU64 {\n    value: u64\n}\nfn open(s: SecU64) -> u64 eff [ConstTime] {\n    let SecU64 { value } = s;\n    value\n}\nfn f(b: (u8, u8, u8, u8, u8, u8, u8, u8)) -> u64 eff [ConstTime] {\n    open(load_sec_u64le(b))\n}\n",
    "copy struct SecU64 {\n    value: u64\n}\nfn open(s: SecU64) -> u64 eff [ConstTime] {\n    let SecU64 { value } = s;\n    value\n}\nfn f(b: (u8, u8, u8, u8, u8, u8, u8, u8)) -> u64 eff [ConstTime] {\n    open(load_sec_u64le(b))\n}\n\n",
    "copy struct SecU64 {\n    value: u64\n}\nfn open(s: SecU64) -> u64 eff [ConstTime] {\n    let SecU64 { value } = s;\n    value\n}\nfn f(b: (u8, u8, u8, u8, u8, u8, u8, u8)) -> u64 eff [ConstTime] {\n    open(load_sec_u64le(b))\n}\n// trailing text that runs the document on past the secret prelude's first bytes\n",
];

/// The names of the functions `text` declares, in order.
fn function_names(text: &str) -> Vec<String> {
    text.split("fn ")
        .skip(1)
        .map(|rest| {
            rest.chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect::<String>()
        })
        .filter(|name| !name.is_empty())
        .collect()
}

/// The title of a lens whose extraction a command recorded as failed.
const RECORDED_FAILURE: &str = "Lean: failed at extract";

/// The most functions of a document the command sweep audits.
const COMMAND_FUNCTIONS: usize = 2;

/// Every how many documents of the lens corpus the command sweep audits.
const COMMAND_DOCUMENT_STRIDE: usize = 12;

/// `workspace/executeCommand` `vesper.proofAudit`, then the lenses it left
/// recorded: a session of commands and lens requests answered as Rust's, the
/// ledger carried between requests. A command that would run a proof job is
/// declined (the sweep stops at it).
#[test]
fn proof_commands_match_rust() {
    use serde_json::json;
    let uri = "file:///a.ves";
    let command = |version: Option<i64>, function: &str, obligation: Option<&str>| {
        let mut argument = json!({"uri": uri, "function": function});
        if let Some(version) = version {
            argument["version"] = json!(version);
        }
        if let Some(obligation) = obligation {
            argument["obligation"] = json!(obligation);
        }
        json!({"command": "vesper.proofAudit", "arguments": [argument]})
    };
    let lens = json!({"textDocument": {"uri": uri}});
    let mut sweep = Sweep::default();
    let mut recorded_lenses = 0;
    for (n, text) in lens_documents()
        .iter()
        .enumerate()
        .step_by(COMMAND_DOCUMENT_STRIDE)
    {
        let version = 1 + (n as i64 % 9);
        let docs = [Open { uri, version, text }];
        let mut names: Vec<String> = function_names(text)
            .into_iter()
            .take(COMMAND_FUNCTIONS)
            .collect();
        names.push("no_such_function".to_owned());
        names.push("bad\u{bb}name".to_owned());
        let mut steps: Vec<(&str, serde_json::Value)> = Vec::new();
        for name in &names {
            steps.push((
                "workspace/executeCommand",
                command(Some(version), name, None),
            ));
            steps.push(("textDocument/codeLens", lens.clone()));
            steps.push((
                "workspace/executeCommand",
                command(None, name, Some("semantic")),
            ));
            steps.push(("textDocument/codeLens", lens.clone()));
        }
        steps.push((
            "workspace/executeCommand",
            command(Some(version + 1), &names[0], None),
        ));
        let rust = rust_session(json!({}), &docs, &steps);
        let mut ledger = Vec::new();
        for ((method, params), theirs) in steps.iter().zip(rust) {
            let (ours, record) = vesper_request_in(0, &docs, &ledger, method, params.clone());
            let stop = ours == Reply::Declined;
            if matches!(&ours, Reply::Result(body) if body.contains(RECORDED_FAILURE)) {
                recorded_lenses += 1;
            }
            sweep.judge(method, params, ours, theirs);
            if stop {
                break;
            }
            ledger.extend(record);
        }
    }
    sweep.report("proof commands");
    assert!(
        sweep.results >= MIN_COMMAND_RESULTS,
        "{} proof command results",
        sweep.results
    );
    eprintln!("lenses showing a recorded extraction failure: {recorded_lenses}");
    assert!(recorded_lenses > 0, "no lens showed a recorded failure");
}

/// The least number of identical command and lens results the sweep must see.
const MIN_COMMAND_RESULTS: usize = 100;
