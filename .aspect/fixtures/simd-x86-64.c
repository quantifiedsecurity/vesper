/* Scalar oracle for the Linux x86-64 Baseline128 scanner's C ABI. */
#define _GNU_SOURCE
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

extern uint64_t vesper_simd_scan_baseline128_v1(
    const uint8_t *input, uint64_t length, uint8_t delimiter, uint8_t *xor_out);

enum {
    MAPPING_PAGES = 3,
    MAX_GUARDED_LENGTH = 97,
    PATTERN_MULTIPLIER = 131,
    PATTERN_OFFSET = 7,
    LONG_INPUT_BYTES = 131120,
    UNALIGNED_OFFSETS = 32,
};

struct GuardedPage {
    uint8_t *base;
    uint8_t *page;
};

static struct GuardedPage guarded_page(size_t page_size) {
    void *base = mmap(NULL, MAPPING_PAGES * page_size, PROT_NONE,
                     MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (base == MAP_FAILED) {
        perror("mmap");
        exit(EXIT_FAILURE);
    }
    uint8_t *page = (uint8_t *)base + page_size;
    if (mprotect(page, page_size, PROT_READ | PROT_WRITE) != 0) {
        perror("mprotect");
        exit(EXIT_FAILURE);
    }
    return (struct GuardedPage){.base = base, .page = page};
}

static void fill_pattern(uint8_t *data, size_t length) {
    for (size_t i = 0; i < length; ++i) {
        data[i] = (uint8_t)(i * PATTERN_MULTIPLIER + PATTERN_OFFSET);
    }
}

static void check_scan(
    const uint8_t *data, size_t length, uint8_t delimiter, uint8_t *output) {
    uint64_t matches = 0;
    uint8_t xor = 0;
    for (size_t i = 0; i < length; ++i) {
        matches += data[i] == delimiter;
        xor ^= data[i];
    }
    *output = (uint8_t)(xor + 1);
    uint64_t actual_matches =
        vesper_simd_scan_baseline128_v1(data, length, delimiter, output);
    if (actual_matches != matches || *output != xor) {
        fprintf(stderr,
                "length=%zu delimiter=%u expected (%" PRIu64 ", %u), got (%" PRIu64 ", %u)\n",
                length, (unsigned)delimiter, matches, (unsigned)xor,
                actual_matches, (unsigned)*output);
        exit(EXIT_FAILURE);
    }
}

int main(void) {
    if (!__builtin_cpu_supports("sse3") || !__builtin_cpu_supports("ssse3") ||
        !__builtin_cpu_supports("sse4.1") || !__builtin_cpu_supports("sse4.2")) {
        fputs("Host lacks Baseline128 x86-64 features\n", stderr);
        return EXIT_FAILURE;
    }
    const long page_query = sysconf(_SC_PAGESIZE);
    if (page_query < MAX_GUARDED_LENGTH || (uintmax_t)page_query > SIZE_MAX / MAPPING_PAGES) {
        fputs("Cannot allocate a guarded input page\n", stderr);
        return EXIT_FAILURE;
    }
    const size_t page_size = (size_t)page_query;
    const struct GuardedPage input = guarded_page(page_size);
    const struct GuardedPage output = guarded_page(page_size);
    uint8_t *last_output_byte = output.page + page_size - 1;
    fill_pattern(input.page, page_size);
    if (mprotect(input.page, page_size, PROT_READ) != 0) {
        perror("mprotect");
        return EXIT_FAILURE;
    }

    for (size_t length = 0; length <= MAX_GUARDED_LENGTH; ++length) {
        for (unsigned delimiter = 0; delimiter <= UINT8_MAX; ++delimiter) {
            check_scan(input.page, length, (uint8_t)delimiter, output.page);
            /* An empty slice here starts inside the inaccessible page. */
            check_scan(input.page + page_size - length, length,
                       (uint8_t)delimiter, last_output_byte);
        }
    }

    uint8_t *long_input = malloc(LONG_INPUT_BYTES);
    if (long_input == NULL) {
        perror("malloc");
        return EXIT_FAILURE;
    }
    fill_pattern(long_input, LONG_INPUT_BYTES);
    const size_t lengths[] = {65535, 65536, 65537, 131089};
    const uint8_t delimiters[] = {0, 7, 255};
    for (size_t offset = 0; offset < UNALIGNED_OFFSETS; ++offset) {
        for (size_t i = 0; i < sizeof(lengths) / sizeof(*lengths); ++i) {
            for (size_t d = 0; d < sizeof(delimiters) / sizeof(*delimiters); ++d) {
                check_scan(long_input + offset, lengths[i], delimiters[d], last_output_byte);
            }
        }
    }
    memset(long_input, PATTERN_OFFSET, LONG_INPUT_BYTES);
    check_scan(long_input, LONG_INPUT_BYTES, PATTERN_OFFSET, output.page);
    free(long_input);
    if (munmap(input.base, MAPPING_PAGES * page_size) != 0 ||
        munmap(output.base, MAPPING_PAGES * page_size) != 0) {
        perror("munmap");
        return EXIT_FAILURE;
    }
    puts("x86-64 SIMD scanner: guard-page and long-input comparisons passed");
    return EXIT_SUCCESS;
}
