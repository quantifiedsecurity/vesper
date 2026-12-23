# Clone entropy

`@vesper/aether-entropy` gathers fresh bytes for a single snapshot clone.
This package builds it for x86-64 and AArch64.
[`aether-entropy-aarch64-linux`](../vesper-aether-entropy-aarch64-linux/src/lib.ves) and
[`aether-entropy-aarch64-macos`](../vesper-aether-entropy-aarch64-macos/src/lib.ves) build it for
one AArch64 system, asking its C library whether the CPU has RNDR. All three mix through
[`@vesper/aether-entropy-mix`](../vesper-aether-entropy-mix/src/lib.ves), and
`@vesper/aether-fork` takes the result through `gathered_clone_entropy`.
`gather_entropy(inout output)` requires exactly 32 output bytes. On
success it returns `Some((hardware, os))`, with each boolean indicating
a source that contributed a complete 32 bytes. It returns `None` without
writing the output if both sources fail or the buffer length is wrong.

The hardware path asks the [CPU's RNG](../vesper-aether-rng/src/lib.ves)
for four little-endian words: RDRAND on x86-64 and RNDR on AArch64 Linux.
There is no such path on AArch64 macOS, or on a CPU without the instruction. A failed word discards the entire
hardware sample. The OS path reads exactly 32 bytes from `/dev/urandom`
through `@vesper-std/fs`. It runs even when the hardware path succeeds.

`mix_entropy(in hw, in os, inout output)` exposes the deterministic
mixing step. An absent source uses an empty slice. Each present source
must supply exactly 32 bytes.
The input to `@vesper-std/hash` BLAKE3 key derivation is the hardware
presence byte, any hardware bytes, the OS presence byte and any OS bytes.
The context is `vesper.aether.clone-entropy/1`.

The code clears the source and mixing buffers before releasing them.
This does not guarantee erasure of temporary copies inside the hash
implementation.

## Validation

The evaluator runs the vector and refusal tests. The executable check
replays recorded mixes, including refused inputs.

```
vesper test packages/vesper-aether-entropy
vesper build tests/executable/aether-entropy -o aether-entropy
./aether-entropy
```
