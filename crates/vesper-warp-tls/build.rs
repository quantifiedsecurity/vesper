//! Link the Vesper protocol implementation and verify its generated ABI.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(feature = "vesper-endpoint")]
    vesper_port_harness::Port::new("warp_tls", "vesper")
        .binding("port/binding.rs")
        .build();
}
