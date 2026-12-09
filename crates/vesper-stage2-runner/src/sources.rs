//! Packing the source corpus into the world memory so the compiler lexes it
//! in place, with no WASI read copies.

use crate::ctl::*;
use crate::shared::SharedEnv;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

/// Copies each `(host path, guest path)` file into the world memory right
/// after the control page: a directory of [`SOURCE_ENTRY_BYTES`] entries,
/// then each path and source, 8-aligned. Writes the control words that
/// describe it and protects the prefix from decommit. Returns the first free
/// byte.
pub fn preload(env: &SharedEnv, files: &[(PathBuf, String)]) -> Result<u32, String> {
    let world = env
        .mem_world
        .as_ref()
        .ok_or("the module has no world memory")?;
    let dir_bytes = files
        .len()
        .checked_mul(SOURCE_ENTRY_BYTES)
        .ok_or("too many files")?;
    let mut payloads = Vec::with_capacity(files.len());
    let mut total = 0usize;
    for (host, rel) in files {
        let bytes = std::fs::read(host).map_err(|e| format!("{}: {e}", host.display()))?;
        total = total
            .checked_add(rel.len() + bytes.len() + 2 * SOURCE_ALIGN)
            .ok_or("source corpus overflow")?;
        payloads.push((rel.as_bytes(), bytes));
    }
    let needed = SOURCE_ARENA_START + dir_bytes + total + SOURCE_TAIL_SLACK;
    let needed_pages = needed.div_ceil(WASM_PAGE_BYTES) as u64;
    if needed_pages > world.size() {
        world
            .grow(needed_pages - world.size())
            .map_err(|e| format!("grow the world memory for the sources: {e}"))?;
    }
    let data = world.data();
    let put = |at: usize, bytes: &[u8]| {
        for (i, b) in bytes.iter().enumerate() {
            // SAFETY: in bounds (grown above); nothing runs yet.
            unsafe { *data[at + i].get() = *b };
        }
    };
    let u32le = |v: usize| (v as u32).to_le_bytes();
    let mut cursor = SOURCE_ARENA_START + dir_bytes;
    for (i, (path, src)) in payloads.iter().enumerate() {
        let path_off = cursor;
        put(cursor, path);
        cursor += path.len();
        let src_off = cursor;
        put(cursor, src);
        cursor += src.len();
        cursor = cursor.next_multiple_of(SOURCE_ALIGN);
        let at = SOURCE_ARENA_START + i * SOURCE_ENTRY_BYTES;
        put(at + SOURCE_ENTRY_PATH_OFF, &u32le(path_off));
        put(at + SOURCE_ENTRY_PATH_LEN, &u32le(path.len()));
        put(at + SOURCE_ENTRY_SRC_OFF, &u32le(src_off));
        put(at + SOURCE_ENTRY_SRC_LEN, &u32le(src.len()));
    }
    put(CTL_SOURCE_DIR_OFF, &u32le(SOURCE_ARENA_START));
    put(CTL_SOURCE_DIR_COUNT, &u32le(files.len()));
    put(CTL_WORLD_HEAP_BASE, &u32le(cursor));
    let protected = cursor.next_multiple_of(WASM_PAGE_BYTES) as u32;
    env.protected_world_bytes.store(protected, Ordering::SeqCst);
    Ok(cursor as u32)
}
