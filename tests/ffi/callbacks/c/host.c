#include <pthread.h>
#include <stdint.h>

static void (*handler)(int32_t);
static uint64_t total;

/* fold(f, n): f(f(..f(0, 1).., n-1), n), C calling a Vesper function it was lent. */
uint64_t fold(uint64_t (*f)(uint64_t, uint64_t), uint64_t n) {
    uint64_t acc = 0;
    for (uint64_t i = 1; i <= n; i++) acc = f(acc, i);
    return acc;
}

/* on_signal(h): keeps `h` (`retain`), as signal(2) does. */
int32_t on_signal(void (*h)(int32_t)) {
    handler = h;
    return 0;
}

static void *call_handler(void *sig) {
    handler((int32_t)(intptr_t)sig);
    return NULL;
}

/* raise_signal(sig): calls the kept handler later, from another thread. */
int32_t raise_signal(int32_t sig) {
    pthread_t thread;
    if (handler == NULL) return -1;
    if (pthread_create(&thread, NULL, call_handler, (void *)(intptr_t)sig) != 0) return -2;
    pthread_join(thread, NULL);
    return 0;
}

void bump(uint64_t by) { total += by; }
uint64_t bumped(void) { return total; }
