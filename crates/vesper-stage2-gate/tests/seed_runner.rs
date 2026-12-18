//! The bootstrap seed's C wasm runner (`bootstrap/seed/runner/vwasm.c`,
//! frozen, SH6 lane 2, #1397) against Wasmtime on what Stage 2 builds, with
//! no Rust compiler: stage A (today's `@vesper/stage2`, built by the
//! committed seed) builds every program. Moved from the root package's
//! tests/stage2_seed_runner.rs, whose programs the Rust wasm backend built
//! (#2861).
//!
//! - Every single-file program of the corpus (`tests/fixtures`, `examples`)
//!   with a parameterless `main` that stage A builds runs twice, on the
//!   component's core module: in Wasmtime's core-module API and in vwasm,
//!   with the same WASI 0.2 imports. The two must agree on trap versus
//!   return, the flat results (bit patterns), the bytes written to stdout
//!   and a digest of the whole linear memory after the call.
//! - The Stage 1 front end (packages/vesper-compiler), built by stage A and
//!   run by vwasm, computes every result bootstrap/stage1.lock records.
//! - Canonical ABI reentry with an allocator that grows memory on every
//!   call keeps live values.
mod support;
#[path = "support/vwasm.rs"]
mod vwasm;

use std::path::{Path, PathBuf};
use std::process::Command;
use support::packages::{build_compiler_package_probe, write_probe};
use support::{Compiler, fresh, repo, with_large_stack};
use vwasm::{Outcome, build_runner, entry_export, vwasm_run};

// Compile the same checkout once for this test process. Only the immutable
// compiler and its symbol map are shared. PreparedComponent::run creates a
// new store, guest instance and WASI context for each individual build.
fn shared_stage_a() -> std::sync::Arc<Compiler> {
    use std::sync::{Arc, OnceLock};
    static STAGE: OnceLock<Arc<Compiler>> = OnceLock::new();
    Arc::clone(STAGE.get_or_init(|| Arc::new(support::stage_a(&fresh("seed-runner-stage-a")))))
}

/// This graph has only one reachable block. The first pass records one edit
/// per dead block. Later passes cross the compaction interval repeatedly,
/// so the entire edit stream must survive reuse of its original storage.
/// Run with cargo test -p vesper-stage2-gate --test seed_runner stage2_compacts_clif_between_passes.
#[test]
fn stage2_compacts_clif_between_passes() {
    const STRESS_FUEL: u64 = 250_000_000_000;
    // A 600,000-block graph with 480 passes retained 135,612,736 bytes on
    // Wasm64 after compaction, versus 203,103,168 with two reserved arenas.
    // Allow layout variation while detecting a return to the old footprint.
    const MAX_RETAINED_BYTES: u64 = 160 * 1024 * 1024;
    const SOURCE: &str = r#"use @vesper/native-clif-opt::{run_steps, STEP_REMOVE_UNREACHABLE};
use @vesper/clif::codes::{E_REMOVE_BLOCK, E_END};
use @vesper/check-data::util::{stage2_heap_mark};
const BLOCKS: u64 = 600000;
// Each pass allocates a fresh visited bitmap. Allocate over two 128 MiB
// intervals after the initial edit stream so its storage is reused.
const STEP_COUNT: u64 = 480;
const WORD_BYTES: u64 = 8;
const WORDS_PER_BLOCK: u64 = 4;
const HEADER_WORDS: u64 = 9;
const BLOCK_COUNT_WORD: u64 = 4;
const LAYOUT_COUNT_WORD: u64 = 8;
const EDIT_WORDS: u64 = 2;
fn word(inout bytes: ChunkSeq[u8], n: u64) {
    let offset = bytes.len();
    bytes.resize(offset +% WORD_BYTES, 0);
    let _ = bytes.try_write_u64_le(offset, n);
}
pub fn main() -> u64 {
    let mut input = ChunkSeq::with_capacity[u8]((HEADER_WORDS +% (BLOCKS *% WORDS_PER_BLOCK)) *% WORD_BYTES);
    for i in 0..HEADER_WORDS {
        word(inout input, if i == BLOCK_COUNT_WORD || i == LAYOUT_COUNT_WORD { BLOCKS } else { 0 });
    }
    for i in 0..BLOCKS {
        word(inout input, i);
        word(inout input, 0);
        word(inout input, 0);
        word(inout input, 0);
    }
    let mut steps = ChunkSeq::new[u64]();
    steps.resize(STEP_COUNT, STEP_REMOVE_UNREACHABLE);
    let start = stage2_heap_mark();
    let script = run_steps(in input.as_slice(), in steps.as_slice());
    let retained = stage2_heap_mark() -% start;
    let mut cursor: u64 = 0;
    for i in 1..BLOCKS {
        if script.try_get(cursor) != Option::Some(E_REMOVE_BLOCK)
           || script.try_get(cursor +% 1) != Option::Some(i) {
            return 0;
        }
        cursor = cursor +% EDIT_WORDS;
    }
    if script.try_get(cursor) != Option::Some(E_END) || script.len() != cursor +% 1 {
        return 0;
    }
    retained
}"#;
    with_large_stack(|| {
        let compiler = shared_stage_a();
        let dir = fresh("compact-clif");
        let manifest = support::packages::source_probe_manifest(
            "compact-clif",
            "@vesper/native-clif-opt",
            "packages/vesper-native-clif-opt",
            SOURCE,
        );
        write_probe(&dir.join("wrap"), &manifest, SOURCE);
        let probe = build_compiler_package_probe(&compiler, &dir).unwrap();
        let ctx = support::Ctx {
            fuel: Some(STRESS_FUEL),
            ..Default::default()
        };
        let retained = support::run(&probe, &ctx).unwrap();
        assert_ne!(retained, 0, "compaction clobbered the edit stream");
        assert!(
            retained <= MAX_RETAINED_BYTES,
            "optimizer retained {retained} bytes"
        );
    });
}

/// Wasmtime fuel of one corpus program.
const FUEL: u64 = 20_000_000;
/// The corpus directories, relative to the repository.
const CORPUS_DIRS: [&str; 2] = ["tests/fixtures", "examples"];
/// The largest corpus source stage A is asked to build.
const MAX_CORPUS_BYTES: u64 = 1 << 20;
/// The fewest corpus programs that must be compared.
const MIN_COMPARED: usize = 50;
/// Region fixtures accepted by the Rust Wasm backend. Keep their compilation
/// mandatory even though the runner differential skips other Stage 2 refusals.
const REGION_FIXTURES: &[&str] = &[
    "accounting.ves",
    "aggregates.ves",
    "commit_reclaim.ves",
    "fault_bound.ves",
    "fault_sequence.ves",
    "linear_take.ves",
    "nested_functions.ves",
    "recursion.ves",
    "sequence.ves",
];

// Keep this fixture local to the gate. Adding it to the shared corpus
// changes the programs selected by other tests' positional sampling.
const REGION_CLOSURES: &str = r#"
// A closure can use a region from inside its scope, or open its own region.
fn main() -> i64 {
    let read = region outside {
        || region inner {
            let p = inner.box(20);
            inner.get(p)
        }
    };
    region r {
        let p = r.box(22);
        let local = || r.get(p);
        wrapping_add(read(), local())
    }
}
"#;

/// A package named `@vesper-test/<stem>` with no dependencies.
fn manifest(stem: &str) -> String {
    format!("[package]\nname = \"@vesper-test/{stem}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n")
}

/// Builds `src` as the whole `src/lib.ves` of a package in `<dir>/wrap`.
fn build(compiler: &Compiler, dir: &Path, stem: &str, src: &str) -> Result<Vec<u8>, String> {
    write_probe(&dir.join("wrap"), &manifest(stem), src);
    build_compiler_package_probe(compiler, dir)
}

/// Every `.ves` file under the corpus directories, sorted, skipping
/// packages (a directory with a Loom.toml) and build output.
fn corpus_files() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                if !(name == "target" || name.starts_with('.') || p.join("Loom.toml").exists()) {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|e| e == "ves") {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    for d in CORPUS_DIRS {
        walk(&repo().join(d), &mut out);
    }
    out
}

/// Whether `src` declares a parameterless `main` that returns.
fn eligible(src: &str) -> bool {
    src.contains("fn main() ") && !src.contains("fn main() -> Never")
}

#[test]
fn stage2_checks_named_pattern_rests() {
    with_large_stack(|| {
        let dir = fresh("named-pattern-rests");
        let compiler = shared_stage_a();
        let copy_fields = "
copy struct Cell[T] { value: T }
copy enum Packet { Data { answer: u64, spare: Cell[u64] }, Empty }
pub fn main() -> u64 {
    let packet = Packet::Data { answer: 42, spare: Cell { value: 0u64 } };
    match packet { Packet::Data { answer, .. } => answer, Packet::Empty => 0 }
}";
        let component = build(&compiler, &dir, "copy-rest", copy_fields).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        let borrowed_fields = r#"
linear struct Ticket { id: u64 }
linear struct Packet { header: u64, ticket: Ticket }
fn peek(in packet: Packet) -> u64 {
    match packet { Packet { header, .. } => header }
}
fn finish(sink packet: Packet) -> u64 {
    let Packet { header, ticket } = packet;
    let Ticket { id } = ticket;
    header +% id
}
fn main() -> u64 {
    let packet = Packet { header: 20, ticket: Ticket { id: 2 } };
    peek(in packet) +% finish(sink packet)
}"#;
        let component = build(&compiler, &dir, "borrowed-linear-rest", borrowed_fields).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        for (label, source) in [
            (
                "linear-field",
                "linear struct Pair { answer: u64, linear token: u64 }
                 pub fn main() -> u64 {
                     let Pair { answer, .. } = Pair { answer: 42, token: 0 };
                     answer
                 }",
            ),
            (
                "shadowed-borrow",
                r#"linear struct Ticket { id: u64 }
                   linear struct Packet { header: u64, ticket: Ticket }
                   fn peek(in packet: Packet) -> u64 {
                       let packet = Packet { header: 42, ticket: Ticket { id: 0 } };
                       match packet { Packet { header, .. } => header }
                   }
                   fn main() -> u64 {
                       let packet = Packet { header: 20, ticket: Ticket { id: 1 } };
                       let answer = peek(in packet);
                       let Packet { header: _, ticket } = packet;
                       let Ticket { id: _ } = ticket;
                       answer
                   }"#,
            ),
            (
                "unknown-field",
                "copy struct Pair { answer: u64, spare: u64 }
                 pub fn main() -> u64 {
                     let Pair { missing, .. } = Pair { answer: 42, spare: 0 };
                     missing
                 }",
            ),
            (
                "concealed-linear-field",
                "linear struct Token { bits: u64 }
                 copy struct Payload { copy token: Token }
                 copy struct Pair { answer: u64, payload: Payload }
                 pub fn main() -> u64 {
                     let Pair { answer, .. } = Pair {
                         answer: 42, payload: Payload { token: Token { bits: 0 } }
                     };
                     answer
                 }",
            ),
        ] {
            let error = build(&compiler, &dir, label, source).unwrap_err();
            // A `copy` field modality cannot hold a linear type, so the
            // package field check refuses the concealing field first.
            let code = if label == "concealed-linear-field" {
                "E0105"
            } else {
                "E0211"
            };
            assert!(error.contains(code), "{label}: {error}");
        }
    });
}

/// A call to a name nothing declares fails in the type checker with E0201,
/// the name and the call's span (#8262). It used to pass typecheck and
/// surface only in the wasm backend as an `ExternalFunction` refusal with
/// no file or call site. Calls to declared functions, constructors and bare
/// intrinsics still build.
#[test]
fn stage2_rejects_calls_to_undeclared_functions() {
    with_large_stack(|| {
        let dir = fresh("unresolved-call");
        let compiler = shared_stage_a();
        let resolved = "
enum Pick { Left(u64), Right }
fn helper(x: u64) -> u64 { x +% 1 }
pub fn main() -> u64 {
    let base = match Pick::Left(widen_u64(19u32)) { Pick::Left(v) => v, Pick::Right => 0 };
    wrapping_add(helper(base) *% 2, 2)
}";
        let component = build(&compiler, &dir, "resolved-calls", resolved).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        let missing = "
fn f() -> bool { meter_only_missing(1) }
pub fn main() -> u64 { if f() { 1 } else { 0 } }";
        let error = build(&compiler, &dir, "missing-call", missing).unwrap_err();
        assert!(error.contains("E0201"), "{error}");
        assert!(error.contains("'meter_only_missing'"), "{error}");
        assert!(error.contains("in function f"), "{error}");
        assert!(!error.contains("ExternalFunction"), "{error}");
    });
}

#[test]
fn stage2_refuses_str_arguments_to_string_parameters() {
    with_large_stack(|| {
        let dir = fresh("str-in-string");
        let compiler = shared_stage_a();
        // `at_lower` and its helpers have the shape of vesper-front's token
        // helpers, which a `Str` constant once reached and trapped in.
        let helpers = r#"
copy struct P { base: u64 }
fn same(in src: Slice[u8], in w: Slice[u8]) -> bool {
    if src.len() != w.len() { return false; }
    for i in 0..w.len() { if src[i] != w[i] { return false; } }
    true
}
fn tok_is(in p: P, i: u64, in w: String) -> bool {
    let src = "xtrusted".as_bytes();
    same(in src[wrapping_add(p.base, i)..src.len()], in w.as_bytes())
}
fn at_text(in p: P, n: u64, in w: String) -> bool { tok_is(in p, n, in w) }
fn at_lower(in p: P, n: u64, in w: String) -> bool { n == 1 && at_text(in p, n, in w) }
"#;
        let call = |word: &str| {
            format!(
                "pub fn main() -> u64 {{ let p = P {{ base: 0 }}; if at_lower(in p, 1, in {word}) {{ 42 }} else {{ 1 }} }}\n"
            )
        };
        for (label, prefix, word) in [
            ("literal", "", "\"trusted\""),
            (
                "string-result",
                "fn word() -> String { \"trusted\" }\n",
                "word()",
            ),
        ] {
            let source = format!("{prefix}{helpers}{}", call(word));
            let component = build(&compiler, &dir, label, &source).unwrap();
            assert_eq!(
                support::run(&component, &support::Ctx::default()).unwrap(),
                42,
                "{label}"
            );
        }
        for (label, prefix, word) in [
            (
                "str-constant",
                "pub const WORD: Str = \"trusted\";\n",
                "WORD",
            ),
            ("str-result", "fn word() -> Str { \"trusted\" }\n", "word()"),
            ("text-view", "", "\"xtrusted\"[1..8]"),
        ] {
            let source = format!("{prefix}{helpers}{}", call(word));
            let error = build(&compiler, &dir, label, &source).unwrap_err();
            assert!(
                error.contains("E0200 a Str cannot be passed where a String is expected"),
                "{label}: {error}"
            );
        }
        let forwarded = format!(
            "{helpers}fn view(in w: Str) -> bool {{ at_lower(in P {{ base: 0 }}, 1, in w) }}\n\
             pub fn main() -> u64 {{ if view(in \"trusted\") {{ 42 }} else {{ 1 }} }}\n"
        );
        let error = build(&compiler, &dir, "str-parameter", &forwarded).unwrap_err();
        assert!(
            error.contains("E0200 a Str cannot be passed where a String is expected"),
            "str-parameter: {error}"
        );
    });
}

#[test]
fn stage2_wasm_resolves_scoped_models_and_derives() {
    with_large_stack(|| {
        let dir = fresh("wasm-trait-evidence");
        let compiler = shared_stage_a();
        let source = r#"
@derive(Eq)
copy struct Point { n: u64 }
trait Score { fn score(in self) -> u64; }
impl Score for Point { fn score(in self) -> u64 { self.n } }
model Twice: Score for Point { fn score(in self) -> u64 { self.n *% 2u64 } }
fn invoke[T: Score](in point: T) -> u64 { point.score() }
fn main() -> u64 {
    let point = Point { n: 21 };
    let other = Point { n: 20 };
    let selected = with model Twice { invoke(point) };
    if invoke(point) == 21 && point.eq(point) && !point.eq(other) { selected } else { 0 }
}"#;
        let component = build(&compiler, &dir, "scoped-model-and-derive", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
    });
}

#[test]
fn stage2_resolves_trait_and_model_names_in_their_modules() {
    with_large_stack(|| {
        let dir = fresh("trait-model-namespaces");
        let compiler = shared_stage_a();
        let package = dir.join("wrap");
        let source = r#"use self::left::{Point as LPoint, Score as LeftScore, Selected as LeftModel};
use self::right as rhs;

fn left_value(in point: LPoint) -> [LPoint as self::left::Score]::Out {
    with model LeftModel { LeftScore::score(point) }
}

fn main() -> u64 {
    let a = LPoint { n: 10 };
    let b = rhs::Point { n: 11 };
    let right_value: [rhs::Point as rhs::Score]::Out = with model rhs::Selected { rhs::Score::score(b) };
    left_value(a) +% right_value
}
"#;
        write_probe(&package, &manifest("trait-model-namespaces"), source);
        let module = r#"pub copy struct Point { n: u64 }
pub trait Score { type Out: mod copy; fn score(in self) -> Self::Out; }
impl Score for Point { type Out = u64; fn score(in self) -> u64 { self.n } }
pub model Selected: Score for Point {
    type Out = u64;
    fn score(in self) -> u64 { self.n *% 2 }
}
pub trait Read {
    fn read(in self) -> u64;
    fn bump(inout self);
}
impl Read for Point {
    fn read(in self) -> u64 { self.n }
    fn bump(inout self) { self.n = self.n +% 1; }
}
"#;
        std::fs::write(package.join("src/left.ves"), module).unwrap();
        std::fs::write(package.join("src/right.ves"), module).unwrap();
        let component = build_compiler_package_probe(&compiler, &dir).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        let boxed = source.replace(
            "left_value(a) +% right_value",
            r#"let mut boxed: Box[dyn rhs::Read] = Box::new[dyn self::right::Read](b);
    boxed.bump();
    if boxed.read() == 12 { left_value(a) +% right_value } else { 0 }"#,
        );
        std::fs::write(package.join("src/lib.ves"), boxed).unwrap();
        let error = build_compiler_package_probe(&compiler, &dir).unwrap_err();
        assert!(
            error.contains("boxed trait objects require a backend with vtable support"),
            "{error}"
        );
    });
}

#[test]
fn stage2_requires_named_trait_evidence_at_cross_module_calls() {
    with_large_stack(|| {
        let dir = fresh("named-trait-dispatch");
        let compiler = shared_stage_a();
        let package = dir.join("wrap");
        let source = r#"
use self::records::{Envelope};
use self::writes::{write_number, write_again, skip_write};

pub fn main() -> u64 {
    handle Fail[u64] in {
        let mut dst = ChunkSeq::new[u64]();
        let value = Envelope { n: 19 };
        write_again(inout dst, in value);
        let number: u64 = 23;
        write_number(inout dst, in number);
        dst.try_get(0).unwrap_or(0) +% dst.try_get(1).unwrap_or(0)
    } with {
        return answer => answer,
        raise(error, _) => error,
    }
}"#;
        write_probe(&package, &manifest("named-trait-dispatch"), source);
        for (file, module) in [
            (
                "protocol.ves",
                r#"
pub trait JsonWrite {
    fn write_json(in self, inout dst: ChunkSeq[u64]) eff [Fail[u64]];
}

pub trait OtherWrite {
    fn write_json(in self, inout dst: ChunkSeq[u64]);
}

impl JsonWrite for u64 {
    fn write_json(in self, inout dst: ChunkSeq[u64]) eff [Fail[u64]] {
        dst.push(self);
    }
}"#,
            ),
            (
                "records.ves",
                r#"
use self::protocol::{JsonWrite, OtherWrite};

pub copy struct Envelope {
    pub n: u64
}

impl JsonWrite for Envelope {
    fn write_json(in self, inout dst: ChunkSeq[u64]) eff [Fail[u64]] {
        if self.n == 0 {
            Fail::raise(3u64);
        }
        dst.push(self.n);
    }
}

impl OtherWrite for Envelope {
    fn write_json(in self, inout dst: ChunkSeq[u64]) {
        dst.push(99u64);
    }
}"#,
            ),
            (
                "writes.ves",
                r#"
use self::protocol::{JsonWrite as Sink};

pub fn write_number[T: Sink](inout dst: ChunkSeq[u64], in value: T) eff [Fail[u64]] {
    value.write_json(inout dst);
}

pub fn write_again[T: self::protocol::JsonWrite](
    inout dst: ChunkSeq[u64], in value: T
) eff [Fail[u64]] {
    write_number(inout dst, in value);
}

pub fn skip_write[T: Sink](in value: T) {}
"#,
            ),
        ] {
            std::fs::write(package.join("src").join(file), module).unwrap();
        }
        let component = build_compiler_package_probe(&compiler, &dir).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        let failing = source.replace("Envelope { n: 19 }", "Envelope { n: 0 }");
        std::fs::write(package.join("src/lib.ves"), failing).unwrap();
        let component = build_compiler_package_probe(&compiler, &dir).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            3
        );

        let unbound = source.replace(
            "write_number(inout dst, in number);",
            "skip_write(in true);",
        );
        std::fs::write(package.join("src/lib.ves"), unbound).unwrap();
        let error = build_compiler_package_probe(&compiler, &dir).unwrap_err();
        assert!(
            error.contains("E0608") && error.contains("bool:") && error.contains("JsonWrite"),
            "{error}"
        );
    });
}

