//! Drop imports of affine `.vsys` handles (§16.3, #1095 part 4), moved off
//! the Rust `ffi_lowering` library (#6849, #6851, part of #6801):
//! `affine extern type Probe drop res_release;` releases a `Probe` through
//! the import wherever source code drops one without consuming it, and code
//! that may drop one performs `Ffi[Res]`.
//!
//! * The runtime cases are Vesper tests in `tests/ffi/affine_drops`: every
//!   entry runs on the evaluator against the C library in `c/res.c`, built
//!   here as a shared library, and counts the handles it opened, closed
//!   explicitly and released through the drop import.
//! * The refusals are checked here on small packages that carry the same
//!   `.vsys` file.
#[path = "support/ffi.rs"]
mod ffi;
mod support;

use ffi::{Outcome, Temp};
use std::fs;

/// The package under test, in `tests/ffi`.
const PACKAGE: &str = "affine_drops";

/// The Vesper tests in the package's `src/lib.ves`.
const PACKAGE_TESTS: usize = 12;

/// The library name in `sys/res.vsys` (`link = "dynamic"`), and its C source.
const LIBRARY: &str = "vesper_res";

/// The files the refusal cases replace in a copy of the package.
const LIB: &str = "src/lib.ves";
const VSYS: &str = "sys/res.vsys";

/// The code reported for a drop that needs the library in the effect row,
/// and for a live handle crossing an abortable effect.
const NEEDS_ROW: &str = "E0401";
const ABORTABLE: &str = "E0402";

const BAD_STRUCT: &str = "copy struct Bad { n: u64 }\n\
    fn risky(n: u64) -> u64 eff [Fail[Bad]] { if n > 3 { Fail::raise(Bad { n: n }) } else { n } }\n";

/// The package under test.
fn package_dir() -> std::path::PathBuf {
    ffi::package(PACKAGE)
}

/// Checks a copy of the package whose `src/lib.ves` is `source` and whose
/// `.vsys` text goes through `edit`.
fn check(source: &str, edit: impl Fn(&str) -> String) -> Outcome {
    let vsys = fs::read_to_string(package_dir().join(VSYS)).unwrap();
    ffi::check_copy(&package_dir(), &[(LIB, source), (VSYS, &edit(&vsys))])
}

fn refused(source: &str) -> Outcome {
    let outcome = check(source, str::to_string);
    assert!(!outcome.ok, "accepted:\n{source}\n{}", outcome.text);
    outcome
}

