/* Embedded by both executable linkers. The typed thunk lets the target
 * compiler place stack and FP arguments according to its own ABI. */
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/auxv.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <unistd.h>

enum {
    STACK_BYTES = 1024 * 1024,
    GUARD_PAGES = 2,
    BITS_PER_KEY = 2, KEY_DISABLE = 3, WRITE_DISABLE = 2,
    KEY_LIMIT = 16, DEFAULT_KEY = 0, PAGE_RW = PROT_READ | PROT_WRITE,
    ACCESS_DISABLE = 1, EARLY_INIT = 101
};
static _Thread_local int active;
static _Thread_local int foreign;
/* Allocate before starting workers. Threads inherit their creator's
 * rights. A fresh key for each call would leave other threads unprotected. */
static int host_key, foreign_key, read_key;
static size_t page;
static uint32_t key_mask(int key, unsigned rights) {
    return rights << (BITS_PER_KEY * key);
}

__attribute__((noreturn)) static void unavailable(void) {
    static const char message[] = "vesper: isolated(mpk) cannot establish hardware domains\n";
    (void)write(STDERR_FILENO, message, sizeof message - 1);
    __builtin_trap();
}

/* This is the only trusted instruction site. Switch before revocation,
 * restore before touching the old stack. Neither the host SP nor the saved
 * permissions are reloaded from the foreign stack by the gate. */
extern void vesper_bridge_switch(void *top, void (*invoke)(void *), void *args, uint64_t rights)
    __attribute__((visibility("hidden")));
#if defined(__linux__) && defined(__x86_64__)
#include <cpuid.h>
static uint64_t permissions(void) {
    unsigned a, b, c, d;
    enum { FEATURES = 7, PKU = 1u << 3, OSPKE = 1u << 4 };
    if (!__get_cpuid_count(FEATURES, 0, &a, &b, &c, &d) ||
        (c & (PKU | OSPKE)) != (PKU | OSPKE)) unavailable();
    __asm__ volatile("rdpkru" : "=a"(a) : "c"(0) : "edx", "memory");
    return a;
}
static uint64_t guest_rights(uint64_t saved, uint32_t deny) {
    return (saved & ~key_mask(foreign_key, KEY_DISABLE)) | deny;
}
__asm__(
    ".text\n.hidden vesper_bridge_switch\n.type vesper_bridge_switch,@function\n"
    "vesper_bridge_switch:\n"
    "push %r12; push %r13; mov %rsp,%r12; mov %rdi,%rsp\n"
    "mov %rdx,%rdi; mov %ecx,%r8d; xor %ecx,%ecx; rdpkru\n"
    "mov %eax,%r13d; mov %r8d,%eax; xor %edx,%edx; wrpkru; lfence\n"
    "call *%rsi\n"
    "mov %r13d,%eax; xor %ecx,%ecx; xor %edx,%edx; wrpkru; lfence\n"
    "mov %r12,%rsp; pop %r13; pop %r12; ret\n"
    ".size vesper_bridge_switch,.-vesper_bridge_switch\n");
