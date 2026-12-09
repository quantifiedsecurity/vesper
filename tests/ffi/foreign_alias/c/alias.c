// The C side of alias.vsys: `map_fixed` returns the address it is given
// and `alias_base` is the address of a 64-byte, 16-aligned buffer the
// cases may map over (nothing here writes to it).
#include <stddef.h>
#include <stdint.h>

static _Alignas(16) uint32_t region[16];

uint64_t alias_base(void) {
    return (uint64_t)(uintptr_t)region;
}

void *map_fixed(uint64_t addr, size_t len) {
    (void)len;
    return (void *)(uintptr_t)addr;
}

int32_t unmap_fixed(void *ptr, size_t len) {
    (void)ptr;
    (void)len;
    return 0;
}

uint32_t touch_pin(uint32_t *ptr, size_t len) {
    (void)ptr;
    (void)len;
    return 0;
}
