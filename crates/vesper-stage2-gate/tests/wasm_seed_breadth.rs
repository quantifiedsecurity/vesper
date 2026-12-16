//! Rust exit gap wave 1 lane 9 (#1506): slices, `Str`/`String` bytes,
//! `ChunkSeq`, narrow and wide integers, constant tables and compiler
//! packages in `@vesper/wasm-backend`, built by stage A (today's
//! `@vesper/stage2`, built by the committed seed) and run under Wasmtime.
//! Moved from the root package (#2904), where the Rust front end fed the
//! backend and the Rust evaluator was the oracle: each answer below is the
//! evaluator's, recorded at the move.
mod support;

use support::packages::write_probe;
use support::programs::{answer, build, build_dir, manifest};
use support::{Ctx, fresh, with_large_stack};

/// Builds each program with stage A and checks `main`'s answer, except
/// for the known Stage 2 gaps `(program, issue)`, which must still answer
/// differently (refused, or a wrong answer) until their issue is fixed.
fn check_answers(label: &str, programs: &[&str], answers: &[&str], gaps: &[(usize, u32)]) {
    assert_eq!(
        programs.len(),
        answers.len(),
        "{label}: one answer per program"
    );
    let mut failures = vec![];
    for (i, (src, want)) in programs.iter().zip(answers).enumerate() {
        let stem = format!("{label}-{i}");
        let got = match build(&stem, &manifest(&stem, &[], &[]), src) {
            Ok(component) => answer(&component, &Ctx::default()),
            Err(e) => format!("refused: {e}"),
        };
        match gaps.iter().find(|(gap, _)| *gap == i) {
            Some((_, issue)) if got == *want => failures.push(format!(
                "{label} #{i} now answers like the evaluator: remove it from the gaps (#{issue})"
            )),
            Some(_) => {}
            None if got != *want => {
                failures.push(format!("{label} #{i}: wasm {got}, evaluator {want}\n{src}"))
            }
            None => {}
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// Programs that each use an operation the Rust wasm backend refused
/// (`Op::Seq` or an integer conversion). Indexing that can fail needs a
/// `Fail` handler in `main`, so these use the total forms.
const SEED_PROGRAMS: &[&str] = &[
    // ChunkSeq push in a loop, a slice parameter, try_get.
    r#"fn sum(in s: Slice[u64]) -> u64 { let mut t: u64 = 0; for i in 0..s.len() { match s.try_get(i) { Option::Some(x) => { t = wrapping_add(t, x); }, Option::None => {} } } t }
fn main() -> u64 { let mut s = ChunkSeq::new[u64](); for i in 0..100 { s.push(wrapping_mul(i, i)); } wrapping_add(sum(s.as_slice()), s.len()) }"#,
    // String push_str growth, String passed as Str, try_byte_at.
    r#"fn count(in s: Str, b: u8) -> u64 { let mut n: u64 = 0; for i in 0..s.len() { match s.try_byte_at(i) { Option::Some(x) => { if x == b { n = wrapping_add(n, 1); } }, Option::None => {} } } n }
fn main() -> u64 { let mut s = String::new(); for i in 0..20 { s.push_str("ab"); s.push_str("a"); } let t = "banana"; wrapping_add(wrapping_mul(count(s, 97), 1000), count(t, 97)) }"#,
    // with_capacity growth, pop, last, truncate, clear.
    r#"fn main() -> u64 { let mut s = ChunkSeq::with_capacity[u64](2); for i in 0..10 { s.push(wrapping_add(i, 1)); }
  let mut t: u64 = 0;
  match s.pop() { Option::Some(x) => { t = wrapping_add(t, x); }, Option::None => {} }
  match s.last() { Option::Some(x) => { t = wrapping_add(t, wrapping_mul(x, 100)); }, Option::None => {} }
  s.truncate(3); t = wrapping_add(t, wrapping_mul(s.len(), 10000));
  s.clear(); match s.pop() { Option::Some(x) => { t = wrapping_add(t, 7); }, Option::None => { t = wrapping_add(t, 1000000); } }
  t }"#,
    // ChunkSeq[u8] (one-byte elements), try_set in and out of bounds, widen_u64.
    r#"fn main() -> u64 { let mut s = ChunkSeq::new[u8](); for i in 0..10 { s.push(3); }
  let ok = s.try_set(4, 9); let bad = s.try_set(40, 9);
  let mut t: u64 = 0; for i in 0..s.len() { match s.try_get(i) { Option::Some(x) => { t = wrapping_add(wrapping_mul(t, 10), widen_u64(x)); }, Option::None => {} } }
  if ok && !bad { t } else { 0 } }"#,
    // Sub-strings of a literal, Str parameters, as_bytes and byte-slice eq.
    r#"fn same(in a: Str, in b: Str) -> bool { a.as_bytes().eq(b.as_bytes()) }
fn kind(in s: Str) -> u64 { if same(s, "let") { 1 } else if same(s, "fn") { 2 } else { 3 } }
fn main() -> u64 { let src = "fn let x"; wrapping_add(wrapping_add(kind(src[0..2]), wrapping_mul(kind(src[3..6]), 10)), wrapping_mul(kind(src[7..8]), 100)) }"#,
    // push_char of 1- to 4-byte scalars and a surrogate, String ==.
    r#"fn main() -> u64 { let mut s = String::new(); let a = s.push_char(104); let b = s.push_char(233); let c = s.push_char(8364); let d = s.push_char(128512); let e = s.push_char(55296);
  let mut t = String::new(); t.push_str("h"); t.push_str("é€😀");
  let n = s.len(); if a && b && c && d && !e && s == t { n } else { 0 } }"#,
    // try_read_u64_le and try_read_u32_be on a ChunkSeq and a slice.
    r#"fn main() -> u64 { let mut s = ChunkSeq::new[u8](); for i in 0..12 { s.push(wrapping_u8(wrapping_add(i, 1))); }
  let a = match s.try_read_u64_le(1) { Option::Some(x) => x, Option::None => 0 };
  let b = match s.try_read_u64_le(5) { Option::Some(x) => x, Option::None => 77 };
  let c = match s.as_slice().try_read_u32_be(0) { Option::Some(x) => widen_u64(x), Option::None => 0 };
  wrapping_add(wrapping_add(a, b), c) }"#,
    // An inout ChunkSeq parameter that grows in the callee, wrapping_u8.
    r#"fn fill(inout s: ChunkSeq[u8], n: u64) { for i in 0..n { s.push(wrapping_u8(i)); } }
