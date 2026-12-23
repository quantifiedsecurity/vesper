//! Checked 16 KiB slotted-page codec, backed by `@vesper/quarry::page`.
use crate::port::binding;
use std::fmt;
#[cfg(test)]
use std::{mem::size_of, ops::Range};

pub const PAGE_SIZE: usize = 16 * 1024;
pub const HEADER_SIZE: usize = 32;
pub const SLOT_SIZE: usize = 4;
/// Records are never empty: the smallest one is a single byte.
const MIN_RECORD_SIZE: usize = 1;
pub const MAX_SLOTS: usize = (PAGE_SIZE - HEADER_SIZE) / (SLOT_SIZE + MIN_RECORD_SIZE);
pub const MAX_RECORD_SIZE: usize = PAGE_SIZE - HEADER_SIZE - SLOT_SIZE;

// Byte offsets of the header fields (see [`PageHeader`]); each field ends
// where the next one begins.
#[cfg(test)]
pub(crate) const HDR_LSN: usize = 0;
#[cfg(test)]
pub(crate) const HDR_PAGE_ID: usize = 8;
#[cfg(test)]
pub(crate) const HDR_CHECKSUM: usize = 16;
#[cfg(test)]
pub(crate) const HDR_SLOT_COUNT: usize = 20;
#[cfg(test)]
pub(crate) const HDR_FREE_SPACE: usize = 22;
#[cfg(test)]
pub(crate) const HDR_KIND: usize = 24;
#[cfg(test)]
pub(crate) const HDR_LEVEL: usize = 25;
#[cfg(test)]
pub(crate) const HDR_FLAGS: usize = 26;
#[cfg(test)]
pub(crate) const HDR_RIGHT_SIBLING: usize = 28;
/// Offset of the record length within a slot directory entry (the record
/// offset comes first).
#[cfg(test)]
const SLOT_LEN_AT: usize = 2;
/// The page kind this codec supports: opaque slotted records.
#[cfg(test)]
const PAGE_KIND_SLOTTED: u8 = 1;

// `PageError` codes of the Vesper page codec (0 is success; any other
// code is `Overflow`).
const PAGE_ERR_SIZE: u64 = 1;
const PAGE_ERR_CHECKSUM: u64 = 2;
const PAGE_ERR_UNSUPPORTED_HEADER: u64 = 3;
const PAGE_ERR_SLOT_LAYOUT: u64 = 4;
const PAGE_ERR_SLOT_OUT_OF_BOUNDS: u64 = 5;
const PAGE_ERR_RECORD_SIZE: u64 = 6;
const PAGE_ERR_FULL: u64 = 7;
/// `page_insert` returns a slot below this, or this plus a `PageError` code.
const INSERT_ERROR_BASE: u64 = 1 << u16::BITS;
/// Words of the bitmap `page_validate` marks record bytes in: one bit per
/// page byte.
const VALIDATE_BITMAP_WORDS: usize = PAGE_SIZE / u64::BITS as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageError {
    Size,
    Checksum,
    UnsupportedHeader,
    SlotLayout,
    SlotOutOfBounds,
    RecordSize,
    Full,
    Overflow,
}
impl fmt::Display for PageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "page {self:?}")
    }
}
impl std::error::Error for PageError {}

fn page_error(code: u64) -> PageError {
    match code {
        PAGE_ERR_SIZE => PageError::Size,
        PAGE_ERR_CHECKSUM => PageError::Checksum,
        PAGE_ERR_UNSUPPORTED_HEADER => PageError::UnsupportedHeader,
        PAGE_ERR_SLOT_LAYOUT => PageError::SlotLayout,
        PAGE_ERR_SLOT_OUT_OF_BOUNDS => PageError::SlotOutOfBounds,
        PAGE_ERR_RECORD_SIZE => PageError::RecordSize,
        PAGE_ERR_FULL => PageError::Full,
        _ => PageError::Overflow,
    }
}

