//! Stage 2 bootstrap switch slice 3b (#2660, part of #2659): the direct
//! callee words of each body request from `@vesper/native-walk`
//! (packages/vesper-codegen-walk/src/calls.ves) against the Rust walk's
//! `Codegen::plain_call`.
//!
//! A recording `body` hook notes, for every function the walk would hand
//! to Vesper, the callee words of its request (one per `Op::Call` of the
//! body, in instruction order: a function id with `WORDS_CALL`,
//! `FAIL_CALL` or `STATUS_CALL`, or `NO_CALLEE`), then declines, so the
//! Rust walk emits the object. On the first request of each lowered
//! program it also asks the package for the words of every instance, from
//! the calls input of that program (`calls_input_flags_wide`, as
//! @vesper/native-lib reads it) with the compile's task. Each recorded
//! function's words must equal the package's words for its instance.
//!
//! The compiles are libraries of plain functions (`vesper build --lib`, the
//! fixtures of self_host_native_lib.rs and a few more callers), the test
//! sources below and the corpus worlds with a `main` (the native-walk body
//! corpus), with optimize on and off. `NATIVE_WALK_CALLS_STEP=n` compares
//! every n-th corpus world (default 4).
#[path = "../../../tests/common/check_harness.rs"]
mod check_harness;
#[path = "../../../tests/common/check_words.rs"]
mod check_words;
#[path = "../../../tests/common/codegen_calls_sources.rs"]
mod codegen_calls_sources;
#[path = "../../../tests/common/codegen_calls_words.rs"]
mod codegen_calls_words;
#[path = "../../../tests/common/ir_words.rs"]
mod ir_words;
#[path = "common/native_lib_fixtures.rs"]
mod native_lib_fixtures;

use std::cell::RefCell;
use std::sync::OnceLock;

use vesper::codegen_swap::{self, CodegenHooks, Lent};
use vesper::ir::Program;
use vesper::native::export::{LibraryOptions, compile_source};
use vesper_cranelift_sys::cranelift_module::Module;

/// The package's answer for a task the Rust compile refuses before the
/// walk (`REFUSED` in calls.ves).
const REFUSED: u64 = u64::MAX;
/// The calls task flags (packages/vesper-codegen-calls/src/data.ves):
/// optimize, a library's first root and its other roots.
const OPTIMIZE_TASK: u64 = 1;
const LIBRARY_TASK: u64 = 4;
const MORE_ROOTS_TASK: u64 = 8;
/// The bits above a callee word's function id: its call flags.
const CALL_FLAGS: u64 = codegen_swap::body::FAIL_CALL
    | codegen_swap::body::STATUS_CALL
    | codegen_swap::body::WORDS_CALL
    | codegen_swap::body::SRET_CALL
    | codegen_swap::body::ZEROED_CALL
    | codegen_swap::body::INLINE_CALL
    | codegen_swap::body::DYN_CALL;
/// The target the library objects are built for.
const TRIPLE: &str = "x86_64-unknown-linux-gnu";
/// Every n-th corpus world by default.
const DEFAULT_STEP: usize = 4;
/// The entry of the corpus worlds and test sources.
const ENTRY: &str = "main";
/// A compile thread's stack: the CLI's deep stack.
const STACK_BYTES: usize = 256 << 20;

fn vesper() -> &'static check_harness::Entry {
    static V: OnceLock<check_harness::Entry> = OnceLock::new();
    V.get_or_init(|| {
        codegen_swap::with_hooks(CodegenHooks::default(), || {
            check_harness::Package::load("packages/vesper-codegen-walk")
                .entry("native_walk_call_words", true)
        })
    })
}

/// An instance's call words: its own callees, and its vtable words (#3987).
type Calls = (Vec<u64>, Vec<u64>);

