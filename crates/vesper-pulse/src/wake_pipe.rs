//! The pool's wake pipe: a pipe whose read end a worker keeps pending in its
//! driver and whose write end other threads write one byte to, so a worker
//! blocked in its driver wakes through the same completion path as I/O.
//!
//! The selected version is `std::io::pipe` and `File::write` (also the
//! in-crate differential reference and what the compiler's seed copy runs),
//! or, on Linux with the Vesper port linked, `pipe2` and `write` called from
//! Vesper (`vesper/src-linux/lib.ves`, exported by `vesper/epoll`).
#[cfg_attr(all(vesper_port, target_os = "linux"), allow(dead_code))]
mod reference;
#[cfg(not(all(vesper_port, target_os = "linux")))]
pub(crate) use reference::{open, signal};
#[cfg(all(vesper_port, target_os = "linux"))]
mod port;
#[cfg(all(vesper_port, target_os = "linux"))]
pub(crate) use port::{open, signal};
#[cfg(all(test, vesper_port, target_os = "linux"))]
mod port_differential;
