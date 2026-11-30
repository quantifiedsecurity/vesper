//! Bounded Cap'n Proto word packing, independent of message framing and schemas.
//!
//! [`pack_into`] chooses deterministic zero and all-nonzero runs; valid packed
//! streams can have other representations. [`unpack_into`] accepts those
//! alternatives, including zero bytes in raw runs, and consumes the complete
//! supplied slice. A packed stream has no intrinsic message boundary: callers
//! must supply one separately. Neither operation validates Cap'n Proto message
//! framing, pointers, canonicality, or authenticity.
//!
//! Both operations preflight the complete input, output capacity and logical
//! budgets before writing. Every error preserves the entire output buffer;
//! successful writes leave its suffix unchanged. No allocation is performed.
//! Work charges `4 * input_bytes + output_bytes` for packing and
//! `2 * input_bytes + output_bytes` for unpacking, independently per call.
//!
//! ```
//! use vesper_grammar::capnp_packed::{pack_into, unpack_into, Limits};
//! let word = [8, 0, 0, 0, 3, 0, 2, 0];
//! let mut packed = [0; 16];
//! let n = pack_into(&word, &mut packed, Limits::default())?;
//! assert_eq!(&packed[..n], &[0x51, 8, 3, 2]);
//! let mut decoded = [0; 8];
//! assert_eq!(unpack_into(&packed[..n], &mut decoded, Limits::default())?, 8);
//! assert_eq!(decoded, word);
//! # Ok::<(), vesper_grammar::capnp_packed::Error>(())
//! ```

use core::fmt;

use crate::port;

/// Logical per-call limits, not process memory, CPU time, or caller allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_input_bytes: usize,
    pub max_output_bytes: usize,
    pub max_words: usize,
    pub max_work: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 16 * 1024 * 1024,
            max_output_bytes: 16 * 1024 * 1024,
            max_words: 2 * 1024 * 1024,
            max_work: 128 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    InvalidLimits,
    InputLimit,
    OutputLimit,
    WordLimit,
    WorkLimit,
    Overflow,
    UnalignedInput,
    Truncated,
    OutputTooSmall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    /// Packed-input end offset for truncation, input length for unaligned
    /// unpacked input, and zero for direct limits and capacity errors.
    pub offset: usize,
}
impl Error {
    const fn new(kind: ErrorKind, offset: usize) -> Self {
        Self { kind, offset }
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "packed Cap'n Proto {:?} at byte {}",
            self.kind, self.offset
        )
    }
}
impl std::error::Error for Error {}
pub type Result<T> = core::result::Result<T, Error>;

/// Validates a complete packed byte sequence and returns its unpacked length.
/// This is a word codec only: even an empty sequence is accepted and is not
/// asserted to be a complete or valid Cap'n Proto message.
pub fn unpacked_len(input: &[u8], limits: Limits) -> Result<usize> {
    Ok(
        port::vesper::pk_unpacked_len(input, &packed_limits(limits)).map_err(packed_error)?
            as usize,
    )
}
fn packed_limits(l: Limits) -> [u64; 4] {
    [
        l.max_input_bytes as u64,
        l.max_output_bytes as u64,
        l.max_words as u64,
        l.max_work as u64,
    ]
}
fn packed_error(e: port::vesper::GErr) -> Error {
    const KINDS: [ErrorKind; 9] = [
        ErrorKind::InvalidLimits,
        ErrorKind::InputLimit,
        ErrorKind::OutputLimit,
        ErrorKind::WordLimit,
        ErrorKind::WorkLimit,
        ErrorKind::Overflow,
        ErrorKind::UnalignedInput,
        ErrorKind::Truncated,
        ErrorKind::OutputTooSmall,
    ];
    Error::new(KINDS[e.kind as usize], e.offset as usize)
}

/// Decode into caller storage after full preflight; all failures preserve it.
pub fn unpack_into(input: &[u8], output: &mut [u8], limits: Limits) -> Result<usize> {
    let n = port::vesper::pk_unpack_into(input, output, &packed_limits(limits))
        .map_err(packed_error)?;
    Ok(n as usize)
}

/// Returns the encoded size after validating input alignment and budgets.
pub fn packed_len(input: &[u8], limits: Limits) -> Result<usize> {
    Ok(port::vesper::pk_packed_len(input, &packed_limits(limits)).map_err(packed_error)? as usize)
}

/// Encode complete words deterministically after full preflight. This encoder
/// is one legal representation, not a canonical Cap'n Proto encoding.
pub fn pack_into(input: &[u8], output: &mut [u8], limits: Limits) -> Result<usize> {
    let n =
        port::vesper::pk_pack_into(input, output, &packed_limits(limits)).map_err(packed_error)?;
    Ok(n as usize)
}
