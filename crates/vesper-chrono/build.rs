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
    // The write watch uses Linux system calls; Loom selects the target's
    // syscall number from the package manifest.
    println!("cargo:rustc-check-cfg=cfg(vesper_watch)");
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if matches!(arch.as_str(), "x86_64" | "aarch64") && os == "linux" {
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
