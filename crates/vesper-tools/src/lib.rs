//! Vesper tool subcommands that live outside the compiler binary
//! (self-hosting SH0 lane 2, #1124).
//!
//! `vesper <tool> ARGS...` runs the `vesper-<tool>` executable built from this
//! crate (see `src/tool_commands.rs` in the root package). Each tool links the
//! libraries it needs, so the compiler's own closure, which Stage 2 must port,
//! no longer contains them. Tools that need compiler services (checking,
//! native batches, interfaces) call the `vesper` library.
//!
//! The libraries are the ones the compiler linked before the split, the frozen
//! Rust seed copies: under the owner's parity rule no tool switches to a
//! Vesper port here.
//!
//! SH6 lane 3 (#1398) moved `attest`, `cas`, `fuzz`, `verify --refute`,
//! `migrate`, `replay`, `semver`, `simd`, `top` and `traceparent` here, so
//! vesper-simd, vesper-migrate, vesper-loom-trust and vesper-loom-admission
//! left the compiler's closure (tests/compiler_closure.rs guards it). Part 2
//! moved `highlight` and `shot`, so vesper-highlight (with its rasterizer)
//! left too.
//!
//! Every tool is a Vesper package now (`attest`, `audit`, `bench`, `cas`, `fuzz`,
//! `grammar`, `highlight`, `json`, `migrate`, `publish`, `refute`, `replay`, `resolve`,
//! `sbom`, `semver`, `simd`, `tee`, `top` and `traceparent`, #6647, #7765), so the
//! crate has no binary and only the compiler lookup of the tests: `tests/vesper_tools.rs` checks the packages
//! against the recorded answers of their Rust twins (`goldens/`).

pub mod compiler;
