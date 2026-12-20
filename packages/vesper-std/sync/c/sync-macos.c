#include <errno.h>
#include <stdatomic.h>
#include <stdint.h>

#include "sync-common.h"

#define VESPER_UL_COMPARE_AND_WAIT 1u
#define VESPER_ULF_WAKE_ALL        0x00000100u
#define VESPER_ULF_NO_ERRNO        0x01000000u

extern int __ulock_wait2(uint32_t operation, void *addr, uint64_t value, uint64_t timeout, uint64_t value2);
extern int __ulock_wake(uint32_t operation, void *addr, uint64_t wake_value);

struct vesper_sync_bucket {
    _Alignas(VESPER_SYNC_CACHE_LINE_BYTES) _Atomic uint32_t epoch;
};

static struct vesper_sync_bucket g_vesper_sync_buckets[VESPER_SYNC_BUCKET_COUNT];
static _Atomic uint64_t g_vesper_sync_next_key = 1u;

uint64_t vesper_sync_alloc_key(void) {
    return atomic_fetch_add_explicit(&g_vesper_sync_next_key, 1u, memory_order_relaxed);
}

uint32_t vesper_sync_park_epoch(uint64_t key) {
    struct vesper_sync_bucket *bucket = &g_vesper_sync_buckets[vesper_sync_bucket_index(key)];
    return atomic_load_explicit(&bucket->epoch, memory_order_seq_cst);
}

uint32_t vesper_sync_park_wait(uint64_t key, uint32_t expected_epoch, uint64_t timeout_ns) {
    struct vesper_sync_bucket *bucket = &g_vesper_sync_buckets[vesper_sync_bucket_index(key)];
    uint64_t ulock_timeout = (timeout_ns == VESPER_SYNC_NO_TIMEOUT) ? 0u : timeout_ns;

    if (timeout_ns == 0u) {
        uint32_t current = atomic_load_explicit(&bucket->epoch, memory_order_seq_cst);
        return current == expected_epoch ? VESPER_SYNC_WAIT_TIMED_OUT : VESPER_SYNC_WAIT_VALUE_MISMATCH;
    }

    for (;;) {
        int rc = __ulock_wait2(
            VESPER_UL_COMPARE_AND_WAIT | VESPER_ULF_NO_ERRNO,
            (void *)&bucket->epoch,
            (uint64_t)expected_epoch,
            ulock_timeout,
            0u
        );
        if (rc >= 0) {
            return VESPER_SYNC_WAIT_WOKEN;
        }
        int err = -rc;
        if (err == ETIMEDOUT) {
            return VESPER_SYNC_WAIT_TIMED_OUT;
        }
        if (err == EINTR) {
            continue;
        }
        return VESPER_SYNC_WAIT_WOKEN;
    }
}

uint32_t vesper_sync_park_wake_one(uint64_t key) {
    struct vesper_sync_bucket *bucket = &g_vesper_sync_buckets[vesper_sync_bucket_index(key)];
    atomic_fetch_add_explicit(&bucket->epoch, 1u, memory_order_seq_cst);
    int rc = __ulock_wake(
        VESPER_UL_COMPARE_AND_WAIT | VESPER_ULF_NO_ERRNO,
        (void *)&bucket->epoch,
        0u
    );
    return rc >= 0 ? 1u : 0u;
}

uint32_t vesper_sync_park_wake_all(uint64_t key) {
    struct vesper_sync_bucket *bucket = &g_vesper_sync_buckets[vesper_sync_bucket_index(key)];
    atomic_fetch_add_explicit(&bucket->epoch, 1u, memory_order_seq_cst);
    int rc = __ulock_wake(
        VESPER_UL_COMPARE_AND_WAIT | VESPER_ULF_WAKE_ALL | VESPER_ULF_NO_ERRNO,
        (void *)&bucket->epoch,
        0u
    );
    return rc >= 0 ? 1u : 0u;
}

void vesper_sync_spin_hint(void) {
    vesper_sync_cpu_pause_impl();
}
