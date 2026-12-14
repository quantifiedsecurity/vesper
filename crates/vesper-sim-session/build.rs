//! Compile the Vesper port in port/ into a static library and check the
//! committed binding (see docs/maintenance/porting-a-crate.md). Every build
//! links it: the link, net and QUIC wire models are Vesper-only, and
//! `vesper-port` switches the other ported modules to it.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    {
        let port = vesper_port_harness::Port::new("sim", "port")
            .binding("port/binding.rs")
            .rust_types("crate::port");
        // The divergent build applies the edit of one module, picked by
        // VESPER_SIM_DIVERGE (port/test-port.sh runs each).
        #[cfg(feature = "vesper-port-divergent")]
        let port = {
            println!("cargo:rerun-if-env-changed=VESPER_SIM_DIVERGE");
            let module = std::env::var("VESPER_SIM_DIVERGE")
                .expect("vesper-port-divergent needs VESPER_SIM_DIVERGE=<module>");
            let (_, from, to) = DIVERGENT_EDITS
                .iter()
                .find(|(name, _, _)| *name == module)
                .unwrap_or_else(|| panic!("no divergent edit for module {module}"));
            port.edit(from, to)
        };
        port.build();
    }
    // Sessions run on `vesper sim-host` (packages/vesper-cli/src/sim_host.ves).
    // A Cargo build records the compiler the ports were built with, the
    // last place the host is searched for (VESPER_COMPILER and PATH come
    // first); Bazel passes a prebuilt object and puts `vesper` on the
    // tests' PATH instead. A check-only build has no compiler to record.
    if std::env::var_os(vesper_port_harness::OBJECT_ENV).is_none()
        && let Ok(compiler) = vesper_port_harness::compiler()
    {
        println!(
            "cargo:rustc-env=VESPER_SIM_BUILT_COMPILER={}",
            compiler.display()
        );
    }
}

/// One deliberate bug per ported module, `(module, from, to)` (asserted by
/// port/test-port.sh). Each must make its tests fail.
#[cfg(feature = "vesper-port-divergent")]
const DIVERGENT_EDITS: &[(&str, &str, &str)] = &[
    // link: a datagram that finds one free buffer slot is tail-dropped.
    (
        "link",
        "    if link_state_queued_at(in l, at_ns) >= p.buffer_packets {",
        "    if wrapping_add(link_state_queued_at(in l, at_ns), 1) >= p.buffer_packets {",
    ),
    // wal: UTF-8 surrogates (ED A0..BF) are accepted.
    (
        "wal",
        "        } else if b0 == 237 {\n            (128, 159)",
        "        } else if b0 == 237 {\n            (128, 191)",
    ),
    // net: an endpoint's inbox takes one message past its bound.
    (
        "net",
        "    if wrapping_add(reserved, at(in n.queued, e)) >= n.max_inbox {",
        "    if wrapping_add(reserved, at(in n.queued, e)) > n.max_inbox {",
    ),
    // log: a torn tail may cover the whole next frame (caught by the
    // `wal_ops` transcript; no unit test tears a whole frame).
    (
        "log",
        "        torn_bytes = min(torn, wrapping_sub(frame_len, 1));",
        "        torn_bytes = min(torn, frame_len);",
    ),
    // quic: a short header without the fixed bit is accepted.
    (
        "quic",
        "    if (first & FIXED_BIT) == 0 {",
        "    if (first & FIXED_BIT) == 1 {",
    ),
    // process: restart reuses the old epoch instead of advancing it.
    (
        "process",
        "    let next_epoch = wrapping_add(epoch_at(in t.epochs, p), 1);",
        "    let next_epoch = epoch_at(in t.epochs, p);",
    ),
    // failure: never returns an injected failure code.
    (
        "failure",
        "            return (occ, true, word_at(in t.rules, wrapping_add(r_off, 3)));",
        "            return (occ, false, 0);",
    ),
    // validate: accepts out-of-order/non-alternating crash timelines.
    (
        "validate",
        "        if (has_last && last == at) || crash != expect_crash {\n            return (false, 0);\n        }",
        "        if false {\n            return (false, 0);\n        }",
    ),
    // warp_bounds: refuses every ingress datagram at the admit budget check.
    (
        "warp_bounds",
        "    wrapping_add(in_flight, egress_in_flight) < max_in_flight",
        "    false",
    ),
    // json: object members keep their input order instead of key order.
    ("json", "        if c == KEY_LESS {", "        if true {"),
];
