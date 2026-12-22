//! The package tables of the Stage 2 gate: every directory under
//! `packages/` is built by Stage 2 as a compiler package, is a known gap, or
//! is covered elsewhere ([`STAGE2_PACKAGES_COVERED_ELSEWHERE`]).
use super::*;

pub enum CompilerExecCheck {
    Exact(u64),
    NonZero,
}

/// Every compiler package Stage 2 builds: (stem, package, path, probe
/// expression, execution check). Each probe is a one-line wrapper package
/// whose `main` calls the expression, so Stage 2 compiles the package and
/// every package it depends on.
pub const COMPILER_PACKAGES: &[(&str, &str, &str, &str, CompilerExecCheck)] = &[
    (
        "lsp-format",
        "@vesper/lsp-format",
        "packages/vesper-lsp-format",
        "lsp_formatting(in zero_input().as_str()).len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "lsp-publish",
        "@vesper/lsp-publish",
        "packages/vesper-lsp-publish",
        "lsp_diagnostic_payload(in zero_input().as_str()).len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "lsp-session",
        "@vesper/lsp-session",
        "packages/vesper-lsp-session",
        "lsp_analysis_fits(in zero_input().as_str())",
        CompilerExecCheck::Exact(1),
    ),
    (
        "front",
        "@vesper/front",
        "packages/vesper-front",
        "parse_tables(in \"fn main() -> u64 { 1 }\").len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "sugar",
        "@vesper/sugar",
        "packages/vesper-sugar",
        "match_rule_words(in \"a $x:expra 1\", 12884901897, 100000).len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "backend-checks",
        "@vesper/backend-checks",
        "packages/vesper-backend-checks",
        "backend_verify_count(in \"\")",
        CompilerExecCheck::Exact(0),
    ),
    (
        "bounds-hoist",
        "@vesper/bounds-hoist",
        "packages/vesper-bounds-hoist",
        "decide_text(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "check-dyn",
        "@vesper/check-dyn",
        "packages/vesper-check-dyn",
        "check_dyn_count(in \"\", 0, 0)",
        CompilerExecCheck::Exact(0),
    ),
    (
        "check-effects",
        "@vesper/check-effects",
        "packages/vesper-check-effects",
        "check_effects(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "check-fip",
        "@vesper/check-fip",
        "packages/vesper-check-fip",
        "check_fip_count(in \"\")",
        CompilerExecCheck::Exact(0),
    ),
    (
        "check-loops-atomics",
        "@vesper/check-loops-atomics",
        "packages/vesper-check-loops-atomics",
        "check_loops_control(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "check-pact",
        "@vesper/check-pact",
        "packages/vesper-check-pact",
        "check_pact_mono_plan(in \"\").len()",
        CompilerExecCheck::Exact(12),
    ),
    (
        "check-regions-seqs",
        "@vesper/check-regions-seqs",
        "packages/vesper-check-regions-seqs",
        "regions_seqs_types(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "check-tensor-types",
        "@vesper/check-tensor-types",
        "packages/vesper-check-tensor-types",
        "check_tensor_types(in zero_input().as_str()).len()",
        CompilerExecCheck::Exact(3),
    ),
    (
        "codegen-aggregates",
        "@vesper/codegen-aggregates",
        "packages/vesper-codegen-aggregates",
        "aggregate_decisions(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "codegen-calls",
        "@vesper/codegen-calls",
        "packages/vesper-codegen-calls",
        "codegen_calls_text(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "codegen-control",
        "@vesper/codegen-control",
        "packages/vesper-codegen-control",
        "control_session_plans(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "codegen-export",
        "@vesper/codegen-export",
        "packages/vesper-codegen-export",
        "export_plan(in zero_input().as_str()).len()",
        CompilerExecCheck::Exact(4),
    ),
    (
        "codegen-freestanding",
        "@vesper/codegen-freestanding",
        "packages/vesper-codegen-freestanding",
        "freestanding_constants()",
        CompilerExecCheck::NonZero,
    ),
    (
        "codegen-scalar",
        "@vesper/codegen-scalar",
        "packages/vesper-codegen-scalar",
        "codegen_scalar_decisions(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "codegen-seq",
        "@vesper/codegen-seq",
        "packages/vesper-codegen-seq",
        "codegen_seq_decisions(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "codegen-walk",
        "@vesper/codegen-walk",
        "packages/vesper-codegen-walk",
        "native_walk_decisions(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "driver",
        "@vesper/driver",
        "packages/vesper-driver",
        "widen_u64(cmd_check())",
        CompilerExecCheck::Exact(1),
    ),
    (
        "ebpf-backend",
        "@vesper/ebpf-backend",
        "packages/vesper-ebpf-backend",
        "ebpf_backend_words(in \"\").len()",
        CompilerExecCheck::Exact(11),
    ),
    (
        "ebpf-check",
        "@vesper/ebpf-check",
        "packages/vesper-ebpf-check",
        "{ let r = check(in \"p\".as_bytes(), in \"\".as_bytes(), false, 512, 168, false); r.error.len() }",
        CompilerExecCheck::Exact(30),
    ),
    (
        "egraph",
        "@vesper/egraph",
        "packages/vesper-egraph",
        "egraph_math(in \"\").len()",
        CompilerExecCheck::Exact(0),
    ),
    (
        "ffi-lowering",
        "@vesper/ffi-lowering",
        "packages/vesper-ffi-lowering",
        "{ let _ = s_new(); 0 }",
        CompilerExecCheck::Exact(0),
    ),
    (
        "ir-check",
        "@vesper/ir-check",
        "packages/vesper-ir-check",
        "{ let _ = paths_new(); 0 }",
        CompilerExecCheck::Exact(0),
    ),
    (
        "ir-inline",
        "@vesper/ir-inline",
        "packages/vesper-ir-inline",
        "inline_program_words(in \"\".as_bytes()).len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "ir-opt",
        "@vesper/ir-opt",
        "packages/vesper-ir-opt",
        "ir_opt_words(in \"\".as_bytes()).len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "ir-opt-policy",
        "@vesper/ir-opt-policy",
        "packages/vesper-ir-opt-policy",
        "ir_opt_policy_entry(in \"\").len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "optimize",
        "@vesper/optimize",
        "packages/vesper-optimize",
        "optimize_verify(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "doc",
        "@vesper/doc",
        "packages/vesper-doc",
        "format()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "lsp",
        "@vesper/lsp",
        "packages/vesper-lsp",
        "lsp_frames(in zero_input().as_str()).len()",
        CompilerExecCheck::Exact(3),
    ),
    (
        "lsp-features",
        "@vesper/lsp-features",
        "packages/vesper-lsp-features",
        "lsp_document_symbols(in zero_input().as_str()).len()",
        CompilerExecCheck::Exact(8),
    ),
    (
        "lsp-proof-run",
        "@vesper/lsp-proof-run",
        "packages/vesper-lsp-proof-run",
        "job_obligations(in \"\".as_bytes())",
        CompilerExecCheck::Exact(0),
    ),
    (
        "memo",
        "@vesper/memo",
        "packages/vesper-memo",
        "memo_replay(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "test-runner",
        "@vesper/test-runner",
        "packages/vesper-test-runner",
        "format()",
        CompilerExecCheck::NonZero,
    ),
    (
        "lean-extract",
        "@vesper/lean-extract",
        "packages/vesper-lean-extract",
        "extract_head_words(in \"\")",
        CompilerExecCheck::NonZero,
    ),
    (
        "check-collect",
        "@vesper/check-collect",
        "packages/vesper-check-collect",
        "collect_text(in \"\").len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "check-world",
        "@vesper/check-world",
        "packages/vesper-check-world",
        "typing_input_words(in \"\").len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "check-lower-input",
        "@vesper/check-lower-input",
        "packages/vesper-check-lower-input",
        "lower_input_words(in \"\").len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "check-diagnostics",
        "@vesper/check-diagnostics",
        "packages/vesper-check-diagnostics",
        "checked_diagnostics(in \"\").len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "preludes",
        "@vesper/preludes",
        "packages/vesper-preludes",
        "strings_source().as_bytes().len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "check-data",
        "@vesper/check-data",
        "packages/vesper-check-data",
        "check_data_sizes(in \"\").len()",
        CompilerExecCheck::Exact(10),
    ),
    (
        "ast",
        "@vesper/ast",
        "packages/vesper-ast",
        "ast_count(in \"fn main() -> u64 { 1 }\")",
        CompilerExecCheck::NonZero,
    ),
    (
        "check-layout",
        "@vesper/check-layout",
        "packages/vesper-check-layout",
        "check_layout_words(in \"\").len()",
        CompilerExecCheck::Exact(8),
    ),
    (
        "check-core-typing",
        "@vesper/check-core-typing",
        "packages/vesper-check-core-typing",
        "core_typing_exprs(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "check-names-packages",
        "@vesper/check-names-packages",
        "packages/vesper-check-names-packages",
        "module_count(in \"\")",
        CompilerExecCheck::Exact(0),
    ),
    (
        "place-ir",
        "@vesper/place-ir",
        "packages/vesper-place-ir",
        "place_ir_words(in \"\").len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "place-ir-lower",
        "@vesper/place-ir-lower",
        "packages/vesper-place-ir-lower",
        "ir_lower_words(in \"\").len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "vsys",
        "@vesper/vsys",
        "packages/vesper-vsys",
        "run_vsys_check(in \"\").len()",
        CompilerExecCheck::Exact(2),
    ),
    (
        "clif",
        "@vesper/clif",
        "packages/vesper-clif",
        "inc(1)",
        CompilerExecCheck::Exact(2),
    ),
    (
        "crypto",
        "@vesper/crypto",
        "packages/vesper-crypto",
        "zeros(4).len()",
        CompilerExecCheck::Exact(4),
    ),
    (
        "native-clif-opt",
        "@vesper/native-clif-opt",
        "packages/vesper-native-clif-opt",
        "clif_opt_words(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "native-cold-outline",
        "@vesper/native-cold-outline",
        "packages/vesper-native-cold-outline",
        "outline_words(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "library-ir",
        "@vesper/library-ir",
        "packages/vesper-library-ir",
        "library_ir_text(in \"\").len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "native-vectorize",
        "@vesper/native-vectorize",
        "packages/vesper-native-vectorize",
        "vectorize_words(in \"\").len()",
        CompilerExecCheck::Exact(2),
    ),
    (
        "verified-codegen",
        "@vesper/verified-codegen",
        "packages/vesper-verified-codegen",
        "select_text(in \"\").len()",
        CompilerExecCheck::Exact(1),
    ),
    (
        "proof-audit",
        "@vesper/proof-audit",
        "packages/vesper-proof-audit",
        "HELP.len()",
        CompilerExecCheck::NonZero,
    ),
    (
        "run",
        "@vesper/run",
        "packages/vesper-run",
        "run_words(in \"\".as_bytes()).len()",
        CompilerExecCheck::Exact(6),
    ),
    (
        "verify",
        "@vesper/verify",
        "packages/vesper-verify",
        "discover(in \"\".as_bytes()).err.len()",
        CompilerExecCheck::Exact(0),
    ),
    (
        "wasm-backend",
        "@vesper/wasm-backend",
        "packages/vesper-wasm-backend",
        "wasm_backend_compile(in \"\").len()",
        CompilerExecCheck::Exact(4),
    ),
    (
        "wit-component",
        "@vesper/wit-component",
        "packages/vesper-wit-component",
        "wit_component_wrap(in \"\").len()",
        CompilerExecCheck::Exact(2),
    ),
];

