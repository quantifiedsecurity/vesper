//! In-process linking for Vesper native functions, runtime imports, and data.
//!
//! The linker maps executable memory, so it exists only where a process can:
//! the browser tour (wasm32) builds the allocation core in
//! [`sequence_storage`] alone.
pub mod sequence_storage;

#[cfg(not(target_arch = "wasm32"))]
mod linker;
#[cfg(not(target_arch = "wasm32"))]
pub use linker::*;
