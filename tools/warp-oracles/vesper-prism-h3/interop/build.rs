//! Link the independent Vesper server for the Linux loopback probe.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        vesper_port_harness::Port::new("h3_probe", "../../../../packages/vesper-prism-h3-interop")
            .binding("src/port.rs")
            .build();
    }
}