#[test]
fn stage2_wasm_uses_the_projected_integer_width() {
    with_large_stack(|| {
        let dir = fresh("wasm-associated-type-width");
        let compiler = shared_stage_a();
        let source = r#"
copy struct Point { n: u8 }
trait Score { type Out: mod copy; fn score(in self) -> Self::Out; }
impl Score for Point { type Out = u8; fn score(in self) -> Self::Out { self.n } }
model Wide: Score for Point {
    type Out = u64;
    fn score(in self) -> [Self as Score]::Out {
        let value: Self::Out = 255 +% 3;
        value
    }
}
fn answer() -> [Point as Score]::Out { 255 +% 3 }
fn main() -> u64 {
    let narrow: Point::Out = answer();
    let wide = with model Wide {
        let v: [Point as Score]::Out = 255 +% 3;
        v
    };
    let point = Point { n: 42 };
    let method = with model Wide { point.score() };
    if wide == 258 && method == 258 && narrow == 2 { point.score() :> u64 } else { method }
}"#;
        let component = build(&compiler, &dir, "associated-type-width", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
    });
}

#[test]
fn stage2_result_propagation_prefers_the_local_fail_handler() {
    with_large_stack(|| {
        let dir = fresh("local-fail-propagation");
        let compiler = shared_stage_a();
        let source = r#"
fn wide_handler() -> Result[u64, u8] {
    let value = handle Fail[u64] in {
        let unreachable: u64 = Result::Err(42)?;
        unreachable
    } with {
        raise(error, _) => error,
    };
    Result::Ok(value)
}
fn narrow_handler() -> Result[u64, u16] {
    let value = handle Fail[u8] in {
        let missing: Option[u64] = Option::None;
        let unreachable: u64 = missing !? 42;
        unreachable
    } with {
        raise(error, _) => widen_u64(error),
    };
    Result::Ok(value)
}
fn oversized_literal() -> Result[u64, u16] {
    let value = handle Fail[u8] in {
        let unreachable: u64 = Err(300)?;
        unreachable
    } with {
        raise(_, _) => 0,
    };
    Result::Ok(value)
}
fn written_error_type() -> Result[u64, u64] {
    let value = handle Fail[u8] in {
        let unreachable: u64 = Result::Err(42u64)?;
        unreachable
    } with {
        raise(_, _) => 0,
    };
    Result::Ok(value)
}
fn main() -> u64 {
    let Result::Ok(wide) = wide_handler() else { return 0; };
    let Result::Ok(narrow) = narrow_handler() else { return 0; };
    let Result::Err(oversized) = oversized_literal() else { return 0; };
    let Result::Err(written) = written_error_type() else { return 0; };
    if wide == 42 && narrow == 42 && oversized == 300 && written == 42 { 42 } else { 0 }
}
"#;
        let component = build(&compiler, &dir, "local-fail", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
    });
}

#[test]
fn stage2_option_try_returns_to_its_owner() {
    with_large_stack(|| {
        let dir = fresh("option-propagation");
        let compiler = shared_stage_a();
        let source = r#"
fn source(flag: bool) -> Option[u64] {
    if flag { Option::Some(41) } else { Option::None }
}
fn answer(flag: bool) -> Option[u32] {
    let value = source(flag)?;
    Option::Some((value +% 1) as% u32)
}
fn main() -> u64 {
    match (answer(true), answer(false)) {
        (Option::Some(value), Option::None) => value :> u64,
        _ => 0,
    }
}
"#;
        let component = build(&compiler, &dir, "some-and-none", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let invalid = r#"
linear struct Ticket { id: u64 }
fn illegal(value: Option[u64], sink ticket: Ticket) -> Option[u64] {
    let n = value?;
    let Ticket { id } = ticket;
    Option::Some(n +% id)
}
fn main() -> u64 {
    illegal(Option::None, sink Ticket { id: 1 }).unwrap_or(0)
}
"#;
        let error = build(&compiler, &dir, "live-linear", invalid).unwrap_err();
        assert!(error.contains("E0302"), "{error}");

        let closure = r#"
linear struct Ticket { id: u64 }
fn main() -> u64 {
    let callback: [fn(Option[u64]) -> Option[u64]; 1] = [
        |value: Option[u64]| -> Option[u64] {
            let ticket = Ticket { id: 1 };
            let Ticket { id } = ticket;
            let n = value?;
            Option::Some(n +% id)
        }
    ];
    match (callback[0](Option::Some(41)), callback[0](Option::None)) {
        (Option::Some(answer), Option::None) => answer,
        _ => 0,
    }
}
"#;
        let component = build(&compiler, &dir, "closure-some-and-none", closure).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let invalid = closure.replace(
            "let Ticket { id } = ticket;\n            let n = value?;",
            "let n = value?;\n            let Ticket { id } = ticket;",
        );
        let error = build(&compiler, &dir, "closure-live-linear", &invalid).unwrap_err();
        assert!(error.contains("E0302"), "{error}");

        let handled = r#"
linear struct Ticket { id: u64 }
effect Tick { fn pulse() -> u64; }
fn answer(value: Option[u64]) -> Option[u64] {
    handle tick: Tick in {
        let ticket = Ticket { id: 1 };
        let Ticket { id } = ticket;
        let x = value?;
        Option::Some(x +% id +% tick.pulse())
    } with {
        pulse(k) => k(1),
    }
}
fn main() -> u64 {
    match (answer(Option::Some(40)), answer(Option::None)) {
        (Option::Some(n), Option::None) => n,
        _ => 0,
    }
}
"#;
        let component = build(&compiler, &dir, "handled-option-exit", handled).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let invalid = handled.replace(
            "let Ticket { id } = ticket;\n        let x = value?;",
            "let x = value?;\n        let Ticket { id } = ticket;",
        );
        let error = build(&compiler, &dir, "handled-live-linear", &invalid).unwrap_err();
        assert!(error.contains("E0302"), "{error}");

        let consumed_result = r#"
linear struct Ticket { id: u64 }
effect Tick { fn pulse() -> u64; }
fn answer(value: Option[u64]) -> Option[u64] {
    handle Tick in {
        let n = value?;
        let ticket = Ticket { id: n };
        ticket
    } with {
        return ticket => { let Ticket { id } = ticket; },
        pulse(k) => k(1),
    };
    Option::Some(42)
}
fn main() -> u64 { answer(Option::Some(1)).unwrap_or(0) }
"#;
        let component = build(&compiler, &dir, "handled-result-moves", consumed_result).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        let aborting = r#"
linear struct Ticket { id: u64 }
effect Stop { fn stop() -> Never; }
fn answer(value: Option[u64]) -> Option[u64] {
    handle Stop in {
        let n = value?;
        Stop::stop();
    } with {
        return _ => (),
        stop(k) => (),
    };
    let ticket = Ticket { id: 42 };
    let Ticket { id } = ticket;
    Option::Some(id)
}
fn main() -> u64 { answer(Option::Some(1)).unwrap_or(0) }
"#;
        let component = build(&compiler, &dir, "handled-abort-returns", aborting).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let invalid = aborting.replace(
            "let Ticket { id } = ticket;\n    Option::Some(id)",
            "let n = value?;\n    let Ticket { id } = ticket;\n    Option::Some(id +% n)",
        );
        let error = build(&compiler, &dir, "live-linear-after-handler", &invalid).unwrap_err();
        assert!(error.contains("E0302"), "{error}");
        let relay = |source: &str| {
            source
                .replace(
                    "effect Stop { fn stop() -> Never; }",
                    "effect Stop { fn stop() -> Never; }\neffect Relay { fn relay() -> Never; }",
                )
                .replace(
                    "Stop::stop();",
                    "handle Relay in { Relay::relay() } with {
                        return _ => (),
                        relay(k) => Stop::stop(),
                    };",
                )
        };
        let component = build(&compiler, &dir, "nested-abort-returns", &relay(aborting)).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let error = build(
            &compiler,
            &dir,
            "live-linear-after-nested-handler",
            &relay(&invalid),
        )
        .unwrap_err();
        assert!(error.contains("E0302"), "{error}");
        let lexical_return = invalid.replace("Stop::stop();", "return Option::Some(42);");
        let component = build(
            &compiler,
            &dir,
            "lexical-return-stays-dead",
            &lexical_return,
        )
        .unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
    });
}

#[test]
fn stage2_expands_transparent_type_aliases() {
    with_large_stack(|| {
        let dir = fresh("transparent-type-aliases");
        let compiler = shared_stage_a();
        let source = r#"
use self::types::Counts;
type Answer = Counts[u64];
fn identity[Answer: copy](in n: Answer) -> Answer { n }
copy struct Point { value: u64 }
type PointAlias = Point;
trait Score { fn score(in self) -> u64; }
impl Score for PointAlias { fn score(in self) -> u64 { self.value } }
fn main() -> u64 {
    let pair: Answer = (20, 22);
    let (a, b) = pair;
    let point = Point { value: identity(a) +% b };
    point.score()
}"#;
        let package = dir.join("wrap");
        write_probe(&package, &manifest("type-aliases"), source);
        std::fs::write(
            package.join("src/types.ves"),
            "type Word = u64; pub type Counts[T] = (T, Word);",
        )
        .unwrap();
        let component = build_compiler_package_probe(&compiler, &dir).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        for (label, source) in [
            ("cycle", "type A = B; type B = A; fn main() -> u64 { 42 }"),
            ("wrong-arity", "type A[T] = T; fn main() -> A { 42 }"),
            (
                "duplicate-parameter",
                "type A[T, T] = T; fn main() -> u64 { 42 }",
            ),
        ] {
            let error = build(&compiler, &dir, label, source).unwrap_err();
            assert!(error.contains("E0221"), "{label}: {error}");
        }
    });
}

#[test]
fn stage2_byte_strings_are_read_only() {
    with_large_stack(|| {
        let dir = fresh("wasm-byte-strings");
        let compiler = shared_stage_a();
        let source = r#"
fn first(in bytes: Slice[u8]) -> u8 {
    bytes[?0] ?? 0u8
}
fn main() -> u64 {
    let bytes: Slice[u8] = b"A\xFF\0";
    let end = { let bytes = 42u64; bytes };
    if bytes.len() == 3 && first(in bytes) == b'A'
        && (bytes.try_get(1) ?? 0u8) == 255u8 && (bytes.try_get(2) ?? 1u8) == 0u8
        && b"".len() == 0 && first(in b"A") == b'A' && first(bytes) == b'A' { end } else { 0 }
}"#;
        let component = build(&compiler, &dir, "byte-reads", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        for (label, source) in [
            (
                "mutable-binding",
                r#"fn main() -> u64 { let mut b = b"A"; b.len() }"#,
            ),
            (
                "mutating-method",
                r#"fn main() -> u64 { let b = b"A"; b.try_set(0, 1u8); 0 }"#,
            ),
            (
                "checked-write",
                r#"fn main() -> bool { let b = b"A"; b[?0] = 1u8 }"#,
            ),
            ("return-view", r#"fn main() -> Slice[u8] { b"A" }"#),
            (
                "move-view",
                r#"fn main() -> u64 { let b = b"A"; let c = b; c.len() }"#,
            ),
            (
                "capture-view",
                r#"fn main() -> u64 { let b = b"A"; let f = || b.len(); f() }"#,
            ),
            (
                "wrong-element",
                r#"fn main() -> u64 { let b: Slice[u64] = b"A"; b.len() }"#,
            ),
            (
                "mutation-in-callee",
                r#"fn write(in b: Slice[u8]) { b.try_set(0, 1u8); }
                   fn main() -> u64 { write(in b"A"); 0 }"#,
            ),
            (
                "mutating-trait-method",
                r#"trait Counter { fn len(inout self) -> u64; }
                   impl Counter for Slice[u8] {
                       fn len(inout self) -> u64 {
                           if self.try_set(0, 42u8) { 99 } else { 0 }
                       }
                   }
                   fn main() -> u64 { let b = b"A"; b.len() }"#,
            ),
        ] {
            let error = build(&compiler, &dir, label, source).unwrap_err();
            assert!(error.contains("E1531"), "{label}: {error}");
        }
    });
}

#[test]
fn stage2_checks_explicit_method_receiver_modes() {
    with_large_stack(|| {
        let dir = fresh("method-receiver-modes");
        let compiler = shared_stage_a();
        let source = r#"linear struct Ticket { n: u64 }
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
}
"#;
        let component = build(&compiler, &dir, "explicit-receivers", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let view = r#"fn main() -> u64 {
    let mut xs = ChunkSeq[u64]::new();
    xs.push(41);
    match (inout xs).try_get_mut(0) {
        Some(n) => { n = n +% 1; },
        None => {},
    }
    xs.try_get(0).unwrap_or(0)
}"#;
        let tiled = r#"tiled(8) copy struct Row { hot v: u64 }
fn main() -> u64 {
    let mut xs = TiledSeq[Row]::new();
    (in xs).push(Row { v: 42 });
    xs.len()
}"#;
        for (name, wrong) in [
            (
                "inherent-receiver",
                source.replace("(sink ticket)", "(in ticket)"),
            ),
            (
                "primitive-receiver",
                source.replace("(inout values)", "(in values)"),
            ),
            (
                "mutable-element-receiver",
                view.replace("(inout xs)", "(in xs)"),
            ),
            ("tiled-push-receiver", tiled.to_owned()),
            (
                "tiled-length-receiver",
                tiled
                    .replace("(in xs).push", "(inout xs).push")
                    .replace("xs.len()", "(sink xs).len()"),
            ),
        ] {
            let error = build(&compiler, &dir, name, &wrong).unwrap_err();
            assert!(error.contains("E0308 receiver mode"), "{error}");
        }
    });
}

#[test]
fn stage2_checks_explicit_argument_modes() {
    with_large_stack(|| {
        let dir = fresh("argument-modes");
        let compiler = shared_stage_a();
        let source = r#"
fn read(value: u64) -> u64 { value }
fn read_generic[T: copy](value: T) -> T { value }
fn main() -> u64 {
    let mut value: u64 = 42;
    let callback: copy fn(u64) -> u64 = |x| x;
    read(value)
}
"#;
        for (label, expression) in [
            ("direct", "read(inout value)"),
            ("generic", "read_generic(sink value)"),
            ("indirect", "callback(inout value)"),
        ] {
            let invalid = source.replace("read(value)", expression);
            let error = build(&compiler, &dir, label, &invalid).unwrap_err();
            assert!(error.contains("E0308 argument mode"), "{error}");
        }
        for (label, expression) in [("implicit", "read(value)"), ("explicit", "read(in value)")] {
            let valid = source.replace("read(value)", expression);
            let component = build(&compiler, &dir, label, &valid).unwrap();
            assert_eq!(
                support::run(&component, &support::Ctx::default()).unwrap(),
                42
            );
        }

        let required = r#"
affine struct Payload { amount: u64 }
fn take(sink payload: Payload) -> u64 { payload.amount }
fn increment(inout value: u64) { value = value +% 1; }
fn take_copy(sink value: u64) -> u64 { value }
fn main() -> u64 {
    let mut value = 19u64;
    increment(inout value);
    let payload = Payload { amount: 21 };
    take(sink payload) +% take(Payload { amount: 1 }) +% take_copy(value)
}
"#;
        for (label, from, to, diagnostic) in [
            (
                "missing-inout",
                "increment(inout value)",
                "increment(value)",
                "E0314 mutating argument needs inout",
            ),
            (
                "missing-sink",
                "take(sink payload)",
                "take(payload)",
                "E0314 move from a non-copy place needs sink",
            ),
        ] {
            let invalid = required.replace(from, to);
            let error = build(&compiler, &dir, label, &invalid).unwrap_err();
            assert!(error.contains(diagnostic), "{error}");
        }
        let component = build(&compiler, &dir, "required", required).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        let regional_indirect = r#"
fn main() -> u64 {
    region r(cap = 8) {
        let callback: copy fn(inout u64) = |inout x| { x = x +% 1; };
        let mut value = 41u64;
        callback(inout value);
        value
    }
}
"#;
        let missing = regional_indirect.replace("callback(inout value)", "callback(value)");
        let error = build(&compiler, &dir, "region-indirect-missing", &missing).unwrap_err();
        assert!(
            error.contains("E0314 mutating argument needs inout"),
            "{error}"
        );
        let component = build(&compiler, &dir, "region-indirect", regional_indirect).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        let primitive = r#"
fn main() -> u64 {
    let mut left = 1u64;
    let mut right = 41u64;
    swap(inout left, inout right);
    wrapping_add(in left, in right)
}
"#;
        let missing = primitive.replace("swap(inout left", "swap(left");
        let error = build(&compiler, &dir, "swap-missing", &missing).unwrap_err();
        assert!(
            error.contains("E0314 mutating argument needs inout"),
            "{error}"
        );
        let wrong = primitive.replace("wrapping_add(in left", "wrapping_add(sink left");
        let error = build(&compiler, &dir, "arithmetic-marked", &wrong).unwrap_err();
        assert!(error.contains("E0308 argument mode"), "{error}");
        let component = build(&compiler, &dir, "primitive-markers", primitive).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        let sequence = r#"
affine struct Payload { value: u64 }
fn main() -> u64 {
    let mut values = ChunkSeq::new[Payload]();
    let item = Payload { value: 15 };
    values.push(sink item);
    values.push(Payload { value: 25 });
    let mut copies = ChunkSeq::new[u64]();
    let number = 40u64;
    copies.push(number);
    values.len() +% (copies[?0] ?? 0)
}
"#;
        let missing = sequence.replace("values.push(sink item)", "values.push(item)");
        let error = build(&compiler, &dir, "push-missing", &missing).unwrap_err();
        assert!(
            error.contains("E0314 move from a non-copy place needs sink"),
            "{error}"
        );
        let component = build(&compiler, &dir, "sequence-markers", sequence).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        let effect = r#"
affine struct Payload { value: u64 }
linear effect Publish {
    fn send(sink payload: Payload) -> u64;
}
fn main() -> u64 {
    handle Publish in {
        let payload = Payload { value: 42 };
        Publish::send(sink payload)
    } with {
        send(payload, resume) => resume(payload.value),
    }
}
"#;
        let labeled = effect
            .replace("handle Publish in", "handle publisher: Publish in")
            .replace("Publish::send", "publisher.send");
        for (label, source) in [("effect", effect), ("labeled-effect", labeled.as_str())] {
            let missing = source.replace("send(sink payload)", "send(payload)");
            let error = build(&compiler, &dir, &format!("{label}-missing"), &missing).unwrap_err();
            assert!(
                error.contains("E0314 move from a non-copy place needs sink"),
                "{error}"
            );
            let component = build(&compiler, &dir, label, source).unwrap();
            assert_eq!(
                support::run(&component, &support::Ctx::default()).unwrap(),
                42
            );
        }
    });
}

#[test]
fn stage2_checks_linear_handler_resumptions_on_each_path() {
    with_large_stack(|| {
        let dir = fresh("linear-handler-resumption");
        let compiler = shared_stage_a();
        let source = r#"
linear effect Ask { fn ask(flag: bool) -> u64; }
effect Stop { fn stop() -> u64; }

fn reply(flag: bool) -> u64 { if flag { 20 } else { 22 } }

fn main() -> u64 {
    handle outer: Stop in {
        handle Ask in {
            wrapping_add(Ask::ask(true), Ask::ask(false))
        } with {
            ask(flag, resume) => CLAUSE,
        }
    } with {
        stop(_resume) => 0,
    }
}
"#;
        let positive = source.replace(
            "CLAUSE",
            "if flag { resume(reply(flag)) } else { let answer = resume(reply(flag)); answer }",
        );
        let component = build(&compiler, &dir, "linear-handler-branches", &positive).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        for (name, clause, diagnostic) in [
            ("omitted", "42", "E0302"),
            ("branch", "if flag { resume(20) } else { 22 }", "E0309"),
            (
                "nested-abort",
                "{ let next = handle Ask in { outer.stop() } with { return resume => resume, ask(_, inner) => inner(7), }; resume(next) }",
                "E0301",
            ),
            (
                "repeated",
                "{ let answer = resume(20); resume(answer) }",
                "E0303",
            ),
            ("alias-leak", "{ let saved = resume; 20 }", "E0302"),
            (
                "alias-reuse",
                "{ let saved = resume; wrapping_add(saved(20), resume(20)) }",
                "E0303",
            ),
            (
                "escape",
                "{ let pair = (resume, 20); let (f, n) = pair; f(n) }",
                "E0305",
            ),
            (
                "alias-argument-abort",
                "{ let saved = resume; saved(outer.stop()) }",
                "E0301",
            ),
            ("argument-abort", "resume(outer.stop())", "E0301"),
        ] {
            let negative = source.replace("CLAUSE", clause);
            let Err(error) = build(&compiler, &dir, name, &negative) else {
                panic!("{name}: built, expected {diagnostic}");
            };
            assert!(error.contains(diagnostic), "{name}: {error}");
        }

        let wildcard = source.replace("ask(flag, resume) => CLAUSE", "ask(flag, _) => 42");
        let error = build(&compiler, &dir, "wildcard", &wildcard).unwrap_err();
        assert!(error.contains("E0405"), "{error}");

        // Standalone lowering may resolve this effect dynamically even
        // though the helper omits it from its declared row.
        let transitive_abort = positive.replace(
            "fn reply(flag: bool) -> u64 { if flag { 20 } else { 22 } }",
            "fn hidden_abort() -> u64 { Stop::stop() } fn reply(_flag: bool) -> u64 { hidden_abort() }",
        );
        let error = build(
            &compiler,
            &dir,
            "omitted-transitive-effect",
            &transitive_abort,
        )
        .unwrap_err();
        assert!(error.contains("E0301"), "{error}");
        let indirect_abort = source
            .replace("fn reply", "fn stop_now() -> u64 { Stop::stop() } fn reply")
            .replace("CLAUSE", "{ let get = stop_now; resume(get()) }");
        let error = build(&compiler, &dir, "indirect-before-resume", &indirect_abort).unwrap_err();
        assert!(error.contains("E0301"), "{error}");

        let annotated_abort = transitive_abort.replace(
            "fn reply(_flag: bool) -> u64",
            "fn reply(_flag: bool) -> u64 eff [Realtime]",
        );
        let error =
            build(&compiler, &dir, "marker-transitive-abort", &annotated_abort).unwrap_err();
        assert!(error.contains("E0301"), "{error}");

        let checked_argument = r#"
linear effect Ask { fn ask(n: u64) -> u64; }
fn probe(start: u64) -> u64 {
    handle Fail[ArithOverflow] in {
        handle Ask in { Ask::ask(start) } with { ask(n, k) => k(n + 1), }
    } with { return v => v, raise(_, _) => 0, }
}
fn main() -> u64 { probe(41) }
"#;
        let error =
            build(&compiler, &dir, "checked-resume-argument", checked_argument).unwrap_err();
        assert!(error.contains("E0301"), "{error}");
    });
}

#[test]
fn stage2_expands_hygienic_call_sugar_with_lazy_syntax() {
    with_large_stack(|| {
        let dir = fresh("call-sugar");
        let compiler = shared_stage_a();
        let package = dir.join("wrap");
        write_probe(
            &package,
            &manifest("call-sugar"),
            r#"use self::helpers::{gather, when as choose, twice};
fn touch(inout n: u64) -> u64 { n = n +% 1; 20 }
fn main() -> u64 {
    let mut n = 0u64;
    let omitted = choose!(false, touch(inout n),);
    let repeated = twice!(touch(inout n));
    gather!(1) +% n +% omitted +% repeated
}
"#,
        );
        std::fs::write(
            package.join("src/helpers.ves"),
            r#"pub sugar gather : call {
    rule (gather!($value:expr)) => {{
        let r#out = $value;
        r#out
    }}
}
pub sugar when : call {
    rule (when!($guard:expr_syntax, $body:expr_syntax,)) => {
        if $guard { $body } else { 0 }
    }
}
pub sugar twice : call {
    rule (twice!($value:expr)) => { $value +% $value }
}
"#,
        )
        .unwrap();
        let wasm = build_compiler_package_probe(&compiler, &dir).unwrap();
        assert_eq!(support::run(&wasm, &support::Ctx::default()).unwrap(), 42);
        // An imported template must call its public definition-site
        // helper through the package root, even with an existing import,
        // alias or competing caller declaration.
        for caller in [
            r#"use self::helpers::{twice, helper};
pub fn main() -> u64 { let helper: u64 = 21; twice helper {} }"#,
            r#"use self::helpers::{twice, helper as bump};
pub fn main() -> u64 { let helper: u64 = 21; twice helper {} }"#,
            r#"use self::helpers::twice;
fn helper(n:u64)->u64{n}
pub fn main() -> u64 { let helper: u64 = 21; twice helper {} }"#,
        ] {
            write_probe(&package, &manifest("call-sugar"), caller);
            std::fs::write(
                package.join("src/helpers.ves"),
                r#"pub fn helper(n: u64) -> u64 { wrapping_add(n,n) }
pub sugar twice: expr { rule (twice $n:ident $b:block) => { { $b; helper($n) } } }"#,
            )
            .unwrap();
            let wasm = build_compiler_package_probe(&compiler, &dir).unwrap();
            assert_eq!(support::run(&wasm, &support::Ctx::default()).unwrap(), 42);
        }
        let source = r#"
linear struct Ticket { id: u64 }
sugar keep: call {
    rule (keep!(sink $value:place)) => { $value }
    rule (keep!($value:expr_syntax)) => { $value }
}
fn transfer(sink ticket: Ticket) -> Ticket { keep!(sink (ticket)) }
fn finish(sink ticket: Ticket) -> u64 { let Ticket { id } = ticket; id }
fn main() -> u64 {
    finish(sink transfer(sink Ticket { id: 40 })) +% keep!(2)
}
"#;
        let wasm = build(&compiler, &dir, "consuming-call-sugar", source).unwrap();
        assert_eq!(support::run(&wasm, &support::Ctx::default()).unwrap(), 42);
    });
}

#[test]
fn stage2_runs_imported_catalog() {
    with_large_stack(|| {
        let dir = fresh("catalog");
        let compiler = shared_stage_a();
        let compile = |package: &str, source: &str| {
            let manifest = support::packages::source_probe_manifest(
                "catalog",
                &format!("@vesper-std/{package}"),
                &format!("packages/vesper-std/{package}"),
                source,
            );
            write_probe(&dir.join("wrap"), &manifest, source);
            build_compiler_package_probe(&compiler, &dir)
        };
        const PLACEMENT: &str = r#"use @vesper-std/core::mem::emplace;
copy struct Pair { a: u64, b: u64 }
fn fill(out dst: Pair) { emplace out dst { a: 19, b: 23 }; }
pub fn main() -> u64 {
    let mut p: Pair = uninit;
    fill(out p);
    wrapping_add(p.a, p.b)
}
"#;
        const PULSE: &str = r#"use @vesper-std/core::pulse::{par, within, Clock, Cancel};
pub fn main() -> u64 {
    let (left, right) = par { 19u64 } and { 23u64 };
    handle Clock state tick = 0 in {
        within 1.ms() { Cancel::check(); 0u64 } on_timeout { wrapping_add(left, right) }
    } with {
        return (v, tick) => v,
        now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
    }
}
"#;
        const REUSE: &str = r#"use @vesper-std/core::fip::morph;
enum State { Old(u64), New(u64) }
@fip fn flip(sink node: Box[State]) -> Box[State] eff [] {
    morph sink node { State::Old(n) => State::New(n), State::New(n) => State::Old(n) }
}
// Wasm lowers this compiler intrinsic to a heap cursor read. The
// positive control also catches accidental evaluation of its stub.
fn stage2_heap_mark() -> u64 { 0 }
pub fn main() -> u64 {
    let initial = stage2_heap_mark();
    let input = Box::new(State::Old(42));
    let start = stage2_heap_mark();
    let first = flip(sink input);
    let second = flip(sink first);
    let output = flip(sink second);
    let end = stage2_heap_mark();
    if start <= initial || end != start { return 0; }
    match output {
        Box(State::New(v)) => v, Box(State::Old(_)) => 0,
    }
}
"#;
        const CHANNEL: &str = r#"use @vesper-std/core::chorus::{send, recv, close};
linear struct Request {}
linear struct Awaiting { value: u64 }
linear struct Done {}
impl Request {
    fn send(sink self, value: u64) -> Awaiting {
        let Request {} = self;
        Awaiting { value }
    }
}
impl Awaiting {
    fn recv(sink self) -> (u64, Done) {
        let Awaiting { value } = self;
        (value, Done {})
    }
}
impl Done {
    fn close(sink self) { let Done {} = self; }
}
pub fn main() -> u64 {
    let ch = Request {};
    send 42 on sink ch;
    recv n from sink ch;
    close sink ch;
    n
}
"#;
        const REGISTER: &str = r#"use @vesper-std/core::silicon::modify_reg;
copy struct Word { value: u64 }
struct Register { word: Word, reads:u64, writes:u64 }
struct Device { r:Register }
fn value(inout calls:u64) -> u64 {calls=wrapping_add(calls,1);42}
impl Register {
    fn read_for_update(inout self) -> Word { self.reads=wrapping_add(self.reads,1); self.word }
    fn write(inout self, word: Word) { self.writes=wrapping_add(self.writes,1); self.word = word; }
}
impl Word {
    fn set(self, value: u64) -> Word { Word { value } }
}
pub fn main() -> u64 {
    let mut dev = Device { r:Register { word:Word { value:0 }, reads:0, writes:0 } };
    let mut calls=0u64;
    modify_reg inout dev.r { .set = value(inout calls) };
    if calls==1 && dev.r.reads==1 && dev.r.writes==1 { dev.r.word.value } else { 0 }
}
"#;
        const PROOFS: &str = r#"use @vesper-std/verify::{Int,ghost_calc,while_verified};
@proof fn chain(x:Int) { ghost calc { x*x == x*x+0; <= x*x+1 } }
fn down(n:u8)->u8 {
    let mut i=n;
    while i>0 invariant i<=n decreases i {i=wrapping_sub(i,1);};
    i
}
pub fn main()->u64 { if down(8)==0 { 42 } else { 0 } }
"#;
        for (package, source) in [
            ("core", PLACEMENT),
            ("core", REUSE),
            ("core", PULSE),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
fn bump(inout x:u64){x=wrapping_add(x,1);}
pub fn main()->u64{let mut a=18u64;let mut b=22u64;
let (_,_) = par {bump(inout a)} and {bump(inout b)};
wrapping_add(a,b)}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
fn bump(out x:u64){x=21;}
pub fn main()->u64{let mut a:u64=uninit;let mut b:u64=uninit;
let (_,_) = par {bump(out a)} and {bump(out b)};
wrapping_add(a,b)}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
fn bump(inout x:u64){x=wrapping_add(x,1);}
pub fn main()->u64{let mut a=18u64;let mut b=22u64;
if true { let (_,_) = par {bump(inout a)} and {bump(inout b)}; }
wrapping_add(a,b)}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
fn bump(inout x:u64){x=wrapping_add(x,1);}
pub fn main()->u64{let mut a=18u64;let mut b=22u64;
let (_,_) = par {a=19;} and {b=23;};
wrapping_add(a,b)}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{within, Clock, Cancel};
linear effect Trace { fn trace() -> u64; }
pub fn main() -> u64 {
    handle Trace in {
        handle Clock state tick = 0 in {
            within 3.ms() { Cancel::check(); Trace::trace() } on_timeout { 0u64 }
        } with {
            return (v, tick) => v,
            now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
        }
    } with { return v => v, trace(resume) => resume(42), }
}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{within, Clock, Cancel};
pub fn main() -> u64 {
    handle Fail[u64] in {
        handle Clock state tick = 0 in {
            within 3.ms() { Cancel::check(); Fail::raise(42u64); 0u64 } on_timeout { 0u64 }
        } with {
            return (v, tick) => v,
            now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
        }
    } with { return v => v, raise(e, _) => e, }
}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par, within, Clock, Cancel};
pub fn main() -> u64 {
    let (left, right) = par { 19u64 } and { 23u64 };
    handle Clock state tick = 0 in {
        within 1.ms() { within 10.ms() {Cancel::check(); 0u64} on_timeout {7u64} } on_timeout { wrapping_add(left, right) }
    } with {
        return (v, tick) => v,
        now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
    }
}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par, within, Clock, Cancel};
pub fn main() -> u64 {
    let (left, right) = par { 19u64 } and { 23u64 };
    handle Clock state tick = 0 in {
        within 1.ms() { let (a,b)=par { Cancel::check(); 0u64 } and { Cancel::check(); 0u64 }; wrapping_add(a,b) } on_timeout { wrapping_add(left, right) }
    } with {
        return (v, tick) => v,
        now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
    }
}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par, within, Clock, Cancel};
pub fn main() -> u64 {
    let (left, right) = par { 19u64 } and { 23u64 };
    handle Clock state tick = 0 in {
        within 1.ms() { let (a,b)=par { Cancel::check(); 0u64 } and { 0u64 }; wrapping_add(a,b) } on_timeout { wrapping_add(left, right) }
    } with {
        return (v, tick) => v,
        now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
    }
}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par, within, Clock, Cancel};
pub fn main() -> u64 {
    let (left, right) = par { 19u64 } and { 23u64 };
    handle Clock state tick = 0 in {
        within 1.ms() { let (a,b)=par { 0u64 } and { Cancel::check(); 0u64 }; wrapping_add(a,b) } on_timeout { wrapping_add(left, right) }
    } with {
        return (v, tick) => v,
        now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
    }
}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par, within, Clock, Cancel};
pub fn main() -> u64 {
    let (left, right) = par { 19u64 } and { 23u64 };
    handle Clock state tick = 0 in {
        within 10.ms() { let (a,b)=par { Cancel::check(); 21u64 } and { Cancel::check(); 21u64 }; wrapping_add(a,b) } on_timeout { 0u64 }
    } with {
        return (v, tick) => v,
        now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
    }
}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
pub fn main()->u64{let z:u64=21; let (x,y) = par {wrapping_add(z,1)} and {(true,z)}; let (yes,n)=y; if yes {wrapping_add(x,wrapping_sub(n,1))}else{0}}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
linear struct Packet{a:u64} pub fn main()->u64{let (x,y)=par {Packet{a:19}} and {23u64};let Packet{a}=x;wrapping_add(a,y)}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
struct Pair{a:u64,b:u64} fn read(in p:Pair)->u64{p.a} pub fn main()->u64{let p=Pair{a:19,b:23}; let (x,y) = par {read(in p)} and {p.b}; wrapping_add(x,y)}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
copy struct Pair{a:u64,b:u64} fn bump(inout p:u64){p=wrapping_add(p,1);}pub fn main()->u64{let mut p=Pair{a:18,b:22};let (_,_) = par {bump(inout p.a)} and {bump(inout p.b)}; wrapping_add(p.a,p.b)}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
copy struct Pair{a:u64,b:u64} fn put(out x:u64, n:u64){x=n;} pub fn main()->u64 {let mut p:Pair=uninit;let (_,_) = par {put(out p.a,19)} and {put(out p.b,23)}; wrapping_add(p.a,p.b)}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
fn put(inout p:Slice[u64], n:u64){p.try_set(0,n);}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
let (_,_) = par {put(inout s[0..1],19)} and {put(inout s[1..2],23)};
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
let (_,_) = par {put(out s[0..1],19)} and {put(out s[1..2],23)};
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in x:u64, in y:u64) {
    if x == y {
        let (_,_) = par {put(out s[0..x],19)} and {put(out s[y..s.len()],23)};
    } else {s.fill(0);}
}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1,1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
fn put(inout p:Slice[u64], n:u64){p.try_set(0,n);}
fn split(inout s:Slice[u64], in x:u64, in y:u64) {
    if x <= y {
        let (_,_) = par {put(inout s[0..x],19)} and {put(inout s[y..2],23)};
    }
}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(inout s[0..2],1,1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in mid:u64) {let (_,_) = par {put(out s[0..mid],19)} and {put(out s[mid..s.len()],23)};}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{within, Clock, Cancel};
fn after_checkpoint() -> u64 eff [Fail[u64]] {
    Fail::raise(99u64);
    0u64
}
fn nested(outer: u64, middle: u64, inner: u64) -> u64 {
    handle Fail[u64] in {
        handle Clock state tick = 0 in {
            within outer.ms() {
                within middle.ms() {
                    within inner.ms() {
                        Cancel::check();
                        after_checkpoint()
                    } on_timeout { 3u64 }
                } on_timeout { 7u64 }
            } on_timeout { 42u64 }
        } with {
            return (v, tick) => v,
            now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
        }
    } with { return v => v, raise(e, _) => e, }
}
fn two() -> u64 {
    handle Fail[u64] in {
        handle Clock state tick = 0 in {
            within 20.ms() { within 1.ms() {Cancel::check();after_checkpoint()} on_timeout { 7u64 } } on_timeout { 42u64 }
        } with {return (v, tick) => v, now(tick, resume) => resume(tick, wrapping_add(tick, 1)),}
    } with { return v => v, raise(e, _) => e, }
}
pub fn main() -> u64 {
    if two() == 7 && nested(20, 2, 20) == 7 && nested(3, 2, 1) == 42 && nested(20, 20, 1) == 3
        && nested(20, 0, 20) == 7 && nested(0, 20, 20) == 42 && nested(20, 20, 20) == 99
    { 42 } else { 0 }
}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in pivot:u64) {let mid=pivot;let (_,_) = par {put(out s[0..mid],19)} and {put(out s[mid..s.len()],23)};}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
            ),
            (
                "core",
                r#"use @vesper-std/core::pulse::{within,par,Clock,Cancel};
fn forbidden(in n:u64)->u64 eff [Fail[u64]] {Fail::raise(n)}
pub fn main()->u64 {
    handle Fail[u64] in {
        handle Clock state tick = 0 in {
            within 1.ms() {
                let (a,b) = par {Cancel::check(); forbidden(98u64)} and {forbidden(99u64)};
                wrapping_add(a,b)
            } on_timeout { wrapping_add(Clock::now(), 40) }
        } with {
            return (v,tick) => if tick == 3 {v} else {0},
            now(tick,resume) => resume(tick, wrapping_add(tick,1)),
        }
    } with {return v => v, raise(e,_) => e,}
}"#,
            ),
            (
                "core",
                r#"copy struct Pair { left: u64, right:u64 }
fn put(out dst:u64, in v:u64) { dst=v; }
pub fn main()->u64 {let mut p:Pair=uninit;p.right=42;put(out p.left, in p.right); p.left}"#,
            ),
            (
                "core",
                r#"fn f(out x:u64){x=42;} pub fn main()->u64{let mut s:u64;f(out s);s}"#,
            ),
            ("core", CHANNEL),
            ("core", REGISTER),
            ("verify", PROOFS),
        ] {
            let wasm = compile(package, source).unwrap_or_else(|e| panic!("{source}\n{e}"));
            assert_eq!(support::run(&wasm, &support::Ctx::default()).unwrap(), 42);
        }
        // The same typed storage cases run through the evaluator and
        // Cranelift in inout_abort.rs. The package path also exercises
        // standard sugar imports with no initialized value to overwrite.
        for source in [
            "fn put(out x:u64){x=42;} pub fn main()->u64 {let mut x:u64=uninit;put(out x);x}",
            "copy struct Pair {a:u64,b:u64} copy struct Packet{p:Pair} fn put(out x:Pair){x.a=19;x.b=23;} pub fn main()->u64 {let mut x:Packet=uninit;put(out x.p);wrapping_add(x.p.a,x.p.b)}",
            "struct Packet {a:u64,b:u64} fn put(out x:Packet){x.a=19;x.b=23;} pub fn main()->u64 {let mut x:Packet=uninit;put(out x);wrapping_add(x.a,x.b)}",
            "linear struct Packet {a:u64,b:u64} fn put(out x:Packet){x.a=19;x.b=23;} pub fn main()->u64 {let mut x:Packet=uninit;put(out x);let Packet{a,b}=x;wrapping_add(a,b)}",
            "fn put[T](out x:T,sink value:T){x=value;} pub fn main()->u64 {let mut x:u64=uninit;put(out x,42u64);x}",
            "fn build(b:bool)->u64 {let mut x:u64=uninit; if b {x=42;} else {x=0;} x} pub fn main()->u64 {build(true)}",
            "use @vesper-std/core::mem::emplace; struct Pair{v:u64,w:u64} pub fn main()->u64 {let mut x:Pair=uninit;emplace out x {v:19,w:23};wrapping_add(x.v,x.w)}",
            "copy struct Pair {a:u64,b:u64} fn fill(out r:Pair,flag:bool){ match flag {true=>{r.a=19; r.b=23;},false=>{r.b=22;r.a=20;},} } pub fn main()->u64 {let mut p:Pair=uninit;fill(out p,true);wrapping_add(p.a,p.b)}",
        ] {
            let wasm = compile("core", source).unwrap_or_else(|err| panic!("{source}\n{err}"));
            assert_eq!(support::run(&wasm, &support::Ctx::default()).unwrap(), 42);
        }
        for source in [
            r#"use @vesper-std/core::pulse::{par};
copy struct Pair{a:u64,b:u64} fn bump(inout p:u64){p=wrapping_add(p,1);}pub fn main()->u64{let mut p=Pair{a:18,b:22};let (_,_) = par {bump(inout p.a)} and {bump(inout p.a)}; wrapping_add(p.a,p.b)}"#,
            r#"use @vesper-std/core::pulse::{par};
copy struct Pair{a:u64,b:u64} fn bump(inout p:u64){p=wrapping_add(p,1);}pub fn main()->u64{let mut p=Pair{a:18,b:22};let (_,_) = par {bump(inout p.a)} and {p.a}; wrapping_add(p.a,p.b)}"#,
            r#"use @vesper-std/core::pulse::{par};
fn put(inout p:Slice[u64], n:u64){p.try_set(0,n);}
fn split(inout s:Slice[u64], in x:u64, in y:u64) {
    if x >= y {
        let (_,_) = par {put(inout s[0..x],19)} and {put(inout s[y..2],23)};
    }
}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(inout s[0..2],1,1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
            r#"use @vesper-std/core::pulse::{par};
fn put(inout p:Slice[u64], n:u64){p.try_set(0,n);}
fn split(inout s:Slice[u64], in x:u64, in y:u64) {
    if x == y {
        let (_,_) = par {put(inout s[0..x],19)} and {let y=0u64;put(inout s[y..2],23)};
    }
}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(inout s[0..2],1,1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
            r#"use @vesper-std/core::pulse::{par};
fn put(inout p:Slice[u64], n:u64){p.try_set(0,n);}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
let (_,_) = par {put(inout s[0..2],19)} and {put(inout s[1..2],23)};
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
            r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
let (_,_) = par {put(out s[0..2],19)} and {put(out s[1..2],23)};
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
        ] {
            let err = compile("core", source).unwrap_err();
            assert!(err.contains("E0301"), "{err}");
        }
        for (program, code) in [
            (
                r#"use @vesper-std/core::pulse::{par};
fn bump(inout x:u64){x=wrapping_add(x,1);}
pub fn main()->u64{let mut a=18u64;let mut b=22u64;
let (_,_) = par {bump(inout a)} and {bump(inout a)};
wrapping_add(a,b)}"#,
                "E0301",
            ),
            (
                r#"use @vesper-std/core::pulse::{Clock,Cancel,Pulse};
sugar hidden:expr emits eff [Clock] {
    rule(hidden $body:block)=>{Pulse::timed(|| {
        handle Cancel in { let v=$body; Cancel::check(); v }
        with {return v=>v, check(resume)=>resume(()),}
    })}
}
pub fn main()->u64{handle Clock state tick=0 in {
hidden {42u64}
} with {return (v,tick)=>v, now(tick,resume)=>resume(tick,wrapping_add(tick,1)),}}"#,
                "E0144",
            ),
            (
                r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in pivot:u64) {let mut mid=pivot;let (_,_) = par {put(out s[0..mid],19)} and {put(out s[mid..s.len()],23)};}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
                "E1595",
            ),
            (
                r#"copy struct Pair { left: u64, right:u64 }
fn put(out dst:u64, in v:u64) { dst=v; }
pub fn main()->u64 {let mut p:Pair=uninit;put(out p.left, in p.right);p.right=42; p.left}"#,
                "E1595",
            ),
            (
                r#"fn f(out x:u64){x=42;} pub fn main()->u64{let mut s:u64=2;f(out s);s}"#,
                "E1595",
            ),
            (
                r#"use @vesper-std/core::pulse::{within,Clock,Cancel};
linear effect Trace {fn trace()->u64;}
pub fn main()->u64{handle Clock state tick=0 in {
within 3.ms(){Cancel::check();Trace::trace()} on_timeout {0u64}
} with {return (v,tick)=>v, now(tick,resume)=>resume(tick,wrapping_add(tick,1)),}}"#,
                "E0401",
            ),
            (
                r#"use @vesper-std/core::pulse::{Clock,Cancel,Pulse};
sugar hidden:expr {rule(hidden $body:block)=>{match Pulse::timeout(3u64,|| $body){Result::Ok(v)=>v,Result::Err(_)=>0u64,}}}
pub fn main()->u64{handle Clock state tick=0 in {
hidden {Cancel::check();42u64}
} with {return (v,tick)=>v, now(tick,resume)=>resume(tick,wrapping_add(tick,1)),}}"#,
                "E0144",
            ),
            (
                r#"use @vesper-std/core::pulse::{Clock,Cancel,Pulse};
linear effect Trace {fn trace()->u64;}
sugar hidden:expr emits eff [Clock] {rule(hidden $body:block)=>{match Pulse::timeout(3u64,|| {let _=$body; Trace::trace()}){Result::Ok(v)=>v,Result::Err(_)=>0u64,}}}
pub fn main()->u64{handle Trace in {handle Clock state tick=0 in {
hidden {Cancel::check();42u64}
} with {return (v,tick)=>v, now(tick,resume)=>resume(tick,wrapping_add(tick,1)),}} with {return v=>v, trace(resume)=>resume(42),}}"#,
                "E0144",
            ),
            (
                r#"use @vesper-std/core::pulse::{within, Clock, Cancel};
pub fn main()->u64 {within 3.ms(){Cancel::check();42u64} on_timeout {0u64}}"#,
                "E0401",
            ),
            (
                r#"use @vesper-std/core::pulse::{par, Cancel};
pub fn main()->u64 {let (x,y)=par {Cancel::check();19u64} and {23u64};wrapping_add(x,y)}"#,
                "E0401",
            ),
            (
                r#"use @vesper-std/core::pulse::{par,Cancel};
linear struct Token {v:u64}
fn token()->Token { Token{v:19} }
fn go()->u64 eff [Cancel] {
    let (a,b)=par {token()} and {Cancel::check();23u64};
    let Token{v}=a;
    wrapping_add(v,b)
}
pub fn main()->u64 {handle Cancel in {go()} with {return x=>x,check(k)=>0u64,}}"#,
                "E0402",
            ),
        ] {
            let err = compile("core", program).unwrap_err();
            assert!(err.contains(code), "{program}: {err}");
        }
        const FIELD_COUNT: usize = 70;
        let fields = (0..FIELD_COUNT)
            .map(|i| format!("f{i}:u64"))
            .collect::<Vec<_>>()
            .join(",");
        let stores = (0..FIELD_COUNT)
            .map(|i| format!("dst.f{i}=42;"))
            .collect::<String>();
        let last = FIELD_COUNT - 1;
        let wide = format!(
            "copy struct Big {{{fields}}} fn fill(out dst:Big) {{{stores}}} pub fn main()->u64 {{let mut p:Big=uninit; fill(out p); p.f{last}}}"
        );
        let wasm = compile("core", &wide).unwrap();
        assert_eq!(support::run(&wasm, &support::Ctx::default()).unwrap(), 42);
        for source in [
            "pub fn main()->u64 {let mut x:u64=uninit;x}".to_owned(),
            "pub fn main()->u64 {let mut x:u64=uninit; x=wrapping_add(x,1); x}".to_owned(),
            "pub fn main()->u64 {let mut x:u64=uninit; if true {x=42;} x}".to_owned(),
            PLACEMENT.replace("p: Pair = uninit", "p = Pair { a: 0, b: 0 }"),
            "struct P{v:u64} fn fill(out x:P){x.v=42;} pub fn main()->u64 {let mut x=P{v:0};fill(out x);x.v}".to_owned(),
            r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in x:u64, in y:u64) {
    if x <= y {
        let (_,_) = par {put(out s[0..x],19)} and {put(out s[y..s.len()],23)};
    } else {s.fill(0);}
}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1,1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#.to_owned(),
            r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in x:u64, in y:u64) {
    if x != y {
        let (_,_) = par {put(out s[0..x],19)} and {put(out s[y..s.len()],23)};
    } else {s.fill(0);}
}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1,1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#.to_owned(),
            r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in mid:u64) {let (_,_) = par {put(out s[0..mid],19)} and {put(out s[2..s.len()],23)};}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#.to_owned(),
            r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in mid:u64) {let (_,_) = par {put(out s[0..mid],19)} and {()};}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#.to_owned(),
            r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.try_set(0,n);}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
