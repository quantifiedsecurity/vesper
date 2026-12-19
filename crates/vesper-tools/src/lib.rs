//! Vesper tool subcommands outside the compiler. Every tool is a Vesper
//! package (`attest`, `audit`, `bench`, `cas`, `fuzz`, `grammar`, `highlight`,
//! `json`, `migrate`, `publish`, `refute`, `replay`, `resolve`, `sbom`,
//! `semver`, `simd`, `tee`, `top` and `traceparent`), so the crate has no
//! binary and holds only the compiler lookup of the tests:
//! `tests/vesper_tools.rs` checks the packages against the answers recorded
//! from the reference Rust tools (`goldens/`).

pub mod compiler;
