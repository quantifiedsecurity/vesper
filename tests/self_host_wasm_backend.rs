//! Self-hosting SH4 lane 15 (#1289): `@vesper/wasm-backend` against the
//! Rust wasm backend (src/wasm_backend).
#[path = "common/check_harness.rs"]
mod check_harness;
#[path = "common/check_words.rs"]
mod check_words;
#[path = "common/ir_words.rs"]
mod ir_words;
#[path = "common/wasm_words.rs"]
mod wasm_words;

use check_harness::*;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use vesper::check::World;
use vesper::ir::{Op, Program};
use vesper::seq::SeqOp;
use vesper::wasm_backend::{self, EffectLowering, WasmArtifact, WasmError, WasmOptions};
use wasm_words::*;
use wasmtime::component::Val;

/// One program the backend is asked to compile.
pub struct WasmCase {
    pub name: String,
    pub world: World,
}

/// The program literals of tests/wasm_backend.rs (every string literal
/// that defines `main` and checks), then every corpus world with a `main`.
pub fn cases() -> &'static [WasmCase] {
    static C: OnceLock<Vec<WasmCase>> = OnceLock::new();
    C.get_or_init(|| {
        let mut out = vec![];
        let src = std::fs::read_to_string(repo().join("tests/wasm_backend.rs")).unwrap();
        for (i, lit) in string_literals(&src).into_iter().enumerate() {
            if !lit.contains("fn main") {
                continue;
            }
            let p = vesper::parser::parse(&lit);
            if !p.diagnostics.is_empty() {
                continue;
            }
            let c = vesper::check::check(&p.module);
            if c.diagnostics.is_empty() {
                out.push(WasmCase {
                    name: format!("tests/wasm_backend.rs#{i}"),
                    world: c.world,
                });
            }
        }
        for_each_main_case(|c| {
            out.push(WasmCase {
                name: c.name,
                world: c.world,
            })
        });
        out
    })
}

/// The `"..."` and `r#"..."#` literals of a Rust source, unescaped.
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
        if b[i] == b'r' && b.get(i + 1) == Some(&b'#') && b.get(i + 2) == Some(&b'"') {
            let start = i + 3;
            let end = src[start..]
                .find("\"#")
                .map(|e| start + e)
                .unwrap_or(b.len());
            out.push(src[start..end].to_string());
            i = end + 2;
            continue;
        }
        if b[i] == b'\'' && b.get(i + 2) == Some(&b'\'') {
            i += 3;
            continue;
        }
        if b[i] == b'"' {
            let mut s = String::new();
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' {
                    i += 1;
                    match b.get(i) {
                        Some(b'n') => s.push('\n'),
                        Some(b't') => s.push('\t'),
                        Some(b'\\') => s.push('\\'),
                        Some(b'"') => s.push('"'),
                        Some(b'\n') => {
                            while i + 1 < b.len() && (b[i + 1] == b' ' || b[i + 1] == b'\n') {
                                i += 1;
                            }
                        }
                        Some(c) => s.push(*c as char),
                        None => {}
                    }
                    i += 1;
                    continue;
                }
                let ch = src[i..].chars().next().unwrap();
                s.push(ch);
                i += ch.len_utf8();
            }
            out.push(s);
            i += 1;
            continue;
        }
        i += 1;
    }
    out
}

pub fn configs() -> [WasmOptions; WASM_CONFIG_COUNT] {
    let mk = |optimize, effects| WasmOptions {
        optimize,
        effects,
        ..WasmOptions::default()
    };
    [
        mk(true, EffectLowering::StackSwitching),
        mk(false, EffectLowering::StackSwitching),
        mk(true, EffectLowering::Portable),
        mk(false, EffectLowering::Portable),
    ]
}

/// Rust's refusal of an operation: loops, and the sequence, string and
/// integer conversion operations the port lowers (#1506), of `u128`,
/// which the port lowers as a 16-byte block (#1508), of byte string
/// literals (`b"..."`), which the port lowers (#4267), and of an entry whose
/// parameters spill to memory, which the port takes as one record. WasmFX
/// can also keep a captured continuation alive for its clause (#590).
fn operation_refusal(e: &WasmError) -> bool {
    matches!(
        e,
        WasmError::Unsupported {
            construct: wasm_backend::Unsupported::Operation
                | wasm_backend::Unsupported::FirstClassContinuation
                | wasm_backend::Unsupported::IntegerWidth,
            ..
        }
    ) || matches!(
        e,
        WasmError::Unsupported {
            construct: wasm_backend::Unsupported::String,
            detail,
            ..
        } if detail == "byte string literal"
    ) || spilled_entry_refusal(e)
}

/// The start of Rust's refusal of an entry whose parameters flatten past
/// 16 core values (src/wasm_backend/component.rs).
const SPILLED_ENTRY_REFUSAL: &str = "entry parameters flatten to ";

/// Rust's refusal of an entry whose parameters spill to memory, which the
/// port passes as one canonical-ABI record (#590).
fn spilled_entry_refusal(e: &WasmError) -> bool {
    matches!(e, WasmError::Entry(detail) if detail.starts_with(SPILLED_ENTRY_REFUSAL))
}

/// The newly shared sequence operations use the same buffer layout, but
/// the Rust emitter checks capacity before narrowing and emits its own
/// growth helper. Loop back edges can now also reclaim the scratch heap.
/// Compare execution for those modules callable by this
/// harness. The rest of the corpus retains byte comparison.
fn sequence_runtime_case(a: &WasmArtifact, program: &Program) -> bool {
    a.params.is_empty()
        && a.imports.is_empty()
        && !a.stack_switching
        && program.functions.values().any(|function| {
            function.blocks.iter().any(|block| {
                block.instructions.iter().any(|inst| {
                    matches!(
                        inst.op,
                        Op::Loop
                            | Op::Seq {
                                op: SeqOp::New
                                    | SeqOp::WithCapacity
                                    | SeqOp::Len
                                    | SeqOp::Push
                                    | SeqOp::Reserve
                                    | SeqOp::TryGet,
                                ..
                            }
                    )
                })
            })
        })
}

fn compare_sequence_runs(
    world: &World,
    rust: &WasmArtifact,
    component: &[u8],
) -> Result<(), String> {
    let ours = run_main(component, false);
    let theirs = run_main(&rust.component, false);
    if ours == theirs && (ours.starts_with('[') || (ours == "trap" && evaluate(world) == "trap")) {
        return Ok(());
    }
    // The evaluator is the reference: when the port agrees with it and the
    // legacy Rust emitter does not, the defect is Rust's (it never learned
    // scoped workers or `replace` through float slots), and the port is what
    // ships.
    if ours.starts_with('[') && same_run(&ours, &evaluate(world)) {
        return Ok(());
    }
    Err(format!("sequence execution: port {ours}, Rust {theirs}"))
}

/// `main` on the evaluator: its value's display, or "trap".
fn evaluate(world: &World) -> String {
    let mut r = vesper::runtime::Runtime::new(world);
    r.fuel = 10_000_000;
    match r.run("main", vec![]) {
        Ok(v) => v.to_string(),
        Err(_) => "trap".into(),
    }
}

/// A `run_main` result (`[S64(3)]`, `[Bool(true)]`, "trap") against the
/// evaluator's display of a scalar (`3`, `true`, "trap").
fn same_run(wasm: &str, evaluator: &str) -> bool {
    if wasm == "trap" || evaluator == "trap" {
        return wasm == evaluator;
    }
    if wasm == "[]" {
        return evaluator == "()";
    }
    if let Some(wide) = wide_words(wasm) {
        return evaluator.parse::<i128>().is_ok_and(|v| v as u128 == wide)
            || evaluator.parse::<u128>().is_ok_and(|v| v == wide);
    }
    let inner = wasm.strip_prefix('[').and_then(|w| w.strip_suffix(']'));
    match inner.and_then(val_display) {
        Some(v) => v == evaluator || (v.contains('{') && v == strip_record_names(evaluator)),
        // Not a scalar or a tuple of them: only a trap on both sides counts
        // as equal here.
        None => false,
    }
}

/// Bits in each word of a 128-bit value the component ABI returns as a
/// (low, high) pair of `u64`.
const WIDE_WORD_BITS: u32 = 64;

/// A `run_main` result `[Tuple([U64(low), U64(high)])]` as the 128-bit value.
fn wide_words(wasm: &str) -> Option<u128> {
    let inner = wasm.strip_prefix("[Tuple([U64(")?.strip_suffix(")])]")?;
    let (low, high) = inner.split_once("), U64(")?;
    Some(low.parse::<u128>().ok()? | (high.parse::<u128>().ok()? << WIDE_WORD_BITS))
}

