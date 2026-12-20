//! Compile the Vesper port into a static library and
//! check the committed binding (see docs/maintenance/porting-a-crate.md).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let port = vesper_port_harness::Port::new("bbr", "../../packages/vesper-warp-bbr")
        .binding("port/binding.rs")
        .rust_types("crate::port_types");
    #[cfg(feature = "vesper-port-divergent")]
    let port = DIVERGENT_EDITS
        .iter()
        .fold(port, |port, (from, to)| port.edit(from, to));
    port.build();
}

/// The divergence check: one deliberate change per ported module (mirrored
/// in BUILD.bazel). The port harness and
/// `//crates/vesper-warp-bbr:port_divergence_detected` assert that the
/// named test of each module fails and that an untouched one passes.
#[cfg(feature = "vesper-port-divergent")]
const DIVERGENT_EDITS: &[(&str, &str)] = &[
    // pacing: `pacing::tests::pacing_delay_is_ceiling_and_defined_at_zero`.
    ("        q +% 1", "        q +% 2"),
    // filter: `filter::tests::cycle_max_keeps_two_cycles`.
    ("    f.current = 0;", "    f.current = 1;"),
    // bbr: `bbr::tests::persistent_congestion_collapses_cwnd_then_floors_at_min_pipe`.
    (
        "sat_add(b.inflight, b.smss)",
        "sat_add(b.inflight, wrapping_add(b.smss, 1))",
    ),
];
