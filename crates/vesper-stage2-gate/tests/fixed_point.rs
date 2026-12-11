//! The Stage 2 fixed point (#1397, #2671), booted from the committed seed
//! with no Rust compiler: the seed builds today's `@vesper/stage2`, which
//! must rebuild itself byte for byte (in process, under the pinned wasmtime
//! CLI, and precompiled under the CLI), and every compiler package must come
//! out the same from each Stage 2 of the chain
//! ([`support::packages::check_compiler_packages_fixed_point`]).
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

use std::sync::{Mutex, PoisonError};

use support::packages::*;
use support::*;

// The Wasm heaps for these bootstraps would exceed the runner budget together.
static BOOTSTRAP: Mutex<()> = Mutex::new(());

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "requires the runtime objects built by the Aspect qualification task"]
fn hosted_sequence_runtime_objects() {
    let dir = fresh("hosted-sequence");
    native_hosted_storage::check_hosted_storage(&dir);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stage2_self_compilation_fixed_point() {
    let _guard = BOOTSTRAP.lock().unwrap_or_else(PoisonError::into_inner);
    with_large_stack(|| {
        let dir = fresh("fixed-point");
        let chain = bootstrap(&dir);
        let last = chain.last();
        let cli = wasmtime_cli_bin();
        let cwasm = dir.join("stage2_last.cwasm");
        if let Some(cli) = &cli {
            let last_path = dir.join("stage2_last.wasm");
            std::fs::write(&last_path, &last.bytes).unwrap();
            for (precompiled, artifact, name) in [
                (false, last_path.clone(), "stage3_cli.wasm"),
                (true, cwasm.clone(), "stage3_cwasm.wasm"),
            ] {
                if precompiled {
                    precompile_stage2_wasmtime_cli(cli, &last_path, &cwasm);
                }
                let out = dir.join(name);
                run_stage2_wasmtime_cli_with_heap(
                    cli,
                    &artifact,
                    precompiled,
                    &repo(),
                    &dir,
                    STAGE2_PACKAGE,
                    &out,
                    Some(WIDE_HEAP_PAGES),
                );
                let got = std::fs::read(&out).expect("read the CLI's stage 3");
                assert!(
                    got == last.bytes,
                    "Stage 2 wasmtime CLI fixed point mismatch (precompiled: {precompiled}): {} ({} bytes) != {name} ({} bytes)",
                    last.label,
                    last.bytes.len(),
                    got.len()
                );
                remove_stage2_sidecars(&out);
            }
        }
        check_compiler_packages_fixed_point(
            &dir,
            &chain,
            cli.as_deref().map(|c| (c, cwasm.as_path())),
        );
        std::fs::remove_dir_all(dir).unwrap();
    });
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn stage2_native_objects() {
    let _guard = BOOTSTRAP.lock().unwrap_or_else(PoisonError::into_inner);
    with_large_stack(|| {
        let dir = fresh("native-objects");
        // The native compiler package exceeds the normal bootstrap heap.
        let wide = seed().next(&dir, "stage2_wide.wasm", "wide Stage 2 (built by the seed)");
        let native = native_object::check_stage2_native_object(&wide, &dir);
        native_corpus::check_native_corpus(&native, &dir);
        native_hosted_storage::check_hosted_fixtures(&native, &dir);
        native_box::check_native_boxes(&native, &dir);
        native_byte_bridge::check_native_byte_bridge(&native, &dir);
        native_borrowed::check_native_borrowed(&native, &dir);
        native_string::check_native_strings(&native, &dir);
        native_utf8_owned::check_native_utf8(&native, &dir);
        readonly_object::check_readonly_objects(&wide, &dir);
        std::fs::remove_dir_all(dir).unwrap();
    });
}
