//! Atomic views of foreign memory and the address of a pinned buffer
//! (§16.3), moved off the Rust `foreign_memory` test (#6851, part of #6801).
//!
//! `tests/ffi/foreign_atomics` links `c/ring.c`: a C thread publishes a
//! payload into a mapping with a release store while Vesper spins on the
//! flag with acquire loads and acknowledges with a release store, bounds and
//! alignment failures answer `None`/`false`, a `ChunkSeq[u32]` has typed
//! atomics, and C is handed `Pinned::address`. The evaluator refuses foreign
//! memory, so the package runs as an executable that exits 0 when every
//! result is right. The invalid memory orders are refused by `check`.
#[path = "support/ffi.rs"]
mod ffi;
mod support;

use ffi::Temp;

/// The package under test, in `tests/ffi`.
const PACKAGE: &str = "foreign_atomics";

/// The library name in `sys/ring.vsys` (`link = "static"`).
const LIBRARY: &str = "vesper_ringatom";

/// The exit status of an executable whose checks all passed.
const ALL_MATCH: i32 = 0;

/// The error code of a memory order the operation does not accept.
const INVALID_MEMORY_ORDER: &str = "E0820";

/// The file the refusal cases write in a copy of the package.
const LIB: &str = "src/lib.ves";

#[test]
#[cfg(target_os = "linux")]
#[ignore = "#6912: the Stage 2 native body hook declines this package"]
fn atomic_views_support_concurrent_acquire_release() {
    if !ffi::have_c_tools() {
        return;
    }
    let t = Temp::new("ring");
    let package = ffi::package(PACKAGE);
    ffi::static_archive(&t.0, &[&package.join("c/ring.c")], LIBRARY);
    let status = ffi::build_and_run(&package, &t.0.join("ring.bin"), &t.0);
    assert_eq!(status, Some(ALL_MATCH), "the number of the failed check");
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn invalid_memory_orders_are_refused() {
    for body in [
        "pub fn f() -> u64 { let s = ChunkSeq::with_capacity[u32](4); match s.try_atomic_load(0, MemoryOrder::Release) { Some(x) => widen_u64(x), None => 0 } }",
        "pub fn f() -> bool { let mut s = ChunkSeq::with_capacity[u32](4); s.try_atomic_store(0, 1, MemoryOrder::Acquire) }",
        "pub fn f(o: MemoryOrder) -> u64 { let s = ChunkSeq::with_capacity[u32](4); match s.try_atomic_load(0, o) { Some(x) => widen_u64(x), None => 0 } }",
    ] {
        let outcome = ffi::check_copy(&ffi::package(PACKAGE), &[(LIB, body)]);
        assert!(!outcome.ok, "accepted: {body}");
        assert!(
            outcome.has_code(INVALID_MEMORY_ORDER),
            "{body}: {}",
            outcome.text
        );
    }
}
