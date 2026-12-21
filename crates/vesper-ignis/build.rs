//! Compile the Vesper build into a static library and
//! check the committed binding (see docs/maintenance/porting-a-crate.md).
//!
//! The Vesper source is one library split over the files of
//! `vesper/src/` in the order of [`SOURCES`], because `vesper fmt` formats
//! at most 8192 tokens per file and the harness compiles one file. They
//! are joined into `$OUT_DIR/ignis.ves` (BUILD.bazel does the same).

/// The fragments of the Vesper library, in order (mirrored in BUILD.bazel).
const SOURCES: &[&str] = &[
    "d3d12.ves",
    "graph.ves",
    "../scene-contract/src/lib.ves",
    "plan_order.ves",
    "plan_state.ves",
    "plan_passes.ves",
    "assemble_slots.ves",
    "assemble.ves",
    "lower.ves",
    "lifecycle.ves",
    "lifecycle_completion.ves",
    "recording.ves",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let mut source = String::new();
    for name in SOURCES {
        let path = format!("vesper/src/{name}");
        println!("cargo:rerun-if-changed={path}");
        source.push_str(&std::fs::read_to_string(&path).expect("read a Vesper fragment"));
    }
    let joined = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("ignis.ves");
    // Rewrite only on change, so the harness's rerun check stays quiet.
    if std::fs::read_to_string(&joined).ok().as_deref() != Some(source.as_str()) {
        std::fs::write(&joined, &source).expect("write the joined Vesper library");
    }
    vesper_port_harness::Port::new("ignis", &joined)
        .binding("port/binding.rs")
        .rust_types("crate::port::ffi")
        .build();
}
