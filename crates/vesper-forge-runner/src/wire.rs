//! Field widths and tag bytes shared by the flat raw record (`VFRX`), the
//! quotation raw record (`VFRQ`) and the canonical quotation invocation
//! (`VFQI`). Each encoding's own magic and layout stay in its module.

/// Bytes of a magic prefix.
pub(crate) const MAGIC_BYTES: usize = 4;
/// Bytes of an execution key (a derivation digest).
pub(crate) const KEY_BYTES: usize = 32;
/// Bytes of a tag or presence flag.
pub(crate) const TAG_BYTES: usize = size_of::<u8>();
/// Bytes of a little-endian `u32` (counts, lengths, scopes, span fields).
pub(crate) const U32_BYTES: usize = size_of::<u32>();
/// Bytes of a little-endian `u64` (fuel and peak memory).
pub(crate) const U64_BYTES: usize = size_of::<u64>();
/// A span's file, start and end, each a `u32`.
pub(crate) const SPAN_BYTES: usize = 3 * U32_BYTES;
/// A `pre-resolved` claim's package and item, each a `u32`.
pub(crate) const CLAIM_BYTES: usize = 2 * U32_BYTES;

/// Presence flag of an optional span or claim.
pub(crate) const ABSENT: u8 = 0;
pub(crate) const PRESENT: u8 = 1;

/// Token kind tags.
pub(crate) const IDENT_TAG: u8 = 0;
pub(crate) const PUNCT_TAG: u8 = 1;
pub(crate) const INT_LITERAL_TAG: u8 = 2;
pub(crate) const STRING_LITERAL_TAG: u8 = 3;
pub(crate) const OPEN_TAG: u8 = 4;
pub(crate) const CLOSE_TAG: u8 = 5;

/// Delimiter tags of `Open`/`Close` tokens.
pub(crate) const PAREN_TAG: u8 = 0;
pub(crate) const BRACKET_TAG: u8 = 1;
pub(crate) const BRACE_TAG: u8 = 2;
/// The delimiter byte of a token kind that carries no delimiter.
pub(crate) const NO_DELIMITER: u8 = 0;

/// Diagnostic severity tags.
pub(crate) const ERROR_SEVERITY_TAG: u8 = 0;
pub(crate) const WARNING_SEVERITY_TAG: u8 = 1;
pub(crate) const NOTE_SEVERITY_TAG: u8 = 2;
