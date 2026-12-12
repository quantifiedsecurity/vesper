mod support;

use serde_json::Value;

/// The evaluator fuel of one test. The collections tests run on the evaluator
/// (their native batch holds aggregate values) and `internal_split` needs more
/// than the default 1,000,000 steps.
const TEST_FUEL: &str = "4000000";

/// The evaluator fuel of the std package tests: the model tests (arena, graph,
/// intern, sort; #6846) run whole programs; the heaviest needs under 20 million
/// steps, so this leaves 10 times that.
const MODEL_FUEL: &str = "200000000";

fn run_suites(suites: &[(&str, u64)]) {
    run_suites_with_fuel(suites, TEST_FUEL);
}

fn run_suites_with_fuel(suites: &[(&str, u64)], fuel: &str) {
    for &(path, count) in suites {
        let output = support::vesper()
            .args(["test", path, "--no-cache", "--json", "--fuel", fuel])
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
// Refused until the Rust-free engine lands (#1996); remove this mark then.
#[should_panic(expected = "`vesper test` is not available in the Rust-free vesper yet")]
fn standard_library_packages() {
    run_suites(&[
        ("packages/vesper-std/collections", 71),
        ("packages/vesper-std/fmt", 90),
        ("packages/vesper-std/graph", 80),
        ("packages/vesper-std/hash", 45),
        ("packages/vesper-std/sort", 82),
        ("packages/vesper-std/sugar", 7),
    ]);
}

#[test]
// Refused until the Rust-free engine lands (#1996); remove this mark then.
#[should_panic(expected = "`vesper test` is not available in the Rust-free vesper yet")]
fn standard_library_models() {
    run_suites_with_fuel(&[("packages/vesper-std/tests", 16)], MODEL_FUEL);
}

#[test]
// Refused until the Rust-free engine lands (#1996); remove this mark then.
#[should_panic(expected = "`vesper test` is not available in the Rust-free vesper yet")]
fn front_end() {
    run_suites(&[("packages/vesper-front/src/lib.ves", 36)]);
}

#[test]
// Refused until the Rust-free engine lands (#1996); remove this mark then.
#[should_panic(expected = "`vesper test` is not available in the Rust-free vesper yet")]
fn ast_lowering() {
    run_suites(&[("packages/vesper-ast/src/lib.ves", 15)]);
}

#[test]
// Refused until the Rust-free engine lands (#1996); remove this mark then.
#[should_panic(expected = "`vesper test` is not available in the Rust-free vesper yet")]
fn ported_crate_packages() {
    run_suites(&[
        ("crates/vesper-semver/vesper", 83),
        ("crates/vesper-prism-h3/vesper", 22),
    ]);
}