let (_,_) = par {put(out s[0..1],19)} and {put(out s[1..2],23)};
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#.to_owned(),
            r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);p.fill(n);}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
let (_,_) = par {put(out s[0..1],19)} and {put(out s[1..2],23)};
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#.to_owned(),
            wide.replace(&stores, &format!("{stores} dst.f{last}=8;")),
            wide.replace(&format!("dst.f{last}=42;"), ""),
            PLACEMENT.replace(", b: 23", ""),
            PLACEMENT.replace("emplace out dst { a: 19, b: 23 };", "dst.a=1; dst.a=2;"),
            PLACEMENT.replace("b: 23", "b: dst.a"),
        ] {
            let err = compile("core", &source).unwrap_err();
            assert!(err.contains("E1595"), "{err}");
        }
        for source in [
            PROOFS.replace("wrapping_sub(i,1)", "i"),
            PROOFS.replace("x*x+1", "x*x-1"),
        ] {
            let err = compile("verify", &source).unwrap_err();
            assert!(err.contains("source verification failed in "), "{err}");
            assert!(err.contains("lib.ves"), "{err}");
        }
        let branch = CHANNEL.replace(
            "close sink ch;",
            "if n==42 {close sink ch;} else {close sink ch;};",
        );
        let wasm = compile("core", &branch).unwrap();
        assert_eq!(support::run(&wasm, &support::Ctx::default()).unwrap(), 42);
        let early = CHANNEL.replace("close sink ch;", "if n==42 {return n;} close sink ch;");
        let err = compile("core", &early).unwrap_err();
        assert!(err.contains("E0302"), "{err}");
        let wrong = CHANNEL.replace(
            "recv n from sink ch;",
            "send 1 on sink ch; recv n from sink ch;",
        );
        let err = compile("core", &wrong).unwrap_err();
        assert!(err.contains("cannot verify the policy"), "{err}");
        let w1c = REGISTER
            .replace("read_for_update", "read")
            .replace("fn write(", "fn write_one_to_clear(");
        let err = compile("core", &w1c).unwrap_err();
        assert!(err.contains("cannot verify the policy"), "{err}");
        for (close, code) in [("", "E0302"), ("close sink ch; close sink ch;", "E0303")] {
            let err = compile("core", &CHANNEL.replace("close sink ch;", close)).unwrap_err();
            assert!(err.contains(code), "{err}");
        }
        // Each predecessor contributes a different binding, and the
        // joined slot must remain live through the next invocation.
        const JOIN: &str = r#"@fip fn choose(sink p: Box[u64], flag: bool) -> Box[u64] {
    let n = if flag { let Box(x) = p; x } else { let Box(y) = p; wrapping_add(y, 1) };
    Box::new(n)
}
fn stage2_heap_mark() -> u64 { 0 }
pub fn main() -> u64 {
    let a = Box::new(41);
    let start = stage2_heap_mark();
    let b = choose(sink a, false);
    let c = choose(sink b, true);
    let end = stage2_heap_mark();
    let Box(z) = c;
    if start == end { z } else { 0 }
}
"#;
        for source in [
            JOIN,
            // Both calls must use the slot released in rebuild. The
            // forwarding case passes it through a second Wasm frame.
            r#"@fip fn wrap(n:u64)->Box[u64]{Box::new_in_caller(n)}
@fip fn rebuild(sink p:Box[u64])->Box[u64] {let Box(x)=p;let q=wrap(wrapping_add(x,1));q}
fn stage2_heap_mark()->u64{0}
pub fn main()->u64 {let p=Box::new(41u64);let mark=stage2_heap_mark();let q=rebuild(sink p);let Box(n)=q;if stage2_heap_mark()==mark{n}else{0}}"#,
            r#"@fip fn wrap(n:u64)->Box[u64]{Box::new_in_caller(n)}
@fip fn forward(n:u64)->Box[u64]{wrap(n)}
@fip fn rebuild(sink p:Box[u64])->Box[u64] {let Box(x)=p;let q=forward(wrapping_add(x,1));q}
fn stage2_heap_mark()->u64{0}
pub fn main()->u64 {let p=Box::new(41u64);let mark=stage2_heap_mark();let q=rebuild(sink p);let Box(n)=q;if stage2_heap_mark()==mark{n}else{0}}"#,
            "@fip fn keep[T](sink p:Box[T])->Box[T]{let Box(x)=p; Box::new(sink x)} pub fn main()->u64 {let Box(x)=keep(Box::new(42u64)); x}",
            "@fip fn pick(sink p:Box[Box[u64]])->Box[u64]{let Box(Box(x))=p; Box::new(x)} pub fn main()->u64 {let Box(x)=pick(Box::new(Box::new(42))); x}",
        ] {
            let wasm = compile("core", source).unwrap();
            assert_eq!(support::run(&wasm, &support::Ctx::default()).unwrap(), 42);
        }
        for (source, code) in [
            (
                r#"@fip fn wrap(n:u64)->Box[u64]{Box::new_in_caller(n)}
@fip fn rebuild(sink p:Box[u64])->Box[u64] {let x=41u64;let q=wrap(wrapping_add(x,1));q}
fn stage2_heap_mark()->u64{0}
pub fn main()->u64 {let p=Box::new(41u64);let mark=stage2_heap_mark();let q=rebuild(sink p);let Box(n)=q;if stage2_heap_mark()==mark{n}else{0}}"#,
                "stage=fip",
            ),
            (
                "@fip fn bad(in x:u64)->Box[u64] { Box::new(x) } pub fn main()->u64 {let Box(v)=bad(42); v}",
                "stage=fip",
            ),
            (
                "@fip fn bad(in x:Box[u64])->Box[u64] {let Box(v)=x; Box::new(v)} pub fn main()->u64 {let x=Box::new(42); let Box(v)=bad(in x); v}",
                "E0305",
            ),
            (
                "@fip fn bad(in p:Box[u64])->Box[u64]{match p { Box(x)=>Box::new(x) }} pub fn main()->u64 {let a=Box::new(42); let Box(x)=bad(in a); x}",
                "E0305",
            ),
            (
                "@fip fn bad(sink p:Box[u64])->Box[u64]{let Box(x)=p; let Box(y)=p; Box::new(y)} pub fn main()->u64 {let Box(x)=bad(Box::new(42)); x}",
                "E0303",
            ),
        ] {
            let err = compile("core", source).unwrap_err();
            assert!(err.contains(code), "{source}: {err}");
        }
        const SIBLINGS: &str = r#"copy struct Pair { left: u64, right: u64 }
