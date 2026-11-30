//! The Rust implementations the Vesper port replaced in the package
//! vesper-resonance, frozen for the compiler's closure (bug fixes only until
//! self-hosting Stage 2; SH6 lane 9, #1404).

pub(crate) mod confine;
pub(crate) mod events;
pub(crate) mod kernels;
pub(crate) mod lease;
pub(crate) mod pdc;
pub(crate) mod simd;
pub(crate) mod slab;
