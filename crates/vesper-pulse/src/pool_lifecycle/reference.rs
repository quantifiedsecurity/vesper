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

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

/// The bit of `live` that holds a long-lived pool open while it has no fiber.
pub const LIVE_OPEN: u64 = 1 << (u64::BITS - 1);

/// The pool's shared run state in Rust atomics: one word of live fibers plus
/// the open bit (so reserving the first slot and closing the pool are ordered
/// by the same compare-and-swap), and the run's flags.
pub struct PoolFlags {
    live: AtomicU64,
    started: AtomicBool,
    done: AtomicBool,
    cancelled: AtomicBool,
    parked: AtomicU64,
}

impl Default for PoolFlags {
    fn default() -> Self {
        Self::new()
    }
}

impl PoolFlags {
    pub fn new() -> Self {
        Self {
            live: AtomicU64::new(0),
            started: AtomicBool::new(false),
            done: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            parked: AtomicU64::new(0),
        }
    }
    /// Live fibers, without the open bit.
    pub fn live_count(&self) -> u64 {
        live_count(self.live.load(SeqCst), LIVE_OPEN)
    }
    pub fn set_open(&self) {
        self.live.fetch_or(LIVE_OPEN, SeqCst);
    }
    /// Stop holding the pool open, without ending the run.
    pub fn clear_open(&self) {
        self.live.fetch_and(!LIVE_OPEN, SeqCst);
    }
    /// Reserve a live slot; false once a started pool that is not held open
    /// has drained.
    pub fn reserve(&self) -> bool {
        let mut n = self.live.load(SeqCst);
        loop {
            if !reserve_allowed(n, self.started.load(SeqCst)) {
                return false;
            }
            match self
                .live
                .compare_exchange(n, n.wrapping_add(1), SeqCst, SeqCst)
            {
                Ok(_) => return true,
                Err(now) => n = now,
            }
        }
    }
    /// Retire `n` fibers. True when that ended the run: `done` is set and the
    /// caller wakes everyone.
    pub fn finish(&self, n: u64) -> bool {
        if n > 0 && finish_completes(self.live.fetch_sub(n, SeqCst), n) {
            self.done.store(true, SeqCst);
            return true;
        }
        false
    }
    /// Close a long-lived pool; true when that ended the run now.
    pub fn close_open(&self) -> bool {
        let before = self.live.fetch_and(!LIVE_OPEN, SeqCst);
        if close_completes(before, LIVE_OPEN, self.started.load(SeqCst)) {
            self.done.store(true, SeqCst);
            return true;
        }
        false
    }
    /// A run begins; a pool with no fiber and not held open is already done.
    pub fn begin(&self) {
        self.started.store(true, SeqCst);
        if self.live.load(SeqCst) == 0 {
            self.done.store(true, SeqCst);
        }
    }
    /// A run that failed to start leaves no trace.
    pub fn reset(&self) {
        self.started.store(false, SeqCst);
        self.done.store(false, SeqCst);
    }
    pub fn done(&self) -> bool {
        self.done.load(SeqCst)
    }
    pub fn set_done(&self) {
        self.done.store(true, SeqCst);
    }
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(SeqCst)
    }
    pub fn set_cancelled(&self) {
        self.cancelled.store(true, SeqCst);
    }
    #[allow(dead_code)]
    pub fn started(&self) -> bool {
        self.started.load(SeqCst)
    }
    pub fn parked(&self) -> u64 {
        self.parked.load(SeqCst)
    }
    pub fn parked_add(&self) {
        self.parked.fetch_add(1, SeqCst);
    }
    pub fn parked_sub(&self) {
        self.parked.fetch_sub(1, SeqCst);
    }
}
