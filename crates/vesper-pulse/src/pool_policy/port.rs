//! The pool policy in Vesper (`vesper/src/pool_policy.ves`), behind the same API.
use crate::port::pool_policy as port;

pub fn serve_injector_first(ticks: u64) -> bool {
    port::serve_injector_first(ticks)
}

pub fn lifo_allowed(streak: u32) -> bool {
    port::lifo_allowed(streak)
}

pub fn pinned_first(ticks: u64) -> bool {
    port::pinned_first(ticks)
}

pub fn steal_extra(len: u64) -> u64 {
    port::steal_extra(len)
}

pub fn steal_victim(start: u64, k: u64, workers: u64) -> u64 {
    port::steal_victim(start, k, workers)
}
