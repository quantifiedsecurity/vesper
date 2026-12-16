//! Two deferred-initialization struct locals in one function (#8172): the
//! implicit `let x: T;` initializer was counted as a move of the same name, so
//! the second local made the Rust-free `check` decline with `ownership-move`.
mod support;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

const STRUCT_AND_FILL: &str = "struct Hdr { crc: u64, len: u64 }\n\
    fn fill(out hdr: Hdr) { hdr.crc = 1; hdr.len = 2; }\n";

/// `vesper run` of `source`: its trimmed stdout.
fn run(source: &str) -> String {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "vesper-uninitialized-locals-{}-{}",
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
fn two_out_filled_struct_locals_run() {
    let source = format!(
        "{STRUCT_AND_FILL}fn main() -> u64 {{\n\
        let mut h: Hdr;\n\
        fill(out h);\n\
        let mut g: Hdr;\n\
        fill(out g);\n\
        g.crc\n\
    }}\n"
    );
    assert_eq!(run(&source), "1");
}

#[test]
fn two_assigned_struct_locals_run() {
    let source = "struct Hdr { crc: u64, len: u64 }\n\
        fn main() -> u64 {\n\
        let mut h: Hdr;\n\
        h = Hdr { crc: 1, len: 2 };\n\
        let mut g: Hdr;\n\
        g = Hdr { crc: 3, len: 4 };\n\
        g.crc\n\
    }\n";
    assert_eq!(run(source), "3");
}
