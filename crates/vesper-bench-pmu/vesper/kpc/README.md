# KPC counter window

The Vesper probe resolves the private macOS kperf symbols dynamically.
It checks the fixed-counter count, saves the two counting masks, reads
two samples and attempts to restore both masks even if a read fails.
The probe can affect system-wide accounting. The acceptance task skips
execution as root and does not request or change privileges.

Run `aspect acceptance test-host-packages --compiler /path/to/vesper`
on Linux x86-64, or select the independent compiler with
`--stage2 bazel-bin/vesper-cli.wasm` and Wasmtime on PATH.
Both Linux builds compiled and linked the callback bindings and
returned 77 because kperf was unavailable. This checks the missing
framework path only. Standalone Stage 2 also emitted an arm64 Mach-O
object for the provider's macOS AArch64 target. A live macOS counter
window, symbol compatibility and mask restoration remain unverified.

Exit 0 requires two nondecreasing readings and successful restoration.
Exit 1 reports a measurement or restoration failure. Missing symbols,
insufficient privilege, or an unsupported counter count give exit 77.