fn total(in s: Slice[u8]) -> u64 { let mut t: u64 = 0; for i in 0..s.len() { match s.try_get(i) { Option::Some(x) => { t = wrapping_add(t, widen_u64(x)); }, Option::None => {} } } t }
fn main() -> u64 { let mut s = ChunkSeq::new[u8](); fill(inout s, 30); fill(inout s, 40); wrapping_add(total(s.as_slice()), wrapping_mul(s.len(), 100000)) }"#,
    // A ChunkSeq field of a struct pushed through its place.
    r#"struct B { xs: ChunkSeq[u64], n: u64 }
fn main() -> u64 { let mut b = B { xs: ChunkSeq::new[u64](), n: 5 }; for i in 0..50 { b.xs.push(i); b.n = wrapping_add(b.n, 1); }
  let mut t: u64 = 0; for i in 0..b.xs.len() { match b.xs.try_get(i) { Option::Some(x) => { t = wrapping_add(t, x); }, Option::None => {} } } wrapping_add(t, wrapping_mul(b.n, 1000)) }"#,
    // replace of a ChunkSeq, swap of two locals.
    r#"fn main() -> u64 { let mut s = ChunkSeq::new[u64](); s.push(1); s.push(2); let old = replace(inout s, ChunkSeq::new[u64]()); s.push(10);
  let mut a: u64 = 3; let mut b: u64 = 4; swap(inout a, inout b);
  wrapping_add(wrapping_add(wrapping_mul(old.len(), 100), s.len()), wrapping_add(wrapping_mul(a, 1000), wrapping_mul(b, 10000))) }"#,
    // A ChunkSeq of structs.
    r#"struct P { x: u64, y: u64 }
fn main() -> u64 { let mut s = ChunkSeq::new[P](); for i in 0..20 { s.push(P { x: i, y: wrapping_mul(i, 2) }); }
  let mut t: u64 = 0; for i in 0..s.len() { match s.try_get(i) { Option::Some(p) => { t = wrapping_add(t, wrapping_add(p.x, p.y)); }, Option::None => {} } } t }"#,
    // A literal pushed to in a loop (copied, not written), clear, push_str.
    r#"fn main() -> u64 { let mut total: u64 = 0; for i in 0..3 { let mut t = "ab"; t.push_str("c"); total = wrapping_add(total, t.len()); }
  let a = "xy"; let mut b = String::new(); b.push_str(a); b.push_str("cd"); b.clear(); b.push_str("q");
  wrapping_add(wrapping_add(total, wrapping_mul(a.len(), 10)), wrapping_mul(b.len(), 100)) }"#,
    // Atomic operations, which the port intercepts (one thread).
    r#"struct Job { chunk: u64, total: Atomic[u64] }
fn add(in job: Job, i: u64) { job.total.fetch_add(i, MemoryOrder::Relaxed); }
fn main() -> u64 { let job = Job { chunk: 1000, total: Atomic::new(0) }; for i in 0..4 { add(job, i); } job.total.load(MemoryOrder::SeqCst) }"#,
    // A `Str` view sliced off a char boundary faults, as the evaluator does.
    r#"fn n(in s: Str) -> u64 { s.len() }
fn cut(in s: Str) -> u64 { n(s[1..2]) }
fn main() -> u64 { cut("aéb") }"#,
    // A `Str` view sliced on char boundaries.
    r#"fn n(in s: Str) -> u64 { s.len() }
fn cut(in s: Str) -> u64 { n(s[1..3]) }
fn main() -> u64 { cut("aéb") }"#,
    // An atomic update in tail position.
    r#"fn main() -> u64 { let a: Atomic[u64] = Atomic::new(5); a.fetch_add(1, MemoryOrder::Relaxed) }"#,
    // A temporary mutable view passed `inout`.
    r#"fn bump(inout v: Slice[u64]) { for i in 0..v.len() { let ok = v.try_set(i, wrapping_add(i, 7)); } }
