//! Linux test-only native allocation probe. GNU ld and LLD redirect
//! references to the C allocator in this executable. Arm only the current
//! thread around a borrowed Vesper call, with buffers prepared by the host.
use std::{cell::Cell, ffi::c_void};

thread_local! {
    static ACTIVE: Cell<Option<u64>> = const { Cell::new(None) };
    static FREES: Cell<u64> = const { Cell::new(0) };
}

/// The non-null `free` calls of this thread so far.
#[allow(dead_code)] // the cache suite counts them
pub(super) fn frees() -> u64 {
    FREES.get()
}

pub(super) fn measure<T>(call: impl FnOnce() -> T) -> (T, u64) {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            ACTIVE.set(None);
        }
    }
    assert!(ACTIVE.replace(Some(0)).is_none());
    let _guard = Guard;
    let result = call();
    (result, ACTIVE.get().unwrap())
}

fn count() {
    if let Some(n) = ACTIVE.get() {
        ACTIVE.set(Some(n.wrapping_add(1)));
    }
}

unsafe extern "C" {
    fn __real_malloc(size: usize) -> *mut c_void;
    fn __real_calloc(count: usize, size: usize) -> *mut c_void;
    fn __real_realloc(ptr: *mut c_void, size: usize) -> *mut c_void;
    fn __real_free(ptr: *mut c_void);
}

// SAFETY: These are the C allocation entry points selected by --wrap on
// the Linux test binaries. Each forwards the original arguments
// and result unchanged. Counting uses const TLS with no allocation.
#[unsafe(no_mangle)]
unsafe extern "C" fn __wrap_malloc(size: usize) -> *mut c_void {
    count();
    unsafe { __real_malloc(size) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __wrap_calloc(items: usize, size: usize) -> *mut c_void {
    count();
    unsafe { __real_calloc(items, size) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __wrap_realloc(ptr: *mut c_void, size: usize) -> *mut c_void {
    count();
    unsafe { __real_realloc(ptr, size) }
}

// SAFETY: The caller's pointer is forwarded unchanged. The const TLS
// counter never allocates.
#[unsafe(no_mangle)]
unsafe extern "C" fn __wrap_free(ptr: *mut c_void) {
    if !ptr.is_null() {
        FREES.set(FREES.get().wrapping_add(1));
    }
    unsafe { __real_free(ptr) }
}