#elif defined(__linux__) && defined(__aarch64__)
#define POE_CAP (UINT64_C(1) << 63)
static uint64_t permissions(void) {
    if (!(getauxval(AT_HWCAP2) & POE_CAP)) unavailable();
    uint64_t saved;
    __asm__ volatile("mrs %0, S3_3_C10_C2_4" : "=r"(saved) :: "memory");
    return saved;
}
/* POR_EL0 uses positive R/X/W bits, unlike PKRU. Keep X unchanged. */
static uint64_t overlay(uint32_t mask) {
    enum { POR_BITS = 4, POR_READ = 1, POR_WRITE = 4 };
    uint64_t deny = 0;
    for (unsigned k = 1; k < KEY_LIMIT; k++) {
        unsigned bits = (mask >> (k * BITS_PER_KEY)) & KEY_DISABLE;
        uint64_t clear = bits & ACCESS_DISABLE ? POR_READ | POR_WRITE :
                         bits & WRITE_DISABLE ? POR_WRITE : 0;
        deny |= clear << (k * POR_BITS);
    }
    return deny;
}
static uint64_t guest_rights(uint64_t saved, uint32_t deny) {
    return (saved | overlay(key_mask(foreign_key, KEY_DISABLE))) & ~overlay(deny);
}
__asm__(
    ".text\n.hidden vesper_bridge_switch\n.type vesper_bridge_switch,%function\n"
    "vesper_bridge_switch:\n"
    "stp x19,x20,[sp,#-32]!; str x30,[sp,#16]; mov x19,sp; mov sp,x0\n"
    "mov x0,x2; mrs x20,S3_3_C10_C2_4\n"
    "msr S3_3_C10_C2_4,x3; isb; blr x1\n"
    "msr S3_3_C10_C2_4,x20; isb; mov sp,x19\n"
    "ldr x30,[sp,#16]; ldp x19,x20,[sp],#32; ret\n"
    ".size vesper_bridge_switch,.-vesper_bridge_switch\n");
#else
#error isolated(mpk) needs Linux x86-64 or AArch64
#endif

struct region { uintptr_t lo, hi; int key; };
/* A thread's initial stack stays mapped for its lifetime. Fiber mappings
 * can be replaced between calls, so never cache those addresses. */
static _Thread_local struct region thread_stack;

static void tag(void *address, size_t bytes, int key) {
    if (bytes && syscall(SYS_pkey_mprotect, address, bytes, PAGE_RW, key)) unavailable();
}

/* There is no portable pthread stack query for a fiber. Inspect the
 * mapping which actually contains the current frame. */
static struct region region_of(uintptr_t address) {
    FILE *maps = fopen("/proc/self/smaps", "re");
    if (!maps) unavailable();
    struct region r = {0};
    char *line = NULL;
    size_t cap = 0;
    unsigned long lo, hi;
    char flags[5];
    int found = 0, key = -1;
    while (getline(&line, &cap, maps) >= 0) {
        if (sscanf(line, "%lx-%lx %4s", &lo, &hi, flags) == 3) {
            if (found) break;
            if (lo <= address && address < hi && !strcmp(flags, "rw-p")) {
                r = (struct region){lo, hi, DEFAULT_KEY};
                found = 1;
            }
        } else if (found && sscanf(line, "ProtectionKey: %d", &key) == 1) break;
    }
    free(line);
    fclose(maps);
    if (!found || (key != DEFAULT_KEY && key != host_key)) unavailable();
    r.key = key;
    return r;
}
static struct region protect_stack(void *frame, size_t bytes) {
    if (thread_stack.lo <= (uintptr_t)frame && (uintptr_t)frame + bytes <= thread_stack.hi)
        return thread_stack;
    struct region r = region_of((uintptr_t)frame);
    /* A pthread stack may share its VMA with the thread control block.
     * Never revoke the TLS page while libc needs it. */
    uintptr_t tls = (uintptr_t)__builtin_thread_pointer();
    if (r.lo <= tls && tls < r.hi) {
        r.hi = tls - tls % page;
        if ((uintptr_t)frame + bytes > r.hi) unavailable();
    }
    if (r.key != host_key) tag((void *)r.lo, r.hi - r.lo, host_key);
    return r;
}

extern char __vesper_host_start[], __vesper_host_end[];
extern char __vesper_foreign_start[], __vesper_foreign_end[];

static int reserve_key(int rights) {
    int key = syscall(SYS_pkey_alloc, 0, rights);
    if (key <= DEFAULT_KEY || key >= KEY_LIMIT) unavailable();
    return key;
}

