//! #1179 Stage 2 slice 4f: the Place IR lowering input and the IR check
//! built in Vesper from the source alone (packages/vesper-check-lower-input),
//! in place of the Rust encodings of the Rust checked world (`lower_input`
//! of tests/common/ir_lower_words.rs) and of the lowered program
//! (`check_words::ir_input`).
//!
//! The chain is check-collect, check-world's core typing input, core
//! typing, then the package's context and lowering section;
//! `@vesper/place-ir-lower` lowers that stream in-process, the package
//! writes `@vesper/ir-check`'s program section from the lowered tables and
//! the Vesper world, and the IR check runs over it (`lower_check_words`,
//! the program and `ir_check_from_source`'s answer). For every corpus file
//! the package does not decline,
//!
//! - the program must be `Debug`-equal, function by function, to Rust's
//!   `ir::lower_world` of the checked world, with the same functions;
//! - the IR check's diagnostics must be `ir_check::validate`'s over Rust's
//!   program (none: the corpus is clean), unless the IR check is declined.
//!
//! The streams are not compared byte for byte: the Vesper context writes
//! names and types in symbol and type-id order, the Rust encoder in order
//! of first use, so the same input has other indices.
//!
//! The expressions of `Op::Closure` and `Op::Handle` are payload pool
//! entries (Rust values): the program decodes against the pool of the
//! Rust input (`rust_pool`), which the Vesper section names in the same
//! order, so a payload named out of order differs.

#[path = "common/check_harness.rs"]
mod check_harness;
#[path = "common/check_words.rs"]
mod check_words;
#[path = "common/ir_lower_words.rs"]
mod ir_lower_words;
#[path = "common/ir_words.rs"]
mod ir_words;

use check_harness::*;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The first word of `lower_check_words` (lib.ves): the program follows
/// `PRODUCED`; any other value is a decline reason. The IR check's status
/// after the program is `PRODUCED` or a decline reason too.
const PRODUCED: u64 = 1;
/// Print per-file decisions just like the diagnostics differential.
const HARNESS_VERBOSE: &str = "CHECK_HARNESS_VERBOSE";

/// The decline reasons of lib.ves, by code.
const REASONS: [&str; 18] = [
    "check-world declines",
    "",
    "built-in Region (normalized signatures)",
    "a body core typing does not check",
    "core typing skipped or reported",
    "a closure or handler",
    "an unknown type or a wide span",
    "check-collect reports a diagnostic",
    "an integer literal type past 64 bits",
    "the Vesper lowering skipped a function",
    "a call of an open effect row (call-site substitution)",
    "an element view match",
    "an ADT table the regions input does not line up",
    "a tile width past the regions input's word",
    "an atomics shape",
    "lowered value types out of id order",
    "a sequence place passed to a shared slice operand (rewritten module)",
    "a Result `?` that returns the error early (rewritten module)",
];

fn input_package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-check-lower-input"))
}

#[test]
fn bridge_keeps_slice_span_beside_bounded_generic() {
    let assembled =
        vesper::packages::load_for_tests(&repo().join("packages/vesper-check-lower-input"))
            .unwrap();
    assert!(assembled.ok(), "{:?}", assembled.diagnostics);
    let checked = vesper::check::check(&assembled.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let package = Package {
        world: checked.world,
    };
    let entry = package.entry("bridge_pair_probe", true);
    let probe = "fn probe(in pair: (u64, u64)) -> (u64, u64) { pair }";
    let bounded = "trait Score { fn score(in self) -> u64; } fn show[T: Score](in item: T) -> u64 { item.score() }";
    assert_eq!(entry.word(probe.as_bytes()), 1);
    assert_eq!(entry.word(format!("{probe} {bounded}").as_bytes()), 1);
}

/// The Vesper lowering input of `source`, or its decline code.
fn vesper_input(entry: &Entry, source: &str) -> Result<Vec<u8>, u64> {
    let words = entry.words(source.as_bytes());
    match words.first() {
        Some(&PRODUCED) => Ok(words[1..].iter().flat_map(|w| w.to_le_bytes()).collect()),
        Some(&code) => Err(code),
        None => Err(0),
    }
}

/// The corpus's single source files (`corpus` of the harness, without its
/// packages), in path order and sampled by `CHECK_HARNESS_STRIDE`.
///
/// The files are checked one at a time as the test reaches them, and each
/// world is dropped after its file: the harness's `corpus` keeps every
/// checked world, packages included, which with the Vesper chain's working
/// tables went past the test's memory.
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

/// The largest source the harness's corpus takes.
const MAX_SOURCE_BYTES: usize = 1 << 20;

/// A corpus file that parses and checks with no diagnostics: its
/// repository-relative name, text and checked world.
fn checked_file(path: &std::path::Path) -> Option<(String, String, vesper::check::World)> {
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
    Some((name, source, checked.world))
}

/// The stack of the thread that checks and lowers the corpus (the
/// harness's corpus workers' size: deep programs recurse far).
const CORPUS_STACK_BYTES: usize = 256 << 20;

/// The closure and handler expressions of `world`'s function bodies, in
/// the order the Rust lowering input names them (`Lw::payload`): the
/// Vesper input names its payloads by the same indices, and its program's
/// `Op::Closure` and `Op::Handle` decode to these expressions.
fn rust_pool(world: &vesper::check::World) -> ir_words::Pool {
    let mut enc = check_words::Enc::default();
    let mut lw = ir_lower_words::Lw::new(&mut enc, world);
    lw.section(world);
    std::mem::take(&mut lw.pool)
}

fn reason(code: u64) -> &'static str {
    REASONS
        .get(code as usize)
        .copied()
        .unwrap_or("Rust lowering panics")
}

