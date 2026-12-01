//! macOS kqueue completion driver (see [`crate::readiness`] for the protocol).
//!
//! The Vesper driver (`vesper/src-macos/lib.ves`, exported by `vesper/kqueue`,
//! calling libc directly) is built beside the Rust one (#4497) as
//! [`VesperKqueueDriver`]. It is written on Linux and has never run on macOS,
//! so the Rust driver stays the default until the differential in
//! `port_differential` has run there with 0 differences and the flip is made
//! by swapping the two re-exports below.
mod reference;
pub use reference::KqueueDriver;
pub use reference::KqueueDriver as ReferenceKqueueDriver;
#[cfg(vesper_port)]
mod port;
#[cfg(vesper_port)]
pub use port::KqueueDriver as VesperKqueueDriver;
#[cfg(all(vesper_port, test))]
mod port_differential;
