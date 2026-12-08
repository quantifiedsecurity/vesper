//! `vesper test` of the Rust-free `vesper` (packages/vesper-cli, whose
//! `@vesper/test-engine` runs the unit tests of a standalone file on the
//! Vesper evaluator, #6606) against the shipped compiler.
//!
//! Stage B builds `@vesper/cli` into a component that runs in process under
//! Wasmtime, as in `cli_front.rs`. Each case runs both compilers with the
//! same arguments in a scratch directory. An answer that says `vesper test`
//! is not in the Rust-free `vesper` yet is a decline; every other answer must
//! equal the shipped compiler's byte for byte: exit status, stdout and
//! stderr, after one documented exception. The Rust-free `vesper` has no
//! JIT, so it reports every test on the `evaluator` engine with no
//! `fallback_reason` (Matt, 2026-12-08); the shipped compiler's `jit` engine
//! and its fallback reasons are rewritten the same way before the compare.
//!
//! The cases are the sources of [`SOURCES`] with their options, every
//! standalone source of tests/vesper, and the usage and error cases of the
//! option layer. The reference compiler is [`REFERENCE_ENV`]; without it the
//! test says so and passes, unless it runs under Bazel.
mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use support::cli::Answer;
use support::*;

/// The shipped `vesper` to compare with.
const REFERENCE_ENV: &str = "VESPER";
/// The reference compiler already built by the scheduled bootstrap job.
const DEFAULT_COMPILER_ENV: &str = "VESPER_DEFAULT_COMPILER";
/// Runs only the cases whose label contains this text (development).
const ONLY_ENV: &str = "VESPER_TEST_ENGINE_ONLY";
/// Prints the Rust-free answers without a reference compiler (development).
const SHOW_ENV: &str = "VESPER_TEST_ENGINE_SHOW";
/// The Rust-free `vesper`, relative to the repository.
const CLI_PACKAGE: &str = "packages/vesper-cli";
/// The rest of the engine refusal after `vesper test`.
const TEST_REFUSED: &str = "vesper: `vesper test` is not available in the Rust-free vesper yet: its engine is still the Rust compiler's (#1996)\n";
/// The directory of the Vesper test suite, relative to the repository.
const SUITE_ROOT: &str = "tests/vesper";
/// Cases whose answers are shown when they differ.
const MAX_SHOWN: usize = 8;
/// The fewest answered (not declined) cases the gate accepts: the
/// slice-1 sources under their options.
const MIN_ANSWERED: usize = 20;
/// The engine the shipped compiler reports for a test its JIT runs, and the
/// one the Rust-free `vesper` reports for every test.
const JIT_ENGINE: &str = "jit";
const EVALUATOR_ENGINE: &str = "evaluator";
const FALLBACK_KEY: &str = ",\"fallback_reason\":\"";

