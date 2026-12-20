#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdint.h>
#ifdef _MSC_VER
#include <intrin.h>
#endif

#include "sync-common.h"

typedef BOOL(WINAPI *vesper_wait_on_address_fn)(
    volatile VOID *Address,
    PVOID CompareAddress,
    SIZE_T AddressSize,
    DWORD dwMilliseconds
);
typedef VOID(WINAPI *vesper_wake_by_address_fn)(PVOID Address);

#ifdef _MSC_VER
__declspec(align(64))
#else
__attribute__((aligned(64)))
#endif
struct vesper_sync_bucket {
    volatile LONG epoch;
};

static struct vesper_sync_bucket g_vesper_sync_buckets[VESPER_SYNC_BUCKET_COUNT];
static volatile LONG64 g_vesper_sync_next_key = 1;

static INIT_ONCE g_vesper_sync_init_once = INIT_ONCE_STATIC_INIT;
static vesper_wait_on_address_fn g_wait_on_address = NULL;
static vesper_wake_by_address_fn g_wake_single = NULL;
static vesper_wake_by_address_fn g_wake_all = NULL;

static BOOL CALLBACK vesper_sync_resolve_synch_apis(PINIT_ONCE once, PVOID param, PVOID *ctx) {
    (void)once;
    (void)param;
    (void)ctx;
    HMODULE mod = LoadLibraryA("api-ms-win-core-synch-l1-2-0.dll");
    if (mod != NULL) {
        g_wait_on_address = (vesper_wait_on_address_fn)(void *)GetProcAddress(mod, "WaitOnAddress");
        g_wake_single = (vesper_wake_by_address_fn)(void *)GetProcAddress(mod, "WakeByAddressSingle");
        g_wake_all = (vesper_wake_by_address_fn)(void *)GetProcAddress(mod, "WakeByAddressAll");
    }
    return TRUE;
}

static void vesper_sync_ensure_init(void) {
    InitOnceExecuteOnce(&g_vesper_sync_init_once, vesper_sync_resolve_synch_apis, NULL, NULL);
}

uint64_t vesper_sync_alloc_key(void) {
    return (uint64_t)InterlockedIncrement64(&g_vesper_sync_next_key);
}

uint32_t vesper_sync_park_epoch(uint64_t key) {
    struct vesper_sync_bucket *bucket = &g_vesper_sync_buckets[vesper_sync_bucket_index(key)];
    return (uint32_t)InterlockedCompareExchange(&bucket->epoch, 0, 0);
}

uint32_t vesper_sync_park_wait(uint64_t key, uint32_t expected_epoch, uint64_t timeout_ns) {
    vesper_sync_ensure_init();
    struct vesper_sync_bucket *bucket = &g_vesper_sync_buckets[vesper_sync_bucket_index(key)];
    LONG expected = (LONG)expected_epoch;

    DWORD timeout_ms = INFINITE;
    if (timeout_ns != VESPER_SYNC_NO_TIMEOUT) {
        if (timeout_ns == 0u) {
            timeout_ms = 0u;
        } else {
            uint64_t rounded_ms = (timeout_ns + (VESPER_SYNC_NS_PER_MS - 1u)) / VESPER_SYNC_NS_PER_MS;
            timeout_ms = (rounded_ms >= (uint64_t)INFINITE) ? (INFINITE - 1u) : (DWORD)rounded_ms;
        }
    }

    if (g_wait_on_address != NULL) {
        BOOL ok = g_wait_on_address(&bucket->epoch, &expected, sizeof(LONG), timeout_ms);
        if (ok) {
            return VESPER_SYNC_WAIT_WOKEN;
        }
        DWORD err = GetLastError();
        if (err == ERROR_TIMEOUT) {
            return VESPER_SYNC_WAIT_TIMED_OUT;
        }
        return VESPER_SYNC_WAIT_WOKEN;
    }

    if ((uint32_t)InterlockedCompareExchange(&bucket->epoch, 0, 0) != expected_epoch) {
        return VESPER_SYNC_WAIT_VALUE_MISMATCH;
    }
    if (timeout_ms == 0u) {
        return VESPER_SYNC_WAIT_TIMED_OUT;
    }
    SwitchToThread();
    return VESPER_SYNC_WAIT_WOKEN;
}

uint32_t vesper_sync_park_wake_one(uint64_t key) {
    vesper_sync_ensure_init();
    struct vesper_sync_bucket *bucket = &g_vesper_sync_buckets[vesper_sync_bucket_index(key)];
    InterlockedIncrement(&bucket->epoch);
    if (g_wake_single != NULL) {
        g_wake_single((PVOID)&bucket->epoch);
        return 1u;
    }
    return 0u;
}

uint32_t vesper_sync_park_wake_all(uint64_t key) {
    vesper_sync_ensure_init();
    struct vesper_sync_bucket *bucket = &g_vesper_sync_buckets[vesper_sync_bucket_index(key)];
    InterlockedIncrement(&bucket->epoch);
    if (g_wake_all != NULL) {
        g_wake_all((PVOID)&bucket->epoch);
        return 1u;
    }
    return 0u;
}

void vesper_sync_spin_hint(void) {
    vesper_sync_cpu_pause_impl();
}
