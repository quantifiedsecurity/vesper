# Converting the Stage 2 gate tests off Rust

Issue #8345, lane 4 of the Rust test and build-tooling retirement. `crates/vesper-stage2-gate`
holds 241 `#[test]`s in 9 files (25k lines of tests, 9k of support code). They no longer build
or run the Rust compiler (goldens replaced that in #6801), but they still run under cargo and
embed `wasmtime`, `object`, `wasm-encoder` and `blake3`. This lists what each test does and
where it goes. Counts are from main at 0c8d7d2b.

## Buckets

| Bucket | Tests | What it is | Replacement |
|---|---|---|---|
| **P** probe corpus | 179 | Stage A (today's `@vesper/stage2`, built by the committed seed) builds one source package, then `main`'s answer or the refusal text is checked | One `.ves` per probe in `tests/wasm-probes/`, the answer in a header comment, run by `aspect acceptance test-wasm-probes` (pinned wasmtime CLI, stage A precompiled once) |
| **P+** probe with host options | 12 | The same, with preopened directories, arguments or environment | The same runner; the header names `--dir`, `--env` and argv |
| **T** Stage 2 build tasks | 8 | The stage A/B/C chain, every compiler package built, native object checks | `aspect bootstrap stage2 -- verify` already is the fixed point; the rest are small AXL tasks (`.aspect/lib/elf-exports.axl` reads objects) |
| **C** CLI answers | 16 | The Rust-free `vesper` (`@vesper/cli`) against recorded answers (`goldens/cli_front`, `goldens/cli_test_engine`, 34k rows) and small CLI cases | Anvil or Vesper replay packages under `tests/cli/` that run `$VESPER` (the shipped Stage 2 build), as the cli-tests lanes do; needs an "answers v1" reader and blake3 in Vesper |
| **H** needs a host | 16 | Runs the frozen C runner `vwasm` next to wasmtime and compares memory digests, measures wasm memory, calls a core module through guest memory (`tour`), embeds the wasmtime API | Dropped, except `tour` (see the decision below) |
| **D** delete | 10 | Self-tests of the Rust answers kit (8) and the two recorders that need the Rust `vesper` at the tag | Deleted with the kit, in the last slice |

Four tests are `#[ignore]`d focused runs that other tests already cover (`typed_package_lint`,
`typed_package_lint_exposes_decline_reasons`, `wasm_component_targets`,
`hosted_sequence_runtime_objects`); they are deleted or converted last.

## Slices

1. **Probe runner and `wasm_seed_breadth`** (18 tests): done. `aspect acceptance test-wasm-probes` runs
   `tests/wasm-probes/`: 40 single-file probes and 2 package probes (the override test builds twice).
   Stage A is built from the seed once (about 70 s) and precompiled; a probe then takes about 0.4 s.
   One probe differs from the Rust test: `place_ir_package` answers 94, where the test asserted 91
   (a stale constant; the test was already red on main at 0c8d7d2b).
2. **`wasm_seed_package_io`** (120 of 140): done. `tests/wasm-probes/package-io/<test>/` holds 541 single-file
   probes and 9 package probes (the tests that write extra modules beside `lib.ves`). Sources and answers
   were dumped from a passing Rust run of the 140 tests, not retyped. A test that asserted a refusal text
   keeps it (`refused: E0302`); a test that only asserted a refusal records the diagnostic code it got
   today. Twenty tests stay in Rust for the slices
   that follow: 12 need preopened directories, arguments or environment (`--dir`, `--env`, argv in the
   probe header), 6 are `H` tests (vwasm or the seed runner), `stage2_ghost_evidence_leaves_identical_executable_bytes`
   compares two builds byte for byte (a probe that builds twice and compares), and
   `stage2_compiles_package_under_seed_runner` runs the seed's C runner.
   The probe header gained `fuel: N` (two tail-arena probes need 1.5 to 1.6 billion units) and `deps:` for
   `@vesper-std/NAME` and `PACKAGE=PATH` (`@vesper/native-walk` lives in `packages/vesper-codegen-walk`).
3. **`seed_runner` probes** (43 of 47): done. `tests/wasm-probes/seed-runner/<test>/` holds 443 single-file
   probes and 18 package probes (extra modules, or a dependency package beside `wrap/`), recorded from a passing
   Rust run like slice 2; 21 programs that the Rust test only built got stage A's answer today (the header says so).
   New probe headers: `heap: PAGES` (the wide, memory64 heap: `stage2_region_seq_limits` builds each program twice, so
   five `-wide` probes) and `stage2_compacts_clif_between_passes`, whose program now answers 42 when the retained heap is
   under the bound instead of returning the byte count. Left in Rust: the three `H` tests (`vwasm_matches_wasmtime_on_the_corpus`,
   `stage1_front_end_runs_under_vwasm`, `wasi_arguments_survive_guest_memory_growth`) and
   `stage2_reads_aggregate_constants_from_static_data`, which also looks for the constants' words in the core module's bytes.
   Two checks did not move: `stage2_region_seq_dependency_body_change` also asserted that restoring the dependency gives
   the same component bytes, and `stage2_preserves_region_runtime_across_reclamation_and_copy_reads` asserted that one diagnostic names `E0796:` exactly once (the probe checks that it appears).
3b. **`compiler_packages` `T` tests** (4 of 5): done. `tests/wasm-probes/compiler-packages/` holds 76 file probes (64 compiler
   packages with the answer of their table row, `nonzero` for the `NonZero` rows, plus the lowering, left-literal, float
   and `for` smokes, the unresolved-call refusal, the four build-support probes and the symbolic-source-contracts
   program) and the pinned-buffer package probe. Two probe headers show why the Rust tests were red on main:
   `stage2-werr-syms` is now refused by the type checker (`E0201`) before the wasm backend names a symbol, and
   `symbolic-source-contracts` called one-argument forms of `prove_module` and `verify_contracts` that gained bounds
   (the probe calls `verify_whole_module`); its case 11 (a five-parameter function must decline) now answers 11, recorded in `five-parameter-decline` as a `gap` probe of its own, so the other ten cases still must pass
   New headers: `expect: nonzero`, repeated `refused:` lines (all must appear) and `package: PATH` (build a repository
   package, here `packages/vesper-tool-proof`, instead of the probe's own). `stage2_fixed_point_lists_every_package` stays:
   it checks the package tables, which a probe cannot replace (slice 6 decides how `packages/` coverage is checked).
3c. **`wasm_seed_package_io` file-system probes** (7 of 12): done. `tests/wasm-probes/package-io-fs/` holds five file probes (two native-host file-system programs, relative paths over the `.` preopen, 17 preopens, the preopen-name overflow, `std_fs` high-level operations) and two package probes with a fixture tree (`list_dir`/`walk`; the final-symlink refusal, whose fixture files are `source.dat` and a `link.dat` symlink so that `vesper fmt` and the lint leave them alone). New probe headers: `dir: GUEST [= SUBDIR]` (a preopened directory), `left: GUEST/PATH = TEXT` (a file the run must leave) and `missing: GUEST/PATH`. Left in Rust: the three tests that need WASI arguments beyond argv0 (`std_env_high_level_ops_work_under_wasi`, `env_package_selects_wasi_arguments`, `arguments_and_environment_come_from_wasi`), because `wasmtime run --invoke` passes every trailing word to the function, plus the `H` tests and the seed-runner tests.
4. **`cli_test_engine`, `cli_front`, `compiler_packages` CLI cases**: an "answers v1" reader in Vesper, then replay over the shipped `vesper`. Waits on a trustworthy shipped Stage 2 `vesper` (#8319, #8299).
5. **`H` tests**: delete the vwasm differentials; keep their probe-shaped checks; move `tour` to `vesper run` when it hosts wasm.
6. **Delete the crate**: `goldens.rs`, the recorders, `support/`, the Cargo and Bazel entries, the `stage2_gate` and `stage2_runner` tags.

## Decision: the `H` tests (Matt, 2026-12-18: "drop it")

Sixteen tests need a wasm host that a CLI cannot be: they read a memory digest after a call
(`seed_runner` `vwasm_matches_wasmtime_on_the_corpus` and four more), call a core module with a
pointer and length pair (`tour`), or run a component with wasmtime's API. Decided: drop the
vwasm-against-wasmtime differential, because the seed's C runner is frozen and
`bootstrap/stage1.lock` already pins what it computes. Keep the checks that need no second
runner as probes, and run `tour` through `vesper run` once it hosts wasm. No Rust wasmtime shim
and no memory-digest option for `vesper run`.

## Per-test table

| File | Test | Lines | Bucket | What it does |
|---|---|---|---|---|
| cli_front | `cli_emit_lean_answers_generator_fixtures` | 64 | C | front-end answers of the CLI |
| cli_front | `cli_front_answers_as_recorded` | 137 | C | replays ~19k recorded answers (goldens/cli_front, 34k rows) through the built CLI |
| cli_front | `distinguishes_refusals_from_source_diagnostics` | 1426 | C | front-end answers of the CLI |
| cli_front | `missing_cli_corpus_root_fails` | 1218 | C | front-end answers of the CLI |
| cli_front | `record_cli_front_goldens` | 652 | D | records answers from the Rust vesper at the tag; only meaningful while Rust exists |
| cli_front | `typed_package_lint` | 115 | C | ignored focused run of the typed package lint |
| cli_front | `typed_package_lint_exposes_decline_reasons` | 100 | C | ignored focused run of the typed package lint |
| cli_front | `wasm_component_targets` | 1118 | H | ignored; embeds wasmtime API to run emitted components |
| cli_test_engine | `cli_test_engine_answers_as_recorded` | 269 | C | `vesper test` answers over the recorded goldens/cli_test_engine |
| cli_test_engine | `distinguishes_refusals_from_test_failures` | 13 | C | `vesper test` answers over the recorded goldens/cli_test_engine |
| cli_test_engine | `record_cli_test_engine_goldens` | 24 | D | records from the Rust vesper at the tag |
| cli_test_engine | `rewrites_the_jit_engine_like_the_rust_free_vesper` | 85 | C | `vesper test` answers over the recorded goldens/cli_test_engine |
| compiler_packages | `cli_build_tee_package_checks_vsys_before_park` | 78 | C | drives the Rust-free CLI package (@vesper/cli) on small inputs |
| compiler_packages | `cli_engines_override_matches_the_engines_module` | 42 | C | drives the Rust-free CLI package (@vesper/cli) on small inputs |
| compiler_packages | `cli_migrate_call_modes_package_lookup` | 51 | C | drives the Rust-free CLI package (@vesper/cli) on small inputs |
| compiler_packages | `cli_script_cli_lowering_matches_rust` | 96 | C | drives the Rust-free CLI package (@vesper/cli) on small inputs |
| compiler_packages | `cli_script_cmd_syntax_error_reports_diagnostics` | 33 | C | drives the Rust-free CLI package (@vesper/cli) on small inputs |
| compiler_packages | `doc_admits_empty_and_comment_only_modules` | 37 | C | drives the Rust-free CLI package (@vesper/cli) on small inputs |
| compiler_packages | `doc_formats_multi_digit_parser_diagnostic_code` | 29 | C | drives the Rust-free CLI package (@vesper/cli) on small inputs |
| compiler_packages (done) | `stage2_build_support_packages` | 114 | T | stage A builds every compiler package / package probes |
| compiler_packages (done) | `stage2_compiles_compiler_packages` | 95 | T | stage A builds every compiler package / package probes |
| compiler_packages (done) | `stage2_declares_pinned_buffers` | 23 | T | stage A builds every compiler package / package probes |
| compiler_packages | `stage2_fixed_point_lists_every_package` | 98 | T | stage A builds every compiler package / package probes |
| compiler_packages (done) | `stage2_symbolic_calls_and_while_invariants` | 99 | T | stage A builds every compiler package / package probes |
| fixed_point | `hosted_sequence_runtime_objects` | 8 | T | ignored; needs runtime objects from the Aspect qualification task |
| fixed_point | `stage2_native_objects` | 19 | T | reads ELF/COFF/Mach-O with the object crate; .aspect/lib/elf-exports.axl exists |
| fixed_point | `stage2_self_compilation_fixed_point` | 51 | T | stage A/B/C chain under the pinned wasmtime CLI; `aspect bootstrap stage2 -- verify` is the same check |
| goldens | `a_declined_case_keeps_its_row` | 11 | D | self-test of the Rust answers kit; goes with the kit |
| goldens | `a_stream_is_text_up_to_the_limit_and_a_digest_beyond` | 21 | D | self-test of the Rust answers kit; goes with the kit |
| goldens | `bless_rewrites_adds_and_drops_rows_and_keeps_the_provenance` | 31 | D | self-test of the Rust answers kit; goes with the kit |
| goldens | `check_fails_on_a_row_no_case_names` | 10 | D | self-test of the Rust answers kit; goes with the kit |
| goldens | `check_reports_a_missing_row_and_a_difference` | 24 | D | self-test of the Rust answers kit; goes with the kit |
| goldens | `escapes_round_trip` | 17 | D | self-test of the Rust answers kit; goes with the kit |
| goldens | `record_refuses_a_duplicate_case` | 8 | D | self-test of the Rust answers kit; goes with the kit |
| goldens | `rows_render_sorted_and_parse_back` | 19 | D | self-test of the Rust answers kit; goes with the kit |
| seed_runner | `stage1_front_end_runs_under_vwasm` | 54 | H | runs the frozen C runner vwasm next to wasmtime and compares traps, results, stdout and a memory digest |
| seed_runner (done) | `stage2_accepts_slice_arguments_split_at_a_shared_bound` | 34 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_byte_strings_are_read_only` | 70 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_calls_an_indexed_callable` | 46 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_checks_explicit_argument_modes` | 171 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_checks_explicit_method_receiver_modes` | 66 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_checks_implicit_sequence_view_loans` | 83 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_checks_independent_projection_modes` | 145 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_checks_linear_handler_resumptions_on_each_path` | 118 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_checks_named_pattern_rests` | 103 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_compacts_clif_between_passes` | 162 | H | measures retained wasm memory of a 600k-block program (host memory accounting) |
| seed_runner (done) | `stage2_dereferences_region_boxes` | 81 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_distinguishes_negation_and_integer_complement` | 38 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_executes_wide_integer_surface_operators` | 41 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_expands_hygienic_call_sugar_with_lazy_syntax` | 79 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_expands_transparent_type_aliases` | 46 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_falls_through_failed_match_guards` | 82 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_folds_constant_dependencies_across_modules` | 138 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_keeps_projected_loans_while_evaluating_arguments` | 88 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_matches_inclusive_integer_ranges` | 75 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_option_try_returns_to_its_owner` | 192 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_preserves_region_runtime_across_reclamation_and_copy_reads` | 208 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner | `stage2_reads_aggregate_constants_from_static_data` | 144 | H | runs the frozen C runner vwasm next to wasmtime and compares traps, results, stdout and a memory digest |
| seed_runner (done) | `stage2_refuses_overlapping_slice_arguments_with_constant_bounds` | 22 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_refuses_str_arguments_to_string_parameters` | 70 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_region_seq_action_traces` | 77 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_region_seq_dependency_body_change` | 41 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_region_seq_limits` | 128 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_region_seq_rejections` | 363 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_region_seq_storage` | 71 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_rejects_calls_to_undeclared_functions` | 29 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_requires_named_trait_evidence_at_cross_module_calls` | 114 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_reserves_lent_closure_capture_loans` | 44 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_resolves_escaped_lower_names` | 37 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_resolves_named_array_type_lengths` | 89 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_resolves_trait_and_model_names_in_their_modules` | 60 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_result_propagation_prefers_the_local_fail_handler` | 59 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_routes_multi_effect_handler_clauses` | 59 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_runs_imported_catalog` | 758 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_shares_nested_or_pattern_arms` | 67 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_tracks_indexed_loans_while_evaluating_arguments` | 109 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_updates_structs_in_source_order` | 62 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_validates_constant_initializers` | 37 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_wasm_resolves_scoped_models_and_derives` | 26 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner (done) | `stage2_wasm_uses_the_projected_integer_width` | 35 | P | stage A builds a probe; asserts an answer or a refusal text |
| seed_runner | `vwasm_matches_wasmtime_on_the_corpus` | 354 | H | runs the frozen C runner vwasm next to wasmtime and compares traps, results, stdout and a memory digest |
| seed_runner | `wasi_arguments_survive_guest_memory_growth` | 125 | H | runs the frozen C runner vwasm next to wasmtime and compares traps, results, stdout and a memory digest |
| tour | `tour_core_module_answers_requests` | 19 | H | core module driven through guest memory (request/response); needs a host with memory access |
| wasm_seed_breadth (done) | `const_tables_run_like_the_evaluator` | 28 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `dyn_checker_package_builds_and_runs` | 22 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `element_path_indices_are_evaluated_before_the_operands` | 86 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `element_path_operands_that_mention_the_sequence_run_first` | 39 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `element_paths_run_like_the_evaluator` | 60 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `fip_and_ir_check_packages_build_and_run` | 39 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `i128_runs_like_the_evaluator` | 54 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `inout_cell_survives_a_reset_to_an_older_mark` | 24 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `inout_field_push_survives_a_heap_reset` | 38 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `mutable_element_views_build_when_reached` | 15 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `narrow_integers_run_like_the_evaluator` | 79 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `place_ir_package_builds_and_runs` | 25 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `root_package_overrides_a_dependency_module` | 78 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `sequences_and_strings_run_like_the_evaluator` | 5 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `str_literals_return_packed_views` | 26 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `try_get_mut_runs_like_the_evaluator` | 48 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `u128_runs_like_the_evaluator` | 21 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_breadth (done) | `unused_wide_literal_does_not_block_wasm_build` | 16 | P | stage A builds probes; asserts main's answer (evaluator-recorded) |
| wasm_seed_package_io | `arguments_and_environment_come_from_wasi` | 71 | P+ | probe with preopened directories, arguments or environment (wasmtime --dir/--env/argv) |
| wasm_seed_package_io (done) | `boxes_and_recursive_enums_run_like_the_evaluator` | 10 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `caught_failures_agree_on_the_remaining_linear_fields` | 68 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `chapter_one_wal_exits_preserve_ownership` | 25 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `closure_creation_transfers_linear_ownership_once` | 56 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `dynamic_slice_order_stays_in_the_proving_branch` | 228 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `empty_views_at_heap_end_reject_writes` | 53 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io | `env_package_selects_wasi_arguments` | 78 | P+ | probe with preopened directories, arguments or environment (wasmtime --dir/--env/argv) |
| wasm_seed_package_io (done) | `fail_effect_calls_preserve_the_enclosing_obligations` | 43 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `file_system_runs_like_the_native_host` | 31 | P+ | probe with preopened directories, arguments or environment (wasmtime --dir/--env/argv) |
| wasm_seed_package_io | `front_end_parses_under_wasmtime_and_vwasm` | 144 | H | needs vwasm, a process, wasmtime API or goldens kit |
| wasm_seed_package_io (done) | `linear_field_floor_requires_consuming_the_aggregate` | 33 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `linear_field_moves_account_for_the_remaining_places` | 105 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `linear_temporaries_must_be_consumed` | 40 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `nested_call_owners_preserve_the_first_enclosing_graph` | 61 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `nested_projections_through_an_inferred_callback` | 53 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `nested_slice_loans_check_prefixes_at_each_stored_offset` | 66 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `nested_slice_loans_hold_the_match_receiver_until_exit` | 77 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `nested_slice_loans_keep_field_and_element_order` | 64 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `nested_slice_loans_respect_call_boundaries_and_shared_reads` | 62 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `nested_slice_loans_use_the_parent_coordinates` | 63 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `nested_slice_loans_write_back_current_element_fields` | 113 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `preopen_name_overflow_fails_every_path` | 138 | P+ | probe with preopened directories, arguments or environment (wasmtime --dir/--env/argv) |
| wasm_seed_package_io (done) | `relative_paths_use_the_dot_preopen` | 47 | P+ | probe with preopened directories, arguments or environment (wasmtime --dir/--env/argv) |
| wasm_seed_package_io | `remove_dir_all_deletes_nested_tree_under_wasi` | 82 | H | needs vwasm, a process, wasmtime API or goldens kit |
| wasm_seed_package_io (done) | `result_propagation_stops_at_the_matching_handler` | 37 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `scope_checks_both_children_across_return_boundaries` | 30 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `scoped_slice_access_preserves_sibling_and_frame_bytes` | 65 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io | `seed_runner_grants_only_the_named_files_and_modes` | 66 | H | needs vwasm, a process, wasmtime API or goldens kit |
| wasm_seed_package_io (done) | `stage2_binds_pattern_names_across_generator_suspension` | 38 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_borrows_push_generator_sources_through_consumers` | 64 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_bracket_predictions_match_lowering` | 24 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_checks_effect_rows_of_owned_stream_loops` | 112 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_checks_ghost_obligations_before_erasure` | 86 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io | `stage2_collects_package_under_wasi` | 40 | P+ | probe with preopened directories, arguments or environment (wasmtime --dir/--env/argv) |
| wasm_seed_package_io | `stage2_compiles_package_to_runnable_wasm` | 77 | H | needs vwasm, a process, wasmtime API or goldens kit |
| wasm_seed_package_io | `stage2_compiles_package_under_seed_runner` | 69 | H | needs vwasm, a process, wasmtime API or goldens kit |
| wasm_seed_package_io (done) | `stage2_consumes_linear_streams_only_on_exhaustion` | 62 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_delegates_generic_constructors` | 43 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_delegates_to_fresh_and_local_generators` | 70 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_delegation_moves_affine_items_and_fuses_on_failure` | 58 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_derives_canonical_generator_stream_conformances` | 109 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_drives_owned_streams_through_static_pacts` | 111 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_drives_owned_streams_with_inherent_next` | 56 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_editor_guard_counts_effect_grade_terms` | 40 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_editor_reset_reindexes_and_restores_scopes` | 48 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_exhausts_owned_linear_delegates` | 86 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_field_floors_survive_aliases_and_combined_qualifiers` | 48 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_first_class_handler_corpus` | 73 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_fuses_linear_generator_after_consuming_its_capture_on_failure` | 100 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_generators_hold_owned_sequences_in_their_frames` | 112 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_generators_hold_owned_strings_in_their_frames` | 47 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_generators_transfer_noncopy_locals_between_polls` | 65 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io | `stage2_ghost_evidence_leaves_identical_executable_bytes` | 27 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_ghost_projection_uses_resolved_package_declarations` | 34 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_handles_a_linear_generators_complete_effect_row` | 48 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_handles_implicit_emit_with_state_and_captures` | 237 | H | needs vwasm, a process, wasmtime API or goldens kit |
| wasm_seed_package_io (done) | `stage2_infers_generator_items_and_resumes_composite_operands` | 29 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_infix_grouping_matches_lowering` | 90 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_inlines_borrowed_generators_into_other_modules` | 38 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_inlines_delegating_generators_over_borrowed_fields` | 43 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_inlines_generators_with_borrowed_parameters` | 35 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_keeps_linear_resumptions_across_owned_sequence_loops` | 49 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_lexer_entry_profiles_and_preflight` | 158 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_lexer_limit_exits_preserve_columns` | 64 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_lowers_generators_with_types_from_the_checker` | 39 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_lowers_linear_generators_that_destructure_over_ordinary_effects` | 53 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_lowers_owned_loops_over_rows_in_any_order` | 89 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_macro_parameters_skip_out_and_escrow` | 32 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_modal_dispatch_handles_missing_dangling_and_shadowed_rows` | 76 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_modal_generic_results_preserve_all_sources` | 69 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_modal_graph_transfer_uses_source_declarations` | 134 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_modal_lexical_and_signature_crossings` | 42 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_modal_package_crossings_follow_free_functions` | 47 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_moves_a_named_affine_stream_before_stepping` | 80 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_moves_affine_sources_owned_by_handler_bodies` | 78 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_moves_linear_generator_captures_along_selected_edges` | 55 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_package_fields_follow_renamed_owner_bounds` | 23 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_parser_restores_depth_across_expression_entries` | 117 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_polls_borrowed_and_boxed_dynamic_streams` | 142 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_preserves_copy_match_bindings_across_generator_resumes` | 63 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_preserves_generator_comparison_operand_widths` | 39 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_preserves_open_tails_when_inferring_effect_row_remainders` | 74 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_preserves_scoped_generator_dictionaries` | 216 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_pure_copy_linear_generator_drains_remaining_items` | 39 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_push_style_consumers_may_break` | 76 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_push_style_consumers_may_continue_and_return` | 55 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_ranged_tokens_preserve_dispatch_rows` | 63 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_recovery_events_stop_before_eof` | 93 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_resumes_generator_loops_over_fresh_owned_sources` | 43 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_resumes_generator_loops_over_named_sequences` | 129 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_resumes_generator_operands_in_evaluation_order` | 36 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_resumes_generator_ranges_at_the_latch` | 53 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_resumes_generators_inside_branches_and_loops` | 60 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_resumes_inherent_generator_methods` | 51 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_resumes_inline_generators_with_copy_captures` | 132 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_resumes_inline_generators_with_enclosing_generics` | 22 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_resumes_linear_generator_effects_with_a_live_capture` | 75 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_resumes_owned_inline_captures_and_dynamic_stream_loops` | 77 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_resumes_straight_line_generator_and_fuses_after_exhaustion` | 88 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_resumes_through_marker_effect_calls` | 35 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_resumes_typed_copy_initializers` | 36 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_retains_sink_owned_linear_generator_captures` | 78 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_runs_effect_polymorphic_generators_over_copy_callbacks` | 30 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_runs_generators_over_labeled_rows` | 21 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_semver_export_compatibility` | 24 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_source_contracts` | 410 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_specializes_generic_pact_stream_receivers` | 130 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_specializes_linear_generator_captures_and_exhaustion` | 47 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_specializes_owned_adapters_only_when_nested_poll_effects_are_available` | 65 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_specializes_owned_adapters_with_effect_row_remainders` | 118 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_specializes_owned_adapters_with_multiple_and_effectful_bounds` | 131 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_specializes_owned_adapters_with_polymorphic_effect_rows` | 110 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_specializes_owned_adapters_with_recursive_pact_evidence` | 177 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_specializes_owned_loops_with_exact_stream_arguments` | 90 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_specializes_owned_loops_with_explicit_pact_evidence` | 113 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_specializes_owned_loops_with_symbolic_stream_arguments` | 93 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_suspends_inside_inclusive_range_for_loops` | 59 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_suspends_inside_range_for_loops` | 36 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_suspends_inside_try_operands` | 21 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_transfers_linear_capture_owners_in_yield_order` | 25 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_transfers_linear_generator_items_through_owned_iteration` | 80 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_transfers_nested_linear_generator_items` | 65 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `stage2_types_suspending_matches_in_copy_bounded_generic_generators` | 54 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io | `std_env_high_level_ops_work_under_wasi` | 103 | P+ | probe with preopened directories, arguments or environment (wasmtime --dir/--env/argv) |
| wasm_seed_package_io (done) | `std_fs_bounded_source_read_refuses_final_symlinks_under_wasi` | 86 | P+ | probe with preopened directories, arguments or environment (wasmtime --dir/--env/argv) |
| wasm_seed_package_io (done) | `std_fs_high_level_ops_work_under_wasi` | 26 | P+ | probe with preopened directories, arguments or environment (wasmtime --dir/--env/argv) |
| wasm_seed_package_io (done) | `std_fs_list_dir_and_walk_work_under_wasi` | 89 | P+ | probe with preopened directories, arguments or environment (wasmtime --dir/--env/argv) |
| wasm_seed_package_io (done) | `swap_loop_exchanges_pre_update_values_and_rejects_invalid_places` | 43 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io | `sync_dir_invokes_descriptor_sync_and_propagates_errors` | 133 | H | needs vwasm, a process, wasmtime API or goldens kit |
| wasm_seed_package_io (done) | `tail_arena_checked_source_specialization_preserves_both_observables` | 295 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `tail_arena_checker_window_checks_bounds_before_allocating` | 39 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `tail_arena_reads_only_parser_generated_word_literals` | 197 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `tail_arena_span_lookup_preserves_duplicate_selection_and_boundaries` | 42 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `tail_arena_type_rows_refuse_narrowing_and_conflicts` | 63 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io (done) | `tail_arena_witness_checks_the_extracted_bump` | 443 | P+ | probe with preopened directories, arguments or environment (wasmtime --dir/--env/argv) |
| wasm_seed_package_io (done) | `too_many_preopens_fail_every_path` | 37 | P+ | probe with preopened directories, arguments or environment (wasmtime --dir/--env/argv) |
| wasm_seed_package_io (done) | `tracked_containers_and_overwrites_preserve_obligations` | 60 | P | stage A builds a probe; asserts an answer or a refusal text |
| wasm_seed_package_io | `wasm_backend_emits_runnable_core_under_seed_runner` | 81 | H | needs vwasm, a process, wasmtime API or goldens kit |
| wasm_seed_package_io | `write_stdout_and_write_stderr_emit_to_wasi_streams` | 65 | H | needs vwasm, a process, wasmtime API or goldens kit |
