# RVV register groups and the QEMU 10 startup fault

This covers the RVV portion of #608, based on `47507c691`. See the
[source kernel report](source-vvec-profiles.md) for #587. The hardware
API operates on byte lanes. The JSON decoder and its dispatch are unchanged.

## Reproduction

The original Ubuntu 26.04 failure reproduces with the GNU loader alone
under QEMU 10.2.1 using `-cpu rv64,v=true,vlen=128`. The instruction
trace ends at `c.zext.w` (Zcb) in the RVA23 loader before the application
starts. The QEMU 10 job uses `-cpu max` with V explicitly enabled or
disabled. Ubuntu 24.04 retains its QEMU 8 `rv64` job.

The failing probe used the RISC-V GNU loader from Ubuntu's
`libc6-riscv64-cross` 2.43-2ubuntu2cross1. On a host with that cross
runtime installed, the loader can be tested independently of Rust and
of the Vesper code.

```text
qemu-riscv64 -cpu rv64,v=true,vlen=128 -d in_asm -D /tmp/rv64.log /usr/riscv64-linux-gnu/lib/ld-linux-riscv64-lp64d.so.1 --version
qemu-riscv64 -cpu max,v=true,vlen=128 /usr/riscv64-linux-gnu/lib/ld-linux-riscv64-lp64d.so.1 --version
```

The first process exited with status 132. The second printed the loader
version. The vector-off probe also worked on `max,v=false`.

## Register groups

`Rvv::detect()` retains M1. `Rvv::detect_with_lmul` checks the requested
register group before any operation can use it. The 256-byte capacity
gives the following test matrix.

| VLEN in bits | Accepted groups | Rejected as too large |
| --- | --- | --- |
| 128 | M1, M2, M4, M8 | None |
| 256 | M1, M2, M4, M8 | None |
| 512 | M1, M2, M4 | M8 |
| 1024 | M1, M2 | M4, M8 |

The RVV backend uses disjoint groups starting at v8 and v16. Prefix masks
compare byte indices with the last active index so that 256 active lanes
remain representable at e8. The whole-buffer scanner advances by the VL
returned by the hardware and preserves its accumulator across short strips.

## Results

Under QEMU 8.2.2 and 10.2.1, the seven `vvec` tests passed at every
width above and with V disabled. The eight `vesper-serde-seed`
`simd_scalable` tests also passed in the QEMU 10 matrix. These are
emulated functional checks. Physical RVV hardware was unavailable.

The GNU-linked runs used the Ubuntu 24.04 and 26.04 cross runtimes
respectively. Every enabled run required RVV. A disabled run now also
asserts its absence. The tests compare active masks, sparse access,
arithmetic and both scanners against a scalar oracle, including guard
pages. The Aspect hardware CI command-plan tests passed locally.

The vector-off assertion is shared with SVE. On QEMU 10.2.1, the SVE
profile, feature detection and guard-page tests passed for 128, 256,
384, 512 and 2048 bits and with SVE disabled. These additional checks
used the AArch64 musl build with `--no-default-features`.

## Source-kernel checks

`crates/vesper-simd/tests/source.ves` contains one profile-polymorphic
kernel with two guarded entry points. It returns the count and XOR and
updates only the matching bytes in a mutable slice. The target test links
the actual emitted object. It compares the return value and the complete
buffer with a scalar oracle at zero, one, VL−1, VL, VL+1, 2×VL+1 and
65,539 bytes. The guard-page test runs the kernel against a protected
boundary. The disabled entry returns a sentinel without touching the view.

The CI tasks use the target, linker, CPU list and feature requirements in
[`scalable-vectors.yml`](../../.github/workflows/scalable-vectors.yml).
For example, with the GNU cross toolchain and QEMU 10 installed, a
single-width run plus the vector-off control is reproducible with

```text
env TARGET=riscv64gc-unknown-linux-gnu LINKER=riscv64-linux-gnu-gcc aspect ci build-scalable-vectors
env TARGET=riscv64gc-unknown-linux-gnu LINKER=riscv64-linux-gnu-gcc QEMU=qemu-riscv64 CPUS=max,v=true,vlen=128 REQUIRE=VESPER_REQUIRE_RVV WITHOUT=max,v=false aspect ci test-scalable-vectors
```

Local source runs used self-contained musl binaries and Rust LLD. This
isolates vector execution from changes in the GNU loader. Cranelift's
`--no-opt` objects passed the source test on QEMU 8 and 10 across all
11 width and disabled configurations. Optimized AArch64 objects passed
all eight tests per configuration with the default Vesper port. The
standalone Stage 2 AArch64 object passed the source test at the same five
SVE widths and with SVE disabled under both emulator versions.

The optimized RISC-V object linked with the default Vesper port also
passed all eight tests on both emulators at 128, 256, 512 and 1024 bits
and with V disabled. Every enabled run covers M1, M2, M4 and M8, including
the capacity failures in the table. `runtime::with_lmul` scopes a group
to a call and restores the previous thread-local selection. A failed
capacity probe never substitutes M1.

The final runtime export and mask changes were retested with the
standalone AArch64 and Cranelift RVV source objects. All eight tests
passed in each of 22 configurations, for 176 test executions. These
include all four disabled-vector runs. QEMU 10 used the `max` RISC-V
CPU model and QEMU 8 used `rv64`.
