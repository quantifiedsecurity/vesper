"""`vesper_crate()`: Bazel targets for one Cargo workspace member.

Every target Cargo would build for `cargo test --workspace --all-targets` is
declared from the member's `cargo metadata` entry (see cargo_workspace.bzl):

  :<dir>                  the library (or proc macro), when the member has one
  :<dir>_unit_test        the library's `#[cfg(test)]` tests
  :<dir>_doc_test         the library's doctests
  :bin/<name>             each binary; `:bin/<name>_unit_test` for its tests
  :test/<name>            each integration test under tests/
  :example/<name>         each example (built, not run, like `cargo test`)
  :<dir>_build_script     build.rs, when present

`<dir>` is the basename of the member's directory, which is the name rules_rs
uses for first-party dependency edges (`//crates/vesper-oracles`).

plus per-package lint tests:

  :clippy                 clippy over every Rust target above
  :rustfmt                `rustfmt --check` over the same targets

Tests run through a launcher (tools/bazel/test_launcher) that starts them in
the package directory, as Cargo does. `CARGO_MANIFEST_DIR` is therefore `.`
for tests, and `CARGO_BIN_EXE_<name>` is the bare binary name, found on the
PATH the launcher sets up. Code that needs an absolute path can canonicalize
either value at run time.
"""

load("@rules_rs//rs:cargo_build_script.bzl", "cargo_build_script")
load("@rules_rs//rs:rust_binary.bzl", "rust_binary")
load("@rules_rs//rs:rust_library.bzl", "rust_library")
load("@rules_rs//rs:rust_proc_macro.bzl", "rust_proc_macro")
load("@rules_rs//rs:rust_test.bzl", "rust_test")
load("@rules_rs//rs/private:all_crate_deps.bzl", _all_crate_deps = "all_crate_deps")
load("@rules_rust//rust:defs.bzl", "rust_clippy_test", "rust_doc_test", "rustfmt_test")
load("@vesper_cargo//:packages.bzl", "PACKAGES")
load(":cargo_test.bzl", "cargo_test")
load(":loom_package.bzl", "loom_crate_packages")

# MODULE.bazel's OPTIMIZED_DEP_FLAGS for a workspace crate: optimized in
# every build, debug assertions and overflow checks on. Keep the two lists
# in step (MODULE.bazel cannot load this file).
OPTIMIZED_CRATE_FLAGS = [
    "-Copt-level=2",
    "-Cdebug-assertions=on",
    "-Coverflow-checks=on",
]

# Files that are never inputs, whichever package glob picks them up.
_NEVER = [
    "**/target/**",
    "bazel-*/**",
    "buck-out/**",
    ".buckconfig",
    ".git/**",
    "**/BUILD.bazel",
    "**/BUCK",
    "**/*.pyc",
    "**/__pycache__/**",
    # Diagnostic outputs must not become changing compile/test inputs.
    "**/bazel-remote-grpc.log",
    "**/execution_log.binpb.zst",
    # Personal settings (may hold the BuildBuddy API key) and CI scratch.
    "user.bazelrc",
    ".ci-lean-path",
    ".ci-logos-cargo-path",
    ".ci-bazel-executables",
    "MODULE.bazel.lock",
]

# Bazel's memory reservation for each "Self-host differentials" test. Each
# holds 5 to 7 GiB, so three run at a time on BuildBuddy's 22 GiB local
# budget. On a GitHub runner (`--config=gha`, 11 GiB for local tests) one runs
# at a time.
_SELF_HOST_MEMORY = "resources:memory:7168"

# Test threads for each "Self-host differentials" test unless its target sets
# RUST_TEST_THREADS itself. Cargo's default is one thread per CPU, and every
# case compiles a Vesper entry on its own large-stack thread, so a many-case
# test would outgrow the 6 GiB it reserves.
_SELF_HOST_TEST_THREADS = "4"