#[test]
fn lowering_and_ir_check_from_source_match_rust() {
    std::thread::Builder::new()
        .stack_size(CORPUS_STACK_BYTES)
        .spawn(lowering_differential)
        .unwrap()
        .join()
        .unwrap();
}

fn lowering_differential() {
    let _quiet = quiet_panics();
    let verbose = std::env::var_os(HARNESS_VERBOSE).is_some();
    let entry = input_package().entry("lower_check_words", true);
    let (mut matched, mut functions, mut checked) = (0usize, 0usize, 0usize);
    let mut declined: BTreeMap<u64, usize> = BTreeMap::new();
    let mut check_declined: BTreeMap<u64, usize> = BTreeMap::new();
    let mut differ = vec![];
    for path in corpus_paths() {
        let Some((name, source, world)) = checked_file(&path) else {
            continue;
        };
        let Ok(rust) = std::panic::catch_unwind(|| vesper::ir::lower_world(&world)) else {
            if verbose {
                eprintln!("{name}: Rust lowering panicked");
            }
            *declined.entry(u64::MAX).or_default() += 1;
            continue;
        };
        let words = entry.words(source.as_bytes());
        match words.first() {
            Some(&PRODUCED) => {}
            code => {
                let code = code.copied().unwrap_or(0);
                if verbose {
                    eprintln!("{name}: lowering declined {code} ({})", reason(code));
                }
                *declined.entry(code).or_default() += 1;
                continue;
            }
        }
        let n = words[1] as usize;
        let lowered = &words[2..2 + n];
        let answer = &words[2 + n..];
        let skipped = lowered[n - 1];
        let program = ir_words::decode_program(lowered, &rust_pool(&world));
        let difference = if skipped != 0 {
            Some(format!("{skipped} functions skipped"))
        } else if let Some(name) = rust
            .functions
            .keys()
            .chain(program.functions.keys())
            .find(|k| rust.functions.contains_key(*k) != program.functions.contains_key(*k))
        {
            Some(format!("function {name} lowered by one side only"))
        } else if let Some((name, d)) = rust.functions.iter().find_map(|(name, r)| {
            let v = &program.functions[name];
            first_difference(&format!("{r:#?}"), &format!("{v:#?}")).map(|d| (name, d))
        }) {
            Some(format!("function {name} differs at {d}"))
        } else if answer[0] != PRODUCED {
            if verbose {
                eprintln!(
                    "{name}: IR check declined {} ({})",
                    answer[0],
                    reason(answer[0])
                );
            }
            *check_declined.entry(answer[0]).or_default() += 1;
            None
        } else {
            // `ir_check_from_source`'s diagnostics against Rust's IR check of
            // Rust's program: no Rust encoding between source and answer.
            let expected = vesper::ir_check::validate(&world, &rust);
            let found = check_words::decode_diagnostics(&answer[1..]);
            checked += 1;
            (found != expected).then(|| format!("IR check: rust {expected:?}, vesper {found:?}"))
        };
        match difference {
            None => {
                matched += 1;
                functions += program.functions.len();
            }
            Some(d) => differ.push(format!("{name}: {d}")),
        }
    }
    let total: usize = declined.values().sum();
    let check_total: usize = check_declined.values().sum();
    eprintln!(
        "lowering input: {matched} match ({functions} functions), {total} declined, {} differ; \
         IR check from source: {checked} agree, {check_total} declined",
        differ.len()
    );
    for (code, count) in &declined {
        eprintln!("  declined {count}: {}", reason(*code));
    }
    for (code, count) in &check_declined {
        eprintln!("  IR check declined {count}: {}", reason(*code));
    }
    for d in differ.iter().take(12) {
        eprintln!("  {d}");
    }
    assert!(differ.is_empty());
    // Coverage floors on the whole corpus (BUILD.bazel samples every fourth
    // file): more files lowered from the Vesper input than declined, and
    // the IR check from source for most of those.
    if !sampled() {
        assert!(matched > total, "{matched} match, {total} declined");
        assert!(
            checked > check_total,
            "{checked} checked, {check_total} declined"
        );
        // Closures and handlers lower with core typing's moves and
        // handler effects: only a handler whose body may move an outer
        // binding is still declined.
        let foreign = declined.get(&DECLINED_FOREIGN).copied().unwrap_or(0);
        assert!(
            foreign <= MAX_FOREIGN_DECLINES,
            "{foreign} closure or handler declines"
        );
    }
}

