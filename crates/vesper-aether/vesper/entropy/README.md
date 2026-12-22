# Clone entropy

`@vesper/aether-entropy` gathers fresh bytes for a single snapshot clone.
This directory builds it for x86-64,
[`../entropy-aarch64-linux`](../entropy-aarch64-linux/src/lib.ves) and
[`../entropy-aarch64-macos`](../entropy-aarch64-macos/src/lib.ves) for
AArch64 with RNDR. All three mix through
[`@vesper/aether-entropy-mix`](../entropy-mix/src/lib.ves), and
`@vesper/aether-fork` takes the result through `gathered_clone_entropy`.
`gather_entropy(inout output)` requires exactly 32 output bytes. On
success it returns `Some((hardware, os))`, with each boolean indicating
a source that contributed a complete 32 bytes. It returns `None` without
writing the output if both sources fail or the buffer length is wrong.

The hardware path asks the [x86-64 RNG](../../vesper-rng/x86_64/src/lib.ves)
for four little-endian RDRAND words. A failed word discards the entire
hardware sample. The OS path reads exactly 32 bytes from `/dev/urandom`
through `@vesper-std/fs`. It runs even when the hardware path succeeds.

`mix_entropy(in hw, in os, inout output)` exposes the deterministic step
for comparison with the Rust BLAKE3 implementation. An absent source
uses an empty slice. Each present source must supply exactly 32 bytes.
The input to `@vesper-std/hash` BLAKE3 key derivation is the hardware
presence byte, any hardware bytes, the OS presence byte and any OS bytes.
The context is `vesper.aether.clone-entropy/1`.

On Linux x86-64, `CloneEntropy::gather` uses Vesper by default. Other
platforms continue to gather and mix the sources in Rust.
The Rust wrapper owns the output and clears it on drop. The Vesper code
clears the source and mixing buffers before releasing them. This does
not guarantee erasure of temporary copies inside the hash implementation.

## Validation

Run the evaluator vector and refusal tests, then compare the exported
ABI to Rust on 256 deterministic source pairs in all four availability
combinations. The Cargo tests also cover malformed buffer lengths and
compare OS source availability on the live host.

```
vesper test crates/vesper-aether/vesper/entropy
aspect ci flip-gate -- aether-entropy --portable
cargo +1.100.0 test --locked -p vesper-aether --lib entropy::
bazel test --config=stage2-ports //crates/vesper-aether:port_fork_test
```

To require hardware entropy as well as user-mode faults, run the shared
snapshot tests with both host requirements enabled.

```
VESPER_REQUIRE_HW_RNG=1 VESPER_REQUIRE_UFFD=1 cargo +1.100.0 test --locked -p vesper-aether --features vesper-port,uffd --test shared_memfd
```

The ABBA test measures mixing for 256 fixed pairs of complete inputs.
Source generation and device I/O are outside the timed windows.

```
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib abba_entropy_mix -- --ignored --nocapture --test-threads=1
```
