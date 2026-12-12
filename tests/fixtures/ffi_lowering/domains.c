/* Build this fixture in three translation units. The linker places the
 * first two in the same sections as a Vesper object and a pinned archive.
 * The third includes the production switch, loan and allocator code. */
#include <stdint.h>
#include <stdlib.h>
#include <pthread.h>
#include <string.h>
enum action { HOST_READ, GUEST_ALLOC, GUEST_FREE, GUEST_GLOBAL, REENTER };
enum { BUFFER_SIZE = 4096, INITIAL = 7, UPDATED = 42 };
enum read_mode { READ_ONE, READ_BOTH, BAD_WRITE };
uint64_t visit(uint64_t op, uint64_t arg);
extern pthread_barrier_t readers;

#if defined(BRIDGE_HOST)
volatile uint64_t private_global = INITIAL;
#elif defined(BRIDGE_LIBRARY)
static volatile uint64_t library_global = UPDATED;
uint64_t library_visit(uint64_t op, uint64_t arg) {
    switch (op) {
        case HOST_READ: return *(volatile uint64_t *)(uintptr_t)arg;
        case GUEST_ALLOC: {
            uint64_t *p = calloc(1, sizeof *p);
            if (!p || *p) abort();
            *p = library_global;
            p = realloc(p, BUFFER_SIZE);
            if (!p || *p != UPDATED) abort();
            return (uintptr_t)p;
        }
        case GUEST_FREE: {
            uint64_t *p = (uint64_t *)(uintptr_t)arg;
            uint64_t value = *p;
            free(p);
            return value;
        }
        case GUEST_GLOBAL: return (uintptr_t)&library_global;
        case REENTER: return visit(GUEST_GLOBAL, 0);
        default: abort();
    }
}
uint64_t library_read(void *ptr, uint64_t len, uint64_t sync) {
    if (sync == READ_BOTH) pthread_barrier_wait(&readers);
    if (sync == BAD_WRITE) *(volatile uint8_t *)ptr = UPDATED;
    if (!len || *(volatile uint8_t *)ptr != INITIAL) abort();
    return (uintptr_t)ptr;
}
uint64_t library_write(void *ptr, uint64_t len) {
    memset(ptr, UPDATED, len);
    return (uintptr_t)ptr;
}
#else
#include <signal.h>
#include <sys/wait.h>
#include <time.h>
extern volatile uint64_t private_global;
pthread_barrier_t readers;

#define ARGS(F,N) F(uint64_t,a0,VALUE(a0)) N(uint64_t,a1,VALUE(a1))
GATE(visit,library_visit,0,uint64_t,uint64_t,SAVE_VALUE,RETURN_VALUE)
#undef ARGS
#define ARGS(F,N) F(void*,a0,LOAN(a0,a1,1,READ_ONLY)) N(uint64_t,a1,VALUE(a1)) N(uint64_t,a2,VALUE(a2))
GATE(peek,library_read,0,uint64_t,uint64_t,SAVE_VALUE,RETURN_VALUE)
#undef ARGS
#define ARGS(F,N) F(void*,a0,LOAN(a0,a1,1,READ_WRITE)) N(uint64_t,a1,VALUE(a1))
GATE(change,library_write,0,uint64_t,uint64_t,SAVE_VALUE,RETURN_VALUE)
#undef ARGS

enum { THREADS = 2, NO_HARDWARE = 77, SAMPLES = 128, SWITCHES = 10000 };
enum fault { HOST_HEAP, HOST_GLOBAL, FOREIGN_HEAP, FOREIGN_GLOBAL, READ_LOAN, NESTED };
static void expect_fault(enum fault which, uint64_t address) {
    pid_t pid = fork();
    if (pid < 0) abort();
    if (!pid) {
        if (which == FOREIGN_HEAP || which == FOREIGN_GLOBAL)
            *(volatile uint64_t *)(uintptr_t)address = 1;
        else if (which == READ_LOAN) peek((void *)(uintptr_t)address, BUFFER_SIZE, BAD_WRITE);
        else if (which == NESTED) visit(REENTER, 0);
        else visit(HOST_READ, address);
        _exit(1);
    }
    int status;
    if (waitpid(pid, &status, 0) != pid || !WIFSIGNALED(status)) abort();
    int sig = WTERMSIG(status);
    if (which == NESTED ? sig != SIGILL && sig != SIGTRAP : sig != SIGSEGV) abort();
}

