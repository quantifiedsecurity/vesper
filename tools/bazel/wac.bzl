"""Hermetic prebuilt `wac` CLI repository extension (#2210).

`wac plug` composes a Stage 2 component with the receipt checker into one
the pinned wasmtime CLI (tools/bazel/wasmtime.bzl) runs on its own. This pins the official `bytecodealliance/wac` v0.12.1
release binaries by SHA-256 and exposes `@wac//:wac` via `select`.
There is no Windows AArch64 release; that platform has no `@wac`.
"""

WAC_VERSION = "0.12.1"

_BASE = "https://github.com/bytecodealliance/wac/releases/download/v0.12.1/wac-cli-"

_TARGETS = {
    "linux_x86_64": {
        "os": "linux",
        "cpu": "x86_64",
        "url": _BASE + "x86_64-unknown-linux-musl",
        "sha256": "44413a0362da713548f4d7e60aa83fc1b8053edfaaf62ddbcff3f26e6c4be308",
        "binary": "wac",
    },
    "linux_aarch64": {
        "os": "linux",
        "cpu": "aarch64",
        "url": _BASE + "aarch64-unknown-linux-musl",
        "sha256": "6e86f0ce44c2e1689bc19ad4fb3fa6f585f9ba3ec16c5d4aa75d5994cf904ee9",
        "binary": "wac",
    },
    "macos_aarch64": {
        "os": "macos",
        "cpu": "aarch64",
        "url": _BASE + "aarch64-apple-darwin",
        "sha256": "e7c42e62acdc65ee8a83c28810e48eb8b54394117eadf705094572f11f183ea8",
        "binary": "wac",
    },
    "macos_x86_64": {
        "os": "macos",
        "cpu": "x86_64",
        "url": _BASE + "x86_64-apple-darwin",
        "sha256": "c6328394c923f598a59561ddc2bcbd102883e316af4dbd9e665f2c1f1f2717e5",
        "binary": "wac",
    },
    "windows_x86_64": {
        "os": "windows",
        "cpu": "x86_64",
        "url": _BASE + "x86_64-pc-windows-gnu",
        "sha256": "f6400c61eada08b44c171a89fb7cefd3dec34e7c24443b14b714b1866e64e672",
        "binary": "wac.exe",
    },
}

def _wac_platform_repo_impl(rctx):
    binary = rctx.attr.binary
    rctx.download(
        url = rctx.attr.url,
        sha256 = rctx.attr.sha256,
        output = "dist/" + binary,
        executable = True,
    )
    rctx.file(
        "BUILD.bazel",
        """load("@bazel_skylib//rules:native_binary.bzl", "native_binary")

native_binary(
    name = "wac",
    src = "dist/{binary}",
    out = "{binary}",
    visibility = ["//visibility:public"],
)
""".format(binary = binary),
    )

_wac_platform_repo = repository_rule(
    implementation = _wac_platform_repo_impl,
    attrs = {
        "binary": attr.string(mandatory = True),
        "sha256": attr.string(mandatory = True),
        "url": attr.string(mandatory = True),
    },
)

def _wac_hub_repo_impl(rctx):
    settings = []
    select_entries = []
    for key, spec in rctx.attr.targets.items():
        os_name, cpu_name = spec.split(":")
        settings.append("""config_setting(
    name = "{key}",
    constraint_values = [
        "@platforms//os:{os_name}",
        "@platforms//cpu:{cpu_name}",
    ],
)""".format(key = key, os_name = os_name, cpu_name = cpu_name))
        select_entries.append('        ":{key}": "@wac_{key}//:wac",'.format(key = key))

    rctx.file(
        "BUILD.bazel",
        """# Auto-generated selector over hermetic wac v{version} binaries.
{settings}

alias(
    name = "wac",
    actual = select({{
{select_entries}
    }}),
    visibility = ["//visibility:public"],
)
""".format(
            version = WAC_VERSION,
            settings = "\n\n".join(settings),
            select_entries = "\n".join(select_entries),
        ),
    )

_wac_hub_repo = repository_rule(
    implementation = _wac_hub_repo_impl,
    attrs = {
        "targets": attr.string_dict(mandatory = True),
    },
)

def _wac_impl(_mctx):
    target_constraints = {}
    for key, spec in _TARGETS.items():
        _wac_platform_repo(
            name = "wac_" + key,
            url = spec["url"],
            sha256 = spec["sha256"],
            binary = spec["binary"],
        )
        target_constraints[key] = spec["os"] + ":" + spec["cpu"]
    _wac_hub_repo(
        name = "wac",
        targets = target_constraints,
    )

wac = module_extension(implementation = _wac_impl)
