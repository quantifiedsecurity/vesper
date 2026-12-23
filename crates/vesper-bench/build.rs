//! Link the Vesper library in port/runner/ (over packages/vesper-bench) and
//! set cfg(vesper_port); see "Crates the compiler links" in
//! docs/maintenance/porting-a-crate.md.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let port = vesper_port_harness::Port::new("bench", "port/runner")
        .binding("port/binding.rs")
        .rust_types("crate::port");
    // The divergent build applies the edit of one module, picked by
    // VESPER_BENCH_DIVERGE (`aspect crate bench check` runs each).
    #[cfg(feature = "vesper-port-divergent")]
    let port = {
        println!("cargo:rerun-if-env-changed=VESPER_BENCH_DIVERGE");
        let module = std::env::var("VESPER_BENCH_DIVERGE")
            .expect("vesper-port-divergent needs VESPER_BENCH_DIVERGE=<module>");
        let (_, from, to) = EDITS
            .iter()
            .find(|(name, _, _)| *name == module)
            .unwrap_or_else(|| panic!("no divergent edit for module {module}"));
        port.edit(from, to)
    };
    port.build();
}

/// The divergence checks, one deliberate edit per fold the tests observe
/// (`aspect crate bench check` asserts which tests fail under each).
#[cfg(feature = "vesper-port-divergent")]
const EDITS: &[(&str, &str, &str)] = &[
    // The median interval's binomial tail is 2.5%, not 5%.
    (
        "statistics",
        "w_mul_small(tail, ALPHA_TAIL_DENOMINATOR)",
        "w_mul_small(tail, 100)",
    ),
    // An epoch's sample counts three windows of operations.
    (
        "execution",
        "do_paired_sample_new(a, b, cmul(operations, WINDOWS_PER_ARM))",
        "do_paired_sample_new(a, b, cmul(operations, 3))",
    ),
];
