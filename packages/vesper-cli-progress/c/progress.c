#include <stdint.h>

#if !defined(__wasm__)
extern void vcl_set_progress_observer(void (*observer)(uint64_t completed));
extern void vesper_terminal_progress_count(uint64_t completed);
#endif

void vesper_codegen_progress_attach(void) {
#if !defined(__wasm__)
    vcl_set_progress_observer(vesper_terminal_progress_count);
#endif
}

void vesper_codegen_progress_detach(void) {
#if !defined(__wasm__)
    vcl_set_progress_observer(0);
#endif
}
