//! Write-ahead log: record codec, checked frames, two ping-pong headers and
//! checkpoint truncation.
//!
//! File layout: header slots at byte 0 and byte 32, frames from byte 64.
//!
//! | Header bytes | Field |
//! | --- | --- |
//! | 0..8 | magic `QRYWAL01` |
//! | 8..16 | generation `seq` (u64 LE) |
//! | 16..24 | `base_lsn`: LSN of the first frame (u64 LE) |
//! | 24..28 | CRC32C of bytes 0..24 |
//! | 28..32 | zero |
//!
//! The valid header with the larger generation wins. A frame is
//! `[len u32][lsn u64][crc u32][payload; len]` where the CRC32C covers the
//! generation, `len`, `lsn` and the payload. Binding the generation makes
//! frames left over from before a truncation invalid even when their bytes
//! survive. LSNs are consecutive record numbers starting at `base_lsn`; the
//! log ends at the first torn, mismatching or out-of-sequence frame.
use crate::device::{Device, FileId};
use crate::durable::{DbError, DbErrorKind};
#[cfg(test)]
use crate::page::{crc32c, crc32c_update};
use crate::page::{CRC_TABLES, PAGE_SIZE};
use std::mem::size_of;
#[cfg(test)]
use std::ops::Range;

pub const HEADER_BYTES: u64 = 64;
/// Bytes of each of the two ping-pong header slots.
const HEADER_SLOT: usize = 32;
/// Header slots; generations alternate between them.
const HEADER_SLOTS: u64 = 2;
#[cfg(test)]
const MAGIC: &[u8; 8] = b"QRYWAL01";
// Header fields (see the module docs).
#[cfg(test)]
const HDR_MAGIC: Range<usize> = 0..8;
#[cfg(test)]
const HDR_SEQ: Range<usize> = 8..16;
#[cfg(test)]
const HDR_BASE_LSN: Range<usize> = 16..24;
#[cfg(test)]
const HDR_CRC: Range<usize> = 24..28;
/// Words `decode_header` of the Vesper build fills: `seq` and `base_lsn`.
const DECODED_HEADER_WORDS: usize = 2;
/// The generation and first LSN of a new log.
const FIRST_GENERATION: u64 = 1;
pub(crate) const FIRST_LSN: u64 = 1;
/// `[len u32][lsn u64][crc u32]` before each frame's payload.
pub(crate) const FRAME_HEADER: usize = 16;
#[cfg(test)]
pub(crate) const FRAME_LEN: Range<usize> = 0..4;
#[cfg(test)]
pub(crate) const FRAME_LSN: Range<usize> = 4..12;
#[cfg(test)]
pub(crate) const FRAME_CRC: Range<usize> = 12..16;
/// Room for a record's fixed fields (tag, ids, slot and length prefixes)
/// beside its byte strings.
const RECORD_FIXED_BYTES: usize = 64;
/// The largest payload: an update carrying before and after images of up
/// to a page each, plus fixed fields (a full page image is smaller).
pub const MAX_PAYLOAD: usize = 2 * PAGE_SIZE + RECORD_FIXED_BYTES;

// Encoded record field sizes: a one-byte tag, u64 ids (txn, prev, page,
// undo_next), a u16 slot and a u32 length before each byte string.
pub(crate) const RECORD_TAG_BYTES: u64 = 1;
pub(crate) const RECORD_ID_BYTES: u64 = size_of::<u64>() as u64;
#[cfg(test)]
pub(crate) const RECORD_SLOT_BYTES: u64 = size_of::<u16>() as u64;
pub(crate) const RECORD_LEN_BYTES: u64 = size_of::<u32>() as u64;

// Record tags (the first payload byte).
const TAG_PAGE_IMAGE: u64 = 1;
const TAG_INSERT: u64 = 2;
const TAG_UPDATE: u64 = 3;
const TAG_COMPENSATION: u64 = 4;
const TAG_COMMIT: u64 = 5;
const TAG_END: u64 = 6;

// `wal_decode` status codes (0 is success; any other code is a truncated
// record).
const DECODE_UNKNOWN_TAG: u64 = 1;
const DECODE_PAGE_IMAGE_LEN: u64 = 2;
const DECODE_TRAILING_BYTES: u64 = 3;
const DECODE_TOO_LONG: u64 = 4;
/// Words of `wal_decode`'s output: tag, txn, prev, page, undo_next, slot,
/// then offset and length of each of the two byte strings.
const DECODE_META_WORDS: usize = 10;

/// One logged action. Slot images include Quarry's one-byte record tag
/// (`1` live, `0` tombstone).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogRecord {
    /// Full page image logged before the first change to a page after a
    /// checkpoint (or for a new page). Redo-only; repairs torn page writes.
    PageImage {
        page: u64,
        bytes: Vec<u8>,
    },
    Insert {
        txn: u64,
        prev: u64,
        page: u64,
        slot: u16,
        after: Vec<u8>,
    },
    Update {
        txn: u64,
        prev: u64,
        page: u64,
        slot: u16,
        before: Vec<u8>,
        after: Vec<u8>,
    },
    /// Redo-only compensation written while undoing; `undo_next` is the
    /// next record of the transaction still to undo (0 when none).
    Compensation {
        txn: u64,
        prev: u64,
        page: u64,
        slot: u16,
        image: Vec<u8>,
        undo_next: u64,
    },
    Commit {
        txn: u64,
        prev: u64,
    },
    /// The transaction is finished after a complete rollback.
    End {
        txn: u64,
        prev: u64,
    },
}

