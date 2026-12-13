//! Self-hosting SH5 lane 18 (#1341). Part 1: the head of the extracted Lean
//! module (`src/lean.rs` `extract_report` up to the source functions: the
//! prelude, the divergence class, the arithmetic simp set, the ADT groups
//! with their recursive-structure getters, the effect classes and their
//! CPS lifts, and the `Fail` models) in Vesper
//! (`packages/vesper-lean-extract`), compared byte for byte with Rust.
//!
//! The head does not read function bodies, so the Rust side extracts each
//! corpus world with its functions removed: that is exactly the head, and
//! for every world whose full extraction succeeds it is checked to be a
//! prefix of the full module's declarations.
//!
//! The input is the harness encoding of the world (lane 4) followed by the
//! effect section ([`effect_task`]), which `read_effects` in
//! `packages/vesper-lean-extract/src/input.ves` decodes.
//!
//! Part 2: the CFG extractor (`lean_ir::extract_function_nodes`), per
//! source function, against `lean::cfg_function_nodes` over the corpus and
//! the Vesper programs of the Lean tests ([`cfg_input`] is the input).

#[path = "common/check_harness.rs"]
mod check_harness;
#[path = "common/check_words.rs"]
mod check_words;
#[path = "common/ir_lower_words.rs"]
mod ir_lower_words;
#[path = "common/ir_words.rs"]
mod ir_words;
#[path = "common/lean_refinement.rs"]
mod lean_refinement;
#[path = "common/lean_words.rs"]
mod lean_words;

use check_harness::*;
use lean_words::*;
use std::sync::OnceLock;
use vesper::ast::{Adt, Effect, Effects, Field, Mode, Pass, Type, Variant};
use vesper::check::World;
use vesper::ir::Program;
use vesper_lean_syntax::{Declaration, Module};

/// The effect section: per effect of `world.effects` (name order), its
/// name, generic names, and per operation its name, parameters (pass and
/// type) and result type.
fn effect_task(enc: &mut Enc, tail: &mut Vec<u64>, world: &World) {
    tail.push(world.effects.len() as u64);
    for e in world.effects.values() {
        tail.push(enc.name(&e.name));
        tail.push(e.generics.len() as u64);
        for g in &e.generics {
            tail.push(enc.name(&g.name));
        }
        tail.push(e.ops.len() as u64);
        for op in &e.ops {
            tail.push(enc.name(&op.name));
            tail.push(op.params.len() as u64);
            for p in &op.params {
                tail.push(pass_word(p.pass));
                tail.push(enc.ty(&p.ty));
            }
            tail.push(enc.ty(&op.result));
        }
    }
}

pub fn head_input(world: &World) -> Vec<u8> {
    encode(world, |enc, tail| effect_task(enc, tail, world))
}

/// The world without its functions: what `extract_report` builds before the
/// first function (nothing after the head reads ADTs or effects only).
fn head_world(world: &World) -> World {
    let mut w = world.clone();
    w.functions.clear();
    w.function_results.clear();
    w
}

/// Rust's head text: the module, or `error: <message>`.
fn rust_text(world: &World) -> String {
    match vesper::lean::extract(&head_world(world)) {
        Ok(text) => text,
        Err(e) => format!("error: {e}\n"),
    }
}

const EXTRACTOR_STACK_BYTES: usize = 32 * 1024 * 1024;

// The package checker and native compiler recurse through the extractor's
// Vesper functions. Any test can be the first to initialize a JIT entry.
fn compile_entry(name: &'static str, optimize: bool) -> Entry {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(move || {
            let package = PACKAGE.get_or_init(|| Package::load("packages/vesper-lean-extract"));
            package.entry(name, optimize)
        })
        .expect("start Lean extractor compilation")
        .join()
        .expect("compile Lean extractor JIT entry")
}

fn entry(optimize: bool) -> &'static Entry {
    static ON: OnceLock<Entry> = OnceLock::new();
    static OFF: OnceLock<Entry> = OnceLock::new();
    let cell = if optimize { &ON } else { &OFF };
    cell.get_or_init(|| compile_entry("extract_head", optimize))
}

fn vesper_text(world: &World, optimize: bool) -> String {
    entry(optimize).text(&head_input(world))
}

fn namespace(m: &Module) -> &[Declaration] {
    match m.declarations.last() {
        Some(Declaration::Namespace { declarations, .. }) => declarations,
        _ => panic!("extracted module ends with its namespace"),
    }
}

// The shared diagnostic helper compares lines and ignores a final newline.
// Extraction parity includes every byte of the generated files.
fn exact_difference(rust: &str, vesper: &str) -> Option<String> {
    (rust != vesper).then(|| {
        first_difference(rust, vesper).unwrap_or_else(|| {
            format!(
                "different line endings ({} vs {} bytes)",
                rust.len(),
                vesper.len()
            )
        })
    })
}

fn named(n: &str, args: Vec<Type>) -> Type {
    Type::Named(n.into(), args)
}

fn function(params: Vec<(Pass, Type)>, result: Type, effects: Effects) -> Type {
    Type::Function {
        params,
        result: Box::new(result),
        effects,
        mode: Mode::Copy,
    }
}

fn io() -> Effects {
    Effects {
        instances: vec![Effect {
            label: None,
            name: "Fail".into(),
            args: vec![named("u8", vec![])],
        }],
        tail: None,
    }
}

/// A world with one extra structure (or enum) `name` whose fields have the
/// types `fields`.
fn with_adt(base: &World, name: &str, is_enum: bool, fields: Vec<Type>) -> World {
    let mut w = base.clone();
    let fields: Vec<Field> = fields
        .into_iter()
        .enumerate()
        .map(|(i, ty)| Field {
            name: format!("x{i}"),
            ty,
            modality: None,
            temperature: None,
        })
        .collect();
    w.adts.insert(
        name.into(),
        Adt {
            name: name.into(),
            mode: Mode::Copy,
            generics: vec![],
            variants: vec![Variant {
                name: if is_enum { "A".into() } else { name.into() },
                fields,
                named: true,
            }],
            is_enum,
            tile_width: None,
            wire: false,
            span: 1..2,
        },
    );
    w
}

/// Mutants of the corpus's first world with effects: the refusals the head
/// can raise (128-bit fields, rows, effectful function fields, names Lean
/// cannot spell) and the type shapes the corpus rarely has (function fields
/// with `inout` parameters, results, tiled sequences, nested tuples).
fn mutants() -> Vec<(String, World)> {
    let base = &first_corpus_case(|c| !c.world.effects.is_empty() && !c.world.adts.is_empty())
        .expect("a corpus world with effects")
        .world;
    let u8_ = || named("u8", vec![]);
    let cases: Vec<(&str, World)> = vec![
        (
            "i128 field",
            with_adt(base, "Wide", false, vec![named("i128", vec![])]),
        ),
        (
            "u128 enum field",
            with_adt(base, "Wide", true, vec![u8_(), named("u128", vec![])]),
        ),
        (
            "row field",
            with_adt(base, "Rowed", false, vec![Type::Row(io())]),
        ),
        (
            "effectful function field",
            with_adt(
                base,
                "Cb",
                false,
                vec![function(vec![(Pass::In, u8_())], u8_(), io())],
            ),
        ),
        (
            "function fields",
            with_adt(
                base,
                "Cb",
                false,
                vec![
                    function(
                        vec![(Pass::Inout, u8_()), (Pass::In, named("i32", vec![]))],
                        named("bool", vec![]),
                        Effects::default(),
                    ),
                    function(vec![], Type::Tuple(vec![u8_()]), Effects::default()),
                    function(
                        vec![(Pass::Sink, Type::Tuple(vec![]))],
                        Type::IntLiteral(-3),
                        Effects::default(),
                    ),
                ],
            ),
        ),
        (
            "result and tiled fields",
            with_adt(
                base,
                "Shapes",
                true,
                vec![
                    named("Result", vec![u8_(), named("String", vec![])]),
                    named("TiledSeq", vec![named("f32", vec![]), Type::IntLiteral(4)]),
                    Type::Tuple(vec![
                        u8_(),
                        Type::Tuple(vec![named("usize", vec![]), Type::Infer]),
                    ]),
                    Type::IntLiteral(i64::MAX as i128 + 1),
                ],
            ),
        ),
        (
            "unspellable name",
            with_adt(base, "A«B", false, vec![u8_()]),
        ),
        // Rust checks the declaration's name before its field types.
        (
            "unspellable name and i128 field",
            with_adt(base, "A«B", false, vec![named("i128", vec![])]),
        ),
        ("unspellable enum and u128 field", {
            let mut w = with_adt(base, "E«", true, vec![named("u128", vec![])]);
            w.adts.get_mut("E«").unwrap().variants[0].name = "V»".into();
            w
        }),
        ("unspellable variant and u128 field", {
            let mut w = with_adt(base, "Ev", true, vec![named("u128", vec![])]);
            w.adts.get_mut("Ev").unwrap().variants[0].name = "V»".into();
            w
        }),
        (
            "unspellable field type",
            with_adt(base, "Ok", false, vec![named("T\u{202e}", vec![])]),
        ),
    ];
    cases.into_iter().map(|(n, w)| (n.to_owned(), w)).collect()
}

