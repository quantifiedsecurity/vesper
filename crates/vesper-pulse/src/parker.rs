//! The pool's parker: how an idle worker sleeps until another thread
//! publishes work.
//!
//! A parker holds an epoch. A sleeper reads the epoch *before* it decides to
//! sleep, and [`Park::wait`] returns at once if the epoch has moved since
//! (so a wake-up between the check and the sleep is never lost); a waker
//! moves the epoch and then wakes every sleeper.
//!
//! The selected [`Parker`] is the Rust Mutex-and-Condvar one (also the
//! in-crate differential reference and what the compiler's seed copy runs),
//! or, on Linux with the Vesper port linked, the futex one whose system calls
//! Vesper makes through libc (`vesper/src-linux/lib.ves`, exported by
//! `vesper/epoll`).
use std::time::Duration;

/// The epoch protocol every parker implements.
pub trait Park {
    fn new() -> Self;
    /// The epoch now; read it before checking for work.
    fn epoch(&self) -> u32;
    /// Sleep until the epoch moves past `seen`, a wake-up, or `timeout`;
    /// spurious returns are allowed, so the caller rechecks its condition.
    fn wait(&self, seen: u32, timeout: Duration);
    /// Move the epoch and wake every sleeper.
    fn wake_all(&self);
}

#[cfg_attr(all(vesper_port, target_os = "linux"), allow(dead_code))]
mod reference;
#[cfg(not(all(vesper_port, target_os = "linux")))]
pub(crate) use reference::Parker;
#[cfg(all(vesper_port, target_os = "linux"))]
mod port;
#[cfg(all(vesper_port, target_os = "linux"))]
pub(crate) use port::Parker;
#[cfg(all(test, vesper_port, target_os = "linux"))]
mod port_differential;
