//! Differential tests for the `wasm32-wasip2` backend: every supported
//! program gives the same result on the evaluator and as a component under
//! Wasmtime 50; unsupported constructs give typed errors.
use std::collections::BTreeMap;
use vesper::{
    ast::Type,
    check::{self, World},
    parser,
    runtime::Runtime,
    wasm_backend::{
        self, ENTRY_INTERFACE, EffectLowering, HandlerMode, Unsupported, WasmArtifact, WasmError,
        WasmOptions, WasmWorld,
    },
};
use wasmtime::{
    Config, Engine, Store,
    component::{Component, Linker, Val},
};

fn world(source: &str) -> World {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    c.world
}

fn evaluate(world: &World) -> Result<String, String> {
    let mut r = Runtime::new(world);
    r.fuel = 10_000_000;
    r.run("main", vec![]).map(|v| v.to_string())
}

/// Whether this host's Wasmtime executes WasmFX stack switching.
fn stack_switching_host() -> bool {
    matches!(
        vesper_nexus::wasmfx::probe(),
        vesper_nexus::wasmfx::WasmFxSupport::Exercised { .. }
    )
}

fn engine(stack_switching: bool) -> Engine {
    let mut c = Config::new();
    c.wasm_component_model(true);
    c.consume_fuel(true);
    if stack_switching {
        c.wasm_function_references(true);
        c.wasm_exceptions(true);
        c.wasm_stack_switching(true);
    }
    Engine::new(&c).expect("engine")
}

