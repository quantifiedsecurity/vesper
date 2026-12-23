//! Compile the Vesper library `h3` (the Loom package in
//! packages/vesper-prism-h3) into a static library and check the committed binding (see
//! tools/warp-oracles/port-harness/src/lib.rs).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    vesper_port_harness::Port::new("h3", "../../../packages/vesper-prism-h3")
        .binding("port/binding.rs")
        .rust_types("crate::qpack::port::abi")
        .build();
    #[cfg(feature = "vesper-endpoint")]
    vesper_port_harness::Port::new("h3_endpoint", "../../../packages/vesper-prism-h3-endpoint")
        .binding("port/endpoint_binding.rs")
        .build();
}
