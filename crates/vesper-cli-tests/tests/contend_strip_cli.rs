//! `[M-ContendStrip]` at a sharing boundary (manuscript 4.5, #8148). Each
//! `tests/accept/contend_strip/*.ves` states a contract that holds only if the
//! checker keeps the facts the rule keeps, and `vesper check` must accept it.
//! The programs it must refuse are the family `contend_strip` in
//! `tests/reject` (`reject_fixtures.rs`).
mod support;

use serde_json::Value;
use std::{fs, path::PathBuf};

/// The fixture directory, relative to the repository root.
const FIXTURE_DIR: &str = "tests/accept/contend_strip";

/// The number of programs in it. A lost file fails the count.
const FIXTURE_COUNT: usize = 8;

fn fixtures() -> Vec<PathBuf> {
    let dir = support::repo_root().join(FIXTURE_DIR);
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "ves"))
        .collect();
    files.sort();
    files
}

#[test]
fn facts_that_follow_without_the_cells_survive_a_sharing_boundary() {
    let files = fixtures();
    assert_eq!(files.len(), FIXTURE_COUNT, "fixtures lost or added");
    let mut failures = vec![];
    for path in files {
        let out = support::vesper()
            .arg("check")
            .arg(&path)
            .arg("--json")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let rows: Vec<Value> = if stdout.trim().is_empty() {
            vec![]
        } else {
            serde_json::from_str(stdout.trim()).unwrap_or_default()
        };
        if !out.status.success() || !rows.is_empty() {
            failures.push(format!(
                "{}: {rows:?}\n{}",
                path.display(),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Programs the prover must leave undecided, relative to the repository root.
const DECLINE_DIR: &str = "tests/decline/contend_strip";

/// The reason `vesper check` gives when the contract pass declines.
const DECLINE_REASON: &str = "source-contracts";

#[test]
fn a_program_defined_worker_function_has_no_model() {
    let dir = support::repo_root().join(DECLINE_DIR);
    let mut seen = 0;
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "ves") {
            continue;
        }
        seen += 1;
        let out = support::vesper().arg("check").arg(&path).output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !out.status.success() && text.contains(DECLINE_REASON),
            "{}: expected a {DECLINE_REASON} decline, got {text}",
            path.display()
        );
    }
    assert_eq!(seen, 1, "fixtures lost or added");
}
