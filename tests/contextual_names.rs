//! Contextual effect names and escaped pass keywords in executable programs.
use vesper::{check, native, parser, runtime::Runtime};

fn accepted(source: &str) -> check::World {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{source}\n{:?}", p.diagnostics);
    let c = check::check(&p.module);
    let shown: Vec<_> = c
        .diagnostics
        .iter()
        .map(|d| format!("{}: {} at `{}`", d.code, d.message, &source[d.span.clone()]))
        .collect();
    assert!(c.diagnostics.is_empty(), "{source}\n{shown:#?}");
    c.world
}

/// The evaluator and the native JIT agree; the result as text.
fn both(source: &str) -> String {
    let world = accepted(source);
    let evaluated = Runtime::new(&world)
        .run("main", vec![])
        .unwrap()
        .to_string();
    let jit = native::jit(&world, "main").unwrap().to_string();
    assert_eq!(evaluated, jit, "evaluator and native JIT agree");
    evaluated
}

#[test]
fn explicit_receiver_modes_use_the_actual_method_modes() {
    assert_eq!(
        both(
            "linear struct Ticket { n: u64 }
impl Ticket {
    fn bump(inout self, n: u64) { self.n = self.n +% n; }
    fn finish(sink self) -> u64 { let Ticket { n } = self; n }
}
fn main() -> u64 {
    let mut ticket = Ticket { n: 38 };
    let mut values = ChunkSeq[u64]::new();
    (inout values).push(3);
    let r#sink: u64 = 0;
    (inout ticket).bump((in values).len() +% (r#sink | 3));
    (sink ticket).finish()
}",
        ),
        "42",
    );
    for source in [
        "copy struct Point { n: u64 }
impl Point { fn read(in self) -> u64 { self.n } }
fn main() -> u64 { let p = Point { n: 4 }; (sink p).read() }",
        "fn main() -> u64 { let mut xs = ChunkSeq[u64]::new(); (in xs).push(4); xs.len() }",
    ] {
        let parsed = parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = check::check(&parsed.module);
        assert!(
            checked.diagnostics.iter().any(|d| d.code == "E0308"),
            "{:?}",
            checked.diagnostics,
        );
    }
}

#[test]
fn mutable_element_view_uses_its_effective_receiver_mode() {
    let source = r#"fn main() -> u64 {
    let mut xs = ChunkSeq[u64]::new();
    xs.push(41);
    match (inout xs).try_get_mut(0) {
        Some(n) => { n = n +% 1; },
        None => {},
    }
    xs.try_get(0).unwrap_or(0)
}"#;
    assert_eq!(both(source), "42");
    let parsed = parser::parse(&source.replace("(inout xs)", "(in xs)"));
    let checked = check::check(&parsed.module);
    assert!(
        checked.diagnostics.iter().any(|d| d.code == "E0308"),
        "{:?}",
        checked.diagnostics,
    );
}

/// The lane's repros: each was E0002 ("found the keyword ..., which cannot
/// be a name").
#[test]
fn lane_repros() {
    assert_eq!(
        both("fn effect() {}\nfn main() -> u64 { effect(); 1 }"),
        "1"
    );
    assert_eq!(
        both("fn handle(x: u64) -> u64 { x }\nfn main() -> u64 { handle(2) }"),
        "2"
    );
    assert_eq!(both("fn main() -> u64 { let effect = 1; effect }"), "1");
    assert_eq!(
        both(
            "struct S { r#sink: u64, r#inout: u8 }
fn main() -> u64 { let s = S { r#sink: 3, r#inout: 4 }; wrapping_add(s.r#sink, widen_u64(s.r#inout)) }"
        ),
        "7"
    );
}

#[test]
fn pass_words_as_parameter_names_and_modes() {
    assert_eq!(
        both(
            "struct Box2 { v: u64 }
fn take(sink r#sink: Box2) -> u64 { r#sink.v }
fn bump(inout r#inout: u64) { r#inout = wrapping_add(r#inout, 1); }
fn pair(r#sink: u64, r#inout: u64) -> u64 { wrapping_add(r#sink, r#inout) }
fn main() -> u64 {
    let mut r#sink: u64 = 10;
    bump(inout r#sink);
    let r#inout = pair(r#sink, 20);
    let b = Box2 { v: 9 };
    wrapping_add(r#inout, take(sink b))
}"
        ),
        "40"
    );
}

/// Escaped names work as arguments, fields and function names.
#[test]
fn pass_words_as_argument_values() {
    assert_eq!(
        both(
            "copy struct P { r#sink: u64 }
fn id(x: u64) -> u64 { x }
fn r#sink(x: u64) -> u64 { wrapping_add(x, 100) }
fn main() -> u64 {
    let r#inout: u64 = 1;
    let p = P { r#sink: 2 };
    let a = id(r#inout);
    let b = id(p.r#sink);
    let c = id(wrapping_add(r#inout, 3));
    let d = id(r#sink(4));
    wrapping_add(wrapping_add(a, b), wrapping_add(c, d))
}"
        ),
        "111"
    );
    assert_eq!(
        both(
            "fn id(x: u64) -> u64 { x }
fn main() -> u64 { let r#sink: u64 = 5; id(r#sink - 1) }"
        ),
        "4"
    );
}

/// A sink parameter accepts both closure forms.
#[test]
fn pass_words_before_closures_are_modes() {
    assert_eq!(
        both(
            "fn call(sink f: fn() -> u64) -> u64 { f() }
fn apply(sink f: fn(u64) -> u64) -> u64 { f(2) }
fn main() -> u64 { wrapping_add(call(sink || 40), apply(sink |x: u64| x)) }"
        ),
        "42"
    );
    // A value named `sink` is or-ed in parentheses.
    assert_eq!(
        both(
            "fn id(x: u64) -> u64 { x }\nfn main() -> u64 { let r#sink: u64 = 40; id((r#sink) | 2) }"
        ),
        "42"
    );
}

#[test]
fn pass_markers_accept_grouped_and_prefix_operands() {
    assert_eq!(
        both(
            "fn pair(sink p: (i64, i64)) -> i64 { let (a, b) = p; a +% b }
fn array(sink a: [i64; 2]) -> i64 { a[0] +% a[1] }
fn scalar(sink n: i64) -> i64 { n }
fn main() -> i64 { pair(sink (18, 2)) +% array(sink [3, 20]) +% scalar(sink -1) }"
        ),
        "42"
    );
    for word in ["sink", "inout", "out", "in"] {
        let source = format!("fn invalid({word}: u64) {{}}");
        let parsed = parser::parse(&source);
        assert!(!parsed.diagnostics.is_empty(), "{source}");
    }
}

#[test]
fn handle_as_a_name_and_handle_expressions() {
    assert_eq!(
        both(
            "linear effect Ask { fn ask() -> u64; }
fn handle(x: u64) -> u64 { wrapping_add(x, 1) }
fn asks() -> u64 eff [Ask] { Ask::ask() }
fn main() -> u64 {
    let handle_n = handle(1);
    let handle = handle_n;
    let a = handle Ask in { asks() } with { return x => x, ask(k) => k(10), };
    let b = handle l: Ask in { asks() } with { return x => x, ask(k) => k(20), };
    wrapping_add(wrapping_add(a, b), handle)
}"
        ),
        "32"
    );
}

#[test]
fn effect_as_field_method_and_pattern() {
    assert_eq!(
        both(
            "copy struct Row { effect: u64, handle: u64 }
impl Row { fn effect(in self) -> u64 { self.effect } }
fn main() -> u64 {
    let row = Row { effect: 40, handle: 2 };
    let Row { effect, handle } = row;
    let m = match effect { effect => effect };
    wrapping_add(wrapping_sub(row.effect(), m), wrapping_add(effect, handle))
}"
        ),
        "42"
    );
}

#[test]
fn for_patterns_and_paths() {
    assert_eq!(
        both(
            "copy struct Row { n: u64 }
impl Row { fn handle(n: u64) -> Row { Row { n } } }
fn main() -> u64 {
    let mut total: u64 = 0;
    for r#sink in 0..4 { total = wrapping_add(total, r#sink); }
    for effect in 0..2 { total = wrapping_add(total, effect); }
    wrapping_add(total, Row::handle(35).n)
}"
        ),
        "42"
    );
}

/// `effect` still declares effects, and keywords that stay reserved keep
/// their message.
#[test]
fn keywords_still_work_and_reserved_words_stay_errors() {
    assert!(
        parser::parse("effect E { fn e() -> u64; }")
            .diagnostics
            .is_empty()
    );
    assert!(
        parser::parse("linear effect E { fn e() -> u64; }")
            .diagnostics
            .is_empty()
    );
    // `copy` and `affine` are contextual names since SH5 lane 4 (#1327,
    // tests/sh5_parser_gaps.rs).
    for word in ["in", "match", "struct"] {
        let p = parser::parse(&format!("fn {word}() -> u64 {{ 1 }}"));
        assert!(
            p.diagnostics
                .iter()
                .any(|d| d.message.contains("which cannot be a name")),
            "{word}: {:?}",
            p.diagnostics
        );
    }
}

/// The fixture the front end v2 and AST differentials parse also checks and
/// runs.
#[test]
fn the_differential_fixture_runs() {
    let source = include_str!("fixtures/contextual_names.ves");
    let world = accepted(source);
    let evaluated = Runtime::new(&world)
        .run("main", vec![])
        .unwrap()
        .to_string();
    assert_eq!(evaluated, native::jit(&world, "main").unwrap().to_string());
    assert_eq!(evaluated, "17");
}
