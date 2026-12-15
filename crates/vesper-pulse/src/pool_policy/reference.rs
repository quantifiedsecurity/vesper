//! The pool policy in Rust.

/// Every this-many picks a worker serves the injector first.
pub const INJECTOR_PERIOD: u64 = 61;
/// LIFO-slot runs in a row before a worker looks at its queues.
pub const MAX_LIFO_STREAK: u32 = 3;
/// A steal takes at most this many fibers: crossbeam's batch limit.
pub const MAX_STEAL_BATCH: u64 = 32;

const IDLE_PICKS_PER_WORKER: u64 = 4;
const MULTI_DRIVER_PAUSE_US: u64 = 100;

#[derive(Debug, PartialEq)]
pub enum IdleAction {
    Retry,
    Drained,
    Wait,
    PollAll(u64),
}

pub fn seeded_probe_due(misses: u64, workers: u64) -> bool {
    misses >= workers.wrapping_mul(IDLE_PICKS_PER_WORKER)
}

pub fn seeded_idle(runnable: bool, busy: u64) -> IdleAction {
    match (runnable, busy) {
        (true, _) => IdleAction::Retry,
        (false, 0) => IdleAction::Drained,
        (false, 1) => IdleAction::Wait,
        (false, _) => IdleAction::PollAll(MULTI_DRIVER_PAUSE_US),
    }
}

pub struct Pick {
    pub injector: bool,
    pub lifo: bool,
    pub pinned: bool,
}

pub struct Picker;

impl Picker {
    pub fn new() -> Self {
        Self
    }

    pub fn victims(&self, start: u64, workers: u64) -> impl Iterator<Item = u64> + use<> {
        victims(start, workers)
    }

    pub fn steal_extra(&self, len: u64) -> u64 {
        steal_extra(len)
    }

    pub fn pick(&mut self, ticks: u64, streak: u32) -> Pick {
        Pick {
            injector: serve_injector_first(ticks),
            lifo: lifo_allowed(streak),
            pinned: pinned_first(ticks),
        }
    }
}

pub fn serve_injector_first(ticks: u64) -> bool {
    ticks.is_multiple_of(INJECTOR_PERIOD)
}

pub fn lifo_allowed(streak: u32) -> bool {
    streak < MAX_LIFO_STREAK
}

pub fn pinned_first(ticks: u64) -> bool {
    ticks.is_multiple_of(2)
}

/// Fibers beyond the one it runs that a steal moves from a queue of `len`.
pub fn steal_extra(len: u64) -> u64 {
    if len == 0 {
        return 0;
    }
    ((len - 1) / 2).min(MAX_STEAL_BATCH - 1)
}

pub fn victims(start: u64, workers: u64) -> impl Iterator<Item = u64> {
    (0..workers).map(move |k| steal_victim(start, k, workers))
}

pub fn steal_victim(start: u64, k: u64, workers: u64) -> u64 {
    start.wrapping_add(k) % workers
}
