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
uses for first-party dependency edges (`//crates/vesper-core`).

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

# Name prefixes, after `self_host_`, of the codegen differentials: the codegen
# swap point and the backends, which BuildBuddy runs as "Self-host codegen
# differentials" (#1519).
_SELF_HOST_CODEGEN = (
    "bounds_hoist",
    "codegen_",
    "ebpf_backend",
    "ffi_",
    "freestanding",
    "native_walk",
    "walk_state",
    "wasm_backend",
)

# Name prefixes, after `self_host_`, of the codegen differentials that run as
# "Self-host codegen differentials 2" (tag `self_host_codegen2`) instead of the
# first check. On 2026-12-08 the single check took 3397 s on #6658 (its tests
# summed to 6700 s, three at a time) and was cut off at the hour on #6661, with
# self_host_native_walk (760 s) alone at the end. The prefixes below sum to
# about 3300 s of test time, `codegen_` alone to 3200 s.
#
# On a GitHub runner (#6781) each check took 59 to 88 minutes, so the codegen
# differentials run as four checks of about 1700 to 2900 s of tests each:
# `native_walk` and `walk_state` (2350 s) moved to "Self-host codegen
# differentials 4" (tag `self_host_codegen4`), and the `codegen_` tests of
# _SELF_HOST_SWAP_PACKAGE (2850 s) to "Self-host codegen differentials 3"
# (tag `self_host_codegen3`). The `codegen_` tests of the root package (1850 s)
# stay in the first check, the prefixes below (1700 s) in the second.
_SELF_HOST_CODEGEN2 = (
    "bounds_hoist",
    "ebpf_backend",
    "ffi_",
    "freestanding",
    "wasm_backend",
)

# Name prefixes, after `self_host_`, of the codegen differentials that run as
# "Self-host codegen differentials 4" (tag `self_host_codegen4`).
_SELF_HOST_CODEGEN4 = (
    "native_walk",
    "walk_state",
)

# Name prefixes, after `self_host_`, of the codegen differentials of
# _SELF_HOST_SWAP_PACKAGE that run as "Self-host codegen differentials 3" (tag
# `self_host_codegen3`); the root package has tests of the same prefix.
_SELF_HOST_CODEGEN3 = (
    "codegen_",
)
_SELF_HOST_SWAP_PACKAGE = "crates/vesper-codegen-swap-test"

# Name prefixes, after `self_host_`, of the non-codegen differentials that
# BuildBuddy runs as "Self-host differentials 2" (tag `self_host_part2`): on
# one runner, three at a time, all of them neared the one-hour limit (#1882).
# The rest stay in "Self-host differentials". To rebalance, move prefixes
# here using the per-target times the two checks print. Moving `stage2_`,
# `proof_lens` and `verify_format` here on 2026-12-04 (balancing the summed
# times, 3800 s and 3900 s) made this check outrun the hour on #5813:
# self_host_check_pact shard 1 ran over 1880 s, against 633 s at most on main.
# They stay in "Self-host differentials". The check still took 3275 s on #6658
# (27 tests summing to 5242 s), so `ir_` (four tests, 1490 s) moved to
# "Self-host differentials 3", which took 1330 s, on 2026-12-08.
_SELF_HOST_PART2 = (
    "backend_checks",
    "check",
)

# Name prefixes, after `self_host_`, of the differentials that run as
# "Self-host differentials 6" (tag `self_host_part6`), checked before
# _SELF_HOST_PART2. On a GitHub runner (#6781) "Self-host differentials 2" took
# 86 minutes: its 23 tests summed to 3700 s and ran one at a time under
# --config=gha. These (check_pact 747 s, check_effects 390 s, check_data 267 s,
# the fip and checked_ ones 570 s) sum to about 2000 s, the rest to 1700 s.
# Numbered 6 because "Self-host differentials 4" is the nightly part4.
_SELF_HOST_PART6 = (
    "check_data",
    "check_effects",
    "check_fip",
    "check_pact",
    "checked_",
)

# Name prefixes, after `self_host_`, of the differentials that run as
# "Self-host differentials 5" (tag `self_host_part5`), checked after the other
# parts. On a GitHub runner (#6781) "Self-host differentials" took 60 to 84
# minutes: its tests summed to 4200 s. These (lsp_ 730 s, native_ 780 s,
# place_ir 560 s) sum to about 2000 s, the rest to 2300 s.
_SELF_HOST_PART5 = (
    "lsp_",
    "native_",
    "place_ir",
)

# Name prefixes, after `self_host_`, of the non-codegen differentials that
# BuildBuddy runs as "Self-host differentials 3" (tag `self_host_part3`). On
# 2026-12-06 "Self-host differentials" asked for more than its 32GB VM and ran
# past the hour: self_host_proof_audit and self_host_proof_lens took about 30
# minutes each, self_host_stage2_calls_input about 9, and
# self_host_verified_codegen is the one the kernel killed at 25GB (#2418).
# `ir_` came from part 2 on 2026-12-08 with explicit reservations (BUILD.bazel)
# for the ones over the 6 GiB default; this check keeps ci_tests' 18 GiB budget:
# at 22 GiB the kernel killed self_host_ir_lower and a `vesper build` of
# self_host_stage2_calls_input on #6692, the compiles of the other tests holding
# 20 GiB beside the tests' budget.
_SELF_HOST_PART3 = (
    "ir_",
    "lean_extract",
    "proof_",
    "stage2_",
    "verif",
)

# Name prefixes, after `self_host_`, of the differentials that GitHub Actions runs
# nightly in .github/workflows/self-host-scheduled.yml (tag `self_host_part4`), checked before
# _SELF_HOST_PART3. In "Self-host differentials 3" self_host_proof_lens shared
# the runner with self_host_proof_audit and was still running when the check
# hit the hour on 2026-12-06.
_SELF_HOST_PART4 = (
    "proof_lens",
)

