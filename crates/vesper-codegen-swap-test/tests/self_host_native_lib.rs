//! Bootstrap switch slice 2a-1 (#2349, part of #1397): a library's whole
//! native object built by @vesper/native-lib (packages/vesper-native-lib)
//! over @vesper/cranelift and the shim, against `vesper build --lib`
//! (`native_export::compile_source`).
//!
//! The Rust build runs with a recording `body` hook: for every function the
//! walk would hand to Vesper it notes the function and the source-locations
//! word, then declines, so the Rust walk emits the object. The driver
//! plans each body with @vesper/codegen-scalar over the walk's program and
//! takes the status flag from the instance's ABI itself (slice 3a); it
//! names each body's direct callees with @vesper/native-walk over the
//! calls input of the walk's program, takes the flags from the library
//! task and the instance's row, and checks the body hook's plain gate
//! (slice 3e). It makes the walk's program itself with @vesper/library-ir
//! from the first lowering (slice 3f). A function without a Rust-side body
//! plan keeps the library out of the comparison. A recording `export_plans` hook keeps the calls input of
//! the library's first lowering, from which the driver makes the instances
//! and their declarations itself (slice 2a-2a); the request names only the
//! exports' symbols, read from the lent module. The request built from
//! those records asks @vesper/native-lib for the same object, which must
//! have the same bytes.
//!
//! Both sides run the CLIF passes of an optimized definition (slice 2a-4):
//! the driver runs `native_clif_opt::STEPS` through
//! @vesper/native-clif-opt and `native_vectorize::run` through
//! @vesper/native-vectorize on the shim's function words. The Rust objects
//! are also built with the passes off (`VESPER_CLIF_OPT=off`,
//! `VESPER_VECTORIZE=off`), and the passes must change some of them, so
//! the comparison covers them.
#[path = "../../../tests/common/aggregate_facts.rs"]
mod aggregate_facts;
#[path = "../../../tests/common/backend_checks_input.rs"]
mod backend_checks_input;
#[path = "../../../tests/common/check_harness.rs"]
mod check_harness;
#[path = "../../../tests/common/check_words.rs"]
mod check_words;
#[path = "../../../tests/common/codegen_calls_words.rs"]
mod codegen_calls_words;
#[path = "common/cranelift_native.rs"]
mod cranelift_native;
#[path = "../../../tests/common/effects_words.rs"]
mod effects_words;
#[path = "../../../tests/self_host_codegen_export/words.rs"]
mod export_words;
#[path = "../../../tests/common/ir_words.rs"]
mod ir_words;
#[path = "common/native_lib_fixtures.rs"]
mod native_lib_fixtures;

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::OnceLock;

use native_lib_fixtures::LIBRARIES;
use vesper::codegen_swap::{self, CodegenHooks, Lent};
use vesper::native::WordFunction;
use vesper::native::export::{
    AbiType, ExportedFunction, LibraryInterface, LibraryOptions, compile_source,
};
use vesper_codegen_swap_test::foreign_package;
// The harness input names Cranelift through the crate root.
use vesper_cranelift_sys::cranelift_codegen;
use vesper_cranelift_sys::cranelift_codegen::ir::{self, ArgumentExtension, ArgumentPurpose};
use vesper_cranelift_sys::cranelift_module::{Linkage, Module};

const PACKAGE: &str = "packages/vesper-native-lib";
/// The target both sides build for: an explicit triple with no extra CPU
/// features, so the ISA does not depend on the machine.
const TRIPLE: &str = "x86_64-unknown-linux-gnu";
/// The flags `native::isa_with_flags` sets for an optimized build of a
/// program that needs no NaN canonicalization.
const FLAGS: &str = "enable_llvm_abi_extensions=true;is_pic=true;opt_level=speed";
/// `ObjectBuilder`'s module name in `native_export::object`.
const MODULE_NAME: &str = "vesper";
/// The answer's status word when the object was built.
const BUILT: u64 = 0;
/// The bytes of one request word.
const WORD_BYTES: usize = 8;
/// The calls task flags of a library's first root and of its other roots
/// (packages/vesper-codegen-calls/src/data.ves).
const LIBRARY_TASK: u64 = 4;
const MORE_ROOTS_TASK: u64 = 8;
/// The library objects the passes must change.
const MIN_CHANGED_BY_PASSES: usize = 2;
/// The values built in a definition's result (`aggregates::plan`'s
/// result homes) the identical objects must cover: the `homes` fixture's
/// constructors, joins and calls.
const MIN_RESULT_HOMES: usize = 4;
/// The CLIF passes that the objects with the passes off are built without.
const PASSES_OFF: [(&str, &str); 2] = [("VESPER_CLIF_OPT", "off"), ("VESPER_VECTORIZE", "off")];

fn repo() -> std::path::PathBuf {
    // Cargo runs tests in the crate directory; Bazel in the runfiles root.
    for base in [
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        std::path::PathBuf::from("."),
    ] {
        if base.join(PACKAGE).join("Loom.toml").exists() {
            return base;
        }
    }
    panic!("cannot find {PACKAGE}");
}

/// The plan entry and the driver, compiled once with no hook in effect.
struct Vesper {
    plan: check_harness::Entry,
    driver: WordFunction,
    round_trip: WordFunction,
}

fn vesper() -> &'static Vesper {
    static V: OnceLock<Vesper> = OnceLock::new();
    V.get_or_init(|| {
        codegen_swap::with_hooks(CodegenHooks::default(), || {
            let package = check_harness::Package::load("packages/vesper-codegen-scalar");
            let checked = foreign_package(&repo(), PACKAGE);
            let symbols = vesper_cranelift_sys::symbols();
            Vesper {
                plan: package.entry("codegen_scalar_body_plan", true),
                driver: checked
                    .word_function("library_object", &symbols, true)
                    .unwrap_or_else(|e| panic!("library_object: {e}")),
                round_trip: checked
                    .word_function("calls_round_trip", &symbols, true)
                    .unwrap_or_else(|e| panic!("calls_round_trip: {e}")),
            }
        })
    })
}

/// The JIT's sequence runtime, for `HostCall` to free returned sequences.
const JIT_RUNTIME: vesper_port_abi::SeqRuntime = {
    extern "C" fn new(cap: i64, stride: i64) -> i64 {
        vesper::seq::native_runtime::vesper_seq_new(cap as u64, stride as u64) as i64
    }
    extern "C" fn free(handle: i64) -> i64 {
        vesper::seq::native_runtime::vesper_seq_free(handle as u64) as i64
    }
    vesper_port_abi::SeqRuntime { new, free }
};

fn call(request: &[u8]) -> Vec<u8> {
    call_entry(&vesper().driver, request)
}

fn call_entry(f: &WordFunction, request: &[u8]) -> Vec<u8> {
    let call = vesper_port_abi::HostCall::new().bytes(request);
    // SAFETY: the entry takes one `in Slice[u8]` (passed as the address of
    // its view) and returns a live sequence of the JIT runtime holding
    // bytes, which `HostCall` copies and frees.
    unsafe { call.seq(JIT_RUNTIME, |w| f.call(w).unwrap()) }
}

/// One function the Rust build declared: the request names the exports'
/// symbols; the driver declares every instance itself.
#[derive(Debug, Clone)]
struct Declared {
    symbol: String,
    linkage: u64,
}

/// One function the walk defined, as the body hook saw it.
#[derive(Debug, Clone)]
struct Defined {
    func: u64,
    /// The instance key (the function's name: a plain library has no
    /// generic instances).
    key: String,
}

/// What the recording hook saw during one Rust build.
#[derive(Default)]
struct Record {
    declared: Vec<Declared>,
    defined: Vec<Defined>,
    /// Why the build cannot be asked of the driver, if it cannot.
    refused: Option<String>,
    /// The program the walk emits from (`walk_program`), and the
    /// functions it has a body plan for.
    program: Option<(Vec<u8>, HashSet<String>)>,
    /// The calls input of the library's first lowering, which the
    /// `export_plans` hook saw.
    calls: Option<Vec<u8>>,
    /// The definitions' source-locations word (the same for every one).
    locations: Option<u64>,
    /// The library's interface: its 128-bit entries and v2 glue.
    interface: Option<LibraryInterface>,
    /// The values the definitions build in their result (#2843), over
    /// every definition.
    result_homes: usize,
}

