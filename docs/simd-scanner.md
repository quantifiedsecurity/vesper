# Native SIMD scanner

`vesper simd scan input.bin --delimiter 10 --json` counts the bytes equal to a
delimiter and XORs all bytes of a file using Baseline128 native code. The
command reads 64 KiB chunks, keeps input memory bounded, and reports results
only after EOF. The JSON report includes the target, ABI, codegen version and
settings, enabled ISA flags, vector width and tail strategy. Without `--json`
it prints the byte count, delimiter count and XOR.

The scanner is a Vesper block program (`@vesper/simd`) encoded by the Vesper
native backend; there is no JIT compiler and no Cranelift. The `vesper-simd`
crate embeds the machine code and loads the host's code with
`vesper-native-link`, and it also emits x86_64 and AArch64 Linux ELF objects.
See [`crates/vesper-simd`](../crates/vesper-simd/README.md) for the library
API.

On x86_64, runtime detection checks SSE3, SSSE3, SSE4.1 and SSE4.2, and code
generation uses exactly that baseline rather than the host's higher features.
AArch64 checks NEON. Unsupported hosts, and the AVX2, AVX-512, SVE2 and RVV
profiles, return explicit errors.

Full 16-byte chunks use unaligned vector loads; the remainder uses checked
scalar loads. Tests compare every byte value and delimiter, unaligned inputs,
every remainder length and larger inputs against a scalar reference, and Unix
guard pages check both ends of slices. With AArch64 binutils and QEMU
installed, `aspect acceptance test-simd-aarch64` runs the emitted scanner
without a target libc and checks 9,600 cases against independently computed
scalar results: offsets 0–31, lengths 0–95 and large buffers, with delimiters
0, 7 and 255. QEMU execution is functional validation, not Arm performance
evidence.

This implements the delimiter/XOR example from
[manuscript §13](manuscript/README.md) as a library and command. Source
`Isa[P]` effects, general vector syntax, egglog vectorization and Lean
equivalence proofs are not implemented. No throughput claim is made.
