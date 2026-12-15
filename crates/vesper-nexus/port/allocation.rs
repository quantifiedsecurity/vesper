//! Linux native ring allocation regression. The linker redirects C
//! allocations in the Vesper object as well as host-side calls.
use vesper_nexus::interpreter::*;
use vesper_nexus::ring::{FILTER_EVEN_DOUBLE_WAT, FILTER_THRESHOLD_WAT, RECORD_BYTES};

use std::{cell::Cell, ffi::c_void};

thread_local! {
    static CALLS: Cell<Option<usize>> = const { Cell::new(None) };
}

// This target links with --wrap for all three allocation functions used
// by the Vesper object. Only count allocations on the calling thread.
fn measure<T>(work: impl FnOnce() -> T) -> (T, usize) {
    assert!(CALLS.replace(Some(0)).is_none());
    let result = work();
    (result, CALLS.take().unwrap())
}

fn record() {
    if let Some(count) = CALLS.get() {
        CALLS.set(Some(count.wrapping_add(1)));
    }
}

unsafe extern "C" {
    fn __real_malloc(size: usize) -> *mut c_void;
    fn __real_calloc(items: usize, size: usize) -> *mut c_void;
    fn __real_realloc(ptr: *mut c_void, size: usize) -> *mut c_void;
}

// SAFETY: These test-only linker wrappers use the corresponding C ABI
// and pass all arguments and results through unchanged. The counter
// has const thread-local initialization and does not allocate.
#[unsafe(no_mangle)]
unsafe extern "C" fn __wrap_malloc(size: usize) -> *mut c_void {
    record();
    unsafe { __real_malloc(size) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __wrap_calloc(items: usize, size: usize) -> *mut c_void {
    record();
    unsafe { __real_calloc(items, size) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __wrap_realloc(ptr: *mut c_void, size: usize) -> *mut c_void {
    record();
    unsafe { __real_realloc(ptr, size) }
}

const PAGE_BYTES: usize = 65536;
const SLOT_BYTES: u64 = 4096;
const SLOTS: u64 = 8;
const BUDGET: u64 = 1_000_000;
const SHARED: u64 = 1;
const OWNED: u64 = 2;
const SCHEMA: u32 = 0x0201;
const RECORDS: u64 = 64;
const WARMUP: u64 = 64;
const ITERATIONS: u64 = 10_000;
const A: u64 = 1;
const B: u64 = 2;
const AMOUNT: u64 = RECORDS * RECORD_BYTES as u64;

fn verify(mut step: impl FnMut(u64, u64) -> u64) {
    for i in 0..WARMUP {
        step(if i.is_multiple_of(2) { A } else { B }, i);
    }
    let (checksum, calls) = measure(|| {
        let mut sum = 0;
        for i in WARMUP..WARMUP + ITERATIONS {
            sum += step(if i.is_multiple_of(2) { A } else { B }, i);
        }
        sum
    });
    // Of keys 0..64, the first to meet value >= 100 is 34 and the first even is 0.
    let first_after_threshold = 34;
    assert_eq!(checksum, ITERATIONS / 2 * first_after_threshold);
    assert_eq!(calls, 0);
}

#[test]
fn native_shared_and_tenant_filters_reuse_their_stacks() {
    let input: Vec<_> = (0..RECORDS)
        .flat_map(|i| [i, i * 3])
        .flat_map(u64::to_le_bytes)
        .collect();
    let mut image = vec![0; PAGE_BYTES];
    let mut shared = wasm_filter_ring(SHARED, SLOTS, SLOT_BYTES, true).unwrap();
    let mut owned = wasm_tenant_rings(OWNED);
    let ((), warmup) = measure(|| {
        for (id, text) in [(A, FILTER_THRESHOLD_WAT), (B, FILTER_EVEN_DOUBLE_WAT)] {
            wasm_add_filter(&mut shared, id, text.as_bytes(), &mut image, BUDGET).unwrap();
            wasm_tenant_add(&mut owned, id, SLOTS, SLOT_BYTES, text.as_bytes(), BUDGET).unwrap();
        }
    });
    assert!(warmup > 0, "allocator redirection must see registration");
    verify(|tenant, stamp| {
        let slot = wasm_lease_slot(&mut shared, tenant).unwrap();
        let data = slot.payload as usize;
        image[data..data + input.len()].copy_from_slice(&input);
        let run = wasm_apply_filter(
            &mut shared,
            tenant,
            &slot,
            &mut image,
            AMOUNT,
            SCHEMA,
            stamp,
        )
        .unwrap();
        assert_eq!(run.status, OK);
        let key = u64::from_le_bytes(image[data..data + size_of::<u64>()].try_into().unwrap());
        wasm_release_slot(&mut shared, tenant, &slot).unwrap();
        key
    });
    verify(|tenant, stamp| {
        let slot = wasm_tenant_lease(&mut owned, tenant).unwrap();
        wasm_tenant_write(&mut owned, tenant, &slot, &input).unwrap();
        let run = wasm_tenant_apply(&mut owned, tenant, &slot, AMOUNT, SCHEMA, stamp).unwrap();
        assert_eq!(run.status, OK);
        let mut key = [0; size_of::<u64>()];
        wasm_tenant_read(&owned, tenant, &slot, false, &mut key).unwrap();
        wasm_tenant_release(&mut owned, tenant, &slot).unwrap();
        u64::from_le_bytes(key)
    });
}