/// Render a component value the way the evaluator displays the Vesper value.
fn render(world: &World, ty: &Type, v: &Val) -> String {
    let ty = vesper::numeric::default_type(ty);
    match (v, &ty) {
        (Val::S8(x), _) => x.to_string(),
        (Val::S16(x), _) => x.to_string(),
        (Val::S32(x), _) => x.to_string(),
        (Val::S64(x), _) => x.to_string(),
        (Val::U64(x), _) => x.to_string(),
        (Val::U32(x), _) => x.to_string(),
        (Val::U16(x), _) => x.to_string(),
        (Val::U8(x), _) => x.to_string(),
        (Val::Bool(x), _) => x.to_string(),
        (Val::Float64(x), _) => x.to_string(),
        (Val::String(x), _) => format!("{x:?}"),
        (Val::Tuple(vs), Type::Tuple(ts)) => format!(
            "({})",
            vs.iter()
                .zip(ts)
                .map(|(v, t)| render(world, t, v))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        (_, Type::Named(n, args)) => {
            let adt = &world.adts[n];
            let vars: BTreeMap<String, Type> = adt
                .generics
                .iter()
                .zip(args)
                .map(|(g, t)| (g.name.clone(), t.clone()))
                .collect();
            let (variant, payload) = match v {
                Val::Record(_) => (&adt.variants[0], Some(v.clone())),
                Val::Variant(case, payload) => (
                    adt.variants
                        .iter()
                        .find(|var| wasm_backend_ident(&var.name) == *case)
                        .expect("case"),
                    payload.as_deref().cloned(),
                ),
                other => panic!("unexpected {other:?} for {ty}"),
            };
            let fields: Vec<(String, Type)> = variant
                .fields
                .iter()
                .map(|f| (f.name.clone(), vesper::ast::substitute(&f.ty, &vars)))
                .collect();
            let values: Vec<Val> = match (payload, fields.len()) {
                (None, _) => vec![],
                (Some(Val::Record(fs)), _) => fs.into_iter().map(|(_, v)| v).collect(),
                (Some(Val::Tuple(vs)), n) if n > 1 => vs,
                (Some(v), _) => vec![v],
            };
            let constructor = &variant.name;
            if fields.is_empty() {
                return constructor.clone();
            }
            let rendered: BTreeMap<String, String> = fields
                .iter()
                .zip(&values)
                .map(|((n, t), v)| (n.clone(), render(world, t, v)))
                .collect();
            if fields.iter().all(|(n, _)| n.parse::<usize>().is_ok()) {
                let mut pairs: Vec<_> = rendered.into_iter().collect();
                pairs.sort_by_key(|(k, _)| k.parse::<usize>().unwrap());
                format!(
                    "{constructor}({})",
                    pairs
                        .into_iter()
                        .map(|(_, v)| v)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            } else {
                format!(
                    "{constructor} {{ {} }}",
                    rendered
                        .iter()
                        .map(|(k, v)| format!("{k}: {v}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        }
        (other, _) => panic!("unexpected {other:?} for {ty}"),
    }
}

/// The WIT spelling of a variant name (mirrors the backend's mangling for
/// the identifiers used in these tests).
fn wasm_backend_ident(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn run(world: &World, art: &WasmArtifact) -> Result<String, String> {
    run_with_fuel(world, art, 100_000_000)
}

fn run_with_fuel(world: &World, art: &WasmArtifact, fuel: u64) -> Result<String, String> {
    let engine = engine(art.stack_switching);
    let component = Component::new(&engine, &art.component).map_err(|e| format!("{e:?}"))?;
    let linker = Linker::<()>::new(&engine);
    let mut store = Store::new(&engine, ());
    store.set_fuel(fuel).unwrap();
    let instance = linker
        .instantiate(&mut store, &component)
        .map_err(|e| format!("{e:?}"))?;
    let iface = instance
        .get_export_index(&mut store, None, ENTRY_INTERFACE)
        .expect("entry interface");
    let main = instance
        .get_export_index(&mut store, Some(&iface), "main")
        .expect("main export");
    let func = instance.get_func(&mut store, main).expect("main func");
    let unit = art.result == Type::unit() || art.result.name() == "Unit";
    let mut results = if unit { vec![] } else { vec![Val::Bool(false)] };
    func.call(&mut store, &[], &mut results)
        .map_err(|e| format!("trap: {e:?}"))?;
    Ok(match results.first() {
        None => "()".into(),
        Some(v) => render(world, &art.result, v),
    })
}

fn compile(world: &World, options: &WasmOptions) -> Result<WasmArtifact, WasmError> {
    wasm_backend::compile(world, "main", options)
}

/// Evaluator and Wasmtime agree, with and without the IR optimizer and in
/// both effect-lowering modes; returns the default artifact.
fn differential(source: &str) -> WasmArtifact {
    let w = world(source);
    let expected = evaluate(&w).expect("evaluator");
    for effects in [EffectLowering::StackSwitching, EffectLowering::Portable] {
        for optimize in [false, true] {
            let art = compile(
                &w,
                &WasmOptions {
                    optimize,
                    effects,
                    ..WasmOptions::default()
                },
            )
            .unwrap_or_else(|e| panic!("compile ({effects:?}, {source}): {e}"));
            assert!(art.component.starts_with(b"\0asm"));
            if effects == EffectLowering::Portable {
                assert!(
                    !art.stack_switching,
                    "portable output uses WasmFX: {source}"
                );
            }
            if art.stack_switching && !stack_switching_host() {
                eprintln!("stack switching unavailable on this host; compiled only: {source}");
                continue;
            }
            let got = run(&w, &art)
                .unwrap_or_else(|e| panic!("run ({effects:?}, {source}): {e}\n{}", art.wit));
            assert_eq!(got, expected, "{effects:?}: {source}\n{}", art.wit);
        }
    }
    compile(&w, &WasmOptions::default()).unwrap()
}

fn unsupported(source: &str, construct: Unsupported) {
    let w = world(source);
    match compile(&w, &WasmOptions::default()) {
        Err(WasmError::Unsupported { construct: c, .. }) => assert_eq!(c, construct, "{source}"),
        other => panic!("expected unsupported {construct:?} for {source}, got {other:?}"),
    }
}

#[test]
fn script_fallback_runs_only_for_unsupported_constructs() {
    use vesper::codegen_swap::{CodegenHooks, WasmHook, with_hooks};

    let fallback: WasmHook = |_, entry, options| {
        assert_eq!(options.effects, EffectLowering::Portable);
        Some(wasm_backend::compile(
            &world("fn main() -> i64 { 6 }"),
            entry,
            options,
        ))
    };
    let hooks = CodegenHooks {
        script_wasm_fallback: Some(fallback),
        ..Default::default()
    };
    let supported = world("fn main() -> i64 { 42 }");
    let view = world(
        r#"fn size(in path: OsStrView) -> i64 { wrapping_i64(path.len()) }
           fn main() -> i64 { size(in "hé") }"#,
    );
    with_hooks(hooks, || {
        let artifact = wasm_backend::compile_script(&supported, "main").unwrap();
        assert_eq!(run(&supported, &artifact).unwrap(), "42");
        assert!(matches!(
            wasm_backend::compile_script(&supported, "missing"),
            Err(WasmError::Entry(_))
        ));
        assert!(matches!(
            compile(&view, &WasmOptions::default()),
            Err(WasmError::Unsupported { .. })
        ));
        let artifact = wasm_backend::compile_script(&view, "main").unwrap();
        assert_eq!(run(&view, &artifact).unwrap(), "6");
    });
}

// ---- scalars and checked arithmetic ---------------------------------------

#[test]
fn scalars() {
    differential("fn main() -> i64 { 2 + 3 * 4 }");
    differential("fn main() -> u64 { 18446744073709551615 }");
    differential("fn main() -> u8 { 255 }");
    differential("fn main() -> u32 { let x: u32 = 7; x * 3 }");
    differential("fn main() -> bool { 3 < 4 }");
    differential("fn main() -> f64 { 1e3 + 2.5e-1 }");
    differential("fn main() -> f64 { 0.0 / 0.0 }");
    differential("fn main() -> f64 { -(1.5 * 2.0) }");
    differential("fn main() -> Unit { }");
    differential("fn main() -> bool { false && (1 / 0 == 0) }");
    differential("fn main() -> i64 { let mut x = 1; if true { x += 41; } else { x -= 1; }; x }");
    differential("fn main() -> i64 { let x = 42; { let x = 2; x }; x }");
}

const FAIL_PRELUDE: &str = "fn main() -> i64 { handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { BODY } with { return v => v, raise(e, k) => match e { RuntimeError::DivisionByZero => -2, RuntimeError::IndexOutOfBounds => -3, }, } } with { return v => v, raise(e, k) => -1, } }";

fn arith(body: &str) {
    differential(&FAIL_PRELUDE.replace("BODY", body));
}

#[test]
fn checked_arithmetic_matches_the_evaluator() {
    let cases = [
        "let a: i64 = 9223372036854775807; a + 1",
        "let a: i64 = -9223372036854775808; a - 1",
        "let a: i64 = -9223372036854775808; a / -1",
        "let a: i64 = -9223372036854775808; a % -1",
        "let a: i64 = -9223372036854775808; -a",
        "let a: i64 = -1; let b: i64 = -9223372036854775808; a * b",
        "let a: i64 = 3037000500; a * a",
        "let a: i64 = 3037000499; a * a",
        "let a: i64 = -7; a / 2",
        "let a: i64 = -7; a % 2",
        "let a: i64 = 5; a / 0",
        "let a: i64 = 5; a % 0",
        "let a: i64 = 9223372036854775807; wrapping_add(a, 1)",
        "let a: i64 = -9223372036854775808; wrapping_sub(a, 1)",
        "let a: i64 = 4611686018427387904; wrapping_mul(a, 4)",
        "let a: i64 = -8; let n: u8 = 65; a >>% n",
        "let a: u32 = 2147483648; let n: i64 = 4294967297; (a >>% n) as| i64",
        "let a: u32 = 3; let n: i64 = -1; (a <<% n) as| i64",
        "let a: i64 = -9223372036854775808; a *| -1",
        "let x: i64 = -1; if x as| u8 == 0 { 1 } else { 0 }",
        "let x: u64 = 18446744073709551615; x as| i64",
        "let x: f64 = 0.0 / 0.0; x as| i64",
        "let x: f64 = 340.5; if x as| u8 == 255 { 1 } else { 0 }",
        "let a: u8 = 0; if a -| 4 == 0 { 1 } else { 0 }",
        "let a: u32 = 4294967295; if a +| 1 == a { 1 } else { 0 }",
        "let a: u8 = 129; let n: i64 = -7; if a <<% n == 2 { 1 } else { 0 }",
        "let x: u8 = 200; let y: u8 = 100; let z = x + y; 0",
        "let x: u8 = 200; let y: u8 = 100; if wrapping_add(x, y) == 44 { 1 } else { 0 }",
        "let x: u8 = 3; let y: u8 = 4; let z = x - y; 0",
        "let x: u8 = 16; let y: u8 = 16; let z = x * y; 0",
        "let x: u32 = 4294967295; let z = x + 1; 0",
        "let x: u32 = 4294967295; wrapping_add(x, 2) as| i64",
        "let x: u32 = 0; wrapping_sub(x, 1) as| i64",
        "let x: u32 = 65536; if wrapping_mul(x, x) == 0 { 1 } else { 0 }",
        "let x: u64 = 18446744073709551615; let z = x + 1; 0",
        "let x: u64 = 4294967296; let z = x * x; 0",
        "let x: u64 = 4294967295; let z = x * x; 1",
        "let x: u64 = 0; let z = x - 1; 0",
        "let x: u64 = 0; let z = -x; 1",
        "let x: u64 = 1; let z = -x; 0",
        "let x: u64 = 7; let y: u64 = 0; let z = x / y; 0",
        "let x: u64 = 18446744073709551615; if x > 1 { 1 } else { 0 }",
        "let mut a: i64 = 10; a -= 20; a *= 3; a",
        "let mut a: i64 = 9223372036854775807; a += 1; a",
    ];
    for c in cases {
        arith(c);
    }
}

#[test]
fn failure_selects_its_own_instance() {
    differential(include_str!("../examples/checked_math.ves"));
    differential(include_str!("../examples/fail.ves"));
    differential(
        "fn divide(b: i64) -> i64 eff [Fail[RuntimeError]] { 84 / b } fn main() -> i64 { handle Fail[RuntimeError] in { divide(0) } with { return x => x, raise(e, k) => match e { RuntimeError::DivisionByZero => 42, RuntimeError::IndexOutOfBounds => 0, }, } }",
    );
    differential(
        "fn index(i: i64) -> i64 eff [Fail[RuntimeError]] { let xs = (10, 20); xs[i] } fn main() -> i64 { handle Fail[RuntimeError] in { index(-1) } with { return x => x, raise(e, k) => match e { RuntimeError::IndexOutOfBounds => 42, RuntimeError::DivisionByZero => 0, }, } }",
    );
    differential(
        "fn rem(b: u64) -> u64 eff [Fail[RuntimeError]] { let mut a: u64 = 84; a %= b; a } fn main() -> u64 { handle Fail[RuntimeError] in { rem(0) } with { return x => x, raise(e, k) => 42, } }",
    );
    differential(
        "fn main() -> u8 { handle Fail[i64] in { let x: Result[u8, i64] = Ok(42); x? } with { return x => x, raise(e, k) => 0, } }",
    );
    differential(
        "fn main() -> i64 { handle Fail[i64] in { let x: Result[u8, i64] = Err(7); let y = x?; 1 } with { return x => x, raise(e, k) => e, } }",
    );
    differential("fn main() -> i64 { let xs = (20, 42, 3); let index = 1; xs[index] }");
}

#[test]
fn result_try_returns_from_a_pure_function() {
    differential(
        "fn next(sink r: Result[u64, u64]) -> Result[bool, u64] {
             let value = r?;
             Ok(value == 17)
         }
         fn main() -> u64 {
             let ok = match next(Ok(17)) { Ok(true) => 17, _ => 0 };
             let err = match next(Err(25)) { Err(e) => e, _ => 0 };
             wrapping_add(ok, err)
         }",
    );
}

#[test]
fn option_fallbacks_are_lazy_in_wasm() {
    differential(
        "fn required(x: Option[u64]) -> Result[u64, u64] { Result::Ok(x !? 25) }
         fn main() -> u64 {
             let ok = match required(Option::Some(17)) { Result::Ok(v) => v, _ => 0 };
             let err = match required(Option::None) { Result::Err(e) => e, _ => 0 };
             wrapping_add(ok, Option::None ?? err)
         }",
    );
}

#[test]
fn let_else_returns_when_the_pattern_does_not_match() {
    differential(
        "fn get(x: Option[u64]) -> u64 {
             let Some(value) = x else { return 7; };
             value
         }
         fn main() -> u64 { wrapping_add(get(Some(13)), get(None)) }",
    );
}

// ---- aggregates ----------------------------------------------------------

#[test]
fn constant_enum_tables_keep_nested_value_copies() {
    differential(
        "
copy struct Pair { first: i64, second: i64 }
copy enum Cell { Empty, Full(Pair) }
const VALUE: Cell = Cell::Full(Pair { first: 41, second: 1 });
const EMPTY: Cell = Cell::Empty;
fn main() -> i64 {
    let changed = match VALUE {
        Cell::Full(pair) => {
            let mut local = pair;
            local.first = 0;
            local.first
        },
        Cell::Empty => 1,
    };
    match (VALUE, EMPTY) {
        (Cell::Full(pair), Cell::Empty) => pair.first +% pair.second +% changed,
        _ => 0,
    }
}
",
    );
}

#[test]
fn aggregates() {
    differential("copy struct Pair { x: i64, y: i64 } fn main() -> Pair { Pair { y: 2, x: 1 } }");
    differential(
        "copy struct Pair { x: i64, y: i64 } fn main() -> i64 { let a = Pair { x: 1, y: 2 }; let mut b = a; b.x = 42; a.x }",
    );
    differential(
        "copy struct Pair { x: i64, y: i64 } fn sum(in p: Pair) -> i64 { wrapping_add(p.x, p.y) } fn main() -> i64 { let p = Pair { x: 20, y: 22 }; sum(in p) }",
    );
    differential(
        "fn make(x: i64) -> Option[i64] { if x > 0 { Some(x) } else { None } } fn main() -> i64 { match make(42) { Some(v) => v, None => 0, } }",
    );
    differential("fn main() -> Option[u8] { Some(255) }");
    differential("fn main() -> Option[u8] { None }");
    differential(
        "fn main() -> i64 { let x = Some(Some(true)); match x { Some(Some(true)) => 42, Some(Some(false)) => 0, Some(None) => 1, None => 2, } }",
    );
    differential(
        "copy struct Pair { x: i64, y: i64 } fn id[T](sink value: T) -> T { value } fn main() -> Pair { id[Pair](Pair { x: 1, y: 2 }) }",
    );
    differential("fn id[T](sink value: T) -> T { value } fn main() -> f64 { id[f64](42.0) }");
    differential(
        "copy struct Box[T] { value: T } fn wrap[T](sink x: T) -> Box[T] { Box { value: x } } fn main() -> Box[u64] { wrap[u64](42) }",
    );
    differential("fn main() -> (i64, bool) { (42, true) }");
    differential("fn main() -> i64 { let (x, y) = (20, 22); wrapping_add(x, y) }");
    differential("fn main() -> i64 { match -1 { -1 => 42, _ => 0, } }");
    differential("fn main() -> i64 { match 2 { 0 => 1, 1 => 2, _ => 42, } }");
    differential(include_str!("../examples/transaction.ves"));
    differential(include_str!("../examples/projections.ves"));
    differential(
        "copy struct Inner { a: i64, b: i64 } copy struct Outer { inner: Inner, c: u8 } fn main() -> Outer { let mut o = Outer { inner: Inner { a: 1, b: 2 }, c: 3 }; let mut p = o; p.inner.b = 40; o.inner.a = wrapping_add(p.inner.b, 2); o }",
    );
    differential(
        "copy enum Shape { Dot, Circle(i64), Rect { w: i64, h: i64 } } fn area(s: Shape) -> i64 { match s { Shape::Dot => 0, Shape::Circle(r) => wrapping_mul(3, wrapping_mul(r, r)), Shape::Rect { w, h } => wrapping_mul(w, h), } } fn main() -> (i64, i64, i64) { (area(Shape::Dot), area(Shape::Circle(2)), area(Shape::Rect { w: 6, h: 7 })) }",
    );
    differential(
        "copy enum Shape { Dot, Circle(i64), Rect { w: i64, h: i64 } } fn main() -> Shape { Shape::Rect { w: 6, h: 7 } }",
    );
    differential("fn main() -> Result[u32, bool] { Err(true) }");
    differential("fn main() -> (u8, (u32, f64), bool) { (1, (2, 3.5), false) }");
}

#[test]
fn structural_equality() {
    differential("fn main() -> bool { () == {} }");
    differential(
        "copy struct Pair { x: f64, y: i64 } fn main() -> (bool, bool) { let a = Pair { x: 1.0, y: 2 }; let b = Pair { x: 1.0, y: 3 }; (a == b, a != b) }",
    );
    differential(
        "fn main() -> (bool, bool, bool) { let a: Option[i64] = Some(1); let b: Option[i64] = None; (a == a, a == b, b == None) }",
    );
    differential("fn main() -> bool { (1, true) == (1, true) }");
    differential(
        r#"fn select(word: String) -> i64 {
              match word { "é" => 42, _ => 0, }
           }
           fn main() -> (i64, i64, bool, bool) {
              let a: Option[(String, f64)] = Some(("é", -0.0));
              let b: Option[(String, f64)] = Some(("é", 0.0));
              let c: Option[(String, f64)] = Some(("è", 0.0));
              let d: Option[(String, f64)] = Some(("é", 0.0));
              (select("é"), select("è"), a == b, d != c)
           }"#,
    );
}

// ---- calls, mutation, loops ----------------------------------------------

#[test]
fn calls_and_mutation() {
    // Every predecessor of the join is a tail call.
    differential(
        "fn a() -> i64 { 1 } fn b() -> i64 { 2 } fn main() -> i64 { if true { a() } else { b() } }",
    );
    differential(
        "fn inc(inout x: i64) { x = wrapping_add(x, 1); } fn main() -> i64 { let mut x = 41; inc(inout x); x }",
    );
    differential(
        "fn inc(inout x: i64) { x = wrapping_add(x, 1); } fn twice(inout x: i64) { inc(inout x); inc(inout x); } fn main() -> i64 { let mut x = 40; twice(inout x); x }",
    );
    differential(
        "copy struct P { x: i64, y: i64 } fn bump(inout p: P) { p.x = wrapping_add(p.x, 1); } fn main() -> P { let mut p = P { x: 1, y: 2 }; bump(inout p); bump(inout p); p }",
    );
    differential(
        "copy struct P { x: i64, y: i64 } fn inc(inout x: i64) { x = wrapping_add(x, 1); } fn main() -> P { let mut p = P { x: 1, y: 2 }; inc(inout p.y); p }",
    );
    differential("fn double(x: f64) -> f64 { x * 2.0 } fn main() -> f64 { double(21.0) }");
    differential("fn id[T](sink x: T) -> T { x } fn main() -> i64 { id[i64](42) }");
}

#[test]
fn recursion_and_loops() {
    differential(
        "fn fib(n: i64) -> i64 { if n < 2 { n } else { wrapping_add(fib(wrapping_sub(n, 1)), fib(wrapping_sub(n, 2))) } } fn main() -> i64 { fib(20) }",
    );
    // A tail-recursive loop deeper than any native stack: `return_call`.
    differential(
        "fn count(n: u64, acc: u64) -> u64 { if n == 0 { acc } else { count(wrapping_sub(n, 1), wrapping_add(acc, n)) } } fn main() -> u64 { count(10000, 0) }",
    );
    differential(
        "fn even(n: u64) -> bool { if n == 0 { true } else { odd(wrapping_sub(n, 1)) } } fn odd(n: u64) -> bool { if n == 0 { false } else { even(wrapping_sub(n, 1)) } } fn main() -> bool { even(100001) }",
    );
    // A loop whose checked accumulator overflows part-way.
    differential(
        "fn go(n: i64, acc: i64) -> i64 eff [Fail[ArithOverflow]] { if n == 0 { acc } else { go(n - 1, acc * 3) } } fn main() -> i64 { handle Fail[ArithOverflow] in { go(100, 1) } with { return v => v, raise(e, k) => -1, } }",
    );
}

#[test]
fn generators_resume_in_wasm_loops() {
    differential(
        r#"
gen fn items(end: u64) -> u64 {
    let mut i: u64 = 0;
    while i < end {
        i = wrapping_add(i, 1);
        if i == 2 { continue; }
        yield i;
    }
}
fn main() -> u64 {
    let mut items = items(4);
    let mut sum: u64 = 0;
    for item in inout items {
        sum = wrapping_add(sum, item);
        break;
    }
    for item in items {
        sum = wrapping_add(sum, item);
    }
    sum
}
"#,
    );
    differential(
        r#"
linear struct Ticket { amount: u64 }
linear gen fn child() -> Ticket {
    yield Ticket { amount: 20 };
    yield Ticket { amount: 22 };
}
linear gen fn parent() -> Ticket {
    yield from child();
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for ticket in parent() {
        let Ticket { amount } = ticket;
        total = wrapping_add(total, amount);
    }
    total
}
"#,
    );
}

#[test]
fn generators_resume_over_owned_sequences() {
    differential(
        r#"
copy struct Item { amount: u64 }
fn values() -> ChunkSeq[Item] {
    let mut seq = ChunkSeq::with_capacity[Item](1);
    seq.push(Item { amount: 20 });
    let mut separate = ChunkSeq::new[u8]();
    let marker: u8 = 251;
    separate.push(marker);
    seq.reserve(4);
    let second = match (separate.len(), separate.try_get(0), separate.try_get(18446744073709551615)) {
        (1, Option::Some(251), Option::None) => 22,
        _ => 0,
    };
    seq.push(Item { amount: second });
    seq
}
gen fn items() -> u64 {
    for item in values() { yield item.amount; }
}
fn main() -> u64 {
    let mut total: u64 = 0;
    let mut cursor = items();
    for value in inout cursor { total = wrapping_add(total, value); break; }
    for value in cursor { total = wrapping_add(total, value); }
    total
}
"#,
    );
}

#[test]
fn tail_calls_do_not_grow_the_stack() {
    let w = world(
        "fn count(n: u64, acc: u64) -> u64 { if n == 0 { acc } else { count(wrapping_sub(n, 1), wrapping_add(acc, n)) } } fn main() -> u64 { count(10000000, 0) }",
    );
    let art = compile(&w, &WasmOptions::default()).unwrap();
    assert_eq!(
        run_with_fuel(&w, &art, 2_000_000_000).unwrap(),
        (10_000_000u64 * 10_000_001 / 2).to_string()
    );
}

#[test]
fn deep_non_tail_recursion_traps_instead_of_corrupting() {
    let w = world(
        "fn depth(n: u64) -> u64 { if n == 0 { 0 } else { wrapping_add(depth(wrapping_sub(n, 1)), 1) } } fn main() -> u64 { depth(100000000) }",
    );
    let art = compile(&w, &WasmOptions::default()).unwrap();
    let e = run(&w, &art).unwrap_err();
    assert!(e.contains("trap"), "{e}");
}

// ---- effects ---------------------------------------------------------------

#[test]
fn call_polls_require_a_reachable_aborting_handler() {
    use wasm_encoder::{BlockType, Encode, Instruction};

    // The heap global is declared first, followed by the cell stack's
    // pointer and limit, then the abort frame.
    const ABORT_GLOBAL: u32 = 3;
    let mut poll = Vec::new();
    for inst in [
        Instruction::GlobalGet(ABORT_GLOBAL),
        Instruction::If(BlockType::Empty),
        Instruction::I64Const(0),
        Instruction::Return,
        Instruction::End,
    ] {
        inst.encode(&mut poll);
    }
    let pure = "fn next(x: i64) -> i64 { wrapping_add(x, 1) }
                fn main() -> i64 { wrapping_add(next(20), next(20)) }";
    let aborting = "effect Stop { fn stop() -> Never; }
                    fn stop() -> i64 eff [Stop] { Stop::stop(); 0 }
                    fn main() -> i64 {
                        handle Stop in { wrapping_add(stop(), 99) }
                        with { return x => x, stop(k) => 42, }
                    }";
    let mixed = "effect Stop { fn stop() -> Never; }
                 fn stop() -> i64 eff [Stop] { Stop::stop(); 0 }
                 fn leaf() -> i64 { 99 }
                 fn relay() -> i64 { let value = leaf(); value }
                 fn main() -> i64 {
                     handle Stop in { wrapping_add(relay(), stop()) }
                     with { return x => x, stop(k) => 42, }
                 }";
    let relay_abort = "effect Stop { fn stop() -> Never; }
                       fn stop() -> i64 eff [Stop] { Stop::stop(); 0 }
                       fn relay() -> i64 eff [Stop] {
                           let (value, _) = (stop(), 99); value
                       }
                       fn main() -> i64 {
                           handle Stop in { wrapping_add(relay(), 99) }
                           with { return x => x, stop(k) => 42, }
                       }";
    let polls = |source: &str| {
        let w = world(source);
        let artifact = compile(
            &w,
            &WasmOptions {
                optimize: false,
                ..WasmOptions::default()
            },
        )
        .unwrap();
        assert_eq!(run(&w, &artifact).unwrap(), "42");
        artifact
            .core
            .windows(poll.len())
            .filter(|w| *w == poll)
            .count()
    };
    assert_eq!(polls(pure), 0);
    let aborting_polls = polls(aborting);
    assert!(aborting_polls > 0);
    assert_eq!(polls(mixed), aborting_polls);
    assert!(polls(relay_abort) > aborting_polls);
}

#[test]
fn tail_resumptive_and_aborting_handlers_are_portable() {
    let sources = [
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { wrapping_add(Ask::ask(), Ask::ask()) } with { return x => x, ask(k) => k(21), } }",
        "linear effect Ask { fn ask() -> i64; } fn ask_twice() -> i64 eff [Ask] { wrapping_add(Ask::ask(), Ask::ask()) } fn main() -> i64 { handle Ask in { ask_twice() } with { return x => x, ask(k) => k(21), } }",
        "linear effect Counter { fn next() -> i64; } fn main() -> i64 { handle Counter state s = 0 in { wrapping_add(Counter::next(), Counter::next()) } with { return (x, s) => wrapping_add(x, s), next(s, k) => k(s, wrapping_add(s, 1)), } }",
        include_str!("../examples/counter.ves"),
        "effect Stop { fn stop() -> Never; } fn main() -> i64 { handle Stop in { Stop::stop(); 99 } with { return x => x, stop(k) => 7, } }",
        "effect Stop { fn stop() -> Never; } fn main() -> f64 { handle Stop in { Stop::stop(); 99.0 } with { return x => x, stop(k) => 7.0, } }",
        "copy struct Receipt { id: u64 } effect Stop { fn stop() -> Never; } fn main() -> Receipt { handle Stop in { Stop::stop(); Receipt { id: 99 } } with { return x => x, stop(k) => Receipt { id: 42 }, } }",
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { let mut x = 1; let result = handle Ask in { x = 40; Ask::ask() } with { return value => wrapping_add(value, x), ask(k) => { x += 1; k(x) }, }; wrapping_add(x, result) }",
        "copy struct Config { x: i64 } linear effect Ask { fn ask() -> i64; } fn main() -> i64 { let mut config = Config { x: 1 }; let result = handle Ask in { config.x = 40; wrapping_add(Ask::ask(), Ask::ask()) } with { return value => wrapping_add(value, config.x), ask(k) => { config.x = wrapping_add(config.x, 1); k(config.x) }, }; wrapping_add(config.x, result) }",
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle outer: Ask in { handle inner: Ask in { wrapping_add(outer.ask(), inner.ask()) } with { return x => x, ask(k) => k(2), } } with { return x => x, ask(k) => k(40), } }",
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle outer: Ask in { handle inner: Ask in { inner.ask() } with { return x => x, ask(k) => k(wrapping_add(outer.ask(), 2)), } } with { return x => x, ask(k) => k(40), } }",
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { handle Ask in { Ask::ask() } with { return x => x, ask(k) => k(wrapping_add(Ask::ask(), 1)), } } with { return x => x, ask(k) => k(10), } }",
        "effect Choose { fn choose(sink n: i64) -> bool; } fn pick(n: i64) -> i64 eff [Choose] { if Choose::choose(n) { n } else { wrapping_mul(n, 10) } } fn main() -> i64 { handle Choose in { wrapping_add(pick(1), pick(2)) } with { return x => x, choose(n, k) => if n == 1 { k(true) } else { k(false) }, } }",
        // A clause raising through an outer Fail handler while the body has
        // its own inner Fail handler: the clause sees the outer one.
        "effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Fail[ArithOverflow] in { handle Ask in { handle Fail[ArithOverflow] in { Ask::ask() } with { return x => x, raise(e, k) => 1, } } with { return x => x, ask(k) => { let m: i64 = 9223372036854775807; k(m + 1) }, } } with { return x => x, raise(e, k) => 2, } }",
        // The return clause overflows into the outer handler.
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Fail[ArithOverflow] in { handle Ask in { Ask::ask() } with { return x => x + 9223372036854775807, ask(k) => k(1), } } with { return x => x, raise(e, k) => 5, } }",
    ];
    for s in sources {
        let w = world(s);
        let art = compile(
            &w,
            &WasmOptions {
                effects: EffectLowering::Portable,
                ..WasmOptions::default()
            },
        )
        .unwrap_or_else(|e| panic!("{s}: {e}"));
        assert!(!art.stack_switching, "{s}");
        assert_eq!(run(&w, &art).unwrap(), evaluate(&w).unwrap(), "{s}");
        differential(s);
    }
}

