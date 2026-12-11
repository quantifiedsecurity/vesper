//! Helpers for the `conformance_*` tests (S6 of #6801): language conformance
//! cases that moved off the Rust compiler library and that `vesper test`
//! (tests/vesper) cannot carry, because they need a whole program, a
//! command's exit status, or an executable. Each helper runs the compiler
//! under test (`support::vesper()`), so the same cases run against the Rust
//! compiler and the Stage 2 `vesper`.
//!
//! Test files include this module with
//! `#[path = "support/conformance.rs"] mod conformance;` after `mod support;`.
#![allow(dead_code)]

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

/// The exit status of a program that stops on a runtime fault.
pub const FAULT_EXIT_STATUS: i32 = 71;

/// Mask of the exit status an executable keeps of its `main` result.
pub const EXIT_STATUS_MASK: u64 = 0xff;

static NEXT_SCRATCH: AtomicU64 = AtomicU64::new(0);

/// A scratch directory, removed when dropped.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-conformance-{label}-{}-{}",
            std::process::id(),
            NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// Writes `source` to `<name>.ves` in the directory.
    pub fn source(&self, name: &str, source: &str) -> PathBuf {
        let file = self.0.join(format!("{name}.ves"));
        fs::write(&file, source).unwrap();
        file
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A diagnostic of `vesper check --json`.
pub struct Diagnostic {
    pub code: String,
    pub message: String,
    /// The source text the diagnostic points at.
    pub at: String,
}

/// The part of `source` a diagnostic's `span` covers ("" for a missing or bad span).
fn span_text(source: &str, span: &Value) -> String {
    let bound = |key: &str| span[key].as_u64().map(|n| n as usize);
    match (bound("start"), bound("end")) {
        (Some(start), Some(end)) => source.get(start..end).unwrap_or_default().to_string(),
        _ => String::new(),
    }
}

/// `vesper check --json` on `source`: whether it succeeded and what it reported.
pub fn check(name: &str, source: &str) -> (bool, Vec<Diagnostic>) {
    let scratch = Scratch::new("check");
    let file = scratch.source(name, source);
    let out = crate::support::vesper()
        .arg("check")
        .arg(&file)
        .arg("--json")
        .output()
        .unwrap();
    let diagnostics = serde_json::from_slice::<Value>(&out.stdout)
        .ok()
        .and_then(|value| match value {
            Value::Array(rows) => Some(rows),
            Value::Object(mut object) => match object.remove("diagnostics") {
                Some(Value::Array(rows)) => Some(rows),
                _ => None,
            },
            _ => None,
        })
        .unwrap_or_default()
        .iter()
        .map(|row| Diagnostic {
            code: row["code"].as_str().unwrap_or_default().to_string(),
            message: row["message"].as_str().unwrap_or_default().to_string(),
            at: span_text(source, &row["span"]),
        })
        .collect();
    (out.status.success(), diagnostics)
}

/// The program checks without a diagnostic.
pub fn assert_accepted(name: &str, source: &str) {
    let (success, diagnostics) = check(name, source);
    let shown: Vec<_> = diagnostics
        .iter()
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect();
    assert!(success && diagnostics.is_empty(), "{name}: {shown:#?}");
}

/// The check reports `code` with `needle` in its message (any message for "").
pub fn assert_rejected(name: &str, source: &str, code: &str, needle: &str) {
    let (success, diagnostics) = check(name, source);
    assert!(!success, "{name}: the program was accepted");
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == code && d.message.contains(needle)),
        "{name}: expected {code} containing {needle:?}, got {:?}",
        diagnostics
            .iter()
            .map(|d| format!("{}: {}", d.code, d.message))
            .collect::<Vec<_>>()
    );
}

/// A program the checker rejects.
pub struct Rejected {
    pub name: &'static str,
    pub code: &'static str,
    /// Text in the diagnostic's message; "" for any message.
    pub needle: &'static str,
    pub source: &'static str,
}

/// Every case is rejected with its code and message.
pub fn assert_all_rejected(cases: &[Rejected]) {
    for case in cases {
        assert_rejected(case.name, case.source, case.code, case.needle);
    }
}

/// A program the checker rejects, with the text its diagnostic points at.
pub struct RejectedAt {
    pub name: &'static str,
    pub code: &'static str,
    /// The source text of the diagnostic's span. A span that stops before the
    /// closing `)` of `at` also counts, as the Rust checker's does.
    pub at: &'static str,
    pub source: &'static str,
}

/// Every case is rejected with its code at its text.
pub fn assert_all_rejected_at(cases: &[RejectedAt]) {
    for case in cases {
        let (success, diagnostics) = check(case.name, case.source);
        assert!(!success, "{}: the program was accepted", case.name);
        let tolerated = case.at.trim_end_matches(')');
        assert!(
            diagnostics
                .iter()
                .any(|d| d.code == case.code && (d.at == case.at || d.at == tolerated)),
            "{}: expected {} at {:?}, got {:?}",
            case.name,
            case.code,
            case.at,
            diagnostics
                .iter()
                .map(|d| format!("{} at {:?}", d.code, d.at))
                .collect::<Vec<_>>()
        );
    }
}

/// The source does not parse.
pub fn assert_parse_error(name: &str, source: &str) {
    let (success, diagnostics) = check(name, source);
    assert!(
        !success && !diagnostics.is_empty(),
        "{name}: expected a parse error"
    );
}

/// `vesper run` on `source` succeeds and prints `expected`.
pub fn assert_run_prints(name: &str, source: &str, expected: &str) {
    let scratch = Scratch::new("run");
    let file = scratch.source(name, source);
    let out = crate::support::vesper()
        .arg("run")
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{name}: vesper run failed\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        expected,
        "{name}"
    );
}