/// What one compile compared.
#[derive(Default, Debug)]
struct Tally {
    /// Functions whose request was compared, and their calls.
    functions: u64,
    calls: u64,
    /// Of the calls, those the walk makes directly, and of those the
    /// calls with each flag.
    direct: u64,
    fail: u64,
    status: u64,
    words: u64,
    /// Lowered programs the calls input cannot encode (left unverified).
    unencodable: u64,
    /// Vtable sites (a `Box::new` of a `dyn`) and the direct slots they list.
    vtable_sites: u64,
    vtable_slots: u64,
    diffs: Vec<String>,
}

impl Tally {
    fn add(&mut self, o: Tally) {
        self.functions += o.functions;
        self.calls += o.calls;
        self.direct += o.direct;
        self.fail += o.fail;
        self.status += o.status;
        self.words += o.words;
        self.unencodable += o.unencodable;
        self.vtable_sites += o.vtable_sites;
        self.vtable_slots += o.vtable_slots;
        self.diffs.extend(o.diffs);
    }

    fn summary(&self) -> String {
        format!(
            "{} functions, {} calls ({} direct: {} fail, {} status, {} words), \
             {} programs not encodable, {} vtable sites ({} slots), {} diffs",
            self.functions,
            self.calls,
            self.direct,
            self.fail,
            self.status,
            self.words,
            self.unencodable,
            self.vtable_sites,
            self.vtable_slots,
            self.diffs.len()
        )
    }
}

/// The recording state of one compile.
#[derive(Default)]
struct Record {
    name: String,
    /// The calls tasks of the compile: an entry's, or a library's (set by
    /// the `export_plans` hook from its roots).
    tasks: Vec<(String, u64)>,
    /// The lowered program the package answered for (its address) and
    /// its answer: each instance's call words, by instance index.
    answered: Option<(usize, Option<Vec<Calls>>)>,
    tally: Tally,
}

thread_local! {
    static RECORD: RefCell<Record> = RefCell::new(Record::default());
}

/// The package's answer for `program`: per instance (by index) its call
/// words; `None` when the calls input cannot encode the program.
fn answer(
    world: &vesper::check::World,
    program: &Program,
    tasks: &[(String, u64)],
) -> Option<Vec<Calls>> {
    let input = codegen_calls_words::calls_input_flags_wide(world, program, tasks)?;
    let words = vesper().words(&input);
    let (&count, mut rest) = words.split_first().expect("an answer per task");
    if count == REFUSED {
        return Some(vec![]);
    }
    let mut out = vec![];
    for i in 0..count {
        let [index, n, tail @ ..] = rest else {
            panic!("an instance row cut short: {rest:?}");
        };
        assert_eq!(*index, i, "instance rows out of order");
        let own = (*n & u64::from(u32::MAX)) as usize;
        let nested = (*n >> codegen_swap::body::NESTED_CALLS_SHIFT
            & codegen_swap::body::NESTED_CALLS_MASK) as usize;
        let vtable = (*n >> codegen_swap::body::VTABLE_WORDS_SHIFT) as usize;
        let n = own + nested + vtable;
        out.push((tail[..own].to_vec(), tail[own + nested..n].to_vec()));
        rest = &tail[n..];
    }
    assert!(rest.is_empty(), "an answer's trailing words: {rest:?}");
    Some(out)
}

/// `native::local_symbol`: a local instance's symbol.
fn local_symbol(i: usize, key: &str) -> String {
    let name: String = key
        .chars()
        .take(96)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("vesper_function_{i}_{name}")
}

/// The function id `key` was declared under: its own symbol (an entry),
/// its export symbol in library `library` (`native_export`'s
/// `vesper_<library>_<name>`) or its local symbol.
fn function_id(module: &dyn Module, library: &str, key: &str) -> Option<usize> {
    let export = format!("vesper_{library}_{key}");
    module
        .declarations()
        .get_functions()
        .find(|(id, decl)| {
            let i = id.as_u32() as usize;
            let name = decl.linkage_name(*id);
            name == key || name == export || name == local_symbol(i, key)
        })
        .map(|(id, _)| id.as_u32() as usize)
}