/// Compiler packages: (stem, package, path, probe `src/lib.ves`).
pub const STAGE2_CRANELIFT_PACKAGES: &[(&str, &str, &str, &str)] = &[
    (
        "codegen-base",
        "@vesper/codegen-base",
        "packages/vesper-codegen-base",
        "use @vesper/codegen-base::word_of;\nuse @vesper/cranelift-native::api::Value;\npub fn main() -> u64 { word_of(Value { id: 7 }) }\n",
    ),
    (
        "codegen-control-emit",
        "@vesper/codegen-control-emit",
        "packages/vesper-codegen-control-emit",
        r#"use @vesper/codegen-control-emit::emit_session_data_offset;
use @vesper/cranelift-native::api::{builder_new, call_conv_default, create_block, ins_iconst, module_new, sig_new, switch_to_block, ty_i64, value_word};
pub fn main() -> u64 {
    let mut m = match module_new(in "x86_64-unknown-linux-gnu".as_bytes(), in "".as_bytes(), in "probe".as_bytes()) {
        Option::Some(module) => module,
        Option::None => return 0,
    };
    let sig = sig_new(inout m, call_conv_default());
    let mut b = match builder_new(in m, sig) {
        Option::Some(builder) => builder,
        Option::None => return 0,
    };
    let entry = create_block(inout b);
    switch_to_block(inout b, entry);
    let ctx = ins_iconst(inout b, ty_i64(), 0);
    value_word(emit_session_data_offset(inout b, ty_i64(), ctx, 0, 8))
}
"#,
    ),
    (
        "codegen-numeric",
        "@vesper/codegen-numeric",
        "packages/vesper-codegen-numeric",
        "use @vesper/codegen-numeric::rt::rt_text;\npub fn main() -> u64 { rt_text(in \"rt\", in \"probe\").len() }\n",
    ),
];

/// Compiler packages over the WASI host libraries (StdFs, StdEnv,
/// StdProcess, Blake3, HybridCommands and EbpfSys, whose wasm32-wasip2
/// sources import nothing or WASI calls): (stem, package, path, probe
/// `src/lib.ves`, the probe's exit code). Both Stage 2 compilers must
/// build each one to the same bytes, and the probe must run to that code.
/// @vesper/driver-commands calls its engines through @vesper/driver-engines:
/// `vesper lsp` there is refused, prints its refusal to WASI stderr, and
/// exits with [`DRIVER_REFUSAL_EXIT`].
pub const STAGE2_HOST_PACKAGES: &[(&str, &str, &str, &str, u64)] = &[
    (
        "driver-commands",
        "@vesper/driver-commands",
        "packages/vesper-driver-commands",
        "use @vesper/driver-commands::run;\nuse @vesper/driver::{args_new, args_push};\npub fn main() -> u64 eff [Ffi[StdFs], Ffi[StdEnv], Ffi[StdProcess], Ffi[Blake3], Ffi[HybridCommands], Ffi[CodegenProgress], Ffi[EbpfSys]] { let mut a = args_new(); args_push(inout a, in \"lsp\".as_bytes()); wrapping_u64(run(in a)) }\n",
        DRIVER_REFUSAL_EXIT,
    ),
    (
        "tempest",
        "@vesper-test/tempest",
        "packages/vesper-tempest",
        "use @vesper-test/tempest::nemesis::{GrudgeTopology, link_allowed};\npub fn main() -> u64 { if link_allowed(GrudgeTopology::Bisect, 4, 0, 1) && !link_allowed(GrudgeTopology::Bisect, 4, 0, 3) { TEMPEST_PROBE_EXIT } else { 0 } }\nconst TEMPEST_PROBE_EXIT: u64 = 7;\n",
        TEMPEST_PROBE_EXIT,
    ),
];

/// The exit code of the @vesper-test/tempest probe: Bisect on four nodes
/// links 0 to 1 and cuts 0 from 3.
pub const TEMPEST_PROBE_EXIT: u64 = 7;

/// The exit code of @vesper/driver-commands when a command is refused on
/// wasm32-wasip2 and printed cleanly to stderr.
pub const DRIVER_REFUSAL_EXIT: u64 = 1;

/// Compiler packages Stage 2 cannot build yet: (stem, package, path, probe
/// `src/lib.ves`, reason). `stage2_self_compilation_fixed_point` checks that
/// each one still fails, so a gap that closes moves into [`COMPILER_PACKAGES`]
/// or [`STAGE2_HOST_PACKAGES`]. The list is empty.
pub const STAGE2_PACKAGE_GAPS: &[(&str, &str, &str, &str, &str)] = &[];

const QUARRY_PROBES: &str = "the vesper-quarry probe suite in crates/vesper-quarry";
const CHORUS_WARP_REPLAY: &str = "tests/executable/chorus-warp in aspect acceptance test-goldens";
const PRISM_PORTS: &str =
    "the Prism differential ports in vesper-port-harness/tests/support/ports.rs";
const H3_BUILDS: &str = "the H3 package builds in crates/vesper-prism-h3";
const WARP_HAND_RUN: &str = "the hand-run suites in tools/warp-oracles";
const XDP_HOST: &str = "the XDP host packages in .aspect/host-packages.axl";
const WARP_LIVE_HOST: &str = "the loopback endpoint checks in .aspect/host-packages.axl";
const CHRONO_TRACKED_HOST: &str = "the tracked arena host checks in .aspect/host-packages.axl";

