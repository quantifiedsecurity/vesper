// Link one SH7 object per process. The instrumented wrapper and its hidden
// data symbol come from that object, including the argument and result stubs.
#include <inttypes.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

// packages/vesper-backend-checks/src/coverage.ves, CoverageBuffer.
enum {
    MAX_ARGS = 32,
    MAX_CMP_LOG = 1024,
    EDGE_SLOTS = 8192,
    STACK_BUDGET = 512 * 1024,
    DRAW_TIMEOUT_SECONDS = 5,
    DRAW_HEADER_WORDS = 2
};

struct comparison {
    uint64_t site, lhs, rhs;
};
struct coverage {
    uint64_t previous, comparisons, fuel, exhausted, stack_hit, stack_limit, result;
    uint64_t args[MAX_ARGS];
    // The final slot receives writes after the log fills.
    struct comparison log[MAX_CMP_LOG + 1];
    uint64_t edges[EDGE_SLOTS];
};

// The test reads BUFFER_BYTES from this object's ELF symbol table.
_Static_assert(sizeof(struct coverage) == BUFFER_BYTES, "unexpected coverage buffer size");
extern struct coverage __vesper_fuzz_buffer;
extern int64_t __vesper_fuzz_case(void);

static void report(const struct coverage *b, int64_t status) {
    printf("{\"status\":%" PRId64 ",\"result\":%" PRIu64 ",\"exhausted\":%" PRIu64
           ",\"stack\":%" PRIu64 ",\"feed\":[", status, b->result, b->exhausted, b->stack_hit);
    const char *separator = "";
    for (unsigned slot = 0; slot < EDGE_SLOTS; slot++) {
        if (b->edges[slot]) {
            printf("%s[%u,%" PRIu64 "]", separator, slot, b->edges[slot]);
            separator = ",";
        }
    }
    for (uint64_t i = 0; i < b->comparisons; i++) {
        const struct comparison *c = &b->log[i];
        printf("%s[%" PRIu64 ",%" PRIu64 ",%" PRIu64 "]", separator, c->site, c->lhs, c->rhs);
        separator = ",";
    }
    puts("]}");
}

int main(void) {
    struct coverage *b = &__vesper_fuzz_buffer;
    uint64_t fuel, arity;
    int n;
    while ((n = scanf("%" SCNu64 " %" SCNu64, &fuel, &arity)) != EOF) {
        if (n != DRAW_HEADER_WORDS || arity > MAX_ARGS) {
            return 1;
        }
        memset(b, 0, sizeof(*b));
        for (uint64_t i = 0; i < arity; i++) {
            if (scanf("%" SCNu64, &b->args[i]) != 1) {
                return 1;
            }
        }
        b->fuel = fuel;
        b->stack_limit = (uintptr_t)&fuel - STACK_BUDGET;
        alarm(DRAW_TIMEOUT_SECONDS);
        int64_t status = __vesper_fuzz_case();
        alarm(0);
        // These straight-line targets cannot legitimately saturate the log.
        if (b->comparisons > MAX_CMP_LOG || b->exhausted > 1 || b->stack_hit > b->exhausted) {
            return 1;
        }
        report(b, status);
    }
    return ferror(stdin) || fflush(stdout) != 0;
}
