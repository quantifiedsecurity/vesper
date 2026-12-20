// The guest allocates two leaf boxes on each of four calls. Only calls
// from the linked object are wrapped, never allocations inside libc.
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>

enum { BOXES_PER_CALL = 2, CALLS = 4, EXPECTED = BOXES_PER_CALL * CALLS };
static void *live[EXPECTED];
static size_t allocated;
static size_t released;

extern void *__real_calloc(size_t, size_t);
extern void __real_free(void *);
extern int __real_main(void);

void *__wrap_calloc(size_t count, size_t size) {
    void *p = __real_calloc(count, size);
    if (!p || allocated >= EXPECTED) abort();
    live[allocated++] = p;
    return p;
}

void __wrap_free(void *p) {
    if (!p) return;
    for (size_t i = 0; i < allocated; ++i) {
        if (live[i] == p) {
            live[i] = NULL;
            released++;
            __real_free(p);
            return;
        }
    }
    abort();
}

int __wrap_main(void) {
    int result = __real_main();
    fprintf(stderr, "boxes allocated=%zu freed=%zu\n", allocated, released);
    if (allocated != EXPECTED || released != allocated) abort();
    return result;
}
