#include <assert.h>
#include <stdatomic.h>
#include <stdint.h>
#include <string.h>

struct Header { uint64_t len, cap; void *data; };
extern _Atomic uint64_t vesper_seq_live;
extern uint64_t vesper_seq_make(uint64_t cap, uint64_t stride);
extern uint64_t vesper_seq_grow(uint64_t handle, uint64_t stride, uint64_t needed);
extern uint64_t vesper_seq_free(uint64_t handle);
extern uint64_t vesper_str_push_char(uint64_t owner, uint64_t scalar);
extern uint64_t vesper_str_release(uint64_t owner);

int main(void) {
    const uint64_t stride = sizeof(uint64_t);
    uint64_t handle = vesper_seq_make(1, stride);
    struct Header *sequence = (struct Header *)(uintptr_t)handle;
    assert(sequence->len == 0 && sequence->cap >= 1);
    ((uint64_t *)sequence->data)[0] = 42;
    sequence->len = 1;
    const uint64_t needed = sequence->cap + 1;
    assert(vesper_seq_grow(handle, stride, needed) == handle);
    assert(sequence->len == 1 && sequence->cap >= needed);
    assert(((uint64_t *)sequence->data)[0] == 42);
    assert(vesper_seq_free(handle) == 0 && vesper_seq_live == 0);

    struct Header text = {0};
    uint64_t owner = (uint64_t)(uintptr_t)&text;
    assert(vesper_str_push_char(owner, 0x20ac) == 1);
    static const unsigned char euro[] = {0xe2, 0x82, 0xac};
    assert(text.len == sizeof(euro) && memcmp(text.data, euro, sizeof(euro)) == 0);
    assert(vesper_str_release(owner) == 0 && vesper_seq_live == 0);
    return 0;
}
