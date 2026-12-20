#define _GNU_SOURCE
#include <errno.h>
#include <limits.h>
#include <linux/futex.h>
#include <stdatomic.h>
#include <stdint.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

#include "sync-common.h"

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
    struct timespec deadline;
    struct timespec *deadline_ptr = NULL;

    if (timeout_ns != VESPER_SYNC_NO_TIMEOUT) {
        if (clock_gettime(CLOCK_MONOTONIC, &deadline) != 0) {
            return VESPER_SYNC_WAIT_WOKEN;
        }
        uint64_t add_sec = timeout_ns / VESPER_SYNC_NS_PER_SEC;
        uint64_t add_nsec = timeout_ns % VESPER_SYNC_NS_PER_SEC;
        uint64_t total_nsec = (uint64_t)deadline.tv_nsec + add_nsec;
        if (total_nsec >= VESPER_SYNC_NS_PER_SEC) {
            add_sec += 1u;
            total_nsec -= VESPER_SYNC_NS_PER_SEC;
        }
        if (add_sec > (uint64_t)INT64_MAX - (uint64_t)deadline.tv_sec) {
            deadline.tv_sec = (time_t)INT64_MAX;
            deadline.tv_nsec = (long)(VESPER_SYNC_NS_PER_SEC - 1u);
        } else {
            deadline.tv_sec += (time_t)add_sec;
            deadline.tv_nsec = (long)total_nsec;
        }
        deadline_ptr = &deadline;
    }

    for (;;) {
        long rc = syscall(
            SYS_futex,
            (uint32_t *)&bucket->epoch,
            FUTEX_WAIT_BITSET_PRIVATE,
            expected_epoch,
            deadline_ptr,
            NULL,
            FUTEX_BITSET_MATCH_ANY
        );
        if (rc == 0) {
            return VESPER_SYNC_WAIT_WOKEN;
        }
        int err = errno;
        if (err == EAGAIN) {
            return VESPER_SYNC_WAIT_VALUE_MISMATCH;
        }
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
    long rc = syscall(
        SYS_futex,
        (uint32_t *)&bucket->epoch,
        FUTEX_WAKE_PRIVATE,
        1,
        NULL,
        NULL,
        0
    );
    return rc > 0 ? (uint32_t)rc : 0u;
}

uint32_t vesper_sync_park_wake_all(uint64_t key) {
    struct vesper_sync_bucket *bucket = &g_vesper_sync_buckets[vesper_sync_bucket_index(key)];
    atomic_fetch_add_explicit(&bucket->epoch, 1u, memory_order_seq_cst);
    long rc = syscall(
        SYS_futex,
        (uint32_t *)&bucket->epoch,
        FUTEX_WAKE_PRIVATE,
        INT_MAX,
        NULL,
        NULL,
        0
    );
    return rc > 0 ? (uint32_t)rc : 0u;
}

void vesper_sync_spin_hint(void) {
    vesper_sync_cpu_pause_impl();
}