/// The decline code of a closure or handler whose moves or outgoing
/// effects are unknown (lib.ves `DECLINED_FOREIGN`).
const DECLINED_FOREIGN: u64 = 5;
/// The corpus's closure or handler declines: one handler moves an outer
/// binding in its body (tests/fixtures/runtime_resource_trace/handlers.ves).
const MAX_FOREIGN_DECLINES: usize = 1;

/// Whether `CHECK_HARNESS_STRIDE` samples the corpus: the coverage floor
/// counts the whole corpus.
fn sampled() -> bool {
    std::env::var("CHECK_HARNESS_STRIDE")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .is_some_and(|n| n > 1)
}

/// The decline code of a world check-collect reports a diagnostic for
/// (lib.ves `DECLINED_COLLECT`).
const DECLINED_COLLECT: u64 = 7;

#[test]
fn rejected_sources_are_declined_and_wide_literals_encoded() {
    let input = input_package().entry("lower_input_words", true);
    let check = input_package().entry("ir_check_from_source", true);
    let duplicate = "fn f() -> i64 { 1 }\nfn f() -> i64 { 2 }\nfn main() -> i64 { f() }\n";
    let wide = "fn main() -> i128 { let x = 18446744073709551616; x }\n";
    assert_eq!(
        vesper_input(&input, duplicate).err(),
        Some(DECLINED_COLLECT),
        "{duplicate}"
    );
    assert_eq!(
        check.words(duplicate.as_bytes()).first(),
        Some(&DECLINED_COLLECT),
        "{duplicate}"
    );
    // A literal past 64 bits is written as the wide literal type word.
    assert!(vesper_input(&input, wide).is_ok(), "{wide}");
    assert_eq!(
        check.words(wide.as_bytes()).first(),
        Some(&PRODUCED),
        "{wide}"
    );
}

/// Exercise the packaged encoder, before either extraction input is read.
/// A byte-string symbol used to travel as a wide-integer payload.
#[test]
fn byte_string_symbols_survive_source_lowering() {
    let entry = input_package().entry("lower_check_words", true);
    let source =
        r#"fn main() -> u64 { let bytes = b"A\xFF\0"; if bytes.len() == 3 { 42 } else { 0 } }"#;
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let expected = vesper::ir::lower_world(&checked.world);
    let words = entry.words(source.as_bytes());
    let [PRODUCED, length, rest @ ..] = words.as_slice() else {
        panic!("source lowering declined: {words:?}");
    };
    let (lowered, diagnostics) = rest.split_at(*length as usize);
    let actual = ir_words::decode_program(lowered, &rust_pool(&checked.world));
    assert_eq!(
        format!("{:#?}", actual.functions["main"]),
        format!("{:#?}", expected.functions["main"])
    );
    assert_eq!(diagnostics, [PRODUCED, 0]);
}

/// `ir_check_from_source` over a clean source: `PRODUCED` and no
/// diagnostics, as `ir_check::validate` reports.
#[test]
fn ir_check_from_source_of_a_clean_source() {
    let check = input_package().entry("ir_check_from_source", true);
    let source = "struct P { x: i64, y: i64 }\nfn sum(p: P) -> i64 { wrapping_add(p.x, p.y) }\n\
                  fn main() -> i64 { let p = P { x: 1, y: 2 }; sum(p) }\n";
    assert_eq!(check.words(source.as_bytes()), vec![PRODUCED, 0]);
}