#[test]
fn mutants_match_rust() {
    let mut bad = 0;
    let mut refused = 0;
    for (name, world) in mutants() {
        let r = rust_text(&world);
        let v = vesper_text(&world, true);
        refused += r.starts_with("error: ") as usize;
        eprintln!(
            "lean head mutant {name}: {}",
            v.lines()
                .find(|l| l.starts_with("error") || l.contains("x0"))
                .unwrap_or("")
        );
        if let Some(d) = exact_difference(&r, &v) {
            bad += 1;
            eprintln!("lean head mutant {name} differs at {d}");
        }
    }
    eprintln!(
        "lean head: {} mutants, {refused} refused by Rust, {bad} differ",
        mutants().len()
    );
    assert!(refused >= 9);
    assert_eq!(bad, 0);
}

/// The extractor's refusal of an effectful function type with no ambient
/// monad (src/lean_nodes.rs).
const HEAD_NEEDS_MONAD: &str = "effectful function type needs an ambient Lean monad";

/// The head of every world whose full extraction succeeds is the first
/// declarations of the full module: removing the functions changes nothing
/// before them.
fn head_is_a_prefix_of_the_full_module(c: &Case) -> bool {
    let module = vesper::lean::extract_module(&c.world).unwrap();
    let head = match vesper::lean::extract_module(&head_world(&c.world)) {
        Ok(head) => head,
        // Only the functions supply the ambient callback monad.
        Err(e) if e == HEAD_NEEDS_MONAD => return false,
        Err(e) => panic!("{}: {e}", c.name),
    };
    let (h, f) = (namespace(&head), namespace(&module));
    assert!(h.len() <= f.len(), "{}", c.name);
    assert_eq!(h, &f[..h.len()], "{}", c.name);
    true
}

/// ABBA timing of the head, Rust against Vesper
/// (`CHECK_HARNESS_SPEED=1 cargo test --release --test
/// self_host_lean_extract abba -- --ignored --nocapture`).
#[test]
#[ignore]
fn abba_head() {
    if !speed() {
        return;
    }
    let cases: Vec<(World, Vec<u8>)> = corpus()
        .iter()
        .map(|c| (head_world(&c.world), head_input(&c.world)))
        .collect();
    let e = entry(true);
    abba(
        "lean head",
        &mut || {
            time(|| {
                for (w, _) in &cases {
                    std::hint::black_box(vesper::lean::extract(w).ok());
                }
            })
        },
        &mut || {
            time(|| {
                for (_, input) in &cases {
                    std::hint::black_box(e.text(input));
                }
            })
        },
    );
}

/// Per source function with IR (name order), `fn <name>` and what the CFG
/// extractor gives: `none` (the structured extractor's function), the
/// error, or the definitions as a module without imports.
fn rust_cfg_text(world: &World) -> String {
    let prepared = match vesper::lean::generator_callback_world(world) {
        Ok(prepared) => prepared,
        Err(error) => return format!("error: {error}\n"),
    };
    let world = prepared.as_ref().unwrap_or(world);
    let mut out = String::new();
    for (name, r) in vesper::lean::cfg_function_nodes(world, &vesper::ir::lower_world(world)) {
        out.push_str(&format!("fn {name}\n"));
        match r {
            None => out.push_str("none\n"),
            Some(Err(e)) => out.push_str(&format!("error: {e}\n")),
            Some(Ok(declarations)) => match (Module {
                imports: vec![],
                declarations,
            })
            .render()
            {
                Ok(text) => out.push_str(&text),
                Err(e) => out.push_str(&format!("error: {e}\n")),
            },
        }
    }
    out
}

fn cfg_entry(optimize: bool) -> &'static Entry {
    static ON: OnceLock<Entry> = OnceLock::new();
    static OFF: OnceLock<Entry> = OnceLock::new();
    let cell = if optimize { &ON } else { &OFF };
    cell.get_or_init(|| compile_entry("extract_cfg_functions", optimize))
}

/// Vesper's text for [`rust_cfg_text`], or `None` when the input format
/// cannot hold the program (a literal over 64 bits).
fn vesper_cfg_text(world: &World, optimize: bool) -> Option<String> {
    cfg_input(world).map(|input| cfg_entry(optimize).text(&input))
}

/// The string literals of a Rust test file (plain and raw), unescaped.
fn string_literals(src: &str) -> Vec<String> {
    let b = src.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b[i] == b'\'' {
            // a char literal such as '"' or '\\'
            if let Some(end) = src[i + 1..].find('\'').filter(|e| *e <= 4) {
                i += end + 2;
                continue;
            }
        }
        if b[i] == b'r' && (b.get(i + 1) == Some(&b'"') || b.get(i + 1) == Some(&b'#')) {
            let mut j = i + 1;
            let mut hashes = 0;
            while b.get(j) == Some(&b'#') {
                hashes += 1;
                j += 1;
            }
            if b.get(j) == Some(&b'"') {
                let close = format!("\"{}", "#".repeat(hashes));
                if let Some(end) = src[j + 1..].find(&close) {
                    out.push(src[j + 1..j + 1 + end].to_owned());
                    i = j + 1 + end + close.len();
                    continue;
                }
            }
        }
        if b[i] == b'"' {
            let mut text = String::new();
            let mut j = i + 1;
            let chars: Vec<char> = src[j..].chars().take(1 << 20).collect();
            let mut k = 0;
            let mut ok = false;
            while k < chars.len() {
                let c = chars[k];
                if c == '"' {
                    ok = true;
                    break;
                }
                if c == '\\' {
                    k += 1;
                    match chars.get(k) {
                        Some('n') => text.push('\n'),
                        Some('t') => text.push('\t'),
                        Some('0') => text.push('\0'),
                        Some('\\') => text.push('\\'),
                        Some('"') => text.push('"'),
                        Some('\'') => text.push('\''),
                        Some('\n') => {
                            while chars.get(k + 1).is_some_and(|c| c.is_whitespace()) {
                                k += 1;
                            }
                        }
                        Some(c) => {
                            text.push('\\');
                            text.push(*c);
                        }
                        None => {}
                    }
                } else {
                    text.push(c);
                }
                k += 1;
            }
            j += chars[..k.min(chars.len())]
                .iter()
                .map(|c| c.len_utf8())
                .sum::<usize>();
            if ok {
                out.push(text);
            }
            i = j + 1;
            continue;
        }
        i += 1;
    }
    out
}

