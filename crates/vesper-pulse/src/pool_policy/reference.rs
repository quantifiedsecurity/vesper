//! The pool policy in Rust.

/// Every this-many picks a worker serves the injector first.
pub const INJECTOR_PERIOD: u64 = 61;
/// LIFO-slot runs in a row before a worker looks at its queues.
pub const MAX_LIFO_STREAK: u32 = 3;
/// A steal takes at most this many fibers: crossbeam's batch limit.
pub const MAX_STEAL_BATCH: u64 = 32;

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

pub fn steal_victim(start: u64, k: u64, workers: u64) -> u64 {
    start.wrapping_add(k) % workers
}
