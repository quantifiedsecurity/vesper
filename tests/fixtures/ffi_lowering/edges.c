#include <stdint.h>
#include <errno.h>

static unsigned live;
static uint32_t object;
void *edge_open(void) { ++live; return &object; }
int8_t edge_close(void *h) {
    if (live != 1 || h != &object) return 0;
    --live;
    return INT8_MIN;
}
uint32_t *edge_ptr(uint8_t kind) {
    if (kind == 0) return 0;
    if (kind == 1) return (uint32_t *)(uintptr_t)3;
    return &object;
}
int16_t edge_narrow(int8_t a, uint8_t b, int16_t c, uint16_t d, int32_t e,
                    uint32_t f, int8_t g, int16_t h, uint16_t *out) {
    if (a != INT8_MIN || b != UINT8_MAX || c != INT16_MIN || d != UINT16_MAX ||
        e != -100000 || f != UINT32_MAX || g != -1 || h != -99 || *out != 4) return 0;
    *out = UINT16_MAX;
    errno = ERANGE;
    return INT16_MIN;
}
/* A scanner must ignore these bytes in non-executable sections. */
const unsigned char data_only[] = {0x0f, 0x01, 0xef, 0x0f, 0xae, 0x28};
