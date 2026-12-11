//! Arrays whose length is a constant the module declares (#7002): the Rust-free
//! `vesper check` declined them on the unexpanded `$array_length` type, though
//! the package renamer expands them to the tuple of their element. Each source
//! is valid and accepted exactly as the Rust checker has it.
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
            "vesper-array-constant-lengths-{}-{}",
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

    fn accepted(source: &str) {
        let (ok, diagnostics) = Self::new(source).check();
        assert!(ok && diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn an_array_length_may_name_a_constant() {
    Source::accepted(
        "const WIDTH: u64 = 2;
fn main() -> u64 {
    let pair: [u64; WIDTH] = [1, 42];
    pair[1]
}",
    );
}

#[test]
fn a_typed_constant_folds_before_it_sizes_an_array() {
    Source::accepted(
        "const WIDTH: u64 = (1u64 <<% 65) +| 0;
fn main() -> u64 {
    let pair: [u64; WIDTH] = [1, 42];
    pair[1]
}",
    );
}

#[test]
fn a_nested_array_expands_both_lengths() {
    Source::accepted(
        "const ROWS: u64 = 2;
fn first(in grid: [[u8; ROWS]; 3]) -> u8 {
    grid[0][1]
}
fn main() -> u8 {
    first([[1, 2], [3, 4], [5, 6]])
}",
    );
}
