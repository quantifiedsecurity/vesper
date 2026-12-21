# Library comparison coverage

The eleven groups below cover 209 Cargo integration targets and the Loom TUF
executable suites. Inspect the [workspace](../../Cargo.toml) with
`cargo metadata --locked --no-deps --format-version 1` to identify test
targets and direct workspace consumers, including optional and development
dependencies. Cargo names omit the `vesper-` prefix. Also run each crate's
unit tests and check its feature combinations. The Loom lists identify
external path dependencies on the library packages and their subpackages.
A dash means no matching declaration in that manifest inventory. Build scripts, FFI and external users
can call a library without a manifest dependency.

## Reading the evidence

A target or gate configuration identifies a check. Passing it only covers
the exercised paths. Record the candidate and reference revisions, feature
flags, device, workload, differences and skips with the review. Keep software
and hardware results separate. A skipped capability needs a run on a
supporting host before it can count toward coverage.

The [Rust exit plan](../maintenance/rust-exit-plan.md) requires full behavior,
zero differential mismatches, passing tests against the Vesper build, ABBA
timings and replacement coverage for Rust tests. Run `aspect ci flip-gate -- <crate>`
where configured and check downstream consumers. Track ratios above 1.5× in
a speed follow-up. The [status table](../../.aspect/rust-census.axl) records
the scope of each implementation. A completed library can still have host
bindings and independent comparison tests.

## Warp TLS and QUIC

Transport parameters and handshake transcripts exercise protocol state. Live peer loss, migration, replay decisions and allocation bounds need separate checks.

| Library | Cargo integration targets | Direct Cargo consumers | Crate gate |
| --- | --- | --- | --- |
| [`warp-tls`](../../crates/vesper-warp-tls/) | `endpoint_standalone`, `handshake`, `params`, `zero_rtt` | `warp` | [config](../../crates/vesper-warp-tls/flip-gate.json) |
| [`warp`](../../crates/vesper-warp/) | `ack_tracking`, `endpoint`, `endpoint_zero_alloc`, `frames`, `handshake_endpoint`, `headers`, `lean_model`, `lifecycle_endpoint`, `lifecycle_frames`, `lifecycle_rest`, `pacing_lead`, `packet_number`, `quinn_interop`, `recovery`, `review_fixes`, `stream_endpoint`, `stream_limits`, `stream_zero_alloc`, `streams`, `tcp_bbr`, `zero_alloc` | — | — |
| [`warp-crypto`](../../crates/vesper-warp-crypto/) | `protection`, `rfc9001_vectors`, `zero_alloc` | `warp`, `warp-tls` | — |
| [`warp-bbr`](../../crates/vesper-warp-bbr/) | `divergence`, `lean_model`, `properties`, `simulator`, `zero_alloc` | `warp` | — |
| [`warp-shard`](../../crates/vesper-warp-shard/) | `divergence`, `equivalence`, `million`, `rekey`, `rss`, `zero_alloc` | `warp` | — |
| [`warp-wheel`](../../crates/vesper-warp-wheel/) | `alloc`, `alloc_audit`, `divergence`, `layers`, `model`, `port_memory`, `wheel` | `warp` | — |
| [`warp-tcp`](../../crates/vesper-warp-tcp/) | `alloc`, `controller`, `divergence`, `ffi_layout`, `fixtures`, `malformed`, `state_machine`, `transfer`, `units` | `warp` | — |

- **warp-tls** — Compare transcripts, parameters and replay decisions against rustls. Loom callers include `@vesper-test/chorus-warp`, `@vesper-test/prism-h3-interop`, `@vesper-test/prism-warp-live`, `@vesper-test/prism-warp-peer`, `@vesper-test/warp-cache`, `@vesper-test/warp-retry`, `@vesper/chorus-warp`, `@vesper/flux-tls`, `@vesper/prism-h3-endpoint`, `@vesper/prism-h3-linux`, `@vesper/prism-h3-warp`.
- **warp** — Replay endpoint events, recovery and stream scheduling against Warp and Quinn. Retain allocation and Lean checks. Loom callers include `@vesper-test/chorus-warp`, `@vesper-test/prism-h3-interop`, `@vesper-test/prism-warp-live`, `@vesper-test/prism-warp-peer`, `@vesper-test/warp-cache`, `@vesper/chorus-warp`, `@vesper/prism-h3-endpoint`, `@vesper/prism-h3-linux`, `@vesper/prism-h3-warp`, `@vesper/warp-streams`, `@vesper/warp-streams-replay`, `@vesper/warp-tls`.
- **warp-crypto** — Compare protected packets to RFC vectors and the Rust oracle. Loom callers include `@vesper-test/chorus-warp`, `@vesper-test/prism-h3-interop`, `@vesper-test/prism-warp-live`, `@vesper-test/prism-warp-peer`, `@vesper-test/warp-cache`, `@vesper-test/warp-retry`, `@vesper/chorus-warp`, `@vesper/prism-h3-endpoint`, `@vesper/prism-h3-linux`, `@vesper/prism-h3-warp`, `@vesper/warp-tls`.
- **warp-bbr** — Compare controller state at every simulator step and retain Lean traces. Loom callers include `@vesper-test/prism-warp-live`, `@vesper/warp-tls`.
- **warp-shard** — Compare RSS ownership and rekey transitions at scale.
- **warp-wheel** — Compare timer firings, layer boundaries and allocation counts.
- **warp-tcp** — Compare controller state, wire layout, allocation counts and transfer failures.

