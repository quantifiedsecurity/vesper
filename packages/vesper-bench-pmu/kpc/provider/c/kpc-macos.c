/*
 * Static C wrapper for `@vesper/bench-kpc` over macOS's private kperf
 * framework (`dlopen`/`dlsym` of the six `kpc_*` symbols) and the POSIX
 * helpers used by `src-macos/lib.ves`.
 */
#include <dlfcn.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

typedef uint32_t (*kpc_get_counter_count_fn)(uint32_t mask);
typedef uint32_t (*kpc_get_counting_fn)(void);
typedef uint32_t (*kpc_get_thread_counting_fn)(void);
typedef int (*kpc_set_counting_fn)(uint32_t mask);
typedef int (*kpc_set_thread_counting_fn)(uint32_t mask);
typedef int (*kpc_get_thread_counters_fn)(uint32_t tid, uint32_t count, uint64_t *buf);

static const char KPC_FRAMEWORK_PATH[] =
    "/System/Library/PrivateFrameworks/kperf.framework/kperf";
static const char SYM_GET_COUNTER_COUNT[] = "kpc_get_counter_count";
static const char SYM_GET_COUNTING[] = "kpc_get_counting";
static const char SYM_GET_THREAD_COUNTING[] = "kpc_get_thread_counting";
static const char SYM_SET_COUNTING[] = "kpc_set_counting";
static const char SYM_SET_THREAD_COUNTING[] = "kpc_set_thread_counting";
static const char SYM_GET_THREAD_COUNTERS[] = "kpc_get_thread_counters";

enum {
    KPC_STATUS_OK = 0,
    KPC_STATUS_LIBRARY = 1,
    KPC_STATUS_SYMBOL = 2,
    KPC_STATUS_ROOT = 3,
    KPC_STATUS_COUNT = 4,
    KPC_STATUS_SET_COUNTING = 5,
    KPC_STATUS_SET_THREAD_COUNTING = 6,
    KPC_STATUS_READ = 7,
};

enum {
    KPC_ROOT_UID = 0,
    KPC_CLASS_FIXED_MASK = 1u,
    KPC_CURRENT_THREAD = 0u,
    KPC_MIN_FIXED_COUNTERS = 2u,
    KPC_MAX_COUNTERS = 32u,
    KPC_FIXED_CORE_CYCLES = 0u,
    KPC_FIXED_INSTRUCTIONS = 1u,
};

static const uint64_t KPC_NANOS_PER_SECOND = UINT64_C(1000000000);
static const int32_t KPC_ERR = -1;

struct vesper_kpc_handle {
    void *dl_handle;
    kpc_get_counting_fn get_counting;
    kpc_get_thread_counting_fn get_thread_counting;
    kpc_set_counting_fn set_counting;
    kpc_set_thread_counting_fn set_thread_counting;
    kpc_get_thread_counters_fn get_thread_counters;
    uint32_t fixed;
    uint32_t old_classes;
    uint32_t old_thread_classes;
    uint64_t counters[KPC_MAX_COUNTERS];
};

static int vesper_kpc_load_sym(void *dl, const char *name, void *out_fn)
{
    void *sym = dlsym(dl, name);
    if (sym == NULL) {
        return KPC_ERR;
    }
    memcpy(out_fn, &sym, sizeof(sym));
    return 0;
}

static void vesper_kpc_restore_and_free(struct vesper_kpc_handle *h)
{
    (void)h->set_thread_counting(h->old_thread_classes);
    (void)h->set_counting(h->old_classes);
    (void)dlclose(h->dl_handle);
    free(h);
}

