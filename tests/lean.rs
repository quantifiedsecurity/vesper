use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};
use vesper::{check, lean, parser};
static NEXT: AtomicUsize = AtomicUsize::new(0);
fn validates(source: &str) {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    let mut output = lean::extract(&c.world).unwrap();
    let expected = c
        .world
        .functions
        .get("main")
        .filter(|f| {
            f.params.is_empty()
                && f.effects.instances.is_empty()
                && matches!(f.result.name(), "u8" | "u32" | "u64" | "i64" | "bool")
        })
        .map(|_| {
            vesper::runtime::Runtime::new(&c.world)
                .run("main", vec![])
                .unwrap()
                .to_string()
        });
    if expected.is_some() {
        output.push_str("\n#eval Vesper.«main»\n");
    }
    assert!(
        !output.contains("sorry".to_string().as_str())
            || output.contains("No axioms or sorry placeholders")
    );
    let compiler = std::env::var("VESPER_LEAN").unwrap_or_else(|_| "lean".into());
    if Command::new(&compiler).arg("--version").output().is_err() {
        eprintln!("Lean validation skipped: set VESPER_LEAN or install the pinned toolchain");
        return;
    }
    let path = std::env::temp_dir().join(format!(
        "vesper-lean-{}-{}.lean",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, &output).unwrap();
    let result = Command::new(compiler).arg(&path).output().unwrap();
    assert!(
        result.status.success(),
        "{}\n{}\n{output}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    if let Some(expected) = expected {
        assert_eq!(
            String::from_utf8_lossy(&result.stdout)
                .trim()
                .lines()
                .last(),
            Some(expected.as_str()),
            "Lean result differs from the reference evaluator:\n{output}"
        );
    }
    fs::remove_file(path).unwrap();
}
#[test]
fn scalar() {
    validates("fn main() -> i64 { 42 }");
}
#[test]
fn recursive() {
    validates(include_str!("../examples/fibonacci.ves"));
}
#[test]
fn generic() {
    validates("fn id[T](sink x: T) -> T { x } fn main() -> i64 { id[i64](42) }");
}
#[test]
fn mutable() {
    validates("fn main() -> i64 { let mut x: i64 = 40; x += 2; x }");
}
#[test]
fn boolean() {
    validates("fn main() -> bool { 2 < 3 && 2 != 3 }");
}
#[test]
fn enum_match() {
    validates(
        "fn main() -> i64 { let x: Option[i64] = Some(42); match x { Some(v) => v, None => 0, } }",
    );
}

#[test]
fn replace_through_checked_sequence_view() {
    validates(
        "fn replace_at[V: mod affine](inout xs: ChunkSeq[V], i: u64, sink v: V) -> Option[V] {
            match xs.try_get_mut(i) {
                Option::Some(slot) => Option::Some(replace(inout slot, sink v)),
                Option::None => Option::None,
            }
        }
        fn main() -> bool {
            let mut xs = ChunkSeq::new[u64]();
            xs.push(7);
            xs.push(13);
            let old = replace_at(inout xs, 1, 21);
            let missing = replace_at(inout xs, 2, 99);
            old == Option::Some(13) && missing == Option::None &&
                xs.len() == 2 && xs.try_get(0) == Option::Some(7) &&
                xs.try_get(1) == Option::Some(21)
        }",
    );
}

#[test]
fn unsupported_mutable_sequence_view_refuses_extraction() {
    let parsed = parser::parse(
        "fn unsupported(inout xs: ChunkSeq[u64], i: u64) {
            match xs.try_get_mut(i) {
                Option::Some(slot) => { slot = 42; },
                Option::None => (),
            }
        }",
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    assert!(
        lean::extract(&checked.world)
            .unwrap_err()
            .contains("replacing a ChunkSeq element through a mutable view")
    );
}
#[test]
fn struct_destructure() {
    validates(
        "linear struct Tx { id: u64 } fn main() -> u64 { let tx = Tx { id: 42 }; let Tx { id } = tx; id }",
    );
}
#[test]
fn effect_evidence() {
    validates(
        "linear effect Ask { fn ask() -> i64; } fn ask_twice() -> i64 eff [Ask] { wrapping_add(Ask::ask(), Ask::ask()) }",
    );
}
#[test]
fn explicit_state() {
    validates("fn inc(inout x: i64) { x = wrapping_add(x, 1); }");
}

#[test]
fn state_call() {
    validates(
        "fn inc(inout x: i64) { x = wrapping_add(x, 1); } fn main() -> i64 { let mut x = 41; inc(inout x); x }",
    );
}
#[test]
fn method() {
    validates(include_str!("../examples/transaction.ves"));
}
#[test]
fn projections() {
    validates(include_str!("../examples/projections.ves"));
}

