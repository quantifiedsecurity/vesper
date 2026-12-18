"""`stage2_port_builder`: the Stage 2-built port builder (#2666).

Builds the port builder, executable builder or CLI with a shared Stage 2
compiler. The Vesper provider (@vesper/cranelift-native) is built into each
component, so no host component is composed in.

1. The committed seed (bootstrap/stage2-seed, #2671) builds today's
   @vesper/stage2 (stage A).
2. Stage A builds @vesper/stage2 again (stage B). Stage A's own code comes
   from the seed's backend; stage B's comes from today's, which frees the
   heap when a function returns a scalar, so stage B builds the port
   builder in about 2.2 GiB where stage A needs about 3.6 GiB.
3. Wasmtime precompiles Stage B once. The resulting compiler builds
   @vesper/port-builder into a component.
4. Wasmtime precompiles the port builder for the per-port actions.

The native port tool copies the declared package inputs inside each action's
sandbox for the WASI preopen. Wasmtime cannot follow Bazel's per-file sandbox
symlinks out of that preopen. The harness and vesper_port.bzl run the result
(`--config=stage2-ports`).

With `threads` set the rule builds a threaded core module instead (#6984): Stage 2
writes the module with a shared memory import and the worker pool
(`VESPER_STAGE2_THREADS`), and crates/vesper-stage2-runner runs it.
"""

load("//tools/bazel:vesper_port.bzl", "VesperPackageInfo")

# Stage 2 expands include_str for the native fuzz driver and for
# package-relative assets declared under data/.
_READ = [".ves", ".toml", ".vsys"]

WasmtimeTargetInfo = provider(
    doc = "The target triple of the platform a pinned wasmtime runs on.",
    fields = {"triple": "The Rust-style triple `wasmtime compile --target` takes."},
)

def _wasmtime_host_target_impl(ctx):
    return [WasmtimeTargetInfo(triple = ctx.attr.triple)]

wasmtime_host_target = rule(
    implementation = _wasmtime_host_target_impl,
    doc = "The triple of the platform this target is analyzed for. Depend on it with " +
          "`cfg = \"exec\"` to get the triple of the platform an action runs on, " +
          "where `triple` is a `select` over the platform constraints.",
    attrs = {"triple": attr.string(mandatory = True)},
)

# The Wasmtime memory reservation a precompiled Stage 2 builder is compiled
# with (16 GiB): it must equal the one the harness runs the builder with,
# crates/vesper-port-harness/src/stage2.rs `MEMORY_RESERVATION_BYTES`, or
# Wasmtime refuses to load the precompiled component.
STAGE2_MEMORY_RESERVATION_BYTES = 16 * 1024 * 1024 * 1024

# Peak resident memory of one Stage 2 wasmtime run, measured 2026-11-30 on
# main (a 4 CPU, 15 GB cloud container) and rounded up to 512 MiB. Bazel
# assumes 250 MB per action unless told, so without these the scheduler ran a
# 9.5 GB port builder step next to other actions and the kernel killed it.
# Stage A (the seed building Stage 2): 3.9 GB.
STAGE2_STAGE_A_MEMORY_MB = 4608

# Stage B (Stage A building Stage 2): 5.6 GB.
STAGE2_STAGE_B_MEMORY_MB = 6144

# Stage B building a program with a 4 GiB heap (the CLI).
STAGE2_NARROW_PROGRAM_MEMORY_MB = 6144

# Stage B building a program with a 6 GiB or 64-bit heap (the port builder,
# 11.8 GB on main at 6ea1d7d, 12.1 GB at its worst; the exe builder, 9.7 GB).
# The first trait-checking pass keeps all of its per-function scratch, which
# is where the peak comes from (#4363). This is above `--config=cloud`'s
# 11264 MiB budget on purpose: Bazel then runs the step alone. At 10240 it ran
# beside other actions and the Bazel server (1.5 GB), and the kernel killed it.
STAGE2_WIDE_PROGRAM_MEMORY_MB = 12288

# The wasmtime run is single-threaded.
STAGE2_RUN_CPUS = 1

# The port tool judges every build as a Vesper-backend (SH7) build: it needs
# an inspectable builder and has no per-function fallback (#6826).
STAGE2_ENV = {"VESPER_STAGE2_BACKEND": "sh7"}

# A heap above this many pages (4 GiB) is wider than the default.
STAGE2_DEFAULT_HEAP_PAGES = 65536

def _stage_a_resources(_os_name, _input_count):
    return {"memory": STAGE2_STAGE_A_MEMORY_MB, "cpu": STAGE2_RUN_CPUS}

def _stage_b_resources(_os_name, _input_count):
    return {"memory": STAGE2_STAGE_B_MEMORY_MB, "cpu": STAGE2_RUN_CPUS}