uint64_t vesper_kpc_open(uint32_t *out_status)
{
    if (out_status == NULL) {
        return 0;
    }
    *out_status = KPC_STATUS_OK;

    void *dl = dlopen(KPC_FRAMEWORK_PATH, RTLD_LAZY);
    if (dl == NULL) {
        *out_status = KPC_STATUS_LIBRARY;
        return 0;
    }

    kpc_get_counter_count_fn get_counter_count = NULL;
    kpc_get_counting_fn get_counting = NULL;
    kpc_get_thread_counting_fn get_thread_counting = NULL;
    kpc_set_counting_fn set_counting = NULL;
    kpc_set_thread_counting_fn set_thread_counting = NULL;
    kpc_get_thread_counters_fn get_thread_counters = NULL;

    if (vesper_kpc_load_sym(dl, SYM_GET_COUNTER_COUNT, &get_counter_count) != 0 ||
        vesper_kpc_load_sym(dl, SYM_GET_COUNTING, &get_counting) != 0 ||
        vesper_kpc_load_sym(dl, SYM_GET_THREAD_COUNTING, &get_thread_counting) != 0 ||
        vesper_kpc_load_sym(dl, SYM_SET_COUNTING, &set_counting) != 0 ||
        vesper_kpc_load_sym(dl, SYM_SET_THREAD_COUNTING, &set_thread_counting) != 0 ||
        vesper_kpc_load_sym(dl, SYM_GET_THREAD_COUNTERS, &get_thread_counters) != 0) {
        *out_status = KPC_STATUS_SYMBOL;
        (void)dlclose(dl);
        return 0;
    }

    if (geteuid() != KPC_ROOT_UID) {
        *out_status = KPC_STATUS_ROOT;
        (void)dlclose(dl);
        return 0;
    }

    uint32_t fixed = get_counter_count(KPC_CLASS_FIXED_MASK);
    if (fixed < KPC_MIN_FIXED_COUNTERS || fixed > KPC_MAX_COUNTERS) {
        *out_status = KPC_STATUS_COUNT;
        (void)dlclose(dl);
        return 0;
    }

    struct vesper_kpc_handle *h =
        (struct vesper_kpc_handle *)calloc(1, sizeof(struct vesper_kpc_handle));
    if (h == NULL) {
        *out_status = KPC_STATUS_READ;
        (void)dlclose(dl);
        return 0;
    }

    h->dl_handle = dl;
    h->get_counting = get_counting;
    h->get_thread_counting = get_thread_counting;
    h->set_counting = set_counting;
    h->set_thread_counting = set_thread_counting;
    h->get_thread_counters = get_thread_counters;
    h->fixed = fixed;
    h->old_classes = get_counting();
    h->old_thread_classes = get_thread_counting();

    if (h->set_counting(h->old_classes | KPC_CLASS_FIXED_MASK) != 0) {
        *out_status = KPC_STATUS_SET_COUNTING;
        vesper_kpc_restore_and_free(h);
        return 0;
    }

    if (h->set_thread_counting(h->old_thread_classes | KPC_CLASS_FIXED_MASK) != 0) {
        *out_status = KPC_STATUS_SET_THREAD_COUNTING;
        vesper_kpc_restore_and_free(h);
        return 0;
    }

    if (h->get_thread_counters(KPC_CURRENT_THREAD, h->fixed, h->counters) != 0) {
        *out_status = KPC_STATUS_READ;
        vesper_kpc_restore_and_free(h);
        return 0;
    }

    return (uint64_t)(uintptr_t)h;
}

int32_t vesper_kpc_read(uint64_t raw_handle, uint64_t *out_cycles, uint64_t *out_instructions)
{
    if (raw_handle == 0 || out_cycles == NULL || out_instructions == NULL) {
        return KPC_ERR;
    }
    struct vesper_kpc_handle *h = (struct vesper_kpc_handle *)(uintptr_t)raw_handle;
    if (h->get_thread_counters(KPC_CURRENT_THREAD, h->fixed, h->counters) != 0) {
        return KPC_ERR;
    }
    *out_cycles = h->counters[KPC_FIXED_CORE_CYCLES];
    *out_instructions = h->counters[KPC_FIXED_INSTRUCTIONS];
    return 0;
}

int32_t vesper_kpc_close(uint64_t raw_handle)
{
    if (raw_handle == 0) {
        return 0;
    }
    struct vesper_kpc_handle *h = (struct vesper_kpc_handle *)(uintptr_t)raw_handle;
    int restored_thread = h->set_thread_counting(h->old_thread_classes);
    int restored_all = h->set_counting(h->old_classes);
    int closed = dlclose(h->dl_handle);
    free(h);
    return (restored_thread == 0 && restored_all == 0 && closed == 0) ? 0 : KPC_ERR;
}

uint64_t vesper_kpc_pthread_self(void)
{
    return (uint64_t)(uintptr_t)pthread_self();
}

int32_t vesper_kpc_monotonic_nanos(uint64_t *out_nanos)
{
    if (out_nanos == NULL) {
        return KPC_ERR;
    }
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) {
        return KPC_ERR;
    }
    *out_nanos = (uint64_t)ts.tv_sec * KPC_NANOS_PER_SECOND + (uint64_t)ts.tv_nsec;
    return 0;
}