/// Directories under `packages/` that are in none of [`COMPILER_PACKAGES`],
/// [`STAGE2_CRANELIFT_PACKAGES`] and [`STAGE2_PACKAGE_GAPS`], with where they
/// are covered instead.
pub const STAGE2_PACKAGES_COVERED_ELSEWHERE: &[(&str, &str)] = &[
    (
        "vesper-asm",
        "standalone package tests in packages/vesper-asm",
    ),
    (
        "vesper-beacon",
        "@vesper/beacon, replayed by tests/executable/beacon-core through `aspect ci goldens`",
    ),
    (
        "vesper-beacon-arrow",
        "@vesper/beacon-arrow and its packages, replayed by tests/executable/beacon-* through `aspect ci goldens`",
    ),
    (
        "vesper-bench-causal",
        "tests/executable/bench-causal in aspect acceptance test-goldens",
    ),
    (
        "vesper-bench-layout",
        "tests/executable/bench-layout in aspect acceptance test-goldens",
    ),
    (
        "vesper-chorus",
        "tests/executable/chorus-* in aspect acceptance test-goldens",
    ),
    (
        "vesper-chorus-durable",
        "tests/executable/chorus-sim-4 in aspect acceptance test-goldens",
    ),
    (
        "vesper-chorus-sim",
        "tests/executable/chorus-sim-1 to chorus-sim-4",
    ),
    ("vesper-chorus-warp", CHORUS_WARP_REPLAY),
    ("vesper-chorus-warp-live", CHORUS_WARP_REPLAY),
    ("vesper-chrono-activation", CHRONO_TRACKED_HOST),
    ("vesper-chrono-activation-check", CHRONO_TRACKED_HOST),
    ("vesper-chrono-activation-watch", CHRONO_TRACKED_HOST),
    ("vesper-chrono-activation-watch-check", CHRONO_TRACKED_HOST),
    ("vesper-chrono-library-check", CHRONO_TRACKED_HOST),
    ("vesper-chrono-probe", CHRONO_TRACKED_HOST),
    ("vesper-chrono-probe-os", CHRONO_TRACKED_HOST),
    ("vesper-chrono-region", CHRONO_TRACKED_HOST),
    ("vesper-chrono-region-check", CHRONO_TRACKED_HOST),
    ("vesper-chrono-simpulse", CHRONO_TRACKED_HOST),
    ("vesper-chrono-tracked", CHRONO_TRACKED_HOST),
    ("vesper-chrono-tracked-async", CHRONO_TRACKED_HOST),
    ("vesper-chrono-tracked-async-check", CHRONO_TRACKED_HOST),
    ("vesper-chrono-tracked-check", CHRONO_TRACKED_HOST),
    (
        "vesper-cli-platform",
        "@vesper/cli builds the platform bindings",
    ),
    (
        "vesper-fiber-abi",
        "native fiber stack switching in packages/vesper-fiber-abi",
    ),
    (
        "vesper-fiber-stack",
        "native fiber runtime in packages/vesper-fiber-stack",
    ),
    (
        "vesper-forge-runner",
        "tests/executable/forge-runner-codec in aspect acceptance test-goldens",
    ),
    (
        "vesper-grammar-check",
        "the grammar parity check in .aspect/frontend-parity.axl",
    ),
    (
        "vesper-loom-host",
        "the Loom sandbox host in packages/vesper-loom-host",
    ),
    (
        "vesper-loom-step",
        "the Loom sandbox step runner in packages/vesper-loom-step",
    ),
    (
        "vesper-loom-transport",
        "tests/executable/loom-transport in aspect acceptance test-goldens",
    ),
    (
        "vesper-loom-tuf",
        "tests/executable/loom-tuf and loom-tuf-exports",
    ),
    (
        "vesper-nexus-ring-replay",
        "aspect acceptance test-goldens builds it into the nexus ring replays in tests/executable",
    ),
    (
        "vesper-nexus-wasmtime",
        "links the Wasmtime C API: `aspect acceptance test-wasmtime-bindings` runs it beside the interpreted host in tests/wasmtime/nexus-host",
    ),
    (
        "vesper-nexus-wasmfx",
        "links the Wasmtime C API: `aspect acceptance test-wasmtime-bindings` runs the probe from tests/wasmtime/nexus-wasmfx",
    ),
    (
        "vesper-nexus-wit-replay",
        "tests/executable/nexus-wit-main, nexus-wit-corpus and nexus-wit-fuzz",
    ),
    ("vesper-prism-bytes", H3_BUILDS),
    ("vesper-prism-connection", PRISM_PORTS),
    ("vesper-prism-decoder", PRISM_PORTS),
    ("vesper-prism-h3", H3_BUILDS),
    ("vesper-prism-h3-endpoint", H3_BUILDS),
    (
        "vesper-prism-h3-interop",
        "crates/vesper-prism-h3/interop/build.rs",
    ),
    ("vesper-prism-h3-linux", H3_BUILDS),
    ("vesper-prism-h3-warp", H3_BUILDS),
    (
        "vesper-prism-hpack",
        "the Beacon gRPC package imports the HPACK codec",
    ),
    (
        "vesper-prism-http1",
        "tests/executable/prism-http1-* in aspect acceptance test-goldens",
    ),
    (
        "vesper-prism-http2",
        "@vesper/backend-checks-input and @vesper-codegen/core",
    ),
    ("vesper-prism-response", PRISM_PORTS),
    ("vesper-prism-response-wire", PRISM_PORTS),
    ("vesper-prism-router", PRISM_PORTS),
    ("vesper-prism-target", PRISM_PORTS),
    ("vesper-prism-warp-endpoint-alloc", WARP_LIVE_HOST),
    ("vesper-prism-warp-endpoint-check", WARP_LIVE_HOST),
    ("vesper-prism-warp-live", H3_BUILDS),
    ("vesper-prism-warp-live-check", WARP_LIVE_HOST),
    ("vesper-prism-warp-peer", H3_BUILDS),
    ("vesper-quarry-catalog", QUARRY_PROBES),
    ("vesper-quarry-catalog-probe", QUARRY_PROBES),
    ("vesper-quarry-device", QUARRY_PROBES),
    ("vesper-quarry-device-probe", QUARRY_PROBES),
    ("vesper-quarry-durable", QUARRY_PROBES),
    ("vesper-quarry-durable-probe", QUARRY_PROBES),
    ("vesper-quarry-error", QUARRY_PROBES),
    ("vesper-quarry-pool", QUARRY_PROBES),
    ("vesper-quarry-pool-probe", QUARRY_PROBES),
    ("vesper-quarry-sim-probe", QUARRY_PROBES),
    ("vesper-quarry-store", QUARRY_PROBES),
    ("vesper-quarry-store-log", QUARRY_PROBES),
    ("vesper-quarry-store-log-probe", QUARRY_PROBES),
    ("vesper-quarry-store-probe", QUARRY_PROBES),
    ("vesper-quarry-tree", QUARRY_PROBES),
    ("vesper-quarry-tree-probe", QUARRY_PROBES),
    ("vesper-quarry-txn", QUARRY_PROBES),
    ("vesper-quarry-txn-probe", QUARRY_PROBES),
    ("vesper-quarry-wal", QUARRY_PROBES),
    ("vesper-quarry-wal-probe", QUARRY_PROBES),
    (
        "vesper-sim-session",
        "@vesper/anvil in the cli_test_engine gate",
    ),
    (
        "vesper-simpulse",
        "tests/executable/simpulse-journal, tests/executable/simpulse-kernel and tests/executable/simpulse-pool in aspect acceptance test-goldens",
    ),
    (
        "vesper-loom-cas-codec",
        "@vesper/loom-cas-codec, the encodings of the Loom CAS: linked into @vesper/cas-store and checked against the frozen encodings by crates/vesper-loom-cas/tests/codec_differential.rs and by tests/executable/cas-store in aspect acceptance test-goldens",
    ),
    (
        "vesper-simpulse-journal",
        "tests/executable/simpulse-journal in aspect acceptance test-goldens",
    ),
    ("vesper-tempest-coordinator", "tests/cli/tempest"),
    ("vesper-tempest-replica", "tests/cli/tempest"),
    (
        "vesper-unicode-tables",
        "standalone Unicode table generator in packages/vesper-unicode-tables",
    ),
    ("vesper-vasm", "tests/executable/asm-1"),
    ("vesper-vault", H3_BUILDS),
    (
        "vesper-wasi-host",
        "deterministic WASI 0.2 host in packages/vesper-wasi-host",
    ),
    (
        "vesper-wasmtime",
        "standalone Wasmtime C API bindings in packages/vesper-wasmtime",
    ),
    ("vesper-warp", H3_BUILDS),
    ("vesper-warp-bbr", H3_BUILDS),
    ("vesper-warp-cache", WARP_HAND_RUN),
    ("vesper-warp-crypto", H3_BUILDS),
    ("vesper-warp-retry", WARP_HAND_RUN),
    ("vesper-warp-streams", "tests/goldens/warp-streams"),
    ("vesper-warp-tls", H3_BUILDS),
    ("vesper-warp-udp", WARP_LIVE_HOST),
    ("vesper-warp-umem", WARP_LIVE_HOST),
    ("vesper-warp-umem-xdp", XDP_HOST),
    ("vesper-warp-umem-xdp-live", XDP_HOST),
    (
        "vesper-warp-xdp",
        "the XDP dependency of the Prism H3 probes",
    ),
    ("vesper-warp-xdp-codec", WARP_LIVE_HOST),
    ("vesper-warp-xdp-redirect", XDP_HOST),
    (
        "vesper-nexus-run-replay",
        "the recorded host calls of @vesper/nexus, replayed by tests/executable/nexus-run-1 to nexus-run-4 (`aspect acceptance test-goldens`)",
    ),
    (
        "vesper-chroma-wasm",
        "the Chroma wasm guest (`vesper-chroma.wasm`): Tier 0 token highlighting as a core module with exported functions, built by Stage 2's library mode and replayed against the Rust reference's wire records by tests/wasm-probes/chroma-guest",
    ),
    (
        "vesper-native-lib",
        "both object entry points run in WASI_PROBES with CodegenProgress",
    ),
    (
        "vesper-fusion-api",
        "the host layer of vesper-fusion in Vesper (#7934): DSP graphs, fusion and the checked rewrite witness over @vesper/fusion's kernels, run by its own `vesper test` unit tests (no Stage 2 object: nothing links it yet)",
    ),
    (
        "vesper-fusion",
        "the fusion kernels (engine, witness checker, float loops), replayed by tests/goldens/fusion and run through @vesper/fusion-api's `vesper test` unit tests",
    ),
    (
        "vesper-bench-facts",
        "@vesper/cli builds the benchmark source checker in the compiler_packages CLI tests",
    ),
    (
        "vesper-bench-kernel",
        "bench_kernel_cli in vesper-cli-tests builds the native image and timing harness",
    ),
    (
        "vesper-cert-writer",
        "@vesper/coma builds the certificate encoders used by the source prover",
    ),
    (
        "vesper-diagnostics",
        "the lsp-publish probe in COMPILER_PACKAGES builds the diagnostic renderer",
    ),
    (
        "vesper-disasm",
        "@vesper/bench-facts builds the machine code listing routines in the CLI",
    ),
    (
        "vesper-git-baseline",
        "bench_kernel_cli::native_bench_baseline_checks_revision_arguments builds the native revision parser",
    ),
    (
        "vesper-layout-runner",
        "compiler_packages::stage2_build_support_packages checks the child report prefix",
    ),
    (
        "vesper-lint",
        "@vesper/lint-engine builds the analyzer as part of the CLI",
    ),
    (
        "vesper-loom-btree",
        "compiler_packages::stage2_build_support_packages reopens a page snapshot",
    ),
    (
        "vesper-loom-quorum",
        "compiler_packages::stage2_build_support_packages registers and revokes a builder",
    ),
    (
        "vesper-prologue",
        "the backend-checks probe in COMPILER_PACKAGES builds the stack verifier",
    ),
    (
        "vesper-stage1-runner",
        "the Stage 1 evidence runner built by .aspect/bootstrap.axl",
    ),
    (
        "vesper-stage2-driver",
        "the Stage 2 driver built by the pinned bootstrap vesper (//:stage2_driver)",
    ),
    (
        "vesper-test-cli",
        "aspect acceptance test-goldens runs the command-line replays in tests/cli/recorded",
    ),
    (
        "vesper-test-golden",
        "aspect acceptance test-goldens builds the replay readers used by @vesper-test/cli",
    ),
    (
        "vesper-test-live",
        "aspect acceptance test-goldens runs the live checks in tests/cli/*-live, which build it",
    ),
    (
        "vesper-bench-compile",
        "bench_kernel_cli::native_tool_options builds the benchmark driver's compiler client",
    ),
    (
        "vesper-bench-pmu",
        "tests/goldens/bench-pmu replays it, and bench_kernel_cli::native_tool_options builds it into the native measurement driver",
    ),
    (
        "vesper-bench-run",
        "bench_kernel_cli::native_tool_options builds the native measurement driver",
    ),
    (
        "vesper-tool-answer",
        "the native benchmark command reads compiler responses through @vesper/bench-compile",
    ),
    (
        "vesper-tool-compiler",
        "the native benchmark command builds the compiler process adapter through @vesper/bench-compile",
    ),
    (
        "vesper-tool-migrate",
        "bench_kernel_cli::native_tool_options runs the migration command's help and invalid option paths",
    ),
    (
        "vesper-tool-bench",
        "bench_kernel_cli::native_tool_options runs the benchmark command's help and invalid option paths",
    ),
    (
        "vesper-tool-bench-kit",
        "bench_kernel_cli builds the measurement loop through the timing harness",
    ),
    (
        "vesper-tool-proof",
        "source_contracts_cli::native_proof_tool_checks_before_erasure exercises erasure and rejection. compiler_packages::stage2_build_support_packages checks WASI output failure",
    ),
    (
        "vesper-anvil",
        "the integration test planner and runner (#3133), built and exercised by `aspect ci tests anvil` in .github/workflows/anvil.yml",
    ),
    (
        "vesper-tour",
        "the language tour's engine, built by stage A as a bare core module and run under Wasmtime with no imports (tests/tour.rs, #2978)",
    ),
    (
        "vesper-compiler",
        "Stage 1 front end, checked as one unit; bootstrap/stage1.lock under the seed C runner (tests/seed_runner.rs)",
    ),
    (
        "vesper-lsp-server",
        "the `vesper lsp` loop over the `hc_lsp_engine_*` seam of @vesper/driver-engines, the Rust session until the checker runs in Vesper (#1828 part 15), reading and writing the client through @vesper-std/process (part 16a); its JIT differentials are tests/self_host_lsp_core.rs `server_loop_matches_rust` and `live_loop_matches_rust` (Rust session) and `session_matches_rust` and `live_session_matches_rust` (the Vesper session of the Rust-free `vesper lsp`, #6625), and on wasm32-wasip2 driver-engines refuses the seam",
    ),
    (
        "vesper-cli-commands",
        "the commands that run in Vesper end to end (`vesper fmt`, `vesper graph` and `vesper proof-audit`, #2906), built under Stage 2 as a dependency of the @vesper/driver-commands probe in STAGE2_HOST_PACKAGES, and natively inside the Rust-free `vesper` (vesper-cli)",
    ),
    (
        "vesper-cli-engine-commands",
        "the shared documentation command and the Vesper front ends for `vesper lint`, `forge` and `test` (#2921), built under Stage 2 as a dependency of the @vesper/driver-commands probe in STAGE2_HOST_PACKAGES, and inside the Rust-free `vesper` (vesper-cli) over its @vesper/driver-engines override",
    ),
    (
        "vesper-driver-engines",
        "the command engines still in Rust (#1996), built under Stage 2 as a dependency of the @vesper/driver-commands probe in STAGE2_HOST_PACKAGES (src-wasip2 refuses each engine)",
    ),
    (
        "vesper-ebpf-input",
        "`vesper build --target bpf`'s eBPF input from the Vesper checker (#6565), built under Stage 2 as a dependency of @vesper/cli and compared with the shipped compiler's objects by tests/cli_front.rs",
    ),
    (
        "vesper-editor-guard",
        "@vesper/editor-guard, the resource guards of the editor front end's `check_source` (#6657): built under Stage 2 as a dependency of the Rust-free `vesper` (vesper-cli above, `tool-facts chroma`)",
    ),
    (
        "vesper-ebpf-load",
        "`vesper ebpf check --load`'s kernel load over the `EbpfSys` bpf(2) shim (#2833), built under Stage 2 as a dependency of the @vesper/driver-commands probe in STAGE2_HOST_PACKAGES and inside the Rust-free `vesper` (vesper-cli, #6620); src-wasip2 declines every load",
    ),
    (
        "vesper-export-build",
        "`vesper build --lib`'s interface and binding from Stage 2's front end (#2270) as a native executable beside the Rust CLI (tests/self_host_codegen_export.rs); Stage 2 builds it inside @vesper/port-builder (//:vesper-port-builder.wasm, #2666)",
    ),
    (
        "vesper-driver-front",
        "the front of the compile commands' pass sequence over its host seam (src/host.ves, #2922): @vesper/driver-passes builds on it, so the hybrid's driver tests (crates/vesper-hybrid/tests/driver*.rs) and the CLI suites run it; Stage 2 builds it inside @vesper/cli once the cli replaces the host module (stage2-override)",
    ),
    (
        "vesper-driver-passes",
        "the compile commands' backends after @vesper/driver-front's host seam (#2919, #2922): the hybrid's driver module (crates/vesper-hybrid/modules/driver) is a thin wrapper over it, so the hybrid's driver tests (crates/vesper-hybrid/tests/driver*.rs) and the CLI suites run it; Stage 2 builds it once @vesper/cli replaces the host module",
    ),
    (
        "vesper-cli",
        "the Rust-free `vesper` (#2831): //:vesper_shipped_stage2 and `aspect ci sh7-qualification -- candidate` build it natively with the exe builder, and the tests/cli replays run it",
    ),
    (
        "vesper-verified-input",
        "`vesper build --codegen verified`'s verified-codegen input from the Vesper checker (#6558), built under Stage 2 as a dependency of the Rust-free `vesper` (vesper-cli above) and compared with the shipped compiler's executables by tests/cli_front.rs",
    ),
    (
        "vesper-doc-engine",
        "the shared `vesper doc` engine for files, packages and offline bundles (#6617), built under Stage 2 inside @vesper/cli-engine-commands and compared by tests/cli_front.rs",
    ),
    (
        "vesper-forge-engine",
        "`vesper forge` of the Rust-free `vesper` (#6623): the source and policy files, the configuration and the strict macro parse answered as the shipped compiler answers them, built under Stage 2 inside @vesper/cli over its @vesper/driver-engines override and compared by tests/cli_front.rs",
    ),
    (
        "vesper-lint-engine",
        "`vesper lint` of the Rust-free `vesper` (#6616): a file's checked facts analyzed by @vesper/lint and reported as the shipped compiler reports them, built under Stage 2 inside @vesper/cli over its @vesper/driver-engines override",
    ),
    (
        "vesper-sim-driver",
        "`vesper sim record|replay|--sim` of the Rust-free `vesper`: the session driver (arguments, files, the checked program through @vesper/sim-host, the scenario decode and validation, the sessions of version 1 to 3 scenarios and the source fibers of `vesper test --sim`), built under Stage 2 inside @vesper/cli and compared with the recorded answers of the original `vesper-sim` by the cli test cases",
    ),
    (
        "vesper-sim-host",
        "`vesper sim-host` of the Rust-free `vesper` (#6622): the JSON line protocol of src/sim_host.rs (`load` as the Rust host answers it, the requests that need no machine), built under Stage 2 inside @vesper/cli and compared with src/sim_host.rs's `serve` by tests/self_host_sim_host.rs; its machine requests wait for the evaluator's suspension at external operations (#2053)",
    ),
    (
        "vesper-tool-fuzz",
        "@vesper/tool-fuzz, `vesper-fuzz` in Vesper (#7074, part of #6647): the command line, corpus and regression files over @vesper/tool-fuzz-kit, built by the shipped compiler (`//:vesper_shipped` carries it) and compared with the recorded answers of the Rust tool by crates/vesper-tools/tests/vesper_tools.rs against the compiler's `tool-facts fuzz-serve`",
    ),
    (
        "vesper-tool-fuzz-kit",
        "@vesper/tool-fuzz-kit, what `vesper-fuzz` and `vesper-refute` in Vesper share (#7074): the client of `vesper tool-facts fuzz-serve`, the choice source and probe, the campaign and shrink loops over @vesper/crucible's step machines and the regression writer; run through those tools by crates/vesper-tools/tests/vesper_tools.rs and crates/vesper-cli-tests/tests/fuzz_cli.rs",
    ),
    (
        "vesper-tool-refute",
        "@vesper/tool-refute, `vesper-refute` in Vesper (#7074, part of #6647): the search for a counterexample to a bool contract over @vesper/tool-fuzz-kit, built by the shipped compiler (`//:vesper_shipped` carries it) and compared with the recorded answers of the Rust tool by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-tool-grammar",
        "@vesper/tool-grammar, `vesper-grammar` in Vesper (#6805, part of #6647): Protobuf, DER and Arrow IPC checks over @vesper/grammar and @vesper/serde, built by the shipped compiler and compared with the Rust tool on every invocation of GRAMMAR_CASES in crates/vesper-tools/tests/vesper_tools.rs; its Stage 2 build is the next slice",
    ),
    (
        "vesper-chroma-kit",
        "@vesper/chroma-kit, what `vesper-highlight` and `vesper-shot` written in Vesper share (#7072, part of #6647): the Tier 1 facts read from the shipped compiler's answers, the palettes and the process boundary to that compiler, built into each of them by `vesper build` and compared with the recorded answers of the Rust tools by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-shot-core",
        "@vesper/shot-core, the card font shaper, `@shot` directive reader, card layout, SVG writer and cache key of `vesper-shot` in Vesper (#7072, part of #6647): built into that tool by `vesper build` and compared with the recorded answers of the Rust tool by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-tool-shot",
        "@vesper/tool-shot, `vesper-shot` in Vesper (#7072, part of #6647): SVG and PNG code cards over @vesper/shot-core, cached in the loom CAS store, with the Tier 1 facts and callout answers asked of the shipped compiler as the Rust tool does, built by the shipped compiler and compared with the recorded answers of the Rust tool by crates/vesper-tools/tests/vesper_tools.rs; its shaper is HarfBuzz's default shaper for this font (normalization, GSUB, GPOS marks, default-ignorables, space fallback), checked against rustybuzz; it still refuses right-to-left and complex scripts (data/ucd-unshaped-scripts.txt)",
    ),
    (
        "vesper-tool-highlight",
        "@vesper/tool-highlight, `vesper-highlight` in Vesper (#7072, part of #6647): Chroma highlighting (html, ansi, json, css) over @vesper/highlight's Tier 0 classes, with the Tier 1 facts asked of the shipped compiler as the Rust tool does, built by the shipped compiler and compared with the recorded answers of the Rust tool by crates/vesper-tools/tests/vesper_tools.rs; its Stage 2 build is the next slice",
    ),
    (
        "vesper-audit-core",
        "@vesper/audit-core, the staged dependency audit shared by `vesper-audit` and `vesper publish` (#7073, #6647): built into vesper-audit by the shipped compiler and compared with the recorded answers of the Rust tool by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-tool-audit",
        "@vesper/tool-audit, `vesper-audit` in Vesper (#6647, #6810): the offline dependency audit over @vesper/loom-audit with serde_json-exact readers, built by the shipped compiler (`//:vesper_shipped` carries it) and compared with the recorded answers of the Rust tool by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-loom-admission",
        "@vesper/loom-admission, configured-key admission of signed artifact bytes in Vesper (#6809): validated and reported over @vesper/loom-trust, built into `vesper-attest` by the shipped compiler and compared with the Rust tool by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-serde-typed",
        "@vesper/serde-typed, a schema-table reader of derive-style serde_json inputs with serde_json's error texts (#6809): built into `vesper-attest` by the shipped compiler and compared with the Rust tool by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-tool-attest",
        "@vesper/tool-attest, `vesper-attest verify and import` in Vesper (#6809, part of #6647): built with `--link-search` for the crypto library by the shipped compiler (`//:vesper_tool_attest`, shipped in `_VESPER_TOOLS` except on Windows) and checked against the recorded answers of the Rust tool on 50 invocations by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-tool-json",
        "@vesper/tool-json, `vesper-json` in Vesper (#6647): the bounded JSON check over @vesper/serde's Doc, built by the shipped compiler and compared with the Rust tool on 36 invocations by crates/vesper-tools/tests/vesper_tools.rs; its Stage 2 build is the next slice",
    ),
    (
        "vesper-tool-kit",
        "@vesper/tool-kit, what the `vesper-<tool>` executables written in Vesper share (#6647): built into each of them by `vesper build`, run against the Rust tools by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-tool-replay",
        "@vesper/tool-replay, `vesper-replay` in Vesper (#6804, #6647): the bundle reader, timeline and lineage of @vesper/chrono with the Rust tool's output texts, built by the shipped compiler and compared with the Rust tool on generated bundles by crates/vesper-tools/tests/vesper_tools.rs; its Stage 2 build is the next slice",
    ),
    (
        "vesper-manifest-core",
        "@vesper/manifest-core, a Loom.toml read as `parse_manifest` reads it (canonical JSON or diagnostics JSON) and the compact JSON scanner and renderer of `vesper-resolve` and `vesper publish` (#7073, #6647): built into vesper-tool-resolve and checked through it by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-semver-core",
        "@vesper/semver-core, the interface reader (serde_json's texts and positions over the Interface schema, the word-stream encoder) and the text and JSON reports of `vesper semver` and the release gate of `vesper publish` (#7073, #6647): built into vesper-tool-semver and checked through it by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-tool-publish",
        "@vesper/tool-publish, `vesper-publish` in Vesper (#7073, part of #6647): the manifest, source and capability gates, the SemVer release gate and the publication receipt over @vesper/manifest-core, @vesper/tool-facts and @vesper/semver-core; built by the shipped compiler and compared with the recorded answers of the Rust tool by crates/vesper-tools/tests/vesper_tools.rs; the solution, audit, proof, attestation and CAS gates; shipped by //:shipped_tool_publish, which links the crypto library",
    ),
    (
        "vesper-tool-semver",
        "@vesper/tool-semver, `vesper-semver` in Vesper (#6647, #6800): serde_json's reader (texts and positions) over the Interface schema, the word-stream encoder and @vesper/semver's checker; built by the shipped compiler and compared with the Rust tool on 157 invocations by crates/vesper-tools/tests/vesper_tools.rs; its Stage 2 build is the next slice",
    ),
    (
        "vesper-tool-sbom",
        "@vesper/tool-sbom, `vesper-sbom` in Vesper (#6806, part of #6647): the CycloneDX inventory of a Loom.lock written by @vesper/loom-calculus's lock_sbom, built by the shipped compiler and compared with the Rust tool on every invocation of its case table by crates/vesper-tools/tests/vesper_tools.rs; its Stage 2 build is the next slice",
    ),
    (
        "vesper-cas-fs",
        "@vesper/cas-fs, the file system calls of @vesper/cas-store (#6808, #6883): over @vesper-std/fs and the C library (Linux, macOS) or over `kernel32` (Windows, src-windows); run through `vesper-cas` by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-cas-store",
        "@vesper/cas-store, the loom CAS store for programs written in Vesper (#6808): a fork of @vesper/loom-cas's store whose file system calls are @vesper/cas-fs, so no Rust library is linked; tested by tests/executable/cas-store in aspect acceptance test-goldens, and run through `vesper-cas` by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-tool-cas",
        "@vesper/tool-cas, `vesper-cas` in Vesper (#6808, #6647): put-blob, put-tree, verify and materialize over @vesper/cas-store; built by the shipped compiler (`//:vesper_shipped` carries it) and compared with the recorded answers of the Rust tool by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-tool-chrono",
        "@vesper/tool-chrono, what `vesper-top` shares of the Chrono bundle handling of `vesper-replay` (#7073, #6647): the bundle key, file reads and the texts of a bundle that does not open; built into vesper-top by the shipped compiler",
    ),
    (
        "vesper-tool-facts",
        "@vesper/tool-facts, the compiler services of the tools written in Vesper (crates/vesper-tools/src/compiler.rs, #7073, #6647): asks the shipped `vesper tool-facts`; built into vesper-top by the shipped compiler",
    ),
    (
        "vesper-tool-top",
        "@vesper/tool-top, `vesper-top` in Vesper (#7073, #6647): the Pulse fiber telemetry and live linear obligation inspector, built by the shipped compiler and compared with the recorded answers of the Rust tool (goldens/top.answers) by crates/vesper-tools/tests/vesper_tools.rs; its Stage 2 build is the next slice",
    ),
    (
        "vesper-tool-resolve",
        "@vesper/tool-resolve, `vesper-resolve` in Vesper (#6807): offline Loom resolution and locked validation over @vesper/loom-calculus and @vesper/loom-solver, built by the shipped compiler (`//:vesper_shipped` carries it) and compared with the recorded answers of the Rust tool by crates/vesper-tools/tests/vesper_tools.rs",
    ),
    (
        "vesper-simd",
        "@vesper/simd, the Baseline128 delimiter-count/XOR scanner (its vector scan, machine code and objects) and the portable u8 vector profile: run by tests/executable/simd",
    ),
    (
        "vesper-simd-host",
        "@vesper/simd-host, the loaded Baseline128 scanner and the SVE and RVV 1.0 operations on the running CPU: the scanner is run by tests/executable/simd, the operations under QEMU by tests/executable/simd-scalable (`aspect ci test-scalable-vectors`)",
    ),
    (
        "vesper-simd-native",
        "@vesper/simd-native, the command that writes the scanner's objects for `aspect acceptance test-simd-*`; built by the Stage 2 seed in `aspect ci qualify-cranelift-replacements`",
    ),
    (
        "vesper-tool-simd",
        "@vesper/tool-simd, `vesper-simd` in Vesper (#6647): the delimiter-count/XOR scan of a file in 64 KiB chunks as a Vesper loop with the fixed Baseline128 scanner metadata of @vesper/simd, built by the shipped compiler and compared with the Rust tool on every invocation of its case table by crates/vesper-tools/tests/vesper_tools.rs; its Stage 2 build is the next slice",
    ),
    (
        "vesper-tool-tee",
        "@vesper/tool-tee, `vesper-tee` in Vesper (#6647): BLAKE3 from @vesper-std/hash, SHA-384 and SHA-512 in its src/sha512.ves; built by the shipped compiler and compared with the Rust tool on 16 invocations by crates/vesper-tools/tests/vesper_tools.rs; its Stage 2 build is the next slice",
    ),
    (
        "vesper-tool-traceparent",
        "@vesper/tool-traceparent, `vesper-traceparent` in Vesper (#6647): built by the shipped compiler and compared with the Rust tool on 38 invocations by crates/vesper-tools/tests/vesper_tools.rs; its Stage 2 build is the next slice",
    ),
    (
        "vesper-vesperw",
        "@vesper/vesperw, the Windows GUI-subsystem launcher in Vesper (#7036): a Windows-only executable (`windows_subsystem = \"windows\"`), built by the shipped compiler for x86_64-pc-windows-msvc; not part of the Stage 2 corpus",
    ),
    (
        "vesper-msvc",
        "@vesper/msvc, Visual Studio discovery for the Windows link (#6518): built under Stage 2 as a dependency of the Rust-free `vesper` (vesper-cli above) and of @vesper/driver-passes",
    ),
    (
        "vesper-cranelift-native",
        "`@vesper/cranelift`'s builder API in Vesper (SH7 slice 6, #2216), not yet used by Stage 2: its JIT differential is crates/vesper-codegen-swap-test/tests/self_host_native_lib.rs `cranelift_native_builds_the_same_functions`, its CLIF words and edit-script differentials (SH7 step 4, #6825) are `cranelift_native_writes_the_same_clif_words`, `cranelift_native_applies_the_same_clif_edits` and `cranelift_native_outlines_the_same_cold_regions` there, and Stage 2 builds it once the port builder drops the Cranelift component",
    ),
    (
        "vesper-backend-checks-input",
        "`@vesper/backend-checks`'s CLIF input written from SH7's tables (#6829, part of #6828), not yet used by Stage 2: it depends on `@vesper/cranelift-native` above, and its differentials against Cranelift's opcodes and `backend_checks_input::clif` are in crates/vesper-codegen-swap-test/tests/self_host_native_lib.rs",
    ),
    (
        "vesper-exe-builder",
        "`vesper build`'s object for a package's `main` as one program: Stage 2 builds it into //:vesper-exe-builder.wasm (tools/bazel/stage2_port_builder.bzl), composed with the Cranelift component; //:vesper_shipped_stage2 links the CLI with it, and the tests/cli/stage2-exe-* replays check the objects and executables `vesper build` writes",
    ),
    (
        "vesper-port-builder",
        "`vesper build --lib` for the ports as one program: Stage 2 builds it into //:vesper-port-builder.wasm (tools/bazel/stage2_port_builder.bzl), composed with the Cranelift component and compared with the Rust CLI by crates/vesper-port-harness/tests/stage2_builder.rs (#2666)",
    ),
    (
        "vesper-stage2",
        "Stage 2 itself: stage2.wasm == stage3.wasm",
    ),
    (
        "vesper-stage2-native",
        "standalone Stage 2 native objects (SH7, #2209): the stage2_native_objects test uses a wide Stage 2 compiler to build it, then checks the objects and runs the C caller on x86-64 Linux",
    ),
    (
        "vesper-native-backend",
        "the x86-64, AArch64, ELF, COFF and Mach-O machine encoders (SH7, #3607; moved from crates/vesper-hybrid/modules/native_backend, #6811): built under Stage 2 as a dependency of @vesper/stage2-native (the stage2_native_objects test) and as the `hybrid_native_backend` object of crates/vesper-port-harness/tests/stage2_builder.rs",
    ),
    (
        "vesper-parse-words",
        "the `parse_words` stream of the parser (#1155; moved from crates/vesper-hybrid/modules/parse, #6811): built under Stage 2 as a dependency of @vesper/driver-front and as the `hybrid_parse` object of crates/vesper-port-harness/tests/stage2_builder.rs, compared with the Rust parser by crates/vesper-hybrid/tests/parse.rs",
    ),
    (
        "vesper-std",
        "standard library packages, built as dependencies of the probes",
    ),
    (
        "vesper-cert",
        "@vesper/cert's checked reverse unit propagation steps, built under Stage 2 as a dependency of the @vesper/driver-commands probe in STAGE2_HOST_PACKAGES",
    ),
    (
        "vesper-coma",
        "@vesper/coma's Boolean formula DAG and Tseitin encoding, built under Stage 2 as a dependency of the @vesper/driver-commands probe in STAGE2_HOST_PACKAGES",
    ),
    (
        "vesper-json-doc",
        "the JSON document reader and writer of @vesper/lsp-proof-run, built under Stage 2 as a dependency of the @vesper/driver-commands probe in STAGE2_HOST_PACKAGES",
    ),
    (
        "vesper-run-host",
        "`@vesper/run`'s dlopen host for `vesper run` of packages with `.vsys` imports (#6632), not yet linked into the CLI (that waits on the Bridge lowering, slice 1b of #6504): tests/self_host_run_vsys.rs JIT-compiles it over libc and compares it with the Rust evaluator's `EvalHost`",
    ),
    (
        "vesper-run-input",
        "@vesper/run's input built from the source, built under Stage 2 as a dependency of the @vesper/driver-commands probe in STAGE2_HOST_PACKAGES",
    ),
    (
        "vesper-test-engine",
        "`vesper test` of the Rust-free `vesper` (#6606): the unit tests of a standalone file on the Vesper evaluator, built under Stage 2 inside @vesper/cli over its @vesper/driver-engines override",
    ),
    (
        "vesper-wasm-input",
        "`vesper build --target wasm32-wasip2`'s wasm backend input from the Vesper checker (#6590), compared with the Rust encoding's by tests/self_host_wasm_input.rs; the CLI links it in a later slice of #6558",
    ),
    (
        "vesper-sundance",
        "@vesper/sundance's bounded propositional model search, built under Stage 2 as a dependency of the @vesper/driver-commands probe in STAGE2_HOST_PACKAGES",
    ),
    (
        "vesper-verify-source",
        "the source-to-IR proof bridge, built under Stage 2 as a dependency of the @vesper/driver-commands probe in STAGE2_HOST_PACKAGES",
    ),
    (
        "vesper-schema-contract",
        "@vesper-codegen/schema-contract, built under Stage 2 as a dependency of the @vesper/driver-commands probe in STAGE2_HOST_PACKAGES",
    ),
    (
        "vesper-schema-build",
        "@vesper-codegen/build, built under Stage 2 as a dependency of the Rust-free `vesper` (vesper-cli above)",
    ),
    (
        "vesper-schema-json-provenance",
        "@vesper-codegen/json-provenance, built under Stage 2 as a dependency of the Rust-free `vesper` (vesper-cli above)",
    ),
    (
        "vesper-schema-locked-request",
        "@vesper-codegen/locked-request, built under Stage 2 as a dependency of the Rust-free `vesper` (vesper-cli above)",
    ),
    (
        "vesper-schema-outputs",
        "@vesper-codegen/outputs, built under Stage 2 as a dependency of the Rust-free `vesper` (vesper-cli above)",
    ),
    (
        "vesper-schema-planning",
        "@vesper-codegen/planning, built under Stage 2 as a dependency of the Rust-free `vesper` (vesper-cli above)",
    ),
    (
        "vesper-schema-protobuf-contract",
        "@vesper-codegen/protobuf-contract, built under Stage 2 as a dependency of the Rust-free `vesper` (vesper-cli above)",
    ),
    (
        "vesper-schema-scheduler",
        "@vesper-codegen/scheduler, built under Stage 2 as a dependency of the Rust-free `vesper` (vesper-cli above)",
    ),
    (
        "vesper-schema-stage2",
        "@vesper-codegen/stage2, built under Stage 2 as a dependency of the Rust-free `vesper` (vesper-cli above)",
    ),
    (
        "vesper-schema-protobuf",
        "@vesper-codegen/protobuf, built by Stage 2 and run through Loom by `aspect ci test-loom-protocol-codegen` (.aspect/loom-protocol-acceptance.axl)",
    ),
    (
        "vesper-schema-openapi",
        "@vesper-codegen/openapi, built by Stage 2 and run through Loom by `aspect ci test-loom-protocol-codegen` (.aspect/loom-protocol-acceptance.axl)",
    ),
    (
        "vesper-schema-asyncapi",
        "@vesper-codegen/asyncapi, built by Stage 2 and run through Loom by `aspect ci test-loom-protocol-codegen` (.aspect/loom-protocol-acceptance.axl)",
    ),
    (
        "vesper-schema-codegen",
        "@vesper-codegen/core, built by Stage 2 and run through Loom by `aspect ci test-loom-protocol-codegen` (.aspect/loom-protocol-acceptance.axl) as a dependency of the protobuf guest",
    ),
    (
        "vesper-schema-manifest",
        "@vesper-codegen/manifest, built by Stage 2 and run through Loom by `aspect ci test-loom-protocol-codegen` (.aspect/loom-protocol-acceptance.axl) as a dependency of the protobuf guest",
    ),
    (
        "vesper-schema-json",
        "@vesper-codegen/schema-json, built by Stage 2 and run through Loom by `aspect ci test-loom-protocol-codegen` (.aspect/loom-protocol-acceptance.axl) as a dependency of those guests",
    ),
    (
        "vesper-schema-json-guest",
        "@vesper-codegen/json-guest, built by Stage 2 and run through Loom by `aspect ci test-loom-protocol-codegen` (.aspect/loom-protocol-acceptance.axl) as a dependency of those guests",
    ),
    (
        "vesper-verify-inventory",
        "@vesper/verify-inventory, built by //:stage2_compiler and run by `aspect ci inventory-native-contracts` (.aspect/native-verifier-inventory.axl)",
    ),
    (
        "vesper-aegis",
        "@vesper/aegis, confidential-computing attestation: SEV-SNP, TDX, SGX and CCA quote parsers, CBOR/COSE and CoRIM appraisal, X.509 path validation, relying-party policy, the Vault gate and the host bounce aperture (manuscript 28.4); built under Stage 2 as a dependency of the TLS, Warp and Beacon packages and checked by the replays in tests/executable/aegis-* (the Rust crate retired)",
    ),
    (
        "vesper-aura",
        "@vesper/aura, Aura's keyed view reconciler, patch planner, retained recording backend and simulated focus and WCAG audit (manuscript 40.3), built under Stage 2 as a dependency of the native Aura backends; its Rust tests are replayed from tests/goldens/aura (the Rust crate retired)",
    ),
    (
        "vesper-aura-gtk",
        "@vesper/aura-gtk, Aura's GTK 4 backend over .vsys bindings to GTK, GLib, GObject, GIO and libc (manuscript 40.3): needs GTK 4, Xvfb and a D-Bus session, so its checks are the probe in packages/vesper-aura-gtk/probe (`aspect ci test-gtk-aura`) in the Aura GTK 4 workflow",
    ),
    (
        "vesper-aura-swiftui",
        "@vesper/aura-swiftui, Aura's macOS SwiftUI backend over the `AuraSwiftHost` vsys (manuscript 40.3): needs the Swift host, so its checks are the native probe in packages/vesper-aura-swiftui/probe on the macOS runners",
    ),
    (
        "vesper-build-viz",
        "@vesper/build-viz, the ANSI build visualizer of `vesper build` (#7221), built under Stage 2 as a dependency of @vesper/cli",
    ),
    (
        "vesper-cli-progress",
        "@vesper/cli-progress, the terminal progress hooks of `vesper build` over the `CodegenProgress` vsys and a C object (#7221), built under Stage 2 as a dependency of @vesper/cli",
    ),
    (
        "vesper-loom-calculus",
        "@vesper/loom-calculus, Loom manifest and lock validation, TOML and semver reading and the lock graph in Vesper, built under Stage 2 as a dependency of @vesper/cli, @vesper/cli-commands and the resolve, facts, sbom and publish tools (#7778, the Rust crate retired)",
    ),
    (
        "vesper-loom-solver",
        "@vesper/loom-solver, offline resolution with bounded backtracking in Vesper, built under Stage 2 as a dependency of @vesper/tool-resolve (#7778, the Rust crate retired)",
    ),
    (
        "vesper-loom-audit",
        "@vesper/loom-audit, the dependency audit over a validated Loom solution in Vesper, built under Stage 2 as a dependency of @vesper/audit-core (#7778, the Rust crate retired)",
    ),
    (
        "vesper-loom-trust",
        "@vesper/loom-trust, attestation, bundle and role-quorum verification in Vesper over @vesper/crypto, built under Stage 2 as a dependency of @vesper/loom-admission, @vesper/tool-attest and @vesper/tool-publish (#7778, the Rust crate retired)",
    ),
    (
        "vesper-fmt",
        "@vesper/fmt, the canonical formatter, its recovery format and the source-proof projection in Vesper, built under Stage 2 as a dependency of @vesper/cli-commands, @vesper/lsp-format, @vesper/verify and @vesper/tour (#7776, the Rust crate retired); replayed from its recorded goldens by tests/executable/fmt and fmt-large-1 to 4 (`aspect acceptance test-goldens`)",
    ),
    (
        "vesper-lean-syntax",
        "@vesper/lean-syntax, the Lean 4 term and module printer and the reference walks, built under Stage 2 as a dependency of @vesper/lean-extract and @vesper/verify (#7776, the Rust crate retired); replayed from its recorded golden by tests/replay/lean-syntax (`aspect acceptance test-goldens`)",
    ),
    (
        "vesper-grammar",
        "@vesper/grammar, the canonical LEB128, frame, Arrow IPC, Cap'n Proto, Protobuf, DER and grammar codecs in Vesper, built under Stage 2 as a dependency of @vesper/tool-grammar; its Rust tests are replayed from tests/goldens/grammar (#7820, the Rust crate retired)",
    ),
    (
        "vesper-pact",
        "@vesper/pact, canonical trait goals, tabled resolution, coherence and derivation checking in Vesper, built under Stage 2 as a dependency of @vesper/check-pact; its Rust tests are replayed from tests/goldens/pact (the Rust crate retired)",
    ),
    (
        "vesper-crucible",
        "@vesper/crucible, the choice tape, SplitMix64 generator, shrinker, fuzzer and schedule search of Vesper Crucible, built under Stage 2 as a dependency of @vesper/sim-driver, @vesper/verify-source, @vesper/tool-fuzz-kit, @vesper/coma and @vesper/sundance; its Rust tests are replayed from tests/goldens/crucible (the Rust crate retired)",
    ),
    (
        "vesper-highlight",
        "@vesper/highlight, Vesper Chroma's Tier 0 classifier, the wire record, palettes and contrast audit and brand assets, built under Stage 2 as a dependency of @vesper/chroma-kit, @vesper/chroma-wasm, @vesper/lsp-features, @vesper/shot-core and @vesper/tour; replayed by tests/executable/highlight (`aspect acceptance test-goldens`)",
    ),
    (
        "vesper-silicon",
        "@vesper/silicon in packages/vesper-silicon, replayed by tests/goldens/silicon and the silicon-* executables",
    ),
    (
        "vesper-silicon-host",
        "@vesper/silicon-host, the devicetree, platform, register, DMA, cache, page-frame, interrupt-guard and RISC-V interrupt-controller models, the typed accessor generator and the register hazard checker over @vesper/silicon in Vesper, replayed by the native executables tests/executable/silicon-devicetree, silicon-models, silicon-intc, silicon-pac and silicon-aia and checked by tests/cli/silicon-linear (no Stage 2 object: nothing links it yet)",
    ),
    (
        "vesper-span",
        "@vesper/span, the line table, UTF-16 coordinate conversions, edit checks and application, and diagnostic checks in Vesper, built under Stage 2 as a dependency of @vesper/lsp-documents, @vesper/lsp-features, @vesper/lsp-format and @vesper/lsp-proof-run; its Rust tests are replayed from tests/goldens/span (the Rust crate retired)",
    ),
    (
        "vesper-semver",
        "@vesper/semver, interface comparison, projection subsets and the release-version policy in Vesper, built under Stage 2 as a dependency of @vesper/semver-core, @vesper/tool-semver, @vesper/tool-publish and @vesper/doc-engine; its Rust tests are replayed from tests/goldens/semver (#7820, the Rust crate retired)",
    ),
    (
        "vesper-shadow",
        "@vesper/shadow, the SplitMix64 generator, the shadow run, case inputs and the byte shrinker of differential shadowing in Vesper, run by its own `vesper test` unit tests (no Stage 2 object: nothing links it yet)",
    ),
    (
        "vesper-bridge",
        "@vesper/bridge, the runtime of Vesper Bridge (wire layouts and checked views, `.vsys` descriptors and their identity, ABI signatures, foreign value validation, call preparation, per-assumption boundary reports and C layout checks) in Vesper, replayed by the native executable tests/executable/bridge (no Stage 2 object: nothing links it yet)",
    ),
    (
        "vesper-isolation",
        "@vesper/isolation, hardware memory-protection domains (protection keys on x86-64 and AArch64), regions with revocable rights, and fork-based fault containment in Vesper, replayed by the native executable tests/executable/isolation (no Stage 2 object: nothing links it yet)",
    ),
    (
        "vesper-alloc",
        "@vesper/alloc, the region books, placement, virtual arenas, slabs, cache B-trees and tiled layouts of Strata in Vesper, a dependency of @vesper/run, replayed by tests/goldens/alloc (the Rust crate retired)",
    ),
    (
        "vesper-kinetic",
        "@vesper/kinetic, the Morton codes, colouring, broadphases, GJK and EPA, fast and correctly rounded math, CCD and manifolds, and the particle, rigid, soft, coupled and articulated worlds with their snapshot ring and world hashes of Vesper Kinetic in Vesper, replayed by tests/goldens/kinetic, tests/executable/kinetic-engines and tests/executable/kinetic-diff (the Rust crate retired)",
    ),
    (
        "vesper-vm-sys",
        "@vesper/vm-sys, the operating system's virtual-memory calls, built and run by tests/executable/vm-sys (no Stage 2 object: nothing links it yet)",
    ),
    (
        "vesper-mapfile",
        "@vesper/mapfile, a whole file mapped read-only over the operating system's C library, used by tests/executable/tensor-model (no Stage 2 object: nothing links it yet)",
    ),
    (
        "vesper-gpu-compute",
        "@vesper/gpu-compute, the Vulkan compute runtime, Tensor decoder drivers and GPU broadphase of Vesper GPU Compute, run on a device by tests/gpu/compute in aspect ci validate-gpu (no Stage 2 object: nothing links it yet)",
    ),
    (
        "vesper-tensor",
        "@vesper/tensor, the CPU decoder, weight formats, llama2.c, GGUF and safetensors loaders, tokenizer, sampler and fixed-shape host graph of Vesper Tensor, tested by tests/executable/tensor-host, tensor-kernels, tensor-model and tensor-formats (no Stage 2 object: nothing links it yet)",
    ),
    (
        "vesper-ebpf",
        "@vesper/ebpf, the eBPF instruction set, helpers, program descriptions, BTF tables, verifier and interpreter in Vesper, built under Stage 2 as a dependency of @vesper/ebpf-check, @vesper/ebpf-load and @vesper/ebpf-backend; replayed by tests/goldens/ebpf (the Rust crate retired)",
    ),
    (
        "vesper-ebpf-host",
        "@vesper/ebpf-host, the eBPF assembler, CO-RE relocation, BTF and ELF writers, mitigator program and interpreter environment in Vesper, tested by tests/goldens/ebpf-host (no Stage 2 object: nothing links it)",
    ),
    (
        "vesper-resonance",
        "@vesper/resonance, the SVF kernel, PID controller, delay-compensated graph runner and schedule compiler, confinement verifier, parameter events, SIMD tile kernels, lease frames and delay slabs of Vesper Resonance in Vesper, a dependency of @vesper/backend-checks, @vesper/fusion-api and @vesper/resonance-rt; its Rust tests are replayed from tests/goldens/resonance and its realtime verifier check is `aspect acceptance test-resonance-realtime` (the Rust crate retired)",
    ),
    (
        "vesper-resonance-rt",
        "@vesper/resonance-rt, the retirement ring and mailbox, the output port with its linear buffer leases, and the ConstDenorm scope of Resonance in Vesper, run by its own `vesper test` unit tests",
    ),
    (
        "vesper-serde",
        "@vesper/serde, the JSON, float, binary, archive, record and stage 1 codecs in Vesper, built under Stage 2 as a dependency of most tool and engine packages; its Rust tests are replayed from tests/goldens/serde and its own stage 1 tests (#7820, #7986, the Rust crate retired)",
    ),
    (
        "vesper-migrate",
        "@vesper/migrate, the C and Rust declaration readers, constant evaluator, lifter and `.vsys` synthesizer kernels of the migrate tool, built under Stage 2 as a dependency of @vesper/tool-migrate (the Rust crate retired)",
    ),
    (
        "vesper-shadow-live",
        "@vesper/shadow-live, the hardware-isolated halves of the differential shadow harness (`run_isolated` and `run_live` over @vesper/isolation) in Vesper, replayed by the native executable tests/executable/shadow-live (no Stage 2 object: nothing links it yet)",
    ),
    (
        "vesper-chrono-capture",
        "@vesper/chrono-capture, the hardware branch trace of one child process (PMU discovery, child launch and the capture session), replayed by the native executable tests/executable/chrono-capture (no Stage 2 object: nothing links it yet)",
    ),
    (
        "vesper-chrono-perf",
        "@vesper/chrono-perf, the Linux perf_event_open edge and ring drains of @vesper/chrono-capture, replayed by the native executable tests/executable/chrono-capture",
    ),
];

