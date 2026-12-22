//! Build the Vesper server of the WebTransport peer check (the Loom package
//! in packages/vesper-prism-warp-peer) and generate its binding, which
//! `tests/warp_peer.rs` includes. No binding is committed, so any compiler
//! that builds the package works.
use std::path::PathBuf;

/// The library name, which also prefixes its symbols and generated files.
const LIBRARY: &str = "h3_peer";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(peer_binding)");
    vesper_port_harness::Port::new(LIBRARY, "../../../packages/vesper-prism-warp-peer").build();
    // A check-only build (such as `cargo clippy`) runs no compiler, so there is
    // no binding and `tests/warp_peer.rs` compiles to nothing.
    if vesper_port_harness::check_only(
        std::env::var_os(vesper_port_harness::CLIPPY_ENV).as_deref(),
        std::env::var(vesper_port_harness::CHECK_ONLY_ENV)
            .ok()
            .as_deref(),
    ) {
        return;
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let generated = out.join(format!("vesper_{LIBRARY}_binding.rs"));
    let text = std::fs::read_to_string(&generated).expect("the generated binding");
    // `include!` takes no inner attributes; the test sets them on its module.
    let included: String = text
        .lines()
        .filter(|line| !line.starts_with("#!["))
        .flat_map(|line| [line, "\n"])
        .collect();
    std::fs::write(out.join("peer_binding.rs"), included).expect("write the binding");
    println!("cargo:rustc-cfg=peer_binding");
}
