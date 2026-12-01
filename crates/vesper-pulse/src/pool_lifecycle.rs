//! The pool's lifecycle and wake decisions (live-count transitions, what a
//! wake does per worker state, park timeout, when a parking worker returns):
//! the Rust implementation (also the in-crate differential reference and what
//! the compiler's seed copy runs), or the Vesper port
//! (vesper/src/pool_lifecycle.ves) when build.rs sets cfg(vesper_port).
#[cfg_attr(vesper_port, allow(dead_code))]
mod reference;
#[cfg(not(vesper_port))]
pub(crate) use reference::*;
#[cfg(vesper_port)]
mod port;
#[cfg(vesper_port)]
pub(crate) use port::*;
#[cfg(all(test, vesper_port))]
mod port_differential;