impl LogRecord {
    fn tag_and_txn_page(&self) -> (u64, u64, u64) {
        match self {
            Self::PageImage { page, .. } => (TAG_PAGE_IMAGE, 0, *page),
            Self::Insert { txn, page, .. }
            | Self::Update { txn, page, .. }
            | Self::Compensation { txn, page, .. } => (
                match self {
                    Self::Insert { .. } => TAG_INSERT,
                    Self::Update { .. } => TAG_UPDATE,
                    _ => TAG_COMPENSATION,
                },
                *txn,
                *page,
            ),
            Self::Commit { txn, .. } => (TAG_COMMIT, *txn, 0),
            Self::End { txn, .. } => (TAG_END, *txn, 0),
        }
    }
    pub fn txn(&self) -> Option<u64> {
        let (tag, txn, _) = self.tag_and_txn_page();
        crate::port::binding::wal_record_has_txn(tag).then_some(txn)
    }
    #[cfg(test)]
    fn txn_reference(&self) -> Option<u64> {
        match self {
            Self::PageImage { .. } => None,
            Self::Insert { txn, .. }
            | Self::Update { txn, .. }
            | Self::Compensation { txn, .. }
            | Self::Commit { txn, .. }
            | Self::End { txn, .. } => Some(*txn),
        }
    }
    pub fn page(&self) -> Option<u64> {
        let (tag, _, page) = self.tag_and_txn_page();
        crate::port::binding::wal_record_has_page(tag).then_some(page)
    }
    #[cfg(test)]
    fn page_reference(&self) -> Option<u64> {
        match self {
            Self::PageImage { page, .. }
            | Self::Insert { page, .. }
            | Self::Update { page, .. }
            | Self::Compensation { page, .. } => Some(*page),
            Self::Commit { .. } | Self::End { .. } => None,
        }
    }
    pub(crate) fn encode(&self) -> Vec<u8> {
        let (tag, txn, prev, page, undo_next, slot, b1, b2): (
            u64,
            u64,
            u64,
            u64,
            u64,
            u64,
            &[u8],
            &[u8],
        ) = match self {
            Self::PageImage { page, bytes } => (TAG_PAGE_IMAGE, 0, 0, *page, 0, 0, bytes, &[]),
            Self::Insert {
                txn,
                prev,
                page,
                slot,
                after,
            } => (
                TAG_INSERT,
                *txn,
                *prev,
                *page,
                0,
                u64::from(*slot),
                after,
                &[],
            ),
            Self::Update {
                txn,
                prev,
                page,
                slot,
                before,
                after,
            } => (
                TAG_UPDATE,
                *txn,
                *prev,
                *page,
                0,
                u64::from(*slot),
                before,
                after,
            ),
            Self::Compensation {
                txn,
                prev,
                page,
                slot,
                image,
                undo_next,
            } => (
                TAG_COMPENSATION,
                *txn,
                *prev,
                *page,
                *undo_next,
                u64::from(*slot),
                image,
                &[],
            ),
            Self::Commit { txn, prev } => (TAG_COMMIT, *txn, *prev, 0, 0, 0, &[], &[]),
            Self::End { txn, prev } => (TAG_END, *txn, *prev, 0, 0, 0, &[], &[]),
        };
        let mut out = vec![0u8; RECORD_FIXED_BYTES + b1.len() + b2.len()];
        let len = crate::port::binding::wal_encode(
            tag, txn, prev, page, undo_next, slot, b1, b2, &mut out,
        ) as usize;
        out.truncate(len);
        out
    }
    /// Strict decode: trailing bytes, unknown tags and bad lengths are errors.
    pub fn decode(payload: &[u8]) -> Result<Self, DbError> {
        let mut meta = [0u64; DECODE_META_WORDS];
        match crate::port::binding::wal_decode(payload, &mut meta) {
            0 => {}
            DECODE_UNKNOWN_TAG => return Err(corrupt("unknown log record tag")),
            DECODE_PAGE_IMAGE_LEN => return Err(corrupt("page image length")),
            DECODE_TRAILING_BYTES => return Err(corrupt("trailing log record bytes")),
            DECODE_TOO_LONG => return Err(corrupt("log byte string too long")),
            _ => return Err(corrupt("truncated log record")),
        }
        let [tag, txn, prev, page, undo_next, slot, b1_off, b1_len, b2_off, b2_len] = meta;
        let b1 = payload[b1_off as usize..(b1_off + b1_len) as usize].to_vec();
        match tag {
            TAG_PAGE_IMAGE => Ok(Self::PageImage { page, bytes: b1 }),
            TAG_INSERT => Ok(Self::Insert {
                txn,
                prev,
                page,
                slot: slot as u16,
                after: b1,
            }),
            TAG_UPDATE => Ok(Self::Update {
                txn,
                prev,
                page,
                slot: slot as u16,
                before: b1,
                after: payload[b2_off as usize..(b2_off + b2_len) as usize].to_vec(),
            }),
            TAG_COMPENSATION => Ok(Self::Compensation {
                txn,
                prev,
                page,
                slot: slot as u16,
                image: b1,
                undo_next,
            }),
            TAG_COMMIT => Ok(Self::Commit { txn, prev }),
            _ => Ok(Self::End { txn, prev }),
        }
    }
}
fn corrupt(message: &str) -> DbError {
    DbError::new(DbErrorKind::Corrupt, message)
}

