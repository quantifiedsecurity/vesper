"""Hermetic prebuilt `wasmtime` CLI repository extension for Stage 2.

Pins official `bytecodealliance/wasmtime` release archives (`v51.0.1`,
matching `Cargo.toml`'s `wasmtime = "51"`) by SHA-256 across all CI and
developer OS/CPU combinations, exposing `@wasmtime//:wasmtime` via `select`.
"""

WASMTIME_VERSION = "51.0.1"

_TARGETS = {
    "linux_x86_64": {
        "os": "linux",
        "cpu": "x86_64",
        "url": "https://github.com/bytecodealliance/wasmtime/releases/download/v51.0.1/wasmtime-v51.0.1-x86_64-linux.tar.xz",
        "sha256": "8c811009ab8a6eb455848db88de26b4f907fda6369327eb8f836e2c1c05f48f8",
        "strip_prefix": "wasmtime-v51.0.1-x86_64-linux",
        "binary": "wasmtime",
    },
    "linux_aarch64": {
        "os": "linux",
        "cpu": "aarch64",
        "url": "https://github.com/bytecodealliance/wasmtime/releases/download/v51.0.1/wasmtime-v51.0.1-aarch64-linux.tar.xz",
        "sha256": "84646ecd42823fb3cbec4479d0c0c629f0e99bf441a73e3bbee0366658ca729a",
        "strip_prefix": "wasmtime-v51.0.1-aarch64-linux",
        "binary": "wasmtime",
    },
    "macos_aarch64": {
        "os": "macos",
        "cpu": "aarch64",
        "url": "https://github.com/bytecodealliance/wasmtime/releases/download/v51.0.1/wasmtime-v51.0.1-aarch64-macos.tar.xz",
        "sha256": "6f6de2edcc20725a531ecd148e33e6ec548eb498d99aaf9040829e2c54738790",
        "strip_prefix": "wasmtime-v51.0.1-aarch64-macos",
        "binary": "wasmtime",
    },
    "macos_x86_64": {
        "os": "macos",
        "cpu": "x86_64",
        "url": "https://github.com/bytecodealliance/wasmtime/releases/download/v51.0.1/wasmtime-v51.0.1-x86_64-macos.tar.xz",
        "sha256": "9b75dbed0903ee5f15f885b4e9e0bd2ed07578f901ae31c9bb0263c38438f615",
        "strip_prefix": "wasmtime-v51.0.1-x86_64-macos",
        "binary": "wasmtime",
    },
    "windows_x86_64": {
        "os": "windows",
        "cpu": "x86_64",
        "url": "https://github.com/bytecodealliance/wasmtime/releases/download/v51.0.1/wasmtime-v51.0.1-x86_64-windows.zip",
        "sha256": "061da7dbbe4ddba72b531e9b7b151e43dfb9136a45e1da440843937f37e2fec5",
        "strip_prefix": "wasmtime-v51.0.1-x86_64-windows",
        "binary": "wasmtime.exe",
    },
    "windows_aarch64": {
        "os": "windows",
        "cpu": "aarch64",
        "url": "https://github.com/bytecodealliance/wasmtime/releases/download/v51.0.1/wasmtime-v51.0.1-aarch64-windows.zip",
        "sha256": "7e9e32b85607cdbf6a67837b3326f4c9b86388b415c3f2ee6e704100b3acd948",
        "strip_prefix": "wasmtime-v51.0.1-aarch64-windows",
        "binary": "wasmtime.exe",
    },
}

def _wasmtime_platform_repo_impl(rctx):
    rctx.download_and_extract(
        url = rctx.attr.url,
        sha256 = rctx.attr.sha256,
        stripPrefix = rctx.attr.strip_prefix,
        output = "dist",
    )
    binary = rctx.attr.binary
    rctx.file(
        "BUILD.bazel",
        """load("@bazel_skylib//rules:native_binary.bzl", "native_binary")

native_binary(
    name = "wasmtime",
    src = "dist/{binary}",
    out = "{binary}",
    visibility = ["//visibility:public"],
)
""".format(binary = binary),
    )

_wasmtime_platform_repo = repository_rule(
    implementation = _wasmtime_platform_repo_impl,
    attrs = {
        "binary": attr.string(mandatory = True),
        "sha256": attr.string(mandatory = True),
        "strip_prefix": attr.string(mandatory = True),
        "url": attr.string(mandatory = True),
    },
)

def _wasmtime_hub_repo_impl(rctx):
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
        select_entries.append('        ":{key}": "@wasmtime_{key}//:wasmtime",'.format(key = key))

    rctx.file(
        "BUILD.bazel",
        """# Auto-generated selector over hermetic wasmtime v{version} archives.
{settings}

alias(
    name = "wasmtime",
    actual = select({{
{select_entries}
    }}),
    visibility = ["//visibility:public"],
)
""".format(
            version = WASMTIME_VERSION,
            settings = "\n\n".join(settings),
            select_entries = "\n".join(select_entries),
        ),
    )

_wasmtime_hub_repo = repository_rule(
    implementation = _wasmtime_hub_repo_impl,
    attrs = {
        "targets": attr.string_dict(mandatory = True),
    },
)

def _wasmtime_impl(_mctx):
    target_constraints = {}
    for key, spec in _TARGETS.items():
        _wasmtime_platform_repo(
            name = "wasmtime_" + key,
            url = spec["url"],
            sha256 = spec["sha256"],
            strip_prefix = spec["strip_prefix"],
            binary = spec["binary"],
        )
        target_constraints[key] = spec["os"] + ":" + spec["cpu"]
    _wasmtime_hub_repo(
        name = "wasmtime",
        targets = target_constraints,
    )

wasmtime = module_extension(implementation = _wasmtime_impl)
