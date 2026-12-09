//! The Vesper machine encoders (`@vesper/native-backend`) as a Rust
//! binding, for the tests in `tests/` that compare them with Cranelift.
//!
//! The binding is the one crates/vesper-hybrid commits and checks
//! (`port/native_backend.rs`); build.rs links the object it calls. Having it
//! here, in the library, makes every test binary link the object.

#[rustfmt::skip]
#[allow(clippy::all)]
#[path = "../../vesper-hybrid/port/native_backend.rs"]
pub mod binding;