fn main() -> u64 { let mut s = ChunkSeq::new[u64](); s.push(1); s.push(2); s.push(3); bump(inout s.as_slice_mut());
  let mut t: u64 = 0; for i in 0..s.len() { match s.try_get(i) { Option::Some(x) => { t = wrapping_add(wrapping_mul(t, 10), x); }, Option::None => {} } } t }"#,
    // Ranged fill on bytes and a subslice of words, including both invalid
    // interval shapes, an empty interval and the checked form's handler.
    r#"fn words(inout s: Slice[u64]) -> bool {
  let a = s.try_fill(1, 3, 42); let b = s.try_fill(2, 1, 99);
  let c = s.try_fill(1, 4, 99); let d = s.try_fill(3, 3, 99);
  a && !b && !c && d
}
fn main() -> u64 {
  let mut s = ChunkSeq::new[u64](); s.resize(5, 1);
  let mut b = ChunkSeq::new[u8](); b.resize(5, 2);
  let ok = words(inout s[1..4]);
  let fault = handle Fail[RuntimeError] in { b.fill(1, 4, 3); b.fill(4, 6, 9); 0 } with { return v => v, raise(e, k) => 1, };
  let mut d: u64 = fault;
  for i in 0..5 { match s.try_get(i) { Option::Some(x) => { d = wrapping_add(wrapping_mul(d, 31), x); }, Option::None => {} }
                  match b.try_get(i) { Option::Some(x) => { d = wrapping_add(wrapping_mul(d, 31), widen_u64(x)); }, Option::None => {} } }
  if ok { d } else { 0 }
}"#,
];
/// The evaluator's answers to [`SEED_PROGRAMS`].
const SEED_ANSWERS: &[&str] = &[
    "328450",
    "40003",
    "1030910",
    "3333933333",
    "312",
    "10",
    "650777868607293011",
    "7001215",
    "56225",
    "34201",
    "570",
    "129",
    "6",
    "trap",
    "2",
    "5",
    "789",
    "847805072790551",
];
/// Programs of [`SEED_PROGRAMS`] Stage 2 does not build or run like the
/// evaluator yet, with their issues: none now.
const SEED_GAPS: &[(usize, u32)] = &[];

#[test]
fn sequences_and_strings_run_like_the_evaluator() {
    with_large_stack(|| check_answers("seq", SEED_PROGRAMS, SEED_ANSWERS, SEED_GAPS));
}

