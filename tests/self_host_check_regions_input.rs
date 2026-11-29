//! The input of `@vesper/check-regions-seqs`' world task built in Vesper
//! from the source alone (packages/vesper-check-lower-input, regions.ves),
//! in place of the Rust encoding of the Rust checked world (`world_input`
//! of tests/self_host_check_regions_seqs.rs).
//!
//! The chain is check-collect, check-world's core typing input, core
//! typing, then the package's context and lane 9 world section; the
//! package runs the world task (`seq::check_world` then
//! `tiled::check_world_adts`) over that stream in-process
//! (`regions_mutants_from_source`). For every corpus file the package does
//! not decline, the diagnostics must be Rust's of the Rust checked world,
//! on the world as written and on each mutant of
//! tests/self_host_check_regions_seqs.rs (`Slice[T]` moved into
//! signatures and fields; two rotations of tile widths and field
//! temperatures), which the package applies to its own stream.
//!
//! The streams are not compared byte for byte: the Vesper context writes
//! names and types in symbol and type-id order, the Rust encoder in order
//! of first use, so the same input has other indices.

#[path = "common/check_harness.rs"]
mod check_harness;

use check_harness::*;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use vesper::ast::{Diagnostic, FieldTemperature, Pass, Type};
use vesper::check::World;
use vesper::{seq, tiled};

/// The first word of `regions_mutants_from_source` and of each mutant's
/// answer (lib.ves): the answer follows `PRODUCED`; any other value is a
/// decline reason.
const PRODUCED: u64 = 1;

/// The mutants `regions_mutants_from_source` answers for, the world as
/// written included (regions.ves `regions_mutant_count`).
const MUTANTS: usize = 4;

/// The decline reasons of lib.ves, by code (codes 5 and 9 to 11 belong to
/// the lowering and the IR check, which this stream does not reach).
const REASONS: [&str; 14] = [
    "check-world declines",
    "",
    "built-in Region (normalized signatures)",
    "",
    "core typing skipped or reported",
    "",
    "an unknown type or a wide span",
    "check-collect reports a diagnostic",
    "an integer literal type past 64 bits",
    "",
    "",
    "",
    "ADTs that do not line up with their declarations",
    "a tile width past the tile word",
];

/// The decline count key of a world Rust's world rules panic on.
const RUST_PANICS: u64 = u64::MAX;

fn input_package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-check-lower-input"))
}

fn named(n: &str, args: Vec<Type>) -> Type {
    Type::Named(n.into(), args)
}

/// The functions' rotation of mutant 1 (`j % 4`) and the stride of the
/// ADTs whose first field it rewrites.
const FN_RULES: usize = 4;
const ADT_SLICE_STRIDE: usize = 3;
/// The ADTs' rotation of mutants 2 and 3 (`(k + m) % 5`) and the field
/// temperature rotation (`(x + k) % 3`).
const TILE_RULES: usize = 5;
const TEMP_RULES: usize = 3;

/// Mutant `m` of `w` (`world_mutant` of tests/self_host_check_regions_seqs.rs,
/// with 0 the world as written; regions.ves applies the same rewrites).
fn world_mutant(w: &World, m: usize) -> World {
    let mut w = w.clone();
    let slice = |t: &Type| named("Slice", vec![t.clone()]);
    match m {
        1 => {
            for (j, f) in w.functions.values_mut().enumerate() {
                match (j % FN_RULES, f.params.first_mut()) {
                    (0, Some(p)) => p.ty = slice(&p.ty),
                    (1, Some(p)) => {
                        p.ty = slice(&p.ty);
                        p.pass = Pass::Sink;
                    }
                    (3, Some(p)) => p.ty = slice(&slice(&p.ty)),
                    _ => f.result = Type::Tuple(vec![slice(&Type::named("u8")), f.result.clone()]),
                }
            }
            for (k, a) in w.adts.values_mut().enumerate() {
                if k % ADT_SLICE_STRIDE == 0
                    && let Some(f) = a.variants.iter_mut().flat_map(|v| &mut v.fields).next()
                {
                    f.ty = named("ChunkSeq", vec![slice(&f.ty)]);
                }
            }
        }
        2 | 3 => {
            let temps = [
                None,
                Some(FieldTemperature::Hot),
                Some(FieldTemperature::Cold),
            ];
            for (k, a) in w.adts.values_mut().enumerate() {
                let k = k + m;
                a.tile_width = match k % TILE_RULES {
                    0 => Some(8),
                    1 => Some(12),
                    2 => Some(16),
                    3 => None,
                    _ => Some(64),
                };
                for (x, f) in a
                    .variants
                    .iter_mut()
                    .flat_map(|v| &mut v.fields)
                    .enumerate()
                {
                    f.temperature = match k % TILE_RULES {
                        3 => (x == 0).then_some(FieldTemperature::Hot),
                        4 => Some(FieldTemperature::Cold),
                        _ => temps[(x + k) % TEMP_RULES],
                    };
                }
            }
        }
        _ => {}
    }
    w
}