__attribute__((constructor(EARLY_INIT))) static void init_domains(void) {
    /* Keep the no-pkey path usable for a host probing for support.
     * No isolated call can proceed unless all keys were installed. */
    int first = syscall(SYS_pkey_alloc, 0, 0);
    if (first < 0) return;
    if (first == DEFAULT_KEY || first >= KEY_LIMIT) unavailable();
    (void)permissions();
    long unit = sysconf(_SC_PAGESIZE);
    if (unit <= 0 || STACK_BYTES % unit) unavailable();
    page = (size_t)unit;
    read_key = reserve_key(0);
    foreign_key = reserve_key(ACCESS_DISABLE);
    host_key = first;
    tag(__vesper_host_start, (uintptr_t)__vesper_host_end - (uintptr_t)__vesper_host_start, host_key);
    tag(__vesper_foreign_start, (uintptr_t)__vesper_foreign_end - (uintptr_t)__vesper_foreign_start, foreign_key);
    thread_stack = protect_stack(&first, sizeof first);
}

/* All Vesper allocator calls and the verified archive's allocator calls
 * resolve here through --wrap. One block owns whole pages, so lending an
 * exact allocation never changes access to a neighbour. Its header is on
 * a different page, under the owner's key even while the block is lent. */
struct block {
    struct block *next;
    void *data;
    size_t length, mapped, readers;
    int writer;
};
struct heap { pthread_mutex_t lock; struct block *head; };
static struct heap private_heap = { PTHREAD_MUTEX_INITIALIZER, NULL };
static struct heap sandbox_heap = { PTHREAD_MUTEX_INITIALIZER, NULL };
static struct heap *owner(void) { return foreign ? &sandbox_heap : &private_heap; }
static void lock(struct heap *h) { if (pthread_mutex_lock(&h->lock)) unavailable(); }
static void unlock(struct heap *h) { if (pthread_mutex_unlock(&h->lock)) unavailable(); }

extern void *__real_malloc(size_t);
extern void *__real_calloc(size_t, size_t);
extern void *__real_realloc(void *, size_t);
extern void __real_free(void *);
extern int __real_posix_memalign(void **, size_t, size_t);