#[test]
fn nested_branch_mutation() {
    validates(
        "fn main() -> i64 { let mut x = 40; let y = if true { x += 1; x } else { x = 0; x }; wrapping_sub(wrapping_add(x, y), 40) }",
    );
}
#[test]
fn state_call_used_as_value() {
    validates(
        "fn inc(inout x: i64) -> i64 { x = wrapping_add(x, 1); x } fn main() -> i64 { let mut x = 40; let y = inc(inout x); wrapping_sub(wrapping_add(x, y), 40) }",
    );
}
#[test]
fn nested_state_calls() {
    validates(
        "fn inc(inout x: i64) -> i64 { x = wrapping_add(x, 1); x } fn main() -> i64 { let mut x = 40; wrapping_sub(wrapping_add(inc(inout x), inc(inout x)), 41) }",
    );
}
#[test]
fn disjoint_mutable_arguments_same_root() {
    validates(
        "copy struct Pair { x: i64, y: i64 } fn update(inout p.{x}: Pair, inout q.{y}: Pair) { p.x = wrapping_add(p.x, 1); q.y = wrapping_add(q.y, 2); } fn main() -> i64 { let mut p = Pair { x: 20, y: 19 }; update(inout p, inout p); wrapping_add(p.x, p.y) }",
    );
}
#[test]
fn nested_match_and_state() {
    validates(
        "fn main() -> i64 { let mut x = 40; let y = Some(Some(true)); match y { Some(Some(true)) => { x += 2; }, Some(Some(false)) => { x = 0; }, Some(None) => { x = 1; }, None => { x = 2; }, }; x }",
    );
}

#[test]
fn closure_captures_and_nullary_call() {
    validates("fn main() -> i64 { let x = 40; let f = || x + 2; f() }");
}
#[test]
fn closure_mutable_captures_are_values() {
    validates(
        "fn main() -> i64 { let mut x = 0; let f = || { x += 1; x }; wrapping_add(f(), f()) }",
    );
}
#[test]
fn returned_closure() {
    validates(
        "fn make(sink x: i64) -> fn(i64) -> i64 { |y| wrapping_add(x, y) } fn main() -> i64 { let f = make(40); f(2) }",
    );
}
#[test]
fn higher_order_pure_function() {
    validates(
        "fn apply(sink f: fn(i64) -> i64, x: i64) -> i64 { f(x) } fn main() -> i64 { apply(|x| wrapping_add(x, 2), 40) }",
    );
}
#[test]
fn mutable_closure_parameter() {
    validates(
        "fn main() -> i64 { let inc = |inout x: i64| { x = wrapping_add(x, 1); x }; let mut x = 40; let y = inc(inout x); wrapping_sub(wrapping_add(x, y), 40) }",
    );
}
#[test]
fn function_value_nullary() {
    validates("fn answer() -> i64 { 42 } fn main() -> i64 { let f = answer; f() }");
}

#[test]
fn declaration_dependency_order() {
    validates(
        "copy struct A { b: Z } copy struct Z { value: i64 } fn main() -> i64 { let a = A { b: Z { value: 42 } }; a.b.value }",
    );
}
#[test]
fn generic_declaration_dependencies() {
    validates(
        "copy struct A[T] { b: Z[T] } copy struct Z[T] { value: T } fn main() -> i64 { let a: A[i64] = A { b: Z { value: 42 } }; a.b.value }",
    );
}
#[test]
fn mutually_recursive_struct_and_enum() {
    validates(
        "copy struct Node { next: Chain } copy enum Chain { Nil, Cons(Node) } fn main() -> i64 { let n = Node { next: Nil }; match n { Node { next: Nil } => 42, Node { next: Cons(x) } => 0, } }",
    );
}

#[test]
fn stateful_lexical_handler() {
    validates(include_str!("../examples/counter.ves"));
}
#[test]
fn fail_handler_and_try() {
    validates(include_str!("../examples/fail.ves"));
}
#[test]
fn non_tail_one_shot_handler() {
    validates(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { wrapping_add(Ask::ask(), 1) } with { return x => wrapping_mul(x, 2), ask(k) => wrapping_add(k(20), 0), } }",
    );
}
#[test]
fn handler_forwards_named_outer_capability() {
    validates(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle outer: Ask in { handle inner: Ask in { inner.ask() } with { return x => x, ask(k) => k(wrapping_add(outer.ask(), 2)), } } with { return x => x, ask(k) => k(40), } }",
    );
}
#[test]
fn handler_calls_effectful_helper() {
    validates(
        "linear effect Ask { fn ask() -> i64; } fn ask_twice() -> i64 eff [Ask] { wrapping_add(Ask::ask(), Ask::ask()) } fn main() -> i64 { handle Ask in { ask_twice() } with { return x => x, ask(k) => k(21), } }",
    );
}

