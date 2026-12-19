"""Bazel side of the Vesper port harness (port wave P0 lane 6, #878; packages
and the seed-copy rule from port wave P1 lane 2, #899).

`vesper_package` declares a Loom package: its `Loom.toml`, its `src/**/*.ves`
and the packages it names as path dependencies. `vesper_port_object` runs the
Stage 2-built `vesper` (`//:vesper_shipped_compiler`, in the target
configuration, so the build reuses the CLI every test already builds) as
`vesper build --lib` on a package or on one `.ves` file, and produces one C-ABI object plus, in the
`rust_binding` output group, the Rust binding the compiler generates for it.

Two ways to link the object:
- A crate whose build.rs calls `vesper_port_harness::Port::build` (a
  port-backed package, see crates/vesper-beacon/BUILD.bazel) passes the object
  and binding to its build script with `build_script_data` and
  `build_script_env = {"VESPER_PORT_OBJECT": "$(execpath ...)"}`; the
  harness archives and links it and checks the committed binding.
- A test links it directly with `-Clink-arg=$(location ...)`, as
  crates/vesper-port-pilot/BUILD.bazel does.

The object, interface and binding of each library in `STAGE2_OBJECTS`
(crates/vesper-port-harness/stage2_objects.bzl: the ports whose Stage 2
object is byte-identical with the Rust compiler's) come from the Stage 2
port builder (`//:vesper-port-builder.cwasm`, run by the pinned wasmtime CLI)
on x86_64 Linux, through the `--port-object` mode of `//:stage2_driver` (a
Vesper program, #7783), which runs `//:vesper_shipped_compiler` instead if the
builder declines (Rust retirement R1, #2834). A port with `edits` (a
deliberately divergent object) stays with `//:vesper_shipped_compiler`.
Under `--config=stage2-ports` (the `//tools/bazel:stage2_ports` label flag),
every port tries the builder first the same way (#2666). The builder itself
is built with the flag off.

Port objects must never be dependencies of `//:vesper` or of
`//crates/vesper-codegen-verified`; crates/vesper-port-harness/BUILD.bazel
checks that with a query. See docs/maintenance/porting-a-crate.md.
"""

load("//crates/vesper-port-harness:stage2_objects.bzl", "STAGE2_OBJECTS")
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

# The builder on the platform the differential checks STAGE2_OBJECTS on
# (x86_64 Linux), and `_STAGE2_PORTS` elsewhere.
_STAGE2_OBJECT_TOOLS = "//tools/bazel:stage2_object_tools"

def _stage2_tools(library, edits):
    """The Stage 2 tools a port object uses: the builder by default for a
    library in STAGE2_OBJECTS built from unedited source, else the flag."""
    if library in STAGE2_OBJECTS and not edits:
        return Label(_STAGE2_OBJECT_TOOLS)
    return Label(_STAGE2_PORTS)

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

# A `heavy` library's compile peaks near 11.2 GB resident (hybrid_driver, 12
# minutes on one core), more than a BuildBuddy executor gives an action: the
# remote runs were killed after 12 to 40 minutes, after up to 12 minutes in the
# executor queue, in four checks at once. It runs in the check's own VM
# instead (28 GB), and Bazel reserves this much of the VM's local budget for it
# so the tests beside it keep their share. 14 GiB, not 12: with 12 GiB the
# 18 GiB budget left room for one 6 GiB self-host test beside the compile, and
# that pair (the compile at 11 to 12.7 GiB resident, the test over its tag) was
# Killed in "Self-host differentials" on main (bf869380) and on #6413 and #6417
# (2026-12-07, #6424). Now the budget holds the compile and nothing tagged 6 GiB.
HEAVY_COMPILE_MEMORY_MIB = 14336
HEAVY_COMPILE_CPUS = 1
NO_REMOTE_EXEC = "no-remote-exec"

def _heavy_compile_resources(_os_name, _inputs_size):
    return {"cpu": HEAVY_COMPILE_CPUS, "memory": HEAVY_COMPILE_MEMORY_MIB}

