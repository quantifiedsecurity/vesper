//! Rust exit gap wave 1 lane 10 (#1508): the standard I/O libraries
//! (`.vsys` `StdEnv` of @vesper-std/env and `StdFs` of @vesper-std/fs) in
//! `@vesper/wasm-backend`, lowered over WASI 0.2
//! (packages/vesper-wasm-backend/src/host.ves), and Stage 2 run as a
//! library and under the seed's C runner. Stage A (today's
//! `@vesper/stage2`, built by the committed seed) builds every program, and
//! Wasmtime runs it with fresh preopened directories, arguments and
//! environment variables. Moved from the root package (#2904), where the
//! Rust front end fed the backend: the file-system programs' answers are
//! the native host's (the JIT bound to the reference `vstd_fs_*` host, on
//! Linux, whose errnos the shim reports) and the heap programs' are the
//! Rust evaluator's, recorded at the move.
#[path = "support/goldens.rs"]
mod goldens;
mod support;
#[path = "support/vwasm.rs"]
mod vwasm;

use std::path::{Path, PathBuf};
use support::packages::write_probe;
use support::programs::{absolute_preopen, answer, build, build_dir, guest_name, manifest};
use support::{
    COMPONENT_HEADER, Ctx, ENTRY_INTERFACE, fresh, narrow_stage_a, remove_stage2_sidecars, repo,
    run, run_stage2_wasmtime_cli, wasmtime_cli_bin, with_large_stack,
};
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

#[test]
fn stage2_preserves_scoped_generator_dictionaries() {
    with_large_stack(|| {
        let fixtures = support::repo().join("tests/fixtures/bounded_generics");
        for name in [
            "generator_scoped_rows",
            "generator_scoped_shadow",
            "generator_scoped_pair",
        ] {
            let source = std::fs::read_to_string(fixtures.join(format!("{name}.ves"))).unwrap();
            // The gate's Wasmtime runner calls a u64 entry. Keep the fixture's
            // signed generator and handler arithmetic intact.
            let mut program = source.replace("fn main()", "fn signed_result()");
            program.push_str("\npub fn main() -> u64 { wrapping_u64(signed_result()) }\n");
            let component = build_std(&name.replace('_', "-"), &[], &program);
            assert_eq!(run(&component, &Ctx::default()).unwrap(), 42, "{name}");
        }
    });
}

/// The fold the file-system programs use (`mix` in [`PRELUDE`]).
fn mix(a: u64, x: u64) -> u64 {
    a.wrapping_mul(1000003).wrapping_add(x)
}

/// `sum` in [`PRELUDE`] over every byte of `b`.
fn sum(b: &[u8]) -> u64 {
    b.iter()
        .fold(0u64, |t, &x| t.wrapping_mul(31).wrapping_add(x as u64))
}

/// The error word of a path that resolves under no preopen: `Unsupported`
/// (kind 11) with ENOTSUP (95).
const UNSUPPORTED_ENOTSUP: u64 = 11 | (95 << 32);
/// The error word of a missing file: `NotFound` (kind 1) with ENOENT (2).
const NOT_FOUND_ENOENT: u64 = 1 | (2 << 32);
/// What every `@vesper-std` probe below returns when all its checks pass.
const PROBE_OK: u64 = 42;

/// Helpers every file-system program shares.
const PRELUDE: &str = r#"
fn path(in name: Str) -> ChunkSeq[u8] {
    let mut p = ChunkSeq::new[u8]();
    p.extend(in "BASE/".as_bytes());
    p.extend(in name.as_bytes());
    p
}
fn mix(acc: u64, x: u64) -> u64 { wrapping_add(wrapping_mul(acc, 1000003), x) }
fn zeros(n: u64) -> ChunkSeq[u8] {
    let mut b = ChunkSeq::new[u8]();
    for _i in 0..n { b.push(0); }
    b
}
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
// Write `data` to `name` in `mode`: the status, error and a missing-file marker.
fn put(in name: Str, mode: u32, in data: Slice[u8]) -> u64 eff [Ffi[StdFs]] {
    let mut err: u64 = 0;
    let p = path(name);
    match StdFs::vstd_fs_open(in p.as_slice(), mode, inout err) {
        Option::Some(f) => {
            let mut f = f;
            let s = StdFs::vstd_fs_write(inout f, in data, inout err);
            StdFs::vstd_fs_close(sink f);
            mix(widen_u64(s), err)
        },
        Option::None => mix(77, err),
    }
}
// Read `name` through a buffer of `cap` bytes: length, contents and errors.
fn get(in name: Str, cap: u64) -> u64 eff [Ffi[StdFs]] {
    let mut err: u64 = 0;
    let p = path(name);
    match StdFs::vstd_fs_open(in p.as_slice(), 0, inout err) {
        Option::Some(f) => {
            let mut f = f;
            let len = StdFs::vstd_fs_file_len(in f);
            let mut buf = zeros(cap);
            let n = StdFs::vstd_fs_read(inout f, inout buf.as_slice_mut(), inout err);
            let again = StdFs::vstd_fs_read(inout f, inout buf.as_slice_mut(), inout err);
            StdFs::vstd_fs_close(sink f);
            mix(mix(mix(mix(len, n), sum(buf.as_slice(), n)), again), err)
        },
        Option::None => mix(99, err),
    }
}
"#;

const FS_PROGRAMS: &[&str] = &[
    // write, truncate, append, create_new on an existing file, read back
    // through a big and a small buffer, a missing file
    r#"pub fn main() -> u64 eff [Ffi[StdFs]] {
    let mut acc: u64 = 0;
    acc = mix(acc, put("a.txt", 1, "hello, wasm seed".as_bytes()));
    acc = mix(acc, get("a.txt", 64));
    acc = mix(acc, get("a.txt", 5));
    acc = mix(acc, put("a.txt", 3, " and more".as_bytes()));
    acc = mix(acc, get("a.txt", 64));
    acc = mix(acc, put("a.txt", 1, "short".as_bytes()));
    acc = mix(acc, get("a.txt", 64));
    acc = mix(acc, put("a.txt", 2, "clash".as_bytes()));
    acc = mix(acc, put("b.txt", 2, "new".as_bytes()));
    acc = mix(acc, get("b.txt", 64));
    acc = mix(acc, get("missing.txt", 64));
    acc = mix(acc, put("no/such/dir.txt", 1, "x".as_bytes()));
    acc = mix(acc, put("empty.txt", 1, "".as_bytes()));
    acc = mix(acc, get("empty.txt", 8));
    acc
}"#,
    // directories: create (one level, all levels, existing), metadata,
    // rename, remove, a listing folded in an order-free way
    r#"fn dir(in name: Str, all: bool) -> u64 eff [Ffi[StdFs]] {
    let mut err: u64 = 0;
    let p = path(name);
    let s = StdFs::vstd_fs_create_dir(in p.as_slice(), all, inout err);
    mix(widen_u64(s), err)
}
fn meta(in name: Str, follow: bool) -> u64 eff [Ffi[StdFs]] {
    let mut err: u64 = 0;
    let p = path(name);
    let mut m = FsMeta { size: 0, mtime_s: 0, mtime_ns: 0, kind: 0 };
    let s = StdFs::vstd_fs_metadata(in p.as_slice(), follow, inout m, inout err);
    let recent: u64 = if m.mtime_s > 1700000000 { 1 } else { 0 };
    // A directory's size depends on the file system, so it is left out.
    let size: u64 = if m.kind == meta_kind_dir() { 0 } else { m.size };
    mix(mix(mix(mix(widen_u64(s), err), size), widen_u64(m.kind)), recent)
}
fn meta_kind_dir() -> u32 { 2 }
fn list(in name: Str, cap: u64) -> u64 eff [Ffi[StdFs]] {
    let mut err: u64 = 0;
    let p = path(name);
    match StdFs::vstd_fs_read_dir(in p.as_slice(), inout err) {
        Option::Some(d) => {
            let mut d = d;
            let mut total: u64 = 0;
            let mut count: u64 = 0;
            let mut short: u64 = 0;
            let mut buf = zeros(cap);
            loop {
                let mut kind: u32 = 0;
                let n = StdFs::vstd_fs_dir_next(inout d, inout buf.as_slice_mut(), inout kind);
                if n < 0 { break; }
                let len = wrapping_u64(n);
                if len > buf.len() {
                    short = wrapping_add(short, 1);
                    buf = zeros(len);
                    continue;
                }
                count = wrapping_add(count, 1);
                total = wrapping_add(total, wrapping_mul(sum(buf.as_slice(), len), widen_u64(kind)));
                // Back to the asked size, so `short` does not depend on entry order.
                buf = zeros(cap);
            }
            StdFs::vstd_fs_dir_close(sink d);
            mix(mix(mix(mix(count, total), short), err), 5)
        },
        Option::None => mix(66, err),
    }
}
pub fn main() -> u64 eff [Ffi[StdFs]] {
    let mut acc: u64 = 0;
    acc = mix(acc, dir("d1", false));
    acc = mix(acc, dir("d1", false));
    acc = mix(acc, dir("d2/x/y", false));
    acc = mix(acc, dir("d2/x/y", true));
    acc = mix(acc, dir("d2/x/y", true));
    acc = mix(acc, put("d1/f.txt", 1, "0123456789".as_bytes()));
    acc = mix(acc, dir("d1/f.txt", true));
    acc = mix(acc, put("d1/a-much-longer-file-name.txt", 1, "z".as_bytes()));
    acc = mix(acc, meta("d1/f.txt", true));
    acc = mix(acc, meta("d1", false));
    acc = mix(acc, meta("d1/none", true));
    acc = mix(acc, list("d1", 64));
    acc = mix(acc, list("d1", 4));
    acc = mix(acc, list("d2", 64));
    acc = mix(acc, list("nowhere", 64));
    let mut err: u64 = 0;
    let from = path("d1/f.txt");
    let to = path("d2/g.txt");
    acc = mix(acc, widen_u64(StdFs::vstd_fs_rename(in from.as_slice(), in to.as_slice(), inout err)));
    acc = mix(acc, err);
    acc = mix(acc, get("d2/g.txt", 64));
    acc = mix(acc, get("d1/f.txt", 64));
    let d1 = path("d1");
    acc = mix(acc, widen_u64(StdFs::vstd_fs_remove_dir(in d1.as_slice(), false, inout err)));
    acc = mix(acc, err);
    let g = path("d2/g.txt");
    acc = mix(acc, widen_u64(StdFs::vstd_fs_remove_file(in g.as_slice(), inout err)));
    acc = mix(acc, err);
    acc = mix(acc, widen_u64(StdFs::vstd_fs_remove_file(in g.as_slice(), inout err)));
    acc = mix(acc, err);
    let y = path("d2/x/y");
    acc = mix(acc, widen_u64(StdFs::vstd_fs_remove_dir(in y.as_slice(), false, inout err)));
    acc = mix(acc, err);
    acc = mix(acc, widen_u64(StdFs::vstd_fs_sync_dir(in d1.as_slice(), inout err)));
    acc = mix(acc, err);
    let d2 = path("d2");
    acc = mix(acc, widen_u64(StdFs::vstd_fs_sync_dir(in d2.as_slice(), inout err)));
    acc = mix(acc, err);
    acc = mix(acc, StdFs::vstd_fs_parent_len(in "x/yz/w.txt".as_bytes()));
    acc = mix(acc, StdFs::vstd_fs_parent_len(in "plain".as_bytes()));
    acc
}"#,
];

/// The native host's answers to [`FS_PROGRAMS`].
const FS_ANSWERS: [u64; 2] = [17797870900085804813, 16407065768080495943];

#[test]
fn file_system_runs_like_the_native_host() {
    if !cfg!(target_os = "linux") {
        // Error words carry the OS errno, which is Linux's in the shims.
        return;
    }
    with_large_stack(|| {
        for (i, (body, want)) in FS_PROGRAMS.iter().zip(FS_ANSWERS).enumerate() {
            let (dir, ctx) = absolute_preopen(&format!("fs{i}"));
            let src = with_base(&format!("{PRELUDE}\n{body}"), &guest_name(&dir));
            let component = build_std(&format!("fs-{i}"), FS, &src);
            let got = run(&component, &ctx).unwrap_or_else(|e| panic!("program {i}: {e}"));
            assert_eq!(got, want, "program {i} differs from the native host");
            // The files the run left behind.
            let left: &[(&str, &[u8])] = match i {
                0 => &[("a.txt", b"short"), ("b.txt", b"new"), ("empty.txt", b"")],
                _ => &[("d1/a-much-longer-file-name.txt", b"z")],
            };
            for (name, bytes) in left {
                assert_eq!(&std::fs::read(dir.join(name)).unwrap(), bytes, "{name}");
            }
            if i == 1 {
                assert!(dir.join("d2/x").is_dir() && !dir.join("d2/x/y").exists());
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    });
}

/// Relative paths resolve against the preopen named `.`; paths outside
/// every preopen fail with NotFound (ENOENT).
#[test]
fn relative_paths_use_the_dot_preopen() {
    with_large_stack(|| {
        let src = format!(
            "{}\n{}",
            PRELUDE.replace("BASE/", ""),
            r#"pub fn main() -> u64 eff [Ffi[StdFs]] {
        let mut acc: u64 = 0;
        acc = mix(acc, put("./rel.txt", 1, "relative".as_bytes()));
        acc = mix(acc, get("rel.txt", 64));
        let mut err: u64 = 0;
        match StdFs::vstd_fs_open(in "/outside/x".as_bytes(), 0, inout err) {
            Option::Some(f) => { StdFs::vstd_fs_close(sink f); },
            Option::None => {},
        }
        acc = mix(acc, err);
        match StdFs::vstd_fs_open(in "".as_bytes(), 0, inout err) {
            Option::Some(f) => { StdFs::vstd_fs_close(sink f); },
            Option::None => {},
        }
        mix(acc, err)
    }"#
        );
        let component = build_std("rel", FS, &src);
        let dir = fresh("rel");
        let ctx = Ctx {
            dirs: vec![(dir.clone(), ".".into())],
            ..Ctx::default()
        };
        let got = run(&component, &ctx).expect("run");
        assert_eq!(std::fs::read(dir.join("rel.txt")).unwrap(), b"relative");
        let put = mix(0, 0);
        let get = mix(mix(mix(mix(8, 8), sum(b"relative")), 0), 0);
        let want = mix(
            mix(mix(mix(0, put), get), NOT_FOUND_ENOENT),
            NOT_FOUND_ENOENT,
        );
        assert_eq!(got, want);
        let _ = std::fs::remove_dir_all(&dir);
    });
}

/// The preopens the backend's table holds (host.ves).
const PREOPEN_SLOTS: usize = 16;
/// The bytes of guest preopen names the table holds.
const PREOPEN_NAME_BYTES: usize = 1024;

#[test]
fn too_many_preopens_fail_every_path() {
    // A partial preopen table could resolve a path under the wrong
    // directory, so with more preopens than it holds every path fails
    // with Unsupported (ENOTSUP).
    with_large_stack(|| {
        let src = format!(
            "{}\n{}",
            PRELUDE.replace("BASE/", ""),
            r#"pub fn main() -> u64 eff [Ffi[StdFs]] {
        let mut err: u64 = 0;
        match StdFs::vstd_fs_open(in "/p16/x.txt".as_bytes(), 1, inout err) {
            Option::Some(f) => { StdFs::vstd_fs_close(sink f); },
            Option::None => {},
        }
        err
    }"#
        );
        let component = build_std("many", FS, &src);
        let root = fresh("many");
        let dirs: Vec<_> = (0..=PREOPEN_SLOTS)
            .map(|i| {
                let d = root.join(format!("p{i}"));
                std::fs::create_dir_all(&d).expect("preopen dir");
                (d, format!("/p{i}"))
            })
            .collect();
        let ctx = Ctx {
            dirs,
            ..Ctx::default()
        };
        assert_eq!(run(&component, &ctx).expect("run"), UNSUPPORTED_ENOTSUP);
        assert!(!root.join("p16/x.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    });
}

#[test]
fn preopen_name_overflow_fails_every_path() {
    // Only 2 preopens (< 16), whose combined guest names exceed the
    // 1,024-byte table budget, with the longer prefix second: resolves
    // must fail with Unsupported (ENOTSUP) rather than routing to `/a`.
    with_large_stack(|| {
        let long_guest = format!("/a/{}", "x".repeat(PREOPEN_NAME_BYTES));
        let target_guest = format!("{long_guest}/leaf.txt");
        let prelude = PRELUDE.replace("BASE/", "");
        let src = format!(
            r#"{prelude}
    pub fn main() -> u64 eff [Ffi[StdFs]] {{
        let mut err: u64 = 0;
        match StdFs::vstd_fs_open(in {target_guest:?}.as_bytes(), 1, inout err) {{
            Option::Some(f) => {{ StdFs::vstd_fs_close(sink f); }},
            Option::None => {{}},
        }}
        err
    }}"#
        );
        let component = build_std("preopen-names", FS, &src);
        let root = fresh("preopen-names");
        let short_dir = root.join("short");
        let long_dir = root.join("long");
        std::fs::create_dir_all(&short_dir).expect("short dir");
        std::fs::create_dir_all(&long_dir).expect("long dir");
        let ctx = Ctx {
            dirs: vec![(short_dir, "/a".into()), (long_dir, long_guest)],
            ..Ctx::default()
        };
        assert_eq!(run(&component, &ctx).expect("run"), UNSUPPORTED_ENOTSUP);
        let _ = std::fs::remove_dir_all(&root);
    });
}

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

/// @vesper-std/fs's `list_dir` and `walk` over a small tree.
const STD_FS_WALK_MAIN: &str = r#"use @vesper-std/fs::{IoError, kind_dir, kind_file, not_found};
use @vesper-std/fs::walk::{entry_count, entry_join, entry_kind, entry_path, list_dir, walk};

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

fn path_is(in opt: Option[String], in want: Str) -> bool {
    match opt {
        Option::Some(s) => eq_bytes(in s.as_bytes(), in want.as_bytes()),
        Option::None => false,
    }
}

fn run_ops() -> u64 eff [Ffi[StdFs], Fail[IoError]] {
    let entries = list_dir(in "/work/root");
    if entry_count(in entries) != 3 {
        return 1;
    }
    if !path_is(in entry_path(in entries, 0), in "a.txt") || entry_kind(in entries, 0) != kind_file() {
        return 2;
    }
    if !path_is(in entry_path(in entries, 1), in "b") || entry_kind(in entries, 1) != kind_dir() {
        return 3;
    }
    if !path_is(in entry_path(in entries, 2), in "z.txt") || entry_kind(in entries, 2) != kind_file() {
        return 4;
    }

    let walked = walk(in "/work/root");
    if entry_count(in walked) != 4 {
        return 5;
    }
    if !path_is(in entry_path(in walked, 0), in "a.txt") {
        return 6;
    }
    if !path_is(in entry_path(in walked, 1), in "b") {
        return 7;
    }
    if !path_is(in entry_path(in walked, 2), in "b/c.txt") {
        return 8;
    }
    if !path_is(in entry_path(in walked, 3), in "z.txt") {
        return 9;
    }
    let joined = entry_join(in "/work/root".as_bytes(), in walked, 2);
    if !eq_bytes(in joined.as_slice(), in "/work/root/b/c.txt".as_bytes()) {
        return 10;
    }

    let missing = handle Fail[IoError] in {
        let _ = list_dir(in "/work/does-not-exist");
        0
    } with {
        return v => v,
        raise(e, _k) => if e.kind == not_found() { 1 } else { 2 },
    };
    if missing != 1 {
        return 11;
    }
    42
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        run_ops()
    } with {
        return v => v,
        raise(e, _k) => wrapping_add(1_000_000, widen_u64(e.kind)),
    }
}
"#;

#[test]
fn std_fs_list_dir_and_walk_work_under_wasi() {
    with_large_stack(|| {
        let component = build_std("std-fs-walk", FS, STD_FS_WALK_MAIN);
        let work = fresh("std-fs-walk");
        std::fs::create_dir_all(work.join("root/b")).unwrap();
        std::fs::write(work.join("root/z.txt"), b"z").unwrap();
        std::fs::write(work.join("root/a.txt"), b"a").unwrap();
        std::fs::write(work.join("root/b/c.txt"), b"c").unwrap();
        let ctx = Ctx {
            dirs: vec![(work.clone(), "/work".to_string())],
            ..Ctx::default()
        };
        assert_eq!(
            run(&component, &ctx).expect("run std_fs walk probe"),
            PROBE_OK
        );
        let _ = std::fs::remove_dir_all(&work);
    });
}

/// @vesper-std/fs's whole-file, directory and rename operations.
const STD_FS_HIGH_LEVEL_MAIN: &str = r#"use @vesper-std/fs::{
    IoError, already_exists, append, copy, create_dir_all, create_new, exists, is_dir_path,
    is_file_path, kind_dir, kind_file, metadata, read_string, rename, write,
};

fn run_ops() -> u64 eff [Ffi[StdFs], Fail[IoError]] {
    create_dir_all(in "/work/a/b/c");
    // Idempotent on existing directory.
    create_dir_all(in "/work/a/b/c");
    if !is_dir_path(in "/work/a/b/c".as_bytes()) {
        return 1;
    }

    create_new(in "/work/a/b/c/log.txt", in "hi".as_bytes());
    let dup = handle Fail[IoError] in {
        create_new(in "/work/a/b/c/log.txt", in "dup".as_bytes());
        0
    } with {
        return v => v,
        raise(e, _k) => if e.kind == already_exists() { 1 } else { 2 },
    };
    if dup != 1 {
        return 2;
    }

    append(in "/work/a/b/c/log.txt", in "!".as_bytes());
    let text = read_string(in "/work/a/b/c/log.txt");
    if text.as_bytes().len() != 3 {
        return 3;
    }

    let copied = copy(in "/work/a/b/c/log.txt", in "/work/a/copy.txt");
    if copied != 3 {
        return 4;
    }
    rename(in "/work/a/copy.txt", in "/work/a/moved.txt");
    if exists(in "/work/a/copy.txt") || !is_file_path(in "/work/a/moved.txt".as_bytes()) {
        return 5;
    }

    let fm = metadata(in "/work/a/moved.txt");
    if fm.kind != kind_file() || fm.size != 3 {
        return 6;
    }
    let dm = metadata(in "/work/a/b");
    if dm.kind != kind_dir() {
        return 7;
    }

    write(in "/work/a/moved.txt", in "done".as_bytes());
    let fm2 = metadata(in "/work/a/moved.txt");
    if fm2.size != 4 {
        return 8;
    }
    42
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        run_ops()
    } with {
        return v => v,
        raise(e, _k) => wrapping_add(1_000_000, widen_u64(e.kind)),
    }
}
"#;

#[test]
fn std_fs_high_level_ops_work_under_wasi() {
    with_large_stack(|| {
        let component = build_std("std-fs-high-level", FS, STD_FS_HIGH_LEVEL_MAIN);
        let work = fresh("std-fs-high-level");
        let ctx = Ctx {
            dirs: vec![(work.clone(), "/work".to_string())],
            ..Ctx::default()
        };
        assert_eq!(
            run(&component, &ctx).expect("run std_fs high-level probe"),
            PROBE_OK
        );
        assert_eq!(
            std::fs::read_to_string(work.join("a/b/c/log.txt")).unwrap(),
            "hi!"
        );
        assert_eq!(
            std::fs::read_to_string(work.join("a/moved.txt")).unwrap(),
            "done"
        );
        let _ = std::fs::remove_dir_all(&work);
    });
}

#[cfg(unix)]
#[test]
fn std_fs_bounded_source_read_refuses_final_symlinks_under_wasi() {
    const SOURCE: &str = r#"
use @vesper-std/fs::{IoError, read_nofollow_limit, read_path_limit};

fn probe() -> u64 eff [Ffi[StdFs], Fail[IoError]] {
    let regular = read_nofollow_limit(in "/work/source.ves".as_bytes(), 4);
    if !regular.id.regular || regular.id.size != 3 || regular.bytes.len() != 3 {
        return 1;
    }
    if regular.bytes.try_get(0) != Option::Some(b'a') {
        return 2;
    }
    let at_limit = read_nofollow_limit(in "/work/source.ves".as_bytes(), 3);
    if !at_limit.id.regular || at_limit.id.size != 3 || at_limit.bytes.len() != 0 {
        return 3;
    }
    let linked = read_path_limit(in "/work/link.ves".as_bytes(), 2);
    if linked.len() != 2 || linked.try_get(1) != Option::Some(b'b') {
        return 4;
    }
    let refused = handle Fail[IoError] in {
        let attempted = read_nofollow_limit(in "/work/link.ves".as_bytes(), 4);
        !attempted.id.regular && attempted.bytes.len() == 0
    } with {
        return ok => ok,
        raise(_, _) => true,
    };
    if refused { 42 } else { 5 }
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        probe()
    } with {
        return code => code,
        raise(_, _) => 6,
    }
}
"#;
    with_large_stack(|| {
        let component = build_std("std-fs-nofollow", FS, SOURCE);
        let work = fresh("std-fs-nofollow");
        std::fs::write(work.join("source.ves"), b"abc").unwrap();
        std::os::unix::fs::symlink("source.ves", work.join("link.ves")).unwrap();
        let ctx = Ctx {
            dirs: vec![(work, "/work".to_string())],
            ..Ctx::default()
        };
        assert_eq!(
            run(&component, &ctx).expect("run bounded source read probe"),
            PROBE_OK
        );
    });
}

/// @vesper-std/fs's `remove_dir_all` on a nested tree.
const REMOVE_DIR_ALL_MAIN: &str = r#"use @vesper-std/fs::{ IoError, exists, not_found, remove_dir_all };

fn run_remove(in path: Str) -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        remove_dir_all(in path);
        0
    } with {
        return v => v,
        raise(e, _k) => wrapping_add(1_000_000, widen_u64(e.kind)),
    }
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    let ok = run_remove(in "/work/tree");
    if ok != 0 {
        return ok;
    }
    if exists(in "/work/tree") {
        return 2;
    }
    let missing = run_remove(in "/work/missing");
    if missing == wrapping_add(1_000_000, widen_u64(not_found())) {
        42
    } else {
        missing
    }
}
"#;

