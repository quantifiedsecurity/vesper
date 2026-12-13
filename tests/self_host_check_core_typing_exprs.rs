//! Self-hosting SH2 lane 7 (#1179), part 2: expression typing in Vesper
//! (`packages/vesper-check-core-typing/src/exprs.ves`) against the Rust
//! checker's expression types (`World::types`), over every checked corpus
//! world (lane 4's harness).
//!
//! The Vesper checker covers a growing subset of `Checker::expr_expected`.
//! It reports a function it cannot check yet as skipped, and the test
//! prints how many functions it checked. Every checked function must give
//! exactly the types the Rust checker recorded for its expressions.

#[path = "common/check_harness.rs"]
mod check_harness;

#[path = "common/core_typing_words.rs"]
mod core_typing_words;

use check_harness::*;
use core_typing_words::*;
use std::sync::OnceLock;
use vesper::check::World;

fn package() -> &'static Package {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    PACKAGE.get_or_init(|| Package::load("packages/vesper-check-core-typing"))
}

/// Both checkers must agree with the Stage 2 builder (#6435). An
/// initializer of type Never supplies the result when there is no tail,
/// while later statements and the type of an explicit tail are checked.
#[test]
fn let_initializer_divergence_preserves_tail_and_statement_checks() {
    let entry = package().entry("core_typing_exprs", true);
    let wrong_binding = ("false", "expected u64, found bool");
    let wrong_tail = ("true", "expected u64, found bool");
    let wrong_body = ("{ let _ = return 3; true }", "expected u64, found bool");
    let fallthrough = ("{ let _ = 4; }", "expected Never, found ()");
    for (source, expected) in [
        (
            "fn nested(m: Option[u64]) -> u64 {
                let Option::Some(v) = m else { let _ = return 7; };
                v
            }",
            &[][..],
        ),
        ("fn annotated() -> u64 { let _: u64 = return 9; }", &[]),
        (
            "fn later() -> u64 { let _ = return 1; let _: u64 = false; }",
            &[wrong_binding, wrong_binding],
        ),
        (
            "fn tail() -> u64 { let _ = return 3; true }",
            &[wrong_tail, wrong_body, wrong_body],
        ),
        (
            "fn falls_through(m: Option[u64]) -> u64 {
                let Option::Some(v) = m else { let _ = 4; };
                v
            }",
            &[fallthrough, fallthrough],
        ),
    ] {
        let parsed = vesper::parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let module = parsed.module;
        let rust = vesper::check::check(&module);
        let (world, errors) = World::collect(&module);
        assert!(errors.is_empty(), "{errors:?}");
        let text = entry.text(&exprs_input(&world, &module));
        let (_, checked, skipped) = vesper_types(&text);
        assert_eq!((checked.len(), skipped), (1, 0), "{source}\n{text}");
        let mut errors = text
            .lines()
            .filter(|line| line.starts_with("D "))
            .collect::<Vec<_>>();
        // The raw core checker reports both the expression check and
        // the enclosing binding or function check. Pin those rows before
        // applying the public Rust checker's finish_check deduplication.
        assert_eq!(
            errors,
            expected
                .iter()
                .map(|&(fragment, message)| {
                    let start = source.find(fragment).unwrap();
                    let end = start + fragment.len();
                    format!("D E0200 {start} {end} {message}")
                })
                .collect::<Vec<_>>(),
            "{source}\n{text}"
        );
        errors.dedup();
        assert_eq!(
            errors,
            rust.diagnostics
                .iter()
                .map(|d| format!("D {} {} {} {}", d.code, d.span.start, d.span.end, d.message))
                .collect::<Vec<_>>(),
            "{source}\n{text}"
        );
    }
}

#[test]
fn typed_constant_pattern_checks_the_scrutinee() {
    use vesper::ffi_lowering::{Handler, Imports, plan_probe};

    let mut imports = Imports::new();
    imports
        .add(
            r#"sys library Flags (
        target = "x86_64-unknown-linux-gnu", abi = "sysv64", link = "static", name = "flags",
        artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000"
    ) { const O_CREAT: i32 = 64; }"#,
            Handler::Direct,
        )
        .unwrap();
    let source = "fn probe(x: u8) -> i32 { match x { Flags::O_CREAT => 1, 64 => 2, _ => 0 } }";
    let mut module = vesper::parser::parse(source).module;
    let generated = plan_probe::generated(&imports).unwrap();
    assert!(
        plan_probe::rewrite(&mut module, &imports, &generated, None)
            .error
            .is_none()
    );
    let (world, errors) = World::collect(&module);
    assert!(errors.is_empty());
    let result = package()
        .entry("core_typing_exprs", true)
        .text(&exprs_input(&world, &module));
    let start = source.find("Flags::O_CREAT").unwrap();
    // The row's code and span (its message follows them).
    let want = format!("D E0200 {start} {}", start + "Flags::O_CREAT".len());
    assert_eq!(
        result
            .lines()
            .filter(|l| l.starts_with("D "))
            .map(|l| l.splitn(5, ' ').take(4).collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>(),
        [want]
    );
}

