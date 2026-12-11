#define _POSIX_C_SOURCE 200809L
#include <signal.h>
#include <stdint.h>
#include <sys/ioctl.h>
#include <unistd.h>

static void vesper_terminal_interrupt(int signum)
{
    static const char clear[] = "\x1b[?2026l\x1b]9;4;0\x07\x1b[?25h";
    /* SA_RESETHAND restores the default action before this handler runs. */
    (void)write(STDERR_FILENO, clear, sizeof(clear) - 1);
    (void)raise(signum);
}

static void vesper_terminal_install(int signum)
{
    struct sigaction old;
    if (sigaction(signum, NULL, &old) != 0 || old.sa_handler != SIG_DFL) {
        return;
    }

    struct sigaction action = {0};
    action.sa_handler = vesper_terminal_interrupt;
    action.sa_flags = SA_RESETHAND;
    sigemptyset(&action.sa_mask);
    (void)sigaction(signum, &action, NULL);
}

uint32_t vesper_terminal_columns(void)
{
    struct winsize size;
    if (ioctl(STDERR_FILENO, TIOCGWINSZ, &size) != 0) {
        return 0;
    }
    return size.ws_col;
}

void vesper_terminal_prepare(void)
{
    vesper_terminal_install(SIGINT);
    vesper_terminal_install(SIGTERM);
}

#include <errno.h>
#include <pthread.h>
#include <stdatomic.h>
#include <time.h>

static pthread_t progress_thread;
static pthread_mutex_t progress_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t progress_wakeup = PTHREAD_COND_INITIALIZER;
static _Atomic uint64_t progress_count;
static int progress_running;
static int progress_stopping;

void vesper_terminal_progress_count(uint64_t completed)
{
    atomic_store_explicit(&progress_count, completed, memory_order_relaxed);
}

static void terminal_progress_write(const char *bytes, size_t length)
{
    while (length != 0) {
        ssize_t result = write(STDERR_FILENO, bytes, length);
        if (result < 0 && errno == EINTR) {
            continue;
        }
        if (result <= 0) {
            break;
        }
        bytes += result;
        length -= (size_t)result;
    }
}

#include "terminal-progress.h"

static void *terminal_progress_tick(void *unused)
{
    (void)unused;
    pthread_mutex_lock(&progress_lock);
    while (!progress_stopping) {
        struct timespec deadline;
        if (clock_gettime(CLOCK_REALTIME, &deadline) != 0) {
            break;
        }
        deadline.tv_nsec += PROGRESS_TICK_MS * 1000000L;
        if (deadline.tv_nsec >= 1000000000L) {
            ++deadline.tv_sec;
            deadline.tv_nsec -= 1000000000L;
        }
        int result = 0;
        while (!progress_stopping && result == 0) {
            result = pthread_cond_timedwait(&progress_wakeup, &progress_lock, &deadline);
        }
        if (progress_stopping || result != ETIMEDOUT) {
            break;
        }
        pthread_mutex_unlock(&progress_lock);
        terminal_progress_draw(atomic_load_explicit(&progress_count, memory_order_relaxed),
                               &active_columns, &active_rows);
        pthread_mutex_lock(&progress_lock);
    }
    pthread_mutex_unlock(&progress_lock);
    return NULL;
}

uint32_t vesper_terminal_progress_start(const char *packet, size_t length, uint32_t fallback, uint32_t rows)
{
    if (progress_running || !terminal_prepare_frames(packet, length, fallback)) {
        return 0;
    }
    active_columns = fallback;
    active_rows = rows;
    drew_progress = 0;
    vesper_terminal_progress_count(0);
    progress_stopping = 0;
    progress_running = pthread_create(&progress_thread, NULL, terminal_progress_tick, NULL) == 0;
    return (uint32_t)progress_running;
}

uint32_t vesper_terminal_progress_stop(void)
{
    if (!progress_running) {
        return 0;
    }
    pthread_mutex_lock(&progress_lock);
    progress_stopping = 1;
    pthread_cond_signal(&progress_wakeup);
    pthread_mutex_unlock(&progress_lock);
    pthread_join(progress_thread, NULL);
    progress_running = 0;
    return terminal_progress_cursor();
}