pub fn compiler_package_probe(
    stem: &str,
    pkg_name: &str,
    pkg_rel: &str,
    expr: &str,
) -> (String, String) {
    let dep_guest = format!("/repo/{pkg_rel}");
    let manifest = format!(
        "[package]\nname = \"@vesper-test/probe-{stem}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n[dependencies]\n\"{pkg_name}\" = {{ version = \"^0.1\", path = \"{dep_guest}\" }}\n"
    );
    let fn_name = expr
        .split(&['(', ' ', '.'][..])
        .find(|s| !s.is_empty() && *s != "{" && *s != "let" && *s != "_" && *s != "=")
        .unwrap_or("");
    let use_line = if expr.starts_with("widen_u64(") {
        format!("use {pkg_name}::cmd_check;")
    } else if expr.starts_with('{') {
        let inner_fn = expr.split("= ").nth(1).unwrap().split('(').next().unwrap();
        format!("use {pkg_name}::{inner_fn};")
    } else {
        format!("use {pkg_name}::{fn_name};")
    };
    let helper = if expr.contains("zero_input()") {
        "fn zero_input() -> String { let mut z = String::new(); for _ in 0..256 { z.push_char(0); } z }\n"
    } else {
        ""
    };
    let lib_src = format!("{use_line}\n{helper}pub fn main() -> u64 {{ {expr} }}\n");
    (manifest, lib_src)
}