/// The Vesper programs in the Lean tests (tests/lean*.rs) and the tiled
/// sequence tests (tests/tiled.rs) that check without diagnostics: they
/// reach forms the corpus rarely has (closures, tiled operations, state
/// calls).
fn test_sources() -> &'static [(String, World)] {
    static SOURCES: OnceLock<Vec<(String, World)>> = OnceLock::new();
    SOURCES.get_or_init(|| {
        let mut files: Vec<_> = std::fs::read_dir(repo().join("tests"))
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    (n.starts_with("lean") || n == "tiled.rs") && n.ends_with(".rs")
                })
            })
            .collect();
        files.sort();
        let quiet = quiet_panics();
        let mut out = vec![];
        for f in files {
            let src = std::fs::read_to_string(&f).unwrap();
            for (k, text) in string_literals(&src).into_iter().enumerate() {
                if !text.contains("fn ") {
                    continue;
                }
                let r = std::panic::catch_unwind(|| {
                    let parsed = vesper::parser::parse(&text);
                    if !parsed.diagnostics.is_empty() {
                        return None;
                    }
                    let checked = vesper::check::check(&parsed.module);
                    checked.diagnostics.is_empty().then_some(checked.world)
                });
                if let Ok(Some(world)) = r {
                    let name = format!("{}#{k}", f.file_name().unwrap().to_string_lossy());
                    out.push((name, world));
                }
            }
        }
        drop(quiet);
        out
    })
}

/// A world with source function `from` renamed `to` (its IR follows).
fn renamed(world: &World, from: &str, to: &str) -> World {
    let mut w = world.clone();
    if let Some(mut f) = w.functions.remove(from) {
        f.name = to.into();
        w.functions.insert(to.into(), f);
    }
    w
}

/// Mutants for the refusals' order: names Lean cannot spell on functions
/// whose types it also refuses.
fn cfg_mutants() -> Vec<(String, World)> {
    let sources = [
        "fn wide() -> i128 { 1 }",
        "fn wide(x: i128) -> u8 { 1 }",
        "fn wide(x: u8) -> u8 { let y: u128 = 2; x }",
        "fn wide(inout x: u8, y: u8) -> i128 { x = y; 1 }",
        "fn plain(x: u8) -> u8 { x }",
        // Tiled sequence operations (the corpus has none on the CFG path).
        "tiled(8) copy struct P { hot m: u64, cold c: u8, }
         fn mk() -> TiledSeq[P] { TiledSeq::new[P]() }
         fn cap(n: u64) -> TiledSeq[P] { TiledSeq::with_capacity[P](n) }
         fn n(in s: TiledSeq[P]) -> u64 { s.len() }
         fn tiles(in s: TiledSeq[P]) -> u64 { s.tile_count() }
         fn put(inout s: TiledSeq[P], p: P) { s.push(p); }
         fn cs(inout s: TiledSeq[P]) { s.col_set[@m](0, 5); }
         fn st(inout s: TiledSeq[P], p: P) { s.set(0, p); }
         fn cg(in s: TiledSeq[P]) -> u64 { s.col_get[@m](0) }
         fn g(in s: TiledSeq[P]) -> P { s.get(0) }",
        // The structured extractor: sequence operations keep these off the CFG path.
        "tiled(8) copy struct P { hot m: u64, cold c: u8, }
         fn cs(inout s: TiledSeq[P], in v: ChunkSeq[u64]) { s.col_set[@m](0, v.len()); }
         fn cg(in s: TiledSeq[P], in v: ChunkSeq[u64]) -> bool { s.col_get[@m](0) == v.len() }",
        "copy struct Q { a: u64, b: u64, }
         fn rp(q: Q, in v: ChunkSeq[u64]) -> bool { let Q { a, b } = q; a == v.len() }",
        // A handler nested in an operation clause of the same operation:
        // the outer computation's `inc` is the outer clause's.
        "linear effect Inc { fn inc(inout x: i64); }
         fn main() -> i64 {
             let mut x = 40;
             handle Inc in { Inc::inc(inout x); x } with {
                 return n => n,
                 inc(n, k) => {
                     let mut z = 1;
                     let w = handle Inc in { Inc::inc(inout z); z } with {
                         return m => m,
                         inc(m, j) => { m = wrapping_add(m, 3); j(()) },
                     };
                     n = wrapping_add(n, w);
                     k(())
                 },
             }
         }",
        // Contracts: pure, stated precondition, Fail labels, recursion
        // (fuel), generics, inout state and refused shapes.
        "fn f(x: u64) -> u64 { x } fn requires_f(x: u64) -> bool { x > 1 } fn ensures_f(x: u64, r: u64) -> bool { r == x } fn main() -> u64 { 0 }",
        "fn f(x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 } fn ensures_f(x: u64, r: u64) -> bool { r > x } fn main() -> u64 { 0 }",
        "fn f(n: u64) -> u64 eff [left: Fail[u64], right: Fail[bool]] { n } fn ensures_f(n: u64, r: u64) -> bool { r == n } fn main() -> u64 { 0 }",
        "fn down(n: u64) -> u64 { if n == 0 { 0 } else { down(wrapping_sub(n, 1)) } } fn ensures_down(n: u64, r: u64) -> bool { r == 0 } fn main() -> u64 { down(3) }",
        "fn ev(n: u64) -> bool { if n == 0 { true } else { od(wrapping_sub(n, 1)) } } fn od(n: u64) -> bool { if n == 0 { false } else { ev(wrapping_sub(n, 1)) } } fn ensures_ev(n: u64, r: bool) -> bool { true } fn main() -> u64 { 0 }",
        "fn pick[T: mod copy](x: T, y: T) -> T { x } fn ensures_pick[U: mod copy](x: U, y: U, r: U) -> bool { true } fn main() -> u64 { 0 }",
        "fn replace[T](inout x: u64, value: u64) -> u64 { let old = x; x = value; old } fn ensures_replace[U](before: u64, value: u64, result: u64, after: u64) -> bool { result == before && after == value } fn main() -> u64 { 0 }",
        "fn bad_reset(inout x: u64) { x = 0; } fn ensures_bad_reset(before: u64, result: (), after: u64) -> bool { after == before } fn main() -> u64 { 42 }",
        "fn f(x: u64) -> u64 { x } fn ensures_f(x: u64) -> bool { true } fn main() -> u64 { 0 }",
        "fn f(x: u64) -> u64 { x } fn ensures_f(x: u64, r: u64) -> u64 { r } fn main() -> u64 { 0 }",
        "fn f(x: u64) -> u64 { x } fn ensures_f(x: u64, r: u64) -> bool eff [Fail[ArithOverflow]] { r + 1 > x } fn main() -> u64 { 0 }",
        "fn f[T](x: T) -> bool { true } fn requires_f(x: u64) -> bool { true } fn ensures_f[U](x: U, result: bool) -> bool { true } fn main() -> u64 { 0 }",
        "fn apply(sink f: fn(u64) -> u64, x: u64) -> u64 { f(x) } fn spin(n: u64) -> u64 { if n == 0 { 0 } else { apply(spin, wrapping_sub(n, 1)) } } fn ensures_spin(n: u64, r: u64) -> bool { true } fn main() -> u64 { 0 }",
    ];
    let mut out = vec![];
    for src in sources {
        let parsed = vesper::parser::parse(src);
        assert!(parsed.diagnostics.is_empty(), "{src}");
        let checked = vesper::check::check(&parsed.module);
        assert!(
            checked.diagnostics.is_empty(),
            "{src}: {:?}",
            checked.diagnostics
        );
        let name = checked.world.functions.keys().next().unwrap().clone();
        out.push((src.to_owned(), checked.world.clone()));
        for bad in ["«", "\u{202e}"] {
            out.push((
                format!("{src} renamed with {bad:?}"),
                renamed(&checked.world, &name, &format!("{name}{bad}")),
            ));
        }
    }
    out
}

