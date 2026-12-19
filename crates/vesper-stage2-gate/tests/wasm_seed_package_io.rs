//! The standard I/O libraries (`.vsys` `StdEnv` of @vesper-std/env and
//! `StdFs` of @vesper-std/fs) in `@vesper/wasm-backend`, lowered over WASI
//! 0.2 (packages/vesper-wasm-backend/src/host.ves), and Stage 2 run as a
//! library and under the seed's C runner. Stage A (the current
//! `@vesper/stage2`, built by the committed seed) builds every program, and
//! Wasmtime runs it with fresh preopened directories, arguments and
//! environment variables. The recorded answers come from the reference
//! compiler (the Rust compiler at the `rust-compiler-final` tag): the
//! file-system programs' from its native host (the JIT bound to the
//! reference `vstd_fs_*` host, on Linux, whose errnos the shim reports) and
//! the heap programs' from its evaluator.
#[path = "support/goldens.rs"]
mod goldens;
mod support;
#[path = "support/vwasm.rs"]
mod vwasm;

use std::path::{Path, PathBuf};
use support::programs::{absolute_preopen, build, guest_name, manifest};
use support::{Ctx, ENTRY_INTERFACE, fresh, repo, run, with_large_stack};
use vwasm::build_runner;

/// The `@vesper-std` libraries of a program over `StdFs`.
const FS: &[&str] = &["fs"];
/// The `@vesper-std` libraries of a program over `StdEnv`.
const ENV: &[&str] = &["env"];

/// Stage A's component for the program `src` over the `@vesper-std`
/// libraries `std_libs`, or a panic naming `stem`.
fn build_std(stem: &str, std_libs: &[&str], src: &str) -> Vec<u8> {
    build(stem, &manifest(stem, std_libs, &[]), src)
        .unwrap_or_else(|e| panic!("stage A on {stem}: {e}"))
}

fn with_base(src: &str, base: &str) -> String {
    src.replace("BASE", base)
}

/// The fold the file-system programs use (`mix` in the probes of tests/wasm-probes/package-io-fs).
fn mix(a: u64, x: u64) -> u64 {
    a.wrapping_mul(1000003).wrapping_add(x)
}

/// `sum` of those probes over every byte of `b`.
fn sum(b: &[u8]) -> u64 {
    b.iter()
        .fold(0u64, |t, &x| t.wrapping_mul(31).wrapping_add(x as u64))
}

/// What every `@vesper-std` probe below returns when all its checks pass.
const PROBE_OK: u64 = 42;

/// @vesper-std/env's arguments, variables and refused directories under WASI.
const STD_ENV_MAIN: &str = r#"use @vesper-std/env::{
    arg, arg_count, current_dir, current_exe_bytes, os, var, var_at_bytes, var_count,
};
use @vesper-std/fs::{IoError, unsupported};