#[test]
fn unused_wide_literal_does_not_block_wasm_build() {
    with_large_stack(|| {
        check_answers(
            "unused-wide-literal",
            &["fn unused() -> i64 { let wide = 18446744073709551616; 0 }
               fn main() -> u64 { 42 }"],
            &["42"],
            &[],
        );
    });
}

/// The evaluator's answer to `STR_LITERALS`.
const STR_LITERALS_ANSWER: &str = "4369";

#[test]
fn str_literals_return_packed_views() {
    with_large_stack(|| {
        let source = r#"
fn word(flag: bool) -> Str {
    if flag { "open" } else { "é" }
}
fn main() -> u64 {
    let ascii = word(true);
    let unicode = word(false);
    let byte = match unicode.try_byte_at(1) {
        Option::Some(b) => widen_u64(b),
        Option::None => 0,
    };
    wrapping_add(wrapping_mul(ascii.as_bytes().len(), 1000),
                 wrapping_add(wrapping_mul(unicode.len(), 100), byte))
}
"#;
        check_answers("str-literals", &[source], &[STR_LITERALS_ANSWER], &[]);
    });
}

/// What `views-reached` answers: `by_index` writes the one element in
/// place, so the sequence keeps its length.
const VIEW_REACHED_ANSWER: &str = "1";

#[test]
fn mutable_element_views_build_when_reached() {
    with_large_stack(|| {
        let prefix = r#"fn set(inout x: u64) { x = 3; }
fn by_index(inout s: ChunkSeq[u64]) eff [Fail[RuntimeError]] { set(inout s[0]); }
"#;
        let unused = format!("{prefix}fn main() -> u64 {{ 7 }}");
        check_answers("views-unused", &[&unused], &["7"], &[]);
        let source = format!(
            "{prefix}fn main() -> u64 {{ let mut s = ChunkSeq::new[u64](); s.push(1); handle Fail[RuntimeError] in {{ by_index(inout s); }} with {{ return v => v, raise(e, k) => (), }}; s.len() }}"
        );
        check_answers("views-reached", &[&source], &[VIEW_REACHED_ANSWER], &[]);
    });
}

#[test]
fn try_get_mut_runs_like_the_evaluator() {
    with_large_stack(|| {
        let source = r#"
struct Pair { a: u64, b: u64 }
fn set(inout x: u64) { x = 3; }
fn main() -> u64 {
    let mut s = ChunkSeq::new[u64]();
    s.push(1);
    s.push(10);
    match s.try_get_mut(0) {
        Option::Some(x) => set(inout x),
        Option::None => {},
    }
    let mut ps = ChunkSeq::new[Pair]();
    ps.push(Pair { a: 4, b: 5 });
    match ps.try_get_mut(0) {
        Option::Some(p) => { p.b = 9; },
        Option::None => {},
    }
    let old = match ps.try_get_mut(0) {
        Option::Some(p) => replace(inout p, Pair { a: 20, b: 30 }),
        Option::None => Pair { a: 0, b: 0 },
    };
    let oob = match ps.try_get_mut(5) {
        Option::Some(p) => p.a,
        Option::None => 7,
    };
    let s0 = match s.try_get(0) { Option::Some(v) => v, Option::None => 0 };
    let p0_sum = match ps.try_get(0) {
        Option::Some(v) => wrapping_add(wrapping_mul(v.a, 10), v.b),
        Option::None => 0,
    };
    wrapping_add(
        wrapping_add(wrapping_mul(s0, 10000), wrapping_mul(old.b, 1000)),
        wrapping_add(p0_sum, oob)
    )
}
"#;
        check_answers("try-get-mut", &[source], &["39237"], &[]);
    });
}

/// A field path through a sequence element (`xs[i].f = v`, `xs[i].f.push(t)`,
/// `g(inout xs[i].f)`) is a view of that element (#7224): each form writes in
/// place, the value operands that read the sequence run first, and an index
/// past the end raises `IndexOutOfBounds`. The answer is the sum of the four
/// calls: 123 + 125 + the handler's 4000 + 236.
#[test]
fn element_paths_run_like_the_evaluator() {
    with_large_stack(|| {
        let source = r#"
pub struct Stats {
    hits: u64,
}
pub struct W {
    ticks: u64,
    own: ChunkSeq[u64],
    stats: Stats,
}
pub struct P {
    ws: ChunkSeq[W],
    base: u64,
}
fn bump(inout s: Stats, by: u64) {
    s.hits = wrapping_add(s.hits, by);
}
fn drain(inout v: ChunkSeq[u64]) -> u64 {
    let mut t: u64 = 0;
    loop {
        match v.pop() {
            Option::Some(x) => t = wrapping_add(t, x),
            Option::None => break,
        }
    }
    t
}
fn work(inout p: P, i: u64) -> u64 eff [Fail[RuntimeError]] {
    p.ws[i].ticks = wrapping_add(p.ws[i].ticks, 5);
    p.ws[i].own.push(7);
    p.ws[i].own.push(wrapping_add(p.ws[i].ticks, 1));
    bump(inout p.ws[i].stats, 3);
    p.ws[i].stats.hits = wrapping_add(p.ws[i].stats.hits, p.base);
    let r = drain(inout p.ws[i].own);
    wrapping_add(wrapping_add(r, p.ws[i].ticks), p.ws[i].stats.hits)
}
fn main() -> u64 {
    let mut p = P { ws: ChunkSeq::new(), base: 100 };
    let mut k: u64 = 0;
    loop {
        if k >= 3 { break; }
        p.ws.push(W { ticks: k, own: ChunkSeq::new(), stats: Stats { hits: 0 } });
        k = wrapping_add(k, 1);
    }
    let a = handle Fail[RuntimeError] in { work(inout p, 1) } with { return x => x, raise(e, k) => 1000 };
    let b = handle Fail[RuntimeError] in { work(inout p, 2) } with { return x => x, raise(e, k) => 2000 };
    let c = handle Fail[RuntimeError] in { work(inout p, 9) } with { return x => x, raise(e, k) => 4000 };
    let d = handle Fail[RuntimeError] in { work(inout p, 1) } with { return x => x, raise(e, k) => 8000 };
    wrapping_add(wrapping_add(a, b), wrapping_add(c, d))
}
"#;
        check_answers("element-paths", &[source], &["4484"], &[]);
    });
}

/// A value operand that mentions the viewed sequence runs before the view
/// lends it, as in Rust's `element_paths`: `xs[0].ticks = add_first(inout xs)`
/// on an empty `xs` adds the element first. 41 + (5 + 2).
#[test]
fn element_path_operands_that_mention_the_sequence_run_first() {
    with_large_stack(|| {
        let source = r#"
pub struct W {
    ticks: u64,
}
fn add_first(inout v: ChunkSeq[W]) -> u64 {
    v.push(W { ticks: 0 });
    41
}
fn put_one(inout v: ChunkSeq[W], t: u64) -> u64 {
    v.push(W { ticks: t });
    t
}
fn hoist(inout xs: ChunkSeq[W]) -> u64 eff [Fail[RuntimeError]] {
    xs[0].ticks = add_first(inout xs);
    xs[0].ticks
}
fn hoist_call(inout xs: ChunkSeq[W]) -> u64 eff [Fail[RuntimeError]] {
    xs[1].ticks = wrapping_add(put_one(inout xs, 5), xs[0].ticks);
    xs[1].ticks
}
fn main() -> u64 {
    let mut xs: ChunkSeq[W] = ChunkSeq::new();
    let a = handle Fail[RuntimeError] in { hoist(inout xs) } with { return x => x, raise(e, k) => 1000 };
    let mut ys: ChunkSeq[W] = ChunkSeq::new();
    ys.push(W { ticks: 2 });
    let b = handle Fail[RuntimeError] in { hoist_call(inout ys) } with { return x => x, raise(e, k) => 2000 };
    wrapping_add(a, b)
}
"#;
        check_answers("element-path-operands", &[source], &["48"], &[]);
    });
}

/// Every index a call borrows through is evaluated before its other operands,
/// as in Rust's `element_paths`: `ys[j]` names element 0 though `bump` then
/// sets `j` to 1. The element writes are 9 and 10, so the answer is 10.
#[test]
fn element_path_indices_are_evaluated_before_the_operands() {
    with_large_stack(|| {
        let source = r#"
pub struct W {
    ticks: u64,
}
fn bump(inout j: u64) -> u64 {
    j = 1;
    9
}
fn set_both(inout a: W, inout b: W, v: u64) {
    a.ticks = v;
    b.ticks = wrapping_add(v, 1);
}
fn two(inout xs: ChunkSeq[W], inout ys: ChunkSeq[W], inout j: u64) -> u64 eff [Fail[RuntimeError]] {
    set_both(inout xs[0], inout ys[j], bump(inout j));
    wrapping_add(ys[0].ticks, wrapping_mul(ys[1].ticks, 100))
}
fn main() -> u64 {
    let mut xs: ChunkSeq[W] = ChunkSeq::new();
    xs.push(W { ticks: 0 });
    let mut ys: ChunkSeq[W] = ChunkSeq::new();
    ys.push(W { ticks: 0 });
    ys.push(W { ticks: 0 });
    let mut j: u64 = 0;
    handle Fail[RuntimeError] in { two(inout xs, inout ys, inout j) } with { return x => x, raise(e, k) => 5000 }
}
"#;
        check_answers("element-path-indices", &[source], &["10"], &[]);
    });
}

/// Narrow integers: wrapping, bit, rotate and checked arithmetic.
const NARROW_PROGRAMS: &[&str] = &[
    r#"fn main() -> u64 {
    let a: i8 = -100;
    let b: i8 = 30;
    let c: i8 = wrapping_add(a, b);
    let d: i8 = wrapping_mul(a, 2);
    let e: i8 = ~a;
    let f: i8 = -(-12);
    let g: i16 = -20000;
    let h: i16 = wrapping_sub(g, 15000);
    let i: u16 = 50000;
    let j: u16 = wrapping_add(i, 20000);
    let k: i32 = -1000000000;
    let l: i32 = wrapping_mul(k, 3);
    let m: i32 = rotate_left(k, 5);
    let n: i32 = rotate_right(k, 5);
    let mut acc: u64 = 0;
    acc = wrapping_add(acc, wrapping_u64(widen_i64(c)));
    acc = wrapping_add(wrapping_mul(acc, 31), wrapping_u64(widen_i64(d)));
    acc = wrapping_add(wrapping_mul(acc, 31), wrapping_u64(widen_i64(e)));
    acc = wrapping_add(wrapping_mul(acc, 31), wrapping_u64(widen_i64(f)));
    acc = wrapping_add(wrapping_mul(acc, 31), wrapping_u64(widen_i64(h)));
    acc = wrapping_add(wrapping_mul(acc, 31), widen_u64(j));
    acc = wrapping_add(wrapping_mul(acc, 31), wrapping_u64(widen_i64(l)));
    acc = wrapping_add(wrapping_mul(acc, 31), wrapping_u64(widen_i64(m)));
    acc = wrapping_add(wrapping_mul(acc, 31), wrapping_u64(widen_i64(n)));
    acc
}"#,
    r#"fn div_i32(x: i32, y: i32) -> i32 eff [Fail[ArithOverflow], Fail[RuntimeError]] { x / y }
fn rem_i32(x: i32, y: i32) -> i32 eff [Fail[ArithOverflow], Fail[RuntimeError]] { x % y }
fn neg_i8(x: i8) -> i8 eff [Fail[ArithOverflow]] { -x }
fn main() -> u64 {
    let q = handle Fail[ArithOverflow] in {
        handle Fail[RuntimeError] in { div_i32(-7, 2) } with { return v => v, raise(e, k) => 99, }
    } with { return v => v, raise(e, k) => 88, };
    let r = handle Fail[ArithOverflow] in {
        handle Fail[RuntimeError] in { rem_i32(-7, 2) } with { return v => v, raise(e, k) => 99, }
    } with { return v => v, raise(e, k) => 88, };
    let ov = handle Fail[ArithOverflow] in { neg_i8(-128) } with { return v => widen_i64(v), raise(e, k) => 777, };
    let x32: i32 = -5;
    let y32: i32 = 2;
    let u16a: u16 = 50000;
    let u16b: u16 = 100;
    let cmp: u64 = if x32 < y32 && u16a > u16b { 1 } else { 0 };
    wrapping_add(wrapping_mul(wrapping_u64(widen_i64(q)), 10000),
                 wrapping_add(wrapping_mul(wrapping_u64(widen_i64(r)), 100),
                              wrapping_add(wrapping_u64(ov), cmp)))
}"#,
];
/// The evaluator's answers to [`NARROW_PROGRAMS`].
const NARROW_ANSWERS: &[&str] = &["18446687213157802633", "18446744073709522294"];