#[test]
fn cyclic_generator_cfg_matches_rust() {
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(|| {
            let parsed = vesper::parser::parse(
                "gen fn items(start: i64) -> i64 {
                     let mut value: i64 = start;
                     while value < 22 {
                         if value == 21 { return; }
                         yield value;
                         value = wrapping_add(value, 1);
                     }
                 }
                 fn finish(inout state: i64, early: bool) -> i64 {
                     state = wrapping_add(state, 20);
                     if early { return 22; }
                     state = 100;
                     0
                 }
                 fn main() -> Option[i64] {
                     let mut state: i64 = 0;
                     let offset = finish(inout state, true);
                     let mut source = items(wrapping_sub(offset, 2));
                     source.next()
                 }",
            );
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let checked = vesper::check::check(&parsed.module);
            assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
            let rust = rust_cfg_text(&checked.world);
            assert!(rust.contains("partial def «$block__generator_frame_items::next"));
            if let Some(port) = vesper_cfg_text(&checked.world, true) {
                assert_eq!(exact_difference(&rust, &port), None);
            }
        })
        .expect("start cyclic extraction test")
        .join()
        .expect("check cyclic extraction");
}

#[test]
fn linear_generator_cfg_matches_rust() {
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(|| {
            let source = include_str!("fixtures/lean_extract/linear_generator.ves");
            let parsed = vesper::parser::parse(source);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let checked = vesper::check::check(&parsed.module);
            assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
            let rust = rust_cfg_text(&checked.world);
            assert!(rust.contains("partial def «$block__generator_frame_tickets::next"));
            assert!(rust.contains("generator continuation is not idle"));
            let port = vesper_cfg_text(&checked.world, true).expect("encode linear generator CFG");
            assert_eq!(exact_difference(&rust, &port), None);
        })
        .expect("start linear generator extraction test")
        .join()
        .expect("check linear generator extraction");
}

#[test]
fn effectful_generator_extraction_matches_rust() {
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(|| {
            for (source, frames, evidence) in [
                (
                    include_str!("fixtures/lean_extract/generator_residual_callback.ves"),
                    &["readings"][..],
                    "$generator_invoke_",
                ),
                (
                    include_str!("fixtures/lean_extract/generator_residual_helper.ves"),
                    &["readings"][..],
                    "«fetch$mono$",
                ),
                (
                    include_str!("fixtures/lean_extract/generator_labeled_row.ves"),
                    &["readings", "checked"][..],
                    "(«self» := «$cap1»)",
                ),
                (
                    include_str!("fixtures/lean_extract/generator_open_row.ves"),
                    &["readings", "single"][..],
                    "let _ ← («$sync» «$generator_self»)",
                ),
                (
                    include_str!("fixtures/lean_extract/failing_generator.ves"),
                    &["values", "delegated"][..],
                    "let _ ← («$sync» «$generator_self»)",
                ),
                (
                    include_str!("fixtures/lean_extract/generator_effect_row.ves"),
                    &["samples", "readings"][..],
                    "let _ ← («$sync» «$generator_self»)",
                ),
            ] {
                let parsed = vesper::parser::parse(source);
                assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
                let checked = vesper::check::check(&parsed.module);
                assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
                let rust = rust_cfg_text(&checked.world);
                for frame in frames {
                    assert!(rust.contains(&format!(
                        "partial def «$block__generator_frame_{frame}::next"
                    )));
                }
                assert!(rust.contains(evidence), "missing {evidence} in {rust}");
                let port =
                    vesper_cfg_text(&checked.world, true).expect("encode effectful generator CFG");
                assert_eq!(exact_difference(&rust, &port), None);
                let rust = rust_module_text(&checked.world);
                let port = vesper_module_text(&checked.world, true)
                    .expect("encode effectful generator module");
                assert_eq!(exact_difference(&rust, &port), None);
            }
        })
        .expect("start effectful generator extraction test")
        .join()
        .expect("check effectful generator extraction");
}

