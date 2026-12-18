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
use support::programs::{absolute_preopen, answer, build, guest_name, manifest};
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
fn stage2_ghost_evidence_leaves_identical_executable_bytes() {
    const STEM: &str = "ghost-evidence";
    with_large_stack(|| {
        let erased = build_std(STEM, &[], "pub fn main() -> u64 { 42 }");
        assert_eq!(run(&erased, &Ctx::default()).unwrap(), PROBE_OK);
        for source in [
            "pub fn main() -> u64 { let ghost x: u64 = 999; 42 }",
            "pub fn main() -> u64 { let @0 x = invoke(); 42 } fn invoke() -> u64 { wrapping_add(ok(),ok()) } fn ok() -> u64 { 7 }",
            "fn helper() -> u64 { 7 } pub fn main() -> u64 { let @0 f = helper; let @0 g = f; let @0 x = g(); 42 }",
            "fn helper() -> u64 { 7 } fn invoke() -> u64 { let f = helper; let g = f; g() } pub fn main() -> u64 { let @0 x = invoke(); 42 }",
            "fn helper() -> u64 { 7 } fn invoke() -> u64 { let rec = helper; rec() } fn rec() -> u64 { rec() } pub fn main() -> u64 { let @0 x = invoke(); 42 }",
            "pub fn main() -> u64 { let @0 x = wrapping_add(40u64, 2u64); 42 }",
            "pub fn main() -> u64 { let @0 x: u64 = 18446744073709551615 +% 1; 42 }",
            "fn f(x: u64) -> @0 u64 { x } pub fn main() -> u64 { let @0 x = f(0); 42 }",
            "@0 linear struct T { n: u64 } pub fn main() -> u64 { let @0 t = T { n: 41 }; let @0 T { n } = t; 42 }",
        ] {
            let component = build_std(STEM, &[], source);
            assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
            assert!(
                component == erased,
                "ghost evidence changed code for {source}"
            );
        }
    });
}