fn strip_record_names(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            if bytes.get(i..i + 2) == Some(b" {") {
                i += 1;
                continue;
            }
            out.push_str(&s[start..i]);
        } else {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn split_top_level(items: &str) -> Vec<&str> {
    let mut parts = vec![];
    let (mut depth, mut start) = (0usize, 0usize);
    for (i, c) in items.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(items[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    if !items.trim().is_empty() {
        parts.push(items[start..].trim());
    }
    parts
}

/// The evaluator's display of one wasmtime `Val` printed with `{:?}`: a
/// scalar (`U64(3)`, `Bool(true)`), tuple (`Tuple([..])`), or record
/// (`Record([("x", ..)])`).
fn val_display(debug: &str) -> Option<String> {
    let (name, rest) = debug.split_once('(')?;
    let body = rest.strip_suffix(')')?;
    if name == "Record" {
        let items = body.strip_prefix('[')?.strip_suffix(']')?;
        let mut fields = vec![];
        for entry in split_top_level(items) {
            let inner = entry.strip_prefix('(')?.strip_suffix(')')?;
            let mut kv = split_top_level(inner);
            if kv.len() != 2 {
                return None;
            }
            let k = kv.remove(0).strip_prefix('"')?.strip_suffix('"')?;
            let v = val_display(kv.remove(0))?;
            fields.push(format!("{k}: {v}"));
        }
        return Some(format!("{{ {} }}", fields.join(", ")));
    }
    if name != "Tuple" {
        return Some(body.to_string());
    }
    let items = body.strip_prefix('[')?.strip_suffix(']')?;
    let mut parts = vec![];
    for item in split_top_level(items) {
        parts.push(val_display(item)?);
    }
    Some(format!("({})", parts.join(", ")))
}

fn error_class(e: &WasmError) -> String {
    match e {
        WasmError::Unsupported { construct, .. } => format!("Unsupported({construct:?})"),
        WasmError::Entry(_) => "Entry".into(),
        WasmError::Limit(_) => "Limit".into(),
        WasmError::Invalid(_) => "Invalid".into(),
        WasmError::Encode(_) => "Encode".into(),
    }
}

/// What the Rust backend accepts over `cases()` under each option set (the
/// report's census; about 5 min in a debug build).
#[test]
#[ignore]
fn rust_acceptance_census() {
    let mut classes: BTreeMap<String, usize> = BTreeMap::new();
    let quiet = quiet_panics();
    for c in cases() {
        for (k, o) in configs().iter().enumerate() {
            let r = std::panic::catch_unwind(|| wasm_backend::compile(&c.world, "main", o));
            let key = match r {
                Ok(Ok(_)) => "ok".to_string(),
                Ok(Err(e)) => error_class(&e),
                Err(_) => "panic".into(),
            };
            if k == 0 && key == "ok" {
                eprintln!("ok: {}", c.name);
            }
            *classes.entry(format!("{k} {key}")).or_default() += 1;
        }
    }
    drop(quiet);
    eprintln!("{} cases", cases().len());
    for (k, n) in classes {
        eprintln!("{k}: {n}");
    }
}

// ------------------------------------------------------------ differential

fn package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-wasm-backend"))
}

fn engine(stack_switching: bool) -> wasmtime::Engine {
    let mut c = wasmtime::Config::new();
    c.wasm_component_model(true);
    c.consume_fuel(true);
    if stack_switching {
        c.wasm_function_references(true);
        c.wasm_exceptions(true);
        c.wasm_stack_switching(true);
    }
    wasmtime::Engine::new(&c).expect("engine")
}

/// Run a nullary command `main` under Wasmtime; its result, or the trap.
pub fn run_main(component: &[u8], stack_switching: bool) -> String {
    call_main(component, stack_switching, &[])
}

fn call_main(component: &[u8], stack_switching: bool, args: &[Val]) -> String {
    use wasmtime::component::{Component, Linker};
    let engine = engine(stack_switching);
    let component = match Component::new(&engine, component) {
        Ok(c) => c,
        Err(e) => return format!("load: {e}"),
    };
    let mut linker = Linker::<()>::new(&engine);
    const TEST_CLOCK_TIME: u64 = 31;
    linker
        .instance(wasm_backend::WASI_MONOTONIC_CLOCK)
        .unwrap()
        .func_wrap("now", |_, (): ()| Ok((TEST_CLOCK_TIME,)))
        .unwrap();
    let mut store = wasmtime::Store::new(&engine, ());
    store.set_fuel(100_000_000).unwrap();
    let instance = match linker.instantiate(&mut store, &component) {
        Ok(i) => i,
        Err(e) => return format!("instantiate: {e}"),
    };
    let iface = instance
        .get_export_index(&mut store, None, wasm_backend::ENTRY_INTERFACE)
        .expect("entry interface");
    let main = instance
        .get_export_index(&mut store, Some(&iface), "main")
        .expect("main export");
    let func = instance.get_func(&mut store, main).expect("main func");
    let mut results = vec![Val::Bool(false); func.ty(&store).results().len()];
    match func.call(&mut store, args, &mut results) {
        Ok(()) => format!("{results:?}"),
        Err(_) => "trap".into(),
    }
}

#[derive(Default, Debug)]
pub struct Tally {
    pub compared: usize,
    pub identical: usize,
    pub errors_agree: usize,
    pub not_ported: usize,
    pub not_encodable: usize,
    pub ran: usize,
    /// Shared sequence support with independent emitters, compared at runtime.
    pub sequence_runs: usize,
    /// Programs with an operation Rust refuses (loops, sequences, strings,
    /// integer conversions): the port compiles them
    /// (`loops`, and `loops_ran` of them ran like the evaluator) or refuses
    /// a later construct (`loops_refused`).
    pub loops: usize,
    pub loops_ran: usize,
    pub loops_refused: usize,
    pub diffs: Vec<String>,
}

/// Every case under every configuration: Rust `compile` against the port.
pub fn differential_run(step: usize, execute: bool) -> Tally {
    let f = package().entry("wasm_backend_compile", true);
    check_unused_wide_literal(&f);
    check_handlers(&f);
    check_trace(&f);
    let mut t = Tally::default();
    for c in cases().iter().step_by(step) {
        for (k, o) in configs().iter().enumerate() {
            let Some(program) = backend_program(&c.world, o) else {
                continue;
            };
            let Some(input) = wasm_input(&c.world, &program, "main", o) else {
                t.not_encodable += 1;
                continue;
            };
            let rust = wasm_backend::compile(&c.world, "main", o);
            let port = outcome(&f.words(&input));
            t.compared += 1;
            let tag = format!("{} [{k}]", c.name);
            match (&rust, &port) {
                (_, Outcome::NotPorted(site)) => {
                    t.not_ported += 1;
                    if std::env::var_os("WASM_PORT_SITES").is_some() {
                        eprintln!("not ported site {site}: {tag}");
                    }
                }
                (Err(e), Outcome::Module { core, wit, .. }) if operation_refusal(e) => {
                    t.loops += 1;
                    if execute && k == 0 && c.world.functions["main"].params.is_empty() {
                        let component = wrap(core.clone(), wit, o.world);
                        let stack_switching = matches!(
                            e,
                            WasmError::Unsupported {
                                construct: wasm_backend::Unsupported::FirstClassContinuation,
                                ..
                            }
                        );
                        let ours = run_main(&component, stack_switching);
                        let theirs = evaluate(&c.world);
                        if !same_run(&ours, &theirs) {
                            t.diffs
                                .push(format!("{tag}: run {ours} vs evaluator {theirs}"));
                        }
                        t.loops_ran += 1;
                    }
                }
                (Err(e), Outcome::Error(..)) if operation_refusal(e) => t.loops_refused += 1,
                (
                    Ok(a),
                    Outcome::Module {
                        core,
                        wit,
                        functions,
                        handlers,
                    },
                ) => {
                    let lowered = handler_lowerings(&c.world, handlers);
                    let has_region = handlers.iter().any(|h| h.effect == "Region");
                    if &a.core != core && execute && sequence_runtime_case(a, &program) {
                        if &a.wit != wit || a.handlers != lowered {
                            t.diffs
                                .push(format!("{tag}: sequence WIT or handlers differ"));
                        } else {
                            let component = wrap(core.clone(), wit, o.world);
                            match compare_sequence_runs(&c.world, a, &component) {
                                Ok(()) => t.sequence_runs += 1,
                                Err(error) => t.diffs.push(format!("{tag}: {error}")),
                            }
                        }
                    } else if has_region && (a.functions != *functions || &a.core != core) {
                        if &a.wit != wit {
                            t.diffs
                                .push(format!("{tag}: WIT differs\n{}\n---\n{wit}", a.wit));
                        } else if a.handlers != lowered {
                            t.diffs
                                .push(format!("{tag}: handlers {:?} vs {lowered:?}", a.handlers));
                        } else {
                            let component = wrap(core.clone(), wit, o.world);
                            t.identical += 1;
                            if execute
                                && k == 0
                                && c.world.functions["main"].params.is_empty()
                                && !a.stack_switching
                            {
                                let ours = run_main(&component, false);
                                let theirs_wasm = run_main(&a.component, false);
                                if ours != theirs_wasm && !same_run(&ours, &evaluate(&c.world)) {
                                    t.diffs.push(format!(
                                        "{tag}: run {ours} vs rust {theirs_wasm} / evaluator {}",
                                        evaluate(&c.world)
                                    ));
                                }
                                t.ran += 1;
                            }
                        }
                    } else if a.functions != *functions {
                        t.diffs
                            .push(format!("{tag}: {} vs {functions} functions", a.functions));
                    } else if &a.core != core {
                        t.diffs.push(format!(
                            "{tag}: core differs ({} vs {} bytes)",
                            a.core.len(),
                            core.len()
                        ));
                    } else if &a.wit != wit {
                        t.diffs
                            .push(format!("{tag}: WIT differs\n{}\n---\n{wit}", a.wit));
                    } else if a.handlers != lowered {
                        t.diffs
                            .push(format!("{tag}: handlers {:?} vs {lowered:?}", a.handlers));
                    } else {
                        let component = wrap(core.clone(), wit, o.world);
                        if component != a.component {
                            t.diffs.push(format!("{tag}: component differs"));
                            continue;
                        }
                        t.identical += 1;
                        if execute
                            && k == 0
                            && c.world.functions["main"].params.is_empty()
                            && !a.stack_switching
                        {
                            let ours = run_main(&component, false);
                            let theirs = run_main(&a.component, false);
                            if ours != theirs {
                                t.diffs.push(format!("{tag}: run {ours} vs {theirs}"));
                            }
                            t.ran += 1;
                        }
                    }
                }
                (Err(e), Outcome::Error(class, _)) if &error_class(e) == class => {
                    t.errors_agree += 1
                }
                _ => t.diffs.push(format!(
                    "{tag}: rust {:?} port {:?}",
                    rust.as_ref().map(|_| "module").map_err(error_class),
                    match &port {
                        Outcome::Module { core, .. } => format!("module of {} bytes", core.len()),
                        o => format!("{o:?}"),
                    }
                )),
            }
        }
    }
    t
}

/// Every `n`-th case (`WASM_PORT_STEP`, default 1: every case takes about
/// 10 min in a debug build, most of it compiling the package).
fn step() -> usize {
    std::env::var("WASM_PORT_STEP")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(1)
}

#[test]
fn port_matches_rust() {
    let t = differential_run(step(), true);
    eprintln!(
        "compared {} identical {} errors agree {} not ported {} not encodable {} ran {}; \
         sequence runtime comparisons {}; Rust-refused operations {} (ran {}, refused later {})",
        t.compared,
        t.identical,
        t.errors_agree,
        t.not_ported,
        t.not_encodable,
        t.ran,
        t.sequence_runs,
        t.loops,
        t.loops_ran,
        t.loops_refused
    );
    for d in t.diffs.iter().take(40) {
        eprintln!("DIFF {d}");
    }
    assert!(t.diffs.is_empty(), "{} differences", t.diffs.len());
}

fn check_unused_wide_literal(port: &Entry) {
    let parsed = vesper::parser::parse(
        "fn unused() -> i64 { let wide = 18446744073709551616; 0 }
         fn main() -> i64 { 42 }",
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let world = &checked.world;
    for options in configs() {
        let rust = wasm_backend::compile(world, "main", &options).expect("Rust compiles main");
        let ours = compile_with(world, "main", &options, |input| port.words(input))
            .expect("Vesper compiles main");
        assert_eq!(ours.core, rust.core);
        assert_eq!(ours.wit, rust.wit);
        assert_eq!(ours.component, rust.component);
    }
}

#[test]
fn referenced_copy_constant_tables_match_rust() {
    let parsed = vesper::parser::parse(
        "copy struct Pair { first: i64, second: i64 }
         copy enum Cell { Empty, Full(Pair) }
         const PAIR: Pair = Pair { first: 41, second: 1 };
         const VALUE: Cell = Cell::Full(PAIR);
         const UNUSED: Pair = Pair { first: 0, second: 0 };
         fn main() -> i64 {
             match VALUE { Cell::Full(p) => p.first +% p.second, Cell::Empty => 0 }
         }",
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let port = package().entry("wasm_backend_compile", true);
    for options in configs() {
        let program = backend_program(&checked.world, &options).unwrap();
        assert!(
            !program
                .functions
                .keys()
                .any(|name| name.ends_with("UNUSED"))
        );
        let rust = wasm_backend::compile(&checked.world, "main", &options).unwrap();
        let ours =
            compile_with(&checked.world, "main", &options, |input| port.words(input)).unwrap();
        assert_eq!(ours.core, rust.core);
        assert_eq!(ours.component, rust.component);
        assert_eq!(run_main(&ours.component, false), "[S64(42)]");
    }
}

fn check_handlers(port: &Entry) {
    const ABORT: &str = "
        effect Stop { fn stop() -> Never; }
        fn main() -> i64 {
            handle Stop in { Stop::stop(); 99 }
            with { return value => value, stop(resume) => 7, }
        }
    ";
    const RESUMPTIONS: &str = include_str!("../examples/resumptions.ves");
    for (src, effects, stack_switching) in [
        (ABORT, EffectLowering::StackSwitching, false),
        (
            include_str!("../examples/counter.ves"),
            EffectLowering::StackSwitching,
            false,
        ),
        (RESUMPTIONS, EffectLowering::StackSwitching, true),
        (RESUMPTIONS, EffectLowering::Portable, false),
    ] {
        let options = WasmOptions {
            effects,
            ..WasmOptions::default()
        };
        let parsed = vesper::parser::parse(src);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let world = &checked.world;
        let rust =
            wasm_backend::compile(world, "main", &options).expect("Rust compiles the handler");
        assert_eq!(rust.stack_switching, stack_switching);
        let ours = compile_with(world, "main", &options, |input| port.words(input))
            .expect("Vesper compiles the handler");
        assert_eq!(ours.stack_switching, stack_switching);
        assert_eq!(ours.handlers, rust.handlers);
        assert_eq!(ours.core, rust.core);
        assert_eq!(ours.wit, rust.wit);
        assert_eq!(ours.component, rust.component);
    }

    // Both abort frames and continuation records use full memory64 pointers.
    const FIRST_MEMORY64_PAGE_LIMIT: u32 = 65_537;
    let options = WasmOptions {
        max_memory_pages: FIRST_MEMORY64_PAGE_LIMIT,
        effects: EffectLowering::Portable,
        ..WasmOptions::default()
    };
    for source in [ABORT, RESUMPTIONS] {
        let checked = vesper::check::check(&vesper::parser::parse(source).module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let artifact = compile_with(&checked.world, "main", &options, |input| port.words(input))
            .expect("Vesper compiles the memory64 handler");
        let got = run_main(&artifact.component, false);
        let expected = evaluate(&checked.world);
        assert!(same_run(&got, &expected), "memory64: {got} vs {expected}");
    }
}

fn check_clock(port: &Entry) {
    let source = "
        linear effect Clock { fn now_ns() -> u64; }
        fn sample() -> u64 eff [Clock] { Clock::now_ns() }
        fn main() -> u64 eff [Clock] { sample() }
    ";
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let options = WasmOptions::default();
    let rust = wasm_backend::compile(&checked.world, "main", &options).unwrap();
    let ours = compile_with(&checked.world, "main", &options, |input| port.words(input))
        .expect("Vesper compiles the Clock capability");
    assert_eq!(ours.imports, rust.imports);
    assert_eq!(ours.core, rust.core);
    assert_eq!(ours.wit, rust.wit);
    assert_eq!(ours.component, rust.component);
    assert_eq!(run_main(&ours.component, false), "[U64(31)]");
}

#[test]
fn canonical_realloc_for_string_exports_matches_rust() {
    let parsed = vesper::parser::parse("fn identity(sink value: String) -> String { value }");
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let port = package().entry("wasm_backend_compile", true);
    let options = WasmOptions::default();
    let rust = wasm_backend::compile(&checked.world, "identity", &options).unwrap();
    let ours = compile_with(&checked.world, "identity", &options, |input| {
        port.words(input)
    })
    .expect("Vesper compiles the String export");
    assert_eq!(ours.core, rust.core);
    assert_eq!(ours.component, rust.component);
}

#[test]
fn wasi_stream_and_clock_artifacts_match_rust() {
    let port = package().entry("wasm_backend_compile", true);
    check_clock(&port);
    let source = r#"
        linear effect Stdout { fn write(s: String); }
        linear effect Clock { fn now_ns() -> u64; }
        fn main() -> u64 eff [Clock, Stdout] {
            Stdout::write("hello");
            Clock::now_ns()
        }
    "#;
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let options = WasmOptions::default();
    let rust = wasm_backend::compile(&checked.world, "main", &options).unwrap();
    let ours = compile_with(&checked.world, "main", &options, |input| port.words(input))
        .expect("Vesper compiles the Stdout and Clock capabilities");
    assert_eq!(ours.imports, rust.imports);
    assert_eq!(ours.core, rust.core);
    assert_eq!(ours.wit, rust.wit);
    assert_eq!(ours.component, rust.component);
}

fn check_trace(port: &Entry) {
    let mixed = r#"
        linear effect Clock { fn now_ns() -> u64; }
        linear effect Stdout { fn write(s: String); }
        fn main() -> u64 eff [Trace, Clock, Stdout] {
            let span = Trace::start_span(0, "mixed");
            Stdout::write("hello");
            let now = Clock::now_ns();
            Trace::emit_ok(sink span, now);
            now
        }
    "#;
    let fixtures = [
        mixed,
        include_str!("fixtures/trace_effects/accept/nested_calls.ves"),
        include_str!("fixtures/trace_effects/accept/telemetry.ves"),
        include_str!("fixtures/trace_effects/accept/with_parent.ves"),
    ];
    for source in fixtures {
        let parsed = vesper::parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let options = WasmOptions::default();
        let rust = wasm_backend::compile(&checked.world, "main", &options).unwrap();
        let ours = compile_with(&checked.world, "main", &options, |input| port.words(input))
            .expect("Vesper compiles the Beacon Trace capability");
        assert_eq!(ours.imports, rust.imports);
        assert_eq!(ours.core, rust.core);
        assert_eq!(ours.wit, rust.wit);
        assert_eq!(ours.component, rust.component);
    }
}

/// ABBA timing over the cases the port compiles to a module, under the
/// default options. The Rust side is `compile` less the IR it is handed
/// (`lower_world` + `optimize`) and the wit-component wrap, which the port
/// leaves to Rust; the port side is the JIT entry on the encoded input.
/// Run with `CHECK_HARNESS_SPEED=1 --ignored` in a release build.
#[test]
#[ignore]
fn timing() {
    if !speed() {
        return;
    }
    let f = package().entry("wasm_backend_compile", true);
    let o = WasmOptions::default();
    let mut work = vec![];
    for c in cases() {
        let Some(program) = backend_program(&c.world, &o) else {
            continue;
        };
        let Some(input) = wasm_input(&c.world, &program, "main", &o) else {
            continue;
        };
        if let (Ok(a), Outcome::Module { .. }) = (
            wasm_backend::compile(&c.world, "main", &o),
            outcome(&f.words(&input)),
        ) {
            work.push((c, input, a));
        }
    }
    let reps = 5;
    let mut rust = || {
        let mut d = std::time::Duration::ZERO;
        for (c, _, a) in &work {
            for _ in 0..reps {
                let total = time(|| {
                    std::hint::black_box(wasm_backend::compile(&c.world, "main", &o).unwrap());
                });
                let front = time(|| {
                    std::hint::black_box(backend_program(&c.world, &o));
                });
                let wrap_t = time(|| {
                    std::hint::black_box(wrap(a.core.clone(), &a.wit, o.world));
                });
                d += total.saturating_sub(front + wrap_t);
            }
        }
        d
    };
    let mut port = || {
        time(|| {
            for (_, input, _) in &work {
                for _ in 0..reps {
                    std::hint::black_box(f.words(input));
                }
            }
        })
    };
    let encode = time(|| {
        for (c, _, _) in &work {
            for _ in 0..reps {
                let p = backend_program(&c.world, &o).unwrap();
                std::hint::black_box(wasm_input(&c.world, &p, "main", &o));
            }
        }
    });
    let front = time(|| {
        for (c, _, _) in &work {
            for _ in 0..reps {
                std::hint::black_box(backend_program(&c.world, &o));
            }
        }
    });
    eprintln!(
        "{} modules; encoding the input {:?}",
        work.len(),
        encode.saturating_sub(front)
    );
    abba("wasm backend", &mut rust, &mut port);
}

/// The hybrid `wasm` hook compares against Rust's artifact, with execution
/// checks for independently emitted region and sequence modules. It
/// declines errors and constructs it has yet to port.
#[test]
fn hook_artifact_matches_rust() {
    let f = package().entry("wasm_backend_compile", true);
    let (mut answered, mut declined) = (0, 0);
    for c in cases().iter().step_by(3) {
        for o in configs().iter() {
            let rust = wasm_backend::compile(&c.world, "main", o);
            let port = compile_with(&c.world, "main", o, |input| f.words(input));
            match (&rust, port) {
                (Ok(a), Some(b)) => {
                    answered += 1;
                    let has_region = b.handlers.iter().any(|h| h.effect == "Region");
                    if has_region && (a.functions != b.functions || a.core != b.core) {
                        assert_eq!(a.wit, b.wit, "{}", c.name);
                        assert_eq!(a.handlers, b.handlers, "{}", c.name);
                        if !a.stack_switching && c.world.functions["main"].params.is_empty() {
                            let ours = run_main(&b.component, false);
                            let theirs_wasm = run_main(&a.component, false);
                            let expected = evaluate(&c.world);
                            assert!(
                                ours == theirs_wasm || same_run(&ours, &expected),
                                "{}: run {ours} vs rust {theirs_wasm} / evaluator {expected}",
                                c.name
                            );
                        }
                    } else if a.core != b.core
                        && backend_program(&c.world, o)
                            .is_some_and(|program| sequence_runtime_case(a, &program))
                    {
                        assert_eq!(a.wit, b.wit, "{}", c.name);
                        assert_eq!(a.handlers, b.handlers, "{}", c.name);
                        assert_eq!(a.imports, b.imports, "{}", c.name);
                        compare_sequence_runs(&c.world, a, &b.component)
                            .unwrap_or_else(|error| panic!("{}: {error}", c.name));
                    } else {
                        assert_eq!(format!("{a:?}"), format!("{b:?}"), "{}", c.name);
                    }
                }
                (_, None) => declined += 1,
                // Loops: Rust refuses them, the port lowers them
                // (`loops_run_like_the_evaluator`).
                (Err(e), Some(_)) if operation_refusal(e) => answered += 1,
                (Err(e), Some(_)) => panic!("{}: the hook answered where Rust fails: {e}", c.name),
            }
        }
    }
    eprintln!("hook answered {answered}, declined {declined}");
    assert!(answered > 100, "the hook answered only {answered}");
}

/// Exercise the loop back edges under every option set. The Vesper backend
/// emits additional code to evacuate live aggregates and reclaim scratch.
const LOOP_PROGRAMS: &[&str] = &[
    // `loop` with a counter and `break`.
    "fn main() -> i64 { let mut i: i64 = 0; let mut s: i64 = 0; \
     loop { if i == 10 { break; } s = wrapping_add(s, i); i = wrapping_add(i, 1); } s }",
    // `for` over exclusive and inclusive ranges.
    "fn main() -> i64 { let mut s: i64 = 0; for i in 0..5 { s = wrapping_add(s, i); } \
     for j in 1..=4 { s = wrapping_mul(s, j); } s }",
    // Nested `for` with an inner `break`.
    "fn tri(n: i64) -> i64 { let mut c: i64 = 0; for i in 0..n { for j in 0..n { \
     if j > i { break; } c = wrapping_add(c, 1); } } c } fn main() -> i64 { tri(9) }",
    // Nested `loop`s that leave with values.
    "fn main() -> i64 { let mut a: i64 = 0; let found = loop { let inner = loop { \
     a = wrapping_add(a, 3); if a % 7 == 0 { break a; } }; if inner > 50 { break inner; } }; \
     wrapping_add(found, a) }",
    // `continue` in a `for` and in a `loop`.
    "fn main() -> i64 { let mut s: i64 = 0; for i in 0..20 { if i % 3 == 0 { continue; } \
     s = wrapping_add(s, i); } let mut k: i64 = 0; loop { k = wrapping_add(k, 1); \
     if k < 5 { continue; } break; } wrapping_add(s, k) }",
    // `return` from inside a loop, not in tail position.
    "fn find(n: i64) -> i64 { for i in 0..100 { if wrapping_mul(i, i) > n { return i; } } -1 } \
     fn main() -> i64 { wrapping_add(find(50), find(100000)) }",
    // Early `return` before a loop, and a `match` in the body.
    "enum Step { Up, Down, Stay } \
     fn step(i: i64) -> Step { if i % 3 == 0 { Step::Up } else if i % 3 == 1 { Step::Down } else { Step::Stay } } \
     fn walk(n: i64) -> i64 { if n < 0 { return 0; } let mut x: i64 = 0; for i in 0..n { \
     x = match step(i) { Step::Up => wrapping_add(x, 2), Step::Down => wrapping_sub(x, 1), Step::Stay => x }; } x } \
     fn main() -> i64 { wrapping_add(walk(30), walk(-1)) }",
    // A struct updated across iterations, and a `while`-style loop.
    "struct P { a: i64, b: i64 } fn main() -> i64 { let mut p = P { a: 0, b: 1 }; \
     let mut n: i64 = 0; loop { if n >= 20 { break; } let t = wrapping_add(p.a, p.b); \
     p = P { a: p.b, b: t }; n = wrapping_add(n, 1); } p.a }",
    // A loop whose `break` carries a bool.
    "fn main() -> bool { let mut i: i64 = 1; loop { i = wrapping_mul(i, 2); if i > 1000 { break i % 2 == 0; } } }",
    // Many iterations, a loop in a callee, and a loop-carried call.
    "fn collatz(n0: i64) -> i64 { let mut n = n0; let mut k: i64 = 0; loop { if n == 1 { break; } \
     if n % 2 == 0 { n = n / 2; } else { n = wrapping_add(wrapping_mul(n, 3), 1); } k = wrapping_add(k, 1); } k } \
     fn main() -> i64 { let mut best: i64 = 0; for i in 1..300 { let c = collatz(i); if c > best { best = c; } } best }",
    r#"gen fn numbers(end: u64) -> u64 {
         let mut i: u64 = 0;
         while i < end { yield i; i = wrapping_add(i, 1); }
     }
     fn main() -> u64 {
         let mut total: u64 = 0;
         for i in numbers(10) { total = wrapping_add(total, i); }
         total
     }"#,
    r#"linear struct Ticket { amount: u64 }
     linear gen fn child(sink ticket: Ticket) -> Ticket {
         yield Ticket { amount: 20 };
         yield ticket;
     }
     linear gen fn parent() -> Ticket { yield from child(sink Ticket { amount: 22 }); }
     fn main() -> u64 {
         let mut total: u64 = 0;
         for ticket in parent() {
             let Ticket { amount } = ticket;
             total = wrapping_add(total, amount);
         }
         total
     }"#,
];

#[test]
fn saturating_casts_run_like_the_evaluator() {
    let sources = [
        "fn cast(x: i64) -> u8 { x as| u8 }
         fn main() -> i64 { if cast(-1) == 0 && cast(300) == 255 { 1 } else { 0 } }",
        "fn cast(x: f64) -> i64 { x as| i64 }
         fn main() -> i64 { cast(0.0 / 0.0) }",
        "fn cast(x: f32) -> i16 { x as| i16 }
         fn main() -> i64 { if cast(-32769.0) == -32768 { 1 } else { 0 } }",
        "fn signed(x: f64) -> i64 { saturating_i64(x) }
         fn unsigned(x: f64) -> u64 { saturating_u64(x) }
         fn small(x: f32) -> i16 { saturating_i16(x) }
         fn main() -> i64 {
             if signed(-9223372036854775808.0) == -9223372036854775808
                 && unsigned(-1.0) == 0 && unsigned(18446744073709551616.0) == 18446744073709551615
                 && small(-32769.0) == -32768 && signed(0.0 / 0.0) == 0
             { 1 } else { 0 }
         }",
        "fn lo(x: i128) -> u128 { x as| u128 }
         fn hi(x: u128) -> i128 { x as| i128 }
         fn small(x: i128) -> i8 { x as| i8 }
         fn main() -> i64 {
             if lo(-1) == 0 && hi(340282366920938463463374607431768211455) == 170141183460469231731687303715884105727
                 && small(-129) == -128 && small(128) == 127 { 1 } else { 0 }
         }",
    ];
    port_runs_like_evaluator(&sources);
}

#[test]
fn wrapping_word_arithmetic_runs_like_the_evaluator() {
    port_runs_like_evaluator(&[
        "fn add(x: u32, y: u32) -> u32 { wrapping_add(x, y) }
         fn sub(x: u32, y: u32) -> u32 { wrapping_sub(x, y) }
         fn mul(x: u32, y: u32) -> u32 { wrapping_mul(x, y) }
         fn main() -> bool {
             add(4294967295, 2) == 1 && sub(0, 1) == 4294967295 && mul(65536, 65537) == 65536
         }",
        "fn add(x: i32, y: i32) -> i32 { wrapping_add(x, y) }
         fn sub(x: i32, y: i32) -> i32 { wrapping_sub(x, y) }
         fn mul(x: i32, y: i32) -> i32 { wrapping_mul(x, y) }
         fn main() -> bool {
             add(2147483647, 1) == -2147483648 && sub(-2147483648, 1) == 2147483647
                 && mul(1073741824, 2) == -2147483648
         }",
        "fn left(x: u32, n: i64) -> u32 { x <<% n }
         fn right(x: u32, n: i64) -> u32 { x >>% n }
         fn signed_left(x: i32, n: i64) -> i32 { x <<% n }
         fn signed_right(x: i32, n: i64) -> i32 { x >>% n }
         fn full_width(x: i64, n: i64) -> i64 { x >>% n }
         fn main() -> bool {
             left(3, -1) == 2147483648 && right(2147483648, 4294967297) == 1073741824
                 && signed_left(1, 31) == -2147483648 && signed_right(-8, 33) == -4
                 && signed_right(-8, -1) == -1 && full_width(-8, 65) == -4
         }",
    ]);
}

#[test]
fn byte_strings_run_like_the_evaluator() {
    port_runs_like_evaluator(&[r#"
        fn len(in bytes: Slice[u8]) -> u64 { bytes.len() }
        fn matches(in a: Slice[u8], in b: Slice[u8]) -> bool { a.eq(in b) }
        fn main() -> i64 {
            let bytes = b"A\xFF\0";
            let byte = match bytes.try_get(1) { Some(x) => x, None => 0u8 };
            if byte == 255 && len(bytes) == 3 && len(b"") == 0
                && matches(in bytes, in b"A\xFF\0") && !matches(in bytes, in b"A\xFE\0")
            { 1 } else { 0 }
        }
    "#]);
}

#[test]
fn checked_indexes_run_like_the_evaluator() {
    port_runs_like_evaluator(&["
        fn bump(inout writes: u64) -> u8 { writes = writes +% 1; 42 }
        fn put(inout bytes: Slice[u8], i: u64, inout writes: u64) -> bool {
            bytes[?i] = bump(inout writes)
        }
        fn main() -> i64 {
            let mut bytes = ChunkSeq::new[u8]();
            bytes.push(1);
            let mut writes = 0u64;
            let yes = put(inout bytes.as_slice_mut(), 0, inout writes);
            let no = put(inout bytes.as_slice_mut(), 1, inout writes);
            let first = bytes[?0] ?? 0u8;
            let fallback = bytes[?1] ?? 7u8;
            if yes && !no && writes == 1 && first == 42 && fallback == 7 { 1 } else { 0 }
        }
    "]);
}

#[test]
fn mutable_seq_indexed_inout_runs_like_the_evaluator() {
    port_runs_like_evaluator(&[
        "
        fn set(inout x: u64) { x = wrapping_add(x, 10); }
        fn go() -> u64 eff [Fail[RuntimeError]] {
            let mut s = ChunkSeq::new[u64]();
            s.push(5);
            s.push(20);
            set(inout s[0]);
            wrapping_add(s[0], s[1])
        }
        fn main() -> u64 {
            handle Fail[RuntimeError] in { go() } with {
                return v => v,
                raise(_, _) => 0,
            }
        }
        ",
        "
        fn bump(inout x: u8) { x = wrapping_add(x, 7u8); }
        fn edit_slice(inout sl: Slice[u64]) eff [Fail[RuntimeError]] {
            bump_word(inout sl[1]);
        }
        fn bump_word(inout x: u64) { x = wrapping_add(x, 3); }
        fn go() -> u64 eff [Fail[RuntimeError]] {
            let mut b = ChunkSeq::new[u8]();
            b.push(10u8);
            bump(inout b[0]);
            let mut s = ChunkSeq::new[u64]();
            s.push(1);
            s.push(2);
            edit_slice(inout s.as_slice_mut());
            wrapping_add(widen_u64(b[0]), s[1])
        }
        fn main() -> u64 {
            handle Fail[RuntimeError] in { go() } with {
                return v => v,
                raise(_, _) => 0,
            }
        }
        ",
    ]);
}

#[test]
fn implicit_sequence_views_run_like_the_evaluator() {
    port_runs_like_evaluator(&["
        fn len[T: copy](in b: Slice[T]) -> u64 { b.len() }
        fn main() -> i64 {
            let mut source = ChunkSeq::new[u8]();
            source.push(7);
            let mut destination = ChunkSeq::new[u8]();
            destination.extend(source);
            if len(destination) == 1 && (destination[?0] ?? 0u8) == 7 { 1 } else { 0 }
        }
    "]);
}

#[test]
fn serialized_region_facts_preserve_builtin_and_user_effects() {
    port_runs_like_evaluator(&[
        "
        fn main() -> u64 {
            region r {
                let stored = r.box(42u64);
                if r.used() == 8 { *stored } else { 0 }
            }
        }
        ",
        "
        effect Region { fn used() -> u64; }
        fn main() -> u64 {
            handle r: Region in { r.used() } with {
                used(k) => k(42u64),
            }
        }
        ",
    ]);
}

const ALIASED_RESUME: &str = r#"linear effect Ask { fn ask() -> i64; }
fn main() -> i64 {
    handle Ask in { Ask::ask() } with {
        return x => x,
        ask(k) => { let j = k; j(7) },
    }
}"#;

#[test]
fn wasmfx_captured_continuations_match_the_evaluator() {
    let port = package().entry("wasm_backend_compile", false);
    for source in [
        ALIASED_RESUME,
        r#"linear effect Ask { fn ask() -> i64; }
fn main() -> i64 {
    handle Ask in { Ask::ask() } with {
        return x => wrapping_add(x, 1),
        ask(k) => { let resume = k; let again = resume; again(41) },
    }
}"#,
        r#"linear effect Ask { fn ask() -> i64; }
fn apply(sink f: linear fn(sink i64) -> i64) -> i64 { f(41) }
fn main() -> i64 {
    handle Ask in { Ask::ask() } with {
        return x => wrapping_add(x, 1),
        ask(k) => apply(sink k),
    }
}"#,
        r#"linear effect Counter { fn next() -> i64; }
fn main() -> i64 {
    handle Counter state s = 0 in {
        wrapping_add(Counter::next(), Counter::next())
    } with {
        return (x, s) => wrapping_add(x, s),
        next(s, k) => { let f = || k(s, wrapping_add(s, 1)); f() },
    }
}"#,
        r#"linear effect Ask { fn ask() -> i64; }
           fn main() -> i64 {
               handle Ask in { let x = Ask::ask(); wrapping_add(x, Ask::ask()) } with {
                   return x => wrapping_add(x, 1),
                   ask(k) => { let resume = || k(41); resume() },
               }
           }"#,
        r#"linear effect Ask { fn ask() -> i64; }
           linear effect Other { fn other() -> i64; }
           fn main() -> i64 {
               handle Ask in { Ask::ask() } with {
                   return x => wrapping_add(x, 1),
                   ask(k) => handle Other in { k(40) } with {
                       return x => wrapping_add(x, 1),
                       other(j) => j(0),
                   },
               }
           }"#,
    ] {
        let parsed = vesper::parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let expected = evaluate(&checked.world);
        for options in configs() {
            let program = backend_program(&checked.world, &options).expect("program");
            let input = wasm_input(&checked.world, &program, "main", &options).expect("input");
            let result = outcome(&port.words(&input));
            if matches!(options.effects, EffectLowering::Portable) {
                assert!(matches!(result, Outcome::Error(..)), "{result:?}");
                continue;
            }
            let Outcome::Module { core, wit, .. } = result else {
                panic!("WasmFX refused {source}: {result:?}");
            };
            let component = wrap(core, &wit, options.world);
            let got = run_main(&component, true);
            assert!(same_run(&got, &expected), "{got} vs {expected}: {source}");
        }
    }
}

fn port_runs_like_evaluator(sources: &[&str]) {
    let port = package().entry("wasm_backend_compile", false);
    for &source in sources {
        let parsed = vesper::parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let expected = evaluate(&checked.world);
        for options in configs() {
            let program = backend_program(&checked.world, &options).expect("program");
            let input = wasm_input(&checked.world, &program, "main", &options).expect("input");
            let (core, wit) = match outcome(&port.words(&input)) {
                Outcome::Module { core, wit, .. } => (core, wit),
                result => panic!("port refused {source}: {result:?}"),
            };
            let component = wrap(core, &wit, options.world);
            let got = run_main(&component, false);
            assert!(
                same_run(&got, &expected),
                "wasm {got} vs evaluator {expected}\n{source}"
            );
        }
    }
}

/// An entry whose parameters flatten to more than the canonical ABI's 16
/// core values takes them as one record in memory (#590). Twenty-three
/// flat values cross here: every scalar width, signed and unsigned, a
/// struct, a tuple, a string and two variants with payloads.
const SPILLED_ENTRY_SOURCE: &str = r#"
struct Point { x: i32, y: u16 }
enum Shape { Dot, Circle(u8, i64), Label(String) }
fn shape_code(sink t: Shape) -> i64 {
    match t {
        Shape::Dot => 7,
        Shape::Circle(r, area) => wrapping_add(wrapping_mul(widen_i64(r), 1000), area),
        Shape::Label(name) => match name { "spilled" => 11, _ => 13, },
    }
}
fn main(
    a: u64, b: i64, c: u32, d: i32, e: u16, f: i16, g: u8, h: i8, flag: bool,
    half: f32, whole: f64, p: Point, q: (u64, i8), sink word: String,
    sink near: Shape, sink far: Shape
) -> (i64, i64, i64, i64, i64, i64, i64, i64, bool) {
    let (q_wide, q_narrow) = q;
    let named = match word { "record" => 5, _ => 0, };
    (
        wrapping_add(wrapping_i64(a), b),
        wrapping_add(widen_i64(c), widen_i64(d)),
        wrapping_add(widen_i64(e), widen_i64(f)),
        wrapping_add(widen_i64(g), widen_i64(h)),
        wrapping_add(widen_i64(p.x), widen_i64(p.y)),
        wrapping_add(wrapping_i64(q_wide), widen_i64(q_narrow)),
        wrapping_add(named, shape_code(sink near)),
        shape_code(sink far),
        flag && half == 1.5 && whole == -2.25,
    )
}
fn verify() -> (i64, i64, i64, i64, i64, i64, i64, i64, bool) {
    main(
        9000000000000000000, -42, 4000000000, -5, 65000, -300, 250, -7, true,
        1.5, -2.25, Point { x: -9, y: 40000 }, (77, -2), "record",
        Shape::Circle(200, -31), Shape::Label("spilled")
    )
}
"#;

/// `verify`'s arguments to `main` in `SPILLED_ENTRY_SOURCE`, as component
/// values.
fn spilled_entry_args() -> Vec<Val> {
    vec![
        Val::U64(9_000_000_000_000_000_000),
        Val::S64(-42),
        Val::U32(4_000_000_000),
        Val::S32(-5),
        Val::U16(65_000),
        Val::S16(-300),
        Val::U8(250),
        Val::S8(-7),
        Val::Bool(true),
        Val::Float32(1.5),
        Val::Float64(-2.25),
        Val::Record(vec![
            ("x".into(), Val::S32(-9)),
            ("y".into(), Val::U16(40_000)),
        ]),
        Val::Tuple(vec![Val::U64(77), Val::S8(-2)]),
        Val::String("record".into()),
        Val::Variant(
            "circle".into(),
            Some(Box::new(Val::Tuple(vec![Val::U8(200), Val::S64(-31)]))),
        ),
        Val::Variant(
            "label".into(),
            Some(Box::new(Val::String("spilled".into()))),
        ),
    ]
}

#[test]
fn spilled_entry_parameters_run_like_the_evaluator() {
    check_entry_parameters(SPILLED_ENTRY_SOURCE, &spilled_entry_args(), true);
}

#[test]
fn list_entry_parameters_run_like_the_evaluator() {
    let source = r#"
        fn main(in xs: Slice[i16], in ys: ChunkSeq[i64]) -> i64 {
            match xs.try_get(1) {
                Option::Some(x) => wrapping_add(widen_i64(x), ys.try_get(0).unwrap_or(0)),
                Option::None => 0,
            }
        }
        fn verify() -> i64 {
            let mut xs = ChunkSeq::new[i16]();
            xs.push(1);
            xs.push(-8);
            let mut ys = ChunkSeq::new[i64]();
            ys.push(50);
            main(in xs.as_slice(), in ys)
        }
    "#;
    let args = [
        Val::List(vec![Val::S16(1), Val::S16(-8)]),
        Val::List(vec![Val::S64(50)]),
    ];
    check_entry_parameters(source, &args, false);
}

fn check_entry_parameters(source: &str, args: &[Val], spilled: bool) {
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let mut evaluator = vesper::runtime::Runtime::new(&checked.world);
    let expected = evaluator
        .run("verify", vec![])
        .expect("evaluator")
        .to_string();
    let port = package().entry("wasm_backend_compile", false);
    for options in configs() {
        if spilled {
            assert!(
                wasm_backend::compile(&checked.world, "main", &options)
                    .is_err_and(|e| spilled_entry_refusal(&e)),
                "Rust did not refuse the spilled entry: {options:?}"
            );
        }
        let program = backend_program(&checked.world, &options).expect("program");
        let input = wasm_input(&checked.world, &program, "main", &options).expect("input");
        let (core, wit) = match outcome(&port.words(&input)) {
            Outcome::Module { core, wit, .. } => (core, wit),
            result => panic!("port refused an entry ({options:?}): {result:?}"),
        };
        let component = wrap(core, &wit, options.world);
        let got = call_main(&component, false, args);
        assert!(
            same_run(&got, &expected),
            "{options:?}: wasm {got} vs evaluator {expected}\n{wit}"
        );
    }
}

#[test]
fn generators_resume_over_owned_sequences_like_the_evaluator() {
    let source = r#"
fn values() -> ChunkSeq[u64] {
    let mut seq = ChunkSeq::new[u64]();
    seq.push(20);
    seq.push(22);
    seq
}
gen fn items() -> u64 {
    for value in values() { yield value; }
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for value in items() { total = wrapping_add(total, value); }
    total
}
"#;
    port_runs_like_evaluator(&[source]);
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let expected = evaluate(&checked.world);
    for options in configs() {
        let rust = wasm_backend::compile(&checked.world, "main", &options).expect("Rust Wasm");
        assert!(
            same_run(&run_main(&rust.component, false), &expected),
            "Rust Wasm differs from evaluator {expected}"
        );
    }
}

#[test]
fn dynamic_streams_dispatch_and_write_back_in_both_backends() {
    let source = r#"
affine struct Count { left: i64 }
affine struct Twice { left: i64 }
trait Stream[T] { fn next(inout self) -> Option[T]; }
impl Stream[i64] for Count {
    fn next(inout self) -> Option[i64] {
        if self.left == 0 { return Option::None; }
        self.left = wrapping_sub(self.left, 1);
        Option::Some(self.left)
    }
}
impl Stream[i64] for Twice {
    fn next(inout self) -> Option[i64] {
        if self.left == 0 { return Option::None; }
        self.left = wrapping_sub(self.left, 1);
        Option::Some(wrapping_mul(2, self.left))
    }
}
fn drain(inout stream: dyn Stream[i64]) -> i64 {
    let mut sum: i64 = 0;
    for n in inout stream { sum = wrapping_add(sum, n); }
    sum
}
fn make(twice: bool) -> Box[dyn Stream[i64]] {
    if twice { Box::new(Twice { left: 4 }) } else { Box::new(Count { left: 4 }) }
}
fn partial(inout stream: dyn Stream[i64]) -> i64 eff [Fail[i64]] {
    for n in inout stream { Fail::raise(n); }
    0
}
fn main() -> i64 {
    let mut plain = Count { left: 4 };
    let a = drain(inout plain);
    let mut first = make(false);
    let mut first_item: i64 = 0;
    for n in inout first { first_item = n; break; }
    let b = wrapping_add(first_item, drain(inout first));
    let mut second = make(true);
    let mut c: i64 = 0;
    for n in inout second { c = wrapping_add(c, n); }
    for n in make(true) { c = wrapping_add(c, n); }
    let mut last = Count { left: 4 };
    let stopped = handle Fail[i64] in { partial(inout last) } with {
        return value => value, raise(e, k) => e,
    };
    wrapping_add(wrapping_add(a, b), wrapping_add(c, wrapping_add(plain.left, wrapping_add(stopped, last.left))))
}
"#;
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let expected = "42";
    assert_eq!(evaluate(&checked.world), expected);
    let port = package().entry("wasm_backend_compile", true);
    for options in configs() {
        let rust = wasm_backend::compile(&checked.world, "main", &options).expect("Rust Wasm");
        let vesper = compile_with(&checked.world, "main", &options, |input| port.words(input))
            .expect("Vesper Wasm");
        let rust_result = run_main(&rust.component, rust.stack_switching);
        assert!(same_run(&rust_result, expected), "Rust Wasm: {rust_result}");
        assert_eq!(
            run_main(&vesper.component, vesper.stack_switching),
            rust_result
        );
    }
}

#[test]
fn dynamic_stream_item_types_follow_generic_calls() {
    let source = r#"
trait Stream[T] { fn next(inout self) -> Option[T]; }
struct Number { value: i64 }
struct Flag { value: bool }
impl Stream[i64] for Number {
    fn next(inout self) -> Option[i64] { Option::Some(self.value) }
}
impl Stream[bool] for Flag {
    fn next(inout self) -> Option[bool] { Option::Some(self.value) }
}
fn first[T: mod copy](otherwise: T, inout stream: dyn Stream[T]) -> T {
    for item in inout stream { return item; }
    otherwise
}
fn forward[U: mod copy](otherwise: U, inout stream: dyn Stream[U]) -> U {
    first[U](otherwise, inout stream)
}
fn main() -> i64 {
    let mut n = Number { value: 42 };
    let mut flag = Flag { value: true };
    if forward[bool](false, inout flag) { forward[i64](0, inout n) } else { 0 }
}
"#;
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let port = package().entry("wasm_backend_compile", true);
    for options in configs() {
        let rust = wasm_backend::compile(&checked.world, "main", &options).expect("Rust Wasm");
        let vesper = compile_with(&checked.world, "main", &options, |input| port.words(input))
            .expect("Vesper Wasm");
        assert!(same_run(
            &run_main(&rust.component, rust.stack_switching),
            "42"
        ));
        assert!(same_run(
            &run_main(&vesper.component, vesper.stack_switching),
            "42"
        ));
    }
}

#[test]
fn generator_conversion_paths_run_in_both_backends() {
    let source = r#"
gen fn items(start: i64, base: u32) -> u64 {
    let first: u64 = widen_u64(base);
    let second: u64 = wrapping_u64(start);
    let pair: (u64, u64) = (first, { yield 5; second });
    let (first, second) = pair;
    for value in 254u8..=255u8 {
        if value == 254 { continue; }
        yield widen_u64(value);
        yield wrapping_add(first, widen_u64(wrapping_u8(second)));
    }
    match { yield 3; 0u64 } {
        0 => { yield 2; }
        _ => { yield 100; }
    }
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for value in items(-1, 17) { total = wrapping_add(total, value); }
    total
}
"#;
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let expected = evaluate(&checked.world);
    assert_eq!(expected, "537");
    let port = package().entry("wasm_backend_compile", true);
    for options in configs() {
        let rust = wasm_backend::compile(&checked.world, "main", &options).expect("Rust Wasm");
        let vesper = compile_with(&checked.world, "main", &options, |input| port.words(input))
            .expect("Vesper Wasm");
        let rust_result = run_main(&rust.component, rust.stack_switching);
        let vesper_result = run_main(&vesper.component, vesper.stack_switching);
        assert!(
            same_run(&rust_result, &expected),
            "Rust Wasm: {rust_result}"
        );
        assert_eq!(vesper_result, rust_result, "{options:?}");
    }
}

#[test]
fn generator_checked_narrowing_fuses_on_overflow() {
    let source = r#"
gen fn items(small: i64, signed: i64, unsigned: u64) -> u64 eff [Fail[ArithOverflow]] {
    yield 20;
    yield widen_u64(narrow_u8(small));
    yield narrow_u64(signed);
    yield wrapping_u64(narrow_i64(unsigned));
    yield 1;
}
fn drive(small: i64, signed: i64, unsigned: u64) -> u64 {
    let mut cursor = items(small, signed, unsigned);
    let mut total: u64 = 0;
    let failure = handle Fail[ArithOverflow] in {
        for value in inout cursor {
            total = wrapping_add(total, value);
        }
        0u64
    } with { return value => value, raise(_, _) => 1000, };
    let exhausted = handle Fail[ArithOverflow] in {
        cursor.next().is_none()
    } with { return value => value, raise(_, _) => false, };
    if exhausted { wrapping_add(total, failure) } else { 0 }
}
fn main() -> bool {
    drive(255, 0, 4) == 280
        && drive(-1, 0, 0) == 1020
        && drive(256, 0, 0) == 1020
        && drive(20, -1, 0) == 1040
        && drive(20, 1, 18446744073709551615) == 1041
}
"#;
    assert_generator_backend_parity(source, "true");
}

#[test]
fn generator_preserves_narrow_integers_across_yields() {
    let source = r#"
gen fn steps(start: i32) -> i32 eff [Fail[ArithOverflow]] {
    let mut current: i32 = start;
    yield current;
    current = wrapping_add(current, 1);
    yield current;
    yield current + 1;
}
fn collect_steps(start: i32) -> (i64, bool) {
    let mut cursor = steps(start);
    let mut value: i64 = 0;
    let failed = handle Fail[ArithOverflow] in {
        for item in inout cursor { value = wrapping_add(value, widen_i64(item)); }
        false
    } with { return value => value, raise(_, _) => true, };
    let fused = handle Fail[ArithOverflow] in {
        cursor.next().is_none()
    } with { return value => value, raise(_, _) => false, };
    (value, failed && fused)
}
gen fn widths(small: i8, medium: i16, word: u16) -> i64 {
    let signed8: i8 = wrapping_mul(small, 4);
    let signed16: i16 = wrapping_add(medium, 1);
    let unsigned16: u16 = wrapping_add(word, 1);
    yield widen_i64(signed8);
    yield widen_i64(signed16 >>% 17);
    yield widen_i64(~unsigned16);
    yield widen_i64(~signed8);
    yield widen_i64(wrapping_i16(65535u32));
}
fn main() -> bool {
    let mut total: i64 = 0;
    for item in widths(32, 32767, 65535) { total = wrapping_add(total, item); }
    collect_steps(-15) == (-42, false)
        && collect_steps(2147483646) == (4294967293, true)
        && collect_steps(2147483647) == (-2147483648, false)
        && total == 49149
}
"#;
    // The owned widths loop moves the live frame and rewinds the heap.
    // The borrowed cursor in collect_steps must stay in its original cell.
    // Pin both core modules (in configs order) in addition to running them.
    const RECLAIMING_CORES: [&str; WASM_CONFIG_COUNT] = [
        "671c44bfb89f84e7f5452599b62d4923d09ba212c51c07ab938be4830fcb97d1",
        "aee4ab633151cae99dd79ed08ad306164e241bd00041993b985b4e26bbbc359d",
        "ab50a7c12b9b0d370a3b99151c84ae7d13444dc887ded5162c001c420b713163",
        "5cff7e0569cecad3f5dcd6a153974183ed85ed99cb5ededd0ba4fbff7ce86df9",
    ];
    check_generator(source, "true", Some(&RECLAIMING_CORES));
}

#[test]
fn generator_preserves_binary32_words_across_suspension() {
    let source = r#"
gen fn values(start: f32) -> f32 {
    let mut current: f32 = start;
    yield current;
    current = (current + 2.0) * 3.0;
    yield current / 2.0;
    yield -(current % 2.0);
}
gen fn keep_bits(bits: u32) -> f32 {
    let current: f32 = f32::from_bits(bits);
    yield current;
    yield -current;
    yield current % 2.0;
}
fn main() -> bool {
    let mut stream = values(2.5);
    let a = stream.next().unwrap_or(0.0);
    let b = stream.next().unwrap_or(0.0);
    let c = stream.next().unwrap_or(0.0);
    let mut zeros = keep_bits(2147483648);
    let negative = zeros.next().unwrap_or(1.0);
    let positive = zeros.next().unwrap_or(1.0);
    let remainder = zeros.next().unwrap_or(1.0);
    let mut payloads = keep_bits(2143289401);
    let nan = payloads.next().unwrap_or(0.0);
    let negative_nan = payloads.next().unwrap_or(0.0);
    let bound: f32 = -32769.0;
    let midpoint: i64 = 16777217;
    let rounded: f32 = 16777216.0;
    a == 2.5 && b == 6.75 && widen_f64(c) == -1.5 && stream.next().is_none()
        && to_bits_f32(negative) == 2147483648 && to_bits_f32(positive) == 0
        && to_bits_f32(remainder) == 2147483648 && (negative, true) == (positive, true)
        && to_bits_f32(nan) == 2143289401 && to_bits_f32(negative_nan) == 4290773049
        && (nan, true) != (nan, true) && nearest_f32(midpoint) == rounded
        && saturating_i16(bound) == -32768
}
"#;
    assert_generator_backend_parity(source, "true");
}

#[test]
fn scoped_generator_rows_preserve_handler_identity() {
    for source in [
        include_str!("fixtures/bounded_generics/generator_scoped_rows.ves"),
        include_str!("fixtures/bounded_generics/generator_scoped_shadow.ves"),
    ] {
        assert_generator_backend_parity(source, "42");
    }
}

fn assert_generator_backend_parity(source: &str, expected: &str) {
    check_generator(source, expected, None);
}

fn check_generator(source: &str, expected: &str, reviewed: Option<&[&str; WASM_CONFIG_COUNT]>) {
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    assert_eq!(evaluate(&checked.world), expected);
    let port = package().entry("wasm_backend_compile", true);
    for (k, options) in configs().into_iter().enumerate() {
        let rust = wasm_backend::compile(&checked.world, "main", &options).expect("Rust Wasm");
        let vesper = compile_with(&checked.world, "main", &options, |input| port.words(input))
            .expect("Vesper Wasm");
        assert_eq!(rust.wit, vesper.wit);
        assert_eq!(rust.handlers, vesper.handlers);
        if let Some(hashes) = reviewed {
            let mut hash = blake3::Hasher::new();
            hash_core(&mut hash, rust.functions, &rust.core);
            hash_core(&mut hash, vesper.functions, &vesper.core);
            assert_eq!(hash.finalize().to_hex().as_str(), hashes[k], "{options:?}");
        } else {
            assert!(
                rust.core == vesper.core,
                "core module differs for {options:?}"
            );
        }
        let rust_result = run_main(&rust.component, rust.stack_switching);
        let vesper_result = run_main(&vesper.component, vesper.stack_switching);
        assert!(same_run(&rust_result, expected), "Rust Wasm: {rust_result}");
        assert_eq!(vesper_result, rust_result, "{options:?}");
    }
}

#[test]
fn generator_narrow_component_arguments_and_results_match_both_backends() {
    let source = r#"
copy struct Parcel { byte: i8, short: i16, word: i32, upper: u16 }
copy enum Input { Compact(Parcel), Shifted(i64, i8, i16, i32), Wide(i64, i64, i64, i64) }
copy struct Leaf { value: i16 }
gen fn parcels(sink input: Input) -> Input {
    yield Input::Wide(0, 0, 0, 0);
    yield input;
}
pub fn inspect(input: Input) -> (i64, Input) {
    let mut cursor = parcels(sink input);
    cursor.next();
    let value = cursor.next().unwrap_or(Input::Wide(0, 0, 0, 0));
    let total = match value {
        Input::Compact(p) => wrapping_add(wrapping_add(widen_i64(p.byte), widen_i64(p.short)),
            wrapping_add(widen_i64(p.word), widen_i64(p.upper))),
        Input::Shifted(base, byte, short, word) => wrapping_add(wrapping_add(base, widen_i64(byte)),
            wrapping_add(widen_i64(short), widen_i64(word))),
        Input::Wide(_, _, _, _) => 0,
    };
    (total, value)
}
gen fn shorts(value: i16) -> i16 { yield 0; yield value; }
pub fn leaf(value: i16) -> Leaf {
    let mut cursor = shorts(value);
    cursor.next();
    Leaf { value: cursor.next().unwrap_or(0) }
}
fn verify() -> bool {
    let compact = Input::Compact(Parcel { byte: -128, short: -32768, word: -2147483648, upper: 65535 });
    let shifted = Input::Shifted(17, -7, -130, -65537);
    inspect(compact) == (-2147451009, compact) && inspect(shifted) == (-65657, shifted)
        && leaf(-32768) == Leaf { value: -32768 }
}
"#;
    let compact = Val::Variant(
        "compact".into(),
        Some(Box::new(Val::Record(vec![
            ("byte".into(), Val::S8(i8::MIN)),
            ("short".into(), Val::S16(i16::MIN)),
            ("word".into(), Val::S32(i32::MIN)),
            ("upper".into(), Val::U16(u16::MAX)),
        ]))),
    );
    let shifted = Val::Variant(
        "shifted".into(),
        Some(Box::new(Val::Tuple(vec![
            Val::S64(17),
            Val::S8(-7),
            Val::S16(-130),
            Val::S32(-65537),
        ]))),
    );
    assert_generator_component_parity(
        source,
        &[
            (
                "inspect",
                vec![
                    (
                        compact.clone(),
                        Val::Tuple(vec![Val::S64(-2147451009), compact]),
                    ),
                    (shifted.clone(), Val::Tuple(vec![Val::S64(-65657), shifted])),
                ],
            ),
            (
                "leaf",
                vec![(
                    Val::S16(i16::MIN),
                    Val::Record(vec![("value".into(), Val::S16(i16::MIN))]),
                )],
            ),
        ],
    );
}

#[test]
fn generator_f32_component_arguments_and_results_match_both_backends() {
    let source = r#"
copy struct Cell { value: f32 }
copy enum Word { Float(f32), Bits(u32) }
copy enum Wide { Float(Cell), Double(f64), Integer(i64) }
gen fn keep(value: f32) -> f32 { yield -value; yield value; }
pub fn scalar(value: f32) -> f32 {
    let mut cursor = keep(value);
    cursor.next();
    cursor.next().unwrap_or(0.0)
}
pub fn leaf(cell: Cell) -> Cell { Cell { value: scalar(cell.value) } }
pub fn join_word(input: Word) -> (Word, u32) {
    match input {
        Word::Float(value) => {
            let resumed = scalar(value);
            (Word::Float(resumed), to_bits_f32(resumed))
        }
        Word::Bits(bits) => (Word::Bits(bits), bits),
    }
}
pub fn join_wide(input: Wide) -> (Wide, u32) {
    match input {
        Wide::Float(cell) => {
            let resumed = leaf(cell);
            (Wide::Float(resumed), to_bits_f32(resumed.value))
        }
        Wide::Double(value) => (Wide::Double(value), 0),
        Wide::Integer(value) => (Wide::Integer(value), 0),
    }
}
fn verify() -> bool {
    let zero: f32 = -0.0;
    let negative: f32 = -3.25;
    let cell = Cell { value: zero };
    let word = Word::Float(negative);
    let wide = Wide::Float(cell);
    to_bits_f32(scalar(zero)) == 2147483648 && scalar(negative) == negative
        && to_bits_f32(leaf(cell).value) == 2147483648
        && join_word(word) == (word, 3226468352u32)
        && join_word(Word::Bits(2147483648)) == (Word::Bits(2147483648), 2147483648u32)
        && join_wide(wide) == (wide, 2147483648u32)
        && join_wide(Wide::Double(-13.5)) == (Wide::Double(-13.5), 0u32)
        && join_wide(Wide::Integer(-99)) == (Wide::Integer(-99), 0u32)
}
"#;
    let zero = Val::Float32(-0.0);
    let negative = Val::Float32(-3.25);
    let cell = Val::Record(vec![("value".into(), zero.clone())]);
    let variant = |name: &str, value| Val::Variant(name.into(), Some(Box::new(value)));
    let tagged = |name, value, bits| {
        let input = variant(name, value);
        (input.clone(), Val::Tuple(vec![input, Val::U32(bits)]))
    };
    let sign = (-0.0f32).to_bits();
    assert_generator_component_parity(
        source,
        &[
            (
                "scalar",
                vec![(zero.clone(), zero), (negative.clone(), negative.clone())],
            ),
            ("leaf", vec![(cell.clone(), cell.clone())]),
            (
                "join_word",
                vec![
                    tagged("float", negative, (-3.25f32).to_bits()),
                    tagged("bits", Val::U32(sign), sign),
                ],
            ),
            (
                "join_wide",
                vec![
                    tagged("float", cell, sign),
                    tagged("double", Val::Float64(-13.5), 0),
                    tagged("integer", Val::S64(-99), 0),
                ],
            ),
        ],
    );
}

fn assert_generator_component_parity(source: &str, entries: &[(&str, Vec<(Val, Val)>)]) {
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let evaluator = vesper::runtime::Runtime::new(&checked.world)
        .run("verify", vec![])
        .expect("evaluator");
    assert_eq!(evaluator.to_string(), "true");
    let port = package().entry("wasm_backend_compile", true);
    for (entry, cases) in entries {
        for options in configs() {
            let rust = wasm_backend::compile(&checked.world, entry, &options).expect("Rust Wasm");
            let vesper = compile_with(&checked.world, entry, &options, |input| port.words(input))
                .expect("Vesper Wasm");
            assert_eq!(rust.wit, vesper.wit);
            assert!(
                rust.core == vesper.core,
                "{entry}: core modules differ for {options:?}"
            );
            for (param, expected) in cases {
                let args = std::slice::from_ref(param);
                let rust_result = call_main(&rust.component, rust.stack_switching, args);
                let vesper_result = call_main(&vesper.component, vesper.stack_switching, args);
                assert_eq!(
                    rust_result,
                    format!("{:?}", [expected]),
                    "{entry}: {options:?}"
                );
                assert_eq!(vesper_result, rust_result, "{entry}: {options:?}");
            }
        }
    }
}

#[test]
fn oversized_sequence_capacity_traps_in_both_backends() {
    let port = package().entry("wasm_backend_compile", true);
    for source in [
        "fn main() -> u64 {
            let cap: u64 = 18446744073709551615;
            let values = ChunkSeq::with_capacity[u64](cap);
            values.len()
        }",
        "fn main() -> u64 {
            let amount: u64 = 18446744073709551615;
            let mut values = ChunkSeq::new[u64]();
            values.push(42);
            values.reserve(amount);
            values.len()
        }",
    ] {
        let parsed = vesper::parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        for options in configs() {
            let rust = wasm_backend::compile(&checked.world, "main", &options).expect("Rust Wasm");
            let vesper = compile_with(&checked.world, "main", &options, |input| port.words(input))
                .expect("Vesper Wasm");
            assert_eq!(run_main(&rust.component, false), "trap", "Rust: {source}");
            assert_eq!(
                run_main(&vesper.component, false),
                "trap",
                "Vesper: {source}"
            );
        }
    }
}

#[test]
fn loop_lifetimes_match_the_evaluator() {
    port_runs_like_evaluator(&[
        r#"copy struct Pair { first: i64, second: i64 }
fn count(inout p: Pair) {
    loop {
        if p.first == 80 { break; }
        p = Pair { first: wrapping_add(p.first, p.second), second: 1 };
    }
}
fn main() -> i64 {
    let mut p = Pair { first: 0, second: 1 };
    count(inout p);
    p.first
}"#,
        r#"linear effect Counter { fn next() -> i64; }
copy struct Pair { first: i64, second: i64 }
fn main() -> i64 {
    handle Counter state s = Pair { first: 0, second: 1 } in {
        loop {
            if Counter::next() == 80 { break; }
        }
    } with {
        return (x, s) => s.first,
        next(s, k) => {
            let n = wrapping_add(s.first, s.second);
            k(n, Pair { first: n, second: 1 })
        },
    }
}"#,
        r#"fn main() -> i64 {
    let mut live = ChunkSeq::new[i64]();
    live.push(0);
    let mut i = 0;
    loop {
        if i == 80 { break; }
        if i < 64 { live.push(wrapping_add(i, 1)); }
        let mut scratch = ChunkSeq::new[i64]();
        scratch.push(i);
        i = wrapping_add(scratch.try_get(0).unwrap_or(0), 1);
    }
    if live.try_get(64).unwrap_or(-1) == 64 { i } else { -1 }
}"#,
        r#"fn count(inout i: i64) {
    loop {
        if i == 21 { break; }
        let mut xs = ChunkSeq::new[i64]();
        xs.push(i);
        i = wrapping_add(xs.try_get(0).unwrap_or(0), 1);
    }
}
fn main() -> i64 {
    let mut value = 0;
    count(inout value);
    value
}"#,
        r#"copy struct Pair { first: i64, second: i64 }
fn main() -> i64 {
    let mut p = Pair { first: 0, second: 1 };
    for _i in 0..5 {
        for _j in 0..5 {
            let old = p;
            p = Pair { first: wrapping_add(p.first, old.second), second: old.second };
            if p.first % 2 == 0 { continue; }
        }
    }
    p.first
}"#,
        r#"fn main() -> i64 {
    let mut n = 0;
    loop {
        if n == 21 { break; }
        let (xs, next) = (ChunkSeq::new[i64](), wrapping_add(n, 1));
        n = wrapping_add(next, wrapping_i64(xs.len()));
    }
    n
}"#,
        r#"linear effect Counter { fn next() -> i64; }
struct Pair { a: i64, b: i64 }
fn main() -> i64 {
    handle Counter state s = 0 in {
        let mut p = Pair { a: 0, b: 1 };
        loop {
            if p.a == 21 { break; }
            p = Pair { a: wrapping_add(p.a, Counter::next()), b: p.b };
        }
        p.a
    } with {
        return (x, s) => if x == s { s } else { -1 },
        next(s, k) => k(1, wrapping_add(s, 1)),
    }
}"#,
        // A live outer allocation and an alias must survive the inner loop.
        r#"fn main() -> i64 {
    let mut xs = ChunkSeq::new[i64]();
    xs.push(12);
    for i in 0..5 {
        for j in 0..6 {
            match xs.try_get_mut(0) {
                Option::Some(item) => item = wrapping_add(item, 1),
                Option::None => return -1,
            }
        }
    }
    xs.try_get(0).unwrap_or(-1)
}"#,
    ]);
}

#[test]
fn loops_run_like_the_evaluator() {
    let f = package().entry("wasm_backend_compile", true);
    let mut ran = 0;
    for (i, src) in LOOP_PROGRAMS.iter().enumerate() {
        let p = vesper::parser::parse(src);
        assert!(p.diagnostics.is_empty(), "#{i}: {:?}", p.diagnostics);
        let c = vesper::check::check(&p.module);
        assert!(c.diagnostics.is_empty(), "#{i}: {:?}", c.diagnostics);
        let expected = evaluate(&c.world);
        for (k, o) in configs().iter().enumerate() {
            let rust = wasm_backend::compile(&c.world, "main", o)
                .unwrap_or_else(|error| panic!("#{i} [{k}]: Rust refused {src}: {error}"));
            let program = backend_program(&c.world, o).expect("program");
            let input = wasm_input(&c.world, &program, "main", o).expect("input");
            let (core, wit) = match outcome(&f.words(&input)) {
                Outcome::Module { core, wit, .. } => (core, wit),
                o => panic!("#{i} [{k}]: the port refused {src}: {o:?}"),
            };
            assert_eq!(wit, rust.wit, "#{i} [{k}]: WIT differs");
            let component = wrap(core, &wit, o.world);
            let got = run_main(&component, false);
            if component != rust.component {
                let reference = run_main(&rust.component, false);
                assert_eq!(got, reference, "#{i} [{k}]: loop execution differs\n{src}");
            }
            assert!(
                same_run(&got, &expected),
                "#{i} [{k}]: wasm {got} vs evaluator {expected}\n{src}"
            );
            ran += 1;
        }
    }
    eprintln!("{ran} loop compilations ran like the evaluator");
}

/// Rust lowers none of the `Atomic` operations: each call becomes the
/// prelude's recursive body and traps. The port runs them as the evaluator
/// does, `compare_exchange` included.
#[test]
fn atomic_operations_run_like_the_evaluator() {
    port_runs_like_evaluator(&[
        r#"
        fn main() -> u64 {
            let a: Atomic[u64] = Atomic::new(5);
            let first = match a.compare_exchange(5, 9, MemoryOrder::SeqCst, MemoryOrder::Relaxed) {
                Ok(p) => p,
                Err(e) => wrapping_add(e, 100),
            };
            let second = match a.compare_exchange(5, 11, MemoryOrder::SeqCst, MemoryOrder::Relaxed) {
                Ok(p) => wrapping_add(p, 1000),
                Err(e) => wrapping_add(e, 200),
            };
            let third = a.load(MemoryOrder::SeqCst);
            a.fetch_add(4, MemoryOrder::Relaxed);
            let old = a.swap(7, MemoryOrder::AcqRel);
            wrapping_add(
                wrapping_add(wrapping_mul(first, 10000), wrapping_mul(second, 100)),
                wrapping_add(third, old),
            )
        }
    "#,
        r#"
        fn main() -> u64 {
            let a: Atomic[u8] = Atomic::new(250);
            let x = match a.compare_exchange(250, 3, MemoryOrder::AcqRel, MemoryOrder::Acquire) {
                Ok(p) => p,
                Err(e) => e,
            };
            let y = match a.compare_exchange(1, 2, MemoryOrder::SeqCst, MemoryOrder::SeqCst) {
                Ok(p) => p,
                Err(e) => e,
            };
            wrapping_add(widen_u64(x), wrapping_mul(widen_u64(y), 1000))
        }
    "#,
        r#"
        fn main() -> i64 {
            let a: Atomic[i32] = Atomic::new(-7);
            let r = match a.compare_exchange(-7, -9, MemoryOrder::SeqCst, MemoryOrder::Relaxed) {
                Ok(p) => p,
                Err(e) => e,
            };
            let s = match a.compare_exchange(-7, 4, MemoryOrder::SeqCst, MemoryOrder::Relaxed) {
                Ok(p) => p,
                Err(e) => e,
            };
            wrapping_add(widen_i64(r), wrapping_mul(widen_i64(s), 100))
        }
    "#,
        r#"
        fn main() -> u64 {
            let a: Atomic[bool] = Atomic::new(false);
            let won = match a.compare_exchange(false, true, MemoryOrder::SeqCst, MemoryOrder::Relaxed) {
                Ok(_) => 1u64,
                Err(_) => 2u64,
            };
            let lost = match a.compare_exchange(false, true, MemoryOrder::SeqCst, MemoryOrder::Relaxed) {
                Ok(_) => 10u64,
                Err(held) => if held { 20u64 } else { 30u64 },
            };
            wrapping_add(won, lost)
        }
    "#,
    ]);
}

#[test]
fn refusal_diagnostics_match_rust() {
    let refusal_entry = package().entry("wasm_backend_refusal_text", true);
    let cases = [
        (
            "unknown ir operation",
            "fn main() -> u64 { if Isa::supported[Baseline128]() { let v: Vec[i64, 2] = Vec::splat(1); } 0 }",
        ),
        (
            "equality generic op",
            "fn id(x: i64) -> i64 { x } fn main() -> u64 { let a = id; let b = id; if a == b { 1 } else { 0 } }",
        ),
        (
            "128-bit constant table",
            "copy struct Table { value: u128 }
             const USED: Table = Table { value: 42u128 };
             fn main() -> u64 { if USED.value == 42u128 { 42 } else { 0 } }",
        ),
        (
            "128-bit rotation count",
            "fn rotate_byte(value: i8, count: u128) -> i8 { rotate_right(value, count) }
             fn main() -> u64 { let count: u128 = 3; if rotate_byte(1, count) != -128 { 1 } else { 0 } }",
        ),
        (
            "signed 128-bit rotation count",
            "fn rotate_word(value: u64, count: i128) -> u64 { rotate_left(value, count) }
             fn main() -> u64 { let n: i128 = -1; if rotate_word(2, n) != 1 { 1 } else { 0 } }",
        ),
        (
            "f32 square root intrinsic",
            "fn main() -> u64 { let x: f32 = 2.5; let y = sqrt(x); 0 }",
        ),
        (
            "f64 absolute value intrinsic",
            "fn main() -> u64 { let x: f64 = 2.5; let y = abs(x); 0 }",
        ),
        (
            "f32 minimum intrinsic",
            "fn main() -> u64 { let x: f32 = 2.5; let y = min(x, x); 0 }",
        ),
        (
            "f64 maximum intrinsic",
            "fn main() -> u64 { let x: f64 = 2.5; let y = max(x, x); 0 }",
        ),
        (
            "byte sum sequence operation",
            "fn main() -> u64 {
                 let mut bytes = ChunkSeq::new[u8]();
                 bytes.push(1);
                 bytes.sum_be16()
             }",
        ),
        (
            "ascii case equality sequence operation",
            "fn main() -> u64 {
                 let mut bytes = ChunkSeq::new[u8]();
                 bytes.push(65);
                 if bytes.eq_ignore_ascii_case(in bytes.as_slice()) { 1 } else { 0 }
             }",
        ),
        (
            "exit through a continuation-capturing handler",
            "linear effect Ask { fn ask() -> i64; }
             fn main() -> i64 {
                 handle Ask in { if Ask::ask() == 1 { return 5; } 6 } with {
                     return x => x,
                     ask(k) => { let v = k(1); wrapping_add(v, 1) },
                 }
             }",
        ),
        ("first class continuation", ALIASED_RESUME),
    ];
    for (label, source) in cases {
        let parsed = vesper::parser::parse(source);
        assert!(
            parsed.diagnostics.is_empty(),
            "{label}: {:?}",
            parsed.diagnostics
        );
        let checked = vesper::check::check(&parsed.module);
        assert!(
            checked.diagnostics.is_empty(),
            "{label}: {:?}",
            checked.diagnostics
        );
        for options in configs() {
            let rust_err = wasm_backend::compile(&checked.world, "main", &options)
                .expect_err(&format!("{label}: expected Rust refusal"));
            let rust_text = rust_err.to_string();
            let program = backend_program(&checked.world, &options).expect("program");
            let input = wasm_input(&checked.world, &program, "main", &options).expect("input");
            let vesper_text = refusal_entry.text(&input);
            // Only the WasmFX backend can resume via an alias. Check its
            // success here and the result against the evaluator above.
            if source == ALIASED_RESUME && options.effects == EffectLowering::StackSwitching {
                const MODULE_ACCEPTED: &str = "ok";
                assert_eq!(vesper_text, MODULE_ACCEPTED, "{label}");
            } else {
                assert_eq!(vesper_text, rust_text, "{label}");
            }
        }
    }
    let limit_parsed = vesper::parser::parse("fn main() -> i64 { 1 }");
    assert!(limit_parsed.diagnostics.is_empty());
    let limit_checked = vesper::check::check(&limit_parsed.module);
    assert!(limit_checked.diagnostics.is_empty());
    let limit_program = backend_program(&limit_checked.world, &configs()[0]).expect("program");
    for (label, mut options) in [
        ("max_memory_pages=0", configs()[0].clone()),
        ("max_instructions=1", configs()[0].clone()),
        ("nexus plugin entry signature", configs()[0].clone()),
    ] {
        if label == "max_memory_pages=0" {
            options.max_memory_pages = 0;
        } else if label == "max_instructions=1" {
            options.max_instructions = 1;
        } else {
            options.world = wasm_backend::WasmWorld::NexusPlugin;
        }
        let rust_err = wasm_backend::compile(&limit_checked.world, "main", &options)
            .expect_err(&format!("{label}: expected Rust refusal"));
        let rust_text = rust_err.to_string();
        let input =
            wasm_input(&limit_checked.world, &limit_program, "main", &options).expect("input");
        let vesper_text = refusal_entry.text(&input);
        assert_eq!(vesper_text, rust_text, "{label}");
    }
}

// ---- threaded modules (issue #6877, slice 3 of #6872) ----------------------

/// The wasm bytes each threaded program checks: the atomic operations on
/// every cell width, then `parallel_for` over a shared `Atomic[u64]`.
const THREADED_ATOMICS_SOURCE: &str = r#"
fn main() -> u64 {
    let a: Atomic[u64] = Atomic::new(5);
    let first = a.fetch_add(3, MemoryOrder::SeqCst);
    let second = a.swap(100, MemoryOrder::SeqCst);
    a.store(wrapping_add(second, 1), MemoryOrder::Release);
    let third = a.fetch_sub(1, MemoryOrder::AcqRel);
    let fourth = a.fetch_or(3, MemoryOrder::Relaxed);
    let fifth = a.fetch_and(102, MemoryOrder::Relaxed);
    let sixth = a.fetch_xor(255, MemoryOrder::Relaxed);
    let hit = match a.compare_exchange(sixth, 7, MemoryOrder::SeqCst, MemoryOrder::SeqCst) {
        Result::Ok(old) => old,
        Result::Err(old) => wrapping_add(1000000, old),
    };
    let miss = match a.compare_exchange(1, 9, MemoryOrder::SeqCst, MemoryOrder::SeqCst) {
        Result::Ok(old) => old,
        Result::Err(old) => wrapping_add(1000000, old),
    };
    let b: Atomic[u8] = Atomic::new(250);
    let wrapped = b.fetch_add(10, MemoryOrder::SeqCst);
    let narrow = b.load(MemoryOrder::SeqCst);
    let c: Atomic[u32] = Atomic::new(4294967290);
    let c_old = c.fetch_add(10, MemoryOrder::SeqCst);
    let c_new = c.load(MemoryOrder::SeqCst);
    let mut sum: u64 = first;
    sum = wrapping_add(sum, wrapping_mul(second, 3));
    sum = wrapping_add(sum, wrapping_mul(third, 5));
    sum = wrapping_add(sum, wrapping_mul(fourth, 7));
    sum = wrapping_add(sum, wrapping_mul(fifth, 11));
    sum = wrapping_add(sum, wrapping_mul(sixth, 13));
    sum = wrapping_add(sum, wrapping_mul(hit, 17));
    sum = wrapping_add(sum, wrapping_mul(miss, 19));
    sum = wrapping_add(sum, wrapping_mul(a.into_inner(), 23));
    sum = wrapping_add(sum, wrapping_mul(widen_u64(wrapped), 29));
    sum = wrapping_add(sum, wrapping_mul(widen_u64(narrow), 31));
    sum = wrapping_add(sum, wrapping_mul(widen_u64(c_old), 37));
    wrapping_add(sum, wrapping_mul(widen_u64(c_new), 41))
}
"#;

/// A 4-way parallel sum, then a second job on the same pool whose iterations
/// allocate on the worker's own heap.
const THREADED_POOL_SOURCE: &str = r#"
struct Job {
    xs: ChunkSeq[u64],
    chunk: u64,
    total: Atomic[u64]
}

fn sum_chunk(in job: Job, i: u64) {
    let mut s: u64 = 0;
    let lo: u64 = wrapping_mul(i, job.chunk);
    for k in 0..job.chunk {
        match job.xs.try_get(wrapping_add(lo, k)) {
            Option::Some(v) => {
                s = wrapping_add(s, v);
            },
            Option::None => {},
        }
    }
    job.total.fetch_add(s, MemoryOrder::Relaxed);
}

fn count_squares(in job: Job, i: u64) {
    let mut squares = ChunkSeq::new[u64]();
    for k in 0..200 {
        squares.push(wrapping_mul(k, k));
    }
    let mut s: u64 = 0;
    for k in 0..squares.len() {
        match squares.try_get(k) {
            Option::Some(v) => {
                s = wrapping_add(s, v);
            },
            Option::None => {},
        }
    }
    job.total.fetch_add(s, MemoryOrder::Relaxed);
}

fn main() -> u64 {
    let mut xs: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for i in 0..4000 {
        xs.push(i);
    }
    let job = Job { xs: xs, chunk: 1000, total: Atomic::new(0) };
    parallel_for(in job, 4, sum_chunk);
    let first = job.total.load(MemoryOrder::SeqCst);
    job.total.store(0, MemoryOrder::SeqCst);
    parallel_for(in job, 64, count_squares);
    wrapping_add(first, job.total.load(MemoryOrder::SeqCst))
}
"#;

/// The names of a core module's exports, from its export section.
fn core_export_names(core: &[u8]) -> Vec<String> {
    fn leb(bytes: &[u8], at: &mut usize) -> usize {
        let (mut value, mut shift) = (0usize, 0);
        loop {
            let byte = bytes[*at];
            *at += 1;
            value |= ((byte & 0x7f) as usize) << shift;
            if byte & 0x80 == 0 {
                return value;
            }
            shift += 7;
        }
    }
    let mut at = 8;
    while at < core.len() {
        let id = core[at];
        at += 1;
        let size = leb(core, &mut at);
        if id != 7 {
            at += size;
            continue;
        }
        let mut names = vec![];
        for _ in 0..leb(core, &mut at) {
            let len = leb(core, &mut at);
            names.push(String::from_utf8_lossy(&core[at..at + len]).into_owned());
            at += len;
            at += 1;
            leb(core, &mut at);
        }
        return names;
    }
    vec![]
}

/// Times the pool program runs, a new host and module instance each, to catch
/// a lost wake-up or a worker that misses a job.
const THREADED_POOL_RUNS: usize = 25;

/// The shared memory the host gives a threaded module, as its import asks
/// (`env.memory`), and the pages it needs at least.
const THREADED_MEMORY: (&str, &str) = ("env", "memory");

/// `main` of the threaded core module `core`, run in process the way
/// wasi-threads runs a module: `wasi.thread-spawn(arg)` instantiates the
/// module again on a new thread over the same shared memory and calls its
/// `wasi_thread_start(tid, arg)`. The Wasmtime CLI dropped wasi-threads in 50;
/// crates/vesper-stage2-runner is the product's host. The answer is the
/// entry's `i64` result, or the trap, and the threads the module spawned.
fn run_threaded(core: &[u8]) -> (String, usize) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI32, Ordering};
    use wasmtime::{Config, Engine, Linker, Module, SharedMemory, Store, Val};
    let mut config = Config::new();
    config.wasm_threads(true);
    config.shared_memory(true);
    config.wasm_memory64(true);
    config.memory_reservation(THREADED_RESERVATION_BYTES);
    let engine = Engine::new(&config).expect("engine");
    let module = Module::new(&engine, core).expect("the threaded module validates");
    let import = module
        .imports()
        .find(|i| i.module() == THREADED_MEMORY.0 && i.name() == THREADED_MEMORY.1)
        .expect("the shared memory import");
    let wasmtime::ExternType::Memory(ty) = import.ty() else {
        panic!("env.memory is not a memory");
    };
    assert!(ty.is_shared(), "the memory import is not shared");
    let memory = SharedMemory::new(&engine, ty).expect("shared memory");
    let mut linker = Linker::<()>::new(&engine);
    linker
        .define(
            &mut Store::new(&engine, ()),
            THREADED_MEMORY.0,
            THREADED_MEMORY.1,
            memory,
        )
        .unwrap();
    let next_tid = Arc::new(AtomicI32::new(1));
    let spawned = Arc::new(std::sync::Mutex::new(vec![]));
    let pre_cell: Arc<std::sync::OnceLock<wasmtime::InstancePre<()>>> = Arc::default();
    {
        let (next_tid, spawned, pre_cell, engine) = (
            next_tid.clone(),
            spawned.clone(),
            pre_cell.clone(),
            engine.clone(),
        );
        linker
            .func_wrap(
                "wasi",
                "thread-spawn",
                move |_: wasmtime::Caller<'_, ()>, arg: i32| {
                    let tid = next_tid.fetch_add(1, Ordering::SeqCst);
                    let (pre_cell, engine) = (pre_cell.clone(), engine.clone());
                    let handle = std::thread::spawn(move || {
                        let pre = pre_cell.get().expect("the module is instantiated");
                        let mut store = Store::new(&engine, ());
                        let instance = pre.instantiate(&mut store).expect("worker instance");
                        let start = instance
                            .get_typed_func::<(i32, i32), ()>(&mut store, "wasi_thread_start")
                            .expect("wasi_thread_start");
                        start.call(&mut store, (tid, arg)).expect("worker runs");
                    });
                    spawned.lock().unwrap().push(handle);
                    tid
                },
            )
            .unwrap();
    }
    let pre = linker.instantiate_pre(&module).expect("link");
    pre_cell.set(pre.clone()).ok();
    let mut store = Store::new(&engine, ());
    let instance = match pre.instantiate(&mut store) {
        Ok(i) => i,
        Err(e) => return (format!("instantiate: {e:#}"), 0),
    };
    let entry = core_export_names(core)
        .into_iter()
        .find(|name| name.ends_with("main"))
        .expect("an export of main");
    let main = instance.get_func(&mut store, &entry).expect("main");
    let mut results = vec![Val::I64(0); main.ty(&store).results().len()];
    let outcome = main.call(&mut store, &[], &mut results);
    if let Some(stop) = instance.get_func(&mut store, "vesper_pool_stop") {
        stop.call(&mut store, &[], &mut []).expect("stop");
    }
    let handles: Vec<_> = spawned.lock().unwrap().drain(..).collect();
    let workers = handles.len();
    for handle in handles {
        handle.join().expect("worker thread");
    }
    let answer = match outcome {
        Ok(()) => match results.as_slice() {
            [Val::I64(v)] => (*v as u64).to_string(),
            other => format!("{other:?}"),
        },
        Err(e) => format!("trap: {e:#}"),
    };
    (answer, workers)
}