/// The recording `body` hook: compares the request's callee words with
/// the package's and declines.
fn record(lent: &mut Lent<'_, '_>) -> Result<bool, String> {
    if lent.op != codegen_swap::body::FUNCTION {
        return Ok(false);
    }
    let Some((callees, _, _)) = codegen_swap::body::layout(lent.args) else {
        return Err("a body request without its callees".into());
    };
    let key = lent.site.function;
    RECORD.with(|cell| {
        let mut r = cell.borrow_mut();
        let id = function_id(&*lent.module, &r.name, key);
        let at = std::ptr::from_ref(lent.program) as usize;
        if r.answered.as_ref().is_none_or(|(p, _)| *p != at) {
            let a = answer(lent.world, lent.program, &r.tasks);
            if a.is_none() {
                r.tally.unencodable += 1;
            }
            r.answered = Some((at, a));
        }
        let Some((_, Some(rows))) = &r.answered else {
            return;
        };
        let theirs = id.and_then(|i| rows.get(i)).cloned();
        let name = r.name.clone();
        let t = &mut r.tally;
        t.functions += 1;
        t.calls += callees.len() as u64;
        for &c in callees {
            if c != codegen_swap::body::NO_CALLEE {
                t.direct += 1;
                t.fail += u64::from(c & codegen_swap::body::FAIL_CALL != 0);
                t.status += u64::from(c & codegen_swap::body::STATUS_CALL != 0);
                t.words += u64::from(c & codegen_swap::body::WORDS_CALL != 0);
                debug_assert!(c & !CALL_FLAGS < u64::from(u32::MAX));
            }
        }
        let vtables = codegen_swap::body::vtable_words(lent.args).unwrap_or_default();
        t.vtable_sites += vtables
            .iter()
            .filter(|w| **w & codegen_swap::body::VTABLE_SITE != 0)
            .count() as u64;
        t.vtable_slots += vtables
            .iter()
            .filter(|w| {
                **w != codegen_swap::body::NO_CALLEE && **w & codegen_swap::body::VTABLE_SITE == 0
            })
            .count() as u64;
        let theirs_calls = theirs.as_ref().map(|(c, _)| c.as_slice());
        let theirs_vtables = theirs.as_ref().map(|(_, v)| v.as_slice());
        if theirs_calls != Some(callees) || theirs_vtables != Some(vtables) {
            t.diffs.push(format!(
                "{name} {key} (id {id:?}): Rust {callees:x?} + {vtables:x?}, Vesper {theirs:x?}"
            ));
        }
    });
    Ok(false)
}

/// The recording `export_plans` hook: notes the library's tasks and
/// declines, so the Rust plans are made.
fn library_tasks(
    _world: &vesper::check::World,
    _program: &Program,
    roots: &[&str],
    optimize: bool,
) -> Option<vesper::native::EntryPlans> {
    let tasks = roots
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let place = if i == 0 {
                LIBRARY_TASK
            } else {
                MORE_ROOTS_TASK
            };
            (r.to_string(), u64::from(optimize) | place)
        })
        .collect();
    RECORD.with(|cell| cell.borrow_mut().tasks = tasks);
    None
}

fn hooks() -> CodegenHooks {
    CodegenHooks {
        body: Some(record),
        export_plans: Some(library_tasks),
        ..CodegenHooks::default()
    }
}

/// Runs `f` with a fresh record named `name` over `tasks`; its tally.
fn recorded(name: &str, tasks: Vec<(String, u64)>, f: impl FnOnce()) -> Tally {
    RECORD.with(|cell| {
        *cell.borrow_mut() = Record {
            name: name.into(),
            tasks,
            ..Record::default()
        }
    });
    codegen_swap::with_hooks(hooks(), f);
    RECORD.with(|cell| std::mem::take(&mut cell.borrow_mut().tally))
}

