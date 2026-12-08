//! `vesper run` of a package with `.vsys` imports in Vesper (claim #6632,
//! slice 4 of #6504): `@vesper/run`'s foreign-call stop and marshalling
//! (packages/vesper-run/src/foreign.ves) and `@vesper/run-host`'s `dlsym`
//! host (packages/vesper-run-host) against the Rust evaluator's
//! `ForeignChecked::evaluate` over `EvalHost`
//! (src/ffi_lowering/eval_host.rs).
//!
//! The programs call libc through a `.vsys` library: scalars, C strings
//! (and the refusal of one with a NUL byte), `errno` results, optional C
//! string results, `inout` slices, a wire struct out pointer, `FILE*`
//! handles, a variadic call and the calls the evaluator refuses (a float).
//! Rust runs each by its host binding every function with `dlsym`; the
//! Vesper evaluator is JIT-compiled with the Rust compiler (the harness's
//! `Entry`) and reaches libc through its own host, so the two share only the
//! input words. Each must print the same value or fail with the same error
//! under every config.
#[path = "common/check_harness.rs"]
mod check_harness;
#[path = "common/check_words.rs"]
mod check_words;
#[path = "common/ir_words.rs"]
mod ir_words;
#[path = "common/run_words.rs"]
mod run_words;

use check_harness::{Entry, repo};
use run_words::{Answer, decode, program, run_input};
use std::ffi::{CString, c_void};
use std::sync::OnceLock;
use vesper::ffi_lowering::{self, EvalHost, ForeignChecked, Handler, Imports, is_foreign_effect};

/// The environment variable `env_hit` reads and the text it holds.
const PROBE_VARIABLE: &str = "VESPER_RUN_VSYS_PROBE";
const PROBE_TEXT: &str = "hello";

/// (optimize, fuel) of each run.
const CONFIGS: &[(bool, u64)] = &[
    (true, 10_000_000),
    (false, 10_000_000),
    (true, 40),
    (true, 9),
];

/// Bytes of one word of the test entry's input.
const WORD_BYTES: usize = 8;

fn target() -> (&'static str, &'static str) {
    if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        ("aarch64-unknown-linux-gnu", "aapcs64")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        ("aarch64-apple-darwin", "darwin64")
    } else {
        ("x86_64-unknown-linux-gnu", "sysv64")
    }
}

/// The libc library the programs import.
fn library() -> String {
    let (t, a) = target();
    format!(
        "sys library Libc (target = \"{t}\", abi = \"{a}\", link = \"dynamic\", name = \"c\", \
         artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\") {{
    linear extern type File;
    wire struct Fds {{ rd: i32, wr: i32 }}
    fn abs(x: i32) -> ForeignVal[i32];
    fn toupper(c: i32) -> ForeignVal[i32];
    fn strlen(nocapture in s: CStr) -> ForeignVal[u64];
    fn getenv(nocapture in name: CStr) -> ForeignVal[Option[CStr]];
    fn close(fd: i32) -> ForeignVal[i32] errno;
    fn pipe(nocapture out fds: Fds) -> ForeignVal[i32] errno;
    fn write(fd: i32, nocapture in buf: CSlice[u8]) -> ForeignVal[i64] errno;
    fn read(fd: i32, nocapture inout buf: CSlice[u8]) -> ForeignVal[i64] errno;
    fn fopen(nocapture in path: CStr, nocapture in mode: CStr) -> ForeignVal[Option[File]] errno;
    fn fgetc(inout f: File) -> ForeignVal[i32];
    fn fclose(sink f: File) -> ForeignVal[i32];
    fn snprintf(nocapture inout buf: CSlice[u8], nocapture in format: CStr, ..., a: i64, b: i64) -> ForeignVal[i32];
    fn sqrt(x: f64) -> ForeignVal[f64];
}}\n"
    )
}

const SOURCE: &str = "
fn sum(in s: Slice[u8], n: u64) -> u64 {
    let mut i: u64 = 0;
    let mut t: u64 = 0;
    loop {
        if i >= n { break; }
        match s.try_get(i) {
            Option::Some(c) => { t = wrapping_add(t, wrapping_u64(c)); },
            Option::None => {},
        }
        i = wrapping_add(i, 1);
    }
    t
}

pub fn abs_of_negative() -> i32 eff [Ffi[Libc]] { Libc::abs(0 - 5) }

pub fn upper() -> i32 eff [Ffi[Libc]] { Libc::toupper(97) }

pub fn length() -> u64 eff [Ffi[Libc]] {
    match Libc::strlen(in \"hello world\".as_bytes()) {
        Result::Ok(n) => n,
        Result::Err(_) => 999,
    }
}

pub fn refused_nul() -> u64 eff [Ffi[Libc]] {
    match Libc::strlen(in \"ab\\0cd\".as_bytes()) {
        Result::Ok(n) => n,
        Result::Err(e) => wrapping_add(1000, e.raw),
    }
}

