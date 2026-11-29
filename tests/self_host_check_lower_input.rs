//! #1179 Stage 2 slice 4f: the Place IR lowering input built in Vesper from
//! the source alone (packages/vesper-check-lower-input), in place of the
//! Rust encoding of the Rust checked world (`lower_input` of
//! tests/common/ir_lower_words.rs).
//!
//! The chain is check-collect, check-world's core typing input, core
//! typing, then the package's context and lowering section. For every
//! corpus file the package does not decline, `@vesper/place-ir-lower`
//! lowers the Vesper stream, and
//!
//! - the program must be `Debug`-equal, function by function, to Rust's
//!   `ir::lower_world` of the checked world, with the same functions;
//! - `@vesper/ir-check` over that program must report what
//!   `ir_check::validate` reports over Rust's (none: the corpus is clean).
//!
//! The streams are not compared byte for byte: the Vesper context writes
//! names and types in symbol and type-id order, the Rust encoder in order
//! of first use, so the same input has other indices.

#[path = "common/check_harness.rs"]
mod check_harness;
#[path = "common/check_words.rs"]
mod check_words;
#[path = "common/ir_words.rs"]
mod ir_words;

use check_harness::*;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use vesper::ir::Program;

/// The first word of `lower_input_words` (lib.ves): the stream follows
/// `PRODUCED`; any other value is a decline reason.
const PRODUCED: u64 = 1;

/// The decline reasons of lib.ves, by code.
const REASONS: [&str; 9] = [
    "check-world declines",
    "",
    "built-in Region (normalized signatures)",
    "a body core typing does not check",
    "core typing skipped or reported",
    "a closure or handler",
    "an unknown type or a wide span",
    "check-collect reports a diagnostic",
    "an integer literal type past 64 bits",
];

fn input_package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-check-lower-input"))
}

fn lower_package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-place-ir-lower"))
}

fn check_package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-ir-check"))
}

/// The Vesper lowering input of `source`, or its decline code.
fn vesper_input(entry: &Entry, source: &str) -> Result<Vec<u8>, u64> {
    let words = entry.words(source.as_bytes());
    match words.first() {
        Some(&PRODUCED) => Ok(words[1..].iter().flat_map(|w| w.to_le_bytes()).collect()),
        Some(&code) => Err(code),
        None => Err(0),
    }
}

/// The corpus files (single sources) with their text.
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
fn lowering_over_vesper_input_matches_rust() {
    let _quiet = quiet_panics();
    let input = input_package().entry("lower_input_words", true);
    let lower = lower_package().entry("ir_lower_words", true);
    let check = check_package().entry("check_ir_words", true);
    let (mut matched, mut functions) = (0usize, 0usize);
    let mut declined: BTreeMap<u64, usize> = BTreeMap::new();
    let mut differ = vec![];
    for (c, source) in corpus_files() {
        let Ok(rust) = std::panic::catch_unwind(|| vesper::ir::lower_world(&c.world)) else {
            *declined.entry(u64::MAX).or_default() += 1;
            continue;
        };
        let bytes = match vesper_input(&input, &source) {
            Ok(bytes) => bytes,
            Err(code) => {
                *declined.entry(code).or_default() += 1;
                continue;
            }
        };
        let words = lower.words(&bytes);
        let n = words.len();
        let skipped = words[n - 1];
        let program = ir_words::decode_program(&words, &ir_words::Pool::default());
        let difference = if skipped != 0 {
            Some(format!("{skipped} functions skipped"))
        } else if let Some(name) = rust
            .functions
            .keys()
            .chain(program.functions.keys())
            .find(|k| rust.functions.contains_key(*k) != program.functions.contains_key(*k))
        {
            Some(format!("function {name} lowered by one side only"))
        } else if let Some((name, d)) = rust.functions.iter().find_map(|(name, r)| {
            let v = &program.functions[name];
            first_difference(&format!("{r:#?}"), &format!("{v:#?}")).map(|d| (name, d))
        }) {
            Some(format!("function {name} differs at {d}"))
        } else {
            ir_check_difference(&check, c, &rust, &program)
        };
        match difference {
            None => {
                matched += 1;
                functions += program.functions.len();
            }
            Some(d) => differ.push(format!("{}: {d}", c.name)),
        }
    }
    let total: usize = declined.values().sum();
    eprintln!(
        "lowering input: {matched} match ({functions} functions), {total} declined, {} differ",
        differ.len()
    );
    for (code, count) in &declined {
        let reason = REASONS
            .get(*code as usize)
            .copied()
            .unwrap_or("Rust lowering panics");
        eprintln!("  declined {count}: {reason}");
    }
    for d in differ.iter().take(12) {
        eprintln!("  {d}");
    }
    assert!(differ.is_empty());
    // A coverage floor on the whole corpus (BUILD.bazel samples every
    // fourth file): more files lowered from the Vesper input than declined.
    if !sampled() {
        assert!(matched > total, "{matched} match, {total} declined");
    }
}

/// `@vesper/ir-check` over the Vesper program against `ir_check::validate`
/// over Rust's.
fn ir_check_difference(
    check: &Entry,
    c: &Case,
    rust: &Program,
    program: &Program,
) -> Option<String> {
    let expected = vesper::ir_check::validate(&c.world, rust);
    let Some(input) = check_words::ir_input(&c.world, program) else {
        // A literal past 64 bits: the census IR encoding refuses Rust's
        // program too, so the check stays Rust's (the programs are equal).
        return check_words::ir_input(&c.world, rust)
            .is_some()
            .then(|| "the IR check input is not encodable".into());
    };
    let found = check_words::decode_diagnostics(&check.words(&input));
    (found != expected).then(|| format!("IR check: rust {expected:?}, vesper {found:?}"))
}

/// Whether `CHECK_HARNESS_STRIDE` samples the corpus: the coverage floor
/// counts the whole corpus.
fn sampled() -> bool {
    std::env::var("CHECK_HARNESS_STRIDE")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .is_some_and(|n| n > 1)
}

/// The decline code of a world check-collect reports a diagnostic for
/// (lib.ves `DECLINED_COLLECT`).
const DECLINED_COLLECT: u64 = 7;
/// The decline code of a context holding an integer literal type past 64
/// bits (lib.ves `DECLINED_WIDE_LITERAL`).
const DECLINED_WIDE_LITERAL: u64 = 8;

#[test]
fn rejected_and_wide_literal_sources_are_declined() {
    let input = input_package().entry("lower_input_words", true);
    let duplicate = "fn f() -> i64 { 1 }\nfn f() -> i64 { 2 }\nfn main() -> i64 { f() }\n";
    let wide = "fn main() -> i128 { let x = 18446744073709551616; x }\n";
    for (source, code) in [(duplicate, DECLINED_COLLECT), (wide, DECLINED_WIDE_LITERAL)] {
        assert_eq!(vesper_input(&input, source).err(), Some(code), "{source}");
    }
}