thread_local! {
    static RECORD: RefCell<Record> = RefCell::new(Record::default());
}

/// The program the walk emits from (after bit builtins, wide tuples,
/// optimize, inline, drop elaboration and hoisting), as
/// @vesper/codegen-scalar reads it, and the functions it plans a body for.
fn walk_program(
    world: &vesper::check::World,
    program: &vesper::ir::Program,
    optimize: bool,
) -> (Vec<u8>, HashSet<String>) {
    let mut planned = HashSet::new();
    let Some((mut input, _)) = ir_words::program_input(world, program) else {
        return (vec![], planned);
    };
    // The optimize path plans with the small-enum facts, as the hybrid's
    // body hook does (crates/vesper-hybrid/src/swap/codegen_scalar.rs).
    input.extend(aggregate_facts::body_facts(world, program, optimize));
    let names: Vec<&String> = program.functions.keys().collect();
    let words = vesper().plan.words(&input);
    let mut rest = &words[..];
    while let [fi, n, tail @ ..] = rest {
        planned.insert(names[*fi as usize].clone());
        rest = &tail[*n as usize..];
    }
    (input, planned)
}

/// A parameter or result the shim's `sig_param`/`sig_return` can spell.
fn plain_param(p: &ir::AbiParam) -> bool {
    p.purpose == ArgumentPurpose::Normal && p.extension == ArgumentExtension::None
}

fn declarations(module: &dyn Module) -> Result<Vec<Declared>, String> {
    let mut out = vec![];
    for (id, decl) in module.declarations().get_functions() {
        if id.as_u32() as usize != out.len() {
            return Err(format!("function ids are not dense at {}", id.as_u32()));
        }
        let sig = &decl.signature;
        if !sig.params.iter().chain(&sig.returns).all(plain_param) {
            return Err(format!(
                "{}: a parameter with a purpose or extension",
                decl.linkage_name(id)
            ));
        }
        if !matches!(decl.linkage, Linkage::Local | Linkage::Export) {
            return Err(format!(
                "{}: linkage {:?}",
                decl.linkage_name(id),
                decl.linkage
            ));
        }
        out.push(Declared {
            symbol: decl.linkage_name(id).into_owned(),
            linkage: u64::from(vesper_cranelift_sys::codes::linkage_code(decl.linkage)),
        });
    }
    Ok(out)
}

/// The recording `body` hook: notes the request and declines.
fn record(lent: &mut Lent<'_, '_>) -> Result<bool, String> {
    if lent.op != codegen_swap::body::FUNCTION {
        return Ok(false);
    }
    let function = lent.site.function.to_owned();
    let world = lent.world;
    let program = lent.program;
    let optimize = lent.optimize;
    let declared = declarations(&*lent.module);
    RECORD.with(|cell| {
        let mut r = cell.borrow_mut();
        if r.refused.is_some() {
            return;
        }
        match declared {
            Ok(d) => r.declared = d,
            Err(e) => {
                r.refused = Some(e);
                return;
            }
        }
        if r.program.is_none() {
            r.program = Some(walk_program(world, program, optimize));
        }
        // The driver plans each body itself (slice 3a of #2349); a function
        // without a plan stays with the walk. A generic instance (#2715) is
        // planned from its own substituted program (#2737).
        let planned = match codegen_swap::body_instance() {
            Some((instance, name)) => walk_program(world, &instance, optimize).1.contains(&name),
            None => r
                .program
                .as_ref()
                .is_some_and(|(_, p)| p.contains(&function)),
        };
        if !planned {
            r.refused = Some(format!("{function}: no body plan"));
            return;
        }
        let args = lent.args;
        let np = args[2] as usize;
        let Some((callees, _, homes)) = codegen_swap::body::layout(args) else {
            r.refused = Some(format!("{function}: a body request without its callees"));
            return;
        };
        r.result_homes += homes.len();
        // @vesper/native-lib binds each parameter to its block parameter,
        // so an `inout` scalar read through its address stays with the walk.
        let pointers = codegen_swap::body::pointers(args).unwrap_or_default();
        if pointers.iter().any(|p| *p != codegen_swap::body::NO_VALUE) {
            r.refused = Some(format!("{function}: an inout scalar parameter"));
            return;
        }
        // @vesper/native-lib gives no sequence runtime words, so a body
        // that frees drop slots stays with the walk (#2653). Every object
        // body's request carries the words now (#5834), so the drop plan of
        // the function's own graph says what frees.
        let frees = program
            .functions
            .get(&function)
            .is_some_and(|f| !vesper::fip::seq_drop_plan(world, f).is_empty());
        if frees && codegen_swap::body::defines_runtime(args) {
            r.refused = Some(format!("{function}: frees drop slots"));
            return;
        }
        // @vesper/native-lib plans a handler from Stage 2's handler facts
        // (#2831), which a calls input from the Rust compiler does not
        // carry, so a body with nested calls stays with the walk.
        if codegen_swap::body::nested_callees(args).is_some_and(|n| !n.is_empty()) {
            r.refused = Some(format!("{function}: a handler's nested calls"));
            return;
        }
        // The result homes, parameter addresses, entry views and runtime
        // words, each after its count.
        let homes = homes.len() + 1 + pointers.len() + 1 + 1;
        let callees = callees.to_vec();
        // The walk declares and defines the instances in the same order,
        // so the n-th definition is function n.
        let func = r.defined.len() as u64;
        if *r.locations.get_or_insert(args[1]) != args[1] {
            r.refused = Some(format!("{function}: another source-locations word"));
            return;
        }
        // The slice parameters read once at entry, which @vesper/native-lib
        // finds itself (#2653): their words after the view count.
        let views = codegen_swap::body::entry_views(args).map_or(0, <[u64]>::len);
        // Every object body's request ends with the sequence runtime's words
        // (#5834).
        let runtime = if codegen_swap::body::defines_runtime(args) {
            codegen_swap::seq::runtime_args(false).len()
        } else {
            0
        };
        debug_assert_eq!(args.len(), 6 + np + callees.len() + homes + views + runtime);
        r.defined.push(Defined {
            func,
            key: function,
        });
    });
    Ok(false)
}

/// The calls tasks of a library build over `roots` (flags as the
/// `export_plans` hook of crates/vesper-hybrid/src/swap/codegen_walk.rs
/// sets them: optimize, then library on the first root and more roots on
/// the rest).
fn library_tasks(roots: &[&str], optimize: bool) -> Vec<(String, u64)> {
    roots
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
        .collect()
}

/// The recording `export_plans` hook: notes the calls input of the
/// library task and declines, so the Rust plans are made.
fn record_calls(
    world: &vesper::check::World,
    program: &vesper::ir::Program,
    roots: &[&str],
    optimize: bool,
) -> Option<vesper::native::EntryPlans> {
    let input = codegen_calls_words::calls_input_flags_wide(
        world,
        program,
        &library_tasks(roots, optimize),
    );
    RECORD.with(|cell| {
        let mut r = cell.borrow_mut();
        match input {
            Some(i) => r.calls = Some(i),
            None => r.refused = Some("the program has no calls input".into()),
        }
    });
    None
}

#[derive(Default)]
struct Request(Vec<u8>);

