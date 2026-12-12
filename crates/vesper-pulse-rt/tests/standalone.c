// Standalone ABI v2 consumer. Link only the public archive and system
// libraries. The prefixes describe the fields used by a generated entry.
#include <stdint.h>

enum {
    ABI_VERSION = 2,
    OP_YIELD = 2,
    RESUME_VALUE = 0,
    COMPLETE = 0,
    ABI_VIOLATION = 3,
    EXPECTED_RESULT = 42
};

struct SlotPrefix {
    uint64_t identity;
};
struct Evidence {
    uint32_t version, count;
    const struct SlotPrefix *slots;
};
struct Park {
    uint64_t evidence;
    uint32_t op, flags;
    uint64_t arg0, arg1;
};
struct Resume {
    uint32_t kind, reserved;
    uint64_t value, data_base, evidence;
};
struct ContextPrefix {
    uint32_t magic, version, state, flags;
    uint64_t generation, fiber_id, saved_sp, scheduler_sp;
    const struct Evidence *evidence;
    uint64_t data_base, data_len;
    struct Park park;
    struct Resume resume;
    uint64_t entry, entry_arg, exit_status, result;
};

typedef uint64_t (*Entry)(struct ContextPrefix *, uint64_t);
extern const struct Resume *vesper_fiber_park(struct ContextPrefix *);
extern int32_t vesper_pulse_run_v2(Entry, uint32_t, uint32_t, uint32_t);
extern int32_t vesper_pulse_run_typed_v2(Entry, uint32_t, uint32_t, uint32_t,
                                         const uint8_t *, uint32_t);

static uint64_t yield_once(struct ContextPrefix *ctx, uint64_t arg) {
    (void)arg;
    if (ctx->version != ABI_VERSION || !ctx->evidence ||
        ctx->evidence->version != ABI_VERSION || ctx->evidence->count != 1)
        return ABI_VIOLATION;
    const uint64_t id = ctx->evidence->slots->identity;
    ctx->park = (struct Park){id, OP_YIELD, 0, 0, 0};
    const struct Resume *signal = vesper_fiber_park(ctx);
    if (!signal || signal->kind != RESUME_VALUE || signal->evidence != id)
        return ABI_VIOLATION;
    ctx->result = EXPECTED_RESULT;
    return COMPLETE;
}

int main(void) {
    static const uint8_t descriptor[] = "{\"result\":null,\"failures\":[]}";
    if (vesper_pulse_run_v2(yield_once, 0, 1, 0) != EXPECTED_RESULT)
        return 1;
    const int32_t result = vesper_pulse_run_typed_v2(
        yield_once, 0, 1, 0, descriptor, sizeof(descriptor) - 1);
    return result != EXPECTED_RESULT;
}
