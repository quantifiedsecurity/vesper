//! Threads through `.vsys` (graphics gap 8), moved off the Rust
//! `ffi_lowering` library (#6849, #6851, part of #6801): `pthread_create`
//! takes a `retain` Vesper function and runs it on a new thread, and
//! `pthread_join` hands back its result. `tests/ffi/threads` runs as an
//! executable linked with libpthread and exits 0 when the three threads'
//! results add up.
//!
//! Not moved: `faults_on_c_threads_reach_the_entry` asserted that a fault a
//! Vesper function raises on a C thread reaches the JIT entry's result
//! through the JIT's process-wide fault record. That is a property of the
//! JIT, which the executable path does not have.
#[path = "support/ffi.rs"]
mod ffi;
mod support;

use ffi::Temp;

/// The package under test, in `tests/ffi`.
const PACKAGE: &str = "threads";

/// The exit status of an executable whose checks all passed.
const ALL_MATCH: i32 = 0;

#[test]
#[cfg(target_os = "linux")]
#[ignore = "#6912: the Stage 2 native body hook declines this package"]
fn vesper_functions_run_on_new_threads() {
    let t = Temp::new("threads");
    let status = ffi::build_and_run(&ffi::package(PACKAGE), &t.0.join("threads.bin"), &t.0);
    assert_eq!(
        status,
        Some(ALL_MATCH),
        "1 means the threads' sum was wrong"
    );
}
