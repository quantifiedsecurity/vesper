//! `vesper run` evaluates programs that use `Atomic` (#8178). Each
//! `tests/accept/atomic_run/*.ves` opens with `// prints: N`, the value
//! `main` returns.
mod support;

use std::{fs, path::PathBuf};

/// The fixture directory, relative to the repository root.
const FIXTURE_DIR: &str = "tests/accept/atomic_run";

/// The number of programs in it. A lost file fails the count.
const FIXTURE_COUNT: usize = 4;

/// The marker line that names the value a program prints.
const PRINTS_MARKER: &str = "// prints: ";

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
fn atomic_programs_run_on_the_evaluator() {
    let files = fixtures();
    assert_eq!(files.len(), FIXTURE_COUNT, "fixtures lost or added");
    let mut failures = vec![];
    for path in files {
        let source = fs::read_to_string(&path).unwrap();
        let expected = source
            .lines()
            .find_map(|line| line.strip_prefix(PRINTS_MARKER))
            .unwrap_or_else(|| panic!("{}: no `{PRINTS_MARKER}` line", path.display()))
            .trim()
            .to_string();
        let out = support::vesper().arg("run").arg(&path).output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        if !out.status.success() || stdout.trim() != expected {
            failures.push(format!(
                "{}: expected {expected}, got {:?}\n{}",
                path.display(),
                stdout,
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
