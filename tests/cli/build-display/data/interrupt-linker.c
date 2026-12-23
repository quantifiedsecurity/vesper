/* Exercise the compiler's interrupted-link cleanup in its own process group. */
#define _POSIX_C_SOURCE 200809L
#include <signal.h>
#include <time.h>
#include <unistd.h>

static const long signal_delay_ns = 100000000L;

int main(int argc, char **argv) {
    (void)argv;
    if (argc <= 1)
        return 2;
    const pid_t compiler = getppid();
    if (compiler <= 1 || kill(compiler, SIGTERM) != 0)
        return 2;
    const struct timespec signal_delay = { .tv_nsec = signal_delay_ns };
    nanosleep(&signal_delay, 0);
    return 1;
}
