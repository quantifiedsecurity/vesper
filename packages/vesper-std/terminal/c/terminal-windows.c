#include <stdint.h>
#include <windows.h>

static BOOL WINAPI vesper_terminal_interrupt(DWORD kind)
{
    if (kind == CTRL_C_EVENT || kind == CTRL_BREAK_EVENT || kind == CTRL_CLOSE_EVENT) {
        static const char clear[] = "\x1b[?2026l\x1b]9;4;0\x07\x1b[?25h";
        DWORD written;
        WriteFile(GetStdHandle(STD_ERROR_HANDLE), clear, sizeof(clear) - 1, &written, NULL);
    }
    return FALSE;
}

uint32_t vesper_terminal_columns(void)
{
    CONSOLE_SCREEN_BUFFER_INFO info;
    if (!GetConsoleScreenBufferInfo(GetStdHandle(STD_ERROR_HANDLE), &info)) {
        return 0;
    }
    return (uint32_t)(info.srWindow.Right - info.srWindow.Left + 1);
}

void vesper_terminal_prepare(void)
{
    static LONG installed = FALSE;
    if (InterlockedCompareExchange(&installed, TRUE, FALSE) == FALSE) {
        if (!SetConsoleCtrlHandler(vesper_terminal_interrupt, TRUE)) {
            InterlockedExchange(&installed, FALSE);
        }
    }
}

static HANDLE progress_thread;
static HANDLE progress_stop;
static DECLSPEC_ALIGN(8) volatile LONG64 progress_count;

void vesper_terminal_progress_count(uint64_t completed)
{
    InterlockedExchange64(&progress_count, (LONG64)completed);
}

static void terminal_progress_write(const char *bytes, size_t length)
{
    DWORD written;
    WriteFile(GetStdHandle(STD_ERROR_HANDLE), bytes, (DWORD)length, &written, NULL);
}

#include "terminal-progress.h"

static DWORD WINAPI terminal_progress_tick(LPVOID unused)
{
    (void)unused;
    while (WaitForSingleObject(progress_stop, PROGRESS_TICK_MS) == WAIT_TIMEOUT) {
        uint64_t completed = (uint64_t)InterlockedCompareExchange64(&progress_count, 0, 0);
        terminal_progress_draw(completed, &active_columns, &active_rows);
    }
    return 0;
}

uint32_t vesper_terminal_progress_start(const char *packet, size_t length, uint32_t fallback, uint32_t rows)
{
    if (progress_thread || !terminal_prepare_frames(packet, length, fallback)) {
        return 0;
    }
    active_columns = fallback;
    active_rows = rows;
    drew_progress = 0;
    vesper_terminal_progress_count(0);
    progress_stop = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!progress_stop) {
        return 0;
    }
    progress_thread = CreateThread(NULL, 0, terminal_progress_tick, NULL, 0, NULL);
    if (!progress_thread) {
        CloseHandle(progress_stop);
        return 0;
    }
    return 1;
}

uint32_t vesper_terminal_progress_stop(void)
{
    if (!progress_thread) {
        return 0;
    }
    SetEvent(progress_stop);
    WaitForSingleObject(progress_thread, INFINITE);
    CloseHandle(progress_thread);
    CloseHandle(progress_stop);
    progress_thread = NULL;
    return terminal_progress_cursor();
}
