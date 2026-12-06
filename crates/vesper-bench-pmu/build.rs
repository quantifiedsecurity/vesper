fn main() {
    vesper_port_harness::Port::new("bench_pmu", "port/events_port")
        .binding("port/binding.rs")
        .build();
}