#[test]
fn general_one_shot_handlers_use_stack_switching() {
    let sources = [
        include_str!("../examples/resumptions.ves"),
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { wrapping_add(Ask::ask(), Ask::ask()) } with { return x => wrapping_mul(x, 10), ask(k) => { let v = k(1); wrapping_add(v, 100) }, } }",
        "linear effect Log { fn log(sink v: i64); } fn main() -> i64 { handle Log state total = 0 in { Log::log(1); Log::log(2); Log::log(3); 7 } with { return (x, total) => wrapping_add(wrapping_mul(total, 100), x), log(v, total, k) => { let r = k((), wrapping_add(total, v)); wrapping_add(r, 1000) }, } }",
        // Nested stack-switching handlers of different effects: the inner
        // runner forwards the outer effect.
        "linear effect A { fn a() -> i64; } linear effect B { fn b() -> i64; } fn main() -> i64 { handle A in { handle B in { wrapping_add(A::a(), B::b()) } with { return x => x, b(k) => { let r = k(2); wrapping_mul(r, 3) }, } } with { return x => x, a(k) => { let r = k(5); wrapping_add(r, 1) }, } }",
        // A Fail raised inside a suspended-and-resumed body.
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Fail[ArithOverflow] in { handle Ask in { let x: i64 = Ask::ask(); x + 9223372036854775807 } with { return x => x, ask(k) => { let r = k(1); wrapping_add(r, 1) }, } } with { return x => x, raise(e, k) => -9, } }",
    ];
    for s in sources {
        let art = differential(s);
        assert!(art.stack_switching, "{s}");
        assert!(
            art.handlers.iter().any(|h| h
                .clauses
                .iter()
                .any(|(_, m)| *m == HandlerMode::StackSwitching)),
            "{s}"
        );
        // Portable: the same clauses are split at the resumption.
        let w = world(s);
        let art = compile(
            &w,
            &WasmOptions {
                effects: EffectLowering::Portable,
                ..WasmOptions::default()
            },
        )
        .unwrap();
        assert!(!art.stack_switching, "{s}");
        assert!(
            art.handlers
                .iter()
                .any(|h| h.clauses.iter().any(|(_, m)| *m == HandlerMode::Cps)),
            "{s}"
        );
    }
}

