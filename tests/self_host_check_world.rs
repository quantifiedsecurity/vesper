//! #2024 slice 3 part 1: `@vesper/check-world` builds the input of
//! `@vesper/check-core-typing` from the Vesper parse and the collected world
//! (packages/vesper-check-world), in place of the Rust encoding of the Rust
//! checked world.
//!
//! - `typing_input_matches_rust` compares the stream with the Rust encoding
//!   (`exprs_input`) of `World::collect`'s world, for every corpus file the
//!   package does not decline: the same bytes.
//! - `typing_over_vesper_input_matches_rust` runs core typing over the
//!   Vesper stream: every function it checks has the types the Rust
//!   checker recorded, the failing operations it recorded and is checked
//!   over the Rust stream too (which can check a few more: it carries the
//!   inferred results); every handler's inferred effects are Rust's.

#[path = "common/check_harness.rs"]
mod check_harness;

#[path = "common/core_typing_words.rs"]
mod core_typing_words;

use check_harness::*;
use core_typing_words::*;
use std::sync::OnceLock;
use vesper::check::World;

fn world_package() -> &'static Package {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    PACKAGE.get_or_init(|| Package::load("packages/vesper-check-world"))
}

fn typing_package() -> &'static Package {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    PACKAGE.get_or_init(|| Package::load("packages/vesper-check-core-typing"))
}

fn input_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| world_package().entry("typing_input_words", speed()))
}

fn typing_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| typing_package().entry("core_typing_exprs", true))
}

/// The Vesper stream of `source`, or `None` when the package declines it.
fn vesper_input(source: &str) -> Option<Vec<u8>> {
    let words = input_entry().words(source.as_bytes());
    if words.first() != Some(&1) {
        return None;
    }
    Some(words[1..].iter().flat_map(|w| w.to_le_bytes()).collect())
}

/// The Rust stream over `World::collect`'s world of the module the checker
/// collects (the parsed one, with the Beacon prelude when it asks for it;
/// no expression types or inferred results yet).
fn rust_input(module: &vesper::ast::Module) -> Vec<u8> {
    let beacon = vesper::trace_effects::with_prelude(module);
    let (world, _) = World::collect(beacon.module());
    collected_exprs_input(&world, beacon.module())
}

/// The names table of a stream.
fn names(bytes: &[u8]) -> Vec<String> {
    let word = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
    let count = word(0) as usize;
    let mut at = 8;
    let mut out = vec![];
    for _ in 0..count {
        let len = word(at) as usize;
        at += 8;
        out.push(String::from_utf8_lossy(&bytes[at..at + len]).into_owned());
        at += len.div_ceil(8) * 8;
    }
    out
}

/// Where two streams first differ: the first differing name, else the
/// first differing word after the names.
fn stream_difference(rust: &[u8], vesper: &[u8]) -> Option<String> {
    if rust == vesper {
        return None;
    }
    let (r, v) = (names(rust), names(vesper));
    if r != v {
        let i = (0..r.len().max(v.len()))
            .find(|&i| r.get(i) != v.get(i))
            .unwrap_or(0);
        return Some(format!(
            "name {i}: rust {:?}, vesper {:?} ({} and {} names)",
            r.get(i),
            v.get(i),
            r.len(),
            v.len()
        ));
    }
    let words = |b: &[u8]| -> Vec<u64> {
        b.chunks(8)
            .map(|c| {
                let mut w = [0u8; 8];
                w[..c.len()].copy_from_slice(c);
                u64::from_le_bytes(w)
            })
            .collect()
    };
    let (a, b) = (words(rust), words(vesper));
    let i = (0..a.len().max(b.len()))
        .find(|&i| a.get(i) != b.get(i))
        .unwrap_or(0);
    let from = i.saturating_sub(4);
    Some(format!(
        "word {i} of {}/{}: rust {:?}, vesper {:?}",
        a.len(),
        b.len(),
        &a[from..(i + 6).min(a.len())],
        &b[from..(i + 6).min(b.len())]
    ))
}

/// The corpus files (packages are several sources; the package declines
/// none of them yet but reads one source) with their text.
fn corpus_files() -> Vec<(&'static Case, String)> {
    corpus()
        .iter()
        .filter(|c| !c.name.ends_with('/'))
        .filter_map(|c| {
            let source = std::fs::read_to_string(repo().join(&c.name)).ok()?;
            Some((c, source))
        })
        .collect()
}

