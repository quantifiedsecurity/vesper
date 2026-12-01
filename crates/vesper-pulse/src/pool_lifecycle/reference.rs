//! The pool lifecycle and wake decisions in Rust.

/// A worker running fibers.
pub const STATE_RUNNING: u64 = 0;
/// A worker asleep on the parker.
pub const STATE_PARKED_CV: u64 = 1;
/// A worker asleep waiting on its driver's wake pipe.
pub const STATE_PARKED_DRIVER: u64 = 2;

/// Waking does nothing.
pub const WAKE_NOTHING: u64 = 0;
/// Wake every sleeper on the parker.
pub const WAKE_PARKER: u64 = 1;
/// Write the worker's wake pipe, once per arm.
pub const WAKE_PIPE: u64 = 2;

/// Parker timeout with in-flight I/O and no driver wake-up.
pub const PARK_TIMEOUT_IO_MS: u64 = 1;
/// Parker timeout with nothing in flight (a safety net).
pub const PARK_TIMEOUT_IDLE_MS: u64 = 50;

/// A worker gives up after this many consecutive failed polls.
pub const MAX_POLL_FAILURES: u64 = 3;

pub fn live_count(live: u64, open: u64) -> u64 {
    live & !open
}

pub fn reserve_allowed(live: u64, started: bool) -> bool {
    !(live == 0 && started)
}

pub fn finish_completes(before: u64, n: u64) -> bool {
    n > 0 && before == n
}

pub fn close_completes(before: u64, open: u64, started: bool) -> bool {
    before == open && started
}

pub fn wake_action(state: u64) -> u64 {
    match state {
        STATE_PARKED_CV => WAKE_PARKER,
        STATE_PARKED_DRIVER => WAKE_PIPE,
        _ => WAKE_NOTHING,
    }
}

pub fn park_timeout_ms(io_in_flight: bool) -> u64 {
    if io_in_flight {
        PARK_TIMEOUT_IO_MS
    } else {
        PARK_TIMEOUT_IDLE_MS
    }
}

pub fn should_wake(
    done: bool,
    cancelled: bool,
    cancel_seen: bool,
    has_own: bool,
    has_stealable: bool,
) -> bool {
    done || (cancelled && !cancel_seen) || has_own || has_stealable
}

pub fn poll_failures_exhausted(failures: u64) -> bool {
    failures >= MAX_POLL_FAILURES
}

/// `notify_target` found no parked worker.
pub const NO_TARGET: u64 = u64::MAX;

pub fn notify_target(states: &[u8]) -> u64 {
    let first = |want: u64| states.iter().position(|&s| u64::from(s) == want);
    first(STATE_PARKED_CV)
        .or_else(|| first(STATE_PARKED_DRIVER))
        .map_or(NO_TARGET, |i| i as u64)
}