/// A package-free source and its name.
const SOURCES: &[(&str, &str)] = &[
    (
        "suite.ves",
        r#"
copy enum Outcome {
    Ok(i64),
    Err(i64),
}

fn clamp_nonneg(x: i64, upper: i64) -> i64 {
    if x < 0 {
        0
    } else if x > upper {
        upper
    } else {
        x
    }
}

fn is_within_limit(x: i64, limit: i64) -> bool {
    x >= 0 && x <= limit
}

fn test_clamp_scalar_jit() -> bool {
    clamp_nonneg(-5, 10) == 0 && clamp_nonneg(25, 10) == 10 && clamp_nonneg(4, 10) == 4
}

fn test_limit_bounds() -> bool {
    is_within_limit(0, 5)
        && is_within_limit(5, 5)
        && !is_within_limit(-1, 5)
        && !is_within_limit(6, 5)
}

// @test regression: synthetic regression case
fn regression_outcome_ok() -> Outcome {
    Outcome::Ok(clamp_nonneg(7, 10))
}

fn test_unit_pass() {
    let _v = clamp_nonneg(3, 10);
}
"#,
    ),
    (
        "fails.ves",
        r#"
copy enum Outcome {
    Ok(i64),
    Err(i64),
}

fn test_false_fails() -> bool {
    1 == 2
}

fn test_err_fails() -> Outcome {
    Outcome::Err(99)
}

fn test_passing() -> bool {
    true
}
"#,
    ),
    (
        "number.ves",
        "fn test_value() -> i64 { wrapping_add(40, 2) }\n",
    ),
    (
        "block.ves",
        "fn main() -> i64 { 7 }\n\ntest {\n    @test\n    fn seven() -> bool {\n        main() == 7\n    }\n}\n",
    ),
    (
        "empty.ves",
        "fn helper(x: i64) -> i64 { wrapping_add(x, 1) }\n",
    ),
    (
        "syntax.ves",
        "fn test_ok() -> bool { true }\nfn broken( {\n",
    ),
    (
        "semantic.ves",
        "fn test_ok() -> bool { true }\nfn test_bad() -> bool { missing() }\n",
    ),
    (
        "generic.ves",
        "fn test_generic[T](in x: T) -> bool { true }\n",
    ),
    ("params.ves", "fn test_args(x: i64) -> bool { true }\n"),
    (
        "overflow.ves",
        "fn test_overflow() -> bool eff [Fail[ArithOverflow]] { 9223372036854775807 + 1 == 0 }\n",
    ),
    (
        "loop.ves",
        "fn test_spin() -> bool { loop { } }\nfn test_after() -> bool { true }\n",
    ),
];

/// The options each source runs under.
const OPTIONS: &[&[&str]] = &[
    &[],
    &["--json"],
    &["--filter", "pass"],
    &["--filter", "nonexistent"],
    &["--filter", "nonexistent", "--json"],
    &["--no-cache"],
    &["--fuel", "50000"],
    &["--fuel", "50000", "--json"],
];

