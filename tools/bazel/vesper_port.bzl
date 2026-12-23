"""Loom packages and `vesper build --lib` objects in Bazel.

`vesper_package` declares a Loom package: its `Loom.toml`, its `src/**/*.ves`
and the packages it names as path dependencies. `vesper_port_object` runs the
Stage 2-built `vesper` (`//:vesper_shipped_compiler`, in the target
configuration, so the build reuses the CLI every test already builds) as
`vesper build --lib` on a package or on one `.ves` file, and produces one C-ABI
object plus, in the `rust_binding` output group, the Rust binding the compiler
generates for it.

Under `--config=stage2-ports` (the `//tools/bazel:stage2_ports` label flag),
every object comes from the Stage 2 port builder
(`//:vesper-port-builder.cwasm`, run by the pinned wasmtime CLI) through the
`--port-object` mode of `//:stage2_driver`, which runs
`//:vesper_shipped_compiler` where the builder declines. The builder itself is
built with the flag off.

Port objects must never be dependencies of `//crates/vesper-codegen-verified`;
`aspect ci check-port-object-closure` checks that with a query.
"""

load("//tools/loom:inputs.bzl", "LOOM_SOURCE_DIRS")

# The object targets the configured platform, never the build machine's
# CPU features (remote executors may have more than the test machine).
VESPER_TARGET = select({
    "//tools/bazel:vesper_linux_x86_64": "x86_64-unknown-linux-gnu",
    "//tools/bazel:vesper_linux_aarch64": "aarch64-unknown-linux-gnu",
    "//tools/bazel:vesper_macos_x86_64": "x86_64-apple-darwin",
    "//tools/bazel:vesper_macos_aarch64": "aarch64-apple-darwin",
    "//tools/bazel:vesper_windows_x86_64": "x86_64-pc-windows-msvc",
    "//conditions:default": "",
})

VesperPackageInfo = provider(
    doc = "A Loom package and its path-dependency closure.",
    fields = {
        "manifest": "The package's Loom.toml.",
        "srcs": "The package's own files (manifest and sources).",
        "files": "depset of every file of the package and its dependencies.",
    },
)

def _vesper_package_impl(ctx):
    own = [ctx.file.manifest] + ctx.files.srcs + ctx.files.data + ctx.files.vsys + ctx.files.objects
    prefixes = [
        ctx.file.manifest.dirname + "/" + directory + "/"
        for directory in LOOM_SOURCE_DIRS
    ]
    for f in ctx.files.srcs:
        if not any([f.path.startswith(p) for p in prefixes]):
            fail("%s is outside the package source directories" % f.path)
    for f in ctx.files.vsys + ctx.files.objects + ctx.files.data:
        if not f.path.startswith(ctx.file.manifest.dirname + "/"):
            fail("%s is not under %s" % (f.path, ctx.file.manifest.dirname))
    files = depset(own, transitive = [d[VesperPackageInfo].files for d in ctx.attr.deps])
    return [
        VesperPackageInfo(manifest = ctx.file.manifest, srcs = own, files = files),
        DefaultInfo(files = files),
    ]

vesper_package = rule(
    implementation = _vesper_package_impl,
    doc = "A Loom package: `Loom.toml`, `src/**/*.ves`, and its path dependencies.",
    attrs = {
        "deps": attr.label_list(
            providers = [VesperPackageInfo],
            doc = "The `vesper_package` of every path dependency in the manifest.",
        ),
        "manifest": attr.label(allow_single_file = ["Loom.toml"], mandatory = True),
        "srcs": attr.label_list(allow_files = [".ves"], doc = "Every file under src/ (use a glob)."),
        "data": attr.label_list(allow_files = True, doc = "Package-relative files read by include_str."),
        "vsys": attr.label_list(
            allow_files = [".vsys"],
            doc = "The `.vsys` libraries the manifest's `[package] vsys` field names.",
        ),
        "objects": attr.label_list(
            allow_files = True,
            doc = "The files the manifest's `[package] objects` field names, with the headers and sources they include (under the package).",
        ),
    },
)

Stage2PortToolsInfo = provider(
    doc = "Tools used to build a port: a Stage 2 port builder, or only the shipped compiler.",
    fields = {
        "builder": "The Wasm or precompiled port builder (a File), or None.",
        "compiler": "The shipped compiler (FilesToRunProvider).",
        "tool": "`vesper-stage2-driver` (FilesToRunProvider), or None.",
        "wasmtime": "The pinned wasmtime CLI (FilesToRunProvider), or None.",
    },
)

_STAGE2_PORTS = "//tools/bazel:stage2_ports"
_NO_STAGE2_PORTS = "//tools/bazel:no_stage2_ports"

def _without_stage2_ports_impl(_settings, _attr):
    return {_STAGE2_PORTS: _NO_STAGE2_PORTS}

# The builder's own closure is built with the flag off, so the graph has
# no cycle even if a port object ends up in it.
_without_stage2_ports = transition(
    implementation = _without_stage2_ports_impl,
    inputs = [],
    outputs = [_STAGE2_PORTS],
)

def _stage2_port_tools_impl(ctx):
    compiler = ctx.attr.compiler[DefaultInfo].files_to_run if ctx.attr.compiler else None

    # A transitioned attribute is a list, empty when the label is unset.
    if not ctx.attr.builder and compiler:
        return [Stage2PortToolsInfo(builder = None, compiler = compiler, tool = None, wasmtime = None)]
    if len(ctx.files.builder) != 1 or ctx.files.builder[0].extension not in ["wasm", "cwasm"]:
        fail("expected one .wasm or .cwasm Stage 2 builder")
    return [Stage2PortToolsInfo(
        builder = ctx.files.builder[0],
        compiler = compiler,
        tool = ctx.attr.tool[DefaultInfo].files_to_run,
        wasmtime = ctx.attr.wasmtime[DefaultInfo].files_to_run,
    )]