/// Compiles `main` of `world` to an object, optimize on and off.
fn entry(name: &str, world: &vesper::check::World) -> Tally {
    let mut total = Tally::default();
    for optimize in [true, false] {
        let tasks = vec![(ENTRY.to_string(), u64::from(optimize) * OPTIMIZE_TASK)];
        total.add(recorded(name, tasks, || {
            let _ = vesper::native::object_with_options(world, ENTRY, None, optimize);
        }));
    }
    total
}

/// Builds `source` as library `library`, optimize on and off.
fn library(library: &str, source: &str) -> Tally {
    let mut total = Tally::default();
    for optimize in [true, false] {
        let options = LibraryOptions {
            library,
            target: Some(TRIPLE),
            optimize,
        };
        total.add(recorded(library, vec![], || {
            if let Err(e) = compile_source(library, source, &options) {
                panic!("library {library} does not build: {e:?}");
            }
        }));
    }
    total
}

/// Runs `f` on a thread with the CLI's deep stack (the deepest corpus
/// worlds overflow a test thread's 2 MiB in debug builds).
fn big_stack<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(STACK_BYTES)
            .spawn_scoped(s, f)
            .expect("spawn a compile thread")
            .join()
            .unwrap_or_else(|e| std::panic::resume_unwind(e))
    })
}

/// Libraries beyond the native-lib fixtures: callers of `fail_only`
/// functions with and without a register status, small enum results, and
/// calls the walk leaves to itself (generic, `inout` and struct-result
/// callees). Recursive callees, so the inliner keeps the calls.
const EXTRA_LIBRARIES: &[(&str, &str)] = &[
    (
        "recursive_fails",
        "fn down(n: u64, acc: u64) -> u64 eff [Fail[ArithOverflow]] {
    if n == 0 { acc } else { down(n - 1, acc * 3) }
}
fn safe_down(n: u64, acc: u64) -> u64 {
    if n == 0 { acc } else { safe_down(wrapping_sub(n, 1), wrapping_add(acc, n)) }
}
pub fn run(n: u64) -> u64 eff [Fail[ArithOverflow]] { down(n, 1) + safe_down(n, 0) }
pub fn plain(n: u64) -> u64 { safe_down(n, 1) }",
    ),
    (
        "dyn_box",
        "trait Proc {
    fn step(inout self, x: i64) -> i64;
}
struct Gain { k: i64 }
impl Proc for Gain {
    fn step(inout self, x: i64) -> i64 { wrapping_mul(x, self.k) }
}
pub struct Holder { p: Box[dyn Proc], runs: u64 }
fn gain(k: i64) -> Box[dyn Proc] { Box::new(Gain { k: k }) }
pub fn holder(k: i64) -> Holder { Holder { p: gain(k), runs: 0 } }",
    ),
    (
        "enums",
        "pub enum Step { Done(u64), More(u64) }
fn next(n: u64) -> Step { if n < 2 { Step::Done(n) } else { Step::More(n / 2) } }
fn count(n: u64, k: u64) -> u64 {
    match next(n) { Step::Done(x) => wrapping_add(k, x), Step::More(m) => count(m, wrapping_add(k, 1)) }
}
pub fn steps(n: u64) -> u64 { count(n, 0) }",
    ),
    (
        "refused",
        "pub struct Pair { a: u64, b: u64 }
fn pair(x: u64) -> Pair { if x == 0 { Pair { a: 0, b: 0 } } else { let p = pair(wrapping_sub(x, 1)); Pair { a: p.b, b: wrapping_add(p.a, x) } } }
fn bump(inout x: u64, n: u64) { if n > 0 { x = wrapping_add(x, 1); bump(inout x, wrapping_sub(n, 1)); } }
fn ident[T: mod copy](x: T, n: u64) -> T { if n == 0 { x } else { ident(x, wrapping_sub(n, 1)) } }
pub fn use_all(x: u64) -> u64 {
    let p = pair(x);
    let mut y: u64 = x;
    bump(inout y, 3);
    wrapping_add(wrapping_add(p.a, y), ident(x, 2))
}",
    ),
];

