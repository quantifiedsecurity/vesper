//! Cases converted from tests/borrowed_box_match.rs that the Vesper test suite (tests/vesper) cannot hold.
//! Programs and expectations are the Rust test's; they run through the `vesper` binary.

mod support;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A scratch directory holding one program.
struct Temp(PathBuf);

impl Temp {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-borrowed-box-match-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.ves"), source).unwrap();
        Self(dir)
    }

    fn source(&self) -> PathBuf {
        self.0.join("main.ves")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `vesper check` reports `code` for `source`, with `needle` in its message and
/// `help` in its help text; returns the diagnostics with that code.
fn rejects(source: &str, code: &str, needle: &str, help: &str) -> Vec<serde_json::Value> {
    let temp = Temp::new(source);
    let out = support::vesper()
        .arg("check")
        .arg(temp.source())
        .arg("--json")
        .output()
        .unwrap();
    assert!(!out.status.success(), "the checker accepted:\n{source}");
    let diagnostics: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "invalid json ({e}): {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    let found: Vec<serde_json::Value> = diagnostics
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["code"] == code)
        .cloned()
        .collect();
    assert!(
        found.iter().any(|d| {
            d["message"].as_str().is_some_and(|m| m.contains(needle))
                && (help.is_empty() || d["help"].as_str().is_some_and(|h| h.contains(help)))
        }),
        "expected {code} ({needle}) for:\n{source}\ngot {diagnostics}"
    );
    found
}

/// An executable's exit status carries the low byte of `main`'s value.
const EXIT_STATUS_MASK: u64 = 0xff;

/// `main` of `source` evaluates to `expected` and, where an executable links,
/// the executable exits with its low byte.
fn runs(source: &str, expected: u64) {
    let temp = Temp::new(source);
    let out = support::vesper()
        .arg("run")
        .arg(temp.source())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        expected.to_string(),
        "evaluator"
    );
    if cfg!(unix) {
        let exe = temp.0.join("main");
        let built = support::vesper()
            .arg("build")
            .arg(temp.source())
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let status = Command::new(&exe).status().unwrap();
        assert_eq!(
            status.code(),
            Some((expected & EXIT_STATUS_MASK) as i32),
            "executable"
        );
    }
}

/// From `fip_functions_cannot_match_borrowed_boxes`.
#[test]
fn fip_borrowed_box() {
    rejects(
        r#"@fip
fn duplicate(in b: Box[u64]) -> Box[u64] {
    match b {
        Box(x) => Box::new(x),
    }
}
fn main() -> u64 { 0 }
"#,
        "E0806",
        "",
        "",
    );
}

/// From `borrowed_string_bindings_are_not_freed`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn borrowed_string_bindings() {
    runs(
        r#"enum Term {
    Nat(u64),
    Lam {
        name: String,
        body: Box[Term]
    }
}

fn lam_only(in t: Term) -> u64 {
    match t {
        Term::Lam { name, body } => 1,
        _ => 0,
    }
}

fn name_len(in t: Term) -> u64 {
    match t {
        Term::Lam { name, body } => name.len(),
        _ => 0,
    }
}

fn main() -> u64 {
    let mut s = String::new();
    s.push_str("a string long enough to own a buffer");
    let t = Term::Lam { name: s, body: Box::new(Term::Nat(1)) };
    let a = lam_only(in t);
    let b = name_len(in t);
    let c = lam_only(in t);
    let d = name_len(in t);
    wrapping_add(wrapping_add(a, b), wrapping_add(c, d))
}
"#,
        74,
    );
}
