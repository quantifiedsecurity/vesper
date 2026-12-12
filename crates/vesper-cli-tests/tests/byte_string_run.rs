//! Byte-string literals in `vesper run` (#7410): the Rust-free lowering turned
//! `b"abc"` into a wide integer, so any use of the bytes failed with "expected a
//! ChunkSeq or Slice value". Each program prints what the Rust vesper prints.
mod support;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// `vesper run` of `source`: its trimmed stdout.
fn run(source: &str) -> String {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "vesper-byte-string-run-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.ves");
    fs::write(&path, source).unwrap();
    let out = support::vesper().arg("run").arg(&path).output().unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{source}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn a_byte_string_has_the_length_of_its_bytes() {
    assert_eq!(run("fn main() -> u64 { b\"abc\".len() }\n"), "3");
    assert_eq!(run("fn main() -> u64 { let s = b\"abc\"; s.len() }\n"), "3");
}

#[test]
fn a_byte_string_escape_is_one_byte() {
    assert_eq!(
        run("fn main() -> u64 { let m = b\"\\xFF\"[? 0] ?? 0u8; m :> u64 }\n"),
        "255"
    );
}