/// The port's core module for `source` with `threads` workers.
fn threaded_core(source: &str, threads: u64) -> Vec<u8> {
    threaded_core_with(source, threads, &WasmOptions::default())
}

/// The port's core module for `source` with `threads` workers under `options`.
fn threaded_core_with(source: &str, threads: u64, options: &WasmOptions) -> Vec<u8> {
    let port = package().entry("wasm_backend_compile", false);
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let program = backend_program(&checked.world, options).expect("program");
    let input = wasm_words::wasm_input_threaded(&checked.world, &program, "main", options, threads)
        .expect("input");
    match outcome(&port.words(&input)) {
        Outcome::Module { core, .. } => core,
        result => panic!("port refused {source}: {result:?}"),
    }
}

/// The evaluator's answer for `source`, as the number it prints.
fn evaluator_number(source: &str) -> String {
    let parsed = vesper::parser::parse(source);
    let checked = vesper::check::check(&parsed.module);
    evaluate(&checked.world)
}

/// The single-threaded module of `source` is the module the port always built:
/// no shared memory import, no atomic instruction.
#[test]
fn threaded_off_builds_no_shared_memory() {
    let core = threaded_core(THREADED_ATOMICS_SOURCE, 0);
    let names = core_export_names(&core);
    assert!(!names.iter().any(|n| n == "wasi_thread_start"), "{names:?}");
    assert!(
        !core.windows(2).any(|w| w == [0xfe, 0x1f]),
        "atomic rmw in an unthreaded module"
    );
}