#[test]
fn narrow_integers_run_like_the_evaluator() {
    with_large_stack(|| check_answers("narrow", NARROW_PROGRAMS, NARROW_ANSWERS, &[]));
}

/// `i128` arithmetic, shifts, rotations, comparisons and checked division.
const I128_PROGRAMS: &[&str] = &[
    r#"fn main() -> u64 {
    let a: i128 = -170141183460469231731687303715884105728;
    let b: i128 = 123456789012345678901234567890;
    let c: i128 = -98765432109876543210;
    let mut h: u64 = 0;
    let s1 = wrapping_add(b, c);
    let s2 = wrapping_sub(c, b);
    let p = wrapping_mul(b, c);
    let neg_a = wrapping_neg_i128(a);
    let neg_c = wrapping_neg_i128(c);
    let shl1 = wrapping_shl_i128(c, 65);
    let shr1 = wrapping_shr_i128(c, 5);
    let rotl = rotate_left(b, 64);
    let rotr = rotate_right(b, 19);
    let bit = (b & c) | (b ^ ~c);
    let mut cmp: u64 = 0;
    if a < c { cmp = wrapping_add(cmp, 1); }
    if c > a { cmp = wrapping_add(cmp, 2); }
    if c <= c { cmp = wrapping_add(cmp, 4); }
    if b >= c { cmp = wrapping_add(cmp, 8); }
    if !(c < a) { cmp = wrapping_add(cmp, 16); }
    h = wrapping_add(h, wrapping_u64(s1));
    h = wrapping_add(wrapping_mul(h, 31), wrapping_u64(s2));
    h = wrapping_add(wrapping_mul(h, 31), wrapping_u64(p));
    h = wrapping_add(wrapping_mul(h, 31), wrapping_u64(neg_a));
    h = wrapping_add(wrapping_mul(h, 31), wrapping_u64(neg_c));
    h = wrapping_add(wrapping_mul(h, 31), wrapping_u64(shl1));
    h = wrapping_add(wrapping_mul(h, 31), wrapping_u64(shr1));
    h = wrapping_add(wrapping_mul(h, 31), wrapping_u64(rotl));
    h = wrapping_add(wrapping_mul(h, 31), wrapping_u64(rotr));
    h = wrapping_add(wrapping_mul(h, 31), wrapping_u64(bit));
    wrapping_add(wrapping_mul(h, 31), cmp)
}"#,
    r#"fn div_i(x: i128, y: i128) -> i128 eff [Fail[ArithOverflow], Fail[RuntimeError]] { x / y }
