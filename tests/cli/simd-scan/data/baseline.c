/* Independent host check for the native scanner. The compiler under test
 * must refuse unsupported hosts before opening the input file. */
#include <stdint.h>
#if defined(__aarch64__) && defined(__linux__)
#include <sys/auxv.h>
#include <asm/hwcap.h>
#elif defined(__aarch64__) && defined(__APPLE__)
#include <sys/sysctl.h>
#endif

enum support { available, missing_features, unsupported_host, probe_error };

int main(void) {
#if UINTPTR_MAX != UINT64_MAX
    return unsupported_host;
#elif defined(__x86_64__)
    return __builtin_cpu_supports("sse3") && __builtin_cpu_supports("ssse3")
        && __builtin_cpu_supports("sse4.1") && __builtin_cpu_supports("sse4.2")
        ? available : missing_features;
#elif defined(__aarch64__) && defined(__linux__)
    return (getauxval(AT_HWCAP) & HWCAP_ASIMD) ? available : missing_features;
#elif defined(__aarch64__) && defined(__APPLE__)
    int neon = 0;
    size_t length = sizeof(neon);
    if (sysctlbyname("hw.optional.neon", &neon, &length, 0, 0) != 0)
        return probe_error;
    return neon ? available : missing_features;
#elif defined(__aarch64__) && defined(__ARM_NEON)
    return available;
#else
    return unsupported_host;
#endif
}
