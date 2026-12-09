//! A WASI 0.2 component's first core module.
//!
//! `wit-component` places the module a Vesper program compiles to first in
//! the component. Its imports are the lowered WASI functions that
//! [`crate::wasi`] serves, so the runner can run it as it is.

/// The component preamble: magic and layer/version.
const PREAMBLE_BYTES: usize = 8;
/// The component section id of a core module.
const CORE_MODULE_SECTION: u8 = 1;
const LEB_BITS: u32 = 7;
const LEB_MORE: u8 = 0x80;
const LEB_VALUE: u8 = 0x7f;
const LEB_MAX_BYTES: usize = 5;

/// The first core module of `component`, or `None` when it holds none. A
/// bare core module is returned as it is.
pub fn first_core_module(component: &[u8]) -> Option<&[u8]> {
    const MODULE_MAGIC: &[u8] = b"\0asm\x01\0\0\0";
    if component.starts_with(MODULE_MAGIC) {
        return Some(component);
    }
    let mut at = PREAMBLE_BYTES;
    while at < component.len() {
        let id = component[at];
        at += 1;
        let (size, used) = leb_u32(&component[at..])?;
        at += used;
        let end = at.checked_add(size as usize)?;
        if end > component.len() {
            return None;
        }
        if id == CORE_MODULE_SECTION {
            return Some(&component[at..end]);
        }
        at = end;
    }
    None
}

fn leb_u32(bytes: &[u8]) -> Option<(u32, usize)> {
    let mut value = 0u32;
    for (i, b) in bytes.iter().take(LEB_MAX_BYTES).enumerate() {
        value |= u32::from(b & LEB_VALUE) << (LEB_BITS * i as u32);
        if b & LEB_MORE == 0 {
            return Some((value, i + 1));
        }
    }
    None
}
