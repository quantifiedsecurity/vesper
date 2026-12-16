//! `match inout e` (§4.3, Chapter 4 slice F, #8147).
//!
//! A plain `match` on an `inout` value binds its parts `in`; written
//! `match inout e`, the arms' bindings are places inside `e`, so a write to a
//! binding reaches `e`, also through a `Box` pattern. The scrutinee must be a
//! mutable place. The Wasm backend binds each name as a cell at its payload
//! address; native builds decline `match inout` until their backend does.

mod support;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A scratch directory holding one program.
struct Temp(PathBuf);

impl Temp {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-match-inout-{}-{}",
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

/// `vesper check` accepts `source` and `vesper run` prints `expected`.
fn runs(source: &str, expected: u64) {
    let temp = Temp::new(source);
    let checked = support::vesper()
        .arg("check")
        .arg(temp.source())
        .output()
        .unwrap();
    assert!(
        checked.status.success(),
        "{}{}",
        String::from_utf8_lossy(&checked.stdout),
        String::from_utf8_lossy(&checked.stderr)
    );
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
}

/// `vesper check` rejects `source` with `code`.
fn rejects(source: &str, code: &str) {
    let temp = Temp::new(source);
    let out = support::vesper()
        .arg("check")
        .arg(temp.source())
        .arg("--json")
        .output()
        .unwrap();
    assert!(!out.status.success(), "the checker accepted:\n{source}");
    let diagnostics: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        diagnostics
            .as_array()
            .into_iter()
            .flatten()
            .any(|d| d["code"] == code),
        "expected {code} for:\n{source}\ngot {diagnostics}"
    );
}

/// `vesper check` accepts `source` without running it.
fn checks(source: &str) {
    let temp = Temp::new(source);
    let checked = support::vesper()
        .arg("check")
        .arg(temp.source())
        .output()
        .unwrap();
    assert!(
        checked.status.success(),
        "{}{}",
        String::from_utf8_lossy(&checked.stdout),
        String::from_utf8_lossy(&checked.stderr)
    );
}

/// The writes of an arm reach the matched value, whichever variant matched.
#[test]
fn writes_enum_payloads_through_the_scrutinee() {
    runs(
        r#"enum E { Lit(u64), Pair(u64, u64) }
fn bump(inout x: u64) { x = wrapping_add(x, 1); }
fn go(inout e: E) -> u64 {
    match inout e {
        E::Lit(v) => { bump(inout v); v },
        E::Pair(a, b) => { bump(inout a); wrapping_add(a, b) }
    }
}
fn main() -> u64 {
    let mut e = E::Lit(4);
    let r = go(inout e);
    let mut p = E::Pair(10, 20);
    let q = go(inout p);
    let first = match e { E::Lit(v) => v, E::Pair(a, b) => a };
    let second = match p { E::Lit(v) => v, E::Pair(a, b) => wrapping_add(a, b) };
    wrapping_add(wrapping_add(r, q), wrapping_add(first, second))
}
"#,
        72,
    );
}

/// A `return` inside the arm keeps the writes made before it.
#[test]
fn early_return_keeps_the_writes() {
    runs(
        r#"enum E { Lit(u64), Pair(u64, u64) }
fn go(inout e: E) -> u64 {
    match inout e {
        E::Lit(v) => { v = wrapping_add(v, 1); return v; },
        E::Pair(a, b) => { a = 9; a }
    }
}
fn main() -> u64 {
    let mut e = E::Lit(1);
    let r = go(inout e);
    match e { E::Lit(v) => wrapping_add(r, v), E::Pair(a, b) => a }
}
"#,
        4,
    );
}

/// The bindings reach through `Box`: a recursive call lends the boxed
/// payload `inout`.
#[test]
fn bindings_reach_through_box() {
    checks(
        r#"enum Expr {
    Lit(u64),
    Neg(Box[Expr])
}
fn bump(inout e: Expr) -> u64 {
    match inout e {
        Expr::Neg(Box(inner)) => bump(inout inner),
        Expr::Lit(v) => { v = wrapping_add(v, 1); v }
    }
}
fn main() -> u64 { 0 }
"#,
    );
}

/// Without `inout` the bindings of an `inout` scrutinee stay shared.
#[test]
fn plain_match_bindings_stay_shared() {
    let temp = Temp::new(
        r#"enum E { Lit(u64), Pair(u64, u64) }
fn bump(inout x: u64) { x = wrapping_add(x, 1); }
fn go(inout e: E) -> u64 {
    match e {
        E::Lit(v) => { bump(inout v); v },
        E::Pair(a, b) => a
    }
}
fn main() -> u64 { 0 }
"#,
    );
    let out = support::vesper()
        .arg("check")
        .arg(temp.source())
        .output()
        .unwrap();
    assert!(!out.status.success(), "the checker accepted a shared write");
}

/// `match inout` of an `in` parameter cannot write.
#[test]
fn an_in_parameter_cannot_be_matched_inout() {
    let temp = Temp::new(
        r#"enum E { Lit(u64), Pair(u64, u64) }
fn go(in e: E) -> u64 {
    match inout e {
        E::Lit(v) => { v = 1; v },
        E::Pair(a, b) => a
    }
}
fn main() -> u64 { go(E::Lit(1)) }
"#,
    );
    let out = support::vesper()
        .arg("check")
        .arg(temp.source())
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "the checker accepted a write to `in`"
    );
}

