# Workspace libraries

The crates under `crates/` are the members of the Cargo workspace defined in
[Cargo.toml](../Cargo.toml). The workspace is virtual: the shipped compiler and
CLI are Vesper packages under [`packages/`](../packages), built by the
self-hosted bootstrap in [`bootstrap/`](../bootstrap).

Most crates hold a Vesper library under `vesper/` next to the Rust that remains:
boundary glue and public Rust types, OS and hardware bindings, and test
harnesses that compare the Vesper code against a Rust or external reference.
Each crate's README says which parts are Vesper and which Rust remains.
[`.aspect/rust-census.axl`](../.aspect/rust-census.axl) records the status of
every crate.

The [manuscript](../docs/manuscript/README.md) is the sole language and platform
specification. Library documentation describes the implementation in this
checkout and links to the manuscript for language requirements.

## Build and test

From the repository root:

```sh
bazel test //crates/vesper-oracles/...
cargo +1.100.0 test --locked -p vesper-oracles
```

Use the corresponding package name to check another crate. See
[building with Bazel](../docs/bazel.md) for workspace checks, generated build
files, and registering a new crate. Platform and hardware requirements are
documented in [platform validation](../docs/ci-platforms.md).
