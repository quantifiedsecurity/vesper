//! Compile the Vesper port (`vesper/`) into a static library and check the
//! committed binding (see docs/maintenance/porting-a-crate.md).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(vesper_simd_export_runtime)");
    println!("cargo:rustc-cfg=vesper_simd_export_runtime");
    let port = vesper_port_harness::Port::new("simd", "vesper").binding("port/binding.rs");
    #[cfg(feature = "vesper-port-divergent")]
    let port = EDITS
        .iter()
        .fold(port, |port, (from, to)| port.edit(from, to));
    port.build();
}

/// One deliberate bug (mirrored in BUILD.bazel): it must make the crate's
/// tests fail.
#[cfg(feature = "vesper-port-divergent")]
const EDITS: &[(&str, &str)] = &[
    // Add the raw match bitmask instead of its population count, so chunk
    // match totals diverge on every test input with a match past lane 0.
    ("scan.add_matches(matches);", "scan.add_matches(mask);"),
];
