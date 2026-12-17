# Testing CLIF pass compaction

Run the Stage 2 regression from the repository root with the committed
Stage 2 seed present in Git LFS.

```
cargo +1.100.0 test -p vesper-stage2-gate --test seed_runner stage2_compacts_clif_between_passes
```

The probe feeds `run_steps` an entry block and 599,999 unreachable blocks.
The first pass deletes the unreachable blocks. Each of the 479 following
passes allocates a fresh visited bitmap, crossing the 128 MiB compaction
interval at least twice. The probe checks all 1,199,999 edit words in order,
including the terminator. A missing edit, an overwritten block ID or a
second deletion fails the test. The heap cursor may advance at most
160 MiB between entering and returning from `run_steps`.

In the Wasm64 comparison for #8144, the same input retained 203,103,168
bytes with the old pair of reserved buffers and 135,612,736 bytes with
copying on demand. Both produced the expected edit stream. The cursor
measures retained storage after the final pass. Temporary storage for the
high copy contributes to peak memory, and resetting the cursor leaves
previously acquired Wasm pages mapped. Measure full compiler builds
separately when sizing the executable builder's heap.
