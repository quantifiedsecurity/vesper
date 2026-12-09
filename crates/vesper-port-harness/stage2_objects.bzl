"""Ports built by the Stage 2 port builder by default (Rust retirement R1, #2834).

Each name is a port library (the `library` of a `vesper_port_object`: the
second field of tests/self_host_codegen_export/ports.rs, or `hybrid_<dir>` for
a crates/vesper-hybrid/modules directory, #2902) whose object, interface
and binding the Stage 2 port builder writes for x86_64-unknown-linux-gnu
(byte-identical with `vesper build --lib`'s when they were listed; since S5 of
#6801 the test checks that the builds reproduce, not that they equal Rust's).
tools/bazel/vesper_port.bzl builds these with `//:vesper-port-builder.wasm` on x86_64 Linux without
`--config=stage2-ports`, still falling back to `//:bin/vesper` if the
builder declines. crates/vesper-port-harness/tests/stage2_builder.rs fails if
a listed library's Stage 2 object is declined or does not reproduce, so add a
library here in the PR that makes its object build (and raise `MIN_OBJECTS`).

Keep one quoted name per line: the differential reads this file.
"""

STAGE2_OBJECTS = [
    "aegis",
    "alloc",
    "arrays",
    "atoms",
    "aura",
    "beacon",
    "bbr",
    "bench",
    "diagnostics",
    "ebpf",
    "crucible",
    "flux",
    "fmt",
    "fnptrs",
    "forge",
    "grammar",
    "h3",
    "hybrid_backend_checks",
    "hybrid_check_dyn",
    "hybrid_check_layout",
    "hybrid_checks",
    "hybrid_codegen",
    "hybrid_codegen_calls",
    "hybrid_codegen_control",
    "hybrid_codegen_drops",
    "hybrid_codegen_export",
    "hybrid_codegen_numeric",
    "hybrid_codegen_scalar",
    "hybrid_codegen_seq",
    "hybrid_codegen_walk",
    "hybrid_ebpf_backend",
    "hybrid_effects",
    "hybrid_ffi_lowering",
    "hybrid_doc",
    "hybrid_fip",
    "hybrid_ir_check",
    "hybrid_ir_inline",
    "hybrid_ir_opt",
    "hybrid_layout",
    "hybrid_native_backend",
    "hybrid_optimize",
    "hybrid_pact",
    "hybrid_place_ir",
    "hybrid_stack_bound",
    "highlight",
    "ignis",
    "silicon",
    "kinetic",
    "kit",
    "lean_syntax",
    "lint",
    "loom_audit",
    "loom_calculus",
    "loom_solver",
    "pact",
    "pilot",
    "port_build",
    "response",
    "semver",
    "span",
    "warp",
    "wheel",
    "target",
    "serde",
    "chorus",
    "tcp",
    "quarry",
    "stddriver",
    "tensor",
    "hybrid_freestanding",
    "hybrid_parse",
    "hybrid_test_runner",
    "hybrid_lean_extract",
    "connection",
    "decoder",
    "gauge",
    "router",
    "simpulse",
    "hybrid_bounds_hoist",
    "hybrid_tensor_types",
    "widen",
    "hybrid_wasm_backend",
    "hybrid_verified_codegen",
    "hybrid_sugar",
    "resonance",
    "hybrid_run",
]

# Libraries whose Stage 2 object builds and reproduces but
# that Bazel does NOT build with the builder by default: vesper_port.bzl reads
# only STAGE2_OBJECTS. hybrid_driver's object takes about 94 minutes and 9 GB
# through the builder (#6318, #6459), so a pull request's checks would each
# build it that way and time out. The scheduled stage2_builder run
# (.github/workflows/stage2-builder-scheduled.yml) checks that these still
# build and reproduce; move one into STAGE2_OBJECTS once the builder is fast enough
# (#6441) and small enough (#6459).
STAGE2_SCHEDULED_OBJECTS = [
    "hybrid_driver",
]
