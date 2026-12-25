// Keeps one callback, as an event source does, until `drop_kept` frees its data.
static int (*kept_tick)(int, void *);
static void *kept_data;
static void (*kept_release)(void *);

void keep(int (*tick)(int, void *), void *data, void (*release)(void *)) {
    kept_tick = tick;
    kept_data = data;
    kept_release = release;
}

int fire(int value) { return kept_tick(value, kept_data); }

void drop_kept(void) { kept_release(kept_data); }
