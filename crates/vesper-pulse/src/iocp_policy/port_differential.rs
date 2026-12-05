//! Differential and ABBA tests for the Vesper IOCP policy port against the
//! Rust reference.

use super::{port, reference};
use std::hint::black_box;
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

const ERROR_CODES: [u64; 6] = [0, 5, 38, 87, 109, 995];
const BYTE_COUNTS: [u64; 4] = [0, 1, 4096, u32::MAX as u64];
const OFFLOAD_COUNTS: [u64; 5] = [0, 1, 2, 16, 64];
const IN_FLIGHT_COUNTS: [u64; 4] = [0, 1, 2, 64];
const AFD_HANDLE_COUNTS: [u64; 3] = [0, 1, 2];
const AFD_EVENT_MASKS: [u64; 6] = [0, 0x0001, 0x0004, 0x0020, 0x0021, 0x0118];
const SUBMIT_COUNTS: [u64; 4] = [0, 1, 64, 65];
const BUFFER_LENS: [u64; 4] = [0, 4096, u32::MAX as u64, (u32::MAX as u64) + 1];
const NEXT_IDS: [u64; 3] = [1, 42, u64::MAX];

const BENCH_ROUNDS: u64 = 1_000;
const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 8;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;

#[test]
fn port_matches_the_rust_iocp_policy() {
    for is_read in [false, true] {
        for ok in [false, true] {
            for &bytes in &BYTE_COUNTS {
                for &code in &ERROR_CODES {
                    assert_eq!(
                        port::iocp_result(is_read, ok, bytes, code),
                        reference::iocp_result(is_read, ok, bytes, code),
                        "iocp_result({is_read}, {ok}, {bytes}, {code})"
                    );
                }
            }
        }
    }

    for any_idle in [false, true] {
        for &len in &OFFLOAD_COUNTS {
            for &limit in &OFFLOAD_COUNTS {
                assert_eq!(
                    port::iocp_can_offload(any_idle, len, limit),
                    reference::iocp_can_offload(any_idle, len, limit),
                    "iocp_can_offload({any_idle}, {len}, {limit})"
                );
            }
        }
    }

    for wait in [false, true] {
        for retrying in [false, true] {
            assert_eq!(
                port::iocp_poll_timeout_ms(wait, retrying),
                reference::iocp_poll_timeout_ms(wait, retrying),
                "iocp_poll_timeout_ms({wait}, {retrying})"
            );
        }
    }

    for known_found in [false, true] {
        for known_same_port in [false, true] {
            for &known_in_flight in &IN_FLIGHT_COUNTS {
                for create_ok in [false, true] {
                    for create_err_invalid_param in [false, true] {
                        for can_rebind in [false, true] {
                            assert_eq!(
                                port::iocp_binding_step(
                                    known_found,
                                    known_same_port,
                                    known_in_flight,
                                    create_ok,
                                    create_err_invalid_param,
                                    can_rebind,
                                ),
                                reference::iocp_binding_step(
                                    known_found,
                                    known_same_port,
                                    known_in_flight,
                                    create_ok,
                                    create_err_invalid_param,
                                    can_rebind,
                                ),
                                "iocp_binding_step({known_found}, {known_same_port}, {known_in_flight}, {create_ok}, {create_err_invalid_param}, {can_rebind})"
                            );
                        }
                    }
                }
            }
        }
    }

    for is_read in [false, true] {
        assert_eq!(
            port::iocp_afd_interest(is_read),
            reference::iocp_afd_interest(is_read),
            "iocp_afd_interest({is_read})"
        );
    }

    for status_negative in [false, true] {
        for status_cancelled in [false, true] {
            for &num_handles in &AFD_HANDLE_COUNTS {
                for &events in &AFD_EVENT_MASKS {
                    assert_eq!(
                        port::iocp_socket_poll_action(
                            status_negative,
                            status_cancelled,
                            num_handles,
                            events,
                        ),
                        reference::iocp_socket_poll_action(
                            status_negative,
                            status_cancelled,
                            num_handles,
                            events,
                        ),
                        "iocp_socket_poll_action({status_negative}, {status_cancelled}, {num_handles}, {events})"
                    );
                }
            }
        }
    }

    for cancelling in [false, true] {
        assert_eq!(
            port::iocp_socket_would_block_action(cancelling),
            reference::iocp_socket_would_block_action(cancelling),
            "iocp_socket_would_block_action({cancelling})"
        );
    }

    for &entries_len in &SUBMIT_COUNTS {
        for &capacity in &SUBMIT_COUNTS {
            for &buffer_len in &BUFFER_LENS {
                for &next_id in &NEXT_IDS {
                    assert_eq!(
                        port::iocp_submit_precheck(entries_len, capacity, buffer_len, next_id),
                        reference::iocp_submit_precheck(entries_len, capacity, buffer_len, next_id),
                        "iocp_submit_precheck({entries_len}, {capacity}, {buffer_len}, {next_id})"
                    );
                }
            }
        }
    }

    for sync in [false, true] {
        for is_disk in [false, true] {
            for can_offload in [false, true] {
                assert_eq!(
                    port::iocp_submit_handle_route(sync, is_disk, can_offload),
                    reference::iocp_submit_handle_route(sync, is_disk, can_offload),
                    "iocp_submit_handle_route({sync}, {is_disk}, {can_offload})"
                );
            }
        }
    }

    for ok in [false, true] {
        for err_not_found in [false, true] {
            assert_eq!(
                port::iocp_cancel_io_ex_result(ok, err_not_found),
                reference::iocp_cancel_io_ex_result(ok, err_not_found),
                "iocp_cancel_io_ex_result({ok}, {err_not_found})"
            );
        }
        for &code in &[0u64, 5, 997] {
            assert_eq!(
                port::iocp_start_is_pending(ok, code),
                reference::iocp_start_is_pending(ok, code),
                "iocp_start_is_pending({ok}, {code})"
            );
        }
        for is_read in [false, true] {
            for &bytes in &BYTE_COUNTS {
                for &buf_len in &BYTE_COUNTS {
                    assert_eq!(
                        port::iocp_finish_action(ok, is_read, bytes, buf_len),
                        reference::iocp_finish_action(ok, is_read, bytes, buf_len),
                        "iocp_finish_action({ok}, {is_read}, {bytes}, {buf_len})"
                    );
                }
            }
        }
    }
}

