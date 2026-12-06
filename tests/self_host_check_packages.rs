//! #5978: `@vesper/check-diagnostics` over the merged module of a package
//! graph against Rust's `check::check` of the module `packages::load`
//! assembles.
//!
//! For every Loom package under `tests/fixtures` and `examples` that loads
//! clean, the Rust loader reads the graph, the Vesper assembler
//! (`@vesper/check-names-packages`) merges its modules and the checker
//! answers over the joined sources, as the driver's package check does
//! (tests/harness/check_package_harness). The answer either declines with
//! a reason or gives the diagnostics, whose every field must equal Rust's.
//! `MIN_CERTIFIED` packages must be computed, counting a package the chain
//! finds clean up to the post-checks Rust also runs.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use vesper::packages;

#[path = "common/check_harness.rs"]
mod check_harness;
use check_harness::*;

const HARNESS: &str = "tests/harness/check_package_harness";
const ENTRY: &str = "package_fields_packed";
/// Set to print each package's answer beside Rust's rows.
const HARNESS_VERBOSE: &str = "CHECK_HARNESS_VERBOSE";
/// The first byte of the answer: the diagnostics, or the reason it declined.
const FIELDS_TAG: u8 = b'F';
const DECLINED_TAG: u8 = b'X';
/// The reason of a chain that finds the front end clean and leaves the
/// post-checks to Rust.
const CERTIFIED: &str = "post-checks";
/// The fewest packages the chain computes (rows or a clean front end).
const MIN_CERTIFIED: usize = 22;
/// The corpus roots, and the packages of this test alone (outside the
/// fixtures, so the other differentials' corpora do not hold them).
const ROOTS: [&str; 3] = [
    "tests/fixtures",
    "examples",
    "tests/harness/check_package_cases",
];

fn entry() -> &'static Entry {
    static ENTRY_CELL: OnceLock<Entry> = OnceLock::new();
    ENTRY_CELL.get_or_init(|| Package::load(HARNESS).entry(ENTRY, true))
}

/// Every package directory (a `Loom.toml`) under the corpus roots, in path
/// order.
fn package_dirs() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                if p.join("Loom.toml").exists() {
                    out.push(p.clone());
                }
                walk(&p, out);
            }
        }
    }
    let mut dirs = vec![];
    for root in ROOTS {
        walk(&repo().join(root), &mut dirs);
    }
    dirs
}

/// `push_diag_fields` of the hybrid's driver for Rust's diagnostics, after
/// the count.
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

/// What the Vesper chain answered for a package.
enum Answer {
    Fields(Vec<u8>),
    Declined(String),
}

fn vesper(graph: &[u8], joined: &str) -> Answer {
    let mut input = (graph.len() as u64).to_le_bytes().to_vec();
    input.extend_from_slice(graph);
    input.extend_from_slice(joined.as_bytes());
    let text = entry().words(&input);
    let len = text[0] as usize;
    let mut bytes: Vec<u8> = text[1..].iter().flat_map(|w| w.to_le_bytes()).collect();
    bytes.truncate(len);
    match bytes.split_first() {
        Some((&FIELDS_TAG, rest)) => Answer::Fields(rest.to_vec()),
        Some((&DECLINED_TAG, rest)) => Answer::Declined(String::from_utf8_lossy(rest).into_owned()),
        _ => panic!("no tag: {bytes:?}"),
    }
}

/// The package at `dir` as both sides read it, or `None` when it does not
/// load clean or the Vesper assembler does not cover it.
fn load(dir: &Path) -> Option<(Vec<u8>, String, Vec<vesper::ast::Diagnostic>)> {
    let loading = packages::read_for_target(dir, None, false, false).ok()?;
    let input = loading.assembly_input()?;
    let assembled = loading.assemble();
    if !assembled.ok() || !assembled.vsys.is_empty() {
        return None;
    }
    let joined = assembled.sources.combined();
    let checked = std::panic::catch_unwind(|| vesper::check::check(&assembled.module)).ok()?;
    Some((input, joined, checked.diagnostics))
}

#[test]
fn package_diagnostics_match_rust_or_decline() {
    let _quiet = quiet_panics();
    let verbose = std::env::var_os(HARNESS_VERBOSE).is_some();
    let mut matched = 0;
    let mut certified = 0;
    let mut declined: BTreeMap<String, usize> = BTreeMap::new();
    let mut differ = vec![];
    let mut left_out = 0;
    for dir in package_dirs() {
        let name = dir
            .strip_prefix(repo())
            .unwrap_or(&dir)
            .display()
            .to_string();
        let Some((graph, joined, rust)) = load(&dir) else {
            left_out += 1;
            continue;
        };
        let answer = std::panic::catch_unwind(|| vesper(&graph, &joined));
        match answer {
            Ok(Answer::Fields(fields)) => {
                if fields == hybrid_fields(&rust) {
                    matched += 1;
                } else {
                    differ.push(format!("{name}: rust {rust:?}"));
                }
            }
            Ok(Answer::Declined(reason)) => {
                if verbose {
                    eprintln!(
                        "{name}: declined {reason}; rust reports {} rows",
                        rust.len()
                    );
                }
                if reason == CERTIFIED && rust.is_empty() {
                    certified += 1;
                }
                *declined.entry(reason).or_default() += 1;
            }
            Err(_) => differ.push(format!("{name}: the chain panicked")),
        }
    }
    eprintln!(
        "package corpus: {matched} match, {certified} clean to the post-checks, {} declined, {} differ, {left_out} left out",
        declined.values().sum::<usize>(),
        differ.len()
    );
    for (reason, n) in &declined {
        eprintln!("  declined {reason}: {n}");
    }
    assert!(differ.is_empty(), "{differ:#?}");
    assert!(
        matched + certified >= MIN_CERTIFIED,
        "{matched} + {certified} computed: {declined:?}"
    );
}
