//! Bounded zero-copy reader for Cap'n Proto's unpacked stream framing.
//!
//! This validates the segment table and byte extents only. It does not decode
//! pointers, validate schemas, unpack compressed streams, or claim canonical
//! message contents. Segment and remainder slices borrow the original input.

use crate::port;
use crate::{Error, ErrorKind, Result};

/// Cap'n Proto encoding spec: messages are 8-byte words, and a pointer's low
/// two bits are its kind (0 struct, 1 list, 2 far, 3 other).
const WORD_BYTES: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    pub max_input_bytes: usize,
    pub max_segments: usize,
    pub max_words: u64,
    /// Number of 32-bit count/table entries read during validation.
    pub max_work: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 1024 * 1024,
            max_segments: 512,
            max_words: 131_072,
            max_work: 513,
        }
    }
}

/// A validated segment table and its borrowed data, without pointer decoding.
#[derive(Clone, Copy, Debug)]
pub struct Message<'a> {
    table: &'a [u8],
    payload: &'a [u8],
    count: usize,
}
impl<'a> Message<'a> {
    pub fn segment_count(self) -> usize {
        self.count
    }
    /// Segments in table order, each borrowing its exact bytes from the input.
    pub fn segments(self) -> Segments<'a> {
        Segments {
            table: self.table,
            payload: self.payload,
            index: 0,
            offset: 0,
            count: self.count,
        }
    }

    /// Decode the root pointer when it is a local struct pointer or null.
    pub fn root_struct(self) -> core::result::Result<Option<StructView<'a>>, PointerError> {
        // Stream framing always contains at least one segment.
        local_struct_pointer(self.segments().next().expect("validated segment count"), 0)
    }

    /// Decode the root pointer when it is a supported local list or null.
    pub fn root_list(self) -> core::result::Result<Option<ListView<'a>>, PointerError> {
        local_list_pointer(self.segments().next().expect("validated segment count"), 0)
    }
}

/// A shallow view of a local struct's two word-aligned sections.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StructView<'a> {
    pub data: &'a [u8],
    /// Raw pointer words; no pointers inside this section have been validated.
    pub pointers: &'a [u8],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerError {
    MisalignedSegment,
    Overflow,
    PointerOutOfBounds,
    UnsupportedKind(u8),
    UnsupportedCompositeList,
    TargetOutOfBounds,
}

/// Decode a single local struct pointer in a segment; do not follow children.
///
/// This checks only this pointer's type and section extents. It does not
/// validate aliases, cycles, far pointers, schemas, or canonical encoding.
pub fn local_struct_pointer(
    segment: &[u8],
    pointer_word: usize,
) -> core::result::Result<Option<StructView<'_>>, PointerError> {
    let p = port::vesper::cp_struct_pointer(segment, pointer_word as u64).map_err(pointer_error)?;
    Ok((p.a == 1).then(|| StructView {
        data: &segment[p.b as usize..p.c as usize],
        pointers: &segment[p.c as usize..p.d as usize],
    }))
}
fn pointer_error(e: port::vesper::GErr) -> PointerError {
    match e.kind {
        0 => PointerError::MisalignedSegment,
        1 => PointerError::Overflow,
        2 => PointerError::PointerOutOfBounds,
        3 => PointerError::UnsupportedKind(e.a as u8),
        4 => PointerError::UnsupportedCompositeList,
        _ => PointerError::TargetOutOfBounds,
    }
}

/// A non-composite list element's wire representation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListKind {
    Void,
    Bit,
    Byte,
    TwoBytes,
    FourBytes,
    EightBytes,
    Pointer,
}

/// A shallow view of a local list, excluding word padding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ListView<'a> {
    pub kind: ListKind,
    pub element_count: u32,
    /// For bit lists the last byte may contain unused bits. Pointer words are
    /// raw and have not been validated or traversed.
    pub data: &'a [u8],
}

/// Decode one local primitive-list pointer without traversing its elements.
pub fn local_list_pointer(
    segment: &[u8],
    pointer_word: usize,
) -> core::result::Result<Option<ListView<'_>>, PointerError> {
    const KINDS: [ListKind; 7] = [
        ListKind::Void,
        ListKind::Bit,
        ListKind::Byte,
        ListKind::TwoBytes,
        ListKind::FourBytes,
        ListKind::EightBytes,
        ListKind::Pointer,
    ];
    let p = port::vesper::cp_list_pointer(segment, pointer_word as u64).map_err(pointer_error)?;
    Ok((p.a != 0).then(|| ListView {
        kind: KINDS[p.a as usize - 1],
        element_count: p.b as u32,
        data: &segment[p.c as usize..p.d as usize],
    }))
}

pub struct Segments<'a> {
    table: &'a [u8],
    payload: &'a [u8],
    index: usize,
    offset: usize,
    count: usize,
}
impl<'a> Iterator for Segments<'a> {
    type Item = &'a [u8];
    fn next(&mut self) -> Option<Self::Item> {
        if self.index == self.count {
            return None;
        }
        let start = self.index * 4;
        let words = u32::from_le_bytes(
            self.table[start..start + 4]
                .try_into()
                .expect("validated table"),
        );
        let len = (words as usize) * WORD_BYTES; // The total byte count was checked at parse time.
        let end = self.offset + len;
        let result = &self.payload[self.offset..end];
        self.offset = end;
        self.index += 1;
        Some(result)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.count - self.index;
        (left, Some(left))
    }
}
impl ExactSizeIterator for Segments<'_> {}

/// Parse one unpacked stream message, returning the exact unconsumed suffix.
/// The framing padding is ignored as specified; it is not a canonicality check.
pub fn parse_prefix(input: &[u8], limits: Limits) -> Result<(Message<'_>, &[u8])> {
    let lim = [
        limits.max_input_bytes as u64,
        limits.max_segments as u64,
        limits.max_words,
        limits.max_work as u64,
    ];
    let p = port::vesper::cp_parse_prefix(input, &lim).map_err(port::error)?;
    let (count, payload, end) = (p.a as usize, p.b as usize, p.c as usize);
    Ok((
        Message {
            table: &input[4..4 + count * 4],
            payload: &input[payload..end],
            count,
        },
        &input[end..],
    ))
}

/// Parse one complete unpacked stream message with no trailing data.
pub fn parse_exact(input: &[u8], limits: Limits) -> Result<Message<'_>> {
    let (message, rest) = parse_prefix(input, limits)?;
    if !rest.is_empty() {
        return Err(Error::new(
            ErrorKind::TrailingBytes,
            input.len() - rest.len(),
        ));
    }
    Ok(message)
}
