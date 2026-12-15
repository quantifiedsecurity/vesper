//! Compile the Loom package in vesper/ into a static library and check the
//! committed binding (see docs/maintenance/porting-a-crate.md). Under Bazel
//! the object is prebuilt (VESPER_PORT_OBJECT).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    vesper_port_harness::Port::new("migrate", "vesper")
        .binding("port/binding.rs")
        .build();
}
