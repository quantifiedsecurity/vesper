//! Native builds of lent closures that write a caller's name and of
//! `match inout e` (§4.2, §4.3, Chapter 4 slice F, #8147).
//!
//! A closure literal passed to a function-typed `in` parameter borrows each
//! name it writes `inout`, and `match inout e` names the fields of the
//! scrutinee as places. The native body hook plans both for scalar words: a
//! written capture is the caller's own variable, written back after each call
//! of the closure; an arm's scalar name is the scrutinee's field itself. Each
//! program returns 0 from `main` when every write reached the caller, so the
//! linked executable's exit status is the check.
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
            "vesper-native-lent-places-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.ves"), source).unwrap();
        Self(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn links() -> bool {
    cfg!(unix)
        && Command::new("cc")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
}

/// `vesper build` links `source` natively and the executable exits 0.
fn native_exits_zero(source: &str) {
    if !links() {
        return;
    }
    let temp = Temp::new(source);
    let exe = temp.0.join("main.exe");
    let built = support::vesper()
        .arg("build")
        .arg(temp.0.join("main.ves"))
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
    let ran = Command::new(&exe).output().unwrap();
    assert!(
        ran.status.success(),
        "exit {:?}\n{}",
        ran.status.code(),
        String::from_utf8_lossy(&ran.stderr)
    );
}

#[test]
fn a_closure_writes_one_capture() {
    native_exits_zero(
        r#"
fn apply(f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }

fn run() -> u64 {
    let mut total: u64 = 0;
    let r = apply(|x: u64| {
        total = wrapping_add(total, x);
        total
    });
    wrapping_add(r, total)
}

fn main() -> i64 {
    if run() == 7 { 0 } else { 1 }
}
"#,
    );
}

#[test]
fn a_closure_writes_two_captures() {
    native_exits_zero(
        r#"
fn apply(f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }

fn run() -> u64 {
    let mut total: u64 = 0;
    let mut count: u64 = 10;
    let r = apply(|x: u64| {
        total = wrapping_add(total, x);
        count = wrapping_add(count, 1);
        total
    });
    wrapping_add(wrapping_add(r, total), count)
}

fn main() -> i64 {
    if run() == 19 { 0 } else { 1 }
}
"#,
    );
}

#[test]
fn a_closure_writes_an_inout_parameter() {
    native_exits_zero(
        r#"
fn apply(f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }

fn bump(inout t: u64) -> u64 {
    let r = apply(|x: u64| {
        t = wrapping_add(t, x);
        t
    });
    wrapping_add(r, t)
}

fn main() -> i64 {
    let mut t: u64 = 100;
    let r = bump(inout t);
    if wrapping_add(r, t) == 410 { 0 } else { 1 }
}
"#,
    );
}

#[test]
fn a_closure_writes_in_a_loop() {
    native_exits_zero(
        r#"
fn apply(f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }

fn run() -> u64 {
    let mut total: u64 = 0;
    let mut k: u64 = 0;
    loop {
        if k == 3 { break; }
        let r = apply(|x: u64| {
            total = wrapping_add(total, x);
            total
        });
        total = wrapping_add(total, r);
        k = wrapping_add(k, 1);
    }
    total
}

fn main() -> i64 {
    if run() == 91 { 0 } else { 1 }
}
"#,
    );
}

#[test]
fn match_inout_writes_enum_payloads() {
    native_exits_zero(
        r#"
enum E { Lit(u64), Pair(u64, u64) }
fn bump(inout x: u64) { x = wrapping_add(x, 1); }
fn go(inout e: E) -> u64 {
    match inout e {
        E::Lit(v) => { bump(inout v); v },
        E::Pair(a, b) => { bump(inout a); wrapping_add(a, b) }
    }
}
fn main() -> i64 {
    let mut e = E::Lit(4);
    let r = go(inout e);
    let seen = match e { E::Lit(v) => v, E::Pair(a, b) => wrapping_add(a, b) };
    let mut p = E::Pair(10, 20);
    let r2 = go(inout p);
    let seen2 = match p { E::Lit(v) => v, E::Pair(a, b) => wrapping_add(a, b) };
    if wrapping_add(wrapping_add(r, seen), wrapping_add(r2, seen2)) == 72 { 0 } else { 1 }
}
"#,
    );
}

#[test]
fn match_inout_writes_struct_fields() {
    native_exits_zero(
        r#"
struct P { x: u64, y: u64 }
fn main() -> i64 {
    let mut p = P { x: 1, y: 2 };
    match inout p {
        P { x: a, y: b } => { a = wrapping_add(a, 10); b = wrapping_add(b, 20); }
    }
    if wrapping_add(p.x, p.y) == 33 { 0 } else { 1 }
}
"#,
    );
}

#[test]
fn match_inout_writes_float_and_narrow_fields_of_a_field_path() {
    native_exits_zero(
        r#"
enum E { A(u64, f64), B(u8) }
struct W { e: E, k: u64 }
fn go(inout w: W) {
    match inout w.e {
        E::A(n, f) => { n = wrapping_add(n, 1); f = f + 0.5; },
        E::B(c) => { c = wrapping_add(c, 1); }
    }
}
fn main() -> i64 {
    let mut w = W { e: E::A(5, 1.5), k: 0 };
    go(inout w);
    let ok1 = match w.e { E::A(n, f) => n == 6 && f == 2.0, E::B(c) => false };
    let mut v = W { e: E::B(7), k: 0 };
    go(inout v);
    let ok2 = match v.e { E::A(n, f) => false, E::B(c) => c == 8 };
    if ok1 && ok2 { 0 } else { 1 }
}
"#,
    );
}

#[test]
fn match_inout_names_nested_fields_in_a_loop_and_frees_the_name_after() {
    native_exits_zero(
        r#"
struct In { a: u64, b: u64 }
enum E { Lit(u64), Nest(In, u64), Gap }
fn step(inout e: E) -> u64 {
    match inout e {
        E::Lit(v) => { v = wrapping_add(v, 1); },
        E::Nest(In { a: x, b: y }, z) => {
            x = wrapping_add(x, 1);
            y = wrapping_add(y, 10);
            z = wrapping_add(z, 100);
        },
        E::Gap => {}
    }
    // The name `v` again, now an ordinary local.
    let mut v = 1000;
    v = wrapping_add(v, 1);
    v
}
fn total(in e: E) -> u64 {
    match e {
        E::Lit(v) => v,
        E::Nest(In { a: x, b: y }, z) => wrapping_add(wrapping_add(x, y), z),
        E::Gap => 0
    }
}
fn main() -> i64 {
    let mut sum: u64 = 0;
    let mut i: u64 = 0;
    let mut a = E::Lit(1);
    let mut b = E::Nest(In { a: 2, b: 3 }, 4);
    let mut c = E::Gap;
    loop {
        if i == 3 { break; }
        sum = wrapping_add(sum, step(inout a));
        sum = wrapping_add(sum, step(inout b));
        sum = wrapping_add(sum, step(inout c));
        i = wrapping_add(i, 1);
    }
    let t = wrapping_add(wrapping_add(total(a), total(b)), total(c));
    if wrapping_add(sum, t) == 9355 { 0 } else { 1 }
}
"#,
    );
}
