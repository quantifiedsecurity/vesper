//! Self-hosting SH4 lane 8 (#1282): structural equality from
//! `@vesper/codegen-aggregates-emit`, through the `aggregate` hook of
//! `vesper::codegen_swap`.
//!
//! Ported: `codegen_swap::aggregate::EQUAL` (`Codegen::equal`: the inline
//! comparison of `emit_equal` and the recursive types' `__vesper_eq_*`
//! helpers). The request carries the two values; this glue appends their
//! type with the ADTs it reaches as a check-data input
//! (`check_words::layout_input`), as the drops test does. The hook,
//! `aggregates_hook`, also answers lane 1's pilot requests through
//! @vesper/codegen-base, so every build here runs both.
//!
//! Over the corpus worlds that compare aggregates, the `Box` programs of
//! tests/fip.rs that compare, and this file's programs, with the optimizer
//! on and off, every function's CLIF text, every object and every JIT run
//! must equal the Rust build's. `CODEGEN_EQUAL_STEP=n` compares every n-th
//! corpus world (default 1).
#[path = "../../../tests/common/check_harness.rs"]
mod check_harness;
#[path = "../../../tests/common/check_words.rs"]
mod check_words;

use check_harness::repo;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use vesper::codegen_swap::{self, CodegenHooks, Lent};
use vesper::native::WordFunction;
use vesper_codegen_swap_test::*;

fn hook() -> &'static WordFunction {
    static HOOK: OnceLock<WordFunction> = OnceLock::new();
    // Compiled with no hook in effect (see the pilot test's note).
    HOOK.get_or_init(|| {
        codegen_swap::with_hooks(CodegenHooks::default(), || {
            let checked = foreign_package(&repo(), "packages/vesper-codegen-aggregates/emit");
            hook_function(&checked, "aggregates_hook")
        })
    })
}

/// `EQUAL` requests the Vesper hook answered and declined, and the ones
/// whose type the glue could not encode (left to Rust).
static EQUALS: AtomicU64 = AtomicU64::new(0);
static EQUALS_DECLINED: AtomicU64 = AtomicU64::new(0);
static UNENCODED: AtomicU64 = AtomicU64::new(0);

/// The request's words: the two values, then the type input's byte length
/// and its bytes, eight to a word.
fn request(lent: &Lent<'_, '_>) -> Option<Vec<u64>> {
    let ty = vesper::numeric::default_type(lent.ty?);
    let bytes = check_words::layout_input(lent.world, &ty)?;
    let mut args = Vec::with_capacity(lent.args.len() + 1 + bytes.len().div_ceil(8));
    args.extend_from_slice(lent.args);
    codegen_swap::pack_bytes_words(&bytes, &mut args);
    Some(args)
}

fn aggregate(lent: &mut Lent<'_, '_>) -> Result<bool, String> {
    if lent.op != codegen_swap::aggregate::EQUAL {
        return vesper_hook(lent, hook());
    }
    let Some(args) = request(lent) else {
        UNENCODED.fetch_add(1, Ordering::Relaxed);
        return Ok(false);
    };
    let mut with_type = Lent {
        builder: &mut *lent.builder,
        module: &mut *lent.module,
        world: lent.world,
        program: lent.program,
        site: lent.site,
        op: lent.op,
        args: &args,
        ty: lent.ty,
        results: &mut *lent.results,
        jit: lent.jit,
        optimize: lent.optimize,
        readonly_data: lent.readonly_data,
        trampolines: lent.trampolines,
    };
    let handled = vesper_hook(&mut with_type, hook())?;
    if handled {
        EQUALS.fetch_add(1, Ordering::Relaxed);
    } else {
        EQUALS_DECLINED.fetch_add(1, Ordering::Relaxed);
    }
    Ok(handled)
}

fn hooks() -> CodegenHooks {
    CodegenHooks {
        aggregate: Some(aggregate),
        ..CodegenHooks::default()
    }
}

/// `EQUAL` requests a build made, counted by a hook that declines all.
static SEEN: AtomicU64 = AtomicU64::new(0);

fn counts(lent: &mut Lent<'_, '_>) -> Result<bool, String> {
    if lent.op == codegen_swap::aggregate::EQUAL {
        SEEN.fetch_add(1, Ordering::Relaxed);
    }
    Ok(false)
}