def _vesper_port_object_impl(ctx):
    if (ctx.attr.src == None) == (ctx.attr.package == None):
        fail("set exactly one of src and package")
    if ctx.attr.package != None:
        info = ctx.attr.package[VesperPackageInfo]
        inputs = info.files.to_list()
        if ctx.attr.edits:
            # A deliberately divergent port: the whole closure copied with its
            # relative layout (path dependencies are relative paths), and
            # the replacements applied to `edit_src`.
            edited = ([ctx.file.edit_src] if ctx.file.edit_src != None else []) + ctx.files.edit_srcs
            if not edited or [f for f in edited if f not in inputs]:
                fail("edits on a package need edit_src or edit_srcs, files of the package or its dependencies")
            root = ctx.label.name + "_tree/"
            copies = []
            sources = []
            for f in inputs:
                copy = ctx.actions.declare_file(root + f.short_path)
                ctx.actions.expand_template(
                    template = f,
                    output = copy,
                    substitutions = ctx.attr.edits if f in edited else {},
                )
                copies.append(copy)

                # The driver stages each copy at the short path of the file it replaces.
                sources.append((copy.path, f.short_path))
            input_path = ctx.label.package + "/" + root + _package_dir(info.manifest)
            input_path = ctx.bin_dir.path + "/" + input_path
            inputs = copies
        else:
            input_path = _package_dir(info.manifest)
            sources = [(f.path, f.short_path) for f in inputs]
    else:
        src = ctx.file.src
        if ctx.attr.edits:
            edited = ctx.actions.declare_file(ctx.label.name + ".ves")
            ctx.actions.expand_template(
                template = src,
                output = edited,
                substitutions = ctx.attr.edits,
            )
            src = edited
        inputs = [src]
        input_path = src.path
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
        if ctx.attr.library in STAGE2_OBJECTS:
            # A listed port the builder cannot build is reported, not left
            # to the shipped compiler unnoticed (#6549).
            args.add("--listed")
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
            execution_requirements = {NO_REMOTE_EXEC: "1"} if ctx.attr.heavy else {},
            resource_set = _heavy_compile_resources if ctx.attr.heavy else None,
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
        "edit_src": attr.label(
            allow_single_file = [".ves"],
            doc = "With `package` and `edits`: the file of the package closure the edits apply to.",
        ),
        "edit_srcs": attr.label_list(
            allow_files = [".ves"],
            doc = "With `package` and `edits`: the files of the package closure the edits apply to, when they span more than one (as the Cargo harness applies them across the package).",
        ),
        "edits": attr.string_dict(doc = "Exact text replacements applied to the source first."),
        "heavy": attr.bool(
            doc = "The Rust compile needs more memory than a remote executor has: run it locally with a memory reservation (HEAVY_COMPILE_MEMORY_MIB).",
        ),
        "library": attr.string(mandatory = True, doc = "Symbol prefix (`vesper_<library>_<fn>`)."),
        "package": attr.label(providers = [VesperPackageInfo], doc = "A `vesper_package`."),
        "rust_types": attr.string(doc = "`--rust-types` for the generated binding (for example `crate`)."),
        "src": attr.label(allow_single_file = [".ves"], doc = "One `.ves` file (instead of `package`)."),
        "target": attr.string(doc = "Target triple; use VESPER_TARGET."),
        "_stage2_ports": attr.label(
            default = _stage2_tools,
            providers = [Stage2PortToolsInfo],
        ),
    },
)

def _exec_object_impl(ctx):
    src = ctx.attr.src
    return [
        DefaultInfo(
            files = src[DefaultInfo].files,
            runfiles = src[DefaultInfo].default_runfiles,
        ),
        src[OutputGroupInfo],
    ]

# Builds `src` once, in an exec configuration, and forwards its files. A Cargo
# build script's data is built in the exec configuration while the crate's
# binary and tests build it in the target one, so a `heavy` object used as
# build-script data compiled twice: on 2026-12-05 `hybrid_driver` ran its
# 1000 s, 12 GiB compile two times in a row in "Test all targets", with the
# local memory budget (18 GiB) allowing only one at a time. Reached through this
# rule both configurations share the one exec-configuration action (#5901).
vesper_exec_object = rule(
    implementation = _exec_object_impl,
    doc = "The files and output groups of `src`, built once in the exec configuration.",
    attrs = {
        "src": attr.label(
            cfg = "exec",
            mandatory = True,
            providers = [OutputGroupInfo],
            doc = "A `vesper_port_object`.",
        ),
    },
)
