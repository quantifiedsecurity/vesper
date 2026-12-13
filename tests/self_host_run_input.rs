//! Stage 2 retirement (#1397), hybrid-deletion lane E4 (claim #2921):
//! `@vesper/run-input` (packages/vesper-run-input) builds the input of
//! `@vesper/run` from the source alone, in place of the Rust encoding of
//! the Rust checked world and program (`run_input` of
//! tests/common/run_words.rs).
//!
//! For every corpus source with a runnable `main` (no parameters, no
//! effects) and every program of [`PROGRAMS`], under each of [`CONFIGS`],
//! the machine fed by the package must print the same value or fail with
//! the same error as `Runtime::run`, or decline the program (a site kind a
//! later milestone writes); `run_input_from_source_matches_rust` fails on
//! any difference and reports what the declined programs lack. The optimizer
//! is not run by the package yet, so the configs with `optimize` off are
//! the ones compared today; the others run to the same answers whenever
//! the optimizer keeps the program's meaning (the Rust one does), and fuel
//! exhaustion is compared only unoptimized.
#[path = "common/check_harness.rs"]
mod check_harness;
#[path = "common/check_words.rs"]
mod check_words;
#[path = "common/ir_words.rs"]
mod ir_words;
#[path = "common/run_words.rs"]
mod run_words;

use check_harness::*;
use run_words::{Answer, decode};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use vesper::check::World;

/// Checking and compiling the run-input package recurses deeply.
const COMPILER_STACK_BYTES: usize = 256 << 20;

/// The default fuel of `vesper run`.
const DEFAULT_FUEL: u64 = 10_000_000;

/// The largest source taken.
const MAX_SOURCE_BYTES: usize = 1 << 20;

fn package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-run-input"))
}

/// (optimize, fuel) of each run: the machine over the unoptimized program,
/// with fuel limits that land on every kind of step.
const CONFIGS: &[(bool, u64)] = &[
    (false, DEFAULT_FUEL),
    (false, 1),
    (false, 3),
    (false, 17),
    (false, 40),
];

/// Programs of the sites-free subset: arithmetic, data, loops, strings.
const PROGRAMS: &[(&str, &str)] = &[
    (
        "arith",
        "fn main() -> i64 { let a: i64 = 7; let b = wrapping_sub(wrapping_mul(a, 6), 2); b }",
    ),
    (
        "data",
        "enum Shape { Circle(i64), Rect { w: i64, h: i64 }, Dot } \
         fn area(s: Shape) -> i64 { match s { Shape::Circle(r) => wrapping_mul(3, wrapping_mul(r, r)), \
         Shape::Rect { w, h } => wrapping_mul(w, h), Shape::Dot => 0 } } \
         fn main() -> (i64, i64, i64, Shape, Shape, Shape) { \
         (area(Shape::Circle(2)), area(Shape::Rect { w: 3, h: 4 }), area(Shape::Dot), \
         Shape::Rect { w: 1, h: 2 }, Shape::Circle(5), Shape::Dot) }",
    ),
    (
        "inout",
        "fn bump(inout n: i64) { n = wrapping_add(n, 1); } \
         struct C { a: i64, b: (i64, i64) } \
         fn main() -> C { let mut c = C { a: 1, b: (2, 3) }; bump(inout c.a); \
         bump(inout c.a); c }",
    ),
    (
        "loops",
        "fn main() -> i64 { let mut s = 0; for i in 0..100 { if bit_and(i, 3) == 0 { continue; } \
         s = wrapping_add(s, i); if s > 2000 { break; } } s }",
    ),
    (
        "unbounded",
        "fn main() -> i64 { let mut n = 0; loop { n = wrapping_add(n, 1); } n }",
    ),
    (
        "options",
        "fn pick(b: bool) -> Option[i64] { if b { Option::Some(3) } else { Option::None } } \
         fn main() -> (Option[i64], Option[i64], bool) { (pick(true), pick(false), pick(true) == pick(true)) }",
    ),
    (
        "primitive_failure_handler",
        "fn d(a: u64, b: u64) -> u64 { handle Fail[RuntimeError] in { a / b } with { \
         return v => wrapping_add(v, 1), raise(e, k) => 0 } } fn main() -> u64 { d(7, 0) }",
    ),
];

/// Whether the driver's `run` entry checks accept `main`.
fn runnable(world: &World) -> bool {
    world.functions.get("main").is_some_and(|f| {
        f.params.is_empty() && f.effects.instances.is_empty() && f.effects.tail.is_none()
    })
}

/// A source that parses and checks cleanly: its world.
fn checked(source: &str) -> Option<World> {
    if source.len() > MAX_SOURCE_BYTES {
        return None;
    }
    let parsed = vesper::parser::parse(source);
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let checked = quietly(|| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            vesper::check::check(&parsed.module)
        }))
    })
    .ok()?;
    checked.diagnostics.is_empty().then_some(checked.world)
}

