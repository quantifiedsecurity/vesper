//! With the `vesper-port` feature, link the Vesper port in vesper/ and set
//! cfg(vesper_port); see "Crates the compiler links" in
//! docs/maintenance/porting-a-crate.md. Without it (the default: the port is
//! above the 1.5x flip bar) and in the seed package (seed/, no build script)
//! the crate builds the Rust code.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The harness sets the cfg under `vesper-port`; declare it either way.
    println!("cargo:rustc-check-cfg=cfg({})", vesper_port_harness::CFG);
    #[cfg(feature = "vesper-port")]
    port();
}

#[cfg(feature = "vesper-port")]
fn port() {
    let port = vesper_port_harness::Port::new("semver", "vesper").binding("port/binding.rs");
    // One divergent edit per ported module (check.ves, version.ves), the same
    // edits as `:semver_vesper_divergent` in BUILD.bazel; `aspect crate
    // semver test-port` asserts that the tests catch each one.
    #[cfg(feature = "vesper-port-divergent")]
    let port = port
        .edit(
            "fn_result_mode(in w, b) > fn_result_mode(in w, a)",
            "fn_result_mode(in w, b) < fn_result_mode(in w, a)",
        )
        .edit(
            "cmp_precedence(in new, after, in old, before) != 1",
            "cmp_precedence(in new, after, in old, before) == -1",
        );
    port.build();
}
