"""Bazel side of the hybrid Stage 2 build (self-hosting SH0 lane 1, #1123).

`vesper_hybrid` declares the targets of crates/vesper-hybrid: for each
swapped compiler module, its Loom package, the object `//:bin/vesper` (the
default compiler) builds from it with `vesper build --lib`, and that
object's generated binding; then the crate's Cargo targets
(`vesper_crate`), whose build script links each object and checks the
committed binding (build.rs reads `VESPER_HYBRID_OBJECT_<LIBRARY>` and
`VESPER_HYBRID_BINDING_<LIBRARY>`).

The binary includes the root package's CLI sources (src/main.rs and its
command modules), so they are compile data here (`//:files`). Nothing in
`//:vesper`'s or `//:bin/vesper`'s dependency graph refers to these targets.

Divergent objects (the source edits of build.rs under the `divergent`
feature) are built here too so they keep compiling; the Hybrid compiler
workflow runs the Cargo divergence check.
"""

load("@bazel_skylib//rules:build_test.bzl", "build_test")
load("//tools/bazel:defs.bzl", "vesper_crate")
load("//tools/bazel:vesper_port.bzl", "VESPER_TARGET", "vesper_exec_object", "vesper_port_object")

# Modules whose Rust compile outgrows a remote executor (tools/bazel/
# vesper_port.bzl, HEAVY_COMPILE_MEMORY_MIB).
_HEAVY_LIBRARIES = ["hybrid_driver"]

# Tag of the check that runs the hybrid tests ("Hybrid driver tests"); "Test all
# targets" filters it out of what it builds and runs.
_HYBRID_TESTS_TAG = "hybrid_tests"

def _port_object(name, library, heavy, package, tags = [], **kwargs):
    """One module's object; a heavy one is compiled once, in the exec configuration."""
    compile_name = name + "_exec_build" if heavy else name
    vesper_port_object(
        name = compile_name,
        heavy = heavy,
        library = library,
        package = package,
        tags = ["manual"] if heavy else [],
        target = VESPER_TARGET,
        **kwargs
    )
    if heavy:
        vesper_exec_object(name = name, src = ":" + compile_name, tags = tags)

def vesper_hybrid(divergent = {}, external_modules = {}, **kwargs):
    """The hybrid compiler crate in this package.

    Every directory of `modules/` with a Loom.toml is a module: library
    `hybrid_<dir>` (`vesper_<library>_<fn>` symbols), package
    `modules/<dir>`, as build.rs's `modules()` derives them (#1897). The
    modules named by `external_modules` are linked the same way from
    packages outside the crate (build.rs's EXTERNAL_MODULES, #6811).

    Args:
      external_modules: dict from library name (`hybrid_<dir>`) to the label
        of its `vesper_package` outside this crate; keep it in step with
        build.rs's EXTERNAL_MODULES.
      divergent: dict from library name to a struct-like dict
        `{"edit_src": <file>, "edits": {old: new}}` for its divergent object.
      **kwargs: passed to `vesper_crate`.
    """
    data = []
    env = {}
    modules = {}
    heavy_divergent = []
    for manifest in native.glob(["modules/*/Loom.toml"]):
        package = manifest[:-len("/Loom.toml")]
        modules["hybrid_" + package[len("modules/"):]] = ":hybrid_" + package[len("modules/"):] + "_package"
    for library, label in external_modules.items():
        if library in modules:
            fail("%s is both a directory of modules/ and an external module" % library)
        modules[library] = label
    for name in divergent:
        if name not in modules:
            fail("%s names no module" % name)
    for library in modules:
        _port_object(library + "_vesper", library, library in _HEAVY_LIBRARIES, modules[library])
        native.filegroup(
            name = library + "_vesper_binding",
            srcs = [":" + library + "_vesper"],
            output_group = "rust_binding",
        )
        key = library.upper()
        data += [":" + library + "_vesper", ":" + library + "_vesper_binding"]

        # rules_rust makes these execpaths absolute.
        env["VESPER_HYBRID_OBJECT_" + key] = "$(execpath :%s_vesper)" % library
        env["VESPER_HYBRID_BINDING_" + key] = "$(execpath :%s_vesper_binding)" % library
        if library in divergent:
            _port_object(
                library + "_vesper_divergent",
                library,
                library in _HEAVY_LIBRARIES,
                modules[library],
                # A heavy divergent object is a second 12 GiB compile that no
                # test reads, so it builds in the hybrid check, not in "Test all
                # targets", where it ran an extra ~1000 s (#5905).
                tags = [_HYBRID_TESTS_TAG],
                edit_src = divergent[library]["edit_src"],
                edits = divergent[library]["edits"],
            )
            if library in _HEAVY_LIBRARIES:
                heavy_divergent.append(":" + library + "_vesper_divergent")
    if heavy_divergent:
        build_test(
            name = "divergent_objects_build",
            tags = [_HYBRID_TESTS_TAG],
            targets = heavy_divergent,
        )
    vesper_crate(
        build_script_data = data + kwargs.pop("build_script_data", []),
        build_script_env = dict(env, **kwargs.pop("build_script_env", {})),
        **kwargs
    )