#[test]
fn wrapping_infix_arithmetic_uses_machine_width() {
    validates(
        "fn wrap(a: u8, b: u8) -> u8 { (a +% b) *% b -% a }
         fn main() -> u8 { wrap(255, 3) }",
    );
}

#[test]
fn checked_primitives() {
    validates(
        "fn divide(b: i64) -> i64 eff [Fail[RuntimeError]] { 84 / b } fn main() -> i64 { handle Fail[RuntimeError] in { divide(0) } with { return x => x, raise(e, k) => match e { RuntimeError::DivisionByZero => 42, RuntimeError::IndexOutOfBounds => 0, }, } }",
    );
    validates(
        "fn index(i: i64) -> i64 eff [Fail[RuntimeError]] { let xs = (10, 20); xs[i] } fn main() -> i64 { handle Fail[RuntimeError] in { index(-1) } with { return x => x, raise(e, k) => match e { RuntimeError::IndexOutOfBounds => 42, RuntimeError::DivisionByZero => 0, }, } }",
    );
    validates(
        "fn rem(b: u64) -> u64 eff [Fail[RuntimeError]] { let mut a: u64 = 84; a %= b; a } fn main() -> u64 { handle Fail[RuntimeError] in { rem(0) } with { return x => x, raise(e, k) => 42, } }",
    );
    validates("fn main() -> i64 { let xs = (1, 42, 3); let i = 1; xs[i] }");
}

#[test]
fn effectful_callbacks_and_open_rows() {
    validates(
        "linear effect Ask { fn ask() -> i64; } fn apply[r: eff](sink f: fn() -> i64 eff [r]) -> i64 eff [r] { f() } fn main() -> i64 { handle Ask in { apply(|| Ask::ask()) } with { return x => x, ask(k) => k(42), } }",
    );
    validates(
        "linear effect Ask { fn ask() -> i64; } fn ask() -> i64 eff [Ask] { Ask::ask() } fn main() -> i64 { handle Ask in { let f = ask; f() } with { return x => x, ask(k) => k(42), } }",
    );
    validates(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { let mut x = 0; handle Ask in { let f = || { x += 1; wrapping_add(x, Ask::ask()) }; wrapping_add(f(), f()) } with { return x => x, ask(k) => k(20), } }",
    );
}

#[test]
fn deferred_effectful_factory() {
    validates(
        "linear effect Ask { fn ask() -> i64; } fn make() -> fn() -> i64 eff [Ask] { || eff [Ask] Ask::ask() } fn main() -> i64 { handle Ask in { let f = make(); f() } with { return x => x, ask(k) => k(42), } }",
    );
}

#[test]
fn callback_keeps_outer_evidence_under_nested_handlers() {
    validates(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle outer: Ask in { let f = || outer.ask(); handle Ask in { f() } with { return x => x, ask(k) => k(1), } } with { return x => x, ask(k) => k(42), } }",
    );
    validates(
        "linear effect Ask { fn ask() -> i64; } fn apply[r: eff](sink f: fn() -> i64 eff [r]) -> i64 eff [r] { f() } fn main() -> i64 { handle outer: Ask in { let f = || outer.ask(); handle Ask in { apply(f) } with { return x => x, ask(k) => k(1), } } with { return x => x, ask(k) => k(42), } }",
    );
    validates(
        "linear effect Ask { fn ask() -> i64; } fn apply[r: eff](sink f: fn() -> i64 eff [r]) -> i64 eff [r] { f() } fn main() -> i64 { handle Ask in { apply[Ask](|| Ask::ask()) } with { return x => x, ask(k) => k(42), } }",
    );
}

#[test]
fn literal_types_join_across_control_flow() {
    validates(
        "fn main() -> u64 { let value: Result[u64, u32] = Ok(42); let x = match value { Ok(n) => n, Err(_) => 0, }; x }",
    );
    validates("fn main() -> u64 { let n: u64 = 42; let x = if false { 1 } else { n }; x }");
}

