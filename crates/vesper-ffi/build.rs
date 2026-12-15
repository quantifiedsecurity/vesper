//! Compile the Loom package in vesper/ into a static library and check the
//! committed binding (see docs/maintenance/porting-a-crate.md). Under Bazel
//! the object is prebuilt (VESPER_PORT_OBJECT). A wasm32 build keeps the Rust
//! reference: the harness builds no object for it.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg({})", vesper_port_harness::CFG);
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        return;
    }
    vesper_port_harness::Port::new("ffi", "vesper")
        .binding("port/binding.rs")
        .build();
}