def _sanitize(crate_data):
    data = dict(crate_data)
    for kind in ["deps", "dev_deps", "build_deps"]:
        data[kind] = list(data.get(kind, []))
        data[kind + "_by_platform"] = {
            p: list(deps)
            for p, deps in data.get(kind + "_by_platform", {}).items()
        }
    data["aliases"] = dict(data.get("aliases", {}))
    return data

def _without_dev_only(aliases, crate_data):
    # Drops the aliases that only rename a dev-dependency (Cargo
    # [dev-dependencies]) to its own crate name, which change nothing. Aliases
    # that rename one (`lean-seed = { package = ... }`) stay: the library's
    # doc tests inherit the library's aliases and need them to tell a seed
    # from the library itself.
    shipped = {}
    for kind in ["deps", "build_deps"]:
        for d in crate_data.get(kind, []):
            shipped[d] = True
        for deps in crate_data.get(kind + "_by_platform", {}).values():
            for d in deps:
                shipped[d] = True
    dev_only = {}
    for d in crate_data.get("dev_deps", []):
        if d not in shipped:
            dev_only[d] = True
    for deps in crate_data.get("dev_deps_by_platform", {}).values():
        for d in deps:
            if d not in shipped:
                dev_only[d] = True
    return {
        k: v
        for k, v in aliases.items()
        if k not in dev_only or v != _target_name(k).replace("-", "_")
    }

def _target_name(label):
    # "//crates/vesper-nexus" names the target vesper-nexus.
    if ":" in label:
        return label.rpartition(":")[2]
    return label.rpartition("/")[2]

def _features(crate_data):
    by_platform = crate_data.get("crate_features_by_platform", {})
    shared = crate_data.get("crate_features", [])
    if not by_platform:
        return shared
    branches = dict(by_platform)
    branches["//conditions:default"] = []
    return shared + select(branches)

def _enabled(target, crate_data):
    # Cargo skips a target whose required features are not enabled.
    enabled = crate_data.get("crate_features", [])
    for f in target["required_features"]:
        if f not in enabled:
            return False
    return True

def _strip_rs(src):
    return src[:-3] if src.endswith(".rs") else src

def vesper_workspace_root(extra_files = []):
    """Declares the root package, which is not a Cargo crate.

    The root manifest is a virtual workspace and has no `vesper_crate()`.
    `:files` is the whole package, for the crates and gates that read docs/,
    examples/, lean/, scripts/, tests/ and tools/.

    Args:
      extra_files: additional labels exported by the :files target.
    """
    loom_crate_packages()
    native.filegroup(
        name = "files",
        srcs = native.glob(["**"], exclude = _NEVER) + extra_files,
        visibility = ["//visibility:public"],
    )

