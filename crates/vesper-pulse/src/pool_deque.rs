//! A worker's run queue: the owner pushes at the back, and the owner and
//! thieves take from the front. The Rust implementation (also the in-crate
//! differential reference and what the compiler's seed copy runs) is the
//! mutex-guarded queue of `pool_queue`; the Vesper port
//! (vesper/src/pool_deque.ves, a lock-free ring of atomic slots) replaces it
//! when build.rs sets cfg(vesper_port).
//!
//! Only the owner may call `push`; any thread may call the rest.
#[cfg_attr(vesper_port, allow(dead_code, unused_imports))]
mod reference;
#[cfg(not(vesper_port))]
pub(crate) use reference::{Deque, LifoSlot};
#[cfg(vesper_port)]
mod port;
#[cfg(vesper_port)]
pub(crate) use port::{Deque, LifoSlot};
#[cfg(all(test, vesper_port))]
mod port_differential;
