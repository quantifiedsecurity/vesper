"""`stage2_port_builder`: the Stage 2-built port builder (#2666).

Builds the port builder, executable builder or CLI with a shared Stage 2
compiler, then composes it with the Cranelift component so the pinned
Wasmtime CLI can run it:

1. The committed seed (bootstrap/stage2-seed, #2671) builds today's
   @vesper/stage2 (stage A).
2. Stage A builds @vesper/stage2 again (stage B). Stage A's own code comes
   from the seed's backend; stage B's comes from today's, which frees the
   heap when a function returns a scalar, so stage B builds the port
   builder in about 2.2 GiB where stage A needs about 3.6 GiB.
3. Stage B builds @vesper/port-builder into a component that imports
   `vesper:cranelift/vcl`.
4. `wac plug` links //crates/vesper-cranelift-component:component into it.

The native port tool copies the declared package inputs inside each action's
sandbox for the WASI preopen. Wasmtime cannot follow Bazel's per-file sandbox
symlinks out of that preopen. The harness and vesper_port.bzl run the result
(`--config=stage2-ports`).
"""

load("//tools/bazel:vesper_port.bzl", "VesperPackageInfo")

# These are the only file kinds Stage 2 reads while building a component.
_READ = [".ves", ".toml", ".vsys"]

def _stage2_run(ctx, compiler, package, output, mnemonic, message):
    files = [
        f
        for f in package.files.to_list()
        if any([f.basename.endswith(e) for e in _READ])
    ]
    manifest = ctx.actions.declare_file(output.basename + ".sources")
    ctx.actions.write(
        manifest,
        "".join(["%s\t%s\n" % (f.path, f.short_path) for f in files]),
    )
    args = ctx.actions.args()
    args.add("--stage2-build")
    args.add(ctx.executable._wasmtime)
    args.add(compiler)
    args.add(_package_path(package))
    args.add(output)
    args.add(manifest)
    ctx.actions.run(
        executable = ctx.executable._port_tool,
        tools = [ctx.executable._wasmtime],
        arguments = [args],
        inputs = files + [compiler, manifest],
        outputs = [output],
        mnemonic = mnemonic,
        progress_message = message,
    )

def _package_path(package):
    return package.manifest.short_path.rsplit("/", 1)[0]

def _stage2_bootstrap_impl(ctx):
    package = ctx.attr.package[VesperPackageInfo]
    stage_a = ctx.actions.declare_file(ctx.label.name + "_stage2.wasm")
    stage_b = ctx.actions.declare_file(ctx.label.name + "_stage2b.wasm")
    _stage2_run(ctx, ctx.file.seed, package, stage_a, "Stage2Self", "Building Stage 2 with the seed")
    _stage2_run(ctx, stage_a, package, stage_b, "Stage2SelfB", "Building Stage 2 with itself")
    return [DefaultInfo(files = depset([stage_b]))]

stage2_bootstrap = rule(
    implementation = _stage2_bootstrap_impl,
    doc = "Rebuild Stage 2 with the committed seed, then build it again with that compiler.",
    attrs = {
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
    },
)

def _stage2_port_builder_impl(ctx):
    package = ctx.attr.package[VesperPackageInfo]
    core = ctx.actions.declare_file(ctx.label.name + "_core.wasm")
    path = _package_path(package)
    _stage2_run(ctx, ctx.file.compiler, package, core, "Stage2PortBuilder", "Building %s with Stage 2" % path)
    out = ctx.outputs.out
    plug = ctx.actions.args()
    plug.add("plug", core)
    cranelift = [f for f in ctx.files.cranelift if f.extension == "wasm"]
    if len(cranelift) != 1:
        fail("cranelift must provide one .wasm component")
    plug.add("--plug", cranelift[0])
    plug.add("-o", out)
    ctx.actions.run(
        executable = ctx.executable._wac,
        arguments = [plug],
        inputs = [core, cranelift[0]],
        outputs = [out],
        mnemonic = "WacPlug",
        progress_message = "Composing %s with the Cranelift component" % path,
    )
    return [DefaultInfo(files = depset([out]))]

stage2_port_builder = rule(
    implementation = _stage2_port_builder_impl,
    doc = "packages/vesper-port-builder built by Stage 2 and composed with the Cranelift component.",
    attrs = {
        "compiler": attr.label(allow_single_file = [".wasm"], mandatory = True),
        "package": attr.label(providers = [VesperPackageInfo], mandatory = True),
        "cranelift": attr.label(
            allow_files = True,
            mandatory = True,
            doc = "//crates/vesper-cranelift-component:component.",
        ),
        "out": attr.output(mandatory = True, doc = "The composed component (`//:vesper-port-builder.wasm`)."),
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
    },
)