fn diag_line(d: &Diagnostic) -> String {
    assert!(d.related.is_empty(), "{d:?}");
    format!(
        "{}|{}|{}|{}|{}\n",
        d.code,
        d.message,
        d.help.as_deref().unwrap_or(""),
        d.span.start,
        d.span.end
    )
}

/// The world task's text of `w` (`world_text` of
/// tests/self_host_check_regions_seqs.rs).
fn rust_text(w: &World) -> String {
    let mut o = String::new();
    for d in seq::check_world(w) {
        o += &diag_line(&d);
    }
    for d in tiled::check_world_adts(w) {
        o += &diag_line(&d);
    }
    o
}

/// The answers of `regions_mutants_from_source`, one per mutant: the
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
/// tests/self_host_check_fip_input.rs), in path order and sampled by
/// `CHECK_HARNESS_STRIDE`. Each file is checked as the test reaches it and
/// its world dropped after it.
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

/// Files of the whole corpus whose world task diagnostics must come from
/// the Vesper input on every mutant: the count measured when the test was
/// written (190 of 237), so a new decline shows up as a failure rather
/// than as quietly lost coverage.
const MATCH_FLOOR: usize = 190;
/// How many differing files the corpus differential prints before it fails.
const MAX_DISPLAYED_DIFFERENCES: usize = 12;
/// The diagnostic codes the mutants must make fire over the corpus.
const FIRED_CODES: [&str; 4] = ["E1501", "E1502", "E1503", "E1520"];

fn reason(code: u64) -> &'static str {
    REASONS
        .get(code as usize)
        .copied()
        .filter(|r| !r.is_empty())
        .unwrap_or("Rust world rules panic")
}

#[test]
fn regions_world_from_source_matches_rust() {
    std::thread::Builder::new()
        .stack_size(CORPUS_STACK_BYTES)
        .spawn(regions_differential)
        .unwrap()
        .join()
        .unwrap();
}

fn regions_differential() {
    let _quiet = quiet_panics();
    let entry = input_package().entry("regions_mutants_from_source", true);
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
                .map(|m| rust_text(&world_mutant(&world, m)))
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
        // A mutant only rewrites types, passes, tile widths and
        // temperatures: it declines as the world as written does, so the
        // file declines as a whole.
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
                        let code = l.split('|').next().unwrap_or("");
                        *codes.entry(code.to_string()).or_default() += 1;
                    }
                }
            }
            Some(d) => differ.push(format!("{name}: {d}")),
        }
    }
    let total: usize = declined.values().sum();
    eprintln!(
        "regions input: {matched} match ({diagnostics} diagnostics over {MUTANTS} mutants: \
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
    for code in FIRED_CODES {
        assert!(codes.contains_key(code), "{code} never fired: {codes:?}");
    }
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
    let input = input_package().entry("regions_input_words", true);
    let check = input_package().entry("regions_from_source", true);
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

/// `regions_from_source` over sources the world rules accept: the
/// diagnostics of the Rust checked world (none), the tiled struct's spans
/// and temperatures included.
#[test]
fn regions_from_source_of_clean_sources() {
    let check = input_package().entry("regions_from_source", true);
    let tiled = "tiled(8) struct P { hot x: u64, cold name: String }
fn sum(in s: Slice[u64]) -> u64 { 0 }
fn main() -> i64 { 0 }
";
    let plain = "struct Q { a: u64 }\nenum E { A, B(u64) }\nfn main() -> i64 { 0 }\n";
    for source in [tiled, plain] {
        let parsed = vesper::parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let words = check.words(source.as_bytes());
        assert_eq!(words.first(), Some(&PRODUCED), "{source}");
        assert_eq!(
            unpack_text(&words[1..]),
            rust_text(&checked.world),
            "{source}"
        );
    }
}
