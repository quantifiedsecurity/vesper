//! The input of `@vesper/check-loops-atomics`' atomics task built in Vesper
//! from the source alone (packages/vesper-check-lower-input, atomics.ves),
//! in place of the Rust encoding of the Rust checked world and program
//! (`atomics_vesper` of tests/self_host_check_loops_atomics.rs: the world's
//! functions, the module's items and the lowered Place IR).
//!
//! The chain is check-collect, check-world's core typing input, core
//! typing, then (for a world with the atomic prelude, whose Place IR the
//! checker reads) the lowering input and @vesper/place-ir-lower; the
//! package writes the context and the atomics section and runs the task
//! (`needs_prelude`, `needs_workers`, `check_world`, `check_program`) over
//! that stream in-process (`atomics_mutants_from_source`). For every file
//! the package does not decline, the text must be Rust's of the Rust
//! checked world and `ir::lower_world`'s program, on the world as written
//! and on each mutant of tests/self_host_check_loops_atomics.rs (the
//! program's private cell; literal orders rotated or made non-literal,
//! `Atomic::new` made a struct literal, `parallel_for` data made `inout`
//! and its body a non-function), which the package applies to its own
//! stream.
//!
//! The streams are not compared byte for byte: the Vesper context writes
//! names and types in symbol and type-id order, the Rust encoder in order
//! of first use, so the same input has other indices.

#[path = "common/check_harness.rs"]
mod check_harness;

use check_harness::*;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::OnceLock;
use vesper::ast::{Diagnostic, Expr, ExprKind, Module, Pass, Statement};
use vesper::check::World;

/// The first word of `atomics_mutants_from_source` and of each mutant's
/// answer (lib.ves): the answer follows `PRODUCED`; any other value is a
/// decline reason.
const PRODUCED: u64 = 1;

/// The mutants `atomics_mutants_from_source` answers for (atomics.ves
/// `atomics_mutant_count`): the world as written with its program, the
/// program's cell mutant, then `atomic_mutant` 1 to 8 without a program.
const MUTANTS: usize = 10;

/// The decline reasons of lib.ves, by code (codes 10, 11 and 13 belong to
/// the IR check and the regions task, which this stream does not reach).
const REASONS: [&str; 16] = [
    "check-world declines",
    "",
    "built-in Region (normalized signatures)",
    "a function body core typing does not check",
    "core typing skipped or reported",
    "a closure or handler with unknown moves (lowering)",
    "an unknown type or a wide span",
    "check-collect reports a diagnostic",
    "an integer literal type past 64 bits",
    "the Vesper lowering skipped a function",
    "",
    "",
    "ADTs that do not line up with their declarations",
    "",
    "a node without a child the Rust AST holds",
    "lowered value types out of id order",
];

/// The decline count key of a world whose program Rust's lowering panics
/// on (the checker reads the program of a world with the atomic prelude).
const RUST_PANICS: u64 = u64::MAX;

fn input_package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-check-lower-input"))
}

fn render(ds: &[Diagnostic]) -> String {
    let mut s = String::new();
    for d in ds {
        writeln!(
            s,
            "{} {} {} {}",
            d.code, d.span.start, d.span.end, d.message
        )
        .unwrap();
        if let Some(h) = &d.help {
            writeln!(s, "  help: {h}").unwrap();
        }
        for l in &d.related {
            writeln!(s, "  related {} {} {}", l.span.start, l.span.end, l.message).unwrap();
        }
    }
    s
}

/// The atomics task's text of `module`, `world` and `program`
/// (`atomics_rust` of tests/self_host_check_loops_atomics.rs).
fn rust_text(module: &Module, world: &World, program: Option<&vesper::ir::Program>) -> String {
    let mut s = format!(
        "prelude {} workers {}\n",
        u8::from(vesper::atomics::needs_prelude(module)),
        u8::from(vesper::atomics::needs_workers(module))
    );
    s.push_str(&render(&vesper::atomics::check_world(world)));
    if let Some(p) = program {
        s.push_str(&render(&vesper::atomics::check_program(world, p)));
    }
    s
}

