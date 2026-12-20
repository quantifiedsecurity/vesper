#include <stdint.h>

/* The next call changes the same borrowed storage. */
const uint16_t *wide_result(uint64_t which) {
    static uint16_t text[] = {0, 0x03bb, 0};
    static const uint16_t empty[] = {0};
    switch (which) {
        case 0: return 0;
        case 1: return empty;
        default:
            text[0] = (uint16_t)which;
            return text;
    }
}