fn rem_i(x: i128, y: i128) -> i128 eff [Fail[ArithOverflow], Fail[RuntimeError]] { x % y }
fn go() -> u64 eff [Fail[ArithOverflow], Fail[RuntimeError]] {
    let x: i128 = -100000000000000000000000007;
    let y: i128 = 1000000000000000003;
    let q1 = div_i(x, y);
    let r1 = rem_i(x, y);
    let q2 = div_i(x, -y);
    let r2 = rem_i(x, -y);
    let s = match checked_add_i128(q1, q2) { Option::Some(v) => v, Option::None => 0 };
    let d = match checked_sub_i128(r1, r2) { Option::Some(v) => v, Option::None => 0 };
    let m1: i64 = 1000000000000;
    let m2: i64 = -700000000000;
    let m = match checked_mul_i128(widen_i128(m1), widen_i128(m2)) { Option::Some(v) => v, Option::None => 0 };
    let c1 = (q1 + q2) - (r1 * r2);
    let mut h: u64 = wrapping_u64(s);
    h = wrapping_add(wrapping_mul(h, 31), wrapping_u64(d));
    h = wrapping_add(wrapping_mul(h, 31), wrapping_u64(m));
    h = wrapping_add(wrapping_mul(h, 31), wrapping_u64(c1));
    h = wrapping_add(wrapping_mul(h, 31), wrapping_u64(x >> 67));
    h
}
fn main() -> u64 {
    let ok = handle Fail[ArithOverflow] in {
        handle Fail[RuntimeError] in { go() } with { return v => v, raise(e, k) => 555, }
    } with { return v => v, raise(e, k) => 444, };
    let ov_min = handle Fail[ArithOverflow] in {
        handle Fail[RuntimeError] in {
            let m: i128 = -170141183460469231731687303715884105728;
            let _q = div_i(m, -1);
            0
        } with { return v => v, raise(e, k) => 222, }
    } with { return v => v, raise(e, k) => 333, };
    wrapping_add(ok, ov_min)
}"#,
];
/// The evaluator's answers to [`I128_PROGRAMS`].
const I128_ANSWERS: &[&str] = &["12336353539322195767", "15991552546403869238"];

#[test]
fn i128_runs_like_the_evaluator() {
    with_large_stack(|| check_answers("i128", I128_PROGRAMS, I128_ANSWERS, &[]));
}

/// `u128` as the backend lowers it (a 16-byte block, #1508). The Rust wasm
/// backend refused every one (`IntegerWidth`).
const WIDE_PROGRAMS: &[&str] = &[
    // `<<` below, at and past 64 bits, including 0.
    r#"fn hi(x: u128) -> u64 eff [Fail[ArithOverflow]] { wrapping_u64(x / 18446744073709551616) }
fn mix(a: u64, x: u128) -> u64 eff [Fail[ArithOverflow]] { wrapping_add(wrapping_mul(a, 1000003), wrapping_add(wrapping_u64(x), wrapping_mul(hi(x), 7919))) }
fn sh(x: u128, k: u128) -> u128 eff [Fail[ArithOverflow]] { x << k }
fn go() -> u64 eff [Fail[ArithOverflow]] { let one = widen_u128(1); let x = widen_u128(12345678901234567); let mut a: u64 = 0;
  a = mix(a, sh(x, widen_u128(0))); a = mix(a, sh(x, widen_u128(1))); a = mix(a, sh(sh(one, widen_u128(63)), widen_u128(1)));
  a = mix(a, sh(x, widen_u128(63))); a = mix(a, sh(x, widen_u128(64))); a = mix(a, sh(x, widen_u128(100))); a }
fn main() -> u64 { handle Fail[ArithOverflow] in { go() } with { return v => v, raise(e, k) => 999, } }"#,
    // OR in both words, logical right shifts across their boundary, and
    // checked shift counts at and above the width.
    r#"fn mix(a: u64, v: u128) -> u64 eff [Fail[ArithOverflow]] {
  let hi = wrapping_u64(v / 18446744073709551616);
  wrapping_add(wrapping_mul(a, 31), wrapping_add(wrapping_mul(hi, 17), wrapping_u64(v)))
}
fn shr(v: u128, k: u128) -> u128 eff [Fail[ArithOverflow]] { v >> k }
fn handled(v: u128, k: u128) -> u128 {
  handle Fail[ArithOverflow] in { shr(v, k) } with { return v => v, raise(e, k) => 7, }
}
fn go() -> u64 eff [Fail[ArithOverflow]] {
  let a = widen_u128(9223372036854775809);
  let b = widen_u128(4611686018427388418);
  let u = ((a << 64) | b) | ((b << 64) | a);
  let mut d = mix(1, shr(u, 0)); d = mix(d, shr(u, 1)); d = mix(d, shr(u, 63));
  d = mix(d, shr(u, 64)); d = mix(d, shr(u, 65)); d = mix(d, shr(u, 127));
  d = mix(d, handled(u, 128)); d = mix(d, handled(u, 18446744073709551616));
  wrapping_add(d, widen_u64(wrapping_u8(shr(u, 8))))
}
fn main() -> u64 { handle Fail[ArithOverflow] in { go() } with { return v => v, raise(e, k) => 999, } }"#,
    // A literal pattern on a runtime `u128`, add with carry, mul, div, rem, compare.
    r#"fn class(x: u128) -> u64 { match x { 0 => 1, 1 => 7, 18446744073709551616 => 11, _ => 9 } }
fn f(a: u128, b: u128) -> u64 eff [Fail[ArithOverflow]] { let s = wrapping_add(a, b); let m = wrapping_mul(a, b);
  let q = m / 1000000007; let r = m % 1000000007;
  let c: u64 = if a < b { 1 } else if a > b { 2 } else { 3 };
  wrapping_add(wrapping_add(wrapping_u64(s), wrapping_u64(q)), wrapping_add(wrapping_mul(wrapping_u64(r), 3), c)) }
