//! Hosted allocation functions with the existing Vesper C ABI.
#![no_std]

use core::ffi::c_int;
use core::sync::atomic::AtomicU64;
#[cfg(not(target_arch = "aarch64"))]
use core::sync::atomic::Ordering;

#[cfg(not(target_pointer_width = "64"))]
compile_error!("the Vesper native sequence ABI requires a 64-bit target");

#[path = "src/sequence_storage.rs"]
mod storage;
use storage::{Header, Policy, Storage};

const FAULT_STATUS: c_int = 71;
#[cfg(not(windows))]
const SLICE_BOUNDS_FAULT: u64 = 1;
#[cfg(not(windows))]
const STRING_BOUNDARY_FAULT: u64 = 2;
#[cfg(not(windows))]
const STDERR: c_int = 2;

unsafe extern "C" {
    fn exit(status: c_int) -> !;
    #[cfg(not(windows))]
    fn write(fd: c_int, bytes: *const u8, count: usize) -> isize;
}

#[unsafe(no_mangle)]
pub static vesper_seq_empty: Header = Header::EMPTY;

#[unsafe(no_mangle)]
pub static vesper_seq_live: AtomicU64 = AtomicU64::new(0);

#[cfg(not(target_arch = "aarch64"))]
fn change_count(delta: i64) {
    vesper_seq_live.fetch_add(delta as u64, Ordering::SeqCst);
}

#[cfg(target_arch = "aarch64")]
fn change_count(delta: i64) {
    // Use baseline acquire/release exclusive operations. An ordinary atomic
    // fetch_add can outline to a Rust/compiler_builtins helper on this target.
    // SAFETY: the address is a live, aligned atomic word for the program's
    // lifetime. The exclusive pair retries if another thread changes it.
    unsafe {
        core::arch::asm!(
            "2:",
            "ldaxr {word}, [{address}]",
            "add {word}, {word}, {delta}",
            "stlxr {retry:w}, {word}, [{address}]",
            "cbnz {retry:w}, 2b",
            address = in(reg) vesper_seq_live.as_ptr(),
            delta = in(reg) delta,
            word = out(reg) _,
            retry = out(reg) _,
            options(nostack, preserves_flags),
        );
    }
}

struct Hosted;

impl Policy for Hosted {
    fn empty() -> &'static Header {
        &vesper_seq_empty
    }
    fn out_of_memory() -> ! {
        terminate(0)
    }
    fn capacity_overflow() -> ! {
        terminate(0)
    }
    fn count(delta: i64) {
        change_count(delta);
    }
}

fn terminate(_code: u64) -> ! {
    #[cfg(not(windows))]
    {
        let message: &[u8] = match _code {
            SLICE_BOUNDS_FAULT => b"vesper: native ChunkSeq fault: slice interval out of bounds\n",
            STRING_BOUNDARY_FAULT => {
                b"vesper: native String fault: interval is not on char boundaries\n"
            }
            _ => b"vesper: native ChunkSeq fault: out of memory\n",
        };
        // SAFETY: the byte slice is static for the length passed to C.
        let _ = unsafe { write(STDERR, message.as_ptr(), message.len()) };
    }
    // SAFETY: the C runtime terminates with the supplied process status.
    unsafe { exit(FAULT_STATUS) }
}

#[unsafe(no_mangle)]
pub extern "C" fn vesper_seq_new(cap: u64, stride: u64) -> u64 {
    Storage::<Hosted>::new_sequence(cap, stride)
}

#[unsafe(no_mangle)]
pub extern "C" fn vesper_seq_make(cap: u64, stride: u64) -> u64 {
    Storage::<Hosted>::make(cap, stride)
}

/// # Safety
/// See `Storage::grow` for the live header and stride contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_seq_grow(handle: u64, stride: u64, needed: u64) -> u64 {
    unsafe { Storage::<Hosted>::grow(handle, stride, needed) }
}

/// # Safety
/// The unique sequence owner, the shared empty handle, or zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_seq_free(handle: u64) -> u64 {
    unsafe { Storage::<Hosted>::drop_sequence(handle) };
    0
}

/// # Safety
/// A live inline String with its uniquely owned buffer, or zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_str_release(owner: u64) -> u64 {
    unsafe { Storage::<Hosted>::drop_string(owner) };
    0
}

/// # Safety
/// The owner and live UTF-8 view follow `Storage::push_str`'s contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_str_push_str(owner: u64, suffix: u64) -> u64 {
    unsafe { Storage::<Hosted>::push_str(owner, suffix) };
    0
}

/// # Safety
/// The owner is a unique live inline String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_str_push_char(owner: u64, scalar: u64) -> u64 {
    unsafe { Storage::<Hosted>::push_char(owner, scalar) }
}

#[unsafe(no_mangle)]
pub extern "C" fn vesper_seq_fault(code: u64) -> ! {
    terminate(code)
}