/// 32 workers in a 1 GiB heap (16384 pages): their slabs share a quarter of the
/// memory, so the module still builds and runs.
#[test]
fn many_workers_in_a_small_heap_share_a_quarter_of_it() {
    const SMALL_HEAP_PAGES: u32 = 16_384;
    const MANY_WORKERS: u64 = 32;
    let options = WasmOptions {
        max_memory_pages: SMALL_HEAP_PAGES,
        ..WasmOptions::default()
    };
    let core = threaded_core_with(THREADED_ATOMICS_SOURCE, MANY_WORKERS, &options);
    let (got, _) = run_threaded(&core);
    assert_eq!(got, evaluator_number(THREADED_ATOMICS_SOURCE));
}

#[test]
fn threaded_atomics_run_like_the_evaluator() {
    let core = threaded_core(THREADED_ATOMICS_SOURCE, 2);
    let names = core_export_names(&core);
    assert!(names.iter().any(|n| n == "wasi_thread_start"), "{names:?}");
    let (got, workers) = run_threaded(&core);
    assert_eq!(
        got,
        evaluator_number(THREADED_ATOMICS_SOURCE),
        "wasm vs evaluator"
    );
    assert_eq!(workers, 0, "no parallel_for, so no thread starts");
}

/// `parallel_for` in a module that is not threaded runs the prelude's
/// sequential schedule: no pool, no import beyond the program's own.
#[test]
fn parallel_for_in_an_unthreaded_module_is_the_sequential_loop() {
    use wasmtime::{Engine, Linker, Module, Store, Val};
    let core = threaded_core(THREADED_POOL_SOURCE, 0);
    let names = core_export_names(&core);
    assert!(!names.iter().any(|n| n == "wasi_thread_start"), "{names:?}");
    let engine = Engine::default();
    let module = Module::new(&engine, &core).expect("the module validates");
    let mut store = Store::new(&engine, ());
    let instance = Linker::<()>::new(&engine)
        .instantiate(&mut store, &module)
        .expect("the module needs no host import");
    let entry = names
        .into_iter()
        .find(|name| name.ends_with("main"))
        .expect("an export of main");
    let main = instance.get_func(&mut store, &entry).expect("main");
    let mut results = vec![Val::I64(0); main.ty(&store).results().len()];
    main.call(&mut store, &[], &mut results).expect("main runs");
    let got = match results.as_slice() {
        [Val::I64(v)] => (*v as u64).to_string(),
        other => format!("{other:?}"),
    };
    assert_eq!(
        got,
        evaluator_number(THREADED_POOL_SOURCE),
        "wasm vs evaluator"
    );
}

