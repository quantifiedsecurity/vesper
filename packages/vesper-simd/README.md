# @vesper/simd: SIMD scanner and scalable vectors

This package implements the delimiter-count and XOR scanner of
[manuscript §13](../../docs/manuscript/README.md) and the portable profile of
§14.3's length-agnostic `u8` vectors.

## Scanner

`scan(in data, delimiter)` answers the number of bytes equal to `delimiter` and
the XOR of all bytes. It loads whole 16-byte chunks as vectors when
`Isa::supported[Baseline128]()` and takes the remaining bytes one at a time, so
no load runs past the slice. Without Baseline128 it uses the scalar arm in
`vvec`.

`src/scanner.ves` also writes the scanner as a block program encoded by the
Vesper native backend, with the C ABI
`(const uint8_t *, uint64_t, uint8_t, uint8_t *) -> uint64_t` under the symbol
`vesper_simd_scan_baseline128_v1`:

- `scanner_code(target)` answers the machine code for x86-64 System V, AArch64
  or Windows x64.
- `emit_object(target, profile)` answers an x86_64 or AArch64 Linux ELF object,
  and `metadata(target)` its ABI, codegen version, settings, enabled ISA flags,
  vector width and tail strategy.

The baseline is SSE3, SSSE3, SSE4.1 and SSE4.2 on x86-64 and NEON on AArch64;
`check_features` and `profile_support` decide whether a host with given
features runs it. Only `Baseline128` has code: `Avx2`, `Avx512`, `Sve2` and
`Rvv1` answer `UnsupportedProfile`.

`@vesper/simd-host::loaded` runs that machine code. `load(profile)` checks the
running CPU, maps the code for the host and answers a `Scanner` with its
metadata, `scan` calls it and `unload` releases the mapping. The mapping is the
operating system's own calls (`packages/vesper-simd-host/sys/`), writable and
then executable, never both, and the x86-64 CPU check is a CPUID function mapped
the same way. It supports x86-64 on Linux and Windows, and AArch64 on Linux and
macOS.

## Vector profile

`@vesper/simd::vector` is the portable reference for length-agnostic vectors:
`Scalar::new(lanes)` (1 to 256), `LaneMask`, and `LaneVector` with masked loads
and stores, comparisons, lane-wise operations and reductions. A strip may run
past the end of a slice; an active lane past it is `OutOfBounds`.

## Fixed-width source kernels

The compiler compiles `VVec[Baseline128, T]`, `VVec[Avx2, T]` and
`VVec[Avx512, T]` source to 128-bit vector instructions, 16 bytes at a time. On
x86-64, `Isa::supported[Avx2]()` and `Isa::supported[Avx512]()` answer true when
the build's target features include the profile, and otherwise ask the running
CPU. On RISC-V, fixed-width vectors lower lane by lane to scalar instructions,
so a `Baseline128` kernel runs without the vector extension.

## Scalable hardware

[`@vesper/simd-host`](../vesper-simd-host) runs the vector operations on the
running CPU's AArch64 SVE or RISC-V Vector 1.0 unit. `open(isa, group)` maps
them as machine code and answers a `VectorUnit` with its lanes, whose
predicates, masked loads and stores, comparisons, lane operations, XOR
reduction and one-block scanner work on the program's own buffers. `lanes`
answers what a kernel of the scalable profile gets and `vector_bytes` the
register length.

## Scalable source kernels

The compiler compiles `VVec[Sve2, T]` and `VVec[Rvv1, T]` source, for every
lane type `T` of a vector, to SVE and RVV machine code
([`@vesper/simd-code`](../vesper-simd-code)), which each object that uses it
defines for itself. `Isa::supported[Sve2]()` and `Isa::supported[Rvv1]()` ask
Linux for the running CPU's instruction sets and answer false on every other
system. An RVV kernel uses register groups of one register.

A scalable vector has these operations of a fixed-width one: `splat`,
`P::active_mask`, `load_masked` and `store_masked` on a slice of its lane type,
`P::lanes`, the six comparisons, `select`, the lane arithmetic, bitwise
operations, shifts and reductions of its lane type, `sqrt`, `abs`, `neg` and
`mul_add` for floats, `to_bits` and `from_bits`, and on masks `and`, `or`, `xor`,
`not`, `count_ones`, `any` and `all`. A shift takes its amount modulo the lane's
bits, and a reduction covers every lane of the register. The compiler refuses to
build the other operations
([#9122](https://github.com/robot-head/vesper/issues/9122)).
`tests/executable/simd-scalable/src/kernel.ves` is one such kernel.

## Checks

```sh
aspect acceptance test-goldens                 # tests/executable/simd
aspect ci check-simd-lean-model                # lean/SimdScanner.lean
aspect ci test-scalable-vectors                # tests/executable/simd-scalable under QEMU
```

The `SIMD host runtime` workflow builds and runs the replay on macOS and Windows
with the pinned bootstrap `vesper`, so the loaded scanner's system calls run on each.

The object acceptance runs build the emitter with the Stage 2 seed and run its
objects against scalar references, with guard pages on x86-64 and under QEMU on
AArch64:

```sh
aspect bootstrap stage2 -- run bootstrap/stage2-seed/stage2.wasm packages/vesper-simd-native /tmp/simd-native.wasm
aspect acceptance test-simd-x86-64 -- --native-component /tmp/simd-native.wasm
aspect acceptance test-simd-aarch64 -- --native-component /tmp/simd-native.wasm
```

The Lean model covers the scanner's algorithm and the bounds of its reads, not
the native backend's instruction selection or machine code.
