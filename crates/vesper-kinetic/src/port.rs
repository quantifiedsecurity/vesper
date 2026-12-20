//! The port-backed package's link to the Vesper port in `vesper/`: the
//! generated binding, the crate types it converts
//! (`--rust-types crate::port`).
//! Compiled only with cfg(vesper_port).

#[allow(clippy::all, dead_code, unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod binding;

pub(crate) use binding::*;

pub use crate::coloring::ColoringError;
pub use crate::gjk::GjkError;
pub use crate::lbvh::LbvhError;
pub use crate::rollback::RollbackError;
pub use crate::sap::SapError;
pub(crate) use crate::world::ContactSearchError;
