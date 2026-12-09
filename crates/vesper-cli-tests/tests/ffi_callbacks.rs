//! Calling C function pointers through `.vsys` callback types (§16.3, SH4
//! lane 13, #1287), moved off the Rust `ffi_lowering` library (#6849,
//! #6851, part of #6801).
//!
//! `tests/ffi/callbacks` runs as an executable linked with the C libraries in
//! `c/`: a loader declared twice with `#[link_name]` hands out typed
//! pointers, an optional library loads through `dlopen`, and C calls Vesper
//! functions it was lent or keeps, from another thread. The refusals are
//! checked on copies of the package.
//!
//! Not moved: the JIT/evaluator host differences (the evaluator cannot hand C
//! a pointer back into itself), `isolated(mpk)` refusing callback types
//! (`Handler::IsolatedMpk` is a Rust `Imports` option, not a `.vsys` text),
//! and `export_bindings_retain_link_names` (`Directives::parse`, a Rust API).
#[path = "support/ffi.rs"]
mod ffi;
mod support;

use ffi::{Outcome, Temp};

/// The package under test, in `tests/ffi`.
const PACKAGE: &str = "callbacks";

/// The libraries `sys/loader.vsys` and `sys/host.vsys` name (`link = "static"`),
/// and the C files that define them.
const LOADER: (&str, &str) = ("vesper_loader", "c/loader.c");
const HOST: (&str, &str) = ("vesper_host", "c/host.c");

/// The exit status of an executable whose checks all passed.
const ALL_MATCH: i32 = 0;

/// The file the refusal cases replace in a copy of the package.
const MAIN: &str = "src/main.ves";

/// The code reported for a retained function holding thread-affine values.
const THREAD_AFFINE: &str = "E0832";

/// The code reported for a callback argument that is not a named, non-generic
/// top-level function, and for one whose type differs from the callback's.
const NOT_A_NAMED_FUNCTION: &str = "E0831";
const TYPE_MISMATCH: &str = "E0200";

#[test]
#[cfg(target_os = "linux")]
#[ignore = "#6912: the Stage 2 native body hook declines this package"]
fn source_calls_and_hands_c_function_pointers() {
    if !ffi::have_c_tools() {
        return;
    }
    let t = Temp::new("callbacks");
    let package = ffi::package(PACKAGE);
    for (name, source) in [LOADER, HOST] {
        ffi::static_archive(&t.0, &[&package.join(source)], name);
    }
    let status = ffi::build_and_run(&package, &t.0.join("callbacks.bin"), &t.0);
    assert_eq!(status, Some(ALL_MATCH), "the number of the failed check");
}

fn refused(source: &str) -> Outcome {
    let outcome = ffi::check_copy(&ffi::package(PACKAGE), &[(MAIN, source)]);
    assert!(!outcome.ok, "accepted: {source}");
    outcome
}

/// Callback handles are opaque: source cannot build or compare one.
#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn callback_handles_are_opaque() {
    refused(
        "pub fn main() -> u64 eff [Ffi[Loader]] { let f = Add { x: 1 }; Loader::Add(f, 1, 2) }",
    );
    let outcome = refused("pub fn main(f: Add, g: Add) -> bool { f == g }");
    assert!(
        outcome.text.contains("cannot be compared"),
        "{}",
        outcome.text
    );
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn callbacks_are_named_functions_with_foreign_rows() {
    // A closure is not a named function.
    let outcome = refused("pub fn main() -> u64 eff [Ffi[Host]] { Host::fold(|a, i| a, 3) }");
    assert!(
        outcome.text.contains(NOT_A_NAMED_FUNCTION),
        "{}",
        outcome.text
    );
    // A generic function is not either.
    let outcome = refused(
        "fn id[T](a: u64, i: u64) -> u64 { a } pub fn main() -> u64 eff [Ffi[Host]] { Host::fold(id, 3) }",
    );
    assert!(
        outcome.text.contains(NOT_A_NAMED_FUNCTION),
        "{}",
        outcome.text
    );
    // A local binding that shares a top-level function's name is a value,
    // not that function: it could hold anything (here a thread-affine
    // function), so it is refused.
    refused(
        "fn h(sig: i32) { } fn bad(sig: i32) { let b = Box::new(sig); } pub fn main() -> i32 eff [Ffi[Host]] { let h = bad; Host::on_signal(h) }",
    );
    refused(
        "fn h(sig: i32) { } fn run(h: fn(i32)) -> i32 eff [Ffi[Host]] { Host::on_signal(h) } pub fn main() -> i32 eff [Ffi[Host]] { run(h) }",
    );
    // The signature must match the callback type.
    let outcome = refused(
        "fn f(a: u64) -> u64 { a } pub fn main() -> u64 eff [Ffi[Host]] { Host::fold(f, 3) }",
    );
    assert!(outcome.has_code(TYPE_MISMATCH), "{}", outcome.text);
    // A retained function may run on another thread, so it cannot hold
    // thread-affine runtime values.
    let outcome = refused(
        "fn h(sig: i32) { let b = Box::new(sig); } pub fn main() -> i32 eff [Ffi[Host]] { Host::on_signal(h) }",
    );
    assert!(outcome.text.contains(THREAD_AFFINE), "{}", outcome.text);
    // A callback cannot fail through C, or use effects that need a handler.
    let outcome = refused(
        "fn f(a: u64, i: u64) -> u64 eff [Fail[u64]] { a } pub fn main() -> u64 eff [Ffi[Host]] { Host::fold(f, 3) }",
    );
    assert!(outcome.has_code(TYPE_MISMATCH), "{}", outcome.text);
}