/// A `ChunkSeq` handed on `sink` to a plain call (kinetic's `make`), over a
/// struct result built from slice views (`signed_add`, `big_add`).
const SINK_SEQS: &str = "pub struct Big {
    neg: bool,
    mag: ChunkSeq[u64],
}
fn nat_len(in a: Slice[u64]) -> u64 {
    a.len()
}
fn nat_sum(in a: Slice[u64], in b: Slice[u64]) -> ChunkSeq[u64] {
    let n = nat_len(in a);
    let mut r: ChunkSeq[u64] = ChunkSeq::with_capacity[u64](wrapping_add(n, 1));
    for i in 0..n {
        r.push(wrapping_add(i, 7));
    }
    r
}
fn make(neg: bool, sink mag: ChunkSeq[u64]) -> Big {
    let z = nat_len(in mag.as_slice()) == 0;
    Big { neg: neg && !z, mag: mag }
}
fn signed_add(an: bool, in a: Slice[u64], bn: bool, in b: Slice[u64]) -> Big {
    if an == bn {
        return make(an, nat_sum(in a, in b));
    }
    make(bn, nat_sum(in b, in a))
}
pub fn big_add(in a: Big, in b: Big) -> Big {
    signed_add(a.neg, in a.mag.as_slice(), b.neg, in b.mag.as_slice())
}";

/// The package's callee words match the Rust walk's for `SINK_SEQS`.
#[test]
fn vesper_call_words_sink_seqs() {
    big_stack(|| {
        let t = library("sink_seqs", SINK_SEQS);
        eprintln!("sink seqs: {}", t.summary());
        assert!(t.diffs.is_empty(), "{}", t.diffs.join("\n"));
    });
}

/// A callee with `Fail` beside `Isa[Avx2]` (#5108): the walk expands it in
/// its caller, so both sides answer the `INLINE_CALL` word for `stepped`.
const INLINE_ISA: &str = "
enum Oops {
    Big,
}
fn stepped(p: u64) -> u64 eff [Isa[Avx2], Fail[Oops]] {
    if p > 100 {
        Fail::raise(Oops::Big);
    }
    wrapping_add(p, 1)
}
fn relay(p: u64) -> u64 eff [Isa[Avx2], Fail[Oops]] {
    wrapping_add(stepped(p), stepped(wrapping_add(p, 1)))
}
fn main() -> u64 {
    handle Fail[Oops] in {
        if Isa::supported[Avx2]() {
            wrapping_add(relay(3), relay(200))
        } else {
            0
        }
    } with {
        return value => value,
        raise(error, resume) => 1000,
    }
}
";

/// The package's callee words match the Rust walk's for `INLINE_ISA`.
#[test]
fn vesper_call_words_inline_isa() {
    big_stack(|| {
        let parsed = vesper::parser::parse(INLINE_ISA);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let t = entry("inline_isa", &checked.world);
        eprintln!("inline isa: {}", t.summary());
        assert!(t.diffs.is_empty(), "{}", t.diffs.join("\n"));
    });
}