fn go() -> u64 eff [Fail[ArithOverflow]] { let big = widen_u128(18446744073709551615);
  wrapping_add(wrapping_add(class(widen_u128(1)), class(widen_u128(0))), wrapping_add(class(wrapping_add(big, widen_u128(1))),
  wrapping_add(class(widen_u128(5)), wrapping_mul(f(big, big), 13)))) }
fn main() -> u64 { handle Fail[ArithOverflow] in { go() } with { return v => v, raise(e, k) => 999, } }"#,
];
/// The evaluator's answers to [`WIDE_PROGRAMS`].
const WIDE_ANSWERS: &[&str] = &[
    "15068197682734752280",
    "11529475076970965514",
    "10523351450992179872",
];

#[test]
fn u128_runs_like_the_evaluator() {
    with_large_stack(|| check_answers("u128", WIDE_PROGRAMS, WIDE_ANSWERS, &[]));
}

/// Builds `source` over the compiler package `@vesper/<name>` and checks
/// `main`'s answer.
fn check_package(name: &str, source: &str, want: &str) {
    let stem = format!("{name}-main");
    let component = build(&stem, &manifest(&stem, &[], &[name]), source)
        .unwrap_or_else(|e| panic!("stage A on {stem}: {e}"));
    assert_eq!(
        answer(&component, &Ctx::default()),
        want,
        "{name}: wasm vs evaluator"
    );
}

/// A compiler package built to wasm (lane 9 acceptance): a program over
/// `@vesper/place-ir` (the place-IR reader and writer, and
/// `@vesper/check-data` under it), handlers and bit operators included.
#[test]
fn place_ir_package_builds_and_runs() {
    // Even the empty program encodes the checker's interned names. In
    // addition to the former 75 words, each of RegionRef, RegionSlice
    // and SlotArena adds a length and two words of bytes, NodeId two words.
    // Five more since: the interned NonZeroU64 (#8190) and the quarantine
    // grade names (#8161).
    const EMPTY_PLACE_IR_WORDS: &str = "91";
    with_large_stack(|| {
        check_package(
            "place-ir",
            "use @vesper/place-ir::{ place_ir_round_trip };\n\
             fn main() -> u64 {\n\
             \x20   let s = \"\";\n\
             \x20   let words = place_ir_round_trip(in s.as_bytes());\n\
             \x20   words.len()\n\
             }\n",
            EMPTY_PLACE_IR_WORDS,
        )
    });
}

/// The compiler's dynamic-dispatch checker, run on real source: every
/// output word is hashed, so the answer covers its diagnostics and the
/// whole lowered AST.
#[test]
fn dyn_checker_package_builds_and_runs() {
    with_large_stack(|| {
        check_package(
            "check-dyn",
            r#"use @vesper/check-dyn::{ check_dyn };
fn main() -> u64 {
    let words = check_dyn(in "trait T { fn f(in self) -> i64; } fn g(in x: dyn T) -> i64 { x.f() }", 1000000, 1);
    let mut digest: u64 = 1;
    for i in 0..words.len() {
        match words.try_get(i) {
            Option::Some(v) => { digest = wrapping_add(wrapping_mul(digest, 31), v); },
            Option::None => {}
        }
    }
    digest
}"#,
            "11880861783313577379",
        )
    });
}

#[test]
fn const_tables_run_like_the_evaluator() {
    with_large_stack(|| {
        let source = r#"
const NONE32: u32 = 4294967295;
struct Row { tag: u8, active: bool, id: u32, val: u64 }
enum Kind { Empty, One(u64) }
const NO_ROW: Row = Row { tag: 7, active: true, id: NONE32, val: 42 };
const KIND_ONE: Kind = Kind::One(99);
const PAIR: (u64, u64) = (13, 29);
fn main() -> u64 {
    let r = NO_ROW;
    let kv = match KIND_ONE {
        Kind::Empty => 0,
        Kind::One(v) => v,
    };
    let (pa, pb) = PAIR;
    let act: u64 = if r.active { 1 } else { 0 };
    wrapping_add(
        wrapping_add(widen_u64(r.tag), wrapping_add(act, widen_u64(r.id))),
        wrapping_add(r.val, wrapping_add(kv, wrapping_add(pa, pb)))
    )
}
"#;
        check_answers("const-tables", &[source], &["4294967486"], &[]);
    });
}

#[test]
fn fip_and_ir_check_packages_build_and_run() {
    with_large_stack(|| {
        check_package(
            "check-fip",
            "use @vesper/check-fip::{ check_fip };\n\
             fn main() -> u64 {\n\
             \x20   let r = check_fip(in \"\");\n\
             \x20   r.len()\n\
             }\n",
            "1",
        );
        check_package(
            "ir-check",
            "use @vesper/ir-check::{ check_ir_words };\n\
             fn main() -> u64 {\n\
             \x20   let r = check_ir_words(in \"\");\n\
             \x20   r.len()\n\
             }\n",
            "1",
        );
    });
}

/// The dependency the override test builds against: `host::value` answers
/// [`DEP_ANSWER`] from the package's own source.
const OVERRIDE_DEP: &str = "@vesper-test/override-dep";
/// The package only the override's `Loom.toml` depends on.
const OVERRIDE_EXTRA: &str = "@vesper-test/override-extra";
/// What the dependency's own `host` module answers.
const DEP_ANSWER: u64 = 1;
/// What the root package's replacement `host` module answers.
const OVERRIDE_ANSWER: u64 = 42;

