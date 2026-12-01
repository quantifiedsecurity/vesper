//! QUIC variable-length integers (RFC 9000 §16), local to this crate.
//!
//! The wave-five contracts let this crate depend only on
//! `vesper-warp-crypto`, so the packet core's varint codec is not reused.

/// Bits at the top of a varint's first byte that encode its length
/// (RFC 9000 §16).
const PREFIX_BITS: u32 = 2;
/// Shift that brings the length prefix of the first byte down to bit 0.
const PREFIX_SHIFT: u32 = u8::BITS - PREFIX_BITS;
/// The value bits of the first byte, below the length prefix.
const FIRST_BYTE_VALUE_MASK: u8 = (1 << PREFIX_SHIFT) - 1;

/// The four encoding lengths (RFC 9000 §16, Table 4), in bytes.
const ONE_BYTE: usize = size_of::<u8>();
const TWO_BYTES: usize = size_of::<u16>();
const FOUR_BYTES: usize = size_of::<u32>();
const EIGHT_BYTES: usize = size_of::<u64>();

/// Largest value each shorter encoding length can carry.
const MAX_ONE_BYTE: u64 = (1 << (u8::BITS - PREFIX_BITS)) - 1;
const MAX_TWO_BYTES: u64 = (1 << (u16::BITS - PREFIX_BITS)) - 1;
const MAX_FOUR_BYTES: u64 = (1 << (u32::BITS - PREFIX_BITS)) - 1;

/// Length prefixes (`01`, `10`, `11`) placed in the top two bits of a
/// 2-, 4- and 8-byte encoding.
pub(crate) const PREFIX_TWO_BYTES: u16 = 0b01 << (u16::BITS - PREFIX_BITS);
const PREFIX_FOUR_BYTES: u32 = 0b10 << (u32::BITS - PREFIX_BITS);
const PREFIX_EIGHT_BYTES: u64 = 0b11 << (u64::BITS - PREFIX_BITS);

/// Largest value a QUIC varint can carry, `2^62 - 1`.
pub const VARINT_MAX: u64 = (1 << (u64::BITS - PREFIX_BITS)) - 1;

/// Number of bytes the minimal encoding of `v` takes, or `None` if
/// `v > VARINT_MAX`.
pub fn encoded_len(v: u64) -> Option<usize> {
    if v <= MAX_ONE_BYTE {
        Some(ONE_BYTE)
    } else if v <= MAX_TWO_BYTES {
        Some(TWO_BYTES)
    } else if v <= MAX_FOUR_BYTES {
        Some(FOUR_BYTES)
    } else if v <= VARINT_MAX {
        Some(EIGHT_BYTES)
    } else {
        None
    }
}

/// Appends the minimal encoding of `v`. Returns `false` (and writes
/// nothing) if `v > VARINT_MAX`.
pub fn write(out: &mut Vec<u8>, v: u64) -> bool {
    match encoded_len(v) {
        Some(ONE_BYTE) => out.push(v as u8),
        Some(TWO_BYTES) => out.extend_from_slice(&((v as u16) | PREFIX_TWO_BYTES).to_be_bytes()),
        Some(FOUR_BYTES) => out.extend_from_slice(&((v as u32) | PREFIX_FOUR_BYTES).to_be_bytes()),
        Some(EIGHT_BYTES) => out.extend_from_slice(&(v | PREFIX_EIGHT_BYTES).to_be_bytes()),
        _ => return false,
    }
    true
}

/// A bounds-checked reader over untrusted bytes.
pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.pos >= self.buf.len()
    }

    /// Reads one varint; any encoding length is accepted (RFC 9000 §16
    /// does not require minimal encodings).
    pub fn varint(&mut self) -> Option<u64> {
        let first = *self.buf.get(self.pos)?;
        let len = 1usize << (first >> PREFIX_SHIFT);
        let bytes = self.bytes(len)?;
        let mut v = u64::from(bytes[0] & FIRST_BYTE_VALUE_MASK);
        for &b in &bytes[1..] {
            v = (v << u8::BITS) | u64::from(b);
        }
        Some(v)
    }

    /// Takes exactly `n` bytes.
    pub fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let out = self.buf.get(self.pos..end)?;
        self.pos = end;
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc9000_appendix_a1_examples() {
        for (bytes, v) in [
            (
                &[0xc2, 0x19, 0x7c, 0x5e, 0xff, 0x14, 0xe8, 0x8c][..],
                151_288_809_941_952_652,
            ),
            (&[0x9d, 0x7f, 0x3e, 0x7d][..], 494_878_333),
            (&[0x7b, 0xbd][..], 15_293),
            (&[0x25][..], 37),
            (&[0x40, 0x25][..], 37),
        ] {
            let mut r = Reader::new(bytes);
            assert_eq!(r.varint(), Some(v));
            assert!(r.is_empty());
        }
        let mut out = Vec::new();
        assert!(write(&mut out, 15_293));
        assert_eq!(out, [0x7b, 0xbd]);
        assert!(!write(&mut out, VARINT_MAX + 1));
        assert_eq!(Reader::new(&[0x80, 0x01]).varint(), None);
    }
}
