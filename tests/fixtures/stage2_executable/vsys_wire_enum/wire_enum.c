#include <stdint.h>

#define QUIET_MODE UINT8_C(201)
#define LOUD_MODE UINT8_C(23)
#define HUGE_MODE UINT16_C(60100)
#define SMALL_MODE UINT16_C(303)
#define QUIET_HUGE_CODE UINT64_C(19)
#define LOUD_SMALL_CODE UINT64_C(22)
#define WRONG_DISCRIMINANT UINT64_C(0)

uint64_t wire_enums(uint8_t byte_mode, uint16_t wide_mode) {
    if (byte_mode == QUIET_MODE && wide_mode == HUGE_MODE) {
        return QUIET_HUGE_CODE;
    }
    if (byte_mode == LOUD_MODE && wide_mode == SMALL_MODE) {
        return LOUD_SMALL_CODE;
    }
    return WRONG_DISCRIMINANT;
}
