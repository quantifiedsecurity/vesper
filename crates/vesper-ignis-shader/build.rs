//! Under `vesper-port`, compile the Loom package in vesper/ into a static
//! library and check the committed binding (see docs/maintenance/porting-a-crate.md).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(vesper_port)");
    #[cfg(feature = "vesper-port")]
    {
        let port =
            vesper_port_harness::Port::new("ignis_shader", "vesper").binding("port/binding.rs");
        #[cfg(feature = "vesper-port-divergent")]
        let port = port.edit("return STAGE_COMPUTE;", "return STAGE_VERTEX;");
        port.build();
        #[cfg(feature = "vesper-wgsl")]
        vesper_port_harness::Port::new("wgsl", "vesper/wgsl/core")
            .binding("port/wgsl.rs")
            .build();
    }
}
