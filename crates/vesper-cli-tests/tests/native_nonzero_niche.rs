//! `Option[NonZeroU64]` (#8153) packs into its payload's niche (8 bytes, `None`
//! is the zero word). A program that builds, passes, stores and matches one
//! gives the same answer in the evaluator and as a native executable. Each
//! program declares the one `NonZeroU64` the checker accepts, and keeps its
//! struct literals out of functions that use what the contract prover cannot
//! model (a sequence), which the checker declines rather than erases.
mod support;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-nonzero-niche-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(dir.join("src")).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const MANIFEST: &str =
    "[package]\nname = \"@t/nonzero-niche\"\nversion = \"0.1.0\"\nedition = \"2026\"\n";

/// Builds a value, passes it through calls, keeps it in a struct field and a
/// loop-carried local, and matches it; the sum is 3330.
const PROGRAM: &str = r#"
copy struct NonZeroU64 { value: { v: u64 | v != 0 } }
copy struct Slot { id: u64, cur: Option[NonZeroU64] }

fn make(x: u64) -> Option[NonZeroU64] {
    if x == 0 { return None; }
    Some(NonZeroU64 { value: x })
}

fn val(o: Option[NonZeroU64]) -> u64 {
    match o {
        Some(n) => n.value,
        None => 1000,
    }
}

fn pass_through(o: Option[NonZeroU64]) -> Option[NonZeroU64] { o }

fn slot_val(s: Slot) -> u64 {
    match s.cur {
        Some(n) => s.id +% n.value,
        None => s.id,
    }
}

fn main() -> u64 {
    let mut total: u64 = 0;
    total = total +% val(make(5));
    total = total +% val(make(0));
    total = total +% val(pass_through(make(7)));
    total = total +% val(pass_through(make(0)));
    let s1 = Slot { id: 100, cur: make(3) };
    let s2 = Slot { id: 200, cur: None };
    total = total +% slot_val(s1) +% slot_val(s2);
    let mut cur: Option[NonZeroU64] = None;
    let mut i: u64 = 0;
    loop {
        if i >= 6 { break; }
        cur = make(i);
        total = total +% val(cur);
        i = i +% 1;
    }
    return total;
}
"#;

/// A process exit status is one byte on every platform that links here.
const EXIT_STATUS_MASK: u64 = 0xff;

const SUM: u64 = 3330;

/// `==` between packed or unpacked values, and `if let` over one.
const COMPARE: &str = r#"
copy struct NonZeroU64 { value: { v: u64 | v != 0 } }

fn make(x: u64) -> Option[NonZeroU64] {
    if x == 0 { return None; }
    Some(NonZeroU64 { value: x })
}

fn main() -> u64 {
    let a = make(4);
    let b = make(4);
    let c = make(0);
    let mut t: u64 = 0;
    if a == b { t = t +% 1; }
    if a == c { t = t +% 10; }
    if c == make(0) { t = t +% 100; }
    if let Some(n) = make(6) { t = t +% n.value; }
    if let Some(n) = make(0) { t = t +% n.value +% 1000; }
    return t;
}
"#;

const COMPARE_RESULT: u64 = 107;

/// An `Option[NonZeroU64]` as the payload of another enum.
const NESTED: &str = r#"
copy struct NonZeroU64 { value: { v: u64 | v != 0 } }
copy enum Shape { A(Option[NonZeroU64]), B(u64) }

fn make(x: u64) -> Option[NonZeroU64] {
    if x == 0 { return None; }
    Some(NonZeroU64 { value: x })
}

fn score(s: Shape) -> u64 {
    match s {
        Shape::A(o) => match o { Some(n) => n.value, None => 500 },
        Shape::B(v) => v,
    }
}

fn main() -> u64 {
    return score(Shape::A(make(8))) +% score(Shape::A(make(0))) +% score(Shape::B(3));
}
"#;

const NESTED_RESULT: u64 = 511;

/// The `Option`s a sequence hands out (`try_get`, `pop`), and a sequence of
/// them.
const SEQUENCES: &str = r#"
copy struct NonZeroU64 { value: { v: u64 | v != 0 } }
fn make(x: u64) -> Option[NonZeroU64] { if x == 0 { return None; } Some(NonZeroU64 { value: x }) }
fn main() -> u64 {
    let mut seq = ChunkSeq::new[NonZeroU64]();
    match make(11) { Some(n) => seq.push(n), None => {} }
    match make(22) { Some(n) => seq.push(n), None => {} }
    let mut t: u64 = 0;
    match seq.try_get(1) { Some(n) => t = t +% n.value, None => t = t +% 1000 }
    match seq.try_get(9) { Some(n) => t = t +% n.value, None => t = t +% 7 }
    match seq.pop() { Some(n) => t = t +% n.value, None => t = t +% 500 }
    match seq.pop() { Some(n) => t = t +% n.value, None => t = t +% 500 }
    match seq.pop() { Some(n) => t = t +% n.value, None => t = t +% 3 }
    let mut opts = ChunkSeq::new[Option[NonZeroU64]]();
    opts.push(make(5));
    opts.push(make(0));
    match opts.try_get(0) { Some(o) => match o { Some(n) => t = t +% n.value, None => t = t +% 100 }, None => t = t +% 200 }
    match opts.try_get(1) { Some(o) => match o { Some(n) => t = t +% n.value, None => t = t +% 100 }, None => t = t +% 200 }
    match opts.try_get(2) { Some(o) => match o { Some(n) => t = t +% n.value, None => t = t +% 100 }, None => t = t +% 200 }
    return t;
}
"#;

const SEQUENCES_RESULT: u64 = 370;

fn links() -> bool {
    cfg!(unix)
        && Command::new("cc")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
}

/// `program` in the evaluator and, where a C compiler links, as an
/// executable: the evaluator prints `expected` and `main`'s low byte is the
/// exit status.
fn agree(program: &str, expected: u64) {
    let temp = Temp::new();
    fs::write(temp.0.join("Loom.toml"), MANIFEST).unwrap();
    fs::write(temp.0.join("src/main.ves"), program).unwrap();
    let ran = support::vesper().arg("run").arg(&temp.0).output().unwrap();
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout).trim(),
        expected.to_string()
    );
    if !links() {
        return;
    }
    let exe = temp.0.join("main");
    let built = support::vesper()
        .arg("build")
        .arg(&temp.0)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}{}",
        String::from_utf8_lossy(&built.stdout),
        String::from_utf8_lossy(&built.stderr)
    );
    let native = Command::new(&exe).status().unwrap();
    assert_eq!(native.code(), Some((expected & EXIT_STATUS_MASK) as i32));
}

#[test]
fn an_option_of_a_nonzero_word_matches_in_the_evaluator_and_natively() {
    agree(PROGRAM, SUM);
}

#[test]
fn an_option_of_a_nonzero_word_compares_and_destructures() {
    agree(COMPARE, COMPARE_RESULT);
}

#[test]
fn an_option_of_a_nonzero_word_is_an_enum_payload() {
    agree(NESTED, NESTED_RESULT);
}

#[test]
fn an_option_of_a_nonzero_word_comes_out_of_a_sequence() {
    agree(SEQUENCES, SEQUENCES_RESULT);
}