#[test]
fn scoped_generator_row_dictionary_selection_matches_rust() {
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(|| {
            for source in [
                include_str!("fixtures/bounded_generics/generator_scoped_rows.ves"),
                include_str!("fixtures/bounded_generics/generator_scoped_shadow.ves"),
            ] {
                let parsed = vesper::parser::parse(source);
                assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
                let checked = vesper::check::check(&parsed.module);
                assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
                let rust = rust_module_text(&checked.world);
                assert!(rust.starts_with("import"), "{rust}");
                let port =
                    vesper_module_text(&checked.world, true).expect("encode scoped generator");
                assert_eq!(exact_difference(&rust, &port), None);
                let input = lowering_input_full(&checked.world)
                    .expect("encode scoped generator for lowering");
                let lowered = module_from_lowering_entry(true).text(&input);
                assert_eq!(exact_difference(&rust, &lowered), None);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn generator_try_extraction_matches_rust() {
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(|| {
            let source = include_str!("fixtures/lean_extract/generator_try.ves");
            let parsed = vesper::parser::parse(source);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let checked = vesper::check::check(&parsed.module);
            assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
            let rust = rust_cfg_text(&checked.world);
            assert!(rust.contains("partial def «$block__generator_frame_items::next"));
            assert!(rust.contains("(_root_.«Except».«error» «$error»)"));
            let port = vesper_cfg_text(&checked.world, true).expect("encode generator try CFG");
            assert_eq!(exact_difference(&rust, &port), None);
            let rust = rust_module_text(&checked.world);
            let port =
                vesper_module_text(&checked.world, true).expect("encode generator try module");
            assert_eq!(exact_difference(&rust, &port), None);
        })
        .expect("start generator try extraction test")
        .join()
        .expect("check generator try extraction");
}

#[test]
fn generator_division_extraction_matches_rust() {
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(|| {
            let source = include_str!("fixtures/lean_extract/generator_division.ves");
            let parsed = vesper::parser::parse(source);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let checked = vesper::check::check(&parsed.module);
            assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
            let rust = rust_cfg_text(&checked.world);
            assert!(rust.contains("partial def «$block__generator_frame_values::next"));
            assert_eq!(
                rust.matches("«Effect_Fail».«raise» «RuntimeError».«DivisionByZero»")
                    .count(),
                2
            );
            let port =
                vesper_cfg_text(&checked.world, true).expect("encode generator division CFG");
            assert_eq!(exact_difference(&rust, &port), None);
            let rust = rust_module_text(&checked.world);
            let port =
                vesper_module_text(&checked.world, true).expect("encode generator division module");
            assert_eq!(exact_difference(&rust, &port), None);
        })
        .expect("start generator division extraction test")
        .join()
        .expect("check generator division extraction");
}

#[test]
fn generator_overflow_extraction_matches_rust() {
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(|| {
            for (source, checks) in [
                (
                    include_str!("fixtures/lean_extract/generator_overflow.ves"),
                    3,
                ),
                (
                    include_str!("fixtures/lean_extract/generator_negation.ves"),
                    1,
                ),
                (
                    include_str!("fixtures/lean_extract/generator_narrowing.ves"),
                    4,
                ),
            ] {
                let parsed = vesper::parser::parse(source);
                assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
                let checked = vesper::check::check(&parsed.module);
                assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
                let rust = rust_cfg_text(&checked.world);
                assert!(rust.contains("partial def «$block__generator_frame_values::next"));
                assert_eq!(
                    rust.matches("«Effect_Fail».«raise» «ArithOverflow».«mk»")
                        .count(),
                    checks
                );
                let port =
                    vesper_cfg_text(&checked.world, true).expect("encode generator overflow CFG");
                assert_eq!(exact_difference(&rust, &port), None);
                let rust = rust_module_text(&checked.world);
                let port = vesper_module_text(&checked.world, true)
                    .expect("encode generator overflow module");
                assert_eq!(exact_difference(&rust, &port), None);
            }
        })
        .expect("start generator overflow extraction test")
        .join()
        .expect("check generator overflow extraction");
}

#[test]
fn generator_integer_casts_extraction_matches_rust() {
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(|| {
            for (source, clamps) in [
                (
                    include_str!("fixtures/lean_extract/generator_integer_casts.ves"),
                    0,
                ),
                (
                    include_str!("fixtures/lean_extract/generator_saturating_casts.ves"),
                    9,
                ),
            ] {
                let parsed = vesper::parser::parse(source);
                assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
                let checked = vesper::check::check(&parsed.module);
                assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
                let rust = rust_cfg_text(&checked.world);
                assert!(rust.contains("partial def «$block__generator_frame_values::next"));
                assert!(rust.contains("_root_.«UInt64».«ofInt»"));
                assert!(rust.contains("_root_.«Int8».«ofInt»"));
                assert_eq!(rust.matches("_root_.«Max».«max»").count(), clamps);
                assert_eq!(rust.matches("_root_.«Min».«min»").count(), clamps);
                assert!(!rust.contains("$sync"));
                let port =
                    vesper_cfg_text(&checked.world, true).expect("encode generator cast CFG");
                assert_eq!(exact_difference(&rust, &port), None);
                let rust = rust_module_text(&checked.world);
                let port =
                    vesper_module_text(&checked.world, true).expect("encode generator cast module");
                assert_eq!(exact_difference(&rust, &port), None);
            }
        })
        .expect("start generator cast extraction test")
        .join()
        .expect("check generator cast extraction");
}

#[test]
fn cfg_functions_match_rust_on_test_sources() {
    let mut bad = 0;
    let mut cases = test_sources().to_vec();
    cases.extend(cfg_mutants());
    let (mut functions, mut taken) = (0, 0);
    let (mut lambdas, mut tiled, mut names) = (0, 0, 0);
    for (name, world) in &cases {
        let r = rust_cfg_text(world);
        lambdas += r.matches("partial def «$lambda").count();
        tiled += r.matches("«Array».«emptyWithCapacity»").count()
            + r.matches("«Array».«setIfInBounds»").count()
            + r.matches("«Array».«push»").count();
        names += r.matches("error: unsupported Lean name").count();
        functions += r.lines().filter(|l| l.starts_with("fn ")).count();
        taken += r.lines().filter(|l| l.starts_with("fn ")).count()
            - r.lines().filter(|l| *l == "none").count();
        let v =
            vesper_cfg_text(world, true).unwrap_or_else(|| panic!("{name}: unencodable program"));
        if let Some(d) = exact_difference(&r, &v) {
            bad += 1;
            if bad <= 8 {
                eprintln!("lean cfg {name} differs at {d}");
            }
        }
    }
    eprintln!(
        "lean cfg: {} test programs and mutants, {functions} functions, {taken} taken ({lambdas} lifted closure definitions, {tiled} tiled operations, {names} name refusals), {bad} differ",
        cases.len()
    );
    assert!(names >= 4 && tiled >= 5 && lambdas > 0);
    assert_eq!(bad, 0);
}

/// ABBA timing of the CFG extractor over the corpus's lowered programs,
/// Rust against Vesper (`CHECK_HARNESS_SPEED=1 cargo test --release --test
/// self_host_lean_extract abba_cfg -- --ignored --nocapture`).
#[test]
#[ignore]
fn abba_cfg() {
    if !speed() {
        return;
    }
    let cases: Vec<(World, Program, Vec<u8>)> = corpus()
        .iter()
        .filter_map(|c| {
            let input = cfg_input(&c.world)?;
            Some((c.world.clone(), vesper::ir::lower_world(&c.world), input))
        })
        .collect();
    let e = cfg_entry(true);
    abba(
        "lean cfg",
        &mut || {
            time(|| {
                for (w, p, _) in &cases {
                    std::hint::black_box(vesper::lean::cfg_function_nodes(w, p));
                }
            })
        },
        &mut || {
            time(|| {
                for (_, _, input) in &cases {
                    std::hint::black_box(e.text(input));
                }
            })
        },
    );
}

/// Per source function with IR (name order), `fn <name>` and what the
/// structured extractor gives over `Id`: `none` (the CFG extractor's, or a
/// function that needs the ambient monad), the error, or the definition as
/// a module without imports.
fn rust_structured_text(world: &World) -> String {
    let prepared = match vesper::lean::generator_callback_world(world) {
        Ok(prepared) => prepared,
        Err(error) => return format!("error: {error}\n"),
    };
    let world = prepared.as_ref().unwrap_or(world);
    let mut out = String::new();
    for (name, r) in vesper::lean::structured_function_nodes(world, &vesper::ir::lower_world(world))
    {
        out.push_str(&format!("fn {name}\n"));
        match r {
            None => out.push_str("none\n"),
            Some(Err(e)) => out.push_str(&format!("error: {e}\n")),
            Some(Ok(d)) => match (Module {
                imports: vec![],
                declarations: vec![Declaration::Definition(d)],
            })
            .render()
            {
                Ok(text) => out.push_str(&text),
                Err(e) => out.push_str(&format!("error: {e}\n")),
            },
        }
    }
    out
}

fn structured_entry(optimize: bool) -> &'static Entry {
    static ON: OnceLock<Entry> = OnceLock::new();
    static OFF: OnceLock<Entry> = OnceLock::new();
    let cell = if optimize { &ON } else { &OFF };
    cell.get_or_init(|| compile_entry("extract_structured_functions", optimize))
}

/// Vesper's text for [`rust_structured_text`] (with `skip` for what the
/// port does not cover yet), or `None` when the input cannot hold the
/// program.
fn vesper_structured_text(world: &World, optimize: bool) -> Option<String> {
    cfg_input_with(world, true).map(|input| structured_entry(optimize).text(&input))
}

/// The per-function chunks of a `fn <name>` text.
fn chunks(text: &str) -> Vec<&str> {
    let mut starts: Vec<usize> = vec![];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.starts_with("fn ") {
            starts.push(at);
        }
        at += line.len();
    }
    starts
        .iter()
        .enumerate()
        .map(|(i, &s)| &text[s..starts.get(i + 1).copied().unwrap_or(text.len())])
        .collect()
}

#[test]
fn structured_functions_match_rust_on_test_sources() {
    let mut bad = 0;
    let mut cases = test_sources().to_vec();
    cases.extend(cfg_mutants());
    let (mut generated, mut errors) = (0, 0);
    for (name, world) in &cases {
        let r = rust_structured_text(world);
        for chunk in chunks(&r) {
            match chunk.lines().nth(1) {
                Some("none") => {}
                Some(l) if l.starts_with("error: ") => errors += 1,
                _ => generated += 1,
            }
        }
        let v = vesper_structured_text(world, true)
            .unwrap_or_else(|| panic!("{name}: unencodable program"));
        if let Some(d) = exact_difference(&r, &v) {
            bad += 1;
            if bad <= 8 {
                eprintln!("lean structured {name} differs at {d}");
            }
        }
    }
    eprintln!(
        "lean structured: {} test programs and mutants, {generated} generated, {errors} refused, {bad} differ",
        cases.len()
    );
    assert!(generated > 0);
    assert_eq!(bad, 0);
}

/// ABBA timing of the structured extractor (with the CFG gate both sides
/// run first) over the corpus (`CHECK_HARNESS_SPEED=1 cargo test --release
/// --test self_host_lean_extract abba_structured -- --ignored --nocapture`).
#[test]
#[ignore]
fn abba_structured() {
    if !speed() {
        return;
    }
    let cases: Vec<(World, Program, Vec<u8>)> = corpus()
        .iter()
        .filter_map(|c| {
            let input = cfg_input_with(&c.world, true)?;
            Some((c.world.clone(), vesper::ir::lower_world(&c.world), input))
        })
        .collect();
    let e = structured_entry(true);
    abba(
        "lean structured",
        &mut || {
            time(|| {
                for (w, p, _) in &cases {
                    std::hint::black_box(vesper::lean::structured_function_nodes(w, p));
                }
            })
        },
        &mut || {
            time(|| {
                for (_, _, input) in &cases {
                    std::hint::black_box(e.text(input));
                }
            })
        },
    );
}

// ----- part 3c: the whole module ------------------------------------------------

/// The functions in the `-- contracts` section of a module text.
fn contract_count(text: &str) -> usize {
    text.split_once("-- contracts\n")
        .map_or(0, |(_, rest)| rest.lines().count())
}

/// Whether the world states a contract (`ensures_f` for a function `f`).
fn has_contract(world: &World) -> bool {
    world.functions.keys().any(|n| {
        n.strip_prefix("ensures_")
            .is_some_and(|f| world.functions.contains_key(f))
    })
}

/// `lean::extract_report`: the module, `-- proof` and the proof module,
/// `-- omitted` and the omitted executable definitions, then `-- totality`
/// with a `name: total|fuel|partial: reason` line per function; or
/// `error: <message>`.
fn rust_module_text(world: &World) -> String {
    let report = match vesper::lean::extract_report(world) {
        Ok(r) => r,
        Err(e) => return format!("error: {e}\n"),
    };
    let mut out = match report.module.render() {
        Ok(text) => text,
        Err(e) => return format!("error: {e}\n"),
    };
    out.push_str("-- proof\n");
    match report.proof_module.render() {
        Ok(text) => out.push_str(&text),
        Err(e) => return format!("{out}error: {e}\n"),
    }
    out.push_str("-- omitted\n");
    for n in &report.omitted_executable_definitions {
        out.push_str(&format!("{n}\n"));
    }
    out.push_str("-- totality\n");
    for (n, t) in &report.totality {
        match t {
            vesper::lean::Totality::Total => out.push_str(&format!("{n}: total\n")),
            vesper::lean::Totality::Fuel => out.push_str(&format!("{n}: fuel\n")),
            vesper::lean::Totality::Partial(r) => out.push_str(&format!("{n}: partial: {r}\n")),
        }
    }
    out.push_str("-- contracts\n");
    for n in &report.contracts {
        out.push_str(&format!("{n}\n"));
    }
    out
}

fn module_entry(optimize: bool) -> &'static Entry {
    static ON: OnceLock<Entry> = OnceLock::new();
    static OFF: OnceLock<Entry> = OnceLock::new();
    let cell = if optimize { &ON } else { &OFF };
    cell.get_or_init(|| compile_entry("extract_module", optimize))
}

/// Vesper's [`rust_module_text`], or `None` when the input cannot hold the
/// program.
fn vesper_module_text(world: &World, optimize: bool) -> Option<String> {
    cfg_input_full(world, true, true).map(|input| module_entry(optimize).text(&input))
}

#[test]
fn abstract_trait_signatures_do_not_become_executable_definitions() {
    let path = repo().join("tests/fixtures/packages/accept/trait_model_namespaces");
    let package = vesper::packages::load(&path).unwrap();
    assert!(package.ok());
    let checked = vesper::check::check(&package.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let world = &checked.world;
    assert!(world.functions.values().any(|f| f.body.is_none()));
    let reference = rust_module_text(world);
    assert!(!reference.starts_with("error:"), "{reference}");
    let extracted = vesper_module_text(world, true).expect("trait namespace fixture encodes");
    assert_eq!(first_difference(&reference, &extracted), None);
}

#[test]
fn modules_match_rust_on_the_corpus() {
    // Stream the checked worlds. Keeping both encodings for every package
    // alive exceeds the compiler workers' memory reservation.
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(compare_corpus_modules)
        .unwrap()
        .join()
        .unwrap();
}

/// Compare all extractor stages during a single pass. A checked package
/// can take several GiB. Keeping the cases or rechecking every dependency
/// separately for each stage makes the unsampled gate impractical.
#[derive(Default)]
struct CorpusComparison {
    worlds: usize,
    full_prefixes: usize,
    contracts: usize,
    errors: usize,
    differences: Vec<String>,
    unavailable: Vec<String>,
}

impl CorpusComparison {
    fn compare(&mut self, case: &Case, path: &str, expected: &str, report: Option<String>) {
        let Some(text) = report else {
            self.unavailable.push(format!("{} ({path})", case.name));
            return;
        };
        if let Some(d) = exact_difference(expected, &text) {
            let failure = format!("{} ({path}): {d}", case.name);
            eprintln!("{failure}");
            self.differences.push(failure);
        }
    }

    fn check(&mut self, index: usize, case: &Case) {
        const SAMPLE_INTERVAL: usize = 7;
        let world = &case.world;
        self.worlds += 1;
        let expected = rust_module_text(world);
        self.errors += usize::from(expected.starts_with("error: "));
        self.contracts += contract_count(&expected);
        self.compare(case, "world", &expected, vesper_module_text(world, true));
        self.compare(
            case,
            "lowering",
            &expected,
            lowering_input_full(world).map(|input| module_from_lowering_entry(true).text(&input)),
        );
        if !expected.starts_with("error: ") && head_is_a_prefix_of_the_full_module(case) {
            self.full_prefixes += 1;
        }

        // A refusal at the module boundary must not mask a disagreement
        // on a later function or a lifted closure.
        let head = rust_text(world);
        self.compare(case, "head", &head, Some(vesper_text(world, true)));
        let cfg = rust_cfg_text(world);
        self.compare(case, "CFG", &cfg, vesper_cfg_text(world, true));
        if index.is_multiple_of(SAMPLE_INTERVAL) {
            self.compare(
                case,
                "unoptimized head",
                &head,
                Some(vesper_text(world, false)),
            );
            self.compare(case, "unoptimized CFG", &cfg, vesper_cfg_text(world, false));
        }
        self.compare(
            case,
            "structured",
            &rust_structured_text(world),
            vesper_structured_text(world, true),
        );
        self.compare(
            case,
            "closures",
            &rust_lifted_closures_text(world),
            vesper_lifted_closures_text(world, true),
        );
        self.compare(
            case,
            "signatures",
            &rust_fns_summary_text(world),
            vesper_fns_summary_text(world, true),
        );
    }
}

fn compare_corpus_modules() {
    let mut report = CorpusComparison::default();
    for_each_corpus_case(|index, case| report.check(index, &case));
    eprintln!(
        "lean module: {} checked worlds, {} contracts, {} refusals, {} prefix checks, {} differences, {} unencodable inputs",
        report.worlds,
        report.contracts,
        report.errors,
        report.full_prefixes,
        report.differences.len(),
        report.unavailable.len()
    );
    if flip_gate::on() {
        // A case is one checked world, including both input encodings.
        println!(
            "\nflip-gate differential differences={} cases={}",
            report.differences.len() + report.unavailable.len(),
            report.worlds
        );
    }
    assert!(report.worlds > 0 && report.full_prefixes > 0);
    assert!(
        report.differences.is_empty() && report.unavailable.is_empty(),
        "differences: {:#?}\nunencodable: {:#?}",
        report.differences,
        report.unavailable
    );
}

#[test]
fn modules_match_rust_on_test_sources() {
    let mut bad = 0;
    let mut cases = test_sources().to_vec();
    cases.extend(cfg_mutants());
    let (mut compared, mut errors, mut contracts, mut stated) = (0, 0, 0, 0);
    for (name, world) in &cases {
        if has_contract(world) {
            contracts += 1;
        }
        let r = rust_module_text(world);
        let v = vesper_module_text(world, true)
            .unwrap_or_else(|| panic!("{name}: unencodable checked world"));
        compared += 1;
        if r.starts_with("error: ") {
            errors += 1;
        }
        stated += contract_count(&r);
        if let Some(d) = exact_difference(&r, &v) {
            bad += 1;
            if bad <= 8 {
                eprintln!("lean module {name} differs at {d}");
            }
        }
    }
    eprintln!(
        "lean module: {compared} test programs and mutants compared ({contracts} with contracts, {stated} contracts stated, {errors} refused), {bad} differ"
    );
    assert!(compared > 0);
    assert_eq!(bad, 0);
}

/// ABBA timing of the whole module over the corpus (`CHECK_HARNESS_SPEED=1
/// cargo test --release --test self_host_lean_extract abba_module --
/// --ignored --nocapture`). Rust lowers the world and each lifted closure
/// inside `extract_report`, so the Vesper side pays for [`lift`] too, and
/// for the word encoding, as the hybrid's `lean_extract` swap does; the
/// parts are timed and printed apart as well.
#[test]
#[ignore]
fn abba_module() {
    if !speed() {
        return;
    }
    // Time each pair on the same checked world before releasing it. This
    // excludes loading and checking from both sides and bounds peak memory.
    const LOCAL_ROUNDS: usize = 3;
    const WORKLOAD: &str = "lean-module-encoded";
    let rounds = if flip_gate::on() {
        flip_gate::epochs()
    } else {
        LOCAL_ROUNDS
    };
    let mut pairs = vec![(std::time::Duration::ZERO, std::time::Duration::ZERO); rounds];
    let e = module_entry(true);
    let mut count = 0;
    for_each_corpus_case(|_, c| {
        count += 1;
        let rust = || {
            time(|| {
                std::hint::black_box(rust_module_text(&c.world));
            })
        };
        let vesper = || {
            time(|| {
                let input = cfg_input_full(&c.world, true, true)
                    .unwrap_or_else(|| panic!("{}: unencodable checked world", c.name));
                std::hint::black_box(e.text(&input));
            })
        };
        rust();
        vesper();
        for (r, v) in &mut pairs {
            *r += rust();
            *v += vesper();
            *v += vesper();
            *r += rust();
        }
    });
    assert!(count > 0);
    if flip_gate::on() {
        flip_gate::print_pairs(WORKLOAD, &pairs);
    }
    pairs.sort_by(|a, b| {
        (a.1.as_secs_f64() / a.0.as_secs_f64()).total_cmp(&(b.1.as_secs_f64() / b.0.as_secs_f64()))
    });
    let (r, v) = pairs[pairs.len() / 2];
    eprintln!(
        "ABBA {WORKLOAD}: {count} worlds, {rounds} rounds, median pair rust {r:?} vesper {v:?} ratio {:.3}",
        v.as_secs_f64() / r.as_secs_f64()
    );
}

/// Literals past `i128::MAX` (`Literal::WideInt`): every path agrees with
/// Rust, which refuses `u128` today. The Vesper emitters print them as
/// natural numbers and refuse them as patterns, as Rust does, for when
/// `u128` is modeled.
#[test]
fn wide_literals_match_rust() {
    const WIDE: &str = "170141183460469231731687303715884105728";
    let sources = [
        format!("fn top() -> u128 {{ {WIDE} }}"),
        format!("fn above(x: u128) -> bool {{ x > {WIDE} }}"),
        format!(
            "fn once(n: u64) -> u128 {{ let mut x: u128 = 0; for i in 0..n {{ x = {WIDE}; }} x }}"
        ),
        format!("fn is_top(x: u128) -> bool {{ match x {{ {WIDE} => true, _ => false }} }}"),
        format!(
            "fn loop_top(n: u64) -> bool {{ let mut i: u128 = 0; for k in 0..n {{ i = {WIDE}; }} match i {{ {WIDE} => true, _ => false }} }}"
        ),
    ];
    for src in &sources {
        let parsed = vesper::parser::parse(src);
        assert!(
            parsed.diagnostics.is_empty(),
            "{src}: {:?}",
            parsed.diagnostics
        );
        let checked = vesper::check::check(&parsed.module);
        assert!(
            checked.diagnostics.is_empty(),
            "{src}: {:?}",
            checked.diagnostics
        );
        let world = &checked.world;
        let pairs = [
            (rust_cfg_text(world), vesper_cfg_text(world, true)),
            (
                rust_structured_text(world),
                vesper_structured_text(world, true),
            ),
            (rust_module_text(world), vesper_module_text(world, true)),
        ];
        for (k, (rust, vesper)) in pairs.into_iter().enumerate() {
            let vesper = vesper.unwrap_or_else(|| panic!("{src}: unencodable path {k}"));
            assert_eq!(rust, vesper, "{src} (path {k})");
        }
    }
}

// Pin the packages whose first refusal or encoding differed in the
// full corpus. Always run these even under the sampled Bazel configuration.
#[test]
fn checked_package_refusals_agree_on_both_inputs() {
    const PACKAGES: &[(&str, &str)] = &[
        (
            "tests/fixtures/packages/accept/tensor_traits_across_modules",
            "ChunkSeq::try_copy_from",
        ),
        ("packages/vesper-egraph", "ChunkSeq::try_read_u64_le"),
        ("packages/vesper-ffi-lowering", "ChunkSeq::try_read_u64_le"),
        (
            "crates/vesper-port-harness/tests/stage2_executable/checked_wide",
            "128",
        ),
        (
            "crates/vesper-port-harness/tests/stage2_executable/wide_rotations",
            "128",
        ),
    ];
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(|| {
            for &(path, operation) in PACKAGES {
                let world = Package::load(path).world;
                let expected = rust_module_text(&world);
                assert!(
                    expected.starts_with("error: ") && expected.contains(operation),
                    "{path}: {expected}"
                );
                let encoded = vesper_module_text(&world, true).expect("encode checked package");
                assert_eq!(exact_difference(&expected, &encoded), None, "{path}");
                let input = lowering_input_full(&world).expect("encode package lowering");
                let lowered = module_from_lowering_entry(true).text(&input);
                assert_eq!(exact_difference(&expected, &lowered), None, "{path}");
            }
            // The module can refuse an earlier declaration and hide a
            // structured body that incorrectly turns raw bytes into text.
            let world = Package::load(
                "crates/vesper-port-harness/tests/stage2_executable/byte_literal_surface",
            )
            .world;
            let expected = rust_structured_text(&world);
            assert!(expected.contains("error: byte strings are unsupported in Lean extraction"));
            let actual = vesper_structured_text(&world, true).expect("encode byte string");
            assert_eq!(exact_difference(&expected, &actual), None);
        })
        .unwrap()
        .join()
        .unwrap();
}

fn lift_closures_entry(optimize: bool) -> &'static Entry {
    static ON: OnceLock<Entry> = OnceLock::new();
    static OFF: OnceLock<Entry> = OnceLock::new();
    let cell = if optimize { &ON } else { &OFF };
    cell.get_or_init(|| compile_entry("lean_lift_closures", optimize))
}

fn rust_lifted_closures_text(world: &World) -> String {
    let lifted = lift(world);
    let mut out = String::new();
    for (owner, dest, name, captures) in &lifted.closures {
        use std::fmt::Write;
        let _ = writeln!(
            out,
            "closure {owner} {dest} {name} [{}]",
            captures.join(", ")
        );
    }
    out
}

fn vesper_lifted_closures_text(world: &World, optimize: bool) -> Option<String> {
    let reference = vesper::ir::lower_world(world);
    let (input, _) = ir_lower_words::lower_input(world, &reference)?;
    Some(lift_closures_entry(optimize).text(&input))
}

fn fns_from_lowering_entry(optimize: bool) -> &'static Entry {
    static ON: OnceLock<Entry> = OnceLock::new();
    static OFF: OnceLock<Entry> = OnceLock::new();
    let cell = if optimize { &ON } else { &OFF };
    cell.get_or_init(|| compile_entry("lean_fns_from_lowering", optimize))
}

