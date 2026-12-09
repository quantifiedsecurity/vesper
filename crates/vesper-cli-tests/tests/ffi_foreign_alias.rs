//! The checked aliasing rule for foreign memory (§16.3), moved off the Rust
//! `foreign_memory` test (#6851, part of #6801): two live mappings, or a
//! mapping and a live pinned buffer, may not overlap, and a mapping must be
//! aligned for its element type; both trap at the `map` call. Addresses are
//! free to reuse once released.
//!
//! `tests/ffi/foreign_alias` is the library (`c/alias.c`, whose `map_fixed`
//! maps nothing and returns the address it is given) and `cases/` holds one
//! program per case. Each case is built as the package's `src/main.ves` and
//! run as an executable: it exits 42 when it completes, and a trap ends it
//! some other way (never 0, which is the cases that trap's fall-through).
#[path = "support/ffi.rs"]
mod ffi;
mod support;

use ffi::Temp;

/// The package under test, in `tests/ffi`.
const PACKAGE: &str = "foreign_alias";

/// The library name in `sys/alias.vsys` (`link = "static"`).
const LIBRARY: &str = "vesper_alias";

/// What a case that runs to its end exits with.
const COMPLETED: i32 = 42;

/// What a case that was not stopped would exit with.
const FELL_THROUGH: i32 = 0;

/// The case's exit status, built from `cases/<case>.ves`.
fn run(case: &str) -> Option<i32> {
    let package = ffi::package(PACKAGE);
    let source = std::fs::read_to_string(package.join(format!("cases/{case}.ves"))).unwrap();
    let copy = ffi::copy_package(&package, &[("src/main.ves", &source)]);
    ffi::static_archive(&copy.0, &[&package.join("c/alias.c")], LIBRARY);
    let build = Temp::new("alias-out");
    ffi::build_and_run(&copy.0, &build.0.join("case.bin"), &copy.0)
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "#6912: the Stage 2 native body hook declines this package"]
fn overlapping_and_misaligned_mappings_trap() {
    if !ffi::have_c_tools() {
        return;
    }
    for case in [
        "overlap_mappings",
        "overlap_mapping_and_pinned",
        "misaligned_mapping",
    ] {
        let status = run(case);
        assert_ne!(status, Some(COMPLETED), "{case}: ran to its end");
        assert_ne!(status, Some(FELL_THROUGH), "{case}: did not trap");
    }
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "#6912: the Stage 2 native body hook declines this package"]
fn released_and_adjacent_ranges_are_reusable() {
    if !ffi::have_c_tools() {
        return;
    }
    for case in ["reuse_after_release", "adjacent_to_pinned"] {
        assert_eq!(run(case), Some(COMPLETED), "{case}");
    }
}
