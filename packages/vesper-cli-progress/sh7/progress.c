#include <stdint.h>

// The terminal owns the redraw thread and its atomic counter. The native
// provider reports successful definitions directly on the emitting thread.
extern void vesper_terminal_progress_count(uint64_t completed);

void vesper_codegen_progress_count(uint64_t completed)
{
    vesper_terminal_progress_count(completed);
}
