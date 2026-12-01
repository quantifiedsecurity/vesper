//! Linux epoll completion driver (see [`crate::readiness`] for the protocol).
//!
//! With the Vesper port linked (`cfg(vesper_port)`) the driver is the Vesper
//! one in `vesper/src-linux/lib.ves`, which calls libc directly; the Rust
//! driver stays as `reference`, the differential's other side and the
//! compiler's seed copy (#4497).
mod reference;
pub use reference::EpollDriver as ReferenceEpollDriver;
#[cfg(vesper_port)]
mod port;
#[cfg(vesper_port)]
pub use port::EpollDriver;
#[cfg(not(vesper_port))]
pub use reference::EpollDriver;
#[cfg(all(vesper_port, test))]
mod port_differential;
