# vesper-tensor

Bounded host tensor planning, the paged K/V cache, the decoder kernels and
greedy CPU inference for small Llama-architecture models (manuscript §28).
The crate documentation (`src/lib.rs`) describes the modules.

## Layout

The element and block formats, the quantizers and quantized kernels, the row
decoder of `Matrix`, sampling, the K/V pool, attention, shape plans, the FP32
kernels, the GGUF and safetensors header readers, the BPE prompt encoder and
the llama2.c checkpoint and tokenizer readers are the Loom package
`@vesper/tensor` in `vesper/`. The Rust modules in `src/` keep the public API
and forward to it through `src/port.rs` and the generated binding
`port/binding.rs`.

Rust remains for file mapping (`mmap.rs`), safetensors tensor access, the SIMD
kernels (`simd.rs`) and the SIMD attention path.

The `vesper-port` feature is on by default. `aspect crate tensor test-port`
runs the tests with and without it and checks that a deliberately divergent
Vesper build (`vesper-port-divergent`) fails them.

## Test data

- [models/](models/README.md): the bundled stories260K model and its
  reference output.
- [fixtures/reference/](fixtures/reference/MANIFEST.md): reference vectors
  from llama.cpp, gguf-py, ml_dtypes, Hugging Face tokenizers and tiktoken.
