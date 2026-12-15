// Linked with one SH7 object. Run each draw in its own process, so a
// trap or a hung batch target cannot terminate the compiler session.
// The Vesper parent supplies the layout constants from backend-checks.
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

extern uint64_t __vesper_fuzz_buffer[BUFFER_WORDS];
extern int64_t __vesper_fuzz_case(void);

enum { FUEL_ARG = 1, FIRST_INPUT = 2, DECIMAL = 10, STACK_BYTES = 512 * 1024 };

static int emit(uint64_t word) {
    return fwrite(&word, sizeof word, 1, stdout) == 1;
}

int main(int argc, char **argv) {
    if (argc < FIRST_INPUT || argc - FIRST_INPUT > MAX_ARGS) return EXIT_FAILURE;
#ifdef _WIN32
    if (_setmode(_fileno(stdout), _O_BINARY) == -1) return EXIT_FAILURE;
#endif
    uint64_t *buffer = __vesper_fuzz_buffer;
    buffer[FUEL] = strtoull(argv[FUEL_ARG], NULL, DECIMAL);
    buffer[STACK_LIMIT] = (uintptr_t)&buffer - STACK_BYTES;
    for (int i = FIRST_INPUT; i < argc; ++i) {
        buffer[ARGS + i - FIRST_INPUT] = strtoull(argv[i], NULL, DECIMAL);
    }
    // Only transmit occupied words, in index order. The image starts
    // with zero-filled storage, including the edge map and comparison log.
    if (!emit((uint64_t)__vesper_fuzz_case())) return EXIT_FAILURE;
    for (size_t i = 0; i < BUFFER_WORDS; ++i) {
        if (buffer[i] && (!emit(i) || !emit(buffer[i]))) return EXIT_FAILURE;
    }
    return fflush(stdout) == 0 ? EXIT_SUCCESS : EXIT_FAILURE;
}
