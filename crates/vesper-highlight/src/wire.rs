//! The 16-byte `ChromaTokenSpanWire` record (§43.2), little-endian, no padding:
//!
//! | offset | field            | type    |
//! |--------|------------------|---------|
//! | 0      | `byte_start`     | u32le   |
//! | 4      | `byte_len`       | u32le   |
//! | 8      | `token_class`    | u16le   |
//! | 10     | `semantic_flags` | u16le   |
//! | 12     | `hover_sym_id`   | u32le   |
//!
//! `hover_sym_id` is [`NO_HOVER`] when the span has no hover-table row.
use crate::{ChromaError, HighlightSpan, VesperTokenClass, flags};

/// Record size in bytes.
pub const RECORD_BYTES: usize = 16;
/// `hover_sym_id` of a span without a hover row.
pub const NO_HOVER: u32 = u32::MAX;
/// Field offsets, for layout tests and foreign readers.
pub const OFFSET_BYTE_START: usize = 0;
pub const OFFSET_BYTE_LEN: usize = 4;
pub const OFFSET_TOKEN_CLASS: usize = 8;
pub const OFFSET_SEMANTIC_FLAGS: usize = 10;
pub const OFFSET_HOVER_SYM_ID: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChromaTokenSpanWire {
    pub byte_start: u32,
    pub byte_len: u32,
    pub token_class: u16,
    pub semantic_flags: u16,
    pub hover_sym_id: u32,
}

impl ChromaTokenSpanWire {
    pub fn from_span(span: &HighlightSpan) -> Result<Self, ChromaError> {
        let overflow = ChromaError::WireFieldOverflow {
            start: span.start,
            end: span.end,
        };
        if !span_bounds_ok(span.start, span.end) {
            return Err(overflow);
        }
        let byte_start = span.start as u32;
        let byte_len = (span.end - span.start) as u32;
        Ok(Self {
            byte_start,
            byte_len,
            token_class: span.class as u16,
            semantic_flags: span.semantic_flags(),
            hover_sym_id: span.hover_sym_id.unwrap_or(NO_HOVER),
        })
    }

    pub fn to_span(&self) -> Result<HighlightSpan, ChromaError> {
        let class = VesperTokenClass::from_u16(self.token_class)?;
        #[cfg(vesper_port)]
        let flags_ok = crate::port::wire_flags_valid(self.semantic_flags, flags::KNOWN);
        #[cfg(not(vesper_port))]
        let flags_ok = (self.semantic_flags & !flags::KNOWN) == 0;
        if !flags_ok {
            return Err(ChromaError::UnknownSemanticFlags {
                raw: self.semantic_flags,
            });
        }
        let start = self.byte_start as usize;
        let end =
            self.byte_start
                .checked_add(self.byte_len)
                .ok_or(ChromaError::WireFieldOverflow {
                    start,
                    end: usize::MAX,
                })? as usize;
        Ok(HighlightSpan {
            start,
            end,
            class,
            is_live_linear: decode_is_live_linear(self.semantic_flags),
            flags: decode_flags(self.semantic_flags),
            hover_sym_id: decode_has_hover(self.hover_sym_id).then_some(self.hover_sym_id),
        })
    }

    pub fn to_bytes(&self) -> [u8; RECORD_BYTES] {
        let mut b = [0u8; RECORD_BYTES];
        #[cfg(vesper_port)]
        {
            let ok = crate::port::wire_encode(
                self.byte_start,
                self.byte_len,
                self.token_class,
                self.semantic_flags,
                self.hover_sym_id,
                &mut b,
            );
            debug_assert!(ok);
        }
        #[cfg(not(vesper_port))]
        {
            b[OFFSET_BYTE_START..4].copy_from_slice(&self.byte_start.to_le_bytes());
            b[OFFSET_BYTE_LEN..8].copy_from_slice(&self.byte_len.to_le_bytes());
            b[OFFSET_TOKEN_CLASS..10].copy_from_slice(&self.token_class.to_le_bytes());
            b[OFFSET_SEMANTIC_FLAGS..12].copy_from_slice(&self.semantic_flags.to_le_bytes());
            b[OFFSET_HOVER_SYM_ID..16].copy_from_slice(&self.hover_sym_id.to_le_bytes());
        }
        b
    }

    pub fn from_bytes(b: &[u8; RECORD_BYTES]) -> Self {
        #[cfg(vesper_port)]
        {
            let mut u32s = [0u32; 5];
            let ok = crate::port::wire_decode(b, &mut u32s);
            debug_assert!(ok);
            Self {
                byte_start: u32s[0],
                byte_len: u32s[1],
                token_class: u32s[2] as u16,
                semantic_flags: u32s[3] as u16,
                hover_sym_id: u32s[4],
            }
        }
        #[cfg(not(vesper_port))]
        {
            let u32_at = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
            let u16_at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
            Self {
                byte_start: u32_at(OFFSET_BYTE_START),
                byte_len: u32_at(OFFSET_BYTE_LEN),
                token_class: u16_at(OFFSET_TOKEN_CLASS),
                semantic_flags: u16_at(OFFSET_SEMANTIC_FLAGS),
                hover_sym_id: u32_at(OFFSET_HOVER_SYM_ID),
            }
        }
    }
}

