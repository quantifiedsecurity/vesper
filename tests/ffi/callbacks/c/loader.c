#include <stdint.h>
#include <string.h>

static uint64_t add(uint64_t a, uint64_t b) { return a + b; }
static uint64_t scale(uint64_t x, uint32_t by) { return x * by; }

/* lookup(name): the address of `add` or `scale`, or NULL. */
void *lookup(const char *name) {
    if (strcmp(name, "add") == 0) return (void *)add;
    if (strcmp(name, "scale") == 0) return (void *)scale;
    return NULL;
}

/* apply(f, x): C calling a pointer Vesper handed back. */
uint64_t apply(uint64_t (*f)(uint64_t, uint64_t), uint64_t x) { return f(x, x); }
