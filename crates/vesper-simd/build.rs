//! With the `vesper-port` feature, compile the Vesper port (`vesper/`,
//! #1969) into a static library and check the committed binding (see
//! docs/maintenance/porting-a-crate.md).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Only the application crate owns the public AOT entry. The compiler
    // registers its private seed implementation by address for JIT calls.
    println!("cargo:rustc-check-cfg=cfg(vesper_simd_export_runtime)");
    println!("cargo:rustc-cfg=vesper_simd_export_runtime");
    #[cfg(feature = "vesper-port")]
    {
        let port = vesper_port_harness::Port::new("simd", "vesper").binding("port/binding.rs");
        #[cfg(feature = "vesper-port-divergent")]
        let port = EDITS
            .iter()
            .fold(port, |port, (from, to)| port.edit(from, to));
        port.build();
    }
}

/// One deliberate bug (mirrored in BUILD.bazel): it must make the crate's
/// tests fail.
#[cfg(feature = "vesper-port-divergent")]
const EDITS: &[(&str, &str)] = &[
    // The population count of each chunk's match mask is 64 bits wide, so
    // the scanner's machine code is no longer the embedded code.
    (
        "scan.emit(POPULATION_COUNT, mask, 0, DWORD_BITS)",
        "scan.emit(POPULATION_COUNT, mask, 0, QWORD_BITS)",
    ),
];
