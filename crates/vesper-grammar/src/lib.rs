//! Executable scalar host subset of design §38. No source macros, general PEG,
//! SIMD, constant-time parsing or source/extraction proof claims.
// The seed build (the compiler's copy) stays safe. The port-backed build
// links the Vesper port through the generated binding, which calls the C ABI;
// every other module stays free of unsafe code.
#![cfg_attr(not(vesper_port), forbid(unsafe_code))]
#![cfg_attr(vesper_port, deny(unsafe_code))]
// In the port-backed build the Rust bodies the port replaces are unused.
#![cfg_attr(vesper_port, allow(dead_code, unused_imports))]
#![doc = include_str!("../README.md")]

pub mod arrow;
pub mod capnp;
pub mod capnp_packed;
pub mod der;
pub mod framing;
pub mod grammar;
pub mod ipc;
pub mod protobuf;

// Generated and committed, but kept outside src/ so formatters, which
// check every file under src/, never reflow it (see the porting recipe).
#[cfg(vesper_port)]
#[allow(unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod port_binding;
#[cfg(vesper_port)]
mod port;

/// Which build this is: `"vesper"` when the Vesper port runs (package
/// `vesper-grammar`, the default build), and `"rust"` otherwise (the seed
/// copy `vesper-grammar-seed` that the compiler links, or this package with
/// `--no-default-features`).
pub const IMPLEMENTATION: &str = if cfg!(vesper_port) { "vesper" } else { "rust" };

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    UnexpectedEof,
    NonCanonical,
    Overflow,
    TrailingBytes,
    OutputTooSmall,
    InputLimit,
    OutputLimit,
    PayloadLimit,
    WorkLimit,
    DepthLimit,
    CountLimit,
    AllocationLimit,
    AllocationFailed,
    Descriptor,
    Alignment,
    Range,
    Bitmap,
    NullCount,
    Aliasing,
    Rule,
    RecursiveRule,
    DuplicateBranch,
    AmbiguousChoice,
    NullableChoice,
    Mismatch,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Error {
    pub kind: ErrorKind,
    pub offset: usize,
}
impl Error {
    pub(crate) const fn new(kind: ErrorKind, offset: usize) -> Self {
        Self { kind, offset }
    }
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:?} at byte {}", self.kind, self.offset)
    }
}
impl std::error::Error for Error {}
pub type Result<T> = core::result::Result<T, Error>;
pub(crate) fn add(a: usize, b: usize) -> Result<usize> {
    a.checked_add(b).ok_or(Error::new(ErrorKind::Overflow, 0))
}
pub(crate) fn mul(a: usize, b: usize) -> Result<usize> {
    a.checked_mul(b).ok_or(Error::new(ErrorKind::Overflow, 0))
}
pub(crate) fn bound(n: usize, max: usize, kind: ErrorKind) -> Result<()> {
    if n > max {
        Err(Error::new(kind, 0))
    } else {
        Ok(())
    }
}
pub(crate) fn charge(remaining: &mut usize, units: usize) -> Result<()> {
    *remaining = remaining
        .checked_sub(units)
        .ok_or(Error::new(ErrorKind::WorkLimit, 0))?;
    Ok(())
}
