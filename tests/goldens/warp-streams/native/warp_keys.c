// A stand-in for the `vesper_warp_keys` library that `@vesper/warp` declares. The replay never
// mints or opens a token, so none of these is called; the unit-test engine only needs the
// library to load.
#include <stddef.h>
#include <stdint.h>

void vesper_warp_keys_random(uint8_t *out, size_t len) {
    (void)out;
    (void)len;
}

uint32_t vesper_warp_keys_seal(uint8_t *token, size_t len) {
    (void)token;
    (void)len;
    return 1;
}

uint32_t vesper_warp_keys_open(uint8_t *token, size_t len) {
    (void)token;
    (void)len;
    return 1;
}

void vesper_warp_keys_hmac16(const uint8_t *key, size_t key_len, const uint8_t *msg, size_t msg_len, uint8_t *tag, size_t tag_len) {
    (void)key;
    (void)key_len;
    (void)msg;
    (void)msg_len;
    (void)tag;
    (void)tag_len;
}