/// Exactly these fields are encoded at offsets 0,8,16,20,22,24,25,26,28.
/// The Rust struct itself is never cast to wire bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageHeader {
    pub page_lsn: u64,
    pub page_id: u64,
    pub checksum_crc32c: u32,
    pub slot_count: u16,
    pub free_space_offset: u16,
    pub page_kind_tag: u8,
    pub level: u8,
    pub flags: u16,
    pub right_sibling_page: u32,
}
const HDR_OUT_LSN: usize = 0;
const HDR_OUT_PAGE_ID: usize = 1;
const HDR_OUT_CHECKSUM: usize = 2;
const HDR_OUT_SLOT_COUNT: usize = 3;
const HDR_OUT_FREE_SPACE: usize = 4;
const HDR_OUT_KIND: usize = 5;
const HDR_OUT_LEVEL: usize = 6;
const HDR_OUT_FLAGS: usize = 7;
const HDR_OUT_RIGHT_SIBLING: usize = 8;
const HDR_OUT_WORDS: usize = 9;

impl PageHeader {
    fn decode(bytes: &[u8]) -> Self {
        let mut out = [0u64; HDR_OUT_WORDS];
        binding::page_decode_header(bytes, &mut out);
        Self {
            page_lsn: out[HDR_OUT_LSN],
            page_id: out[HDR_OUT_PAGE_ID],
            checksum_crc32c: out[HDR_OUT_CHECKSUM] as u32,
            slot_count: out[HDR_OUT_SLOT_COUNT] as u16,
            free_space_offset: out[HDR_OUT_FREE_SPACE] as u16,
            page_kind_tag: out[HDR_OUT_KIND] as u8,
            level: out[HDR_OUT_LEVEL] as u8,
            flags: out[HDR_OUT_FLAGS] as u16,
            right_sibling_page: out[HDR_OUT_RIGHT_SIBLING] as u32,
        }
    }

    #[cfg(test)]
    fn decode_reference(bytes: &[u8]) -> Self {
        Self {
            page_lsn: u64::from_le_bytes(
                bytes[HDR_LSN..HDR_PAGE_ID].try_into().expect("fixed field"),
            ),
            page_id: u64::from_le_bytes(
                bytes[HDR_PAGE_ID..HDR_CHECKSUM]
                    .try_into()
                    .expect("fixed field"),
            ),
            checksum_crc32c: read_u32(bytes, HDR_CHECKSUM),
            slot_count: read_u16(bytes, HDR_SLOT_COUNT),
            free_space_offset: read_u16(bytes, HDR_FREE_SPACE),
            page_kind_tag: bytes[HDR_KIND],
            level: bytes[HDR_LEVEL],
            flags: read_u16(bytes, HDR_FLAGS),
            right_sibling_page: read_u32(bytes, HDR_RIGHT_SIBLING),
        }
    }
}
#[cfg(test)]
fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}
#[cfg(test)]
fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}
#[cfg(test)]
fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
const CRC_RANGE: Range<usize> = HDR_CHECKSUM..HDR_CHECKSUM + size_of::<u32>();

// The CRC32C slicing-by-8 tables live in the Vesper port
// (vesper/src/crc.ves, #7735). The const-built tables below are kept only as
// the test reference: every word is checked against the port's.

/// Castagnoli polynomial, bit-reflected.
#[cfg(test)]
const CRC32C_POLY_REFLECTED: u32 = 0x82f6_3b78;
/// Initial and final XOR of CRC32C: all ones.
#[cfg(test)]
pub(crate) const CRC32C_XOR: u32 = !0;
/// Entries of a byte-indexed CRC table: one per byte value.
#[cfg(test)]
const CRC_TABLE_LEN: usize = 1 << u8::BITS;
/// Selects the low byte of a CRC state.
#[cfg(test)]
const BYTE_MASK: u32 = u8::MAX as u32;