fn children(e: &mut Expr) -> Vec<&mut Expr> {
    match &mut e.kind {
        ExprKind::Literal(_) | ExprKind::Name(_) | ExprKind::Continue => vec![],
        ExprKind::Tuple(es) => es.iter_mut().collect(),
        ExprKind::Struct { fields, .. } => fields.iter_mut().map(|(_, e)| e).collect(),
        ExprKind::Block { statements, tail } => {
            let mut out: Vec<&mut Expr> = statements
                .iter_mut()
                .map(|s| match s {
                    Statement::Let { value, .. } => value,
                    Statement::Expr(e) => e,
                })
                .collect();
            if let Some(t) = tail {
                out.push(t);
            }
            out
        }
        ExprKind::Call { callee, args, .. } => {
            let mut out = vec![&mut **callee];
            out.extend(args.iter_mut().map(|a| &mut a.expr));
            out
        }
        ExprKind::Field(e, _) | ExprKind::Try(e) | ExprKind::Unary(_, e) | ExprKind::Loop(e) => {
            vec![&mut **e]
        }
        ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) => {
            vec![&mut **a, &mut **b]
        }
        ExprKind::If {
            condition,
            then,
            otherwise,
        } => {
            let mut out = vec![&mut **condition, &mut **then];
            if let Some(o) = otherwise {
                out.push(o);
            }
            out
        }
        ExprKind::Match { value, arms } => {
            let mut out = vec![&mut **value];
            out.extend(arms.iter_mut().map(|(_, e)| e));
            out
        }
        ExprKind::Closure { body, .. } => vec![&mut **body],
        ExprKind::Handle {
            state,
            body,
            ret,
            ops,
            ..
        } => {
            let mut out = vec![];
            if let Some((_, e)) = state {
                out.push(&mut **e);
            }
            out.push(&mut **body);
            out.push(&mut ret.body);
            out.extend(ops.iter_mut().map(|c| &mut c.body));
            out
        }
        ExprKind::For { iter, body, .. } => vec![&mut **iter, &mut **body],
        ExprKind::Range { start, end, .. } => vec![&mut **start, &mut **end],
        ExprKind::Break(v) | ExprKind::Return(v) => v.iter_mut().map(|e| &mut **e).collect(),
    }
}

/// The world rewrites of `atomic_mutant` (tests/self_host_check_loops_atomics.rs):
/// literal orders rotated by `m` (1 to 4, below `NON_LITERAL`) or made
/// non-literal (5),
/// `Atomic::new` calls made struct literals (6), `parallel_for` data made
/// `inout` (7) and its body a name that is not a function (8).
const NON_LITERAL: usize = 5;
const STRUCT_LITERAL: usize = 6;
const INOUT_DATA: usize = 7;
const NOT_A_FUNCTION: usize = 8;
/// The arguments of the calls the rewrites take.
const ATOMIC_NEW_ARGS: usize = 1;
const PARALLEL_FOR_ARGS: usize = 3;
const PARALLEL_FOR_BODY: usize = 2;