pub fn env_hit() -> u64 eff [Ffi[Libc]] {
    match Libc::getenv(in \"VESPER_RUN_VSYS_PROBE\".as_bytes()) {
        Result::Ok(Option::Some(s)) => wrapping_add(wrapping_mul(s.len(), 1000), sum(in s.as_slice(), s.len())),
        Result::Ok(Option::None) => 1,
        Result::Err(_) => 2,
    }
}

pub fn env_miss() -> u64 eff [Ffi[Libc]] {
    match Libc::getenv(in \"VESPER_RUN_VSYS_NO_SUCH_VARIABLE\".as_bytes()) {
        Result::Ok(Option::Some(_)) => 1,
        Result::Ok(Option::None) => 7,
        Result::Err(_) => 2,
    }
}

pub fn close_of_a_bad_descriptor() -> u64 eff [Ffi[Libc]] {
    let (r, e) = Libc::close(0 - 1);
    wrapping_add(wrapping_mul(wrapping_u64(e), 1000), wrapping_u64(wrapping_add(r, 1)))
}

pub fn pipe_round_trip() -> u64 eff [Ffi[Libc]] {
    let mut fds = Fds { rd: 0, wr: 0 };
    let (made, _e) = Libc::pipe(inout fds);
    let (written, _w) = Libc::write(fds.wr, in \"hello\".as_bytes());
    let mut buf: ChunkSeq[u8] = ChunkSeq::new[u8]();
    buf.resize(8, 0);
    let (got, _r) = Libc::read(fds.rd, inout buf.as_slice_mut());
    let c1 = Libc::close(fds.rd);
    let c2 = Libc::close(fds.wr);
    wrapping_add(wrapping_mul(wrapping_u64(got), 100000), sum(in buf.as_slice(), 8))
}

pub fn handle_round_trip() -> i32 eff [Ffi[Libc]] {
    match Libc::fopen(in \"/dev/null\".as_bytes(), in \"r\".as_bytes()) {
        Result::Ok((Option::Some(f), _e)) => {
            let mut f = f;
            let c = Libc::fgetc(inout f);
            let _closed = Libc::fclose(sink f);
            c
        },
        Result::Ok((Option::None, _e)) => 7,
        Result::Err(_) => 8,
    }
}

pub fn variadic() -> u64 eff [Ffi[Libc]] {
    let mut buf: ChunkSeq[u8] = ChunkSeq::new[u8]();
    buf.resize(32, 0);
    match Libc::snprintf(inout buf.as_slice_mut(), in \"%ld:%ld\".as_bytes(), 4321, 98) {
        Result::Ok(n) => wrapping_add(wrapping_mul(wrapping_u64(n), 1000000), sum(in buf.as_slice(), 32)),
        Result::Err(_) => 1,
    }
}

pub fn float_call() -> f64 eff [Ffi[Libc]] { Libc::sqrt(2.0) }
";

const ENTRIES: &[&str] = &[
    "abs_of_negative",
    "upper",
    "length",
    "refused_nul",
    "env_hit",
    "env_miss",
    "close_of_a_bad_descriptor",
    "pipe_round_trip",
    "handle_round_trip",
    "variadic",
    "float_call",
];

/// The address of C function `name` of the process.
fn process_symbol(name: &str) -> *const u8 {
    let name = CString::new(name).unwrap();
    // SAFETY: `name` is terminated; RTLD_DEFAULT searches the process.
    let address: *mut c_void = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    assert!(!address.is_null(), "no symbol {name:?}");
    address as *const u8
}

/// The host symbols the Rust evaluator binds: every function of `imports`
/// that is not a callback type's.
fn eval_symbols(imports: &Imports) -> Vec<(String, *const u8)> {
    let mut out: Vec<(String, *const u8)> = vec![];
    for (library, _) in imports.libraries() {
        for f in library.functions().iter().filter(|f| !f.is_indirect()) {
            if !out.iter().any(|(n, _)| n == f.link_symbol()) {
                out.push((f.link_symbol().to_owned(), process_symbol(f.link_symbol())));
            }
        }
    }
    out
}

fn imports() -> Imports {
    let mut imports = Imports::new();
    imports.add(&library(), Handler::Direct).unwrap();
    imports
}

fn checked(imports: &Imports) -> ForeignChecked {
    ffi_lowering::check_source(SOURCE, imports).unwrap_or_else(|e| panic!("{e}"))
}

/// The Rust evaluator's answer.
fn rust_answer(
    c: &ForeignChecked,
    imports: &Imports,
    entry: &str,
    optimize: bool,
    fuel: u64,
) -> Answer {
    let symbols = eval_symbols(imports);
    let symbols: Vec<(&str, *const u8)> = symbols.iter().map(|(n, a)| (n.as_str(), *a)).collect();
    let host = EvalHost::new(imports, &symbols).unwrap_or_else(|e| panic!("{e}"));
    match c.evaluate_with_options(entry, Some(fuel), optimize, |call| host.call(call)) {
        Ok(v) => Answer::Value(v.to_string()),
        Err(e) => Answer::Error(e.to_string()),
    }
}

/// The test entry (the Vesper evaluator over its host), compiled once.
fn host_entry() -> &'static Entry {
    static E: OnceLock<Entry> = OnceLock::new();
    E.get_or_init(|| {
        // Outside tests/fixtures: the corpus differentials walk every package
        // there, and a new one shifts their sampling.
        let assembled = vesper::packages::load(&repo().join("tests/run_vsys_host")).unwrap();
        assert!(
            assembled.ok(),
            "{:?} {:?}",
            assembled.diagnostics,
            assembled.manifest_errors
        );
        let imports = assembled.imports(None).unwrap();
        let checked = ffi_lowering::check_module(&assembled.module, &imports)
            .unwrap_or_else(|e| panic!("{e}"));
        let shown: Vec<_> = checked
            .checked
            .diagnostics
            .iter()
            .map(|d| assembled.sources.localize(d))
            .collect();
        assert!(checked.checked.diagnostics.is_empty(), "{shown:?}");
        let symbols: Vec<(&str, *const u8)> = [
            "dlopen", "dlsym", "malloc", "free", "memcpy", "bcopy", "strlen", "labs",
        ]
        .iter()
        .map(|n| (*n, process_symbol(n)))
        .collect();
        Entry(
            checked
                .word_function("run_vsys_words", &symbols, true)
                .unwrap_or_else(|e| panic!("{e}")),
        )
    })
}

