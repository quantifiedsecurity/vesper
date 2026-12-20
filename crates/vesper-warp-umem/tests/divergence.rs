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

/// The ring edit (a reservation may take one slot too many).
#[test]
fn divergent_rings_are_detected() {
    expect(
        "VESPER_UMEM_DIVERGENT_RINGS_TEST",
        &[
            "indices_wrap_modulo_two_to_the_32",
            "producer_cache_refreshes_only_when_short",
            "reserve_is_all_or_nothing_and_peek_is_partial",
        ],
        &[],
    );
}

/// The software NIC edit (loopback no longer delivers) and the driver edit (a
/// zero-length receive descriptor is accepted).
#[test]
fn divergent_soft_nic_and_driver_are_detected() {
    expect(
        "VESPER_UMEM_DIVERGENT_SOFT_NIC_TEST",
        &[
            "loopback_delivers_transmitted_bytes_back_to_rx",
            "full_tx_ring_backpressure_returns_the_frame",
            "malformed_rx_descriptors_are_rejected_without_losing_frames",
            "scripted_lifecycle_harvest_turn_around_submit_complete_retire",
            "randomized_runs_exercise_every_path",
        ],
        &[],
    );
}

/// The ring edit also breaks the steady-state loop's allocation-free claim.
#[test]
fn divergent_zero_alloc_is_detected() {
    expect(
        "VESPER_UMEM_DIVERGENT_ZERO_ALLOC_TEST",
        &["steady_state_loop_is_allocation_free"],
        &[],
    );
}