fn eq_bytes(in a: Slice[u8], in b: Slice[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for i in 0..a.len() {
        let ba = match a.try_get(i) {
            Option::Some(v) => v,
            Option::None => 0,
        };
        let bb = match b.try_get(i) {
            Option::Some(v) => v,
            Option::None => 1,
        };
        if ba != bb {
            return false;
        }
    }
    true
}

fn opt_str_is(in opt: Option[String], in want: Str) -> bool {
    match opt {
        Option::Some(s) => eq_bytes(in s.as_bytes(), in want.as_bytes()),
        Option::None => false,
    }
}

fn run_ops() -> u64 eff [Ffi[StdEnv], Fail[IoError]] {
    if os() != 0 {
        return 1;
    }
    if arg_count() != 2 {
        return 2;
    }
    if !opt_str_is(in arg(0), in "vesper") || !opt_str_is(in arg(1), in "--check") {
        return 3;
    }
    let past_arg = match arg(2) {
        Option::Some(_) => false,
        Option::None => true,
    };
    if !past_arg {
        return 4;
    }
    if var_count() != 2 {
        return 5;
    }
    if !opt_str_is(in var(in "VESPER_MODE"), in "wasi") {
        return 6;
    }
    let missing_var = match var(in "VESPER_UNSET") {
        Option::Some(_) => false,
        Option::None => true,
    };
    if !missing_var {
        return 7;
    }
    let has_kv = match var_at_bytes(0) {
        Option::Some(b) => b.len() > 0,
        Option::None => false,
    };
    if !has_kv {
        return 8;
    }
    let cwd_err = handle Fail[IoError] in {
        let _ = current_dir();
        0
    } with {
        return v => v,
        raise(e, _k) => if e.kind == unsupported() { 1 } else { 2 },
    };
    if cwd_err != 1 {
        return 9;
    }
    let exe_err = handle Fail[IoError] in {
        let _ = current_exe_bytes();
        0
    } with {
        return v => v,
        raise(e, _k) => if e.kind == unsupported() { 1 } else { 2 },
    };
    if exe_err != 1 {
        return 10;
    }
    42
}

pub fn main() -> u64 eff [Ffi[StdEnv]] {
    handle Fail[IoError] in {
        run_ops()
    } with {
        return v => v,
        raise(e, _k) => wrapping_add(1_000_000, widen_u64(e.kind)),
    }
}
"#;

#[test]
fn std_env_high_level_ops_work_under_wasi() {
    with_large_stack(|| {
        let component = build_std("std-env-high-level", &["env", "fs"], STD_ENV_MAIN);
        let ctx = Ctx {
            args: vec!["vesper", "--check"],
            env: vec![("VESPER_MODE", "wasi"), ("PWD", "/work")],
            ..Ctx::default()
        };
        assert_eq!(run(&component, &ctx).expect("run std_env probe"), PROBE_OK);
    });
}

#[test]
fn env_package_selects_wasi_arguments() {
    with_large_stack(|| {
        let component = build_std(
            "wasi-env",
            ENV,
            "use @vesper-std/env::{arg_count};\nfn main() -> u64 eff [Ffi[StdEnv]] { arg_count() }",
        );
        let ctx = Ctx {
            args: vec!["seed", "input"],
            ..Ctx::default()
        };
        assert_eq!(run(&component, &ctx).unwrap(), 2);
    });
}

/// `fold` over each argument, environment variable and the working
/// directory, through the raw `StdEnv` imports.
const ARGUMENTS_MAIN: &str = r#"
fn mix(acc: u64, x: u64) -> u64 { wrapping_add(wrapping_mul(acc, 1000003), x) }
fn sum(in b: Slice[u8], n: u64) -> u64 {
    let mut t: u64 = 0;
    for i in 0..n {
        match b.try_get(i) {
            Option::Some(x) => { t = wrapping_add(wrapping_mul(t, 31), widen_u64(x)); },
            Option::None => {},
        }
    }
    t
}
fn zeros(n: u64) -> ChunkSeq[u8] {
    let mut b = ChunkSeq::new[u8]();
    for _i in 0..n { b.push(0); }
    b
}
fn fold(n: i64, in b: ChunkSeq[u8]) -> u64 {
    if n < 0 { 12345 } else {
        let len = wrapping_u64(n);
        if len > b.len() { mix(len, 54321) } else { mix(len, sum(b.as_slice(), len)) }
    }
}
fn main() -> u64 eff [Ffi[StdEnv]] {
    let mut acc = StdEnv::vstd_env_arg_count();
    let mut buf = zeros(16);
    for i in 0..4 {
        let n = StdEnv::vstd_env_arg(i, inout buf.as_slice_mut());
        acc = mix(acc, fold(n, buf));
    }
    let mut small = zeros(2);
    acc = mix(acc, fold(StdEnv::vstd_env_arg(1, inout small.as_slice_mut()), small));
    acc = mix(acc, StdEnv::vstd_env_var_count());
    acc = mix(acc, fold(StdEnv::vstd_env_var(in "HOME".as_bytes(), inout buf.as_slice_mut()), buf));
    acc = mix(acc, fold(StdEnv::vstd_env_var(in "MISSING".as_bytes(), inout buf.as_slice_mut()), buf));
    acc = mix(acc, fold(StdEnv::vstd_env_var(in "A=B".as_bytes(), inout buf.as_slice_mut()), buf));
    acc = mix(acc, fold(StdEnv::vstd_env_var(in "".as_bytes(), inout buf.as_slice_mut()), buf));
    acc = mix(acc, fold(StdEnv::vstd_env_var_at(1, inout buf.as_slice_mut()), buf));
    acc = mix(acc, fold(StdEnv::vstd_env_var_at(7, inout buf.as_slice_mut()), buf));
    let mut err: u64 = 0;
    acc = mix(acc, fold(StdEnv::vstd_env_current_dir(inout buf.as_slice_mut(), inout err), buf));
    acc = mix(acc, err);
    mix(acc, widen_u64(StdEnv::vstd_env_os()))
}"#;

/// No initial directory under WASI: `Unsupported` as the shim's error word.
const UNSUPPORTED: u64 = 11;
/// `fold` of an absent value.
const ABSENT: u64 = 12345;
/// `fold` of a value longer than its buffer.
const TOO_LONG: u64 = 54321;
/// The buffer `ARGUMENTS_MAIN` reads values into.
const ARGUMENT_BUFFER: usize = 16;
/// The short buffer it reads one argument into.
const SHORT_BUFFER: usize = 2;
/// The arguments it reads, one past the three the context gives.
const ARGUMENTS_READ: usize = 4;
/// The variables it asks for that the context does not set.
const MISSING_VARS_READ: usize = 3;

#[test]
fn arguments_and_environment_come_from_wasi() {
    with_large_stack(|| {
        let component = build_std("arguments", ENV, ARGUMENTS_MAIN);
        let ctx = Ctx {
            args: vec!["seed", "build", "src/lib.ves"],
            env: vec![("PATH", "/bin"), ("HOME", "/home/v"), ("LANG", "C")],
            ..Ctx::default()
        };
        // The same fold over the context's values.
        let fold = |v: Option<&[u8]>, cap: usize| match v {
            None => ABSENT,
            Some(b) if b.len() > cap => mix(b.len() as u64, TOO_LONG),
            Some(b) => mix(b.len() as u64, sum(b)),
        };
        let mut want = ctx.args.len() as u64;
        for i in 0..ARGUMENTS_READ {
            want = mix(
                want,
                fold(ctx.args.get(i).map(|a| a.as_bytes()), ARGUMENT_BUFFER),
            );
        }
        want = mix(want, fold(Some(b"build"), SHORT_BUFFER));
        want = mix(want, ctx.env.len() as u64);
        want = mix(want, fold(Some(b"/home/v"), ARGUMENT_BUFFER));
        for _ in 0..MISSING_VARS_READ {
            want = mix(want, ABSENT);
        }
        want = mix(want, fold(Some(b"HOME=/home/v"), ARGUMENT_BUFFER));
        want = mix(want, ABSENT);
        want = mix(want, ABSENT);
        want = mix(want, UNSUPPORTED);
        want = mix(want, 0);
        assert_eq!(run(&component, &ctx).expect("run"), want);
    });
}

/// The driver of `front_end_parses_under_wasmtime_and_vwasm`: for `BASE/in<i>.ves`,
/// i = 0, 1, ... until one is missing, writes `@vesper/front`'s parse tables
/// as little-endian words to `BASE/out<i>.bin`, and returns the file count.
const FRONT_MAIN: &str = r#"use @vesper/front::{ parse_tables };
use @vesper-std/fs::{ IoError, exists, read_string, write };

fn name(in stem: Str, i: u64, in ext: Str) -> String {
    let mut s = String::new();
    s.push_str("BASE/");
    s.push_str(stem);
    let mut digits = ChunkSeq::new[u8]();
    let mut n = i;
    loop {
        digits.push(wrapping_u8(wrapping_add(48, n % 10)));
        n = n / 10;
        if n == 0 { break; }
    }
    let mut k = digits.len();
    loop {
        if k == 0 { break; }
        k = wrapping_sub(k, 1);
        match digits.try_get(k) {
            Option::Some(d) => { let b = s.push_char(widen_u32(d)); },
            Option::None => {},
        }
    }
    s.push_str(ext);
    s
}

fn one(i: u64) -> u64 eff [Ffi[StdFs], Fail[IoError]] {
    let src = read_string(name("input", i, ".ves"));
    let t = parse_tables(src);
    let mut r#out = ChunkSeq::new[u8]();
    for j in 0..t.len() {
        match t.try_get(j) {
            Option::Some(w) => {
                r#out.push(wrapping_u8(w & 255));
                r#out.push(wrapping_u8((w >> 8) & 255));
                r#out.push(wrapping_u8((w >> 16) & 255));
                r#out.push(wrapping_u8((w >> 24) & 255));
                r#out.push(wrapping_u8((w >> 32) & 255));
                r#out.push(wrapping_u8((w >> 40) & 255));
                r#out.push(wrapping_u8((w >> 48) & 255));
                r#out.push(wrapping_u8((w >> 56) & 255));
            },
            Option::None => {},
        }
    }
    write(name("output", i, ".bin"), r#out.as_slice());
    t.len()
}

// A tail call, not a loop: the wasm heap is a bump heap that is reclaimed
// only at self tail calls, so each file's garbage goes before the next.
fn all(i: u64) -> u64 eff [Ffi[StdFs], Fail[IoError]] {
    if !exists(name("input", i, ".ves")) { return i; }
    let n = one(i);
    all(wrapping_add(i, 1))
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        all(0)
    } with {
        return n => n,
        raise(e, k) => wrapping_add(18446744073709551000, widen_u64(e.kind)),
    }
}
"#;

/// The corpus `front_end_parses_under_wasmtime_and_vwasm` parses.
fn front_corpus() -> Vec<std::path::PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .expect("corpus dir")
            .map(|e| e.expect("entry").path())
            .collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|e| e == "ves") {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    for d in ["examples", "packages/vesper-front/src"] {
        walk(&repo().join(d), &mut out);
    }
    out
}

