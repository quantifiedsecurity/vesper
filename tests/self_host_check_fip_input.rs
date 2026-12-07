//! The input of `@vesper/check-fip` built in Vesper from the source alone
//! (packages/vesper-check-lower-input, fip.ves), in place of the Rust
//! encoding of the Rust checked world (`fip_words::encode_world`).
//!
//! The chain is check-collect, check-world's core typing input, core
//! typing, then the package's context and fip task section; the package
//! runs `@vesper/check-fip` over that stream in-process
//! (`fip_mutants_from_source`). For every corpus file the package does not
//! decline, the diagnostics must be `fip::check_world`'s of the Rust
//! checked world, on the world as written and on each mutant of
//! tests/self_host_check_fip.rs (every function `@fip`; every function
//! `@fip` with every parameter `sink`; every `@fip` flag flipped), which
//! the package applies to its own stream.
//!
//! The streams are not compared byte for byte: the Vesper context writes
//! names and types in symbol and type-id order, the Rust encoder in order
//! of first use, so the same input has other indices.

#[path = "common/check_harness.rs"]
mod check_harness;

use check_harness::*;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use vesper::ast::Pass;
use vesper::check::World;

/// The first word of `fip_mutants_from_source` and of each mutant's
/// answer (lib.ves): the answer follows `PRODUCED`; any other value is a
/// decline reason.
const PRODUCED: u64 = 1;

/// The mutants `fip_mutants_from_source` answers for, the world as written
/// included (fip.ves `fip_mutant_count`).
const MUTANTS: usize = 4;

/// The decline reasons of lib.ves, by code.
const REASONS: [&str; 9] = [
    "check-world declines",
    "",
    "built-in Region (normalized signatures)",
    "a body core typing does not check",
    "core typing skipped or reported",
    "",
    "an unknown type or a wide span",
    "check-collect reports a diagnostic",
    "an integer literal type past 64 bits",
];

/// The decline count key of a world Rust's fip checks panic on.
const RUST_PANICS: u64 = u64::MAX;

fn input_package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-check-lower-input"))
}

/// Mutant `m` of `world` (`mutant` of tests/self_host_check_fip.rs, with 0
/// the world as written; fip.ves applies the same rewrites).
fn mutant(world: &World, m: usize) -> World {
    let mut w = world.clone();
    for f in w.functions.values_mut() {
        match m {
            0 => {}
            1 => f.fip = true,
            2 => {
                f.fip = true;
                for p in &mut f.params {
                    p.pass = Pass::Sink;
                }
            }
            _ => f.fip = !f.fip,
        }
    }
    w
}

/// `fip::check_world` as the Vesper module prints it (`rust_text` of
/// tests/self_host_check_fip.rs).
fn rust_text(world: &World) -> String {
    let mut out = String::new();
    for d in vesper::fip::check_world(world) {
        out += &format!("{} {} {} {}\n", d.code, d.span.start, d.span.end, d.message);
        if let Some(h) = &d.help {
            out += &format!("  help {h}\n");
        }
        for l in &d.related {
            out += &format!("  related {} {} {}\n", l.span.start, l.span.end, l.message);
        }
    }
    out
}

/// The answers of `fip_mutants_from_source`, one per mutant: the
/// diagnostic text, or the mutant's decline code.
fn vesper_answers(words: &[u64]) -> Vec<Result<String, u64>> {
    let mut out = vec![];
    let mut at = 1;
    for _ in 0..MUTANTS {
        let n = words[at] as usize;
        let answer = &words[at + 1..at + 1 + n];
        at += 1 + n;
        out.push(match answer.first() {
            Some(&PRODUCED) => Ok(unpack_text(&answer[1..])),
            code => Err(code.copied().unwrap_or(0)),
        });
    }
    assert_eq!(at, words.len(), "trailing words after the mutants' answers");
    out
}