#[test]
fn suffixed_patterns_check_kind_and_range() {
    let source = "fn f(x: u8) { match x { 256u8 => (), _ => () } }
                  fn g(x: f32) { match x { 1f64 => (), _ => () } }
                  fn h(x: f32) { match x { -1.5f32 => (), _ => () } }
                  fn text(in x: String) { match x { \"word\" => (), _ => () } }";
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty());
    let module = parsed.module;
    let (world, errors) = World::collect(&module);
    assert!(errors.is_empty());
    let result = package()
        .entry("core_typing_exprs", true)
        .text(&exprs_input(&world, &module));
    let codes = result
        .lines()
        .filter_map(|line| line.strip_prefix("D "))
        .map(|line| line.split_whitespace().next().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(codes, ["E0209", "E0200"], "{result}");
}

/// A `break` whose value breaks out of the same loop keeps the inner
/// break's result: the frame is read again after the value is checked.
#[test]
fn nested_break_keeps_the_inner_result() {
    let source = "fn f() -> u32 { loop { break { break 1u32; }; } }";
    let module = vesper::parser::parse(source).module;
    let checked = vesper::check::check(&module);
    assert!(checked.diagnostics.is_empty());
    let world = checked.world;
    let text = package()
        .entry("core_typing_exprs", true)
        .text(&exprs_input(&world, &module));
    let (v, checked, skipped) = vesper_types(&text);
    assert_eq!((checked.len(), skipped), (1, 0));
    assert_eq!(first_difference(&rust_types(&world, &checked), &v), None);
}

#[test]
fn floating_bit_method_types_match_rust() {
    let source = "fn f(x: u32) -> u32 { f32::from_bits(x).to_bits() }
                  fn g(x: u64) -> u64 { f64::from_bits(x).to_bits() }";
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty());
    let module = parsed.module;
    let checked = vesper::check::check(&module);
    assert!(checked.diagnostics.is_empty());
    let world = checked.world;
    let text = package()
        .entry("core_typing_exprs", false)
        .text(&exprs_input(&world, &module));
    let (vesper, functions, skipped) = vesper_types(&text);
    assert_eq!((functions.len(), skipped), (2, 0), "{text}");
    assert_eq!(
        first_difference(&rust_types(&world, &functions), &vesper),
        None
    );
}

#[test]
fn profile_vector_types_match_rust() {
    let kernel = r#"
        fn scan(inout s: Slice[u8], n: u64) -> u64 eff [Isa[Baseline128]] {
            let m = Baseline128::active_mask[u8](0, n);
            let a = VVec::load_masked(in s, 0, m, 7);
            let b = VVec::splat[Baseline128, u8](2);
            let hits = VMask::and(VVec::simd_eq(a, b), m);
            VVec::store_masked(inout s, 0, hits, b);
            Baseline128::lanes[u8](hits)
        }
    "#;
    for profile in ["Baseline128", "Sve2", "Rvv1"] {
        assert_types_match_rust(&kernel.replace("Baseline128", profile));
    }
}

#[test]
fn explicit_shared_intrinsic_arguments_match_rust() {
    let source = "fn add(x: u64) -> u64 { wrapping_add(in x, in 1) }
                  fn rotate(x: u8) -> u64 { widen_u64(in rotate_left(in x, in 1)) }
                  fn root(x: f32) -> f32 { sqrt(in x) }
                  fn vector(x: Vec[u8, 16]) -> Vec[u8, 16] eff [Isa[Baseline128]] {
                      Vec::add(in x, in x)
                  }";
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty());
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let text = package()
        .entry("core_typing_exprs", false)
        .text(&exprs_input(&checked.world, &parsed.module));
    let (vesper, functions, skipped) = vesper_types(&text);
    assert_eq!((functions.len(), skipped), (4, 0), "{text}");
    assert!(!text.lines().any(|line| line.starts_with("D ")), "{text}");
    assert_eq!(
        first_difference(&rust_types(&checked.world, &functions), &vesper),
        None
    );
}

