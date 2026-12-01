//! Relocatable data frames for suspended native computations. Stored addresses
//! name a live frame and byte offset; no address points into a Vec allocation.
//! Machine code, continuation entry points and drop plans belong to the caller.
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FrameId(u64);
impl FrameId {
    pub fn bits(self) -> u64 {
        self.0
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Address {
    pub frame: FrameId,
    pub offset: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    Allocation,
    ExhaustedIds,
    InvalidSize,
    StaleFrame,
    OutOfBounds,
    NotTopFrame,
}
impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for FrameError {}

// The frame stack itself: the Rust implementation (also the in-crate
// differential reference and what the compiler's seed copy runs), or the
// Vesper port (vesper/src/frames.ves) when build.rs sets cfg(vesper_port).
#[cfg_attr(vesper_port, allow(dead_code))]
mod reference;
#[cfg(not(vesper_port))]
pub use reference::FrameStack;
#[cfg(vesper_port)]
mod port;
#[cfg(vesper_port)]
pub use port::FrameStack;
#[cfg(all(test, vesper_port))]
mod port_differential;
