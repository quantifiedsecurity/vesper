//! The HPACK Huffman code (RFC 7541 §5.2, Appendix B).
//!
//! The code is canonical, so decoding needs only, per code length, the first
//! code and the index of its first symbol in length order. Those tables are
//! built at compile time from [`CODES`].

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HuffmanError {
    /// The EOS symbol appeared in the data (RFC 7541 §5.2: an error).
    Eos,
    /// More than 7 bits of padding, or padding that is not the EOS prefix.
    BadPadding,
    /// The decoded string is longer than the caller's limit.
    TooLong,
}

// The Vesper build: the same functions over the port's Huffman tables.

pub fn encoded_len(data: &[u8]) -> usize {
    super::port::huff().len(data) as usize
}

pub fn encode(data: &[u8], out: &mut Vec<u8>) {
    super::port::huff().append(data, out)
}

pub fn decode(data: &[u8], max_len: usize) -> Result<Vec<u8>, HuffmanError> {
    let mut out = Vec::new();
    match super::port::huff().unpack(data, max_len as u64, &mut out) {
        Some(e) => Err(e),
        None => Ok(out),
    }
}