impl Request {
    fn word(&mut self, w: u64) {
        self.0.extend_from_slice(&w.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.word(b.len() as u64);
        self.0.extend_from_slice(b);
    }
}

fn request(r: &Record) -> Vec<u8> {
    let mut q = Request::default();
    q.bytes(TRIPLE.as_bytes());
    q.bytes(FLAGS.as_bytes());
    q.bytes(MODULE_NAME.as_bytes());
    q.word(1);
    q.word(r.locations.unwrap_or_default());
    let wide: Vec<&ExportedFunction> = r
        .interface
        .as_ref()
        .map(|i| i.functions.iter().filter(|f| needs_wide_entry(f)).collect())
        .unwrap_or_default();
    // The exports declared under their own symbols, then the 128-bit ones,
    // which the driver declares locally behind their entries.
    let exports: Vec<(&str, &str)> = r
        .defined
        .iter()
        .filter_map(|d| {
            let declared = &r.declared[d.func as usize];
            (declared.linkage
                == u64::from(vesper_cranelift_sys::codes::linkage_code(Linkage::Export)))
            .then_some((d.key.as_str(), declared.symbol.as_str()))
        })
        .chain(wide.iter().map(|f| (f.name.as_str(), f.symbol.as_str())))
        .collect();
    // A library the Rust body hook declined whole (the walk lowered every
    // function) exports its interface's functions under their own symbols.
    let exports: Vec<(&str, &str)> =
        match (&r.interface, exports.is_empty() && r.defined.is_empty()) {
            (Some(i), true) => i
                .functions
                .iter()
                .map(|f| (f.name.as_str(), f.symbol.as_str()))
                .collect(),
            _ => exports,
        };
    q.word(exports.len() as u64);
    for (key, symbol) in exports {
        q.bytes(key.as_bytes());
        q.bytes(symbol.as_bytes());
    }
    q.bytes(r.calls.as_deref().unwrap_or_default());
    q.word(wide.len() as u64);
    for f in wide {
        q.bytes(f.symbol.as_bytes());
        q.word(u64::from(f.result_pointer));
        q.word(u64::from(wide_by_pointer(&f.result)));
        q.word(u64::from(f.fail_record_words.is_some()));
        q.word(f.params.len() as u64);
        for p in &f.params {
            q.word(u64::from(p.pointer));
            q.word(u64::from(p.pass() != "inout" && wide_by_pointer(&p.ty)));
        }
    }
    match r.interface.as_ref().filter(|i| i.is_v2()) {
        Some(i) => {
            q.word(1);
            codegen_swap::seq::runtime_args(false)
                .iter()
                .for_each(|&w| q.word(w));
            q.bytes(&export_words::binding_input(i, &Default::default()));
        }
        None => q.word(0),
    }
    q.0
}

/// Whether `ty` is `i128` or `u128`, which the export ABI passes through a
/// pointer to its two words (`native_export::wide_by_pointer`).
fn wide_by_pointer(ty: &AbiType) -> bool {
    matches!(ty, AbiType::Scalar { name } if name == "i128" || name == "u128")
}

/// Whether `f`'s export symbol is a 128-bit entry around a local function
/// (`native_export::needs_wide_entry`).
fn needs_wide_entry(f: &ExportedFunction) -> bool {
    wide_by_pointer(&f.result)
        || f.params
            .iter()
            .any(|p| p.pass() != "inout" && wide_by_pointer(&p.ty))
}

fn read_word(b: &[u8], at: &mut usize) -> u64 {
    let w = u64::from_le_bytes(b[*at..*at + 8].try_into().unwrap());
    *at += 8;
    w
}

fn read_bytes<'a>(b: &'a [u8], at: &mut usize) -> &'a [u8] {
    let n = read_word(b, at) as usize;
    let s = &b[*at..*at + n];
    *at += n;
    s
}

/// The object `vesper build --lib` makes of `source` (passes off), with
/// the recorded request; or why the driver cannot be asked for it.
fn rust_build(library: &str, source: &str) -> Result<(Vec<u8>, Record), String> {
    RECORD.with(|r| *r.borrow_mut() = Record::default());
    let hooks = CodegenHooks {
        body: Some(record),
        export_plans: Some(record_calls),
        ..CodegenHooks::default()
    };
    let options = LibraryOptions {
        library,
        target: Some(TRIPLE),
        optimize: true,
    };
    let built = codegen_swap::with_hooks(hooks, || compile_source(library, source, &options))
        .map_err(|e| format!("{e:?}"))?;
    let mut record = RECORD.with(|r| std::mem::take(&mut *r.borrow_mut()));
    record.interface = Some(built.interface);
    if let Some(why) = &record.refused {
        return Err(why.clone());
    }
    if record.defined.len() != record.declared.len() {
        return Err(format!(
            "{} of {} functions went through the body hook",
            record.defined.len(),
            record.declared.len()
        ));
    }
    Ok((built.object, record))
}

/// Serializes the Rust builds: the CLIF pass switches are process-wide
/// variables, and the tests run in parallel threads.
static BUILDS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// [`rust_build`] with the CLIF passes on, under [`BUILDS`].
fn rust_build_passes_on(library: &str, source: &str) -> Result<(Vec<u8>, Record), String> {
    let _held = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
    rust_build(library, source)
}

