# Chapter 1 validation

**Owner review required.** The [review table](REVIEW-STATUS.md) lists the obligations for the [Typst manuscript](content.typ). Publication remains unverified. The standalone WAL checks cover a transaction with a single slot. The linked allocator checks cover the exported leaf. Neither establishes general compiler refinement.

## Reproducing the checks

Run from the repository root. Uppercase arguments denote paths to the named tools or artifacts. Use a single source tree for the compiler, generated modules and publication. Keep the original and optimized outputs for comparison.

| Command | Evidence required |
| --- | --- |
| `bazel build //:cli_wasm //:port_builder //:vesper_shipped_compiler` | A composed CLI, a Stage 2 builder and the shipped native executable. |
| `aspect manuscript test` | Structural checks on the evidence tasks. |
| `aspect acceptance test-wasm-probes -- --stage2 STAGE2.wasm --only nested_projections_through_an_inferred_callback` | Both projections checked. Disjoint returns 42 and overlapping fails with E0301. |
| `WASMTIME run --dir . CLI.wasm check examples/rejected/error_unwind.ves --json` | One E0402 on the abortable call while `tx` is live. |
| `aspect acceptance test-wasm-probes -- --stage2 STAGE2.wasm --only chapter_one_wal_exits_preserve_ownership` | The WAL executable returns zero and unwinding past the owner fails with E0402. |
| `aspect acceptance test-wasm-probes -- --stage2 STAGE2.wasm --only result_propagation_stops_at_the_matching_handler` | All three cases checked. The outer ticket yields 42, the lost local gives E0402 and the skipped move gives E0309. |
| `aspect acceptance test-wasm-probes -- --stage2 STAGE2.wasm --only fail_effect_calls_preserve_the_enclosing_obligations` | Four cases check the borrowed owner, skipped move and two ways of losing a local ticket. |
| `aspect manuscript grammar-evidence -- LEAN` | Verify the 731 grammar rules, 78,358 decisions and 250 traces, including escrow and negative controls. Replay the 37 theorem roots. |
| `WASMTIME run --dir . CLI.wasm test packages/vesper-loom-calculus/src/solve.ves --json` | All 34 solver tests pass, including `test_visit_queue`, where the snapshot contains two live edges after three edge writes. The Chapter 1 audit checks `scheduled_graph` and `scheduled_snapshot` for arbitrary valid inputs. |
| `aspect manuscript arena-evidence -- tests/fixtures/lean_extract/arena/allocate_once.ves LEAN WASMTIME CLI.wasm` | Check both linked allocator symbols against the original and optimized extractions. General lowering and dynamic requests require the Chapter 1 gate and the additional proof in item 10. |
| `aspect manuscript wal-evidence -- WASMTIME STAGE2.wasm CLI.wasm LEAN CANDIDATE.wasm` | Byte equality for the WAL core, source and listing correspondence, and kernel replay. |
| `aspect manuscript wal-native -- WASMTIME CLI.wasm AARCH64_GCC QEMU` | Plain and optimized Linux binaries and negative controls. Set `WAL_ARM_SYSROOT` to the cross sysroot. AArch64 execution here uses emulation. |
| `aspect manuscript bootstrap-evidence -- WASMTIME CLI.wasm LEAN CANDIDATE.wasm CORE.wasm WAC` | A compiler fixed point, matched CLI core and composition, and the WAL comparison across generations. |
| `aspect manuscript chapter-one -- WASMTIME CLI.wasm LEAN TYPST VESPER` | Fresh extractions, exact dependency checks, kernel replay and permitted axioms for the evidence matrix. |
| `aspect manuscript check-draft -- WASMTIME CLI.wasm LEAN TYPST PDF` | Draft verification against the generated PDF and its source inputs. |

The release check also requires the publication checks in the [manuscript guide](README.md). Compare the scope of each theorem with the claim in Appendix A.1. A declaration inventory alone cannot establish correspondence to executable code.
