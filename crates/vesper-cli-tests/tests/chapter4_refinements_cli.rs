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