/// Pin the reference evaluator's value, then require Lean to compile the
/// extraction and print the same value.
fn agrees(source: &str, expected: &str) {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    assert_eq!(
        vesper::runtime::Runtime::new(&c.world)
            .run("main", vec![])
            .unwrap()
            .to_string(),
        expected,
        "reference evaluator changed"
    );
    validates(source);
}
/// Accepted programs whose observable aliasing the extractor cannot yet
/// express must be rejected explicitly instead of extracted with snapshots.
fn rejects(source: &str, reason: &str) {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    vesper::runtime::Runtime::new(&c.world)
        .run("main", vec![])
        .unwrap();
    let error = lean::extract(&c.world).unwrap_err();
    assert!(error.contains(reason), "{error}");
}

#[test]
fn mutable_operation_arguments() {
    agrees(
        "linear effect Inc { fn inc(inout x: i64); } fn main() -> i64 { let mut x = 40; handle Inc in { Inc::inc(inout x); x } with { return n => n, inc(n, k) => { n = wrapping_add(n, 2); k(()) }, } }",
        "42",
    );
    agrees(
        "copy struct Pair { x: i64, y: i64 } linear effect Inc { fn inc(inout p: Pair); } fn main() -> i64 { let mut p = Pair { x: 40, y: 0 }; handle Inc in { Inc::inc(inout p); p.x } with { return n => n, inc(Pair { x, y }, k) => { x = wrapping_add(x, 2); k(()) }, } }",
        "42",
    );
    agrees(
        "linear effect St[T] { fn modify(inout x: T) -> T; } fn main() -> i64 { let mut x: i64 = 5; let r = handle St[i64] in { let old = St::modify(inout x); wrapping_add(old, wrapping_mul(x, 10)) } with { return v => v, modify(x, k) => { let old = x; x = wrapping_add(x, 1); let r = k(old); x = wrapping_mul(x, 2); r }, }; wrapping_add(wrapping_mul(r, 100), x) }",
        "6512",
    );
}

#[test]
fn mutations_before_and_after_non_tail_resumption() {
    agrees(
        "linear effect Mut { fn change(inout x: i64) -> i64; } fn main() -> i64 { let mut x = 1; let result = handle Mut in { let y = Mut::change(inout x); wrapping_add(x, y) } with { return v => v, change(x, k) => { x = wrapping_add(x, 1); let result = k(20); x = wrapping_add(x, 1); result }, }; wrapping_add(result, x) }",
        "25",
    );
    // After resuming, the clause observes the body's later write to the
    // same place, and its own later write survives the handler.
    agrees(
        "linear effect Mut { fn change(inout x: i64) -> i64; } fn main() -> i64 { let mut x = 1; let result = handle Mut in { let y = Mut::change(inout x); x = wrapping_add(x, 100); y } with { return v => v, change(x, k) => { x = wrapping_add(x, 1); let result = k(20); wrapping_add(wrapping_mul(x, 1000), result) }, }; wrapping_add(wrapping_mul(result, 10), x) }",
        "1020302",
    );
    agrees(
        "linear effect Mut { fn change(inout x: i64) -> i64; } fn main() -> i64 { let mut x = 1; let r = handle m: Mut in { let y = m.change(inout x); x = wrapping_add(x, 100); y } with { return v => v, change(x, k) => { x = wrapping_add(x, 1); let result = k(20); wrapping_add(wrapping_mul(x, 1000), result) }, }; wrapping_add(wrapping_mul(r, 10), x) }",
        "1020302",
    );
    // Default and `in` parameters alias the performer's place as well.
    for pass in ["", "in "] {
        agrees(
            &format!(
                "linear effect Tell {{ fn tell({pass}x: i64) -> i64; }} fn main() -> i64 {{ let mut y = 1; let r = handle Tell in {{ let a = Tell::tell({pass}y); y += 10; a }} with {{ return v => v, tell(x, k) => {{ let r = k(5); wrapping_add(wrapping_mul(x, 100), r) }}, }}; r }}"
            ),
            "1105",
        );
    }
}

#[test]
fn stateful_handlers_thread_mutable_arguments() {
    agrees(
        "linear effect Mut { fn change(inout x: i64) -> i64; } fn main() -> i64 { let mut x = 1; handle Mut state n = 10 in { let y = Mut::change(inout x); wrapping_add(x, y) } with { return (v, n) => wrapping_add(v, n), change(x, n, k) => { x = wrapping_add(x, n); k(20, wrapping_add(n, 1)) }, } }",
        "42",
    );
    agrees(
        "linear effect Mut { fn change(inout x: i64) -> i64; } fn main() -> i64 { let mut x = 1; let r = handle Mut state n = 10 in { let a = Mut::change(inout x); x = wrapping_add(x, 1); let b = Mut::change(inout x); wrapping_add(a, b) } with { return (v, n) => wrapping_add(wrapping_mul(v, 100), n), change(y, n, k) => { y = wrapping_add(y, n); let r = k(y, wrapping_add(n, 1)); y = wrapping_add(y, 1000); r }, }; wrapping_add(wrapping_mul(r, 100000), x) }",
        "341202023",
    );
}

