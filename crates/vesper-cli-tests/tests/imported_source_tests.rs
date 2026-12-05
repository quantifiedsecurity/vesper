mod support;

use serde_json::Value;

/// The evaluator fuel of one test. The collections tests run on the evaluator
/// (their native batch holds aggregate values) and `internal_split` needs more
/// than the default 1,000,000 steps.
const TEST_FUEL: &str = "4000000";

fn run_suites(suites: &[(&str, u64)]) {
    for &(path, count) in suites {
        let output = support::vesper()
            .args(["test", path, "--no-cache", "--json", "--fuel", TEST_FUEL])
            .output()
            .unwrap();
        let report: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
            panic!(
                "{path}: {err}\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        });
        assert!(output.status.success(), "{path}: {report}");
        assert_eq!(report["total"].as_u64(), Some(count), "{path}: {report}");
    }
}

#[test]
fn standard_library_packages() {
    run_suites(&[
        ("packages/vesper-std/collections", 71),
        ("packages/vesper-std/fmt", 90),
        ("packages/vesper-std/graph", 80),
        ("packages/vesper-std/hash", 45),
        ("packages/vesper-std/sort", 82),
        ("packages/vesper-std/sugar", 7),
        ("packages/vesper-std/tests", 5),
    ]);
}

#[test]
fn front_end() {
    run_suites(&[("packages/vesper-front/src/lib.ves", 36)]);
}

#[test]
fn ast_lowering() {
    run_suites(&[("packages/vesper-ast/src/lib.ves", 15)]);
}

#[test]
fn ported_crate_packages() {
    run_suites(&[
        ("crates/vesper-semver/vesper", 83),
        ("crates/vesper-prism-h3/vesper", 22),
    ]);
}