/// Whether building `world` asks for structural equality.
fn compares(world: &vesper::check::World) -> bool {
    let before = SEEN.load(Ordering::Relaxed);
    let hooks = CodegenHooks {
        aggregate: Some(counts),
        ..CodegenHooks::default()
    };
    let built = codegen_swap::with_hooks(hooks, || build(world, "main", true).is_ok());
    built && SEEN.load(Ordering::Relaxed) > before
}

fn step() -> usize {
    std::env::var("CODEGEN_EQUAL_STEP")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .max(1)
}

fn big_stack<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn_scoped(s, f)
            .expect("spawn a compile thread")
            .join()
            .unwrap_or_else(|e| std::panic::resume_unwind(e))
    })
}

fn runs(world: &vesper::check::World) -> bool {
    let f = &world.functions["main"];
    f.params.is_empty() && f.effects.instances.is_empty() && f.effects.tail.is_none()
}

/// Serialize the tests: `check_harness::corpus()` installs a silent
/// process-global panic hook and spawns 8x256 MiB threads.
static TEST_LOCK: Mutex<()> = Mutex::new(());

/// Compares each world with the optimizer on and off and reports the
/// `EQUAL` requests answered from Vesper.
fn compare_all<'a>(label: &str, worlds: impl Iterator<Item = (&'a str, &'a vesper::check::World)>) {
    let before = EQUALS.load(Ordering::Relaxed);
    let declined = EQUALS_DECLINED.load(Ordering::Relaxed);
    let unencoded = UNENCODED.load(Ordering::Relaxed);
    let mut total = Diff::default();
    for (name, world) in worlds {
        for optimize in [true, false] {
            total.add(compare(name, world, "main", hooks(), optimize, runs(world)));
        }
    }
    let answered = EQUALS.load(Ordering::Relaxed) - before;
    eprintln!(
        "codegen equal ({label}): {}; {answered} comparisons emitted from Vesper, {} declined, \
         {} not encodable",
        total.summary(),
        EQUALS_DECLINED.load(Ordering::Relaxed) - declined,
        UNENCODED.load(Ordering::Relaxed) - unencoded,
    );
    assert!(total.worlds > 0, "no {label} world compiled");
    assert!(answered > 0, "the hook answered no {label} comparison");
    assert!(total.is_clean(), "{}", total.summary());
}

/// The corpus worlds with a `main` that compare aggregates, every
/// `step()`-th.
#[test]
fn corpus_equality_matches_the_rust_emitter() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    big_stack(|| {
        let worlds: Vec<_> = check_harness::corpus()
            .iter()
            .filter(|c| c.world.functions.contains_key("main"))
            .step_by(step())
            .filter(|c| compares(&c.world))
            .collect();
        compare_all("corpus", worlds.iter().map(|c| (c.name.as_str(), &c.world)));
    });
}

fn checked(name: &str, src: &str) -> vesper::check::World {
    let parsed = vesper::parser::parse(src);
    assert!(
        parsed.diagnostics.is_empty(),
        "{name}: {:?}",
        parsed.diagnostics
    );
    let checked = vesper::check::check(&parsed.module);
    assert!(
        checked.diagnostics.is_empty(),
        "{name}: {:?}",
        checked.diagnostics
    );
    checked.world
}

