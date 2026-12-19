# Cranelift test oracles

Rust twins that check Vesper's own backend checks against Cranelift IR. They run by hand. This
directory is a Cargo workspace of its own, with its own `Cargo.lock`. The root workspace does not
list it, and no Bazel target, CI job, Aspect task or flip gate builds or runs it, so the root
`Cargo.lock`, the Bazel graph and CI do not carry the Cranelift crates these oracles use.

| Crate | Oracle for | Vesper implementation |
| --- | --- | --- |
| `vault-verifier` | the constant-time SSA taint verifier | `packages/vesper-backend-checks/src/consttime.ves` |
| `kinetic-detfloat` | the DetFloat auditor | `packages/vesper-backend-checks/src/detfloat.ves` |

## Run

```sh
cd tools/cranelift-oracles
cargo +1.100.0 test --locked
```

Run them when you change the Vesper implementation of a check, and compare its verdicts with the
oracle's on the same functions. The crates build Cranelift IR with `cranelift-frontend` and need no
Vesper compiler.

## Rules

- Do not add this workspace to the root `Cargo.toml`, and do not give a crate here a Bazel target or
  a workflow.
- `aspect ci check-cranelift-dependencies` skips this workspace by path. Every other Cargo lock
  must stay free of Cranelift.