stage2_port_tools = rule(
    implementation = _stage2_port_tools_impl,
    doc = """The Stage 2 port builder for vesper_port_object (#2666), or none.

`//tools/bazel:stage2_ports` (a label_flag, set by `--config=stage2-ports`)
names one of these. Its default names one without a builder, so a query of
a port object's dependencies never reaches the builder.""",
    attrs = {
        "builder": attr.label(
            allow_files = True,
            cfg = _without_stage2_ports,
            doc = "`//:vesper-port-builder.cwasm` or the raw Wasm component.",
        ),
        "compiler": attr.label(
            executable = True,
            cfg = "target",
            doc = "The shipped compiler, run where the builder declines.",
        ),
        "tool": attr.label(
            executable = True,
            cfg = "exec",
            doc = "`vesper-stage2-driver`: the builder, then the shipped compiler where it declines.",
        ),
        "wasmtime": attr.label(
            executable = True,
            cfg = "exec",
            doc = "The pinned wasmtime CLI that runs the builder.",
        ),
    },
)

def _package_dir(manifest):
    return manifest.dirname

def _vesper_port_object_impl(ctx):
    if (ctx.attr.src == None) == (ctx.attr.package == None):
        fail("set exactly one of src and package")
    if ctx.attr.package != None:
        info = ctx.attr.package[VesperPackageInfo]
        inputs = info.files.to_list()
        input_path = _package_dir(info.manifest)
        sources = [(f.path, f.short_path) for f in inputs]
    else:
        inputs = [ctx.file.src]
        input_path = ctx.file.src.path
        sources = []
    out = ctx.actions.declare_file(ctx.label.name + (".obj" if "windows" in ctx.attr.target else ".o"))
    interface = ctx.actions.declare_file(ctx.label.name + ".json")
    binding = ctx.actions.declare_file(ctx.label.name + "_binding.rs")
    stage2 = ctx.attr._stage2_ports[Stage2PortToolsInfo]
    if stage2.builder:
        builder = stage2.builder
        wasmtime = stage2.wasmtime.executable
        args = ctx.actions.args()
        args.add("--port-object")
        args.add("--precompiled-builder" if builder.extension == "cwasm" else "--builder", builder)
        args.add("--wasmtime", wasmtime)
        tools = [stage2.wasmtime]
        args.add("--vesper", stage2.compiler.executable)
        tools.append(stage2.compiler)
        args.add("--library", ctx.attr.library)
        args.add("--target", ctx.attr.target)
        args.add("--input", input_path)
        if sources:
            # The driver copies the package closure as regular files: a WASI
            # preopen refuses the sandbox's symlinks. `--input` stays what
            # the shipped compiler reads where the builder declines.
            manifest = ctx.actions.declare_file(ctx.label.name + ".sources")
            ctx.actions.write(
                manifest,
                "".join(["%s\t%s\n" % (path, short) for path, short in sources]),
            )
            args.add("--sources", manifest)
            args.add("--package", _package_dir(info.manifest))
            inputs = inputs + [manifest]
        args.add("--object", out)
        args.add("--interface", interface)
        args.add("--binding", binding)
        if ctx.attr.rust_types:
            args.add("--rust-types", ctx.attr.rust_types)
        ctx.actions.run(
            executable = stage2.tool,
            arguments = [args],
            inputs = inputs + [builder],
            tools = tools,
            outputs = [out, interface, binding],
            mnemonic = "VesperLibStage2",
            progress_message = "Compiling Vesper library %s with the Stage 2 port builder" % ctx.attr.library,
        )
    else:
        args = ctx.actions.args()
        args.add_all(["build", "--lib", "--lib-name", ctx.attr.library])
        if ctx.attr.target:
            args.add("--target", ctx.attr.target)
        args.add(input_path)
        args.add("-o", out)
        args.add("--interface", interface)
        args.add("--rust-binding", binding)
        if ctx.attr.rust_types:
            args.add("--rust-types", ctx.attr.rust_types)
        ctx.actions.run(
            executable = stage2.compiler,
            arguments = [args],
            inputs = inputs,
            outputs = [out, interface, binding],
            mnemonic = "VesperLib",
            progress_message = "Compiling Vesper library %s" % ctx.attr.library,
        )
    return [
        DefaultInfo(files = depset([out]), runfiles = ctx.runfiles([interface])),
        OutputGroupInfo(rust_binding = depset([binding]), interface = depset([interface])),
    ]

vesper_port_object = rule(
    implementation = _vesper_port_object_impl,
    doc = "One `vesper build --lib` object (symbols `vesper_<library>_<fn>`) from a package or a file.",
    attrs = {
        "library": attr.string(mandatory = True, doc = "Symbol prefix (`vesper_<library>_<fn>`)."),
        "package": attr.label(providers = [VesperPackageInfo], doc = "A `vesper_package`."),
        "rust_types": attr.string(doc = "`--rust-types` for the generated binding (for example `crate`)."),
        "src": attr.label(allow_single_file = [".ves"], doc = "One `.ves` file (instead of `package`)."),
        "target": attr.string(doc = "Target triple; use VESPER_TARGET."),
        "_stage2_ports": attr.label(
            default = _STAGE2_PORTS,
            providers = [Stage2PortToolsInfo],
        ),
    },
)