/// Non-tail-resumptive one-shot clauses under the portable CPS split: the
/// suffix after `resume` runs once the body has produced the handler's
/// result, innermost first, and composes with aborts, state, nested
/// handlers and outer effects.
#[test]
fn cps_handlers_run_without_stack_switching() {
    let sources = [
        // Several pending suffixes fold in LIFO order through the return clause.
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { wrapping_add(Ask::ask(), wrapping_mul(Ask::ask(), 10)) } with { return x => wrapping_mul(x, 1000), ask(k) => { let v = k(1); wrapping_add(wrapping_mul(v, 2), 3) }, } }",
        // A clause that sometimes resumes and sometimes aborts.
        "effect Pick { fn pick(sink n: i64) -> i64; } fn main() -> i64 { handle Pick in { let a = Pick::pick(1); let b = Pick::pick(-1); wrapping_add(a, b) } with { return x => x, pick(n, k) => if n > 0 { let r = k(n); wrapping_mul(r, 7) } else { 100 }, } }",
        // Locals live across the resumption, including aggregates.
        "copy struct P { a: i64, b: i64 } linear effect Ask { fn ask(sink p: P) -> i64; } fn main() -> i64 { handle Ask in { wrapping_add(Ask::ask(P { a: 1, b: 2 }), Ask::ask(P { a: 30, b: 40 })) } with { return x => x, ask(p, k) => { let before = wrapping_mul(p.a, p.b); let r = k(p.a); let q = P { a: r, b: before }; wrapping_add(q.a, wrapping_mul(q.b, 1000)) }, } }",
        // Handler state through a CPS clause.
        "linear effect Log { fn log(sink v: i64); } fn main() -> i64 { handle Log state total = 0 in { Log::log(1); Log::log(2); Log::log(3); 7 } with { return (x, total) => wrapping_add(wrapping_mul(total, 100), x), log(v, total, k) => { let r = k((), wrapping_add(total, v)); wrapping_add(r, 1000) }, } }",
        // Suffixes perform an outer effect and raise into an outer Fail.
        "linear effect Ask { fn ask() -> i64; } linear effect Out { fn r#out(sink v: i64) -> i64; } fn main() -> i64 { handle Out in { handle Ask in { wrapping_add(Ask::ask(), 1) } with { return x => x, ask(k) => { let r = k(5); Out::r#out(r) }, } } with { return x => x, r#out(v, k) => k(wrapping_mul(v, 3)), } }",
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Fail[ArithOverflow] in { handle Ask in { Ask::ask() } with { return x => x, ask(k) => { let r = k(9223372036854775807); r + 1 }, } } with { return x => x, raise(e, k) => -5, } }",
        // The body aborts to an outer handler after a CPS clause resumed:
        // the inner handler's pending suffixes are dropped.
        "linear effect Ask { fn ask(sink n: i64) -> i64; } fn main() -> i64 { handle Fail[ArithOverflow] in { handle Ask in { wrapping_add(Ask::ask(1), Ask::ask(2) + 9223372036854775807) } with { return x => x, ask(n, k) => { let r = k(n); wrapping_add(r, 1000) }, } } with { return x => x, raise(e, k) => -7, } }",
        // Operations from deep inside calls, nested CPS handlers of two effects.
        include_str!("../examples/resumptions.ves"),
        "linear effect A { fn a() -> i64; } linear effect B { fn b() -> i64; } fn both() -> i64 eff [A, B] { wrapping_add(A::a(), B::b()) } fn main() -> i64 { handle A in { handle B in { wrapping_mul(both(), both()) } with { return x => x, b(k) => { let r = k(2); wrapping_mul(r, 3) }, } } with { return x => x, a(k) => { let r = k(5); wrapping_add(r, 1) }, } }",
        // A CPS clause inside a generic instance.
        "linear effect Ask { fn ask() -> i64; } fn twice[T: mod copy](sink x: T) -> (T, i64) { let n = handle Ask in { wrapping_add(Ask::ask(), Ask::ask()) } with { return v => v, ask(k) => { let r = k(4); wrapping_add(r, 1) }, }; (x, n) } fn main() -> ((bool, i64), (u8, i64)) { (twice(true), twice[u8](3)) }",
    ];
    for s in sources {
        let art = differential(s);
        let w = world(s);
        let portable = compile(
            &w,
            &WasmOptions {
                effects: EffectLowering::Portable,
                ..WasmOptions::default()
            },
        )
        .unwrap();
        assert!(
            portable
                .handlers
                .iter()
                .any(|h| h.clauses.iter().any(|(_, m)| *m == HandlerMode::Cps)),
            "{s}"
        );
        assert!(!portable.stack_switching && art.stack_switching, "{s}");
    }
}

#[test]
fn handler_modes_are_reported() {
    let art = differential(include_str!("../examples/counter.ves"));
    let modes: Vec<_> = art
        .handlers
        .iter()
        .flat_map(|h| {
            h.clauses
                .iter()
                .map(|(op, m)| (h.effect.clone(), op.clone(), *m))
        })
        .collect();
    assert!(modes.contains(&("Counter".into(), "next".into(), HandlerMode::Tail)));
    assert!(modes.contains(&("Fail".into(), "raise".into(), HandlerMode::Abort)));
    assert!(!art.stack_switching);
}

// ---- closures and function values ---------------------------------------------

#[test]
fn closures_and_function_values() {
    for source in [
        "fn main() -> i64 { let x = 40; let f = |y: i64| wrapping_add(x, y); f(2) }",
        "fn make(sink x: i64) -> fn(i64) -> i64 { |y| wrapping_add(x, y) } fn main() -> i64 { let f = make(40); f(2) }",
        "fn apply(sink f: fn(i64) -> i64, x: i64) -> i64 { f(x) } fn main() -> i64 { apply(|x| wrapping_add(x, 2), 40) }",
        "fn main() -> i64 { let f = || 40; let g = || wrapping_add(f(), 2); g() }",
        "fn main() -> i64 { let mut x = 0; let f = || { x += 1; x }; wrapping_add(f(), f()) }",
        "fn main() -> i64 { let x = 40; let f = if true { |y: i64| wrapping_add(x, y) } else { |y: i64| wrapping_sub(x, y) }; f(2) }",
        "fn main() -> i64 { let inc = |inout x: i64| { x = wrapping_add(x, 1); x }; let mut x = 40; let y = inc(inout x); wrapping_sub(wrapping_add(x, y), 40) }",
        "fn answer() -> i64 { 42 } fn main() -> i64 { let f = answer; f() }",
        "copy struct Callback { f: fn@copy() -> i64 } fn invoke(in c: Callback) -> i64 { c.f() } fn main() -> i64 { let x = 42; let c = Callback { f: || x }; invoke(in c) }",
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { let f = || eff [Ask] Ask::ask(); f() } with { return x => x, ask(k) => k(42), } }",
        "linear effect Ask { fn ask() -> i64; } fn apply[r: eff](sink f: fn() -> i64 eff [r]) -> i64 eff [r] { f() } fn main() -> i64 { handle Ask in { apply(|| eff [Ask] Ask::ask()) } with { return x => x, ask(k) => k(42), } }",
        "linear effect Ask { fn ask() -> i64; } fn make() -> fn() -> i64 eff [Ask] { || eff [Ask] Ask::ask() } fn apply(sink f: fn() -> i64 eff [Ask]) -> i64 eff [Ask] { handle inner: Ask in { f() } with { return x => x, ask(k) => k(2), } } fn main() -> i64 { let f = make(); handle outer: Ask in { apply(sink f) } with { return x => x, ask(k) => k(1), } }",
        "fn make(sink x: i64) -> fn() -> i64 { || x } fn main() -> i64 { let f = make(20); let g = make(22); wrapping_add(f(), g()) }",
        "linear struct Ticket { value: i64 } fn main() -> i64 { let ticket = Ticket { value: 42 }; let use = || { let Ticket { value } = ticket; value }; use() }",
        "fn main() -> i64 { let f = || 40; let callbacks = (f, f); let g = || { let index = 1; wrapping_add(callbacks[index](), 2) }; g() }",
        "fn main() -> i64 { let factory = || { let x = 42; || x }; let f = factory(); f() }",
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle outer: Ask in { let f = || eff [Ask] Ask::ask(); handle inner: Ask in { wrapping_add(f(), inner.ask()) } with { return x => x, ask(k) => k(2), } } with { return x => x, ask(k) => k(40), } }",
        "linear effect Ask { fn ask() -> i64; } fn call(sink f: fn() -> i64 eff [Ask]) -> i64 eff [Ask] { f() } fn answer() -> i64 eff [Ask] { Ask::ask() } fn main() -> i64 { handle Ask in { let f = answer; call(sink f) } with { return x => x, ask(k) => k(42), } }",
        "fn apply(sink f: fn(i64) -> i64 eff [Fail[ArithOverflow]], x: i64) -> i64 eff [Fail[ArithOverflow]] { wrapping_add(f(x), 1) } fn main() -> i64 { handle Fail[ArithOverflow] in { apply(|x| x * 4611686018427387904, 2) } with { return x => x, raise(e, k) => -1, } }",
    ] {
        differential(source);
    }
}

// ---- f64 remainder, strings, monomorphization ------------------------------

#[test]
fn float_remainder_is_exact() {
    differential(include_str!("fixtures/wasm_backend/remainder.ves"));
    differential("fn main() -> f64 { let mut a: f64 = 10.5; a %= 4.0; a }");
    differential("fn main() -> f64 { let n: f64 = 0.0; let a: f64 = 1.0; a % (n / n) }");
    differential("fn main() -> f64 { let n: f64 = 0.0; let a: f64 = 1.0; (a / n) % 2.0 }");
    differential("fn main() -> f64 { let n: f64 = 0.0; let a: f64 = 2.0; a % (1.0 / n) }");
    differential("fn main() -> f64 { let a: f64 = 5.0; a % 0.0 }");
    // Every pair of a grid of awkward operands (zeros, subnormals, huge
    // ratios, exact multiples), compared through the evaluator's display,
    // which round-trips every finite f64 exactly.
    let values = [
        "0.0",
        "-0.0",
        "1.0",
        "-1.0",
        "0.5",
        "3.0",
        "1e-300",
        "2.5e-308",
        "5e-324",
        "3e-320",
        "1e300",
        "1.7976931348623157e308",
        "7.25",
        "-13.75",
        "4503599627370497.0",
        "0.1",
    ];
    for x in values {
        let row: Vec<String> = values
            .iter()
            .map(|y| format!("{{ let a: f64 = {x}; let b: f64 = {y}; a % b }}"))
            .collect();
        differential(&format!(
            "fn main() -> ({}) {{ ({}) }}",
            vec!["f64"; values.len()].join(", "),
            row.join(", ")
        ));
    }
}