#[test]
fn threaded_parallel_for_runs_like_the_evaluator() {
    const WORKERS: u64 = 3;
    let core = threaded_core(THREADED_POOL_SOURCE, WORKERS);
    for run in 0..THREADED_POOL_RUNS {
        let (got, workers) = run_threaded(&core);
        assert_eq!(
            got,
            evaluator_number(THREADED_POOL_SOURCE),
            "run {run}: wasm vs evaluator"
        );
        assert_eq!(workers as u64, WORKERS, "run {run}: one pool, started once");
    }
}

/// Static data in a threaded module: its start function copies the passive
/// segments in, so the function section has to declare it (the port builder,
/// which has data, was refused by validation before).
const THREADED_DATA_SOURCE: &str = r#"
fn main() -> u64 {
    let text = "static data in a threaded module";
    text.len()
}
"#;

#[test]
fn threaded_modules_with_static_data_validate_and_run() {
    let core = threaded_core(THREADED_DATA_SOURCE, 2);
    let (got, workers) = run_threaded(&core);
    assert_eq!(
        got,
        evaluator_number(THREADED_DATA_SOURCE),
        "wasm vs evaluator"
    );
    assert_eq!(workers, 0, "no parallel_for, so no thread starts");
}

/// The memory a wide threaded module may reserve in the test host, in bytes:
/// room for `WIDE_THREADED_PAGES` 64 KiB pages.
const THREADED_RESERVATION_BYTES: u64 = 8 << 30;

