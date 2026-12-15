//! The pool policy in Vesper (`vesper/src/pool_policy.ves`), behind the same API.
use crate::port::pool_policy as port;

use super::reference::Pick;
pub use port::{IdleAction, seeded_idle, seeded_probe_due};

pub struct Picker(port::PickPlan);

impl Picker {
    pub fn new() -> Self {
        Self(port::pick_plan())
    }

    pub fn pick(&mut self, ticks: u64, streak: u32) -> Pick {
        Pick {
            injector: ticks.wrapping_mul(self.0.injector_inverse) <= self.0.injector_last,
            lifo: streak < self.0.lifo_limit,
            pinned: ticks & self.0.pinned_mask == 0,
        }
    }

    pub fn steal_extra(&self, len: u64) -> u64 {
        if len >= self.0.saturated_len {
            self.0.saturated_extra
        } else {
            port::steal_extra(len)
        }
    }

    pub fn victims(&self, start: u64, workers: u64) -> impl Iterator<Item = u64> + use<> {
        let stride = self.0.victim_stride;
        // A worker starts inside the ring and walks it once. A unit
        // stride can cross the end only once, so skip per-victim division.
        let single_lap = start < workers && stride == 1;
        (0..workers).map(move |k| {
            let index = start.wrapping_add(k.wrapping_mul(stride));
            if workers.is_power_of_two() {
                index & (workers - 1)
            } else if single_lap {
                if index < workers {
                    index
                } else {
                    index - workers
                }
            } else {
                index % workers
            }
        })
    }
}

#[cfg(test)]
pub fn serve_injector_first(ticks: u64) -> bool {
    port::serve_injector_first(ticks)
}

#[cfg(test)]
pub fn lifo_allowed(streak: u32) -> bool {
    port::lifo_allowed(streak)
}

#[cfg(test)]
pub fn pinned_first(ticks: u64) -> bool {
    port::pinned_first(ticks)
}

#[cfg(test)]
pub fn steal_victim(start: u64, k: u64, workers: u64) -> u64 {
    port::steal_victim(start, k, workers)
}
