//! Compile the five Vesper libraries of the port (the Loom packages
//! packages/vesper-prism-*) into static libraries and check their committed
//! bindings (see
//! tools/warp-oracles/port-harness/src/lib.rs).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for (library, types) in LIBRARIES {
        vesper_port_harness::Port::new(
            library,
            format!("../../../packages/vesper-prism-{library}"),
        )
        .binding(format!("port/{library}.rs"))
        .rust_types(types)
        .build();
    }
}

/// Each library and the Rust module that holds its boundary types.
const LIBRARIES: [(&str, &str); 5] = [
    ("decoder", "crate::forward::decoder::abi"),
    ("response", "crate::forward::response::abi"),
    ("target", "crate::forward::target::abi"),
    ("router", "crate::forward::router::abi"),
    ("connection", "crate::forward::connection::abi"),
];