/// The recorded digests of `@vesper/front`'s parse tables: what the native
/// run of the same package gives under the reference compiler, for each
/// corpus file.
const FRONT_TABLES_GOLDEN: &str =
    "crates/vesper-stage2-gate/goldens/wasm_seed/front-parse-tables.digests";
/// The first line of that file.
const DIGESTS_FORMAT_LINE: &str = "#vesper-digests v1";
/// The corpus changes with every edit of an example or of the front end's own
/// sources, so a row names the digest of the source it was recorded for and
/// binds only a file that still has that source. The fewest files that must
/// still match, or the recording has gone stale.
const MIN_FRONT_TABLES_BOUND: usize = 15;
/// Fields of a row: the file, the digest of its source and of its tables.
const DIGEST_ROW_FIELDS: usize = 3;

/// `blake3:<hex>:<length>` of `bytes`.
fn digest_field(bytes: &[u8]) -> String {
    format!("blake3:{}:{}", blake3::hash(bytes).to_hex(), bytes.len())
}

/// `path` relative to the repository, with `/` separators.
fn repo_relative(path: &Path) -> String {
    let relative = path.strip_prefix(repo()).expect("a path in the repository");
    relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Compares the parse tables of each corpus file (`BASE/output<i>.bin`) with
/// the recorded digests. A file whose source changed since the recording is
/// not bound; with `VESPER_GOLDEN_BLESS=1` every file's tables are recorded.
fn check_front_tables(corpus: &[PathBuf], base: &Path) {
    let golden_path = repo().join(FRONT_TABLES_GOLDEN);
    let rows: Vec<(String, String, String)> = corpus
        .iter()
        .enumerate()
        .map(|(i, source)| {
            let tables = std::fs::read(base.join(format!("output{i}.bin"))).expect("parse tables");
            let text = std::fs::read(source).expect("corpus source");
            (
                repo_relative(source),
                digest_field(&text),
                digest_field(&tables),
            )
        })
        .collect();
    if std::env::var(goldens::BLESS_ENV).is_ok_and(|v| v != "0") {
        let mut header = vec![DIGESTS_FORMAT_LINE.to_string()];
        if let Ok(old) = std::fs::read_to_string(&golden_path) {
            header.extend(
                old.lines()
                    .filter(|l| l.starts_with('#') && *l != DIGESTS_FORMAT_LINE)
                    .map(str::to_string),
            );
        }
        let mut text = header.join("\n");
        text.push('\n');
        let mut sorted = rows.clone();
        sorted.sort();
        for (path, source, tables) in &sorted {
            text.push_str(&format!("{path}\t{source}\t{tables}\n"));
        }
        std::fs::create_dir_all(golden_path.parent().unwrap()).unwrap();
        std::fs::write(&golden_path, text).unwrap();
        eprintln!("{}: {} rows recorded", golden_path.display(), sorted.len());
        return;
    }
    let text = std::fs::read_to_string(&golden_path)
        .unwrap_or_else(|e| panic!("{}: {e}", golden_path.display()));
    let mut recorded = std::collections::BTreeMap::new();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), DIGEST_ROW_FIELDS, "{line}");
        recorded.insert(fields[0], (fields[1], fields[2]));
    }
    let (mut bound, mut wrong) = (0usize, Vec::new());
    for (path, source, tables) in &rows {
        let Some((recorded_source, recorded_tables)) = recorded.get(path.as_str()) else {
            continue;
        };
        if recorded_source != source {
            continue;
        }
        bound += 1;
        if recorded_tables != tables {
            wrong.push(format!("{path}: {tables}, recorded {recorded_tables}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "the wasm parse tables differ from the native run's recorded ones (bless with {}=1 \
         only when the front end's behaviour changed on purpose):\n{}",
        goldens::BLESS_ENV,
        wrong.join("\n")
    );
    assert!(
        bound >= MIN_FRONT_TABLES_BOUND,
        "only {bound} corpus files still match the recording"
    );
}

/// The fewest corpus files `front_end_parses_under_wasmtime_and_vwasm`
/// parses.
const MIN_FRONT_CORPUS: usize = 10;

/// A compiler package built to wasm. A package over
/// `@vesper/front` and `@vesper-std/fs` reads each corpus file, parses it
/// and writes the parse tables; the seed's C runner, granted one input and
/// one output, writes the same tables as Wasmtime. The tables equal the
/// digests the native run gives under the reference compiler
/// ([`FRONT_TABLES_GOLDEN`]).
#[test]
fn front_end_parses_under_wasmtime_and_vwasm() {
    with_large_stack(|| {
        let corpus = front_corpus();
        assert!(corpus.len() > MIN_FRONT_CORPUS, "corpus: {corpus:?}");
        let (base, mut ctx) = absolute_preopen("front");
        for (i, p) in corpus.iter().enumerate() {
            std::fs::copy(p, base.join(format!("input{i}.ves"))).expect("copy input");
        }
        let src = with_base(FRONT_MAIN, &guest_name(&base));
        let stem = "front-main";
        let component = build(stem, &manifest(stem, FS, &["front"]), &src)
            .unwrap_or_else(|e| panic!("stage A on {stem}: {e}"));
        ctx.fuel = Some(u64::MAX);
        let got = run(&component, &ctx).expect("wasm run");
        assert_eq!(got, corpus.len() as u64, "files parsed");
        check_front_tables(&corpus, &base);
        let output = base.join("output0.bin");
        let tables = std::fs::read(&output).expect("Wasmtime parse tables");
        for (i, source) in corpus.iter().enumerate() {
            assert!(
                base.join(format!("output{i}.bin")).is_file(),
                "{}: no parse tables",
                source.display()
            );
        }
        // Give the C runner a single source and an explicit destination. All
        // the other inputs still exist on the host, but must be invisible to
        // the guest.
        let pkg = fresh("front-runner");
        let runner = build_runner(&pkg);
        let module = pkg.join("front.wasm");
        std::fs::write(&module, &component).expect("write parser component");
        let input = base.join("input0.ves");
        std::fs::remove_file(&output).expect("clear Wasmtime output");
        let vwasm = std::process::Command::new(runner)
            .arg("--input")
            .arg(guest_name(&input))
            .arg(&input)
            .arg("--output")
            .arg(guest_name(&output))
            .arg(&output)
            .args(["--invoke", &format!("{ENTRY_INTERFACE}#main"), "--print"])
            .arg(module)
            .output()
            .expect("run parser in C seed runner");
        assert!(
            vwasm.status.success(),
            "C seed runner: {}",
            String::from_utf8_lossy(&vwasm.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&vwasm.stdout).trim(), "1");
        assert!(
            std::fs::read(output).expect("C runner parse tables") == tables,
            "C runner parse tables for {}",
            corpus[0].display()
        );
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&pkg);
    });
}