/// Why the scanned log ended before the end of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TailDefect {
    TornHeader,
    TornPayload,
    Oversize,
    BadChecksum,
    OutOfSequence,
}

#[derive(Debug)]
pub(crate) struct Scan {
    pub seq: u64,
    pub base_lsn: u64,
    pub records: Vec<(u64, LogRecord)>,
    pub valid_end: u64,
    pub file_len: u64,
    pub tail: Option<TailDefect>,
}

fn encode_header(seq: u64, base_lsn: u64) -> [u8; HEADER_SLOT] {
    let mut h = [0u8; HEADER_SLOT];
    crate::port::binding::wal_encode_header(seq, base_lsn, &CRC_TABLES, &mut h);
    h
}
fn decode_header(h: &[u8]) -> Option<(u64, u64)> {
    let mut out = [0u64; DECODED_HEADER_WORDS];
    if crate::port::binding::wal_decode_header(h, &CRC_TABLES, &mut out) == 0 {
        return None;
    }
    Some((out[0], out[1]))
}
#[cfg(test)]
fn frame_crc(seq: u64, len: u32, lsn: u64, payload: &[u8]) -> u32 {
    let mut c = crc32c_update(!0, &seq.to_le_bytes());
    c = crc32c_update(c, &len.to_le_bytes());
    c = crc32c_update(c, &lsn.to_le_bytes());
    !crc32c_update(c, payload)
}

/// Words `scan_frames` of the Vesper build reports before its frame list
/// (end offset, tail code, frame count); each frame then takes two words.
const SCAN_FRAMES: usize = 3;
const SCAN_END: usize = 0;
const SCAN_TAIL: usize = 1;
const SCAN_FRAME_WORDS: usize = 2;
/// A recovering log may grow past its limit: it may hold up to this many
/// times the limit plus [`RECOVERY_SPARE_PAYLOADS`] largest payloads (see
/// `Db::open`).
const RECOVERY_LIMIT_FACTOR: u64 = 2;
const RECOVERY_SPARE_PAYLOADS: u64 = 4;
/// `scan_frames` tail codes (0 is a clean end) and the one that reports an
/// exhausted LSN counter.
const TAIL_LSN_EXHAUSTED: u64 = 6;
const TAILS: [TailDefect; 5] = [
    TailDefect::TornHeader,
    TailDefect::TornPayload,
    TailDefect::Oversize,
    TailDefect::BadChecksum,
    TailDefect::OutOfSequence,
];

type Frames = (Vec<(u64, LogRecord)>, usize, Option<TailDefect>);

/// Walks the frames of `file` after the two headers in Vesper, then decodes
/// the payloads it found.
fn scan_frames(file: &[u8], seq: u64, base_lsn: u64) -> Result<Frames, DbError> {
    let mut out = vec![0u64; SCAN_FRAMES + SCAN_FRAME_WORDS * (file.len() / FRAME_HEADER + 1)];
    let count = crate::port::binding::wal_scan_frames(
        file,
        HEADER_BYTES,
        seq,
        base_lsn,
        &CRC_TABLES,
        &mut out,
    ) as usize;
    let mut records = Vec::with_capacity(count);
    for i in 0..count {
        let frame = &out[SCAN_FRAMES + i * SCAN_FRAME_WORDS..][..SCAN_FRAME_WORDS];
        let start = frame[0] as usize;
        // A checked frame that does not decode is corruption, not a torn tail.
        let record = LogRecord::decode(&file[start..start + frame[1] as usize])?;
        records.push((base_lsn + i as u64, record));
    }
    let tail = out[SCAN_TAIL];
    if tail == TAIL_LSN_EXHAUSTED {
        return Err(DbError::new(DbErrorKind::Overflow, "LSN exhausted"));
    }
    let tail = (tail != 0).then(|| TAILS[tail as usize - 1]);
    Ok((records, out[SCAN_END] as usize, tail))
}

/// Reads the active header and all valid frames. `Ok(None)` means there is
/// no valid header at all (a never-initialized or destroyed log).
pub(crate) fn scan(dev: &mut impl Device, max_bytes: u64) -> Result<Option<Scan>, DbError> {
    let file_len = dev.len(FileId::Wal)?;
    if file_len < HEADER_BYTES {
        return Ok(None);
    }
    // Recovery may append compensations past the normal limit (see Db::open).
    if file_len
        > HEADER_BYTES
            + max_bytes.saturating_mul(RECOVERY_LIMIT_FACTOR)
            + MAX_PAYLOAD as u64 * RECOVERY_SPARE_PAYLOADS
    {
        return Err(DbError::new(DbErrorKind::Limit, "log file exceeds limit"));
    }
    let mut file = vec![0u8; file_len as usize];
    dev.read_at(FileId::Wal, 0, &mut file)?;
    let headers = [
        decode_header(&file[..HEADER_SLOT]),
        decode_header(&file[HEADER_SLOT..HEADER_BYTES as usize]),
    ];
    let Some((seq, base_lsn)) = headers.into_iter().flatten().max_by_key(|h| h.0) else {
        return Ok(None);
    };
    let (records, at, tail) = scan_frames(&file, seq, base_lsn)?;
    Ok(Some(Scan {
        seq,
        base_lsn,
        records,
        valid_end: at as u64,
        file_len,
        tail,
    }))
}

