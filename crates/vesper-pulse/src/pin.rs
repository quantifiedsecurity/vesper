//! Pinning a pool worker's thread to a core (`PoolConfig::pin_cores`).
//!
//! `pin_current_thread(i)` pins the calling thread to the `i`th core it may
//! run on (wrapping past the last) and returns that core's id, or `None` when
//! the platform cannot say or refuses. The selected version is the
//! `core_affinity` one (also the in-crate differential reference and what the
//! compiler's seed copy runs), or, on Linux with the Vesper port linked,
//! `sched_getaffinity` and `sched_setaffinity` called from Vesper
//! (`vesper/src-linux/lib.ves`, exported by `vesper/epoll`).
#[cfg_attr(all(vesper_port, target_os = "linux"), allow(dead_code))]
mod reference;
#[cfg(not(all(vesper_port, target_os = "linux")))]
pub(crate) use reference::pin_current_thread;
#[cfg(all(vesper_port, target_os = "linux"))]
mod port;
#[cfg(all(vesper_port, target_os = "linux"))]
pub(crate) use port::pin_current_thread;
#[cfg(all(test, vesper_port, target_os = "linux"))]
mod port_differential;
