/* C host for the isolated(mpk) test. Usage: mpk_host fault|stack|readonly|ok|invalid.
 * Tags one page with a fresh protection key, publishes the key's PKRU bits
 * through the Vesper object's exported mask symbol, and calls into Vesper. */
#define _GNU_SOURCE
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

#ifndef SEGV_PKUERR
#define SEGV_PKUERR 4
#endif

extern uint32_t vesper_bridge_pkru_revoke_Sandbox;
uint64_t sandbox_main(uint64_t scenario, uint64_t address);
int corrupt_loan;

static uint64_t permissions(void) {
#if defined(__aarch64__)
    uint64_t value;
    __asm__ volatile("mrs %0, S3_3_C10_C2_4" : "=r"(value));
#else
    unsigned value;
    __asm__ volatile("rdpkru" : "=a"(value) : "c"(0) : "rdx");
#endif
    return value;
}

static void on_segv(int sig, siginfo_t *info, void *context) {
    (void)sig;
    (void)context;
    if (info->si_code == SEGV_PKUERR) {
        static const char msg[] = "protection fault\n";
        write(1, msg, sizeof msg - 1);
        _exit(42);
    }
    _exit(43);
}

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    int key = pkey_alloc(0, 0);
    if (key < 0) {
        printf("pku unavailable\n");
        return 77;
    }
    size_t page_size = sysconf(_SC_PAGESIZE);
    volatile uint64_t *page = mmap(NULL, page_size, PROT_READ | PROT_WRITE,
                                   MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (page == MAP_FAILED) return 3;
    if (pkey_mprotect((void *)page, page_size, PROT_READ | PROT_WRITE, key) != 0) return 4;
    page[0] = 7;
    /* The kernel can reset PKRU on signal entry. The signal handler must
     * have its own unkeyed stack to report a fault on either keyed stack. */
    stack_t alt = { .ss_size = SIGSTKSZ };
    alt.ss_sp = mmap(NULL, alt.ss_size, PROT_READ | PROT_WRITE,
                     MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (alt.ss_sp == MAP_FAILED || sigaltstack(&alt, NULL)) return 6;
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_sigaction = on_segv;
    sa.sa_flags = SA_SIGINFO | SA_ONSTACK;
    sigaction(SIGSEGV, &sa, NULL);
    enum { KEY_BITS = 2, DENY_ACCESS = 3 };
    if (strcmp(argv[1], "invalid") != 0)
        vesper_bridge_pkru_revoke_Sandbox = (uint32_t)DENY_ACCESS << (KEY_BITS * key);
    else
        vesper_bridge_pkru_revoke_Sandbox = 1; /* key zero must never be disabled */
    volatile uint64_t local = 0;
    int stack = strcmp(argv[1], "stack") == 0;
    uint64_t address = (uintptr_t)(stack ? &local : page);
    corrupt_loan = strcmp(argv[1], "readonly") == 0;
    if (stack || corrupt_loan || strcmp(argv[1], "fault") == 0) {
        printf("before\n");
        fflush(stdout);
        sandbox_main(corrupt_loan ? 2 : 1, address);
        printf("no fault\n");
        return 0;
    }
    uint64_t saved = permissions();
    uint64_t r = sandbox_main(2, address);
    printf("result %llu\n", (unsigned long long)r);
    /* The trampoline restored the host's exact permissions. */
    page[0] += 1;
    printf("page %llu\n", (unsigned long long)page[0]);
    if (permissions() != saved) return 5;
    puts("permissions restored");
    return 0;
}