## Prism H3

Frame and QPACK byte comparisons cover encoding. Exercise cancellation and datagram fallback with independent peers and the live Warp adapter.

| Library | Cargo integration targets | Direct Cargo consumers | Crate gate |
| --- | --- | --- | --- |
| [`prism-h3`](../../crates/vesper-prism-h3/) | `divergence`, `endpoint_standalone`, `frame_codec`, `h3_mem`, `message_rules`, `port_differential`, `priority_bodies`, `qpack_encode_golden`, `qpack_qifs`, `qpack_rfc`, `qpack_tables`, `robustness`, `webtransport_mem`, `wtransport_interop` | — | [config](../../crates/vesper-prism-h3/flip-gate.json) |

- **prism-h3** — Compare H3 events, QPACK bytes and WebTransport streams with both adapters and independent peers. Loom callers include `@vesper-test/chorus-warp`, `@vesper-test/prism-warp-live`, `@vesper-test/prism-warp-peer`, `@vesper/chorus-warp`, `@vesper/prism-hpack`.

## Loom TUF

The executable suites replay verifier fixtures and exported calls. Check checkpoint recovery, expiration, malformed metadata and network failures on each supported host.

| Library | Cargo integration targets | Direct Cargo consumers | Crate gate |
| --- | --- | --- | --- |
| [`loom-tuf`](../../packages/vesper-loom-tuf/) | — | — | — |

- **loom-tuf** — Compare signed target lookup, update failures and checkpoint recovery to Tough. Loom callers include `@vesper/loom-tuf-exports-replay`, `@vesper/loom-tuf-replay`.

Run the [verifier](../../tests/executable/loom-tuf/) and [export](../../tests/executable/loom-tuf-exports/) suites. The TUF package has no Cargo target.

## Flux

Codec and query comparisons cover individual kernels. Check Kafka wire behavior, crash recovery, rescaling and durable state with real storage.

| Library | Cargo integration targets | Direct Cargo consumers | Crate gate |
| --- | --- | --- | --- |
| [`flux`](../../crates/vesper-flux/) | `checkpoints`, `cluster`, `dbsp`, `durable`, `kafka`, `kernels`, `lean_model`, `live_rescale`, `platform_recovery`, `port_memory`, `recovery`, `rescale`, `sources_sinks` | — | — |
| [`quarry`](../../crates/vesper-quarry/) | `direct_io`, `durable`, `lean_model`, `pages`, `planner_spec`, `port_bazel`, `port_memory`, `sql`, `store`, `store_concurrency`, `store_crash`, `store_index`, `store_ssi`, `vector`, `vector_join`, `vesper_device`, `vesper_durable`, `vesper_pool`, `vesper_sim_device`, `vesper_wal` | `flux`, `tempest` | — |

- **flux** — Replay Kafka exchanges and compare durable state before and after restart and rescale. Loom callers include `@vesper/beacon-arrow-grpc`, `@vesper/beacon-arrow-ipc`.
- **quarry** — Replay durable Flux state across crash recovery, concurrent transactions and direct I/O.

## Beacon Arrow

Column and wire comparisons need a live Collector round trip with compressed batches, TLS and backpressure.

| Library | Cargo integration targets | Direct Cargo consumers | Crate gate |
| --- | --- | --- | --- |
| [`beacon-arrow`](../../crates/vesper-beacon-arrow/) | `beacon_build`, `cbor_port`, `collector`, `grpc`, `grpc_secure`, `interoperability`, `lean_model`, `otap`, `otap_columns`, `otlp_complete`, `proto_port`, `span_stream_differential` | — | — |
| [`beacon`](../../crates/vesper-beacon/) | `abba`, `behavior`, `divergence`, `exponential`, `histogram` | `beacon-arrow` | — |

- **beacon-arrow** — Compare IPC columns, OTAP and OTLP wire data with independent readers and the Collector.
- **beacon** — Check histogram encoding, aggregation, allocation and telemetry round trips. Loom callers include `@vesper/tool-traceparent`.

## Nexus

Separate validation-only scripts from executable ones. Compare traps, resource lifetime and scheduling under tenant contention.

| Library | Cargo integration targets | Direct Cargo consumers | Crate gate |
| --- | --- | --- | --- |
| [`nexus`](../../crates/vesper-nexus/) | `components`, `fuel`, `interpreter`, `lean_model`, `pulse`, `ring`, `table`, `tenant_ring`, `wasmfx`, `wit_gen` | — | — |

- **nexus** — Compare results, traps, fuel and resource lifetime against fixtures and upstream scripts.

## WGSL and compute