#[test]
fn handler_bodies_mutate_outer_bindings() {
    agrees(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { let mut x = 1; let r = handle Ask in { x = wrapping_add(x, Ask::ask()); wrapping_mul(x, 10) } with { return v => v, ask(k) => k(4), }; wrapping_add(r, x) }",
        "55",
    );
    agrees(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { let mut x = 1; let r = handle Ask in { if Ask::ask() > 2 { x = wrapping_add(x, Ask::ask()); } else { x = 0; }; match x { 1 => { x = wrapping_add(x, 1); }, _ => { x = wrapping_mul(x, 2); }, }; x } with { return v => wrapping_add(v, 1), ask(k) => k(4), }; wrapping_add(wrapping_mul(r, 100), x) }",
        "1110",
    );
    agrees(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { let mut x = 1; let r = handle Ask in { let b = false && { x += 100; Ask::ask() > 0 }; let c = true && { x += 1; Ask::ask() > 0 }; if b || c { x } else { 0 } } with { return v => v, ask(k) => k(3), }; wrapping_add(wrapping_mul(r, 100), x) }",
        "202",
    );
    agrees(
        "linear effect Ask { fn ask() -> i64; } fn bump(inout x: i64) -> i64 { handle Ask in { x = wrapping_add(x, Ask::ask()); x } with { return v => v, ask(k) => k(7), } } fn main() -> i64 { let mut x = 1; let r = bump(inout x); wrapping_add(wrapping_mul(r, 100), x) }",
        "808",
    );
    // Clauses capture install-time snapshots; their writes stay local.
    agrees(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { let mut x = 1; let r = handle Ask in { x = 50; 2 } with { return v => { x += 1000; wrapping_add(v, x) }, ask(k) => k(x), }; wrapping_add(wrapping_mul(r, 10000), x) }",
        "10030050",
    );
    agrees(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { let mut x = 1; handle Ask in { x = 50; Ask::ask() } with { return v => v, ask(k) => k(x), } }",
        "1",
    );
}

#[test]
fn aborts_observe_writes_before_the_operation() {
    agrees(
        "effect Stop { fn stop() -> i64; } fn main() -> i64 { let mut x = 0; let r = handle Stop in { x += 5; Stop::stop(); x += 100; 1 } with { return v => v, stop(k) => 7, }; wrapping_add(wrapping_mul(r, 1000), x) }",
        "7005",
    );
    agrees(
        "effect Stop { fn stop(inout x: i64) -> i64; } fn main() -> i64 { let mut x = 0; let r = handle Stop in { x += 5; Stop::stop(inout x); x = wrapping_add(x, 100); 1 } with { return v => v, stop(x, k) => { x = wrapping_add(x, 30); 7 }, }; wrapping_add(wrapping_mul(r, 1000), x) }",
        "7035",
    );
    for (start, expected) in [("1", "114"), ("-1", "99")] {
        agrees(
            &format!(
                "effect Choose {{ fn pick(inout x: i64) -> bool; }} fn main() -> i64 {{ let mut x = {start}; let r = handle Choose in {{ if Choose::pick(inout x) {{ x = wrapping_add(x, 10); 1 }} else {{ 2 }} }} with {{ return v => v, pick(x, k) => if x > 0 {{ x = wrapping_add(x, 3); k(true) }} else {{ x = 99; 0 }}, }}; wrapping_add(wrapping_mul(r, 100), x) }}"
            ),
            expected,
        );
    }
    agrees(
        "fn divide(b: i64) -> i64 eff [Fail[RuntimeError]] { 84 / b } fn main() -> i64 { let mut x = 0; let r = handle Fail[RuntimeError] in { x += 5; let q = divide(0); x += 100; q } with { return v => v, raise(e, k) => 42, }; wrapping_add(wrapping_mul(r, 1000), x) }",
        "42005",
    );
    agrees(
        "effect Stop { fn stop() -> Never; } fn main() -> i64 { handle Stop in { Stop::stop(); 99 } with { return x => x, stop(k) => 7, } }",
        "7",
    );
}

