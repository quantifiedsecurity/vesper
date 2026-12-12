//! Source tensor type rules through `vesper check` (#6801, S6): the CLI half
//! of `tests/tensor_types_reject.rs` and `tests/tensor_types.rs`.
//!
//! Every file under `tests/fixtures/tensor_types/reject` starts with
//!
//! ```text
//! // expect: <code>
//! // at: <source text the diagnostic span must cover>
//! // message: <substring of the message>
//! ```
//!
//! and `vesper check --json` must report that code, with the message text,
//! on a span covering the `at` text. The accepted fixtures one directory up
//! must check clean. What stays in Rust is the `vesper::tensor_types` API
//! (`analyze`, `active`, wire layouts) and the "every code has a fixture"
//! audit over the Rust code constants.
mod support;

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The fixtures, relative to the repository root.
const FIXTURE_ROOT: &str = "tests/fixtures/tensor_types";

/// Preserve the complete set at the point of the root test migration.
const MIN_REJECTED: usize = 45;

/// The accepted fixtures that sit beside the rejected ones.
const ACCEPTED: [&str; 8] = [
    "attention.ves",
    "generic.ves",
    "layer.ves",
    "pages.ves",
    "projection.ves",
    "quantized.ves",
    "values.ves",
    "wire_flags.ves",
];

/// The diagnostic codes the tensor rules own, `E0761` (kind) to `E0771`
/// (pool), as `vesper::tensor_types::codes` names them.
const TENSOR_CODES: [&str; 11] = [
    "E0761", "E0762", "E0763", "E0764", "E0765", "E0766", "E0767", "E0768", "E0769", "E0770",
    "E0771",
];

fn fixtures_in(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "ves"))
        .collect();
    files.sort();
    files
}

fn header<'a>(source: &'a str, key: &str) -> &'a str {
    source
        .lines()
        .find_map(|line| line.strip_prefix(&format!("// {key}: ")))
        .unwrap_or_else(|| panic!("missing '// {key}:' header"))
}

/// One reported diagnostic: its code, message and the text its span covers.
struct Reported {
    code: String,
    message: String,
    covered: String,
}

fn check_json(path: &Path, source: &str) -> (bool, Vec<Reported>) {
    let out = support::vesper()
        .arg("check")
        .arg(path)
        .arg("--json")
        .output()
        .unwrap();
    let diagnostics: Vec<Value> = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|error| panic!("{}: invalid check JSON: {error}", path.display()));
    let reported = diagnostics
        .iter()
        .map(|d| {
            let offset = |key: &str| {
                d["span"][key]
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or_else(|| panic!("{}: invalid {key} in {d}", path.display()))
            };
            let start = offset("start");
            let end = offset("end");
            Reported {
                code: d["code"].as_str().expect("diagnostic code").to_owned(),
                message: d["message"]
                    .as_str()
                    .expect("diagnostic message")
                    .to_owned(),
                covered: source
                    .get(start..end)
                    .unwrap_or_else(|| panic!("{}: invalid span {start}..{end}", path.display()))
                    .to_owned(),
            }
        })
        .collect();
    (!out.status.success(), reported)
}

#[test]
fn every_rejected_fixture_reports_its_rule_with_a_span() {
    let dir = support::repo_root().join(FIXTURE_ROOT).join("reject");
    let paths = fixtures_in(&dir);
    assert!(paths.len() >= MIN_REJECTED, "{} fixtures", paths.len());
    let mut failures = vec![];
    for path in paths {
        let source = fs::read_to_string(&path).unwrap();
        let (code, at, message) = (
            header(&source, "expect"),
            header(&source, "at"),
            header(&source, "message"),
        );
        let (failed, reported) = check_json(&path, &source);
        let found = reported
            .iter()
            .any(|d| d.code == code && d.message.contains(message) && d.covered.contains(at));
        if !failed || !found {
            let seen: Vec<String> = reported
                .iter()
                .map(|d| format!("{} {:?} at {:?}", d.code, d.message, d.covered))
                .collect();
            failures.push(format!(
                "{}: expected {code} at {at:?} containing {message:?}; found {seen:?}",
                path.display()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn every_tensor_code_has_a_fixture() {
    let dir = support::repo_root().join(FIXTURE_ROOT).join("reject");
    let mut seen = std::collections::BTreeSet::new();
    for path in fixtures_in(&dir) {
        let source = fs::read_to_string(path).unwrap();
        seen.insert(header(&source, "expect").to_string());
    }
    for code in TENSOR_CODES {
        assert!(seen.contains(code), "no fixture for {code}");
    }
}

#[test]
fn the_accepted_fixtures_check_clean() {
    let dir = support::repo_root().join(FIXTURE_ROOT);
    let found: Vec<String> = fixtures_in(&dir)
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(found, ACCEPTED, "accepted fixtures lost or added");
    for name in ACCEPTED {
        let path = dir.join(name);
        let source = fs::read_to_string(&path).unwrap();
        let (failed, reported) = check_json(&path, &source);
        let codes: Vec<&str> = reported.iter().map(|d| d.code.as_str()).collect();
        assert!(!failed && codes.is_empty(), "{name}: {codes:?}");
    }
}
