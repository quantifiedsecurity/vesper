// The `vesper_warp_keys` library that `@vesper/warp` declares, for the loopback checks. The token
// key is a process-wide AES-256-GCM key drawn from the OS on first use; the seal and open calls
// run on the vetted AEAD of `vesper_crypto_sys`, and `hmac16` is its HMAC-SHA-256 truncated to the
// output slice.
#include <stddef.h>
#include <stdint.h>
#include <string.h>

enum {
    KEYS_OK = 0,
    KEYS_FAILED = 1,
    CRYPTO_OK = 0,
    ALG_AES_256_GCM = 2,
    ALG_SHA256 = 1,
    KEY_LEN = 32,
    TOKEN_KIND_LEN = 1,
    NONCE_LEN = 12,
    TAG_LEN = 16,
    DIGEST_LEN = 32,
    TOKEN_MAX = 512,
};

typedef struct Aead Aead;

uint32_t vcr_random(uint8_t *out, size_t out_len);
Aead *vcr_aead_new(uint32_t alg, const uint8_t *key, size_t key_len);
uint32_t vcr_aead_seal(const Aead *a, const uint8_t *nonce, size_t nonce_len, uint8_t *buf, size_t buf_len,
                       uint64_t aad_len, uint64_t msg_len);
uint32_t vcr_aead_open(const Aead *a, const uint8_t *nonce, size_t nonce_len, uint8_t *buf, size_t buf_len,
                       uint64_t aad_len);
uint32_t vcr_hmac(uint32_t alg, const uint8_t *key, size_t key_len, const uint8_t *data, size_t data_len,
                  uint8_t *out, size_t out_len);

static Aead *token_key(void) {
    static Aead *key;
    if (key == NULL) {
        uint8_t bytes[KEY_LEN];
        if (vcr_random(bytes, sizeof bytes) != CRYPTO_OK) {
            return NULL;
        }
        key = vcr_aead_new(ALG_AES_256_GCM, bytes, sizeof bytes);
    }
    return key;
}

void vesper_warp_keys_random(uint8_t *out, size_t len) {
    (void)vcr_random(out, len);
}

// A token is the kind byte, the nonce, the body and the tag. The kind byte is the associated data,
// so the AEAD sees it, the body and the tag as one contiguous buffer.
uint32_t vesper_warp_keys_seal(uint8_t *token, size_t len) {
    Aead *key = token_key();
    if (key == NULL || len < TOKEN_KIND_LEN + NONCE_LEN + TAG_LEN || len > TOKEN_MAX) {
        return KEYS_FAILED;
    }
    size_t body = len - TOKEN_KIND_LEN - NONCE_LEN - TAG_LEN;
    uint8_t work[TOKEN_MAX];
    work[0] = token[0];
    memcpy(work + TOKEN_KIND_LEN, token + TOKEN_KIND_LEN + NONCE_LEN, body);
    if (vcr_aead_seal(key, token + TOKEN_KIND_LEN, NONCE_LEN, work, TOKEN_KIND_LEN + body + TAG_LEN, TOKEN_KIND_LEN,
                      body) != CRYPTO_OK) {
        return KEYS_FAILED;
    }
    memcpy(token + TOKEN_KIND_LEN + NONCE_LEN, work + TOKEN_KIND_LEN, body + TAG_LEN);
    return KEYS_OK;
}

uint32_t vesper_warp_keys_open(uint8_t *token, size_t len) {
    Aead *key = token_key();
    if (key == NULL || len < TOKEN_KIND_LEN + NONCE_LEN + TAG_LEN || len > TOKEN_MAX) {
        return KEYS_FAILED;
    }
    size_t body = len - TOKEN_KIND_LEN - NONCE_LEN - TAG_LEN;
    uint8_t work[TOKEN_MAX];
    work[0] = token[0];
    memcpy(work + TOKEN_KIND_LEN, token + TOKEN_KIND_LEN + NONCE_LEN, body + TAG_LEN);
    if (vcr_aead_open(key, token + TOKEN_KIND_LEN, NONCE_LEN, work, TOKEN_KIND_LEN + body + TAG_LEN,
                      TOKEN_KIND_LEN) != CRYPTO_OK) {
        return KEYS_FAILED;
    }
    memcpy(token + TOKEN_KIND_LEN + NONCE_LEN, work + TOKEN_KIND_LEN, body);
    return KEYS_OK;
}

void vesper_warp_keys_hmac16(const uint8_t *key, size_t key_len, const uint8_t *msg, size_t msg_len, uint8_t *out,
                             size_t out_len) {
    uint8_t full[DIGEST_LEN];
    memset(out, 0, out_len);
    if (vcr_hmac(ALG_SHA256, key, key_len, msg, msg_len, full, sizeof full) != CRYPTO_OK) {
        return;
    }
    memcpy(out, full, out_len < sizeof full ? out_len : sizeof full);
}