fn atomic_mutant(world: &World, m: usize) -> World {
    fn walk(e: &mut Expr, m: usize) {
        for c in children(e) {
            walk(c, m);
        }
        match &mut e.kind {
            ExprKind::Name(n) if (1..=NON_LITERAL).contains(&m) => {
                if let Some(o) = n.strip_prefix("MemoryOrder::") {
                    let orders = vesper::atomics::ORDERS;
                    if let Some(i) = orders.iter().position(|x| *x == o) {
                        *n = if m == NON_LITERAL {
                            "order".into()
                        } else {
                            format!("MemoryOrder::{}", orders[(i + m) % orders.len()])
                        };
                    }
                }
            }
            ExprKind::Call { callee, args, .. } => {
                let name = match &callee.kind {
                    ExprKind::Name(n) => n.clone(),
                    _ => String::new(),
                };
                if m == STRUCT_LITERAL && name == "Atomic::new" && args.len() == ATOMIC_NEW_ARGS {
                    let value = args[0].expr.clone();
                    e.kind = ExprKind::Struct {
                        name: "Atomic".into(),
                        fields: vec![("cell".into(), value)],
                    };
                } else if name == vesper::atomics::PARALLEL_FOR && args.len() == PARALLEL_FOR_ARGS {
                    if m == INOUT_DATA {
                        args[0].pass = Pass::Inout;
                    } else if m == NOT_A_FUNCTION {
                        args[PARALLEL_FOR_BODY].expr.kind = ExprKind::Name("not_a_function".into());
                    }
                }
            }
            _ => {}
        }
    }
    let mut w = world.clone();
    for f in w.functions.values_mut() {
        if let Some(b) = &mut f.body {
            walk(b, m);
        }
    }
    w
}

/// The IR mutant (`cell_mutant`): every read, write and projection of an
/// `Atomic` root or value names the private cell.
fn cell_mutant(p: &vesper::ir::Program) -> vesper::ir::Program {
    use vesper::ir::Op;
    let is_cell = |t: Option<&vesper::ast::Type>| t.and_then(vesper::atomics::cell_type).is_some();
    let mut p = p.clone();
    for f in p.functions.values_mut() {
        let locals = f.locals.clone();
        let params = f.params.clone();
        let values = f.values.clone();
        let root_type = |root: &str| {
            locals
                .get(root)
                .or_else(|| params.iter().find(|q| q.name == root).map(|q| &q.ty))
                .cloned()
        };
        for b in &mut f.blocks {
            for i in &mut b.instructions {
                match &mut i.op {
                    Op::Read { root, path, .. } if is_cell(root_type(root).as_ref()) => {
                        *path = vec!["cell".into()];
                    }
                    Op::Write { place, .. } => {
                        let root = place.split('.').next().unwrap_or_default().to_string();
                        if is_cell(root_type(&root).as_ref()) {
                            *place = format!("{root}.cell");
                        }
                    }
                    Op::Project(v, field) if is_cell(values.get(v)) => *field = "cell".into(),
                    _ => {}
                }
            }
        }
    }
    p
}

/// Rust's text of every mutant of `module` and `world` (`atomics_rules_match_rust`'s
/// cases, every mutant answered), or None when the checker would read a
/// program Rust's lowering panics on.
fn rust_answers(module: &Module, world: &World) -> Option<Vec<String>> {
    let quiet = quiet_panics();
    let program = std::panic::catch_unwind(|| vesper::ir::lower_world(world)).ok();
    drop(quiet);
    if program.is_none() && world.atomic_prelude {
        return None;
    }
    let mut out = vec![rust_text(module, world, program.as_ref())];
    out.push(rust_text(
        module,
        world,
        program.as_ref().map(cell_mutant).as_ref(),
    ));
    for k in 1..=NOT_A_FUNCTION {
        out.push(rust_text(module, &atomic_mutant(world, k), None));
    }
    debug_assert_eq!(out.len(), MUTANTS);
    Some(out)
}

/// The answers of `atomics_mutants_from_source`, one text per mutant.
fn vesper_answers(words: &[u64]) -> Vec<String> {
    let mut out = vec![];
    let mut at = 1;
    for m in 0..MUTANTS {
        let n = words[at] as usize;
        let answer = &words[at + 1..at + 1 + n];
        at += 1 + n;
        assert_eq!(answer.first(), Some(&PRODUCED), "mutant {m} declined alone");
        out.push(unpack_text(&answer[1..]));
    }
    assert_eq!(at, words.len(), "trailing words after the mutants' answers");
    out
}