fn put(out dst:u64, in v:u64) { dst=v; }
pub fn main()->u64 {
    let mut p:Pair=uninit;
    p.right=42;
    put(out p.left, in p.right);
    p.left
}
"#;
        let wasm = compile("core", SIBLINGS).unwrap();
        assert_eq!(support::run(&wasm, &support::Ctx::default()).unwrap(), 42);
        let overlap = SIBLINGS.replace("in p.right", "in p.left");
        let reversed = overlap
            .replace("out dst:u64, in v:u64", "in v:u64, out dst:u64")
            .replace("out p.left, in p.left", "in p.left, out p.left");
        for source in [overlap, reversed] {
            let err = compile("core", &source).unwrap_err();
            assert!(err.contains("E0301"), "{err}");
        }
        // Resolve the alias before lowering either side to its address ABI.
        let wrap = dir.join("wrap");
        for marker in ["out ", "inout ", ""] {
            let source = format!(
                "use self::init::{{fill as make}};\npub fn main()->u64 {{ let mut x:u64=uninit; make({marker}x); x }}"
            );
            write_probe(&wrap, &manifest("catalog-import"), &source);
            std::fs::write(
                wrap.join("src/init.ves"),
                "pub fn fill(out dst:u64) { dst=42; }",
            )
            .unwrap();
            let result = build_compiler_package_probe(&compiler, &dir);
            if marker == "out " {
                assert_eq!(
                    support::run(&result.unwrap(), &support::Ctx::default()).unwrap(),
                    42
                );
            } else {
                let err = result.unwrap_err();
                assert!(err.contains("E1595"), "{err}");
            }
        }
    });
}

#[test]
fn stage2_checks_independent_projection_modes() {
    with_large_stack(|| {
        let dir = fresh("projected-pass-modes");
        let compiler = shared_stage_a();
        let source = r#"
copy struct Limit { maximum: u64 }
copy struct Budget { work: u64, cap: Limit }
fn take(sink cap: Limit) -> u64 { cap.maximum }
fn take_cap(sink budget.cap: Budget) -> u64 { take(budget.cap) }
fn observe[T: copy](sink value: T) -> T { value }
fn read(budget.cap: Budget) -> u64 {
    let _ = observe(budget.cap.maximum);
    take_cap(sink budget)
}
fn advance(budget.{inout work, cap}: Budget, same_cap: Limit) -> u64 {
    budget.work = budget.work +% 1;
    budget.work +% read(budget) +% observe(same_cap.maximum)
}
fn main() -> u64 {
    let mut budget = Budget { work: 1, cap: Limit { maximum: 20 } };
    advance(inout budget, budget.cap)
}
"#;
        let component = build(&compiler, &dir, "shared-overlap", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        let sequence = r#"struct Budget { work: u64, cap: ChunkSeq[u64] }
impl Budget {
    fn advance(self.{inout work, cap}, same_cap: Slice[u64]) -> u64 {
        self.work = self.work +% 1;
        self.work +% self.cap.len() +% same_cap.len()
    }
}
fn advance(p.{inout work, cap}: Budget, same_cap: Slice[u64]) -> u64 {
    p.work = p.work +% 1;
    p.work +% same_cap.len()
}
fn main() -> u64 {
    let mut budget = Budget { work: 37, cap: ChunkSeq[u64]::new() };
    budget.cap.push(1);
    let _ = advance(inout budget, budget.cap);
    budget.advance(budget.cap) +% 1
}"#;
        let component = build(&compiler, &dir, "shared-projected-views", sequence).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let exclusive_view = sequence.replace("inout work, cap", "inout work, inout cap");

        let replace = r#"struct Budget { cap: String }
fn reset(inout budget.cap: Budget) -> u64 {
    let old = replace(inout budget.cap, String::new());
    old.len() +% budget.cap.len()
}
fn main() -> u64 {
    let mut budget = Budget { cap: String::new() };
    budget.cap.push_str("abcd");
    38 +% reset(inout budget)
}"#;
        let component = build(&compiler, &dir, "replace-projected-field", replace).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let replace_shared_value = r#"struct Budget { work: String, cap: String }
fn illegal(budget.{inout work, cap}: Budget) -> u64 {
    let old = replace(inout budget.work, sink budget.cap);
    old.len()
}
fn main() -> u64 {
    let mut budget = Budget { work: String::new(), cap: String::new() };
    illegal(inout budget)
}"#;

        let write = source.replace("budget.work = budget.work +% 1", "budget.cap.maximum = 1");
        let overlap = source.replace("inout work, cap", "inout work, inout cap");
        let method = r#"struct Budget { work: u64, idle: ChunkSeq[u64] }
fn illegal(p.{inout work, idle}: Budget) { p.idle.push(1); }
fn main() -> u64 {
    let mut p = Budget { work: 42, idle: ChunkSeq[u64]::new() };
    illegal(inout p);
    p.work
}"#;
        let indirect = r#"copy struct Budget { work: u64, cap: u64 }
fn illegal(p.{inout work, cap}: Budget, callback: fn(inout u64)) {
    callback(inout p.cap);
}
fn bump(inout n: u64) { n = n +% 1; }
fn main() -> u64 {
    let mut p = Budget { work: 40, cap: 41 };
    illegal(inout p, bump);
    p.cap
}"#;
        let erased = r#"struct Holder[T] { work: u64, cap: u64, value: T }
fn illegal(p.{inout work, cap}: Holder[fn() -> u64]) { p.cap = 0; }
fn answer() -> u64 { 42 }
fn main() -> u64 {
    let mut p = Holder { work: 40, cap: 41, value: answer };
    illegal(inout p);
    p.cap
}"#;
        let moved = r#"struct Budget { cap: ChunkSeq[u64] }
fn take(sink p.cap: Budget) -> u64 { let moved = p.cap; moved.len() }
fn read(p.cap: Budget) -> u64 { take(sink p) }
fn main() -> u64 {
    let p = Budget { cap: ChunkSeq[u64]::new() };
    read(p)
}"#;
        let constructor = r#"struct Budget { work: u64, cap: String }
fn leak(p.{inout work, cap}: Budget) -> Option[String] { Option::Some(sink p.cap) }
fn main() -> u64 {
    let mut budget = Budget { work: 1, cap: String::new() };
    let _ = leak(inout budget);
    42
}"#;
        let finish_shared_sequence = r#"struct Budget { cap: ChunkSeq[u64] }
fn illegal(p.cap: Budget) eff [Fail[RuntimeError]] { ChunkSeq::finish(sink p.cap); }
fn main() -> u64 eff [Fail[RuntimeError]] {
    let p = Budget { cap: ChunkSeq[u64]::new() };
    illegal(p);
    p.cap.len()
}"#;
        for (name, invalid, code) in [
            ("shared-write", write.as_str(), "E0307"),
            ("exclusive-overlap", overlap.as_str(), "E0301"),
            ("shared-method", method, "E0307"),
            ("shared-indirect", indirect, "E0307"),
            ("shared-erased-param", erased, "E0307"),
            ("shared-move", moved, "E0305"),
            ("shared-constructor-payload", constructor, "E0305"),
            ("exclusive-projected-view", exclusive_view.as_str(), "E0301"),
            ("replace-shared-value", replace_shared_value, "E0305"),
            ("finish-shared-sequence", finish_shared_sequence, "E0305"),
        ] {
            let error = build(&compiler, &dir, name, invalid).unwrap_err();
            assert!(error.contains(code), "{name}: {error}");
        }
    });
}

#[test]
fn stage2_keeps_projected_loans_while_evaluating_arguments() {
    with_large_stack(|| {
        let dir = fresh("projected-argument-evaluation");
        let compiler = shared_stage_a();
        let source = r#"
copy struct Budget { work: u64, cap: u64 }
fn update(b.{inout work}: Budget, delta: u64) -> u64 { b.work = b.work +% delta; b.work }
fn bump(inout x: u64) -> u64 { x = x +% 1; x }
fn main() -> u64 {
    let mut budget = Budget { work: 21, cap: 0 };
    update(inout budget, { budget.cap = 1; budget.work })
}
"#;
        let program = build(&compiler, &dir, "read-reserved-and-write-disjoint", source).unwrap();
        assert_eq!(
            support::run(&program, &support::Ctx::default()).unwrap(),
            42
        );
        let shadowed = source.replace(
            "{ budget.cap = 1; budget.work }",
            "{ let mut budget = Budget { work: 0, cap: 0 }; budget.work = 21; budget.work }",
        );
        let program = build(&compiler, &dir, "shadowed-binding", &shadowed).unwrap();
        assert_eq!(
            support::run(&program, &support::Ctx::default()).unwrap(),
            42
        );
        for (name, invalid) in [
            (
                "overlapping-assignment",
                source.replace("budget.cap = 1", "budget.work = 1"),
            ),
            (
                "overlapping-call",
                source.replace("{ budget.cap = 1; budget.work }", "bump(inout budget.work)"),
            ),
            (
                "write-to-shared-leaf",
                source.replace("b.{inout work}", "b.{inout work, cap}"),
            ),
        ] {
            let error = build(&compiler, &dir, name, &invalid).unwrap_err();
            assert!(error.contains("E0301"), "{name}: {error}");
        }
        let ordinary = r#"
fn update(inout x: u64, n: u64) -> u64 { x = x +% n; x }
fn main() -> u64 {
    let mut n: u64 = 21;
    update(inout n, n)
}
"#;
        let program = build(&compiler, &dir, "ordinary-reservation", ordinary).unwrap();
        assert_eq!(
            support::run(&program, &support::Ctx::default()).unwrap(),
            42
        );
        let invalid = ordinary.replace("inout n, n", "inout n, { n = 42; n }");
        let error = build(&compiler, &dir, "ordinary-overlapping-write", &invalid).unwrap_err();
        assert!(error.contains("E0301"), "{error}");
        let indexed = ordinary.replace(
            "update(inout n, n)",
            "let callbacks: [fn(inout u64, u64) -> u64; 1] = [update]; callbacks[0](inout n, n)",
        );
        let program = build(&compiler, &dir, "indexed-reservation", &indexed).unwrap();
        assert_eq!(
            support::run(&program, &support::Ctx::default()).unwrap(),
            42
        );
        let invalid = indexed.replace("inout n, n", "inout n, { n = 42; n }");
        let error = build(&compiler, &dir, "indexed-overlapping-write", &invalid).unwrap_err();
        assert!(error.contains("E0301"), "{error}");
        let borrowed = r#"
enum Item { Value(u64) }
fn combine(in first: Item, second: u64) -> u64 { second }
fn read(in item: Item) -> u64 {
    combine(in item, match item { Item::Value(n) => n })
}
fn main() -> u64 { read(Item::Value(42)) }
"#;
        let program = build(&compiler, &dir, "borrowed-match-argument", borrowed).unwrap();
        assert_eq!(
            support::run(&program, &support::Ctx::default()).unwrap(),
            42
        );
    });
}

#[test]
fn stage2_tracks_indexed_loans_while_evaluating_arguments() {
    with_large_stack(|| {
        let dir = fresh("slice-argument-loans");
        let compiler = shared_stage_a();
        let source = r#"
fn read(head: Slice[u64], n: u64) -> u64 { n +% head.len() }
fn probe() -> u64 eff [Fail[RuntimeError]] {
    let mut values = ChunkSeq::new[u64]();
    values.push(21);
    values.push(0);
    read(values[0..1], { let _ = values.try_set(1, 0); 41 })
}
fn main() -> u64 {
    handle Fail[RuntimeError] in { probe() } with {
        return n => n,
        raise(e, k) => 0,
    }
}
"#;
        let program = build(&compiler, &dir, "write-outside-reserved-slice", source).unwrap();
        assert_eq!(
            support::run(&program, &support::Ctx::default()).unwrap(),
            42
        );
        let invalid = source.replace("try_set(1, 0)", "try_set(0, 0)");
        let error = build(&compiler, &dir, "write-inside-reserved-slice", &invalid).unwrap_err();
        assert!(error.contains("E0301"), "{error}");
        let unknown = source
            .replace("fn probe()", "fn probe(index: u64)")
            .replace("try_set(1, 0)", "try_set(index, 0)")
            .replace("in { probe() }", "in { probe(1) }");
        let error = build(&compiler, &dir, "unknown-index-may-overlap", &unknown).unwrap_err();
        assert!(error.contains("E0301"), "{error}");

        let scalar = r#"
fn add(x: u64, y: u64) -> u64 { x +% y }
fn main() -> u64 {
    let mut values: [u64; 2] = [21, 0];
    add(values[0], { values[0] = 42; 21 })
}
"#;
        let program = build(&compiler, &dir, "copied-indexed-argument", scalar).unwrap();
        assert_eq!(
            support::run(&program, &support::Ctx::default()).unwrap(),
            42
        );

        let exclusive = r#"
fn add(inout x: u64, y: u64) -> u64 { x = x +% y; x }
fn main() -> u64 {
    let mut values: [u64; 2] = [21, 0];
    let result = add(inout values[0], { values[1] = 1; values[0] });
    if values[0] == result && values[1] == 1 { result } else { 0 }
}
"#;
        let program = build(&compiler, &dir, "exclusive-fixed-array-element", exclusive).unwrap();
        assert_eq!(
            support::run(&program, &support::Ctx::default()).unwrap(),
            42
        );
        let invalid = exclusive.replace("values[1] = 1", "values[0] = 1");
        let error =
            build(&compiler, &dir, "overlapping-fixed-array-element", &invalid).unwrap_err();
        assert!(error.contains("E0301"), "{error}");

        let dynamic = r#"
copy struct Board { data: [u64; 2] }
const START: Board = Board { data: [40, 11] };
fn index(inout visits: u64) -> u64 {
    visits = visits +% 1;
    0
}
fn aborting(inout value: u64) eff [Fail[RuntimeError]] {
    value = value +% 1;
    Fail::raise(RuntimeError::IndexOutOfBounds)
}
fn main() -> u64 {
    let mut local = START;
    let mut visits = 0u64;
    handle Fail[RuntimeError] in {
        aborting(inout local.data[index(inout visits)]);
    } with {
        raise(_) => (),
    };
    if START.data[0] == 40 && local.data[1] == 11 { local.data[0] +% visits } else { 0 }
}
"#;
        for (name, source, expected) in [
            ("dynamic-index-writeback", dynamic.to_owned(), 42),
            (
                "dynamic-index-bounds",
                dynamic.replace(
                    "    0
}", "    2
}",
                ),
                41,
            ),
        ] {
            let component = build(&compiler, &dir, name, &source).unwrap();
            assert_eq!(
                support::run(&component, &support::Ctx::default()).unwrap(),
                expected
            );
        }
    });
}