/// file-system calls.
struct Host {
    wasi: wasmtime_wasi::WasiCtx,
    table: wasmtime_wasi::ResourceTable,
}

impl wasmtime_wasi::WasiView for Host {
    fn ctx(&mut self) -> wasmtime_wasi::WasiCtxView<'_> {
        wasmtime_wasi::WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// Calls the entry `main` of `component` in `store` and returns its `u64`.
fn call_main(
    store: &mut wasmtime::Store<Host>,
    linker: &wasmtime::component::Linker<Host>,
    component: &wasmtime::component::Component,
) -> u64 {
    use wasmtime::component::Val;
    let instance = linker
        .instantiate(&mut *store, component)
        .expect("instantiate");
    let iface = instance
        .get_export_index(&mut *store, None, ENTRY_INTERFACE)
        .expect("entry interface");
    let main = instance
        .get_export_index(&mut *store, Some(&iface), "main")
        .expect("main");
    let func = instance.get_func(&mut *store, main).expect("main func");
    let mut results = [Val::U64(0)];
    func.call(&mut *store, &[], &mut results)
        .expect("call main");
    match results[0] {
        Val::U64(x) => x,
        ref other => panic!("unexpected result: {other:?}"),
    }
}

/// `replace_path`, then a raw `vstd_fs_sync_dir` of its directory.
const SYNC_MAIN: &str = r#"use @vesper-std/fs::{ IoError, replace_path };

fn run_replace() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        replace_path(in "/work/out.bin".as_bytes(), in "ok".as_bytes());
        0
    } with {
        return v => v,
        raise(e, _k) => wrapping_add(1_000_000, widen_u64(e.kind)),
    }
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    let r = run_replace();
    if r != 0 {
        return r;
    }
    let mut err: u64 = 0;
    let s = StdFs::vstd_fs_sync_dir(in "/work".as_bytes(), inout err);
    if s != 0 {
        return wrapping_add(2_000_000, err);
    }
    0
}
"#;