#[cfg(test)]
pub(crate) const CRC_TABLE: [u32; CRC_TABLE_LEN] = {
    let mut table = [0u32; CRC_TABLE_LEN];
    let mut i = 0;
    while i < CRC_TABLE_LEN {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < u8::BITS {
            crc = (crc >> 1)
                ^ if crc & 1 == 0 {
                    0
                } else {
                    CRC32C_POLY_REFLECTED
                };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// Number of byte tables of the slicing-by-8 CRC
/// (vesper/src/crc.ves): table `k` holds the CRC state of a byte followed by
/// `k` zero bytes.
#[cfg(test)]
pub(crate) const CRC_SLICES: usize = 8;

#[cfg(test)]
pub(crate) const CRC_TABLES: [u32; CRC_TABLE_LEN * CRC_SLICES] = {
    let mut tables = [0u32; CRC_TABLE_LEN * CRC_SLICES];
    let mut i = 0;
    while i < CRC_TABLE_LEN {
        tables[i] = CRC_TABLE[i];
        i += 1;
    }
    let mut k = 1;
    while k < CRC_SLICES {
        let mut i = 0;
        while i < CRC_TABLE_LEN {
            let prev = tables[(k - 1) * CRC_TABLE_LEN + i];
            tables[k * CRC_TABLE_LEN + i] =
                (prev >> u8::BITS) ^ CRC_TABLE[(prev & BYTE_MASK) as usize];
            i += 1;
        }
        k += 1;
    }
    tables
};

/// Castagnoli CRC32C (reflected 0x82f63b78, init/final XOR all ones).
/// The checksum field itself is treated as four zero bytes.
pub fn page_crc32c(bytes: &[u8]) -> Result<u32, PageError> {
    if bytes.len() != PAGE_SIZE {
        return Err(PageError::Size);
    }
    Ok(crate::port::binding::page_crc32c(bytes) as u32)
}

/// Table-driven CRC32C state update; callers apply the initial and final XOR.
#[cfg(test)]
pub(crate) fn crc32c_update(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc = (crc >> u8::BITS) ^ CRC_TABLE[((crc ^ u32::from(byte)) & BYTE_MASK) as usize];
    }
    crc
}

/// Castagnoli CRC32C of a whole byte string (used by WAL frames and headers).
pub fn crc32c(bytes: &[u8]) -> u32 {
    crate::port::binding::page_crc32c_bytes(bytes) as u32
}

/// Validated page bytes. Mutations never expose raw mutable bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct SlottedPage {
    bytes: Box<[u8; PAGE_SIZE]>,
}
impl fmt::Debug for SlottedPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlottedPage")
            .field("header", &self.header())
            .finish()
    }
}
impl SlottedPage {
    /// Supported kind 1: opaque slotted records at level 0, flags 0.
    /// The sibling ID is preserved metadata, not a tree traversal contract.
    pub fn new(page_id: u64, right_sibling_page: u32) -> Self {
        let mut page = Self {
            bytes: Box::new([0; PAGE_SIZE]),
        };
        binding::page_new_slotted(page.bytes.as_mut(), page_id, u64::from(right_sibling_page));
        page
    }

    #[cfg(test)]
    fn new_reference(page_id: u64, right_sibling_page: u32) -> Self {
        let mut page = Self {
            bytes: Box::new([0; PAGE_SIZE]),
        };
        page.bytes[HDR_PAGE_ID..HDR_CHECKSUM].copy_from_slice(&page_id.to_le_bytes());
        write_u16(page.bytes.as_mut(), HDR_FREE_SPACE, PAGE_SIZE as u16);
        page.bytes[HDR_KIND] = PAGE_KIND_SLOTTED;
        page.bytes[HDR_RIGHT_SIBLING..HEADER_SIZE]
            .copy_from_slice(&right_sibling_page.to_le_bytes());
        page.refresh_crc();
        page
    }
    /// Validates borrowed bytes before copying, so failures preserve the input.
    pub fn decode(bytes: &[u8]) -> Result<Self, PageError> {
        let mut seen = [0u64; VALIDATE_BITMAP_WORDS];
        let err = binding::page_decode_slotted(bytes, &mut seen);
        if err != 0 {
            return Err(page_error(err));
        }
        let mut page = Self {
            bytes: Box::new([0; PAGE_SIZE]),
        };
        page.bytes.copy_from_slice(bytes);
        Ok(page)
    }

