#ifndef VESPER_STD_SYNC_COMMON_H
#define VESPER_STD_SYNC_COMMON_H

#include <stdint.h>

#define VESPER_SYNC_WAIT_WOKEN          0u
#define VESPER_SYNC_WAIT_TIMED_OUT      1u
#define VESPER_SYNC_WAIT_VALUE_MISMATCH 2u

#define VESPER_SYNC_NO_TIMEOUT          UINT64_MAX
#define VESPER_SYNC_BUCKET_COUNT        256u
#define VESPER_SYNC_BUCKET_MASK         (VESPER_SYNC_BUCKET_COUNT - 1u)
#define VESPER_SYNC_CACHE_LINE_BYTES    64u
#define VESPER_SYNC_KEY_HASH_MULT       0x9e3779b97f4a7c15ULL
#define VESPER_SYNC_KEY_HASH_SHIFT      56u
#define VESPER_SYNC_NS_PER_SEC          1000000000ULL
#define VESPER_SYNC_NS_PER_MS           1000000ULL

static inline uint32_t vesper_sync_bucket_index(uint64_t key) {
    return (uint32_t)((key * VESPER_SYNC_KEY_HASH_MULT) >> VESPER_SYNC_KEY_HASH_SHIFT) &
           VESPER_SYNC_BUCKET_MASK;
}

static inline void vesper_sync_cpu_pause_impl(void) {
#if defined(_MSC_VER) && (defined(_M_X64) || defined(_M_IX86))
    _mm_pause();
#elif defined(_MSC_VER) && defined(_M_ARM64)
    __yield();
#elif defined(__x86_64__) || defined(__i386__)
    __asm__ __volatile__("pause" ::: "memory");
#elif defined(__aarch64__) || defined(__arm__)
    __asm__ __volatile__("yield" ::: "memory");
#else
    __asm__ __volatile__("" ::: "memory");
#endif
}

#endif
