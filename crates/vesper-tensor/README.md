# vesper-tensor

Bounded host tensor planning, the paged K/V cache, the decoder kernels and
greedy CPU inference for small Llama-architecture models (manuscript §28).
The crate documentation (`src/lib.rs`) describes the modules.

**Frozen for the Vesper port** (port wave P1 lane 8, claim
[#905](https://github.com/robot-head/vesper/issues/905)): the Rust code
takes bug fixes only. Two packages build it:

- `vesper-tensor-seed` (`seed/`) is the Rust build. The compiler links it
  until the Stage 2 retirement.
- `vesper-tensor` is the port-backed build, which library dependents
  (`vesper-fusion`, `vesper-gpu-compute`, `vesper-kinetic`) link. Under its
  `vesper-port` feature the element and block formats, the quantizers, the
  row decoder of `Matrix`, sampling, the K/V pool, attention, shape plans and
  the FP32 kernels forward to the Loom package `@vesper/tensor` in `vesper/`
  (`src/port.rs`). Those ports are above the 1.5x flip bar, so without the
  feature they run the Rust code.

**Vesper-only modules** (Rust-exit wave SH6 lane 11,
[#1406](https://github.com/robot-head/vesper/issues/1406)): the GGUF header
reader, the BPE prompt encoder, the llama2.c checkpoint and tokenizer
readers (`Config::validate`, `Model::from_llama2c`,
`Tokenizer::from_llama2c`) and the safetensors JSON header reader run
within 1.5x of the Rust build, so `src/` has no Rust implementation of
them: the package `vesper-tensor` runs only the port, and their frozen Rust
lives in `seed/src/engine/`, which only the seed builds (the compiler links
the seed until self-hosting Stage 2 retires it).

**Also Vesper-only since 2026-11-30** ([#4279](https://github.com/robot-head/vesper/issues/4279),
[#4304](https://github.com/robot-head/vesper/issues/4304); the owner waived the
1.5x bar for ports with full function and 0 differences): the K/V pool, the
quantized formats and kernels, sampling, shape plans and llama2.c decoding.
`vesper-port` is a default feature, `src/` has no Rust implementation of these,
and the seed holds it in `seed/src/shared/` (the Rust build of each module) over
`seed/src/engine/`. Attention keeps its SIMD path in Rust.

`port/test-port.sh` runs every test against both packages and checks that a
deliberately divergent port fails, so the seed's Rust engine is the
differential for the Vesper-only modules. The lane reports are
`docs/parallel-results/port-p1-tensor-formats.md` and
`docs/parallel-results/rust-exit-serde-tensor-alloc.md`.
