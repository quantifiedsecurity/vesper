//! Link the Vesper port in vesper/ and set cfg(vesper_port); see "Crates
//! the compiler links" in docs/maintenance/porting-a-crate.md. The seed
//! package (seed/) has no build script, so it builds the Rust code.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let port = vesper_port_harness::Port::new("chrono", "vesper").binding("port/binding.rs");
    #[cfg(feature = "vesper-port-divergent")]
    let port = {
        // One module at a time (`VESPER_CHRONO_DIVERGE=formatter`), or all.
        println!("cargo:rerun-if-env-changed=VESPER_CHRONO_DIVERGE");
        let only = std::env::var("VESPER_CHRONO_DIVERGE").ok();
        DIVERGENT
            .iter()
            .filter(|(module, _, _)| only.as_deref().is_none_or(|m| m == *module))
            .fold(port, |port, (_, from, to)| port.edit(from, to))
    };
    port.build();
    // The perf_event_open capture edge (src/capture.rs): one package per
    // Linux architecture, all with the same exports and binding
    // (port/perf_binding.rs; BUILD.bazel selects the same way). Other
    // targets keep the Rust capture, which is Linux-only anyway.
    println!("cargo:rustc-check-cfg=cfg(vesper_perf)");
    println!("cargo:rustc-check-cfg=cfg(vesper_watch)");
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let perf = match (arch.as_str(), os.as_str()) {
        ("x86_64", "linux") => Some("x86_64"),
        ("aarch64", "linux") => Some("aarch64"),
        _ => None,
    };
    if let Some(dir) = perf {
        vesper_port_harness::Port::new("chrono_perf", format!("vesper-perf/{dir}"))
            .binding("port/perf_binding.rs")
            .build();
        println!("cargo:rustc-cfg=vesper_perf");
        // The watch uses the same Linux targets as the perf backend.
        // Loom selects the target syscall number from the package manifest.
        vesper_port_harness::Port::new("chrono_watch", "vesper/watch")
            .binding("port/watch_binding.rs")
            .build();
        println!("cargo:rustc-cfg=vesper_watch");
    }
}

/// The divergence check: one wrong line per ported module (mirrored in
/// BUILD.bazel). Each must make the tests .aspect/port-checks.axl names fail.
#[cfg(feature = "vesper-port-divergent")]
const DIVERGENT: &[(&str, &str, &str)] = &[
    // formatter: the trigger ID (0x7D) is a trace stream.
    (
        "formatter",
        "                if cur > 0 && cur < 112 {",
        "                if cur > 0 && cur < 112 || cur == 125 {",
    ),
    // x86: a LOCK prefix before a VEX/EVEX/XOP instruction is accepted.
    (
        "x86",
        "        if has_rex || p66 == 1 || rep != 0 || lock == 1 {",
        "        if has_rex || p66 == 1 || rep != 0 {",
    ),
];