#[test]
fn strings() {
    differential(r#"fn main() -> String { "hello, wasm" }"#);
    differential(r#"fn main() -> String { "" }"#);
    differential(r#"fn main() -> bool { let a = "abc"; let b = "abd"; a == b }"#);
    differential(r#"fn main() -> (bool, bool) { ("abc" == "abc", "abc" != "ab") }"#);
    differential(
        r#"fn name(n: u8) -> String { match n { 0 => "zero", 1 => "one", _ => "many", } } fn main() -> (String, String, String) { (name(0), name(1), name(7)) }"#,
    );
    differential(
        r#"fn classify(sink s: String) -> i64 { match s { "red" => 1, "green" => 2, _ => 0, } } fn main() -> (i64, i64, i64) { (classify("red"), classify("green"), classify("blue")) }"#,
    );
    differential(
        r#"struct Named { name: String, value: i64 } fn main() -> Named { Named { name: "answer", value: 42 } }"#,
    );
    differential(r#"fn main() -> Option[String] { Some("unicode: é😀") }"#);
    differential(
        r#"fn main() -> bool { let a: Option[String] = Some("x"); let b: Option[String] = Some("x"); a == b }"#,
    );
}

#[test]
fn generic_functions_are_monomorphized() {
    differential(
        "copy struct Pair { x: f64, y: i64 } fn same[T: mod copy](a: T, b: T) -> bool { a == b } fn main() -> bool { let a = Pair { x: 1.0, y: 2 }; same[Pair](a, a) }",
    );
    // Inferred type arguments, several instances of one function.
    differential(
        "fn same[T: mod copy](a: T, b: T) -> bool { a == b } fn main() -> (bool, bool, bool) { (same(1, 2), same(true, true), same((1, 2.5), (1, 2.5))) }",
    );
    differential(
        r#"fn same[T: mod copy](a: T, b: T) -> bool { a == b } fn twice[T: mod copy](a: T, b: T) -> bool { same(a, b) } fn main() -> (bool, bool) { (twice(7, 7), twice(Some(1), None)) }"#,
    );
    // A generic Fail instance resolved per instantiation.
    differential(
        "fn fail_with[E](sink e: E) -> i64 eff [Fail[E]] { Fail::raise(sink e) } fn main() -> i64 { handle Fail[u8] in { handle Fail[bool] in { fail_with(true) } with { return x => x, raise(e, k) => 1, } } with { return x => x, raise(e, k) => 2, } }",
    );
    differential(
        "linear effect Get[T] { fn get() -> T; } fn ask[T]() -> T eff [Get[T]] { Get::get() } fn main() -> (u8, bool) { let a = handle Get[u8] in { ask[u8]() } with { return x => x, get(k) => k(9), }; let b = handle Get[bool] in { ask[bool]() } with { return x => x, get(k) => k(true), }; (a, b) }",
    );
    // Closures inside a generic instance see its types.
    differential(
        "fn eq_later[T: mod copy](sink a: T, sink b: T) -> bool { let f = || a == b; f() } fn main() -> (bool, bool) { (eq_later(1.5, 1.5), eq_later((1, 2), (2, 1))) }",
    );
}

#[test]
fn scoped_generator_rows_preserve_handler_identity() {
    for source in [
        include_str!("fixtures/bounded_generics/generator_scoped_rows.ves"),
        include_str!("fixtures/bounded_generics/generator_scoped_shadow.ves"),
    ] {
        assert_eq!(evaluate(&world(source)).unwrap(), "42");
        differential(source);
    }
}

#[test]
fn labelled_rows_and_inout_operation_arguments() {
    for source in [
        "linear effect Ask { fn ask() -> i64; } fn get(b: bool) -> i64 eff [outer: Ask] { if b { outer.ask() } else { wrapping_add(outer.ask(), 1) } } fn main() -> i64 { handle outer: Ask in { get(true) } with { return x => x, ask(k) => k(40), } }",
        // The labelled row selects the outer handler past an inner one, and
        // the callee's unlabelled operation resolves to the same handler.
        "linear effect Ask { fn ask() -> i64; } fn get() -> i64 eff [outer: Ask] { wrapping_add(wrapping_mul(outer.ask(), 100), Ask::ask()) } fn main() -> i64 { handle outer: Ask in { handle inner: Ask in { wrapping_add(get(), inner.ask()) } with { return x => x, ask(k) => k(2), } } with { return x => x, ask(k) => k(40), } }",
        // Labels pass through nested labelled callees and closures.
        "linear effect Ask { fn ask() -> i64; } fn leaf() -> i64 eff [a: Ask] { a.ask() } fn mid() -> i64 eff [a: Ask] { let f = || eff [a: Ask] a.ask(); wrapping_add(leaf(), f()) } fn main() -> i64 { handle a: Ask in { handle b: Ask in { mid() } with { return x => x, ask(k) => k(1000), } } with { return x => x, ask(k) => k(21), } }",
        "linear effect Inc { fn inc(inout x: i64); } fn main() -> i64 { let mut x = 40; handle Inc in { Inc::inc(inout x); x } with { return n => n, inc(n, k) => { n = wrapping_add(n, 2); k(()) }, } }",
        // A named function with a labelled row called through a value.
        "linear effect Ask { fn ask() -> i64; } fn get() -> i64 eff [outer: Ask] { wrapping_add(wrapping_mul(outer.ask(), 100), Ask::ask()) } fn main() -> i64 { handle outer: Ask in { handle inner: Ask in { let f = get; wrapping_add(f(), inner.ask()) } with { return x => x, ask(k) => k(2), } } with { return x => x, ask(k) => k(40), } }",
        "copy struct P { a: i64, b: i64 } linear effect Inc { fn inc(inout x: i64); } fn main() -> P { let mut p = P { a: 1, b: 10 }; handle Inc in { Inc::inc(inout p.b); Inc::inc(inout p.b); p } with { return n => n, inc(n, k) => { n = wrapping_mul(n, 3); k(()) }, } }",
        "linear effect Swap { fn swap(inout x: i64, sink v: i64) -> i64; } fn go() -> i64 eff [Swap] { let mut x = 1; let old = Swap::swap(inout x, 5); wrapping_add(wrapping_mul(x, 10), old) } fn main() -> i64 { handle Swap in { go() } with { return n => n, swap(x, v, k) => { let old = x; x = v; k(old) }, } }",
    ] {
        differential(source);
    }
    // An aborting clause would write the cell after it was copied back.
    unsupported(
        "effect Inc { fn inc(inout x: i64); } fn main() -> i64 { let mut x = 40; handle Inc in { Inc::inc(inout x); x } with { return n => n, inc(n, k) => { n = 1; 7 }, } }",
        Unsupported::InoutEffectArgument,
    );
}

// ---- host capabilities (WASI imports) and entry parameters -----------------

struct WasiHost {
    ctx: wasmtime_wasi::WasiCtx,
    table: wasmtime::component::ResourceTable,
}
impl wasmtime_wasi::WasiView for WasiHost {
    fn ctx(&mut self) -> wasmtime_wasi::WasiCtxView<'_> {
        wasmtime_wasi::WasiCtxView {
            ctx: &mut self.ctx,
            table: &mut self.table,
        }
    }
}

/// A monotonic clock that advances by 1000 ns on every reading.
struct TickClock(std::sync::Arc<std::sync::atomic::AtomicU64>);
impl wasmtime_wasi::HostMonotonicClock for TickClock {
    fn resolution(&self) -> u64 {
        1
    }
    fn now(&self) -> u64 {
        self.0.fetch_add(1000, std::sync::atomic::Ordering::SeqCst) + 1000
    }
}

/// The evaluator as the host of the entry's capabilities: stdout text and
/// the same tick clock.
fn evaluate_hosted(world: &World) -> (String, String) {
    use vesper::runtime::{Execution, Value};
    let mut out = String::new();
    let mut ticks = 0u64;
    let mut r = Runtime::new(world);
    r.fuel = 10_000_000;
    let mut ex = r.begin_external("main", vec![]).expect("begin");
    loop {
        match ex {
            Execution::Complete(v) => return (v.to_string(), out),
            Execution::Suspended(s) => {
                let req = s.request();
                let value = match (req.effect.name.as_str(), req.operation.as_str()) {
                    ("Stdout", "write") => {
                        match &req.arguments[0] {
                            Value::String(t) => out.push_str(t),
                            _ => panic!("write of a non-string"),
                        }
                        Value::Tuple(vec![])
                    }
                    ("Clock", "now_ns") => {
                        ticks += 1000;
                        Value::UInt(ticks, 64)
                    }
                    other => panic!("unexpected host operation {other:?}"),
                };
                ex = s.resume(value).expect("resume");
            }
        }
    }
}

fn run_hosted(world: &World, art: &WasmArtifact) -> Result<(String, String), String> {
    let engine = engine(art.stack_switching);
    let component = Component::new(&engine, &art.component).map_err(|e| format!("{e:?}"))?;
    let mut linker = Linker::<WasiHost>::new(&engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| format!("{e:?}"))?;
    let stdout = wasmtime_wasi::p2::pipe::MemoryOutputPipe::new(1 << 20);
    let mut b = wasmtime_wasi::WasiCtxBuilder::new();
    b.stdout(stdout.clone());
    b.monotonic_clock(TickClock(Default::default()));
    let mut store = Store::new(
        &engine,
        WasiHost {
            ctx: b.build(),
            table: Default::default(),
        },
    );
    store.set_fuel(100_000_000).unwrap();
    let instance = linker
        .instantiate(&mut store, &component)
        .map_err(|e| format!("{e:?}"))?;
    let iface = instance
        .get_export_index(&mut store, None, ENTRY_INTERFACE)
        .expect("entry interface");
    let main = instance
        .get_export_index(&mut store, Some(&iface), "main")
        .expect("main export");
    let func = instance.get_func(&mut store, main).expect("main func");
    let unit = art.result == Type::unit() || art.result.name() == "Unit";
    let mut results = if unit { vec![] } else { vec![Val::Bool(false)] };
    func.call(&mut store, &[], &mut results)
        .map_err(|e| format!("trap: {e:?}"))?;
    let value = match results.first() {
        None => "()".into(),
        Some(v) => render(world, &art.result, v),
    };
    drop(store);
    Ok((
        value,
        String::from_utf8(stdout.contents().to_vec()).expect("utf-8 stdout"),
    ))
}

const HOST_PRELUDE: &str =
    "linear effect Stdout { fn write(s: String); } linear effect Clock { fn now_ns() -> u64; } ";

fn hosted_differential(source: &str) -> WasmArtifact {
    let source = format!("{HOST_PRELUDE}{source}");
    let w = world(&source);
    let expected = evaluate_hosted(&w);
    for effects in [EffectLowering::StackSwitching, EffectLowering::Portable] {
        for optimize in [false, true] {
            let art = compile(
                &w,
                &WasmOptions {
                    optimize,
                    effects,
                    ..WasmOptions::default()
                },
            )
            .unwrap_or_else(|e| panic!("compile ({effects:?}, {source}): {e}"));
            if art.stack_switching && !stack_switching_host() {
                continue;
            }
            let got = run_hosted(&w, &art)
                .unwrap_or_else(|e| panic!("run ({effects:?}, {source}): {e}\n{}", art.wit));
            assert_eq!(got, expected, "{effects:?}: {source}\n{}", art.wit);
        }
    }
    compile(&w, &WasmOptions::default()).unwrap()
}

#[test]
fn wasi_stdout_and_clock_behind_declared_capabilities() {
    let art = hosted_differential(
        r#"fn main() -> u64 eff [Stdout, Clock] { Stdout::write("hello "); let a = Clock::now_ns(); Stdout::write("world\n"); let b = Clock::now_ns(); wrapping_sub(b, a) }"#,
    );
    assert_eq!(
        art.imports,
        vec![
            wasm_backend::HostCapability::Stdout,
            wasm_backend::HostCapability::Clock
        ]
    );
    assert!(
        art.wit.contains("import wasi:cli/stdout@0.2.0;"),
        "{}",
        art.wit
    );
    assert!(
        art.wit
            .contains("import wasi:clocks/monotonic-clock@0.2.0;"),
        "{}",
        art.wit
    );
    // Capabilities flow through calls, closures and handlers, and a source
    // handler can shadow the host one.
    hosted_differential(
        r#"fn greet(sink name: String) -> Unit eff [Stdout] { Stdout::write("hi "); Stdout::write(name); Stdout::write("\n"); } fn main() -> i64 eff [Stdout] { greet("ada"); let f = || eff [Stdout] Stdout::write("closure\n"); f(); let n = handle Stdout in { Stdout::write("swallowed"); 1 } with { return x => x, write(s, k) => k(()), }; n }"#,
    );
    hosted_differential(
        r#"linear effect Ask { fn ask() -> i64; } fn main() -> i64 eff [Stdout] { handle Ask in { Stdout::write("before "); let v = Ask::ask(); Stdout::write("after "); v } with { return x => x, ask(k) => { Stdout::write("clause "); let r = k(42); Stdout::write("suffix\n"); r }, } }"#,
    );
    // A long write is split into 4096-byte chunks.
    let long = "x".repeat(10_000);
    hosted_differential(&format!(
        r#"fn main() -> Unit eff [Stdout] {{ Stdout::write("{long}"); }}"#
    ));
    // Only clock: the component imports the clock alone.
    let art = hosted_differential("fn main() -> u64 eff [Clock] { Clock::now_ns() }");
    assert_eq!(art.imports, vec![wasm_backend::HostCapability::Clock]);
    assert!(!art.wit.contains("stdout"), "{}", art.wit);
}

#[test]
fn undeclared_or_mismatched_capabilities_are_rejected() {
    for source in [
        "linear effect Net { fn send(sink b: u8); } fn main() -> Unit eff [Net] { Net::send(1); }",
        "effect Stdout { fn write(s: String); } fn main() -> Unit eff [Stdout] { Stdout::write(\"x\"); }",
        "linear effect Stdout { fn write(s: String) -> u8; } fn main() -> u8 eff [Stdout] { Stdout::write(\"x\") }",
        "linear effect Clock { fn now_ns() -> i64; } fn main() -> i64 eff [Clock] { Clock::now_ns() }",
    ] {
        let w = world(source);
        assert!(
            matches!(
                compile(&w, &WasmOptions::default()),
                Err(WasmError::Entry(_))
            ),
            "{source}"
        );
    }
}

#[test]
fn canonical_realloc_preserves_the_shorter_byte_range() {
    let world = world("fn identity(sink value: String) -> String { value }");
    let artifact = wasm_backend::compile(&world, "identity", &WasmOptions::default()).unwrap();
    let engine = Engine::default();
    let module = wasmtime::Module::new(&engine, artifact.core).unwrap();
    let mut store = Store::new(&engine, ());
    let instance = wasmtime::Instance::new(&mut store, &module, &[]).unwrap();
    let realloc = instance
        .get_typed_func::<(i32, i32, i32, i32), i32>(&mut store, "cabi_realloc")
        .unwrap();
    let memory = instance.get_memory(&mut store, "memory").unwrap();
    let original = realloc.call(&mut store, (0, 0, 1, 4)).unwrap();
    memory
        .write(&mut store, original as usize, b"abcd")
        .unwrap();
    let grown = realloc.call(&mut store, (original, 4, 4, 8)).unwrap();
    let mut bytes = [0; 4];
    memory.read(&store, grown as usize, &mut bytes).unwrap();
    assert_eq!(&bytes, b"abcd");
    let shrunk = realloc.call(&mut store, (grown, 8, 1, 2)).unwrap();
    memory.read(&store, shrunk as usize, &mut bytes).unwrap();
    assert_eq!(bytes, [b'a', b'b', 0, 0]);
}

/// `entry(args)` on Wasmtime agrees with the evaluator running
/// `entry(<the same arguments as source literals>)`.
fn entry_differential(decls: &str, entry: &str, cases: &[(&str, Vec<Val>)]) {
    for (literal, vals) in cases {
        let source = format!(
            "{decls} fn main() -> {ret} {{ {entry}({literal}) }}",
            ret = {
                let w = world(&format!("{decls} fn main() -> i64 {{ 0 }}"));
                vesper::numeric::default_type(&w.functions[entry].result).to_string()
            }
        );
        let w = world(&source);
        let expected = evaluate(&w).expect("evaluator");
        for effects in [EffectLowering::StackSwitching, EffectLowering::Portable] {
            let art = wasm_backend::compile(
                &w,
                entry,
                &WasmOptions {
                    effects,
                    ..WasmOptions::default()
                },
            )
            .unwrap_or_else(|e| panic!("{source}: {e}"));
            let engine = engine(art.stack_switching);
            let component = Component::new(&engine, &art.component).unwrap();
            let mut store = Store::new(&engine, ());
            store.set_fuel(10_000_000).unwrap();
            let instance = Linker::<()>::new(&engine)
                .instantiate(&mut store, &component)
                .unwrap();
            let iface = instance
                .get_export_index(&mut store, None, ENTRY_INTERFACE)
                .unwrap();
            let f = instance
                .get_export_index(&mut store, Some(&iface), "main")
                .unwrap();
            let func = instance.get_func(&mut store, f).unwrap();
            let mut results = vec![Val::Bool(false)];
            func.call(&mut store, vals, &mut results)
                .unwrap_or_else(|e| panic!("{source}: {e:?}\n{}", art.wit));
            assert_eq!(
                render(&w, &art.result, &results[0]),
                expected,
                "{source}\n{}",
                art.wit
            );
        }
    }
}

#[test]
fn aggregate_entry_parameters() {
    let pair = |a: i64, b: bool| Val::Tuple(vec![Val::S64(a), Val::Bool(b)]);
    entry_differential(
        "fn f(p: (i64, bool), q: u8) -> (i64, u8) { let (a, b) = p; if b { (wrapping_add(a, 1), q) } else { (a, q) } }",
        "f",
        &[
            ("(40, true), 2", vec![pair(40, true), Val::U8(2)]),
            ("(40, false), 2", vec![pair(40, false), Val::U8(2)]),
        ],
    );
    entry_differential(
        "copy struct P { x: f64, y: u32 } fn f(p: P) -> P { P { x: p.x * 2.0, y: wrapping_add(p.y, 1) } }",
        "f",
        &[(
            "P { x: 1.25, y: 41 }",
            vec![Val::Record(vec![
                ("x".into(), Val::Float64(1.25)),
                ("y".into(), Val::U32(41)),
            ])],
        )],
    );
    // Variants with joined payloads (i32 with f64 and i64), and strings.
    entry_differential(
        "copy enum V { A(u8), B(f64), C(i64, u32), D } fn f(v: V, w: Option[u32]) -> (i64, u32) { let n = match v { V::A(x) => 1, V::B(x) => if x > 1.0 { 2 } else { 20 }, V::C(a, b) => wrapping_add(a, 3), V::D => 4, }; let m = match w { Some(x) => x, None => 0, }; (n, m) }",
        "f",
        &[
            (
                "V::A(7), Some(9)",
                vec![
                    Val::Variant("a".into(), Some(Box::new(Val::U8(7)))),
                    Val::Variant("some".into(), Some(Box::new(Val::U32(9)))),
                ],
            ),
            (
                "V::B(2.5), None",
                vec![
                    Val::Variant("b".into(), Some(Box::new(Val::Float64(2.5)))),
                    Val::Variant("none".into(), None),
                ],
            ),
            (
                "V::C(-10, 4), None",
                vec![
                    Val::Variant(
                        "c".into(),
                        Some(Box::new(Val::Tuple(vec![Val::S64(-10), Val::U32(4)]))),
                    ),
                    Val::Variant("none".into(), None),
                ],
            ),
            (
                "V::D, Some(1)",
                vec![
                    Val::Variant("d".into(), None),
                    Val::Variant("some".into(), Some(Box::new(Val::U32(1)))),
                ],
            ),
        ],
    );
    entry_differential(
        r#"fn f(sink s: String, sink t: String) -> (bool, String) { (t == "abc", s) }"#,
        "f",
        &[
            (
                r#""abc", "abc""#,
                vec![Val::String("abc".into()), Val::String("abc".into())],
            ),
            (
                r#""é😀", "x""#,
                vec![Val::String("é😀".into()), Val::String("x".into())],
            ),
            (
                r#""", """#,
                vec![Val::String("".into()), Val::String("".into())],
            ),
        ],
    );
}

#[test]
fn generator_narrow_scalar_exports() {
    for (ty, value, parameter) in [
        ("i8", "-128", Val::S8(i8::MIN)),
        ("i16", "-32768", Val::S16(i16::MIN)),
        ("i32", "-2147483648", Val::S32(i32::MIN)),
        ("u16", "65535", Val::U16(u16::MAX)),
    ] {
        let source = format!(
            "gen fn items(value: {ty}) -> {ty} {{ yield 0; yield value; }}
             pub fn roundtrip(value: {ty}) -> {ty} {{
                 let mut cursor = items(value);
                 cursor.next();
                 let item = cursor.next().unwrap_or(0);
                 if item < 0 {{ item }} else {{ wrapping_add(item, 1) }}
             }}"
        );
        entry_differential(&source, "roundtrip", &[(value, vec![parameter])]);
    }
}

// ---- rejections --------------------------------------------------------------

#[test]
fn unsupported_constructs_are_typed_errors() {
    // The continuation escapes into a closure instead of being called.
    unsupported(
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { Ask::ask() } with { return x => x, ask(k) => { let f = || k(1); f() }, } }",
        Unsupported::FirstClassContinuation,
    );
    unsupported("fn main() -> i128 { 1 }", Unsupported::IntegerWidth);
}

#[test]
fn entry_and_limit_errors() {
    let params: Vec<String> = (0..17).map(|i| format!("p{i}: u8")).collect();
    let many = world(&format!("fn many({}) -> i64 {{ 1 }}", params.join(", ")));
    assert!(matches!(
        wasm_backend::compile(&many, "many", &WasmOptions::default()),
        Err(WasmError::Entry(_))
    ));
    let w = world("fn main() -> i64 { 1 }");
    assert!(matches!(
        wasm_backend::compile(&w, "missing", &WasmOptions::default()),
        Err(WasmError::Entry(_))
    ));
    assert!(matches!(
        compile(
            &w,
            &WasmOptions {
                world: WasmWorld::NexusPlugin,
                ..WasmOptions::default()
            }
        ),
        Err(WasmError::Entry(_))
    ));
    assert!(matches!(
        compile(
            &w,
            &WasmOptions {
                max_memory_pages: 0,
                ..WasmOptions::default()
            }
        ),
        Err(WasmError::Limit(_))
    ));
    let w = world(
        "fn a(n: i64) -> i64 { wrapping_add(n, 1) } fn b(n: i64) -> i64 { a(a(n)) } fn main() -> i64 { b(b(1)) }",
    );
    assert!(matches!(
        compile(
            &w,
            &WasmOptions {
                max_functions: 2,
                ..WasmOptions::default()
            }
        ),
        Err(WasmError::Limit(_))
    ));
}

#[test]
fn memory_exhaustion_traps() {
    // Live data grows without bound (a non-tail recursion keeps every
    // block reachable): the bounded memory traps.
    let w = world(
        "fn build(n: u64) -> u64 { if n == 0 { 0 } else { let t = (n, n); let (a, b) = t; wrapping_add(build(wrapping_sub(n, 1)), a) } } fn main() -> u64 { build(100000) }",
    );
    let art = compile(
        &w,
        &WasmOptions {
            max_memory_pages: 4,
            ..WasmOptions::default()
        },
    )
    .unwrap();
    let e = run(&w, &art).unwrap_err();
    assert!(e.contains("trap"), "{e}");
}

/// Tail-recursive loops that allocate run in memory bounded by their live
/// arguments: the heap is reset to the loop's entry mark at every tail call
/// after evacuating the arguments.
#[test]
fn tail_loops_reclaim_their_garbage() {
    let loops = [
        // A tuple accumulator rebuilt every iteration (10M iterations would
        // need about 160 MB without reclamation).
        (
            "fn build(n: u64, acc: (u64, u64)) -> u64 { let (a, b) = acc; if n == 0 { a } else { build(wrapping_sub(n, 1), (wrapping_add(a, 1), n)) } } fn main() -> u64 { build(@N@, (0, 0)) }",
            "@N@",
        ),
        // Nested structs, enums and strings in the carried state; garbage
        // (an intermediate copy) is built each step too.
        (
            r#"copy struct S { tag: Option[u64], inner: (u64, f64) } struct St { s: S, name: String } fn step(sink st: St, n: u64) -> u64 { let St { s, name } = st; let S { tag, inner } = s; let (c, f) = inner; let junk = (c, (c, c)); if n == 0 { match tag { Some(t) => wrapping_add(t, c), None => c, } } else { let next = if n % 2 == 0 { "even" } else { "odd" }; step(St { s: S { tag: Some(n), inner: (wrapping_add(c, 1), f * 1.0) }, name: next }, wrapping_sub(n, 1)) } } fn main() -> u64 { step(St { s: S { tag: None, inner: (0, 1.5) }, name: "start" }, @N@) }"#,
            "@N@",
        ),
        // Mutual tail recursion with a checked accumulator under a Fail handler.
        (
            "fn ping(n: u64, acc: (u64, u64)) -> u64 eff [Fail[ArithOverflow]] { let (a, b) = acc; if n == 0 { a } else { pong(n - 1, (a + 1, b)) } } fn pong(n: u64, acc: (u64, u64)) -> u64 eff [Fail[ArithOverflow]] { let (a, b) = acc; if n == 0 { b } else { ping(n - 1, (a, b + 2)) } } fn main() -> u64 { handle Fail[ArithOverflow] in { ping(@N@, (0, 0)) } with { return x => x, raise(e, k) => 0, } }",
            "@N@",
        ),
    ];
    for (source, n) in loops {
        // Small: the evaluator agrees (both lowerings, with and without
        // the optimizer).
        differential(&source.replace(n, "1000"));
        // Large, in 4 pages (256 KiB) of linear memory.
        let w = world(&source.replace(n, "2000000"));
        for effects in [EffectLowering::StackSwitching, EffectLowering::Portable] {
            let art = compile(
                &w,
                &WasmOptions {
                    max_memory_pages: 4,
                    effects,
                    ..WasmOptions::default()
                },
            )
            .unwrap();
            run_with_fuel(&w, &art, 5_000_000_000).unwrap_or_else(|e| panic!("{source}: {e}"));
        }
    }
}

// ---- component worlds ----------------------------------------------------------

#[test]
fn command_component_exports_wasi_cli_run() {
    let w = world("fn main() -> i64 { 42 }");
    let art = compile(&w, &WasmOptions::default()).unwrap();
    assert!(
        art.wit.contains("export wasi:cli/run@0.2.0;"),
        "{}",
        art.wit
    );
    let engine = engine(false);
    let component = Component::new(&engine, &art.component).unwrap();
    let mut store = Store::new(&engine, ());
    store.set_fuel(1_000_000).unwrap();
    let instance = Linker::<()>::new(&engine)
        .instantiate(&mut store, &component)
        .unwrap();
    let iface = instance
        .get_export_index(&mut store, None, wasm_backend::WASI_RUN)
        .expect("wasi:cli/run export");
    let run = instance
        .get_export_index(&mut store, Some(&iface), "run")
        .unwrap();
    let run = instance
        .get_typed_func::<(), (Result<(), ()>,)>(&mut store, run)
        .unwrap();
    assert_eq!(run.call(&mut store, ()).unwrap(), (Ok(()),));
    // The component imports nothing.
    assert_eq!(component.component_type().imports(&engine).count(), 0);
}

#[test]
fn runs_as_a_nexus_plugin() {
    let source = "fn step(x: u64) -> u64 { wrapping_add(wrapping_mul(x, 3), 1) } fn run(scenario: u32, arg: u64) -> i64 { handle Fail[ArithOverflow] in { let s: u64 = 0; if scenario == 0 { let y = step(arg); 7 } else { let z: i64 = 9223372036854775807; z + 1 } } with { return v => v, raise(e, k) => -1, } }";
    let w = world(source);
    let art = wasm_backend::compile(
        &w,
        "run",
        &WasmOptions {
            world: WasmWorld::NexusPlugin,
            ..WasmOptions::default()
        },
    )
    .unwrap();
    assert!(art.wit.contains("export run: func("), "{}", art.wit);
    let mut host = vesper_nexus::NexusEngine::new(vesper_nexus::NexusConfig::default()).unwrap();
    let compiled = host.compile(&art.component).unwrap();
    let mut inst = host.instantiate_with_fuel(&compiled, 1, 1_000_000).unwrap();
    assert_eq!(host.call_run(&mut inst, 0, 5).unwrap(), 7);
    assert_eq!(host.call_run(&mut inst, 1, 0).unwrap(), -1);
    assert!(inst.fuel_consumed() > 0);
    let report = host.destroy_instance(inst);
    let _ = report;
    assert_eq!(host.leaked_instances(), 0);
}

#[test]
fn nexus_plugin_runs_out_of_fuel() {
    let source = "fn spin(n: u64) -> u64 { if n == 0 { 0 } else { spin(wrapping_sub(n, 1)) } } fn run(scenario: u32, arg: u64) -> i64 { let x = spin(arg); 1 }";
    let w = world(source);
    let art = wasm_backend::compile(
        &w,
        "run",
        &WasmOptions {
            world: WasmWorld::NexusPlugin,
            ..WasmOptions::default()
        },
    )
    .unwrap();
    let mut host = vesper_nexus::NexusEngine::new(vesper_nexus::NexusConfig::default()).unwrap();
    let compiled = host.compile(&art.component).unwrap();
    let mut inst = host.instantiate_with_fuel(&compiled, 2, 10_000).unwrap();
    assert_eq!(host.call_run(&mut inst, 0, 10).unwrap(), 1);
    assert!(host.call_run(&mut inst, 0, 1_000_000_000).is_err());
    host.destroy_instance(inst);
}

// ---- Beacon Trace capability (§31.2) ------------------------------------------

#[derive(
    Clone,
    Copy,
    wasmtime::component::ComponentType,
    wasmtime::component::Lift,
    wasmtime::component::Lower,
)]
#[component(record)]
struct WitSpanContext {
    #[component(name = "trace-id-hi")]
    trace_id_hi: u64,
    #[component(name = "trace-id-lo")]
    trace_id_lo: u64,
    #[component(name = "span-id")]
    span_id: u64,
    flags: u8,
}

impl From<vesper::trace_effects::host::RawSpanContext> for WitSpanContext {
    fn from(c: vesper::trace_effects::host::RawSpanContext) -> Self {
        Self {
            trace_id_hi: c.trace_id_hi,
            trace_id_lo: c.trace_id_lo,
            span_id: c.span_id,
            flags: c.flags,
        }
    }
}

impl From<WitSpanContext> for vesper::trace_effects::host::RawSpanContext {
    fn from(c: WitSpanContext) -> Self {
        Self {
            trace_id_hi: c.trace_id_hi,
            trace_id_lo: c.trace_id_lo,
            span_id: c.span_id,
            flags: c.flags,
        }
    }
}

#[derive(
    Clone,
    Copy,
    wasmtime::component::ComponentType,
    wasmtime::component::Lift,
    wasmtime::component::Lower,
)]
#[component(record)]
struct WitActiveSpan {
    ctx: WitSpanContext,
    #[component(name = "parent-span-id")]
    parent_span_id: u64,
    #[component(name = "start-mono-ns")]
    start_mono_ns: u64,
    #[component(name = "schema-id")]
    schema_id: u32,
}

