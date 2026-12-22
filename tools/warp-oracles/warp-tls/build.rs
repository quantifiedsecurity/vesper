//! Build the Vesper libraries the suites call besides the TLS library, which
//! `vesper-warp-tls` links, and write `bindings.rs`, which declares their
//! generated bindings as modules.

use std::path::PathBuf;

/// The libraries and the packages under `packages/` they are built from.
const LIBRARIES: &[(&str, &str)] = &[
    ("raw_cache", "vesper-warp-cache"),
    ("retry_driver", "vesper-warp-retry"),
    ("warp_udp", "vesper-warp-udp"),
];

/// The repository root, relative to this crate.
const REPOSITORY_ROOT: &str = "../../..";

/// The C allocator entry points the suites intercept (tests/allocation.rs).
const WRAPPED: &[&str] = &["malloc", "calloc", "realloc", "free"];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let root = manifest.join(REPOSITORY_ROOT);
    println!("cargo:rustc-env=VESPER_TEST_ROOT={}", root.display());

    let mut modules = String::new();
    // The UDP, cache and retry suites use Linux sockets and `--wrap`.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        // The harness skips ports under `cargo clippy`, but the suites are
        // type-checked against the generated bindings.
        // SAFETY: the build script is single-threaded here.
        unsafe { std::env::remove_var(vesper_port_harness::CLIPPY_ENV) };
        for (library, package) in LIBRARIES {
            vesper_port_harness::Port::new(library, root.join("packages").join(package)).build();
            let binding = out.join(format!("vesper_{library}_binding.rs"));
            modules.push_str(&format!("#[path = {binding:?}]\npub mod {library};\n"));
        }
        let wraps: String = WRAPPED
            .iter()
            .map(|name| format!(",--wrap={name}"))
            .collect();
        println!("cargo:rustc-link-arg-tests=-Wl{wraps}");
    }
    std::fs::write(out.join("bindings.rs"), modules).expect("write bindings.rs");
}
