"""Install the independent receipt checker beside a native Vesper executable."""

load("@bazel_skylib//rules:copy_file.bzl", "copy_file")

def receipt_checker_files(directory):
    base = directory.replace("-", "_") + "_receipt_"
    copy_file(
        name = base + "checker",
        src = "//tools/receipt-component:receipt_checker_component",
        out = directory + "/vesper-receipt-checker.wasm",
    )
    for platform, suffix in [("windows", ".exe"), ("unix", "")]:
        copy_file(
            name = base + platform,
            src = "@wasmtime//:wasmtime",
            out = directory + "/vesper-receipt-runtime" + suffix,
            is_executable = True,
        )
    return [":" + base + "checker"] + select({
        "@platforms//os:windows": [":" + base + "windows"],
        "//conditions:default": [":" + base + "unix"],
    })
