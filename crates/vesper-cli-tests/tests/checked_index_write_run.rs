//! Checked-index writes in `vesper run` (#7410): `xs[? i] = v` bound its element
//! view to a copy in the Rust-free run input, so the write never reached the
//! sequence. Each program prints what the Rust vesper prints.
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
        "vesper-checked-index-write-{}-{}",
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
fn a_checked_index_assignment_writes_the_element() {
    let source = "fn main() -> u64 {\n\
        let mut bytes = ChunkSeq::new[u8]();\n\
        bytes.push(1);\n\
        bytes[? 0] = 42;\n\
        let b = bytes[? 0] ?? 9u8;\n\
        (b :> u64)\n\
    }\n";
    assert_eq!(run(source), "42");
}

#[test]
fn a_checked_index_assignment_out_of_range_changes_nothing() {
    let source = "fn main() -> u64 {\n\
        let mut bytes = ChunkSeq::new[u8]();\n\
        bytes.push(1);\n\
        bytes[? 5] = 42;\n\
        let b = bytes[? 0] ?? 9u8;\n\
        (b :> u64)\n\
    }\n";
    assert_eq!(run(source), "1");
}

#[test]
fn a_checked_index_assignment_through_an_inout_slice_writes_the_element() {
    let source = "fn write(inout bytes: Slice[u8], i: u64) -> bool {\n\
        bytes[? i] = 42\n\
    }\n\
    fn main() -> u64 {\n\
        let mut bytes = ChunkSeq::new[u8]();\n\
        bytes.push(1);\n\
        let hit = write(inout bytes.as_slice_mut(), 0);\n\
        let b = bytes[? 0] ?? 9u8;\n\
        (b :> u64)\n\
    }\n";
    assert_eq!(run(source), "42");
}

#[test]
fn a_write_inside_an_effect_handler_body_reaches_the_element() {
    let source = "fn main() -> u64 {\n\
        let mut xs = ChunkSeq::new[u64]();\n\
        xs.push(1);\n\
        match xs.try_get_mut(0) {\n\
            Option::Some(v) => {\n\
                let _ = handle Fail[u64] in {\n\
                    v = 42;\n\
                    0u64\n\
                } with {\n\
                    return r => r,\n\
                    raise(_, _) => 1u64,\n\
                };\n\
            },\n\
            Option::None => {},\n\
        }\n\
        xs[? 0] ?? 9u64\n\
    }\n";
    assert_eq!(run(source), "42");
}

#[test]
fn a_copy_of_an_element_is_not_aliased_by_an_unrelated_handler_write() {
    let source = "fn other() -> u64 {\n\
        let mut v: u64 = 0;\n\
        let _ = handle Fail[u64] in {\n\
            v = 3;\n\
            0u64\n\
        } with {\n\
            return r => r,\n\
            raise(_, _) => 1u64,\n\
        };\n\
        v\n\
    }\n\
    fn main() -> u64 {\n\
        let mut xs = ChunkSeq::new[u64]();\n\
        xs.push(1);\n\
        let mut got: u64 = 0;\n\
        match xs.try_get(0) {\n\
            Option::Some(v) => {\n\
                xs[? 0] = 2;\n\
                got = v;\n\
            },\n\
            Option::None => {},\n\
        }\n\
        wrapping_add(wrapping_mul(got, 100), other())\n\
    }\n";
    assert_eq!(run(source), "103");
}