/// Runs Stage 2 under the wasmtime CLI with the repository mapped at both
/// `.` and `/repo`, so a probe wrapper under `/out` resolves its compiler
/// package dependency the same way it does in process.
pub fn run_stage2_probe_wasmtime_cli(
    cli: &Path,
    stage2_cwasm: &Path,
    out_dir: &Path,
    out_wasm: &Path,
) -> Result<Vec<u8>, String> {
    remove_stage2_sidecars(out_wasm);
    let out_name = out_wasm
        .file_name()
        .expect("out filename")
        .to_string_lossy()
        .into_owned();
    let exec = std::process::Command::new(cli)
        .args(["run", "--allow-precompiled"])
        .arg("--dir")
        .arg(format!("{}::.", repo().display()))
        .arg("--dir")
        .arg(format!("{}::/repo", repo().display()))
        .arg("--dir")
        .arg(format!("{}::/out", out_dir.display()))
        .args(["--env", "VESPER_STAGE2_SYMS=1"])
        .args(["--argv0", "stage2"])
        .arg(stage2_cwasm)
        .args(["/out/wrap", &format!("/out/{out_name}"), "main"])
        .output()
        .expect("run stage2 under wasmtime CLI");
    // Wasmtime can exit successfully when the guest rejected a program.
    // Capture diagnostics before the next probe reuses this output path.
    let failure = |reason: &str| {
        format!(
            "wasmtime CLI stage2 {reason} (status={}):\nstdout={}\nstderr={}{}",
            exec.status,
            String::from_utf8_lossy(&exec.stdout),
            String::from_utf8_lossy(&exec.stderr),
            read_stage2_sidecar_notes(out_wasm),
        )
    };
    if !exec.status.success() {
        return Err(failure("failed"));
    }
    if std::fs::read_to_string(sidecar_path(out_wasm, ".err.txt"))
        .is_ok_and(|text| !text.trim().is_empty())
    {
        return Err(failure("reported a compiler error"));
    }
    let bytes =
        std::fs::read(out_wasm).map_err(|e| failure(&format!("output read failed: {e}")))?;
    if !bytes.starts_with(COMPONENT_HEADER) {
        return Err(failure(&format!(
            "wrote no component ({} bytes)",
            bytes.len()
        )));
    }
    Ok(bytes)
}