#[test]
fn remove_dir_all_deletes_nested_tree_under_wasi() {
    with_large_stack(|| {
        let component = build_std("remove-dir-all", FS, REMOVE_DIR_ALL_MAIN);
        let work = fresh("remove-dir-all");
        std::fs::create_dir_all(work.join("tree/a/b")).unwrap();
        std::fs::create_dir_all(work.join("tree/empty_sub")).unwrap();
        std::fs::write(work.join("tree/root.txt"), b"root").unwrap();
        std::fs::write(work.join("tree/a/b/file.txt"), b"nested").unwrap();
        let ctx = Ctx {
            dirs: vec![(work.clone(), "/work".to_string())],
            ..Ctx::default()
        };
        assert_eq!(
            run(&component, &ctx).expect("run remove_dir_all probe"),
            PROBE_OK
        );
        assert!(!work.join("tree").exists());
        let _ = std::fs::remove_dir_all(&work);
    });
}

/// The store of a run that captures what the guest writes or watches its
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

/// `write_stdout` and `write_stderr`.
const STDIO_MAIN: &str = r#"use @vesper-std/fs::{ IoError, write_stderr, write_stdout };

pub fn main() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        write_stdout(in "hello stdout\n".as_bytes());
        write_stderr(in "hello stderr\n".as_bytes());
        42
    } with {
        return v => v,
        raise(e, _k) => wrapping_add(1_000_000, widen_u64(e.kind)),
    }
}
"#;

/// The capacity of each pipe that captures the guest's output.
const PIPE_BYTES: usize = 1 << 16;

#[test]
fn write_stdout_and_write_stderr_emit_to_wasi_streams() {
    with_large_stack(|| {
        use wasmtime::component::{Component, Linker};
        let wasm = build_std("stdio", FS, STDIO_MAIN);
        let mut cfg = wasmtime::Config::new();
        cfg.wasm_component_model(true);
        let engine = wasmtime::Engine::new(&cfg).unwrap();
        let component = Component::new(&engine, &wasm).expect("load stdio component");
        let mut linker = Linker::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).unwrap();
        let stdout_pipe = wasmtime_wasi::p2::pipe::MemoryOutputPipe::new(PIPE_BYTES);
        let stderr_pipe = wasmtime_wasi::p2::pipe::MemoryOutputPipe::new(PIPE_BYTES);
        let mut builder = wasmtime_wasi::WasiCtxBuilder::new();
        builder.stdout(stdout_pipe.clone());
        builder.stderr(stderr_pipe.clone());
        let mut store = wasmtime::Store::new(
            &engine,
            Host {
                wasi: builder.build(),
                table: wasmtime_wasi::ResourceTable::new(),
            },
        );
        assert_eq!(call_main(&mut store, &linker, &component), PROBE_OK);
        assert_eq!(stdout_pipe.contents().as_ref(), b"hello stdout\n");
        assert_eq!(stderr_pipe.contents().as_ref(), b"hello stderr\n");
    });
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

/// Heap programs: `Box`, recursive enums through it, owned fields moved
/// and dropped, `@fip` reuse, and a tail loop that evacuates the heap
/// while boxes are live.
const HEAP_PROGRAMS: &[&str] = &[
    r#"enum List { Nil, Cons(u64, Box[List]) }
fn build(n: u64) -> List { if n == 0 { List::Nil } else { List::Cons(n, Box::new(build(wrapping_sub(n, 1)))) } }
fn total(in l: List) -> u64 { match l { List::Nil => 0, List::Cons(x, rest) => match rest { Box(r) => wrapping_add(x, total(r)) } } }
fn main() -> u64 { let l = build(10); total(l) }"#,
    r#"enum Tree { Leaf(u64), Node(Box[Tree], Box[Tree]) }
fn mk(d: u64) -> Tree { if d == 0 { Tree::Leaf(1) } else { Tree::Node(Box::new(mk(wrapping_sub(d, 1))), Box::new(mk(wrapping_sub(d, 1)))) } }
fn count(sink t: Tree) -> u64 { match t { Tree::Leaf(x) => x, Tree::Node(a, b) => { let Box(l) = a; let Box(r) = b; wrapping_add(count(sink l), count(sink r)) } } }
fn main() -> u64 { count(mk(6)) }"#,
    // A tail-recursive loop whose accumulator is a boxed list: each
    // iteration's garbage is reclaimed while the list stays live.
    r#"enum List { Nil, Cons(u64, Box[List]) }
fn push_n(n: u64, sink acc: List) -> List { if n == 0 { acc } else { push_n(wrapping_sub(n, 1), List::Cons(n, Box::new(sink acc))) } }
fn len(in l: List) -> u64 { match l { List::Nil => 0, List::Cons(_x, rest) => match rest { Box(r) => wrapping_add(1, len(r)) } } }
fn sum(in l: List) -> u64 { match l { List::Nil => 0, List::Cons(x, rest) => match rest { Box(r) => wrapping_add(x, sum(r)) } } }
fn main() -> u64 { let l = push_n(300, List::Nil); wrapping_add(wrapping_mul(len(l), 1000000), sum(l)) }"#,
    // A struct with a boxed owned field, moved out and replaced.
    r#"struct Node { value: u64, next: Option[Box[Node]] }
fn chain(n: u64) -> Node { if n == 0 { Node { value: 0, next: Option::None } } else { Node { value: n, next: Option::Some(Box::new(chain(wrapping_sub(n, 1)))) } } }
fn walk(sink n: Node) -> u64 { let Node { value, next } = n; match next { Option::None => value, Option::Some(b) => { let Box(m) = b; wrapping_add(wrapping_mul(value, 3), walk(sink m)) } } }
fn main() -> u64 { walk(chain(20)) }"#,
    // `@fip` in-place reuse of an unpacked box.
    r#"enum List { Nil, Cons(u64, Box[List]) }
@fip fn inc_all(sink l: List) -> List { match l { List::Nil => List::Nil, List::Cons(x, rest) => { let Box(r) = rest; List::Cons(wrapping_add(x, 1), Box::new(inc_all(sink r))) } } }
fn build(n: u64) -> List { if n == 0 { List::Nil } else { List::Cons(n, Box::new(build(wrapping_sub(n, 1)))) } }
fn sum(in l: List) -> u64 { match l { List::Nil => 0, List::Cons(x, rest) => match rest { Box(r) => wrapping_add(x, sum(r)) } } }
fn main() -> u64 { sum(inc_all(build(30))) }"#,
];
/// The evaluator's answers to [`HEAP_PROGRAMS`].
const HEAP_ANSWERS: [&str; 5] = ["55", "64", "300045150", "630", "495"];

#[test]
fn boxes_and_recursive_enums_run_like_the_evaluator() {
    with_large_stack(|| {
        for (i, (src, want)) in HEAP_PROGRAMS.iter().zip(HEAP_ANSWERS).enumerate() {
            let component = build_std(&format!("heap-{i}"), &[], src);
            assert_eq!(answer(&component, &Ctx::default()), want, "program {i}");
        }
    });
}

#[test]
fn stage2_resumes_straight_line_generator_and_fuses_after_exhaustion() {
    const SOURCE: &str = r#"
pub gen fn items(value: u64) -> u64 {
    let mut value: u64 = value;
    yield value;
    value = wrapping_add(value, 2);
    let value: i64 = wrapping_sub(wrapping_i64(value), 11);
    yield wrapping_u64(value);
    yield wrapping_u64(value);
}

gen fn bonus[T: mod copy](sink value: T, sink another: T) {
    let mut current: T = value;
    yield current;
    current = another;
    yield current;
}

copy struct Point { x: u64, y: u64 }

gen fn coordinates(sink point: Point) {
    let mut current: Point = point;
    yield current;
    current.x = current.y;
    yield current;
}

pub fn main() -> u64 {
    let mut cursor = items(19);
    let mut total: u64 = 0;
    for item in inout cursor {
        total = wrapping_add(total, item);
    }
    let mut extra = bonus(2u64, 1u64);
    for item in inout extra {
        total = wrapping_add(total, item);
    }
    let mut flags = bonus(true, false);
    match Stream::next(inout flags) {
        Option::Some(true) => (),
        _ => return 0,
    };
    let mut positions = coordinates(sink Point { x: 20, y: 22 });
    let mut coordinate_sum: u64 = 0;
    for point in inout positions {
        coordinate_sum = wrapping_add(coordinate_sum, point.x);
    }
    if coordinate_sum != total { return 0; }
    match cursor.next() {
        Option::None => total,
        Option::Some(_) => 0,
    }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-resumption", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the Stage 2 generator"),
            PROBE_OK
        );
        let linear = "linear struct Ticket { value: u64 }
            gen fn items[T: mod copy](sink value: T) -> T { yield value; }
            pub fn main() -> u64 {
                let mut cursor = items(sink Ticket { value: 42 });
                match cursor.next() {
                    Option::Some(ticket) => { let Ticket { value } = ticket; value },
                    Option::None => 0,
                }
            }";
        let stem = "generator-copy-bound";
        let error = build(stem, &manifest(stem, &[], &[]), linear)
            .expect_err("reject a linear item type in a copy-bounded generator");
        assert!(error.contains("E0200"), "{error}");

        let view = "copy struct View { text: Str }
            gen fn items(sink view: View) -> u64 { yield view.text.len(); }
            pub fn main() -> u64 { 0 }";
        let stem = "generator-copy-record-with-view";
        let error = build(stem, &manifest(stem, &[], &[]), view)
            .expect_err("reject generator records that contain second-class views");
        assert!(
            error.contains("requires supported affine suspension points"),
            "{error}"
        );
    });
}

#[test]
fn stage2_resumes_inherent_generator_methods() {
    const SOURCE: &str = r#"
copy struct Range { start: u64 }
impl Range {
    pub gen fn items(in self) -> u64 {
        let mut value: u64 = self.start;
        yield value;
        value = wrapping_add(value, 1);
        yield value;
    }
    fn start(in self) -> u64 { self.start }
}

copy struct Last { value: u64 }
impl Last {
    affine gen fn items(sink self: Self) -> u64 { yield self.value; }
}

pub fn main() -> u64 {
    let first = Range { start: 10 };
    let mut both = first.items();
    let mut total: u64 = 0;
    for value in inout both { total = wrapping_add(total, value); }
    let last = Last { value: 21 };
    let mut one = (sink last).items();
    for value in inout one { total = wrapping_add(total, value); }
    if first.start() == 10 { total } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-methods", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run Stage 2 generator methods"),
            PROBE_OK
        );
        let borrowed = "copy struct Cursor { value: u64 }
            impl Cursor {
                gen fn items(inout self) -> u64 { yield self.value; }
            }
            pub fn main() -> u64 { 0 }";
        let stem = "generator-method-borrow";
        let error = build(stem, &manifest(stem, &[], &[]), borrowed)
            .expect_err("reject an exclusive generator receiver");
        assert!(
            error.contains("E0320") && error.contains("cannot retain mutable borrows"),
            "{error}"
        );
    });
}

#[test]
fn stage2_delegates_to_fresh_and_local_generators() {
    const SOURCE: &str = r#"
gen fn leaf(start: u64) -> u64 {
    yield start;
    yield wrapping_add(start, 1);
}

gen fn empty() -> u64 { return; }

fn delegate_start(inout calls: u64) -> u64 {
    calls = wrapping_add(calls, 1);
    11
}

gen fn parent(use_leaf: bool) {
    let mut calls: u64 = 0;
    yield 10;
    yield from empty();
    if use_leaf { yield from leaf(delegate_start(inout calls)); }
    if calls == 1 { yield 9; }
}

gen fn outer() { yield from parent(true) }

gen fn lend() {
    let mut child = leaf(20);
    yield from inout child;
    match child.next() {
        Option::None => { yield 1; },
        Option::Some(_) => { yield 100; },
    }
}

pub fn main() -> u64 {
    let mut cursor = outer();
    let mut total: u64 = 0;
    for item in inout cursor { total = wrapping_add(total, item); }
    let mut local = lend();
    let mut other: u64 = 0;
    for item in inout local { other = wrapping_add(other, item); }
    if other != total { return 0; }
    match cursor.next() {
        Option::None => total,
        Option::Some(_) => 0,
    }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-owned-delegation", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run Stage 2 owned delegation"),
            PROBE_OK
        );
        let borrowed = "gen fn leaf() -> u64 { yield 42; }
            gen fn parent() -> u64 {
                let stream = leaf();
                yield from inout stream;
            }
            pub fn main() -> u64 { 0 }";
        let stem = "generator-borrowed-delegation";
        let error = build(stem, &manifest(stem, &[], &[]), borrowed)
            .expect_err("reject delegation from an immutable local");
        assert!(
            error.contains("supported affine suspension points"),
            "{error}"
        );
    });
}

#[test]
fn stage2_polls_borrowed_and_boxed_dynamic_streams() {
    const SOURCE: &str = r#"
trait Stream[T] { fn next(inout self) -> Option[T]; }
affine struct Ticket { value: Option[u64] }
affine struct Double { value: Option[u64] }
affine struct Holder { pending: Ticket, base: u64 }
impl Stream[u64] for Ticket {
    fn next(inout self) -> Option[u64] { replace(inout self.value, Option::None) }
}
impl Stream[u64] for Double {
    fn next(inout self) -> Option[u64] {
        match replace(inout self.value, Option::None) {
            Option::Some(n) => Option::Some(n *% 2), Option::None => Option::None,
        }
    }
}
fn first(inout cursor: dyn Stream[u64]) -> u64 {
    let mut value: u64 = 0;
    for item in inout cursor { value = item; break; }
    value
}
fn choose(double: bool) -> Box[dyn Stream[u64]] {
    if double { Box::new(Double { value: Option::Some(10) }) }
    else { Box::new(Ticket { value: Option::Some(10) }) }
}
pub fn main() -> u64 {
    let mut holder = Holder { pending: Ticket { value: Option::Some(11) }, base: 1 };
    let mut sum = first(inout holder.pending) +% first(inout holder.pending) +% holder.base;
    let mut boxed = choose(true);
    sum = sum +% first(inout boxed) +% first(inout boxed);
    for item in choose(false) { sum = sum +% item; }
    sum
}
"#;
    with_large_stack(|| {
        let component = build_std("dynamic-stream-writeback", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let ordered = r#"
            trait Stream[T] { fn next(inout self) -> Option[T]; }
            affine struct Counter { pending: Option[u64] }
            impl Stream[u64] for Counter {
                fn next(inout self) -> Option[u64] { replace(inout self.pending, Option::None) }
            }
            fn read(sink before: u64, inout cursor: dyn Stream[u64], after: u64) -> u64 {
                for item in inout cursor { return before +% item +% after; }
                0
            }
            pub fn main() -> u64 {
                let mut before: u64 = 12;
                let mut counter = Counter { pending: Option::Some(20) };
                let value = read(sink before, inout counter, { before = 99; 10 });
                value +% read(0, inout counter, 0)
            }
        "#;
        let component = build_std("dynamic-stream-argument-order", &[], ordered);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let aborted = r#"
            trait Stream[T] { fn next(inout self) -> Option[T]; }
            affine struct Counter { left: u64 }
            impl Stream[u64] for Counter {
                fn next(inout self) -> Option[u64] {
                    self.left = self.left -% 1;
                    Option::Some(self.left)
                }
            }
            fn partial(inout stream: dyn Stream[u64]) -> u64 eff [Fail[u64]] {
                for item in inout stream { Fail::raise(item); }
                0
            }
            pub fn main() -> u64 {
                let mut counter = Counter { left: 22 };
                let value = handle Fail[u64] in { partial(inout counter) }
                    with { return result => result, raise(error, k) => error, };
                value +% counter.left
            }
        "#;
        let component = build_std("dynamic-stream-abort-writeback", &[], aborted);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let generated = r#"
            use @vesper-std/stream::{Stream};
            gen fn items(value: u64) -> u64 { yield value; }
            fn first(inout stream: dyn Stream[u64]) -> u64 {
                for item in inout stream { return item; }
                0
            }
            fn boxed() -> Box[dyn Stream[u64]] { Box::new(items(22)) }
            pub fn main() -> u64 {
                let mut concrete = items(20);
                let mut erased = boxed();
                first(inout concrete) +% first(inout erased) +% first(inout concrete)
            }
        "#;
        let component = build_std("dynamic-stream-generated-cursors", &["stream"], generated);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let generic = r#"
            trait Stream[T] { fn next(inout self) -> Option[T]; }
            struct Number { value: u64 }
            struct Flag { value: bool }
            impl Stream[u64] for Number {
                fn next(inout self) -> Option[u64] { Option::Some(self.value) }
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
            pub fn main() -> u64 {
                let mut n = Number { value: 42 };
                let mut flag = Flag { value: true };
                if forward[bool](false, inout flag) { forward[u64](0, inout n) } else { 0 }
            }
        "#;
        let component = build_std("dynamic-generic-stream-consumer", &[], generic);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let mismatched = r#"
            trait Stream[T] { fn next(inout self) -> Option[T]; }
            affine struct Flag { value: bool }
            impl Stream[bool] for Flag {
                fn next(inout self) -> Option[bool] { Option::Some(self.value) }
            }
            fn first(inout cursor: dyn Stream[u64]) -> u64 {
                for item in inout cursor { return item; }
                0
            }
            pub fn main() -> u64 {
                let mut flag = Flag { value: true };
                first(inout flag)
            }
        "#;
        let stem = "dynamic-stream-wrong-item";
        let error = build(stem, &manifest(stem, &[], &[]), mismatched)
            .expect_err("reject a concrete Stream[bool] argument at a dyn Stream[u64] boundary");
        assert!(error.contains("E0200"), "{error}");
    });
}

#[test]
fn stage2_delegates_generic_constructors() {
    const SOURCE: &str = r#"
linear gen fn once[T: mod copy](sink value: T) -> T { yield value; }
linear gen fn twice[U: mod copy](sink value: U) -> U {
    let child = once(value);
    yield from child;
    yield from once[U](value);
}
gen fn pair[A: mod copy, B: mod copy](sink a: A, sink b: B) -> (B, A) { yield (b, a); }
fn twenty() -> u64 { 20 }
gen fn pairs() -> (u64, bool) {
    yield from pair(true, twenty());
    yield from pair[bool, u64](true, 20);
}
pub fn main() -> u64 {
    let mut total: u64 = 0;
    for item in twice[u64](1) { total = total +% item; }
    for (n, enabled) in pairs() { if enabled { total = total +% n; } }
    total
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-generic-delegation", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let affine_parent = SOURCE.replace("linear gen fn twice", "gen fn twice");
        let stem = "generator-generic-delegation-affine-parent";
        let error = build(stem, &manifest(stem, &[], &[]), &affine_parent)
            .expect_err("an affine parent cannot abandon its generic linear child");
        assert!(error.contains("E0002"), "{error}");

        let weak_bound = format!(
            "{SOURCE} fn forward[A: mod affine](sink value: A) {{
                let cursor = once[A](sink value); (sink cursor).drain();
            }}"
        );
        let stem = "generator-generic-delegation-weak-bound";
        let error = build(stem, &manifest(stem, &[], &[]), &weak_bound)
            .expect_err("an affine type parameter cannot fill a Copy slot");
        assert!(error.contains("E0200"), "{error}");
    });
}

#[test]
fn stage2_exhausts_owned_linear_delegates() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
fn take(sink t: Ticket) -> u64 { let Ticket { amount } = t; amount }

linear gen fn tickets(start: u64) -> Ticket {
    yield Ticket { amount: start };
    yield Ticket { amount: start +% 1 };
}
linear gen fn empty() -> Ticket { return; }
linear gen fn parent(start: u64) -> Ticket {
    yield from empty();
    yield from tickets(start);
    yield from empty();
    yield Ticket { amount: 3 };
}
linear gen fn outer() -> Ticket {
    let child = parent(1);
    yield from child;
}

linear gen fn numbers(start: u64) -> u64 { yield start; yield start +% 1; }
linear gen fn counted() -> u64 { yield from numbers(41); yield 43; }
linear gen fn lent() -> u64 {
    let mut child = numbers(20);
    yield from inout child;
    (sink child).drain();
    yield 1;
}
"#;
    const MAIN: &str = r#"
pub fn main() -> u64 {
    let mut order: u64 = 0;
    for ticket in outer() { order = order *% 10 +% take(sink ticket); }
    let mut cursor = counted();
    let first = cursor.next().unwrap_or(0);
    let second = cursor.next().unwrap_or(0);
    let third = cursor.next().unwrap_or(0);
    let done = cursor.next().is_none() && cursor.next().is_none();
    (sink cursor).drain();
    let mut borrowed_total: u64 = 0;
    for item in lent() { borrowed_total = borrowed_total +% item; }
    if order == 123 && first == 41 && third == 43 && done && borrowed_total == 42 { second } else { 0 }
}
"#;
    with_large_stack(|| {
        let source = format!("{SOURCE}{MAIN}");
        let component = build_std("generator-linear-delegation", &[], &source);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        for (stem, body, code) in [
            (
                "generator-affine-parent-linear-child",
                "gen fn bad() -> u64 { yield from numbers(41); } pub fn main() -> u64 { 42 }",
                "E0002",
            ),
            (
                "generator-dropped-linear-delegate",
                "pub fn main() -> u64 { let mut cursor = counted(); cursor.next(); 42 }",
                "E0302",
            ),
            (
                "generator-abandoned-linear-delegated-item",
                "pub fn main() -> u64 { for _ in outer() {} 42 }",
                "E0302",
            ),
            (
                "generator-dropped-wrapped-linear-delegate",
                "pub fn main() -> u64 { match Option::Some(counted()) { Option::Some(_) => 42, Option::None => 0 } }",
                "E0302",
            ),
            (
                "generator-reused-linear-delegate",
                "linear gen fn reused() -> u64 { let mut child = numbers(1); yield from child; (sink child).drain(); }
                 pub fn main() -> u64 { let stream = reused(); (sink stream).drain(); 42 }",
                "E0303",
            ),
        ] {
            let source = format!("{SOURCE}{body}");
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject abandonment of an owned child or its item");
            assert!(error.contains(code), "{error}");
        }
    });
}

#[test]
fn stage2_delegation_moves_affine_items_and_fuses_on_failure() {
    const SOURCE: &str = r#"
fn word(value: u64) -> ChunkSeq[u64] {
    let mut words = ChunkSeq::new[u64]();
    words.push(value);
    words
}

gen fn rows() -> ChunkSeq[u64] {
    yield word(20);
    yield word(22);
}

gen fn rows_parent() { yield from rows() }

gen fn dividing(divisor: u64) -> u64 eff [Fail[RuntimeError]] {
    yield 10;
    yield 84 / divisor;
}

gen fn guarded(divisor: u64) -> u64 eff [Fail[RuntimeError]] {
    yield from dividing(divisor);
    yield 100;
}

fn after_failure() -> u64 {
    let mut cursor = guarded(0);
    let first = handle Fail[RuntimeError] in {
        match cursor.next() { Option::Some(v) => v, Option::None => 0 }
    } with { return v => v, raise(error, _) => 0, };
    let second = handle Fail[RuntimeError] in {
        match cursor.next() { Option::Some(_) => 0, Option::None => 1 }
    } with { return v => v, raise(error, _) => 32, };
    let fused = handle Fail[RuntimeError] in {
        match cursor.next() { Option::None => true, Option::Some(_) => false }
    } with { return v => v, raise(error, _) => false, };
    if fused { wrapping_add(first, second) } else { 0 }
}

pub fn main() -> u64 {
    let mut cursor = rows_parent();
    let mut total: u64 = 0;
    for words in inout cursor {
        total = wrapping_add(total, words.try_get(0).unwrap_or(0));
    }
    if after_failure() == total { total } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-delegated-effects-and-owners", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run Stage 2 delegated effect and owner paths"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_pure_copy_linear_generator_drains_remaining_items() {
    const SOURCE: &str = r#"
linear gen fn items(first: u64) -> u64 {
    let mut value: u64 = first;
    while value < 45 {
        yield value;
        value = wrapping_add(value, 1);
    }
}

linear gen fn empty() -> u64 { return; }

pub fn main() -> u64 {
    let mut cursor = items(42);
    let first = cursor.next().unwrap_or(0);
    (sink cursor).drain();
    let clean = empty();
    (sink clean).drain();
    first
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-linear-drain", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("drain Stage 2 linear generators"),
            PROBE_OK
        );
        let affine_item = "linear gen fn items() -> ChunkSeq[u64] {
                yield ChunkSeq::new[u64]();
            }
            pub fn main() -> u64 { 0 }";
        let stem = "generator-linear-affine-item";
        let error = build(stem, &manifest(stem, &[], &[]), affine_item)
            .expect_err("reject a non-copy item in a copy-only linear frame");
        assert!(error.contains("require copy yielded items"), "{error}");
    });
}

#[test]
fn stage2_transfers_linear_generator_items_through_owned_iteration() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
linear struct Envelope { ticket: Ticket }
fn consume(sink ticket: Ticket) -> u64 {
    let Ticket { amount } = ticket;
    amount
}
linear gen fn tickets() -> Ticket {
    yield Ticket { amount: 10 };
    yield Ticket { amount: 12 };
    yield Ticket { amount: 20 };
}
"#;
    const EXHAUSTED: &str = r#"
pub fn main() -> u64 {
    let mut cursor = tickets();
    let first = match cursor.next() {
        Option::Some(ticket) => consume(sink ticket),
        Option::None => 0,
    };
    let mut total: u64 = first;
    for ticket in cursor {
        let envelope = Envelope { ticket };
        let Envelope { ticket } = envelope;
        total = wrapping_add(total, consume(sink ticket));
        continue;
    }
    total
}
"#;
    with_large_stack(|| {
        let source = format!("{SOURCE}{EXHAUSTED}");
        let component = build_std("generator-linear-item-exhaustion", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("transfer each ticket and consume the cursor"),
            PROBE_OK
        );
        for (stem, body, diagnostic) in [
            (
                "generator-linear-item-wildcard",
                "for _ in tickets() {}",
                "E0302",
            ),
            (
                "generator-linear-item-live-on-continue",
                "for ticket in tickets() { continue; }",
                "E0302",
            ),
            (
                "generator-linear-item-double-consume",
                "for ticket in tickets() { consume(sink ticket); consume(sink ticket); }",
                "E0303",
            ),
            (
                "generator-linear-item-discarded-poll",
                "let mut cursor = tickets(); let _ = cursor.next(); for ticket in cursor { consume(sink ticket); }",
                "E0302",
            ),
            (
                "generator-linear-item-discarded-field",
                "for ticket in tickets() { let Envelope { ticket: _ } = Envelope { ticket }; }",
                "E0302",
            ),
        ] {
            let source = format!("{SOURCE} pub fn main() -> u64 {{ {body} 42 }}");
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an operation that abandons or duplicates a linear item");
            assert!(error.contains(diagnostic), "{stem}: {error}");
        }
        let stem = "generator-linear-item-drain";
        let source = format!(
            "{SOURCE} pub fn main() -> u64 {{ let cursor = tickets(); (sink cursor).drain(); 42 }}"
        );
        build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("linear items cannot be drained without a consumer");
    });
}

