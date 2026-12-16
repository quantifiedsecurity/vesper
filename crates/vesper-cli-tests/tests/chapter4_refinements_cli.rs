//! Chapter 4 refinement surface (§4.5, #8152): `where` predicates, `T is lo..=hi`
//! ranges and refined type aliases. The Stage 2 checker rewrites each to the
//! subset refinements the scalar contract passes prove (`refine_surface.ves`),
//! so `vesper check` accepts a program whose obligations all hold and reports
//! E1599 for one with a counterexample. `ensures` clauses are read by
//! `@vesper/verify-source` before the checker runs and are not covered here.
mod support;
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The refinement diagnostic of a failed or malformed contract.
const REFINEMENT: &str = "E1599";

/// A scratch file holding `source`, removed on drop.
struct Source {
    dir: PathBuf,
    path: PathBuf,
}

impl Source {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-chapter4-refinements-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("main.ves");
        fs::write(&path, source).unwrap();
        Self { dir, path }
    }

    /// `vesper check --json`: whether it accepted, and the diagnostic codes.
    fn codes(&self) -> (bool, Vec<String>) {
        let out = support::vesper()
            .arg("check")
            .arg(&self.path)
            .arg("--json")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let rows: Vec<Value> = if stdout.trim().is_empty() {
            vec![]
        } else {
            serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
                panic!(
                    "{e}\nstdout: {stdout}\nstderr: {}",
                    String::from_utf8_lossy(&out.stderr)
                )
            })
        };
        let codes = rows
            .iter()
            .map(|row| row["code"].as_str().unwrap_or_default().to_owned())
            .collect();
        (out.status.success(), codes)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn accept(source: &str) {
    let (ok, codes) = Source::new(source).codes();
    assert!(ok && codes.is_empty(), "{source}\n{codes:?}");
}

fn reject(source: &str) {
    let (ok, codes) = Source::new(source).codes();
    assert!(
        !ok && codes.iter().any(|code| code == REFINEMENT),
        "{source}\n{codes:?}"
    );
}

const HALF: &str = "fn half(n: u32) -> u32 where n <= 100 { n / 2 }
    fn main() -> u32 { half(10) }";

#[test]
fn where_predicates_are_preconditions() {
    accept(HALF);
    // The call's argument does not satisfy the predicate.
    reject(&HALF.replace("half(10)", "half(101)"));
    // A caller without the fact cannot establish it.
    reject(
        "fn half(n: u32) -> u32 where n <= 100 { n }
        fn forward(m: u32) -> u32 { half(m) }
        fn main() -> u32 { forward(1) }",
    );
    // A caller whose own predicate implies it can.
    accept(
        "fn half(n: u32) -> u32 where n <= 100 { n }
        fn forward(m: u32) -> u32 where m <= 50 { half(m) }
        fn main() -> u32 { forward(1) }",
    );
}

#[test]
fn where_predicates_relate_parameters_and_combine() {
    let order = "fn pick(a: u8, b: u8) -> u8 where a < b, b < 10 { b }
        fn main() -> u8 { pick(1, 2) }";
    accept(order);
    // Each comma-separated predicate is its own obligation.
    reject(&order.replace("pick(1, 2)", "pick(1, 12)"));
    reject(&order.replace("pick(1, 2)", "pick(9, 2)"));
}

#[test]
fn where_predicates_guard_inout_parameters() {
    accept(
        "fn reset(inout n: u8) where n < 10 { n = 3; }
        fn main() -> u8 { let mut x: u8 = 4; reset(inout x); x }",
    );
    reject(
        "fn reset(inout n: u8) where n < 10 { n = 3; }
        fn main() -> u8 { let mut x: u8 = 40; reset(inout x); x }",
    );
}

const PORT: &str = "type Port = u16 is 1..=65535;
    fn open(p: Port) -> u16 { p }
    fn main() -> u16 { open(80) }";

#[test]
fn range_refinements_bound_scalars() {
    accept(PORT);
    reject(&PORT.replace("open(80)", "open(0)"));
    accept("fn pick(x: u8 is 1..=9) -> u8 { x } fn main() -> u8 { pick(9) }");
    reject("fn pick(x: u8 is 1..=9) -> u8 { x } fn main() -> u8 { pick(10) }");
}

