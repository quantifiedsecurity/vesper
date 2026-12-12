//! The Vesper test suite (Rust-exit wave SH6 lane 19, #1414): every `.ves`
//! file under tests/vesper/ passes `vesper test --engines all`, and each
//! converted family still has the cases its `converted.json` records.
//!
//! This is the only Rust in the suite: it runs the CLI so that `cargo test`
//! and `bazel test` run the Vesper tests on every CI platform. The cases
//! themselves are Vesper sources (tests/vesper/README.md); once the Rust
//! compiler retires, CI runs the same command directly.

mod support;

use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    support::repo_root()
}

/// A copy of tests/vesper made of regular files: Bazel's runfiles are
/// symlinks, which `vesper test` never follows.
struct Copy(PathBuf);

impl Copy {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("vesper-suite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy_tree(&root().join("tests/vesper"), &dir.join("vesper"));
        Self(dir)
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        // `metadata` follows the runfiles symlink to the file it names.
        if std::fs::metadata(&path).unwrap().is_dir() {
            copy_tree(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// A package directory takes at most 1024 `.ves` sources (the discovery limit
/// of `vesper test DIR`), so the suite runs one family directory at a time and
/// joins the reports.
const FAMILY_DIR_SOURCES: usize = 1024;

/// The command CI runs, once per family directory of tests/vesper.
fn run_suite() -> Value {
    let copy = Copy::new();
    let mut families: Vec<String> = std::fs::read_dir(copy.0.join("vesper"))
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_str().unwrap().to_string())
        .collect();
    families.sort();
    let mut files: Vec<Value> = Vec::new();
    for family in &families {
        let out = support::vesper()
            .current_dir(&copy.0)
            .args([
                "test",
                &format!("vesper/{family}"),
                "--engines",
                "all",
                "--no-cache",
                "--fuel",
                "200000000",
                "--json",
            ])
            .output()
            .unwrap();
        let report: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "{family}: invalid json ({e})\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        });
        let family_files = report["files"].as_array().unwrap_or_else(|| {
            panic!("{family}: no files in the report (a family holds at most {FAMILY_DIR_SOURCES} sources): {report}")
        });
        for file in family_files {
            let mut file = file.clone();
            let name = file["file"].as_str().unwrap_or("?").to_string();
            file["file"] = Value::from(format!("vesper/{family}/{name}"));
            files.push(file);
        }
    }
    let report = serde_json::json!({ "files": files });
    let failures: Vec<String> = report["files"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|file| {
            let name = file["file"].as_str().unwrap_or("?").to_string();
            let mut failed: Vec<String> = file["tests"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|t| t["passed"] != true)
                .map(|t| format!("{name}: {} ({})", t["name"], t["message"]))
                .collect();
            if let Some(error) = file["error"].as_str() {
                failed.push(format!("{name}: {error}"));
            }
            failed
        })
        .collect();
    assert!(
        failures.is_empty(),
        "the Vesper suite failed:\n{}",
        failures.join("\n")
    );
    report
}

#[test]
// Refused until the Rust-free engine lands (#1996); remove this mark then.
#[should_panic(expected = "`vesper test` is not available in the Rust-free vesper yet")]
fn every_vesper_test_passes_on_every_engine() {
    let report = run_suite();
    // Each converted family keeps the cases the converter wrote.
    let mut per_family: BTreeMap<String, usize> = BTreeMap::new();
    for file in report["files"].as_array().unwrap() {
        let path = file["file"].as_str().unwrap().replace('\\', "/");
        let family = path
            .trim_start_matches("vesper/")
            .split('/')
            .next()
            .unwrap()
            .to_string();
        *per_family.entry(family).or_default() += file["tests"].as_array().unwrap().len();
    }
    let mut families = 0;
    for entry in std::fs::read_dir(root().join("tests/vesper")).unwrap() {
        let dir = entry.unwrap().path();
        let manifest = dir.join("converted.json");
        if !manifest.is_file() {
            continue;
        }
        families += 1;
        let data: Value =
            serde_json::from_str(&std::fs::read_to_string(&manifest).unwrap()).unwrap();
        let family = dir.file_name().unwrap().to_str().unwrap().to_string();
        assert_eq!(
            per_family.get(&family).copied().unwrap_or(0),
            data["cases"].as_u64().unwrap() as usize,
            "{family}: the converter wrote {} cases (converted.json); the suite ran a different number",
            data["cases"]
        );
        // The Rust file a family came from either still exists (both suites
        // run until the flip prunes it) or names no test kept in Rust.
        let from = root().join(data["from"].as_str().unwrap());
        assert!(
            from.is_file() || data["kept_in_rust"].as_array().unwrap().is_empty(),
            "{family}: {} was deleted while converted.json still lists tests kept in Rust",
            data["from"]
        );
    }
    assert!(families > 0, "no converted family under tests/vesper");
}
