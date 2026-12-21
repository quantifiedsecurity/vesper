/* Calls the warmed ring cycles of the library built from src/lib.ves and reads
 * its allocation counters (`vesper build --lib --alloc-stats`). Run by
 * `aspect acceptance test-nexus-ring-alloc`. */
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>

uint64_t vesper_ring_alloc_ring_steady(uint64_t cycles);
uint64_t vesper_alloc_stats_allocations(void);
uint64_t vesper_alloc_stats_reallocations(void);

#define MEASURED_CYCLES UINT64_C(10000)

static uint64_t acquired(void) {
    return vesper_alloc_stats_allocations() + vesper_alloc_stats_reallocations();
}

/* The allocations of one run that warms the rings and then runs `cycles`. */
static int run(uint64_t cycles, uint64_t *count) {
    uint64_t before = acquired();
    uint64_t failed = vesper_ring_alloc_ring_steady(cycles);
    *count = acquired() - before;
    return failed == 0;
}

int main(void) {
    uint64_t warm = 0;
    uint64_t steady = 0;
    if (!run(0, &warm) || !run(MEASURED_CYCLES, &steady)) {
        fprintf(stderr, "a ring cycle gave the wrong records\n");
        return 1;
    }
    printf("warmup: %" PRIu64 " allocations, with %" PRIu64 " more cycles: %" PRIu64 "\n",
           warm, MEASURED_CYCLES, steady);
    /* Registering the filters allocates, so zero means the counters are off. */
    if (warm == 0 || steady != warm) {
        fprintf(stderr, "the warmed ring cycles allocated\n");
        return 1;
    }
    return 0;
}
