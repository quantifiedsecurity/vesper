//! Linux io_uring completion driver (see `reference` for the protocol).
//!
//! With the Vesper port linked (`cfg(vesper_port)`) the driver is the Vesper
//! one in `vesper/src-linux/lib.ves`, which maps the rings and calls libc
//! directly; the Rust driver stays as `reference`, the differential's other
//! side and the compiler's seed copy (#4497).
use crate::driver::CompletionDriver;
use std::io;

pub mod fixed;
mod reference;
pub use reference::IoDriver as ReferenceIoDriver;
#[cfg(vesper_port)]
mod port;
#[cfg(vesper_port)]
pub use port::IoDriver;
#[cfg(not(vesper_port))]
pub use reference::IoDriver;
#[cfg(all(vesper_port, test))]
mod port_differential;

/// Shutdown failures return the still-owned driver and every harvested token.
pub struct ShutdownError<T, D = IoDriver<T>> {
    pub error: io::Error,
    pub completed: Vec<crate::driver::Completion<T>>,
    pub driver: Box<D>,
}

impl<T, D: CompletionDriver<T>> std::fmt::Debug for ShutdownError<T, D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShutdownError")
            .field("error", &self.error)
            .field("completed", &self.completed.len())
            .field("pending", &self.driver.pending())
            .finish()
    }
}
