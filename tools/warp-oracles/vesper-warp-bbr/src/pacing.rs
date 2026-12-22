//! Pure integer pacing and window arithmetic.
//!
//! Every function here is transcribed one-for-one in `lean/WarpBbr.lean`
//! (`pacingDelay`, `edtStep`, `targetCwnd`, `sendAllowed`), where the
//! monotonicity, clamp and send-guard statements are proved. The
//! differential test `tests/lean_model.rs` runs the Lean definitions on the
//! same inputs. The Lean proofs are about the Lean transcription, not a
//! machine-checked statement about this Rust code.

/// Nanoseconds per second.
pub const NANOS_PER_SEC: u64 = 1_000_000_000;

// The Vesper build (`vesper-port`): the same four functions, in
// `packages/vesper-warp-bbr/src/bbr.ves`.

/// Delay, in nanoseconds, that pacing `bytes` at `rate_bytes_per_sec`
/// takes: `ceil(bytes * 10^9 / rate)`, `u64::MAX` for a zero rate.
#[must_use]
pub fn pacing_delay_ns(bytes: u32, rate_bytes_per_sec: u64) -> u64 {
    crate::port::pacing_delay_ns(bytes, rate_bytes_per_sec)
}

/// One earliest-departure-time step: `(launch, next)` with
/// `launch = max(now, prev_next)` and `next = launch.saturating_add(delay)`.
#[must_use]
pub fn edt_step(prev_next_ns: u64, now_ns: u64, delay_ns: u64) -> (u64, u64) {
    crate::port::edt_step(prev_next_ns, now_ns, delay_ns)
}

/// The §35.5 congestion-window clamp to
/// `[4 * mss, max(inflight_hi, 4 * mss)]`.
#[must_use]
pub fn clamp_target_cwnd(cwnd: u64, mss: u32, inflight_hi: u64) -> u64 {
    crate::port::clamp_target_cwnd(cwnd, mss, inflight_hi)
}

/// The congestion-window send guard: `bytes_in_flight < cwnd`.
#[must_use]
pub fn send_allowed(bytes_in_flight: u64, cwnd: u64) -> bool {
    crate::port::send_allowed(bytes_in_flight, cwnd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacing_delay_is_ceiling_and_defined_at_zero() {
        assert_eq!(pacing_delay_ns(1500, 1_500_000_000), 1000);
        assert_eq!(pacing_delay_ns(1, 3), 333_333_334);
        assert_eq!(pacing_delay_ns(0, 7), 0);
        assert_eq!(pacing_delay_ns(1200, 0), u64::MAX);
        assert_eq!(
            pacing_delay_ns(u32::MAX, 1),
            u32::MAX as u64 * NANOS_PER_SEC
        );
        assert_eq!(pacing_delay_ns(1, u64::MAX), 1);
    }

    #[test]
    fn edt_step_saturates_and_never_regresses() {
        assert_eq!(edt_step(10, 5, 3), (10, 13));
        assert_eq!(edt_step(10, 50, 3), (50, 53));
        assert_eq!(edt_step(u64::MAX - 1, 0, 9), (u64::MAX - 1, u64::MAX));
        assert_eq!(edt_step(u64::MAX, u64::MAX, u64::MAX), (u64::MAX, u64::MAX));
    }

    #[test]
    fn clamp_bounds() {
        assert_eq!(clamp_target_cwnd(0, 1200, u64::MAX), 4800);
        assert_eq!(clamp_target_cwnd(10_000, 1200, u64::MAX), 10_000);
        assert_eq!(clamp_target_cwnd(10_000, 1200, 6000), 6000);
        // inflight_hi below the floor: the floor wins.
        assert_eq!(clamp_target_cwnd(10_000, 1200, 100), 4800);
        assert_eq!(clamp_target_cwnd(u64::MAX, u32::MAX, u64::MAX), u64::MAX);
    }

    #[test]
    fn guard() {
        assert!(send_allowed(0, 1));
        assert!(!send_allowed(1, 1));
        assert!(!send_allowed(0, 0));
    }
}