/// Builds the probe in `<dir>/wrap` with `compiler` into `<dir>/out.wasm`
/// and returns the component bytes.
pub fn build_compiler_package_probe(compiler: &Compiler, dir: &Path) -> Result<Vec<u8>, String> {
    let out_wasm = dir.join("out.wasm");
    compiler.build(dir, &["/out/wrap", "/out/out.wasm"], &out_wasm)
}

/// The manifest of a probe given as a whole `src/lib.ves`: the package
/// itself, and each other compiler package the probe `use`s to reach the
/// code it builds.
pub fn source_probe_manifest(stem: &str, pkg_name: &str, pkg_rel: &str, lib_src: &str) -> String {
    let (mut manifest, _) = compiler_package_probe(stem, pkg_name, pkg_rel, "");
    for other in lib_src
        .split("use @vesper/")
        .skip(1)
        .filter_map(|rest| rest.split("::").next())
        .filter(|other| format!("@vesper/{other}") != *pkg_name)
    {
        manifest.push_str(&format!(
            "\"@vesper/{other}\" = {{ version = \"^0.1\", path = \"/repo/packages/vesper-{other}\" }}\n"
        ));
    }
    manifest
}

pub fn write_probe(wrap_dir: &Path, manifest: &str, lib_src: &str) {
    let _ = std::fs::remove_dir_all(wrap_dir);
    std::fs::create_dir_all(wrap_dir.join("src")).unwrap();
    std::fs::write(wrap_dir.join("Loom.toml"), manifest).unwrap();
    std::fs::write(wrap_dir.join("src/lib.ves"), lib_src).unwrap();
}