#[test]
fn small_sources_match_rust() {
    let sources = [
        "fn f(x: u32) -> u32 { x + 1 }",
        "fn f(a: u8, b: u8) -> u8 { a +% b *% 4 -% 1 }",
        "fn f(a: u8, b: u8) -> u8 { a +| b *| 4 -| 1 }",
        "fn f(a: u8, b: i64) -> u8 { a <<% b +% 1 >>% 9 }",
        "fn f(x: i64) -> u16 { x as% u8 :> u16 +% 3 as? u16 as| u16 }",
        "fn f(x: u8) { match x { 255u8 => (), _ => () } } fn g(x: f32) { match x { -1.5f32 => (), _ => () } } fn h(in x: String) { match x { \"word\" => (), _ => () } }",
        r#"fn f() -> u64 { let bytes = b"A\xFF\0"; bytes.len() }"#,
        "struct P { x: i64, y: i64 } fn g(p: P) -> i64 { p.x * p.y }",
        "enum E { A, B(u8) } fn h(e: E) -> u8 { match e { E::A => 0, E::B(v) => v } }",
        "effect Log { fn log(x: u64) -> u64; } fn k() -> u64 eff [Log] { Log::log(1) + 2 }",
        "fn m() -> u64 { let mut s: u64 = 0; for i in 0..10 { s += i; } s }",
        // A variant named like a builtin trait is no path call of it.
        "enum K { Hash, Lru } fn n(k: K) -> u64 { match k { K::Hash => 1, K::Lru => 2 } }",
        // An escape outside a string literal spells nothing.
        "// a \\u{45}q:: escape\nfn p() -> u64 { 1 }",
        // The Beacon prelude's declarations come first, at their own spans.
        "fn t() -> u64 eff [Trace] { let s = Trace::start_span(1, \"t\"); Trace::emit_ok(s, 0); 1 }",
        // A module declaring a prelude name keeps its own.
        "struct SpanContext { id: u64 } fn u(c: SpanContext) -> u64 { c.id }",
        // A closure, with the names its body may capture.
        "fn q(y: u64) -> u64 { let f = |x: u64| { let z = x; z + y }; f(2) }",
    ];
    for source in sources {
        let module = vesper::parser::parse(source).module;
        let vesper = vesper_input(source).expect("declined");
        let rust = rust_input(&module);
        assert_eq!(stream_difference(&rust, &vesper), None, "{source}");
    }
}

/// Sources the checker elaborates before collecting (the builtin traits):
/// the package declines them.
#[test]
fn elaborated_sources_decline() {
    let sources = [
        "fn f(a: u64, b: u64) -> bool { Eq::eq(a, b) }",
        // An escape spells a path call's needle in a decoded literal.
        "fn g() -> u64 { let s = \"\\u{45}q::eq\"; 1 }",
        "fn h() -> u64 { let s = \"\\u{4f}rdering\"; 1 }",
        // The Beacon prelude's `Telemetrable` trait.
        "fn r(x: u64) -> u64 eff [Trace] { Telemetrable::attr(x); 1 }",
    ];
    for source in sources {
        assert_eq!(vesper_input(source), None, "{source}");
    }
}

/// The corpus files the package declines, by path prefix: the checker
/// elaborates them before core typing (bounded generics, the tensor prelude,
/// the `Telemetrable` trait, traits and boxed trait objects, ISA profile
/// kernels).
const ELABORATED_FIRST: &[&str] = &[
    "tests/fixtures/bounded_generics/",
    "tests/fixtures/tensor_types/",
    "tests/fixtures/trace_effects/accept/telemetry.ves",
    "examples/traits/shapes.ves",
    "crates/vesper-port-pilot/vesper/widen.ves",
    // The builtin `Eq`/`Ord`/`Hash` prelude: `builtin_traits::wanted` reads
    // string values, and this file's `"Ordering"` asks for it (#6740).
    "tests/fixtures/check_gates/strings_name_gated_words.ves",
    // A profile-polymorphic kernel (`fn mark[P: IsaProfile]`). Before
    // collecting, `check` clones it once per profile and drops the bound
    // (`vector::profiles::specialize`, `mark$isa$Sve2`), then rewrites the
    // vector method sugar (`vector::profiles::methods`). The package keeps
    // declining modules with bounds (`typing_declined`, TYPING_BOUNDS).
    "crates/vesper-simd/tests/source.ves",
];

/// A generator source, whose shells the checker lowers before core typing
/// (`typing_declined_with_lowered_generators`): the package declines it too.
const GENERATOR_KEYWORD: &str = "gen fn";

/// Whether the package may decline the corpus file `name` with text `source`.
fn elaborated_first(name: &str, source: &str) -> bool {
    source.contains(GENERATOR_KEYWORD) || ELABORATED_FIRST.iter().any(|p| name.starts_with(p))
}

/// Whether `CHECK_HARNESS_STRIDE` samples the corpus: the coverage floors
/// count the whole corpus.
fn sampled() -> bool {
    std::env::var("CHECK_HARNESS_STRIDE")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .is_some_and(|n| n > 1)
}

