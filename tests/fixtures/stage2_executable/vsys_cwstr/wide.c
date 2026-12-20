#include <stdint.h>

uint64_t cwstr_probe(const uint16_t *text) {
    if (text[0] == 0) {
        return 1;
    }

    return text[0] == 0x0041 && text[1] == 0x0100 && text[2] == 0 ? 42 : 0;
}
