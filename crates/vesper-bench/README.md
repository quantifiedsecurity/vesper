# Bounded paired callback measurements

This crate is the callback runner that Rust crates measure with. The run loop
and the clock are Rust. The configuration check, the epoch fold and the
median-ratio analysis are Vesper: the [`@vesper/bench`](../../packages/vesper-bench/README.md)
package, which `build.rs` links through [`port/runner`](port/runner/src/lib.ves).
The `vesper-port` feature is accepted for dependents and changes nothing.
Vesper programs use `@vesper/bench` directly.

`run_abba(config, &mut baseline, &mut candidate)` executes real `BenchCase`
callbacks using `std::time::Instant`. A measured epoch contains four windows in
fixed **A/B/B/A** order. Every window prepares its owned inputs and output-vector
capacity before the start reading, then consumes one input per body call. Output
teardown and disposal of unused inputs follow the end reading, including on
returned callback/clock errors. The first callback error is returned after all
available cleanup; later cleanup errors are counted. Generic callbacks remain
responsible for their consumed inputs, termination and panics.

Reported elapsed values are **nanoseconds**, not CPU cycles. Units do not imply
clock resolution or accuracy. Per-window totals include loop, input moves,
callback dispatch/adapter work, `std::hint::black_box` and output storage overhead.
No calibration is subtracted. Untimed setup can still affect caches and subsequent
execution; exclusion from a clock interval does not establish zero distortion.
The harness allocates host vectors and does not establish zero allocation,
spill-free barriers, thread pinning or scheduler isolation.

`RunConfig` defaults to 12 measured epochs, one warmup epoch and 128 operations
per window. Measured and warmup epochs have hard caps of 64 each; windows contain
1..=65,536 body calls. Total warmup/measured calls are checked against an explicit
budget, capped at 10,000,000. A total elapsed budget (1ns..=600s, default 10s) is
checked between/after windows and before returning. It cannot interrupt a
nonterminating callback or preempt long setup/body/cleanup. Generic input/output
sizes and callback-owned allocations are not bounded in bytes by this API.
Adapter vector reserve failures return an error; process OOM/panics are outside
the recoverable-error contract.

The runner is measurement-only and never applies a regression threshold.
`RunReport` exposes its provider/units, four windows and one `PairedSample` per
measured epoch, body-call count including warmups, and whole-run elapsed time.
`PairedSample` uses the sums of the two A durations and two B durations, with
equal operation counts per arm. Zero totals/operations fail. Warmups are not
included in statistical evidence.

`analyze_pairs(samples, max_regression_bp)` applies the
[population-median confidence gate](../../packages/vesper-bench/README.md#optional-population-median-confidence-gate)
to a report's pairs.

Run `cargo run --manifest-path crates/vesper-bench/Cargo.toml --example paired_callbacks`.
The example measures actual host kernels, validates body counts and positive
elapsed data and reports its optional median interval and gate. Its checks
intentionally accept any statistically valid noisy decision.
