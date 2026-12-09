#include <stdint.h>
#include <stdlib.h>

enum { OPENED, CLOSED, RELEASED };
static uint64_t counts[3];

uint64_t *res_open(uint64_t n) {
    uint64_t *p = malloc(sizeof *p);
    *p = n;
    counts[OPENED]++;
    return p;
}
uint64_t *res_maybe(uint64_t n) { return n == 0 ? NULL : res_open(n); }
uint64_t res_read(const uint64_t *p) { return *p + 100; }
uint64_t res_close(uint64_t *p) {
    uint64_t n = *p;
    free(p);
    counts[CLOSED]++;
    return n;
}
void res_release(uint64_t *p) {
    free(p);
    counts[RELEASED]++;
}
uint64_t res_stat(uint64_t which) { return which < 3 ? counts[which] : 0; }
void res_reset(void) { counts[OPENED] = counts[CLOSED] = counts[RELEASED] = 0; }
