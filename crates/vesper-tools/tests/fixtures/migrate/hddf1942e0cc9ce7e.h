typedef struct rec { uint32_t id; uint32_t flags; int64_t value; } rec_t;
         struct gap { uint8_t a; uint32_t b; };
         struct opaque;
         int64_t sum(const rec_t *recs, size_t n) __attribute__((nonnull));
         void bump(rec_t *recs, size_t n, uint32_t flag);
         void gaps(const struct gap *g, size_t n);
         void unknown(const struct opaque *o, size_t n);
         void alias(rec_t *one, const rec_t *many, size_t n);