/// Package fixtures: files written under the work directory, and the
/// source modules of them that are tested.
const PACKAGE_FILES: &[(&str, &str)] = &[
    (
        "pkg/Loom.toml",
        "[package]\nname = \"@gate/pkg\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    ),
    (
        "pkg/src/lib.ves",
        "use self::util::{triple};\n\nfn double(n: i64) -> i64 {\n    wrapping_add(n, n)\n}\n\ntest {\n    @test\n    fn test_double() -> bool {\n        double(2) == 4\n    }\n\n    @test\n    fn test_broken() -> bool {\n        double(2) == 5\n    }\n\n    @test\n    fn test_uses_util() -> bool {\n        triple(1) == 3\n    }\n}\n",
    ),
    (
        "bad/Loom.toml",
        "[package]\nname = \"@gate/bad\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    ),
    (
        "bad/src/lib.ves",
        "fn wrong() -> i64 {\n    true\n}\n\ntest {\n    @test\n    fn test_wrong() -> bool {\n        wrong() == 1\n    }\n}\n",
    ),
    (
        "pkg/src/util.ves",
        "pub fn triple(n: i64) -> i64 {\n    wrapping_add(n, wrapping_add(n, n))\n}\n\ntest {\n    @test\n    fn test_triple() -> bool {\n        triple(2) == 6\n    }\n}\n",
    ),
];
const PACKAGE_TARGETS: &[&str] = &[
    "pkg/src/lib.ves",
    "pkg/src/util.ves",
    "bad/src/lib.ves",
    // Whole packages and their source directories.
    "pkg",
    "pkg/src",
    "bad",
];

/// Usage and error cases with no file or a missing one.
const OPTION_CASES: &[&[&str]] = &[
    &["test"],
    &["test", "missing.ves"],
    &["test", "missing.ves", "--json"],
    &["test", "--help"],
    &["test", "x.ves", "--bogus"],
    &["test", "x.ves", "--bogus", "--json"],
    &["test", "x.ves", "--filter"],
    &["test", "x.ves", "--fuel", "0"],
    &["test", "x.ves", "--max-mutants", "3"],
    &["test", "x.ves", "--no-opt"],
    &["test", "x.ves", "--engines", "all", "--mutate"],
];

fn bazel() -> bool {
    std::env::var_os("TEST_SRCDIR").is_some()
}

fn reference(exe: &Path, args: &[String], cwd: &Path) -> Answer {
    let out = Command::new(exe)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|e| panic!("run {}: {e}", exe.display()));
    Answer {
        code: out.status.code().map_or(u64::MAX, |c| c as u64),
        stdout: out.stdout,
        stderr: out.stderr,
    }
}

/// The reference's answer as the Rust-free `vesper` gives it: tests on the
/// `evaluator` engine, no fallback reasons.
fn without_jit(answer: Answer) -> Answer {
    let Ok(text) = String::from_utf8(answer.stdout.clone()) else {
        return answer;
    };
    let text = text
        .replace(
            &format!(" [{JIT_ENGINE}]\n"),
            &format!(" [{EVALUATOR_ENGINE}]\n"),
        )
        .replace(
            &format!("\"engine\":\"{JIT_ENGINE}\""),
            &format!("\"engine\":\"{EVALUATOR_ENGINE}\""),
        );
    let mut rest = text.as_str();
    let mut out = String::with_capacity(text.len());
    while let Some(at) = rest.find(FALLBACK_KEY) {
        out.push_str(&rest[..at]);
        let value = &rest[at + FALLBACK_KEY.len()..];
        // The reason is a JSON string: end at the first unescaped quote.
        let mut end = 0;
        let bytes = value.as_bytes();
        while end < bytes.len() && bytes[end] != b'"' {
            end += if bytes[end] == b'\\' { 2 } else { 1 };
        }
        rest = &value[(end + 1).min(value.len())..];
    }
    out.push_str(rest);
    Answer {
        stdout: out.into_bytes(),
        ..answer
    }
}

fn show(answer: &Answer) -> String {
    format!(
        "exit {}\n--- stdout\n{}--- stderr\n{}",
        answer.code,
        String::from_utf8_lossy(&answer.stdout),
        String::from_utf8_lossy(&answer.stderr)
    )
}

/// The Rust-free `vesper` declined `vesper test`.
fn is_decline(answer: &Answer) -> bool {
    answer.code == 1 && answer.stdout.is_empty() && answer.stderr == TEST_REFUSED.as_bytes()
}

#[test]
fn distinguishes_refusals_from_test_failures() {
    let answer = |stderr: &str| Answer {
        code: 1,
        stdout: Vec::new(),
        stderr: stderr.as_bytes().to_vec(),
    };
    assert!(is_decline(&answer(TEST_REFUSED)));
    assert!(!is_decline(&answer(
        "vesper: 1 test(s) failed (0 file error(s))\n"
    )));
}

#[test]
fn rewrites_the_jit_engine_like_the_rust_free_vesper() {
    let answer = Answer {
        code: 0,
        stdout: b"suite.ves:1:1: PASS a (ok) [jit]\n{\"engine\":\"jit\",\"fallback_reason\":\"a \\\"q\\\" b\",\"line\":1}\n".to_vec(),
        stderr: Vec::new(),
    };
    assert_eq!(
        String::from_utf8(without_jit(answer).stdout).unwrap(),
        "suite.ves:1:1: PASS a (ok) [evaluator]\n{\"engine\":\"evaluator\",\"line\":1}\n"
    );
}

/// Every standalone source under the suite root, relative to `repo`.
fn suite(repo: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut dirs = vec![repo.join(SUITE_ROOT)];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
            .map(|e| e.unwrap().path())
        {
            if entry.is_dir() {
                dirs.push(entry);
            } else if entry.extension().is_some_and(|x| x == "ves") {
                files.push(
                    entry
                        .strip_prefix(repo)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    files.sort();
    files
}

#[test]
fn cli_test_engine_answers_as_the_shipped_compiler() {
    with_large_stack(|| {
        let exe = std::env::var_os(REFERENCE_ENV)
            .or_else(|| std::env::var_os(DEFAULT_COMPILER_ENV))
            .map(PathBuf::from);
        let show_only = std::env::var_os(SHOW_ENV).is_some();
        if exe.is_none() && !show_only {
            assert!(
                !bazel(),
                "set {REFERENCE_ENV} or {DEFAULT_COMPILER_ENV} under Bazel"
            );
            eprintln!(
                "skipped: set {REFERENCE_ENV} or {DEFAULT_COMPILER_ENV} to the shipped vesper"
            );
            return;
        }
        let exe = exe.map(|exe| std::path::absolute(&exe).unwrap());
        let repo = repo();
        let dir = fresh("cli-test-engine");
        let b = stage_a(&dir).next_wide(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build(&dir, &[CLI_PACKAGE, "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building {CLI_PACKAGE}:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));

        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        for (name, source) in SOURCES {
            std::fs::write(work.join(name), source).unwrap();
        }
        for (name, text) in PACKAGE_FILES {
            let path = work.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let only = std::env::var(ONLY_ENV).ok();
        let mut cases: Vec<(PathBuf, Vec<String>)> = Vec::new();
        let s = |v: &[&str]| -> Vec<String> { v.iter().map(|a| a.to_string()).collect() };
        for (name, _) in SOURCES {
            for options in OPTIONS {
                let mut args = s(&["test", name]);
                args.extend(options.iter().map(|a| a.to_string()));
                cases.push((work.clone(), args));
            }
        }
        for target in PACKAGE_TARGETS {
            for options in [&[][..], &["--json"][..], &["--filter", "triple"][..]] {
                let mut args = s(&["test", target]);
                args.extend(options.iter().map(|a| a.to_string()));
                cases.push((work.clone(), args));
            }
        }
        for source in suite(&repo) {
            for options in [&["--no-cache"][..], &["--no-cache", "--json"][..]] {
                let mut args = s(&["test", &source]);
                args.extend(options.iter().map(|a| a.to_string()));
                cases.push((repo.clone(), args));
            }
        }
        for args in OPTION_CASES {
            cases.push((work.clone(), s(args)));
        }

        let (mut answered, mut declined, mut mismatches) = (0usize, 0usize, 0usize);
        let mut shown = Vec::new();
        let mut by_label: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for (cwd, args) in cases {
            let label = args.join(" ");
            if only
                .as_ref()
                .is_some_and(|only| !label.contains(only.as_str()))
            {
                continue;
            }
            let mut argv = vec!["vesper".to_string()];
            argv.extend(args.iter().cloned());
            let ours = cli
                .prepared
                .answer(&argv, &cwd)
                .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
            let row = by_label.entry(label.clone()).or_default();
            if is_decline(&ours) {
                declined += 1;
                row.1 += 1;
                continue;
            }
            answered += 1;
            row.0 += 1;
            let Some(exe) = exe.as_ref() else {
                eprintln!("vesper {label}\n{}", show(&ours));
                continue;
            };
            let theirs = without_jit(reference(exe, &args, &cwd));
            if ours != theirs {
                mismatches += 1;
                if shown.len() < MAX_SHOWN {
                    shown.push(format!(
                        "vesper {label}\n=== ours\n{}=== shipped\n{}",
                        show(&ours),
                        show(&theirs)
                    ));
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        for (label, (yes, no)) in &by_label {
            eprintln!("{label}: {yes} answered, {no} declined");
        }
        eprintln!("{answered} answered ({mismatches} differ), {declined} declined");
        assert!(
            mismatches == 0,
            "{mismatches} answers differ from the shipped compiler:\n{}",
            shown.join("\n")
        );
        if only.is_none() {
            assert!(
                answered >= MIN_ANSWERED,
                "{answered} cases answered, fewer than {MIN_ANSWERED}"
            );
        }
    });
}
