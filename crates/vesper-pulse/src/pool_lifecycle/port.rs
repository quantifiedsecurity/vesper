//! The pool lifecycle in Vesper (`vesper/src/pool_lifecycle.ves`), behind the same API.
use crate::port::pool_lifecycle as port;

pub use super::reference::{
    MAX_POLL_FAILURES, STATE_PARKED_CV, STATE_PARKED_DRIVER, STATE_RUNNING, WAKE_PARKER, WAKE_PIPE,
};

#[cfg_attr(not(test), allow(dead_code))]
pub fn live_count(live: u64, open: u64) -> u64 {
    port::live_count(live, open)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn reserve_allowed(live: u64, started: bool) -> bool {
    port::reserve_allowed(live, started)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn finish_completes(before: u64, n: u64) -> bool {
    port::finish_completes(before, n)
}

#[cfg_attr(not(test), allow(dead_code))]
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

use std::sync::atomic::Ordering::SeqCst;

/// The pool's shared run state as a Vesper handle of atomic cells: the
/// transitions that must be one atomic step run in Vesper, and plain reads
/// and writes go straight to the cells.
pub struct PoolFlags(port::PoolFlags);

impl Default for PoolFlags {
    fn default() -> Self {
        Self::new()
    }
}

impl PoolFlags {
    pub fn new() -> Self {
        Self(port::flags_new())
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn live_count(&self) -> u64 {
        port::flags_live_count(&self.0)
    }
    pub fn set_open(&self) {
        port::flags_set_open(&self.0);
    }
    pub fn clear_open(&self) {
        port::flags_clear_open(&self.0);
    }
    pub fn reserve(&self) -> bool {
        port::flags_reserve(&self.0)
    }
    pub fn finish(&self, n: u64) -> bool {
        port::flags_finish(&self.0, n)
    }
    pub fn close_open(&self) -> bool {
        port::flags_close_open(&self.0)
    }
    pub fn begin(&self) {
        port::flags_begin(&self.0);
    }
    pub fn reset(&self) {
        port::flags_reset(&self.0);
    }
    pub fn done(&self) -> bool {
        self.0.as_ref().done().load(SeqCst)
    }
    pub fn set_done(&self) {
        self.0.as_ref().done().store(true, SeqCst);
    }
    pub fn cancelled(&self) -> bool {
        self.0.as_ref().cancelled().load(SeqCst)
    }
    pub fn set_cancelled(&self) {
        self.0.as_ref().cancelled().store(true, SeqCst);
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn started(&self) -> bool {
        self.0.as_ref().started().load(SeqCst)
    }
    pub fn parked(&self) -> u64 {
        self.0.as_ref().parked().load(SeqCst)
    }
    pub fn parked_add(&self) {
        self.0.as_ref().parked().fetch_add(1, SeqCst);
    }
    pub fn parked_sub(&self) {
        self.0.as_ref().parked().fetch_sub(1, SeqCst);
    }
}