#[test]
fn stage2_transfers_nested_linear_generator_items() {
    const SOURCE: &str = r#"
linear struct Permit { amount: u64 }
linear struct Parcel { permit: Permit, lines: ChunkSeq[u64] }
fn pack(amount: u64, line: u64) -> Parcel {
    let mut lines = ChunkSeq::new[u64]();
    lines.push(line);
    Parcel { permit: Permit { amount }, lines }
}
fn redeem(sink permit: Permit) -> u64 {
    let Permit { amount } = permit;
    amount
}
linear gen fn parcels() -> Parcel {
    yield pack(10, 11);
    yield pack(9, 12);
}
linear gen fn pairs() -> (Permit, Permit) {
    yield (Permit { amount: 20 }, Permit { amount: 22 });
}
"#;
    const MAIN: &str = r#"
pub fn main() -> u64 {
    let mut parcels_total: u64 = 0;
    for parcel in parcels() {
        let Parcel { permit, lines } = parcel;
        parcels_total = parcels_total +% redeem(sink permit) +% lines.try_get(0).unwrap_or(0);
    }
    let mut pairs_total: u64 = 0;
    for (first, second) in pairs() {
        pairs_total = pairs_total +% redeem(sink first) +% redeem(sink second);
    }
    if parcels_total == pairs_total { parcels_total } else { 0 }
}
"#;
    with_large_stack(|| {
        let source = format!("{SOURCE}{MAIN}");
        let component = build_std("generator-nested-linear-items", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("transfer nested owners and use sequence data"),
            PROBE_OK
        );
        for (stem, body) in [
            (
                "generator-nested-linear-wildcard",
                "for parcel in parcels() { let Parcel { permit: _, lines: _ } = parcel; }",
            ),
            (
                "generator-nested-linear-unused",
                "for parcel in parcels() { let Parcel { permit, lines: _ } = parcel; }",
            ),
            (
                "generator-tuple-linear-wildcard",
                "for (first, _) in pairs() { redeem(sink first); }",
            ),
        ] {
            let source = format!("{SOURCE} pub fn main() -> u64 {{ {body} 42 }}");
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an abandoned nested owner");
            assert!(error.contains("E0302"), "{stem}: {error}");
        }
    });
}

#[test]
fn stage2_retains_sink_owned_linear_generator_captures() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
linear struct Seal { increment: u64 }
fn amount(in ticket: Ticket) -> u64 { ticket.amount }
fn finish(sink ticket: Ticket) {
    let Ticket { amount: _ } = ticket;
}
fn unseal(sink seal: Seal) {
    let Seal { increment: _ } = seal;
}
linear gen fn items(sink ticket: Ticket, sink seal: Seal) -> u64 {
    let start: u64 = amount(in ticket);
    yield start;
    yield start +% amount(in ticket) +% seal.increment;
    finish(sink ticket);
    unseal(sink seal);
}
"#;
    const MAIN: &str = r#"
pub fn main() -> u64 {
    let ticket = Ticket { amount: 10 };
    let seal = Seal { increment: 3 };
    let mut cursor = items(sink ticket, sink seal);
    let first = match cursor.next() { Option::Some(value) => value, Option::None => 0 };
    let second = match cursor.next() { Option::Some(value) => value, Option::None => 0 };
    let done = match cursor.next() { Option::None => true, Option::Some(_) => false };
    let fused = match cursor.next() { Option::None => true, Option::Some(_) => false };
    (sink cursor).drain();
    let mut total: u64 = first +% second;
    let ticket = Ticket { amount: 2 };
    let seal = Seal { increment: 3 };
    for value in items(sink ticket, sink seal) { total = total +% value; }
    if done && fused { total } else { 0 }
}
"#;
    with_large_stack(|| {
        let source = format!("{SOURCE}{MAIN}");
        let component = build_std("generator-linear-capture", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("resume and exhaust the captured owner"),
            PROBE_OK
        );
        for (stem, from, to, diagnostic) in [
            (
                "generator-linear-capture-leak",
                "    unseal(sink seal);",
                "",
                "E0302",
            ),
            (
                "generator-linear-capture-early-exit",
                "    unseal(sink seal);",
                "    return;",
                "E0302",
            ),
            (
                "generator-linear-capture-reuse",
                "    yield start;",
                "    finish(sink ticket); yield start;",
                "E0303",
            ),
            (
                "generator-linear-capture-borrowed",
                "fn items(sink ticket",
                "fn items(in ticket",
                "sink-owned linear capture",
            ),
        ] {
            let source = source.replace(from, to);
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an unsafe linear capture");
            assert!(error.contains(diagnostic), "{stem}: {error}");
        }
    });
}

#[test]
fn stage2_specializes_linear_generator_captures_and_exhaustion() {
    const SOURCE: &str = r#"
linear struct Ticket[T: mod copy] { stamp: T }
linear struct NonCopy {}
fn finish[T: mod copy](sink ticket: Ticket[T]) {
    let Ticket { stamp: _ } = ticket;
}
linear gen fn items[T: mod copy](sink ticket: Ticket[T], last: T) -> T {
    yield ticket.stamp;
    yield last;
    finish[T](sink ticket);
}
"#;
    const MAIN: &str = r#"
pub fn main() -> u64 {
    let mut total: u64 = 0;
    let ticket: Ticket[u64] = Ticket { stamp: 20 };
    for item in items[u64](sink ticket, 22) {
        total = total +% item;
    }
    let ticket: Ticket[bool] = Ticket { stamp: true };
    let mut cursor = items[bool](sink ticket, false);
    let first = match cursor.next() { Option::Some(value) => value, Option::None => false };
    (sink cursor).drain();
    if first { total } else { 0 }
}
"#;
    with_large_stack(|| {
        let source = format!("{SOURCE}{MAIN}");
        let component = build_std("generator-generic-linear-capture", &[], &source);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);

        let stem = "generator-generic-linear-capture-noncopy-argument";
        let source = format!(
            "{SOURCE} pub fn main() -> u64 {{
                let cursor = items[NonCopy](sink Ticket {{ stamp: NonCopy {{}} }}, NonCopy {{}});
                (sink cursor).drain();
                42
            }}"
        );
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("non-copy type argument cannot use a frame specialized for Copy");
        assert!(error.contains("E0200"), "{error}");
    });
}

#[test]
fn stage2_fuses_linear_generator_after_consuming_its_capture_on_failure() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
fn finish(sink ticket: Ticket) {
    let Ticket { amount: _ } = ticket;
}
linear gen fn items(sink ticket: Ticket, fail: bool) -> u64 eff [Fail[RuntimeError]] {
    yield ticket.amount;
    finish(sink ticket);
    if fail { Fail::raise(RuntimeError::DivisionByZero); }
    yield 22;
}
pub fn main() -> u64 {
    let mut failed = items(sink Ticket { amount: 20 }, true);
    let start: Result[Option[u64], RuntimeError] = handle Fail[RuntimeError] in { failed.next() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let error: Result[Option[u64], RuntimeError] = handle Fail[RuntimeError] in { failed.next() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let fused: Result[Option[u64], RuntimeError] = handle Fail[RuntimeError] in { failed.next() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let finished: Result[(), RuntimeError] = handle Fail[RuntimeError] in { (sink failed).drain() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let pending = items(sink Ticket { amount: 1 }, true);
    let propagated: Result[(), RuntimeError] = handle Fail[RuntimeError] in { (sink pending).drain() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let mut healthy = items(sink Ticket { amount: 2 }, false);
    let first: Result[Option[u64], RuntimeError] = handle Fail[RuntimeError] in { healthy.next() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let last: Result[Option[u64], RuntimeError] = handle Fail[RuntimeError] in { healthy.next() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let healthy_done: Result[(), RuntimeError] = handle Fail[RuntimeError] in { (sink healthy).drain() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    match (
        start, error, fused, finished, propagated, first, last, healthy_done
    ) {
        (
            Result::Ok(Option::Some(20)), Result::Err(RuntimeError::DivisionByZero),
            Result::Ok(Option::None), Result::Ok(()), Result::Err(RuntimeError::DivisionByZero),
            Result::Ok(Option::Some(2)), Result::Ok(Option::Some(22)), Result::Ok(())
        ) => 42,
        _ => 0,
    }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-linear-capture-failure", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);

        let stem = "generator-linear-capture-abort-live";
        let source = SOURCE.replace(
            "    finish(sink ticket);\n    if fail { Fail::raise(RuntimeError::DivisionByZero); }",
            "    if fail { Fail::raise(RuntimeError::DivisionByZero); }\n    finish(sink ticket);",
        );
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("aborting while the restored owner is live must fail");
        assert!(error.contains("E0402"), "{error}");

        let stem = "generator-linear-capture-hidden-abort";
        let source = source
            .replace(
                "if fail { Fail::raise(RuntimeError::DivisionByZero); }",
                "if fail { hidden(); }",
            )
            .replace(
                "linear gen fn items",
                "fn hidden() { Fail::raise(RuntimeError::DivisionByZero); }\nlinear gen fn items",
            );
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("an omitted effect annotation must not hide an abort with a live capture");
        assert!(error.contains("E0402"), "{error}");

        let stem = "generator-linear-capture-unrelated-after-discharge";
        let source = SOURCE
            .replace("pub fn main()", "fn run_case()")
            .replace(
                "linear gen fn items",
                "effect Stop { fn stop(); }\nfn hidden() { Stop::stop(); }\nlinear gen fn items",
            )
            .replace(
                "    finish(sink ticket);",
                "    finish(sink ticket);\n    if fail { hidden(); }",
            );
        let source = format!(
            "{source}\npub fn main() -> u64 {{ handle Stop in {{ run_case() }} with {{ return value => value, stop(_) => 0 }} }}"
        );
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("an unrelated abort must not escape the checked Fail poll");
        assert!(error.contains("E0402"), "{error}");
    });
}

#[test]
fn stage2_resumes_linear_generator_effects_with_a_live_capture() {
    const SOURCE: &str = r#"
linear effect Ask { fn ask(base: u64) -> u64; }
linear struct Ticket { amount: u64 }
fn finish(sink ticket: Ticket) {
    let Ticket { amount: _ } = ticket;
}
linear gen fn items(sink ticket: Ticket) -> u64 eff [Ask] {
    yield Ask::ask(ticket.amount);
    yield Ask::ask(ticket.amount +% 1);
    finish(sink ticket);
}
fn run_case() -> u64 {
    let mut cursor = items(sink Ticket { amount: 10 });
    let first: Option[u64] = handle Ask in { cursor.next() } with {
        return value => value, ask(base, resume) => resume(base +% 10),
    };
    let second: Option[u64] = handle Ask in { cursor.next() } with {
        return value => value, ask(base, resume) => resume(base +% 10),
    };
    let done: Option[u64] = handle Ask in { cursor.next() } with {
        return value => value, ask(base, resume) => resume(base +% 10),
    };
    handle Ask in { (sink cursor).drain() } with {
        return value => value, ask(base, resume) => resume(base +% 10),
    };
    let pending = items(sink Ticket { amount: 1 });
    handle Ask in { (sink pending).drain() } with {
        return value => value, ask(base, resume) => resume(base +% 10),
    };
    match (first, second, done) {
        (Option::Some(20), Option::Some(21), Option::None) => 42,
        _ => 0,
    }
}
pub fn main() -> u64 { run_case() }
"#;
    with_large_stack(|| {
        let component = build_std("generator-linear-capture-resumption", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);

        let stem = "generator-linear-capture-discarded-resumption";
        let source = SOURCE.replacen(
            "ask(base, resume) => resume(base +% 10)",
            "ask(_, resume) => Option::None",
            1,
        );
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("a live generator capture requires its handler to resume");
        assert!(error.contains("E0302"), "{error}");

        let stem = "generator-linear-capture-post-resume-abort";
        let source = SOURCE
            .replacen("ask(base, resume) => resume(base +% 10)", "ask(base, resume) => { let value = resume(base +% 10); Stop::stop(); value }", 1)
            .replace("fn run_case() -> u64", "effect Stop { fn stop(); }\nfn run_case() -> u64 eff [Stop]")
            .replace("pub fn main() -> u64 { run_case() }", "pub fn main() -> u64 { handle Stop in { run_case() } with { return value => value, stop(_) => 0 } }");
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("an effect after resumption could abandon the republished capture");
        assert!(error.contains("E0402"), "{error}");

        let stem = "generator-linear-capture-ambient-drain";
        let source = SOURCE
            .replace(
                "handle Ask in { (sink pending).drain() } with {\n        return value => value, ask(base, resume) => resume(base +% 10),\n    };",
                "(sink pending).drain();",
            )
            .replace("fn run_case() -> u64", "fn run_case() -> u64 eff [Ask]")
            .replace("pub fn main() -> u64 { run_case() }", "pub fn main() -> u64 { handle Ask in { run_case() } with { return value => value, ask(base, resume) => resume(base +% 10) } }");
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("a declared ambient effect alone cannot protect a consuming drain");
        assert!(error.contains("E0402"), "{error}");
    });
}

#[test]
fn stage2_handles_a_linear_generators_complete_effect_row() {
    const SOURCE: &str = r#"
linear effect Ask { fn ask(increment: bool, x: u64) -> u64; }
linear effect Scale { fn scale(x: u64) -> u64; }
fn request(x: u64) -> u64 eff [Ask] { Ask::ask(true, x) }
fn adjust(x: u64) -> u64 eff [Ask, Scale] { Scale::scale(request(x)) }
linear struct Ticket { amount: u64 }
fn finish(sink ticket: Ticket) { let Ticket { amount: _ } = ticket; }
linear gen fn items(sink ticket: Ticket) -> u64 eff [Ask, Scale] {
    yield adjust(ticket.amount);
    finish(sink ticket);
}
pub fn main() -> u64 {
    let mut cursor = items(sink Ticket { amount: 20 });
    let first: Option[u64] = handle Ask in {
        handle Scale in { cursor.next() } with {
            return x => x, scale(x, k) => k(x *% 2),
        }
    } with { return x => x, ask(increment, x, k) => if increment { k(x +% 1) } else { k(x) } };
    handle Scale in {
        handle Ask in { (sink cursor).drain() } with {
            return x => x, ask(increment, x, k) => if increment { k(x +% 1) } else { k(x) },
        }
    } with { return x => x, scale(x, k) => k(x *% 2) };
    first.unwrap_or(0)
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-multiple-linear-effects", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let stem = "generator-incomplete-handler-chain";
        let source = SOURCE.replacen("else { k(x) }", "else { Option::None }", 1);
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("every handler must resume while the frame owns a ticket");
        assert!(error.contains("E0309"), "{error}");
        let stem = "generator-handler-captured-owner";
        let source = SOURCE
            .replace("pub fn main()", "fn redeem(sink t: Ticket) -> u64 { let Ticket { amount } = t; amount }\npub fn main()")
            .replace("let mut cursor", "let extra = Ticket { amount: 2 }; let mut cursor")
            .replacen("k(x +% 1)", "k(redeem(sink extra))", 1)
            .replace("first.unwrap_or", "finish(sink extra); first.unwrap_or");
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("a resuming clause cannot consume an enclosing owner");
        assert!(error.contains("E0402"), "{error}");
    });
}

#[test]
fn stage2_lowers_linear_generators_that_destructure_over_ordinary_effects() {
    const GENERATOR: &str = r#"
linear struct Ticket { value: u64 }
copy struct Pair { low: u64, high: u64 }
effect Measure { fn read(sink input: u64) -> u64; }
effect Check { fn validate(sink input: u64) -> u64; }
fn consume(sink ticket: Ticket) -> u64 { let Ticket { value } = ticket; value }
linear gen fn observed(sink ticket: Ticket) -> Ticket eff [Measure, Check] {
    let Ticket { value } = ticket;
    let measured = if value == 0 { Check::validate(value) } else { Measure::read(value) };
    yield Ticket { value: Check::validate(measured) };
}
gen fn pairs(pair: Pair) -> u64 {
    let Pair { low, high } = pair;
    let (first, second): (u64, u64) = (low, high);
    yield first;
    yield second;
}
"#;
    with_large_stack(|| {
        let source = format!(
            "{GENERATOR}pub fn main() -> u64 {{
    let mut total: u64 = 0;
    let pair = Pair {{ low: 20, high: 22 }};
    for item in pairs(pair) {{
        total = total +% item;
    }}
    if total == 42 {{ 42 }} else {{ total }}
}}\n"
        );
        let component = build_std("generator-destructuring-lets", &[], &source);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        // An abortable handler cannot be proved to preserve the linear frame.
        let stem = "generator-abortable-handler-owner";
        let source = format!(
            "{GENERATOR}pub fn main() -> u64 {{
    let mut cursor = observed(sink Ticket {{ value: 5 }});
    let first: Option[Ticket] = handle Measure in {{
        handle Check in {{ cursor.next() }} with {{ return x => x, validate(input, k) => k(input +% 1) }}
    }} with {{ return x => x, read(input, k) => k(input *% 2) }};
    match first {{
        Option::Some(ticket) => consume(sink ticket),
        Option::None => 0
    }}
}}\n"
        );
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("ordinary handlers may abort while the frame owns a ticket");
        assert!(error.contains("E0402"), "{error}");
    });
}

#[test]
fn stage2_transfers_linear_capture_owners_in_yield_order() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
linear gen fn items(sink first: Ticket, sink last: Ticket) -> Ticket {
    yield first;
    yield last;
}
pub fn main() -> u64 {
    let first = Ticket { amount: 4 };
    let last = Ticket { amount: 2 };
    let mut total: u64 = 0;
    for ticket in items(sink first, sink last) {
        let Ticket { amount } = ticket;
        total = total *% 10 +% amount;
    }
    total
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-linear-capture-transfer", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_preserves_generator_comparison_operand_widths() {
    const SOURCE: &str = r#"
gen fn checks(minimum: i64, maximum: u64, zero: f32, nan: f64) -> u64 {
    let signed: bool = { yield 1; minimum } < 0;
    if signed { yield 2; }
    let unsigned: bool = 9223372036854775808 <= { yield 3; maximum };
    if unsigned { yield 4; }
    let equal: bool = { yield 5; zero } == 0.0;
    if equal { yield 6; }
    let distinct: bool = nan != { yield 7; nan };
    if distinct { yield 8; }
    let ordered: bool = { yield 9; nan } >= nan;
    if ordered { yield 0; }
    let greater: bool = zero > { yield 1; -3.25 };
    if greater { yield 2; }
}
pub fn main() -> u64 {
    let mut digits: u64 = 0;
    for n in checks(-9223372036854775808, 18446744073709551615, -0.0, from_bits_f64(9221120237041090560)) {
        digits = digits *% 10 +% n;
    }
    if digits == 12345678912 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-comparison-widths", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let mismatched = SOURCE.replace("== 0.0", "== maximum");
        let stem = "generator-comparison-mismatched";
        let error = build(stem, &manifest(stem, &[], &[]), &mismatched)
            .expect_err("reject f32 and u64 operands of a suspended comparison");
        assert!(
            error.contains("requires supported affine suspension points"),
            "{error}"
        );
    });
}

#[test]
fn stage2_moves_linear_generator_captures_along_selected_edges() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
fn finish(sink ticket: Ticket) {
    let Ticket { amount: _ } = ticket;
}
linear gen fn items(sink left: Ticket, sink right: Ticket, chosen: bool) -> u64 {
    if chosen {
        finish(sink left);
        yield right.amount;
        finish(sink right);
        return;
    } else {
        finish(sink right);
        yield left.amount;
        finish(sink left);
    }
}
fn read(chosen: bool) -> u64 {
    let left = Ticket { amount: 19 };
    let right = Ticket { amount: 23 };
    let mut total: u64 = 0;
    for value in items(sink left, sink right, chosen) { total = total +% value; }
    total
}
pub fn main() -> u64 { read(true) +% read(false) }
"#;
    const BAD_JOIN: &str = r#"
linear gen fn inconsistent(sink ticket: Ticket, chosen: bool) -> u64 {
    if chosen { yield 1; finish(sink ticket); }
    yield 2;
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-linear-branch-captures", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);

        let stem = "generator-linear-branch-live-on-return";
        let abandoned = SOURCE.replace(
            "        finish(sink right);\n        return;",
            "        return;",
        );
        let error = build(stem, &manifest(stem, &[], &[]), &abandoned)
            .expect_err("return cannot abandon the restored branch capture");
        assert!(error.contains("E0302"), "{error}");

        let stem = "generator-linear-branch-inconsistent-join";
        let inconsistent = format!("{SOURCE}{BAD_JOIN}");
        let error = build(stem, &manifest(stem, &[], &[]), &inconsistent)
            .expect_err("joining branches cannot abandon a capture");
        assert!(error.contains("E0309"), "{error}");
    });
}

#[test]
fn stage2_resumes_generator_operands_in_evaluation_order() {
    const SOURCE: &str = r#"
fn difference(first: u64, second: u64) -> u64 { second -% first }
fn after(unit: ()) -> u64 { 3 }
fn complete(unit: ()) -> () { unit }

gen fn items(chosen: bool) -> u64 {
    let mut ticks: u64 = 0;
    yield ({ yield 1; ticks = ticks +% 1; ticks } +% { yield 2; ticks = ticks +% 1; ticks });
    if ({ yield 4; chosen } && { yield 5; false }) || { yield 6; true } {
        yield ticks;
    }
    if chosen || { yield 7; false } { yield 8; }
    yield difference(ticks, { yield 9; ticks = ticks +% 1; ticks });
    yield after(yield 2);
    complete(yield 4)
}

fn digits(chosen: bool) -> u64 {
    let mut stream = items(chosen);
    let mut result: u64 = 0;
    for item in inout stream { result = result *% 10 +% item; }
    match stream.next() { Option::None => result, Option::Some(_) => 0 }
}

pub fn main() -> u64 {
    if digits(true) == 1234562891234 && digits(false) == 123462791234 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-operand-order", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_infers_generator_items_and_resumes_composite_operands() {
    const SOURCE: &str = r#"
copy struct Counter { count: u64 }
fn value() -> u64 { 23 }
fn identity[T: mod copy](item: T) -> T { item }
gen fn inferred() { yield 1; yield identity(value()); }
gen fn composite() -> u64 {
    let mut number: u64 = 1;
    let pair: (u64, bool) = (
        { yield 2; number },
        !{ yield 3; number = 11; false }
    );
    let field: u64 = identity[u64](({ yield 4; Counter { count: number } }).count);
    match pair { (saved, true) => { yield saved +% field; }, _ => {} }
}
pub fn main() -> u64 {
    let mut total: u64 = 0;
    for x in inferred() { total = total +% x; }
    for x in composite() { total = total +% x; }
    if total == 45 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-composite-operands", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_resumes_typed_copy_initializers() {
    const SOURCE: &str = r#"
gen fn items(chosen: bool) -> u64 {
    let mut outer: u64 = 5;
    let result: u64 = {
        let outer: u64 = {
            outer = wrapping_add(outer, 2);
            yield 10;
            12
        };
        if chosen { yield outer; 13 } else { 100 }
    };
    yield result;
    yield outer;
}

pub fn main() -> u64 {
    let mut cursor = items(true);
    let mut total: u64 = 0;
    for item in inout cursor { total = wrapping_add(total, item); }
    match cursor.next() {
        Option::None => total,
        Option::Some(_) => 0,
    }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-copy-initializer", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("resume a Stage 2 initializer"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_generators_transfer_noncopy_locals_between_polls() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
affine struct Packet { amount: u64 }
fn redeem(sink ticket: Ticket) -> u64 {
    let Ticket { amount } = ticket;
    amount
}
fn unpack(sink packet: Packet) -> u64 {
    let Packet { amount } = packet;
    amount
}
linear gen fn tickets(chosen: bool) -> u64 {
    let ticket: Ticket = { yield 1; Ticket { amount: 19 } };
    if chosen { yield 2; }
    let amount: u64 = redeem(sink ticket);
    yield amount;
    yield 1;
}
gen fn packets() -> u64 {
    let packet: Packet = Packet { amount: 17 };
    yield 1;
    let amount: u64 = unpack(sink packet);
    yield amount;
    yield 1;
}
pub fn main() -> u64 {
    let mut total: u64 = 0;
    for amount in tickets(true) { total = wrapping_add(total, amount); }
    for amount in packets() { total = wrapping_add(total, amount); }
    total
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-noncopy-locals", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        for (stem, from, to, diagnostic) in [
            (
                "generator-linear-local-abandoned",
                "let amount: u64 = redeem(sink ticket);",
                "let amount: u64 = 0;",
                "E0302",
            ),
            (
                "generator-linear-local-reused",
                "let amount: u64 = redeem(sink ticket);",
                "redeem(sink ticket); let amount: u64 = redeem(sink ticket);",
                "E0303",
            ),
            (
                "generator-affine-local-reused",
                "let amount: u64 = unpack(sink packet);",
                "unpack(sink packet); let amount: u64 = unpack(sink packet);",
                "E0303",
            ),
        ] {
            let source = SOURCE.replace(from, to);
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject unsafe moves of a generator local");
            assert!(error.contains(diagnostic), "{stem}: {error}");
        }
    });
}

#[test]
fn stage2_generators_hold_owned_sequences_in_their_frames() {
    const SOURCE: &str = r#"
gen fn words(sink wire: ChunkSeq[u64]) -> u64 {
    let mut index: u64 = 0;
    while index < wire.len() {
        let word: u64 = match wire.try_get(index) {
            Option::Some(found) => found,
            Option::None => 0,
        };
        yield word;
        index = wrapping_add(index, 1);
    }
}

gen fn pair(sink wire: ChunkSeq[u64]) -> u64 {
    let first: u64 = match wire.try_get(0) {
        Option::Some(found) => found,
        Option::None => 0,
    };
    yield first;
    let second: u64 = match wire.try_get(1) {
        Option::Some(found) => found,
        Option::None => 0,
    };
    yield second;
}

fn sum_words(sink wire: ChunkSeq[u64]) -> u64 {
    let mut total: u64 = 0;
    for word in wire {
        total = wrapping_add(total, word);
    }
    total
}

// The last segment may consume the captured sequence: nothing resumes after it.
gen fn then_total(sink wire: ChunkSeq[u64]) -> u64 {
    yield wire.len();
    let total: u64 = sum_words(sink wire);
    yield total;
}

gen fn lengths(count: u64) -> u64 {
    let mut seen: ChunkSeq[u64] = ChunkSeq::new[u64]();
    let mut index: u64 = 0;
    while index < count {
        seen.push(wrapping_mul(index, 3));
        yield seen.len();
        index = wrapping_add(index, 1);
    }
}

pub fn main() -> u64 {
    let mut wire = ChunkSeq::new[u64]();
    wire.push(20);
    wire.push(22);
    wire.push(100);
    let mut total: u64 = 0;
    let mut cursor = words(sink wire);
    for word in inout cursor {
        total = wrapping_add(total, word);
    }
    if total != 142 { return 0; }
    let mut two = ChunkSeq::new[u64]();
    two.push(5);
    two.push(7);
    let mut both = pair(sink two);
    let mut pair_total: u64 = 0;
    for word in inout both {
        pair_total = wrapping_add(pair_total, word);
    }
    if pair_total != 12 { return 0; }
    let mut tail = ChunkSeq::new[u64]();
    tail.push(30);
    tail.push(12);
    let mut consumed = then_total(sink tail);
    let mut consumed_total: u64 = 0;
    for value in inout consumed {
        consumed_total = wrapping_add(consumed_total, value);
    }
    if consumed_total != 44 { return 0; }
    let mut counted: u64 = 0;
    let mut sizes = lengths(4);
    for size in inout sizes {
        counted = wrapping_add(counted, size);
    }
    if counted != 10 { return 0; }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-owned-sequences", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the Stage 2 generator"),
            PROBE_OK
        );
        let borrowed = "gen fn words(in wire: ChunkSeq[u64]) -> u64 { yield wire.len(); }
            pub fn main() -> u64 { 0 }";
        let stem = "generator-borrowed-sequence";
        // Nothing consumes it, so push style drops it: no frame is needed.
        build(stem, &manifest(stem, &[], &[]), borrowed)
            .expect("drop a borrowed generator that nothing consumes");
        let consumed = "gen fn words(in wire: ChunkSeq[u64]) -> u64 { yield wire.len(); }
            pub fn main() -> u64 { let wire = ChunkSeq::new[u64](); let mut seen = words(wire); 0 }";
        let stem = "generator-borrowed-sequence-unconsumed";
        let error = build(stem, &manifest(stem, &[], &[]), consumed)
            .expect_err("a borrowed generator used outside a `for` loop has no frame");
        assert!(!error.is_empty(), "{error}");
    });
}