/// Encodes spans as concatenated 16-byte records.
pub fn encode(spans: &[HighlightSpan]) -> Result<Vec<u8>, ChromaError> {
    let mut out = Vec::with_capacity(spans.len() * RECORD_BYTES);
    encode_into(spans, &mut out)?;
    Ok(out)
}

/// Appends spans to `out` as 16-byte records. On error `out` is unchanged.
pub fn encode_into(spans: &[HighlightSpan], out: &mut Vec<u8>) -> Result<(), ChromaError> {
    let mark = out.len();
    out.reserve(spans.len() * RECORD_BYTES);
    for s in spans {
        match ChromaTokenSpanWire::from_span(s) {
            Ok(w) => out.extend_from_slice(&w.to_bytes()),
            Err(e) => {
                out.truncate(mark);
                return Err(e);
            }
        }
    }
    Ok(())
}

/// Decodes concatenated records, rejecting truncated buffers, unknown token
/// classes, unknown flag bits and overflowing ranges.
pub fn decode(bytes: &[u8]) -> Result<Vec<HighlightSpan>, ChromaError> {
    if !decode_len_ok(bytes.len()) {
        return Err(ChromaError::InvalidWireLength { len: bytes.len() });
    }
    let (records, _) = bytes.as_chunks::<RECORD_BYTES>();
    records
        .iter()
        .map(|rec| ChromaTokenSpanWire::from_bytes(rec).to_span())
        .collect()
}

fn decode_len_ok(len: usize) -> bool {
    #[cfg(vesper_port)]
    {
        crate::port::wire_decode_len_ok(len as u64)
    }
    #[cfg(not(vesper_port))]
    {
        decode_len_ok_reference(len)
    }
}

#[cfg(any(not(vesper_port), test))]
fn decode_len_ok_reference(len: usize) -> bool {
    len.is_multiple_of(RECORD_BYTES)
}

fn decode_is_live_linear(semantic_flags: u16) -> bool {
    #[cfg(vesper_port)]
    {
        crate::port::wire_decode_is_live_linear(semantic_flags, flags::LINEAR_UNDERLINE)
    }
    #[cfg(not(vesper_port))]
    {
        decode_is_live_linear_reference(semantic_flags)
    }
}

#[cfg(any(not(vesper_port), test))]
fn decode_is_live_linear_reference(semantic_flags: u16) -> bool {
    semantic_flags & flags::LINEAR_UNDERLINE != 0
}

fn decode_flags(semantic_flags: u16) -> u16 {
    #[cfg(vesper_port)]
    {
        crate::port::wire_decode_flags(semantic_flags, flags::LINEAR_UNDERLINE)
    }
    #[cfg(not(vesper_port))]
    {
        decode_flags_reference(semantic_flags)
    }
}

#[cfg(any(not(vesper_port), test))]
fn decode_flags_reference(semantic_flags: u16) -> u16 {
    semantic_flags & !flags::LINEAR_UNDERLINE
}

fn decode_has_hover(hover_sym_id: u32) -> bool {
    #[cfg(vesper_port)]
    {
        crate::port::wire_decode_has_hover(hover_sym_id)
    }
    #[cfg(not(vesper_port))]
    {
        decode_has_hover_reference(hover_sym_id)
    }
}

#[cfg(any(not(vesper_port), test))]
fn decode_has_hover_reference(hover_sym_id: u32) -> bool {
    hover_sym_id != NO_HOVER
}

fn span_bounds_ok(start: usize, end: usize) -> bool {
    #[cfg(vesper_port)]
    {
        crate::port::wire_span_bounds_ok(start as u64, end as u64)
    }
    #[cfg(not(vesper_port))]
    {
        span_bounds_ok_reference(start, end)
    }
}

#[cfg(any(not(vesper_port), test))]
fn span_bounds_ok_reference(start: usize, end: usize) -> bool {
    end >= start
        && u32::try_from(start)
            .ok()
            .zip(u32::try_from(end - start).ok())
            .and_then(|(s, l)| s.checked_add(l))
            .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_bounds_ok_matches_reference() {
        for (start, end) in [
            (0, 0),
            (0, 10),
            (5, 3),
            (u32::MAX as usize, u32::MAX as usize),
            (u32::MAX as usize, u32::MAX as usize + 1),
            (1, u32::MAX as usize + 1),
            (u32::MAX as usize + 1, u32::MAX as usize + 2),
        ] {
            assert_eq!(
                span_bounds_ok(start, end),
                span_bounds_ok_reference(start, end),
                "{start}..{end}"
            );
        }
    }

    #[test]
    fn decode_len_ok_matches_reference() {
        for len in [0, 1, 15, 16, 17, 32, 48, 49] {
            assert_eq!(decode_len_ok(len), decode_len_ok_reference(len));
        }
    }

    #[test]
    fn decode_span_fields_match_reference() {
        for sf in [
            0,
            flags::LINEAR_UNDERLINE,
            flags::MUTATED_LEAF,
            flags::KNOWN,
        ] {
            assert_eq!(
                decode_is_live_linear(sf),
                decode_is_live_linear_reference(sf)
            );
            assert_eq!(decode_flags(sf), decode_flags_reference(sf));
        }
        for hover in [0, 1, NO_HOVER - 1, NO_HOVER] {
            assert_eq!(decode_has_hover(hover), decode_has_hover_reference(hover));
        }
    }
}
