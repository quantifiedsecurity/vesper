//! The frozen Rust seed copy of vesper-semver that the compiler links
//! (seed-copy rule, port wave P1 lane 2, #899): the shared API in
//! ../../src/lib.rs, built without the port, over the Rust engine in
//! engine/ that the Vesper port replaced. See "Crates the compiler links"
//! in docs/maintenance/porting-a-crate.md.

#[path = "../../src/lib.rs"]
mod api;
pub use api::*;

mod engine;
