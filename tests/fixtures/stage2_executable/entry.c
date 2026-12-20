// ELF caller for the native entry ABI. Do not truncate a value to a
// process exit code or supply argc where the return buffer belongs.
#include <inttypes.h>
#include <stdio.h>
#include <string.h>

#if defined(RESULT_WORDS)
extern uint64_t __real_main(uint64_t *);
#elif defined(STRING)
struct string_header {
    uint64_t len, capacity;
    const uint8_t *data;
};
extern uint64_t __real_main(struct string_header *);
#elif defined(FLOAT)
extern double __real_main(void);
#elif defined(BOOL)
extern uint8_t __real_main(void);
#elif defined(WORD)
extern uint64_t __real_main(void);
#elif defined(UNIT)
extern void __real_main(void);
#else
#error Missing result type
#endif

int __wrap_main(void) {
#if defined(RESULT_WORDS)
    uint64_t result[RESULT_WORDS] = {0};
    printf("%016" PRIx64 "\n", __real_main(result));
    for (size_t i = 0; i < RESULT_WORDS; ++i)
        printf("%016" PRIx64 "\n", result[i]);
#elif defined(STRING)
    struct string_header result = {0};
    printf("%016" PRIx64 "\n", __real_main(&result));
    printf("%016" PRIx64 "\n", result.len);
    if (result.len)
        fwrite(result.data, 1, result.len, stdout);
#elif defined(FLOAT)
    double result = __real_main();
    uint64_t bits;
    memcpy(&bits, &result, sizeof bits);
    printf("%016" PRIx64 "\n", bits);
#elif defined(UNIT)
    __real_main();
#else
    printf("%016" PRIx64 "\n", (uint64_t)__real_main());
#endif
    return 0;
}