def _narrow_program_resources(_os_name, _input_count):
    return {"memory": STAGE2_NARROW_PROGRAM_MEMORY_MB, "cpu": STAGE2_RUN_CPUS}

def _wide_program_resources(_os_name, _input_count):
    return {"memory": STAGE2_WIDE_PROGRAM_MEMORY_MB, "cpu": STAGE2_RUN_CPUS}

Stage2CompilerInfo = provider(fields = {
    "precompiled": "The Stage 2 compiler precompiled for the execution platform.",
})

def _stage2_run(ctx, compiler, package, output, mnemonic, message, precompiled = False, heap_pages = 0, resource_set = None, threads = 0):
    files = [
        f
        for f in package.files.to_list()
        if "/data/" in f.short_path or any([f.short_path.endswith(e) for e in _READ])
    ]
    manifest = ctx.actions.declare_file(output.basename + ".sources")
    ctx.actions.write(
        manifest,
        "".join(["%s\t%s\n" % (f.path, f.short_path) for f in files]),
    )
    args = ctx.actions.args()
    args.add("--stage2-build-precompiled" if precompiled else "--stage2-build")
    args.add(ctx.executable._wasmtime)
    args.add(compiler)
    args.add(_package_path(package))
    args.add(output)
    args.add(manifest)
    if heap_pages:
        args.add(str(heap_pages))
    if threads:
        # The port tool reads it after the heap pages, which it leaves out of
        # a build with the default heap.
        args.add("--threads=%d" % threads)
    ctx.actions.run(
        executable = ctx.executable._port_tool,
        tools = [ctx.executable._wasmtime],
        arguments = [args],
        inputs = files + [compiler, manifest],
        outputs = [output],
        env = STAGE2_ENV,
        mnemonic = mnemonic,
        progress_message = message,
        resource_set = resource_set,
    )

# Wasmtime precompiles a builder for the platform the action runs on. An
# explicit target keeps Wasmtime from enabling CPU features of the current
# worker, so Bazel can reuse the result on other workers of this execution
# platform. The memory reservation is the one the harness runs the builder
# with (`STAGE2_MEMORY_RESERVATION_BYTES`).
def _stage2_precompile(ctx, component, output):
    args = ctx.actions.args()
    args.add_all(["compile", "-C", "cache=n"])
    args.add("--target", ctx.attr._host_target[WasmtimeTargetInfo].triple)
    args.add("-O", "memory-reservation=%d" % STAGE2_MEMORY_RESERVATION_BYTES)
    args.add("-o", output)
    args.add(component)
    ctx.actions.run(
        executable = ctx.executable._wasmtime,
        arguments = [args],
        inputs = [component],
        outputs = [output],
        mnemonic = "WasmtimePrecompile",
        progress_message = "Precompiling %s with Wasmtime" % component.basename,
    )

def _package_path(package):
    return package.manifest.short_path.rsplit("/", 1)[0]

def _stage2_bootstrap_impl(ctx):
    package = ctx.attr.package[VesperPackageInfo]
    stage_a = ctx.actions.declare_file(ctx.label.name + "_stage2.wasm")
    stage_b = ctx.actions.declare_file(ctx.label.name + "_stage2b.wasm")
    precompiled = ctx.actions.declare_file(ctx.label.name + "_stage2b.cwasm")
    heap_pages = ctx.attr.heap_pages
    _stage2_run(ctx, ctx.file.seed, package, stage_a, "Stage2Self", "Building Stage 2 with the seed", heap_pages = heap_pages, resource_set = _stage_a_resources)
    _stage2_run(ctx, stage_a, package, stage_b, "Stage2SelfB", "Building Stage 2 with itself", heap_pages = heap_pages, resource_set = _stage_b_resources)
    _stage2_precompile(ctx, stage_b, precompiled)
    return [
        DefaultInfo(files = depset([stage_b])),
        Stage2CompilerInfo(precompiled = precompiled),
    ]

stage2_bootstrap = rule(
    implementation = _stage2_bootstrap_impl,
    doc = "Rebuild Stage 2 with the committed seed, then build it again with that compiler.",
    attrs = {
        "heap_pages": attr.int(
            doc = "Wasm pages for the compiler's own heap (VESPER_STAGE2_HEAP_PAGES); " +
                  "above 65536 a 64-bit heap, for programs whose build outgrows 4 GiB.",
        ),
        "package": attr.label(providers = [VesperPackageInfo], mandatory = True),
        "seed": attr.label(allow_single_file = [".wasm"], mandatory = True),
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
        "_host_target": attr.label(
            default = "//tools/bazel:wasmtime_host_target",
            cfg = "exec",
            providers = [WasmtimeTargetInfo],
        ),
    },
)