static void *allocate(size_t n, size_t alignment) {
    size_t span, extra = alignment > page ? alignment : page;
    if (__builtin_add_overflow(n ? n : 1, extra, &span)) {
        errno = ENOMEM;
        return NULL;
    }
    struct block *b = mmap(NULL, span, PAGE_RW, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (b == MAP_FAILED) return NULL;
    tag(b, span, foreign ? foreign_key : host_key);
    uintptr_t address = ((uintptr_t)b + extra) & ~(extra - 1);
    b->data = (void *)address;
    b->length = n;
    b->mapped = span;
    struct heap *h = owner();
    lock(h);
    b->next = h->head;
    h->head = b;
    unlock(h);
    return b->data;
}

void *__wrap_malloc(size_t n) {
    return host_key ? allocate(n, page) : __real_malloc(n);
}
void *__wrap_calloc(size_t count, size_t size) {
    if (!host_key) return __real_calloc(count, size);
    size_t n;
    if (__builtin_mul_overflow(count, size, &n)) {
        errno = ENOMEM;
        return NULL;
    }
    return allocate(n, page); /* An anonymous mapping is already zero. */
}
int __wrap_posix_memalign(void **out, size_t align, size_t n) {
    if (align < sizeof(void *) || (align & (align - 1))) return EINVAL;
    if (!host_key) return __real_posix_memalign(out, align, n);
    int saved = errno;
    void *p = allocate(n, align);
    errno = saved;
    if (!p) return ENOMEM;
    *out = p;
    return 0;
}
void *__wrap_aligned_alloc(size_t align, size_t n) {
    void *p;
    int err = __wrap_posix_memalign(&p, align, n);
    if (!err) return p;
    errno = err;
    return NULL;
}
static struct block **find_block(struct heap *h, void *ptr) {
    struct block **b = &h->head;
    while (*b && (*b)->data != ptr) b = &(*b)->next;
    return b;
}
void __wrap_free(void *ptr) {
    if (!ptr) return;
    struct heap *h = owner();
    lock(h);
    struct block **slot = find_block(h, ptr), *b = *slot;
    if (b) {
        if (b->readers || b->writer) unavailable();
        *slot = b->next;
    }
    unlock(h);
    if (!b) __real_free(ptr); /* e.g. getline returned a libc allocation */
    else if (munmap(b, b->mapped)) unavailable();
}
void *__wrap_realloc(void *ptr, size_t n) {
    if (!ptr) return __wrap_malloc(n);
    if (!n) {
        __wrap_free(ptr);
        return NULL;
    }
    struct heap *h = owner();
    lock(h);
    struct block *b = *find_block(h, ptr);
    if (b && (b->readers || b->writer)) unavailable();
    unlock(h);
    if (!b) return __real_realloc(ptr, n);
    void *p = allocate(n, page);
    if (p) {
        memcpy(p, ptr, n < b->length ? n : b->length);
        __wrap_free(ptr);
    }
    return p;
}

typedef void *(*start_fn)(void *);
struct worker { start_fn fn; void *arg; };
extern int __real_pthread_create(pthread_t *, const pthread_attr_t *, start_fn, void *);
static void *start_worker(void *arg) {
    struct worker w = *(struct worker *)arg;
    __real_free(arg);
    thread_stack = protect_stack(&w, sizeof w);
    return w.fn(w.arg);
}
int __wrap_pthread_create(pthread_t *id, const pthread_attr_t *attr, start_fn fn, void *arg) {
    if (active) return EPERM; /* Never let a worker inherit guest rights. */
    if (!host_key) return __real_pthread_create(id, attr, fn, arg);
    struct worker *w = __real_malloc(sizeof *w);
    if (!w) return EAGAIN;
    *w = (struct worker){fn, arg};
    int error = __real_pthread_create(id, attr, start_worker, w);
    if (error) __real_free(w);
    return error;
}

enum { READ_ONLY, READ_WRITE, OUTPUT };
enum loan_kind { COPIED, REGISTERED, EXTERNAL };
struct loan {
    void *source, *shared;
    size_t bytes;
    int writable;
    enum loan_kind kind;
    struct block *block;
    struct loan *next;
};
struct domain {
    struct region host;
    uint64_t rights;
    int incoming_errno;
    size_t mapped;
    char *stack;
    struct loan *loans;
};

static void *begin(struct domain *d, uint32_t mask, size_t frame_size) {
    if (!host_key || active || (mask & KEY_DISABLE) ||
        (mask & key_mask(foreign_key, KEY_DISABLE)) || frame_size > page) unavailable();
    active = 1;
    d->incoming_errno = errno;
    d->rights = guest_rights(permissions(), mask | key_mask(host_key, KEY_DISABLE)
                                                 | key_mask(read_key, WRITE_DISABLE));
    d->host = protect_stack(d, sizeof *d);
    d->mapped = STACK_BYTES + (GUARD_PAGES + 1) * page;
    d->stack = mmap(NULL, d->mapped, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (d->stack == MAP_FAILED || mprotect(d->stack, page, PAGE_RW)) unavailable();
    tag(d->stack + GUARD_PAGES * page, STACK_BYTES, foreign_key);
    d->loans = NULL;
    return d->stack; /* frame | guard | downward-growing stack | guard */
}

/* Allow concurrent readers to share a single restriction. An exclusive
 * borrower may share only an idle block. Restore on the last release. */
static struct block *borrow_block(void *src, size_t bytes, int writable) {
    lock(&private_heap);
    struct block *b = *find_block(&private_heap, src);
    if (b && b->length == bytes) {
        if (b->writer || (writable && b->readers)) unavailable();
        if (!b->readers) tag(src, bytes, writable ? DEFAULT_KEY : read_key);
        if (writable) b->writer = 1;
        else ++b->readers;
    } else b = NULL;
    unlock(&private_heap);
    return b;
}
static void return_block(struct block *b) {
    lock(&private_heap);
    if (b->writer) b->writer = 0;
    else --b->readers;
    if (!b->readers) tag(b->data, b->length, host_key);
    unlock(&private_heap);
}
static void *lend(struct domain *d, struct loan *l, void *src, size_t count,
                  size_t width, int access) {
    if (!src) return NULL;
    size_t bytes;
    if (__builtin_mul_overflow(count, width, &bytes)) unavailable();
    uintptr_t lo = (uintptr_t)src;
    if (bytes > UINTPTR_MAX - lo) unavailable();
    int on_stack = lo < d->host.hi && lo + bytes > d->host.lo;
    int writable = access != READ_ONLY;
    struct block *b = bytes && !on_stack ? borrow_block(src, bytes, writable) : NULL;
    enum loan_kind kind = b ? REGISTERED : COPIED;
    size_t size = bytes ? bytes : 1;
    void *p = src;
    if (!b && !on_stack && bytes && !(lo % page) && !(bytes % page)) {
        struct region region = region_of(lo);
        if (region.key == DEFAULT_KEY && lo + bytes <= region.hi) {
            kind = EXTERNAL;
            if (!writable && mprotect(p, size, PROT_READ)) unavailable();
        }
    }
    if (kind == COPIED) {
        p = mmap(NULL, size, PAGE_RW, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (p == MAP_FAILED) unavailable();
        if (access != OUTPUT && bytes) memcpy(p, src, bytes);
        if (!writable) tag(p, size, read_key);
    }
    *l = (struct loan){src, p, size, writable && bytes, kind, b, d->loans};
    d->loans = l;
    return p;
}
static void run_gate(struct domain *d, void (*invoke)(void *)) {
    errno = d->incoming_errno;
    foreign = 1;
    vesper_bridge_switch(d->stack + d->mapped - page, invoke, d->stack, d->rights);
    foreign = 0;
}
static void finish(struct domain *d) {
    int code = errno;
    for (struct loan *l = d->loans; l; l = l->next) {
        if (l->kind == REGISTERED) {
            return_block(l->block);
        } else if (l->kind == EXTERNAL) {
            if (!l->writable && mprotect(l->shared, l->bytes, PAGE_RW)) unavailable();
        } else {
            if (l->writable) memcpy(l->source, l->shared, l->bytes);
            if (munmap(l->shared, l->bytes)) unavailable();
        }
    }
    if (munmap(d->stack, d->mapped)) unavailable();
    errno = code;
    active = 0;
}

/* Each binding provides ARGS(first, next). The argument list is expanded
 * into typed declarations, frame fields, initializers and the C call. */
#define FIELD(T,n,init) T n;
#define PARAM(T,n,init) T n
#define NEXT_PARAM(T,n,init) , T n
#define ARG(T,n,init) f->n
#define NEXT_ARG(T,n,init) , f->n
#define INIT(T,n,init) init
#define VALUE(n) f->n = n;
#define LOAN(n,count,width,access) struct loan l_##n; \
    f->n = lend(&d, &l_##n, n, count, width, access);
#define SAVE_VALUE f->result =
#define SAVE_VOID
#define RETURN_VALUE(T) T value = f->result; finish(&d); return value;
#define RETURN_VOID(T) finish(&d);
#define GATE(id,real,mask,ret,slot,save,done) \
    extern ret id##_target(ARGS(PARAM,NEXT_PARAM)) __asm__(#real); \
    struct id##_frame { slot result; ARGS(FIELD,FIELD) }; \
    static void id##_invoke(void *ptr) { \
        struct id##_frame *f = ptr; (void)f; \
        save id##_target(ARGS(ARG,NEXT_ARG)); \
    } \
    ret id(ARGS(PARAM,NEXT_PARAM)) { \
        struct domain d; \
        struct id##_frame *f = begin(&d, mask, sizeof *f); (void)f; \
        ARGS(INIT,INIT) \
        run_gate(&d, id##_invoke); \
        done(ret) \
    }
