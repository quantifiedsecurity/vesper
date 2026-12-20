//! The native-object checks of the Stage 2 chain, booted from the committed
//! seed with no Rust compiler. The fixed point itself (the seed builds the
//! current `@vesper/stage2`, which must rebuild itself byte for byte, and every
//! compiler package must come out the same from each Stage 2 of the chain) is
//! `aspect acceptance test-stage2-fixed-point`.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "support/native_borrowed.rs"]
mod native_borrowed;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "support/native_box.rs"]
mod native_box;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "support/native_byte_bridge.rs"]
mod native_byte_bridge;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "support/native_corpus.rs"]
mod native_corpus;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "support/native_hosted_storage.rs"]
mod native_hosted_storage;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "support/native_object.rs"]
mod native_object;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "support/native_string.rs"]
mod native_string;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "support/native_utf8_owned.rs"]
mod native_utf8_owned;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "support/readonly_object.rs"]
mod readonly_object;
mod support;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::sync::{Mutex, PoisonError};

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use support::*;

// The Wasm heaps for these bootstraps would exceed the runner budget together.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
static BOOTSTRAP: Mutex<()> = Mutex::new(());

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "requires the runtime objects built by the Aspect qualification task"]
fn hosted_sequence_runtime_objects() {
    let dir = fresh("hosted-sequence");
    native_hosted_storage::check_hosted_storage(&dir);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
/// Estimated resident memory per concurrent native-object check (MiB).
const NATIVE_CHECK_MIB: u64 = 1024;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn stage2_native_objects() {
    let _guard = BOOTSTRAP.lock().unwrap_or_else(PoisonError::into_inner);
    with_large_stack(|| {
        let dir = fresh("native-objects");
        // The native compiler package exceeds the normal bootstrap heap.
        let wide = self_hosted_stage2(&dir);
        let native = native_object::check_stage2_native_object(&wide, &dir);
        let workers = gate_worker_count(NATIVE_CHECK_MIB);
        let checks: [&str; 8] = [
            "corpus",
            "hosted-storage",
            "box",
            "byte-bridge",
            "borrowed",
            "string",
            "utf8-owned",
            "readonly-object",
        ];
        run_parallel(&checks, workers, |_, name| {
            let sub = dir.join(name);
            std::fs::create_dir_all(&sub).expect("sub dir");
            match *name {
                "corpus" => native_corpus::check_native_corpus(&native, &sub),
                "hosted-storage" => native_hosted_storage::check_hosted_fixtures(&native, &sub),
                "box" => native_box::check_native_boxes(&native, &sub),
                "byte-bridge" => native_byte_bridge::check_native_byte_bridge(&native, &sub),
                "borrowed" => native_borrowed::check_native_borrowed(&native, &sub),
                "string" => native_string::check_native_strings(&native, &sub),
                "utf8-owned" => native_utf8_owned::check_native_utf8(&native, &sub),
                "readonly-object" => readonly_object::check_readonly_objects(&wide, &sub),
                other => unreachable!("unknown native check: {other}"),
            }
            let _ = std::fs::remove_dir_all(&sub);
        });
        std::fs::remove_dir_all(dir).unwrap();
    });
}