def _stage2_threaded_builder(ctx):
    # A threaded builder imports its shared memory from the native runner.
    # It needs no component composition.
    package = ctx.attr.package[VesperPackageInfo]
    path = _package_path(package)
    _stage2_run(
        ctx,
        ctx.attr.compiler[Stage2CompilerInfo].precompiled,
        package,
        ctx.outputs.out,
        "Stage2ThreadedBuilder",
        "Building %s with Stage 2, threaded (%d workers)" % (path, ctx.attr.threads),
        precompiled = True,
        heap_pages = ctx.attr.heap_pages,
        resource_set = _narrow_program_resources,
        threads = ctx.attr.threads,
    )
    return [DefaultInfo(files = depset([ctx.outputs.out]))]

def _stage2_port_builder_impl(ctx):
    package = ctx.attr.package[VesperPackageInfo]
    if ctx.attr.threads:
        return _stage2_threaded_builder(ctx)
    # The builders are already complete raw components. The CLI still needs
    # the receipt checker.
    raw = not ctx.file.receipt_checker
    core = ctx.outputs.out if raw else ctx.actions.declare_file(ctx.label.name + "_core.wasm")
    path = _package_path(package)
    compiler = ctx.attr.compiler[Stage2CompilerInfo].precompiled
    _stage2_run(
        ctx,
        compiler,
        package,
        core,
        "Stage2PortBuilder",
        "Building %s with Stage 2" % path,
        precompiled = True,
        heap_pages = ctx.attr.heap_pages,
        resource_set = _wide_program_resources if ctx.attr.heap_pages > STAGE2_DEFAULT_HEAP_PAGES else _narrow_program_resources,
    )
    out = ctx.outputs.out
    if not raw:
        _compose(ctx, core, path, out)
    if ctx.outputs.precompiled:
        _stage2_precompile(ctx, out, ctx.outputs.precompiled)
    return [DefaultInfo(files = depset([out]))]

def _compose(ctx, core, path, out):
    plug = ctx.actions.args()
    plug.add("plug", core)
    plugins = []
    if ctx.file.receipt_checker:
        plug.add("--plug", ctx.file.receipt_checker)
        plugins.append(ctx.file.receipt_checker)
    if ctx.file.foreign_stub:
        plug.add("--plug", ctx.file.foreign_stub)
        plugins.append(ctx.file.foreign_stub)
    plug.add("-o", out)
    ctx.actions.run(
        executable = ctx.executable._wac,
        arguments = [plug],
        inputs = [core] + plugins,
        outputs = [out],
        mnemonic = "WacPlug",
        progress_message = "Composing %s with its host components" % path,
    )

stage2_port_builder = rule(
    implementation = _stage2_port_builder_impl,
    doc = "Build the selected builder or CLI with Stage 2 and compose its required imports.",
    attrs = {
        "compiler": attr.label(providers = [Stage2CompilerInfo], mandatory = True),
        "receipt_checker": attr.label(allow_single_file = [".wasm"], doc = "Checked receipt kernel for the standalone CLI."),
        "foreign_stub": attr.label(
            allow_single_file = [".wasm"],
            doc = "A vesper:run/foreign provider composed into the CLI so stock hosts can run it (#8174). " +
                  "Leave it out for a CLI that vesper-wasi-host runs, which can call native libraries.",
        ),
        "package": attr.label(providers = [VesperPackageInfo], mandatory = True),
        "heap_pages": attr.int(
            default = 0,
            doc = "Wasm pages for the built component's heap (VESPER_STAGE2_HEAP_PAGES); " +
                  "more than 65536 gives it a 64-bit heap (#3008). 0 keeps Stage 2's default.",
        ),
        "threads": attr.int(
            default = 0,
            doc = "Worker threads beside the main one: builds a threaded core module " +
                  "(VESPER_STAGE2_THREADS) for crates/vesper-stage2-runner instead of a " +
                  "component, so `out` is that " +
                  "module and `precompiled` is unused. A heap above 65536 pages is a shared 64-bit one, with a " +
                  "32-bit window per thread for the canonical ABI (#6991). 0 builds the component.",
        ),
        "out": attr.output(mandatory = True, doc = "The runnable builder or CLI."),
        "precompiled": attr.output(doc = "The component precompiled for the execution platform."),
        "_wac": attr.label(
            default = "@wac//:wac",
            executable = True,
            cfg = "exec",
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
        "_host_target": attr.label(
            default = "//tools/bazel:wasmtime_host_target",
            cfg = "exec",
            providers = [WasmtimeTargetInfo],
        ),
    },
)
