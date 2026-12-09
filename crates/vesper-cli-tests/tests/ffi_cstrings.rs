//! `.vsys` string types and variadic calls, moved off the Rust
//! `vsys_cstr_list`, `vsys_cstr_result`, `vsys_variadic` and
//! `ffi_runtime_imports` tests (#6851, part of #6801): a byte slice that
//! becomes C's NULL-terminated `char *const argv[]`, a returned `char *` or
//! `char16_t *` copied into a fresh sequence (NULL is `None`), a wide string
//! parameter that refuses an embedded NUL, libc's variadic `snprintf`, and
//! the `write`, `malloc` and `free` imports a `ChunkSeq`'s runtime shares
//! with the program.
//!
//! `tests/ffi/cstrings` is an executable over `c/probe.c` and libc that
//! exits 0 when every result is right, or with the number of the first that
//! is not. The Rust tests ran each program in the JIT, the evaluator's host
//! and with Rust stand-in symbols; the JIT/evaluator agreement is dropped
//! and the stand-ins are the real C library. Not moved: the object
//! declarations for every target (`object(entry, target)` is a Rust API; the
//! CLI has no cross-target `.vsys` object build).
#[path = "support/ffi.rs"]
mod ffi;
mod support;

use ffi::Temp;

/// The package under test, in `tests/ffi`.
const PACKAGE: &str = "cstrings";

/// The library name in `sys/probe.vsys` and `sys/wprobe.vsys`.
const LIBRARY: &str = "vesper_probe";

/// The exit status of an executable whose checks all passed.
const ALL_MATCH: i32 = 0;

/// What the program writes to standard output through libc's `write`.
const GREETING: &str = "hi from vesper\n";

#[test]
#[cfg(target_os = "linux")]
fn strings_and_variadics_cross_to_c() {
    if !ffi::have_c_tools() {
        return;
    }
    let t = Temp::new("cstrings");
    let package = ffi::package(PACKAGE);
    ffi::static_archive(&t.0, &[&package.join("c/probe.c")], LIBRARY);
    let exe = t.0.join("cstrings.bin");
    ffi::tool(
        support::vesper()
            .arg("build")
            .arg(&package)
            .arg("-o")
            .arg(&exe)
            .arg("--link-search")
            .arg(&t.0),
    );
    let out = std::process::Command::new(&exe).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(ALL_MATCH),
        "the number of the failed check: {}",
        ffi::text(&out)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), GREETING);
}
