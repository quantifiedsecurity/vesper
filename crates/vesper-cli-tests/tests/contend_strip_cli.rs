//! `[M-ContendStrip]` at a sharing boundary (manuscript 4.5, #8148). Each
//! `tests/accept/contend_strip/*.ves` states a contract that holds only if the
//! checker keeps the facts the rule keeps, and `vesper check` must accept it.
//! The programs it must refuse are the family `contend_strip` in
//! `tests/reject`, replayed by `tests/cli/fixtures`.
mod support;

use serde_json::Value;
use std::{fs, path::PathBuf};

/// The fixture directory, relative to the repository root.
const FIXTURE_DIR: &str = "tests/accept/contend_strip";

/// The number of programs in it. A lost file fails the count.
const FIXTURE_COUNT: usize = 38;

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

/// How many programs the decline directory holds.
const DECLINE_COUNT: usize = 18;

/// The reason `vesper check` gives when the contract pass declines.
const DECLINE_REASON: &str = "source-contracts";

#[test]
fn programs_the_model_does_not_cover_stay_undecided() {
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
    assert_eq!(seen, DECLINE_COUNT, "fixtures lost or added");
}

/// Package sources, relative to the repository root. `Pulse::scope` comes from
/// `@vesper-std/core`, so these run as packages that depend on it.
const PACKAGE_DIR: &str = "tests/package/contend_strip";

/// The refinement failure the reject package must report.
const REFINEMENT_CODE: &str = "E1599";

/// Run one package source: a manifest that depends on the repository's std
/// core, and the file as its `main.ves`.
fn check_package(file: &str) -> (bool, String) {
    let root = support::repo_root();
    let dir = std::env::temp_dir().join(format!(
        "vesper-contend-strip-{}-{file}",
        std::process::id()
    ));
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Loom.toml"),
        format!(
            "[package]\nname = \"@probe/contend-strip\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\
             capability_ceiling = [\"Fail\", \"Alloc\"]\n\n[dependencies]\n\
             \"@vesper-std/core\" = {{ version = \"^0.1\", path = \"{}\" }}\n",
            root.join("packages/vesper-std/core")
                .to_string_lossy()
                .replace('\\', "/")
        ),
    )
    .unwrap();
    fs::copy(
        root.join(PACKAGE_DIR).join(format!("{file}.ves")),
        dir.join("src/main.ves"),
    )
    .unwrap();
    let out = support::vesper().arg("check").arg(&dir).output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
    (out.status.success(), text)
}

#[test]
fn a_scope_keeps_the_fact_no_child_can_write() {
    let (ok, text) = check_package("scope_keeps_the_immutable_fact");
    assert!(ok, "{text}");
}

#[test]
fn a_scope_forgets_the_content_of_a_cell_its_children_write() {
    let (ok, text) = check_package("scope_forgets_the_cells");
    assert!(!ok && text.contains(REFINEMENT_CODE), "{text}");
}