/// `INLINE_ISA`'s callees taking a slice `inout` (#5108): both sides answer
/// the `INLINE_CALL` word for them too.
const INLINE_ISA_SLICE: &str = "
enum Oops {
    Big,
}
fn fold(inout xs: Slice[u64], in pan: Slice[u64], k: u64) -> u64 eff [Isa[Avx2], Fail[Oops]] {
    if k > 100 {
        Fail::raise(Oops::Big);
    }
    let ok = xs.try_set(0, wrapping_add(wrapping_add(xs.len(), pan.len()), k));
    if ok { 1 } else { 2 }
}
fn relay(inout xs: Slice[u64], in pan: Slice[u64], k: u64) -> u64 eff [Isa[Avx2], Fail[Oops]] {
    wrapping_add(fold(inout xs, in pan, k), fold(inout xs, in pan, wrapping_add(k, 1)))
}
fn main() -> u64 {
    let mut v = ChunkSeq::new[u64]();
    v.push(5);
    let mut q = ChunkSeq::new[u64]();
    q.push(7);
    q.push(8);
    q.push(9);
    handle Fail[Oops] in {
        if Isa::supported[Avx2]() {
            wrapping_add(relay(inout v.as_slice_mut(), in q.as_slice(), 3),
                relay(inout v.as_slice_mut(), in q.as_slice(), 200))
        } else {
            0
        }
    } with {
        return value => value,
        raise(error, resume) => 1000,
    }
}
";

/// The package's callee words match the Rust walk's for `INLINE_ISA_SLICE`.
#[test]
fn vesper_call_words_inline_isa_slice() {
    big_stack(|| {
        let parsed = vesper::parser::parse(INLINE_ISA_SLICE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let t = entry("inline_isa_slice", &checked.world);
        eprintln!("inline isa slice: {}", t.summary());
        assert!(t.diffs.is_empty(), "{}", t.diffs.join("\n"));
    });
}

/// A function value bound to the parameter of an inlined callee and called
/// through it (#5717): `run(seven)` lists `run` as `INLINE_CALL` and, after
/// it, the call of `seven` the indirect call resolves to.
const FN_VALUE: &str = "
fn seven() -> u64 {
    7
}
fn run(f: fn() -> u64) -> u64 {
    f()
}
fn twice(f: fn() -> u64) -> u64 {
    wrapping_add(run(f), f())
}
fn main() -> u64 {
    wrapping_add(run(seven), twice(seven))
}
";

/// The package's callee words match the Rust walk's for `FN_VALUE`.
#[test]
fn vesper_call_words_fn_value() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FN_VALUE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let t = entry("fn_value", &checked.world);
        eprintln!("fn value: {}", t.summary());
        assert!(t.diffs.is_empty(), "{}", t.diffs.join("\n"));
    });
}

/// Generic callees the walk expands in its caller (#5717): `run` and `twice`
/// each list at an instance, and the call in the graph `twice` inlines lists
/// under that instance's type arguments.
const GENERIC_INLINE: &str = "
fn seven() -> u64 {
    7
}
fn flag() -> bool {
    true
}
fn run[T: mod copy](f: fn() -> T) -> T {
    f()
}
fn twice[T: mod copy](f: fn() -> T) -> T {
    run(f)
}
fn main() -> u64 {
    let b: bool = run(flag);
    let extra: u64 = if b { 1 } else { 0 };
    wrapping_add(wrapping_add(run(seven), twice(seven)), extra)
}
";

/// The package's callee words match the Rust walk's for `GENERIC_INLINE`.
#[test]
fn vesper_call_words_generic_inline() {
    big_stack(|| {
        let parsed = vesper::parser::parse(GENERIC_INLINE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let t = entry("generic_inline", &checked.world);
        eprintln!("generic inline: {}", t.summary());
        assert!(t.diffs.is_empty(), "{}", t.diffs.join("\n"));
    });
}

/// The native-walk body differential, whose test sources call plain,
/// `fail_only`, struct-result and small-enum functions.
const BODY_TESTS: &[&str] =
    &["crates/vesper-codegen-swap-test/tests/self_host_native_walk_body.rs"];

fn step() -> usize {
    std::env::var("NATIVE_WALK_CALLS_STEP")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_STEP)
}