impl From<vesper::trace_effects::host::RawActiveSpan> for WitActiveSpan {
    fn from(s: vesper::trace_effects::host::RawActiveSpan) -> Self {
        Self {
            ctx: s.ctx.into(),
            parent_span_id: s.parent_span_id,
            start_mono_ns: s.start_mono_ns,
            schema_id: s.schema_id,
        }
    }
}

#[derive(Clone, Copy, wasmtime::component::ComponentType, wasmtime::component::Lift)]
#[component(variant)]
enum WitTelemetryAttr {
    #[component(name = "no-attr")]
    NoAttr,
    #[component(name = "count")]
    Count(u64),
    #[component(name = "bytes")]
    Bytes(u64),
    #[component(name = "redacted")]
    Redacted,
}

enum WasmTraceCmd {
    CurrentCtx,
    StartSpan {
        schema_id: u32,
        name: String,
    },
    StartChild {
        parent: WitSpanContext,
        schema_id: u32,
        name: String,
    },
    EmitOk {
        span: WitActiveSpan,
        attr_u64: u64,
    },
    EmitErr {
        span: WitActiveSpan,
        err_code: u32,
        msg: String,
    },
    EmitAttr {
        span: WitActiveSpan,
        attr: WitTelemetryAttr,
    },
}

enum WasmTraceReply {
    Ctx(WitSpanContext),
    Span(WitActiveSpan),
    Unit,
    Err(vesper::trace_effects::host::TraceRunError),
}