/// The first page limit past 32-bit addressing: the heap is memory64, the
/// canonical ABI window a separate 32-bit memory.
const WIDE_THREADED_PAGES: u32 = 65_537;

/// Wide (memory64) heap and threads together: the shared heap is 64-bit, each
/// instance has its own growable canonical memory.
fn wide_threaded_options() -> WasmOptions {
    WasmOptions {
        max_memory_pages: WIDE_THREADED_PAGES,
        ..WasmOptions::default()
    }
}

#[test]
fn wide_threaded_instances_grow_canonical_memory_independently() {
    use wasmtime::{Config, Engine, ExternType, Linker, Module, SharedMemory, Store};
    const WORKERS: u64 = 3;
    const ALIGNMENT: u32 = 8;
    const OVER_WORKER_LIMIT: u32 = (64 << 20) + ALIGNMENT;
    const MAX_INITIAL_PAGES: u64 = 2;
    let core = threaded_core_with(
        "fn main(in bytes: Slice[u8]) -> u64 { bytes.len() }",
        WORKERS,
        &wide_threaded_options(),
    );
    let mut config = Config::new();
    config
        .wasm_threads(true)
        .shared_memory(true)
        .wasm_memory64(true);
    config.memory_reservation(THREADED_RESERVATION_BYTES);
    let engine = Engine::new(&config).unwrap();
    let module = Module::new(&engine, core).unwrap();
    let mut store = Store::new(&engine, ());
    let mut linker = Linker::new(&engine);
    let heap = module
        .imports()
        .find_map(|i| match i.ty() {
            ExternType::Memory(ty) if ty.is_shared() => Some(ty),
            _ => None,
        })
        .unwrap();
    let shared = SharedMemory::new(&engine, heap).unwrap();
    linker
        .define(&mut store, THREADED_MEMORY.0, THREADED_MEMORY.1, shared)
        .unwrap();
    linker.define_unknown_imports_as_traps(&module).unwrap();
    let first = linker.instantiate(&mut store, &module).unwrap();
    let second = linker.instantiate(&mut store, &module).unwrap();
    let a = first.get_memory(&mut store, "memory").unwrap();
    let b = second.get_memory(&mut store, "memory").unwrap();
    let initial = b.size(&store);
    assert!(initial <= MAX_INITIAL_PAGES);
    let alloc = first
        .get_typed_func::<(u32, u32, u32, u32), u32>(&mut store, "cabi_realloc")
        .unwrap();
    let start = alloc
        .call(&mut store, (0, 0, ALIGNMENT, OVER_WORKER_LIMIT))
        .unwrap();
    let end = start.checked_add(OVER_WORKER_LIMIT - 1).unwrap();
    a.write(&mut store, end as usize, &[42]).unwrap();
    assert!(a.size(&store) > initial);
    assert_eq!(b.size(&store), initial);
    assert!(alloc.call(&mut store, (0, 0, ALIGNMENT, u32::MAX)).is_err());
}