#[test]
fn range_refinements_apply_to_locals_and_results() {
    accept("fn main() -> u8 { let a: u8 is 1..=9 = 7; a }");
    reject("fn main() -> u8 { let a: u8 is 1..=9 = 12; a }");
    accept("fn f(x: u8 is 1..=9) -> u8 is 0..=9 { x } fn main() -> u8 { f(3) }");
    // The result range is wider than the parameter's, so it holds; narrower, it does not.
    reject("fn f(x: u8 is 1..=9) -> u8 is 2..=9 { x } fn main() -> u8 { f(3) }");
}

#[test]
fn range_bounds_may_name_primitive_limits_and_be_negative() {
    accept("fn f(x: i8 is -5..=i8::MAX) -> i8 { x } fn main() -> i8 { f(-5) }");
    reject("fn f(x: i8 is -5..=i8::MAX) -> i8 { x } fn main() -> i8 { f(-6) }");
    accept("fn f(x: u64 is 1..=u64::MAX) -> u64 { x } fn main() -> u64 { f(1) }");
    reject("fn f(x: u64 is 1..=u64::MAX) -> u64 { x } fn main() -> u64 { f(0) }");
}

const WIDTHS: &str = "type Low = u8 is 0..=4;
    type High = u8 is 0..=9;
    fn widen(x: Low) -> High { x }
    fn main() -> u8 { widen(3) }";

#[test]
fn refined_aliases_subtype_by_their_predicates() {
    accept(WIDTHS);
    reject(
        "type Low = u8 is 0..=4;
        type High = u8 is 0..=9;
        fn narrow(x: High) -> Low { x }
        fn main() -> u8 { narrow(3) }",
    );
}

#[test]
fn subset_aliases_check_like_inline_subsets() {
    let small = "type Small = { v: u8 | v < 10 };
        fn keep(x: Small) -> Small { x }
        fn main() -> u8 { let y: Small = 4; keep(y) }";
    accept(small);
    reject(&small.replace("= 4", "= 12"));
    // A strong update through an alias, as in the manuscript's `NonZeroU64`.
    let bump = "type Small = { v: u8 | v < 10 };
        fn bump(inout x: Small ~> { v: u8 | v == x +% 1 }) { x = x +% 1; }
        fn main() -> u8 { let mut x: u8 = 4; bump(inout x); x }";
    accept(bump);
    reject(&bump.replace("x = x +% 1;", "x = 1;"));
}

#[test]
fn where_predicates_keep_their_parameter_names_under_a_subset_binder() {
    // The first parameter's binder is also the second parameter's name: the
    // predicate must still constrain the parameter, not the binder.
    let source = |call: &str| {
        format!(
            "fn f(x: {{ y: u8 | y < 10 }}, y: u8) -> u8 where y < 5 {{ x }}
            fn main() -> u8 {{ {call} }}"
        )
    };
    accept(&source("f(1, 3)"));
    reject(&source("f(1, 100)"));
}

#[test]
fn where_predicates_extend_refined_aliases_without_changing_them() {
    let source = |call: &str| {
        format!(
            "type Small = {{ v: u8 | v < 10 }};
            fn f(x: Small) -> u8 where x > 0 {{ x }}
            fn g(y: Small) -> u8 {{ y }}
            fn main() -> u8 {{ {call} }}"
        )
    };
    accept(&source("f(1)"));
    reject(&source("f(0)"));
    // The alias itself still admits zero.
    accept(&source("g(0)"));
}

#[test]
fn suffixed_range_bounds_are_not_silently_retyped() {
    reject("fn f(x: u8 is 1u16..=9u16) -> u8 { x } fn main() -> u8 { f(3) }");
}

#[test]
fn refined_alias_fields_are_never_erased_unchecked() {
    // `main` has no refined signature, but it builds a struct whose field has
    // a refined alias type: the checker must not accept the unchecked `100`.
    let (ok, _) = Source::new(
        "type Small = { v: u8 | v < 10 };
        copy struct S { value: Small }
        fn keep(x: Small) -> u8 { x }
        fn main() -> u8 { let s = S { value: 100 }; s.value }",
    )
    .codes();
    assert!(!ok);
}

#[test]
fn refined_alias_enum_payloads_are_never_erased_unchecked() {
    let (ok, _) = Source::new(
        "type Small = { v: u8 | v < 10 };
        copy enum E { Value(Small) }
        fn keep(x: Small) -> u8 { x }
        fn main() -> u8 { let e = E::Value(100); match e { E::Value(n) => n } }",
    )
    .codes();
    assert!(!ok);
}