/// The corpus's single source files, in path order and sampled by
/// `CHECK_HARNESS_STRIDE`.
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
    let stride = std::env::var("CHECK_HARNESS_STRIDE")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    files.into_iter().step_by(stride).collect()
}

fn rust_answer(world: &World, optimize: bool, fuel: u64) -> Answer {
    rust_entry_answer(world, "main", optimize, fuel)
}

fn rust_entry_answer(world: &World, entry: &str, optimize: bool, fuel: u64) -> Answer {
    let mut runtime = vesper::runtime::Runtime::new(world);
    runtime.fuel = fuel;
    runtime.optimize = optimize;
    match runtime.run(entry, vec![]) {
        Ok(v) => Answer::Value(v.to_string()),
        Err(e) => Answer::Error(e),
    }
}

/// The package's answer: the case string is the fuel, the entry and the
/// source, one per line (`run_case`).
fn vesper_answer(source: &str, fuel: u64) -> Answer {
    vesper_entry_answer(source, "main", fuel)
}

fn vesper_entry_answer(source: &str, name: &str, fuel: u64) -> Answer {
    static E: OnceLock<Entry> = OnceLock::new();
    let entry = E.get_or_init(|| package().entry("run_case", true));
    let case = format!("{fuel}\n{name}\n{source}");
    decode(&entry.words(case.as_bytes()))
}

#[test]
fn a_user_region_dispatches_ordinary_clauses_even_for_a_builtin_operation_name() {
    on_compiler_stack(|| {
        for source in [
            include_str!("vesper/regions/own_region_effect.ves"),
            "effect Region { fn used() -> u64; }
             fn main() -> u64 {
                 handle Region in { Region::used() } with {
                     return v => v, used(k) => k(42),
                 }
             }",
        ] {
            let world = checked(source).expect("ordinary effect fixture checks");
            assert_eq!(
                vesper_answer(source, DEFAULT_FUEL),
                rust_entry_answer(&world, "main", false, DEFAULT_FUEL),
                "{source}"
            );
        }
    });
}

#[test]
fn run_input_checks_effect_sites_from_the_selected_entry() {
    on_compiler_stack(check_selected_entry_sites);
}

fn check_selected_entry_sites() {
    let source = r#"
        linear effect Read { fn number() -> u64; }
        fn operation() -> u64 eff [Read] { Read::number() }
        fn closure() -> fn @copy(u64) -> u64 { |x| x }
        fn propagate() -> u64 eff [Fail[RuntimeError]] {
            let x: Result[u64, RuntimeError] = Result::Ok(1);
            x?
        }
        fn guarded(x: u64) -> u64 {
            handle Fail[RuntimeError] in { 4 / x } with {
                return value => value, raise(_, _) => 0,
            }
        }
        fn helper() -> u64 { guarded(2) }
        fn direct() -> u64 { helper() }
        fn reference() -> fn(u64) -> u64 { guarded }
        fn indirect(sink callback: fn(u64) -> u64) -> u64 { callback(2) }
        fn clean() -> u64 { 42 }
    "#;
    assert_eq!(
        vesper_entry_answer(source, "clean", DEFAULT_FUEL),
        Answer::Value("42".into())
    );
    let world = checked(source).expect("selected entry fixture checks");
    for name in ["direct", "reference", "operation", "propagate"] {
        assert_eq!(
            vesper_entry_answer(source, name, DEFAULT_FUEL),
            rust_entry_answer(&world, name, false, DEFAULT_FUEL),
            "entry {name}"
        );
    }
    // Indirect targets reach the closure in this module, whose site the
    // package now writes.
    for name in ["indirect", "closure"] {
        assert_eq!(
            vesper_entry_answer(source, name, DEFAULT_FUEL),
            rust_entry_answer(&world, name, false, DEFAULT_FUEL),
            "entry {name}"
        );
    }
    let indirect_without_sites = "
        fn identity(x: u64) -> u64 { x }
        fn invoke(sink callback: fn(u64) -> u64) -> u64 { callback(42) }
        fn main() -> u64 { invoke(identity) }
    ";
    assert_eq!(
        vesper_answer(indirect_without_sites, DEFAULT_FUEL),
        Answer::Value("42".into())
    );
}

#[test]
fn run_input_stateful_handler_matches_rust() {
    on_compiler_stack(|| {
        let source = r#"
            linear effect Counter { fn next() -> i64; }
            fn tick(n: i64) -> i64 eff [c: Counter] { wrapping_add(c.next(), n) }
            fn main() -> i64 {
                let bias: i64 = 3;
                handle c: Counter state counter = 5 in {
                    wrapping_add(tick(7), c.next())
                } with {
                    return (value, counter) => wrapping_add(value, counter),
                    next(counter, resume) => resume(counter, wrapping_add(counter, bias)),
                }
            }
        "#;
        let world = checked(source).expect("stateful handler checks");
        let complete = rust_answer(&world, false, DEFAULT_FUEL);
        assert_eq!(complete, Answer::Value("31".into()));
        let mut low = 0;
        let mut high = DEFAULT_FUEL;
        while low + 1 < high {
            let middle = low + (high - low) / 2;
            if rust_answer(&world, false, middle) == complete {
                high = middle;
            } else {
                low = middle;
            }
        }
        for fuel in [low, high, DEFAULT_FUEL] {
            assert_eq!(
                vesper_answer(source, fuel),
                rust_answer(&world, false, fuel)
            );
        }
    });
}