#[test]
fn disjoint_projected_operation_arguments() {
    agrees(
        "copy struct Pair { x: i64, y: i64 } linear effect Inc { fn inc(inout p.{x}: Pair); } fn main() -> i64 { let mut p = Pair { x: 1, y: 2 }; handle Inc in { Inc::inc(inout p); wrapping_add(wrapping_mul(p.x, 10), p.y) } with { return n => n, inc(q, k) => { q.x = wrapping_add(q.x, 2); k(()) }, } }",
        "32",
    );
    agrees(
        "copy struct Pair { x: i64, y: i64 } linear effect Two { fn two(inout a.{x}: Pair, inout b.{y}: Pair) -> i64; } fn main() -> i64 { let mut p = Pair { x: 1, y: 2 }; let r = handle Two in { let v = Two::two(inout p, inout p); wrapping_add(wrapping_add(wrapping_mul(p.x, 100), wrapping_mul(p.y, 10)), v) } with { return v => v, two(a, b, k) => { a.x = wrapping_add(a.x, 4); b.y = wrapping_add(b.y, 5); let r = k(3); a.x = wrapping_add(a.x, 1); r }, }; wrapping_add(wrapping_mul(r, 1000), p.x) }",
        "573006",
    );
    agrees(
        "copy struct Pair { x: i64, y: i64 } linear effect Inc { fn inc(inout p: i64) -> i64; } fn main() -> i64 { let mut p = Pair { x: 1, y: 2 }; let r = handle Inc in { let a = Inc::inc(inout p.x); p.y = wrapping_add(p.y, 10); let b = Inc::inc(inout p.y); wrapping_add(a, b) } with { return v => v, inc(n, k) => { n = wrapping_add(n, 1); let r = k(n); n = wrapping_add(n, 100); r }, }; wrapping_add(wrapping_add(wrapping_mul(r, 10000), wrapping_mul(p.x, 100)), p.y) }",
        "160313",
    );
}

#[test]
fn nested_mutable_handlers() {
    agrees(
        "effect Stop { fn stop() -> i64; } linear effect Ask { fn ask() -> i64; } fn main() -> i64 { let mut x = 1; let r = handle Stop in { handle Ask in { x = wrapping_add(x, Ask::ask()); Stop::stop(); x = wrapping_add(x, 1000); 0 } with { return v => v, ask(k) => k(10), } } with { return v => v, stop(k) => 7, }; wrapping_add(wrapping_mul(r, 100), x) }",
        "711",
    );
    agrees(
        "linear effect Mut { fn change(inout x: i64) -> i64; } linear effect Ask { fn ask() -> i64; } fn main() -> i64 { let mut x = 1; let r = handle outer: Mut in { handle Ask in { let a = Ask::ask(); let b = outer.change(inout x); x = wrapping_add(x, a); b } with { return v => v, ask(k) => k(3), } } with { return v => v, change(y, k) => { y = wrapping_mul(y, 10); let r = k(5); y = wrapping_add(y, 1); r }, }; wrapping_add(wrapping_mul(r, 1000), x) }",
        "5014",
    );
    agrees(
        "linear effect Inc { fn inc(inout x: i64); } fn main() -> i64 { let mut x = 1; let r = handle Inc in { handle Inc in { Inc::inc(inout x); x } with { return n => wrapping_mul(n, 10), inc(n, k) => { n = wrapping_add(n, 2); let r = k(()); n = wrapping_add(n, 1); r }, } } with { return n => n, inc(n, k) => { n = wrapping_add(n, 100); k(()) }, }; wrapping_add(wrapping_mul(r, 100), x) }",
        "3004",
    );
}

#[test]
fn continuation_effects_with_mutable_arguments() {
    // A clause performs an outer effect before and after writing the
    // borrowed argument, then resumes.
    agrees(
        "linear effect Outer { fn ask() -> i64; } linear effect Inc { fn inc(inout x: i64); } fn main() -> i64 { let mut x = 1; let r = handle Outer in { handle Inc in { Inc::inc(inout x); wrapping_mul(x, 2) } with { return v => v, inc(y, k) => { let v = Outer::ask(); y = wrapping_add(y, v); k(()) }, } } with { return v => v, ask(k) => wrapping_add(k(20), 1), }; wrapping_add(wrapping_mul(r, 1000), x) }",
        "43021",
    );
    agrees(
        "linear effect Outer { fn ask() -> i64; } linear effect Inc { fn inc(inout x: i64); } fn main() -> i64 { let mut x = 1; let r = handle Outer in { handle Inc in { Inc::inc(inout x); wrapping_mul(x, 2) } with { return v => v, inc(y, k) => { y = wrapping_add(y, 5); let v = Outer::ask(); y = wrapping_add(y, v); k(()) }, } } with { return v => v, ask(k) => wrapping_add(k(20), 1), }; wrapping_add(wrapping_mul(r, 1000), x) }",
        "53026",
    );
    agrees(
        "linear effect Ask { fn ask() -> i64; } fn resume[T](sink k: fn@linear(sink i64) -> T) -> T { k(20) } fn main() -> i64 { handle Ask in { wrapping_add(Ask::ask(), 1) } with { return x => x, ask(k) => wrapping_mul(resume(sink k), 2), } }",
        "42",
    );
}

