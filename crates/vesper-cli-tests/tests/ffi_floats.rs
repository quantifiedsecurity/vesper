//! `f32`/`f64` by value through `.vsys` imports (§16.3, graphics gap 1),
//! moved off the Rust `ffi_lowering` library (#6849, #6851, part of #6801).
//!
//! `tests/ffi/floats` calls a C library with doubles mixed with integers,
//! with arguments spilled to the stack, through a float callback type held
//! as a C pointer, and hands C a Vesper float function to integrate. The
//! evaluator's host passes integer words only, so the package runs as an
//! executable: it links `c/floats.c` and exits 0 when every result matches
//! bit for bit.
#[path = "support/ffi.rs"]
mod ffi;
mod support;

use ffi::Temp;

/// The package under test, in `tests/ffi`.
const PACKAGE: &str = "floats";

/// The library name in `sys/m.vsys` (`link = "static"`).
const LIBRARY: &str = "vesper_floats";

/// The exit status of an executable whose checks all passed.
const ALL_MATCH: i32 = 0;

#[test]
#[cfg(target_os = "linux")]
#[ignore = "#6912: the Stage 2 native body hook declines this package"]
fn floats_cross_by_value() {
    if !ffi::have_c_tools() {
        return;
    }
    let t = Temp::new("floats");
    let package = ffi::package(PACKAGE);
    ffi::static_archive(&t.0, &[&package.join("c/floats.c")], LIBRARY);
    let status = ffi::build_and_run(&package, &t.0.join("floats.bin"), &t.0);
    assert_eq!(status, Some(ALL_MATCH), "the number of the failed check");
}
