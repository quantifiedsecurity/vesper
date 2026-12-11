// A frame is transported as one stderr write. The compiler supplies ANSI
// templates in ascending order of minimum width and publishes only counts.
#include <inttypes.h>
#include <stdio.h>
#include <string.h>

#define PROGRESS_FRAMES 5
#define PROGRESS_FRAME_BYTES 2048
#define PROGRESS_TICK_MS 50
#define PROGRESS_ROW_MIN_COLUMNS 19

struct terminal_progress_frame {
    unsigned columns, rows;
    char bytes[PROGRESS_FRAME_BYTES];
};

static struct terminal_progress_frame frames[PROGRESS_FRAMES];
static size_t frame_count;
static unsigned fallback_columns;
static unsigned active_columns, active_rows;
static int drew_progress;

static int terminal_prepare_frames(const char *packet, size_t length, unsigned fallback)
{
    size_t offset = 0;
    frame_count = 0;
    fallback_columns = fallback;
    while (length - offset >= 3 && frame_count < PROGRESS_FRAMES) {
        struct terminal_progress_frame *frame = &frames[frame_count];
        frame->columns = (unsigned char)packet[offset++];
        frame->rows = (unsigned char)packet[offset++];
        const char *end = memchr(packet + offset, 0, length - offset);
        if (end == NULL || end - (packet + offset) >= PROGRESS_FRAME_BYTES) {
            return 0;
        }
        size_t bytes = (size_t)(end - (packet + offset));
        memcpy(frame->bytes, packet + offset, bytes + 1);
        offset += bytes + 1;
        ++frame_count;
    }
    return offset == length && frame_count != 0;
}

static void terminal_progress_draw(uint64_t transferred, unsigned *previous_columns,
                                   unsigned *previous_rows)
{
    static const char sync_start[] = "\x1b[?2026h";
    static const char sync_end[] = "\x1b[?2026l";
    unsigned columns = vesper_terminal_columns();
    if (columns == 0) {
        columns = *previous_columns ? *previous_columns : fallback_columns;
    }
    const struct terminal_progress_frame *frame = &frames[0];
    for (size_t index = 1; index < frame_count && columns >= frames[index].columns; ++index) {
        frame = &frames[index];
    }
    const char *tail = strstr(frame->bytes, sync_end);
    if (tail == NULL || strncmp(frame->bytes, sync_start, sizeof(sync_start) - 1) != 0) {
        return;
    }
    char redraw[PROGRESS_FRAME_BYTES + 160];
    char rewind[24] = "";
    // A terminal can reflow the previous frame when it changes width.
    if (columns == *previous_columns && *previous_rows != 0) {
        (void)snprintf(rewind, sizeof(rewind), "\x1b[%uA\r", *previous_rows);
    }
    const char *body = frame->bytes + sizeof(sync_start) - 1;
    char progress[96] = "";
    if (columns >= 80) {
        (void)snprintf(progress, sizeof(progress),
                       "\n\r  │ serial codegen  %" PRIu64 " emitted functions\x1b[K", transferred);
    } else if (columns >= PROGRESS_ROW_MIN_COLUMNS) {
        char count[32];
        int digits = snprintf(count, sizeof(count), "%" PRIu64, transferred);
        const char *label = digits > 0 && (unsigned)digits + 10 < columns ? " emitted" : "";
        if (digits > 0 && (unsigned)digits + 2 < columns) {
            (void)snprintf(progress, sizeof(progress), "\n\r  %s%s\x1b[K", count, label);
        } else {
            (void)snprintf(progress, sizeof(progress), "\n\r  … emitted\x1b[K");
        }
    }
    int bytes = snprintf(redraw, sizeof(redraw), "%s%s%.*s%s%s",
                         sync_start, rewind, (int)(tail - body), body, progress, tail);
    if (bytes > 0 && (size_t)bytes < sizeof(redraw)) {
        terminal_progress_write(redraw, (size_t)bytes);
        drew_progress = 1;
    }
    *previous_columns = columns;
    *previous_rows = frame->rows + (columns >= PROGRESS_ROW_MIN_COLUMNS);
}


// Remove the timer's extra row before the synchronous HUD resumes. If the
// terminal changed again, returning a parked cursor avoids erasing its reflow.
static uint32_t terminal_progress_cursor(void)
{
    if (!drew_progress) {
        return 0;
    }
    unsigned columns = vesper_terminal_columns();
    if (columns != 0 && columns != active_columns) {
        return columns * 8;
    }
    if (active_columns >= PROGRESS_ROW_MIN_COLUMNS) {
        static const char clear[] = "\x1b[1A\r\x1b[K";
        terminal_progress_write(clear, sizeof(clear) - 1);
        --active_rows;
    }
    return active_columns * 8 + active_rows;
}
