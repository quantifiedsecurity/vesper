#include <stddef.h>
#include <stdint.h>

uint64_t pinned_fill(uint8_t *data, size_t len, uint8_t byte) {
    for (size_t i = 0; i < len; i++) {
        data[i] = byte;
    }

    return len;
}

uint64_t pinned_sum(const uint8_t *data, size_t len) {
    uint64_t sum = 0;

    for (size_t i = 0; i < len; i++) {
        sum += data[i];
    }

    return sum;
}
