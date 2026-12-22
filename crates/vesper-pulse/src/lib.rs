//! Owned frame storage and completion scheduling independent of the compiler.
//!
//! Frame storage, the scheduler and the completion-driver protocol
//! ([`driver::CompletionDriver`]) are portable. The host drivers are io_uring
//! and epoll on Linux, kqueue on macOS and I/O completion ports on Windows;
//! [`select::open`] picks one at run time and reports which. The thread pool
//! is `@vesper/pulse-pool`, in vesper/pool. The evaluator embedding bridge
//! stays in the vesper facade; native continuation lowering is still a
//! separate integration milestone.
#![deny(unsafe_code)]
#[cfg(windows)]
mod afd;
pub mod driver;
#[cfg(target_os = "linux")]
pub mod epoll;
pub mod frames;
pub mod io_driver;
#[cfg(windows)]
pub mod iocp;
#[allow(dead_code)]
mod iocp_guard;
#[cfg_attr(not(windows), allow(dead_code))]
mod iocp_policy;
#[cfg(target_os = "macos")]
pub mod kqueue;
#[cfg(vesper_port)]
mod port;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod readiness;
#[cfg(all(vesper_port, any(target_os = "linux", target_os = "macos")))]
mod request_slab;
pub mod scheduler;
pub mod select;
#[cfg(vesper_port)]
mod slab;
#[cfg(all(vesper_port, test))]
mod test_rng;
#[cfg(target_os = "linux")]
pub mod uring;
