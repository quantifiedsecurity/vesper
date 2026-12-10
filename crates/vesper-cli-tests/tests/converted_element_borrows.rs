//! Case converted from tests/element_borrows.rs that the Vesper test suite (tests/vesper) cannot hold.
//! The program and expectation are the Rust test's; it runs through the evaluator only.
//!
//! `vesper test --engines all` also runs it under the unoptimized JIT, where the
//! shipped hybrid answers `false` (a codegen gap), so the case lives here until
//! that engine agrees.

mod support;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// `main` of `checked_indices_read_and_write_once`: 14 calls (index and
/// replacement run once on a hit; a miss skips the replacement), the written
/// byte 42, the absent default 8, the borrowed state 3 and the literal marker
/// 255.
const EXPECTED_MAIN: u64 = 322;

/// From `checked_indices_read_and_write_once`.
const PROGRAM: &str = r#"
struct State {
    slots: ChunkSeq[u32],
    n: u64
}
fn fresh(n: u64) -> State {
    State { slots: ChunkSeq::new[u32](), n: n }
}

fn index(i: u64, inout calls: u64) -> u64 {
    calls = calls +% 1;
    i
}
fn replacement(inout calls: u64) -> u8 {
    calls = calls +% 10;
    42
}
fn write(inout bytes: Slice[u8], i: u64, inout calls: u64) -> bool {
    bytes[? index(i, inout calls)] = replacement(inout calls)
}
fn main() -> u64 {
    let mut bytes = ChunkSeq::new[u8]();
    bytes.push(1);
    let mut calls = 0u64;
    let hit = write(inout bytes.as_slice_mut(), 0, inout calls);
    let miss = write(inout bytes.as_slice_mut(), 1, inout calls);
    let byte = bytes[? index(0, inout calls)] ?? 0u8;
    let absent = bytes[? index(1, inout calls)] ?? 8u8;
    let mut states = ChunkSeq::new[State]();
    states.push(fresh(3));
    let borrowed = match states[? 0] {
        Some(s) => s.n,
        None => 0
    };
    let marker = b"\xFF"[? 0] ?? 0u8;
    if hit && !miss {
        calls +% (byte :> u64) +% (absent :> u64) +% borrowed +% (marker :> u64)
    } else {
        0
    }
}
"#;

#[test]
fn checked_indices_read_and_write_once() {
    let dir = std::env::temp_dir().join(format!(
        "vesper-element-borrows-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    let source: PathBuf = dir.join("main.ves");
    fs::write(&source, PROGRAM).unwrap();
    let out = support::vesper().arg("run").arg(&source).output().unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        EXPECTED_MAIN.to_string(),
        "evaluator"
    );
}
