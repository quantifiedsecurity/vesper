//! Compile the Loom packages in vesper/ (the span stream writer and
//! codecs) and vesper/ipc (Arrow IPC streams) into static libraries and
//! check the committed bindings (see docs/maintenance/porting-a-crate.md).
//! Under Bazel the objects are prebuilt (VESPER_PORT_OBJECT_<LIBRARY>).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let port = vesper_port_harness::Port::new("beacon_arrow", "vesper").binding("port/binding.rs");
    #[cfg(feature = "vesper-port-divergent")]
    let port = EDITS
        .iter()
        .fold(port, |port, (from, to)| port.edit(from, to));
    port.build();
    // The IPC stream writer and reader: a library of its own, from the
    // package in vesper/ipc.
    vesper_port_harness::Port::new("beacon_ipc", "vesper/ipc")
        .binding("port/ipc_binding.rs")
        .build();
}

/// The divergence check (mirrored in BUILD.bazel and asserted by
/// aspect crate beacon-arrow test-port).
#[cfg(feature = "vesper-port-divergent")]
const EDITS: &[(&str, &str)] = &[
    // spans.ves: every u64 column is shifted up by one row.
    (
        "word(in wide, wrapping_add(base, i))",
        "word(in wide, wrapping_add(base, wrapping_add(i, 1)))",
    ),
];
