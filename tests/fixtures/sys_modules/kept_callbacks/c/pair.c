int apply_both(int (*first)(int, void *), int (*second)(void *, int),
               void *second_data, void *first_data) {
    return first(1, first_data) * 100 + second(second_data, 2);
}
