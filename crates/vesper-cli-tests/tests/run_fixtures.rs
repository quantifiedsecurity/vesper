//! Programs whose result `vesper run` prints (#6801, S6): every
//! `tests/run/<family>/*.ves` starts with comment lines, one of them
//! `// output: <text>`, and `vesper run` must exit cleanly and print exactly
//! that text.
//!
//! These are the cases of the Rust conformance tests that `vesper test`
//! cannot hold: the test runner compiles every pure function with a 128-bit
//! parameter or result through Cranelift, which refuses them (the cases would
//! need an `eff [Fail[...]]` row that changes the program), so the result is
//! read from `main` instead.
mod support;

use std::{
    fs,
    path::{Path, PathBuf},
};

/// The comment prefix that names the text `vesper run` must print.
const OUTPUT_PREFIX: &str = "// output: ";

/// The fixture directory, relative to the repository root.
const FIXTURE_ROOT: &str = "tests/run";

/// Every family and the number of fixtures it holds. A lost file fails the
/// count, as `converted.json` does for tests/vesper.
const FAMILIES: &[(&str, usize)] = &[
    ("beacon_prelude", 2),
    ("boxes", 1),
    ("continuation_fission", 1),
    ("early_try", 1),
    ("labelled_values", 2),
    ("out_destinations", 16),
    ("resume_aliases", 2),
    ("run_sites", 1),
    ("vector", 40),
    ("wide_aggregates", 5),
    ("wide_aggregates_division", 92),
    ("wide_division_fusion", 5),
    ("wide_literals", 5),
];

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

/// The text the leading comment lines of `source` expect `main` to print.
fn expected_output(source: &str) -> Option<&str> {
    source
        .lines()
        .take_while(|line| line.starts_with("//"))
        .find_map(|line| line.strip_prefix(OUTPUT_PREFIX))
        .map(str::trim)
}

/// What `vesper run` printed for `path`, and whether it succeeded.
fn printed(path: &Path) -> (bool, String) {
    let out = support::vesper().arg("run").arg(path).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
    )
}

#[test]
fn every_program_prints_its_result() {
    let mut failures = vec![];
    for &(family, count) in FAMILIES {
        let files = fixtures(family);
        assert_eq!(files.len(), count, "{family}: fixtures lost or added");
        for path in files {
            let source = fs::read_to_string(&path).unwrap();
            let name = format!("{family}/{}", path.file_name().unwrap().to_string_lossy());
            let Some(expected) = expected_output(&source) else {
                failures.push(format!("{name}: no `{OUTPUT_PREFIX}<text>` line"));
                continue;
            };
            let (succeeded, output) = printed(&path);
            if !succeeded || output != expected {
                failures.push(format!("{name}: expected {expected:?}, printed {output:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