/// In-memory log tail plus its durable position.
#[derive(Debug)]
pub(crate) struct Wal {
    seq: u64,
    base_lsn: u64,
    next_lsn: u64,
    durable_lsn: u64,
    end_offset: u64,
    buffer: Vec<u8>,
    max_bytes: u64,
    reserved: u64,
}
impl Wal {
    pub fn create(dev: &mut impl Device, max_bytes: u64) -> Result<Self, DbError> {
        dev.set_len(FileId::Wal, 0)?;
        dev.write_at(FileId::Wal, 0, &encode_header(FIRST_GENERATION, FIRST_LSN))?;
        dev.write_at(FileId::Wal, HEADER_SLOT as u64, &[0; HEADER_SLOT])?;
        dev.sync(FileId::Wal)?;
        Ok(Self::at(
            FIRST_GENERATION,
            FIRST_LSN,
            FIRST_LSN,
            HEADER_BYTES,
            max_bytes,
        ))
    }
    pub fn resume(scan: &Scan, max_bytes: u64) -> Self {
        let next =
            crate::port::binding::wal_resume_next_lsn(scan.base_lsn, scan.records.len() as u64);
        Self::at(scan.seq, scan.base_lsn, next, scan.valid_end, max_bytes)
    }
    #[cfg(test)]
    fn resume_reference(scan: &Scan, max_bytes: u64) -> Self {
        let next = scan.base_lsn + scan.records.len() as u64;
        Self::at(scan.seq, scan.base_lsn, next, scan.valid_end, max_bytes)
    }
    fn at(seq: u64, base_lsn: u64, next_lsn: u64, end_offset: u64, max_bytes: u64) -> Self {
        Self {
            seq,
            base_lsn,
            next_lsn,
            durable_lsn: next_lsn - 1,
            end_offset,
            buffer: Vec::new(),
            max_bytes,
            reserved: 0,
        }
    }
    pub fn next_lsn(&self) -> u64 {
        self.next_lsn
    }
    pub fn base_lsn(&self) -> u64 {
        self.base_lsn
    }
    pub fn durable_lsn(&self) -> u64 {
        self.durable_lsn
    }
    /// Log bytes after the headers, including the unflushed buffer.
    pub fn used(&self) -> u64 {
        crate::port::binding::wal_used(self.end_offset, self.buffer.len() as u64)
    }
    #[cfg(test)]
    fn used_reference(&self) -> u64 {
        self.end_offset - HEADER_BYTES + self.buffer.len() as u64
    }
    pub fn reserved(&self) -> u64 {
        self.reserved
    }
    /// Checks that `need` more bytes plus `reserve` future bytes fit, then
    /// holds `reserve` until `release`.
    pub fn reserve(&mut self, need: u64, reserve: u64) -> Result<(), DbError> {
        const RESERVE_OK: u64 = 0;
        const RESERVE_OVERFLOW: u64 = 1;
        match crate::port::binding::wal_check_reserve(
            self.used(),
            self.reserved,
            need,
            reserve,
            self.max_bytes,
        ) {
            RESERVE_OK => {
                self.reserved += reserve;
                Ok(())
            }
            RESERVE_OVERFLOW => Err(DbError::new(DbErrorKind::Overflow, "log size")),
            _ => Err(DbError::new(
                DbErrorKind::LogFull,
                "write-ahead log limit reached; commit or abort and checkpoint",
            )),
        }
    }

    #[cfg(test)]
    fn reserve_reference(&mut self, need: u64, reserve: u64) -> Result<(), DbError> {
        let total = self
            .used()
            .checked_add(self.reserved)
            .and_then(|x| x.checked_add(need))
            .and_then(|x| x.checked_add(reserve))
            .ok_or_else(|| DbError::new(DbErrorKind::Overflow, "log size"))?;
        if total > self.max_bytes {
            return Err(DbError::new(
                DbErrorKind::LogFull,
                "write-ahead log limit reached; commit or abort and checkpoint",
            ));
        }
        self.reserved += reserve;
        Ok(())
    }
    pub fn release(&mut self, bytes: u64) {
        self.reserved = crate::port::binding::wal_release(self.reserved, bytes);
    }
    #[cfg(test)]
    fn release_reference(&mut self, bytes: u64) {
        self.reserved = self.reserved.saturating_sub(bytes);
    }
    /// Buffers one record and returns its LSN. Space is checked by callers.
    pub fn append(&mut self, record: &LogRecord) -> Result<u64, DbError> {
        const APPEND_OK: u64 = 0;
        const APPEND_LIMIT: u64 = 1;
        let payload = record.encode();
        let lsn = self.next_lsn;
        let mut header = [0u8; FRAME_HEADER];
        match crate::port::binding::wal_prepare_append(
            self.seq,
            lsn,
            &payload,
            &CRC_TABLES,
            &mut header,
        ) {
            APPEND_OK => {
                self.buffer.extend_from_slice(&header);
                self.buffer.extend_from_slice(&payload);
                self.next_lsn = lsn + 1;
                Ok(lsn)
            }
            APPEND_LIMIT => Err(DbError::new(DbErrorKind::Limit, "log record too large")),
            _ => Err(DbError::new(DbErrorKind::Overflow, "LSN exhausted")),
        }
    }