struct Arm<F: FnMut() -> u64>(F);

impl<F: FnMut() -> u64> BenchCase for Arm<F> {
    type Input = ();
    type Output = u64;
    type Error = ();
    fn setup(&mut self, _: Invocation) -> Result<(), ()> {
        Ok(())
    }
    fn run(&mut self, (): ()) -> Result<u64, ()> {
        Ok((self.0)())
    }
}

fn rust_cycle() -> u64 {
    let mut acc = 0u64;
    for i in 0..BENCH_ROUNDS {
        let r = reference::iocp_result(i & 1 == 0, i & 2 == 0, i, ERROR_CODES[(i % 6) as usize]);
        acc ^= (r.is_ok as u64) ^ r.value;
        acc ^= reference::iocp_can_offload(i & 4 != 0, i % 16, 8) as u64;
        acc ^= reference::iocp_poll_timeout_ms(i & 8 != 0, i & 16 != 0);
        acc ^= reference::iocp_binding_step(
            i & 1 != 0,
            i & 2 != 0,
            i % 4,
            i & 4 != 0,
            i & 8 != 0,
            i & 16 != 0,
        );
        acc ^= reference::iocp_afd_interest(i & 1 == 0);
        acc ^= reference::iocp_socket_poll_action(
            i & 2 != 0,
            i & 4 != 0,
            i % 3,
            AFD_EVENT_MASKS[(i % 6) as usize],
        );
        acc ^= reference::iocp_socket_would_block_action(i & 8 != 0);
        acc ^= reference::iocp_submit_precheck(
            i % 4,
            2,
            BUFFER_LENS[(i % 4) as usize],
            NEXT_IDS[(i % 3) as usize],
        );
        acc ^= reference::iocp_submit_handle_route(i & 1 != 0, i & 2 != 0, i & 4 != 0);
        acc ^= reference::iocp_cancel_io_ex_result(i & 1 != 0, i & 2 != 0);
        acc ^=
            reference::iocp_start_is_pending(i & 1 != 0, if i & 2 != 0 { 997 } else { 5 }) as u64;
        acc ^= reference::iocp_finish_action(i & 1 != 0, i & 2 != 0, i % 8, 4);
    }
    acc
}