/// The corpus's single source files (`corpus_paths` of
/// tests/self_host_check_fip_input.rs), in path order and sampled by
/// `CHECK_HARNESS_STRIDE`. Each file is checked as the test reaches it and
/// its world dropped after it.
fn corpus_paths() -> Vec<std::path::PathBuf> {
    fn walk(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.path());
        for e in entries {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                let skipped = matches!(&*name, "target" | ".git" | "node_modules")
                    || name.starts_with("bazel-")
                    || p.join("Loom.toml").exists();
                if !skipped {
                    walk(&p, files);
                }
            } else if p.extension().is_some_and(|e| e == "ves") {
                files.push(p);
            }
        }
    }
    let mut files = vec![];
    for d in ["tests/fixtures", "examples", "packages", "crates"] {
        walk(&repo().join(d), &mut files);
    }
    files.into_iter().step_by(stride()).collect()
}

fn stride() -> usize {
    std::env::var("CHECK_HARNESS_STRIDE")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1)
}

/// Whether `CHECK_HARNESS_STRIDE` samples the corpus: the coverage floor
/// counts the whole corpus.
fn sampled() -> bool {
    stride() > 1
}

/// The largest source the harness's corpus takes.
const MAX_SOURCE_BYTES: usize = 1 << 20;

/// A corpus file that parses and checks with no diagnostics: its
/// repository-relative name, text, module and checked world.
fn checked_file(path: &std::path::Path) -> Option<(String, String, Module, World)> {
    let source = std::fs::read_to_string(path).ok()?;
    if source.len() > MAX_SOURCE_BYTES {
        return None;
    }
    let parsed = vesper::parser::parse(&source);
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let checked = quietly(|| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            vesper::check::check(&parsed.module)
        }))
    })
    .ok()?;
    if !checked.diagnostics.is_empty() {
        return None;
    }
    let name = path
        .strip_prefix(repo())
        .unwrap_or(path)
        .display()
        .to_string()
        .replace('\\', "/");
    Some((name, source, parsed.module, checked.world))
}

/// The stack of the thread that checks the corpus (the harness's corpus
/// workers' size: deep programs recurse far).
const CORPUS_STACK_BYTES: usize = 256 << 20;

/// How many differing files a differential prints before it fails.
const MAX_DISPLAYED_DIFFERENCES: usize = 12;

fn reason(code: u64) -> &'static str {
    REASONS
        .get(code as usize)
        .copied()
        .filter(|r| !r.is_empty())
        .unwrap_or("Rust lowering panics")
}

/// The tally of one differential.
#[derive(Default)]
struct Tally {
    matched: usize,
    lines: usize,
    declined: BTreeMap<u64, usize>,
    /// The diagnostic codes of the matched texts, with their counts.
    codes: BTreeMap<String, usize>,
    /// The declined files by code, for the report.
    declined_names: BTreeMap<u64, Vec<String>>,
    differ: Vec<String>,
}

impl Tally {
    /// Compares the package's answers for `source` with Rust's.
    fn compare(&mut self, entry: &Entry, name: &str, source: &str, module: &Module, world: &World) {
        let Some(rust) = rust_answers(module, world) else {
            *self.declined.entry(RUST_PANICS).or_default() += 1;
            return;
        };
        let words = entry.words(source.as_bytes());
        match words.first() {
            Some(&PRODUCED) => {}
            code => {
                let code = code.copied().unwrap_or(0);
                *self.declined.entry(code).or_default() += 1;
                self.declined_names
                    .entry(code)
                    .or_default()
                    .push(name.to_string());
                return;
            }
        }
        let answers = vesper_answers(&words);
        let difference = rust
            .iter()
            .zip(&answers)
            .enumerate()
            .find_map(|(m, (r, v))| {
                first_difference(r, v).map(|d| format!("mutant {m} differs at {d}"))
            });
        match difference {
            None => {
                self.matched += 1;
                self.lines += rust.iter().map(|r| r.lines().count()).sum::<usize>();
                for line in rust.iter().flat_map(|r| r.lines()) {
                    if let Some(code) = line.split(' ').next().filter(|c| c.starts_with('E')) {
                        *self.codes.entry(code.to_string()).or_default() += 1;
                    }
                }
            }
            Some(d) => self.differ.push(format!("{name}: {d}")),
        }
    }