    #[cfg(test)]
    fn decode_reference(bytes: &[u8]) -> Result<Self, PageError> {
        if bytes.len() != PAGE_SIZE {
            return Err(PageError::Size);
        }
        let h = PageHeader::decode(bytes);
        if page_crc32c(bytes)? != h.checksum_crc32c {
            return Err(PageError::Checksum);
        }
        let mut seen = [0u64; VALIDATE_BITMAP_WORDS];
        let err = binding::page_validate(bytes, &mut seen);
        if err != 0 {
            return Err(page_error(err));
        }
        let mut page = Self {
            bytes: Box::new([0; PAGE_SIZE]),
        };
        page.bytes.copy_from_slice(bytes);
        Ok(page)
    }
    pub fn header(&self) -> PageHeader {
        PageHeader::decode(self.bytes.as_slice())
    }
    pub fn as_bytes(&self) -> &[u8; PAGE_SIZE] {
        &self.bytes
    }
    pub fn slot_count(&self) -> usize {
        binding::page_slot_count(self.bytes.as_slice()) as usize
    }
    #[cfg(test)]
    fn slot_count_reference(&self) -> usize {
        usize::from(read_u16(self.bytes.as_slice(), HDR_SLOT_COUNT))
    }
    pub fn free_bytes(&self) -> usize {
        binding::page_free_bytes(self.bytes.as_slice()) as usize
    }

    #[cfg(test)]
    fn free_bytes_reference(&self) -> usize {
        usize::from(read_u16(self.bytes.as_slice(), HDR_FREE_SPACE))
            - (HEADER_SIZE + self.slot_count() * SLOT_SIZE)
    }
    /// Header, directory and live record bytes; `PAGE_SIZE - used_bytes()`
    /// is what an update (which compacts) can still use.
    pub fn used_bytes(&self) -> usize {
        binding::page_used_bytes(self.bytes.as_slice()) as usize
    }
    pub fn read(&self, slot: u16) -> Result<&[u8], PageError> {
        let mut out = [0u64; SLOT_RANGE_WORDS];
        let err = binding::page_read_range(self.bytes.as_slice(), u64::from(slot), &mut out);
        if err != 0 {
            Err(page_error(err))
        } else {
            Ok(&self.bytes[(out[0] as usize)..(out[1] as usize)])
        }
    }
    #[cfg(test)]
    fn read_reference(&self, slot: u16) -> Result<&[u8], PageError> {
        if usize::from(slot) >= self.slot_count_reference() {
            return Err(PageError::SlotOutOfBounds);
        }
        let range = slot_range(self.bytes.as_slice(), usize::from(slot))?;
        Ok(&self.bytes[range])
    }
    pub fn insert(&mut self, record: &[u8]) -> Result<u16, PageError> {
        let res = binding::page_insert(self.bytes.as_mut(), record);
        if res >= INSERT_ERROR_BASE {
            Err(page_error(res - INSERT_ERROR_BASE))
        } else {
            self.refresh_crc();
            Ok(res as u16)
        }
    }
    /// Rebuilds/compacts into a fresh page, retaining slot identities and metadata.
    /// A capacity or invalid-slot failure leaves the entire previous page intact.
    pub fn update(&mut self, slot: u16, record: &[u8]) -> Result<(), PageError> {
        let mut scratch = Box::new([0u8; PAGE_SIZE]);
        let err = binding::page_update(
            self.bytes.as_mut(),
            u64::from(slot),
            record,
            scratch.as_mut(),
        );
        if err != 0 {
            Err(page_error(err))
        } else {
            self.refresh_crc();
            Ok(())
        }
    }
    pub(crate) fn set_lsn(&mut self, lsn: u64) {
        binding::page_set_lsn(self.bytes.as_mut(), lsn);
    }
    #[cfg(test)]
    fn set_lsn_reference(&mut self, lsn: u64) {
        self.bytes[HDR_LSN..HDR_PAGE_ID].copy_from_slice(&lsn.to_le_bytes());
        self.refresh_crc_reference();
    }
    fn refresh_crc(&mut self) {
        binding::store_pages_seal(self.bytes.as_mut());
    }
    #[cfg(test)]
    fn refresh_crc_reference(&mut self) {
        let checksum = page_crc32c(self.bytes.as_slice()).expect("fixed page length");
        self.bytes[CRC_RANGE].copy_from_slice(&checksum.to_le_bytes());
    }
}
const SLOT_RANGE_WORDS: usize = 2;
#[cfg(test)]
const ERR_SLOT_LAYOUT_CODE: u64 = 4;
#[cfg(test)]
const ERR_OVERFLOW_CODE: u64 = 8;