struct TraceClient {
    tx: std::sync::mpsc::SyncSender<WasmTraceCmd>,
    rx: std::sync::mpsc::Receiver<WasmTraceReply>,
}

impl TraceClient {
    fn call(&self, cmd: WasmTraceCmd) -> wasmtime::Result<WasmTraceReply> {
        self.tx
            .send(cmd)
            .map_err(|_| wasmtime::Error::msg("trace host closed"))?;
        let reply = self
            .rx
            .recv()
            .map_err(|_| wasmtime::Error::msg("trace host disconnected"))?;
        if let WasmTraceReply::Err(ref e) = reply {
            return Err(wasmtime::Error::msg(e.to_string()));
        }
        Ok(reply)
    }
}

struct HostedTraceState {
    wasi: WasiHost,
    trace: TraceClient,
}

impl wasmtime_wasi::WasiView for HostedTraceState {
    fn ctx(&mut self) -> wasmtime_wasi::WasiCtxView<'_> {
        self.wasi.ctx()
    }
}

fn add_beacon_trace_to_linker(linker: &mut Linker<HostedTraceState>) -> wasmtime::Result<()> {
    let mut inst = linker.instance(wasm_backend::BEACON_TRACE)?;
    inst.func_wrap(
        "current-ctx",
        |caller: wasmtime::StoreContextMut<'_, HostedTraceState>, ()| match caller
            .data()
            .trace
            .call(WasmTraceCmd::CurrentCtx)?
        {
            WasmTraceReply::Ctx(c) => Ok((c,)),
            _ => Err(wasmtime::Error::msg("unexpected reply")),
        },
    )?;
    inst.func_wrap(
        "start-span",
        |caller: wasmtime::StoreContextMut<'_, HostedTraceState>,
         (schema_id, name): (u32, String)| {
            match caller
                .data()
                .trace
                .call(WasmTraceCmd::StartSpan { schema_id, name })?
            {
                WasmTraceReply::Span(s) => Ok((s,)),
                _ => Err(wasmtime::Error::msg("unexpected reply")),
            }
        },
    )?;
    inst.func_wrap(
        "start-child",
        |caller: wasmtime::StoreContextMut<'_, HostedTraceState>,
         (parent, schema_id, name): (WitSpanContext, u32, String)| {
            match caller.data().trace.call(WasmTraceCmd::StartChild {
                parent,
                schema_id,
                name,
            })? {
                WasmTraceReply::Span(s) => Ok((s,)),
                _ => Err(wasmtime::Error::msg("unexpected reply")),
            }
        },
    )?;
    inst.func_wrap(
        "emit-ok",
        |caller: wasmtime::StoreContextMut<'_, HostedTraceState>,
         (span, attr_u64): (WitActiveSpan, u64)| {
            match caller
                .data()
                .trace
                .call(WasmTraceCmd::EmitOk { span, attr_u64 })?
            {
                WasmTraceReply::Unit => Ok(()),
                _ => Err(wasmtime::Error::msg("unexpected reply")),
            }
        },
    )?;
    inst.func_wrap(
        "emit-err",
        |caller: wasmtime::StoreContextMut<'_, HostedTraceState>,
         (span, err_code, msg): (WitActiveSpan, u32, String)| {
            match caller.data().trace.call(WasmTraceCmd::EmitErr {
                span,
                err_code,
                msg,
            })? {
                WasmTraceReply::Unit => Ok(()),
                _ => Err(wasmtime::Error::msg("unexpected reply")),
            }
        },
    )?;
    inst.func_wrap(
        "emit-attr",
        |caller: wasmtime::StoreContextMut<'_, HostedTraceState>,
         (span, attr): (WitActiveSpan, WitTelemetryAttr)| {
            match caller
                .data()
                .trace
                .call(WasmTraceCmd::EmitAttr { span, attr })?
            {
                WasmTraceReply::Unit => Ok(()),
                _ => Err(wasmtime::Error::msg("unexpected reply")),
            }
        },
    )?;
    Ok(())
}

