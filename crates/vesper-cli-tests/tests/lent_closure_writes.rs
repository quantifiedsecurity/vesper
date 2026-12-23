//! Lent closures that write a caller's name (§4.2, Chapter 4 slice F, #8147).
//!
//! A closure literal written as the argument of a function-typed `inout`
//! parameter borrows each name it uses from the enclosing scope for the
//! call: `in` when it only reads the name, `inout` when its body writes it
//! (an assignment, an `inout` argument or an `inout` receiver). The checker
//! accepts such a closure over a `let mut` local or an `inout` parameter and
//! the evaluator writes through to the caller's place, and native builds
//! capture that place. The Wasm backend passes each written capture as a cell
//! that the call writes back, so it declines a written capture in a program
//! with a handler.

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
            "vesper-lent-closure-writes-{}-{}",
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

/// A closure assigns fields of a `let mut` local; each call sees the
/// previous call's writes and the caller sees the last one.
#[test]
fn assigns_a_mut_local() {
    runs(
        r#"struct S { n: u64, m: u64 }
fn apply(inout f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn main() -> u64 {
    let mut s = S { n: 5, m: 0 };
    let r = apply(|x: u64| {
        s.n = wrapping_add(s.n, x);
        s.m = 9;
        s.n
    });
    wrapping_add(wrapping_add(r, s.n), s.m)
}
"#,
        31,
    );
}

/// A closure writes through an `inout` argument and an `inout` receiver.
#[test]
fn passes_and_pushes_inout() {
    runs(
        r#"struct S { n: u64, v: ChunkSeq[u64] }
fn bump(inout s: S, d: u64) -> u64 { s.n = wrapping_add(s.n, d); s.n }
fn apply(inout f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn main() -> u64 {
    let mut s = S { n: 0, v: ChunkSeq::new[u64]() };
    let r = apply(|x: u64| {
        s.v.push(x);
        bump(inout s, x)
    });
    wrapping_add(wrapping_add(r, s.n), s.v.len())
}
"#,
        9,
    );
}

/// A closure writes an `inout` parameter of its enclosing function.
#[test]
fn writes_an_inout_parameter() {
    runs(
        r#"struct S { n: u64 }
fn bump(inout s: S) -> u64 {
    let a = apply(|x: u64| { s.n = wrapping_add(s.n, x); s.n });
    wrapping_add(a, s.n)
}
fn apply(inout f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn main() -> u64 {
    let mut s = S { n: 10 };
    let r = bump(inout s);
    wrapping_add(r, s.n)
}
"#,
        50,
    );
}

/// A closure lent to a method of a collection writes a scalar local.
#[test]
fn writes_a_local_from_a_method_callback() {
    runs(
        r#"struct Tab { vals: ChunkSeq[u64] }
impl Tab {
    pub fn each(in self, inout f: fn(in u64) -> u64) -> u64 {
        let mut acc = 0;
        for i in 0..self.vals.len() {
            match self.vals.try_get(i) {
                Option::Some(v) => { acc = wrapping_add(acc, f(in v)); },
                Option::None => {},
            }
        }
        acc
    }
}
fn main() -> u64 {
    let mut t = Tab { vals: ChunkSeq::new[u64]() };
    t.vals.push(3);
    t.vals.push(4);
    let mut total = 0;
    let r = t.each(|in v: u64| { total = wrapping_add(total, v); v });
    wrapping_add(r, total)
}
"#,
        14,
    );
}

/// A closure that only reads still borrows `in` and copies nothing.
#[test]
fn reads_stay_shared() {
    runs(
        r#"struct S { n: u64, v: ChunkSeq[u64] }
fn apply(f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn main() -> u64 {
    let mut s = S { n: 5, v: ChunkSeq::new[u64]() };
    s.v.push(7);
    apply(|x: u64| wrapping_add(wrapping_add(x, s.n), s.v.len()))
}
"#,
        15,
    );
}

/// A closure writes its capture through a function value's `inout` parameter.
#[test]
fn writes_through_a_function_value() {
    runs(
        r#"struct S { n: u64 }
fn bump(inout s: S, d: u64) -> u64 { s.n = wrapping_add(s.n, d); s.n }
fn apply(inout f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn main() -> u64 {
    let mut s = S { n: 0 };
    let t = bump;
    let r = apply(|x: u64| t(inout s, x));
    wrapping_add(r, s.n)
}
"#,
        7,
    );
}

/// Writing a local that shadows a captured name does not write the capture.
#[test]
fn shadowing_local_is_not_a_write() {
    runs(
        r#"fn apply(f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn main() -> u64 {
    let s = 10;
    apply(|x: u64| { let r = s; let mut s = 0; s = x; wrapping_add(r, s) })
}
"#,
        23,
    );
}

/// A name the closure writes must be a mutable binding.
#[test]
fn immutable_binding_is_still_rejected() {
    rejects(
        r#"struct S { n: u64 }
fn apply(inout f: fn(u64) -> u64) -> u64 { f(1) }
fn main() -> u64 {
    let s = S { n: 0 };
    apply(|x: u64| {
        s.n = 2;
        x
    })
}
"#,
        "E0313",
    );
}

/// A write that precedes a same-spelled local is still a write to the
/// caller's name: only the local's own scope is excluded.
#[test]
fn write_before_a_shadowing_local_still_writes() {
    runs(
        r#"fn apply(inout f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn main() -> u64 {
    let mut s = 0;
    apply(|x: u64| { s = x; let s = 0; wrapping_add(s, x) });
    s
}
"#,
        2,
    );
}

/// An `inout` parameter is written by a closure lent to a method.
#[test]
fn writes_an_inout_parameter_from_a_method_callback() {
    runs(
        r#"struct Tab { vals: ChunkSeq[u64] }
impl Tab {
    pub fn each(in self, inout f: fn(in u64) -> u64) -> u64 {
        let mut acc = 0;
        for i in 0..self.vals.len() {
            match self.vals.try_get(i) {
                Option::Some(v) => { acc = wrapping_add(acc, f(in v)); },
                Option::None => {},
            }
        }
        acc
    }
}
fn sum(in t: Tab, inout total: u64) -> u64 {
    t.each(|in v: u64| { total = wrapping_add(total, v); v })
}
fn main() -> u64 {
    let mut t = Tab { vals: ChunkSeq::new[u64]() };
    t.vals.push(3);
    t.vals.push(4);
    let mut total = 0;
    let r = sum(t, inout total);
    wrapping_add(r, total)
}
"#,
        14,
    );
}

/// A closure that writes a name cannot be lent next to another argument
/// that borrows the same name.
#[test]
fn writer_beside_a_shared_argument_is_not_certified() {
    for source in [
        r#"struct S { n: u64 }
fn use_both(inout f: fn(u64) -> u64, in s: S) -> u64 { wrapping_add(f(1), s.n) }
fn main() -> u64 {
    let mut s = S { n: 0 };
    use_both(|x: u64| { s.n = x; x }, in s)
}
"#,
        r#"struct S { v: ChunkSeq[u64] }
fn use_both(inout f: fn(u64) -> u64, in s: S) -> u64 { wrapping_add(f(1), s.v.len()) }
fn main() -> u64 {
    let mut s = S { v: ChunkSeq::new[u64]() };
    use_both(|x: u64| { s.v.push(x); x }, in s)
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

/// A literal lent through a function value writes the caller's name, and a
/// write in a `let` initializer is to the outer binding it shadows afterwards.
#[test]
fn writes_through_an_alias_and_a_shadowing_initializer() {
    runs(
        r#"fn apply(inout f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn main() -> u64 {
    let mut s = 0;
    let a = apply;
    a(|x: u64| { s = x; x });
    let mut t = 5;
    apply(|x: u64| { let t = { t = x; x }; t });
    wrapping_add(s, t)
}
"#,
        4,
    );
}

/// A literal lent through a function value writes an enclosing `inout`
/// parameter, and a `for` iterable's write is not the loop binding's.
#[test]
fn writes_an_inout_parameter_through_an_alias() {
    runs(
        r#"fn apply(inout f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn update(inout s: u64) -> u64 { let a = apply; a(|x: u64| { s = x; x }) }
fn main() -> u64 {
    let mut s = 0;
    let r = update(inout s);
    wrapping_add(r, s)
}
"#,
        5,
    );
}

#[test]
fn for_iterable_write_is_to_the_outer_name() {
    runs(
        r#"fn apply(inout f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn main() -> u64 {
    let mut t = 7;
    apply(|x: u64| { let mut n = 0; for t in 0..(wrapping_add(x, { t = x; 0 })) { n = t; }; n });
    t
}
"#,
        2,
    );
}

/// `a.set(i, v)` of a captured fixed array is a write to the array.
#[test]
fn writes_a_fixed_array_with_set() {
    runs(
        r#"fn apply(inout f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn main() -> u64 {
    let mut a: [u64; 2] = [0, 0];
    apply(|x: u64| { a.set(0, x); x });
    a[0]
}
"#,
        2,
    );
}

/// A scalar argument computed before the literal is copied out and keeps no
/// loan, so the literal may write the name it read.
#[test]
fn writer_after_a_copied_scalar_argument_runs() {
    runs(
        r#"fn both(a: u64, inout f: fn(u64) -> u64) -> u64 { wrapping_add(a, f(1)) }
fn main() -> u64 {
    let mut s = 5;
    both(wrapping_add(s, 1), |x: u64| { s = x; x })
}
"#,
        7,
    );
}

/// A mutable element view of a captured sequence writes the sequence.
#[test]
fn writes_through_a_mutable_element_view() {
    runs(
        r#"fn apply(inout f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn main() -> u64 {
    let mut xs = ChunkSeq::new[u64]();
    xs.push(0);
    apply(|x: u64| { match xs.try_get_mut(0) { Option::Some(v) => { v = x; x }, Option::None => 0 } });
    xs.try_get(0).unwrap_or(99)
}
"#,
        2,
    );
}

/// A handled abort keeps the writes of the closures called before it.
#[test]
fn writer_in_a_program_with_a_fail_handler() {
    runs(
        r#"copy struct Refusal { code: i64 }
fn refuse(code: i64) -> i64 eff [Fail[Refusal]] {
    if code > 5 { Fail::raise(Refusal { code }); }
    code
}
fn apply(inout f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn main() -> i64 {
    let mut t = 0;
    apply(|x: u64| { t = x; x });
    handle Fail[Refusal] in { refuse(30) } with { return result => result, raise(error, _) => 41 }
}
"#,
        41,
    );
}

/// An operation the closure performs captures the frames that hold the
/// written name, and the clause resumes them at another depth.
#[test]
fn writer_that_performs_an_operation() {
    runs(
        r#"effect Ask { fn ask(x: u64) -> u64; }
fn apply(inout f: fn(u64) -> u64 eff [Ask]) -> u64 eff [Ask] { wrapping_add(f(1), f(2)) }
fn body() -> u64 eff [Ask] {
    let mut t = 0;
    let r = apply(|x: u64| { t = wrapping_add(t, Ask::ask(x)); x });
    wrapping_add(wrapping_mul(t, 10), r)
}
fn main() -> u64 {
    handle Ask in { body() } with {
        return result => result,
        ask(x, resume) => { let held = 100; let answer = resume(wrapping_add(x, held)); answer },
    }
}
"#,
        2033,
    );
}

/// A writer lent across an operation of the callee still writes the name.
#[test]
fn writer_called_before_and_after_a_resume() {
    runs(
        r#"effect Ask { fn ask(x: u64) -> u64; }
fn apply(inout f: fn(u64) -> u64) -> u64 eff [Ask] {
    let a = f(1);
    let b = Ask::ask(0);
    wrapping_add(wrapping_add(a, b), f(2))
}
fn body() -> u64 eff [Ask] {
    let mut t = 0;
    let r = apply(|x: u64| { t = wrapping_add(t, x); t });
    wrapping_add(wrapping_mul(t, 100), r)
}
fn main() -> u64 {
    handle Ask in { body() } with {
        return result => result,
        ask(x, resume) => { let held = 7; let answer = resume(wrapping_add(x, held)); answer },
    }
}
"#,
        311,
    );
}

/// A clause performs to an outer handler before it resumes.
#[test]
fn writer_across_nested_handlers() {
    runs(
        r#"effect Inner { fn inner(x: u64) -> u64; }
effect Outer { fn outer(x: u64) -> u64; }
fn apply(inout f: fn(u64) -> u64) -> u64 eff [Inner] {
    let a = f(1);
    let b = Inner::inner(0);
    wrapping_add(wrapping_add(a, b), f(2))
}
fn body() -> u64 eff [Inner] {
    let mut t = 0;
    let r = apply(|x: u64| { t = wrapping_add(t, x); t });
    wrapping_add(wrapping_mul(t, 100), r)
}
fn main() -> u64 {
    handle Outer in {
        handle Inner in { body() } with {
            return result => result,
            inner(x, resume) => { let held = 5; let got = Outer::outer(x); let answer = resume(wrapping_add(got, held)); answer },
        }
    } with {
        return result => result,
        outer(x, resume) => { let extra = 2; let more = 3; let answer = resume(wrapping_add(x, wrapping_add(extra, more))); answer },
    }
}
"#,
        314,
    );
}

/// A name declared between two handlers moves with the outer resume.
#[test]
fn writer_of_a_name_between_handlers() {
    runs(
        r#"effect Inner { fn inner(x: u64) -> u64; }
effect Outer { fn outer(x: u64) -> u64; }
fn apply(inout f: fn(u64) -> u64) -> u64 eff [Inner] {
    let a = f(1);
    let b = Inner::inner(0);
    wrapping_add(wrapping_add(a, b), f(2))
}
fn middle() -> u64 eff [Outer] {
    let mut mid = 0;
    let r = handle Inner in { apply(|x: u64| { mid = wrapping_add(mid, x); mid }) } with {
        return result => result,
        inner(x, resume) => { let held = 5; let got = Outer::outer(x); let answer = resume(wrapping_add(got, held)); answer },
    };
    wrapping_add(wrapping_mul(mid, 100), r)
}
fn main() -> u64 {
    handle Outer in { middle() } with {
        return result => result,
        outer(x, resume) => { let extra = 2; let more = 3; let answer = resume(wrapping_add(x, wrapping_add(extra, more))); answer },
    }
}
"#,
        314,
    );
}

/// Names declared inside and outside the handled body.
#[test]
fn writer_of_names_on_both_sides_of_a_handler() {
    runs(
        r#"effect Ask { fn ask(x: u64) -> u64; }
fn apply(inout f: fn(u64) -> u64) -> u64 eff [Ask] {
    let a = f(1);
    let b = Ask::ask(0);
    wrapping_add(wrapping_add(a, b), f(2))
}
fn main() -> u64 {
    let mut total = 0;
    let v = handle Ask in {
        let mut inside = 0;
        let r = apply(|x: u64| { inside = wrapping_add(inside, x); total = wrapping_add(total, x); x });
        wrapping_add(r, wrapping_mul(inside, 100))
    } with {
        return result => result,
        ask(x, resume) => { let held = 9; let answer = resume(wrapping_add(x, held)); answer },
    };
    wrapping_add(v, wrapping_mul(total, 1000))
}
"#,
        3312,
    );
}

/// While a clause runs, the frames that hold a written name are suspended:
/// calling the writer then declines.
#[test]
fn writer_called_by_a_clause_is_declined() {
    let temp = Temp::new(
        r#"effect Run { fn run(f: fn(u64) -> u64) -> u64; }
fn body() -> u64 eff [Run] {
    let mut t = 0;
    let r = Run::run(|x: u64| { t = x; x });
    wrapping_add(r, t)
}
fn main() -> u64 {
    handle Run in { body() } with {
        return result => result,
        run(f, resume) => { let v = f(5); resume(v) },
    }
}
"#,
    );
    let out = support::vesper()
        .arg("run")
        .arg(temp.source())
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "declining is the only safe answer here"
    );
}

/// The Wasm backend builds a lent closure that writes a capture: the word in
/// its capture block is a cell the call writes back (checked against the
/// evaluator by running the component, `wasmtime run --invoke 'main()'`).
#[test]
fn wasm_builds_a_writer() {
    wasm_builds(
        r#"fn apply(inout f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn main() -> u64 {
    let mut t = 7;
    let r = apply(|x: u64| { t = wrapping_add(t, x); t });
    wrapping_add(wrapping_mul(r, 2), t) % 250
}
"#,
    );
}

/// An `inout` parameter captured by a writer is passed on as its own cell.
#[test]
fn wasm_builds_a_writer_over_inout_parameters() {
    wasm_builds(
        r#"struct S { n: u64, v: ChunkSeq[u64] }
fn apply(inout f: fn(u64) -> u64) -> u64 { wrapping_add(f(1), f(2)) }
fn go(inout s: S, inout k: u64) -> u64 {
    let r = apply(|x: u64| { s.n = wrapping_add(s.n, x); s.v.push(x); k = wrapping_add(k, 10); k });
    wrapping_add(wrapping_add(r, s.n), s.v.len())
}
fn main() -> u64 {
    let mut s = S { n: 1, v: ChunkSeq::new[u64]() };
    let mut k = 5;
    let a = go(inout s, inout k);
    wrapping_add(wrapping_add(a, k), s.n)
}
"#,
    );
}

/// The write would reach the caller only when the call returns, so Wasm
/// refuses it where a handler could look first.
#[test]
fn wasm_declines_a_writer_in_a_program_with_handlers() {
    let temp = Temp::new(
        r#"effect Ask { fn ask(x: u64) -> u64; }
fn apply(inout f: fn(u64) -> u64) -> u64 eff [Ask] {
    let a = f(1);
    let b = Ask::ask(0);
    wrapping_add(wrapping_add(a, b), f(2))
}
fn main() -> u64 {
    let mut total = 0;
    let v = handle Ask in {
        let mut inside = 0;
        let r = apply(|x: u64| { inside = wrapping_add(inside, x); total = wrapping_add(total, x); x });
        wrapping_add(r, wrapping_mul(inside, 100))
    } with {
        return result => result,
        ask(x, resume) => { let held = 9; let answer = resume(wrapping_add(x, held)); answer },
    };
    wrapping_add(v, wrapping_mul(total, 1000))
}
"#,
    );
    let out = support::vesper()
        .arg("build")
        .arg(temp.source())
        .args(["--target", "wasm32-wasip2", "-o"])
        .arg(temp.0.join("out.wasm"))
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "Wasm built a writer beside a handler"
    );
}

/// `vesper build --target wasm32-wasip2` of `source` succeeds.
fn wasm_builds(source: &str) {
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
    assert!(out.exists(), "no component was written");
}

#[test]
fn move_capturing_lent_closure_conflicts_with_sibling_read() {
    rejects(
        r#"affine struct Token { id: u64 }
fn consume(sink t: Token) -> u64 { let Token { id } = t; id }
fn combine(f: fn() -> u64, n: u64) -> u64 { wrapping_add(f(), n) }
fn main() -> u64 {
    let tok = Token { id: 9 };
    combine(|| consume(sink tok), tok.id)
}
"#,
        "E0305",
    );
}

#[test]
fn copy_capturing_lent_closure_does_not_conflict_with_sibling_read() {
    runs(
        r#"copy struct Token { id: u64 }
fn consume(sink t: Token) -> u64 { let Token { id } = t; id }
fn combine(f: fn() -> u64, n: u64) -> u64 { wrapping_add(f(), n) }
fn main() -> u64 {
    let tok = Token { id: 9 };
    combine(|| consume(sink tok), tok.id)
}
"#,
        18,
    );
}
