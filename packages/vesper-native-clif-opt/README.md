# @vesper/native-clif-opt

The CLIF peephole steps of the native optimize path, on
`@vesper/clif` tables. `@vesper/native-lib` runs them. The entry `run_steps`
takes step codes and one function, runs the steps in order and answers with
the edit script to apply to the function.

| File | Steps |
| --- | --- |
| `src/lib.ves` | `remove_unreachable`, `float_constants`, `fold_constant_branches`, `shrink_unused_slots`, `merge_blocks`, `remove_constant_params`, and the step driver |
| `src/branches.ves` | Branch threading: `sink_compares`, `thread_branches`, `thread_decided_branches` |
| `src/folds.ves` | `canonicalize_imm_ops`, `fold_load_store_offsets`, `cse_dom_pure` |
| `src/extends.ves` | `fold_narrow_extends`, `fold_trivial_arith_and_bool_extends` |
| `src/slots.ves` | `split_join_slots`, `promote_slots` (mem2reg) |
| `src/vector.ves` | `vector_registers`: 16-byte word pairs of a vector slot fuse into one `i8x16` |
| `src/cleanup.ves` | `remove_dead`, `sink_slot_inits` |
| `src/loops.ves` | `share_invariant_loads`, `hoist_loop_invariants` |
| `src/tails.ves` | `merge_tails` |
| `src/guards.ves` | `eliminate_guarded_loop_add_overflows` |
| `src/seqloads.ves` | `reuse_seq_header_loads` |
| `src/diamonds.ves` | `if_convert_pure_diamonds`, `dense_icmp_chains_to_br_table` |
| `src/records.ves` | `forward_error_records` |

## Storage compaction

The edit stream is compacted between passes so that repeated passes reuse
storage. The wasm probe
[`stage2_compacts_clif_between_passes`](../../tests/wasm-probes/seed-runner/stage2_compacts_clif_between_passes/compaction.probe)
checks it (`aspect acceptance test-wasm-probes -- --only stage2_compacts_clif_between_passes`).
It feeds `run_steps` an entry block and 599,999 unreachable blocks. The first
pass deletes the unreachable blocks. Each of the 479 following passes
allocates a fresh visited bitmap, crossing the 128 MiB compaction interval at
least twice. The probe checks every edit word in order, including the
terminator; a missing edit, an overwritten block id or a second deletion fails
it. The heap cursor may advance at most 160 MiB across `run_steps`.

The cursor measures storage retained after the final pass. Temporary storage
for the high copy adds to peak memory, and resetting the cursor leaves
previously acquired Wasm pages mapped, so measure full compiler builds
separately when sizing the executable builder's heap.