def vesper_crate(
        compile_data = None,
        binary_compile_data = [],
        binary_data = {},
        test_data = None,
        integration_compile_data = None,
        test_data_by_target = {},
        tests_without_dev_deps = [],
        extra_compile_data = [],
        extra_files = [],
        extra_integration_compile_data = [],
        extra_test_data = [],
        build_script_data = [],
        build_script_env = {},
        test_env = {},
        test_env_by_target = {},
        test_env_inherit = {},
        test_shards = {},
        test_path_binaries = {},
        extra_test_path_binaries = [],
        test_exec_properties = {},
        remote_tests = [],
        test_tags = {},
        copy_test_cwd = [],
        test_size = "medium",
        test_target_compatible_with = {},
        test_timeouts = {},
        all_test_tags = [],
        library_rustc_flags = [],
        feature_variants = {}):
    """Declares the Cargo targets of the workspace member in this package.

    Args:
      compile_data: globs of files `include_str!`/`include_bytes!` may read.
        Defaults to package files outside tests/, examples/ and benches/.
      binary_data: binary name to run-time data labels built with it (the
        root's `vesper-<tool>` binaries, which `vesper <tool>` runs).
      binary_compile_data: extra compile-time globs for binaries, in addition
        to compile_data (e.g. the checker's embedded source manifests).
      test_data: globs of files tests may read at run time. Defaults to every
        file in the package.
      integration_compile_data: optional compile-time globs for integration tests.
        Defaults to compile_data when set, otherwise package files excluding
        other integration-test entrypoints. Keep runtime-only fixtures in test data.
      extra_integration_compile_data: additional compile-time labels used only
        by integration tests, such as another package's embedded fixtures.
      test_data_by_target: target name to complete runtime data labels; overrides
        test_data and extra_test_data for that target.
      tests_without_dev_deps: integration tests that need only the crate's
        normal dependencies and can run before port-backed test tools build.
      test_env_by_target: target name to extra run-time environment for that
        test alone, such as the sampling steps of a slow differential.
      test_env_inherit: target name to client environment variables it needs.
      test_exec_properties: target name to remote execution platform properties.
      test_shards: target name to shard count; the test must implement Bazel sharding.
      test_path_binaries: target name to binary labels needed at runtime.
        Defaults to every binary of the package plus extra_test_path_binaries
        for integration tests, and to none for `<name>_unit_test`.
      extra_test_path_binaries: binaries of other packages that every
        integration test without a test_path_binaries entry finds on PATH
        (the root package's `vesper-<tool>` binaries, SH0 lane 2).
      library_rustc_flags: extra rustc flags for the library alone, such as
        OPTIMIZED_CRATE_FLAGS for a crate that a bootstrap runs hot.
      feature_variants: variant name to a dict with `features` (the complete
        crate feature list), `tests` (integration tests to build against it),
        and optional `add_deps` and `remove_deps` (labels) for the dependencies
        its features add or drop. Each declares `:<dir>_<variant>` and
        `:test/<test>_<variant>`.
      remote_tests: audited target names (or "*") allowed to execute remotely.
        Other Rust tests keep no-remote-exec, including when RBE is enabled.
      extra_compile_data: labels of files outside the package read at compile
        time, e.g. `//crates/vesper-loom-sandbox:files`.
      extra_files: additional labels exported by the :files target.
      extra_test_data: labels of files outside the package read at run time.
      build_script_data: labels the build script reads.
      build_script_env: extra environment for the build script.
      test_env: extra run-time environment for every test target.
      test_tags: map from test target name (for example `test/lean`) to extra
        tags, such as `no-remote-exec` for a test that needs a host tool.
      copy_test_cwd: test target names that must run in a copy of the
        package made of regular files instead of runfiles symlinks.
      test_size: Bazel size for every test target.
      test_target_compatible_with: map from test target name to its
        `target_compatible_with`, to skip one test on some platforms.
      test_timeouts: map from test target name to a Bazel timeout, such as
        "long". Unlisted tests keep the default determined by their size.
      all_test_tags: tags for every test of the crate except the `self_host_*`
        ones, which have check tags of their own.
    """
    pkg = native.package_name()
    if pkg not in PACKAGES:
        fail("//%s is not a Cargo workspace member; add it to [workspace].members in Cargo.toml" % pkg)
    entry = PACKAGES[pkg]
    cargo = entry.cargo
    crate_data = _sanitize(entry.crate_data())
    aliases = crate_data["aliases"]

    def all_crate_deps(**kwargs):
        return _all_crate_deps(crate_data, platforms = crate_data["platforms"], **kwargs)

    name = pkg.rpartition("/")[2] if pkg else "vesper"
    version = cargo["version"]
    rel_dir = pkg if pkg else "."

    loom_crate_packages()
    native.filegroup(
        name = "files",
        srcs = native.glob(["**"], exclude = _NEVER) + extra_files,
        visibility = ["//visibility:public"],
    )

    compile_files = native.glob(compile_data, exclude = _NEVER, allow_empty = True) if compile_data != None else native.glob(["**"], exclude = _NEVER + ["tests/**", "examples/**", "benches/**"])
    test_files = native.glob(test_data, exclude = _NEVER, allow_empty = True) if test_data != None else [":files"]
    compile_files = compile_files + extra_compile_data
    test_files = test_files + extra_test_data
    binary_files = compile_files + [f for f in native.glob(binary_compile_data, exclude = _NEVER, allow_empty = True) if f not in compile_files]
    integration_files = native.glob(integration_compile_data, exclude = _NEVER, allow_empty = True) + extra_compile_data if integration_compile_data != None else compile_files

    # Cargo sets these for every target of a package.
    pkg_env = {
        "CARGO_PKG_NAME": cargo["name"],
        "CARGO_PKG_VERSION": version,
    }

    # Integration tests run in the package directory (see the module
    # docstring). Unit tests keep rules_rust's absolute CARGO_MANIFEST_DIR,
    # because proc macros in library code (wasmtime's bindgen!) read it at
    # compile time.
    test_rustc_env = dict(pkg_env)
    integration_rustc_env = dict(pkg_env)
    integration_rustc_env.update({
        "CARGO_MANIFEST_DIR": ".",
        "CARGO_TARGET_TMPDIR": ".",
    })

    features = _features(crate_data)
    normal = all_crate_deps(normal = True)
    dev = all_crate_deps(normal_dev = True)
    normal_and_dev = all_crate_deps(normal = True, normal_dev = True)

    lib = None
    bins = []
    tests = []
    examples = []
    build_rs = None
    for t in cargo["targets"]:
        kinds = t["kind"]
        if "custom-build" in kinds:
            build_rs = t
        elif "lib" in kinds or "rlib" in kinds or "proc-macro" in kinds:
            lib = t
        elif "bin" in kinds:
            bins.append(t)
        elif "test" in kinds:
            tests.append(t)
        elif "example" in kinds:
            examples.append(t)

    # Every Rust target, for the clippy and rustfmt checks.
    rust_targets = []

    # `src/**` covers modules of the lib and of the bins that live under src/.
    srcs = native.glob(["src/**/*.rs"], allow_empty = True)

    build_deps = []
    if build_rs:
        cargo_build_script(
            name = name + "_build_script",
            srcs = [build_rs["src"]],
            crate_root = build_rs["src"],
            edition = build_rs["edition"],
            deps = all_crate_deps(build = True),
            crate_features = features,
            # A build script never reads the crate's own Rust sources (the
            # ports it builds live under vesper/ and port/), so a `.rs` edit
            # must not rerun it and its C/archive steps.
            data = native.glob(["**"], exclude = _NEVER + ["src/**/*.rs", "tests/**", "examples/**", "benches/**"]) + build_script_data,
            build_script_env = dict(pkg_env, **build_script_env),
            pkg_name = cargo["name"],
            version = version,
            visibility = ["//visibility:private"],
        )
        build_deps = [":" + name + "_build_script"]

    common = dict(
        aliases = aliases,
        crate_features = features,
        version = version,
    )

    # The library and binaries drop the dev-dependencies that keep their crate
    # name from `aliases`. It is keyed by label, so such an alias would make a
    # dev-dependency a dependency of the library: a port-backed
    # dev-dependency of the root package (vesper-nexus links the simpulse
    # port) would then need a port object to build `//:vesper`, a cycle.
    shipped = dict(common, aliases = _without_dev_only(aliases, crate_data))

    def execution_tags(label):
        # `self_host` marks the corpus differentials (test/self_host_*), which
        # run as "Self-host differentials", apart from "Test all targets", so
        # no check passes its time limit.
        test_name = label.split("/")[-1]
        self_host = ["self_host"] if test_name.startswith("self_host_") else []
        label_tags = test_tags.get(label, []) + ([] if self_host else all_test_tags)
        if self_host and not [tag for tag in label_tags if tag.startswith("resources:memory:")]:
            # Four of these at once outgrow the 22 GB runner and the kernel
            # kills the Bazel server mid-run. A reservation of the
            # --local_resources budget keeps fewer running at once.
            self_host.append(_SELF_HOST_MEMORY)
        return label_tags + self_host + ([] if "*" in remote_tests or label in remote_tests else ["no-remote-exec"])

    def wrapped_test(label, path_binaries = [], **kwargs):
        # The rust_test itself is an implementation detail of the cargo_test
        # that runs it; `manual` keeps `bazel test //...` from running it
        # without the launcher.
        inner = "_" + label + ".bin" if "/" not in label else label.replace("/", "/_", 1) + ".bin"
        rust_test(
            name = inner,
            data = test_data_by_target.get(label, test_files) + path_binaries,
            rustc_env = dict(test_rustc_env, **kwargs.pop("rustc_env", {})),
            tags = ["manual"],
            **kwargs
        )
        rust_targets.append(":" + inner)
        cargo_test(
            name = label,
            test = ":" + inner,
            cwd = rel_dir,
            copy_cwd = label in copy_test_cwd,
            env = dict(
                {"RUST_TEST_THREADS": _SELF_HOST_TEST_THREADS} if label.split("/")[-1].startswith("self_host_") else {},
                **dict(test_env, **test_env_by_target.get(label, {}))
            ),
            env_inherit = test_env_inherit.get(label, []),
            shard_count = test_shards.get(label, 0),
            exec_properties = test_exec_properties.get(label, {}),
            path_binaries = path_binaries,
            size = test_size,
            timeout = test_timeouts.get(label),
            target_compatible_with = test_target_compatible_with.get(label, []),
            tags = execution_tags(label),
        )

    if lib:
        rule = rust_proc_macro if "proc-macro" in lib["kind"] else rust_library
        rule(
            name = name,
            crate_name = lib["name"].replace("-", "_"),
            srcs = srcs + ([lib["src"]] if lib["src"] not in srcs else []),
            crate_root = lib["src"],
            edition = lib["edition"],
            compile_data = compile_files,
            deps = normal + build_deps,
            rustc_env = pkg_env,
            rustc_flags = library_rustc_flags,
            visibility = ["//visibility:public"],
            **shipped
        )
        rust_targets.append(":" + name)
        if lib["test"]:
            wrapped_test(
                name + "_unit_test",
                path_binaries = test_path_binaries.get(name + "_unit_test", []),
                crate = ":" + name,
                deps = dev,
                **common
            )
        if lib["doctest"] and "proc-macro" not in lib["kind"]:
            rust_doc_test(
                name = name + "_doc_test",
                crate = ":" + name,
                deps = dev,
                tags = execution_tags(name + "_doc_test"),
            )

    lib_dep = [":" + name] if lib else []

    bin_env = {}
    bin_labels = []
    for b in bins:
        if not _enabled(b, crate_data):
            continue
        label = "bin/" + b["name"]
        bin_labels.append(":" + label)

        # Bare name: the launcher puts this package's binaries on PATH.
        bin_env["CARGO_BIN_EXE_" + b["name"]] = b["name"]
        rust_binary(
            name = label,
            crate_name = b["name"].replace("-", "_"),
            srcs = srcs + ([b["src"]] if b["src"] not in srcs else []),
            crate_root = b["src"],
            edition = b["edition"],
            compile_data = binary_files,
            data = binary_data.get(b["name"], []),
            deps = normal + build_deps + lib_dep,
            rustc_env = pkg_env,
            visibility = ["//visibility:public"],
            **shipped
        )
        rust_targets.append(":" + label)
        if b["test"]:
            wrapped_test(
                label + "_unit_test",
                crate = ":" + label,
                deps = dev,
                **common
            )

    # Other Cargo test entrypoints are independent crates. Shared nested modules
    # remain declared, along with source modules imported via #[path].
    test_roots = [t["src"] for t in tests]
    if integration_compile_data == None and compile_data == None:
        integration_files = native.glob(["**"], exclude = _NEVER + test_roots) + extra_compile_data
    # Rust files under a fixtures directory are test inputs, some deliberately
    # malformed (vesper-tools' migrate cases), not modules of the test crate;
    # as srcs the rustfmt aspect would parse them.
    test_srcs = native.glob(["tests/**/*.rs"], exclude = test_roots + ["tests/**/fixtures/**"], allow_empty = True)
    for t in tests:
        if not _enabled(t, crate_data):
            continue
        label = "test/" + t["name"]
        # A label in aliases also creates a configured dependency. Use
        # the same filtered alias map as the library for these tests.
        needs_dev = label not in tests_without_dev_deps
        test_attrs = common if needs_dev else shipped
        wrapped_test(
            label,
            path_binaries = test_path_binaries.get(label, bin_labels + extra_test_path_binaries),
            crate_name = t["name"].replace("-", "_"),
            srcs = test_srcs + [t["src"]],
            crate_root = t["src"],
            edition = t["edition"],
            compile_data = integration_files + extra_integration_compile_data,
            deps = (normal_and_dev if needs_dev else normal) + build_deps + lib_dep,
            rustc_env = dict(integration_rustc_env, **bin_env),
            **test_attrs
        )

    # Feature variants: the library built with another feature set than the one
    # Cargo's workspace resolution enables, and the integration tests that
    # exercise it (`cargo test -p X --no-default-features --features F`).
    for variant_name, variant in feature_variants.items():
        if not lib:
            fail("feature_variants needs a library")
        removed = variant.get("remove_deps", [])
        variant_normal = [d for d in normal if d not in removed] + variant.get("add_deps", [])
        variant_lib = name + "_" + variant_name
        variant_common = dict(common, crate_features = variant["features"])
        rust_library(
            name = variant_lib,
            crate_name = lib["name"].replace("-", "_"),
            srcs = srcs + ([lib["src"]] if lib["src"] not in srcs else []),
            crate_root = lib["src"],
            edition = lib["edition"],
            compile_data = compile_files,
            deps = variant_normal + build_deps,
            rustc_env = pkg_env,
            rustc_flags = library_rustc_flags,
            visibility = ["//visibility:public"],
            **dict(shipped, crate_features = variant["features"])
        )
        rust_targets.append(":" + variant_lib)
        for t in tests:
            if t["name"] not in variant["tests"]:
                continue
            label = "test/" + t["name"] + "_" + variant_name
            wrapped_test(
                label,
                path_binaries = test_path_binaries.get(label, bin_labels + extra_test_path_binaries),
                crate_name = t["name"].replace("-", "_"),
                srcs = test_srcs + [t["src"]],
                crate_root = t["src"],
                edition = t["edition"],
                compile_data = integration_files + extra_integration_compile_data,
                deps = variant_normal + dev + build_deps + [":" + variant_lib],
                rustc_env = dict(integration_rustc_env, **bin_env),
                **variant_common
            )

    # Examples may embed fixtures beside nested main.rs entrypoints. Explicit
    # library compile_data must not hide those example-owned files.
    if compile_data != None:
        example_files = compile_files + [f for f in native.glob(["examples/**"], exclude = _NEVER, allow_empty = True) if f not in compile_files]
    else:
        example_files = native.glob(["**"], exclude = _NEVER) + extra_compile_data
    example_srcs = native.glob(["examples/**/*.rs"], allow_empty = True)
    for e in examples:
        if not _enabled(e, crate_data):
            continue
        rust_binary(
            name = "example/" + e["name"],
            crate_name = e["name"].replace("-", "_"),
            srcs = example_srcs + ([e["src"]] if e["src"] not in example_srcs else []),
            crate_root = e["src"],
            edition = e["edition"],
            compile_data = example_files,
            deps = normal_and_dev + build_deps + lib_dep,
            # Scripts run examples from the repository root, like `cargo run`.
            rustc_env = dict(pkg_env, CARGO_MANIFEST_DIR = rel_dir),
            **common
        )
        rust_targets.append(":example/" + e["name"])

    if build_rs:
        rust_targets.append(":" + name + "_build_script_")

    rust_clippy_test(
        name = "clippy",
        targets = rust_targets,
        tags = ["clippy", "lint"],
    )
    rustfmt_test(
        name = "rustfmt",
        targets = rust_targets,
        tags = ["lint", "rustfmt"],
    )