fn accepted(source: &str) {
    let outcome = check(source, str::to_string);
    assert!(outcome.ok, "refused:\n{source}\n{}", outcome.text);
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "#1996: `vesper test` is not available in the Rust-free vesper yet"]
fn every_dropped_handle_is_released_once() {
    let t = Temp::new("run");
    ffi::shared_library(&t.0, &package_dir().join("c/res.c"), LIBRARY);
    let (ok, text) = ffi::package_tests(&package_dir(), &t.0, &[]);
    assert!(ok, "{text}");
    assert!(
        text.contains(&format!("tests: {PACKAGE_TESTS} passed, 0 failed")),
        "{text}"
    );
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn dropping_a_handle_needs_its_library_in_the_row() {
    let outcome = refused("fn f(sink p: Probe) -> u64 { 1 }");
    assert!(outcome.has_code(NEEDS_ROW), "{}", outcome.text);
    assert!(outcome.text.contains("Ffi[Res]"), "{}", outcome.text);
    // Lending the handle drops nothing, so no row is needed.
    accepted("fn f(in p: Probe) -> u64 { 1 }");
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn other_aggregates_holding_a_handle_are_not_dropped_whole() {
    // A discarded `ForeignVal[Probe]` is a `Result[Probe, ForeignInvalid]`
    // temporary: only `Probe` and `Option[Probe]` are released implicitly.
    let outcome = refused("fn f() -> u64 eff [Ffi[Res]] { Res::res_open(3); 0 }");
    assert!(
        outcome
            .text
            .contains("only the handle itself or an `Option` of it"),
        "{}",
        outcome.text
    );
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn a_live_handle_may_not_cross_an_abortable_effect() {
    let outcome = refused(&format!(
        "{BAD_STRUCT}fn f(sink p: Probe) -> u64 eff [Ffi[Res], Fail[Bad]] {{\n\
             let n = risky(4);\n\
             wrapping_add(Res::res_read(in p), n)\n\
         }}"
    ));
    assert!(outcome.has_code(ABORTABLE), "{}", outcome.text);
    // Closed before the checkpoint, it is fine.
    accepted(&format!(
        "{BAD_STRUCT}fn f(sink p: Probe) -> u64 eff [Ffi[Res], Fail[Bad]] {{\n\
             let m = Res::res_close(sink p);\n\
             wrapping_add(risky(4), m)\n\
         }}"
    ));
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn a_handle_consumed_inside_a_handled_body_that_may_abort_is_refused() {
    // The body may abort before closing `p`; the handle expression would
    // then leave `p` neither closed nor released.
    let outcome = refused(&format!(
        "{BAD_STRUCT}fn f(sink p: Probe) -> u64 eff [Ffi[Res]] {{\n\
             handle Fail[Bad] in {{ let n = risky(4); Res::res_close(sink p) }} with {{ return v => v, raise(e, k) => 0, }}\n\
         }}"
    ));
    assert!(outcome.has_code(ABORTABLE), "{}", outcome.text);
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn a_struct_whose_handle_was_closed_may_cross_an_abortable_effect() {
    accepted(&format!(
        "affine struct Holder {{ p: Probe, n: u64 }}\n{BAD_STRUCT}\
         fn f(sink h: Holder) -> u64 eff [Ffi[Res], Fail[Bad]] {{\n\
             let c = Res::res_close(sink h.p);\n\
             wrapping_add(risky(c), h.n)\n\
         }}"
    ));
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn handles_that_no_drop_point_can_release_are_refused() {
    // `_` inside a destructuring pattern.
    let outcome = refused(
        "affine struct Holder { p: Probe, n: u64 }\n\
         fn f(sink h: Holder) -> u64 eff [Ffi[Res]] { let Holder { p: _, n: n } = h; n }",
    );
    assert!(
        outcome.text.contains("bind it to a name"),
        "{}",
        outcome.text
    );
    // A handle moved into a closure.
    let outcome = refused(
        "fn f(sink p: Probe) -> u64 eff [Ffi[Res]] {\n\
             let c = || eff [Ffi[Res]] { Res::res_close(sink p) };\n\
             1\n\
         }",
    );
    assert!(outcome.text.contains("into a closure"), "{}", outcome.text);
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn drop_import_declarations_are_validated() {
    const SOURCE: &str = "fn f(sink p: Probe) -> u64 { 1 }";
    let bad = |from: &str, to: &str| {
        let outcome = check(SOURCE, |vsys| {
            assert!(vsys.contains(from), "{from} is not in the .vsys");
            vsys.replace(from, to)
        });
        assert!(!outcome.ok, "accepted {to}");
        outcome.text
    };
    let text = bad(
        "affine extern type Probe drop res_release;",
        "linear extern type Probe drop res_release;",
    );
    assert!(
        text.contains("only an affine extern type declares a drop import"),
        "{text}"
    );
    let text = bad(
        "fn res_release(sink p: Probe) -> ForeignVal[Unit];",
        "fn res_release(in p: Probe) -> ForeignVal[Unit];",
    );
    assert!(text.contains("must be declared as"), "{text}");
    let text = bad(
        "fn res_release(sink p: Probe) -> ForeignVal[Unit];",
        "fn res_release(sink p: Probe) -> ForeignVal[u64];",
    );
    assert!(text.contains("must be declared as"), "{text}");
    let text = bad("drop res_release;", "drop res_missing;");
    assert!(text.contains("must be declared as"), "{text}");
    // Without a drop import an affine handle still drops silently.
    let plain = check(SOURCE, |vsys| vsys.replace(" drop res_release", ""));
    assert!(plain.ok, "{}", plain.text);
}