#[test]
fn refined_aliases_nested_in_tuples_are_never_erased_unchecked() {
    let (ok, _) = Source::new(
        "type Small = { v: u8 | v < 10 };
        fn keep(x: Small) -> u8 { x }
        fn main() -> u8 { let t: (Small, u8) = (100, 0); 0 }",
    )
    .codes();
    assert!(!ok);
}

#[test]
fn range_limits_of_another_type_are_not_silently_retyped() {
    reject("fn f(x: u16 is u8::MIN..=u8::MAX) -> u16 { x } fn main() -> u16 { f(100) }");
}

#[test]
fn refined_closure_parameters_are_never_erased_unchecked() {
    let (ok, _) = Source::new(
        "type Small = { v: u8 | v < 10 };
        fn keep(x: Small) -> u8 { x }
        fn main() -> u8 { let f = |x: Small| x; f(100) }",
    )
    .codes();
    assert!(!ok);
}

#[test]
fn pointer_sized_integers_are_refinable() {
    let source = |call: &str| {
        format!(
            "fn f(n: {{ v: usize | v > 0 && v <= 64 }}) -> usize {{ n }}
            fn main() -> usize {{ {call} }}"
        )
    };
    accept(&source("f(8)"));
    reject(&source("f(0)"));
}

#[test]
fn named_constants_may_appear_in_predicates() {
    let source = |call: &str| {
        format!(
            "const MAX_LEN: u64 = 4096;
            fn f(n: {{ v: u64 | v <= MAX_LEN }}) -> u64 {{ n }}
            fn main() -> u64 {{ {call} }}"
        )
    };
    accept(&source("f(100)"));
    reject(&source("f(5000)"));
    let ranged = |call: &str| {
        format!(
            "const LIMIT: usize = 64;
            fn f(n: usize is 1..=LIMIT) -> usize where n <= LIMIT {{ n }}
            fn main() -> usize {{ {call} }}"
        )
    };
    accept(&ranged("f(8)"));
    reject(&ranged("f(65)"));
}

#[test]
fn where_may_follow_a_binder_named_like_its_own_parameter() {
    accept(
        "fn f(x: { x: u8 | x > 0 }) -> u8 where x < 10 { x }
        fn main() -> u8 { f(1) }",
    );
    reject(
        "fn f(x: { x: u8 | x > 0 }) -> u8 where x < 10 { x }
        fn main() -> u8 { f(10) }",
    );
}