fn port_cycle() -> u64 {
    let mut acc = 0u64;
    for i in 0..BENCH_ROUNDS {
        let r = port::iocp_result(i & 1 == 0, i & 2 == 0, i, ERROR_CODES[(i % 6) as usize]);
        acc ^= (r.is_ok as u64) ^ r.value;
        acc ^= port::iocp_can_offload(i & 4 != 0, i % 16, 8) as u64;
        acc ^= port::iocp_poll_timeout_ms(i & 8 != 0, i & 16 != 0);
        acc ^= port::iocp_binding_step(
            i & 1 != 0,
            i & 2 != 0,
            i % 4,
            i & 4 != 0,
            i & 8 != 0,
            i & 16 != 0,
        );
        acc ^= port::iocp_afd_interest(i & 1 == 0);
        acc ^= port::iocp_socket_poll_action(
            i & 2 != 0,
            i & 4 != 0,
            i % 3,
            AFD_EVENT_MASKS[(i % 6) as usize],
        );
        acc ^= port::iocp_socket_would_block_action(i & 8 != 0);
        acc ^= port::iocp_submit_precheck(
            i % 4,
            2,
            BUFFER_LENS[(i % 4) as usize],
            NEXT_IDS[(i % 3) as usize],
        );
        acc ^= port::iocp_submit_handle_route(i & 1 != 0, i & 2 != 0, i & 4 != 0);
        acc ^= port::iocp_cancel_io_ex_result(i & 1 != 0, i & 2 != 0);
        acc ^= port::iocp_start_is_pending(i & 1 != 0, if i & 2 != 0 { 997 } else { 5 }) as u64;
        acc ^= port::iocp_finish_action(i & 1 != 0, i & 2 != 0, i % 8, 4);
    }
    acc
}

#[ignore = "benchmark; run in release with --ignored --nocapture"]
#[test]
fn abba_iocp_policy() {
    assert_eq!(rust_cycle(), port_cycle());
    let run = RunConfig {
        epochs: BENCH_EPOCHS,
        warmup_epochs: BENCH_WARMUP_EPOCHS,
        operations_per_window: BENCH_OPERATIONS_PER_WINDOW,
        max_total_calls: BENCH_MAX_TOTAL_CALLS,
        max_elapsed_nanos: BENCH_MAX_ELAPSED_NANOS,
        layout_seed: 1,
    };
    let report = run_abba(
        run,
        &mut Arm(|| black_box(rust_cycle())),
        &mut Arm(|| black_box(port_cycle())),
    )
    .expect("ABBA run");
    let pairs = report.pairs();
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "iocp_policy: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}

#[test]
fn port_matches_the_rust_iocp_cancel_and_poll_policy() {
    for state in [0u64, 1, 2, 3, 4, u64::MAX] {
        assert_eq!(
            port::iocp_cancel_state_action(state),
            reference::iocp_cancel_state_action(state),
            "iocp_cancel_state_action({state})"
        );
    }
    for current_is_request in [false, true] {
        assert_eq!(
            port::iocp_cancel_offload_action(current_is_request),
            reference::iocp_cancel_offload_action(current_is_request),
            "iocp_cancel_offload_action({current_is_request})"
        );
    }
    for had_error in [false, true] {
        for completed_empty in [false, true] {
            for wait in [false, true] {
                assert_eq!(
                    port::iocp_poll_after_batch(had_error, completed_empty, wait),
                    reference::iocp_poll_after_batch(had_error, completed_empty, wait),
                    "iocp_poll_after_batch({had_error}, {completed_empty}, {wait})"
                );
            }
        }
    }
}
