//! The pool's OS threads: scoped worker threads and the supervisor thread of a
//! long-lived pool.
//!
//! The selected version is `std::thread` (also the in-crate differential
//! reference and what the compiler's seed copy runs), or, on Linux with the
//! Vesper port linked, `pthread_create`, `pthread_join` and the thread name
//! made from Vesper (`vesper/src-linux/lib.ves`, exported by `vesper/epoll`),
//! with Rust owning what the thread runs and what it returns.
#[cfg_attr(all(vesper_port, target_os = "linux"), allow(dead_code))]
mod reference;
#[cfg(not(all(vesper_port, target_os = "linux")))]
pub(crate) use reference::{JoinHandle, scope, spawn, spawn_scoped};
#[cfg(all(vesper_port, target_os = "linux"))]
mod port;
#[cfg(all(vesper_port, target_os = "linux"))]
pub(crate) use port::{JoinHandle, scope, spawn, spawn_scoped};
#[cfg(all(test, vesper_port, target_os = "linux"))]
mod port_differential;
