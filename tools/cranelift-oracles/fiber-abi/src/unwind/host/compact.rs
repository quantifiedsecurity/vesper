//! Darwin arm64 regular and compressed second-level compact-unwind pages.
//! DWARF-mode entries fall through to the host's __eh_frame.
use super::*;

const VERSION: u32 = 1;
const COMMON_OFFSET: usize = 4;
const COMMON_COUNT: usize = 8;
const INDEX_OFFSET: usize = 20;
const INDEX_COUNT: usize = 24;
const INDEX_STRIDE: usize = 12;
const PAGE_OFFSET: usize = 4;
const REGULAR: u32 = 2;
const COMPRESSED: u32 = 3;
const ENTRIES_OFFSET: usize = 4;
const ENTRY_COUNT: usize = 6;
const ENCODINGS_OFFSET: usize = 8;
const ENCODING_COUNT: usize = 10;
const COMPRESSED_OFFSET_BITS: u32 = 24;
const OFFSET_MASK: u32 = (1 << COMPRESSED_OFFSET_BITS) - 1;
const MODE_MASK: u32 = 0x0f00_0000;
const FRAME: u32 = 0x0400_0000;
const DWARF: u32 = 0x0300_0000;
const PAIR: usize = 2;
const INTEGER_PAIRS: usize = 5;
const VECTOR_PAIR_BIT: usize = 8;
const FRAME_RECORD: u64 = PAIR as u64 * WORD_BYTES as u64;

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(at..at + size_of::<u32>())?.try_into().ok()?,
    ))
}
fn short(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(bytes.get(at..at + size_of::<u16>())?.try_into().ok()?) as usize)
}

fn encoding(bytes: &[u8], pc: u32) -> Option<u32> {
    if word(bytes, 0)? != VERSION {
        return None;
    }
    let index = word(bytes, INDEX_OFFSET)? as usize;
    let count = word(bytes, INDEX_COUNT)? as usize;
    let entries = bytes.get(index..index + count * INDEX_STRIDE)?;
    // The final first-level entry is a sentinel.
    let mut pages = entries.as_chunks::<INDEX_STRIDE>().0.iter();
    let mut page = pages.next()?;
    let start = loop {
        let next = pages.next()?;
        let start = word(page, 0)?;
        if pc >= start && pc < word(next, 0)? {
            break start;
        }
        page = next;
    };
    let page = bytes.get(word(page, PAGE_OFFSET)? as usize..)?;
    let entries = page.get(short(page, ENTRIES_OFFSET)?..)?;
    let count = short(page, ENTRY_COUNT)?;
    const WORD: usize = size_of::<u32>();
    const REGULAR_ENTRY: usize = 2 * WORD;
    match word(page, 0)? {
        REGULAR => {
            let entry = entries
                .get(..count * REGULAR_ENTRY)?
                .as_chunks::<REGULAR_ENTRY>()
                .0
                .iter()
                .rfind(|&e| word(e, 0).is_some_and(|v| v <= pc))?;
            word(entry, WORD)
        }
        COMPRESSED => {
            let entry = entries
                .get(..count * WORD)?
                .as_chunks::<WORD>()
                .0
                .iter()
                .rfind(|&e| word(e, 0).is_some_and(|v| v & OFFSET_MASK <= pc - start))?;
            let code = (word(entry, 0)? >> COMPRESSED_OFFSET_BITS) as usize;
            let common = word(bytes, COMMON_COUNT)? as usize;
            if code < common {
                word(bytes, word(bytes, COMMON_OFFSET)? as usize + code * WORD)
            } else if code - common < short(page, ENCODING_COUNT)? {
                word(
                    page,
                    short(page, ENCODINGS_OFFSET)? + (code - common) * WORD,
                )
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(super) fn step(bytes: &[u8], pc: u64, c: &Cursor<'_>) -> Result<Option<Caller>, UnwindError> {
    let Some(code) = u32::try_from(pc).ok().and_then(|pc| encoding(bytes, pc)) else {
        return Ok(None);
    };
    match code & MODE_MASK {
        DWARF | 0 => return Ok(None),
        FRAME => (),
        // A frameless leaf has no saved LR for a suspended call.
        _ => return Err(c.unsupported("frameless arm64 compact unwind")),
    }
    let fp = c.scalar(gimli::AArch64::X29)?;
    let cfa = fp
        .checked_add(FRAME_RECORD)
        .ok_or_else(|| c.unsupported("frame record overflow"))?;
    c.check_cfa(cfa)?;
    let mut regs = c.regs.clone();
    regs.insert(gimli::AArch64::X29.0, c.read(fp, WORD_BYTES)?);
    let pc = c.read(fp + WORD_BYTES as u64, WORD_BYTES)? as u64;
    let mut slot = fp;
    for (bit, pair) in AARCH64.callee_saved[..INTEGER_PAIRS * PAIR]
        .as_chunks::<PAIR>()
        .0
        .iter()
        .enumerate()
        .chain(
            ARM_VECTOR
                .as_chunks::<PAIR>()
                .0
                .iter()
                .enumerate()
                .map(|(bit, pair)| (bit + VECTOR_PAIR_BIT, pair)),
        )
    {
        if code & (1 << bit) == 0 {
            continue;
        }
        for &(reg, _) in pair {
            slot = slot
                .checked_sub(WORD_BYTES as u64)
                .ok_or_else(|| c.unsupported("compact slot underflow"))?;
            regs.insert(reg, c.read(slot, WORD_BYTES)?);
        }
    }
    Ok(Some(Caller { pc, cfa, regs }))
}