#[test]
fn stage2_reserves_lent_closure_capture_loans() {
    with_large_stack(|| {
        let dir = fresh("lent-closures");
        let compiler = shared_stage_a();
        let source = r#"
fn sum(inout n: u64, read: linear fn() -> u64) -> u64 {
    n = n +% read();
    n
}
fn sum_reverse(read: linear fn() -> u64, inout n: u64) -> u64 {
    n = n +% read();
    n
}
fn main() -> u64 {
    let mut n = 21;
    let other = 21;
    sum(inout n, || other)
}
"#;
        let call = "sum(inout n, || other)";
        for (label, expression) in [
            ("later-overlap", "sum(inout n, || n)"),
            ("earlier-overlap", "sum_reverse(|| n, inout n)"),
            ("later-write", "sum_reverse(|| n, inout { n = 0; n })"),
        ] {
            let program = source.replace(call, expression);
            let error = build(&compiler, &dir, label, &program).unwrap_err();
            assert!(error.contains("E0301"), "{error}");
        }
        for (label, expression) in [
            ("independent", call),
            ("shadowed", "sum(inout n, || { let n = other; n })"),
        ] {
            let program = source.replace(call, expression);
            let component = build(&compiler, &dir, label, &program).unwrap();
            assert_eq!(
                support::run(&component, &support::Ctx::default()).unwrap(),
                42
            );
        }
    });
}

#[test]
fn stage2_resolves_escaped_lower_names() {
    with_large_stack(|| {
        let dir = fresh("raw-identifiers");
        let compiler = shared_stage_a();
        let source = r#"
struct Record { r#out: u64 }
fn r#sink(r#in: Record) -> u64 { r#in.r#out }
fn main() -> u64 {
    let record = Record { r#out: 42 };
    self::r#sink(record)
}
"#;
        let component = build(&compiler, &dir, "raw-identifiers", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let grouped = r#"
fn pair(sink p: (i64, i64)) -> i64 { let (a, b) = p; a +% b }
fn array(sink a: [i64; 2]) -> i64 { a[0] +% a[1] }
fn scalar(sink n: i64) -> i64 { n }
fn main() -> u64 { (pair(sink (18, 2)) +% array(sink [3, 20]) +% scalar(sink -1)) as% u64 }
"#;
        let component = build(&compiler, &dir, "grouped-sink-operands", grouped).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let invalid = "fn invalid(sink: u64) -> u64 { 42 } fn main() -> u64 { invalid(42) }";
        assert!(build(&compiler, &dir, "reserved-sink-name", invalid).is_err());
        let unescaped = source.replace("r#out", "out");
        let error = build(&compiler, &dir, "reserved-out-name", &unescaped).unwrap_err();
        assert!(error.contains("E0002"), "{error}");
    });
}

#[test]
fn stage2_checks_implicit_sequence_view_loans() {
    with_large_stack(|| {
        let dir = fresh("sequence-view-loans");
        let compiler = shared_stage_a();
        let source = r#"
struct Buffers { left: ChunkSeq[u8], right: ChunkSeq[u8] }
fn read[T: copy](in bytes: Slice[T], inout other: ChunkSeq[u8]) -> u64 {
    other.push(7u8);
    bytes.len() +% other.len()
}
fn main() -> u64 {
    let mut buffers = Buffers { left: ChunkSeq::new[u8](), right: ChunkSeq::new[u8]() };
    buffers.left.push(42u8);
    40 +% read(buffers.left, inout buffers.right)
}"#;
        let component = build(&compiler, &dir, "disjoint-fields", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        for (label, source, diagnostic) in [
            (
                "inout-conversion",
                r#"fn read(inout b: Slice[u8]) -> u64 { b.len() }
                   fn main() -> u64 { let mut s = ChunkSeq::new[u8](); read(inout s) }"#,
                "E0403",
            ),
            (
                "overlap",
                r#"fn read(in b: Slice[u8], inout s: ChunkSeq[u8]) -> u64 { b.len() }
                   fn main() -> u64 { let mut s = ChunkSeq::new[u8](); read(s, inout s) }"#,
                "E0301",
            ),
            (
                "overlap-earlier-exclusive",
                r#"fn read(inout s: ChunkSeq[u8], in b: Slice[u8]) -> u64 { b.len() }
                   fn main() -> u64 { let mut s = ChunkSeq::new[u8](); read(inout s, s) }"#,
                "E0301",
            ),
            (
                "overlap-parent-place",
                r#"struct Buffers { bytes: ChunkSeq[u8] }
                   fn read(in b: Slice[u8], inout s: Buffers) -> u64 { b.len() }
                   fn main() -> u64 {
                       let mut s = Buffers { bytes: ChunkSeq::new[u8]() };
                       read(s.bytes, inout s)
                   }"#,
                "E0301",
            ),
            (
                "overlap-subslice",
                r#"fn read(in all: Slice[u8], inout part: Slice[u8]) -> u64 { all.len() }
                   fn main() -> u64 {
                       let mut s = ChunkSeq::new[u8]();
                       s.push(1u8);
                       read(s, inout s[0..1])
                   }"#,
                "E0301",
            ),
            (
                "wrong-element",
                r#"fn read(in b: Slice[u64]) -> u64 { b.len() }
                   fn main() -> u64 { let s = ChunkSeq::new[u8](); read(s) }"#,
                "E0200",
            ),
            (
                "temporary-sequence",
                r#"fn read(in b: Slice[u8]) -> u64 { b.len() }
                   fn main() -> u64 { read(ChunkSeq::new[u8]()) }"#,
                "E0200",
            ),
        ] {
            let error = build(&compiler, &dir, label, source).unwrap_err();
            assert!(error.contains(diagnostic), "{label}: {error}");
        }
    });
}

/// How the front ends refuse a region capacity outside 1 byte to 1 GiB.
const REGION_CAPACITY_REFUSAL: &str =
    "E0002 35..36 region capacity must be between 1 byte and 1 GiB";

#[test]
fn stage2_region_seq_storage() {
    with_large_stack(|| {
        let dir = fresh("region-seq");
        let compiler = shared_stage_a();
        let fill = r#"
            let mut a = r.seq[u32]();
            a.push(10u32);
            a.push(20u32);
            a.push(30u32);
            a.push(40u32);
        "#;
        for (name, capacity, body, expected) in [
            ("tip", 32, "a.push(50u32); r.used()", Some(32)),
            ("short", 31, "a.push(50u32); r.used()", None),
            (
                "exact",
                24,
                "a.reserve_exact(2); a.push(50u32); r.used()",
                Some(24),
            ),
            (
                "rollback",
                23,
                r#"
                if a.try_reserve_exact(2) { 0u64 } else {
                    a.reserve_exact(1);
                    r.used() +% (a.try_get(3).unwrap_or(0u32) :> u64)
                }"#,
                Some(60),
            ),
            (
                "reuse",
                16,
                "a.clear(); a.push(1u32); r.used() +% a.len()",
                Some(17),
            ),
            (
                "move",
                64,
                r#"
                let mut b = r.seq[u32]();
                b.reserve_exact(4);
                a.push(50u32);
                r.used() +% (a.try_get(1).unwrap_or(0u32) :> u64)"#,
                Some(84),
            ),
            (
                "non-tip-short",
                63,
                r#"
                let mut b = r.seq[u32]();
                b.reserve_exact(4);
                a.push(50u32);
                r.used()"#,
                None,
            ),
        ] {
            let source =
                format!("fn main() -> u64 {{ region r(cap = {capacity}) {{ {fill} {body} }} }}");
            let module = build(&compiler, &dir, name, &source)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let actual = support::run(&module, &support::Ctx::default());
            match expected {
                Some(value) => assert_eq!(actual.unwrap(), value, "{name}"),
                None => assert!(actual.is_err(), "{name} should exhaust the region"),
            }
        }
    });
}

#[test]
fn stage2_region_seq_dependency_body_change() {
    const CALL: &str = "ticket[r: Region]()";
    const CLIENT: &str = r#"use @vesper-test/dep::{ticket};
fn main() -> u64 {
    region r(cap = 32) {
        let work = r.seq[u32]();
        ticket[r: Region]() +% work.len()
    }
}"#;
    const READ: &str = "pub fn ticket[r: Region]() -> u64 eff [r: Region] { r.used() }";
    const MARK: &str = "pub fn ticket[r: Region]() -> u64 eff [r: Region] { let m = r.checkpoint(); r.commit(sink m); r.used() }";
    with_large_stack(|| {
        let dir = fresh("region-seq-dep");
        let compiler = shared_stage_a();
        let dep = dir.join("dep");
        let client = format!(
            r#"{}
[dependencies]
"@vesper-test/dep" = {{ version = "^0.1", path = "../dep" }}
"#,
            manifest("client")
        );
        write_probe(&dir.join("wrap"), &client, CLIENT);
        write_probe(&dep, &manifest("dep"), READ);
        let check = || build_compiler_package_probe(&compiler, &dir);
        let control = check().unwrap();
        let source = dep.join("src/lib.ves");
        std::fs::write(&source, MARK).unwrap();
        let error = check().expect_err("body-only change introduced a checkpoint");
        let start = CLIENT.find(CALL).unwrap();
        let span = format!("bytes {start}..{}", start + CALL.len());
        assert!(error.contains("E0796") && error.contains(&span), "{error}");
        std::fs::write(&source, READ).unwrap();
        assert!(
            check().unwrap() == control,
            "restored dependency changed the component"
        );
    });
}

#[test]
fn stage2_region_seq_action_traces() {
    // A small independent oracle. Each owner retains one initialized element,
    // so the extra count is always relative to length one. Model storage as a
    // log of ranges, including the dead ranges retained by a displacement.
    use std::fmt::Write as _;

    const OWNERS: [(&str, usize, u8); 2] = [("a", 1, 7), ("b", 4, 23)];
    const REQUESTS: [usize; 5] = [0, 1, 2, 4, 7];
    const STEPS: usize = 12;
    const BUDGETS: [usize; 4] = [8, 23, 48, 97];

    with_large_stack(|| {
        let dir = fresh("region-seq-actions");
        let compiler = shared_stage_a();
        for (seed, limit) in BUDGETS.into_iter().enumerate() {
            let mut source = format!("fn main() -> u64 {{ region r(cap = {limit}) {{\n");
            let mut log = Vec::<(usize, usize)>::new();
            let mut capacities = [1; OWNERS.len()];
            let mut used = 0usize;
            for (id, (owner, stride, value)) in OWNERS.into_iter().enumerate() {
                let bits = stride * u8::BITS as usize;
                writeln!(
                    source,
                    "let mut {owner} = r.seq[u{bits}](); {owner}.push({value}u{bits});"
                )
                .unwrap();
                used = used.next_multiple_of(stride);
                log.push((id, used));
                used += stride;
            }
            for step in 0..STEPS {
                let id = (step + seed) % OWNERS.len();
                let (owner, stride, _) = OWNERS[id];
                let extra = REQUESTS[(step + seed) % REQUESTS.len()];
                let required = 1 + extra;
                let (last, start) = *log.last().unwrap();
                let offset = if last == id {
                    start
                } else {
                    used.next_multiple_of(stride)
                };
                let end = offset + required * stride;
                let grows = required > capacities[id];
                let ok = !grows || end <= limit;
                if ok && grows {
                    if last != id {
                        log.push((id, offset));
                    }
                    capacities[id] = required;
                    used = end;
                }
                writeln!(source, "let ok{step} = {owner}.try_reserve_exact({extra});").unwrap();
                writeln!(
                    source,
                    "if ok{step} != {ok} || r.used() != {used}u64 {{ return {}u64; }}",
                    step + 1
                )
                .unwrap();
                for (name, width, value) in OWNERS {
                    let bits = width * u8::BITS as usize;
                    writeln!(source, "if {name}.try_get(0).unwrap_or(0u{bits}) != {value}u{bits} {{ return {}u64; }}", step + 1).unwrap();
                }
            }
            source.push_str("0u64 } }");
            let name = format!("actions-{limit}");
            let module = build(&compiler, &dir, &name, &source)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let mismatch = support::run(&module, &support::Ctx::default()).unwrap();
            assert_eq!(
                mismatch, 0,
                "{name}: first divergent step {mismatch}\n{source}"
            );
        }
    });
}

#[test]
fn stage2_region_seq_limits() {
    // The record test creates one bounded byte buffer per iteration. Raise
    // only its fuel budget. Its total physical storage stays below 256 MiB.
    const RECORD_STRESS_FUEL: u64 = 2_000_000_000;
    with_large_stack(|| {
        let dir = fresh("region-seq-limits");
        let compiler = shared_stage_a();
        for (name, source, expected) in [
            (
                "physical",
                r#"fn main() -> u64 {
    region r(cap = 1073741824) {
        let mut a = r.seq[u16]();
        a.push(23u16);
        if a.try_reserve_exact(536870911) { 0u64 } else {
            a.push(42u16);
            r.used() +% (a.try_get(0).unwrap_or(0u16) :> u64)
        }
    }
}"#,
                27,
            ),
            (
                "many",
                r#"fn main() -> u64 {
    region r(cap = 4096) {
        let mut a = r.seq[u8]();
        for i in 0..4096u64 {
            a.reserve_exact(1);
            a.push(i as% u8);
        }
        r.used() +% (a.try_get(4095).unwrap_or(0u8) :> u64)
    }
}"#,
                4351,
            ),
            (
                "interleaved",
                r#"fn main() -> u64 {
    region r(cap = 64) {
        let mut a = r.seq[u32]();
        a.reserve(4);
        a.push(9u32);
        let mut b = r.seq[u32]();
        b.reserve_exact(4);
        b.push(11u32);
        let v = b.as_slice();
        a.reserve(4);
        r.used() +% (a.try_get(0).unwrap_or(0u32) :> u64) +% (v.try_get(0).unwrap_or(0u32) :> u64)
    }
}"#,
                84,
            ),
            (
                "records",
                r#"fn main() -> u64 {
    region r(cap = 1048577) {
        for i in 0..1048576u64 {
            let mut a = r.seq[u8]();
            a.push(i as% u8);
        }
        let mut b = r.seq[u8]();
        if b.try_reserve_exact(1) { 0u64 } else { r.used() }
    }
}"#,
                1048576,
            ),
            (
                "zoverflow",
                r#"fn main() -> u64 {
    region r(cap = 1) {
        let mut a = r.seq[Unit]();
        a.push(());
        if a.try_reserve_exact(4294967295) { 0u64 } else { r.used() +% a.len() }
    }
}"#,
                1,
            ),
            (
                "rollback",
                r#"fn main() -> u64 {
    region r(cap = 8) {
        let mut a = r.seq[u32]();
        a.push(23u32);
        if a.try_reserve_exact(18446744073709551615u64) { 0u64 } else {
            a.push(42u32);
            r.used() +% (a.try_get(0).unwrap_or(0u32) :> u64)
        }
    }
}"#,
                31,
            ),
        ] {
            let ctx = support::Ctx {
                fuel: (name == "records").then_some(RECORD_STRESS_FUEL),
                ..Default::default()
            };
            let narrow = build(&compiler, &dir, name, source)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(
                support::run(&narrow, &ctx).unwrap(),
                expected,
                "wasm32 {name}"
            );
            // Packed u16 elements occupy one word each in the Wasm buffer.
            // This request exceeds the wasm32 address space without ever
            // committing that memory. A wide heap could satisfy it. Avoid
            // an actual multi-GiB commitment on CI.
            if name == "physical" {
                continue;
            }
            let wide = compiler
                .build_wide(
                    &dir,
                    &["/out/wrap", "/out/wide.wasm"],
                    &dir.join("wide.wasm"),
                )
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(
                support::run(&wide, &ctx).unwrap(),
                expected,
                "memory64 {name}"
            );
        }
    });
}

