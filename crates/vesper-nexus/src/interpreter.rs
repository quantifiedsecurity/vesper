//! Bounded binary WebAssembly interpreter implemented by @vesper/nexus.
//!
//! This independent path requires a single defined entry function with
//! up to two i32/i64 arguments and at most one i32/i64 result. Imported
//! memory must be nexus.ring. Pass the complete linear memory as bytes.
//! Unsupported encodings and invalid bodies fail before guest execution.
//! The status and fuel counter are available after a trap.
//!
//! `wasm_plugin` accepts a binary component of the plugin WIT world and
//! the two canonical run arguments. The host supplies separate slot and
//! ticket arenas. Keep both across calls, isolate them per instance and
//! discard the instance on a trap.
pub use crate::binding::{
    repr::{BlobSlot, WasmRun},
    wasm_core, wasm_plugin,
};

impl BlobSlot {
    /// Initial state of an unoccupied resource or ticket slot.
    pub fn vacant() -> Self {
        Self {
            tenant: 0,
            value: 0,
            generation: Default::default(),
            borrows: Default::default(),
            live: Default::default(),
            retired: Default::default(),
        }
    }
}

pub const OK: u64 = 0;
pub const INVALID: u64 = 1;
pub const LINK_ERROR: u64 = 2;
pub const OUT_OF_FUEL: u64 = 3;
pub const UNREACHABLE: u64 = 4;
pub const BOUNDS: u64 = 5;
pub const DIV_ZERO: u64 = 6;
pub const OVERFLOW: u64 = 7;
pub const RESOURCE: u64 = 8;
pub const BORROWED: u64 = 9;