# Bazel's memory reservation for each "Self-host differentials" test.
_SELF_HOST_MEMORY = "resources:memory:6144"

# The reservation of an untagged test in "Self-host differentials" and
# "Self-host differentials 2", which ran three at a time on BuildBuddy's 22 GiB
# local budget and, measured by the CI watcher, hold 5 to 7 GiB each (#6567).
# On a GitHub runner (`--config=gha`, 11 GiB for local tests) one runs at a time.
_SELF_HOST_MEMORY_RAISED = "resources:memory:7168"

# Test threads for each "Self-host differentials" test unless its target sets
# RUST_TEST_THREADS itself. Cargo's default is one thread per CPU, and every
# case compiles a Vesper entry on its own large-stack thread, so a many-case
# test outgrew the 6 GiB it reserves: self_host_lean_extract and
# self_host_check_regions_seqs were both Killed after 118 s on #6396 (#6414).
_SELF_HOST_TEST_THREADS = "4"

def _fix_label(label):
    # rules_rs renders a path dependency on the workspace root crate as
    # "//" + <absolute workspace path>; the root crate is //:vesper.
    if label.startswith("///") or label.startswith("//") and ":" in label[2:4]:
        return "//:vesper"
    return label

def _sanitize(crate_data):
    data = dict(crate_data)
    for kind in ["deps", "dev_deps", "build_deps"]:
        data[kind] = [_fix_label(d) for d in data.get(kind, [])]
        data[kind + "_by_platform"] = {
            p: [_fix_label(d) for d in deps]
            for p, deps in data.get(kind + "_by_platform", {}).items()
        }
    data["aliases"] = {_fix_label(k): v for k, v in data.get("aliases", {}).items()}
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
        library_rustc_flags = []):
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
            data = native.glob(["**"], exclude = _NEVER + ["tests/**", "examples/**", "benches/**"]) + build_script_data,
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
    # port) would then need the Rust compiler to build `//:vesper`, a cycle.
    shipped = dict(common, aliases = _without_dev_only(aliases, crate_data))

    def execution_tags(label):
        # `self_host` marks the corpus differentials (test/self_host_*), which
        # BuildBuddy runs apart from "Test all targets" so no check passes its
        # one-hour limit (#1519). The codegen differentials (_SELF_HOST_CODEGEN)
        # also get `self_host_codegen` and run as "Self-host codegen
        # differentials". Those in _SELF_HOST_PART2 also get `self_host_part2`
        # and run as "Self-host differentials 2", those in _SELF_HOST_PART4 get
        # `self_host_part4` and run nightly (self-host-scheduled.yml), those in
        # _SELF_HOST_PART3 get `self_host_part3` and run as "Self-host
        # differentials 3"; the rest run as "Self-host differentials". The
        # codegen tests of _SELF_HOST_CODEGEN2, _SELF_HOST_CODEGEN4 and
        # _SELF_HOST_SWAP_PACKAGE get `self_host_codegen2`, `self_host_codegen4`
        # and `self_host_codegen3` too, and _SELF_HOST_PART6 and
        # _SELF_HOST_PART5 `self_host_part6` and `self_host_part5` (checks
        # "Self-host codegen differentials 2" to "4" and "Self-host
        # differentials 6" and "5").
        test_name = label.split("/")[-1]
        self_host = ["self_host"] if test_name.startswith("self_host_") else []
        label_tags = test_tags.get(label, []) + ([] if self_host else all_test_tags)
        reservation = _SELF_HOST_MEMORY
        suffix = test_name[len("self_host_"):]
        if self_host and suffix.startswith(_SELF_HOST_CODEGEN):
            self_host.append("self_host_codegen")
            if suffix.startswith(_SELF_HOST_CODEGEN4):
                self_host.append("self_host_codegen4")
            elif suffix.startswith(_SELF_HOST_CODEGEN2):
                self_host.append("self_host_codegen2")
            elif suffix.startswith(_SELF_HOST_CODEGEN3) and native.package_name() == _SELF_HOST_SWAP_PACKAGE:
                self_host.append("self_host_codegen3")
        elif self_host and suffix.startswith(_SELF_HOST_PART6):
            self_host.append("self_host_part6")
            reservation = _SELF_HOST_MEMORY_RAISED
        elif self_host and suffix.startswith(_SELF_HOST_PART2):
            self_host.append("self_host_part2")
            reservation = _SELF_HOST_MEMORY_RAISED
        elif self_host and suffix.startswith(_SELF_HOST_PART4):
            self_host.append("self_host_part4")
        elif self_host and suffix.startswith(_SELF_HOST_PART3):
            self_host.append("self_host_part3")
        elif self_host and suffix.startswith(_SELF_HOST_PART5):
            self_host.append("self_host_part5")
            reservation = _SELF_HOST_MEMORY_RAISED
        elif self_host:
            reservation = _SELF_HOST_MEMORY_RAISED
        if self_host and not [tag for tag in label_tags if tag.startswith("resources:memory:")]:
            # Four of these at once outgrew the 22 GB runner: the kernel killed
            # the Bazel server mid-run ("Server terminated abruptly", no JVM
            # error) on main at 2ed400d8 and on #1372. Reserving 6 GiB of the
            # 18 GiB --local_resources budget runs three at a time. The codegen
            # differentials get it too: unreserved, four at a time (6.3-7.5 GiB
            # each) filled the 28GB VM and the kernel killed
            # self_host_wasm_backend and self_host_codegen_scalar on #2431/#2435.
            self_host.append(reservation)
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
    test_srcs = native.glob(["tests/**/*.rs"], exclude = test_roots, allow_empty = True)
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