#[test]
fn stage2_region_seq_rejections() {
    with_large_stack(|| {
        let dir = fresh("region-seq-rejections");
        let compiler = shared_stage_a();
        build(
            &compiler,
            &dir,
            "region-seq-independent",
            "fn mark[r: Region]() -> u64 { let m = r.checkpoint(); r.commit(sink m); 0u64 } fn main() -> u64 { region a { let w = a.seq[u32](); region b { mark[b: Region]() } } }",
        )
        .expect("a checkpoint on a distinct region must remain legal");
        for (name, source) in [
            (
                "region-seq-read-callback",
                "fn main() -> u64 { region a { let m = a.checkpoint(); a.commit(sink m); let w = a.seq[u32](); let f = || {w.len()}; f() } }",
            ),
            (
                "region-seq-read-alias",
                "fn main() -> u64 { region a { let m = a.checkpoint(); a.commit(sink m); let w = a.seq[u32](); let f = || {a.used()}; let g = f; g() } }",
            ),
            (
                "region-seq-deferred",
                "fn main() -> u64 { region a { let w = a.seq[u32](); let f = || {let m = a.checkpoint(); a.commit(sink m); 0u64 }; 0u64 } }",
            ),
            (
                "region-seq-branded-closure",
                "fn main() -> u64 { region a { let w = a.seq[u32](); let f: fn() -> u64 eff [a: Region] = || { w.len() }; f() } }",
            ),
            (
                "region-seq-unrelated-callback",
                "fn main() -> u64 { region a { let cb = || { let m = a.checkpoint(); a.commit(sink m); 0u64 }; region b { let w = b.seq[u32](); (if true { cb } else { cb })() } } }",
            ),
            (
                "region-seq-temporary-after-checkpoint",
                "fn mark[r: Region]() -> u64 { let m = r.checkpoint(); r.commit(sink m); 0u64 } fn main() -> u64 { region a { let pair = (mark[a: Region](), a.seq[u32]()); 0u64 } }",
            ),
            (
                "region-seq-pruned-helper",
                "fn read[r: Region](in w: RegionSeq[r, u32]) -> u64 { w.len() } fn unused() -> u64 { region a { let w = a.seq[u32](); read[a: Region](in w) } } fn main() -> u64 { 0u64 }",
            ),
            (
                "region-seq-annotation",
                "fn main() -> u64 { region a { let mut w: RegionSeq[a,u64] = a.seq[u64](); w.push(2u64); w.len() } }",
            ),
            (
                "region-seq-shadow",
                "fn mark[r: Region]() -> u64 { let m = r.checkpoint(); r.commit(sink m); 0u64 } fn main() -> u64 { region a { let w = a.seq[u32](); region a { mark[a: Region]() } } }",
            ),
            (
                "region-seq-drop",
                "fn main() -> u64 { region a { let w = a.seq[u32](); let _ = w; let m = a.checkpoint(); a.commit(sink m); 1u64 } }",
            ),
            (
                "region-seq-movedrop",
                "fn main() -> u64 { region a { let w = a.seq[u32](); let moved = w; let _ = moved; let m = a.checkpoint(); a.commit(sink m); 1u64 } }",
            ),
            (
                "region-seq-mark2",
                "fn main() -> u64 { region a { let m = a.checkpoint(); let n = m; a.commit(sink n); let w = a.seq[u32](); w.len() } }",
            ),
            (
                "region-seq-cbread2",
                "fn main() -> u64 { region a { let f = || { a.used() }; let m = a.checkpoint(); a.commit(sink m); let w = a.seq[u32](); f() } }",
            ),
        ] {
            build(&compiler, &dir, name, source).unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        for (name, source, code) in [
            (
                "region-seq-discardagg",
                "fn main() -> u64 { let f = region a { let both = (a.seq[u32](),0u64); || {let _ = both; 1u64} }; f() }",
                "E0791",
            ),
            (
                "region-seq-discardnested",
                "fn main() -> u64 { let f = region a { let w = a.seq[u32](); || { let f = || {let _ = w; 1u64}; f() } }; f() }",
                "E0791",
            ),
            (
                "region-seq-escapebox",
                "fn main() -> u64 { let f = region a { let w = a.seq[u32](); Box::new(w) }; 1u64 }",
                "E0791",
            ),
            (
                "region-seq-annheap",
                "fn main() -> u64 { region a { let w:ChunkSeq[u32] = a.seq[u32](); w.len() } }",
                "E0403",
            ),
            (
                "region-seq-crossseq",
                "fn main() -> u64 { region a { region b { let w:RegionSeq[a,u32] = b.seq[u32](); w.len() } } }",
                "E0792",
            ),
            (
                "region-seq-badlate",
                "fn update[r: Region](inout w: RegionSeq[r, u32]) { w.push(1u32); } fn main() -> u64 { region a { region b { let mut w = a.seq[u32](); update[b:Region](inout w); w.len() } } }",
                "E0792",
            ),
            (
                "region-seq-annotationwidth",
                "fn main() -> u64 { region a { let mut w: RegionSeq[a,u32] = a.seq[u64](); w.push(2u32); w.len() } }",
                "E0403",
            ),
            (
                "region-seq-alignment",
                "fn main() -> u64 { region a { let w = a.seq[VVec[Sve2, u8]](); w.len() } }",
                "E0798",
            ),
            (
                "region-seq-invoked",
                "fn main() -> u64 { region a { let w = a.seq[u32](); let f = || {let m = a.checkpoint(); a.commit(sink m); 0u64 }; f() } }",
                "E0796",
            ),
            (
                "region-seq-checkpoint-alias",
                "fn main() -> u64 { region a { let cb = || { let m = a.checkpoint(); a.commit(sink m); 0u64 }; let w = a.seq[u32](); let alias = cb; alias() } }",
                "E0796",
            ),
            (
                "region-seq-dyn-box-generic",
                "trait Shape { fn area(in self) -> u64; } struct Wrap[T: mod affine] { x:T } impl[T: mod affine] Shape for Wrap[T] { fn area(in self) -> u64 {1u64} } fn main() -> u64 { region a { let w = a.seq[u32](); let b: Box[dyn Shape] = Box::new[dyn Shape](Wrap { x:w }); b.area() } }",
                "E0791",
            ),
            (
                "region-seq-dyn-argument",
                "trait Shape { fn area(in self) -> u64; } fn use_it(in obj:dyn Shape) -> u64 { obj.area() } fn main() -> u64 { region a { let w = a.seq[u32](); use_it(in w) } }",
                "E0791",
            ),
            (
                "region-seq-function-erasure",
                "fn main() -> u64 { region a { let w = a.seq[u32](); let f: fn() -> u64 = || { w.len() }; f() } }",
                "E0791",
            ),
            (
                "region-seq-argument-erasure",
                "fn read(in f:fn() -> u64) -> u64 { f() } fn main() -> u64 { region a { let w = a.seq[u32](); let f = || { w.len() }; read(in f) } }",
                "E0791",
            ),
            (
                "region-seq-closure-row",
                "fn main() -> u64 { region a { let w = a.seq[u32](); let f = || -> u64 eff [] { w.len() }; f() } }",
                "E0791",
            ),
            (
                "region-seq-nested-capture",
                "fn main() -> u64 { let g = region a {let w = a.seq[u32](); let cb = || { w.len() }; || { let _ = cb; 0u64 } }; g() }",
                "E0791",
            ),
            (
                "region-seq-closure-call",
                "fn main() -> u64 { region a { let cb = || { let m = a.checkpoint(); a.commit(sink m); 0u64 }; let w = a.seq[u32](); (|| { let m = a.checkpoint(); a.commit(sink m); 0u64 })() } }",
                "E0796",
            ),
            (
                "region-seq-conditional-call",
                "fn main() -> u64 { region a { let cb = || { let m = a.checkpoint(); a.commit(sink m); 0u64 }; let w = a.seq[u32](); (if true { cb } else { cb })() } }",
                "E0796",
            ),
            (
                "region-seq-field-call",
                "struct Hold[T] { cb:T } fn main() -> u64 { region a { let cb = || { let m = a.checkpoint(); a.commit(sink m); 0u64 }; let w = a.seq[u32](); let h = Hold {cb:cb}; (h.cb)() } }",
                "E0796",
            ),
            (
                "region-seq-conditional-construction",
                "fn main() -> u64 { region a { let cb = || { let z = a.seq[u32](); z.len() }; let m = a.checkpoint(); let z = (if true { cb } else { cb })(); a.commit(sink m); z } }",
                "E0796",
            ),
            (
                "region-seq-branded-call",
                "fn main() -> u64 { region a { let cb: fn() -> u64 eff [a: Region] = || { let m = a.checkpoint(); a.commit(sink m); 0u64 }; let w = a.seq[u32](); cb() } }",
                "E0796",
            ),
            (
                "region-seq-shadow-call",
                "fn cb() -> u64 { 0u64 } fn main() -> u64 { region a { let cb = || { let m = a.checkpoint(); a.commit(sink m); 0u64 }; let w = a.seq[u32](); cb() } }",
                "E0796",
            ),
            (
                "region-seq-forwarded-call",
                "fn call[r: Region](in f:fn() -> u64 eff [r:Region]) -> u64 { f() } fn main() -> u64 { region a { let cb = || { let m = a.checkpoint(); a.commit(sink m); 0u64 }; let w = a.seq[u32](); call[a:Region](in cb) } }",
                "E0796",
            ),
            (
                "region-seq-temporary-before-checkpoint",
                "fn mark[r: Region]() -> u64 { let m = r.checkpoint(); r.commit(sink m); 0u64 } fn main() -> u64 { region a { let pair = (a.seq[u32](), mark[a: Region]()); 0u64 } }",
                "E0796",
            ),
            (
                "region-seq-tuple",
                "fn main() -> u64 { region a { let both = (a.seq[u32](),0u64); let m = a.checkpoint(); a.commit(sink m); 1u64 } }",
                "E0796",
            ),
            (
                "region-seq-tuplehelper",
                "fn mark[r: Region]() -> u64 { let m = r.checkpoint(); r.commit(sink m); 0u64 } fn main() -> u64 { region a { let both = (a.seq[u32](),0u64); mark[a: Region]() } }",
                "E0796",
            ),
            (
                "region-seq-caller",
                "fn mark[r: Region]() -> u64 { let m = r.checkpoint(); r.commit(sink m); 0u64 } fn main() -> u64 { region a { let w = a.seq[u32](); let f = || mark[a: Region](); f() } }",
                "E0796",
            ),
            (
                "region-seq-movemark",
                "fn main() -> u64 { region a { let w = a.seq[u32](); let moved = w; let m = a.checkpoint(); a.commit(sink m); moved.len() } }",
                "E0796",
            ),
            (
                "region-seq-callback",
                "fn main() -> u64 { region a { let f = || { let m = a.checkpoint(); a.commit(sink m); 1u64 }; let w = a.seq[u32](); f() } }",
                "E0796",
            ),
            (
                "region-seq-callback2",
                "fn main() -> u64 { region a { let f = || { let w = a.seq[u32](); w.len() }; let m = a.checkpoint(); let result = f(); a.commit(sink m); result } }",
                "E0796",
            ),
            (
                "region-seq-mark1",
                "fn main() -> u64 { region a { let m = a.checkpoint(); let n = m; let w = a.seq[u32](); a.commit(sink n); w.len() } }",
                "E0796",
            ),
            (
                "region-seq-pruned-conflict",
                "fn mark[r: Region](in w: RegionSeq[r, u32]) -> u64 { let m = r.checkpoint(); r.commit(sink m); w.len() } fn main() -> u64 { 0u64 }",
                "E0796",
            ),
            (
                "region-seq-param2",
                "fn mark[r: Region](in w: RegionSeq[r, u32]) -> u64 { let m = r.checkpoint(); r.commit(sink m); w.len() } fn main() -> u64 { region a { mark[a: Region](in a.seq[u32]()) } }",
                "E0796",
            ),
            (
                "region-seq-badarith",
                "fn main() -> u64 { region r { let mut w = r.seq[u32](); w.reserve_exact(true); w.len() } }",
                "E0200",
            ),
            (
                "region-seq-nogenerics",
                "fn main() -> u64 { region r { let w = r.seq(); w.len() } }",
                "E0790",
            ),
            (
                "region-seq-unknown",
                "fn main() -> u64 { region r { let mut w = r.seq[u32](); w.resize(8, 4u32); w.len() } }",
                "E0790",
            ),
            (
                "region-seq-wrong",
                "fn main() -> u64 { region r { let mut w = r.seq[u32](); let mut q = r.seq[u64](); q.push(6u64); w.extend(in q.as_slice()); w.len() } }",
                "E0403",
            ),
            (
                "region-seq-viewhelper",
                "fn update[r: Region](inout w: RegionSeq[r, u32]) { w.push(1u32); } fn main() -> u64 { region r { let mut w = r.seq[u32](); let view = w.as_slice(); update[r: Region](inout w); view.len() } }",
                "E1531",
            ),
            (
                "region-seq-viewmove",
                "fn main() -> u64 { region r { let mut w = r.seq[u32](); let view = w.as_slice(); let moved = w; view.len() } }",
                "E1531",
            ),
            (
                "region-seq-badtype",
                "fn main() -> u64 { region r { let mut w = r.seq[u32](); w.push(true); w.len() } }",
                "E0200",
            ),
            (
                "region-seq-badwidth",
                "fn main() -> u64 { region r { let mut w = r.seq[u32](); w.push(1u64); w.len() } }",
                "E0200",
            ),
            (
                "region-seq-asheap",
                "fn store(inout w: ChunkSeq[u32]) { w.push(42u32); } fn main() -> u64 { region r { let mut w = r.seq[u32](); store(inout w); w.len() } }",
                "E0403",
            ),
            (
                "region-seq-longer",
                "fn main() -> u64 { region r { region a { let mut w = r.seq[RegionRef[a, u64]](); w.push(a.ref(42u64)); w.len() } } }",
                "E0403",
            ),
            (
                "region-seq-bound",
                "fn main() -> u64 { region r { let mut w = r.seq[u32](); let s = w.as_slice(); w.push(1u32); s.len() } }",
                "E1531",
            ),
            (
                "region-seq-frozen",
                "fn main() -> u64 { region r { let w = r.seq[u32](); w.push(42u32); w.len() } }",
                "E0313",
            ),
            (
                "region-seq-mutborrow",
                "fn bad[r: Region](in w: RegionSeq[r, u32]) { w.push(1u32); } fn main() -> u64 { region r { let w = r.seq[u32](); bad[r: Region](in w); w.len() } }",
                "E0307",
            ),
            (
                "region-seq-callee",
                "fn mark[r: Region]() -> u64 { let m = r.checkpoint(); r.commit(sink m); 0u64 } fn main() -> u64 { region a { let w = a.seq[u32](); mark[a: Region]() } }",
                "E0796",
            ),
            (
                "region-seq-callee2",
                "fn alloc[r: Region]() -> u64 { let w = r.seq[u32](); w.len() } fn main() -> u64 { region a { let m = a.checkpoint(); let n = alloc[a: Region](); a.commit(sink m); n } }",
                "E0796",
            ),
            (
                "region-seq-recur",
                "fn mark[r: Region]() -> u64 { let m = r.checkpoint(); r.commit(sink m); 0u64 } fn recurse[r: Region](x:bool) -> u64 { if x { recurse[r: Region](false) } else { mark[r: Region]() } }
fn main() -> u64 { region a { let w = a.seq[u32](); recurse[a: Region](true) } }",
                "E0796",
            ),
            (
                "region-seq-copy",
                "fn main() -> u64 { region r { let w = r.seq[ChunkSeq[u32]](); w.len() } }",
                "E0793",
            ),
            (
                "region-seq-ret",
                "fn main() -> u64 { let w = region r { r.seq[u32]() }; w.len() }",
                "E0791",
            ),
            (
                "region-seq-capture",
                "fn main() -> u64 { let f = region r { let w = r.seq[u32](); || w.len() }; f() }",
                "E0791",
            ),
            (
                "region-seq-discard",
                "fn main() -> u64 { let f = region r { let w = r.seq[u32](); || { let _ = w; 0u64 } }; f() }",
                "E0791",
            ),
            (
                "region-seq-move",
                "fn main() -> u64 { region r { let w = r.seq[u32](); let x = w; w.len() } }",
                "E0303",
            ),
            (
                "region-seq-before",
                "fn main() -> u64 { region r { let w = r.seq[u32](); let m = r.checkpoint(); r.rewind(sink m); w.len() } }",
                "E0796",
            ),
            (
                "region-seq-after",
                "fn main() -> u64 { region r { let m = r.checkpoint(); let w = r.seq[u32](); r.commit(sink m); w.len() } }",
                "E0796",
            ),
            (
                "region-seq-self",
                "fn main() -> u64 { region r { let mut w = r.seq[u32](); w.extend_from_slice(in w.as_slice()); w.len() } }",
                "E0301",
            ),
        ] {
            let error =
                build(&compiler, &dir, name, source).expect_err("invalid region sequence accepted");
            assert!(error.contains(code), "{name} expected {code}, got {error}");
        }
    });
}

#[test]
fn stage2_dereferences_region_boxes() {
    with_large_stack(|| {
        let dir = fresh("region-deref");
        let compiler = shared_stage_a();
        let source = r#"
fn read(b: RegionBox[r, u64]) -> u64 eff [r: Region] { *b }
fn main() -> u64 {
    region r(cap = 8) {
        let outer = r.box(0u64);
        r.set(outer, 20u64);
        if r.used() == 8 {
            region r(cap = 8) {
                let inner = r.box(22u64);
                *outer +% read(in inner)
            }
        } else { 0 }
    }
}"#;
        let component = build(&compiler, &dir, "region-deref-shadowing", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let aggregate = r#"
copy struct Pair { left: u64, right: u64 }
fn main() -> u64 {
    region r(cap = 16) {
        let mut source = Pair { left: 20, right: 22 };
        let boxed = r.box(source);
        source.left = 0;
        let mut copied = *boxed;
        copied.right = 0;
        let kept = *boxed;
        kept.left +% kept.right
    }
}"#;
        let component = build(&compiler, &dir, "region-deref-copy", aggregate).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        // Like the Rust front end, Stage 2 refuses an empty region.
        let zero = build(
            &compiler,
            &dir,
            "zero-capacity-region",
            "fn main() -> u64 { region r(cap = 0) { r.used() } }",
        )
        .unwrap_err();
        assert!(zero.contains(REGION_CAPACITY_REFUSAL), "{zero}");
        let wrong = build(
            &compiler,
            &dir,
            "region-set-type",
            "fn main() -> i64 { region r { let b = r.box(1); r.set(b, true); *b } }",
        )
        .unwrap_err();
        assert!(
            wrong.contains("E0200: region set expects i64, found bool"),
            "{wrong}"
        );
        let overflow = build(
            &compiler,
            &dir,
            "region-capacity",
            "fn main() -> u64 { region r(cap = 7) { let boxed = r.box(42u64); *boxed } }",
        )
        .unwrap();
        assert!(support::run(&overflow, &support::Ctx::default()).is_err());
        let error = build(
            &compiler,
            &dir,
            "non-box-dereference",
            "fn main() -> u64 { *42 }",
        )
        .unwrap_err();
        assert!(error.contains("E0798"), "{error}");
    });
}

#[test]
fn stage2_preserves_region_runtime_across_reclamation_and_copy_reads() {
    with_large_stack(|| {
        let dir = fresh("region-runtime");
        let compiler = shared_stage_a();
        // The same sources and results are mandatory in tests/regions_backends.rs.
        let source = |name: &str| {
            std::fs::read_to_string(repo().join("tests/regions").join(format!("{name}.ves")))
                .unwrap()
        };
        for name in [
            "slots",
            "cycle",
            "storage",
            "unique",
            "partial",
            "first",
            "nested",
            "captured",
            "generic_copy",
            "explicit",
            "growth",
            "consumed",
            "nested_take",
            "sequence_rewind",
            "reuse",
            "wide",
            "churn",
            "weighted",
            "repeated",
            "balanced",
            "identity",
            "subslice",
        ] {
            let component = build(&compiler, &dir, name, &source(name)).unwrap();
            assert_eq!(
                support::run(&component, &support::Ctx::default()).unwrap(),
                42,
                "{name}"
            );
        }
        for (name, reason) in [
            (
                "reject_capture",
                "region argument 'a' would be captured by 'read'",
            ),
            (
                "reject_repeated",
                "region 'a' is passed for two region parameters of 'read'",
            ),
        ] {
            let error = build(&compiler, &dir, name, &source(name)).unwrap_err();
            assert!(error.contains(&format!("E0799: {reason}")), "{error}");
        }
        // Also exercised by rewind_proof_includes_aggregates_aliases_and_side_effects.
        for (name, code) in [
            ("reject_publication", "E0796"),
            ("reject_growth", "E0796"),
            ("reject_state", "E0796"),
            ("reject_brand", "E0792"),
            ("reject_effect_brand", "E0791"),
            ("reject_live", "E0795"),
        ] {
            let error = build(&compiler, &dir, name, &source(name)).unwrap_err();
            assert!(error.contains(code), "{name}: {error}");
        }
        let generic = source("reject_tuple_generic");
        let error = build(&compiler, &dir, "reject_tuple_generic", &generic).unwrap_err();
        assert_eq!(error.matches("E0796:").count(), 1, "{error}");
        for text in ["r.get(b)", "r.rewind(sink m)"] {
            let at = generic.find(text).unwrap();
            let end = at + text.len();
            assert!(error.contains(&format!("(bytes {at}..{end})")), "{error}");
        }
        let cases = std::fs::read_to_string(repo().join("tests/regions/rewind_cases.txt")).unwrap();
        for body in cases.lines() {
            let program = format!(
                "fn main() -> i64 {{ region r {{ let keep = r.box(1); let outer = r.box(keep); let m = r.checkpoint(); {body} }} }}"
            );
            let error = build(&compiler, &dir, "rewind-escape", &program).unwrap_err();
            assert!(error.contains("E0796:"), "{program}: {error}");
        }
        for name in ["stale_key", "stale_capture", "stale_growth", "loop_bound"] {
            let component = build(&compiler, &dir, name, &source(name)).unwrap();
            let fault = support::run(&component, &support::Ctx::default()).unwrap_err();
            assert!(fault.contains("unreachable"), "{name}: {fault}");
        }
        let malformed = build(
            &compiler,
            &dir,
            "bad-key",
            "fn read[r: Region](key: NodeId[r, u64]) -> u64 { 1u64 } fn main() -> u64 { 2u64 }",
        )
        .unwrap_err();
        assert!(
            malformed.contains("E0797: NodeId expects 1 type arguments, found 2"),
            "{malformed}"
        );
        for (name, source) in [
            // Returning a scalar reclaims the callee's heap. Its recycled
            // slots must be unlinked before the next table reuses the bytes.
            (
                "region-scalar-reclamation",
                r#"
fn shared() -> u64 {
    region r(48) {
        let a = r.slots(20u64, 0u64);
        r.get(a)
    }
}

fn main() -> u64 {
    let subtotal = shared();
    region r(48) {
        let b = r.slice(22u64, 0u64);
        subtotal +% r.get(b)
    }
}
"#,
            ),
            (
                "region-tail-reclamation",
                r#"
fn finish(value: u64) -> u64 {
    let storage: [u64; 64] = [value; 64];
    let extra = region scratch(cap = 8) { let b = scratch.box(2u64); *b };
    for item in storage { if item != value { return 0; } }
    storage[63] +% extra
}
fn forward() -> u64 {
    let value = region temporary(cap = 8) { let b = temporary.box(40u64); *b };
    finish(value)
}
fn main() -> u64 { forward() }
"#,
            ),
            (
                "region-copy-function",
                r#"
copy struct Callbacks { f: copy fn() -> u64 }
fn value() -> u64 { 21 }
fn main() -> u64 {
    region r(cap = 16) {
        let callback: copy fn() -> u64 = value;
        let boxed = r.box(callback);
        let direct = *boxed;
        let callbacks: Callbacks = Callbacks { f: callback };
        let record = r.box(callbacks);
        let payload = *record;
        let indirect = payload.f;
        direct() +% indirect()
    }
}
"#,
            ),
            (
                "custom-region-effect",
                r#"
effect Region { fn used() -> u64; }
fn main() -> u64 {
    handle r: Region in { r.used() } with {
        used(k) => k(42u64),
    }
}
"#,
            ),
        ] {
            let component = build(&compiler, &dir, name, source).unwrap();
            assert_eq!(
                support::run(&component, &support::Ctx::default()).unwrap(),
                42,
                "{name}"
            );
        }

        let consuming = r#"
linear struct Token { value: u64 }
fn main() -> u64 {
    region r(cap = 16) {
        let mark = r.checkpoint();
        let token = Token { value: 42 };
        let boxed = r.box(sink token);
        let Token { value } = r.take(sink boxed);
        r.commit(sink mark);
        value
    }
}
"#;
        for (label, marker) in [
            ("region-box-missing-sink", "sink token"),
            ("region-take-missing-sink", "sink boxed"),
            ("region-commit-missing-sink", "sink mark"),
        ] {
            let invalid = consuming.replace(marker, marker.strip_prefix("sink ").unwrap());
            let error = build(&compiler, &dir, label, &invalid).unwrap_err();
            assert!(
                error.contains("E0314 move from a non-copy place needs sink"),
                "{error}"
            );
        }
        let component = build(&compiler, &dir, "region-consume", consuming).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
    });
}

#[test]
fn stage2_resolves_named_array_type_lengths() {
    with_large_stack(|| {
        let dir = fresh("symbolic-array-lengths");
        let compiler = shared_stage_a();
        let source = r#"
use self::dimensions::WIDTH;
enum Size: u64 { Rows = 1 }
fn read(in values: [[u64; WIDTH]; Size::Rows]) -> u64 {
    let (row,) = values;
    let (a, b) = row;
    a +% b
}
fn main() -> u64 {
    let row: [u64; self::dimensions::WIDTH] = [20, 22];
    read((row,))
}"#;
        let package = dir.join("wrap");
        write_probe(&package, &manifest("symbolic-array-lengths"), source);
        std::fs::write(
            package.join("src/dimensions.ves"),
            "pub const WIDTH: u64 = 1 + 1;",
        )
        .unwrap();
        let component = build_compiler_package_probe(&compiler, &dir).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let arithmetic = r#"
const WIDTH: u64 = (1u64 <<% 65) +| 0;
const TAG: u8 = 255u8 << 1;
const CEILING: u8 = 64u8 *| 4;
const COMPLEMENT: u8 = ~0u8;
const FLOOR: i8 = -120i8 -| 30;
const PRODUCT: i8 = -80i8 *| 2;
const SIGN: i8 = -4i8 >>% -7i8;
fn main() -> u64 {
    let pair: [u64; WIDTH] = [1, 42];
    match (254u8, 255u8, 255u8, -128i8, -128i8, -2i8) {
        (TAG, CEILING, COMPLEMENT, FLOOR, PRODUCT, SIGN) => pair[1],
        _ => 0
    }
}"#;
        let component = build(&compiler, &dir, "typed-integer-folds", arithmetic).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let shift_count = r#"
const WIDTH: u32 = b'\x02' :> u32;
const TAG: u8 = 1 <<% (255 +| 2);
const NARROW: u8 = 1 <<% (255u8 +| 2);
const NEGATIVE: u8 = 1 <<% -7i16;
const BY_NAME: u8 = 1 <<% COUNT;
const COUNT: u8 = 1;
fn dynamic() -> u8 { 1 <<% (255 +| 2) }
fn main() -> u64 {
    let items: [u64; WIDTH] = [0, 42];
    match (2u8, 128u8, 2u8, 2u8, dynamic()) {
        (TAG, NARROW, NEGATIVE, BY_NAME, TAG) => items[1],
        _ => 0
    }
}"#;
        let component = build(&compiler, &dir, "constant-shift-counts", shift_count).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        for (label, source) in [
            (
                "unknown-length",
                "fn main() -> u64 { let a: [u64; MISSING] = []; 42 }",
            ),
            (
                "noninteger-length",
                "const BAD: bool = true; fn main() -> u64 { let a: [u64; BAD] = []; 42 }",
            ),
            (
                "nested-length-limit",
                "const LONG: u64 = 40000; fn main() -> u64 { let a: [[u8; LONG]; 2] = []; 42 }",
            ),
        ] {
            let error = build(&compiler, &dir, label, source).unwrap_err();
            assert!(error.contains("E0221"), "{label}: {error}");
        }
    });
}

#[test]
fn stage2_executes_wide_integer_surface_operators() {
    with_large_stack(|| {
        let dir = fresh("wide-integer-operators");
        let compiler = shared_stage_a();
        let source = r#"
fn unsigned(a: u128, b: u128) -> (u128, u128, u128) { (a +| b, a -| b, a *| b) }
fn signed(a: i128, b: i128) -> (i128, i128, i128) { (a +| b, a -| b, a *| b) }
fn left(a: u128, amount: i16) -> u128 { a <<% amount }
fn right(a: i128, amount: u128) -> i128 { a >>% amount }
fn narrow(a: u8, amount: u128) -> u8 { a <<% amount }
fn checked(a: u8, amount: i128) -> u8 eff [Fail[ArithOverflow]] { a >> amount }
fn main() -> u64 {
    let umax = 340282366920938463463374607431768211455u128;
    let imax = 170141183460469231731687303715884105727i128;
    let imin = -170141183460469231731687303715884105728i128;
    let count = 18446744073709551617u128;
    let (ua, _, um) = unsigned(umax, 2);
    let (_, us, _) = unsigned(1, umax);
    let (ia, _, _) = signed(imax, 2);
    let (_, is_, im) = signed(imin, 2);
    let (_, _, forward) = signed(imin, -1);
    let (_, _, reverse) = signed(-1, imin);
    let (_, _, normal) = signed(-3, 14);
    let rejected = handle Fail[ArithOverflow] in { checked(42, imin) } with {
        return _value => false,
        raise(_error, _resume) => true,
    };
    if ua == umax && um == umax && us == 0 && ia == imax && is_ == imin && im == imin
        && forward == imax && reverse == imax && normal == -42 && left(21, -127i16) == 42
        && right(-84, count) == -42 && narrow(21, count) == 42u8 && rejected
    { 42 } else { 0 }
}"#;
        let component = build(&compiler, &dir, "wide-integer-operators", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
    });
}

#[test]
fn stage2_matches_inclusive_integer_ranges() {
    with_large_stack(|| {
        let dir = fresh("range-patterns");
        let compiler = shared_stage_a();
        let source = r#"
const LOW: i64 = -4;
const HIGH: i64 = 1 + 2;
fn nested(x: Option[i64]) -> u64 {
    match x { Option::Some(LOW..=HIGH) => 10, _ => 0 }
}
fn digit(x: u8) -> u64 {
    match x { b'0'..=b'9' => 20, _ => 0 }
}
fn wide(x: u128) -> u64 {
    match x { 18446744073709551616u128..=340282366920938463463374607431768211455u128 => 2, _ => 0 }
}
fn main() -> u64 {
    nested(Option::Some(-4)) +% nested(Option::Some(3)) +%
    nested(Option::Some(4)) +% digit(b'9') +% wide(18446744073709551616u128)
}"#;
        let component = build(&compiler, &dir, "inclusive-ranges", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        for (stem, source) in [
            (
                "reverse-range",
                "fn main() -> u64 { match 4 { 20..=10 => 1, _ => 0 } }",
            ),
            (
                "overflowing-range",
                "fn main() -> u64 { match b'a' { 0..=256 => 1, _ => 0 } }",
            ),
            (
                "wrong-range-type",
                "fn main() -> u64 { match b'a' { 0u64..=10 => 1, _ => 0 } }",
            ),
        ] {
            let error = build(&compiler, &dir, stem, source).unwrap_err();
            assert!(error.contains("E0211"), "{stem}: {error}");
        }
        for (stem, source) in [
            (
                "refutable-range-binding",
                "fn main() -> u64 { let (0..=9, a) = (3, 42u64); a }",
            ),
            (
                "refutable-handler-return",
                "effect Choose { fn pick() -> u64; }
                 fn main() -> u64 {
                     handle c: Choose in { (3, c.pick()) } with {
                         return (0..=9, answer) => answer,
                         pick(k) => k(42u64),
                     }
                 }",
            ),
            (
                "refutable-handler-operation",
                "effect Choose { fn pick(x: Option[u64]) -> u64; }
                 fn main() -> u64 {
                     handle c: Choose in { c.pick(Option::Some(3u64)) } with {
                         return answer => answer,
                         pick(Option::Some(0..=9), k) => k(42u64),
                     }
                 }",
            ),
        ] {
            let error = build(&compiler, &dir, stem, source).unwrap_err();
            assert!(error.contains("E0210"), "{stem}: {error}");
        }
    });
}

#[test]
fn stage2_calls_an_indexed_callable() {
    with_large_stack(|| {
        let dir = fresh("indexed-callable");
        let compiler = shared_stage_a();
        let source = r#"
const SELECT: u64 = 1;
fn main() -> u64 {
    let callbacks: [fn(u64) -> u64; 2] = [|n| n, |n| n +% 1];
    callbacks[(SELECT)](41)
}
"#;
        let component = build(&compiler, &dir, "call-by-constant-index", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        for (name, invalid) in [
            ("wrong-result", source.replace("n +% 1", "true")),
            ("wrong-return", source.replace("n +% 1", "{ return true; }")),
            ("wrong-argument", source.replace("](41)", "](true)")),
            ("wrong-arity", source.replace("](41)", "]()")),
        ] {
            let error = build(&compiler, &dir, name, &invalid).unwrap_err();
            assert!(error.contains("E0200"), "{name}: {error}");
        }
        let tuples = r#"
fn main() -> u64 {
    let result: [fn() -> (u64, u64); 2] = [|| (1, 2), || { return (3, 4); }];
    let sum: [fn((u64, u64)) -> u64; 1] = [|pair: (u64, u64)| { let (a, b) = pair; a +% b }];
    let (x, y) = result[0]();
    let (z, w) = result[1]();
    x +% y +% z +% w +% sum[0]((2, 30))
}
"#;
        let component = build(&compiler, &dir, "contextual-tuple-literals", tuples).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let invalid = tuples.replace("(2, 30)", "(2, true)");
        let error = build(&compiler, &dir, "wrong-tuple-element", &invalid).unwrap_err();
        assert!(error.contains("E0200"), "{error}");
    });
}

#[test]
fn stage2_folds_constant_dependencies_across_modules() {
    with_large_stack(|| {
        let dir = fresh("constant-dependencies");
        let compiler = shared_stage_a();
        let package = dir.join("wrap");
        write_probe(
            &package,
            &manifest("constant-dependencies"),
            r#"
use self::numbers as numbers;
const RESULT: u64 = numbers::BITS + 6;
const WIDTH: u64 = numbers::N;
const ENABLED: bool = !numbers::DISABLED && true;
const LOW: i8 = numbers::START - 2;
const WRAPPED: i8 = 127 +% 1;
const SIGN: i8 = WRAPPED >> 2;
const MASK: i8 = ~SIGN;
fn main() -> u64 {
    let pair: [u64; WIDTH] = [20, 22];
    let (a, b) = pair;
    let signed: (i8, i8, i8) = (-6, -128, 31);
    match (a +% b, true, signed, 2u64) {
        (RESULT, ENABLED, (LOW, WRAPPED, MASK), WIDTH) => RESULT,
        _ => 0
    }
}
"#,
        );
        std::fs::write(
            package.join("src/numbers.ves"),
            "use self::raw::VALUE as seed;
pub const BITS: u64 = (seed << 5) | 4;
pub const N: u64 = {
    let width: u64 = seed;
    let width: u64 = width +% 1;
    width
};
pub const DISABLED: bool = false;
pub const START: i8 = 0 - 4;",
        )
        .unwrap();
        std::fs::write(
            package.join("src/raw.ves"),
            "pub const VALUE: u64 = INPUT; const INPUT: u64 = 1;",
        )
        .unwrap();
        let component = build_compiler_package_probe(&compiler, &dir).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        let imported = r#"
use @vesper-test/vsys-handles::{Ty};
use @vesper-test/vsys-handles::codes::{TyCode};
fn main() -> u64 {
    let ty = Ty { code: 5 };
    if ty.code == TyCode::I128 && ty.code == @vesper-test/vsys-handles::codes::TyCode::I128 {
        42
    } else { 0 }
}"#;
        let (manifest, _) = support::packages::compiler_package_probe(
            "imported-value-enum",
            "@vesper-test/vsys-handles",
            "tests/fixtures/vsys_handles",
            "",
        );
        write_probe(&package, &manifest, imported);
        let component = build_compiler_package_probe(&compiler, &dir).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        use std::fmt::Write;
        let mut chain = String::new();
        let length = 1024;
        for i in 0..length {
            writeln!(chain, "const C{i}: u64 = C{};", i + 1).unwrap();
        }
        writeln!(chain, "const C{length}: u64 = 42;").unwrap();
        chain.push_str("fn main() -> u64 { match 42 { C0 => C0, _ => 0 } }");
        let component = build(&compiler, &dir, "constant-chain", &chain).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let untyped = build(
            &compiler,
            &dir,
            "untyped-enum-sugar",
            r#"sugar twice: expr {
    rule (twice $n:ident $b:block) => { { $b; wrapping_add($n, $n) } }
}
enum Flags: _ { A = 1, B = Flags::A | 2, C }
fn main() -> u64 {
    let x: u64 = 21;
    match 4u64 { Flags::C => twice x {}, _ => 0 }
}
"#,
        )
        .unwrap();
        assert_eq!(
            support::run(&untyped, &support::Ctx::default()).unwrap(),
            42
        );
        let wrapped = build(
            &compiler,
            &dir,
            "narrow-value-enum-wrap",
            "enum Opcode: u8 { Wrapped = 255 +% 1, Next }
             fn main() -> u64 {
                 if Opcode::Next == 1 {
                     match 0u8 { Opcode::Wrapped => 42, _ => 0 }
                 } else { 0 }
             }",
        )
        .unwrap();
        assert_eq!(
            support::run(&wrapped, &support::Ctx::default()).unwrap(),
            42
        );
        for (label, source) in [
            (
                "fixed-byte-literal",
                "const X: u32 = b'a'; fn main() -> u32 { X }",
            ),
            (
                "fixed-character-literal",
                "const X: u8 = { 'a' }; fn main() -> u8 { X }",
            ),
        ] {
            let error = build(&compiler, &dir, label, source).unwrap_err();
            assert!(error.contains("E0200"), "{label}: {error}");
        }
    });
}
#[test]
fn stage2_validates_constant_initializers() {
    with_large_stack(|| {
        let dir = fresh("constant-initializers");
        let compiler = shared_stage_a();
        let aggregate = r#"
copy struct Answer { words: (u64, u64) }
const PART: u64 = { let n: u64 = 20; n };
const VALUE: Answer = Answer { words: (PART, 22) };
fn main() -> u64 {
    let (a, b) = VALUE.words;
    a +% b
}
"#;
        let component = build(&compiler, &dir, "constant-aggregate", aggregate).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let runtime_call = r#"
fn ordinary() -> u64 { 42 }
const VALUE: u64 = ordinary();
fn main() -> u64 { VALUE }
"#;
        let error = build(&compiler, &dir, "constant-runtime-call", runtime_call).unwrap_err();
        assert!(error.contains("E1541"), "{error}");
        let cycle = r#"
const FIRST: u64 = SECOND;
const SECOND: u64 = FIRST;
fn main() -> u64 { 42 }
"#;
        let error = build(&compiler, &dir, "constant-cycle", cycle).unwrap_err();
        assert!(error.contains("E1541"), "{error}");
        assert!(error.contains("cyclic"), "{error}");
    });
}

#[test]
fn stage2_reads_aggregate_constants_from_static_data() {
    with_large_stack(|| {
        let dir = fresh("static-aggregate-constants");
        let compiler = shared_stage_a();
        let source = r#"
copy struct Board { row: [u64; 2], low: i64 }
const ALIAS: Board = SOURCE;
const SOURCE: Board = {
    let row = ROW;
    let low: i64 = -4;
    Board { row, low }
};
const ROW: [u64; 2] = {
    let row = ORIGINAL.row;
    let word = row[1];
    let first = word;
    let word = SECOND;
    [first, word]
};
const SECOND: u64 = ORIGINAL.row[0];
const ORIGINAL: Board = Board {
    row: [0xfedc_ba98_7654_323bu64, 0x0123_4567_89ab_cdefu64],
    low: 0
};
fn main() -> u64 {
    let mut local = ALIAS;
    local.row[0] = 0;
    if local.row[0] == 0 && ALIAS.low == -4i64 {
        ALIAS.row[0] +% ALIAS.row[1]
    } else {
        0
    }
}
"#;
        let component = build(&compiler, &dir, "nested-static-tables", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let core = vwasm::first_core_module(&component).expect("core module");
        let words = [
            0x0123_4567_89ab_cdefu64.to_le_bytes(),
            0xfedc_ba98_7654_323bu64.to_le_bytes(),
        ]
        .concat();
        assert!(core.windows(words.len()).any(|bytes| bytes == words));
        let wide = r#"
copy struct WideTable { first: u128, second: i128 }
const FIRST: u128 = 0x1133557799bbddff0123456789abc001u128 +% 41u128;
const SECOND: i128 = -0x00112233445566778899aabbccddeeffi128 -% 22i128;
const TABLE: WideTable = WideTable { first: FIRST, second: SECOND };
fn main() -> u64 {
    let mut local = TABLE;
    local.first = 0;
    if local.first == 0u128 && TABLE.first == 0x1133557799bbddff0123456789abc02au128
        && TABLE.second == -0x00112233445566778899aabbccddef15i128
    { 42 } else { 0 }
}
"#;
        let component = build(&compiler, &dir, "wide-static-tables", wide).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let core = vwasm::first_core_module(&component).expect("core module");
        for value in [
            0x1133_5577_99bb_ddff_0123_4567_89ab_c02au128.to_le_bytes(),
            (-0x0011_2233_4455_6677_8899_aabb_ccdd_ef15i128).to_le_bytes(),
        ] {
            assert!(core.windows(value.len()).any(|bytes| bytes == value));
        }
        let enums = r#"
copy enum Reading { Missing, Sample(u128, f32) }
const READING: Reading = Reading::Sample(340282366920938463463374607431768211455, -1.5);
const MISSING: Reading = Reading::Missing;
const OPT: Option[u64] = Option::Some(42);
fn main() -> u64 {
    match (READING, MISSING, OPT) {
        (Reading::Sample(n, x), Reading::Missing, Option::Some(value)) =>
            if n == 340282366920938463463374607431768211455 && x == -1.5f32 { value } else { 0 },
        _ => 0,
    }
}
"#;
        let component = build(&compiler, &dir, "static-enum-tables", enums).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let core = vwasm::first_core_module(&component).expect("core module");
        let payload = u64::from((-1.5f32).to_bits()).to_le_bytes();
        assert!(core.windows(payload.len()).any(|bytes| bytes == payload));
        let scalars = r#"
const FLAT: f32 = (16_777_216.0 + 1.0) - 16_777_216.0;
const NEGATIVE_ZERO: f32 = -0.0;
const NAN: f64 = 0.0 / 0.0;
const NEGATIVE_NAN: f64 = -NAN;
const INF: f32 = 1.0 / 0.0;
const TOTAL: f64 = 40.5 + 1.5;
const NUMBERS: [f64; 2] = [TOTAL, TOTAL / 2.0];
const NAME: Str = LABEL;
const LABEL: Str = "ok";
const WORDS: [u64; 2] = {
    let value: u64 = 0x1234_5678_9abc_def0;
    [value +% 1, ~value]
};
const TRUTH: bool = {
    let x: bool = true;
    !x || x
};
const SIGNED: [i64; 2] = {
    let value: i64 = 37_014_234_111;
    [-value, value]
};
fn main() -> u64 {
    if FLAT == 0.0f32 && NEGATIVE_ZERO.to_bits() == 0x8000_0000u32
        && NAN.to_bits() == 0x7ff8_0000_0000_0000u64
        && NEGATIVE_NAN.to_bits() == 0xfff8_0000_0000_0000u64 && INF.to_bits() == 0x7f80_0000u32
        && NUMBERS[0] == 42.0 && NUMBERS[1] == 21.0 && NAME.len() == 2
        && TRUTH && WORDS[0] +% WORDS[1] == 0 && SIGNED[0] == -37_014_234_111i64 {
        42
    } else {
        0
    }
}
"#;
        let component = build(&compiler, &dir, "checked-scalar-tables", scalars).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let core = vwasm::first_core_module(&component).expect("core module");
        let values = [42.0f64.to_le_bytes(), 21.0f64.to_le_bytes()].concat();
        assert!(core.windows(values.len()).any(|bytes| bytes == values));
        let word = 0x1234_5678_9abc_def0u64;
        let values = [(word + 1).to_le_bytes(), (!word).to_le_bytes()].concat();
        assert!(core.windows(values.len()).any(|bytes| bytes == values));
        let word = 37_014_234_111i64;
        let values = [(-word).to_le_bytes(), word.to_le_bytes()].concat();
        assert!(core.windows(values.len()).any(|bytes| bytes == values));
    });
}

#[test]
fn stage2_shares_nested_or_pattern_arms() {
    with_large_stack(|| {
        let dir = fresh("nested-or-patterns");
        let compiler = shared_stage_a();
        let source = r#"
enum Shade { Light, Dark }
fn classify(x: Option[(Shade, u64, u64)]) -> u64 {
    match x {
        Option::Some((Shade::Light | Shade::Dark, value, _))
        | Option::Some((Shade::Light | Shade::Dark, _, value))
            if value == 42 => 1,
        Option::Some((_, _, second)) => second,
        Option::None => 0,
    }
}
fn main() -> u64 { classify(Option::Some((Shade::Dark, 1, 42))) }
"#;
        let component = build(&compiler, &dir, "nested-guard", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let alternatives = (0..512)
            .map(|value| value.to_string())
            .collect::<Vec<_>>()
            .join(" | ");
        let wide = format!(
            "fn classify(x: u64) -> u64 {{ match x {{ {alternatives} => 42, _ => 0 }} }}
             fn main() -> u64 {{ classify(511) }}"
        );
        let component = build(&compiler, &dir, "wide-alternatives", &wide).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let deep = format!(
            "fn main() -> u64 {{ {}42{} }}",
            "match true { true | false => ".repeat(35),
            " }".repeat(35)
        );
        let component = build(&compiler, &dir, "nested-depth", &deep).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let parts = vec!["0 | 1"; 20].join(", ");
        let values = vec!["0"; 20].join(", ");
        let costly =
            format!("fn main() -> u64 {{ match ({values}) {{ ({parts}) => 7, _ => 0 }} }}");
        for (label, invalid) in [
            ("branch-budget", costly.as_str()),
            (
                "binding-names",
                "fn main() -> u64 { match (1u64, 2u64) { (x | y, _) => 1 } }",
            ),
            (
                "binding-types",
                "fn main() -> u64 { match (1u64, 2u8) { (x, _) | (_, x) => 1 } }",
            ),
        ] {
            let error = build(&compiler, &dir, label, invalid).unwrap_err();
            assert!(error.contains("E0214"), "{label}: {error}");
        }
    });
}

#[test]
fn stage2_updates_structs_in_source_order() {
    with_large_stack(|| {
        let dir = fresh("struct-updates");
        let compiler = shared_stage_a();
        let order = r#"
copy struct Cell[T: copy] { first: T, second: T }
fn take_next(inout tick: u8) -> u8 {
    tick = tick +% 1;
    tick
}
fn make(inout tick: u8) -> Cell[u8] {
    let second = take_next(inout tick);
    Cell { first: 0, second }
}
fn main() -> u64 {
    let mut tick = 39u8;
    let result = Cell { first: take_next(inout tick), ..make(inout tick) };
    if result.first == 40 && result.second == 41 && tick == 41 { 42 } else { 0 }
}
"#;
        let arbitrary_bases = r#"
copy struct Cell[T: copy] { first: T, second: T }
copy struct Holder { cell: Cell[u8] }
fn main() -> u64 {
    let base = Holder { cell: Cell { first: 0u8, second: 2 } };
    let from_field = Cell { first: 20, ..base.cell };
    let from_block = Cell {
        first: 40,
        ..{ let saved: Cell[u8] = from_field; saved },
    };
    if from_block.first == 40 && from_block.second == 2 { 42 } else { 0 }
}
"#;
        let linear = r#"
linear struct Ticket { value: u64 }
linear struct Bundle { ticket: Ticket, extra: u64 }
fn consume(sink ticket: Ticket) -> u64 {
    let Ticket { value } = ticket;
    value
}
fn main() -> u64 {
    let base = Bundle { ticket: Ticket { value: 20 }, extra: 0 };
    let updated = Bundle { extra: 22, ..base };
    let Bundle { ticket, extra } = updated;
    consume(sink ticket) +% extra
}
"#;
        for (label, source) in [
            ("struct-update-order", order),
            ("struct-update-arbitrary-bases", arbitrary_bases),
            ("struct-update-linear", linear),
        ] {
            let wasm = build(&compiler, &dir, label, source).unwrap();
            assert_eq!(support::run(&wasm, &support::Ctx::default()).unwrap(), 42);
        }
        let replaced = linear.replace("extra: 22, ..base", "ticket: Ticket { value: 22 }, ..base");
        let error = build(&compiler, &dir, "replace-linear-field", &replaced).unwrap_err();
        assert!(error.contains("E0302"), "{error}");
    });
}

#[test]
fn stage2_falls_through_failed_match_guards() {
    with_large_stack(|| {
        let dir = fresh("match-guards");
        let compiler = shared_stage_a();
        let linear = r#"
linear struct Ticket { value: u64 }
fn inspect(in ticket: Ticket) -> u64 {
    match ticket {
        Ticket { value } if value < 10 => 0,
        Ticket { value } if value == 42 => value,
        Ticket { value } => value,
    }
}
fn main() -> u64 {
    let ticket = Ticket { value: 42 };
    let result = inspect(ticket);
    match ticket {
        Ticket { value } if result != value => 0,
        Ticket { value } if value == 42 => value,
        Ticket { value } => value,
    }
}
"#;
        let alternatives = r#"
fn main() -> u64 {
    match (1u64, 42u64) {
        (value, _) | (_, value) if value == 42 => 0,
        _ => 42,
    }
}
"#;
        for (label, source) in [
            ("linear-guard", linear),
            ("guard-alternatives", alternatives),
        ] {
            let wasm = build(&compiler, &dir, label, source).unwrap();
            assert_eq!(support::run(&wasm, &support::Ctx::default()).unwrap(), 42);
        }
        for (label, source, code) in [
            (
                "guard-only-coverage",
                "fn main() -> u64 { match true { true if true => 42, false => 0 } }",
                "E0212",
            ),
            (
                "non-boolean-guard",
                "fn main() -> u64 { match true { true if 42 => 42, _ => 0 } }",
                "E0200",
            ),
            (
                "mutating-guard",
                "fn tick(inout n: u64) -> bool { n = 42; true }
                 fn main() -> u64 {
                     let mut n = 0u64;
                     match true { true if tick(inout n) => n, _ => 0 }
                 }",
                "E0215",
            ),
            (
                "guard-array-write",
                "fn main() -> u64 {
                     let mut a: [u64; 1] = [0];
                     match true { true if { a.set(0, 42); false } => 0, _ => a[0] }
                 }",
                "E0215",
            ),
            (
                "guard-sequence-write",
                "fn main() -> u64 {
                     let mut a = ChunkSeq[u64]::new();
                     match true { true if { a.push(42); false } => 0, _ => a.len() }
                 }",
                "E0215",
            ),
        ] {
            let error = build(&compiler, &dir, label, source).unwrap_err();
            assert!(error.contains(code), "{label}: {error}");
        }
    });
}

#[test]
fn stage2_distinguishes_negation_and_integer_complement() {
    with_large_stack(|| {
        let dir = fresh("prefix-complement");
        let compiler = shared_stage_a();
        let wasm = build(
            &compiler,
            &dir,
            "typed-prefix-operators",
            "fn main() -> u64 {
                 let flag = false;
                 let bits = ~213u8;
                 if !flag && bits == 42u8 { 42 } else { 0 }
             }",
        )
        .unwrap();
        assert_eq!(support::run(&wasm, &support::Ctx::default()).unwrap(), 42);
        for (label, source, expected) in [
            (
                "integer-negation",
                "fn main() -> bool { !3u64 }",
                "Boolean operand",
            ),
            (
                "boolean-complement",
                "fn main() -> bool { ~false }",
                "integer operand",
            ),
        ] {
            let error = build(&compiler, &dir, label, source).unwrap_err();
            assert!(
                error.contains("E0200") && error.contains(expected),
                "{label}: {error}"
            );
        }
    });
}

#[test]
fn stage2_routes_multi_effect_handler_clauses() {
    with_large_stack(|| {
        let dir = fresh("multi-effect-handler");
        let compiler = shared_stage_a();
        let source = r#"copy enum LeftError { Hit }
copy enum RightError { Hit }
fn choose(code: u64) -> u64 {
    handle state: Fail[LeftError], second: Fail[RightError] in {
        if code == 1 { state.raise(LeftError::Hit); }
        if code == 2 { second.raise(RightError::Hit); }
        20u64
    } with {
        return value => value +% 1,
        state::raise(_, _) => 10,
        second::raise(_, _) => 11,
    }
}
fn main() -> u64 { choose(0) +% choose(1) +% choose(2) }
"#;
        let component = build(&compiler, &dir, "multi-abortive", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        let resuming = r#"effect Read { fn get() -> u64; }
effect Mark { fn mark() -> u64; }
fn main() -> u64 {
    handle read: Read, log: Mark in {
        read.get() +% log.mark()
    } with {
        get(k) => k(20u64),
        mark(k) => k(22u64),
    }
}
"#;
        let component = build(&compiler, &dir, "multi-resuming", resuming).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );

        let ambiguous = source.replacen("state::raise", "raise", 1);
        let error = build(&compiler, &dir, "ambiguous-handler-op", &ambiguous).unwrap_err();
        assert!(
            error.contains("E0400 ambiguous handler operation"),
            "{error}"
        );

        let unknown = source.replacen("state::raise", "state::missing", 1);
        let error = build(&compiler, &dir, "unknown-handler-op", &unknown).unwrap_err();
        assert!(
            error.contains("E0400 no selected handler head declares the operation"),
            "{error}"
        );
    });
}

#[test]
fn vwasm_matches_wasmtime_on_the_corpus() {
    with_large_stack(|| {
        let dir = fresh("vwasm-corpus");
        let runner = build_runner(&dir);
        let a = shared_stage_a();
        let engine = vwasm::core_engine();
        let export = entry_export();
        let region_dir = repo().join("tests/fixtures/regions");
        let (mut compared, mut traps, mut fuel_skips, mut refused, mut imports) =
            (0usize, 0usize, 0usize, 0usize, 0usize);
        let mut diffs = vec![];
        for (tag, path) in corpus_files().into_iter().enumerate() {
            if std::fs::metadata(&path).map_or(true, |m| m.len() > MAX_CORPUS_BYTES) {
                continue;
            }
            let Ok(src) = std::fs::read_to_string(&path) else {
                continue;
            };
            if !eligible(&src) {
                continue;
            }
            let name = path
                .strip_prefix(repo())
                .unwrap_or(&path)
                .display()
                .to_string();
            let region_fixture = path
                .parent()
                .filter(|parent| *parent == region_dir)
                .and_then(|_| path.file_name())
                .and_then(|file| file.to_str());
            let result = build(&a, &dir, &format!("corpus-{tag}"), &src);
            let region_error = match region_fixture {
                Some("reject_escape_closure.ves") => {
                    Some("E0791: a reference into region 'r' escapes its block as fn() -> i64")
                }
                Some("reject_cross_region.ves") => Some("E0792: this box belongs to region@"),
                Some("reject_escape_struct.ves") => {
                    Some("E0791: a reference into region 'r' escapes its block as")
                }
                Some("reject_signature.ves") => Some(
                    "E0797: the first argument of RegionBox must name a region capability in scope, found r",
                ),
                Some("reject_use_after_rewind.ves" | "fault_stale.ves") => {
                    Some("E0796: region box 'b' is used after a rewind discarded its allocation")
                }
                _ => None,
            };
            if let Some(expected) = region_error {
                match result {
                    Err(error) if error.contains(expected) => {}
                    Err(error) => diffs.push(format!("{name}: expected {expected}, got {error}")),
                    Ok(_) => diffs.push(format!("{name}: Stage 2 compiled a rejected fixture")),
                }
                continue;
            }
            let component = match result {
                Ok(component) => component,
                Err(error) => {
                    refused += 1;
                    if region_fixture.is_some_and(|file| REGION_FIXTURES.contains(&file)) {
                        diffs.push(format!("{name}: Stage 2 refused a region fixture: {error}"));
                    }
                    continue;
                }
            };
            let Some(core) = vwasm::first_core_module(&component) else {
                diffs.push(format!("{name}: the component holds no core module"));
                continue;
            };
            if !vwasm::imports_served(&engine, core) {
                imports += 1;
                continue;
            }
            let Some(expected) = vwasm::wasmtime_run(&engine, core, &export, FUEL) else {
                fuel_skips += 1;
                continue;
            };
            if let Some(value) = match region_fixture {
                Some("accounting.ves") => Some(56),
                Some("aggregates.ves") => Some(39),
                Some("commit_reclaim.ves") => Some(17),
                Some("linear_take.ves") => Some(8),
                Some("nested_functions.ves") => Some(32),
                Some("recursion.ves") => Some(165),
                _ => None,
            } && !matches!(&expected, Outcome::Ok { results, .. } if results == &[value])
            {
                diffs.push(format!("{name}: expected {value}, got {expected:?}"));
            }
            if matches!(region_fixture, Some("fault_bound.ves")) && expected != Outcome::Trap {
                diffs.push(format!("{name}: expected a region fault, got {expected:?}"));
            }
            let got = vwasm_run(&runner, &dir, &component, &export, tag);
            if expected == Outcome::Trap {
                traps += 1;
            }
            compared += 1;
            if got != expected {
                diffs.push(format!("{name}: wasmtime {expected:?}, vwasm {got:?}"));
            }
        }
        for (tag, (name, src, scalar)) in [
            ("region-closures", REGION_CLOSURES, Some(42)),
            (
                "region-scalar",
                "fn main() -> i64 { region r { 42 } }",
                Some(42),
            ),
            (
                "region-named-capacity",
                "fn main() -> i64 { region r(cap = 16) { 42 } }",
                Some(42),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let component = build(&a, &dir, name, src).expect("Stage 2 compiles lexical regions");
            let core = vwasm::first_core_module(&component).expect("region core module");
            let expected = vwasm::wasmtime_run(&engine, core, &export, FUEL)
                .expect("region program completes within fuel limit");
            let got = vwasm_run(&runner, &dir, &component, &export, usize::MAX - tag);
            assert_eq!(got, expected, "{name} execution");
            if let Some(value) = scalar {
                assert!(
                    matches!(got, Outcome::Ok { results, .. } if results == [value]),
                    "{name} returns {value}"
                );
            }
        }

        // A diagnostic found in a callee must survive until the result is
        // rendered, even when the checker normally rewinds its scratch heap.
        let wrong_capability = "
            fn get(in box: RegionBox[a, i64]) -> i64 eff [a: Region, b: Region] {
                b.get(box)
            }
            fn main() -> i64 {
                region a {
                    region b {
                        get(a.box(1))
                    }
                }
            }
        ";
        let linear_get = "
            linear struct T { v: i64 }
            fn main() -> i64 {
                region r {
                    let b = r.box(T { v: 1 });
                    let T { v } = r.get(b);
                    v
                }
            }
        ";
        let copy_take = "fn main() -> i64 { region r { let b = r.box(1); r.take(sink b) } }";
        for (name, src, expected) in [
            (
                "region-brands",
                wrong_capability,
                "E0792: this box belongs to region of get",
            ),
            (
                "region-linear-get",
                linear_get,
                "E0793: 'get' needs a copy payload, but T is Linear",
            ),
            (
                "region-copy-take",
                copy_take,
                "E0794: 'take' moves out of a unique box, but i64 is copy and its box may be aliased",
            ),
            (
                "region-record-field",
                "struct Holder { b: RegionBox[r, i64] } fn main() -> i64 { 0 }",
                "E0797: the first argument of RegionBox must name a region capability in scope, found r",
            ),
            (
                "region-reserved",
                "effect Region { fn x(); } fn main() -> i64 { region r { 0 } }",
                "E0797: 'Region' is the built-in Strata region effect",
            ),
            (
                "region-manual-handler",
                "fn main() -> i64 { handle r: Region in { 1 } with { return x => x, } }",
                "E0797: the built-in Region effect cannot be handled by hand",
            ),
            (
                "region-direct-operation",
                "fn main() -> i64 { region r { Region::box(1); 0 } }",
                "E0790: region operations are called through their capability, as in `r.box(value)`",
            ),
            (
                "region-unknown-operation",
                "fn main() -> i64 { region r { r.frob(1); 0 } }",
                "E0790: unknown region operation 'frob'",
            ),
            (
                "region-operation-arity",
                "fn main() -> i64 { region r { r.box(1, 2); 0 } }",
                "E0790: region operation 'box' expects 1 argument, found 2",
            ),
            (
                "region-out-of-scope",
                "fn main() -> i64 { let x = region r { 1 }; region q { r.box(1); 0 } }",
                "E0201: unknown binding 'r'",
            ),
            (
                "region-unhandled-call",
                "fn f() -> i64 eff [r: Region] { r.get(r.box(1)) } fn main() -> i64 { f() }",
                "E0401: unhandled effect 'Region' at 'r'",
            ),
            (
                "region-argument-identity",
                "fn read(b: RegionBox[r, i64]) -> i64 eff [r: Region] { r.get(b) }
                 fn main() -> i64 { region a { region r { let x = a.box(1); read(x) } } }",
                "E0792: expected RegionBox",
            ),
            (
                "region-affine-move",
                "affine struct A { v: i64 }
                 fn main() -> i64 { region r {
                     let b = r.box(A { v: 1 }); let c = b; let A { v } = r.take(sink b); v
                 } }",
                "E0303: use of moved place 'b'",
            ),
            (
                "region-linear-rewind",
                "linear struct T { v: i64 }
                 fn main() -> i64 { region r {
                     let b = r.box(T { v: 1 }); let m = r.checkpoint();
                     r.rewind(sink m); let T { v } = r.take(sink b); v
                 } }",
                "E0795: cannot rewind while the linear region payload 'b' is live",
            ),
            (
                "region-watermark-leak",
                "fn main() -> i64 { region r { let m = r.checkpoint(); 1 } }",
                "E0302: linear value 'm' must be consumed exactly once",
            ),
        ] {
            let error = build(&a, &dir, name, src).expect_err("Stage 2 rejects the region program");
            assert!(error.contains(expected), "{name}: {error}");
        }
        eprintln!(
            "vwasm differential: {compared} runs compared ({traps} traps), {fuel_skips} over the fuel limit, {imports} with other imports, {refused} not built by stage A, {} differ",
            diffs.len()
        );
        let _ = std::fs::remove_dir_all(&dir);
        assert!(diffs.is_empty(), "{}", diffs.join("\n"));
        assert!(
            compared >= MIN_COMPARED,
            "too few programs compared: {compared}"
        );
    });
}

// ---- the Stage 1 front end, built to wasm, under the C runner ------------

/// The Stage 1 front-end sources, in packages/vesper-stage1-runner's order.
const FRONTEND: [&str; 5] = [
    "packages/vesper-compiler/src/lexer.ves",
    "packages/vesper-compiler/src/cursor.ves",
    "packages/vesper-compiler/src/types_items.ves",
    "packages/vesper-compiler/src/expressions.ves",
    "packages/vesper-compiler/src/driver.ves",
];

/// The programs bootstrap/stage1.lock records.
const STAGE1_PROGRAMS: usize = 11;
/// The lock entry of the lexer's byte-class checksum (the others are CST
/// digests of bootstrap/corpus programs).
const BYTE_CLASSES: &str = "lexer-byte-classes";

/// packages/vesper-stage1-runner's `source_module`: the input as `source_len()` and
/// `source_byte(i)`, in 64-byte leaves under eight-way nodes.
fn source_module(bytes: &[u8]) -> String {
    const EFFECTS: &str = "eff [Fail[RuntimeError], Fail[ArithOverflow]]";
    const LEAF: usize = 64;
    const FAN_OUT: usize = 8;
    fn tree(group: &[(String, usize)]) -> String {
        if group.len() == 1 {
            return format!("{}(i)", group[0].0);
        }
        let mid = group.len() / 2;
        format!(
            "if i < {} {{ {} }} else {{ {} }}",
            group[mid].1,
            tree(&group[..mid]),
            tree(&group[mid..])
        )
    }
    let mut out = String::from("\n");
    let mut nodes = Vec::new();
    for (k, chunk) in bytes.chunks(LEAF).enumerate() {
        let mut values: Vec<_> = chunk.iter().map(u8::to_string).collect();
        values.resize(LEAF, "0".into());
        let name = format!("source_leaf_{k}");
        out.push_str(&format!(
            "fn {name}(i: i64) -> i64 {EFFECTS} {{ ({})[i - {}] }}\n",
            values.join(","),
            k * LEAF
        ));
        nodes.push((name, k * LEAF));
    }
    let mut level = 0;
    while nodes.len() > 1 {
        let mut next = Vec::new();
        for (i, group) in nodes.chunks(FAN_OUT).enumerate() {
            let name = format!("source_node_{level}_{i}");
            out.push_str(&format!(
                "fn {name}(i: i64) -> i64 {EFFECTS} {{ {} }}\n",
                tree(group)
            ));
            next.push((name, group[0].1));
        }
        nodes = next;
        level += 1;
    }
    let top = nodes
        .first()
        .map_or_else(|| "-1".into(), |n| format!("{}(i)", n.0));
    let n = bytes.len();
    out.push_str(&format!(
        "fn source_len() -> i64 {{ {n} }}\n\
         fn source_byte(i: i64) -> i64 {{ if i < 0 || i >= {n} {{ -1 }} else {{ \
         handle Fail[ArithOverflow] in {{ handle Fail[RuntimeError] in {{ {top} }} with {{ \
         return v => v, raise(e, r) => -1, }} }} with {{ return v => v, raise(e, r) => -1, }} }} }}\n"
    ));
    out
}

/// `(name, result)` of every program in bootstrap/stage1.lock.
fn stage1_results() -> Vec<(String, i64)> {
    let lock = std::fs::read_to_string(repo().join("bootstrap/stage1.lock")).unwrap();
    let mut out = vec![];
    let mut name = None;
    for line in lock.lines() {
        if let Some(v) = line.strip_prefix("name = ") {
            name = Some(v.trim_matches('"').to_owned());
        } else if let Some(v) = line.strip_prefix("result = ") {
            out.push((name.take().unwrap(), v.parse().unwrap()));
        }
    }
    out
}

/// The Stage 1 front end (packages/vesper-compiler), built by stage A and
/// run by the C runner, computes every result that bootstrap/stage1.lock
/// records for the Cranelift build: the CST digest of each bootstrap corpus
/// program and the lexer's byte-class checksum. Stage 2's entry is `main`,
/// so each program gets one that returns its entry's `i64` as bits.
#[test]
fn stage1_front_end_runs_under_vwasm() {
    with_large_stack(|| {
        let root = repo();
        let dir = fresh("vwasm-stage1");
        let runner = build_runner(&dir);
        let a = shared_stage_a();
        let read_lf = |p: &std::path::Path| -> String {
            std::fs::read_to_string(p).unwrap().replace("\r\n", "\n")
        };
        let frontend: Vec<String> = FRONTEND.iter().map(|p| read_lf(&root.join(p))).collect();
        let frontend = frontend.join("\n");
        let expected = stage1_results();
        assert_eq!(expected.len(), STAGE1_PROGRAMS, "stage1.lock programs");
        let mut failures = vec![];
        for (tag, (name, result)) in expected.iter().enumerate() {
            let (body, entry) = if name == BYTE_CLASSES {
                let probe = read_lf(&root.join("bootstrap/byte-class-probe.ves"));
                (
                    format!("{frontend}{}{probe}", source_module(&[])),
                    "byte_class_probe",
                )
            } else {
                let source = read_lf(&root.join(format!("bootstrap/corpus/{name}.ves")));
                (
                    format!("{frontend}{}", source_module(source.as_bytes())),
                    "parse_main",
                )
            };
            let text = format!("{body}\npub fn main() -> u64 {{ wrapping_u64({entry}()) }}\n");
            let component = match build(&a, &dir, &format!("stage1-{tag}"), &text) {
                Ok(c) => c,
                Err(e) => {
                    failures.push(format!("{name}: stage A refused the front end: {e}"));
                    continue;
                }
            };
            match vwasm_run(&runner, &dir, &component, &entry_export(), tag) {
                Outcome::Ok { results, .. } if results == vec![*result as u64] => {}
                Outcome::Ok { results, .. } => {
                    failures.push(format!("{name}: vwasm {results:?}, stage1.lock {result}"))
                }
                Outcome::Trap => {
                    failures.push(format!("{name}: the front end trapped under vwasm"))
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

/// Exercise canonical ABI reentry with an allocator that grows memory on
/// every call. A live local and operand must survive each host callback.
#[test]
fn wasi_arguments_survive_guest_memory_growth() {
    use wasm_encoder::{
        CodeSection, EntityType, ExportKind, ExportSection, Function, FunctionSection,
        ImportSection, Instruction as I, MemArg, MemorySection, MemoryType, Module, TypeSection,
        ValType::I32,
    };
    /// What `main` returns: 7 + 13 + b'a' + 2 (the argument list's count).
    const EXPECTED: &str = "119";
    /// vwasm's exit status for a usage or load error.
    const LOAD_ERROR: i32 = 2;

    let dir = fresh("vwasm-arguments");
    let runner = build_runner(&dir);
    let mut types = TypeSection::new();
    types.ty().function([I32], []);
    types.ty().function([I32; 4], [I32]);
    types.ty().function([], [I32]);

    let mut imports = ImportSection::new();
    imports.import(
        "wasi:cli/environment@0.2.0",
        "get-arguments",
        EntityType::Function(0),
    );
    let mut funcs = FunctionSection::new();
    funcs.function(1).function(2);
    let mut memory = MemorySection::new();
    memory.memory(MemoryType {
        minimum: 1,
        maximum: Some(4),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    let mut exports = ExportSection::new();
    exports.export("cabi_realloc", ExportKind::Func, 1);
    exports.export("main", ExportKind::Func, 2);
    let mut alloc = Function::new([]);
    for op in [
        I::I32Const(1),
        I::MemoryGrow(0),
        I::I32Const(16),
        I::I32Shl,
        I::End,
    ] {
        alloc.instruction(&op);
    }
    let mut main = Function::new([(1, I32)]);
    let addr = MemArg {
        offset: 0,
        align: 0,
        memory_index: 0,
    };
    for op in [
        I::I32Const(7),
        I::LocalSet(0),
        I::I32Const(13),
        I::I32Const(0),
        I::Call(0),
        // Load the first byte of the first argument and add its list count.
        I::I32Const(0),
        I::I32Load(addr),
        I::I32Load(addr),
        I::I32Load8U(addr),
        I::I32Add,
        I::I32Const(4),
        I::I32Load(addr),
        I::I32Add,
        I::LocalGet(0),
        I::I32Add,
        I::End,
    ] {
        main.instruction(&op);
    }
    let mut code = CodeSection::new();
    code.function(&alloc).function(&main);
    let mut module = Module::new();
    module
        .section(&types)
        .section(&imports)
        .section(&funcs)
        .section(&memory)
        .section(&exports)
        .section(&code);
    let path = dir.join("arguments.wasm");
    std::fs::write(&path, module.finish()).unwrap();
    let result = Command::new(&runner)
        .args(["--arg", "a", "--arg", "", "--print"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), EXPECTED);

    // An import with the right name and the wrong type must fail at load.
    let mut invalid = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], []);
    invalid.section(&types).section(&imports);
    std::fs::write(&path, invalid.finish()).unwrap();
    let result = Command::new(runner)
        .arg("--dump")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(LOAD_ERROR));
    assert!(String::from_utf8_lossy(&result.stderr).contains("incorrect signature"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// The shared bound of two exclusive slice arguments, spelled with a named
/// constant, a parenthesized constant or a literal (#4535).
const SPLIT_BOUND_SPELLINGS: [(&str, &str, &str); 5] = [
    ("folded-constants", "lo..4", "4..8"),
    ("parenthesized-const", "lo..MID", "(MID)..END"),
    ("named-params", "lo..mid", "mid..END"),
    ("literal-bound", "lo..4", "4..END"),
    ("literal-pair", "0..MID", "(MID)..END"),
];

#[test]
fn stage2_accepts_slice_arguments_split_at_a_shared_bound() {
    with_large_stack(|| {
        let dir = fresh("split-shared-bound");
        let compiler = shared_stage_a();
        let mut failures = vec![];
        for (name, first, second) in SPLIT_BOUND_SPELLINGS {
            let source = format!(
                "const MID: u64 = 4;
const END: u64 = 8;
fn two(inout a: Slice[u8], inout b: Slice[u8]) -> u64 {{ a.len() +% b.len() }}
fn split(inout s: Slice[u8], lo: u64, mid: u64) -> u64 {{ two(inout s[{first}], inout s[{second}]) }}
fn main() -> u64 {{
    let mut bytes = ChunkSeq[u8]::new();
    for _ in 0..8 {{ bytes.push(0); }}
    split(inout bytes[0..8], 0, 4)
}}"
            );
            if let Err(error) = build(&compiler, &dir, name, &source) {
                failures.push(format!("{name}: {error}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

/// Slice arguments that may overlap stay refused even when their bounds are
/// named constants (#4535).
const OVERLAPPING_BOUND_SPELLINGS: [(&str, &str, &str); 3] = [
    ("same-const-bounds", "lo..MID", "lo..MID"),
    ("shared-start", "lo..MID", "lo..END"),
    ("reversed-order", "(MID)..END", "lo..(END)"),
];

#[test]
fn stage2_refuses_overlapping_slice_arguments_with_constant_bounds() {
    with_large_stack(|| {
        let dir = fresh("overlap-const-bound");
        let compiler = shared_stage_a();
        for (name, first, second) in OVERLAPPING_BOUND_SPELLINGS {
            let source = format!(
                "const MID: u64 = 4;
const END: u64 = 8;
fn two(inout a: Slice[u8], inout b: Slice[u8]) -> u64 {{ a.len() +% b.len() }}
fn split(inout s: Slice[u8], lo: u64, mid: u64) -> u64 {{ two(inout s[{first}], inout s[{second}]) }}
fn main() -> u64 {{
    let mut bytes = ChunkSeq[u8]::new();
    for _ in 0..8 {{ bytes.push(0); }}
    split(inout bytes[0..8], 0, 4)
}}"
            );
            let error = build(&compiler, &dir, name, &source).unwrap_err();
            assert!(error.contains("E0301"), "{name}: {error}");
        }
    });
}