const PROOF_SOURCE: &str = "fn keep(@0 witness: bool, x: u64) -> u64 { x }
    fn main() -> u64 { let ghost proof_flag = false; keep(ghost proof_flag, 42) }";
const INDEXED_SOURCE: &str = "ghost measure size(in n: u32) -> u32 { n }
    fn keep[@slot: u32](x: u64) -> u64 { let @0 witness = size(in slot); x }
    fn main() -> u64 { keep[@7](42) }";
const PLAIN_SOURCE: &str = "fn keep(x: u64) -> u64 { x }
    fn main() -> u64 { keep(42) }";
const LEGACY_PROOF_SOURCE: &str = "ghost linear struct Ticket {}
    @proof fn release(sink t: Ticket) { let Ticket {} = t; }
    fn main() -> bool { ghost { let t = Ticket {}; release(sink t); }; true }";

#[test]
fn source_modal_legacy_proof_erases_after_checking() {
    let parsed = vesper::parser::parse(LEGACY_PROOF_SOURCE);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let proof = checked.world.proof_world.as_ref().unwrap();
    assert!(proof.functions.contains_key("release"));
    assert!(proof.adts.contains_key("Ticket"));
    assert!(!checked.world.functions.contains_key("release"));
    assert!(!checked.world.adts.contains_key("Ticket"));
    let plain = vesper::check::check(&vesper::parser::parse("fn main() -> bool { true }").module);
    assert_eq!(executable_ir(&checked.world), executable_ir(&plain.world));
}
const ARENA_SOURCE: &str = "pinned struct Arena { edges: ChunkSeq[u64] }
    fn main() -> u64 {
        let mut items = ChunkSeq::new[u64]();
        items.push(1);
        items.push(0);
        let a = Arena { edges: items };
        let c = Capsule::seal(sink a);
        let b = Capsule::open(sink c);
        b.edges.len()
    }";

fn executable_ir(world: &vesper::check::World) -> serde_json::Value {
    // Source locations necessarily change when annotations are inserted.
    fn without_spans(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(o) => {
                o.remove("span");
                o.values_mut().for_each(without_spans);
            }
            serde_json::Value::Array(a) => a.iter_mut().for_each(without_spans),
            _ => {}
        }
    }
    let mut ir = serde_json::to_value(vesper::ir::lower_world(world)).unwrap();
    without_spans(&mut ir);
    ir
}

#[test]
fn source_modal_zero_copy_arena() {
    let raw = ARENA_SOURCE
        .replace("Capsule::seal(sink a)", "a")
        .replace("Capsule::open(sink c)", "c");
    let plain = vesper::check::check(&vesper::parser::parse(&raw).module);
    let checked = vesper::check::check(&vesper::parser::parse(ARENA_SOURCE).module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    assert_eq!(executable_ir(&checked.world), executable_ir(&plain.world));
    assert_eq!(
        vesper::native::jit(&checked.world, "main")
            .unwrap()
            .to_string(),
        "2"
    );
}

#[test]
fn source_modal_erased_executable() {
    let plain = vesper::check::check(&vesper::parser::parse(PLAIN_SOURCE).module);
    let expected = executable_ir(&plain.world);
    let object = vesper::native::object(&plain.world, "main").unwrap().0;
    for source in [PROOF_SOURCE, INDEXED_SOURCE] {
        let parsed = vesper::parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let world = &checked.world;
        assert_eq!(expected, executable_ir(world));
        assert_eq!(
            vesper::native::jit(world, "main").unwrap().to_string(),
            "42"
        );
        assert!(object == vesper::native::object(world, "main").unwrap().0);
        let lean = vesper::lean::extract(world).unwrap();
        assert!(lean.contains("witness"), "{lean}");
        if source == INDEXED_SOURCE {
            assert!(lean.contains("slot") && lean.contains("size"), "{lean}");
            assert!(lean.contains("(7 : _root_.«UInt32»)"), "{lean}");
            assert!(!world.functions.contains_key("size"));
        }
    }
}

#[test]
fn source_modal_capsule_round_trip() {
    let source = "linear + lifo struct Guard {}
        fn release(sink g: Guard) { let Guard {} = g; }
        @0 linear struct Proof {}
        fn keep(@0 sink p: Proof, x: u64) -> u64 { let @0 Proof {} = p; x }
        pinned struct Graph { n: u64 }
        fn pack(sink x: Graph) -> Capsule[Graph] { Capsule::seal(sink x) }
        fn main() -> u64 {
            let a = Guard {};
            let b = Guard {};
            release(sink b);
            release(sink a);
            let @0 p = Proof {};
            let c = pack(sink Graph { n: 42 });
            let g = Capsule::open(sink c);
            keep(@0 sink p, g.n)
        }";
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let world = &checked.world;
    assert!(!world.adts.contains_key("Proof"));
    let graph = vesper::ast::Type::named("Graph");
    let sealed = vesper::ast::Type::Named("Capsule".into(), vec![graph.clone()]);
    let payload = vesper::layout::rust_layout_of(world, &graph).unwrap();
    let wrapper =
        vesper::layout::rust_layout_of(world.proof_world.as_ref().unwrap(), &sealed).unwrap();
    assert_eq!(payload.size, wrapper.size);
    let vesper::layout::LayoutKind::Product(fields) = wrapper.kind else {
        panic!("capsule layout")
    };
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].offset, 0);
    let ir = vesper::ir::lower_world(world);
    assert!(!world.adts.contains_key("Capsule"));
    assert!(!format!("{ir:?}").contains("Capsule"));
    assert!(
        world
            .proof_world
            .as_ref()
            .unwrap()
            .adts
            .contains_key("Proof")
    );
    assert_eq!(
        vesper::native::jit(world, "main").unwrap().to_string(),
        "42"
    );
}

