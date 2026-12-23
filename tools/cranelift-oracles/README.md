# Cranelift test oracles

Rust twins that check Vesper's own backend, its checks and its fiber prototype against Cranelift. They run by hand. This
directory is a Cargo workspace of its own, with its own `Cargo.lock`. The root workspace does not
list it, and no Bazel target, CI job, Aspect task or flip gate builds or runs it, so the root
`Cargo.lock`, the Bazel graph and CI do not carry the Cranelift crates these oracles use.

| Crate | Oracle for | Vesper implementation |
| --- | --- | --- |
| `vault-verifier` | the constant-time SSA taint verifier | `packages/vesper-backend-checks/src/consttime.ves` |
| `kinetic-detfloat` | the DetFloat auditor | `packages/vesper-backend-checks/src/detfloat.ves` |
| `cranelift-sys` | the C-ABI shim over Cranelift 0.125 (builders, object modules, CLIF pass words, host JIT) the other oracles build on | `packages/vesper-cranelift-native` |
| `native-machine` | Cranelift function to encoder-request words | `packages/vesper-cranelift-native` |
| `native-encoder` | the x86-64, AArch64, ELF, Mach-O and COFF encoders (machine code, objects, unwind tables) | `packages/vesper-native-backend` |
| `fiber-codegen` | the machine-code fiber prototype (`machine-prototype`, `fiber` module): CLIF entries run through the JIT and emitted as objects, 1,080 paired cases, register and frame-pointer checks | `packages/vesper-native-backend` |

Three crates are no oracles; the others build on them:

| Crate | What it is |
| --- | --- |
| `native-link` | the in-process linker that maps the `cranelift-sys` host JIT's machine code and patches its relocations |
| `fiber-abi` | the stack-switching and unwinding runtime the fiber prototypes run on |
| `machine-prototype` | the Vesper machine encoders as a Rust binding, and the machine-code fiber prototype built from them |

The workspace takes nothing from `crates/`. `machine-prototype` uses `port-abi` and `port-harness`
from `tools/warp-oracles`.

## Run

```sh
cd tools/cranelift-oracles
cargo +1.100.0 test --locked
```

Run them when you change the Vesper implementation of a check or an encoder, and compare its
verdicts with the oracle's on the same functions. The verifier crates build Cranelift IR with
`cranelift-frontend`. `vault-verifier` and `kinetic-detfloat` need no Vesper compiler.
`native-encoder` and `fiber-codegen` link the encoder object that
`machine-prototype` builds. Those two need `VESPER_PORT_COMPILER` to name a
`vesper` binary (for example the bootstrap compiler or `bazel build //:vesper_shipped`; see
`tools/warp-oracles/port-harness/src/lib.rs`).

## Rules

- Do not add this workspace to the root `Cargo.toml`, and do not give a crate here a Bazel target or
  a workflow.
- `aspect ci check-cranelift-dependencies` skips this workspace by path. Every other Cargo lock
  must stay free of Cranelift.