#[test]
fn byte_string_view_types_match_rust() {
    let source = r#"fn f() -> u64 { let bytes = b"A\xFF\0"; bytes.len() +% b"".len() }"#;
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty());
    let module = parsed.module;
    let checked = vesper::check::check(&module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let world = checked.world;
    let text = package()
        .entry("core_typing_exprs", false)
        .text(&exprs_input(&world, &module));
    let (vesper, functions, skipped) = vesper_types(&text);
    assert_eq!((functions.len(), skipped), (1, 0), "{text}");
    assert_eq!(
        first_difference(&rust_types(&world, &functions), &vesper),
        None
    );
}

#[test]
fn checked_index_types_match_rust() {
    let source = "fn read(in s: Slice[u8], i: u64) -> Option[u8] { s[?i] }
                  fn write(inout s: Slice[u8], i: u64) -> bool { s[?i] = 42u8 }";
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let module = parsed.module;
    let checked = vesper::check::check(&module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let world = checked.world;
    let text = package()
        .entry("core_typing_exprs", false)
        .text(&exprs_input(&world, &module));
    let (vesper, functions, skipped) = vesper_types(&text);
    assert_eq!((functions.len(), skipped), (2, 0), "{text}");
    assert_eq!(
        first_difference(&rust_types(&world, &functions), &vesper),
        None
    );
}

#[test]
fn shared_slice_loop_types_match_rust() {
    let source = "fn sum(in bytes: Slice[u8], start: u64) -> u64 {
        let mut n: u64 = 0;
        for x in bytes { n = wrapping_add(n, widen_u64(x)); }
        for x in bytes[start..bytes.len()] { n = wrapping_add(n, widen_u64(x)); }
        n
    }";
    let module = vesper::parser::parse(source).module;
    let checked = vesper::check::check(&module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let (world, errors) = World::collect(&module);
    assert!(errors.is_empty());
    let entry = package().entry("core_typing_exprs", false);
    let text = entry.text(&exprs_input(&world, &module));
    let (vesper, functions, skipped) = vesper_types(&text);
    assert_eq!((functions.len(), skipped), (1, 0), "{text}");
    assert_eq!(rust_types(&checked.world, &functions), vesper);

    let wrong = source.replace("widen_u64(x)", "x");
    let module = vesper::parser::parse(&wrong).module;
    let checked = vesper::check::check(&module);
    let (world, _) = World::collect(&module);
    let text = entry.text(&exprs_input(&world, &module));
    let mut actual: Vec<_> = text.lines().filter(|line| line.starts_with("D ")).collect();
    // The public checker deduplicates identical core diagnostics in finish_check.
    actual.dedup();
    assert!(!checked.diagnostics.is_empty());
    assert_eq!(actual.len(), checked.diagnostics.len(), "{text}");
    for (actual, expected) in actual.iter().zip(checked.diagnostics) {
        assert_eq!(
            *actual,
            format!(
                "D {} {} {} {}",
                expected.code, expected.span.start, expected.span.end, expected.message
            )
        );
    }
}

#[test]
fn implicit_sequence_views_type_check() {
    let source = "fn length[T: copy](in x: Slice[T]) -> u64 { x.len() }
                  fn read(in source: ChunkSeq[u8]) -> u64 { length(source) }
                  fn append(in source: ChunkSeq[u8], inout dest: ChunkSeq[u8]) {
                      dest.extend(source);
                  }";
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let module = parsed.module;
    let checked = vesper::check::check(&module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let text = package()
        .entry("core_typing_exprs", false)
        .text(&exprs_input(&checked.world, &module));
    let (_, functions, skipped) = vesper_types(&text);
    assert_eq!((functions.len(), skipped), (3, 0), "{text}");
    assert!(!text.lines().any(|line| line.starts_with("D ")), "{text}");
}

#[test]
fn expression_types_match_rust() {
    let f = package().entry("core_typing_exprs", true);
    let (mut total, mut skipped, mut rows) = (0, 0, 0);
    let mut bad = 0;
    let mut shown = 0;
    for c in corpus() {
        let text = f.text(&exprs_input(&c.world, &c.module));
        let (v, checked, s) = vesper_types(&text);
        total += checked.len();
        skipped += s;
        let r = rust_types(&c.world, &checked);
        rows += r.lines().filter(|l| l.starts_with('T')).count();
        if let Some(d) = first_difference(&r, &v) {
            bad += 1;
            if shown < 8 {
                shown += 1;
                eprintln!("exprs: {} differs at {d}", c.name);
            }
        }
    }
    eprintln!(
        "exprs: {bad} of {} worlds differ; {total} functions checked, {skipped} skipped, \
         {rows} expression types",
        corpus().len()
    );
    assert_eq!(bad, 0);
    // Coverage floor: a checker that skipped everything would agree too.
    // Relative, because the corpus is smaller under Bazel (its data globs)
    // than under Cargo: a quarter of the functions, with types in each.
    assert!(
        total * 4 > total + skipped && rows > total,
        "{total} functions checked, {skipped} skipped, {rows} types"
    );
}

/// Every checked function's result (`Checker::results`, the declared result
/// refined by its body) is the one the Rust checker recorded in
/// `World::function_results`.
#[test]
fn handler_effects_match_rust() {
    let f = package().entry("core_typing_exprs", true);
    let (mut total, mut bad) = (0, 0);
    for c in corpus() {
        let v = vesper_handler_effects(&f.text(&exprs_input(&c.world, &c.module)));
        let spans: Vec<(usize, usize)> = v.iter().map(|(span, _)| *span).collect();
        let r = rust_handler_effects(&c.world, &spans);
        total += v.len();
        for (a, b) in r.iter().zip(&v) {
            if a != b {
                bad += 1;
                if bad <= 8 {
                    eprintln!(
                        "handlers: {} {:?}: rust {} vesper {}",
                        c.name, a.0, a.1, b.1
                    );
                }
            }
        }
    }
    eprintln!("handlers: {bad} of {total} handler effects differ");
    assert_eq!(bad, 0);
    assert!(total > 0);
}

/// Every checked function's operations that may raise `Fail[RuntimeError]`
/// or `Fail[ArithOverflow]` (opfacts.ves) are the ones the Rust checker
/// recorded in `World::partial_ops` and `World::overflow_ops`.
#[test]
fn failure_ops_match_rust() {
    const SHOWN: usize = 12;
    let f = package().entry("core_typing_exprs", true);
    let (mut functions, mut ops, mut computed, mut bad) = (0, 0, 0, 0);
    for c in corpus() {
        let text = f.text(&exprs_input(&c.world, &c.module));
        for (span, v) in vesper_failure_ops(&text) {
            let r = rust_failure_ops(&c.world, span);
            functions += 1;
            ops += r.len();
            computed += v.len();
            for (side, op) in r
                .symmetric_difference(&v)
                .map(|op| (if r.contains(op) { "rust" } else { "vesper" }, op))
            {
                bad += 1;
                if bad <= SHOWN {
                    eprintln!(
                        "failure ops: {} fn {span:?}: only {side} has {} {:?}",
                        c.name, op.0, op.1
                    );
                }
            }
        }
    }
    eprintln!(
        "failure ops: {bad} differ over {functions} functions, \
         {ops} Rust and {computed} Vesper operations"
    );
    assert_eq!(bad, 0);
    assert!(ops > 0 && computed == ops);
}

/// Every checked function's call instantiations (`World::calls`) are the
/// ones the Rust checker recorded.
#[test]
fn call_instantiations_match_rust() {
    let f = package().entry("core_typing_exprs", true);
    let (mut rows, mut bad) = (0, 0);
    for c in corpus() {
        let text = f.text(&exprs_input(&c.world, &c.module));
        let (_, checked, _) = vesper_types(&text);
        // A call with no generics to instantiate (an intrinsic, say) adds
        // nothing to the capability rules: rows with variables only.
        let generic = |rows: Vec<CallRow>| -> Vec<CallRow> {
            rows.into_iter()
                .filter(|(_, vars)| !vars.is_empty())
                .collect()
        };
        let v = generic(vesper_calls(&text));
        let r = generic(rust_calls(&c.world, &checked));
        rows += r.len();
        if v != r {
            bad += 1;
            if bad <= 8 {
                let first = v.iter().zip(&r).find(|(a, b)| a != b);
                eprintln!(
                    "calls: {}: {} Vesper rows, {} Rust rows, first difference {first:?}",
                    c.name,
                    v.len(),
                    r.len()
                );
            }
        }
    }
    eprintln!("calls: {bad} worlds differ over {rows} call rows");
    assert_eq!(bad, 0);
    assert!(rows > 0);
}

#[test]
fn function_results_match_rust() {
    let f = package().entry("core_typing_exprs", true);
    let (mut total, mut bad) = (0, 0);
    for c in corpus() {
        let v = vesper_results(&f.text(&exprs_input(&c.world, &c.module)));
        let spans: Vec<(usize, usize)> = v.iter().map(|(span, _)| *span).collect();
        let r = rust_results(&c.world, &spans);
        total += v.len();
        for (a, b) in r.iter().zip(&v) {
            if a != b {
                bad += 1;
                if bad <= 8 {
                    eprintln!("results: {} {:?}: rust {} vesper {}", c.name, a.0, a.1, b.1);
                }
            }
        }
    }
    eprintln!("results: {bad} of {total} function results differ");
    assert_eq!(bad, 0);
    assert!(total > 0);
}

/// Rows of every function of `source`, which must check clean, against
/// Rust's.
fn assert_types_match_rust(source: &str) {
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let module = parsed.module;
    let checked = vesper::check::check(&module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let world = checked.world;
    let text = package()
        .entry("core_typing_exprs", true)
        .text(&exprs_input(&world, &module));
    let (v, functions, skipped) = vesper_types(&text);
    assert_eq!(skipped, 0, "{text}");
    assert!(!text.lines().any(|line| line.starts_with("D ")), "{text}");
    assert_eq!(first_difference(&rust_types(&world, &functions), &v), None);
}

/// A suffixed float literal is the unary conversion `nearest_f` of its
/// digits: the literal is an `f64` and the conversion the suffix's kind.
#[test]
fn suffixed_float_literal_types_match_rust() {
    assert_types_match_rust(
        "fn single() -> f32 { let y = 1.5f32; y }
         fn double() -> f64 { 2.5f64 }
         fn narrow(x: f32) -> i8 eff [Fail[ArithOverflow]] { x as? i8 }
         fn probe() -> bool {
             handle Fail[ArithOverflow] in { let _ = narrow(128.0f32); false } with {
                 return ok => ok,
                 raise(_, _) => true,
             }
         }",
    );
}

/// A `for` over an array place: the index loop's bound is the place's
/// `len()`, folded to the array's length after checking, whose receiver row
/// the encoder restores. A `for` over an array literal binds it to a hidden
/// `let` first, so its bound restores nothing.
#[test]
fn array_place_loop_types_match_rust() {
    assert_types_match_rust(
        "copy enum Choice { A, B, C }
         fn seen() -> bool {
             let actions = [Choice::A, Choice::B, Choice::C];
             let mut seen = false;
             for action in actions {
                 if action == Choice::A { seen = true; }
             }
             seen
         }
         fn last() -> u64 {
             let xs = [1u64, 2u64, 3u64];
             let mut n: u64 = 0;
             for x in xs { n = x; }
             n
         }
         fn pair(a: u32, b: u32) -> u32 {
             let mut n = 0u32;
             for x in [a, b] { n = x; }
             n
         }",
    );
}

/// `for t in ["a", "bc"]` binds a `Str` selected from the literals by a
/// hidden index (`Plan::StaticText`).
#[test]
fn static_text_loop_types_match_rust() {
    assert_types_match_rust(
        "fn total() -> u64 {
             let mut n: u64 = 0;
             for t in [\"--emit\", \"hir\", \"-o\"] {
                 n = wrapping_add(n, t.len());
             }
             n
         }
         fn width(in s: Str) -> u64 { s.len() }
         fn single() -> u64 {
             let mut n: u64 = 0;
             for t in [\"only\"] { n = wrapping_add(n, width(t)); }
             n
         }
         fn nested(k: u64) -> u64 {
             let mut n: u64 = 0;
             for i in 0..k {
                 for a in [\"x\", \"yz\"] {
                     let copy = a;
                     n = wrapping_add(n, wrapping_add(copy.len(), i));
                 }
             }
             n
         }",
    );
}

/// An array literal of unsuffixed integers takes the kind of the loop
/// variable's uses, else the default kind (`Checker::for_sequence`).
#[test]
fn literal_array_loop_types_match_rust() {
    assert_types_match_rust(
        "fn sum() -> u64 {
             let mut n: u64 = 0;
             for b in [97, 255, 195] { n = wrapping_add(n, b); }
             n
         }
         fn signed() -> i64 {
             let mut n: i64 = 0;
             for i in [1, 0, 0, -1, 0] { n = wrapping_add(n, i); }
             n
         }
         fn count() -> u64 {
             let mut n: u64 = 0;
             for b in [1, 2, 3] { n = wrapping_add(n, 1); }
             n
         }
         fn pick(x: u8) -> u8 {
             let mut m: u8 = 0;
             for b in [97, 255] { if b == x { m = b; } }
             m
         }
         fn single() -> u32 {
             let mut m: u32 = 0;
             for b in [7] { m = b; }
             m
         }",
    );
}