/// Products, enums, floats, text, function values, empty enums, boxes and
/// recursive types, compared with `==`, `!=` and a string pattern.
const PROGRAMS: &[(&str, &str)] = &[
    (
        "products_and_enums",
        r#"
struct Point { x: i64, y: i64 }
struct Segment { from: Point, to: Point, weight: f64 }
enum Shape {
    Dot,
    Circle { r: f64 },
    Rect { a: Point, b: Point },
}

fn seg(x: i64, w: f64) -> Segment {
    Segment { from: Point { x: x, y: 2 }, to: Point { x: 3, y: x }, weight: w }
}

fn main() -> u64 {
    let p = Point { x: 1, y: 2 } == Point { x: 1, y: 2 };
    let q = Point { x: 1, y: 2 } != Point { x: 2, y: 1 };
    let s = seg(4, 0.5) == seg(4, 0.5) && seg(4, 0.5) != seg(5, 0.5);
    let z = 0.0;
    let nan = seg(4, z / z) != seg(4, z / z);
    let dot = Shape::Dot == Shape::Dot;
    let circle = Shape::Circle { r: 1.5 } != Shape::Circle { r: 2.5 };
    let rect = Shape::Rect { a: Point { x: 1, y: 2 }, b: Point { x: 3, y: 4 } }
        == Shape::Rect { a: Point { x: 1, y: 2 }, b: Point { x: 3, y: 4 } };
    let mixed = Shape::Dot != Shape::Circle { r: 0.0 };
    if p && q && s && nan && dot && circle && rect && mixed { 1 } else { 0 }
}
"#,
    ),
    (
        "text",
        r#"
struct Tagged { name: String, n: u64 }

fn text(in name: Str) -> String {
    let mut s = String::new();
    s.push_str(name);
    s
}

fn tagged(in name: Str, n: u64) -> Tagged {
    Tagged { name: text(name), n: n }
}

fn code(in s: String) -> u64 {
    match s {
        "one" => 1,
        "two" => 2,
        _ => 0,
    }
}

fn main() -> u64 {
    let same = tagged("a", 1) == tagged("a", 1);
    let differ = tagged("a", 1) != tagged("b", 1);
    let codes = code(text("two")) == 2 && code(text("three")) == 0;
    if same && differ && codes { 1 } else { 0 }
}
"#,
    ),
    (
        "boxes_and_recursion",
        r#"
enum Tree {
    Leaf(i64),
    Node { left: Box[Tree], right: Box[Tree] },
}

struct Holder { tree: Tree, count: u64 }

fn leaf(n: i64) -> Tree {
    Tree::Leaf(n)
}

fn node(sink l: Tree, sink r: Tree) -> Tree {
    Tree::Node { left: Box::new(sink l), right: Box::new(sink r) }
}

fn main() -> u64 {
    let a = node(leaf(1), node(leaf(2), leaf(3)));
    let b = node(leaf(1), node(leaf(2), leaf(3)));
    let c = node(leaf(1), node(leaf(2), leaf(4)));
    let d = node(leaf(1), node(leaf(2), leaf(3)));
    let trees = a == b && d != c;
    let held = Holder { tree: leaf(7), count: 1 } == Holder { tree: leaf(7), count: 1 };
    let boxed = Box::new(Box::new(9)) == Box::new(Box::new(9));
    let floats = Box::new(1.5) != Box::new(2.5);
    if trees && held && boxed && floats { 1 } else { 0 }
}
"#,
    ),
];

/// This file's programs.
#[test]
fn equality_programs_match_the_rust_emitter() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    big_stack(|| {
        let worlds: Vec<_> = PROGRAMS
            .iter()
            .map(|(name, src)| (*name, checked(name, src)))
            .collect();
        for (name, world) in &worlds {
            assert!(compares(world), "{name} makes no EQUAL request");
            let run = vesper::native::jit_with_options(world, "main", true).map(|v| v.to_string());
            assert_eq!(run.as_deref(), Ok("1"), "{name}");
        }
        compare_all("programs", worlds.iter().map(|(n, w)| (*n, w)));
    });
}

/// The `Box` programs of tests/fip.rs that compare: each raw string source
/// there that checks, has a `main` and makes an `EQUAL` request.
#[test]
fn box_test_programs_match() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    big_stack(|| {
        let text = std::fs::read_to_string(repo().join("tests/fip.rs")).unwrap_or_default();
        let mut worlds = vec![];
        for (i, part) in text.split("r#\"").skip(1).enumerate() {
            let Some(src) = part.split("\"#").next() else {
                continue;
            };
            if !src.contains("==") || !src.contains("fn main") {
                continue;
            }
            let parsed = vesper::parser::parse(src);
            if !parsed.diagnostics.is_empty() {
                continue;
            }
            let checked = vesper::check::check(&parsed.module);
            if checked.diagnostics.is_empty()
                && checked.world.functions.contains_key("main")
                && compares(&checked.world)
            {
                worlds.push((format!("tests/fip.rs#{i}"), checked.world));
            }
        }
        compare_all("fip", worlds.iter().map(|(n, w)| (n.as_str(), w)));
    });
}