    fn declined_total(&self) -> usize {
        self.declined.values().sum()
    }

    fn report(&self, what: &str) {
        eprintln!(
            "{what}: {} match ({} lines over {MUTANTS} mutants: {:?}), {} declined, {} differ",
            self.matched,
            self.lines,
            self.codes,
            self.declined_total(),
            self.differ.len()
        );
        for (code, count) in &self.declined {
            eprintln!("  declined {count}: {} ({code})", reason(*code));
            for n in self.declined_names.get(code).into_iter().flatten() {
                eprintln!("    {n}");
            }
        }
        for d in self.differ.iter().take(MAX_DISPLAYED_DIFFERENCES) {
            eprintln!("  {d}");
        }
    }
}

/// Files of the whole corpus whose atomics text must come from the Vesper
/// input on every mutant: the count measured when the test was written
/// (190 of 237; the 47 declines are the typed world's, none the atomics
/// section's),
/// so a new decline shows up as a failure rather than as quietly lost
/// coverage.
const MATCH_FLOOR: usize = 190;

#[test]
fn atomics_from_source_matches_rust_on_the_corpus() {
    std::thread::Builder::new()
        .stack_size(CORPUS_STACK_BYTES)
        .spawn(corpus_differential)
        .unwrap()
        .join()
        .unwrap();
}

fn corpus_differential() {
    let _quiet = quiet_panics();
    let entry = input_package().entry("atomics_mutants_from_source", true);
    let mut tally = Tally::default();
    for path in corpus_paths() {
        let Some((name, source, module, world)) = checked_file(&path) else {
            continue;
        };
        tally.compare(&entry, &name, &source, &module, &world);
    }
    tally.report("atomics input");
    assert!(tally.differ.is_empty());
    // The coverage floor counts the whole corpus (BUILD.bazel samples every
    // fourth file, where more files match than decline).
    if sampled() {
        assert!(
            tally.matched > tally.declined_total(),
            "{} match, {} declined",
            tally.matched,
            tally.declined_total()
        );
    } else {
        assert!(
            tally.matched >= MATCH_FLOOR,
            "{} match, {} declined",
            tally.matched,
            tally.declined_total()
        );
    }
}

/// The cell types of the generated programs, each with a value of it
/// (`KINDS` of tests/self_host_check_loops_atomics.rs).
const KINDS: [(&str, &str); 14] = [
    ("u8", "1"),
    ("u16", "1"),
    ("u32", "1"),
    ("u64", "1"),
    ("usize", "1"),
    ("i8", "1"),
    ("i16", "1"),
    ("i32", "1"),
    ("i64", "1"),
    ("isize", "1"),
    ("bool", "true"),
    ("f64", "1.0"),
    ("(u64, u64)", "(1, 1)"),
    ("Option[u64]", "Option::Some(1)"),
];

/// The read-modify-write operations every generated program calls.
const FETCH_OPS: [&str; 5] = [
    "fetch_add",
    "fetch_sub",
    "fetch_and",
    "fetch_or",
    "fetch_xor",
];

