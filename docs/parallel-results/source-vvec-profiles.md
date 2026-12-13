# Source vector kernels and RVV register groups

Work for #587, based on `47507c691`.
[Chapter 14 of the manuscript](../manuscript/README.md) defines the language.

## Source kernels

```vesper
fn count[P: IsaProfile](in src: Slice[u8], n: u64, delim: u8) -> u64 eff [Isa[P]] {
    let needle = VVec::splat[P, u8](delim);
    let mut hits: u64 = 0;
    let mut at: u64 = 0;
    loop {
        if at >= n { break; }
        let m: VMask[P, u8] = P::active_mask[u8](at, n);
        let chunk = VVec::load_masked(in src, at, m, 0);
        hits = wrapping_add(hits, chunk.simd_eq(needle).and(m).count_ones());
        at = wrapping_add(at, P::lanes[u8](m));
    }
    hits
}
```

Pass the slice length as `n`. A caller with `Isa[Baseline128]` can call
`count[Baseline128](in src, n, delim)`. The source loop advances by the
active count, so an empty slice executes no loads and the last strip has
no separate remainder loop. A store takes
`VVec::store_masked(inout dst, at, m, chunk)`.

* The compiler specializes a function with one `IsaProfile` parameter
  for each requested profile, including calls that pass the profile on.
  The ordinary capability checker applies to each instance.
* The implementation uses 128, 256 and 512 bits for Baseline128, Avx2 and
  Avx512. The supported elements are u8, u32, u64, i64, f32 and f64.
  A source vector has a distinct type from a fixed vector of equal width.
  Operations use the fixed vector implementation, including fused multiply-add
  and bit conversions. A conversion changing the total width returns the
  corresponding fixed vector with the same lane count.
* A full strip with every lane enabled uses the full-width path. Otherwise
  the native code intersects the mask with the available slice and tests each
  lane before accessing it. Disabled loads return the scalar passthrough.
  Disabled stores leave the destination untouched. The evaluator uses
  the same rule, even when the offset exceeds the view length.
* The fixed-width Cranelift implementation uses 128-bit chunks. Scalable
  byte operations call `vesper_scalable_u8` on the corresponding target.
  The callable ABI has six machine words for the operation, an output
  address and up to four operands. A vector slot reserves 256 bytes and
  a predicate reserves 32. Only the current thread's live prefix participates.
  The source SVE2 probe checks SVE2 before reading the hardware length.
  The RVV probe accounts for the requested LMUL and rejects oversized groups.
  Unsupported scalable shapes and operations are diagnosed before emission.
* The evaluator uses the hardware length only for the corresponding profile.
  Cross-target objects defer the scalable capability probe to execution.
  A mismatched architecture rejects the vector operation. The existing
  target flags still decide fixed-width `Isa::supported[P]()` checks.
* For a host call, `SimdKernel::compile(&module, "count", true)` checks and
  specializes the entry, and `kernel.call(&mut [src.into(), n.into(), delim.into()])`
  can be reused for different slices. Here `src` has type `&[u8]`, `n` is
  `u64` and `delim` is `u8`. A mutable output requires an exclusive borrow.
  The argument types and modes are checked before the call. A tuple result
  reserves a return slot in the eight-word ABI. Padded element layouts,
  pointer results and additional capabilities are rejected. The one-shot
  forms are `dispatch_simd_with_args` and the nullary `dispatch_simd`.

## Standalone Stage 2

The checker specializes the profile parameter before lowering the program.
The Place IR carries the scalable profile explicitly. A predicated sequence
access carries four operands so the evaluator and emitters can distinguish
it from an implicit tail mask. Fixed-width labels retain their old encoding.

The standalone backend keeps local vectors and masks in typed frame slots.
It emits 128-bit register operations on x86-64 and AArch64. Inactive lanes
of a masked memory access use a private word on the stack. Empty views can
even have an inaccessible backing header. Baseline x86 uses the scalar
math import for a single-rounding fused multiply-add. AArch64 uses the
vector instruction. Only the baseline fixed profile is advertised by these
standalone targets.

