//! Owned frame storage and completion scheduling independent of the compiler.
//!
//! Frame storage, the scheduler and the completion-driver protocol
//! ([`driver::CompletionDriver`]) are portable. The host drivers are io_uring
//! and epoll on Linux, kqueue on macOS and I/O completion ports on Windows;
//! [`select::open`] picks one at run time and reports which. [`pool::Pool`]
//! runs fibers on several scheduler threads, one driver each, with
//! seeded work stealing over lock-free deques, either for one run or as a
//! long-lived pool ([`pool::RunningPool`]). The evaluator
//! embedding bridge stays in the vesper facade; native continuation lowering
//! is still a separate integration milestone.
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
mod parker;
mod pin;
pub mod pool;
mod pool_deque;
mod pool_lifecycle;
mod pool_policy;
mod pool_queue;
mod pool_rng;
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
mod thread;
#[cfg(target_os = "linux")]
pub mod uring;
#[cfg(unix)]
mod wake_pipe;