#[test]
fn run_input_from_source_matches_rust() {
    on_compiler_stack(differential);
}

fn on_compiler_stack(run: fn()) {
    std::thread::Builder::new()
        .stack_size(COMPILER_STACK_BYTES)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}

fn differential() {
    let _quiet = quiet_panics();
    let mut sources: Vec<(String, String)> = PROGRAMS
        .iter()
        .map(|(n, s)| (format!("program {n}"), (*s).to_owned()))
        .collect();
    for path in corpus_paths() {
        if let Ok(text) = std::fs::read_to_string(&path) {
            sources.push((path.display().to_string(), text));
        }
    }
    let mut ran = 0usize;
    let mut programs_ran = 0usize;
    let mut cases = 0usize;
    let mut declined: BTreeMap<String, usize> = BTreeMap::new();
    let mut diffs = vec![];
    for (name, source) in &sources {
        let Some(world) = checked(source) else {
            continue;
        };
        if !runnable(&world) {
            continue;
        }
        cases += 1;
        let mut any = false;
        for &(optimize, fuel) in CONFIGS {
            let Ok(rust) = quietly(|| {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    rust_answer(&world, optimize, fuel)
                }))
            }) else {
                continue;
            };
            match vesper_answer(source, fuel) {
                Answer::Declined(why) => {
                    if fuel == DEFAULT_FUEL {
                        let kind = why.split(" in ").next().unwrap_or(&why).to_owned();
                        *declined.entry(kind).or_default() += 1;
                    }
                }
                ours => {
                    ran += 1;
                    any = true;
                    if ours != rust {
                        diffs.push(format!(
                            "{name} (fuel {fuel}):\n  rust:   {rust:?}\n  vesper: {ours:?}"
                        ));
                    }
                }
            }
        }
        if any {
            programs_ran += 1;
        }
    }
    eprintln!(
        "run input: {programs_ran} of {cases} programs ran in Vesper ({ran} runs), {} differences",
        diffs.len()
    );
    let mut reasons: Vec<_> = declined.into_iter().collect();
    reasons.sort_by_key(|r| std::cmp::Reverse(r.1));
    for (why, n) in reasons {
        eprintln!("  declined {n}: {why}");
    }
    for d in diffs.iter().take(20) {
        eprintln!("{d}");
    }
    assert!(diffs.is_empty(), "{} differences", diffs.len());
    assert!(programs_ran > 0, "no program ran in Vesper");
}

/// Struct updates run as Rust runs them: the lowering reads the module the
/// checker rewrote (`struct_updates::desugar`), not the `$struct_base` marker.
/// Each program has an update whose value needs fields from its base.
const STRUCT_UPDATE_PROGRAMS: &[&str] = &[
    // A place base.
    "copy struct Pair[T: copy] { first: T, second: T }\n\
     fn main() -> u64 { let p = Pair { first: 1u64, second: 2u64 }; let v = Pair { first: 5u64, ..p }; v.first +% v.second }\n",
    // A block base, arithmetic from the base's type.
    "copy struct Cell[T: copy] { value: T }\n\
     fn main() -> u64 { let v = Cell { value: 1 +% 2, ..{ Cell { value: 42u8 } } }; widen_u64(v.value) }\n",
    // No written field.
    "copy struct Cell[T: copy] { value: T }\n\
     fn main() -> u64 { let v = Cell { ..{ Cell { value: 42u8 } } }; widen_u64(v.value) }\n",
    // A generic call base.
    "copy struct Pair[T: copy] { first: T, second: T }\n\
     fn make[T: copy](x: T) -> Pair[T] { Pair { first: x, second: x } }\n\
     fn main() -> u64 { let v = Pair { first: 5u64, ..make(1u64) }; v.first +% v.second }\n",
    // Nested updates.
    "copy struct Cell[T: copy] { value: T }\n\
     fn main() -> u64 { let v = Cell { value: 1 +% 2, ..{ Cell { value: 3 +% 4, ..{ Cell { value: 42u8 } } } } }; widen_u64(v.value) }\n",
];

#[test]
fn run_input_struct_updates_match_rust() {
    on_compiler_stack(|| {
        for source in STRUCT_UPDATE_PROGRAMS {
            let world = checked(source).expect("the program checks");
            let ours = vesper_answer(source, DEFAULT_FUEL);
            assert!(!matches!(ours, Answer::Declined(_)), "declined: {source}");
            assert_eq!(ours, rust_answer(&world, false, DEFAULT_FUEL), "{source}");
        }
    });
}