/// The corpus's single source files (`corpus_paths` of
/// tests/self_host_check_lower_input.rs), in path order and sampled by
/// `CHECK_HARNESS_STRIDE`. Each file is checked as the test reaches it and
/// its world dropped after it: holding every world goes past the test's
/// memory.
fn corpus_paths() -> Vec<std::path::PathBuf> {
    fn walk(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.path());
        for e in entries {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                let skipped = matches!(&*name, "target" | ".git" | "node_modules")
                    || name.starts_with("bazel-")
                    || p.join("Loom.toml").exists();
                if !skipped {
                    walk(&p, files);
                }
            } else if p.extension().is_some_and(|e| e == "ves") {
                files.push(p);
            }
        }
    }
    let mut files = vec![];
    for d in ["tests/fixtures", "examples", "packages", "crates"] {
        walk(&repo().join(d), &mut files);
    }
    files.into_iter().step_by(stride()).collect()
}

fn stride() -> usize {
    std::env::var("CHECK_HARNESS_STRIDE")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1)
}

/// Whether `CHECK_HARNESS_STRIDE` samples the corpus: the coverage floor
/// counts the whole corpus.
fn sampled() -> bool {
    stride() > 1
}

/// The largest source the harness's corpus takes.
const MAX_SOURCE_BYTES: usize = 1 << 20;

/// A corpus file that parses and checks with no diagnostics: its
/// repository-relative name, text and checked world.
fn checked_file(path: &std::path::Path) -> Option<(String, String, World)> {
    let source = std::fs::read_to_string(path).ok()?;
    if source.len() > MAX_SOURCE_BYTES {
        return None;
    }
    let parsed = vesper::parser::parse(&source);
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let checked = quietly(|| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            vesper::check::check(&parsed.module)
        }))
    })
    .ok()?;
    if !checked.diagnostics.is_empty() {
        return None;
    }
    let name = path
        .strip_prefix(repo())
        .unwrap_or(path)
        .display()
        .to_string()
        .replace('\\', "/");
    Some((name, source, checked.world))
}

/// The stack of the thread that checks the corpus (the harness's corpus
/// workers' size: deep programs recurse far).
const CORPUS_STACK_BYTES: usize = 256 << 20;

/// Files of the whole corpus whose fip checks must come from the Vesper
/// input on every mutant: the count measured when the test was written
/// (190 of 237), so a new decline shows up as a failure rather than as
/// quietly lost coverage.
const MATCH_FLOOR: usize = 190;
/// How many differing files the corpus differential prints before it fails.
const MAX_DISPLAYED_DIFFERENCES: usize = 12;

fn reason(code: u64) -> &'static str {
    REASONS
        .get(code as usize)
        .copied()
        .filter(|r| !r.is_empty())
        .unwrap_or("Rust fip checks panic")
}

#[test]
fn fip_checks_from_source_match_rust() {
    std::thread::Builder::new()
        .stack_size(CORPUS_STACK_BYTES)
        .spawn(fip_differential)
        .unwrap()
        .join()
        .unwrap();
}

