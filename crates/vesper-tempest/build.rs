fn main() {
    vesper_port_harness::Port::new("tempest", "vesper")
        .binding("port/binding.rs")
        .build();
}