#[test]
fn helpers_and_closures_with_mutable_operations() {
    // Helpers forward the updated argument through their own state return.
    agrees(
        "linear effect Inc { fn inc(inout x: i64); } fn helper(inout x: i64) eff [Inc] { Inc::inc(inout x); x = wrapping_add(x, 1); } fn main() -> i64 { let mut x = 1; handle Inc in { helper(inout x); x } with { return n => n, inc(n, k) => { n = wrapping_add(n, 2); k(()) }, } }",
        "4",
    );
    agrees(
        "linear effect Ask { fn ask() -> i64; } fn helper(inout x: i64) -> i64 eff [Ask] { x = wrapping_add(x, Ask::ask()); x } fn main() -> i64 { let mut x = 1; let r = handle Ask in { wrapping_add(helper(inout x), wrapping_mul(helper(inout x), 100)) } with { return v => v, ask(k) => k(3), }; wrapping_add(wrapping_mul(r, 1000), x) }",
        "704007",
    );
    agrees(
        "linear effect Inc { fn inc(inout x: i64); } fn main() -> i64 { let x = 1; handle Inc in { let f = || { let mut z = 10; Inc::inc(inout z); z }; wrapping_add(f(), x) } with { return n => n, inc(n, k) => { n = wrapping_add(n, 2); k(()) }, } }",
        "13",
    );
    agrees(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { let f = || { let mut x = 1; handle Ask in { x = wrapping_add(x, Ask::ask()); x } with { return v => v, ask(k) => k(2), } }; f() }",
        "3",
    );
}

#[test]
fn closures_keep_labeled_lexical_evidence() {
    agrees(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle outer: Ask in { handle inner: Ask in { let get = || eff [outer: Ask] Ask::ask(); get() } with { return x => x, ask(k) => k(2), } } with { return x => x, ask(k) => k(1), } }",
        "1",
    );
}

#[test]
fn generated_names_are_hygienic() {
    agrees(
        "fn main() -> i64 { let xs = (20, 42, 3); let index = 1; xs[index] }",
        "42",
    );
    agrees(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { let mut value = 1; let get = 2; let set = 3; let w = 4; handle Ask in { value = wrapping_add(value, Ask::ask()); wrapping_add(wrapping_add(wrapping_add(value, get), set), w) } with { return v => v, ask(k) => k(10), } }",
        "20",
    );
}

#[test]
fn unobservable_aliases_are_rejected() {
    // The evaluator reads the final value of a body-local place after the
    // body returned; no frame holds it.
    rejects(
        "linear effect Mut { fn change(inout x: i64) -> i64; } fn main() -> i64 { handle Mut in { let mut z = 3; let y = Mut::change(inout z); z = wrapping_add(z, 100); y } with { return v => v, change(x, k) => { x = wrapping_add(x, 1); let result = k(20); wrapping_add(wrapping_mul(x, 1000), result) }, } }",
        "local to the handled computation",
    );
    // A helper's parameter aliases the frame, but helpers cannot pass lenses.
    rejects(
        "linear effect Inc { fn inc(inout x: i64); } fn helper(inout x: i64) eff [Inc] { Inc::inc(inout x); x = wrapping_add(x, 1); } fn main() -> i64 { let mut x = 1; let r = handle Inc in { helper(inout x); x } with { return n => n, inc(n, k) => { let r = k(()); n = wrapping_add(n, 2); r }, }; wrapping_add(wrapping_mul(r, 100), x) }",
        "through a helper, callback, or closure",
    );
    // A first-class continuation would drop the resumed frame.
    rejects(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { let mut x = 1; let r = handle Ask in { x += 1; Ask::ask() } with { return v => v, ask(k) => { let resume = ||@linear k(20); wrapping_mul(resume(), 2) }, }; wrapping_add(wrapping_mul(r, 100), x) }",
        "continuation",
    );
}