/// `vesper run` prints `expected`: the checker proved the contracts and the
/// lowering reads plain types.
fn runs_to(source: &str, expected: &str) {
    let source = Source::new(source);
    let out = support::vesper()
        .arg("run")
        .arg(&source.path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
}

#[test]
fn refined_programs_run() {
    runs_to(HALF, "5");
    runs_to(PORT, "80");
    runs_to(WIDTHS, "3");
    runs_to("fn main() -> u8 { let a: u8 is 1..=9 = 7; a }", "7");
    runs_to(
        "fn pick(a: u8, b: u8) -> u8 where a < b, b < 10 { b }
        fn main() -> u8 { pick(1, 2) }",
        "2",
    );
    runs_to(
        "type Small = { v: u8 | v < 10 };
        fn bump(inout x: Small ~> { v: u8 | v == x +% 1 }) { x = x +% 1; }
        fn main() -> u8 { let mut x: u8 = 4; bump(inout x); x }",
        "5",
    );
}

#[test]
fn generic_parameters_that_spell_an_alias_are_never_expanded() {
    let (ok, _) = Source::new(
        "type T = u8;
        fn keep(x: { v: u8 | v < 10 }) -> u8 { x }
        fn id[T: copy](x: T) -> T { x }
        fn main() -> u8 { id[bool](1u8) }",
    )
    .codes();
    assert!(!ok);
}

#[test]
fn suffixed_literals_in_predicates_must_match_the_refined_type() {
    let (ok, _) =
        Source::new("fn f(n: { v: usize | v == 1u64 }) -> usize { n } fn main() -> usize { f(1) }")
            .codes();
    assert!(!ok);
    accept("fn f(n: { v: usize | v == 1usize }) -> usize { n } fn main() -> usize { f(1) }");
}

#[test]
fn where_on_an_inout_parameter_is_a_precondition_only() {
    // The body may leave the `where` bound: only entry is constrained.
    let source = |start: u8| {
        format!(
            "fn f(inout x: {{ x: u8 | x > 0 }}) where x < 10 {{ x = 20; }}
            fn main() -> u8 {{ let mut v: u8 = {start}; f(inout v); v }}"
        )
    };
    accept(&source(3));
    reject(&source(30));
    accept(
        "fn reset(inout n: u8) where n < 10 { n = 30; }
        fn main() -> u8 { let mut x: u8 = 4; reset(inout x); x }",
    );
}

#[test]
fn where_may_state_a_literal_of_another_parameters_type() {
    accept("fn f(a: u8, b: u16) -> u8 where b == 1u16 { a } fn main() -> u8 { f(0, 1) }");
}

#[test]
fn range_bases_may_be_plain_aliases() {
    let source = |call: &str| {
        format!(
            "type Byte = u8;
            fn f(x: Byte is 1..=9) -> u8 {{ x }}
            fn main() -> u8 {{ {call} }}"
        )
    };
    accept(&source("f(3)"));
    reject(&source("f(30)"));
}

#[test]
fn refined_programs_emit_ir() {
    let source = Source::new(HALF);
    let out = support::vesper()
        .args(["emit", "--emit", "ir"])
        .arg(&source.path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

const CELL: &str = "struct Cell { a: u8 is 1..=9, b: u8 }";

#[test]
fn field_refinements_are_proved_where_a_struct_is_built() {
    accept(&format!(
        "{CELL} fn main() -> u8 {{ let c = Cell {{ a: 3, b: 7 }}; c.b }}"
    ));
    reject(&format!(
        "{CELL} fn main() -> u8 {{ let c = Cell {{ a: 12, b: 7 }}; c.b }}"
    ));
    reject(&format!(
        "{CELL} fn mk(n: u8) -> Cell {{ Cell {{ a: n, b: 0 }} }} fn main() -> u8 {{ mk(4).b }}"
    ));
    accept(&format!(
        "{CELL} fn mk(n: u8) -> Cell where n > 0, n < 10 {{ Cell {{ a: n, b: 0 }} }}
        fn main() -> u8 {{ let c = mk(4); c.b }}"
    ));
}

#[test]
fn field_refinements_are_facts_about_struct_values_from_outside() {
    accept(&format!(
        "{CELL} fn pick(c: Cell) -> u8 is 1..=9 {{ c.a }} fn main() -> u8 {{ 1 }}"
    ));
    reject(&format!(
        "{CELL} fn pick(c: Cell) -> u8 is 1..=5 {{ c.a }} fn main() -> u8 {{ 1 }}"
    ));
    // Nested structs and subset-written fields carry their predicates too.
    accept(
        "struct Pair { lo: { v: u8 | v < 10 }, hi: u8 is 10..=20 }
        struct Wide { p: Pair, k: u8 }
        fn top(w: Wide) -> u8 is 10..=20 { w.p.hi }
        fn main() -> u8 { top(Wide { p: Pair { lo: 2, hi: 12 }, k: 1 }) }",
    );
    reject(
        "struct Pair { lo: { v: u8 | v < 10 }, hi: u8 is 10..=20 }
        fn main() -> u8 { let p = Pair { lo: 2, hi: 25 }; p.lo }",
    );
}

#[test]
fn programs_with_refined_fields_run() {
    runs_to(
        "struct Pair { lo: u8 is 1..=9, hi: u8 }
        fn main() -> u8 { let p = Pair { lo: 4, hi: 5 }; p.lo +% p.hi }",
        "9",
    );
}

#[test]
fn rewritten_surface_forms_run_beside_struct_literals() {
    // The module is erased once on its way to lowering: a second pass over
    // the erased copy would find no contract left and refuse it.
    runs_to(
        "struct Cell { a: u8, b: u8 }
        fn bounded(n: u8) -> u8 where n < 10 { n }
        fn ranged(n: u8 is 1..=9) -> u8 { n }
        fn main() -> u8 {
            let c = Cell { a: 4, b: 3 };
            bounded(c.a) +% ranged(c.b)
        }",
        "7",
    );
}

/// The checker neither accepts the source nor answers E1599: erasure would
/// drop a predicate no proof reads, so the program is declined.
fn declines(source: &str) {
    let (ok, codes) = Source::new(source).codes();
    assert!(
        !ok && !codes.iter().any(|code| code == REFINEMENT),
        "{source}\n{codes:?}"
    );
}

#[test]
fn predicates_no_proof_reads_in_a_field_are_declined() {
    // An `Option` payload under a field and an atomic cell field are not
    // proved at construction, and erasure would drop their predicates.
    declines(
        "struct S { x: Option[{ v: u8 | v < 10 }] }
        fn mk() -> S { S { x: Some(20) } }
        fn ok(n: { v: u8 | v < 10 }) -> u8 { n }
        fn main() -> u8 { let s = mk(); ok(3) }",
    );
    declines(
        "struct S { x: { v: Atomic[u64] | v > 0 } }
        fn bump(inout s: S) { s.x.store(0, MemoryOrder::SeqCst); }
        fn main() -> u8 { 0 }",
    );
}

#[test]
fn literal_pattern_refinements_pin_one_value() {
    let source = |param: &str, call: &str| {
        format!("fn f(x: {param}) -> u8 {{ 1 }} fn main() -> u8 {{ f({call}) }}")
    };
    accept(&source("u8 is 5", "5"));
    reject(&source("u8 is 5", "6"));
    accept(&source("i8 is -3", "-3"));
    reject(&source("i8 is -3", "3"));
    accept(
        "type Byte = u8;
        fn f(x: Byte is 5) -> u8 is 5..=5 { x }
        fn main() -> u8 { f(5) }",
    );
}

#[test]
fn or_patterns_name_a_set_of_values() {
    let source = |param: &str, call: &str| {
        format!("fn f(x: {param}) -> u8 {{ 1 }} fn main() -> u8 {{ f({call}) }}")
    };
    accept(&source("u8 is 1 | 3 | 5..=9", "3"));
    accept(&source("u8 is 1 | 3 | 5..=9", "7"));
    reject(&source("u8 is 1 | 3 | 5..=9", "4"));
    // A result refinement is proved on every path.
    accept(
        "fn pick(c: u8) -> u8 is 2 | 4 { if c > 0 { 2 } else { 4 } } fn main() -> u8 { pick(1) }",
    );
    reject(
        "fn pick(c: u8) -> u8 is 2 | 4 { if c > 0 { 2 } else { 5 } } fn main() -> u8 { pick(1) }",
    );
    // `|` still closes closure parameters.
    declines("fn main() -> u8 { let g = |x: u8 is 1..=3| x; 1 }");
}

#[test]
fn assigning_a_refined_field_proves_its_predicate() {
    let body = |statements: &str| {
        format!("{CELL} fn main() -> u8 {{ let mut c = Cell {{ a: 3, b: 0 }}; {statements} c.a }}")
    };
    accept(&body("c.a = 5; c.b = 200;"));
    reject(&body("c.a = 12;"));
    let setter = |param: &str| {
        format!(
            "{CELL} fn set(inout c: Cell, n: {param}) {{ c.a = n; }}
            fn main() -> u8 {{ let mut c = Cell {{ a: 3, b: 0 }}; set(inout c, 4); c.a }}"
        )
    };
    accept(&setter("u8 is 1..=9"));
    reject(&setter("u8"));
    // The branch is what keeps the bumped value in range.
    accept(
        "struct Cell { a: u8 is 1..=9, b: u8 }
        fn bump(inout c: Cell) { if c.a < 9 { c.a = c.a +% 1; } }
        fn main() -> u8 { let mut c = Cell { a: 3, b: 0 }; bump(inout c); c.a }",
    );
    reject(
        "struct Cell { a: u8 is 1..=9, b: u8 }
        fn bump(inout c: Cell) { c.a = c.a +% 1; }
        fn main() -> u8 { let mut c = Cell { a: 3, b: 0 }; bump(inout c); c.a }",
    );
    // A nested field reached through a path.
    let nested = |value: &str| {
        format!(
            "struct Pair {{ lo: {{ v: u8 | v < 10 }}, hi: u8 is 10..=20 }}
            struct Wide {{ p: Pair, k: u8 }}
            fn main() -> u8 {{
                let mut w = Wide {{ p: Pair {{ lo: 2, hi: 12 }}, k: 1 }};
                w.p.hi = {value};
                w.p.hi
            }}"
        )
    };
    accept(&nested("15"));
    reject(&nested("30"));
}

#[test]
fn field_names_shared_with_a_refined_field_are_declined_on_assignment() {
    // The place's struct is told apart by the field name alone.
    let source = "struct Cell { a: u8 is 1..=9, b: u8 }
        struct Other { a: u8, c: u8 }
        fn main() -> u8 { let mut c = Cell { a: 3, b: 0 }; c.a = 5; c.a }";
    let (ok, codes) = Source::new(source).codes();
    assert!(
        !ok && !codes.iter().any(|code| code == REFINEMENT),
        "{codes:?}"
    );
    // A predicate on a struct-valued field also covers the fields below it.
    let source = "struct P { n: u8 }
        struct S { p: { v: P | v.n < 10 } }
        fn corrupt(inout s: S) { s.p.n = 100; }
        fn main() -> u8 { 0 }";
    let (ok, codes) = Source::new(source).codes();
    assert!(
        !ok && !codes.iter().any(|code| code == REFINEMENT),
        "{codes:?}"
    );
}

#[test]
fn fields_passed_as_inout_arguments_must_come_back_in_range() {
    let cell = |callee: &str, call: &str| {
        format!(
            "struct Cell {{ a: u8 is 1..=9, b: u8 }}
            {callee}
            fn main() -> u8 {{
                let mut c = Cell {{ a: 4, b: 5 }};
                {call};
                c.a +% c.b
            }}"
        )
    };
    // The callee's own refinement keeps the field in range.
    let kept = cell(
        "fn step(inout x: u8 is 1..=9) { x = 3; }",
        "step(inout c.a)",
    );
    accept(&kept);
    runs_to(&kept, "8");
    // An unrefined callee may leave anything in a refined field.
    reject(&cell(
        "fn clobber(inout x: u8) { x = 0; }",
        "clobber(inout c.a)",
    ));
    // A field with no predicate takes any value.
    accept(&cell(
        "fn clobber(inout x: u8) { x = 0; }",
        "clobber(inout c.b)",
    ));
    // A field that comes back with a promise that is too weak.
    reject(&cell(
        "fn loose(inout x: u8 is 0..=20) { x = 15; }",
        "loose(inout c.a)",
    ));
}

/// The package manifest of a scratch package that holds `main.ves`.
const PACKAGE_MANIFEST: &str =
    "[package]\nname = \"@t/reserved\"\nversion = \"0.1.0\"\nedition = \"2026\"\n";

/// The one declaration of the reserved `NonZeroU64` the packed `Option` layout
/// is sound for (#8153).
const NONZERO: &str = "copy struct NonZeroU64 { value: { v: u64 | v != 0 } }";

#[test]
fn the_reserved_nonzero_type_has_one_shape() {
    accept(&format!(
        "{NONZERO} fn main() -> u64 {{ let n = NonZeroU64 {{ value: 3 }}; n.value }}"
    ));
    // Any other shape could hold 0, which a packed `None` also reads as.
    declines("copy struct NonZeroU64 { value: u64 } fn main() -> u64 { 1 }");
    declines("copy struct NonZeroU64 { value: { v: u64 | v != 1 } } fn main() -> u64 { 1 }");
    declines("copy struct NonZeroU64 { value: { v: u64 | v < 9 } } fn main() -> u64 { 1 }");
    declines("copy struct NonZeroU64 { value: { v: u32 | v != 0 } } fn main() -> u64 { 1 }");
    declines("enum NonZeroU64 { A, B } fn main() -> u64 { 1 }");
    declines(
        "copy struct NonZeroU64 { value: { v: u64 | v != 0 }, extra: u64 } fn main() -> u64 { 1 }",
    );
}

#[test]
fn options_of_the_reserved_type_are_proved() {
    accept(&format!(
        "{NONZERO}
        fn make(x: u64) -> Option[NonZeroU64] {{
            if x == 0 {{ return None; }}
            Some(NonZeroU64 {{ value: x }})
        }}
        fn read(o: Option[NonZeroU64]) -> u64 {{
            match o {{ Some(n) => n.value, None => 0 }}
        }}
        fn main() -> u64 {{ read(make(5)) }}"
    ));
    // The payload of an option that comes from outside is nonzero where it is held.
    let need = "fn need(x: { v: u64 | v != 0 }) -> u64 { x }";
    accept(&format!(
        "{NONZERO} {need}
        fn read(o: Option[NonZeroU64]) -> u64 {{ match o {{ Some(n) => need(n.value), None => 0 }} }}
        fn main() -> u64 {{ 1 }}"
    ));
    reject(&format!(
        "{NONZERO} {need}
        fn read(o: Option[NonZeroU64]) -> u64 {{ match o {{ Some(n) => 0, None => need(0) }} }}
        fn main() -> u64 {{ 1 }}"
    ));
    reject(&format!(
        "{NONZERO}
        fn make(x: u64) -> Option[NonZeroU64] {{ Some(NonZeroU64 {{ value: x }}) }}
        fn main() -> u64 {{ 1 }}"
    ));
    reject(&format!(
        "{NONZERO} fn main() -> u64 {{ let n = NonZeroU64 {{ value: 0 }}; n.value }}"
    ));
}

#[test]
fn reserved_nonzero_programs_run_inside_a_package() {
    // A package's merged module once rewrote every struct literal's third
    // slot, which the prover reads as a struct update, so it declined them.
    // The optimizer's rewrite of `==` is then checked again after erasure,
    // when the declaration has lost its predicate.
    let dir = std::env::temp_dir().join(format!(
        "vesper-reserved-package-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("Loom.toml"), PACKAGE_MANIFEST).unwrap();
    fs::write(
        dir.join("src/main.ves"),
        format!(
            "{NONZERO}
            fn make(x: u64) -> Option[NonZeroU64] {{
                if x == 0 {{ return None; }}
                Some(NonZeroU64 {{ value: x }})
            }}
            fn main() -> u64 {{
                let a = make(4);
                let b = make(4);
                let c = make(0);
                let mut t: u64 = 0;
                if a == b {{ t = t +% 1; }}
                if a == c {{ t = t +% 10; }}
                if c == make(0) {{ t = t +% 100; }}
                if let Some(n) = make(6) {{ t = t +% n.value; }}
                t
            }}"
        ),
    )
    .unwrap();
    let checked = support::vesper().arg("check").arg(&dir).output().unwrap();
    let ran = support::vesper().arg("run").arg(&dir).output().unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "107");
}

/// Code the prover does not model: it must not block a module that only
/// declares a refined field.
const UNMODELLED: &str = "fn busy(s: ChunkSeq[u64]) -> u64 {
        let mut t: u64 = 0;
        for i in 0..s.len() { t = t +% s.try_get(i).unwrap_or(0); }
        t
    }
    struct Holder { a: Option[NonZeroU64], k: u64 }";

#[test]
fn only_functions_that_can_write_a_refined_field_are_stepped() {
    accept(&format!("{NONZERO} {UNMODELLED} fn main() -> u64 {{ 1 }}"));
    // A write through the field is declined wherever it hides.
    for writer in [
        "fn w(inout n: NonZeroU64) { n.value = 0; }",
        "fn w(inout n: NonZeroU64) { n.value -%= 1; }",
        "fn clear(inout x: u64) { x = 0; } fn w(inout n: NonZeroU64) { clear(inout n.value); }",
        "impl NonZeroU64 { fn w(inout self) { self.value = 0; } }",
        "fn w(inout o: Option[NonZeroU64]) {
            match inout o { Some(NonZeroU64 { value: v }) => { v = 0; }, None => {} }
        }",
        "fn w(inout o: Option[NonZeroU64]) {
            match inout o { Some(n) => { match inout n.value { v => { v = 0; } } }, None => {} }
        }",
    ] {
        declines(&format!(
            "{NONZERO} {UNMODELLED} {writer} fn main() -> u64 {{ 1 }}"
        ));
    }
    // Replacing a whole value is not a write: it was built, and proved, elsewhere.
    accept(&format!(
        "{NONZERO} {UNMODELLED}
        fn mk(x: u64) -> Option[NonZeroU64] {{
            if x == 0 {{ return None; }}
            Some(NonZeroU64 {{ value: x }})
        }}
        fn put(inout n: Option[NonZeroU64], x: u64) {{ n = mk(x); }}
        fn main() -> u64 {{ 1 }}"
    ));
}

#[test]
fn the_reserved_check_cannot_be_forged_or_skipped() {
    // A string literal interns its text into the same table as a name, so the
    // text of the erasure mark proves nothing.
    declines(
        "copy struct NonZeroU64 { value: u64 }
        fn mark() -> Str { \"$contracts_erased\" }
        fn main() -> u64 { 1 }",
    );
    // A generic struct's literal is stepped (and declined, as the prover does
    // not model generics) rather than erased unproved.
    declines(
        "copy struct Boxed[T: copy] { value: { v: u64 | v != 0 }, other: T }
        fn main() -> u64 { let b: Boxed[u64] = Boxed { value: 0, other: 1 }; b.other }",
    );
}