#[test]
fn wide_threaded_modules_export_the_worker_entry() {
    let core = threaded_core_with(THREADED_POOL_SOURCE, 3, &wide_threaded_options());
    let names = core_export_names(&core);
    assert!(names.iter().any(|n| n == "wasi_thread_start"), "{names:?}");
}

#[test]
fn wide_threaded_static_data_and_atomics_run_like_the_evaluator() {
    for source in [THREADED_DATA_SOURCE, THREADED_ATOMICS_SOURCE] {
        let core = threaded_core_with(source, 2, &wide_threaded_options());
        let (got, workers) = run_threaded(&core);
        assert_eq!(got, evaluator_number(source), "wasm vs evaluator");
        assert_eq!(workers, 0, "no parallel_for, so no thread starts");
    }
}

#[test]
fn wide_threaded_parallel_for_runs_like_the_evaluator() {
    const WORKERS: u64 = 3;
    let core = threaded_core_with(THREADED_POOL_SOURCE, WORKERS, &wide_threaded_options());
    for run in 0..THREADED_POOL_RUNS {
        let (got, workers) = run_threaded(&core);
        assert_eq!(
            got,
            evaluator_number(THREADED_POOL_SOURCE),
            "run {run}: wasm vs evaluator"
        );
        assert_eq!(workers as u64, WORKERS, "run {run}: one pool, started once");
    }
}
