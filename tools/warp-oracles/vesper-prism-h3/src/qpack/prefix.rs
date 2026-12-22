//! Prefixed integers (RFC 7541 §5.1, RFC 9204 §4.1.1) and string literals
//! (RFC 7541 §5.2, RFC 9204 §4.1.2).

use super::huffman;

/// The largest integer accepted: QUIC's varint range, which bounds stream
/// IDs, indices and lengths alike.
pub const MAX_INT: u64 = (1 << 62) - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefixError {
    /// More bytes are needed (only an error once the input is complete).
    Incomplete,
    /// The integer exceeds [`MAX_INT`] or uses more continuation bytes than
    /// any value in range needs.
    IntegerOverflow,
    /// A string literal is longer than the caller's limit.
    StringTooLong,
    /// Invalid Huffman data: EOS, over-long or non-1 padding.
    Huffman(huffman::HuffmanError),
}

// The Vesper build: the same functions forwarded to the port.

pub fn decode_int(buf: &[u8], bits: u8) -> Result<(u64, usize), PrefixError> {
    let n = super::port::huff().decode_int(buf, u64::from(bits))?;
    Ok((n.value, n.used as usize))
}

pub fn encode_int(out: &mut Vec<u8>, flags: u8, bits: u8, value: u64) {
    super::port::huff().encode_int(out, flags, u64::from(bits), value)
}

pub fn decode_string(
    buf: &[u8],
    bits: u8,
    max_len: usize,
) -> Result<(Vec<u8>, usize), PrefixError> {
    let mut out = Vec::new();
    let end = super::port::huff().decode_string(buf, u64::from(bits), max_len as u64, &mut out)?;
    Ok((out, end as usize))
}

pub fn encode_string(out: &mut Vec<u8>, flags: u8, bits: u8, value: &[u8]) {
    super::port::huff().encode_string(out, flags, u64::from(bits), value)
}
