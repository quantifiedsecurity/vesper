//! The divergence check: a Vesper build with one deliberate bug per
//! module (`DIVERGENT_EDITS` in build.rs, `edits` in BUILD.bazel) must fail
//! exactly the tests that cover each module. Bazel passes the divergent test
//! binaries (`:port_divergence_detected`). Without the
//! variables these tests have nothing to run and pass.
use std::process::Command;

/// Run a divergent test binary and check which tests failed and passed.
fn expect(variable: &str, failing: &[&str], passing: &[&str]) {
    let Some(binary) = std::env::var_os(variable) else {
        return;
    };
    let output = Command::new(&binary)
        .arg("--test-threads=1")
        .output()
        .expect("run the divergent port tests");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !output.status.success(),
        "the divergent port passed:\n{stdout}"
    );
    for test in failing {
        assert!(
            stdout.contains(&format!("test {test} ... FAILED")),
            "the divergent port did not fail {test}:\n{stdout}"
        );
    }
    for test in passing {
        assert!(
            stdout.contains(&format!("test {test} ... ok")),
            "the unchanged code must still agree on {test}:\n{stdout}"
        );
    }
}

/// Per module: the variable naming the divergent test binary, the tests the
/// edit must fail and the tests that must keep passing. `UNIT` is the
/// library's unit tests, which cover the virtqueue, hotset, packed ring and
/// seccomp edits through the port reference tests.
const CASES: &[(&str, &[&str], &[&str])] = &[
    (
        "VESPER_AETHER_DIVERGENT_SLOT_PLAN_TEST",
        &[
            "accepts_adjacent_aligned_slots",
            "overlap_check_matches_pairwise_definition",
        ],
        &["rejects_each_malformed_region"],
    ),
    (
        "VESPER_AETHER_DIVERGENT_SLOT_PLAN_PORT_TEST",
        &["verify_matches_the_rust_verifier"],
        &[],
    ),
    (
        "VESPER_AETHER_DIVERGENT_PVH_PORT_TEST",
        &["truncations_and_bit_flips_match"],
        &[],
    ),
    (
        "VESPER_AETHER_DIVERGENT_HOTSET_TEST",
        &["encoded_form_is_validated"],
        &["runs_coalesce_and_split_at_the_batch_size"],
    ),
    (
        "VESPER_AETHER_DIVERGENT_SECCOMP_TEST",
        &["malformed_programs_are_rejected"],
        &["compiled_profile_allows_exactly_the_allowlist"],
    ),
    (
        "VESPER_AETHER_DIVERGENT_GUEST_MEM_PORT_TEST",
        &["layout_and_locate_match_rust"],
        &["out_of_bounds_and_overflow_match_rust"],
    ),
    (
        "VESPER_AETHER_DIVERGENT_BLOCK_PORT_TEST",
        &["discard_and_write_zeroes_match_rust"],
        &["span_and_config_match_rust"],
    ),
    (
        "VESPER_AETHER_DIVERGENT_NET_PORT_TEST",
        &["tx_and_ctrl_match_rust"],
        &["config_space_matches_rust"],
    ),
    (
        "VESPER_AETHER_DIVERGENT_VSOCK_PORT_TEST",
        &["credit_saturates_on_shrunken_alloc"],
        &["header_codec_matches_rust"],
    ),
    (
        "VESPER_AETHER_DIVERGENT_VMGENID_PORT_TEST",
        &["address_validation_matches_rust"],
        &["encode_matches_rust"],
    ),
    (
        "VESPER_AETHER_DIVERGENT_MMIO_PORT_TEST",
        &["feature_negotiation_matches_rust"],
        &["status_errors_and_reset_match_rust"],
    ),
    (
        "VESPER_AETHER_DIVERGENT_FORK_WIRE_PORT_TEST",
        &["decode_length_matches_rust"],
        &["encode_roundtrip_matches_rust"],
    ),
    (
        "VESPER_AETHER_DIVERGENT_UNIT_TEST",
        &[
            "port_reference_tests::hotset::decode_matches_on_valid_and_mutated_encodings",
            "port_reference_tests::packed::capture_matches_the_rust_capture",
            "devices::queue::reference::differential::capture_matches_the_rust_capture",
            "port_reference_tests::seccomp::validate_and_evaluate_match_rust",
        ],
        &[
            "port_reference_tests::hotset::runs_match",
            "devices::queue::reference::abba::both_builds_compute_the_same_workload",
            "port_reference_tests::seccomp::compile_matches_rust",
        ],
    ),
];

#[test]
fn every_divergent_edit_is_detected() {
    for (variable, failing, passing) in CASES {
        expect(variable, failing, passing);
    }
}