fn rust_fns_summary_text(world: &World) -> String {
    let lifted = lift(world);
    let mut out = String::new();
    use std::fmt::Write;
    for (name, f) in &world.functions {
        let eff = if !f.effects.instances.is_empty() || f.effects.tail.is_some() {
            1
        } else {
            0
        };
        let _ = writeln!(
            out,
            "sig {name} source=1 gens={} params={} eff={eff}",
            f.generics.len(),
            f.params.len()
        );
    }
    for (_, _, name, _) in &lifted.closures {
        let f = &lifted.world.functions[name];
        let eff = if !f.effects.instances.is_empty() || f.effects.tail.is_some() {
            1
        } else {
            0
        };
        let _ = writeln!(
            out,
            "sig {name} source=0 gens={} params={} eff={eff}",
            f.generics.len(),
            f.params.len()
        );
    }
    for (owner, dest, name, captures) in &lifted.closures {
        let _ = writeln!(
            out,
            "closure {owner} {dest} {name} [{}]",
            captures.join(", ")
        );
    }
    out
}

fn vesper_fns_summary_text(world: &World, optimize: bool) -> Option<String> {
    let reference = vesper::ir::lower_world(world);
    let (input, _) = ir_lower_words::lower_input(world, &reference)?;
    Some(fns_from_lowering_entry(optimize).text(&input))
}