#[test]
fn source_modal_ghost_erasure() {
    let parsed = vesper::parser::parse(PROOF_SOURCE);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let world = &checked.world;
    assert_eq!(world.functions["keep"].params.len(), 1);
    assert_eq!(
        world.proof_world.as_ref().unwrap().functions["keep"]
            .params
            .len(),
        2
    );
    let runtime_ir = vesper::ir::lower_world(world);
    assert!(vesper::ir_check::validate(world, &runtime_ir).is_empty());
    assert_eq!(
        vesper::runtime::Runtime::new(world)
            .run("main", vec![])
            .unwrap()
            .to_string(),
        "42"
    );
    assert!(!format!("{runtime_ir:?}").contains("proof_flag"));
    assert!(vesper::lean::extract(world).unwrap().contains("witness"));
    let entry = input_package().entry("lower_check_words", true);
    for source in [PROOF_SOURCE, INDEXED_SOURCE, PLAIN_SOURCE, ARENA_SOURCE] {
        let checked = vesper::check::check(&vesper::parser::parse(source).module);
        let world = &checked.world;
        let runtime_ir = vesper::ir::lower_world(world);
        let words = entry.words(source.as_bytes());
        assert_eq!(words[0], PRODUCED, "{}: {source}", reason(words[0]));
        let size = words[1] as usize;
        let lowered = ir_words::decode_program(&words[2..2 + size], &rust_pool(world));
        assert_eq!(format!("{lowered:?}"), format!("{runtime_ir:?}"));
    }
}

/// Element view matches (`world.element_views`, #1173) reach the IR check as
/// instruction flags from core typing's view table: `ir_check_from_source`
/// answers a clean program with one, over linear and over copy elements
/// alike, as Rust's check does.
#[test]
fn element_views_are_checked_and_shared_scalar_reads_pass() {
    let check = input_package().entry("ir_check_from_source", true);
    let linear = "linear struct Ticket { id: u64 }
fn id(in t: Ticket) -> u64 { t.id }
fn main() -> u64 eff [Fail[RuntimeError]] {
    let mut s = ChunkSeq::new[Ticket]();
    s.push(Ticket { id: 1 });
    let seen = match s.try_get(0) { Some(t) => id(in t), None => 0 };
    let back = match s.pop() { Some(Ticket { id }) => id, None => 0 };
    ChunkSeq::finish(sink s);
    wrapping_add(seen, back)
}
";
    let mutable = "fn bump(inout x: u64) { x = wrapping_add(x, 1); }
fn main() -> u64 {
    let mut s = ChunkSeq::new[u64]();
    s.push(1);
    match s.try_get_mut(0) { Some(x) => bump(inout x), None => {} }
    match s.pop() { Some(x) => x, None => 0 }
}
";
    for source in [linear, mutable] {
        let parsed = vesper::parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        assert!(!checked.world.element_views.is_empty(), "{source}");
        let answer = check.words(source.as_bytes());
        assert_eq!(answer, vec![PRODUCED, 0], "{source}");
    }
    let shared = "fn head(in s: Slice[u8]) -> u8 {\n\
                  match s.try_get(0) { Some(x) => x, None => 0 }\n}\n";
    let parsed = vesper::parser::parse(shared);
    let checked = vesper::check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    assert!(checked.world.element_views.is_empty());
    assert_eq!(check.words(shared.as_bytes()), vec![PRODUCED, 0]);
}