fn run_traced_wasm(
    world: &World,
    art: &WasmArtifact,
    config: vesper::trace_effects::host::TraceConfig,
) -> Result<
    (
        String,
        String,
        Vec<vesper::trace_effects::host::ExportedSpan>,
    ),
    vesper::trace_effects::host::TraceRunError,
> {
    use std::num::NonZeroU64;
    use vesper::trace_effects::host::{
        ACTIVE_SPANS, BeaconHost, TraceRunError, redacted_attribute,
    };
    use vesper_beacon::{PrimaryAttribute, SpanPool};

    let first = NonZeroU64::new(config.first_span_id).ok_or(TraceRunError::InvalidContext)?;
    let (cmd_tx, cmd_rx) = std::sync::mpsc::sync_channel::<WasmTraceCmd>(0);
    let (rep_tx, rep_rx) = std::sync::mpsc::sync_channel::<WasmTraceReply>(0);

    std::thread::scope(|scope| {
        let host_thread = scope.spawn(move || {
            let pool = SpanPool::<ACTIVE_SPANS>::new(config.trace_id, first, config.flags)
                .map_err(|_| TraceRunError::InvalidContext)?;
            let mut host = BeaconHost::new(&pool, config);
            let mut host_err: Option<TraceRunError> = None;
            while let Ok(cmd) = cmd_rx.recv() {
                if let Some(ref e) = host_err {
                    let _ = rep_tx.send(WasmTraceReply::Err(e.clone()));
                    continue;
                }
                let reply = match cmd {
                    WasmTraceCmd::CurrentCtx => Ok(WasmTraceReply::Ctx(host.current_ctx().into())),
                    WasmTraceCmd::StartSpan { schema_id, name } => host
                        .start_span(u64::from(schema_id), &name)
                        .map(|s| WasmTraceReply::Span(s.into())),
                    WasmTraceCmd::StartChild {
                        parent,
                        schema_id,
                        name,
                    } => host
                        .start_child(parent.into(), u64::from(schema_id), &name)
                        .map(|s| WasmTraceReply::Span(s.into())),
                    WasmTraceCmd::EmitOk { span, attr_u64 } => host
                        .emit_ok(span.ctx.into(), attr_u64)
                        .map(|()| WasmTraceReply::Unit),
                    WasmTraceCmd::EmitErr {
                        span,
                        err_code,
                        msg,
                    } => host
                        .emit_err(span.ctx.into(), u64::from(err_code), &msg)
                        .map(|()| WasmTraceReply::Unit),
                    WasmTraceCmd::EmitAttr { span, attr } => {
                        let attr = match attr {
                            WitTelemetryAttr::NoAttr => PrimaryAttribute::None,
                            WitTelemetryAttr::Count(n) => PrimaryAttribute::ItemCount(n),
                            WitTelemetryAttr::Bytes(n) => PrimaryAttribute::ByteCount(n),
                            WitTelemetryAttr::Redacted => redacted_attribute(),
                        };
                        host.emit_attr(span.ctx.into(), attr)
                            .map(|()| WasmTraceReply::Unit)
                    }
                };
                match reply {
                    Ok(r) => {
                        let _ = rep_tx.send(r);
                    }
                    Err(e) => {
                        host_err = Some(e.clone());
                        let _ = rep_tx.send(WasmTraceReply::Err(e));
                    }
                }
            }
            match host_err {
                Some(e) => {
                    host.cancel_open();
                    Err(e)
                }
                None => host.finish(),
            }
        });

        let exec_res = (|| -> Result<(String, String), TraceRunError> {
            let engine = engine(art.stack_switching);
            let component = Component::new(&engine, &art.component)
                .map_err(|e| TraceRunError::Runtime(format!("{e:?}")))?;
            let mut linker = Linker::<HostedTraceState>::new(&engine);
            wasmtime_wasi::p2::add_to_linker_sync(&mut linker)
                .map_err(|e| TraceRunError::Runtime(format!("{e:?}")))?;
            add_beacon_trace_to_linker(&mut linker)
                .map_err(|e| TraceRunError::Runtime(format!("{e:?}")))?;
            let stdout = wasmtime_wasi::p2::pipe::MemoryOutputPipe::new(1 << 20);
            let mut b = wasmtime_wasi::WasiCtxBuilder::new();
            b.stdout(stdout.clone());
            b.monotonic_clock(TickClock(Default::default()));
            let mut store = Store::new(
                &engine,
                HostedTraceState {
                    wasi: WasiHost {
                        ctx: b.build(),
                        table: Default::default(),
                    },
                    trace: TraceClient {
                        tx: cmd_tx,
                        rx: rep_rx,
                    },
                },
            );
            store.set_fuel(100_000_000).unwrap();
            let instance = linker
                .instantiate(&mut store, &component)
                .map_err(|e| TraceRunError::Runtime(format!("{e:?}")))?;
            let iface = instance
                .get_export_index(&mut store, None, ENTRY_INTERFACE)
                .expect("entry interface");
            let main = instance
                .get_export_index(&mut store, Some(&iface), "main")
                .expect("main export");
            let func = instance.get_func(&mut store, main).expect("main func");
            let unit = art.result == Type::unit() || art.result.name() == "Unit";
            let mut results = if unit { vec![] } else { vec![Val::Bool(false)] };
            func.call(&mut store, &[], &mut results)
                .map_err(|e| TraceRunError::Runtime(format!("{e:?}")))?;
            let value = match results.first() {
                None => "()".into(),
                Some(v) => render(world, &art.result, v),
            };
            drop(store);
            Ok((
                value,
                String::from_utf8(stdout.contents().to_vec()).expect("utf-8 stdout"),
            ))
        })();

        let spans = host_thread
            .join()
            .map_err(|_| TraceRunError::Runtime("wasm trace host panicked".into()))?;
        match (exec_res, spans) {
            (Ok((val, out)), Ok(spans)) => Ok((val, out, spans)),
            (_, Err(e)) => Err(e),
            (Err(e), Ok(_)) => Err(e),
        }
    })
}

fn checked_source(source: &str) -> check::Checked {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    c
}

#[test]
fn beacon_trace_differential_matches_evaluator() {
    use std::path::Path;
    use vesper::trace_effects::host::{self, TraceConfig};
    use vesper_beacon::parse_traceparent_55;

    let accept_dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/trace_effects/accept");
    let mut files: Vec<_> = std::fs::read_dir(&accept_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "ves"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 3);

    let parent =
        parse_traceparent_55(b"00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01").unwrap();
    for path in files {
        let source = std::fs::read_to_string(&path).unwrap();
        let c = checked_source(&source);
        for config in [
            TraceConfig::default(),
            TraceConfig {
                parent: Some(parent),
                ..TraceConfig::default()
            },
        ] {
            let expected = host::run_traced(&c, "main", vec![], config).unwrap();
            for effects in [EffectLowering::StackSwitching, EffectLowering::Portable] {
                for optimize in [false, true] {
                    let art = compile(
                        &c.world,
                        &WasmOptions {
                            optimize,
                            effects,
                            ..WasmOptions::default()
                        },
                    )
                    .unwrap_or_else(|e| {
                        panic!("{} ({effects:?}, opt={optimize}): {e}", path.display())
                    });
                    assert_eq!(art.imports, vec![wasm_backend::HostCapability::Trace]);
                    assert!(
                        art.wit.contains("import vesper:beacon/trace@0.1.0;"),
                        "{}",
                        art.wit
                    );
                    if art.stack_switching && !stack_switching_host() {
                        continue;
                    }
                    let (val, _out, spans) = run_traced_wasm(&c.world, &art, config)
                        .unwrap_or_else(|e| {
                            panic!(
                                "{} ({effects:?}, opt={optimize}): {e}\n{}",
                                path.display(),
                                art.wit
                            )
                        });
                    assert_eq!(val, expected.value.to_string(), "{}", path.display());
                    assert_eq!(
                        host::render_tree(&spans),
                        expected.tree(),
                        "{}",
                        path.display()
                    );
                    assert_eq!(spans, expected.spans, "{}", path.display());
                }
            }
        }
    }

    // Recursion + mixed Trace + Stdout + Clock host capabilities.
    let mixed = format!(
        "{HOST_PRELUDE}
        fn walk(n: u64) -> u64 eff [Trace, Stdout, Clock] {{
            if n == 0 {{
                let _t = Clock::now_ns();
                Stdout::write(\"leaf\\n\");
                0
            }} else {{
                let s = Trace::start_span(0, \"step\");
                let r = walk(wrapping_sub(n, 1));
                Trace::emit_ok(sink s, n);
                wrapping_add(r, n)
            }}
        }}
        fn main() -> u64 eff [Trace, Stdout, Clock] {{ walk(2) }}"
    );
    let c = checked_source(&mixed);
    for effects in [EffectLowering::StackSwitching, EffectLowering::Portable] {
        let art = compile(
            &c.world,
            &WasmOptions {
                effects,
                ..WasmOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            art.imports,
            vec![
                wasm_backend::HostCapability::Stdout,
                wasm_backend::HostCapability::Clock,
                wasm_backend::HostCapability::Trace,
            ]
        );
        if art.stack_switching && !stack_switching_host() {
            continue;
        }
        let (val, out, spans) = run_traced_wasm(&c.world, &art, TraceConfig::default()).unwrap();
        assert_eq!(val, "3");
        assert_eq!(out, "leaf\n");
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].name, "step");
        assert_eq!(spans[1].name, "step");
        assert_eq!(spans[0].parent_span_id, spans[1].span_id);
    }
}

#[test]
fn beacon_trace_rejects_mismatched_and_host_error_cases() {
    use vesper::trace_effects::host::{TraceConfig, TraceRunError};

    // Custom user-declared `Trace` is not a Beacon host capability.
    let custom = checked_source(
        "linear effect Trace { fn tick() -> u64; }
         fn main() -> u64 eff [Trace] { Trace::tick() }",
    );
    assert!(matches!(
        compile(&custom.world, &WasmOptions::default()),
        Err(WasmError::Entry(_))
    ));

    // Labeled `Trace` capability is not a host capability.
    let labeled = checked_source(
        "fn main() -> u64 eff [t: Trace] { let s = t.start_span(0, \"a\"); t.emit_ok(sink s, 0); 0 }",
    );
    assert!(matches!(
        compile(&labeled.world, &WasmOptions::default()),
        Err(WasmError::Entry(_))
    ));

    // Out-of-vocabulary host calls propagate typed TraceRunErrors.
    let cases = [
        (
            "fn main() -> u64 eff [Trace] { let s = Trace::start_span(9, \"x\"); Trace::emit_ok(sink s, 0); 0 }",
            TraceRunError::UnknownSchema(9),
        ),
        (
            "fn main() -> u64 eff [Trace] { let s = Trace::start_span(0, \"x\"); Trace::emit_err(sink s, 8, \"m\"); 0 }",
            TraceRunError::UnknownErrorCode(8),
        ),
        (
            "fn main() -> u64 eff [Trace] {
                let p = SpanContext { trace_id_hi: 0, trace_id_lo: 0, span_id: 5, flags: 0 };
                let s = Trace::start_child(p, 0, \"x\");
                Trace::emit_ok(sink s, 0);
                0
            }",
            TraceRunError::InvalidContext,
        ),
    ];
    for (source, expected) in cases {
        let c = checked_source(source);
        let art = compile(
            &c.world,
            &WasmOptions {
                effects: EffectLowering::Portable,
                ..WasmOptions::default()
            },
        )
        .unwrap();
        let err = run_traced_wasm(&c.world, &art, TraceConfig::default()).unwrap_err();
        assert_eq!(err, expected, "{source}");
    }
}
