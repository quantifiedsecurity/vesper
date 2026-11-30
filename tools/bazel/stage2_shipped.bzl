"""`stage2_shipped`: the Stage 2-built `vesper` that will ship as `//:vesper_shipped` (E5, #3912).

The real rule builds packages/vesper-cli into a native executable through
//:exe_builder (the phased build of `stage2::build_executable`, #2931) and
links the object with `cc -lm` and the kept shims. That build does not reach
a linkable object yet: the exe builder traps on the compiler-sized program
(#2931), native-lib refuses definitions (MAX_CLI_REFUSED in
crates/vesper-port-harness/tests/stage2_executable.rs) and `.vsys`
operations are not linked (#2918).

Until it does the rule fails when the target is built, with that state, so
scripts/ci/flip-gate/vesper-shipped.json and the E5 swap name a target that
exists and says why it cannot run. Replace `_pending_impl` with the real
action when the meter in stage2_executable.rs reaches 0.
"""

PENDING = (
    "//:vesper_shipped_stage2 is not buildable yet: the Stage 2 exe builder does not produce " +
    "a linkable @vesper/cli object (#2931 front-end trap, native-lib refusals, #2918 .vsys " +
    "linking). See stage2-deletion/e5-e6-blockers-2026-11-30.md and issue #3912."
)

def _pending_impl(ctx):
    fail(PENDING)

stage2_shipped = rule(
    implementation = _pending_impl,
    doc = "The Stage 2-built shipped vesper; fails with the blockers until the native link works.",
    attrs = {
        "out": attr.output(mandatory = True, doc = "The executable (`shipped-stage2/vesper`)."),
        "package": attr.label(mandatory = True, doc = "//packages/vesper-cli:package."),
        "exe_builder": attr.label(mandatory = True, doc = "//:exe_builder."),
    },
)
