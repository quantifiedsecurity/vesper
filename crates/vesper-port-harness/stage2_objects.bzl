"""Ports built by the Stage 2 port builder by default (Rust retirement R1, #2834).

Each name is a port library (the `library` of a `vesper_port_object`: the
second field of tests/self_host_codegen_export/ports.rs, or `hybrid_native_backend`,
the machine encoders of packages/vesper-native-backend that
crates/vesper-native-encoder-tests links, #2902) whose object, interface
and binding the Stage 2 port builder writes for x86_64-unknown-linux-gnu
(since S5 of #6801 the test checks that the builds reproduce, not that they
equal Rust's). tools/bazel/vesper_port.bzl
builds these with `//:vesper-port-builder.wasm` on x86_64 Linux without
`--config=stage2-ports`, still falling back to `//:vesper_shipped_compiler` if the
builder declines. crates/vesper-port-harness/tests/stage2_builder.rs fails if
a listed library's Stage 2 object is declined or does not reproduce, so add a
library here in the PR that makes its object build. The test reads both lists.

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
    "hybrid_native_backend",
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
    "connection",
    "decoder",
    "gauge",
    "router",
    "simpulse",
    "widen",
    "resonance",
]

# Libraries whose Stage 2 object builds and reproduces but
# that Bazel does NOT build with the builder by default: vesper_port.bzl reads
# only STAGE2_OBJECTS. The list is empty since the hybrid's `hybrid_driver`
# (about 94 minutes and 9 GB through the builder) went with the hybrid (#6798).
STAGE2_SCHEDULED_OBJECTS = [
]
