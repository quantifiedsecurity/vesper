# Nexus host coverage

This inventory uses `be5ad78f9` as the comparison point. Its 75 Rust tests include four ABBA benchmarks. The links below point to the current suites, which retain the original checks. The new interpreter suite adds core validation and execution coverage. See the [interpreter guide](README.md) for binary limits, supported component shapes, corpus counts and measurement conditions.

## Consumers and runtime boundaries

The workspace includes `vesper-nexus` as a member. No other workspace Cargo manifest depends on this crate. The in-tree callers of its public API are its own host modules and integration tests. The crate is marked `publish = false`. This inventory covers callers in the repository.

- The default `component-host` feature exposes Wasmtime through `NexusEngine`, compiled components, stores, memories, generated linker code and the WasmFX probe. The `ring-host` feature selects Wasmi for filters, even when both features are enabled. The two engines meter filters differently.
- Rust uses `wit-parser` to resolve packages, `vesper-ffi` for grant layouts and `vesper-simpulse` for dispatch. The test harness uses `wat` to encode text. The candidate consumes binary Wasm and reads the ring filters and WasmFX Yield program directly from WAT. Generated Rust bindings still target Wasmtime.
- `vesper-port-harness` builds the Vesper object. `vesper-port-abi` provides its Rust calling convention. The [binding facade](../src/interpreter.rs) exposes the native candidate under `cfg(vesper_port)`. The core validation, linking and execution entry points accept bytes and host-owned buffers. They do not expose a Wasmtime engine or a Rust `Future`.

## Test map

The counts are for the original suites. A row describes every original case in that group, including any checks that still require Rust.

| Suite | Original cases | Vesper coverage and remaining host responsibilities |
| --- | ---: | --- |
| [Fuel unit tests](../src/fuel.rs) | 4 | `fuel_charge` covers overrun, Rust comparison and ABBA. The round-robin requeue case is exercised by `native_round_robin_and_simpulse_match_every_slice` in the Pulse suite. |
| [Ring unit tests](../src/ring.rs) | 2 | `ring_geometry_pages` covers geometry comparison and ABBA. |
| [Table unit tests](../src/table.rs) | 5 | `table_begin_borrow`, `table_end_borrow`, `table_drop_check` and `table_transfer_check` cover the transition comparison and ABBA. The Vesper table also checks transfer refusal and slot retirement at the ceiling. |
| [Table integration](../tests/table.rs) | 5 | 128,000 randomized operations compare the Vesper word table and Rust generic table to the same independent live-handle map. The Vesper table owns the free list, tenant checks, borrow counts, transfer, generation limits, reclamation and retirement. The component suite checks guest lowering, teardown, stale handles and tenant separation against Vesper blob slots. The Vesper host supplies distinct issuers for cross-table checks. Rust owns generic payloads, parent obligations and the counted leaks of dropped `WitOwn` and `WitBorrow` values. |
| [Lean model](../tests/lean_model.rs) | 3 | Both tables replay 4,800 operations under the same low generation ceiling. Responses match the executable Lean model. The model proofs cover the model, and the separate blob allocator has component tests. |
| [Components](../tests/components.rs) | 10 | The WIT golden test checks the world. `wasm_host`, `wasm_instantiate_component`, `wasm_call`, `wasm_state`, `wasm_take_rejections` and `wasm_destroy` exercise own/borrow/consume, active lends, repeated drops, invalid integers, scoped tickets, fuel, exclusive admission and rollback. Explicit destruction is covered. `dropped_instance_is_a_counted_leak` still depends on Rust drop auditing. |
| [Scheduling](../tests/fuel.rs) | 6 | `wasm_admit`, `wasm_dispatch`, `wasm_progress`, `wasm_cancel` and `wasm_replay` cover preemption, deterministic accounting, epochs, custom order, failed admission and recovery from invalid scheduler choices. A caller drives individual dispatches. Rust retains the `QuantumScheduler` trait and executor. |
| [SimPulse](../tests/pulse.rs) | 6 | The slice and journal comparisons check every dispatch, fairness, seeded order, replay, divergence recovery and trap removal. `wasm_record_journal` and `wasm_play_journal` handle the scheduling events used here. The full simulator, task inspection and timer and I/O events remain Rust APIs. |
| [Shared ring](../tests/ring.rs) | 8 | `wasm_filter_ring`, `wasm_add_filter`, lease, release, apply and metrics check grant bytes, two-tenant in-place transforms, direct text and binary filters, budget and contract failures, foreign leases, unaligned input and looping startup. The host supplies the backing image. The Linux native allocation test checks both Vesper paths on the same workload as Rust. The Rust API retains automatic leak counting. |
| [Tenant rings](../tests/tenant_ring.rs) | 10 | `wasm_tenant_*` checks direct text and binary input, tenant registration, separate images, filter results, read and write isolation, end-of-image traps, cross-tenant and foreign leases, slot counts and stale tokens. `wasm_tenant_remove` counts revoked leases at cleanup. The shared broker comparison retains Rust's raw memory access. The owned Vesper API copies at the producer boundary and cannot observe the instant a caller discards a token. |
| [WasmFX](../tests/wasmfx.rs) | 1 | The Vesper reader lowers the Yield producer with `cont.new`, `resume` and `suspend`. Tests compare the resulting sections and execution to Rust-encoded inputs and check both name and type errors. Rust probes the host engine. Other stack-switching signatures remain outside this profile. |
| [WIT generation](../tests/wit_gen.rs) | 15 | `wit_vesper` and `wit_rust` cover three golden worlds, deterministic text and capability shape, keywords, file-level aliases, prerelease and build versions, reachable export types, shared declaration chains, unsupported and malformed inputs, collisions and mutations. The blob and KV suites compare successful calls and traps. The generated wrong-world export test uses Wasmtime. Generated host traits, export lookup and Wasmtime integration still execute in Rust. |

## Additional differential coverage

[Core interpreter tests](../tests/interpreter.rs) run the pinned core scripts, including SIMD, GC, exceptions, typed references, linking, multi-memory and memory64. They compare results, memory, traps and fuel against Wasmtime under the bounds in the guide. Every validation-only module and each stack-exhaustion fuel exception is accounted for separately.

The original component texts are `BLOB_PLUGIN`, `KV_GUEST`, `CTOR_THEN_TRAP` and `CTOR_NO_RUN`. The suite also checks persistent guest state, startup rollback, private tables, resource transfer, the full KV store fixture with cursors, and resumable batches of different compiled guests. Acceptance of these worlds does not imply support for arbitrary nested components or all canonical ABI options.

Production still needs the broader host APIs, automatic cleanup guarantees, package resolution and general Wasm profiles above. Keep the Rust engines and generator available while those gaps remain.