#[test]
fn stage2_generators_hold_owned_strings_in_their_frames() {
    // A `String` capture and a `String` local move through the frame by
    // exchange with an empty string, like a `ChunkSeq`.
    const SOURCE: &str = r#"
gen fn lengths(sink text: String) -> u64 {
    yield text.len();
    yield wrapping_add(text.len(), 100);
}

gen fn growing(sink seed: String, count: u64) -> u64 {
    let mut buffer = String::new();
    buffer.push_str("ab");
    let mut index: u64 = 0;
    while index < count {
        buffer.push_str("cd");
        yield wrapping_add(buffer.len(), seed.len());
        index = wrapping_add(index, 1);
    }
    yield wrapping_add(1000, seed.len());
}

pub fn main() -> u64 {
    let mut owned = String::new();
    owned.push_str("abcd");
    let mut total: u64 = 0;
    let mut cursor = lengths(sink owned);
    for n in inout cursor { total = wrapping_add(total, n); }
    if total != 108 { return 0; }
    let mut seed = String::new();
    seed.push_str("xyz");
    let mut grown: u64 = 0;
    let mut stream = growing(sink seed, 3);
    for n in inout stream { grown = wrapping_add(grown, n); }
    if grown != 1030 { return 0; }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-owned-strings", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the Stage 2 string generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_types_suspending_matches_in_copy_bounded_generic_generators() {
    // The match binds a payload of the type parameter, which only the
    // checker's probe pass can type; each instantiation gets its own frame.
    const SOURCE: &str = r#"
gen fn items[T: mod copy](sink wire: ChunkSeq[T]) -> T {
    let mut index: u64 = 0;
    while index < wire.len() {
        match wire.try_get(index) {
            Option::Some(found) => { yield found; },
            Option::None => {},
        }
        index = wrapping_add(index, 1);
    }
}

gen fn first_or[T: mod copy](sink wire: ChunkSeq[T], fallback: T) -> T {
    match wire.try_get(0) {
        Option::Some(found) => { yield found; },
        Option::None => { yield fallback; },
    }
}

pub fn main() -> u64 {
    let mut wide = ChunkSeq::new[u64]();
    wide.push(4);
    wide.push(9);
    let mut narrow = ChunkSeq::new[u8]();
    narrow.push(1);
    narrow.push(2);
    narrow.push(3);
    let mut total: u64 = 0;
    let mut cursor = items[u64](sink wide);
    for word in inout cursor { total = wrapping_add(total, word); }
    let mut other = items[u8](sink narrow);
    for byte in inout other { total = wrapping_add(total, wrapping_mul(1000, widen_u64(byte))); }
    if total != 6013 { return 0; }
    let mut empty = ChunkSeq::new[u64]();
    let mut seen: u64 = 0;
    let mut fallback = first_or[u64](sink empty, 29);
    for word in inout fallback { seen = wrapping_add(seen, word); }
    if seen != 29 { return 0; }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-generic-probe", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the generic Stage 2 generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_resumes_generators_inside_branches_and_loops() {
    const SOURCE: &str = r#"
gen fn items(start: u64) {
    let mut count: u64 = 0;
    let mut total: u64 = start;
    while count < 6 {
        count = wrapping_add(count, 1);
        if count == 2 { continue; }
        if count == 5 { break; }
        match count {
            3 => {
                let total: u64 = {
                    total = wrapping_add(total, 2);
                    7
                };
                if count == 3 { yield total; }
            },
            1 | 4 => { yield count; },
            _ => { yield 100; },
        }
    }
    yield total;
    return;
}

gen fn early_exit(stop: bool) -> u64 {
    if stop { return; }
    yield 100;
}

pub fn main() -> u64 {
    let mut cursor = items(28);
    let mut total: u64 = 0;
    for item in inout cursor { total = wrapping_add(total, item); }
    if let Option::Some(_) = cursor.next() { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    for item in early_exit(true) { total = wrapping_add(total, item); }
    total
}
"#;
    with_large_stack(|| {
        let component = build_std("structured-generator-resumption", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the structured Stage 2 generator"),
            PROBE_OK
        );
        let unsupported = "fn use_borrow(inout value: u64, unit: ()) { value = 1; }
            gen fn nested() -> u64 { let mut n: u64 = 0; use_borrow(inout n, yield 1); }
            pub fn main() -> u64 { 0 }";
        let stem = "unplanned-generator-suspension";
        let error = build(stem, &manifest(stem, &[], &[]), unsupported)
            .expect_err("reject suspension with an outstanding inout argument");
        assert!(
            error.contains("requires supported affine suspension points"),
            "{error}"
        );
    });
}

#[test]
fn stage2_lowers_generators_with_types_from_the_checker() {
    // No local is annotated and the item type is omitted: both come from the
    // probe pass of type-aware generator lowering (issue #5442).
    const SOURCE: &str = r#"
gen fn count(first: u64) {
    let second = wrapping_add(first, 1);
    let third = wrapping_add(second, 1);
    yield first;
    yield second;
    yield third;
}

gen fn branching(limit: u64) {
    let mut index = 0;
    let bound = wrapping_add(limit, 0);
    while index < bound {
        let doubled = wrapping_add(index, index);
        if doubled == 2 { yield doubled; }
        index = wrapping_add(index, 1);
    }
}

pub fn main() -> u64 {
    let mut total: u64 = 0;
    for item in count(10) { total = wrapping_add(total, item); }
    for item in branching(4) { total = wrapping_add(total, item); }
    if total == 35 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("checker-typed-generators", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the checker-typed Stage 2 generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_binds_pattern_names_across_generator_suspension() {
    // `value` is bound by a pattern of a match that suspends: its type comes
    // from the probe pass (issue #5442).
    const SOURCE: &str = r#"
fn maybe(index: u64) -> Option[u64] {
    if index < 3 { Option::Some(index) } else { Option::None }
}

gen fn walk(limit: u64) -> u64 {
    let mut index: u64 = 0;
    while index < limit {
        match maybe(index) {
            Option::Some(value) => {
                yield wrapping_add(value, 10);
                yield value;
            },
            Option::None => { yield 100; },
        }
        index = wrapping_add(index, 1);
    }
}

pub fn main() -> u64 {
    let mut total: u64 = 0;
    for item in walk(5) { total = wrapping_add(total, item); }
    if total == 236 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("pattern-bindings-across-suspension", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the pattern-binding Stage 2 generator"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_suspends_inside_range_for_loops() {
    // A `for` over a range that yields: the loop variable's type comes from
    // the probe pass (issue #5442).
    const SOURCE: &str = r#"
gen fn skipping(limit: u64) -> u64 {
    for index in 0..limit {
        if index == 2 { continue; }
        yield wrapping_add(index, 1);
    }
}

gen fn nested(rows: u64) -> u64 {
    for row in 0..rows {
        for column in 0..row {
            yield wrapping_add(wrapping_mul(row, 10), column);
        }
    }
}

pub fn main() -> u64 {
    let mut total: u64 = 0;
    for item in skipping(5) { total = wrapping_add(total, item); }
    for item in nested(4) { total = wrapping_add(total, item); }
    if total == 12 + (10 + 20 + 21 + 30 + 31 + 32) { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("range-for-across-suspension", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the range-for Stage 2 generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_suspends_inside_inclusive_range_for_loops() {
    // `lo..=hi` that yields: both bounds are visited, an empty range runs
    // nothing, and a bound at the type's maximum ends instead of wrapping.
    const SOURCE: &str = r#"
gen fn through(first: u64, last: u64) -> u64 {
    for index in first..=last {
        if index == 3 { continue; }
        yield index;
    }
}

gen fn at_maximum(first: u8) -> u8 {
    for index in first..=255 { yield index; }
}

fn pick(value: u64) -> u64 { value }
fn top() -> u8 { 255 }

gen fn computed(first: u64, last: u64) -> u64 {
    let low = pick(first);
    for index in low..=pick(last) { yield index; }
}

gen fn computed_maximum(first: u8) -> u8 {
    let low = first;
    for index in low..=top() { yield index; }
}

pub fn main() -> u64 {
    let mut total: u64 = 0;
    for item in through(1, 4) { total = wrapping_add(total, item); }
    if total != 1 + 2 + 4 { return 0; }
    let mut empty: u64 = 0;
    for _ in through(5, 4) { empty = wrapping_add(empty, 1); }
    if empty != 0 { return 0; }
    let mut single: u64 = 0;
    for item in through(9, 9) { single = wrapping_add(single, item); }
    if single != 9 { return 0; }
    let mut count: u64 = 0;
    for _ in at_maximum(253) { count = wrapping_add(count, 1); }
    if count != 3 { return 0; }
    let mut computed_total: u64 = 0;
    for item in computed(2, 4) { computed_total = wrapping_add(computed_total, item); }
    if computed_total != 2 + 3 + 4 { return 0; }
    let mut computed_count: u64 = 0;
    for _ in computed_maximum(254) { computed_count = wrapping_add(computed_count, 1); }
    if computed_count == 2 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("inclusive-range-for-across-suspension", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the inclusive range-for generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_suspends_inside_try_operands() {
    // A suspension inside the operand of `?`: the operand's value waits in
    // the frame, `?` runs when the generator resumes, and an error fuses it
    // (the probe pass types the saved operand).
    const FIXTURE: &str = include_str!("../../../tests/fixtures/lean_extract/generator_try.ves");
    const PROBE_ENTRY: &str = "fn main() -> u64 {";
    const PROBE_TOTAL: u64 = 20 + 21 + 20 + 1;
    let source = FIXTURE.replace(PROBE_ENTRY, "fn total() -> u64 {")
        + &format!(
            "\npub fn main() -> u64 {{ if total() == {PROBE_TOTAL} {{ 42 }} else {{ 0 }} }}\n"
        );
    with_large_stack(move || {
        let component = build_std("try-operand-across-suspension", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the try-operand generator"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_runs_generators_over_labeled_rows() {
    // Labeled effect rows on a generator (`left: Read`, `flag: Fail[bool]`):
    // each handler answers the operation the frame resumes under its label.
    const FIXTURE: &str =
        include_str!("../../../tests/fixtures/lean_extract/generator_labeled_row.ves");
    const PROBE_ENTRY: &str = "fn main() -> i64 {";
    const PROBE_TOTAL: i64 = 42;
    let source = FIXTURE.replace(PROBE_ENTRY, "fn total() -> i64 {")
        + &format!(
            "\npub fn main() -> u64 {{ if total() == {PROBE_TOTAL} {{ 42 }} else {{ 0 }} }}\n"
        );
    with_large_stack(move || {
        let component = build_std("labeled-row-generators", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the labeled-row generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_inlines_generators_with_borrowed_parameters() {
    // A generator that borrows a sequence keeps no frame: its consumer's
    // `for` loop runs the generator's body with each `yield` as the loop body
    // (issue #5442, push style).
    const SOURCE: &str = r#"
gen fn doubled(in values: ChunkSeq[u64]) -> u64 {
    let mut at: u64 = 0;
    while at < values.len() {
        if let Option::Some(value) = values.try_get(at) {
            yield wrapping_mul(value, 2);
        }
        at = wrapping_add(at, 1);
    }
}

pub fn main() -> u64 {
    let mut values = ChunkSeq::new[u64]();
    values.push(3);
    values.push(4);
    let mut total: u64 = 0;
    for item in doubled(values) { total = wrapping_add(total, item); }
    for item in doubled(values) { total = wrapping_add(total, wrapping_add(item, 1)); }
    if total == 14 + 16 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("borrowed-generator-parameters", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the push-style Stage 2 generator"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_borrows_push_generator_sources_through_consumers() {
    const SOURCE: &str = r#"
fn consume(sink values: ChunkSeq[u64]) -> u64 { values.len() }

gen fn producer(in values: ChunkSeq[u64]) -> u64 {
    GENERATOR_BODY
}

pub fn main() -> u64 {
    let mut values = ChunkSeq::new[u64]();
    values.push(10);
    values.push(20);
    let mut sum: u64 = 0;
    for item in producer(values) {
        CONSUMER
        sum = wrapping_add(sum, item);
    }
    values.push(12);
    wrapping_add(sum, values.try_get(2).unwrap_or(0))
}
"#;
    with_large_stack(|| {
        for (producer, body) in [
            ("indexed", "for item in values { yield item; }"),
            (
                "stepped",
                "let mut index: u64 = 0;
                 while index < values.len() {
                     if let Option::Some(value) = values.try_get(index) { yield value; }
                     index = wrapping_add(index, 1);
                 }",
            ),
        ] {
            let stem = format!("push-source-released-{producer}");
            let source = SOURCE
                .replace("GENERATOR_BODY", body)
                .replace("CONSUMER", "let count = values.len();");
            let component = build_std(&stem, &[], &source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("mutate after consuming the generator"),
                PROBE_OK
            );
            for (access, consumer) in [
                ("write", "values.push(73);"),
                ("move", "consume(sink values);"),
            ] {
                let stem = format!("push-source-{producer}-{access}");
                let invalid = SOURCE
                    .replace("GENERATOR_BODY", body)
                    .replace("CONSUMER", consumer);
                let error = build(&stem, &manifest(&stem, &[], &[]), &invalid)
                    .expect_err("reject access that overlaps the push generator's loan");
                assert!(
                    error.contains(
                        "E0301 cannot move or modify the borrowed generator source 'values'"
                    ),
                    "{error}"
                );
            }
        }
    });
}

#[test]
fn stage2_inlines_delegating_generators_over_borrowed_fields() {
    // Push style with a field place as the argument, and `yield from` between
    // two borrowed generators: both run in the consumer's loop.
    const SOURCE: &str = r#"
struct Book { words: ChunkSeq[u64], extra: ChunkSeq[u64] }

gen fn each(in values: ChunkSeq[u64]) -> u64 {
    for at in 0..values.len() {
        if let Option::Some(value) = values.try_get(at) {
            yield value;
        }
    }
}

gen fn both(in book: Book) -> u64 {
    yield from each(book.words);
    yield 100;
    yield from each(book.extra);
}

pub fn main() -> u64 {
    let mut words = ChunkSeq::new[u64]();
    words.push(1);
    words.push(2);
    let mut extra = ChunkSeq::new[u64]();
    extra.push(3);
    let book = Book { words: words, extra: extra };
    let mut total: u64 = 0;
    for item in both(book) { total = wrapping_add(total, item); }
    for item in each(book.extra) { total = wrapping_add(total, wrapping_mul(item, 10)); }
    if total == 106 + 30 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("borrowed-generator-delegation", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the delegating push-style generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_inlines_borrowed_generators_into_other_modules() {
    // The generator lives in `src/stream.ves`; its consumer is in `lib.ves`.
    const LIB: &str = r#"
use self::stream::{doubled};

pub fn main() -> u64 {
    let mut values = ChunkSeq::new[u64]();
    values.push(3);
    values.push(4);
    let mut total: u64 = 0;
    for item in doubled(values) { total = wrapping_add(total, item); }
    if total == 14 { 42 } else { 0 }
}
"#;
    const STREAM: &str = r#"
pub gen fn doubled(in values: ChunkSeq[u64]) -> u64 {
    for at in 0..values.len() {
        if let Option::Some(value) = values.try_get(at) {
            yield wrapping_mul(value, 2);
        }
    }
}
"#;
    with_large_stack(|| {
        let stem = "borrowed-generator-modules";
        let dir = fresh(stem);
        write_probe(&dir.join("wrap"), &manifest(stem, &[], &[]), LIB);
        std::fs::write(dir.join("wrap/src/stream.ves"), STREAM).unwrap();
        let component = build_dir(&dir).unwrap_or_else(|e| panic!("stage A on {stem}: {e}"));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the cross-module push-style generator"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_preserves_copy_match_bindings_across_generator_resumes() {
    const SOURCE: &str = r#"
fn packet(value: u64) -> Option[(u64, u64)] { Option::Some((value, 4)) }
fn outcome(fail: bool) -> Result[u64, u64] {
    if fail { Result::Err(1) } else { Result::Ok(2) }
}

gen fn child() -> u64 { yield 1; yield 2; }

gen fn readings(value: u64) -> u64 {
    match packet(2) {
        Option::Some((value, other)) => { yield value; yield other; },
        Option::None => { return; },
    }
    yield value;
    let mut cursor = child();
    for item in inout cursor { yield item; }
    match outcome(true) {
        Result::Ok(value) => { yield value; },
        Result::Err(value) => { yield value; },
    }
}

pub fn main() -> u64 {
    let mut cursor = readings(32);
    if let Option::Some(2) = cursor.next() {} else { return 0; }
    if let Option::Some(4) = cursor.next() {} else { return 0; }
    if let Option::Some(32) = cursor.next() {} else { return 0; }
    if let Option::Some(1) = cursor.next() {} else { return 0; }
    if let Option::Some(2) = cursor.next() {} else { return 0; }
    if let Option::Some(1) = cursor.next() {} else { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    42
}
"#;
    const OWNED_PATTERN: &str = r#"
fn packet() -> Option[ChunkSeq[u64]] { Option::Some(ChunkSeq::new[u64]()) }
gen fn readings() -> u64 {
    match packet() {
        Option::Some(words) => { yield words.len(); yield words.len(); },
        Option::None => { return; },
    }
}
pub fn main() -> u64 { 0 }
"#;
    with_large_stack(|| {
        let component = build_std("generator-bound-match-resumption", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("resume Stage 2 match arms and stream loop"),
            PROBE_OK
        );
        let stem = "generator-owned-match-binding";
        let error = build(stem, &manifest(stem, &[], &[]), OWNED_PATTERN)
            .expect_err("reject an owned pattern binding across suspension");
        assert!(
            error.contains("requires supported affine suspension points"),
            "{error}"
        );
    });
}

#[test]
fn stage2_resumes_generator_ranges_at_the_latch() {
    const SOURCE: &str = r#"
fn bound(inout calls: u64, digit: u64, value: u64) -> u64 {
    calls = wrapping_add(wrapping_mul(calls, 10), digit);
    value
}

gen fn readings(max: u64) -> u64 {
    let mut calls: u64 = 0;
    for index in { yield 10; bound(inout calls, 1, 1) }..bound(inout calls, 2, 5) {
        if index == 2 { continue; }
        if index == 4 { break; }
        yield index;
    }
    yield calls;
    for index in max..=max { yield index; continue; }
    for _ in max..max { yield 100; }
}

gen fn signed(first: i8, last: i8) -> i8 {
    for index in first..=last { yield index; }
}

pub fn main() -> u64 {
    let max: u64 = 18446744073709551615;
    let mut cursor = readings(max);
    if let Option::Some(10) = cursor.next() {} else { return 0; }
    if let Option::Some(1) = cursor.next() {} else { return 0; }
    if let Option::Some(3) = cursor.next() {} else { return 0; }
    if let Option::Some(12) = cursor.next() {} else { return 0; }
    if let Option::Some(value) = cursor.next() {
        if value != max { return 0; }
    } else { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    let mut negative = signed(-2, 0);
    if let Option::Some(-2) = negative.next() {} else { return 0; }
    if let Option::Some(-1) = negative.next() {} else { return 0; }
    if let Option::Some(0) = negative.next() {} else { return 0; }
    if let Option::Some(_) = negative.next() { return 0; }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-range-resumption", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("resume Stage 2 generator range loops"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_resumes_generator_loops_over_named_sequences() {
    const SOURCE: &str = r#"
affine struct Bucket[T: mod copy] { items: ChunkSeq[T] }
affine struct Store { bucket: Bucket[u64], seen: u64 }
copy struct Row { samples: [u64; 2] }
gen fn fixed() -> u64 {
    let row: Row = Row { samples: [19, 23] };
    for sample in row.samples { yield sample; }
}
fn count(in source: ChunkSeq[u64]) -> u64 { source.len() }

gen fn captured(sink store: Store) -> u64 {
    for item in store.bucket.items { yield item; }
}

gen fn projected() -> u64 {
    let mut items = ChunkSeq::new[u64]();
    items.push(19);
    items.push(21);
    let mut store: Store = Store { bucket: Bucket { items }, seen: 0 };
    for item in store.bucket.items {
        yield item;
        store.seen = wrapping_add(store.seen, 1);
    }
    yield store.seen;
}

gen fn readings(sink source: ChunkSeq[u64]) -> u64 {
    for item in source {
        if item == 2 { continue; }
        if item == 4 { break; }
        yield wrapping_add(item, count(in source));
    }
    yield count(in source);
    for source in source { yield source; }
}

gen fn growing() -> u64 {
    let mut source = ChunkSeq::new[u64]();
    source.push(20);
    for item in source { yield item; }
    source.push(22);
    yield source.try_get(1).unwrap_or(0);
}

pub fn main() -> u64 {
    let mut source = ChunkSeq::new[u64]();
    source.push(1); source.push(2); source.push(3); source.push(4);
    let mut cursor = readings(sink source);
    if let Option::Some(5) = cursor.next() {} else { return 0; }
    if let Option::Some(7) = cursor.next() {} else { return 0; }
    if let Option::Some(4) = cursor.next() {} else { return 0; }
    if let Option::Some(1) = cursor.next() {} else { return 0; }
    if let Option::Some(2) = cursor.next() {} else { return 0; }
    if let Option::Some(3) = cursor.next() {} else { return 0; }
    if let Option::Some(4) = cursor.next() {} else { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    let mut total: u64 = 0;
    for item in growing() { total = wrapping_add(total, item); }
    if total != 42 { return 0; }
    let mut projected_sum: u64 = 0;
    for item in projected() { projected_sum = wrapping_add(projected_sum, item); }
    if projected_sum != 42 { return 0; }
    let mut array_sum: u64 = 0;
    for item in fixed() { array_sum = wrapping_add(array_sum, item); }
    if array_sum != 42 { return 0; }
    let mut items = ChunkSeq::new[u64]();
    items.push(42);
    let store = Store { bucket: Bucket { items }, seen: 0 };
    let mut cursor2 = captured(sink store);
    cursor2.next().unwrap_or(0)
}
"#;
    const INVALID: &str = r#"
fn mutate(inout source: ChunkSeq[u64]) -> () { source.push(73); }
fn consume(sink source: ChunkSeq[u64]) -> u64 { source.len() }

gen fn invalid() -> u64 {
    let mut source = ChunkSeq::new[u64]();
    source.push(1);
    for item in source {
        MUTATION
        yield item;
    }
}
pub fn main() -> u64 { 0 }
"#;
    with_large_stack(|| {
        let component = build_std("generator-named-sequence-resumption", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("resume loops over named Stage 2 sequences"),
            PROBE_OK
        );
        let stem = "generator-sequence-projected-write";
        let overlapping = SOURCE.replace(
            "store.seen = wrapping_add(store.seen, 1);",
            "store.bucket.items.push(1);",
        );
        let error = build(stem, &manifest(stem, &[], &[]), &overlapping)
            .expect_err("reject writes overlapping the projected sequence");
        assert!(
            error.contains("E0301")
                && error.contains("cannot move or modify the iterated sequence 'store'"),
            "{error}"
        );
        for (stem, operation) in [
            ("generator-sequence-push", "source.push(73);"),
            ("generator-sequence-write", "source = ChunkSeq::new[u64]();"),
            ("generator-sequence-loan", "mutate(inout source);"),
            ("generator-sequence-move", "consume(sink source);"),
            (
                "generator-sequence-view",
                "let view = source.as_slice_mut();",
            ),
        ] {
            let source = INVALID.replace("MUTATION", operation);
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject access overlapping the iterated sequence's loan");
            assert!(
                error.contains("E0301")
                    && error.contains("cannot move or modify the iterated sequence 'source'"),
                "{error}"
            );
        }
    });
}

#[test]
fn stage2_resumes_generator_loops_over_fresh_owned_sources() {
    const SOURCE: &str = r#"
fn batch(empty: bool) -> ChunkSeq[u64] {
    let mut values = ChunkSeq::new[u64]();
    if !empty { values.push(1); values.push(2); values.push(3); values.push(4); }
    values
}

gen fn child(start: u64) -> u64 { yield start; yield wrapping_add(start, 1); }

gen fn readings() -> u64 {
    for item in batch(true) { yield item; }
    for item in batch(false) {
        if item == 2 { continue; }
        if item == 4 { break; }
        yield item;
    }
    for item in child(20) { yield item; }
    yield 42;
}

pub fn main() -> u64 {
    let mut cursor = readings();
    if let Option::Some(1) = cursor.next() {} else { return 0; }
    if let Option::Some(3) = cursor.next() {} else { return 0; }
    if let Option::Some(20) = cursor.next() {} else { return 0; }
    if let Option::Some(21) = cursor.next() {} else { return 0; }
    if let Option::Some(42) = cursor.next() {} else { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-fresh-iteration-resumption", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("resume loops over fresh Stage 2 sources"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_push_style_consumers_may_continue_and_return() {
    // The consumer's body skips an item with `continue`, jumps inside an inner
    // loop, and leaves its function with `return`.
    const SOURCE: &str = r#"
gen fn items(in values: ChunkSeq[u64]) -> u64 {
    for at in 0..values.len() {
        if let Option::Some(value) = values.try_get(at) {
            yield value;
        }
    }
}

fn skipping(in values: ChunkSeq[u64]) -> u64 {
    let mut total: u64 = 0;
    for item in items(values) {
        if item == 2 { continue; }
        let mut spin: u64 = 0;
        loop {
            spin = wrapping_add(spin, 1);
            if spin == 3 { break; }
            continue;
        }
        total = wrapping_add(total, wrapping_add(item, spin));
    }
    total
}

fn first_big(in values: ChunkSeq[u64]) -> u64 {
    for item in items(values) {
        if item > 4 { return item; }
    }
    0
}

pub fn main() -> u64 {
    let mut values = ChunkSeq::new[u64]();
    values.push(1);
    values.push(2);
    values.push(5);
    values.push(9);
    if skipping(values) != (1 + 3) + (5 + 3) + (9 + 3) { return 0; }
    if first_big(values) != 5 { return 0; }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("push-style-jumps", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the push-style consumers"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_push_style_consumers_may_break() {
    // The consumer's own `break` ends the whole expansion: out of the
    // generator's nested loops and its `yield from` delegate, without running
    // any statement after the yield that met it.
    const SOURCE: &str = r#"
gen fn row(in values: ChunkSeq[u64], base: u64) -> u64 {
    for at in 0..values.len() {
        if let Option::Some(value) = values.try_get(at) {
            yield wrapping_add(base, value);
        }
    }
}

gen fn grid(in values: ChunkSeq[u64]) -> u64 {
    for outer in 0..3 {
        let base = wrapping_mul(outer, 100);
        yield from row(values, base);
        yield 7;
    }
    yield 999;
}

fn until(in values: ChunkSeq[u64], limit: u64, inout count: u64) -> u64 {
    let mut last: u64 = 0;
    for item in grid(values) {
        count = wrapping_add(count, 1);
        if item >= limit { break; }
        last = item;
    }
    last
}

fn inner_break(in values: ChunkSeq[u64]) -> u64 {
    let mut total: u64 = 0;
    for item in grid(values) {
        let mut spin: u64 = 0;
        loop {
            spin = wrapping_add(spin, 1);
            if spin == 2 { break; }
        }
        total = wrapping_add(total, wrapping_add(item, spin));
        if item == 102 { break; }
    }
    total
}

pub fn main() -> u64 {
    let mut values = ChunkSeq::new[u64]();
    values.push(1);
    values.push(2);
    let mut count: u64 = 0;
    // 1 2 7 101 102 7 ...: stops at 101, having seen 1 2 7 101.
    let got = until(values, 100, inout count);
    if got != 7 { return 1; }
    if count != 4 { return 2; }
    // Never reached: the limit is past every item but the last.
    let mut all: u64 = 0;
    if until(values, 998, inout all) != 7 { return 3; }
    if all != 3 * 3 + 1 { return 4; }
    // 1 2 7 101 102: the inner loop's break is unchanged.
    if inner_break(values) != (1 + 2) + (2 + 2) + (7 + 2) + (101 + 2) + (102 + 2) + (0 + 0) {
        return 5;
    }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("push-style-break", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the breaking push-style consumers"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_first_class_handler_corpus() {
    // The same sources are compared to the Rust evaluator in native_handlers.
    // Wrap only the result so run() can use the gate's nullary u64 interface.
    with_large_stack(|| {
        let dir = repo().join("tests/fixtures/native_handlers");
        for (name, expected) in [
            ("abort_through_handlers", -1),
            ("borrowed_after_resume", 42),
            ("borrowed_fields", 42),
            ("deep_recursion", 4001),
            ("effect_instances", 114),
            ("forward_resume", 42),
            ("forwarded_abandon", 7),
            ("inout_record", 42),
            ("nested_forwarding", 6062),
            ("option_resume", 42),
            ("resume_then_compute", 42),
            ("returned_closures", 42),
            ("runtime_closures", 6004),
            ("shared_function", 42),
            ("shared_locals", 40403),
            ("stateful_counter", 3),
            ("tuple_continuation", 42),
            ("unresumed", 136),
            ("widened_function_value", 43),
            ("wide_operation", 42),
            ("write_after_resume", 42),
        ] {
            let src = std::fs::read_to_string(dir.join(format!("{name}.ves")))
                .unwrap()
                .replacen("fn main()", "fn program()", 1);
            let source = format!(
                "{src}\npub fn main() -> u64 {{ if program() == {expected} {{ 42 }} else {{ 0 }} }}"
            );
            let stem = name.replace('_', "-");
            let component = build_std(&stem, &[], &source);
            assert_eq!(
                run(&component, &Ctx::default()).unwrap(),
                PROBE_OK,
                "{name}"
            );
        }
        let src = std::fs::read_to_string(dir.join("generic_record.ves"))
            .unwrap()
            .replacen("fn main()", "fn program()", 1);
        let source = format!(
            "{src}\npub fn main() -> u64 {{ let (n, b) = program(); if b && n == 42 {{ 42 }} else {{ 0 }} }}"
        );
        let component = build_std("generic-record", &[], &source);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let forwarded = std::fs::read_to_string(dir.join("forward_resume.ves"))
            .unwrap()
            .replacen("fn main()", "fn program()", 1)
            .replace("-> T) -> T", "-> T, sink n: i64) -> T")
            .replace("k(20)", "k(n)")
            .replace("resume(sink k)", "resume(sink k, 20)");
        let source = format!(
            "{forwarded}\npub fn main() -> u64 {{ if program() == 42 {{ 42 }} else {{ 0 }} }}"
        );
        let component = build_std("forward-argument", &[], &source);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let repeated = source.replace(
            "wrapping_mul(resume(sink k, 20), 2)",
            "wrapping_add(resume(sink k, 20), resume(sink k, 20))",
        );
        let stem = "forward-twice";
        let error = build(stem, &manifest(stem, &[], &[]), &repeated)
            .expect_err("a helper cannot consume the same continuation twice");
        assert!(error.contains("E0303"), "{error}");
    });
}

#[test]
fn stage2_source_contracts() {
    const LABELED: &str = r#"
linear effect Ask { fn ask() -> u64; }
fn get() -> u64 eff [outer: Ask @ == 1, inner: Ask @ == 1] { outer.ask() +% inner.ask() }
pub fn main() -> u64 eff [Fuel @ <= 5] {
    handle outer: Ask in {
        handle inner: Ask in { get() } with {
            return n => n, ask(k) => k(1 +% 1),
        }
    } with { return n => n, ask(k) => k(39 +% 1), }
}
"#;
    const TICKS: &str = r#"
fn run[k: clock](initial: u64) -> u64 {
    let held: Later[k, u64] = delay[k](initial);
    let value = force_tick[k](held);
    guarded_fix[k](value, 2, |prior: Later[k, u64]| force_tick[k](prior) +% 1)
}
pub fn main() -> u64 { run[u64](40) }
"#;
    const SYMBOLIC: &str = r#"
fn repeat[T](in item: T, n: u32) -> u64 eff [Fuel @ <= n] {
    let mut total: u64 = 0;
    for i in 0..n { total = total +% 1; }
    total
}
fn pair(x: u32, y: u32) -> u64 eff [Fuel @ <= x + y + 1] {
    repeat(1, y) +% repeat(2, x)
}
pub fn main() -> u64 eff [Fuel @ <= 43] { pair(20, 22) }
"#;
    const COUNTDOWN: &str = r#"
fn count(n: u32) -> u64 eff [Fuel @ <= 3 * n + 1, Stack @ <= n + 1] {
    if n == 0 { 0 } else { count(n -% 1) +% 1 }
}
pub fn main() -> u64 eff [Fuel @ <= 127, Stack @ <= 44] { count(42) }
"#;
    const HANDLED: &str = r#"
effect Count { fn tick() -> u64; }
fn twice() -> u64 eff [Count @ <= 2] { Count::tick() +% Count::tick() }
pub fn main() -> u64 eff [Fuel @ <= 6] {
    handle Count in { twice() } with {
        return n => n +% 0,
        tick(k) => k(20 +% 1),
    }
}
"#;
    const GRADED: &str = r#"
effect Count { fn tick() -> u64; }
fn twice() -> u64 eff [Count @ <= 2] { Count::tick() +% Count::tick() }
pub fn main() -> u64 { handle Count in { twice() } with { return n => n, tick(k) => k(21), } }
"#;
    const CLOCK: &str = r#"
fn delayed[k: clock](value: Later[k, u64]) -> Later[k, u64] { value }
pub fn main() -> u64 { 42 }
"#;
    const MASKED: &str = r#"
fn same(x: u8, y: u8) -> bool { (x & 63) == (y & 63) }
copy quotient Key = repr u8 modulo same {
    @respects pub fn make(value: u8) -> Key { Key { repr: value } }
    @respects pub fn read(in self) -> u8 { self.repr & 63 }
    @respects pub fn advance(inout self) { self.repr = self.repr +% 1; }
}
pub fn main() -> u64 {
    let mut key = Key::make(105);
    key.advance();
    widen_u64(key.read())
}
"#;
    const TWO_REGIONS: &str = r#"
fn two[r: Region, s: Region](x: u64) -> u64 eff [r: Region @ <= 1, s: Region @ <= 1] {
    let first = r.box(x);
    let second = s.box(x);
    r.get(first) +% s.get(second)
}
pub fn main() -> u64 eff [Region @ <= 2] {
    region r(32) {
        region s(32) { two[r: Region, s: Region](21u64) }
    }
}
"#;
    const QUOTIENT: &str = r#"
fn same(x: u8, y: u8) -> bool { x == y }
copy quotient Key = repr u8 modulo same {
    @respects pub fn make(value: u8) -> Key { Key { repr: value } }
    @respects pub fn read(in self) -> u8 { self.repr }
}
pub fn main() -> u64 { let key = Key::make(42); widen_u64(key.read()) }
"#;
    with_large_stack(|| {
        let peak = HANDLED.replace("Fuel", "Stack");
        let exact = HANDLED
            .replace("effect Count", "linear effect Count")
            .replace("<=", "==");
        for (stem, program, bad, diagnostic) in [
            (
                "labeled-grades",
                LABELED,
                LABELED.replace("inner.ask()", "outer.ask()"),
                "E1594",
            ),
            (
                "handler-stack",
                peak.as_str(),
                peak.replace("<= 6", "<= 5"),
                "E1594",
            ),
            (
                "handler-exact",
                exact.as_str(),
                exact.replace("linear ", ""),
                "E1594",
            ),
            (
                "symbolic-calls",
                SYMBOLIC,
                SYMBOLIC.replace("x + y + 1", "x + 1"),
                "E1594",
            ),
            (
                "recursion-depth",
                COUNTDOWN,
                COUNTDOWN.replace("Stack @ <= 44", "Stack @ <= 43"),
                "E1594",
            ),
            (
                "handler-budget",
                HANDLED,
                HANDLED.replace("<= 6", "<= 5"),
                "E1594",
            ),
            (
                "graded-operation",
                GRADED,
                GRADED.replace("<= 2", "<= 1"),
                "E1594",
            ),
            (
                "clock-feedback",
                TICKS,
                TICKS.replace("force_tick[k](prior)", "run[u64](0)"),
                "E1598",
            ),
            (
                "clock-bound",
                CLOCK,
                CLOCK.replacen("Later[k", "Later[j", 1),
                "E1598",
            ),
            (
                "quotient-observer",
                MASKED,
                MASKED.replace("self.repr & 63", "self.repr & 127"),
                "E1598",
            ),
            (
                "quotient",
                QUOTIENT,
                QUOTIENT.replace("@respects ", ""),
                "E1598",
            ),
            (
                "region-grade",
                r#"
fn put[r: Region](value: u64) -> RegionBox[r, u64] eff [r: Region @ <= 1] { r.box(value) }
pub fn main() -> u64 eff [Region @ <= 2] {
    region r(32) {
        let first = put[r: Region](20u64);
        let tail = r.ref(22u64);
        r.get(first) +% r.get(tail)
    }
}
"#,
                r#"
fn put[r: Region](value: u64) -> RegionBox[r, u64] eff [r: Region @ <= 1] { r.box(value) }
pub fn main() -> u64 eff [Region @ <= 1] {
    region r(32) {
        let first = put[r: Region](20u64);
        let tail = r.ref(22u64);
        r.get(first) +% r.get(tail)
    }
}
"#
                .to_owned(),
                "E1594",
            ),
            (
                "const-time-and-exact-countdown",
                r#"
fn blend(flag: bool, a: u64, b: u64) -> u64 eff [ConstTime @ == 1] {
    if flag { a +% 1 } else { b +% 1 }
}
fn steps(n: u32) -> u64 eff [Fuel @ == 3 * n + 1] {
    if n == 0 { 0 } else { steps(n -% 1) +% 1 }
}
pub fn main() -> u64 { blend(true, 20, 0) +% steps(21) }
"#,
                r#"
fn blend(flag: bool, a: u64, b: u64) -> u64 eff [ConstTime @ == 1] {
    if flag { a +% 1 } else { b }
}
pub fn main() -> u64 { blend(true, 41, 42) }
"#
                .to_owned(),
                "E1594",
            ),
            (
                // Fresh ghost forcing is checked by the contract tests in
                // @vesper/ast: the Wasm backend cannot yet compile a `let ghost`
                // or a clock-generic call from another clock-generic function.
                "affine-clock",
                r#"
affine struct Ticket { value: u64 }
fn advance(sink t: Ticket) -> Ticket { Ticket { value: t.value +% 1 } }
fn run[k: clock](initial: u64) -> u64 {
    let fixed = guarded_fix[k](
        Ticket { value: initial },
        2,
        |sink prior: Later[k, Ticket]| advance(force_tick[k](sink prior)),
    );
    fixed.value
}
pub fn main() -> u64 { run[u64](40) }
"#,
                r#"
linear struct Token { value: u64 }
fn run[k: clock]() -> u64 {
    let fixed = guarded_fix[k](
        Token { value: 42 },
        1,
        |sink prior: Later[k, Token]| force_tick[k](sink prior),
    );
    let Token { value } = fixed;
    value
}
pub fn main() -> u64 { run[u64]() }
"#
                .to_owned(),
                "E1598",
            ),
            (
                "struct-quotient-projection",
                r#"
copy struct ListRepr { length: u64, capacity: u64 }
fn same_len(in a: ListRepr, in b: ListRepr) -> bool { a.length == b.length }
copy quotient ListView = repr ListRepr modulo same_len {
    @respects pub fn with_capacity(cap: u64) -> ListView {
        ListView { repr: ListRepr { length: 40, capacity: cap } }
    }
    @respects pub fn len(in self) -> u64 {
        let current = self.repr.length;
        current
    }
    @respects pub fn push_one(inout self) { self.repr.length = self.repr.length +% 1; }
    @respects pub fn reserve_double(inout self) { self.repr.capacity = self.repr.capacity *% 2; }
}
pub fn main() -> u64 {
    let mut xs = ListView::with_capacity(8);
    xs.reserve_double();
    xs.push_one();
    xs.push_one();
    xs.len()
}
"#,
                r#"
copy struct ListRepr { length: u64, capacity: u64 }
fn same_len(in a: ListRepr, in b: ListRepr) -> bool { a.length == b.length }
copy quotient ListView = repr ListRepr modulo same_len {
    @respects pub fn cap(in self) -> u64 { self.repr.capacity }
}
pub fn main() -> u64 { 42 }
"#
                .to_owned(),
                "E1598",
            ),
            (
                "unlabeled-region-total",
                TWO_REGIONS,
                TWO_REGIONS.replace("Region @ <= 2]", "Region @ <= 1]"),
                "E1594",
            ),
        ] {
            let component = build_std(stem, &[], program);
            assert_eq!(
                run(&component, &Ctx::default()).unwrap_or_else(|e| panic!("{stem}: {e}")),
                PROBE_OK,
                "{stem}"
            );
            let stem = format!("{stem}-invalid");
            let error = build(&stem, &manifest(&stem, &[], &[]), &bad)
                .expect_err("reject invalid source contract before code generation");
            assert!(error.contains(diagnostic), "{error}");
        }
        let stem = "exact-countdown-skipped-call";
        let bad = r#"
fn count(n: u32, flag: bool) -> u64 eff [Fuel @ == 2 * n + 1] {
    if n == 0 { 0 } else { if flag { count(n -% 1, flag) } else { 0u64 +% 0 } }
}
pub fn main() -> u64 { count(3, false) }
"#;
        let error = build(stem, &manifest(stem, &[], &[]), bad)
            .expect_err("exact grades must hold on every execution path");
        assert!(error.contains("E1594"), "{error}");
        for (stem, bad) in [
            ("clock-in-callback", "fn bad[k: clock](f: copy fn(Later[j, u64]) -> u64) {} pub fn main() -> u64 {42}".to_owned()),
            ("clock-in-local", "fn bad[k: clock](x: Later[k, u64]) { let y: Later[j, u64] = x; } pub fn main() -> u64 {42}".to_owned()),
            ("clock-in-closure", "fn bad[k: clock]() { let f = |x: Later[j, u64]| x; } pub fn main() -> u64 {42}".to_owned()),
            ("force-wrong-clock", "fn err[k: clock, j: clock](v: Later[k, u64]) -> u64 { force_tick[j](v) }\npub fn main() -> u64 { 42 }".to_owned()),
            ("force-ghost", "fn test[k: clock](value: Later[k,u64]) -> u64 { let ghost x: u64 = force_tick[k](value); 42 } pub fn main() -> u64 {42}".to_owned()),
            ("effectful-step", format!("effect Ask {{ fn ask() -> u64; }}\n{}", TICKS.replace("force_tick[k](prior)", "Ask::ask()"))),
            ("quotient-leak", QUOTIENT.replace("key.read()", "key.repr")),
            (
                "unused-leak",
                format!("{QUOTIENT}\nfn leak(in key: Key) -> u8 {{ key.repr }}"),
            ),
            (
                "quotient-update",
                MASKED.replace("self.repr +% 1", "self.repr >> 1"),
            ),
            (
                "quotient-hidden-trap",
                r#"
copy struct ListRepr { length: u64, capacity: u64 }
fn same_len(in a: ListRepr, in b: ListRepr) -> bool { a.length == b.length }
copy quotient ListView = repr ListRepr modulo same_len {
    @respects pub fn probe(in self) -> u64 eff [Fail[RuntimeError]] {
        let ignored = 1u64 / self.repr.capacity;
        0u64
    }
}
pub fn main() -> u64 { 42 }
"#
                .to_owned(),
            ),
            (
                "quotient-hidden-branch-write",
                r#"
copy struct ListRepr { length: u64, capacity: u64 }
fn same_len(in a: ListRepr, in b: ListRepr) -> bool { a.length == b.length }
copy quotient ListView = repr ListRepr modulo same_len {
    @respects pub fn reset(inout self) -> u64 {
        let ignored = if self.repr.capacity == 0u64 {
            self.repr.length = 0u64;
            0u64
        } else {
            self.repr.length = 1u64;
            0u64
        };
        0u64
    }
}
pub fn main() -> u64 { 42 }
"#
                .to_owned(),
            ),
            (
                "quotient-widen-helper",
                r#"
copy struct ListRepr { length: u64, capacity: u64 }
fn same_len(in a: ListRepr, in b: ListRepr) -> bool { a.length == b.length }
fn widen_probe(x: u64) -> u64 eff [Emit[u64]] { Emit::emit(x); 0u64 }
copy quotient ListView = repr ListRepr modulo same_len {
    @respects pub fn probe(in self) -> u64 eff [Emit[u64]] {
        let ignored = widen_probe(self.repr.capacity);
        0u64
    }
}
pub fn main() -> u64 { 42 }
"#
                .to_owned(),
            ),
            (
                "quotient-forge",
                QUOTIENT.replace("Key::make(42)", "Key { repr: 42 }"),
            ),
            (
                "clock-coercion",
                CLOCK
                    .replace("k: clock", "k: clock, j: clock")
                    .replace("-> Later[k", "-> Later[j"),
            ),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &bad)
                .expect_err("opaque types must retain their abstraction boundary");
            assert!(error.contains("E1598"), "{error}");
        }
    });
}

#[test]
fn stage2_resumes_owned_inline_captures_and_dynamic_stream_loops() {
    const RECORD: &str = r#"
affine struct Ticket { value: u64 }
fn captured(sink ticket: Ticket) -> u64 {
    let mut cursor = gen -> u64 { yield ticket.value; yield ticket.value; };
    let mut n: u64 = 0;
    for x in inout cursor { n = n +% x; }
    n
}
pub fn main() -> u64 { captured(Ticket { value: 21 }) }
"#;
    const SEQUENCE: &str = r#"
pub fn main() -> u64 {
    let mut data = ChunkSeq::new[u64]();
    data.push(21);
    let mut cursor = gen -> u64 {
        yield data.len();
        data.push(20);
        yield data.len() +% 39;
    };
    let mut n: u64 = 0;
    for x in inout cursor { n = n +% x; }
    n
}
"#;
    const STREAM: &str = r#"
use @vesper-std/stream::{Stream};
gen fn items(value: u64) -> u64 { yield value; yield value; }
fn boxed() -> Box[dyn Stream[u64]] { Box::new(items(21)) }
gen fn relay(sink source: Box[dyn Stream[u64]]) -> u64 {
    for item in source { yield item; }
}
pub fn main() -> u64 {
    let mut total: u64 = 0;
    for v in relay(sink boxed()) { total = total +% v; }
    total
}
"#;
    const INLINE_STREAM: &str = r#"
use @vesper-std/stream::{Stream};
gen fn items(value: u64) -> u64 { yield value; yield value; }
fn boxed() -> Box[dyn Stream[u64]] { Box::new(items(21)) }
pub fn main() -> u64 {
    let mut total: u64 = 0;
    let source = boxed();
    let r = gen -> u64 { for item in source { yield item; } };
    for v in r { total = total +% v; }
    total
}
"#;
    with_large_stack(|| {
        let borrowed = INLINE_STREAM
            .replace("let source = boxed()", "let mut source = boxed()")
            .replace("in source {", "in inout source {");
        for (stem, source, libraries) in [
            ("inline-owned-record", RECORD, &[][..]),
            ("inline-dyn-borrow", borrowed.as_str(), &["stream"][..]),
            ("inline-owned-sequence", SEQUENCE, &[][..]),
            ("suspending-dyn-stream", STREAM, &["stream"][..]),
            ("inline-dyn-stream", INLINE_STREAM, &["stream"][..]),
        ] {
            let component = build_std(stem, libraries, source);
            assert_eq!(
                run(&component, &Ctx::default()).unwrap(),
                PROBE_OK,
                "{stem}"
            );
        }
        let moved = RECORD.replace("let mut n: u64 = 0;", "let mut n: u64 = ticket.value;");
        let stem = "inline-record-moved";
        let error = build(stem, &manifest(stem, &[], &[]), &moved)
            .expect_err("the inline constructor consumed the record");
        assert!(error.contains("E0303"), "{error}");
    });
}

#[test]
fn stage2_resumes_inline_generators_with_enclosing_generics() {
    with_large_stack(|| {
        let fixtures = support::repo().join("tests/fixtures/inline_generators");
        for stem in [
            "genericcopy",
            "genericaffine",
            "genericempty",
            "genericnested",
            "genericmut",
        ] {
            let source = std::fs::read_to_string(fixtures.join(format!("{stem}.ves"))).unwrap();
            let component = build_std(stem, &[], &source);
            assert_eq!(
                run(&component, &Ctx::default()).unwrap(),
                PROBE_OK,
                "{stem}"
            );
        }
    });
}

#[test]
fn stage2_resumes_inline_generators_with_copy_captures() {
    const SOURCE: &str = r#"
fn gen() -> u64 { 3 }
fn seed() -> u64 { 2 }
fn copied[T: mod copy](item: T) -> T { item }

fn captured(in base: u64) -> u64 {
    let mut value = base;
    let noise = 100;
    let step = seed();
    let delta = step;
    let step = false;
    let mut cursor = gen -> u64 {
        let noise: u64 = delta;
        yield base;
        value = wrapping_add(value, noise);
        yield value;
    };
    value = 99;
    let mut total: u64 = 0;
    for item in inout cursor { total = wrapping_add(total, item); }
    if value == 99 && noise == 100 && !step { total } else { 0 }
}

fn nested(base: u64) -> u64 {
    let item = base;
    let mut outer = gen -> u64 {
        let mut total: u64 = 0;
        for part in gen -> u64 { yield item; return; } {
            total = wrapping_add(total, part);
        }
        for part in gen -> u64 { yield 22; } {
            total = wrapping_add(total, part);
        }
        yield total;
    };
    if let Option::Some(total) = outer.next() { total } else { 0 }
}

fn inferred_literals() -> bool {
    let ready = true;
    let state = copied((ready, copied[u64](seed())));
    let mut flags = gen { yield state; };
    if let Option::Some((true, 2)) = flags.next() {} else { return false; }
    let mut value = 19;
    let delta = 2;
    let mut cursor = gen -> i64 {
        yield value;
        value = wrapping_add(value, delta);
        yield value;
    };
    value = -1;
    if let Option::Some(19) = cursor.next() {} else { return false; }
    if let Option::Some(21) = cursor.next() {} else { return false; }
    match cursor.next() {
        Option::None => value == -1,
        Option::Some(_) => false,
    }
}

fn inferred_float_literal() -> bool {
    let factor = 1.25f32;
    let mut cursor = gen { yield factor; };
    if let Option::Some(value) = cursor.next() { value == 1.25f32 } else { false }
}

pub fn main() -> u64 {
    let mut total = gen();
    let mut cursor = affine gen -> u64 {
        let mut count: u64 = 19;
        while count < 21 {
            yield count;
            count = wrapping_add(count, 1);
        }
    };
    for item in inout cursor { total = wrapping_add(total, item); }
    let mut flags = gen { yield true; yield false; };
    if let Option::Some(true) = flags.next() {} else { return 0; }
    if let Option::Some(false) = flags.next() {} else { return 0; }
    if let Option::Some(_) = flags.next() { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    for item in gen -> u64 { yield 0; } { total = wrapping_add(total, item); }
    if captured(20) == total && nested(20) == total && inferred_literals() && inferred_float_literal() {
        total
    } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("inline-generators", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the Stage 2 inline generators"),
            PROBE_OK
        );

        let unsupported = [
            (
                "inline-generator-exclusive-capture",
                "fn borrowed(inout value: u64) {
                    let _cursor = gen -> u64 { yield value; };
                }
                pub fn main() -> u64 { 0 }",
                "require known owned captures or copy snapshots",
            ),
            (
                "inline-generator-borrowed-noncopy-capture",
                "affine struct Ticket { value: u64 }
                fn borrow(in ticket: Ticket) {
                    let _cursor = gen -> u64 { yield ticket.value; };
                }
                pub fn main() -> u64 { 0 }",
                "require known owned captures or copy snapshots",
            ),
            (
                "inline-generator-undetermined-generic-capture",
                "fn absent[T: mod copy]() -> T { loop {} }
                fn computed() {
                    let value = absent();
                    let _cursor = gen { yield value; };
                }
                pub fn main() -> u64 { 0 }",
                "require known owned captures or copy snapshots",
            ),
        ];
        for (stem, source, diagnostic) in unsupported {
            let error = build(stem, &manifest(stem, &[], &[]), source)
                .expect_err("reject inline generators that depend on enclosing scopes");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_drives_owned_streams_with_inherent_next() {
    const SOURCE: &str = r#"
gen fn items[T: mod copy](sink first: T, sink sentinel: T) -> T {
    yield first;
    yield first;
    yield sentinel;
}

copy struct Cursor { current: u64 }
impl Cursor {
    fn next(inout self) -> Option[u64] {
        if self.current == 0 {
            Option::None
        } else {
            let item = self.current;
            self.current = 0;
            Option::Some(item)
        }
    }
}

copy struct Pack { value: u64 }
impl Pack {
    fn into_stream(sink self) -> Cursor { Cursor { current: self.value } }
}

pub fn main() -> u64 {
    let mut total: u64 = 0;
    for item in items(19u64, 50u64) {
        if item == 50 { break; }
        total = wrapping_add(total, item);
        continue;
    }
    let source = Cursor { current: 1 };
    for item in source { total = wrapping_add(total, item); }
    let pack = Pack { value: 2 };
    for item in pack { total = wrapping_add(total, item); }
    wrapping_add(total, source.current)
}
"#;
    with_large_stack(|| {
        let component = build_std("owned-stream-loop", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the Stage 2 owned streams"),
            PROBE_OK
        );
        let refutable = "gen fn items() -> u64 { yield 1; }
            pub fn main() -> u64 { for 0 in items() {} 0 }";
        let stem = "refutable-stream-binding";
        let error = build(stem, &manifest(stem, &[], &[]), refutable)
            .expect_err("reject a refutable stream binding");
        assert!(error.contains("E0210"), "{error}");
    });
}

#[test]
fn stage2_moves_a_named_affine_stream_before_stepping() {
    const CURSOR: &str = r#"
affine struct Cursor { value: u64 }
impl Cursor {
    fn next(inout self) -> Option[u64] {
        if self.value == 0 {
            Option::None
        } else {
            let value = self.value;
            self.value = 0;
            Option::Some(value)
        }
    }
}
"#;
    const OWNED: &str = r#"
pub fn main() -> u64 {
    let mut total: u64 = 0;
    let mut source = Cursor { value: 20 };
    for item in source {
        total = item;
        break;
    }
    source = Cursor { value: 22 };
    for item in source {
        total = wrapping_add(total, item);
    }
    total
}
"#;
    const USED_AFTER_MOVE: &str = r#"
pub fn main() -> u64 {
    let mut source = Cursor { value: 42 };
    for _ in source { break; }
    match source.next() {
        Option::Some(value) => value,
        Option::None => 0,
    }
}
"#;
    const CONDITIONAL_MOVE: &str = r#"
fn poll(take: bool, sink source: Cursor) -> u64 {
    if take { for _ in source {} }
    for _ in source {}
    42
}
pub fn main() -> u64 { poll(true, sink Cursor { value: 42 }) }
"#;
    const BORROWED: &str = r#"
fn poll(in source: Cursor) -> u64 {
    for _ in source {}
    42
}
pub fn main() -> u64 { poll(in Cursor { value: 42 }) }
"#;
    with_large_stack(|| {
        let source = format!("{CURSOR}{OWNED}");
        let component = build_std("generator-named-affine-source", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("consume the named cursor"),
            PROBE_OK
        );
        for (stem, source, diagnostic) in [
            ("generator-source-use-after-move", USED_AFTER_MOVE, "E0303"),
            (
                "generator-conditional-source-move",
                CONDITIONAL_MOVE,
                "E0303",
            ),
            ("generator-borrowed-affine-source", BORROWED, "E0305"),
        ] {
            let source = format!("{CURSOR}{source}");
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an invalid owned stream move");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_drives_owned_streams_through_static_pacts() {
    const PACTS: &str = r#"
affine struct Source { item: u64 }
affine struct Cursor { pending: Option[u64] }

impl IntoStream[u64, Cursor] for Source {
    fn into_stream(sink self) -> Cursor { Cursor { pending: Option::Some(self.item) } }
}

impl Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}

model Twice: Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] {
        match replace(inout self.pending, sink Option::None) {
            Option::Some(item) => Option::Some(wrapping_mul(item, 2)),
            Option::None => Option::None,
        }
    }
}
"#;
    const STATIC: &str = r#"
pub fn main() -> u64 {
    let source = Source { item: 20 };
    let direct = Cursor { pending: Option::Some(11) };
    let mut total: u64 = 0;
    for item in source {
        total = wrapping_add(total, item);
        continue;
    }
    with model Twice {
        for item in direct {
            total = wrapping_add(total, item);
            break;
        }
    }
    total
}
"#;
    const EFFECTFUL: &str = r#"
affine struct Source { item: u64 }
affine struct Cursor { item: u64 }

trait Convert { fn into_stream(sink self) -> Cursor eff [Emit[u64]]; }
trait Poll { fn next(inout self) -> Option[u64] eff [Emit[u64]]; }

impl Convert for Source {
    fn into_stream(sink self) -> Cursor eff [Emit[u64]] {
        Emit::emit(4);
        Cursor { item: self.item }
    }
}

impl Poll for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        Emit::emit(self.item);
        Option::Some(self.item)
    }
}

pub fn main() -> u64 {
    handle Emit[u64] state total = 0u64 in {
        let source = Source { item: 2 };
        for _ in source { break; }
    } with {
        return (_, total) => total,
        emit(item, total, resume) => resume((), wrapping_add(wrapping_mul(total, 10), item)),
    }
}
"#;
    const REUSED: &str = r#"
pub fn main() -> u64 {
    let source = Source { item: 42 };
    for _ in source { break; }
    for _ in source {}
    42
}
"#;
    const BORROWED: &str = r#"
fn drive(in source: Source) -> u64 {
    for _ in source {}
    42
}
pub fn main() -> u64 { drive(in Source { item: 42 }) }
"#;
    with_large_stack(|| {
        let static_pacts = format!("{PACTS}{STATIC}");
        for (stem, source) in [
            ("generator-owned-static-pacts", static_pacts.as_str()),
            ("generator-owned-effectful-pacts", EFFECTFUL),
        ] {
            let component = build_std(stem, &[], source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("drive the selected Pact methods"),
                PROBE_OK
            );
        }
        for (stem, source, diagnostic) in [
            ("generator-reused-pact-stream", REUSED, "E0303"),
            ("generator-borrowed-pact-stream", BORROWED, "E0305"),
        ] {
            let source = format!("{PACTS}{source}");
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject unsafe Pact stream ownership");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_specializes_generic_pact_stream_receivers() {
    const STANDARD: &str = r#"
use @vesper-std/stream::{once, repeat_n};

pub fn main() -> u64 {
    let source = once[u64](20);
    let mut total: u64 = 0;
    for item in source {
        total = wrapping_add(total, item);
    }
    for item in repeat_n[u64](11, 2) {
        total = wrapping_add(total, item);
    }
    total
}
"#;
    const PACTS: &str = r#"
affine struct Source[T: mod affine] { item: T }
affine struct Cursor[T: mod affine] { pending: Option[T] }

impl [T: mod affine] IntoStream[T, Cursor[T]] for Source[T] {
    fn into_stream(sink self) -> Cursor[T] { Cursor { pending: Option::Some(self.item) } }
}

impl [T: mod affine] Stream[T] for Cursor[T] {
    fn next(inout self) -> Option[T] { replace(inout self.pending, sink Option::None) }
}
"#;
    const CONVERTED: &str = r#"
pub fn main() -> u64 {
    let source: Source[u64] = Source { item: 20 };
    let direct: Cursor[u64] = Cursor { pending: Option::Some(22) };
    let mut total: u64 = 0;
    for item in source {
        total = wrapping_add(total, item);
        continue;
    }
    for item in direct {
        total = wrapping_add(total, item);
        break;
    }
    total
}
"#;
    const EFFECTS: &str = r#"
affine struct Source[T: mod copy] { item: T }
affine struct Cursor[T: mod copy] { item: T }

trait Convert[T] { fn into_stream(sink self) -> Cursor[T] eff [Emit[T]]; }
trait Poll[T] { fn next(inout self) -> Option[T] eff [Emit[T]]; }

impl [T: mod copy] Convert[T] for Source[T] {
    fn into_stream(sink self) -> Cursor[T] eff [Emit[T]] {
        Emit::emit(self.item);
        Cursor { item: self.item }
    }
}

impl [T: mod copy] Poll[T] for Cursor[T] {
    fn next(inout self) -> Option[T] eff [Emit[T]] {
        Emit::emit(self.item);
        Option::Some(self.item)
    }
}

pub fn main() -> u64 {
    handle Emit[u64] state total = 0u64 in {
        let source: Source[u64] = Source { item: 21 };
        for _ in source { break; }
    } with {
        return (_, total) => total,
        emit(item, total, resume) => resume((), wrapping_add(total, item)),
    }
}
"#;
    const REUSED: &str = r#"
pub fn main() -> u64 {
    let source: Source[u64] = Source { item: 42 };
    for _ in source { break; }
    for _ in source {}
    42
}
"#;
    const BOUND_MISMATCH: &str = r#"
affine struct Packet { item: u64 }
affine struct Cursor[T: mod affine] { item: T }

impl [T: mod copy] Stream[T] for Cursor[T] {
    fn next(inout self) -> Option[T] { Option::Some(self.item) }
}

pub fn main() -> u64 {
    let source: Cursor[Packet] = Cursor { item: Packet { item: 42 } };
    for _ in source { break; }
    42
}
"#;
    with_large_stack(|| {
        let converted = format!("{PACTS}{CONVERTED}");
        for (stem, libs, source) in [
            (
                "generator-generic-standard-cursors",
                &["stream"][..],
                STANDARD,
            ),
            (
                "generator-generic-converter-and-cursor",
                &[][..],
                converted.as_str(),
            ),
            ("generator-generic-pact-effects", &[][..], EFFECTS),
        ] {
            let component = build_std(stem, libs, source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("drive the specialized generic cursor"),
                PROBE_OK
            );
        }
        let stem = "generator-reused-generic-cursor";
        let reused = format!("{PACTS}{REUSED}");
        let error = build(stem, &manifest(stem, &[], &[]), &reused)
            .expect_err("reject reuse of a consumed generic source");
        assert!(error.contains("E0303"), "{error}");
        let stem = "generator-generic-cursor-mode-bound";
        let _ = build(stem, &manifest(stem, &[], &[]), BOUND_MISMATCH)
            .expect_err("reject an affine type argument to a copy-bound method");
    });
}

#[test]
fn stage2_specializes_owned_loops_with_explicit_pact_evidence() {
    const TRAIT: &str = "trait Pull { fn next(inout self) -> Option[u64]; }\n";
    const DRIVER: &str = r#"
fn total[S: mod affine + Pull](sink source: S) -> u64 {
    let mut total: u64 = 0;
    for item in source { total = wrapping_add(total, item); }
    total
}
"#;
    const CURSOR: &str = r#"
affine struct Cursor { pending: Option[u64] }
impl Cursor { fn next(inout self) -> Option[u64] { Option::None } }
"#;
    const MODELS: &str = r#"
impl Pull for Cursor {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}
model Twice: Pull for Cursor {
    fn next(inout self) -> Option[u64] {
        match replace(inout self.pending, sink Option::None) {
            Option::Some(item) => Option::Some(wrapping_mul(item, 2)),
            Option::None => Option::None,
        }
    }
}
pub fn main() -> u64 {
    let left = total[Cursor](sink Cursor { pending: Option::Some(20) });
    let right = with model Twice { total[Cursor](sink Cursor { pending: Option::Some(11) }) };
    wrapping_add(left, right)
}
"#;
    const SEQUENCE_EVIDENCE: &str = r#"
impl Pull for ChunkSeq[u64] {
    fn next(inout self) -> Option[u64] {
        if self.len() == 0 { Option::None } else { self.clear(); Option::Some(42) }
    }
}
"#;
    const SEQUENCE_CALL: &str = r#"
pub fn main() -> u64 {
    let mut words = ChunkSeq::new[u64]();
    words.push(1);
    total[ChunkSeq[u64]](sink words)
}
"#;
    const CONVERSION: &str = r#"
affine struct Input { item: u64 }
affine struct Cursor { item: u64 }
trait Open { fn into_stream(sink self) -> Cursor eff [Emit[u64]]; }
trait Pull { fn next(inout self) -> Option[u64] eff [Emit[u64]]; }
impl Open for Input {
    fn into_stream(sink self) -> Cursor eff [Emit[u64]] {
        Emit::emit(4);
        Cursor { item: self.item }
    }
}
impl Pull for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        Emit::emit(self.item);
        Option::Some(self.item)
    }
}
fn drive[S: mod affine + Open](sink source: S) -> () eff [Emit[u64]] {
    for _ in source { break; }
}
pub fn main() -> u64 {
    handle Emit[u64] state total = 0u64 in {
        drive[Input](sink Input { item: 2 })
    } with {
        return (_, total) => total,
        emit(item, total, resume) => resume((), wrapping_add(wrapping_mul(total, 10), item)),
    }
}
"#;
    with_large_stack(|| {
        let models = format!("{TRAIT}{CURSOR}{DRIVER}{MODELS}");
        let sequence = format!("{TRAIT}{SEQUENCE_EVIDENCE}{DRIVER}{SEQUENCE_CALL}");
        for (stem, source) in [
            ("generator-pact-bound-models", models.as_str()),
            ("generator-pact-bound-sequence", sequence.as_str()),
            ("generator-pact-bound-conversion", CONVERSION),
        ] {
            let component = build_std(stem, &[], source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("run the bound's selected cursor"),
                PROBE_OK
            );
        }
        for (stem, source, diagnostic) in [
            (
                "generator-pact-bound-sequence-missing",
                format!("{TRAIT}{DRIVER}{SEQUENCE_CALL}"),
                "E0200",
            ),
            (
                "generator-pact-bound-mode",
                models.replace("S: mod affine + Pull", "S: mod copy + Pull"),
                "E0200",
            ),
            (
                "generator-pact-bound-reuse",
                models.replace("    total\n}", "    for _ in source {}\n    total\n}"),
                "E0303",
            ),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an unsatisfied owned-loop Pact contract");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_specializes_owned_loops_with_exact_stream_arguments() {
    const DRIVER: &str = r#"
fn total[S: mod affine + Stream[u64]](sink source: S) -> u64 {
    let mut total: u64 = 0;
    for item in source { total = wrapping_add(total, item); }
    total
}
"#;
    const STANDARD: &str = r#"
use @vesper-std/stream::{Stream, Once, RepeatN, once, repeat_n};
pub fn main() -> u64 {
    let left = total[Once[u64]](sink once[u64](20));
    let right = total[RepeatN[u64]](sink repeat_n[u64](11, 2));
    wrapping_add(left, right)
}
"#;
    const CURSOR: &str = r#"
affine struct Cursor { pending: Option[u64] }
impl Cursor { fn next(inout self) -> Option[u64] { Option::None } }
"#;
    const I64_STREAM: &str =
        "impl Stream[i64] for Cursor { fn next(inout self) -> Option[i64] { Option::None } }\n";
    const U64_STREAM: &str = r#"
impl Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}
"#;
    const CALL: &str = r#"
pub fn main() -> u64 { total[Cursor](sink Cursor { pending: Option::Some(42) }) }
"#;
    const WRONG_EFFECT: &str = r#"
affine struct Cursor { value: u64 }
impl Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        Emit::emit(self.value);
        Option::Some(self.value)
    }
}
fn drive[S: mod affine + Stream[u64]](sink source: S) -> () eff [Emit[u64]] {
    for _ in source { break; }
}
pub fn main() -> u64 {
    handle Emit[u64] state sum = 0u64 in { drive[Cursor](sink Cursor { value: 42 }) } with {
        return (_, sum) => sum,
        emit(item, sum, resume) => resume((), wrapping_add(sum, item)),
    }
}
"#;
    with_large_stack(|| {
        let standard = format!("{STANDARD}{DRIVER}");
        let competing = format!("{CURSOR}{I64_STREAM}{U64_STREAM}{DRIVER}{CALL}");
        for (stem, libs, source) in [
            (
                "generator-parameterized-bound-standard",
                &["stream"][..],
                standard.as_str(),
            ),
            (
                "generator-parameterized-bound-competing",
                &[][..],
                competing.as_str(),
            ),
        ] {
            let component = build_std(stem, libs, source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("poll the Stream[u64] bound"),
                PROBE_OK
            );
        }
        let wrong_argument = format!("{CURSOR}{I64_STREAM}{DRIVER}{CALL}");
        let wrong_result = wrong_argument.replace("impl Stream[i64]", "impl Stream[u64]");
        for (stem, source) in [
            (
                "generator-parameterized-bound-wrong-argument",
                wrong_argument.as_str(),
            ),
            (
                "generator-parameterized-bound-wrong-result",
                wrong_result.as_str(),
            ),
            ("generator-parameterized-bound-wrong-effect", WRONG_EFFECT),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), source)
                .expect_err("reject a mismatch with Stream[u64]");
            assert!(error.contains("E0200"), "{error}");
        }
    });
}

#[test]
fn stage2_specializes_owned_loops_with_symbolic_stream_arguments() {
    const FORWARDED: &str = r#"
use @vesper-std/stream::{Stream, Once, once};

fn take_first[T: mod affine, S: mod affine + Stream[T]](sink source: S) -> Option[T] {
    for item in source { return Option::Some(item); }
    Option::None
}

fn forward[T: mod affine, S: mod affine + Stream[T]](sink source: S) -> Option[T] {
    take_first[T, S](sink source)
}

pub fn main() -> u64 { forward[u64, Once[u64]](sink once[u64](42)).unwrap_or(0) }
"#;
    const CONVERSION: &str = r#"
affine struct Input { value: u64 }
affine struct Cursor { pending: Option[u64] }

impl IntoStream[u64, Cursor] for Input {
    fn into_stream(sink self) -> Cursor { Cursor { pending: Option::Some(self.value) } }
}
impl Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}

fn first[T: mod affine, C: mod affine + Stream[T], S: mod affine + IntoStream[T, C]](
    sink source: S
) -> Option[T] {
    for item in source { return Option::Some(item); }
    Option::None
}

pub fn main() -> u64 { first[u64, Cursor, Input](sink Input { value: 42 }).unwrap_or(0) }
"#;
    const WRONG_MODE: &str = r#"
affine struct Packet {}
affine struct Cursor {}

impl Stream[Packet] for Cursor {
    fn next(inout self) -> Option[Packet] { Option::None }
}

fn drive[T: mod copy, S: mod affine + Stream[T]](sink source: S) -> u64 {
    for _ in source {}
    42
}

pub fn main() -> u64 { drive[Packet, Cursor](sink Cursor {}) }
"#;
    with_large_stack(|| {
        for (stem, libs, source) in [
            (
                "generator-symbolic-bound-forwarded",
                &["stream"][..],
                FORWARDED,
            ),
            ("generator-symbolic-bound-conversion", &[][..], CONVERSION),
        ] {
            let component = build_std(stem, libs, source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("use the specialized stream evidence"),
                PROBE_OK
            );
        }
        let wrong_item = FORWARDED.replace(
            "forward[u64, Once[u64]](sink once[u64]",
            "forward[u64, Once[i64]](sink once[i64]",
        );
        let linear_item = WRONG_MODE
            .replace("T: mod copy", "T: mod linear")
            .replace("affine struct Packet", "linear struct Packet");
        for (stem, libs, source) in [
            (
                "generator-symbolic-bound-wrong-item",
                &["stream"][..],
                wrong_item.as_str(),
            ),
            ("generator-symbolic-bound-wrong-mode", &[][..], WRONG_MODE),
            (
                "generator-symbolic-bound-linear-item",
                &[][..],
                linear_item.as_str(),
            ),
        ] {
            let error = build(stem, &manifest(stem, libs, &[]), source)
                .expect_err("reject an invalid Stream[T] specialization");
            assert!(error.contains("E0200"), "{error}");
        }
    });
}

#[test]
fn stage2_specializes_owned_adapters_with_recursive_pact_evidence() {
    const TAKE: &str = r#"
use @vesper-std/stream::{Stream, Take, RepeatN, repeat_n, take};
fn sum[S: mod affine + Stream[u64]](sink source: S) -> u64 {
    let mut total: u64 = 0;
    for value in source { total = wrapping_add(total, value); }
    total
}
pub fn main() -> u64 {
    let direct = take[u64, RepeatN[u64]](sink repeat_n[u64](10, 4), 2);
    let mut total: u64 = 0;
    for item in direct { total = wrapping_add(total, item); }
    let through_bound = take[u64, RepeatN[u64]](sink repeat_n[u64](11, 4), 2);
    wrapping_add(total, sum[Take[u64, RepeatN[u64]]](sink through_bound))
}
"#;
    const CHUNKS: &str = r#"
use @vesper-std/stream::{RepeatN, Take, chunks, repeat_n, take};
pub fn main() -> u64 {
    let inner = take[u64, RepeatN[u64]](sink repeat_n[u64](14, 4), 3);
    let source = chunks[u64, Take[u64, RepeatN[u64]]](sink inner, 2);
    let mut total: u64 = 0;
    for batch in source {
        for value in batch { total = wrapping_add(total, value); }
    }
    total
}
"#;
    const ADAPTER: &str = r#"
affine struct Adapter[S: mod affine] { source: S }
affine struct Cursor {}
impl [S: mod affine + Stream[u64]] Stream[u64] for Adapter[S] {
    fn next(inout self) -> Option[u64] {
        match self.source.next() {
            Option::Some(_) => Option::Some(42),
            Option::None => Option::None,
        }
    }
}
"#;
    const WRONG_ITEM: &str = r#"
impl Cursor { fn next(inout self) -> Option[u64] { Option::None } }
impl Stream[i64] for Cursor { fn next(inout self) -> Option[i64] { Option::None } }
pub fn main() -> u64 {
    let source: Adapter[Adapter[Cursor]] = Adapter { source: Adapter { source: Cursor {} } };
    for item in source { return item; }
    0
}
"#;
    const WRONG_EFFECT: &str = r#"
impl Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        Emit::emit(42);
        Option::None
    }
}
pub fn main() -> u64 {
    handle Emit[u64] state sum = 0u64 in {
        let source: Adapter[Adapter[Cursor]] = Adapter { source: Adapter { source: Cursor {} } };
        for _ in source { break; }
    } with {
        return (_, sum) => sum,
        emit(item, sum, resume) => resume((), wrapping_add(sum, item)),
    }
}
"#;
    const RECURSIVE: &str = r#"
use @vesper-std/stream::{Take, RepeatN, repeat_n, take};
pub fn main() -> u64 {
    let inner = take[u64, RepeatN[u64]](sink repeat_n[u64](21, 4), 3);
    let outer = take[u64, Take[u64, RepeatN[u64]]](sink inner, 2);
    let mut total: u64 = 0;
    for value in outer { total = wrapping_add(total, value); }
    total
}
"#;
    const SCOPED_MODEL: &str = r#"
affine struct Adapter[S: mod affine] { source: S }
affine struct Cursor { pending: Option[u64] }

fn poll[S: mod affine + Stream[u64]](inout source: S) -> Option[u64] { source.next() }

impl Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}
model Twice: Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] {
        match replace(inout self.pending, sink Option::None) {
            Option::Some(value) => Option::Some(wrapping_mul(value, 2)),
            Option::None => Option::None,
        }
    }
}
impl [S: mod affine + Stream[u64]] Stream[u64] for Adapter[S] {
    fn next(inout self) -> Option[u64] { poll[S](inout self.source) }
}

fn nested(value: u64) -> Adapter[Adapter[Cursor]] {
    Adapter { source: Adapter { source: Cursor { pending: Option::Some(value) } } }
}
fn sum[S: mod affine + Stream[u64]](sink source: S) -> u64 {
    let mut total: u64 = 0;
    for item in source { total = wrapping_add(total, item); }
    total
}
fn forward[S: mod affine + Stream[u64]](sink source: S) -> u64 { sum[S](sink source) }
pub fn main() -> u64 {
    let ordinary = nested(6);
    let doubled = nested(10);
    let through_bound = nested(8);
    let mut total: u64 = 0;
    for item in ordinary { total = wrapping_add(total, item); }
    with model Twice {
        for item in doubled { total = wrapping_add(total, item); }
        total = wrapping_add(total, forward[Adapter[Adapter[Cursor]]](sink through_bound));
    }
    total
}
"#;
    const CYCLE: &str = r#"
affine struct Cursor {}
impl [S: mod affine + Stream[u64]] Stream[u64] for S {
    fn next(inout self) -> Option[u64] { Option::None }
}
pub fn main() -> u64 {
    let source = Cursor {};
    for _ in source { break; }
    42
}
"#;
    const EXCESSIVE_ADAPTER_DEPTH: usize = 65;
    const DEPTH_SETUP: &str = r#"
impl Stream[u64] for Cursor { fn next(inout self) -> Option[u64] { Option::None } }
fn wrap[S: mod affine](sink source: S) -> Adapter[S] { Adapter { source: source } }
pub fn main() -> u64 {
    let layer0 = Cursor {};
"#;
    with_large_stack(|| {
        for (stem, libs, source) in [
            ("generator-pact-bounded-take", &["stream"][..], TAKE),
            ("generator-pact-nested-chunks", &["stream"][..], CHUNKS),
            ("generator-pact-nested-take", &["stream"][..], RECURSIVE),
            ("generator-pact-nested-model", &[][..], SCOPED_MODEL),
        ] {
            let component = build_std(stem, libs, source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("drive the adapter's verified Pact"),
                PROBE_OK
            );
        }
        let layers: String = (0..EXCESSIVE_ADAPTER_DEPTH)
            .map(|i| format!("    let layer{} = wrap(sink layer{i});\n", i + 1))
            .collect();
        let deep = format!(
            "{ADAPTER}{DEPTH_SETUP}{layers}    for item in layer{EXCESSIVE_ADAPTER_DEPTH} \
             {{ return item; }}\n    42\n}}"
        );
        for (stem, source) in [
            (
                "generator-pact-adapter-wrong-item",
                format!("{ADAPTER}{WRONG_ITEM}"),
            ),
            (
                "generator-pact-adapter-wrong-effect",
                format!("{ADAPTER}{WRONG_EFFECT}"),
            ),
            ("generator-pact-adapter-cyclic-bound", CYCLE.to_owned()),
            ("generator-pact-adapter-depth", deep),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject unsatisfied adapter Pact evidence");
            assert!(error.contains("E0200"), "{error}");
        }
    });
}

#[test]
fn stage2_specializes_owned_adapters_with_multiple_and_effectful_bounds() {
    const STD: &str = r#"
use @vesper-std/stream::{RepeatN, Take, chain, repeat_n, take, zip};
pub fn main() -> u64 {
    let left = take[u64, RepeatN[u64]](sink repeat_n[u64](5, 3), 2);
    let right = repeat_n[u64](7, 1);
    let combined = chain[u64, Take[u64, RepeatN[u64]], RepeatN[u64]](sink left, sink right);
    let mut total: u64 = 0;
    for item in combined { total = wrapping_add(total, item); }

    let left = repeat_n[u64](5, 1);
    let right = take[u32, RepeatN[u32]](sink repeat_n[u32](20, 3), 1);
    let paired = zip[u64, u32, RepeatN[u64], Take[u32, RepeatN[u32]]](sink left, sink right);
    for (left, right) in paired { total = wrapping_add(total, wrapping_add(left, widen_u64(right))); }
    total
}
"#;
    const BAD_ITEM: &str = r#"
use @vesper-std/stream::{RepeatN, repeat_n, zip};
pub fn main() -> u64 {
    let left = repeat_n[u64](42, 1);
    let right = repeat_n[bool](false, 1);
    let paired = zip[u64, u64, RepeatN[u64], RepeatN[bool]](sink left, sink right);
    for _ in paired { break; }
    42
}
"#;
    const EFFECTFUL: &str = r#"
affine struct Relay[S: mod affine] { source: S }
affine struct Cursor { pending: Option[u64] }
affine struct Plain { pending: Option[u64] }
affine struct Joined[L: mod affine, R: mod affine] { left: L, right: R }

fn poll[S: mod affine + EffStream[u64, eff [Emit[u64]]]](inout cursor: S)
    -> Option[u64] eff [Emit[u64]] {
    cursor.next()
}

impl Stream[u64] for Plain {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}

impl EffStream[u64, eff [Emit[u64]]] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[LEAF_TYPE]] {
        let item = replace(inout self.pending, sink Option::None);
        if item.is_some() { Emit::emit(20LEAF_TYPE); }
        item
    }
}

impl [S: mod affine + EffStream[u64, eff [Emit[u64]]]]
    EffStream[u64, eff [Emit[u64]]] for Relay[S] {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] { poll[S](inout self.source) }
}

impl [L: mod affine + Stream[u64], R: mod affine + EffStream[u64, eff [Emit[u64]]]]
    EffStream[u64, eff [Emit[u64]]] for Joined[L, R] {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        match self.left.next() {
            Option::Some(item) => Option::Some(item),
            Option::None => self.right.next(),
        }
    }
}

fn drive[S: mod affine + EffStream[u64, eff [Emit[u64]]]](sink source: S) -> u64 DRIVE_EFFECTS {
    let mut value: u64 = 0;
    for item in source { value = wrapping_add(value, item); }
    value
}

pub fn main() -> u64 {
    let source: Joined[Plain, Relay[Cursor]] = Joined {
        left: Plain { pending: Option::Some(5) },
        right: Relay { source: Cursor { pending: Option::Some(17) } },
    };
    handle Emit[u64] state total = 0u64 in {
        drive[Joined[Plain, Relay[Cursor]]](sink source)
    } with {
        return (item, total) => wrapping_add(item, total),
        emit(item, total, resume) => resume((), wrapping_add(total, item)),
    }
}
"#;

    with_large_stack(|| {
        let effectful = |leaf_type, drive_effects| {
            EFFECTFUL
                .replace("LEAF_TYPE", leaf_type)
                .replace("DRIVE_EFFECTS", drive_effects)
        };
        const EMIT_ROW: &str = "eff [Emit[u64]]";
        for (stem, libs, source) in [
            ("generator-pact-chain-zip", &["stream"][..], STD.to_owned()),
            (
                "generator-pact-mixed-effects",
                &[][..],
                effectful("u64", EMIT_ROW),
            ),
        ] {
            let component = build_std(stem, libs, &source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("drive both selected poll Pacts"),
                PROBE_OK
            );
        }
        for (stem, libs, source) in [
            (
                "generator-pact-zip-wrong-item",
                &["stream"][..],
                BAD_ITEM.to_owned(),
            ),
            (
                "generator-pact-effectful-wrong-row",
                &[][..],
                effectful("u32", EMIT_ROW),
            ),
            (
                "generator-pact-nested-unhandled-effect",
                &[][..],
                effectful("u64", ""),
            ),
        ] {
            let error = build(stem, &manifest(stem, libs, &[]), &source)
                .expect_err("reject mismatched bound evidence or unavailable loop effects");
            assert!(error.contains("E0200"), "{error}");
        }
    });
}

#[test]
fn stage2_specializes_owned_adapters_with_polymorphic_effect_rows() {
    const SOURCE: &str = r#"
affine struct Relay[r: eff, S: mod affine] { source: S }
affine struct Cursor { pending: Option[u64] }

impl EffStream[u64, eff [SIGNAL_EFFECT]] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        let item = replace(inout self.pending, sink Option::None);
        if item.is_some() { Emit::emit(20); }
        item
    }
}

impl EffStream[u64, eff []] for Cursor {
    fn next(inout self) -> Option[u64] {
        match replace(inout self.pending, sink Option::None) {
            Option::Some(item) => Option::Some(wrapping_mul(item, 2)),
            Option::None => Option::None,
        }
    }
}

fn poll[r: eff, S: mod affine + EffStream[u64, eff r]](inout cursor: S)
    -> Option[u64] eff [r] {
    cursor.next()
}

impl [r: eff, S: mod affine + EffStream[u64, eff r]]
    EffStream[u64, eff r] for Relay[eff r, S] {
    fn next(inout self) -> Option[u64] eff [r] { poll[eff r, S](inout self.source) }
}

fn drive[r: eff, S: mod affine + EffStream[u64, eff r]](sink source: S) -> u64 DRIVE_EFFECTS {
    let mut total: u64 = 0;
    for item in source { total = wrapping_add(total, item); }
    total
}

pub fn main() -> u64 {
    let quiet: Relay[eff [], Cursor] = Relay { source: Cursor { pending: Option::Some(5) } };
    let signal: Relay[eff [Emit[u64]], Relay[eff [Emit[u64]], Cursor]] =
        Relay { source: Relay { source: Cursor { pending: Option::Some(12) } } };
    let quiet_total = drive[eff [], Relay[eff [], Cursor]](sink quiet);
    let signal_total = handle Emit[u64] state total = 0u64 in {
        drive[eff [Emit[u64]], Relay[eff [Emit[u64]], Relay[eff [Emit[u64]], Cursor]]](sink signal)
    } with {
        return (item, total) => wrapping_add(item, total),
        emit(item, total, resume) => resume((), wrapping_add(total, item)),
    };
    wrapping_add(quiet_total, signal_total)
}
"#;
    const SIGNAL: &str = "Emit[u64]";
    const DRIVE_ROW: &str = "eff [r]";
    const BUDGET: &str = r#"
effect Marker[T] { fn mark(value: T) -> (); }
affine struct Cursor {}
impl Stream[u64] for Cursor { fn next(inout self) -> Option[u64] { Option::None } }
fn drive[r: eff, S: mod affine + Stream[u64]](sink source: S) -> u64 {
    for item in source { return item; }
    42
}
pub fn main() -> u64 {
    drive[eff [Marker[(TUPLE_ITEMS)]], Cursor](sink Cursor {})
}
"#;
    const OVERSIZED_EFFECT_TUPLE: usize = 256;

    with_large_stack(|| {
        let with_rows = |signal, drive| {
            SOURCE
                .replace("SIGNAL_EFFECT", signal)
                .replace("DRIVE_EFFECTS", drive)
        };
        let component = build_std(
            "generator-pact-polymorphic-row",
            &[],
            &with_rows(SIGNAL, DRIVE_ROW),
        );
        assert_eq!(
            run(&component, &Ctx::default()).expect("dispatch both specialized rows"),
            PROBE_OK
        );
        for (stem, source) in [
            (
                "generator-pact-polymorphic-row-missing",
                with_rows("Emit[u32]", DRIVE_ROW),
            ),
            (
                "generator-pact-polymorphic-row-unhandled",
                with_rows(SIGNAL, ""),
            ),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject a missing or unhandled effect row");
            assert!(error.contains("E0200"), "{error}");
        }
        let stem = "generator-pact-polymorphic-row-budget";
        let items = ["u64"; OVERSIZED_EFFECT_TUPLE].join(", ");
        let error = build(
            stem,
            &manifest(stem, &[], &[]),
            &BUDGET.replace("TUPLE_ITEMS", &items),
        )
        .expect_err("count the effect argument toward the specialization size");
        assert!(error.contains("E0615"), "{error}");
    });
}

#[test]
fn stage2_specializes_owned_adapters_with_effect_row_remainders() {
    const SOURCE: &str = r#"
effect Audit[T] { fn track(value: T) -> (); }
effect Pulse { fn tick() -> (); }
affine struct Relay[row: eff, check: eff, T: mod copy, S: mod affine] { source: S }
affine struct Pulsed[row: eff, S: mod affine] { source: S }
affine struct Cursor { pending: Option[u64] }

impl EffStream[u64, eff [Emit[u64]]] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        let item = replace(inout self.pending, sink Option::None);
        if item.is_some() { Emit::emit(4); }
        item
    }
}

impl [r: eff, T: mod copy, S: mod affine + EffStream[T, eff r]]
    EffStream[T, eff [Audit[T] | r]] for Relay[eff [Audit[T], Audit[T] | r], eff r, T, S] {
    fn next(inout self) -> Option[T] eff [Audit[T] | r] {
        let item = self.source.next();
        match item {
            Option::Some(value) => {
                Audit::track(value);
                Option::Some(value)
            },
            Option::None => Option::None,
        }
    }
}

impl [r: eff, S: mod affine + EffStream[u64, eff r]]
    EffStream[u64, eff [Pulse | r]] for Pulsed[eff [Pulse | r], S] {
    fn next(inout self) -> Option[u64] eff [Pulse | r] {
        let item = self.source.next();
        if item.is_some() { Pulse::tick(); }
        item
    }
}

pub fn main() -> u64 {
    PULSE_SCOPE {
        handle Audit[u64] state audit = 0u64 in {
            handle Emit[u64] state emits = 0u64 in {
                let inner: Relay[INNER_ROW,
                    CHECK_ROW, u64, Cursor] =
                    Relay { source: Cursor { pending: Option::Some(12) } };
                let outside: Pulsed[eff [Emit[u64], Audit[u64], Pulse],
                    Relay[INNER_ROW, CHECK_ROW, u64, Cursor]] =
                    Pulsed { source: inner };
                let mut sum: u64 = 0;
                for item in outside { sum = wrapping_add(sum, item); }
                sum
            } with {
                return (value, tally) => wrapping_add(value, tally),
                emit(item, tally, resume) => resume((), wrapping_add(tally, item)),
            }
        } with {
            return (value, tally) => wrapping_add(value, tally),
            track(item, tally, resume) => resume((), wrapping_add(tally, item)),
        }
    } PULSE_CLAUSES
}
"#;
    const PULSE_SCOPE: &str = "handle Pulse state pulses = 0u64 in";
    const PULSE_CLAUSES: &str = r#"with {
        return (value, tally) => wrapping_add(value, tally),
        tick(tally, resume) => resume((), wrapping_add(tally, 14)),
    }"#;
    const INNER: &str = "eff [Emit[u64], Audit[u64], Audit[u64]]";
    const CHECK: &str = "eff [Emit[u64]]";

    with_large_stack(|| {
        let nested = |row, repeated, handled| {
            SOURCE
                .replace("INNER_ROW", row)
                .replace("CHECK_ROW", repeated)
                .replace("PULSE_SCOPE", if handled { PULSE_SCOPE } else { "" })
                .replace("PULSE_CLAUSES", if handled { PULSE_CLAUSES } else { "" })
        };
        let component = build_std(
            "generator-pact-row-remainders",
            &[],
            &nested(INNER, CHECK, true),
        );
        assert_eq!(
            run(&component, &Ctx::default()).expect("drive both inferred remainders"),
            PROBE_OK
        );
        for (stem, source) in [
            (
                "generator-pact-row-remainder-repeat",
                nested(INNER, "eff []", true),
            ),
            (
                "generator-pact-row-remainder-wrong-instance",
                nested("eff [Emit[u64], Audit[u32]]", CHECK, true),
            ),
            (
                "generator-pact-row-remainder-missing-prefix",
                nested("eff [Emit[u64]]", CHECK, true),
            ),
            (
                "generator-pact-row-remainder-unhandled",
                nested(INNER, CHECK, false),
            ),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject invalid or unhandled row evidence");
            assert!(error.contains("E0200"), "{error}");
        }
    });
}

// An impl's receiver lists its explicit effects before the bound remainder,
// while a loop source keeps the row order it was written in. A row-valued type
// argument is a set, so a loop directly over a concrete adapter whose row is
// written in another order still lowers its poll (#5895).
#[test]
fn stage2_lowers_owned_loops_over_rows_in_any_order() {
    const PRELUDE: &str = r#"
effect Audit[T] { fn track(value: T) -> (); }
effect Pulse { fn tick() -> (); }
affine struct One[row: eff, T: mod copy, S: mod affine] { source: S }
affine struct Pulsed[row: eff, S: mod affine] { source: S }
affine struct Cursor { pending: Option[u64] }

impl EffStream[u64, eff [Emit[u64]]] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        let item = replace(inout self.pending, sink Option::None);
        if item.is_some() { Emit::emit(4); }
        item
    }
}

impl [r: eff, T: mod copy, S: mod affine + EffStream[T, eff r]]
    EffStream[T, eff [Audit[T] | r]] for One[eff [Audit[T] | r], T, S] {
    fn next(inout self) -> Option[T] eff [Audit[T] | r] {
        let item = self.source.next();
        match item {
            Option::Some(value) => { Audit::track(value); Option::Some(value) },
            Option::None => Option::None,
        }
    }
}

impl [r: eff, S: mod affine + EffStream[u64, eff r]]
    EffStream[u64, eff [Pulse | r]] for Pulsed[eff [Pulse | r], S] {
    fn next(inout self) -> Option[u64] eff [Pulse | r] {
        let item = self.source.next();
        if item.is_some() { Pulse::tick(); }
        item
    }
}

pub fn main() -> u64 {
    handle Pulse state pulses = 0u64 in {
        handle Audit[u64] state audit = 0u64 in {
            handle Emit[u64] state emits = 0u64 in {
                BODY
            } with {
                return (value, tally) => wrapping_add(value, tally),
                emit(item, tally, resume) => resume((), wrapping_add(tally, item)),
            }
        } with {
            return (value, tally) => wrapping_add(value, tally),
            track(item, tally, resume) => resume((), wrapping_add(tally, item)),
        }
    } with {
        return (value, tally) => wrapping_add(value, tally),
        tick(tally, resume) => resume((), wrapping_add(tally, 14)),
    }
}
"#;
    const SOURCE_ROWS: &[(&str, &str, u64)] = &[
        (
            "generator-row-order-explicit-last",
            "let s: One[eff [Emit[u64], Audit[u64]], u64, Cursor] = One { source: Cursor { pending: Option::Some(12) } };",
            28,
        ),
        (
            "generator-row-order-pulse-last",
            "let s: Pulsed[eff [Emit[u64], Pulse], Cursor] = Pulsed { source: Cursor { pending: Option::Some(12) } };",
            30,
        ),
        (
            "generator-row-order-nested",
            "let inner: One[eff [Emit[u64], Audit[u64]], u64, Cursor] = One { source: Cursor { pending: Option::Some(12) } }; \
             let s: Pulsed[eff [Emit[u64], Audit[u64], Pulse], One[eff [Emit[u64], Audit[u64]], u64, Cursor]] = Pulsed { source: inner };",
            PROBE_OK,
        ),
    ];
    with_large_stack(|| {
        for (stem, binding, expected) in SOURCE_ROWS {
            let body = format!(
                "{binding} let mut sum: u64 = 0; for item in s {{ sum = wrapping_add(sum, item); }} sum"
            );
            let component = build_std(stem, &[], &PRELUDE.replace("BODY", &body));
            assert_eq!(
                run(&component, &Ctx::default()).unwrap(),
                *expected,
                "{stem}"
            );
        }
    });
}

#[test]
fn stage2_preserves_open_tails_when_inferring_effect_row_remainders() {
    const SOURCE: &str = r#"
use @vesper/check-data::names::{names_new};
use @vesper/check-data::types::{EffNode, Types, bind_type_parameters, substitute, types_new, vars_new};

fn effect(inout effects: ChunkSeq[EffNode], name: u32, label: u32) {
    effects.push(EffNode { name, label, a: 0, n: 0 });
}

fn row(inout types: Types, in effects: ChunkSeq[EffNode], tail: u32) -> u32 {
    let args = ChunkSeq::new[u32]();
    let id = types.mk_row(in effects, in args, tail);
    types.row_type(id)
}

pub fn main() -> u64 {
    let mut names = names_new();
    let mut types = types_new(inout names);
    let known = names.intern(in "Known".as_bytes());
    let extra = names.intern(in "Extra".as_bytes());
    let rest = names.intern(in "rest".as_bytes());
    let outer = wrapping_add(names.intern(in "outer".as_bytes()), 1);
    let other = wrapping_add(names.intern(in "other".as_bytes()), 1);
    let label = wrapping_add(names.intern(in "known".as_bytes()), 1);
    let mut parameters = ChunkSeq::new[u32]();
    parameters.push(rest);

    let mut effects = ChunkSeq::new[EffNode]();
    effect(inout effects, known, label);
    let pattern = row(inout types, in effects, wrapping_add(rest, 1));
    let closed = row(inout types, in effects, 0);
    effect(inout effects, extra, 0);
    let actual = row(inout types, in effects, outer);
    let inconsistent = row(inout types, in effects, other);

    effects.clear();
    effect(inout effects, extra, 0);
    let remaining = row(inout types, in effects, outer);
    effect(inout effects, known, 0);
    let wrong_label = row(inout types, in effects, outer);

    let mut vars = vars_new();
    if !bind_type_parameters(inout types, pattern, actual, in parameters, 0, 1, inout vars)
        || vars.get(rest) != remaining
        || substitute(inout types, pattern, in vars) != actual { return 1; }
    if bind_type_parameters(inout types, pattern, inconsistent, in parameters, 0, 1, inout vars) {
        return 2;
    }
    let mut vars = vars_new();
    if bind_type_parameters(inout types, pattern, remaining, in parameters, 0, 1, inout vars)
        || bind_type_parameters(inout types, pattern, wrong_label, in parameters, 0, 1, inout vars) {
        return 3;
    }
    if !bind_type_parameters(inout types, pattern, closed, in parameters, 0, 1, inout vars) {
        return 4;
    }
    effects.clear();
    let empty = row(inout types, in effects, 0);
    if vars.get(rest) != empty || substitute(inout types, pattern, in vars) != closed { return 5; }
    42
}
"#;
    with_large_stack(|| {
        let stem = "generator-pact-row-remainder-tails";
        let component = build(stem, &manifest(stem, &[], &["check-data"]), SOURCE)
            .expect("compile the check-data probe");
        assert_eq!(
            run(&component, &Ctx::default()).expect("check row substitution and tails"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_specializes_owned_adapters_only_when_nested_poll_effects_are_available() {
    const SOURCE: &str = r#"
affine struct Relay[r: eff, S: mod affine] { source: S }
affine struct Cursor { pending: Option[u64] }
impl EffStream[u64, eff [Emit[u64]]] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        let item = replace(inout self.pending, sink Option::None);
        if item.is_some() { Emit::emit(20); }
        item
    }
}
fn poll[r: eff, S: mod affine + EffStream[u64, eff r]](inout cursor: S)
    -> Option[u64] eff [r] {
    cursor.next()
}
impl [PARAMETERS] Stream[u64] for Relay[RECEIVER_ROW, S] {
    fn next(inout self) -> Option[u64] { POLL_BODY }
}
pub fn main() -> u64 {
    let source: Relay[eff [Emit[u64]], Cursor] = Relay { source: Cursor { pending: Option::Some(42) } };
    for item in source { return item; }
    0
}
"#;
    const OPEN: &str = "r: eff, S: mod affine + EffStream[u64, eff r]";
    const CLOSED: &str = "S: mod affine + EffStream[u64, eff [Emit[u64]]]";
    const HANDLED: &str = r#"
        handle Emit[u64] in { self.source.next() } with {
            return item => item,
            emit(_, resume) => resume(()),
        }
"#;

    with_large_stack(|| {
        let adapter = |parameters, row, body| {
            SOURCE
                .replace("PARAMETERS", parameters)
                .replace("RECEIVER_ROW", row)
                .replace("POLL_BODY", body)
        };
        let component = build_std(
            "generator-pact-nested-effect-locally-handled",
            &[],
            &adapter(CLOSED, "eff [Emit[u64]]", HANDLED),
        );
        assert_eq!(
            run(&component, &Ctx::default()).expect("handle the nested poll locally"),
            PROBE_OK
        );
        for (stem, body) in [
            ("generator-pact-nested-effect-escape", "self.source.next()"),
            (
                "generator-pact-forwarded-effect-escape",
                "poll[eff r, S](inout self.source)",
            ),
        ] {
            let source = adapter(OPEN, "eff r", body);
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an unavailable effect in a pure adapter");
            assert!(error.contains("E0200"), "{error}");
        }
    });
}

#[test]
fn stage2_consumes_linear_streams_only_on_exhaustion() {
    const CURSOR: &str = "linear gen fn item(value: u64) -> u64 { yield value; }\n";
    const EXHAUSTED: &str = r#"
pub fn main() -> u64 {
    let cursor = item(20);
    let mut total: u64 = 0;
    for number in cursor {
        total = wrapping_add(total, number);
        continue;
    }
    for number in item(22) {
        total = wrapping_add(total, number);
    }
    total
}
"#;
    with_large_stack(|| {
        let source = format!("{CURSOR}{EXHAUSTED}");
        let component = build_std("generator-linear-exhaustion", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("consume both cursors at EOF"),
            PROBE_OK
        );
        for (stem, source, diagnostic) in [
            (
                "generator-linear-loop-break",
                "pub fn main() -> u64 { for _ in item(42) { break; } 42 }",
                "E0302",
            ),
            (
                "generator-linear-loop-return",
                "pub fn main() -> u64 { for _ in item(42) { return 42; } 42 }",
                "E0302",
            ),
            (
                "generator-linear-unconsumed-value",
                "pub fn main() -> u64 { let cursor = item(42); 42 }",
                "E0302",
            ),
            (
                "generator-linear-discarded-value",
                "pub fn main() -> u64 { let _ = item(42); 42 }",
                "E0302",
            ),
            (
                "generator-linear-loop-unwind",
                "pub fn main() -> u64 {
                    for number in item(42) { let _ = number / 0; }
                    42
                }",
                "E0402",
            ),
        ] {
            let source = format!("{CURSOR}{source}");
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an early exit or abandoned linear cursor");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_checks_effect_rows_of_owned_stream_loops() {
    const MEASURED: &str = r#"
gen fn measured() -> u64 eff [Emit[u64]] {
    Emit::emit(20);
    yield 22;
    Emit::emit(100);
}
"#;
    const HANDLED: &str = r#"
pub fn main() -> u64 {
    handle Emit[u64] state total = 0u64 in {
        let mut pulled: u64 = 0;
        for item in measured() {
            pulled = item;
            break;
        }
        pulled
    } with {
        return (value, total) => wrapping_add(value, total),
        emit(item, total, resume) => resume((), wrapping_add(total, item)),
    }
}
"#;
    const UNHANDLED: &str = r#"
pub fn main() -> u64 {
    for _ in measured() {}
    42
}
"#;
    const CONVERSION: &str = r#"
affine struct Source { value: u64 }
affine struct Cursor { value: u64 }

impl Source {
    fn into_stream(sink self) -> Cursor eff [Emit[u64]] {
        Emit::emit(4);
        Cursor { value: self.value }
    }
}

impl Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        Emit::emit(2);
        Option::Some(self.value)
    }
}

fn drive() -> () eff [Emit[u64]] {
    let source = Source { value: 1 };
    for _ in source { break; }
}

pub fn main() -> u64 {
    handle Emit[u64] state total = 0u64 in {
        drive()
    } with {
        return (_, total) => total,
        emit(item, total, resume) => resume((), wrapping_add(wrapping_mul(total, 10), item)),
    }
}
"#;
    const LIVE_LINEAR: &str = r#"
effect Pause { fn pause() -> (); }
linear struct Ticket {}

gen fn items() -> u64 eff [Pause] {
    Pause::pause();
    yield 20;
}

fn consume(sink ticket: Ticket) -> u64 eff [Pause] {
    for _ in items() {}
    let Ticket {} = ticket;
    42
}

pub fn main() -> u64 {
    handle Pause in { consume(sink Ticket {}) } with {
        return value => value,
        pause(resume) => resume(()),
    }
}
"#;
    with_large_stack(|| {
        let source = format!("{MEASURED}{HANDLED}");
        let component = build_std("generator-owned-effectful-source", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("handle the implicit poll effect"),
            PROBE_OK
        );
        let component = build_std("generator-owned-effectful-conversion", &[], CONVERSION);
        assert_eq!(
            run(&component, &Ctx::default()).expect("convert once before the first poll"),
            PROBE_OK
        );
        let unhandled = format!("{MEASURED}{UNHANDLED}");
        for (stem, source, diagnostic) in [
            (
                "generator-unhandled-poll-effect",
                unhandled.as_str(),
                "E0200",
            ),
            ("generator-linear-value-at-abort", LIVE_LINEAR, "E0402"),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), source)
                .expect_err("reject unsafe implicit poll effects");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_moves_affine_sources_owned_by_handler_bodies() {
    const CURSOR: &str = r#"
gen fn once() -> u64 { yield 1; }

affine struct Source { value: u64 }
affine struct Cursor { value: u64 }

impl Source {
    fn into_stream(sink self) -> Cursor eff [Emit[u64]] {
        Emit::emit(4);
        Cursor { value: self.value }
    }
}

impl Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        Emit::emit(2);
        Option::Some(self.value)
    }
}
"#;
    const BIND: &str = "let source = Source { value: 1 };";
    const DRIVE: &str = "for _ in source { break; }";
    let with_handler = |before: &str, body: &str| {
        format!(
            r#"
{CURSOR}
pub fn main() -> u64 {{
    {before}
    handle Emit[u64] state total = 0u64 in {{
        {body}
    }} with {{
        return (_, total) => total,
        emit(item, total, resume) => resume((), wrapping_add(wrapping_mul(total, 10), item)),
    }}
}}
"#
        )
    };
    with_large_stack(move || {
        let moved_outer = format!("let source = once(); {DRIVE}");
        let source = with_handler(&moved_outer, &format!("{BIND} {DRIVE}"));
        let component = build_std("generator-local-handler-source", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("move a source local to the handler body"),
            PROBE_OK
        );
        for (stem, source, diagnostic) in [
            (
                "generator-local-handler-reused-source",
                with_handler("", &format!("{BIND} {DRIVE} {DRIVE}")),
                "E0303",
            ),
            (
                "generator-handler-captured-source",
                with_handler(BIND, DRIVE),
                "E0305",
            ),
            (
                "generator-handler-dead-capture",
                with_handler(
                    &moved_outer,
                    "let local = Source { value: 1 };
                    for _ in local { break; }
                    return 42;
                    let _unreachable = source;",
                ),
                "E0303",
            ),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an unsafe handler stream move");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_derives_canonical_generator_stream_conformances() {
    const SOURCE: &str = r#"
gen fn pure() -> u64 { yield 10; yield 12; }
gen fn fallible() -> Result[u64, u64] { yield Result::Ok(5); yield Result::Err(7); }
gen fn push_pull() -> u64 eff [Emit[u64]] { Emit::emit(5); yield 3; }

fn pull() -> u64 {
    let mut cursor = pure();
    let first = match Stream::next(inout cursor) {
        Option::Some(value) => value,
        Option::None => 0,
    };
    let second = match EffStream::next(inout cursor) {
        Option::Some(value) => value,
        Option::None => 0,
    };
    wrapping_add(first, second)
}

fn try_pull() -> u64 {
    let mut cursor = fallible();
    let first = match TryStream::try_next(inout cursor) {
        Result::Ok(Option::Some(value)) => value,
        _ => 0,
    };
    let second = match TryStream::try_next(inout cursor) {
        Result::Err(error) => error,
        _ => 0,
    };
    match TryStream::try_next(inout cursor) {
        Result::Ok(Option::None) => wrapping_add(first, second),
        _ => 0,
    }
}

fn effectful_pull() -> u64 {
    let mut cursor = push_pull();
    handle Emit[u64] state total = 0u64 in {
        match EffStream::next(inout cursor) {
            Option::Some(value) => value,
            Option::None => 0,
        }
    } with {
        return (value, total) => wrapping_add(value, total),
        emit(item, total, resume) => resume((), wrapping_add(total, item)),
    }
}

pub fn main() -> u64 {
    wrapping_add(pull(), wrapping_add(try_pull(), effectful_pull()))
}
"#;
    const SHADOWED: &str = r#"
trait Stream[T] { fn read(in self) -> T; }

gen fn items() -> u64 { yield 42; }

pub fn main() -> u64 {
    let mut cursor = items();
    match EffStream::next(inout cursor) {
        Option::Some(value) => value,
        Option::None => 0,
    }
}
"#;
    const CONVERSION_AND_SINK: &str = r#"
affine struct Source { item: u64 }
struct Cursor { pending: Option[u64] }
struct Total { value: u64 }

impl IntoStream[u64, Cursor] for Source {
    fn into_stream(sink self) -> Cursor { Cursor { pending: Option::Some(self.item) } }
}

impl Cursor {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}

impl Sink[u64] for Total {
    fn send(inout self, sink item: u64) { self.value = wrapping_add(self.value, item); }
    fn flush(inout self) { self.value = wrapping_add(self.value, 1); }
}

pub fn main() -> u64 {
    let source = Source { item: 41 };
    let cursor = IntoStream::into_stream(sink source);
    let mut total = Total { value: 0 };
    for item in cursor { Sink::send(inout total, sink item); }
    Sink::flush(inout total);
    total.value
}
"#;
    with_large_stack(|| {
        for (stem, source) in [
            ("generator-stream-conformances", SOURCE),
            ("generator-shadowed-stream", SHADOWED),
            ("implicit-into-stream-and-sink", CONVERSION_AND_SINK),
        ] {
            let component = build_std(stem, &[], source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("run the generator conformances"),
                PROBE_OK,
                "{stem}"
            );
        }
    });
}

#[test]
fn stage2_handles_implicit_emit_with_state_and_captures() {
    const SOURCE: &str = r#"
fn send(first: u64) -> () eff [Emit[u64]] {
    Emit::emit(sink first);
    Emit::emit(12);
}

pub fn main() -> u64 {
    let first: u64 = 10;
    let increment: u64 = 2;
    let final_adjustment: u64 = 8;
    handle Emit[u64] state total = 8u64 in {
        send(first);
    } with {
        return (_, total) => wrapping_add(total, final_adjustment),
        emit(item, total, resume) => resume((), wrapping_add(total, wrapping_add(item, increment))),
    }
}
"#;
    with_large_stack(|| {
        let component = build_std("stateful-emit", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the Stage 2 Emit handler"),
            PROBE_OK
        );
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
/// run of the same package gave under the Rust compiler
/// (`front_end_parses_like_native` of the root package's
/// tests/wasm_seed_rust_differential.rs, #7079), for each corpus file.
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

/// Lane 10 step 3 (#1508): a compiler package built to wasm. A package over
/// `@vesper/front` and `@vesper-std/fs` reads each corpus file, parses it
/// and writes the parse tables; the seed's C runner, granted one input and
/// one output, writes the same tables as Wasmtime. The tables equal the
/// digests the native run gave under the Rust compiler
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

/// The driver of `wasm_backend_emits_runnable_core_under_seed_runner`: reads
/// an encoded request from `/src/compiler-input.bin`, compiles it with
/// `@vesper/wasm-backend` and writes the answer words, little-endian, to
/// `/src/compiler-output.bin`.
const WASM_BACKEND_MAIN: &str = r#"use @vesper/wasm-backend::{ wasm_backend_compile_bytes };
use @vesper-std/fs::{ IoError, read, write };

fn compile_file() eff [Ffi[StdFs], Fail[IoError]] {
    let input = read("/src/compiler-input.bin");
    let words = wasm_backend_compile_bytes(in input.as_slice());
    let mut output = ChunkSeq::new[u8]();
    for i in 0..words.len() {
        match words.try_get(i) {
            Option::Some(w) => {
                let mut remaining = w;
                for byte in 0..8 {
                    output.push(wrapping_u8(remaining));
                    remaining = remaining >> 8;
                }
            },
            Option::None => {},
        }
    }
    write("/src/compiler-output.bin", output.as_slice());
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in { compile_file() } with {
        return value => 0,
        raise(e, k) => wrapping_add(1, widen_u64(e.kind)),
    }
}
"#;

/// The request the Rust compiler encoded for `fn main() -> u64 { 42 }`
/// (`wasm_input` of the root package, optimizer off, portable effects), and
/// the words the native port of the backend answered with, as bytes
/// (#7079). Recorded from `wasm_backend_emits_runnable_core_under_seed_runner`
/// of the root package's tests/wasm_seed_rust_differential.rs.
const BACKEND_REQUEST: &str =
    "crates/vesper-stage2-gate/goldens/wasm_seed/backend-target-42.request";
const BACKEND_RESPONSE: &str =
    "crates/vesper-stage2-gate/goldens/wasm_seed/backend-target-42.response";
/// The runner's fuel for one compile or one run.
const BACKEND_FUEL: u64 = 200_000_000;
/// What the compiled `main` returns.
const BACKEND_TARGET_RESULT: &str = "42";
/// A response that holds a module starts with this word.
const RESPONSE_MODULE: u64 = 0;
/// Bytes of a word.
const WORD_BYTES: usize = 8;

/// The words of a response file.
fn response_words(bytes: &[u8]) -> Vec<u64> {
    bytes
        .chunks(WORD_BYTES)
        .map(|word| u64::from_le_bytes(word.try_into().expect("a complete response word")))
        .collect()
}

/// Where the module's byte length is in a response (word 0 is the tag, word 1
/// the function count), and where its bytes, packed into words, start.
const RESPONSE_CORE_LEN_AT: usize = 2;
const RESPONSE_CORE_AT: usize = 3;

/// The core module of a response that holds one.
fn response_core(words: &[u64]) -> Vec<u8> {
    assert_eq!(words[0], RESPONSE_MODULE, "the backend refused the request");
    let len = words[RESPONSE_CORE_LEN_AT] as usize;
    let mut core: Vec<u8> = words[RESPONSE_CORE_AT..RESPONSE_CORE_AT + len.div_ceil(WORD_BYTES)]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    core.truncate(len);
    core
}

/// `@vesper/wasm-backend`, built to a component by stage A and run in the
/// seed's C runner, answers the Rust-encoded request for a small program with
/// the words the native port gave, and the module it emits runs there too
/// (#7079). The backend compiling itself, which the root package's test also
/// did, is the Stage 2 fixed point (`fixed_point.rs`).
#[test]
fn wasm_backend_emits_runnable_core_under_seed_runner() {
    with_large_stack(|| {
        let stem = "wasm-backend-main";
        let component = build(
            stem,
            &manifest(stem, FS, &["wasm-backend"]),
            WASM_BACKEND_MAIN,
        )
        .unwrap_or_else(|e| panic!("stage A on {stem}: {e}"));
        let dir = fresh("backend-seed");
        let module = dir.join("backend.wasm");
        std::fs::write(&module, component).unwrap();
        let runner = build_runner(&dir);
        let invoke = |command: &mut std::process::Command, module: &Path| {
            let run = command
                .args(["--invoke", &format!("{ENTRY_INTERFACE}#main"), "--print"])
                .arg("--fuel")
                .arg(BACKEND_FUEL.to_string())
                .arg(module)
                .output()
                .expect("run C seed runner");
            assert!(
                run.status.success(),
                "{}",
                String::from_utf8_lossy(&run.stderr)
            );
            String::from_utf8(run.stdout).unwrap().trim().to_owned()
        };
        let input = dir.join("compiler-input.bin");
        let output = dir.join("compiler-output.bin");
        std::fs::copy(repo().join(BACKEND_REQUEST), &input).expect("recorded request");
        assert_eq!(
            invoke(
                std::process::Command::new(&runner)
                    .args(["--input", "/src/compiler-input.bin"])
                    .arg(&input)
                    .args(["--output", "/src/compiler-output.bin"])
                    .arg(&output),
                &module
            ),
            "0"
        );
        let answer = std::fs::read(&output).expect("the backend's answer");
        let recorded = std::fs::read(repo().join(BACKEND_RESPONSE)).expect("recorded response");
        assert!(
            answer == recorded,
            "the guest backend's answer differs from the native port's ({} vs {} bytes)",
            answer.len(),
            recorded.len()
        );
        let target = dir.join("target.wasm");
        std::fs::write(&target, response_core(&response_words(&answer))).unwrap();
        assert_eq!(
            invoke(&mut std::process::Command::new(&runner), &target),
            BACKEND_TARGET_RESULT
        );
        std::fs::remove_dir_all(dir).unwrap();
    });
}

/// Which of the C runner's mapped files open, in which modes.
const GRANTS_MAIN: &str = r#"
fn opens(in name: Str, mode: u32) -> u64 eff [Ffi[StdFs]] {
    let mut err: u64 = 0;
    match StdFs::vstd_fs_open(in name.as_bytes(), mode, inout err) {
        Option::Some(f) => { StdFs::vstd_fs_close(sink f); 1 },
        Option::None => 0,
    }
}
pub fn main() -> u64 eff [Ffi[StdFs]] {
    if opens("/src/in", 0) != 1 { return 1; }
    if opens("/src/out", 1) != 1 { return 2; }
    if opens("/src/in", 1) != 0 { return 3; }
    if opens("/src/out", 0) != 0 { return 4; }
    if opens("/src/../src/in", 0) != 0 { return 5; }
    if opens("/src/unlisted", 0) != 0 { return 6; }
    0
}
"#;

#[test]
fn seed_runner_grants_only_the_named_files_and_modes() {
    with_large_stack(|| {
        let component = build_std("seed-grants", FS, GRANTS_MAIN);
        let dir = fresh("seed-grants");
        let input = dir.join("input");
        let output = dir.join("output");
        std::fs::write(&input, b"immutable").unwrap();
        std::fs::write(dir.join("unlisted"), b"hidden").unwrap();
        let module = dir.join("grants.wasm");
        std::fs::write(&module, component).unwrap();
        let run = std::process::Command::new(build_runner(&dir))
            .args(["--input", "/src/in"])
            .arg(&input)
            .args(["--output", "/src/out"])
            .arg(&output)
            .args(["--invoke", &format!("{ENTRY_INTERFACE}#main"), "--print"])
            .arg(module)
            .output()
            .expect("run C seed runner");
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "0");
        assert_eq!(std::fs::read(input).unwrap(), b"immutable");
        assert_eq!(std::fs::read(output).unwrap(), b"");
        std::fs::remove_dir_all(dir).unwrap();
    });
}

/// The package `stage2_collects_package_under_wasi` and
/// `stage2_compiles_package_to_runnable_wasm` run Stage 2 on: two modules,
/// two ADTs and an effect.
fn write_sample(sample: &Path, lib: &str) {
    std::fs::create_dir_all(sample.join("src")).unwrap();
    std::fs::write(
        sample.join("Loom.toml"),
        "[package]\nname = \"@vesper-test/sample\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    std::fs::write(sample.join("src/lib.ves"), lib).unwrap();
    std::fs::write(
        sample.join("src/sub.ves"),
        "pub fn helper(x: u64) -> u64 { wrapping_mul(x, 2) }\n",
    )
    .unwrap();
}

/// Stage A's component for a package whose `main` is `body` over
/// `@vesper/stage2`, the library.
fn build_over_stage2(stem: &str, body: &str) -> Vec<u8> {
    build(stem, &manifest(stem, &[], &["stage2"]), body)
        .unwrap_or_else(|e| panic!("stage A on {stem}: {e}"))
}

/// What `stage2_collect_dir` folds the sample to: 3 modules (the prelude
/// module + `lib.ves` + `sub.ves`), 2 functions (`main` + `helper`: Stage 2
/// adds a prelude function only when the package uses it), 5 ADTs (3
/// prelude: `Option`, `RuntimeError`, `ArithOverflow`; + `Pair` + `Flag`)
/// and 0 diagnostic bytes.
const SAMPLE_COLLECTED: u64 = 3020500;
/// What the sample's `main` and the one-line sample's return.
const SAMPLE_ANSWER: &str = "42";

#[test]
fn stage2_collects_package_under_wasi() {
    with_large_stack(|| {
        let dir = fresh("stage2-collect");
        let sample = dir.join("sample");
        write_sample(
            &sample,
            "use self::sub::helper;\n\
             struct Pair { a: u64, b: u64 }\n\
             enum Flag { Off, On(u64) }\n\
             effect Ping { fn ping(x: u64) -> u64; }\n\
             pub fn main() -> u64 { helper(21) }\n",
        );
        let component = build_over_stage2(
            "stage2-run",
            "use @vesper/stage2::stage2_collect_dir;\n\
             pub fn main() -> u64 eff [Ffi[StdFs]] {\n\
                 let (mods, fns, adts, diags) = stage2_collect_dir(in \".\");\n\
                 wrapping_add(\n\
                     wrapping_add(wrapping_mul(mods, 1000000), wrapping_mul(fns, 10000)),\n\
                     wrapping_add(wrapping_mul(adts, 100), diags)\n\
                 )\n\
             }\n",
        );
        let got = run(
            &component,
            &Ctx {
                dirs: vec![(sample, ".".into())],
                ..Ctx::default()
            },
        )
        .expect("run @vesper/stage2 under WASI");
        assert_eq!(got, SAMPLE_COLLECTED);
        std::fs::remove_dir_all(dir).unwrap();
    });
}

/// `stage2_compile_dir`'s code of a build that failed is at least this.
const COMPILE_FAILED: u64 = 1_000_000;

#[test]
fn stage2_compiles_package_to_runnable_wasm() {
    with_large_stack(|| {
        let dir = fresh("stage2-compile");
        let sample = dir.join("sample");
        write_sample(
            &sample,
            "use self::sub::helper;\n\
             struct Pair { a: u64, b: u64 }\n\
             enum Flag { Off, On(u64) }\n\
             pub fn main() -> u64 {\n\
                 let p = Pair { a: 10, b: 11 };\n\
                 let f = Flag::On(p.a);\n\
                 let v = match f {\n\
                     Flag::Off => 0,\n\
                     Flag::On(x) => wrapping_add(x, p.b),\n\
                 };\n\
                 helper(v)\n\
             }\n",
        );
        let component = build_over_stage2(
            "stage2-compile-run",
            "use @vesper/stage2::stage2_compile_dir;\n\
             pub fn main() -> u64 eff [Ffi[StdFs]] {\n\
                 let (code, val) = stage2_compile_dir(in \".\", in \"out.wasm\", in \"main\");\n\
                 wrapping_add(wrapping_mul(code, 1000000), val)\n\
             }\n",
        );
        let out = sample.join("out.wasm");
        remove_stage2_sidecars(&out);
        let got = run(
            &component,
            &Ctx {
                dirs: vec![(sample.clone(), ".".into())],
                diag_base: Some(out.clone()),
                ..Ctx::default()
            },
        )
        .unwrap_or_else(|e| panic!("run @vesper/stage2 compile under WASI:\n{e}"));
        assert!(
            got > 0 && got < COMPILE_FAILED,
            "{}",
            support::format_stage2_error("stage2_compile_dir", got, Some(&out))
        );
        let built = std::fs::read(&out).expect("read out.wasm");
        assert!(
            built.starts_with(COMPONENT_HEADER),
            "expected a component from @vesper/stage2"
        );
        assert_eq!(answer(&built, &Ctx::default()), SAMPLE_ANSWER);
        assert_eq!(vwasm_main(&dir, &built), SAMPLE_ANSWER);
        std::fs::remove_dir_all(dir).unwrap();
    });
}

/// `main` of `component` under the seed's C runner, as it prints it.
fn vwasm_main(dir: &Path, component: &[u8]) -> String {
    let file = dir.join("vwasm-main.wasm");
    std::fs::write(&file, component).unwrap();
    let exec = std::process::Command::new(build_runner(dir))
        .args(["--invoke", &format!("{ENTRY_INTERFACE}#main"), "--print"])
        .arg(&file)
        .output()
        .expect("run vwasm");
    assert!(
        exec.status.success(),
        "vwasm failed: {}",
        String::from_utf8_lossy(&exec.stderr)
    );
    String::from_utf8_lossy(&exec.stdout).trim().to_owned()
}

/// The guest stack, in KiB, Stage 2 runs on under the C runner.
const VWASM_STAGE2_STACK_KIB: &str = "65536";

/// Stage A itself runs under the seed's C runner and builds a package to
/// the same bytes as under Wasmtime (and the pinned Wasmtime CLI).
#[test]
fn stage2_compiles_package_under_seed_runner() {
    with_large_stack(|| {
        let dir = fresh("stage2-seed-runner");
        let sample = dir.join("sample");
        std::fs::create_dir_all(sample.join("src")).unwrap();
        std::fs::write(
            sample.join("Loom.toml"),
            "[package]\nname = \"@vesper-test/sample\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
        )
        .unwrap();
        std::fs::write(sample.join("src/lib.ves"), "pub fn main() -> u64 { 42 }\n").unwrap();
        // vwasm cannot load the wide-heap stage A, so it runs a default-heap one.
        let stage2 = dir.join("stage2_a.wasm");
        std::fs::write(&stage2, &narrow_stage_a(&dir).bytes).unwrap();

        let runner = build_runner(&dir);
        let out = dir.join("out.wasm");
        let exec = std::process::Command::new(&runner)
            .args([
                "--arg",
                "stage2",
                "--arg",
                "/sample",
                "--arg",
                "/out.wasm",
                "--arg",
                "main",
                "--cwd",
                "/",
                "--stack",
                VWASM_STAGE2_STACK_KIB,
                "--input",
                "/sample/Loom.toml",
            ])
            .arg(sample.join("Loom.toml"))
            .args(["--input", "/sample/src/lib.ves"])
            .arg(sample.join("src/lib.ves"))
            .args(["--output", "/out.wasm"])
            .arg(&out)
            .args(["--invoke", &format!("{ENTRY_INTERFACE}#main"), "--print"])
            .arg(&stage2)
            .output()
            .expect("run vwasm on stage A");
        assert!(
            exec.status.success(),
            "vwasm stage A failed: stdout={} stderr={}",
            String::from_utf8_lossy(&exec.stdout),
            String::from_utf8_lossy(&exec.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&exec.stdout).trim(), "0");
        let built = std::fs::read(&out).unwrap();
        assert_eq!(vwasm_main(&dir, &built), SAMPLE_ANSWER);

        if let Some(cli) = wasmtime_cli_bin() {
            let cli_out = dir.join("cli_out.wasm");
            run_stage2_wasmtime_cli(&cli, &stage2, false, &dir, &dir, "sample", &cli_out);
            let cli_bytes = std::fs::read(&cli_out).expect("read cli_out.wasm");
            assert!(
                cli_bytes == built,
                "the Wasmtime CLI and vwasm builds differ"
            );
            assert_eq!(answer(&cli_bytes, &Ctx::default()), SAMPLE_ANSWER);
            remove_stage2_sidecars(&cli_out);
        }
        std::fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn stage2_keeps_linear_resumptions_across_owned_sequence_loops() {
    // The handler clause calls a helper that drains an owned sequence while
    // the linear continuation is live. A builtin sequence's conversion and
    // polling cannot abort, so the call is a verified resumptive call.
    const SOURCE: &str = r#"
fn append(inout cells: ChunkSeq[u64], sink row: ChunkSeq[u64]) -> u64 {
    let mut kept = 0u64;
    for value in row {
        cells.push(value);
        kept = wrapping_add(kept, 1);
    }
    kept
}

fn produce() -> () eff [Emit[ChunkSeq[u64]]] {
    let mut row = ChunkSeq::new[u64]();
    row.push(20);
    row.push(22);
    Emit::emit(sink row);
}

pub fn main() -> u64 {
    let cells = handle Emit[ChunkSeq[u64]] state batch = ChunkSeq::new[u64]() in {
        produce()
    } with {
        return (_, batch) => batch,
        emit(row, batch, resume) => {
            let mut batch = batch;
            let kept = append(inout batch, sink row);
            resume((), sink batch)
        },
    };
    let mut total = 0u64;
    for value in cells {
        total = wrapping_add(total, value);
    }
    total
}
"#;
    with_large_stack(|| {
        let component = build_std("linear-resume-owned-sequence-loop", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the handler over an owned sequence loop"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_resumes_through_marker_effect_calls() {
    // A call under an effect row of operation-less marker effects performs no
    // operation, so it cannot abandon the live linear continuation.
    const SOURCE: &str = r#"
effect Marker { }
linear effect Bus { fn poll(max: u32) -> u32; }

fn count(n: u32) -> u32 eff [Marker] {
    if n > 4 { 4 } else { n }
}

fn drive() -> u32 eff [Marker, Bus] {
    Bus::poll(63)
}

pub fn main() -> u64 {
    let got = handle Bus in {
        drive()
    } with {
        return value => value,
        poll(max, resume) => resume(count(max)),
    };
    if got == 4 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("linear-resume-marker-effect", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the handler over a marker effect call"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_runs_effect_polymorphic_generators_over_copy_callbacks() {
    // A generator generic in an effect row holds its `copy fn` argument in the
    // frame (the Logos replay fixtures): the closure keeps the value it
    // captured and each poll runs under the handler around that poll.
    for (name, source) in [
        (
            "generator-residual-callback",
            include_str!("../../../tests/fixtures/lean_extract/generator_residual_callback.ves"),
        ),
        (
            "generator-captured-callback",
            include_str!("../../../tests/fixtures/lean_extract/generator_captured_callback.ves"),
        ),
    ] {
        // The fixtures' `main` returns i64; the harness runs a u64 entry.
        let source = source.replace("fn main() -> i64 {", "fn answer() -> i64 {")
            + "\npub fn main() -> u64 { if answer() == 42 { 42 } else { 0 } }\n";
        with_large_stack(move || {
            let component = build_std(name, &[], &source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("run the callback generators"),
                PROBE_OK
            );
        });
    }
}
