//! Rejected programs moved off the Rust library tests (#6801, S6): every
//! `tests/reject/<family>/*.ves` starts with comment lines, one of them
//! `// expect: E0xxx`, and `vesper check` must refuse the file with that
//! code among its diagnostics.
//!
//! The cases came from `tests/{dyn_trait,dyn_fn,dyn_box,dyn_effects,
//! source_traits,source_models,bounded_generics,for_sequences,vector,
//! vector_f32,vector_slice_io}.rs`, whose `rejects(source,
//! code)` helper looked for the same code in the Rust checker's
//! diagnostics. `@test(expect_error = ...)` checks one item in isolation, so
//! it cannot state a whole-program rejection such as a missing conformance.
mod support;

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The comment prefix that names the code a fixture must be refused with.
const EXPECT_PREFIX: &str = "// expect: ";

/// The fixture directory, relative to the repository root.
const FIXTURE_ROOT: &str = "tests/reject";

/// Every family and the number of fixtures it holds. A lost file fails
/// the count, as `converted.json` does for tests/vesper.
const FAMILIES: &[(&str, usize)] = &[
    ("bounded_generics", 18),
    ("continuation_fission", 41),
    ("contend_strip", 32),
    ("dyn_box", 12),
    ("dyn_effects", 3),
    ("dyn_fn", 13),
    ("dyn_trait", 24),
    ("out_destinations", 27),
    ("source_models", 4),
    ("source_traits", 31),
    ("vector", 37),
    ("vector_f32", 10),
    ("vector_slice_io", 6),
];

const SEQUENCE_FAMILIES: &[(&str, usize)] = &[("for_sequences", 46)];

fn fixtures(family: &str) -> Vec<PathBuf> {
    let dir = support::repo_root().join(FIXTURE_ROOT).join(family);
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "ves"))
        .collect();
    files.sort();
    files
}

/// The code the leading comment lines of `source` expect.
fn expected_code(source: &str) -> Option<&str> {
    source
        .lines()
        .take_while(|line| line.starts_with("//"))
        .find_map(|line| line.strip_prefix(EXPECT_PREFIX))
        .map(str::trim)
}

fn diagnostics(path: &Path) -> (bool, Value) {
    let out = support::vesper()
        .arg("check")
        .arg(path)
        .arg("--json")
        .output()
        .unwrap();
    (
        !out.status.success(),
        serde_json::from_slice(&out.stdout).unwrap_or(Value::Null),
    )
}

/// The codes `vesper check --json` reports for `path`, and whether it failed.
fn reported(path: &Path) -> (bool, Vec<String>) {
    let (failed, diagnostics) = diagnostics(path);
    let codes = diagnostics
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| d["code"].as_str().map(str::to_string))
        .collect();
    (failed, codes)
}

#[test]
fn suspended_sequence_points_back_to_the_loop_source() {
    let path = Path::new(FIXTURE_ROOT)
        .join("for_sequences")
        .join("generator_reserves_the_named_sequence_throughout_iteration.ves");
    let source = fs::read_to_string(support::repo_root().join(&path)).unwrap();
    let start = source.find("in source {").unwrap() + "in ".len();
    let end = start + "source".len();
    let (failed, rows) = diagnostics(&path);
    assert!(failed);
    assert_eq!(
        rows[0]["related"],
        serde_json::json!([{
            "span":{"start":start, "end":end},
            "message":"this loop iterates the borrowed sequence"
        }])
    );
}

/// The front end transports these as numbers, including compact loan and
/// borrow tags. Check the full decimal encoding before the checker runs.
#[test]
fn sequence_parser_codes_round_trip() {
    for fixture in [
        "generator_lexical_boundaries.ves",
        "generator_lexical_boundaries_5.ves",
        "generator_lexical_boundaries_6.ves",
        "generator_reserves_the_named_sequence_throughout_iteration.ves",
    ] {
        let path = Path::new(FIXTURE_ROOT).join("for_sequences").join(fixture);
        let source = fs::read_to_string(support::repo_root().join(&path)).unwrap();
        let expected = expected_code(&source).unwrap();
        let (failed, codes) = reported(&path);
        assert!(
            failed && codes.iter().any(|code| code == expected),
            "{fixture}: expected rejection with {expected}, got {codes:?}"
        );
    }
}

#[test]
fn whole_program_rejections_report_their_codes() {
    check_families(FAMILIES);
}

#[test]
fn sequence_rejections_report_their_codes() {
    check_families(SEQUENCE_FAMILIES);
}

fn check_families(families: &[(&str, usize)]) {
    let mut failures = vec![];
    for &(family, count) in families {
        let files = fixtures(family);
        assert_eq!(files.len(), count, "{family}: fixtures lost or added");
        for path in files {
            let source = fs::read_to_string(&path).unwrap();
            let name = format!("{family}/{}", path.file_name().unwrap().to_string_lossy());
            let Some(code) = expected_code(&source) else {
                failures.push(format!("{name}: no `{EXPECT_PREFIX}E0xxx` line"));
                continue;
            };
            let (failed, codes) = reported(&path);
            if !failed || !codes.iter().any(|c| c == code) {
                failures.push(format!("{name}: expected {code}, got {codes:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