#[cfg(test)]
fn slot_range(bytes: &[u8], slot: usize) -> Result<Range<usize>, PageError> {
    let mut out = [0u64; SLOT_RANGE_WORDS];
    match crate::port::binding::page_slot_range(bytes, slot as u64, &mut out) {
        0 => Ok((out[0] as usize)..(out[1] as usize)),
        ERR_OVERFLOW_CODE => Err(PageError::Overflow),
        ERR_SLOT_LAYOUT_CODE => Err(PageError::SlotLayout),
        _ => Err(PageError::SlotLayout),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standard_castagnoli_check_vector() {
        assert_eq!(crc32c(b"123456789"), 0xe306_9283);
    }

    fn slot_range_reference(bytes: &[u8], slot: usize) -> Result<Range<usize>, PageError> {
        let offset = HEADER_SIZE
            .checked_add(slot.checked_mul(SLOT_SIZE).ok_or(PageError::Overflow)?)
            .ok_or(PageError::Overflow)?;
        if offset.checked_add(SLOT_SIZE).ok_or(PageError::Overflow)? > PAGE_SIZE {
            return Err(PageError::SlotLayout);
        }
        let start = usize::from(read_u16(bytes, offset));
        let len = usize::from(read_u16(bytes, offset + SLOT_LEN_AT));
        let end = start.checked_add(len).ok_or(PageError::Overflow)?;
        if len == 0 || end > PAGE_SIZE {
            return Err(PageError::SlotLayout);
        }
        Ok(start..end)
    }

    #[test]
    fn vesper_slot_range_matches_reference() {
        let mut p = [0u8; PAGE_SIZE];
        let mut seed = 0x5107_2a46_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        for case in 0..200 {
            let slot = match case {
                0 => usize::MAX,
                1 => (usize::MAX - HEADER_SIZE) / SLOT_SIZE,
                2 => PAGE_SIZE,
                _ => (next() % 4200) as usize,
            };
            if slot < 4088 {
                let off = HEADER_SIZE + slot * SLOT_SIZE;
                let start = (next() % (PAGE_SIZE as u64 + 64)) as u16;
                let len = (next() % 256) as u16;
                p[off..off + 2].copy_from_slice(&start.to_le_bytes());
                p[off + 2..off + 4].copy_from_slice(&len.to_le_bytes());
            }
            assert_eq!(
                slot_range(&p, slot),
                slot_range_reference(&p, slot),
                "case {case} slot={slot}"
            );
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_slot_range() {
        const ITERS: usize = 5000;
        const EPOCHS: usize = 15;
        let mut p = [0u8; PAGE_SIZE];
        let off = HEADER_SIZE + 3 * SLOT_SIZE;
        p[off..off + 2].copy_from_slice(&4096u16.to_le_bytes());
        p[off + 2..off + 4].copy_from_slice(&64u16.to_le_bytes());
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(slot_range(std::hint::black_box(&p), 3));
        };
        let rust = || {
            let _ = std::hint::black_box(slot_range_reference(std::hint::black_box(&p), 3));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "page::slot_range port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    fn page_crc32c_reference(bytes: &[u8]) -> Result<u32, PageError> {
        if bytes.len() != PAGE_SIZE {
            return Err(PageError::Size);
        }
        let mut crc = crc32c_update(CRC32C_XOR, &bytes[..CRC_RANGE.start]);
        crc = crc32c_update(crc, &[0; size_of::<u32>()]);
        Ok(CRC32C_XOR ^ crc32c_update(crc, &bytes[CRC_RANGE.end..]))
    }

    fn crc32c_reference(bytes: &[u8]) -> u32 {
        CRC32C_XOR ^ crc32c_update(CRC32C_XOR, bytes)
    }

    #[test]
    fn vesper_page_crc32c_matches_reference() {
        let mut seed = 0x000c_3c32_c001_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        let mut page = [0u8; PAGE_SIZE];
        for case in 0..32 {
            for b in &mut page {
                *b = (next() >> 56) as u8;
            }
            assert_eq!(
                page_crc32c(&page),
                page_crc32c_reference(&page),
                "page case {case}"
            );
        }
        assert_eq!(
            page_crc32c(&page[..PAGE_SIZE - 1]),
            page_crc32c_reference(&page[..PAGE_SIZE - 1])
        );
    }

    #[test]
    fn vesper_crc_tables_match_reference() {
        for (idx, &word) in CRC_TABLES.iter().enumerate() {
            assert_eq!(
                crate::port::binding::page_crc_table_word(idx as u64),
                u64::from(word),
                "table word {idx}"
            );
        }
        assert_eq!(
            crate::port::binding::page_crc_table_word(CRC_TABLES.len() as u64),
            0,
            "past the end"
        );
    }

    #[test]
    fn vesper_crc32c_matches_reference_on_random_strings() {
        const CASES: usize = 20_000;
        const MAX_LEN: u64 = 600;
        let mut seed = 0x000c_3c32_c003_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        for case in 0..CASES {
            let len = (next() >> 32) % (MAX_LEN + 1);
            let buf: Vec<u8> = (0..len).map(|_| (next() >> 56) as u8).collect();
            assert_eq!(crc32c(&buf), crc32c_reference(&buf), "case {case}");
        }
    }

    #[test]
    fn vesper_crc32c_matches_reference() {
        let mut seed = 0x000c_3c32_c002_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        for len in [0usize, 1, 3, 7, 8, 9, 15, 16, 31, 64, 127, 513, 4096] {
            let mut buf = vec![0u8; len];
            for b in &mut buf {
                *b = (next() >> 56) as u8;
            }
            assert_eq!(crc32c(&buf), crc32c_reference(&buf), "len {len}");
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_page_crc32c() {
        const ITERS: usize = 2000;
        const EPOCHS: usize = 15;
        let mut page = [0u8; PAGE_SIZE];
        for (i, b) in page.iter_mut().enumerate() {
            *b = (i.wrapping_mul(131)) as u8;
        }
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(page_crc32c(std::hint::black_box(&page)));
        };
        let rust = || {
            let _ = std::hint::black_box(page_crc32c_reference(std::hint::black_box(&page)));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "page::page_crc32c port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_crc32c() {
        const ITERS: usize = 5000;
        const EPOCHS: usize = 15;
        let buf: Vec<u8> = (0..1024).map(|i| (i * 37) as u8).collect();
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(crc32c(std::hint::black_box(&buf)));
        };
        let rust = || {
            let _ = std::hint::black_box(crc32c_reference(std::hint::black_box(&buf)));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "page::crc32c port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_free_bytes_matches_reference() {
        let mut p = SlottedPage::new(1, 0);
        assert_eq!(p.free_bytes(), p.free_bytes_reference());
        for i in 0..8u8 {
            let rec = vec![i; (i as usize + 1) * 17];
            p.insert(&rec).unwrap();
            assert_eq!(p.free_bytes(), p.free_bytes_reference());
        }
        p.update(2, &[99u8; 5]).unwrap();
        assert_eq!(p.free_bytes(), p.free_bytes_reference());
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_free_bytes() {
        const ITERS: usize = 5000;
        const EPOCHS: usize = 15;
        let mut p = SlottedPage::new(1, 0);
        p.insert(b"hello world").unwrap();
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(std::hint::black_box(&p).free_bytes());
        };
        let rust = || {
            let _ = std::hint::black_box(std::hint::black_box(&p).free_bytes_reference());
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "page::free_bytes port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_slotted_new_matches_reference() {
        for &(id, sib) in &[(0u64, 0u32), (1, 7), (42, 99), (u64::MAX, u32::MAX)] {
            let a = SlottedPage::new(id, sib);
            let b = SlottedPage::new_reference(id, sib);
            assert_eq!(a.as_bytes(), b.as_bytes());
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_slotted_new() {
        const ITERS: usize = 2000;
        const EPOCHS: usize = 11;
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(SlottedPage::new(42, 99));
        };
        let rust = || {
            let _ = std::hint::black_box(SlottedPage::new_reference(42, 99));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "page::SlottedPage::new port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_page_header_decode_matches_reference() {
        let mut p = SlottedPage::new(42, 99);
        p.set_lsn(123456789);
        p.insert(b"hello").unwrap();
        assert_eq!(
            PageHeader::decode(p.as_bytes()),
            PageHeader::decode_reference(p.as_bytes())
        );
        let raw = [0xABu8; PAGE_SIZE];
        assert_eq!(PageHeader::decode(&raw), PageHeader::decode_reference(&raw));
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_page_header_decode() {
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 11;
        let mut p = SlottedPage::new(42, 99);
        p.set_lsn(123456789);
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(PageHeader::decode(std::hint::black_box(p.as_bytes())));
        };
        let rust = || {
            let _ = std::hint::black_box(PageHeader::decode_reference(std::hint::black_box(
                p.as_bytes(),
            )));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "page::PageHeader::decode port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_slotted_decode_and_set_lsn_match_reference() {
        let mut p1 = SlottedPage::new(7, 3);
        p1.insert(b"alpha").unwrap();
        p1.insert(b"beta").unwrap();
        let mut p2 = p1.clone();
        p1.set_lsn(987654321);
        p2.set_lsn_reference(987654321);
        assert_eq!(p1.as_bytes(), p2.as_bytes());
        assert_eq!(
            SlottedPage::decode(p1.as_bytes()).map(|p| *p.as_bytes()),
            SlottedPage::decode_reference(p1.as_bytes()).map(|p| *p.as_bytes())
        );
        assert_eq!(
            SlottedPage::decode(&[0u8; 100]).err(),
            SlottedPage::decode_reference(&[0u8; 100]).err()
        );
        let mut bad = *p1.as_bytes();
        bad[100] ^= 1;
        assert_eq!(
            SlottedPage::decode(&bad).err(),
            SlottedPage::decode_reference(&bad).err()
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_slotted_decode() {
        const ITERS: usize = 2000;
        const EPOCHS: usize = 11;
        let mut p = SlottedPage::new(7, 3);
        p.insert(b"alpha").unwrap();
        p.insert(b"beta").unwrap();
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(SlottedPage::decode(std::hint::black_box(p.as_bytes())));
        };
        let rust = || {
            let _ = std::hint::black_box(SlottedPage::decode_reference(std::hint::black_box(
                p.as_bytes(),
            )));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "page::SlottedPage::decode port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_slotted_set_lsn() {
        const ITERS: usize = 2000;
        const EPOCHS: usize = 11;
        let mut p_port = SlottedPage::new(7, 3);
        let mut p_rust = p_port.clone();
        let time = |f: &mut dyn FnMut()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let a1 = time(&mut || std::hint::black_box(&mut p_port).set_lsn(42));
            let b1 = time(&mut || std::hint::black_box(&mut p_rust).set_lsn_reference(42));
            let b2 = time(&mut || std::hint::black_box(&mut p_rust).set_lsn_reference(42));
            let a2 = time(&mut || std::hint::black_box(&mut p_port).set_lsn(42));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "page::SlottedPage::set_lsn port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_slot_count_and_read_match_reference() {
        let mut p = SlottedPage::new(7, 3);
        assert_eq!(p.slot_count(), p.slot_count_reference());
        assert_eq!(p.read(0), p.read_reference(0));
        p.insert(b"alpha").unwrap();
        p.insert(b"beta").unwrap();
        assert_eq!(p.slot_count(), p.slot_count_reference());
        for s in 0..=3 {
            assert_eq!(p.read(s), p.read_reference(s));
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_slot_count() {
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 11;
        let mut p = SlottedPage::new(7, 3);
        p.insert(b"alpha").unwrap();
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(std::hint::black_box(&p).slot_count());
        };
        let rust = || {
            let _ = std::hint::black_box(std::hint::black_box(&p).slot_count_reference());
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "page::SlottedPage::slot_count port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_slotted_read() {
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 11;
        let mut p = SlottedPage::new(7, 3);
        p.insert(b"alpha").unwrap();
        p.insert(b"beta").unwrap();
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(std::hint::black_box(&p).read(1));
        };
        let rust = || {
            let _ = std::hint::black_box(std::hint::black_box(&p).read_reference(1));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "page::SlottedPage::read port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}