/// The libraries' words (`begin_foreign`): a count, then per library its
/// handler tier, the byte length of its canonical descriptor and the bytes
/// padded to words.
fn library_words(imports: &Imports) -> Vec<u64> {
    let mut words = vec![imports.libraries().count() as u64];
    for (library, handler) in imports.libraries() {
        let bytes = library.canonical_bytes();
        words.push(match handler {
            Handler::Direct => 0,
            Handler::IsolatedMpk => 1,
        });
        words.push(bytes.len() as u64);
        for chunk in bytes.chunks(WORD_BYTES) {
            let mut word = [0u8; WORD_BYTES];
            word[..chunk.len()].copy_from_slice(chunk);
            words.push(u64::from_le_bytes(word));
        }
    }
    words
}

/// The Vesper evaluator's answer.
fn vesper_answer(
    c: &ForeignChecked,
    imports: &Imports,
    entry: &str,
    optimize: bool,
    fuel: u64,
) -> Answer {
    // `evaluate_with_options` hands the host one-shot external effects.
    let mut world = c.world().clone();
    for (name, effect) in world.effects.iter_mut() {
        if is_foreign_effect(name) {
            effect.linear = true;
        }
    }
    let program = match program(&world, optimize) {
        Ok(p) => p,
        Err(e) => return Answer::Error(format!("Codegen: {e}")),
    };
    let Some(input) = run_input(&world, &program, entry, fuel) else {
        return Answer::Declined("a type check-data cannot encode".into());
    };
    let mut bytes = (input.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(&input);
    bytes.resize(
        WORD_BYTES + input.len().div_ceil(WORD_BYTES) * WORD_BYTES,
        0,
    );
    for w in library_words(imports) {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    decode(&host_entry().words(&bytes))
}

#[test]
fn run_over_libc_matches_rust() {
    if !cfg!(all(
        unix,
        any(target_arch = "x86_64", target_arch = "aarch64")
    )) {
        return;
    }
    // SAFETY: set once before any thread reads it.
    unsafe { std::env::set_var(PROBE_VARIABLE, PROBE_TEXT) };
    let imports = imports();
    let c = checked(&imports);
    let mut diffs = vec![];
    let mut ran = 0usize;
    let mut declined = vec![];
    for entry in ENTRIES {
        for &(optimize, fuel) in CONFIGS {
            let rust = rust_answer(&c, &imports, entry, optimize, fuel);
            match vesper_answer(&c, &imports, entry, optimize, fuel) {
                Answer::Declined(why) => declined.push(format!("{entry}: {why}")),
                vesper => {
                    ran += 1;
                    if vesper != rust {
                        diffs.push(format!(
                            "{entry} (optimize {optimize}, fuel {fuel}):\n  rust:   {rust:?}\n  vesper: {vesper:?}"
                        ));
                    }
                }
            }
        }
    }
    eprintln!("run over libc: {ran} runs, {} declined", declined.len());
    for d in &declined {
        eprintln!("  declined {d}");
    }
    assert!(
        diffs.is_empty(),
        "{} differ:\n{}",
        diffs.len(),
        diffs.join("\n")
    );
    assert!(declined.is_empty(), "declined: {declined:?}");
    assert_eq!(ran, ENTRIES.len() * CONFIGS.len());
}
