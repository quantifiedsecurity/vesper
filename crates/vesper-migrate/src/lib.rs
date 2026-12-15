//! Shadow execution for `vesper migrate` (design §29.3).
//!
//! The C header and Rust crate lifters moved to the `vesper-migrate` tool, the
//! Vesper package `packages/vesper-tool-migrate` (#7830); what stays here is
//! [`shadow`], which runs a legacy implementation and its replacement over
//! generated inputs and reports the first divergence. Finite differential
//! testing is not an equivalence proof. [`shadow::run_live`] requires hardware
//! isolation and compares return bits and buffer mutations without parent-side
//! retries.
#![deny(unsafe_code)]

// The binding covers every kernel of the Vesper package; the shadow harness
// calls only some of them.
#[allow(unsafe_code, dead_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
pub(crate) mod binding;

pub mod shadow;