    #[cfg(test)]
    fn append_reference(&mut self, record: &LogRecord) -> Result<u64, DbError> {
        let payload = record.encode();
        if payload.len() > MAX_PAYLOAD {
            return Err(DbError::new(DbErrorKind::Limit, "log record too large"));
        }
        let lsn = self.next_lsn;
        let next = lsn
            .checked_add(1)
            .ok_or_else(|| DbError::new(DbErrorKind::Overflow, "LSN exhausted"))?;
        let mut header = [0u8; FRAME_HEADER];
        crate::port::binding::wal_frame_header(self.seq, lsn, &payload, &CRC_TABLES, &mut header);
        self.buffer.extend_from_slice(&header);
        self.buffer.extend_from_slice(&payload);
        self.next_lsn = next;
        Ok(lsn)
    }
    /// Writes and syncs everything buffered.
    pub fn flush(&mut self, dev: &mut impl Device) -> Result<(), DbError> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        dev.write_at(FileId::Wal, self.end_offset, &self.buffer)?;
        dev.sync(FileId::Wal)?;
        self.end_offset += self.buffer.len() as u64;
        self.buffer.clear();
        self.durable_lsn = self.next_lsn - 1;
        Ok(())
    }
    /// The WAL rule: a page with `page_lsn` may be written only after this.
    pub fn flush_to(&mut self, dev: &mut impl Device, lsn: u64) -> Result<(), DbError> {
        if lsn > self.durable_lsn {
            self.flush(dev)?;
        }
        Ok(())
    }
    /// Starts a new empty generation at `next_lsn`. Callers must have made
    /// every page durable first. Crash-safe: until the new header is durable
    /// the old one wins; afterwards old frames fail the generation check.
    pub fn truncate(&mut self, dev: &mut impl Device) -> Result<(), DbError> {
        self.flush(dev)?;
        let seq = self
            .seq
            .checked_add(1)
            .ok_or_else(|| DbError::new(DbErrorKind::Overflow, "log generation"))?;
        // Generation 1 lives in slot 0, 2 in slot 1, 3 in slot 0, ...
        let slot = ((seq + 1) % HEADER_SLOTS) * HEADER_SLOT as u64;
        dev.write_at(FileId::Wal, slot, &encode_header(seq, self.next_lsn))?;
        dev.sync(FileId::Wal)?;
        dev.set_len(FileId::Wal, HEADER_BYTES)?;
        dev.sync(FileId::Wal)?;
        self.seq = seq;
        self.base_lsn = self.next_lsn;
        self.end_offset = HEADER_BYTES;
        self.durable_lsn = self.next_lsn - 1;
        Ok(())
    }
}

const BENCH_PAGE_BYTES: usize = 200;
/// FNV-1a 64-bit offset basis and prime, for the bench digests.
pub(crate) const BENCH_HASH_SEED: u64 = 0xcbf2_9ce4_8422_2325;
pub(crate) const BENCH_HASH_PRIME: u64 = 0x100_0000_01b3;
/// A log limit the bench logs never reach.
const BENCH_MAX_LOG_BYTES: u64 = u64::MAX / 4;

/// A log of `frames` insert records on a simulated device: the bytes of the
/// log file. Hook of the `wal_abba` example.
#[doc(hidden)]
pub fn bench_wal_image(frames: u64) -> Vec<u8> {
    let mut dev = crate::device::SimDevice::new();
    let mut wal = Wal::create(&mut dev, BENCH_MAX_LOG_BYTES).expect("create");
    for page in 0..frames {
        let record = LogRecord::Insert {
            txn: 1,
            prev: 0,
            page,
            slot: 1,
            after: vec![page as u8; BENCH_PAGE_BYTES],
        };
        wal.append(&record).expect("append");
    }
    wal.flush(&mut dev).expect("flush");
    let len = dev.len(FileId::Wal).expect("len");
    let mut file = vec![0u8; len as usize];
    dev.read_at(FileId::Wal, 0, &mut file).expect("read");
    file
}