/// 0 differences between the Rust walk's callee words and the package's,
/// over the libraries, the test sources and the corpus.
#[test]
fn vesper_call_words_match_plain_call() {
    big_stack(|| {
        let mut total = Tally::default();
        for (name, source) in native_lib_fixtures::LIBRARIES.iter().chain(EXTRA_LIBRARIES) {
            total.add(library(name, source));
        }
        let sources = codegen_calls_sources::worlds_in(BODY_TESTS)
            .into_iter()
            .chain(codegen_calls_sources::source_worlds());
        for (name, world) in sources.filter(|(_, w)| w.functions.contains_key(ENTRY)) {
            total.add(entry(&name, &world));
        }
        let library_and_sources = total.direct;
        for case in check_harness::corpus()
            .iter()
            .filter(|c| c.world.functions.contains_key(ENTRY))
            .step_by(step())
        {
            total.add(entry(&case.name, &case.world));
        }
        eprintln!("native walk call words: {}", total.summary());
        assert!(
            library_and_sources > 0,
            "the libraries and sources made no direct call"
        );
        assert!(
            total.vtable_slots > 0,
            "no `Box::new` of a `dyn` listed a direct slot"
        );
        assert!(
            total.fail > 0 && total.status > 0,
            "no fail or status call was compared"
        );
        assert!(
            total.diffs.is_empty(),
            "{} differences:\n{}",
            total.diffs.len(),
            total.diffs.join("\n")
        );
    });
}

/// A closure literal passed to a function that calls it: the Rust request
/// lists the closure's inline call word, and `calls.ves` must name the
/// closure its own static target to list the same (#5717, #5919).
const CLOSURE_CALL_SOURCE: &str = "
fn apply(f: fn(u64) -> u64, x: u64) -> u64 {
    f(x)
}
fn main() -> u64 {
    let k: u64 = 5;
    apply(|x: u64| wrapping_mul(x, k), 3)
}
";

#[test]
fn vesper_closure_call_words_match_plain_call() {
    big_stack(|| {
        let parsed = vesper::parser::parse(CLOSURE_CALL_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let total = entry("closure_call", &checked.world);
        assert!(total.direct > 0, "the closure source made no direct call");
        assert!(total.diffs.is_empty(), "{}", total.diffs.join("\n"));
    });
}

/// `parallel_for` in an object (#7144): the prelude's sequential loop is
/// expanded in its caller, so the request lists the inline call word, for
/// scalar data, a struct and a struct that holds a sequence and an atomic.
const PARALLEL_FOR_SOURCE: &str = "
copy struct WorkerData { step: u64, cap: u64 }
struct Job { xs: ChunkSeq[u64], total: Atomic[u64] }
fn worker(in data: WorkerData, i: u64) {
    let _ = wrapping_add(wrapping_mul(data.step, i), data.cap);
}
fn scalar_worker(in x: u64, i: u64) {
    let _ = wrapping_add(x, i);
}
fn sum(in job: Job, i: u64) {
    job.total.fetch_add(i, MemoryOrder::Relaxed);
}
fn schedule(n: u64) -> u64 {
    let data = WorkerData { step: wrapping_add(n, 1), cap: n };
    parallel_for(in data, n, worker);
    data.step
}
fn scalar_schedule(n: u64) -> u64 {
    parallel_for(in n, 4, scalar_worker);
    n
}
fn totals() -> u64 {
    let job = Job { xs: ChunkSeq::new[u64](), total: Atomic::new(0) };
    parallel_for(in job, 8, sum);
    job.total.load(MemoryOrder::SeqCst)
}
fn main() -> u64 {
    wrapping_add(wrapping_add(schedule(3), scalar_schedule(5)), totals())
}
";

#[test]
fn vesper_parallel_for_call_words_match_plain_call() {
    big_stack(|| {
        let parsed = vesper::parser::parse(PARALLEL_FOR_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let total = entry("parallel_for", &checked.world);
        assert!(
            total.direct > 0,
            "the parallel_for source made no direct call"
        );
        assert!(total.diffs.is_empty(), "{}", total.diffs.join("\n"));
    });
}
