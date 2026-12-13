# Vesper SIMD scanner milestone

This library implements the delimiter-count and XOR example from [manuscript §13](../../docs/manuscript/README.md)
using real machine code from the Vesper native backend (no Cranelift). Its safe Rust entry accepts `&[u8]` and
returns `ScanResult { matches: u64, xor: u8 }`.

```rust
use vesper_simd::{Baseline128Capability, JitScanner};

# fn example() -> Result<(), vesper_simd::Error> {
let capability = Baseline128Capability::detect()?;
let scanner = JitScanner::compile(capability)?;
let result = scanner.scan(b"record\nrecord\n", b'\n');
assert_eq!(result.matches, 2);
# Ok(())
# }
```

The default Cargo and Bazel builds use the Vesper port for the scanner,
profile decisions and scalar vector operations. The compiler still links
the bootstrap seed. Run `aspect ci flip-gate -- vesper-simd` for the port,
bootstrap, differential and ABBA checks. Use
`cargo test -p vesper-simd --no-default-features` to test the Rust
reference separately.

The scanner is the Vesper native backend's encoding of one block program
(`vesper/src/scanner.ves`, `@vesper/simd`). The crate embeds the resulting
machine code and objects (`src/code/bytes.rs`, because the compiler's own build
graph links a Rust seed copy that cannot call the port) and loads the host's
code with `vesper-native-link`; there is no JIT compiler. The `vesper-port`
tests check that the embedded bytes equal what the port encodes today:
`VESPER_SIMD_BLESS=1 cargo test -p vesper-simd` rewrites them after a change to
the program. The same feature runs the scalar arm of every `vvec` operation
(`vesper/src/vvec.ves`) in Vesper, on lane and mask buffers lent in place; the
SVE and RVV arms stay Rust `asm!`. The code is x86-64 System V, Windows x64
and AArch64 (Linux, macOS). The tests run the Windows code on any x86-64 Unix
host through `extern "win64"` and check that it keeps xmm6 through xmm15.

`Baseline128Capability` has a private constructor and can be obtained only after
runtime feature detection. On x86_64 detection checks SSE3, SSSE3, SSE4.1, and
SSE4.2 before executable code creation. Codegen enables exactly that SSE preset;
it does not inherit host AVX, BMI, FMA, or POPCNT settings. AArch64 checks NEON and
uses the backend baseline without SVE extensions. Both the token and scanner
remain local to a thread; they do not provide a scheduling portability proof.

The compiled loop loads a full 128-bit chunk only when its starting offset is
below `len & !15`. It uses vector byte equality and vector XOR, with lane
extraction for reductions; no POPCNT feature is assumed. Remainders use scalar
loads individually guarded by `offset < len`. There is no speculative full-width
load for a short tail and no alignment precondition. The executable mapping remains
owned across calls and clones, and its executable memory is freed on the final
drop, including cleanup after codegen errors. No executable pointer is exposed.

`ObjectArtifact::emit(ElfTarget, IsaProfileKind::Baseline128)` generates real
x86_64 or AArch64 Linux ELF relocatable objects without executing them or
asserting the host supports their ISA. `bytes()`, `clif()`, and `metadata()`
expose the object and its exact profile, target, ABI version, codegen version,
shared settings, enabled optional ISA flags, width, and tail strategy. Cache
consumers must also bind implementation identity. The exported raw C ABI and
foreign-caller obligations are documented on `ObjectArtifact`.

`profile_support` and `compile_profile` reject Avx2, Avx512, Sve2, and Rvv1 with
`UnsupportedProfile`, even on hardware that supports them: the scanner and
object paths are Baseline128 only. Scalable vectors live in `vesper_simd::vvec`
(below). This crate does not implement 256/512-bit fixed vectors,
source-language `eff [Isa[P]]` typing or lowering, egglog vectorization, float
FMA rewrites, wire-layout integration, or Lean SIMD proofs. It makes no
performance, zero-allocation, or compiler-correctness claim.

Validation commands while isolated from the parent workspace:

```sh
cargo test --manifest-path crates/vesper-simd/Cargo.toml
cargo clippy --manifest-path crates/vesper-simd/Cargo.toml --all-targets -- -D warnings
cargo run --manifest-path crates/vesper-simd/Cargo.toml --example emit_objects -- /tmp/vesper-simd-objects
```