/// Scan a log from [`bench_wal_image`]; a digest of its records.
#[doc(hidden)]
pub fn bench_wal_scan(image: &[u8]) -> u64 {
    let mut dev = crate::device::SimDevice::new();
    dev.write_at(FileId::Wal, 0, image).expect("write");
    let scan = scan(&mut dev, BENCH_MAX_LOG_BYTES)
        .expect("scan")
        .expect("header");
    let mut h = BENCH_HASH_SEED;
    for (lsn, record) in &scan.records {
        h = (h ^ lsn ^ record.page().unwrap_or(0)).wrapping_mul(BENCH_HASH_PRIME);
    }
    h ^ scan.valid_end
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frame walk as the Rust build ran it before it moved to Vesper.
    fn scan_frames_reference(file: &[u8], seq: u64, base_lsn: u64) -> Result<Frames, DbError> {
        let mut at = HEADER_BYTES as usize;
        let mut expected = base_lsn;
        let mut records = Vec::new();
        let mut tail = None;
        while at < file.len() {
            let Some(h) = file.get(at..at + FRAME_HEADER) else {
                tail = Some(TailDefect::TornHeader);
                break;
            };
            let len = u32::from_le_bytes(h[..4].try_into().expect("4"));
            let lsn = u64::from_le_bytes(h[4..12].try_into().expect("8"));
            let crc = u32::from_le_bytes(h[12..16].try_into().expect("4"));
            if len as usize > MAX_PAYLOAD {
                tail = Some(TailDefect::Oversize);
                break;
            }
            let start = at + FRAME_HEADER;
            let Some(payload) = file.get(start..start + len as usize) else {
                tail = Some(TailDefect::TornPayload);
                break;
            };
            if frame_crc(seq, len, lsn, payload) != crc {
                tail = Some(TailDefect::BadChecksum);
                break;
            }
            if lsn != expected {
                tail = Some(TailDefect::OutOfSequence);
                break;
            }
            records.push((lsn, LogRecord::decode(payload)?));
            expected = expected
                .checked_add(1)
                .ok_or_else(|| DbError::new(DbErrorKind::Overflow, "LSN exhausted"))?;
            at = start + len as usize;
        }
        Ok((records, at, tail))
    }

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    const CASES: u64 = 3000;
    const MAX_RECORDS: u64 = 8;
    const MAX_IMAGE: u64 = 300;
    const SEQ: u64 = 3;

    fn record(rng: &mut Rng) -> LogRecord {
        let image = |rng: &mut Rng| {
            let len = rng.below(MAX_IMAGE) as usize;
            (0..len).map(|_| rng.next() as u8).collect::<Vec<u8>>()
        };
        let (txn, prev, page, slot) = (rng.next(), rng.next(), rng.next(), rng.next() as u16);
        match rng.below(5) {
            0 => LogRecord::Insert {
                txn,
                prev,
                page,
                slot,
                after: image(rng),
            },
            1 => LogRecord::Update {
                txn,
                prev,
                page,
                slot,
                before: image(rng),
                after: image(rng),
            },
            2 => LogRecord::Compensation {
                txn,
                prev,
                page,
                slot,
                image: image(rng),
                undo_next: rng.next(),
            },
            3 => LogRecord::Commit { txn, prev },
            _ => LogRecord::End { txn, prev },
        }
    }

    fn frame(file: &mut Vec<u8>, lsn: u64, payload: &[u8]) {
        let len = payload.len() as u32;
        file.extend_from_slice(&len.to_le_bytes());
        file.extend_from_slice(&lsn.to_le_bytes());
        file.extend_from_slice(&frame_crc(SEQ, len, lsn, payload).to_le_bytes());
        file.extend_from_slice(payload);
    }

    #[test]
    fn vesper_frame_walk_matches_the_rust_walk() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for case in 0..CASES {
            let base = if case % 7 == 0 {
                u64::MAX - rng.below(3)
            } else {
                1 + rng.below(1000)
            };
            let mut file = vec![0u8; HEADER_BYTES as usize];
            let mut lsn = base;
            for _ in 0..rng.below(MAX_RECORDS) {
                let payload = record(&mut rng).encode();
                // Some frames carry the wrong LSN, an oversize length or a
                // payload that is not a record.
                match rng.below(12) {
                    0 => frame(&mut file, lsn.wrapping_add(1), &payload),
                    1 => frame(&mut file, lsn, &vec![0xff; MAX_PAYLOAD + 1]),
                    2 => frame(&mut file, lsn, &[0xee, 1, 2]),
                    _ => frame(&mut file, lsn, &payload),
                }
                lsn = lsn.wrapping_add(1);
            }
            match rng.below(6) {
                0 if !file.is_empty() => {
                    let cut =
                        HEADER_BYTES as usize + rng.below(file.len() as u64) as usize % file.len();
                    file.truncate(cut.min(file.len()));
                }
                1 if file.len() > HEADER_BYTES as usize => {
                    let at = rng.below(file.len() as u64) as usize;
                    file[at] ^= 1 << rng.below(8);
                }
                _ => {}
            }
            let want = scan_frames_reference(&file, SEQ, base);
            let got = scan_frames(&file, SEQ, base);
            match (want, got) {
                (Ok(w), Ok(g)) => assert_eq!(format!("{w:?}"), format!("{g:?}"), "case {case}"),
                (Err(w), Err(g)) => assert_eq!(w, g, "case {case}"),
                (w, g) => panic!("case {case}: {w:?} vs {g:?}"),
            }
        }
    }

    fn encode_header_reference(seq: u64, base_lsn: u64) -> [u8; HEADER_SLOT] {
        let mut h = [0u8; HEADER_SLOT];
        h[HDR_MAGIC].copy_from_slice(MAGIC);
        h[HDR_SEQ].copy_from_slice(&seq.to_le_bytes());
        h[HDR_BASE_LSN].copy_from_slice(&base_lsn.to_le_bytes());
        let crc = crc32c(&h[..HDR_CRC.start]);
        h[HDR_CRC].copy_from_slice(&crc.to_le_bytes());
        h
    }

    fn decode_header_reference(h: &[u8]) -> Option<(u64, u64)> {
        if h.len() != HEADER_SLOT
            || &h[HDR_MAGIC] != MAGIC
            || u32::from_le_bytes(h[28..32].try_into().ok()?) != 0
        {
            return None;
        }
        if crc32c(&h[..HDR_CRC.start]) != u32::from_le_bytes(h[HDR_CRC].try_into().ok()?) {
            return None;
        }
        let seq = u64::from_le_bytes(h[HDR_SEQ].try_into().ok()?);
        let base = u64::from_le_bytes(h[HDR_BASE_LSN].try_into().ok()?);
        if seq == 0 || base == 0 {
            return None;
        }
        Some((seq, base))
    }

    #[test]
    fn vesper_wal_header_codec_matches_reference() {
        let mut rng = Rng(0x7a10_c0de_cafe_beef);
        for case in 0..CASES {
            let seq = rng.next();
            let base = rng.next();
            let got = encode_header(seq, base);
            let want = encode_header_reference(seq, base);
            assert_eq!(got, want, "encode case {case}");
            assert_eq!(
                decode_header(&got),
                decode_header_reference(&got),
                "decode valid case {case}"
            );

            let mut bad = got;
            let bit = rng.below((HEADER_SLOT * 8) as u64) as usize;
            bad[bit / 8] ^= 1 << (bit % 8);
            assert_eq!(
                decode_header(&bad),
                decode_header_reference(&bad),
                "decode mutated case {case}"
            );
        }
        assert_eq!(decode_header(&[]), None);
        assert_eq!(decode_header(&[0u8; 31]), None);
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_wal_header_codec() {
        const ITERS: usize = 5000;
        const EPOCHS: usize = 15;
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let h = std::hint::black_box(encode_header(
                std::hint::black_box(42),
                std::hint::black_box(100),
            ));
            std::hint::black_box(decode_header(std::hint::black_box(&h)));
        };
        let rust = || {
            let h = std::hint::black_box(encode_header_reference(
                std::hint::black_box(42),
                std::hint::black_box(100),
            ));
            std::hint::black_box(decode_header_reference(std::hint::black_box(&h)));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "wal::header_codec port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_reserve_matches_reference() {
        for (max_bytes, cases) in [
            (
                1000u64,
                &[
                    (0u64, 0u64),
                    (100, 200),
                    (500, 200),
                    (1, 0),
                    (u64::MAX, 0),
                    (0, u64::MAX),
                ][..],
            ),
            (
                u64::MAX,
                &[(100, 200), (u64::MAX - 200, 1), (0, u64::MAX)][..],
            ),
        ] {
            let mut a = Wal::at(1, 1, 1, HEADER_BYTES, max_bytes);
            let mut b = Wal::at(1, 1, 1, HEADER_BYTES, max_bytes);
            for &(need, res) in cases {
                assert_eq!(
                    a.reserve(need, res).map_err(|e| e.kind),
                    b.reserve_reference(need, res).map_err(|e| e.kind)
                );
                assert_eq!(a.reserved(), b.reserved());
            }
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_reserve() {
        const ITERS: usize = 5000;
        const EPOCHS: usize = 15;
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let mut w = Wal::at(1, 1, 1, HEADER_BYTES, 1_000_000);
            let _ = std::hint::black_box(
                w.reserve(std::hint::black_box(64), std::hint::black_box(128)),
            );
        };
        let rust = || {
            let mut w = Wal::at(1, 1, 1, HEADER_BYTES, 1_000_000);
            let _ = std::hint::black_box(
                w.reserve_reference(std::hint::black_box(64), std::hint::black_box(128)),
            );
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "wal::reserve port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_append_matches_reference() {
        let mut a = Wal::at(3, 1, 1, HEADER_BYTES, 1_000_000);
        let mut b = Wal::at(3, 1, 1, HEADER_BYTES, 1_000_000);
        for rec in [
            LogRecord::Commit { txn: 1, prev: 0 },
            LogRecord::Insert {
                txn: 1,
                prev: 1,
                page: 7,
                slot: 0,
                after: vec![1; 32],
            },
            LogRecord::Update {
                txn: 2,
                prev: 0,
                page: 8,
                slot: 1,
                before: vec![0; MAX_PAYLOAD],
                after: vec![1; 16],
            },
        ] {
            assert_eq!(
                a.append(&rec).map_err(|e| e.kind),
                b.append_reference(&rec).map_err(|e| e.kind)
            );
            assert_eq!(a.buffer, b.buffer);
            assert_eq!(a.next_lsn(), b.next_lsn());
        }
        let mut ao = Wal::at(1, 1, u64::MAX, HEADER_BYTES, 1_000_000);
        let mut bo = Wal::at(1, 1, u64::MAX, HEADER_BYTES, 1_000_000);
        let rec = LogRecord::Commit { txn: 9, prev: 0 };
        assert_eq!(
            ao.append(&rec).map_err(|e| e.kind),
            bo.append_reference(&rec).map_err(|e| e.kind)
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_append() {
        const ITERS: usize = 2000;
        const EPOCHS: usize = 15;
        let rec = LogRecord::Insert {
            txn: 1,
            prev: 0,
            page: 7,
            slot: 0,
            after: vec![1; 64],
        };
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let mut w = Wal::at(1, 1, 1, HEADER_BYTES, 1_000_000);
            let _ = std::hint::black_box(w.append(std::hint::black_box(&rec)));
        };
        let rust = || {
            let mut w = Wal::at(1, 1, 1, HEADER_BYTES, 1_000_000);
            let _ = std::hint::black_box(w.append_reference(std::hint::black_box(&rec)));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "wal::append port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_wal_used_and_release_match_reference() {
        let mut w1 = Wal::at(1, 1, 1, HEADER_BYTES + 256, 1_000_000);
        w1.buffer.extend_from_slice(&[0u8; 48]);
        assert_eq!(w1.used(), w1.used_reference());
        w1.reserve(0, 500).unwrap();
        let mut w2 = Wal::at(1, 1, 1, HEADER_BYTES + 256, 1_000_000);
        w2.reserved = 500;
        for &d in &[0u64, 100, 400, 1000] {
            w1.release(d);
            w2.release_reference(d);
            assert_eq!(w1.reserved(), w2.reserved());
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_wal_used() {
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 11;
        let mut w = Wal::at(1, 1, 1, HEADER_BYTES + 256, 1_000_000);
        w.buffer.extend_from_slice(&[0u8; 48]);
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(std::hint::black_box(&w).used());
        };
        let rust = || {
            let _ = std::hint::black_box(std::hint::black_box(&w).used_reference());
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "wal::used port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_wal_release() {
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 11;
        let mut w_port = Wal::at(1, 1, 1, HEADER_BYTES, 1_000_000);
        let mut w_rust = Wal::at(1, 1, 1, HEADER_BYTES, 1_000_000);
        let time = |f: &mut dyn FnMut()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let a1 = time(&mut || {
                w_port.reserved = 500;
                std::hint::black_box(&mut w_port).release(200);
            });
            let b1 = time(&mut || {
                w_rust.reserved = 500;
                std::hint::black_box(&mut w_rust).release_reference(200);
            });
            let b2 = time(&mut || {
                w_rust.reserved = 500;
                std::hint::black_box(&mut w_rust).release_reference(200);
            });
            let a2 = time(&mut || {
                w_port.reserved = 500;
                std::hint::black_box(&mut w_port).release(200);
            });
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "wal::release port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_wal_resume_matches_reference() {
        let scan = Scan {
            seq: 3,
            base_lsn: 10,
            valid_end: HEADER_BYTES + 128,
            file_len: 1024,
            tail: None,
            records: vec![
                (10, LogRecord::Commit { txn: 1, prev: 0 }),
                (11, LogRecord::End { txn: 1, prev: 10 }),
            ],
        };
        let a = Wal::resume(&scan, 1024);
        let b = Wal::resume_reference(&scan, 1024);
        assert_eq!(a.next_lsn(), b.next_lsn());
        assert_eq!(a.durable_lsn(), b.durable_lsn());
        assert_eq!(a.base_lsn(), b.base_lsn());
        assert_eq!(a.used(), b.used());
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_wal_resume() {
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 11;
        let scan = Scan {
            seq: 3,
            base_lsn: 10,
            valid_end: HEADER_BYTES + 128,
            file_len: 1024,
            tail: None,
            records: vec![(10, LogRecord::Commit { txn: 1, prev: 0 })],
        };
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(Wal::resume(std::hint::black_box(&scan), 1024));
        };
        let rust = || {
            let _ = std::hint::black_box(Wal::resume_reference(std::hint::black_box(&scan), 1024));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "wal::resume port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    #[test]
    fn vesper_log_record_txn_and_page_match_reference() {
        for r in [
            LogRecord::PageImage {
                page: 5,
                bytes: vec![1, 2],
            },
            LogRecord::Insert {
                txn: 10,
                prev: 0,
                page: 6,
                slot: 1,
                after: vec![3],
            },
            LogRecord::Update {
                txn: 11,
                prev: 1,
                page: 7,
                slot: 2,
                before: vec![4],
                after: vec![5],
            },
            LogRecord::Compensation {
                txn: 12,
                prev: 2,
                page: 8,
                slot: 3,
                image: vec![6],
                undo_next: 0,
            },
            LogRecord::Commit { txn: 13, prev: 3 },
            LogRecord::End { txn: 14, prev: 4 },
        ] {
            assert_eq!(r.txn(), r.txn_reference());
            assert_eq!(r.page(), r.page_reference());
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_log_record_accessors() {
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 11;
        let r = LogRecord::Insert {
            txn: 10,
            prev: 0,
            page: 6,
            slot: 1,
            after: vec![3],
        };
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box((
                std::hint::black_box(&r).txn(),
                std::hint::black_box(&r).page(),
            ));
        };
        let rust = || {
            let _ = std::hint::black_box((
                std::hint::black_box(&r).txn_reference(),
                std::hint::black_box(&r).page_reference(),
            ));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "wal::record_accessors port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}
