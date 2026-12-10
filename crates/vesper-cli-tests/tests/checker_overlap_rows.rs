//! `f(inout p, in p)` over an aggregate is one E0301 overlap row in the
//! Rust-free checker, as in the Rust one (#7004).
mod support;
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A scratch file holding `source`, removed on drop.
struct Source {
    dir: PathBuf,
    path: PathBuf,
}

impl Source {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-checker-false-rejections-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("main.ves");
        fs::write(&path, source).unwrap();
        Self { dir, path }
    }

    /// `vesper check --json`: whether it accepted, and the diagnostics.
    fn check(&self) -> (bool, Vec<Value>) {
        let out = support::vesper()
            .arg("check")
            .arg(&self.path)
            .arg("--json")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let diagnostics = if stdout.trim().is_empty() {
            vec![]
        } else {
            serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
                panic!(
                    "{e}\nstdout: {stdout}\nstderr: {}",
                    String::from_utf8_lossy(&out.stderr)
                )
            })
        };
        (out.status.success(), diagnostics)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_shared_argument_after_an_inout_one_is_one_overlap_row() {
    let file = Source::new(
        "copy struct Pair { left: i64, right: i64 }
fn both(inout a: Pair, in b: Pair) {}
fn bad(inout p: Pair) { both(inout p, in p); }",
    );
    let (ok, diagnostics) = file.check();
    assert!(!ok);
    let rows: Vec<_> = diagnostics.iter().map(|d| &d["code"]).collect();
    assert_eq!(rows, ["E0301"], "{diagnostics:?}");
    assert_eq!(
        diagnostics[0]["message"],
        "overlapping arguments 'p' and 'p' violate alias XOR mutability"
    );
    assert_eq!(
        diagnostics[0]["related"][0]["message"],
        "earlier overlapping argument evaluated here"
    );
}
