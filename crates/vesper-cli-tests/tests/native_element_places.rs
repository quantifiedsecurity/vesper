//! `xs[i].f = v`, `xs[i].f.push(t)` and `xs[i].f` of a sequence of structs that
//! own a sequence (#7921): the native build bound the lowerer's element view
//! to a copy, so a write never reached the sequence, and a field read made a
//! copy of the element whose drop freed what the sequence still held. The
//! pulse seeded pool, whose workers sit in such a sequence behind `Fail`
//! handlers, scheduled four steps instead of thirteen.
mod support;

use std::{
    fs,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The driver's exit status when every check below holds: the tick count
/// times this, plus the pushed length.
const TICK_SHIFT: i32 = 16;
/// One tick and two pushed elements.
const EXPECTED: i32 = TICK_SHIFT + 2;

const SOURCE: &str = "struct W { q: ChunkSeq[u64], ticks: u64 }\n\
struct P { ws: ChunkSeq[W] }\n\
fn mk() -> P {\n\
    let mut ws: ChunkSeq[W] = ChunkSeq::new();\n\
    let mut q: ChunkSeq[u64] = ChunkSeq::new();\n\
    q.push(5);\n\
    ws.push(W { q: q, ticks: 0 });\n\
    ws.push(W { q: ChunkSeq::new(), ticks: 0 });\n\
    P { ws: ws }\n\
}\n\
fn tick(inout p: P, i: u64) {\n\
    let _ = handle Fail[RuntimeError] in {\n\
        p.ws[i].ticks = wrapping_add(p.ws[i].ticks, 1);\n\
        0\n\
    } with { return x => x, raise(e, k) => 0, };\n\
}\n\
fn grow(inout p: P, i: u64) {\n\
    let _ = handle Fail[RuntimeError] in {\n\
        p.ws[i].q.push(7);\n\
        0\n\
    } with { return x => x, raise(e, k) => 0, };\n\
}\n\
fn ticks(in p: P, i: u64) -> u64 {\n\
    handle Fail[RuntimeError] in { p.ws[i].ticks } with { return x => x, raise(e, k) => 50 }\n\
}\n\
fn pushed(in p: P, i: u64) -> u64 {\n\
    handle Fail[RuntimeError] in { p.ws[i].q.len() } with { return x => x, raise(e, k) => 50 }\n\
}\n\
fn main() -> u64 {\n\
    let mut p = mk();\n\
    tick(inout p, 1);\n\
    grow(inout p, 1);\n\
    grow(inout p, 1);\n\
    let before = ticks(p, 0);\n\
    let a = ticks(p, 1);\n\
    let b = pushed(p, 1);\n\
    wrapping_add(wrapping_add(wrapping_mul(a, 16), b), before)\n\
}\n";

fn run_native(flags: &[&str]) -> Option<i32> {
    let dir = std::env::temp_dir().join(format!(
        "vesper-native-element-places-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Loom.toml"),
        "[package]\nname = \"@test/element-places\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    fs::write(dir.join("src/lib.ves"), SOURCE).unwrap();
    let exe = dir.join(format!("driver{}", std::env::consts::EXE_SUFFIX));
    let built = support::vesper()
        .arg("build")
        .arg(&dir)
        .arg("-o")
        .arg(&exe)
        .args(flags)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{flags:?}: {}{}",
        String::from_utf8_lossy(&built.stdout),
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = std::process::Command::new(&exe).output().unwrap();
    let _ = fs::remove_dir_all(&dir);
    ran.status.code()
}

#[test]
fn element_field_writes_and_reads_reach_the_sequence() {
    assert_eq!(run_native(&[]), Some(EXPECTED));
}

#[test]
fn element_field_writes_and_reads_reach_the_sequence_without_optimization() {
    assert_eq!(run_native(&["--no-opt"]), Some(EXPECTED));
}