An AArch64 SVE2 object uses the same scalable runtime import as Cranelift.
Link target code with the corresponding SIMD runtime. The standalone
native generator has no RISC-V machine backend. RVV objects in this report
come from Cranelift. Standalone WebAssembly vector emission, general vector
parameters at the public native ABI and scalable elements other than bytes
remain outside the implemented surface.

## Validation

```text
cargo +1.100.0 test --locked -p vesper --lib --test vvec --test vector --test vector_slice_io --test vector_f32 --test regions --test regions_backends
cargo +1.100.0 test --locked -p vesper --test self_host_check_post_checks --test self_host_check_core_typing_exprs -- vector --nocapture --test-threads=1
env CHECK_HARNESS_LOAD_WORKERS=1 cargo +1.100.0 test --locked -p vesper --test self_host_run -- run_matches_rust --nocapture --test-threads=1
cargo +1.100.0 test --locked -p vesper-stage2-gate --test fixed_point -- stage2_native_objects --nocapture
```

* The first command passed all 269 tests on x86-64, including 187 library
  tests and 82 integration tests. The differentials
  exercise optimized and unoptimized evaluation and JIT execution.
  Cross-object tests check both supported targets and an incompatible ISA.
  The AArch64 Baseline128 scanner ran under QEMU 10.2.1's Cortex-A72
  model at lengths 0, 1, 15–17, 31–33, 63–65 and 4099. The sparse
  mask and fused arithmetic examples also passed.
* The self-hosted evaluator ran all 343 runnable programs in six modes
  with zero differences in 2,058 comparisons. There were no declines.
  The corpus loader skips modules that lack a parameterless, effect-free
  `main` before checking their bodies. It checks the resolved signature
  again before execution. The debug evaluator needs the same stack as the
  loader for deeply nested expressions. Runs with one and two loader
  workers yielded the same counts. The Vesper expression type checker
  matched Rust on the
  profile scanner with a masked store. All 20 vector diagnostic cases
  matched Rust, including 18 diagnostics and 17 with help text. The
  checker declined none of these cases.
* The standalone gate fixture is in
  `crates/vesper-stage2-gate/tests/support/native_borrowed.rs`.
  The seed-built native compiler emitted eleven x86-64 ELF objects.
  The linked C driver passed, including the inaccessible empty view,
  guarded tails, sparse writes, dynamic shifts, lane selection, shuffle
  and fused rounding. The UTF-8 literal test covers the end of the
  string and `u64::MAX`. AArch64 ELF objects for the five vector entries
  also ran under QEMU 8 and 10 on Cortex-A72. That driver checked a
  mutable subview at lengths 0 through 257 and 65,539. The compiler
  also emitted those five entries for x86-64 and AArch64 Mach-O and
  x86-64 COFF. The complete `stage2_native_objects` gate passed, including
  165 of 165 corpus programs on each of the five targets. The gate
  checks the SVE2 runtime import on
  both AArch64 targets and requires a typed decline for SVE2 on x86-64
  and for RVV on both architectures.
* The workspace held the seed pointer. The native gate used a temporary
  source copy with the matching Git LFS object, verified against the
  pointer's SHA-256. Wasmtime 51.0.1 rebuilt the compiler from that seed.
  Stages B and C were byte-identical, with SHA-256
  `c2effa7a9e4a80044e2c06c82a7e0b0257048d1523d517ba95aa06e0c7e9f054`.
  The seed and rebuilt compiler produced different native compiler Wasm
  binaries. Their emitted ELF objects matched byte for byte for the five
  fixed-width fixtures on each architecture and the AArch64 SVE2 kernel.
* All seven Win64 encoder tests passed. The encoder checks the last
  use of each vector before a call.
  A live vector still requires a full-width save and is rejected. When
  all vector temporaries have been consumed, the existing scalar call
  machinery suffices. The fused kernel ran with the Win64 calling
  convention on x86-64 Linux after converting the COFF text and adjusting
  the call relocation addend. This exercises the ABI on Linux. A Windows
  loader and Windows unwind handling were not tested locally.
