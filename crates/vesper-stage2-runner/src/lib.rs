//! A native host that runs a Stage 2 core module on shared memories and WASI
//! threads (#6876, part of #6872).
//!
//! Stage 2 is a WASI 0.2 component today, and `wasmtime run`'s `-S threads`
//! forces preview2 off, so the pinned CLI cannot run it with threads. A
//! component's first core module, however, needs nothing from the component
//! model: it imports the canonical-ABI-lowered WASI functions as plain core
//! imports. This crate links those ([`wasi`]) and adds what threads need
//! ([`shared`], [`threads`]): two `SharedMemory`s (a world memory with a
//! [`ctl`] page and the frozen tables, and a slab pool), a fresh scratch
//! memory per thread, `wasi:thread-spawn`, bulk decommit, and a trap protocol
//! that never leaves thread 0 parked on a dead worker.
//!
//! The default `vcl-host` feature links Vesper's Cranelift shim for legacy
//! builders. Without it, the runner still uses Wasmtime to execute Wasm.

pub mod component;
pub mod ctl;
mod engine;
pub mod shared;
pub mod sources;
pub mod threads;
#[cfg(feature = "vcl-host")]
pub mod vcl;
pub mod wasi;

pub use threads::{RunOptions, RunReport, run};
