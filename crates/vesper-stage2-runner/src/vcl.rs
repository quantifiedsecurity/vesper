//! The `vesper:cranelift/vcl@0.1.0` imports of a Stage 2-built module,
//! served natively from `vesper-cranelift-sys`.
//!
//! The port builder, the exe builder and the CLI are composed with the
//! Cranelift component today (`wac plug`): their Cranelift calls cross a
//! component boundary into a second Wasm instance, with every slice copied in
//! and out of its memory. Here the same imports are host functions over the
//! shim itself, so the Cranelift code runs natively and the guest's buffers
//! are read in place. `build.rs` generates one import per function of
//! `cranelift.vsys`; the mapping is the component's: a handle is the shim's
//! address as an `i64` (0 for none), a `u32` slice crosses as 8-byte words,
//! and an `inout` slice comes back, through the return area, as the same
//! (pointer, length) with its bytes updated in place.

use crate::threads::HostState;
use crate::wasi::guest;
use wasmtime::{Caller, Linker};

/// Bytes of a word element: the wasm backend keeps every element but a byte
/// in an 8-byte word.
const WORD_BYTES: usize = 8;

/// A range of the guest's memory as the shim's (pointer, length): the
/// host pointer into the memory, checked to lie inside it.
fn raw_bytes(
    c: &mut Caller<'_, HostState>,
    ptr: i32,
    len: i32,
) -> wasmtime::Result<(*mut u8, usize)> {
    let g = guest(c)?;
    let at = ptr as u32;
    let len = len as u32;
    g.slice(at, len)?;
    Ok((g.base().wrapping_add(at as usize), len as usize))
}

fn read_words(c: &mut Caller<'_, HostState>, ptr: i32, count: i32) -> wasmtime::Result<Vec<u64>> {
    let g = guest(c)?;
    let bytes = g.slice(ptr as u32, count as u32 * WORD_BYTES as u32)?;
    Ok(bytes
        .as_chunks::<WORD_BYTES>()
        .0
        .iter()
        .map(|w| u64::from_le_bytes(*w))
        .collect())
}

fn write_words(c: &mut Caller<'_, HostState>, ptr: i32, words: &[u64]) -> wasmtime::Result<()> {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    guest(c)?.put(ptr as u32, &bytes)
}

fn put_i64(c: &mut Caller<'_, HostState>, at: u32, v: i64) -> wasmtime::Result<()> {
    guest(c)?.put(at, &v.to_le_bytes())
}

fn put_i32(c: &mut Caller<'_, HostState>, at: u32, v: i32) -> wasmtime::Result<()> {
    guest(c)?.put(at, &v.to_le_bytes())
}

include!(concat!(env!("OUT_DIR"), "/vcl_host.rs"));

/// Defines every `vesper:cranelift/vcl` import the module may have.
pub fn add_to_linker(l: &mut Linker<HostState>) -> wasmtime::Result<()> {
    add_generated(l)
}
