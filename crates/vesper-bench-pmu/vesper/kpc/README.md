# KPC counter window

The `@vesper/bench-kpc` library in `provider/` resolves the private macOS
kperf symbols dynamically. Call `open(origin)` with a unique session ID,
pair `before_window` with `after_window`, then consume the linear session
with `close`. The caller must serialize access to process-wide counting
and keep the session on the opening thread. The provider saves both
counting masks and attempts both restorations on setup failure or close.
The shared Vesper window logic rejects stale tokens, foreign threads,
regressing counters, empty intervals and missing events.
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

Exit 0 requires positive event deltas, elapsed time and successful restoration.
Exit 1 reports a measurement or restoration failure. Missing symbols,
insufficient privilege, or an unsupported counter count give exit 77.
