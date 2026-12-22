//! Link the Vesper port in vesper/ and set cfg(vesper_port); see "Crates
//! the compiler links" in docs/maintenance/porting-a-crate.md. The seed
//! package (seed/) has no build script, so it builds the Rust code.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    vesper_port_harness::Port::new("pulse", "vesper/src/frames.ves")
        .binding("port/binding.rs")
        .build();
    vesper_port_harness::Port::new("pulse_scheduler", "vesper/src/scheduler.ves")
        .binding("port/scheduler_binding.rs")
        .build();
    vesper_port_harness::Port::new("pulse_iocp_policy", "vesper/src-windows/iocp_policy.ves")
        .binding("port/iocp_policy_binding.rs")
        .build();
    vesper_port_harness::Port::new("pulse_select_policy", "vesper/src/select_policy.ves")
        .binding("port/select_policy_binding.rs")
        .build();
    // The Linux epoll and io_uring drivers: libraries that import libc directly.
    // The build script runs on the host, so the target is asked for.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        vesper_port_harness::Port::new("pulse_epoll", "vesper/epoll")
            .binding("port/epoll_binding.rs")
            .build();
        vesper_port_harness::Port::new("pulse_uring", "vesper/uring")
            .binding("port/uring_binding.rs")
            .build();
    }
    // The macOS kqueue driver, likewise over libc imports. Unverified: written
    // on Linux and cross-checked only (#4497).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        vesper_port_harness::Port::new("pulse_kqueue", "vesper/kqueue")
            .binding("port/kqueue_binding.rs")
            .build();
    }
}