fn module_from_lowering_entry(optimize: bool) -> &'static Entry {
    static ON: OnceLock<Entry> = OnceLock::new();
    static OFF: OnceLock<Entry> = OnceLock::new();
    let cell = if optimize { &ON } else { &OFF };
    cell.get_or_init(|| compile_entry("extract_module_from_lowering", optimize))
}

#[test]
fn checked_element_view_extraction_matches_rust_on_both_inputs() {
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(compare_checked_element_views)
        .expect("start checked element-view extraction")
        .join()
        .expect("compare checked element-view extraction");
}

fn compare_checked_element_views() {
    for function in ["replace_at", "unsupported"] {
        let (_, world) = test_sources()
            .iter()
            .find(|(name, world)| {
                name.starts_with("lean.rs#")
                    && world.functions.contains_key(function)
                    && world
                        .element_views
                        .values()
                        .any(|pass| *pass == vesper::ast::Pass::Inout)
            })
            .expect("mutable-view regression source in lean.rs");
        let expected = rust_module_text(world);
        assert_eq!(expected.starts_with("error: "), function == "unsupported");
        assert_eq!(vesper_module_text(world, false).unwrap(), expected);
        let input = lowering_input_full(world).expect("encode checked element view");
        assert_eq!(module_from_lowering_entry(false).text(&input), expected);
    }
}