#[test]
fn typing_input_matches_rust() {
    let _quiet = quiet_panics();
    let (mut matched, mut declined) = (0usize, 0usize);
    let mut differ = vec![];
    let mut unexpected = vec![];
    for (c, source) in corpus_files() {
        let Some(vesper) = vesper_input(&source) else {
            declined += 1;
            if !elaborated_first(&c.name, &source) {
                unexpected.push(c.name.clone());
            }
            continue;
        };
        let rust = rust_input(&c.module);
        match stream_difference(&rust, &vesper) {
            None => matched += 1,
            Some(d) => differ.push(format!("{}: {d}", c.name)),
        }
    }
    eprintln!(
        "typing input: {matched} match, {declined} declined, {} differ",
        differ.len()
    );
    for d in differ.iter().take(12) {
        eprintln!("  {d}");
    }
    // The panic message is quiet (`quiet_panics`), so the names go out here.
    for name in &unexpected {
        eprintln!("  declined outside the elaborated classes: {name}");
    }
    assert!(differ.is_empty());
    assert!(matched > declined);
    assert!(
        unexpected.is_empty(),
        "declined outside the elaborated classes: {unexpected:#?}"
    );
}

/// The functions core typing checks over the Vesper input. The Rust input
/// of the checked world checks more: it carries the inferred results and
/// handler effects.
const MIN_CHECKED: usize = 956;

/// Corpus files whose Rust world types the module after `check` rewrites each
/// early-returning `?` on `Option` to a match and return (`try_option::desugar`).
/// The Vesper input is the source as written; the Rust-free checks rewrite it
/// later (`option_try_module`, #6780), so the two typings do not line up.
const TYPED_AFTER_OPTION_TRY_REWRITE: &[&str] = &[
    "tests/fixtures/option_try/clean_question_marks.ves",
    "tests/fixtures/option_try/question_marks_over_loans.ves",
];

#[test]
fn typing_over_vesper_input_matches_rust() {
    let _quiet = quiet_panics();
    let f = typing_entry();
    let (mut worlds, mut bad, mut over_vesper, mut over_rust) = (0, 0, 0, 0);
    let mut shown = 0;
    for (c, source) in corpus_files() {
        if TYPED_AFTER_OPTION_TRY_REWRITE.contains(&c.name.as_str()) {
            continue;
        }
        let Some(input) = vesper_input(&source) else {
            continue;
        };
        worlds += 1;
        let text = f.text(&input);
        let (v, checked, _) = vesper_types(&text);
        over_vesper += checked.len();
        let (_, rust_checked, _) = vesper_types(&f.text(&exprs_input(&c.world, &c.module)));
        over_rust += rust_checked.len();
        // Every function checked over the Vesper input is checked over the
        // Rust input too, with the same types. The Vesper input has no
        // inferred results yet, so a call whose callee's result the body
        // refines (a returned closure's latent labels) is skipped there.
        let difference = if let Some(f) = checked.iter().find(|f| !rust_checked.contains(f)) {
            Some(format!("function {f:?} checked over the Vesper input only"))
        } else if let Some((span, _)) = vesper_failure_ops(&text)
            .into_iter()
            .find(|(span, ops)| *ops != rust_failure_ops(&c.world, *span))
        {
            Some(format!("function {span:?}'s failing operations"))
        } else if let Some((span, d)) = {
            // The inferred handler effects of the checked functions,
            // computed from those operations.
            let inside = |(s, t): (usize, usize)| checked.iter().any(|&(a, b)| a <= s && t <= b);
            let rows: Vec<_> = vesper_handler_effects(&text)
                .into_iter()
                .filter(|(span, _)| inside(*span))
                .collect();
            let spans: Vec<(usize, usize)> = rows.iter().map(|(span, _)| *span).collect();
            rows.into_iter()
                .zip(rust_handler_effects(&c.world, &spans))
                .find(|(v, r)| v != r)
                .map(|(v, r)| (v.0, format!("vesper {} rust {}", v.1, r.1)))
        } {
            Some(format!("handler {span:?}'s effects: {d}"))
        } else {
            first_difference(&rust_types(&c.world, &checked), &v)
        };
        if let Some(d) = difference {
            bad += 1;
            if shown < 8 {
                shown += 1;
                eprintln!("typing: {} differs at {d}", c.name);
            }
        }
    }
    eprintln!(
        "typing over the Vesper input: {bad} of {worlds} worlds differ; {over_vesper} functions \
         checked (over the Rust input {over_rust})"
    );
    assert_eq!(bad, 0);
    if !sampled() {
        assert!(over_vesper >= MIN_CHECKED, "{over_vesper} checked");
    }
}