/// `vesper run` on a package made of `files` (paths and contents) prints `expected`.
pub fn assert_package_run_prints(name: &str, files: &[(&str, &str)], expected: &str) {
    let scratch = Scratch::new("package");
    for (path, contents) in files {
        let file = scratch.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, contents).unwrap();
    }
    let out = crate::support::vesper()
        .arg("run")
        .arg(&scratch.0)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{name}: vesper run failed\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        expected,
        "{name}"
    );
}

/// `vesper run` on `source` stops with a fault whose message has `needle`.
pub fn assert_run_faults(name: &str, source: &str, needle: &str) {
    let scratch = Scratch::new("fault");
    let file = scratch.source(name, source);
    let out = crate::support::vesper()
        .arg("run")
        .arg(&file)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{name}: the program did not fault");
    assert!(stderr.contains(needle), "{name}: {stderr}");
}

/// Executables link on this host: with the MSVC toolchain on Windows, with a
/// C driver elsewhere.
pub fn links_executables() -> bool {
    cfg!(windows)
        || (cfg!(unix)
            && Command::new("cc")
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success()))
}

/// Builds `source` into an executable, runs it and returns its exit status
/// and standard error.
pub fn executable(name: &str, source: &str) -> (Option<i32>, String) {
    let scratch = Scratch::new("exe");
    let file = scratch.source(name, source);
    let exe: &Path = &scratch
        .0
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let built = crate::support::vesper()
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(exe)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{name}: vesper build failed\n{}{}",
        String::from_utf8_lossy(&built.stdout),
        String::from_utf8_lossy(&built.stderr)
    );
    let run = Command::new(exe).output().unwrap();
    (
        run.status.code(),
        String::from_utf8_lossy(&run.stderr).into_owned(),
    )
}

/// An executable of `source` stops with the fault status and a message that
/// has `needle`.
pub fn assert_executable_faults(name: &str, source: &str, needle: &str) {
    if !links_executables() {
        return;
    }
    let (status, stderr) = executable(name, source);
    assert_eq!(status, Some(FAULT_EXIT_STATUS), "{name}: {stderr}");
    assert!(stderr.contains(needle), "{name}: {stderr}");
}

/// `vesper build --target <target>` refuses `source`; the message has one of `needles`.
pub fn assert_build_refused(name: &str, source: &str, target: &str, needles: &[&str]) {
    let scratch = Scratch::new("refuse");
    let file = scratch.source(name, source);
    let output = scratch.0.join(format!("{name}.out"));
    let out = crate::support::vesper()
        .args(["build", "--target", target])
        .arg(&file)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{name}: the build succeeded");
    assert!(
        needles.iter().any(|needle| stderr.contains(needle)),
        "{name}: {stderr}"
    );
    assert!(!output.exists(), "{name}: wrote an object");
}

/// `vesper build --lib` builds `source` into an object.
pub fn assert_library_builds(name: &str, source: &str) {
    let scratch = Scratch::new("library");
    let file = scratch.source(name, source);
    let object = scratch.0.join(format!("{name}.o"));
    let out = crate::support::vesper()
        .args(["build", "--lib"])
        .arg(&file)
        .arg("-o")
        .arg(&object)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{name}: vesper build --lib failed\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(object.exists(), "{name}: wrote no object");
}

/// `vesper build --target <target>` builds `source`.
pub fn assert_build_ok(name: &str, source: &str, target: &str) {
    let scratch = Scratch::new("build");
    let file = scratch.source(name, source);
    let output = scratch.0.join(format!("{name}.out"));
    let out = crate::support::vesper()
        .args(["build", "--target", target])
        .arg(&file)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{name}: vesper build --target {target} failed\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(output.exists(), "{name}: wrote no output");
}

/// An executable of `source` exits with the low byte of `expected`.
pub fn assert_executable_exits(name: &str, source: &str, expected: u64) {
    if !links_executables() {
        return;
    }
    let (status, stderr) = executable(name, source);
    assert_eq!(
        status,
        Some((expected & EXIT_STATUS_MASK) as i32),
        "{name}: {stderr}"
    );
}

/// The text of a file of the repository.
pub fn repo_file(path: &str) -> String {
    let file = crate::support::repo_root().join(path);
    fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

/// `vesper emit --emit <kind>` refuses `source` with a message that has `needle`.
pub fn assert_emit_refused(name: &str, source: &str, kind: &str, needle: &str) {
    let scratch = Scratch::new("emit-refused");
    let file = scratch.source(name, source);
    let out = crate::support::vesper()
        .arg("emit")
        .arg(&file)
        .arg("--emit")
        .arg(kind)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{name}: the emit succeeded");
    assert!(stderr.contains(needle), "{name}: {stderr}");
}

/// `vesper emit --emit <kind>` on `source`.
pub fn emit(name: &str, source: &str, kind: &str) -> String {
    emit_with(name, source, kind, &[])
}

/// `vesper emit --emit <kind> <extra>` on `source`.
pub fn emit_with(name: &str, source: &str, kind: &str, extra: &[&str]) -> String {
    let scratch = Scratch::new("emit");
    let file = scratch.source(name, source);
    let out = crate::support::vesper()
        .arg("emit")
        .arg(&file)
        .arg("--emit")
        .arg(kind)
        .args(extra)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// `vesper fmt --check` accepts `source` as already formatted.
pub fn assert_formatted(name: &str, source: &str) {
    let scratch = Scratch::new("fmt");
    let file = scratch.source(name, source);
    let out = crate::support::vesper()
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{name}: not formatted\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
