# @vesper/tensor

Vesper Tensor (manuscript §28): greedy and sampled CPU inference for small
Llama-architecture models, the weight formats and model containers it reads,
a paged K/V cache, and a bounded host graph with a shape planner and SIMD
kernels.

## Modules

| Modules | Contents |
| --- | --- |
| `matrix`, `rows`, `qk`, `ocp`, `num` | FP32, F16, BF16, Q8_0, Q4_0, Q4_K, MXFP4 and FP8 weights: decoding, quantizing and dot products |
| `gguf`, `store` | GGUF 2 and 3 reading and writing |
| `safetensors_file`, `safetensors`, `text` | safetensors reading and writing |
| `model`, `model_gguf`, `model_hf`, `llama` | models from llama2.c checkpoints, GGUF and Hugging Face safetensors |
| `tokenizer`, `tokens`, `sampling` | the SentencePiece-BPE encoder and the temperature and top-p sampler |
| `kv`, `pool`, `attention` | the paged K/V cache and attention over it |
| `run`, `ops`, `math` | sessions, batched prefill and generation, and the decoder kernels |
| `host`, `dims`, `shape`, `kernels` | the fixed-shape host graph, its dimension planner and lane kernels |
| `weights` | reading a weight file into memory |

The loaders only borrow the bytes of a weight file, so a caller can lend them
a mapping from `@vesper/mapfile` instead of reading the file.

Errors are `TensorError` values with numeric codes (`error.ves`).

## Tests

The native replay packages take `VESPER_REPO`, the repository root:

- `tests/executable/tensor-model`: decoding, containers, generation, batching,
  sampling and tokenizing on the bundled model.
- `tests/executable/tensor-formats`: the weight formats against the reference
  files.
- `tests/executable/tensor-host`: the host graph, shape planner and lane
  kernels.
- `tests/executable/tensor-kernels`: recorded kernel calls.

## Test data

- [models/](models/README.md): the bundled stories260K model and its
  reference output.
- [fixtures/reference/](fixtures/reference/MANIFEST.md): reference vectors
  from llama.cpp, gguf-py, ml_dtypes, Hugging Face tokenizers and tiktoken.
