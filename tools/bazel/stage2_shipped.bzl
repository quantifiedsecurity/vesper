"""`stage2_shipped`: the Stage 2-built `vesper` that will ship as `//:vesper_shipped` (E5, #3912).

Builds packages/vesper-cli into a native executable the way `vesper build`
does, with no Rust compiler in the loop:

1. `vesper-port-build --stage2-exe` copies the package's declared sources
   (all of them, including package C sources, headers and objects) into
   the action's sandbox as regular files, for the WASI preopen.
2. The Stage 2 exe builder (//:exe_builder, @vesper/exe-builder) writes the
   package's object under the pinned wasmtime CLI in the phases of
   `stage2::build_executable` (#2931), and parks its link plan (`.vsys`
   libraries and package objects, #2918) beside it.
3. The host links the object and the plan's inputs with MSVC on Windows
   or the C compiler driver on Unix.

With `runner` set, the exe builder is a threaded core module
(//:exe_builder_threaded, #7626) and every phase runs on
crates/vesper-stage2-runner instead of the wasmtime CLI, with
`STAGE2_SHIPPED_WORKERS` worker threads: the object phase's per-function
optimization (`parallel_for` in @vesper/native-lib, #7195) then runs on
them, and the runner serves `vesper:cranelift/vcl` natively.

This target is `manual`, so wildcard builds skip it; `//:vesper_shipped` depends on it.
The action reports failed phases and refused definitions. The executable
integration test uses the same shipping driver.
"""

load("//tools/bazel:stage2_sources.bzl", "SH7_ENV", "Sh7Sources", "native_provider", "stage2_source_path")
load("//tools/bazel:vesper_port.bzl", "VesperPackageInfo")

# The compiler-sized shipping runs in #2931 hit the local guard at up to
# 14.4 GiB resident. Reserve 15 GiB for local scheduling, above the cloud
# action budget so this action runs by itself there.
STAGE2_SHIPPED_MEMORY_MB = 15360
STAGE2_SHIPPED_CPUS = 1

# Worker threads beside the main one for a threaded exe builder: with the
# main thread they fill the 4 CPUs of a cloud container, as for
# //:port_builder_threaded. //:exe_builder_threaded is built with as many.
STAGE2_SHIPPED_WORKERS = 3

# crates/vesper-port-harness/src/stage2.rs `EXE_RUNNER_ENV` and
# `EXE_RUNNER_THREADS_ENV`: the runner, and the most workers it may start.
_RUNNER_ENV = "VESPER_STAGE2_RUNNER"
_RUNNER_THREADS_ENV = "VESPER_STAGE2_RUNNER_THREADS"

def _stage2_shipped_resources(_os_name, _input_count):
    return {"memory": STAGE2_SHIPPED_MEMORY_MB, "cpu": STAGE2_SHIPPED_CPUS}

def _stage2_shipped_threaded_resources(_os_name, _input_count):
    return {"memory": STAGE2_SHIPPED_MEMORY_MB, "cpu": STAGE2_SHIPPED_CPUS + STAGE2_SHIPPED_WORKERS}

def _stage2_shipped_impl(ctx):
    package = ctx.attr.package[VesperPackageInfo]
    # Every declared package file, not only the sources Stage 2 reads: the
    # link plan names package objects (the BLAKE3 C wrappers of
    # @vesper-std/hash-sys) and their headers, which the link needs.
    files = package.files.to_list()
    manifest = ctx.actions.declare_file(ctx.label.name + ".sources")
    ctx.actions.write(
        manifest,
        "".join(["%s\t%s\n" % (f.path, stage2_source_path(f)) for f in files]),
    )
    builder = ctx.file.exe_builder
    archive = ctx.file.cranelift_archive
    sh7 = Sh7Sources in ctx.attr.package
    if sh7 == ctx.attr.reference or bool(archive) != ctx.attr.reference:
        fail("The native compiler requires SH7 sources. Only the reference uses the Cranelift package and archive.")
    runner = ctx.executable.runner
    if runner and sh7:
        fail("An SH7 exe builder runs on the serial host, not the runner")
    # Only the reference linker needs the static archive directory.
    env = dict(SH7_ENV) if sh7 else {"LIBRARY_PATH": archive.dirname}
    tools = [ctx.executable._wasmtime]
    if runner:
        env[_RUNNER_ENV] = runner.path
        env[_RUNNER_THREADS_ENV] = str(STAGE2_SHIPPED_WORKERS)
        tools.append(runner)
    args = ctx.actions.args()
    args.add("--stage2-exe")
    args.add(ctx.executable._wasmtime)
    args.add(builder)
    args.add(stage2_source_path(package.manifest).rsplit("/", 1)[0])
    args.add(ctx.outputs.out)
    args.add(manifest)
    ctx.actions.run(
        executable = ctx.executable._port_tool,
        tools = tools,
        arguments = [args],
        inputs = files + [builder, manifest] + ctx.files.cranelift_archive,
        outputs = [ctx.outputs.out],
        env = env,
        mnemonic = "Stage2Shipped",
        progress_message = "Building %s with the Stage 2 exe builder%s" % (
            ctx.attr.package.label,
            ", threaded" if runner else "",
        ),
        resource_set = _stage2_shipped_threaded_resources if runner else _stage2_shipped_resources,
        use_default_shell_env = True,
    )
    return [DefaultInfo(
        files = depset([ctx.outputs.out] + ctx.files.receipt_checker),
        executable = ctx.outputs.out,
        runfiles = ctx.runfiles(files = ctx.files.receipt_checker + ctx.files.data),
    )]

stage2_shipped = rule(
    implementation = _stage2_shipped_impl,
    cfg = native_provider,
    doc = "packages/vesper-cli built into a native executable by the Stage 2 exe builder and host linker.",
    attrs = {
        "reference": attr.bool(doc = "Build the independent compiler for the reference differential."),
        "data": attr.label_list(allow_files = True, doc = "Test inputs that must use the same provider as this CLI."),
        "receipt_checker": attr.label_list(allow_files = True, mandatory = True),
        "out": attr.output(mandatory = True, doc = "The executable (`shipped-stage2/vesper`)."),
        "package": attr.label(providers = [VesperPackageInfo], mandatory = True, doc = "//packages/vesper-cli:package."),
        "cranelift_archive": attr.label(
            allow_single_file = [".a", ".lib"],
            cfg = "exec",
            doc = "Native Cranelift C-ABI static library, required only by the reference.",
        ),
        "exe_builder": attr.label(
            allow_single_file = [".wasm"],
            mandatory = True,
            doc = "//:exe_builder, the executable builder component, or with `runner` " +
                  "//:exe_builder_threaded, its threaded core module.",
        ),
        "runner": attr.label(
            executable = True,
            cfg = "exec",
            doc = "crates/vesper-stage2-runner, which runs a threaded exe builder " +
                  "(reference builds only).",
        ),
        "_port_tool": attr.label(
            default = "//crates/vesper-port-harness:bin/vesper-port-build",
            executable = True,
            cfg = "exec",
        ),
        "_wasmtime": attr.label(
            default = "@wasmtime//:wasmtime",
            executable = True,
            cfg = "exec",
        ),
        "_allowlist_function_transition": attr.label(
            default = "@bazel_tools//tools/allowlists/function_transition_allowlist",
        ),
    },
)
