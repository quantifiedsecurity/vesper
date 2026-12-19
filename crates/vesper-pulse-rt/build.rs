//! Link the Vesper half of the session runtime in vesper/ and check its
//! binding in port/ against the generated one (#8316).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    vesper_port_harness::Port::new("pulse_rt", "vesper")
        .binding("port/binding.rs")
        .build();
}
