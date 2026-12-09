"""`vesper_tool`: a `vesper-<tool>` executable written in Vesper (#6647).

Runs the shipped compiler's `vesper build` on the tool's package (an
executable package under packages/vesper-tool-<name>), which links a native
executable with the host C compiler driver. It is the build of the `vesper
build` the tests of crates/vesper-tools/tests/vesper_tools.rs run, as an
action: the file it writes replaces the Rust `vesper-<tool>` in `_TOOLS`
(//:BUILD.bazel) where the package is ported.

The shipped compiler is `//:vesper_shipped_compiler`, the copy of the hybrid
or of the Stage 2 `vesper` that `//:vesper_shipped` is, without the tools it
carries, so a tool never depends on itself.
"""

load("//tools/bazel:vesper_port.bzl", "VesperPackageInfo")

# The directory every tool's output sits in: beside `//:vesper_shipped`'s
# compiler (`shipped/vesper`, BUILD.bazel), where `vesper <tool>` looks first
# (src/tool_commands.rs `locate`, packages/vesper-cli-commands/src/tool.ves),
# in the output tree and in runfiles alike. The test launcher also puts it on
# PATH, as the directory of each path binary.
VESPER_TOOLS_DIR = "shipped"

# The suffix of an executable file name on Windows.
WINDOWS_EXE_SUFFIX = ".exe"

def _vesper_tool_impl(ctx):
    package = ctx.attr.package[VesperPackageInfo]
    # `vesper <tool>` looks for `vesper-<tool>.exe` on Windows
    # (packages/vesper-cli-commands/src/tool.ves `binary_name`).
    windows = ctx.target_platform_has_constraint(ctx.attr._windows[platform_common.ConstraintValueInfo])
    name = ctx.attr.tool + (WINDOWS_EXE_SUFFIX if windows else "")
    out = ctx.actions.declare_file("%s/%s" % (VESPER_TOOLS_DIR, name))
    ctx.actions.run(
        executable = ctx.file.compiler,
        arguments = ["build", package.manifest.dirname, "-o", out.path],
        inputs = package.files,
        outputs = [out],
        mnemonic = "VesperTool",
        progress_message = "Building %s with the shipped compiler" % ctx.attr.tool,
        use_default_shell_env = True,
    )
    return [DefaultInfo(files = depset([out]), executable = out)]

vesper_tool = rule(
    implementation = _vesper_tool_impl,
    doc = "A `vesper-<tool>` executable built from its Vesper package.",
    executable = True,
    attrs = {
        "compiler": attr.label(
            allow_single_file = True,
            mandatory = True,
            doc = "The shipped `vesper` (//:vesper_shipped_compiler).",
        ),
        "package": attr.label(
            providers = [VesperPackageInfo],
            mandatory = True,
            doc = "The tool's package, //packages/vesper-tool-<name>:package.",
        ),
        "tool": attr.string(mandatory = True, doc = "The executable's name, `vesper-<name>` (`.exe` is added on Windows)."),
        "_windows": attr.label(default = "@platforms//os:windows"),
    },
)