fn fip_differential() {
    let _quiet = quiet_panics();
    let entry = input_package().entry("fip_mutants_from_source", true);
    let (mut matched, mut diagnostics) = (0usize, 0usize);
    let mut declined: BTreeMap<u64, usize> = BTreeMap::new();
    let mut codes: BTreeMap<String, usize> = BTreeMap::new();
    let mut differ = vec![];
    for path in corpus_paths() {
        let Some((name, source, world)) = checked_file(&path) else {
            continue;
        };
        let Ok(rust) = std::panic::catch_unwind(|| {
            (0..MUTANTS)
                .map(|m| rust_text(&mutant(&world, m)))
                .collect::<Vec<_>>()
        }) else {
            *declined.entry(RUST_PANICS).or_default() += 1;
            continue;
        };
        let words = entry.words(source.as_bytes());
        match words.first() {
            Some(&PRODUCED) => {}
            code => {
                *declined.entry(code.copied().unwrap_or(0)).or_default() += 1;
                continue;
            }
        }
        let answers = vesper_answers(&words);
        // A mutant only rewrites flags and passes: it declines as the world
        // as written does, so the file declines as a whole.
        if let Some(code) = answers.iter().find_map(|a| a.as_ref().err().copied()) {
            assert!(
                answers.iter().all(|a| a.as_ref().err() == Some(&code)),
                "{name}: mutants decline unlike the world as written: {answers:?}"
            );
            *declined.entry(code).or_default() += 1;
            continue;
        }
        let difference = rust
            .iter()
            .zip(&answers)
            .enumerate()
            .find_map(|(m, (r, v))| {
                let v = v.as_ref().expect("produced");
                first_difference(r, v).map(|d| format!("mutant {m} differs at {d}"))
            });
        match difference {
            None => {
                matched += 1;
                for r in &rust {
                    diagnostics += r.lines().count();
                    for l in r.lines() {
                        let code = l.split(' ').next().unwrap_or("");
                        *codes.entry(code.to_string()).or_default() += 1;
                    }
                }
            }
            Some(d) => differ.push(format!("{name}: {d}")),
        }
    }
    let total: usize = declined.values().sum();
    eprintln!(
        "fip input: {matched} match ({diagnostics} diagnostics over {MUTANTS} mutants: \
         {codes:?}), {total} declined, {} differ",
        differ.len()
    );
    for (code, count) in &declined {
        eprintln!("  declined {count}: {} ({code})", reason(*code));
    }
    for d in differ.iter().take(MAX_DISPLAYED_DIFFERENCES) {
        eprintln!("  {d}");
    }
    assert!(differ.is_empty());
    assert!(diagnostics > 0, "no fip diagnostic was compared");
    // The coverage floor counts the whole corpus (BUILD.bazel samples every
    // fourth file, where more files match than decline).
    if sampled() {
        assert!(matched > total, "{matched} match, {total} declined");
    } else {
        assert!(matched >= MATCH_FLOOR, "{matched} match, {total} declined");
    }
}

/// The decline code of a world check-collect reports a diagnostic for
/// (lib.ves `DECLINED_COLLECT`).
const DECLINED_COLLECT: u64 = 7;
/// The decline code of a context holding an integer literal type past 64
/// bits (lib.ves `DECLINED_WIDE_LITERAL`).
const DECLINED_WIDE_LITERAL: u64 = 8;

#[test]
fn rejected_and_wide_literal_sources_are_declined() {
    let input = input_package().entry("fip_input_words", true);
    let check = input_package().entry("fip_from_source", true);
    let duplicate = "fn f() -> i64 { 1 }\nfn f() -> i64 { 2 }\nfn main() -> i64 { f() }\n";
    let wide = "fn main() -> i128 { let x = 18446744073709551616; x }\n";
    for (source, code) in [(duplicate, DECLINED_COLLECT), (wide, DECLINED_WIDE_LITERAL)] {
        for entry in [&input, &check] {
            assert_eq!(
                entry.words(source.as_bytes()).first(),
                Some(&code),
                "{source}"
            );
        }
    }
}

/// `fip_from_source` over `@fip` sources: the diagnostics of
/// `fip::check_world` on the Rust checked world, clean and not.
#[test]
fn fip_from_source_of_fip_sources() {
    let check = input_package().entry("fip_from_source", true);
    let clean = "enum List { Nil, Cons(i64, Box[List]) }
@fip fn bump(sink l: List) -> List {
    match l {
        List::Nil => List::Nil,
        List::Cons(x, Box(rest)) => List::Cons(wrapping_add(x, 1), Box::new(bump(rest))),
    }
}
fn main() -> i64 { 0 }
";
    let caller = "fn make() -> Box[i64] { Box::new_in_caller(1) }\nfn main() -> i64 { 0 }\n";
    for source in [clean, caller] {
        let parsed = vesper::parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let world = vesper::check::check(&parsed.module).world;
        let words = check.words(source.as_bytes());
        assert_eq!(words.first(), Some(&PRODUCED), "{source}");
        assert_eq!(unpack_text(&words[1..]), rust_text(&world), "{source}");
    }
}
