// The C side of probe.vsys.
#include <errno.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include <sys/stat.h>

#define BYTE_WEIGHT 1000
/* `State::Done`. */
#define LAST_STATE 5

static uint64_t calls;

bool probe_not(bool b) {
    return !b;
}

/* `len * 1000 + sum of bytes` of a NUL-terminated string, times `scale`. */
uint64_t probe_len(const char *s, uint32_t scale) {
    calls++;
    uint64_t sum = 0;
    size_t len = strlen(s);
    for (size_t i = 0; i < len; i++) {
        sum += (unsigned char)s[i];
    }
    return ((uint64_t)len * BYTE_WEIGHT + sum) * scale;
}

uint64_t probe_calls(void) {
    return calls;
}

/* Looks `path` up and returns the error code it left (0 when found). */
uint32_t probe_stat(const char *path) {
    struct stat st;
    if (stat(path, &st) == 0) {
        return 0;
    }
    return (uint32_t)errno;
}

/* The opaque word of a handle the library promises is not NULL. */
void *probe_make(uint64_t v) {
    return (void *)(uintptr_t)v;
}

uint64_t probe_get(void *h) {
    return (uint64_t)(uintptr_t)h;
}

bool probe_flip(bool b) {
    return !b;
}

uint32_t probe_next(uint32_t state) {
    if (state == LAST_STATE) {
        errno = ERANGE;
    }
    return state + 1;
}