/// A program per cell type with every operation in every order, both call
/// forms, a non-literal order, `into_inner`, and a struct literal; then
/// the private cell and the worker sources (`atomic_sources` of
/// tests/self_host_check_loops_atomics.rs).
fn atomic_sources() -> Vec<(String, String)> {
    let mut out = vec![];
    for (t, v) in KINDS {
        let mut body = format!("    let c: Atomic[{t}] = Atomic::new({v});\n");
        for o in vesper::atomics::ORDERS {
            let o = format!("MemoryOrder::{o}");
            writeln!(body, "    let l = c.load({o});").unwrap();
            writeln!(body, "    c.store({v}, {o});").unwrap();
            writeln!(body, "    let s = c.swap({v}, {o});").unwrap();
            for op in FETCH_OPS {
                writeln!(body, "    let x = c.{op}({v}, {o});").unwrap();
            }
            for p in vesper::atomics::ORDERS {
                writeln!(
                    body,
                    "    let r = c.compare_exchange({v}, {v}, {o}, MemoryOrder::{p});"
                )
                .unwrap();
            }
            writeln!(body, "    let p = Atomic::load(in c, {o});").unwrap();
            writeln!(body, "    let q = Atomic::fetch_add(in c, {v}, {o});").unwrap();
        }
        body.push_str("    let o = MemoryOrder::Relaxed;\n    let n = c.load(o);\n");
        body.push_str("    let i = c.into_inner();\n    0\n");
        out.push((
            format!("cell {t}"),
            format!("fn main() -> u64 {{\n{body}}}\n"),
        ));
    }
    out.push((
        "struct literal".into(),
        "fn main() -> u64 { let c = Atomic { cell: ChunkSeq::new[u64]() }; c.load(MemoryOrder::SeqCst) }".into(),
    ));
    out.push((
        "order in a let annotation only".into(),
        "fn f(o: u64) -> u64 { let order: MemoryOrder = o; 0 }\nfn main() -> u64 { 0 }".into(),
    ));
    out.push((
        "private cell".into(),
        "fn main() -> u64 { let c: Atomic[u64] = Atomic::new(1); let n = c.cell.len(); n }".into(),
    ));
    let shared = "struct Shared { hits: Atomic[u64] }\n";
    for (name, src) in [
        (
            "workers",
            "fn body(in s: Shared, i: u64) { let x = s.hits.fetch_add(i, MemoryOrder::Relaxed); }\nfn main() -> u64 { let s = Shared { hits: Atomic::new(0) }; parallel_for(in s, 8, body); s.hits.load(MemoryOrder::Acquire) }",
        ),
        (
            "inout data",
            "fn body(in s: Shared, i: u64) { }\nfn main() -> u64 { let mut s = Shared { hits: Atomic::new(0) }; parallel_for(inout s, 8, body); 0 }",
        ),
        (
            "inout body",
            "fn body(inout s: Shared, i: u64) { }\nfn main() -> u64 { let s = Shared { hits: Atomic::new(0) }; parallel_for(in s, 8, body); 0 }",
        ),
        (
            "closure body",
            "fn main() -> u64 { let s = Shared { hits: Atomic::new(0) }; parallel_for(in s, 8, |d: Shared, i: u64| { }); 0 }",
        ),
        (
            "generic body",
            "fn body[T](in s: T, i: u64) { }\nfn main() -> u64 { let s = Shared { hits: Atomic::new(0) }; parallel_for(in s, 8, body); 0 }",
        ),
        (
            "effectful body",
            "effect Log { fn log(x: u64); }\nfn body(in s: Shared, i: u64) eff [Log] { Log::log(i) }\nfn main() -> u64 { let s = Shared { hits: Atomic::new(0) }; parallel_for(in s, 8, body); 0 }",
        ),
        (
            "no workers",
            "fn parallel_for(n: u64) -> u64 { n }\nfn main() -> u64 { parallel_for(1) }",
        ),
        (
            "declared atomic",
            "struct Atomic { x: u64 }\nfn main() -> u64 { let a = Atomic { x: 1 }; a.x }",
        ),
    ] {
        out.push((name.into(), format!("{shared}{src}")));
    }
    out
}

/// Generated programs whose atomics text must come from the Vesper input
/// on every mutant: the count measured when the test was written (20 of
/// 25; core typing reports the other five: an order annotation on a
/// `u64`, `inout` worker data or body, a generic worker body, and an
/// effectful worker body, whose `Log` row Rust reports as E0401 at the
/// call and core typing now answers the same).
const GENERATED_MATCH_FLOOR: usize = 20;
/// The diagnostic lines the generated programs' mutants must make fire.
const GENERATED_LINE_FLOOR: usize = 11278;
/// The diagnostic codes the generated programs' mutants must make fire:
/// every `check_world` rule and `check_program`'s private cell.
const FIRED_CODES: [&str; 5] = ["E0820", "E0821", "E0822", "E0823", "E0824"];

