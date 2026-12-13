"""Source selection for the Stage 2 bootstrap, builders and shipped CLI."""

load(":vesper_port.bzl", "VesperPackageInfo")

_TREE = "tree"
_MANIFEST = "/Loom.toml"
_REFERENCE = "//tools/bazel:reference_compiler"
_SOURCES = "//tools/bazel:sh7_sources"
_ASPECT = "aspect"
_ROOT = Label("//:Cargo.toml")
SH7_ENV = {"VESPER_STAGE2_BACKEND": "sh7"}

def _sh7_sources_impl(ctx):
    root = ctx.path(_ROOT).dirname
    # The provider and the remaining loaned-hook clients still share source
    # files. Use the exact transformation exercised by the qualification
    # task, including overrides, data files and platform-specific C inputs.
    for directory in ["packages", "crates", ".aspect"]:
        ctx.watch_tree(root.get_child(directory))
    aspect = ctx.which(_ASPECT)
    if not aspect:
        fail("The SH7 compiler build requires Aspect on PATH")
    result = ctx.execute(
        [aspect, "bootstrap", "sh7-bazel", "--", ctx.path(_TREE)],
        working_directory = str(root),
    )
    if result.return_code:
        fail("SH7 source staging failed:\n" + result.stdout + result.stderr)
    groups = json.decode(ctx.read(_TREE + "/inputs.json"))
    ctx.file("BUILD.bazel", """load("@//tools/bazel:stage2_sources.bzl", "sh7_input_groups")

sh7_input_groups(%s)
""" % repr(groups))

sh7_sources = repository_rule(
    implementation = _sh7_sources_impl,
    local = True,
)

def _native_provider_impl(_settings, attr):
    # Select the source tree before resolving the CLI and its executable
    # builder. The seed rebuild inherits the same setting. Leave the port
    # tool selection, including precompiled library builders, alone.
    return {_SOURCES: "//tools/bazel:no_sh7_sources" if attr.reference else "@vesper_sh7//:sources"}

native_provider = transition(
    implementation = _native_provider_impl,
    inputs = [],
    outputs = [_SOURCES],
)

def reference_only(value):
    """Exclude the reference package, archive or component in SH7 builds."""
    return select({_REFERENCE: value, "//conditions:default": None})

def stage2_source_path(file):
    """Map an external SH7 input to its package-relative WASI preopen path."""
    path = file.short_path
    if not path.startswith("../"):
        return path
    _, _, staged = path.removeprefix("../").partition("/")
    if not staged.startswith(_TREE + "/"):
        fail("Unexpected external Stage 2 input: " + path)
    return staged.removeprefix(_TREE + "/")

Sh7Sources = provider(doc = "The Vesper provider was selected for this package.")

_InputGroups = provider(fields = {"packages": "Declared files by Loom package path."})

def _input_groups_impl(ctx):
    return [_InputGroups(packages = {dep: target.files for target, dep in ctx.attr.groups.items()})]

_input_groups = rule(
    implementation = _input_groups_impl,
    attrs = {"groups": attr.label_keyed_string_dict(mandatory = True)},
)

def sh7_input_groups(packages):
    """Expose the transformed manifest closure of each compiler entry."""
    groups = {}
    for path, files in packages.items():
        name = path.rpartition("/")[-1]
        native.filegroup(name = name, srcs = [_TREE + "/" + f for f in files])
        groups[":" + name] = path
    _input_groups(name = "sources", groups = groups, visibility = ["//visibility:public"])

def _sh7_package_impl(ctx):
    files = ctx.attr.sources[_InputGroups].packages[ctx.attr.path]
    path = ctx.attr.path + _MANIFEST
    manifests = [f for f in files.to_list() if stage2_source_path(f) == path]
    if len(manifests) != 1:
        fail("Expected one staged " + path)
    return [
        VesperPackageInfo(manifest = manifests[0], srcs = files.to_list(), files = files),
        Sh7Sources(),
    ]

_sh7_package = rule(
    implementation = _sh7_package_impl,
    attrs = {
        "path": attr.string(mandatory = True),
        "sources": attr.label(default = _SOURCES),
    },
)

def stage2_package(name):
    """Return the normal Loom package or its Vesper-provider counterpart."""
    path = "packages/" + name
    target = "sh7_" + name
    _sh7_package(
        name = target,
        path = path,
        tags = ["manual"],
        target_compatible_with = select({_REFERENCE: ["@platforms//:incompatible"], "//conditions:default": []}),
    )
    return select({_REFERENCE: "//" + path + ":package", "//conditions:default": ":" + target})