static void *reader(void *p) {
    uint64_t rights = permissions();
    if (peek(p, BUFFER_SIZE, READ_BOTH) != (uintptr_t)p || permissions() != rights) abort();
    return NULL;
}
static void *other_stack(void *address) {
    visit(HOST_READ, (uintptr_t)address);
    return NULL;
}
static void cross_thread(void) {
    volatile uint64_t local = INITIAL;
    pid_t pid = fork();
    if (pid < 0) abort();
    if (!pid) {
        pthread_t thread;
        if (pthread_create(&thread, NULL, other_stack, (void *)&local)) _exit(2);
        pthread_join(thread, NULL);
        _exit(1);
    }
    int status;
    if (waitpid(pid, &status, 0) != pid || !WIFSIGNALED(status) ||
        WTERMSIG(status) != SIGSEGV) abort();
}
static uint64_t now_ns(void) {
    const uint64_t nanos_per_second = 1000000000;
    struct timespec t;
    if (clock_gettime(CLOCK_MONOTONIC, &t)) abort();
    return t.tv_sec * nanos_per_second + t.tv_nsec;
}
static void empty(void *arg) { (void)arg; }
static void benchmark(void *registered) {
    uint8_t copy[BUFFER_SIZE] = {INITIAL};
    /* Reassert the caller's exact rights. This times one ordered write,
     * separately from the round trip through the actual stack switch. */
    uint64_t saved = permissions();
    uint64_t start = now_ns();
    for (int i = 0; i < SWITCHES; ++i) {
#if defined(__x86_64__)
        __asm__ volatile("wrpkru; lfence" :: "a"((uint32_t)saved), "c"(0), "d"(0) : "memory");
#else
        __asm__ volatile("msr S3_3_C10_C2_4, %0; isb" :: "r"(saved) : "memory");
#endif
    }
    double write_ns = (double)(now_ns() - start) / SWITCHES;
    struct domain d;
    begin(&d, 0, 1);
    start = now_ns();
    for (int i = 0; i < SWITCHES; ++i) run_gate(&d, empty);
    double pivot = (double)(now_ns() - start) / SWITCHES;
    finish(&d);
    start = now_ns();
    for (int i = 0; i < SAMPLES; ++i)
        if (peek(registered, BUFFER_SIZE, READ_ONE) != (uintptr_t)registered) abort();
    double direct = (double)(now_ns() - start) / SAMPLES;
    start = now_ns();
    for (int i = 0; i < SAMPLES; ++i)
        if (peek(copy, BUFFER_SIZE, READ_ONE) == (uintptr_t)copy) abort();
    double copied = (double)(now_ns() - start) / SAMPLES;
    printf("ordered permission write %.1f ns\n", write_ns);
    printf("ns per round trip: switch %.1f, registered %.1f, stack copy %.1f (%d bytes)\n",
           pivot, direct, copied, BUFFER_SIZE);
}
int main(void) {
    if (!host_key) return NO_HARDWARE;
    uint64_t rights = permissions();
    uint8_t *p = aligned_alloc(BUFFER_SIZE, BUFFER_SIZE);
    if (!p) abort();
    p[0] = INITIAL;
    uint64_t guest = visit(GUEST_ALLOC, 0);
    expect_fault(HOST_HEAP, (uintptr_t)p);
    expect_fault(READ_LOAN, (uintptr_t)p);
    expect_fault(HOST_GLOBAL, (uintptr_t)&private_global);
    expect_fault(FOREIGN_HEAP, guest);
    expect_fault(FOREIGN_GLOBAL, visit(GUEST_GLOBAL, 0));
    expect_fault(NESTED, 0);
    cross_thread();
    if (visit(GUEST_FREE, guest) != UPDATED) abort();
    pthread_t threads[THREADS];
    if (pthread_barrier_init(&readers, NULL, THREADS)) abort();
    for (int i = 0; i < THREADS; ++i)
        if (pthread_create(&threads[i], NULL, reader, p)) abort();
    for (int i = 0; i < THREADS; ++i)
        if (pthread_join(threads[i], NULL)) abort();
    pthread_barrier_destroy(&readers);
    benchmark(p);
    if (change(p, BUFFER_SIZE) != (uintptr_t)p || p[BUFFER_SIZE-1] != UPDATED) abort();
    expect_fault(HOST_HEAP, (uintptr_t)p);
    free(p);
    if (permissions() != rights) abort();
    puts("three domains and concurrent loans passed");
    return 0;
}
#endif
