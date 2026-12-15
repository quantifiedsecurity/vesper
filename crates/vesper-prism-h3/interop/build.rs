//! Link the independent Vesper server for the Linux loopback probe.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        vesper_port_harness::Port::new("h3_probe", "vesper")
            .binding("src/port.rs")
            .build();
    }
}
