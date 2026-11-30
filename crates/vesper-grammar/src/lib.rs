//! Executable scalar host subset of design §38. No source macros, general PEG,
//! SIMD, constant-time parsing or source/extraction proof claims.
// Every parser runs in the Vesper port, which this crate links through the
// generated binding and calls over the C ABI; every other module stays free
// of unsafe code. The Rust implementation lives only in the frozen seed copy,
// seed/ (package vesper-grammar-seed), which the compiler links.
#![deny(unsafe_code)]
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
#[allow(unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod port_binding;
mod port;

/// Which build this is: `"vesper"` here. The frozen Rust seed copy
/// `vesper-grammar-seed`, which the compiler links, reports `"rust"`.
pub const IMPLEMENTATION: &str = "vesper";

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