The tests cover seeded differential results, all byte values and delimiters,
every scalar tail, unaligned subslices, empty/large inputs, retained code
lifetime after cloning, embedded code equal to the Vesper backend's, rejected profiles, simulated feature checks that cannot
mint capabilities, actual ELF architecture/symbols, and inaccessible guard pages
on Unix. Native tests explicitly report unavailable Baseline128 hosts rather
than executing unsupported instructions. AArch64 object generation is tested
on x86_64; AArch64 native Rust execution requires a separate target runner.

## Standalone native object emitter

`@vesper/simd-native` builds the Baseline128 scanner with Vesper's machine
encoder and ELF writer (the program is in `@vesper/simd`, the package the
Rust crate's tests check its embedded code against). It emits the same scanner
symbol and C ABI for `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`.

```sh
aspect bootstrap stage2 -- run bootstrap/stage2-seed/stage2.wasm crates/vesper-simd/modules/native /tmp/simd-native.wasm
aspect acceptance test-simd-x86-64 -- --native-component /tmp/simd-native.wasm
aspect acceptance test-simd-aarch64 -- --native-component /tmp/simd-native.wasm
```

To write an object directly, run the component with the target triple and
output path as arguments. Grant it access to the output directory.

## Scalable vectors (`vvec`)

`vesper_simd::vvec` implements §14.3's length-agnostic strip-mined predication
for `u8` lanes. Choose a profile with `Scalar::new(lanes)` (any
1..=256, the portable reference), `Sve::detect()` (AArch64 SVE, `cntb` bytes) or
`Rvv::detect()` (RVV 1.0, `vlenb` bytes at `e8, m1`). Hardware tokens have
private fields, exist only after run-time detection and are `!Send` (the SVE
vector length is per-thread state).

`Rvv::detect_with_lmul(Lmul::M2)` requests a two-register group. The
supported multipliers are `M1`, `M2`, `M4` and `M8`. The mask and lane
buffers hold up to 256 byte lanes. For example, at VLEN 512, M4 uses
all 256 lanes and M8 returns `VvecError::VectorTooLong`. The ordinary
`detect()` call keeps M1. A scanner must use the value returned by
`lanes()` for that group, including when computing a tail predicate.

Source kernels compiled for `Sve2` and `Rvv1` import
`vvec::runtime::vesper_scalable_u8`. Link the target's SIMD runtime when
using these objects. The source-level SVE2 probe also checks SVE2, since
the hardware API can run on an SVE-only host. Use
`vvec::runtime::with_lmul(Lmul::M4, || ...)` around an RVV kernel call
to change the group for the calling thread. The previous group is restored
on return or unwind. The source probe returns false if the group is too wide.

```rust
use vesper_simd::vvec::{IsaProfile, Scalar, VVec, scan_record_delimiters};

let p = Scalar::new(48).unwrap();
let data = b"a,b,c";
let mask = p.active_mask(0, data.len()); // whilelo / vsetvli
let v = VVec::load_masked(data, 0, &mask, 0).unwrap();
assert_eq!(v.simd_eq(&VVec::splat(p, b',')).and(mask).count_ones(), 2);
assert_eq!(scan_record_delimiters(p, data, b','), (2, data.iter().fold(0, |a, b| a ^ b)));
```

`active_mask(offset, total_len)` is the governing predicate of a strip;
`load_masked`/`store_masked` touch only active lanes (SVE `ld1b`/`st1b` under a
predicate, RVV `vle8.v`/`vse8.v` under `v0.t`), so a strip may run past the end
of a slice, and an active lane past it is `VvecError::OutOfBounds`. A Unix guard
page test checks that inactive lanes are never read. Lane operations are
`simd_eq`, `simd_lt`, `bit_xor`/`and`/`or`, `wrapping_add` and `reduce_xor`;
masks are bit sets with `and`, `or`, `xor`, `and_not`, `!`, `count_ones`.
`vvec::kernels::scan` runs the whole scanner loop in one `asm!` block.

Rust's SVE and RVV intrinsics are unstable, so the backends are stable `asm!`
in `src/vvec/sve.rs` and `src/vvec/rvv.rs`, each with a register and memory
contract. Vector values cross operations through memory, so the per-op API is
a reference shape, not a fast path. The tests (`tests/vvec.rs`) compare every
operation and both scanners with the scalar reference at the profile's own
length; `.github/workflows/scalable-vectors.yml` runs them under QEMU user mode
at SVE 128/256/384/512/2048 bits and RVV VLEN 128/256/512/1024. The RVV
matrix covers QEMU 8 and 10. These runs check functional behaviour.
See the [source kernel report](../../docs/parallel-results/source-vvec-profiles.md)
for the separate compiler implementation and the QEMU 10 diagnosis.