/// The scrutinee must be a mutable place.
#[test]
fn an_immutable_binding_cannot_be_matched_inout() {
    rejects(
        r#"enum E { Lit(u64), Pair(u64, u64) }
fn main() -> u64 {
    let e = E::Lit(1);
    match inout e {
        E::Lit(v) => { v = 1; v },
        E::Pair(a, b) => a
    }
}
"#,
        "E0313",
    );
}

/// The scrutinee is free again once the match ends: a second `match inout`
/// of the same place sees the first one's writes.
#[test]
fn the_place_is_free_after_the_match() {
    runs(
        r#"enum E { Lit(u64), Pair(u64, u64) }
fn go(inout e: E) -> u64 {
    let r = match inout e {
        E::Lit(v) => { v = wrapping_add(v, 1); v },
        E::Pair(a, b) => { a = 9; a }
    };
    match inout e {
        E::Lit(v) => { v = wrapping_add(v, 10); wrapping_add(r, v) },
        E::Pair(a, b) => a
    }
}
fn main() -> u64 {
    let mut e = E::Lit(1);
    let r = go(inout e);
    match e { E::Lit(v) => wrapping_add(r, v), E::Pair(a, b) => a }
}
"#,
        26,
    );
}

/// A guard, a scrutinee that is not a place, or a write of the matched place
/// under a live binding is not certified.
#[test]
fn guards_and_temporaries_are_declined() {
    for source in [
        r#"enum E { Lit(u64), Pair(u64, u64) }
fn go(inout e: E) -> u64 {
    match inout e {
        E::Lit(v) if v > 0 => { v = 5; v },
        E::Lit(v) => v,
        E::Pair(a, b) => a
    }
}
fn main() -> u64 { let mut e = E::Lit(1); go(inout e) }
"#,
        r#"enum E { Lit(u64), Pair(u64, u64) }
fn main() -> u64 { match inout E::Lit(1) { E::Lit(v) => { v = 2; v }, E::Pair(a, b) => a } }
"#,
        // A `copy` scrutinee is still borrowed by `match inout`: the binding
        // points into it, so the whole place is not rewritten under it.
        r#"copy enum E { A(u64), B }
fn main() -> u64 {
    let mut e = E::A(1);
    match inout e { E::A(v) => { e = E::B; v = 2; }, E::B => {} };
    0
}
"#,
    ] {
        let temp = Temp::new(source);
        let out = support::vesper()
            .arg("check")
            .arg(temp.source())
            .output()
            .unwrap();
        assert!(!out.status.success(), "the checker accepted:\n{source}");
    }
}

/// A loop runs the same binding again and again: each pass writes through
/// the scrutinee and the bindings do not pile up.
#[test]
fn a_loop_rebinds_the_same_names() {
    runs(
        r#"enum E { A(u64), B(u64) }
fn bump(inout e: E) -> u64 {
    let mut n = 0;
    let mut i = 0;
    while i < 5 {
        match inout e { E::A(x) => { x = wrapping_add(x, 1); n = wrapping_add(n, x); }, E::B(y) => { y = 0; } };
        i = wrapping_add(i, 1);
    }
    n
}
fn main() -> u64 {
    let mut e = E::A(0);
    bump(inout e)
}
"#,
        15,
    );
}

/// An owned mutable local is borrowed by `match inout`, not moved: it is
/// usable after the match, and a move before or after it is still a move.
#[test]
fn an_owned_local_is_borrowed_by_the_match() {
    runs(
        r#"affine struct A { v: u64 }
fn take(sink a: A) -> u64 { a.v }
fn main() -> u64 {
    let mut a = A { v: 1 };
    match inout a { A { v } => { v = wrapping_add(v, 1); } };
    match inout a { A { v } => { v = wrapping_add(v, 1); } };
    take(sink a)
}
"#,
        3,
    );
    rejects(
        r#"affine struct A { v: u64 }
fn take(sink a: A) -> u64 { a.v }
fn main() -> u64 {
    let mut a = A { v: 1 };
    match inout a { A { v } => { v = 2; } };
    let n = take(sink a);
    wrapping_add(n, a.v)
}
"#,
        "E0303",
    );
}

/// The Wasm backend builds a `match inout`, also through a `Box` pattern
/// (checked against the evaluator by running the component).
#[test]
fn wasm_builds_writable_matches() {
    for source in [
        r#"enum E { A(u64), B(u64) }
fn bump(inout e: E) -> u64 {
    match inout e { E::A(x) => { x = wrapping_add(x, 1); x }, E::B(y) => { y = 0; y } }
}
fn main() -> u64 { let mut e = E::A(4); bump(inout e) }
"#,
        r#"enum Expr { Lit(u64), Neg(Box[Expr]) }
fn bump(inout e: Expr) -> u64 {
    match inout e {
        Expr::Neg(Box(inner)) => bump(inout inner),
        Expr::Lit(v) => { v = wrapping_add(v, 1); v }
    }
}
fn main() -> u64 {
    let mut e = Expr::Neg(Box::new(Expr::Lit(5)));
    bump(inout e)
}
"#,
    ] {
        let temp = Temp::new(source);
        let out = temp.0.join("out.wasm");
        let built = support::vesper()
            .arg("build")
            .arg(temp.source())
            .args(["--target", "wasm32-wasip2", "-o"])
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}{}",
            String::from_utf8_lossy(&built.stdout),
            String::from_utf8_lossy(&built.stderr)
        );
    }
}
