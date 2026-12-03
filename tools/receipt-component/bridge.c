/* Wasm64 Lean objects live in a memory lowered to 32 bits. The canonical
 * ABI supplies 32-bit offsets. Each lowered list transfers ownership. */
#include <lean/lean.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

extern void __wasm_call_ctors(void);
extern lean_object *initialize_VesperReceipt_KernelReceiptMain(uint8_t builtin);
extern uint8_t vesper_check_receipt(lean_object *, lean_object *, lean_object *);

static void initialize_ctors(void) {
    static bool ready;
    if (!ready) {
        __wasm_call_ctors();
        ready = true;
    }
}

/* Canonical lowering calls realloc before Lean's constructors, while the
 * component is prohibited from calling WASI. The WASI Preview 1 adapter
 * uses this allocator for its stack too. Reserve disjoint blocks with the
 * same process break as libc; sbrk in this target grows linear memory
 * directly. Cache released argument buffers for subsequent checks. */
enum { CANON_ALIGNMENT = 16, SIZE_CLASSES = 32 };
typedef struct Block {
    struct Block *next;
    size_t class_index;
} Block;
_Static_assert(sizeof(Block) == CANON_ALIGNMENT, "wasm64 block header");
static Block *free_blocks[SIZE_CLASSES];

static void release_list(uint32_t pointer) {
    Block *block = (Block *)(uintptr_t)pointer - 1;
    size_t i = block->class_index;
    block->next = free_blocks[i];
    free_blocks[i] = block;
}

__attribute__((export_name("cabi_realloc")))
uint32_t receipt_realloc(uint32_t pointer, uint32_t old_size, uint32_t alignment, uint32_t size) {
    if (!size) {
        if (old_size) release_list(pointer);
        return alignment;
    }
    if (alignment > CANON_ALIGNMENT) __builtin_trap();
    size_t i = 0, capacity = 1;
    while (capacity < size && i + 1 < SIZE_CLASSES) {
        ++i;
        capacity *= 2;
    }
    if (capacity < size) __builtin_trap();
    Block *block = free_blocks[i];
    if (block) {
        free_blocks[i] = block->next;
    } else {
        void *region = sbrk(capacity + sizeof(Block) + CANON_ALIGNMENT - 1);
        if (region == (void *)-1) __builtin_trap();
        block = (Block *)(((uintptr_t)region + CANON_ALIGNMENT - 1) & ~(uintptr_t)(CANON_ALIGNMENT - 1));
        block->class_index = i;
    }
    void *result = block + 1;
    if (old_size) {
        memcpy(result, (void *)(uintptr_t)pointer, old_size < size ? old_size : size);
        release_list(pointer);
    }
    return (uint32_t)(uintptr_t)result;
}

static lean_object *take_bytes(uint32_t pointer, uint32_t size) {
    lean_object *bytes = lean_alloc_sarray(sizeof(uint8_t), size, size);
    if (size) {
        void *input = (void *)(uintptr_t)pointer;
        memcpy(lean_sarray_cptr(bytes), input, size);
        release_list(pointer);
    }
    return bytes;
}

__attribute__((export_name("vesper:certificate/kernel@0.1.0#check")))
uint32_t receipt_check(uint32_t mp, uint32_t ms, uint32_t rp, uint32_t rs,
                       uint32_t pp, uint32_t ps) {
    static bool initialized;
    initialize_ctors();
    if (!initialized) {
        lean_object *status = initialize_VesperReceipt_KernelReceiptMain(1);
        if (!lean_io_result_is_ok(status)) __builtin_trap();
        lean_dec_ref(status);
        lean_io_mark_end_initialization();
        initialized = true;
    }
    return vesper_check_receipt(take_bytes(mp, ms), take_bytes(rp, rs), take_bytes(pp, ps));
}
