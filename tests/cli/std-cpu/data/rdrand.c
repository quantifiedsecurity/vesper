/* Detect RDRAND independently before running a generated RDRAND call. */
#include <cpuid.h>

enum { feature_leaf = 1, rdrand_bit = 30 };
enum result { absent, present, probe_error };

int main(void) {
    unsigned eax, ebx, ecx, edx;
    if (!__get_cpuid(feature_leaf, &eax, &ebx, &ecx, &edx))
        return probe_error;
    return (ecx & (1u << rdrand_bit)) ? present : absent;
}
