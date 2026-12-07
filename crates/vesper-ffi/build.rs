fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(feature = "vesper-port")]
    {
        println!("cargo:rustc-check-cfg=cfg({})", vesper_port_harness::CFG);
        if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
            return;
        }
        vesper_port_harness::Port::new("ffi", "vesper")
            .binding("port/binding.rs")
            .build();
    }
}