/// The generated programs of tests/self_host_check_loops_atomics.rs, which
/// make every rule fire: their checked worlds need not be clean (the
/// atomics rules report through the checker), only parse.
#[test]
fn atomics_from_source_matches_rust_on_generated_programs() {
    std::thread::Builder::new()
        .stack_size(CORPUS_STACK_BYTES)
        .spawn(generated_differential)
        .unwrap()
        .join()
        .unwrap();
}

fn generated_differential() {
    let _quiet = quiet_panics();
    let entry = input_package().entry("atomics_mutants_from_source", true);
    let mut tally = Tally::default();
    for (name, source) in atomic_sources() {
        let parsed = vesper::parser::parse(&source);
        assert!(
            parsed.diagnostics.is_empty(),
            "{name}: {:?}",
            parsed.diagnostics
        );
        let checked = vesper::check::check(&parsed.module);
        tally.compare(&entry, &name, &source, &parsed.module, &checked.world);
    }
    tally.report("atomics input, generated programs");
    assert!(tally.differ.is_empty());
    assert!(
        tally.matched >= GENERATED_MATCH_FLOOR,
        "{} match, {} declined",
        tally.matched,
        tally.declined_total()
    );
    assert!(
        tally.lines >= GENERATED_LINE_FLOOR,
        "the generated programs must make the rules fire: {} lines",
        tally.lines
    );
    for code in FIRED_CODES {
        assert!(
            tally.codes.contains_key(code),
            "{code} never fired: {:?}",
            tally.codes
        );
    }
}

/// The decline code of a world check-collect reports a diagnostic for
/// (lib.ves `DECLINED_COLLECT`).
const DECLINED_COLLECT: u64 = 7;

#[test]
fn rejected_sources_are_declined() {
    let input = input_package().entry("atomics_input_words", true);
    let check = input_package().entry("atomics_from_source", true);
    let duplicate = "fn f() -> i64 { 1 }\nfn f() -> i64 { 2 }\nfn main() -> i64 { f() }\n";
    for entry in [&input, &check] {
        assert_eq!(
            entry.words(duplicate.as_bytes()).first(),
            Some(&DECLINED_COLLECT)
        );
    }
}

/// The scoped-worker fixture whose world is clean and has both preludes.
const PARALLEL_SUM: &str = "tests/fixtures/scoped_workers/parallel_sum.ves";
/// The scoped-worker fixture that passes shared data by `inout` (E0824):
/// core typing reports it too, so the Vesper chain declines its world.
const SHARED_INOUT: &str = "tests/fixtures/scoped_workers/shared_inout.ves";
/// The decline code of a world core typing reports a diagnostic for
/// (lib.ves `DECLINED_TYPING`).
const DECLINED_TYPING: u64 = 4;

/// `atomics_from_source` over the scoped-worker fixtures: the Rust text of
/// the Rust checked world and program for the clean one, and the typing
/// decline for the one core typing rejects.
#[test]
fn atomics_from_source_of_worker_fixtures() {
    let check = input_package().entry("atomics_from_source", true);
    let source = std::fs::read_to_string(repo().join(PARALLEL_SUM)).unwrap();
    let parsed = vesper::parser::parse(&source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    assert!(checked.world.atomic_prelude && checked.world.workers_prelude);
    let words = check.words(source.as_bytes());
    assert_eq!(words.first(), Some(&PRODUCED));
    let program = vesper::ir::lower_world(&checked.world);
    assert_eq!(
        unpack_text(&words[1..]),
        rust_text(&parsed.module, &checked.world, Some(&program))
    );
    let rejected = std::fs::read_to_string(repo().join(SHARED_INOUT)).unwrap();
    assert_eq!(
        check.words(rejected.as_bytes()).first(),
        Some(&DECLINED_TYPING)
    );
}