/// A root package's `stage2-override/<package>/<module>.ves` replaces that
/// dependency's top-level module in a Stage 2 build, a `Loom.toml` beside
/// it adds the dependencies it uses, and the package's other modules still
/// load from its own sources (the Rust-free vesper
/// swaps the hybrid driver's host module this way, #2922).
#[test]
fn root_package_overrides_a_dependency_module() {
    with_large_stack(|| {
        let dir = fresh("override");
        let dep = dir.join("dep");
        std::fs::create_dir_all(dep.join("src")).unwrap();
        std::fs::write(
            dep.join("Loom.toml"),
            format!(
                "[package]\nname = \"{OVERRIDE_DEP}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n"
            ),
        )
        .unwrap();
        std::fs::write(
            dep.join("src/lib.ves"),
            "use self::host::value;\nuse self::sibling::zero;\npub fn answer() -> u64 { wrapping_add(value(), zero()) }\n",
        )
        .unwrap();
        std::fs::write(
            dep.join("src/host.ves"),
            format!("pub fn value() -> u64 {{ {DEP_ANSWER} }}\n"),
        )
        .unwrap();
        std::fs::write(dep.join("src/sibling.ves"), "pub fn zero() -> u64 { 0 }\n").unwrap();
        let mut root = manifest("override-root", &[], &[]);
        root.push_str(&format!(
            "\n[dependencies]\n\"{OVERRIDE_DEP}\" = {{ version = \"^0.1\", path = \"../dep\" }}\n"
        ));
        let wrap = dir.join("wrap");
        write_probe(
            &wrap,
            &root,
            &format!("use {OVERRIDE_DEP}::answer;\npub fn main() -> u64 {{ answer() }}\n"),
        );
        let built = build_dir(&dir).unwrap_or_else(|e| panic!("stage A without override: {e}"));
        assert_eq!(answer(&built, &Ctx::default()), DEP_ANSWER.to_string());
        let over = wrap.join("stage2-override").join(OVERRIDE_DEP);
        std::fs::create_dir_all(&over).unwrap();
        std::fs::write(
            over.join("host.ves"),
            format!("use {OVERRIDE_EXTRA}::forty_two;\npub fn value() -> u64 {{ forty_two() }}\n"),
        )
        .unwrap();
        // The override's own dependency, which the package itself lacks.
        let extra = dir.join("extra");
        std::fs::create_dir_all(extra.join("src")).unwrap();
        std::fs::write(
            extra.join("Loom.toml"),
            format!(
                "[package]\nname = \"{OVERRIDE_EXTRA}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n"
            ),
        )
        .unwrap();
        std::fs::write(
            extra.join("src/lib.ves"),
            format!("pub fn forty_two() -> u64 {{ {OVERRIDE_ANSWER} }}\n"),
        )
        .unwrap();
        std::fs::write(
            over.join("Loom.toml"),
            format!(
                "[dependencies]\n\"{OVERRIDE_EXTRA}\" = {{ version = \"^0.1\", path = \"../../../../extra\" }}\n"
            ),
        )
        .unwrap();
        let built = build_dir(&dir).unwrap_or_else(|e| panic!("stage A with override: {e}"));
        assert_eq!(answer(&built, &Ctx::default()), OVERRIDE_ANSWER.to_string());
        let _ = std::fs::remove_dir_all(&dir);
    });
}

/// A call with an `inout` argument whose place is a field path (`rows(inout
/// out.views, ..)`) wrote the argument back after the call even when the
/// call left it as it was, and the write copies every record on the path
/// past the heap mark. The reset to the mark that follows then freed the
/// owner's `out` record, and the next instance's allocation overwrote it
/// (#4612: `instance_plans` trapped in `__alloc` after `graph_views`).
/// The buffer is reserved before the mark, so no push grows it.
#[test]
fn inout_field_push_survives_a_heap_reset() {
    with_large_stack(|| {
        check_package(
            "check-data",
            r#"use @vesper/check-data::util::{stage2_heap_mark, stage2_heap_reset};
struct Out { words: ChunkSeq[u64], views: ChunkSeq[u64] }
fn rows(inout dst: ChunkSeq[u64], n: u64) {
    for i in 0..n { dst.push(i); }
}
fn scratch(n: u64) -> u64 {
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for i in 0..n { s.push(wrapping_add(i, 7)); }
    s.len()
}
fn main() -> u64 {
    let mut r#out = Out { words: ChunkSeq::new[u64](), views: ChunkSeq::new[u64]() };
    r#out.views.reserve(4096);
    let mut total: u64 = 0;
    for instance in 0..6 {
        let mark = stage2_heap_mark();
        total = wrapping_add(total, scratch(300));
        r#out.views.push(0);
        rows(inout r#out.views, 40);
        stage2_heap_reset(mark);
    }
    wrapping_add(total, r#out.views.len())
}"#,
            "2046",
        )
    });
}

/// The cell of an `inout` call argument lives on the cell stack, which no
/// heap reset frees. The callee resets the heap to a mark older than the
/// call, allocates over the region the cell used to occupy, and returns: the
/// caller's write-back must still read its own cell (#4633, the library
/// front end's `err` cell of #4647).
#[test]
fn inout_cell_survives_a_reset_to_an_older_mark() {
    with_large_stack(|| {
        check_package(
            "check-data",
            r#"use @vesper/check-data::util::{stage2_heap_mark, stage2_heap_reset};
fn reset_older(inout dst: ChunkSeq[u64], mark: u64) -> u64 {
    dst.push(5);
    stage2_heap_reset(mark);
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for i in 0..200 { s.push(wrapping_add(i, 1)); }
    s.len()
}
fn main() -> u64 {
    let mut v: ChunkSeq[u64] = ChunkSeq::new[u64]();
    v.reserve(64);
    let mark = stage2_heap_mark();
    let n = reset_older(inout v, mark);
    wrapping_add(n, v.len())
}"#,
            "201",
        )
    });
}
