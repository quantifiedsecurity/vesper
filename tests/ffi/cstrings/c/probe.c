// The C side of probe.vsys and wprobe.vsys.
#include <stddef.h>
#include <stdint.h>
#include <string.h>

#define ARGV_LIMIT 64
#define STRING_UNIT 1000
#define NOT_TERMINATED 100000

/* 1000 per string plus its bytes, and 100000 if the array is not
 * NULL-terminated within 64 entries. */
uint64_t probe_argv(const char *const *argv) {
    uint64_t out = 0;
    for (int k = 0; k < ARGV_LIMIT; k++) {
        if (argv[k] == NULL) {
            return out;
        }
        out += STRING_UNIT + strlen(argv[k]);
    }
    return NOT_TERMINATED;
}

/* NULL, "hello" or "": strings the library keeps. */
const char *probe_str(uint64_t which) {
    switch (which) {
    case 1:
        return "hello";
    case 2:
        return "";
    default:
        return NULL;
    }
}

const uint16_t *probe_wstr(uint64_t which) {
    static const uint16_t hello[] = {104, 101, 108, 108, 111, 0};
    static const uint16_t empty[] = {0};
    switch (which) {
    case 1:
        return hello;
    case 2:
        return empty;
    default:
        return NULL;
    }
}

uint64_t check_wstr(const uint16_t *s) {
    size_t i = 0;
    uint64_t sum = 0;
    while (s[i] != 0) {
        sum += s[i];
        i++;
    }
    return (uint64_t)i * STRING_UNIT + sum;
}
