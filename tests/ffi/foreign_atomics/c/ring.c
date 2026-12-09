// The C side of ring.vsys. `ring_new` returns a 64-byte aligned ring and
// starts a thread that, 15 ms later, stores the payload, raises the flag
// with release ordering and waits for the acknowledgement; `ring_free`
// joins it.
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define RING_BYTES 64u
#define PUBLISH_DELAY_NS 15000000L
#define PAYLOAD 0x123456789abcdef0ull
#define PUBLISHED 1u
#define ACKNOWLEDGED 2u

struct ring {
    _Atomic uint32_t flag;
    _Atomic uint32_t ack;
    _Atomic uint64_t payload;
};

static struct ring *the_ring;
static pthread_t producer;

static void *produce(void *arg) {
    struct ring *r = arg;
    struct timespec delay = {0, PUBLISH_DELAY_NS};
    nanosleep(&delay, NULL);
    atomic_store_explicit(&r->payload, PAYLOAD, memory_order_relaxed);
    atomic_store_explicit(&r->flag, PUBLISHED, memory_order_release);
    while (atomic_load_explicit(&r->ack, memory_order_acquire) != ACKNOWLEDGED) {
    }
    return NULL;
}

void *ring_new(size_t bytes) {
    if (bytes != RING_BYTES) {
        return (void *)-1;
    }
    the_ring = aligned_alloc(RING_BYTES, RING_BYTES);
    if (the_ring == NULL) {
        return (void *)-1;
    }
    memset(the_ring, 0, RING_BYTES);
    if (pthread_create(&producer, NULL, produce, the_ring) != 0) {
        free(the_ring);
        return (void *)-1;
    }
    return the_ring;
}

int32_t ring_free(void *ring, size_t len) {
    if (len != RING_BYTES || ring != the_ring) {
        return 1;
    }
    pthread_join(producer, NULL);
    free(the_ring);
    the_ring = NULL;
    return 0;
}

uint64_t check_addr(uint8_t *ptr, size_t len, uint64_t raw) {
    if (len != 64 || raw != (uint64_t)(uintptr_t)ptr) {
        return 0;
    }
    return raw;
}