/// @vesper-std/process on WASI (src-wasip2): a start is refused with
/// Unsupported and `id` is 0.
const PROCESS_PROBE_MANIFEST: &str = "[package]\nname = \"@vesper-test/probe-process-wasi\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n[dependencies]\n\"@vesper-std/process\" = { version = \"^0.1\", path = \"/repo/packages/vesper-std/process\" }\n";
const PROCESS_PROBE_SOURCE: &str = "use @vesper-std/process::{command, arg, spawn, release, id};\n\
        pub fn main() -> u64 eff [Ffi[StdProcess]] {\n\
            let mut c = command(in \"cc\");\n\
            arg(inout c, in \"--version\");\n\
            let r = match spawn(sink c) {\n\
                Result::Ok(ch) => {\n\
                    release(sink ch);\n\
                    1000\n\
                },\n\
                Result::Err(e) => widen_u64(e.kind),\n\
            };\n\
            wrapping_add(r, id())\n\
        }\n";
/// `IoKind::Unsupported`, what the process probe answers.
const PROCESS_PROBE_ANSWER: u64 = 11;

/// @vesper-std/hash-sys on WASI (src-wasip2): delegates Ffi[Blake3]
/// to portable @vesper-std/hash::blake3 with zero Wasm imports.
const HASH_PROBE_MANIFEST: &str = "[package]\nname = \"@vesper-test/probe-hash-sys-wasi\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n[dependencies]\n\"@vesper-std/hash-sys\" = { version = \"^0.1\", path = \"/repo/packages/vesper-std/hash/sys\" }\n";
const HASH_PROBE_SOURCE: &str = "use @vesper-std/hash-sys::{hash, derive_key_hash, hasher_new, hasher_new_keyed, hasher_new_derive_key, update, finalize, finalize_xof, hasher_free};\n\
        pub fn main() -> u64 eff [Ffi[Blake3]] {\n\
            let d0 = hash(in \"\".as_bytes());\n\
            let d1 = match hasher_new() {\n\
                Option::Some(h0) => {\n\
                    let mut h = h0;\n\
                    update(inout h, in \"\".as_bytes());\n\
                    let mut xof = ChunkSeq::new[u8]();\n\
                    finalize_xof(in h, 4, inout xof);\n\
                    let d = finalize(in h);\n\
                    hasher_free(sink h);\n\
                    if xof.len() != 4 { return 1; }\n\
                    d\n\
                },\n\
                Option::None => return 2,\n\
            };\n\
            if d0.w0 != d1.w0 || d0.w1 != d1.w1 || d0.w2 != d1.w2 || d0.w3 != d1.w3 { return 3; }\n\
            let bad_key = match hasher_new_keyed(in \"short\".as_bytes()) {\n\
                Option::Some(h) => { hasher_free(sink h); false },\n\
                Option::None => true,\n\
            };\n\
            if !bad_key { return 4; }\n\
            let mut bad_utf8 = ChunkSeq::new[u8]();\n\
            bad_utf8.push(255);\n\
            let mut dk_out = ChunkSeq::new[u8]();\n\
            if derive_key_hash(in bad_utf8.as_slice(), in \"x\".as_bytes(), 8, inout dk_out) { return 5; }\n\
            if !derive_key_hash(in \"ctx\".as_bytes(), in \"x\".as_bytes(), 8, inout dk_out) { return 6; }\n\
            if dk_out.len() != 8 { return 7; }\n\
            let ok_dk = match hasher_new_derive_key(in \"ctx\".as_bytes()) {\n\
                Option::Some(h) => { hasher_free(sink h); true },\n\
                Option::None => false,\n\
            };\n\
            if !ok_dk { return 8; }\n\
            d0.w0 & 255\n\
        }\n";
