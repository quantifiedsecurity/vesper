//! The pilot's `Atomic[T]` library (`vesper/atoms.ves`, #4536), Vesper build
//! only: a handle (`Cells`) whose fields are atomic cells. Its view hands
//! Rust each cell as the matching `core::sync::atomic` type, and the
//! library's own functions update the same cells, so `tests/atoms.rs` can
//! compare the two and race them.

// Generated and committed, but kept outside src/ (see the porting recipe).
#[rustfmt::skip]
#[path = "../port/atoms.rs"]
pub mod binding;
pub use binding::*;
