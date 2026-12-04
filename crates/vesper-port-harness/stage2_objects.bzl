"""Ports built by the Stage 2 port builder by default (Rust retirement R1, #2834).

Each name is a port library (the `library` of a `vesper_port_object`: the
second field of tests/self_host_codegen_export/ports.rs, or `hybrid_<dir>` for
a crates/vesper-hybrid/modules directory, #2902) whose object, interface
and binding the Stage 2 port builder writes byte-identical with
`vesper build --lib` for x86_64-unknown-linux-gnu. tools/bazel/vesper_port.bzl
builds these with `//:vesper-port-builder.wasm` on x86_64 Linux without
`--config=stage2-ports`, still falling back to `//:bin/vesper` if the
builder declines. crates/vesper-port-harness/tests/stage2_builder.rs fails if
a listed library's Stage 2 object is declined or differs, so add a library
here in the PR that makes its object identical (and raise `MIN_OBJECTS`).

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
]
