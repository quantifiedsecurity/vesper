//! The pool lifecycle in Vesper (`vesper/src/pool_lifecycle.ves`), behind the same API.
use crate::port::pool_lifecycle as port;

pub use super::reference::{
    MAX_POLL_FAILURES, STATE_PARKED_CV, STATE_PARKED_DRIVER, STATE_RUNNING, WAKE_PARKER, WAKE_PIPE,
};

pub fn live_count(live: u64, open: u64) -> u64 {
    port::live_count(live, open)
}

pub fn reserve_allowed(live: u64, started: bool) -> bool {
    port::reserve_allowed(live, started)
}

pub fn finish_completes(before: u64, n: u64) -> bool {
    port::finish_completes(before, n)
}

pub fn close_completes(before: u64, open: u64, started: bool) -> bool {
    port::close_completes(before, open, started)
}

pub fn wake_action(state: u64) -> u64 {
    port::wake_action(state)
}

pub fn park_timeout_ms(io_in_flight: bool) -> u64 {
    port::park_timeout_ms(io_in_flight)
}

pub fn should_wake(
    done: bool,
    cancelled: bool,
    cancel_seen: bool,
    has_own: bool,
    has_stealable: bool,
) -> bool {
    port::should_wake(done, cancelled, cancel_seen, has_own, has_stealable)
}

pub fn poll_failures_exhausted(failures: u64) -> bool {
    port::poll_failures_exhausted(failures)
}

pub use super::reference::NO_TARGET;

pub fn notify_target(states: &[u8]) -> u64 {
    port::notify_target(states)
}