/// [`rust_build`] with the CLIF passes off, under [`BUILDS`].
fn rust_build_passes_off(library: &str, source: &str) -> Result<(Vec<u8>, Record), String> {
    let _held = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
    let saved: Vec<_> = PASSES_OFF
        .iter()
        .map(|(k, v)| {
            let old = std::env::var_os(k);
            // SAFETY: every thread that reads these variables builds under
            // `BUILDS`, which this thread holds.
            unsafe { std::env::set_var(k, v) };
            (*k, old)
        })
        .collect();
    let r = rust_build(library, source);
    for (k, old) in saved {
        // SAFETY: as above.
        unsafe {
            match old {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }
    r
}

/// Byte-identical objects for every library of plain functions.
#[test]
fn vesper_library_objects_match_vesper_build_lib() {
    let mut same = 0;
    // What the identical objects covered past the walk.
    let mut wide_entries = 0;
    let mut v2_libraries = 0;
    let mut drop_glue = 0;
    let mut result_homes = 0;
    let mut changed_by_passes = 0;
    let mut refused = 0;
    let mut failures = vec![];
    for (library, source) in LIBRARIES {
        if let Ok((off, _)) = rust_build_passes_off(library, source)
            && rust_build_passes_on(library, source).is_ok_and(|(on, _)| on != off)
        {
            changed_by_passes += 1;
        }
        let (rust, record) = match rust_build_passes_on(library, source) {
            Ok(built) => built,
            Err(why) => {
                if DROP_SLOT_REFUSED.contains(library) && why.ends_with(": frees drop slots") {
                    refused += 1;
                    continue;
                }
                failures.push(format!("{library}: not a plain library: {why}"));
                continue;
            }
        };
        let answer = call(&request(&record));
        let mut at = 0;
        if read_word(&answer, &mut at) != BUILT {
            let why = String::from_utf8_lossy(read_bytes(&answer, &mut at));
            failures.push(format!("{library}: the driver failed: {why}"));
            continue;
        }
        let object = read_bytes(&answer, &mut at).to_vec();
        let clif = String::from_utf8_lossy(read_bytes(&answer, &mut at)).into_owned();
        if object == rust {
            same += 1;
            result_homes += record.result_homes;
            if let Some(i) = &record.interface {
                wide_entries += i.functions.iter().filter(|f| needs_wide_entry(f)).count();
                if i.is_v2() {
                    v2_libraries += 1;
                    drop_glue += i
                        .types
                        .values()
                        .filter_map(|t| t.drop_symbol.as_ref())
                        .count();
                }
            }
        } else {
            failures.push(format!(
                "{library}: objects differ ({} vs {} bytes)\nVesper CLIF:\n{clif}",
                object.len(),
                rust.len()
            ));
        }
    }
    eprintln!(
        "native-lib: {same} of {} library objects identical \
         ({wide_entries} 128-bit entries, {v2_libraries} v2 libraries, \
         {drop_glue} drop functions, {result_homes} values built in a result); \
         the CLIF passes change {changed_by_passes}; {refused} left to the walk",
        LIBRARIES.len()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    assert!(
        wide_entries > 0 && v2_libraries > 0 && drop_glue > 0,
        "the libraries no longer cover 128-bit entries, v2 glue and drop glue"
    );
    assert!(
        result_homes >= MIN_RESULT_HOMES,
        "only {result_homes} values are built in a result"
    );
    assert!(
        changed_by_passes >= MIN_CHANGED_BY_PASSES,
        "the CLIF passes changed only {changed_by_passes} library objects"
    );
}

/// The calls input read and written back by @vesper/codegen-calls'
/// writers (slice 3d of #2349) builds the same objects as the
/// Rust-encoded one, and writing it again changes nothing.
#[test]
fn rewritten_calls_inputs_build_the_same_objects() {
    let mut failures = vec![];
    for (library, source) in LIBRARIES {
        let Ok((rust, mut record)) = rust_build_passes_on(library, source) else {
            continue;
        };
        let Some(calls) = record.calls.take() else {
            continue;
        };
        let written = call_entry(&vesper().round_trip, &calls);
        if call_entry(&vesper().round_trip, &written) != written {
            failures.push(format!(
                "{library}: writing the calls input again changed it"
            ));
        }
        record.calls = Some(written);
        let answer = call(&request(&record));
        let mut at = 0;
        if read_word(&answer, &mut at) != BUILT {
            let why = String::from_utf8_lossy(read_bytes(&answer, &mut at));
            failures.push(format!("{library}: the driver failed: {why}"));
        } else if read_bytes(&answer, &mut at) != rust {
            failures.push(format!("{library}: objects differ"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A request that does not read is an error answer, not a crash.
#[test]
fn malformed_requests_are_refused() {
    let refused = |request: &[u8]| {
        let answer = call(request);
        read_word(&answer, &mut 0) != BUILT
    };
    assert!(refused(&[1, 2, 3]), "a request shorter than its first word");
    // A whole header and no exports, then no calls input.
    let mut q = Request::default();
    q.bytes(TRIPLE.as_bytes());
    q.bytes(FLAGS.as_bytes());
    q.bytes(MODULE_NAME.as_bytes());
    q.word(0);
    q.word(0);
    assert!(refused(&q.0), "a request without its calls input");
    q.bytes(&[]);
    q.word(0);
    assert!(refused(&q.0), "a calls input without a library task");
    // A whole library's request cut short in its trailing sections: the
    // v2 word, then the 128-bit entry count.
    let (_, record) =
        rust_build_passes_on(LIBRARIES[0].0, LIBRARIES[0].1).expect("the first library builds");
    let whole = request(&record);
    assert!(!refused(&whole), "the whole request builds");
    for (cut, what) in [(1, "the v2 word"), (2, "the 128-bit entry count")] {
        let short = &whole[..whole.len() - cut * WORD_BYTES];
        assert!(refused(short), "a request without {what}");
    }
}

/// The package that rebuilds the shim's functions in Vesper (SH7 slice 6,
/// #2216).
const CRANELIFT_NATIVE: &str = "packages/vesper-cranelift-native";

/// Libraries the driver cannot be asked for: the body hook now plans struct
/// drop slots (#4985), whose sequence runtime words @vesper/native-lib does
/// not take, so the recording hook refuses `generic_get_or`'s `probe` locals
/// (a local `Store[T]` holding a `ChunkSeq`). The library stays with the
/// walk; its generic instance is covered by the walk differentials.
const DROP_SLOT_REFUSED: &[&str] = &["generic_get_or"];

/// Every function the driver built through the shim, replayed through
/// @vesper/cranelift-native's builder from the shim's record of the calls:
/// each call gives the same answer, and the function it builds, rebuilt
/// with Cranelift's data-flow graph, prints as the shim's function.
#[test]
fn cranelift_native_builds_the_same_functions() {
    let replay = check_harness::Package::load(CRANELIFT_NATIVE).entry("replay_trace", true);
    let mut functions = 0;
    let mut failures = vec![];
    for (library, source) in LIBRARIES {
        let Ok((_, record)) = rust_build_passes_on(library, source) else {
            continue;
        };
        let q = request(&record);
        vesper_cranelift_sys::trace::start();
        call(&q);
        let traced = vesper_cranelift_sys::trace::take();
        for (n, t) in traced.iter().enumerate() {
            functions += 1;
            let bytes: Vec<u8> = t.calls.iter().flat_map(|w| w.to_le_bytes()).collect();
            let words = replay.words(&bytes);
            let fail = |why: String| format!("{library} function {n}: {why}");
            match words.first().copied() {
                Some(cranelift_native::REPLAYED) => {}
                Some(cranelift_native::DIVERGED) => {
                    failures.push(fail(format!(
                        "call {} (code {}) answered {} for the shim's {}",
                        words.get(1).copied().unwrap_or(0),
                        words.get(2).copied().unwrap_or(0),
                        words.get(4).copied().unwrap_or(0),
                        words.get(3).copied().unwrap_or(0),
                    )));
                    continue;
                }
                Some(cranelift_native::REFUSED) => {
                    let text: Vec<u8> = words.iter().skip(2).map(|&b| b as u8).collect();
                    let text = String::from_utf8_lossy(&text);
                    failures.push(fail(format!(
                        "call {} refused: {text}",
                        words.get(1).copied().unwrap_or(0)
                    )));
                    continue;
                }
                other => {
                    failures.push(fail(format!("malformed answer {other:?}")));
                    continue;
                }
            }
            match cranelift_native::rebuild(&words[1..]) {
                Ok(func) => {
                    let vesper = func.display().to_string();
                    if let Some(d) = check_harness::first_difference(&t.clif, &vesper) {
                        failures.push(fail(d));
                    }
                }
                Err(why) => failures.push(fail(format!("cannot rebuild: {why}"))),
            }
        }
    }
    eprintln!(
        "cranelift-native: {} of {functions} functions the same",
        functions - failures.len()
    );
    assert!(
        functions > 0,
        "the driver built no functions through the shim"
    );
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// `vcl_function_words`' flags (crates/vesper-cranelift-sys/src/seam.rs).
mod words_flags {
    pub const SIMD: u64 = 1;
    pub const SHAPES: u64 = 2;
}
/// The pointer type code (`TyCode::I64`) the cold outliner asks the words
/// for.
const POINTER_TYPE_CODE: u64 = 4;
/// Where the pointer type's code sits in the CLIF words entry's last word.
const POINTER_TYPE_SHIFT: u32 = 32;
/// How many differing words the words differential prints around the first.
const WORDS_CONTEXT: usize = 6;

/// The first difference of two word lists, with the words around it.
fn first_word_difference(vesper: &[u64], rust: &[u64]) -> Option<String> {
    let at = (0..vesper.len().max(rust.len())).find(|&k| vesper.get(k) != rust.get(k))?;
    let from = at.saturating_sub(WORDS_CONTEXT);
    let show = |w: &[u64]| {
        w.iter()
            .skip(from)
            .take(2 * WORDS_CONTEXT)
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    };
    Some(format!(
        "word {at} of {} (Vesper) and {} (Cranelift) differs; from word {from}:\n  Vesper:    {}\n  Cranelift: {}",
        vesper.len(),
        rust.len(),
        show(vesper),
        show(rust),
    ))
}

/// Names the instructions whose shapes the two sides number differently,
/// from the shapes section at the end of both word lists.
fn shape_difference(func: &ir::Function, vesper: &[u64], rust: &[u64]) -> Option<String> {
    let n = func.dfg.num_insts();
    let tail = |w: &[u64]| w.len().checked_sub(n).map(|from| w[from..].to_vec());
    let (v, r) = (tail(vesper)?, tail(rust)?);
    let at = (0..n).find(|&k| v[k] != r[k])?;
    let text = |k: usize| {
        func.dfg
            .display_inst(ir::Inst::from_u32(k as u32))
            .to_string()
    };
    let named = |w: &[u64], id: u64| {
        (0..at)
            .find(|&k| w[k] == id)
            .map_or("nothing before it".to_string(), text)
    };
    Some(format!(
        "instruction {at} ({}) is shape {} (Vesper) and {} (Cranelift); Vesper gave shape {} to {}; Cranelift gave shape {} to {}",
        text(at),
        v[at],
        r[at],
        v[at],
        named(&v, v[at]),
        r[at],
        named(&r, r[at]),
    ))
}

/// The words of a function as Cranelift's `clif_words` writes them.
fn rust_clif_words(func: &ir::Function, flags: u64, ptr: u64) -> Vec<u64> {
    use vesper_cranelift_sys::clif_words;
    let ptr =
        (ptr != 0).then(|| vesper_cranelift_sys::codes::ty(ptr as u32).expect("a shim type code"));
    let mut bytes = clif_words::encode_with(func, flags & words_flags::SIMD != 0, ptr);
    if flags & words_flags::SHAPES != 0 {
        bytes.extend(clif_words::shapes(func));
    }
    le_words(&bytes)
}

/// Little-endian words of `bytes` (a trailing partial word is dropped).
fn le_words(bytes: &[u8]) -> Vec<u64> {
    bytes
        .as_chunks::<WORD_BYTES>()
        .0
        .iter()
        .map(|c| u64::from_le_bytes(*c))
        .collect()
}

/// The CLIF passes' words of every function the driver built through the
/// shim (SH7 step 4, #6825): `@vesper/cranelift-native` replays the trace
/// and writes the function as `clif_words::encode_with` (and `shapes`)
/// would, the same words for the function Cranelift built.
#[test]
fn cranelift_native_writes_the_same_clif_words() {
    let entry = check_harness::Package::load(CRANELIFT_NATIVE).entry("clif_words_trace", true);
    let settings = [
        (0, 0),
        (words_flags::SIMD | words_flags::SHAPES, POINTER_TYPE_CODE),
    ];
    let mut functions = 0;
    let mut failures = vec![];
    // `VESPER_WORDS_ONLY=<library>` limits a run to one library, and
    // `VESPER_WORDS_FUNCTION=<n>` to its n-th function.
    let only = std::env::var("VESPER_WORDS_ONLY").ok();
    let only_function: Option<usize> = std::env::var("VESPER_WORDS_FUNCTION")
        .ok()
        .and_then(|n| n.parse().ok());
    for (library, source) in LIBRARIES {
        if only.as_deref().is_some_and(|o| o != *library) {
            continue;
        }
        let Ok((_, record)) = rust_build_passes_on(library, source) else {
            continue;
        };
        let q = request(&record);
        vesper_cranelift_sys::trace::start();
        call(&q);
        let traced = vesper_cranelift_sys::trace::take();
        for (n, t) in traced.iter().enumerate() {
            if only_function.is_some_and(|o| o != n) {
                continue;
            }
            functions += 1;
            for (flags, ptr) in settings {
                let mut bytes: Vec<u8> = t.calls.iter().flat_map(|w| w.to_le_bytes()).collect();
                bytes.extend((flags | ptr << POINTER_TYPE_SHIFT).to_le_bytes());
                let words = entry.words(&bytes);
                let fail = |why: String| {
                    format!("{library} function {n} (flags {flags}, pointer {ptr}): {why}")
                };
                match words.first().copied() {
                    Some(cranelift_native::REPLAYED) => {}
                    other => {
                        failures.push(fail(format!("the replay answered {other:?}")));
                        continue;
                    }
                }
                let rust = rust_clif_words(&t.func, flags, ptr);
                if let Some(d) = first_word_difference(&words[1..], &rust) {
                    let shapes = flags & words_flags::SHAPES != 0;
                    let named = shapes
                        .then(|| shape_difference(&t.func, &words[1..], &rust))
                        .flatten();
                    failures.push(fail(match named {
                        Some(n) => format!("{n}\n  {d}"),
                        None => d,
                    }));
                }
            }
        }
    }
    eprintln!(
        "cranelift-native clif words: {} of {} (functions x settings) the same",
        functions * settings.len() - failures.len(),
        functions * settings.len()
    );
    assert!(
        functions > 0,
        "the driver built no functions through the shim"
    );
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// The step code that starts a new segment of the CLIF pass schedule (it
/// reads the shapes section, `native_clif_opt::STEPS`' `merge_tails`).
const MERGE_TAILS_STEP: u64 = 16;
/// How many functions' edit differences the edits differential prints.
const EDITS_REPORTED: usize = 4;
/// `apply_edits`' answer: the error code is in the low bits, the script
/// position above them (clif_apply.ves `ERROR_SHIFT`, `ERROR_MASK`).
const EDIT_ERROR_BITS: u32 = 8;
const EDIT_ERROR_MASK: u64 = (1 << EDIT_ERROR_BITS) - 1;
/// How many script words before a failing position the edits differential prints.
const EDIT_CONTEXT: usize = 24;

/// One CLIF edit script and the words Cranelift's function has after it.
struct EditStage {
    script: Vec<u64>,
    words: Vec<u64>,
}

/// The scripts the Vesper CLIF passes make for `func`, one per pass
/// segment as the Stage 2 driver runs them (packages/vesper-native-lib
/// `optimize_function`: the step schedule, then the vectorizer), each with
/// the words of the function after Cranelift's `clif_words::apply` of it.
fn clif_pass_scripts(
    func: &ir::Function,
    schedule: &[u64],
    steps: &check_harness::Entry,
    vectorize: &check_harness::Entry,
) -> Result<(Vec<EditStage>, ir::Function), String> {
    use vesper_cranelift_sys::clif_words;
    let mut g = func.clone();
    let mut stages = vec![];
    let mut k = 0;
    while k < schedule.len() {
        let mut segment = vec![];
        while let Some(&step) = schedule.get(k) {
            if step == MERGE_TAILS_STEP && !segment.is_empty() {
                break;
            }
            segment.push(step);
            k += 1;
        }
        let mut input = (segment.len() as u64).to_le_bytes().to_vec();
        for c in &segment {
            input.extend(c.to_le_bytes());
        }
        input.extend(clif_words::encode(&g, false));
        if segment[0] == MERGE_TAILS_STEP {
            input.extend(clif_words::shapes(&g));
        }
        let words = steps.words(&input);
        let (&answer, script) = words.split_first().ok_or("no answer")?;
        if answer != 1 {
            return Err(format!("steps {segment:?} are not ported"));
        }
        clif_words::apply(&mut g, script)?;
        stages.push(EditStage {
            script: script.to_vec(),
            words: le_words(&clif_words::encode(&g, true)),
        });
    }
    let answer = vectorize.words(&clif_words::encode(&g, true));
    let script = answer.get(1..).ok_or("no vectorizer answer")?;
    clif_words::apply(&mut g, script)?;
    stages.push(EditStage {
        script: script.to_vec(),
        words: le_words(&clif_words::encode(&g, true)),
    });
    Ok((stages, g))
}

/// The edit scripts of the CLIF passes (SH7 step 4, #6825): for every
/// function the driver built through the shim, the scripts the Vesper
/// passes make for it are applied by `@vesper/cranelift-native`'s
/// `apply_edits` on the function it replayed, and the function's words
/// after each script are the words Cranelift's `clif_words::apply` leaves.
#[test]
fn cranelift_native_applies_the_same_clif_edits() {
    let native = check_harness::Package::load(CRANELIFT_NATIVE).entry("clif_edits_trace", true);
    let schedule_entry = check_harness::Package::load("packages/vesper-native-clif-opt")
        .entry("clif_opt_pass_steps_words", true);
    let steps = check_harness::Package::load("packages/vesper-native-clif-opt")
        .entry("clif_opt_run_words", true);
    let vectorize = check_harness::Package::load("packages/vesper-native-vectorize")
        .entry("vectorize_words", true);
    let schedule = schedule_entry.words(&[]);
    let only = std::env::var("VESPER_WORDS_ONLY").ok();
    let mut functions = 0;
    let mut stages_checked = 0;
    let mut failures = vec![];
    for (library, source) in LIBRARIES {
        if only.as_deref().is_some_and(|o| o != *library) {
            continue;
        }
        let Ok((_, record)) = rust_build_passes_on(library, source) else {
            continue;
        };
        let q = request(&record);
        vesper_cranelift_sys::trace::start();
        call(&q);
        let traced = vesper_cranelift_sys::trace::take();
        for (n, t) in traced.iter().enumerate() {
            let fail = |why: String| format!("{library} function {n}: {why}");
            functions += 1;
            let stages = match clif_pass_scripts(&t.func, &schedule, &steps, &vectorize) {
                Ok((stages, _)) => stages,
                Err(why) => {
                    failures.push(fail(format!("Cranelift's replay of the scripts: {why}")));
                    continue;
                }
            };
            // The trace, the scripts, and the words' flags (SIMD: the
            // header every expected stage's words carry).
            let mut input: Vec<u64> = vec![t.calls.len() as u64];
            input.extend(&t.calls);
            input.push(stages.len() as u64);
            for stage in &stages {
                input.push(stage.script.len() as u64);
                input.extend(&stage.script);
            }
            input.push(words_flags::SIMD);
            let bytes: Vec<u8> = input.iter().flat_map(|w| w.to_le_bytes()).collect();
            let answer = native.words(&bytes);
            if answer.first() != Some(&cranelift_native::REPLAYED) {
                failures.push(fail(format!("the replay answered {:?}", answer.first())));
                continue;
            }
            let mut at = 1;
            for (k, stage) in stages.iter().enumerate() {
                let Some(&status) = answer.get(at) else {
                    failures.push(fail(format!("no answer for script {k}")));
                    break;
                };
                at += 1;
                if status != 0 {
                    let at = (status >> EDIT_ERROR_BITS) as usize;
                    let script = &stages[k].script;
                    failures.push(fail(format!(
                        "script {k}: apply_edits failed with code {} at word {at}; the script ends {:?} there",
                        status & EDIT_ERROR_MASK,
                        &script[at.saturating_sub(EDIT_CONTEXT)..at.min(script.len())]
                    )));
                    break;
                }
                let len = answer[at] as usize;
                let got = &answer[at + 1..at + 1 + len];
                at += 1 + len;
                stages_checked += 1;
                if let Some(d) = first_word_difference(got, &stage.words) {
                    failures.push(fail(format!("after script {k}: {d}")));
                    break;
                }
            }
        }
    }
    eprintln!(
        "cranelift-native clif edits: {stages_checked} stages of {functions} functions the same, {} functions differ",
        failures.len()
    );
    assert!(
        functions > 0,
        "the driver built no functions through the shim"
    );
    failures.truncate(EDITS_REPORTED);
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// The index the first helper of the cold outliner differential gets: the
/// functions the module has declared before it.
const FIRST_HELPER_INDEX: u64 = 3;

/// What the function words leave out of `func`, as
/// packages/vesper-cranelift-native/src/replay.ves `entity_summary` writes
/// it: the name's index, the signatures, the external functions and the
/// user names.
fn entity_summary(func: &ir::Function) -> Vec<u64> {
    use vesper_cranelift_sys::clif_words::type_code;
    let mut s = vec![match &func.name {
        ir::UserFuncName::User(u) => u64::from(u.index),
        _ => 0,
    }];
    let sigs: Vec<_> = func.dfg.signatures.values().collect();
    s.push(sigs.len() as u64);
    for sig in sigs {
        s.push(sig.params.len() as u64);
        s.extend(sig.params.iter().map(|p| type_code(p.value_type)));
        s.push(sig.returns.len() as u64);
        s.extend(sig.returns.iter().map(|p| type_code(p.value_type)));
    }
    let exts: Vec<_> = func.dfg.ext_funcs.values().collect();
    s.push(exts.len() as u64);
    for e in exts {
        match &e.name {
            ir::ExternalName::User(r) => {
                let n = &func.params.user_named_funcs()[*r];
                s.extend([0, u64::from(n.namespace), u64::from(n.index)]);
            }
            _ => s.extend([1, 0, 0]),
        }
        s.push(u64::from(e.signature.as_u32()));
        s.push(u64::from(e.colocated));
    }
    let names: Vec<_> = func.params.user_named_funcs().values().collect();
    s.push(names.len() as u64);
    s.extend(
        names
            .iter()
            .map(|n| u64::from(n.namespace) << 32 | u64::from(n.index)),
    );
    s
}

/// `[len, words..., len, summary...]` of `func`, as the replay writes it.
fn function_block(func: &ir::Function) -> Vec<u64> {
    use vesper_cranelift_sys::clif_words;
    let words = le_words(&clif_words::encode(func, true));
    let summary = entity_summary(func);
    let mut block = vec![words.len() as u64];
    block.extend(words);
    block.push(summary.len() as u64);
    block.extend(summary);
    block
}

/// The cold outliner (SH7 step 4, #6825): for every function the driver
/// built through the shim, after the CLIF passes, the Vesper outliner's
/// script is applied by `@vesper/cranelift-native`'s `outline_cold` on the
/// function it replayed and by `clif_outline::apply_outline` on Cranelift's
/// in a module that has declared [`FIRST_HELPER_INDEX`] functions. The
/// parent and every helper must have the same words, names, signatures and
/// external functions.
#[test]
fn cranelift_native_outlines_the_same_cold_regions() {
    use vesper_cranelift_sys::{clif_outline, clif_words};
    use vesper_cranelift_sys::{cranelift_module::default_libcall_names, cranelift_object};
    let native = check_harness::Package::load(CRANELIFT_NATIVE).entry("clif_outline_trace", true);
    let schedule_entry = check_harness::Package::load("packages/vesper-native-clif-opt")
        .entry("clif_opt_pass_steps_words", true);
    let steps = check_harness::Package::load("packages/vesper-native-clif-opt")
        .entry("clif_opt_run_words", true);
    let vectorize = check_harness::Package::load("packages/vesper-native-vectorize")
        .entry("vectorize_words", true);
    let outliner = check_harness::Package::load("packages/vesper-native-cold-outline")
        .entry("outline_words", true);
    let schedule = schedule_entry.words(&[]);
    let isa = x86_isa(&[]);
    let ptr = isa.pointer_type();
    let only = std::env::var("VESPER_WORDS_ONLY").ok();
    let (mut functions, mut outlined, mut helpers_made) = (0, 0, 0);
    let mut failures = vec![];
    for (library, source) in LIBRARIES {
        if only.as_deref().is_some_and(|o| o != *library) {
            continue;
        }
        let Ok((_, record)) = rust_build_passes_on(library, source) else {
            continue;
        };
        let q = request(&record);
        vesper_cranelift_sys::trace::start();
        call(&q);
        let traced = vesper_cranelift_sys::trace::take();
        for (n, t) in traced.iter().enumerate() {
            let fail = |why: String| format!("{library} function {n}: {why}");
            functions += 1;
            let (stages, after) = match clif_pass_scripts(&t.func, &schedule, &steps, &vectorize) {
                Ok(x) => x,
                Err(why) => {
                    failures.push(fail(format!("Cranelift's replay of the scripts: {why}")));
                    continue;
                }
            };
            let script = outliner.words(&clif_words::encode_with(&after, false, Some(ptr)));
            // Cranelift's side.
            let mut module = cranelift_object::ObjectModule::new(
                cranelift_object::ObjectBuilder::new(isa.clone(), "cold", default_libcall_names())
                    .expect("an object builder"),
            );
            for _ in 0..FIRST_HELPER_INDEX {
                let sig = module.make_signature();
                module
                    .declare_anonymous_function(&sig)
                    .expect("an anonymous function");
            }
            let mut parent = after.clone();
            let made = match clif_outline::apply_outline(&mut module, "f", &mut parent, &script) {
                Ok(made) => made,
                Err(why) => {
                    failures.push(fail(format!("Cranelift's outliner: {why}")));
                    continue;
                }
            };
            let mut expected = vec![made.len() as u64];
            expected.extend(function_block(&parent));
            for (_, _, helper) in made.iter().rev() {
                expected.extend(function_block(helper));
            }
            // The Vesper side: the trace, the pass scripts, the outline
            // script, the first helper's index and the words' flags.
            let mut input: Vec<u64> = vec![t.calls.len() as u64];
            input.extend(&t.calls);
            input.push(stages.len() as u64);
            for stage in &stages {
                input.push(stage.script.len() as u64);
                input.extend(&stage.script);
            }
            input.push(script.len() as u64);
            input.extend(&script);
            input.push(FIRST_HELPER_INDEX);
            input.push(words_flags::SIMD);
            let bytes: Vec<u8> = input.iter().flat_map(|w| w.to_le_bytes()).collect();
            let answer = native.words(&bytes);
            if answer.first() != Some(&cranelift_native::REPLAYED) {
                failures.push(fail(format!("the replay answered {:?}", answer.first())));
                continue;
            }
            let split = (1 + stages.len()).min(answer.len());
            let (passes, rest) = answer[1..].split_at(split - 1);
            if passes.iter().any(|&s| s != 0) || rest.is_empty() {
                failures.push(fail(format!("a pass script failed: {passes:?}")));
                continue;
            }
            if rest[0] != 0 {
                failures.push(fail(format!(
                    "outline_cold failed with code {} at word {}; Cranelift outlined {}",
                    rest[0] & EDIT_ERROR_MASK,
                    rest[0] >> EDIT_ERROR_BITS,
                    made.len()
                )));
                continue;
            }
            if let Some(d) = first_word_difference(&rest[1..], &expected) {
                failures.push(fail(format!("the outlined functions: {d}")));
                continue;
            }
            if !made.is_empty() {
                outlined += 1;
                helpers_made += made.len();
            }
        }
    }
    eprintln!(
        "cranelift-native cold outliner: {functions} functions, {outlined} outlined into {helpers_made} helpers, {} differ",
        failures.len()
    );
    assert!(
        functions > 0,
        "the driver built no functions through the shim"
    );
    failures.truncate(EDITS_REPORTED);
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    assert!(
        only.is_some() || helpers_made > 0,
        "the corpus outlines nothing, so the differential checks nothing"
    );
}

/// The target bits of @vesper/cranelift-native's machine differential
/// (packages/vesper-cranelift-native/src/machine_cfg.ves).
mod machine_target {
    pub const AARCH64: u64 = 1;
    pub const HARDWARE_FAULTS: u64 = 2;
    pub const CANONICALIZE_NANS: u64 = 4;
    pub const X86: u64 = 8;
    pub const PSHUFB: u64 = 16;
    pub const SSE41: u64 = 32;
    pub const FMA: u64 = 64;
    pub const POPCNT: u64 = 128;
    pub const ROUND: u64 = 256;
}

/// The x86-64 target the machine differential lowers for: Cranelift's
/// baseline, or with `features` enabled.
fn x86_isa(
    features: &[&str],
) -> std::sync::Arc<dyn vesper_cranelift_sys::cranelift_codegen::isa::TargetIsa> {
    use vesper_cranelift_sys::cranelift_codegen::isa;
    use vesper_cranelift_sys::cranelift_codegen::settings::{self, Configurable};
    let mut builder = isa::lookup_by_name(X86_64_LINUX).expect("an x86-64 backend");
    for feature in features {
        builder.enable(feature).expect("a known x86-64 feature");
    }
    builder
        .finish(settings::Flags::new(settings::builder()))
        .expect("an x86-64 target")
}

const X86_64_LINUX: &str = "x86_64-unknown-linux-gnu";

/// The target bits of an x86-64 ISA, as the Rust lowering reads them.
fn x86_bits(isa: &dyn vesper_cranelift_sys::cranelift_codegen::isa::TargetIsa) -> u64 {
    let flag = |name: &str| {
        isa.isa_flags()
            .iter()
            .any(|f| f.name == name && f.as_bool() == Some(true))
    };
    let mut bits = machine_target::X86;
    if isa.has_x86_pshufb_lowering() {
        bits |= machine_target::PSHUFB;
    }
    if flag("has_sse41") {
        bits |= machine_target::SSE41;
    }
    if isa.has_native_fma() && flag("has_avx") {
        bits |= machine_target::FMA;
    }
    if flag("has_popcnt") {
        bits |= machine_target::POPCNT;
    }
    if isa.has_round() {
        bits |= machine_target::ROUND;
    }
    bits
}

use vesper::native::machine::ProgramWords;

/// A machine differential target: (name, x86-64 target, AArch64, hardware
/// faults, canonical NaNs).
type MachineTarget<'a> = (
    &'a str,
    Option<&'a dyn vesper_cranelift_sys::cranelift_codegen::isa::TargetIsa>,
    bool,
    bool,
    bool,
);

/// A machine answer's program: words and the fallback's words, or `None`
/// when the Vesper lowering declined.
fn machine_program(words: &[u64]) -> Result<Option<ProgramWords>, String> {
    let mut at = words.iter().copied();
    let mut next = || at.next().ok_or("a short machine answer");
    if next()? != cranelift_native::REPLAYED {
        return Err(format!("the replay answered {words:?}"));
    }
    if next()? == 0 {
        return Ok(None);
    }
    let list = |next: &mut dyn FnMut() -> Result<u64, &'static str>| -> Result<Vec<u64>, String> {
        let _relocations = next()?;
        let n = next()?;
        (0..n).map(|_| next().map_err(String::from)).collect()
    };
    let primary = list(&mut next)?;
    let has_fallback = next()? != 0;
    let fallback = list(&mut next)?;
    Ok(Some((primary, has_fallback.then_some(fallback))))
}

/// Every function the driver built through the shim, lowered to the
/// Vesper backend's machine words by @vesper/cranelift-native
/// (src/native_machine.rs in Vesper, SH7 slice 6 step 2, #2216) for
/// several targets: the same words, fallback and declines as the Rust
/// lowering.
#[test]
fn cranelift_native_lowers_the_same_machine_words() {
    let package = check_harness::Package::load(CRANELIFT_NATIVE);
    let replay = package.entry("replay_trace", true);
    let machine = package.entry("machine_trace", true);
    let baseline = x86_isa(&[]);
    let featured = x86_isa(&["has_sse41", "has_avx", "has_fma", "has_popcnt", "has_ssse3"]);
    let targets: [MachineTarget; 5] = [
        ("x86-64 hosted", Some(&*baseline), false, true, false),
        ("x86-64 featured", Some(&*featured), false, false, true),
        ("no target", None, false, false, false),
        ("aarch64 hosted", None, true, true, false),
        ("aarch64 canonical", None, true, false, true),
    ];
    let mut compared = 0;
    let mut lowered = targets.map(|_| 0usize);
    let mut failures = vec![];
    for (library, source) in LIBRARIES {
        let Ok((_, record)) = rust_build_passes_on(library, source) else {
            continue;
        };
        let q = request(&record);
        vesper_cranelift_sys::trace::start();
        call(&q);
        let traced = vesper_cranelift_sys::trace::take();
        for (n, t) in traced.iter().enumerate() {
            let bytes: Vec<u8> = t.calls.iter().flat_map(|w| w.to_le_bytes()).collect();
            let Ok(func) = replay
                .words(&bytes)
                .get(1..)
                .ok_or_else(String::new)
                .and_then(cranelift_native::rebuild)
            else {
                failures.push(format!("{library} function {n}: cannot rebuild"));
                continue;
            };
            for (index, &(name, isa, aarch64, faults, nans)) in targets.iter().enumerate() {
                compared += 1;
                let mut bits = isa.map_or(0, x86_bits);
                if aarch64 {
                    bits |= machine_target::AARCH64;
                }
                if faults {
                    bits |= machine_target::HARDWARE_FAULTS;
                }
                if nans {
                    bits |= machine_target::CANONICALIZE_NANS;
                }
                let rust = vesper::native::machine::hosted_program_words(
                    &func, isa, aarch64, faults, nans,
                );
                let mut input = bytes.clone();
                input.extend_from_slice(&bits.to_le_bytes());
                let fail = |why: String| format!("{library} function {n} ({name}): {why}");
                let answer = machine.words(&input);
                match machine_program(&answer) {
                    Ok(vesper) if vesper == rust => {
                        if rust.is_some() {
                            lowered[index] += 1;
                        }
                    }
                    Ok(vesper) => failures.push(fail(format!(
                        "Rust {rust:?}\nVesper {vesper:?}\nanswer {answer:?}\n{}",
                        t.clif
                    ))),
                    Err(why) => failures.push(fail(why)),
                }
            }
        }
    }
    eprintln!(
        "cranelift-native machine: {} of {compared} lowerings the same ({} lowered)",
        compared - failures.len(),
        lowered.iter().sum::<usize>()
    );
    for ((name, _, _, hosted_faults, _), count) in targets.iter().zip(lowered) {
        eprintln!(
            "{name}: {count} of {} functions lowered",
            compared / targets.len()
        );
        assert!(count > 0, "no function lowered to machine words for {name}");
        if *hosted_faults {
            assert_eq!(
                count,
                compared / targets.len(),
                "hosted corpus fallback for {name}"
            );
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// The package that writes @vesper/backend-checks' input from the builder's
/// tables (#6829).
const BACKEND_CHECKS_INPUT: &str = "packages/vesper-backend-checks-input";

fn verifier_package() -> &'static check_harness::Package {
    static INPUT: OnceLock<check_harness::Package> = OnceLock::new();
    INPUT.get_or_init(|| check_harness::Package::load(BACKEND_CHECKS_INPUT))
}

/// The independent reference encodes source policy from the checked world.
/// SH7 gets only the effect checker's typed program, before native lowering.
/// Compare names by spelling, including direct callees and parameter names.
#[test]
fn backend_checks_input_capabilities_match_rust() {
    const FROM_BACKEND: u64 = 0;
    const FROM_EFFECTS: u64 = 1;
    let entry = verifier_package().entry("source_trace", true);
    let policy = vesper::native_verifiers::NativeVerifierPolicy::default();
    let requested = Default::default();
    let mode = backend_checks_input::Mode::Capabilities(&requested, &policy);
    let mut compared = 0;
    for group in [
        "capability_effects/accept",
        "capability_effects/more/accept",
        "capability_verifiers/accept",
        "capability_verifiers/reject",
    ] {
        let dir = repo().join("tests/fixtures").join(group);
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{dir:?}: {e}"))
            .map(|f| f.unwrap().path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "ves"))
            .collect();
        assert!(!files.is_empty(), "no fixtures in {dir:?}");
        files.sort();
        for file in files {
            let source = std::fs::read_to_string(&file).unwrap();
            let parsed = vesper::parser::parse(&source);
            assert!(
                parsed.diagnostics.is_empty(),
                "{file:?}: {:?}",
                parsed.diagnostics
            );
            let checked = vesper::check::check(&parsed.module);
            assert!(
                checked.diagnostics.is_empty(),
                "{file:?}: {:?}",
                checked.diagnostics
            );
            let world = &checked.world;
            let mut reference = FROM_BACKEND.to_le_bytes().to_vec();
            reference.extend(backend_checks_input::encode(
                world,
                &[],
                Some(TRIPLE),
                &mode,
                "test.ves",
                &source,
            ));
            let mut candidate = FROM_EFFECTS.to_le_bytes().to_vec();
            candidate.extend(effects_words::encode_world(world));
            let want = entry.words(&reference);
            assert!(!world.functions.is_empty(), "{file:?}: empty checker world");
            assert_eq!(want.first().copied(), Some(world.functions.len() as u64));
            assert_eq!(entry.words(&candidate), want, "{file:?}");
            compared += 1;
        }
    }
    eprintln!("SH7 source and capability policy rows: {compared} matching worlds");
}

/// Check the verdict the DetFloat audit consumes over the same builder
/// calls on both sides. A failed replay cannot count as a verifier rejection.
#[test]
fn backend_checks_input_verdicts_match_cranelift() {
    const VERDICT_OK: u64 = 0;
    const VERDICT_INVALID: u64 = 1;
    let verify = verifier_package().entry("verify_trace", true);
    let flags = cranelift_codegen::settings::Flags::new(cranelift_codegen::settings::builder());
    let mut functions = 0;
    let mut failures = vec![];
    for (library, source) in LIBRARIES {
        let (_, record) = match rust_build_passes_on(library, source) {
            Ok(built) => built,
            Err(why)
                if DROP_SLOT_REFUSED.contains(library) && why.ends_with(": frees drop slots") =>
            {
                continue;
            }
            Err(why) => panic!("{library}: failed to build reference: {why}"),
        };
        let q = request(&record);
        vesper_cranelift_sys::trace::start();
        let answer = call(&q);
        let traced = vesper_cranelift_sys::trace::take();
        assert_eq!(
            read_word(&answer, &mut 0),
            BUILT,
            "{library}: driver failed"
        );
        assert!(!traced.is_empty(), "{library}: no builder traces");
        for (n, t) in traced.iter().enumerate() {
            let bytes: Vec<u8> = t.calls.iter().flat_map(|w| w.to_le_bytes()).collect();
            let result = cranelift_codegen::verify_function(&t.func, &flags);
            let want = if result.is_ok() {
                VERDICT_OK
            } else {
                VERDICT_INVALID
            };
            let mut malformed = t.func.clone();
            let entry = malformed.layout.entry_block().expect("entry block");
            let last = malformed.layout.last_inst(entry).expect("entry terminator");
            malformed.layout.remove_inst(last);
            assert!(cranelift_codegen::verify_function(&malformed, &flags).is_err());
            let got = verify.words(&bytes);
            functions += 1;
            if got != [cranelift_native::REPLAYED, want, VERDICT_INVALID] {
                failures.push(format!(
                    "{library} function {n}: Rust {result:?}, Vesper {got:?}\n{}",
                    t.clif
                ));
            }
        }
    }
    eprintln!(
        "SH7 verifier: {} of {functions} verdict pairs the same",
        functions - failures.len()
    );
    assert!(functions > 0, "no functions verified");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// `put_text_words`' layout: the byte length, then the bytes eight to a
/// word, the last zero-padded.
fn text_words(text: &str) -> Vec<u64> {
    let mut words = vec![text.len() as u64];
    for chunk in text.as_bytes().chunks(WORD_BYTES) {
        let mut word = [0u8; WORD_BYTES];
        word[..chunk.len()].copy_from_slice(chunk);
        words.push(u64::from_le_bytes(word));
    }
    words
}

/// Every opcode the builder can make has the name, code, properties and
/// instruction format Cranelift gives it. Each (shape, op) pair is made
/// with the builder calls `rebuild` makes, so the pairs do not depend on
/// what the driver happens to emit.
#[test]
fn backend_checks_input_opcodes_match_cranelift() {
    use cranelift_codegen::ir::InstructionData;
    let rows = verifier_package().entry("opcode_rows", true);
    let pairs = cranelift_native::shape_ops();
    let input: Vec<u8> = pairs
        .iter()
        .flat_map(|&(shape, op)| [shape, op])
        .flat_map(u64::to_le_bytes)
        .collect();
    let got = rows.words(&input);
    let mut at = 0;
    let mut failures = vec![];
    for (shape, op) in pairs {
        let (func, inst) = cranelift_native::single_instruction(shape, op)
            .unwrap_or_else(|e| panic!("shape {shape} op {op}: {e}"));
        let data: &InstructionData = &func.dfg.insts[inst];
        let opcode = data.opcode();
        let mut want = text_words(&opcode.to_string());
        want.extend([
            backend_checks_input::op_code(opcode),
            backend_checks_input::op_flags(opcode),
            backend_checks_input::format_code(data),
        ]);
        let have = got.get(at..at + want.len()).unwrap_or(&[]);
        if have != want.as_slice() {
            failures.push(format!(
                "shape {shape} op {op} ({opcode}): Rust {want:?}, Vesper {have:?}"
            ));
        }
        at += want.len();
    }
    assert_eq!(at, got.len(), "Vesper answered more rows than were asked");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Every function the driver built through the shim, replayed through
/// @vesper/cranelift-native's builder: the CLIF section of the harness
/// input written from its tables is the one `backend_checks_input::clif`
/// writes for the function Cranelift holds (the replay's words, rebuilt),
/// string table and words.
#[test]
fn backend_checks_input_clif_matches_the_cranelift_encoder() {
    let replay = check_harness::Package::load(CRANELIFT_NATIVE).entry("replay_trace", true);
    let section = verifier_package().entry("clif_trace", true);
    let mut functions = 0;
    let mut failures = vec![];
    for (library, source) in LIBRARIES {
        let Ok((_, record)) = rust_build_passes_on(library, source) else {
            continue;
        };
        let q = request(&record);
        vesper_cranelift_sys::trace::start();
        call(&q);
        let traced = vesper_cranelift_sys::trace::take();
        for (n, t) in traced.iter().enumerate() {
            let bytes: Vec<u8> = t.calls.iter().flat_map(|w| w.to_le_bytes()).collect();
            let words = replay.words(&bytes);
            if words.first() != Some(&cranelift_native::REPLAYED) {
                // `cranelift_native_builds_the_same_functions` reports it.
                continue;
            }
            functions += 1;
            let fail = |why: String| format!("{library} function {n}: {why}");
            let Ok(func) = cranelift_native::rebuild(&words[1..]) else {
                continue;
            };
            let mut encoder = backend_checks_input::Enc::new();
            backend_checks_input::clif(&mut encoder, &func);
            let want: Vec<u64> = encoder
                .finish()
                .chunks(WORD_BYTES)
                .map(|c| u64::from_le_bytes(c.try_into().expect("whole words")))
                .collect();
            let got = section.words(&bytes);
            if got.first() != Some(&cranelift_native::REPLAYED) {
                failures.push(fail(format!(
                    "the section replay answered {:?}",
                    got.first()
                )));
                continue;
            }
            if got[1..] != want[..] {
                let at = got[1..]
                    .iter()
                    .zip(&want)
                    .position(|(a, b)| a != b)
                    .unwrap_or(got.len().min(want.len() + 1) - 1);
                failures.push(fail(format!(
                    "word {at} of {} (Rust) / {} (Vesper): Rust {:?}, Vesper {:?}",
                    want.len(),
                    got.len() - 1,
                    want.get(at),
                    got.get(at + 1)
                )));
            }
        }
    }
    eprintln!(
        "backend-checks-input: {} of {functions} functions the same",
        functions - failures.len()
    );
    assert!(
        functions > 0,
        "the driver built no functions through the shim"
    );
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
