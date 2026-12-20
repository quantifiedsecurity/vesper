#include <stdint.h>
#include <string.h>

static int valid_list(const char *const *packed) {
    return packed && packed[0] && packed[1] && packed[2] && !packed[3] &&
           strcmp(packed[0], "ab") == 0 && packed[1][0] == '\0' &&
           strcmp(packed[2], "cd") == 0;
}

uint64_t check_lists(const char *const *packed, const char *const *empty) {
    return empty && !empty[0] && valid_list(packed) ? 42 : 1;
}

uint16_t list_first(const char *const *packed, const char *name) {
    return valid_list(packed) && strcmp(name, "ok") == 0 ? UINT16_MAX : 2;
}

int32_t name_first(const char *name, const char *const *packed) {
    return valid_list(packed) && strcmp(name, "ok") == 0 ? INT32_MIN : 3;
}