fn lowering_input_full(world: &World) -> Option<Vec<u8>> {
    let prepared = vesper::lean::generator_callback_world(world).ok()?;
    let world = prepared.as_ref().unwrap_or(world);
    let reference = vesper::ir::lower_world(world);
    if !ir_words::encodable(world, &reference) {
        return None;
    }
    let mut enc = check_words::Enc::default();
    let mut section = ir_lower_words::Lw::new(&mut enc, world).section(world);
    section.push(world.calls.len() as u64);
    for ((a, b), vars) in &world.calls {
        section.extend([a as u64, b as u64, vars.len() as u64]);
        for (n, ty) in vars {
            section.push(enc.name(n));
            section.push(enc.ty(ty));
        }
    }
    let world_section = enc.world(world);
    if enc.unfit {
        return None;
    }
    Some(enc.finish(&world_section, &section))
}

#[test]
fn decreasing_and_combined_contract_reports_match_on_both_inputs() {
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(|| {
            let refinement = lean_refinement::declarations() + lean_refinement::MAIN;
            for source in [
                refinement.as_str(),
                include_str!("fixtures/lean_extract/decreases.ves"),
                include_str!("fixtures/lean_extract/combined_contracts.ves"),
                include_str!("fixtures/lean_extract/recursive_callbacks.ves"),
                include_str!("fixtures/lean_extract/recursion.ves"),
            ] {
                let parsed = vesper::parser::parse(source);
                assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
                let checked = vesper::check::check(&parsed.module);
                assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
                let expected = rust_module_text(&checked.world);
                assert!(!expected.starts_with("error:"), "{expected}");
                let input = lowering_input_full(&checked.world).expect("encode checked lowering");
                let driver = module_from_lowering_entry(true).text(&input);
                assert_eq!(exact_difference(&expected, &driver), None);
                let port = vesper_module_text(&checked.world, true).expect("encode checked world");
                assert_eq!(exact_difference(&expected, &port), None);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn residual_callback_module_from_lowering_matches_rust() {
    std::thread::Builder::new()
        .stack_size(EXTRACTOR_STACK_BYTES)
        .spawn(compare_residual_callback_from_lowering)
        .expect("start residual callback extraction")
        .join()
        .expect("compare residual callback extraction");
}

fn compare_residual_callback_from_lowering() {
    for source in [
        include_str!("fixtures/lean_extract/generator_residual_callback.ves"),
        include_str!("fixtures/lean_extract/generator_captured_callback.ves"),
    ] {
        let parsed = vesper::parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let input =
            lowering_input_full(&checked.world).expect("encode callback frame for lowering");
        let rust = rust_module_text(&checked.world);
        assert!(rust.contains("$generator_invoke_"), "{rust}");
        let port = module_from_lowering_entry(true).text(&input);
        assert_eq!(exact_difference(&rust, &port), None);
        let port = vesper_module_text(&checked.world, true).expect("encode checked callback frame");
        assert_eq!(exact_difference(&rust, &port), None);
    }
}

#[test]
fn modules_from_lowering_match_rust_on_test_sources() {
    let mut bad = 0;
    let mut cases = test_sources().to_vec();
    cases.extend(cfg_mutants());
    let mut compared = 0usize;
    for (name, world) in &cases {
        let r = rust_module_text(world);
        let input =
            lowering_input_full(world).unwrap_or_else(|| panic!("{name}: unencodable lowering"));
        let v = module_from_lowering_entry(true).text(&input);
        compared += 1;
        if let Some(d) = exact_difference(&r, &v) {
            bad += 1;
            if bad <= 8 {
                eprintln!("lean module from lowering {name} differs at {d}");
            }
        }
    }
    eprintln!("lean module from lowering: {compared} test programs compared, {bad} differ");
    assert!(compared > 0);
    assert_eq!(bad, 0);
}

#[test]
fn lifted_closures_match_rust_on_closure_cases() {
    let sources = [
        "fn apply(f: fn(i64) -> i64, x: i64) -> i64 { f(x) }
         fn add_k(k: i64, x: i64) -> i64 { apply(|y: i64| wrapping_add(y, k), x) }",
        "fn apply2(f: fn(i64) -> i64, x: i64) -> i64 { f(x) }
         fn pair_cap(a: i64, b: i64, x: i64) -> i64 {
             let c = wrapping_add(a, b);
             apply2(|y: i64| wrapping_add(wrapping_add(y, a), c), x)
         }",
        "fn apply_g[T](f: fn(sink T) -> T, sink x: T) -> T { f(sink x) }
         fn id_cap[T](sink x: T, y: i64) -> T {
             apply_g(|sink z: T| { let _ = y; z }, sink x)
         }",
        "fn apply_n(f: fn(i64) -> i64, x: i64) -> i64 { f(x) }
         fn nested_cap(k: i64, x: i64) -> i64 {
             apply_n(|y: i64| apply_n(|z: i64| wrapping_add(y, z), k), x)
         }",
    ];
    for src in &sources {
        let parsed = vesper::parser::parse(src);
        assert!(
            parsed.diagnostics.is_empty(),
            "{src}: {:?}",
            parsed.diagnostics
        );
        let checked = vesper::check::check(&parsed.module);
        assert!(
            checked.diagnostics.is_empty(),
            "{src}: {:?}",
            checked.diagnostics
        );
        let rust = rust_lifted_closures_text(&checked.world);
        let vesper = vesper_lifted_closures_text(&checked.world, true).expect("encodable");
        assert!(!rust.is_empty(), "expected closures in {src}");
        assert_eq!(rust, vesper, "{src}");
    }
}