/// [`SYNC_MAIN`]'s answer when `replace_path` fails: 1,000,000 plus the
/// `IoError` kind.
const REPLACE_FAILED: u64 = 1_000_000;
/// [`SYNC_MAIN`]'s answer when `vstd_fs_sync_dir` fails: 2,000,000 plus its
/// error word.
const SYNC_DIR_FAILED: u64 = 2_000_000;
/// Linux's EIO, the errno of the injected failure.
const EIO: u64 = 5;

#[test]
fn sync_dir_invokes_descriptor_sync_and_propagates_errors() {
    with_large_stack(sync_dir_checks);
}

fn sync_dir_checks() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use wasmtime::component::{Component, Linker, Resource};
    use wasmtime_wasi::filesystem::WasiFilesystemView;
    use wasmtime_wasi::p2::bindings::sync::filesystem::types::{
        Descriptor, DescriptorType, ErrorCode, Host as TypesHost, HostDescriptor,
    };

    let component_bytes = build_std("sync-observe", FS, SYNC_MAIN);
    let base = fresh("sync-dir-observe");

    let run_with_sync_hook = |fail_on_call: Option<usize>| -> (u64, usize, Vec<DescriptorType>) {
        let mut c = wasmtime::Config::new();
        c.wasm_component_model(true);
        let engine = wasmtime::Engine::new(&c).expect("engine");
        let component = Component::new(&engine, &component_bytes).expect("component");
        let mut linker = Linker::<Host>::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).expect("wasi");
        linker.allow_shadowing(true);
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_hook = Arc::clone(&calls);
        let kinds = Arc::new(Mutex::new(Vec::new()));
        let kinds_hook = Arc::clone(&kinds);
        linker
            .instance("wasi:filesystem/types@0.2.12")
            .expect("filesystem types instance")
            .func_wrap(
                "[method]descriptor.sync",
                move |mut caller: wasmtime::StoreContextMut<'_, Host>,
                      (desc,): (Resource<Descriptor>,)|
                      -> wasmtime::Result<(Result<(), ErrorCode>,)> {
                    let n = calls_hook.fetch_add(1, Ordering::SeqCst) + 1;
                    let mut fs_view = WasiFilesystemView::filesystem(caller.data_mut());
                    let kind = HostDescriptor::stat(&mut fs_view, Resource::new_borrow(desc.rep()))
                        .expect("stat descriptor before sync")
                        .type_;
                    kinds_hook.lock().unwrap().push(kind);
                    if fail_on_call == Some(n) {
                        return Ok((Err(ErrorCode::Io),));
                    }
                    match HostDescriptor::sync(&mut fs_view, desc) {
                        Ok(()) => Ok((Ok(()),)),
                        Err(err) => {
                            let code = TypesHost::convert_error_code(&mut fs_view, err)?;
                            // Windows FlushFileBuffers denies directory handles with ERROR_ACCESS_DENIED.
                            if cfg!(windows)
                                && kind == DescriptorType::Directory
                                && code == ErrorCode::Access
                            {
                                return Ok((Ok(()),));
                            }
                            Ok((Err(code),))
                        }
                    }
                },
            )
            .expect("shadow descriptor.sync");

        let mut b = wasmtime_wasi::WasiCtxBuilder::new();
        b.preopened_dir(&base, "/work", wasmtime_wasi::FsPerms::ReadWrite)
            .expect("preopen");
        let mut store = wasmtime::Store::new(
            &engine,
            Host {
                wasi: b.build(),
                table: wasmtime_wasi::ResourceTable::new(),
            },
        );
        let got = call_main(&mut store, &linker, &component);
        let recorded = kinds.lock().unwrap().clone();
        (got, calls.load(Ordering::SeqCst), recorded)
    };

    // Pass 1: replace_path syncs the temp file (call 1) and parent dir (call 2),
    // then direct vstd_fs_sync_dir syncs `/work` (call 3).
    let (ok_got, ok_calls, ok_kinds) = run_with_sync_hook(None);
    assert_eq!(ok_got, 0);
    assert_eq!(ok_calls, 3);
    assert_eq!(
        ok_kinds,
        vec![
            DescriptorType::RegularFile,
            DescriptorType::Directory,
            DescriptorType::Directory,
        ]
    );
    assert_eq!(std::fs::read(base.join("out.bin")).unwrap(), b"ok");

    // Pass 2: inject EIO on call 2 (replace_path's directory sync after file sync + rename)
    // and verify replace_path surfaces IoError instead of acknowledging success.
    let (dir_fail_got, dir_fail_calls, dir_fail_kinds) = run_with_sync_hook(Some(2));
    assert_eq!(dir_fail_calls, 2);
    assert_eq!(
        dir_fail_kinds,
        vec![DescriptorType::RegularFile, DescriptorType::Directory]
    );
    assert!(
        (REPLACE_FAILED..SYNC_DIR_FAILED).contains(&dir_fail_got),
        "expected Fail[IoError] from replace_path dir sync failure, got {dir_fail_got}"
    );

    // Pass 3: let replace_path succeed (calls 1..=2) and fail call 3 (direct
    // StdFs::vstd_fs_sync_dir) with ErrorCode::Io; verify non-zero status and EIO errno (5).
    let (raw_fail_got, raw_fail_calls, raw_fail_kinds) = run_with_sync_hook(Some(3));
    assert_eq!(raw_fail_calls, 3);
    assert_eq!(
        raw_fail_kinds,
        vec![
            DescriptorType::RegularFile,
            DescriptorType::Directory,
            DescriptorType::Directory,
        ]
    );
    assert!(
        raw_fail_got >= SYNC_DIR_FAILED,
        "expected vstd_fs_sync_dir failure, got {raw_fail_got}"
    );
    let err_word = raw_fail_got - SYNC_DIR_FAILED;
    assert_eq!(
        err_word >> 32,
        EIO,
        "expected Linux EIO (5), got err_word={err_word:#x}"
    );

    let _ = std::fs::remove_dir_all(&base);
}