/// BLAKE3("")[0] (0xaf), what the hash probe answers.
const HASH_PROBE_ANSWER: u64 = 175;

// The WASI implementation of CodegenProgress is inert. Check both
// serialized failure replies for an empty request, independent of wording.
const NATIVE_PROBE_MANIFEST: &str = r#"[package]
name = "@vesper-test/probe-native-lib"
version = "0.1.0"
edition = "2026"

[dependencies]
"@vesper/native-lib" = { version = "^0.1", path = "/repo/packages/vesper-native-lib" }
"#;
const NATIVE_PROBE_SOURCE: &str = r#"use @vesper/native-lib::{executable_object, library_object};
const FAILED: u64 = 1;
pub fn main() -> u64 eff [Ffi[CodegenProgress]] {
    let req = ChunkSeq::new[u8]();
    let lib = library_object(in req.as_slice());
    let exe = executable_object(in req.as_slice());
    if lib.try_read_u64_le(0) == Option::Some(FAILED)
        && exe.try_read_u64_le(0) == Option::Some(FAILED) {
        0
    } else {
        1
    }
}
"#;

/// Probes of WASI sources that run as well as build:
/// (label, manifest, `src/lib.ves`, answer).
pub const WASI_PROBES: &[(&str, &str, &str, u64)] = &[
    (
        "@vesper/native-lib",
        NATIVE_PROBE_MANIFEST,
        NATIVE_PROBE_SOURCE,
        0,
    ),
    (
        "@vesper-std/process (WASI probe)",
        PROCESS_PROBE_MANIFEST,
        PROCESS_PROBE_SOURCE,
        PROCESS_PROBE_ANSWER,
    ),
    (
        "@vesper-std/hash-sys (WASI probe)",
        HASH_PROBE_MANIFEST,
        HASH_PROBE_SOURCE,
        HASH_PROBE_ANSWER,
    ),
];

/// The Stage 2 fixed point over every compiler package.
///
/// `stage2.wasm == stage3.wasm` shows that `@vesper/stage2` rebuilds itself.
/// This extends the fixed point to the packages the compiler is made of:
/// each one in [`COMPILER_PACKAGES`] is built by stage A (Stage 2 compiled
/// by the committed seed) and, when the seed is stale, by stage B (Stage 2
/// compiled by itself), and the components must be byte-identical. A and B
/// then come from different builds of the Wasm backend, so equal bytes mean
/// neither miscompiled Stage 2 in a way these packages exercise. With the
/// pinned wasmtime CLI (always present under Bazel), the precompiled final
/// stage rebuilds every package again and must match too.
///
/// Each package in [`STAGE2_CRANELIFT_PACKAGES`], [`STAGE2_HOST_PACKAGES`]
/// and [`WASI_PROBES`] is built the same way (a host package's probe and a
/// WASI probe also run). Each package in [`STAGE2_PACKAGE_GAPS`] must still
/// fail to build, so a gap that closes is moved into [`COMPILER_PACKAGES`]
/// instead of going unnoticed.
pub fn check_compiler_packages_fixed_point(dir: &Path, chain: &Chain, cli: Option<(&Path, &Path)>) {
    let wrap_dir = dir.join("wrap");
    let out_wasm = dir.join("out.wasm");
    let mut failures = Vec::new();
    // Builds the probe in `wrap_dir` with every compiler of the chain; the
    // bytes of the first, if they all agree.
    let build_all = |pkg_name: &str, failures: &mut Vec<String>| -> Option<Vec<u8>> {
        let first = match build_compiler_package_probe(&chain.a, dir) {
            Ok(b) => b,
            Err(e) => {
                failures.push(format!("{pkg_name}: {e}"));
                return None;
            }
        };
        let mut agree = true;
        if let Some(b) = &chain.b {
            match build_compiler_package_probe(b, dir) {
                Ok(bytes) if bytes == first => {}
                Ok(bytes) => {
                    agree = false;
                    failures.push(format!(
                        "{pkg_name}: {} built {} bytes, {} built {} different bytes",
                        chain.a.label,
                        first.len(),
                        b.label,
                        bytes.len()
                    ));
                }
                Err(e) => {
                    agree = false;
                    failures.push(format!("{pkg_name}: {e}"));
                }
            }
        }
        if let Some((cli, cwasm)) = cli {
            let by_cli = match run_stage2_probe_wasmtime_cli(cli, cwasm, dir, &out_wasm) {
                Ok(bytes) => bytes,
                Err(error) => {
                    failures.push(format!("{pkg_name}: {error}"));
                    return None;
                }
            };
            if by_cli != first {
                agree = false;
                failures.push(format!(
                    "{pkg_name}: {} built {} bytes, the precompiled last stage under the wasmtime CLI built {} different bytes",
                    chain.a.label,
                    first.len(),
                    by_cli.len()
                ));
            }
        }
        agree.then_some(first)
    };
    for (stem, pkg_name, pkg_rel, expr, _) in COMPILER_PACKAGES.iter() {
        let (manifest, lib_src) = compiler_package_probe(stem, pkg_name, pkg_rel, expr);
        write_probe(&wrap_dir, &manifest, &lib_src);
        build_all(pkg_name, &mut failures);
    }
    for (stem, pkg_name, pkg_rel, lib_src) in STAGE2_CRANELIFT_PACKAGES.iter() {
        write_probe(
            &wrap_dir,
            &source_probe_manifest(stem, pkg_name, pkg_rel, lib_src),
            lib_src,
        );
        build_all(pkg_name, &mut failures);
    }
    for (stem, pkg_name, pkg_rel, lib_src, code) in STAGE2_HOST_PACKAGES.iter() {
        write_probe(
            &wrap_dir,
            &source_probe_manifest(stem, pkg_name, pkg_rel, lib_src),
            lib_src,
        );
        if let Some(bytes) = build_all(pkg_name, &mut failures) {
            match run(&bytes, &Ctx::default()) {
                Ok(got) if got == *code => {}
                other => failures.push(format!(
                    "{pkg_name}: expected the probe to exit with {code}, got {other:?}"
                )),
            }
        }
    }
    for (label, manifest, lib_src, answer) in WASI_PROBES.iter() {
        write_probe(&wrap_dir, manifest, lib_src);
        if let Some(bytes) = build_all(label, &mut failures) {
            match run(&bytes, &Ctx::default()) {
                Ok(got) if got == *answer => {}
                other => failures.push(format!("{label}: expected {answer}, got {other:?}")),
            }
        }
    }
    let last = chain.last();
    for (stem, pkg_name, pkg_rel, lib_src, why) in STAGE2_PACKAGE_GAPS.iter() {
        write_probe(
            &wrap_dir,
            &source_probe_manifest(stem, pkg_name, pkg_rel, lib_src),
            lib_src,
        );
        match build_compiler_package_probe(last, dir) {
            Ok(_) => failures.push(format!(
                "{pkg_name}: Stage 2 now builds it (listed as a gap: {why}); move it from STAGE2_PACKAGE_GAPS into COMPILER_PACKAGES"
            )),
            // Every gap is in the Wasm backend: loading, assembly and the
            // checks must pass.
            Err(e) if !e.contains("[wasm-backend WErr") => failures.push(format!(
                "{pkg_name}: a gap fails before the Wasm backend (listed as: {why}): {e}"
            )),
            Err(_) => {}
        }
    }
    remove_stage2_sidecars(&out_wasm);
    let _ = std::fs::remove_dir_all(&wrap_dir);
    assert!(
        failures.is_empty(),
        "Stage 2 package fixed point broken for {} of {} packages:\n{}",
        failures.len(),
        COMPILER_PACKAGES.len()
            + STAGE2_CRANELIFT_PACKAGES.len()
            + STAGE2_HOST_PACKAGES.len()
            + WASI_PROBES.len()
            + STAGE2_PACKAGE_GAPS.len(),
        failures.join("\n")
    );
}

/// `f32` arithmetic, comparisons, `%` and negation, `f32` literals (also on
/// the left of an operator, and as a bits operand) and literal patterns, `widen_f64`, `nearest_f32`/`nearest_f64` from floats
/// and integers, `to_bits_*`/`from_bits_*`, and `bit_*` on several kinds
/// folded into one word.
pub const STAGE2_FLOAT_SMOKE: &str = "\
fn mix(acc: u64, x: u64) -> u64 { wrapping_add(wrapping_mul(acc, 1000003), x) }
fn b32(x: f32) -> u64 { widen_u64(to_bits_f32(x)) }
fn b64(x: f64) -> u64 { to_bits_f64(x) }
fn is_half(x: f32) -> u64 { match x { 0.5 => 1, _ => 0 } }
fn eq32(a: f32, b: f32) -> u64 { if a == b { 1 } else { 0 } }
pub fn main() -> u64 {
    let a: f32 = 1.1;
    let b: f32 = 3.0;
    let tiny = from_bits_f32(1);
    let nan = from_bits_f32(2143289344);
    let neg_zero: f32 = -0.0;
    let mut h: u64 = 7;
    h = mix(h, b32(a + b));
    h = mix(h, b32(a - b));
    h = mix(h, b32(a * b));
    h = mix(h, b32(a / b));
    h = mix(h, b32(b % a));
    h = mix(h, b32(-a));
    h = mix(h, b32(tiny * b));
    h = mix(h, if a < b { 1 } else { 2 });
    h = mix(h, if a >= b { 3 } else { 4 });
    h = mix(h, eq32(nan, nan));
    h = mix(h, eq32(neg_zero, 0.0));
    h = mix(h, is_half(0.5));
    h = mix(h, is_half(a));
    h = mix(h, b64(widen_f64(a)));
    h = mix(h, if 0.5 == from_bits_f32(1056964608) { 5 } else { 6 });
    h = mix(h, b32(2.0 * b));
    h = mix(h, b32(-1.5 + a));
    h = mix(h, widen_u64(to_bits_f32(1.0)));
    h = mix(h, b64(from_bits_f64(4607182418800017408) + 1.0));
    h = mix(h, b32(nearest_f32(0.1)));
    h = mix(h, b32(nearest_f32(16777217)));
    let big: u64 = 18446744073709551615;
    let neg: i64 = -9007199254740993;
    h = mix(h, b32(nearest_f32(big)));
    h = mix(h, b64(nearest_f64(big)));
    h = mix(h, b64(nearest_f64(neg)));
    h = mix(h, b32(nearest_f32(neg)));
    h = mix(h, b64(from_bits_f64(4614253070214989087) * 2.0));
    let x: u32 = 2863311530;
    let y: u32 = 4042322160;
    h = mix(h, widen_u64(bit_and(x, y)));
    h = mix(h, widen_u64(bit_or(x, y)));
    h = mix(h, widen_u64(bit_xor(x, y)));
    h = mix(h, widen_u64(bit_shl(x, 36)));
    h = mix(h, widen_u64(bit_shr(x, 33)));
    let s: i64 = -12345;
    h = mix(h, wrapping_u64(bit_shr(s, 65)));
    h = mix(h, wrapping_u64(bit_shl(s, 3)));
    let k: u8 = 200;
    h = mix(h, widen_u64(bit_shl(k, 9)));
    h
}
";
