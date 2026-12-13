#include <stdint.h>

struct product_result {
    int64_t number;
    struct { uint64_t left, right; } pair;
};

extern uint64_t product(struct product_result *out);

int main(void) {
    struct product_result out = {0};
    if (product(&out) != 0) return 1;
    return !(out.number == 42 && out.pair.left == 1 && out.pair.right == 0);
}
