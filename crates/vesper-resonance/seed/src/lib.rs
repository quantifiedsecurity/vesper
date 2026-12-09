//! The frozen Rust seed copy of vesper-resonance that the compiler links
//! (seed-copy rule, port wave P1 lane 2, #899): the shared source in
//! ../../src/lib.rs, built without the port, over the Rust engine in
//! engine/ for the modules whose only build outside the compiler is the
//! Vesper port. See "Crates the compiler links" in
//! docs/maintenance/porting-a-crate.md.

#[path = "../../src/lib.rs"]
mod api;
pub use api::*;

mod engine;

// The call graph from Cranelift IR (design 32.5 on emitted code). Only the
// compiler's native verifiers use it, so it lives in the seed and goes away
// with it; the Vesper form is `@vesper/backend-checks` realtime.ves.
#[cfg(feature = "clif-call-graph")]
pub mod clif;
