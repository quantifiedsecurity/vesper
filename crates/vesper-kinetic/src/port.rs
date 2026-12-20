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

/// The failures of the Vesper world (`EngineError` in vesper/src/lib.ves).
/// Reasons are codes where `StepError` has `&'static str`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EngineError {
    InvalidConfig(u8),
    InvalidBody { body: usize, field: u8 },
    UnknownCollider { body: usize, collider: u32 },
    InvalidJoint { joint: usize, reason: u8 },
    ContactOverflow { capacity: usize },
    Coloring(ColoringError),
    TickOverflow,
    SweepTooLarge { body: usize },
    InvalidMaterial(u8),
}

/// The failures of the Vesper soft world (`SoftFailure` in vesper/src/lib.ves).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SoftFailure {
    InvalidConfig(u8),
    InvalidParticle { particle: usize },
    InvalidConstraint { constraint: usize, reason: u8 },
    Coloring(ColoringError),
    NonFinite { particle: usize },
    TickOverflow,
}