#[test]
fn lean_lower_input_matches_rust() {
    std::thread::Builder::new()
        .stack_size(CORPUS_STACK_BYTES)
        .spawn(lean_lower_differential)
        .unwrap()
        .join()
        .unwrap();
}

fn decode_calls_from_lean_words(
    lean_words: &[u64],
    tail_offset: usize,
) -> BTreeMap<(usize, usize), BTreeMap<String, vesper::ast::Type>> {
    let mut r = check_words::Words::new(&lean_words[1..]);
    let n = r.count();
    let names: Vec<String> = (0..n).map(|_| r.text()).collect();
    let k = r.count();
    let mut types = Vec::with_capacity(k);
    for _ in 0..k {
        let t = check_words::read_type(&mut r, &names, &types);
        types.push(t);
    }
    let mut tail = check_words::Words::new(&lean_words[tail_offset..]);
    let call_count = tail.count();
    let mut calls = BTreeMap::new();
    for _ in 0..call_count {
        let a = tail.next() as usize;
        let b = tail.next() as usize;
        let var_count = tail.count();
        let mut vars = BTreeMap::new();
        for _ in 0..var_count {
            let name_id = tail.next() as usize;
            let type_id = tail.next() as usize;
            vars.insert(names[name_id].clone(), types[type_id].clone());
        }
        calls.insert((a, b), vars);
    }
    assert!(tail.done(), "trailing words after calls section");
    calls
}

/// Fewest corpus files the unsampled Lean lowering differential must check.
const MIN_LEAN_CHECKED_FILES: usize = 100;

fn lean_lower_differential() {
    let _quiet = quiet_panics();
    let lower_entry = input_package().entry("lower_input_words", true);
    let lean_entry = input_package().entry("lean_lower_input_words", true);
    let mut checked_count = 0usize;
    for path in corpus_paths() {
        let Some((name, source, world)) = checked_file(&path) else {
            continue;
        };
        let lower_words = lower_entry.words(source.as_bytes());
        if lower_words.first() != Some(&PRODUCED) {
            continue;
        }
        let lean_words = lean_entry.words(source.as_bytes());
        assert_eq!(
            lean_words.first(),
            Some(&PRODUCED),
            "lean_lower_input_words declined where lower_input_words succeeded on {name}"
        );
        assert!(
            lean_words.len() > lower_words.len()
                && lean_words[..lower_words.len()] == lower_words[..],
            "lean_lower_input_words prefix differs from lower_input_words on {name}"
        );
        let got_calls = decode_calls_from_lean_words(&lean_words, lower_words.len());
        let rust_calls: BTreeMap<(usize, usize), BTreeMap<String, vesper::ast::Type>> =
            world.calls.iter().map(|(k, v)| (k, v.clone())).collect();
        assert_eq!(
            got_calls, rust_calls,
            "lean_lower_input_words calls differ from Rust world.calls on {name}"
        );
        checked_count += 1;
    }
    eprintln!("lean_lower_input_matches_rust: {checked_count} corpus files matched (0 diffs)");
    // The floor is for the whole corpus; BUILD.bazel samples every fourth file.
    if !sampled() {
        assert!(
            checked_count >= MIN_LEAN_CHECKED_FILES,
            "expected >= {MIN_LEAN_CHECKED_FILES} corpus files checked, got {checked_count}"
        );
    }
}

#[test]
fn emit_ir_input_accepts_float_literals() {
    let entry = input_package().entry("emit_ir_input_words", true);
    let source = "fn main() -> f64 { 7.5 + -0.0 + 3.141592653589793 }\n";
    let words = entry.words(source.as_bytes());
    assert_eq!(
        words.first(),
        Some(&PRODUCED),
        "expected emit_ir_input_words to accept float literals, got {:?}",
        words.first()
    );
}