#[test]
fn effect_places_lemmas_are_axiom_free() {
    let compiler = std::env::var("VESPER_LEAN").unwrap_or_else(|_| "lean".into());
    if Command::new(&compiler).arg("--version").output().is_err() {
        eprintln!("Lean validation skipped: set VESPER_LEAN or install the pinned toolchain");
        return;
    }
    let source = include_str!("../lean/EffectPlaces.lean");
    let code = source.split_once("-/").unwrap().1;
    assert!(!code.contains("sorry") && !code.contains("axiom"));
    // Check the actual generated prelude's denotation before importing the
    // reference model's instances, so the latter cannot mask a wrong generated
    // Monad implementation. This is independent of names being quoted or layout.
    let generated =
        lean::extract(&check::check(&parser::parse("fn main() -> i64 { 0 }").module).world)
            .unwrap();
    let theorems = source
        .lines()
        .filter_map(|l| l.strip_prefix("theorem "))
        .map(|l| l.split_whitespace().next().unwrap().to_string())
        .collect::<Vec<_>>();
    assert!(theorems.len() >= 15, "{theorems:?}");
    let mut checked = generated;
    checked.push_str(
        r#"
example (S O A : Type) (m : Type → Type) :
    Vesper.HandlerCPS S O m A = ((A → S → m O) → S → m O) := rfl
example {S O A : Type} {m : Type → Type} [Monad m] (a : A) :
    (pure a : Vesper.HandlerCPS S O m A) = (fun k s => k a s) := rfl
example {S O A B : Type} {m : Type → Type} [Monad m]
    (action : Vesper.HandlerCPS S O m A) (next : A → Vesper.HandlerCPS S O m B) :
    (action >>= next) = (fun k s => action (fun a s' => next a k s') s) := rfl
"#,
    );
    checked.push_str(source.strip_prefix("import Std").unwrap());
    for t in &theorems {
        checked.push_str(&format!("\n#print axioms Vesper.EffectPlaces.{t}"));
    }
    let path =
        std::env::temp_dir().join(format!("vesper-effect-places-{}.lean", std::process::id()));
    fs::write(&path, checked).unwrap();
    let result = Command::new(compiler).arg(&path).output().unwrap();
    fs::remove_file(&path).unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        result.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        stdout.matches("does not depend on any axioms").count(),
        theorems.len(),
        "{stdout}"
    );
}

#[test]
fn implicit_mutable_modes_and_handlers_inside_closures() {
    // Operation and closure arguments name their `inout` mode explicitly.
    agrees(
        "linear effect Inc { fn inc(inout x: i64); } fn main() -> i64 { let mut x = 40; handle Inc in { Inc::inc(inout x); } with { return v => v, inc(n, k) => { n = wrapping_add(n, 2); k(()) }, }; x }",
        "42",
    );
    agrees(
        "fn inc(inout x: i64) { x = wrapping_add(x, 2); } fn main() -> i64 { let mut x = 40; let f = |inout y: i64| { y = wrapping_add(y, 1); }; handle Fail[RuntimeError] in { inc(inout x); f(inout x); } with { return v => v, raise(e, k) => (), }; x }",
        "43",
    );
    // A handler installed inside a closure still passes frame lenses.
    agrees(
        "linear effect Mut { fn change(inout x: i64) -> i64; } fn main() -> i64 { let f = || { let mut x = 1; handle Mut in { let y = Mut::change(inout x); x = wrapping_add(x, 100); y } with { return v => v, change(x, k) => { x = wrapping_add(x, 1); let result = k(20); wrapping_add(wrapping_mul(x, 1000), result) }, } }; f() }",
        "102020",
    );
}

#[test]
fn handlers_preserve_implicit_method_argument_mutations() {
    agrees(
        "copy struct Actor { value: i64 } impl Actor { fn bump(in self, inout x: i64) { x = wrapping_add(x, 2); } } fn main() -> i64 { let a = Actor { value: 0 }; let mut x = 40; handle Fail[RuntimeError] in { a.bump(inout x); } with { return v => v, raise(e, k) => (), }; x }",
        "42",
    );
}

#[test]
fn handler_frames_merge_selectors_with_different_arities() {
    agrees(
        "linear effect A { fn change(in n: i64); } linear effect B { fn change(in n: i64, inout x: i64); } fn main() -> i64 { let mut x = 40; handle a: A in { handle b: B in { b.change(0, inout x); } with { return v => v, change(n, x, k) => { x = wrapping_add(x, 2); k(()) }, }; } with { return v => v, change(n, k) => k(()), }; x }",
        "42",
    );
}