Validate SPIR-V interfaces and dispatch results. Software Vulkan leaves physical device features, numerical variation and queue behavior unqualified.

| Library | Cargo integration targets | Direct Cargo consumers | Crate gate |
| --- | --- | --- | --- |
| [`ignis-shader`](../../crates/vesper-ignis-shader/) | `compile` | `ignis-vulkan` | — |
| [`gpu-compute`](../../crates/vesper-gpu-compute/) | `broadphase`, `generation`, `kernels`, `runtime`, `spirv` | `kinetic-gpu` | [config](../../crates/vesper-gpu-compute/flip-gate.json) |
| [`kinetic-gpu`](../../crates/vesper-kinetic/gpu/) | `world` | — | — |

- **ignis-shader** — Validate generated SPIR-V and compare accepted inputs and layouts with naga. Loom callers include `@vesper/ignis-vulkan`.
- **gpu-compute** — Match every compiled shader interface and dispatched output on validated Vulkan. Loom callers include `@vesper-test/ignis-present`.
- **kinetic-gpu** — Replay GPU world updates against the Kinetic reference.

## Ignis Vulkan

Compare Vesper and ash pixels, frame ownership and barriers with validation enabled. X11 display tests cannot establish DMA-BUF interoperability or native sync-file export.

| Library | Cargo integration targets | Direct Cargo consumers | Crate gate |
| --- | --- | --- | --- |
| [`ignis`](../../crates/vesper-ignis/) | `divergence`, `lifecycle`, `multi_backend`, `multi_backend_unit`, `planner` | `ignis-vulkan` | — |
| [`ignis-vulkan`](../../crates/vesper-ignis-vulkan/) | `barriers`, `depth`, `lavapipe`, `model`, `native`, `present`, `scene`, `scene_alloc`, `schedule`, `syncfd`, `wayland` | — | — |

- **ignis** — Compare backend selection, lifecycle and planner decisions across supported devices.
- **ignis-vulkan** — Compare barriers, pixels, synchronization and allocation counts against ash.

## Aether KVM

Device models and trace replay leave live guest boot, seccomp enforcement and multi-queue I/O dependent on Linux KVM access.

| Library | Cargo integration targets | Direct Cargo consumers | Crate gate |
| --- | --- | --- | --- |
| [`aether`](../../crates/vesper-aether/) | `abba_pvh`, `abba_slot_plan`, `block_port`, `boot`, `device_features`, `devices`, `divergence`, `fork`, `fork_wire_port`, `guest_mem_port`, `hotset`, `hotset_store`, `huge_memfd`, `kvm`, `lean_model`, `mmio_port`, `net_port`, `pvh_port`, `ring_reset`, `seccomp`, `shared_memfd`, `slot_plan`, `slot_plan_port`, `snapshot`, `uffd`, `virtio_packed`, `virtqueue`, `vmgenid_port`, `vsock_port` | — | [config](../../crates/vesper-aether/flip-gate.json) |

- **aether** — Replay ioctl and device traces, compare guest state and exercise live boot where available.

## Chrono

Trace replay and dirty-page comparisons need live Intel PT and Arm CoreSight captures plus platform-specific write tracking.

| Library | Cargo integration targets | Direct Cargo consumers | Crate gate |
| --- | --- | --- | --- |
| [`chrono`](../../crates/vesper-chrono/) | `arena`, `bundle`, `capture`, `checkpoint`, `coresight_flow`, `ete`, `hwpath`, `image_checkpoint`, `ipt`, `lean_model`, `lineage`, `redaction`, `replay_simpulse`, `review_fixes`, `ring`, `timeline`, `trace_decoders`, `tracked_arena`, `zero_alloc` | — | [config](../../crates/vesper-chrono/flip-gate.json) |

- **chrono** — Compare sealed bytes, replay, trace decoding and dirty pages to the Rust oracles. Loom callers include `@vesper/tool-chrono`, `@vesper/tool-replay`, `@vesper/tool-top`, `@vesper/verify-chrono`.

## Warp UMEM and Bench PMU

Software ring checks leave native AF_XDP zero-copy, queue affinity and completion ownership unqualified. Exercise PMU counters with live permissions on each supported architecture.

| Library | Cargo integration targets | Direct Cargo consumers | Crate gate |
| --- | --- | --- | --- |
| [`warp-umem`](../../crates/vesper-warp-umem/) | `abba`, `config`, `divergence`, `lean_model`, `rings`, `soft_nic`, `zero_alloc` | `warp` | — |
| [`bench-pmu`](../../crates/vesper-bench-pmu/) | `alloc`, `live` | — | — |

- **warp-umem** — Compare descriptor ownership and packet bytes on simulated and live rings. Loom callers include `@vesper/chorus-warp`, `@vesper/sim-driver`, `@vesper/warp-xdp`.
- **bench-pmu** — Compare counter values and allocation counts on each supported host. Loom callers include `@vesper-test/anvil-netns`, `@vesper/bench-run`, `@vesper/bench-time`, `@vesper/tool-bench`.