* See the [hardware report](simd-serde-scalable-rest.md) for scalable
  source execution, register groups and the Ubuntu 26.04 startup fault.

The workspace passed `cargo +1.100.0 fmt --all -- --check` and
`cargo +1.100.0 clippy --workspace --locked --all-targets -- -D warnings`
with the port harness in check-only mode. Cargo emitted separate
manifest warnings for unused dependencies. The hardware CI command-plan
tests, `aspect maintenance bazel sync-build-files -- --check` and
`aspect ci check-automation-policy -- --base origin/main` passed.
The locally rebuilt Stage 2 CLI ran `lint --json` on all 43 changed
Vesper files. It reported no warnings or denials and marked the results
partial because it checked syntax only. The full native compiler package
check returned an empty diagnostic list.

The full `cargo +1.100.0 test --workspace --locked --no-fail-fast`
build was stopped before execution to avoid exhausting the 32 GiB
volume. With 2.3 GiB free, 20 of the compiler's 336 integration test
binaries had already used about 2 GiB. The separate workspace library
run passed all 121 test targets, with 1,227 tests passing and 172
ignored. The `vesper-tools` benchmark tests need the path to a built
compiler. With that path set, the six initial tool failures cleared.
The compiler integration results above are from the named test targets.

```text
env VESPER_COMPILER=/workspace/vesper/target/debug/vesper cargo +1.100.0 test --workspace --locked --lib --no-fail-fast -j 2 -- --test-threads=2
```

## Rust exit and performance

The existing Cargo default is `vesper-port`. The Vesper implementation
now counts a mask, finds its first and last active lanes and folds byte
lanes with add, AND, OR, minimum and maximum. XOR already had a hardware
implementation. The Rust reference remains available for the compiler's
bootstrap seed and differential tests. Rust still supplies hardware
capability tokens, CPU detection, executable memory, bounds checks and
the assembly leaves for SVE and RVV. The compiler now links the seed for
its JIT runtime and registers the function by address. Only the application
crate exports the unmangled AOT symbol, so an application can link both
crates. Removing the seed would make building the Vesper port depend on
its own output. A separate release executable linked both crates and
called the probe through each Rust path and through the C symbol.
The symbol table contained one unmangled definition.

```text
aspect ci flip-gate -- vesper-simd
aspect crate simd test-port
cargo +1.100.0 test --locked --release -p vesper-simd -p vesper-simd-seed
cargo +1.100.0 test --locked --release -p vesper-simd --no-default-features
cargo +1.100.0 test --locked --release -p vesper-simd --lib -- abba_vvec --ignored --nocapture
```

Both configurations passed. The default build compares the Vesper arms
directly with the Rust reference. The SIMD port task passed both debug
builds and detected the deliberately divergent scanner.
The [crate gate](../../crates/vesper-simd/flip-gate.json) also runs the
seed, the differential at every byte width from 1 to 256 and two ABBA
workloads. The gate passed with zero differences in 5,660 cases. Each
of 2,048 trials checks all scalar operations. The other 3,612 compare
scans of empty, unaligned, partial and large inputs.

The x86-64 release ABBA test uses 30 paired epochs after two warmups,
eight operations per window, a 64 KiB scan and 4,096 masks. The two
gate runs used the same release binaries on a shared host. For the
second run, `taskset -c 4 env RUST_TEST_THREADS=2 aspect ci flip-gate -- vesper-simd`
kept the process on one logical CPU. The ratios report Vesper time
divided by Rust time. Lower is faster.

| Workload | Shared host, median [interval] | Pinned, median [interval] |
| --- | --- | --- |
| Count and XOR scan | 0.44× [0.44–0.47] | 0.26× [0.25–0.26] |
| Count and both edges of each mask | 2.78× [2.63–10.91] | 2.34× [2.27–2.39] |

The first mask implementation took a slice. The emitted code repeated
descriptor and length checks on the four fixed words. That version
measured 7.156–15.870×. Passing the four words by value removed those
checks. Three external calls per predicate still cost more than the
inlined Rust queries, so the mask regression remains open.
