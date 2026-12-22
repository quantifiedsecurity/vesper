//! Windows x64 RUNTIME_FUNCTION records and their UNWIND_INFO programs.
//! Interpret them over the snapshot: RtlVirtualUnwind would dereference
//! the original RSP, which can no longer be used.
use super::*;
use crate::image::XMM_BYTES;
const FUNCTION_BYTES: usize = 3 * size_of::<u32>();
const END_RVA: usize = size_of::<u32>();
const UNWIND_RVA: usize = 2 * size_of::<u32>();
const HEADER: usize = 4;
const CODE_BYTES: usize = 2;
const CODE_ALIGNMENT: usize = 2;
const CODE_COUNT: usize = 2;
const FRAME_INFO: usize = 3;
const NIBBLE_BITS: u8 = 4;
const NIBBLE: u8 = 0xf;
const VERSION_MASK: u8 = 7;
const VERSION_ORIGINAL: u8 = 1;
const VERSION_EPILOGS: u8 = 2;
const CHAIN_INFO: u8 = 0x20;
const MAX_CHAIN: usize = 32;
const FRAME_SCALE: u64 = 16;
const PUSH_NONVOL: u8 = 0;
const ALLOC_LARGE: u8 = 1;
const ALLOC_SMALL: u8 = 2;
const SET_FPREG: u8 = 3;
const SAVE_NONVOL: u8 = 4;
const SAVE_NONVOL_FAR: u8 = 5;
const EPILOG: u8 = 6;
const SAVE_XMM128: u8 = 8;
const SAVE_XMM128_FAR: u8 = 9;
const PUSH_MACHFRAME: u8 = 10;
const WITH_ERROR_CODE: u8 = 1;
// RIP, CS and EFLAGS precede the interrupted stack pointer.
const MACHINE_RSP_OFFSET: u64 = 3 * WORD_BYTES as u64;

pub(super) struct Tables {
    base: u64,
    functions: Section,
    data: Section,
}

fn rva(bytes: &[u8], at: usize) -> u64 {
    // Only called on complete RUNTIME_FUNCTION records.
    u32::from_le_bytes(bytes[at..at + size_of::<u32>()].try_into().unwrap()).into()
}

impl Tables {
    pub(super) fn new(base: u64, functions: Section, data: Section) -> Self {
        Self {
            base,
            functions,
            data,
        }
    }
    pub(super) fn step(&self, c: &Cursor<'_>, address: u64) -> Result<Option<Caller>, UnwindError> {
        let bad = || c.unsupported("invalid Windows unwind info");
        let pc = address.checked_sub(self.base).ok_or_else(bad)?;
        let Some(record) = self
            .functions
            .bytes
            .as_chunks::<FUNCTION_BYTES>()
            .0
            .iter()
            .find(|&f| rva(f, 0) <= pc && pc < rva(f, END_RVA))
        else {
            return Ok(None);
        };
        let mut record = record.as_slice();
        let mut sp = c.sp;
        let mut regs = c.regs.clone();
        let add = |a: u64, b: u64| a.checked_add(b).ok_or_else(bad);
        for _ in 0..MAX_CHAIN {
            let addr = add(self.base, rva(record, UNWIND_RVA))?;
            let off = addr.checked_sub(self.data.address).ok_or_else(bad)? as usize;
            let bytes = self.data.bytes.get(off..).ok_or_else(bad)?;
            let header = bytes.get(..HEADER).ok_or_else(bad)?;
            let version = header[0] & VERSION_MASK;
            if !matches!(version, VERSION_ORIGINAL | VERSION_EPILOGS) {
                return Err(bad());
            }
            let count = usize::from(header[CODE_COUNT]);
            let codes = bytes
                .get(HEADER..HEADER + count * CODE_BYTES)
                .ok_or_else(bad)?;
            let mut words = codes.as_chunks::<CODE_BYTES>().0.iter();
            while let Some(code) = words.next() {
                let op = code[1] & NIBBLE;
                let info = code[1] >> NIBBLE_BITS;
                let mut operand = || -> Result<u64, UnwindError> {
                    Ok(u16::from_le_bytes(*words.next().ok_or_else(bad)?).into())
                };
                let offset = match op {
                    ALLOC_LARGE if info == 0 => operand()? * WORD_BYTES as u64,
                    ALLOC_LARGE if info == 1 => operand()? | (operand()? << u16::BITS),
                    SAVE_NONVOL => operand()? * WORD_BYTES as u64,
                    SAVE_XMM128 => operand()? * XMM_BYTES as u64,
                    SAVE_NONVOL_FAR | SAVE_XMM128_FAR => operand()? | (operand()? << u16::BITS),
                    ALLOC_SMALL => (u64::from(info) + 1) * WORD_BYTES as u64,
                    // The walk uses suspended call sites (return PC - 1).
                    // V2 epilog descriptors have no prolog action to undo.
                    EPILOG if version == VERSION_EPILOGS => continue,
                    PUSH_MACHFRAME if info <= WITH_ERROR_CODE => {
                        u64::from(info) * WORD_BYTES as u64
                    }
                    PUSH_NONVOL | SET_FPREG => 0,
                    _ => return Err(c.unsupported(format!("Windows unwind opcode {op}"))),
                };
                if pc - rva(record, 0) < u64::from(code[0]) {
                    continue;
                }
                let register = |n: u8| -> Result<u16, UnwindError> {
                    // The Windows encoding follows the x86 hardware numbering.
                    const NONVOLATILE: [(u8, Register); 8] = [
                        (3, gimli::X86_64::RBX),
                        (5, gimli::X86_64::RBP),
                        (6, gimli::X86_64::RSI),
                        (7, gimli::X86_64::RDI),
                        (12, gimli::X86_64::R12),
                        (13, gimli::X86_64::R13),
                        (14, gimli::X86_64::R14),
                        (15, gimli::X86_64::R15),
                    ];
                    NONVOLATILE
                        .iter()
                        .find(|(id, _)| *id == n)
                        .map(|(_, r)| r.0)
                        .ok_or_else(bad)
                };
                match op {
                    PUSH_MACHFRAME => {
                        let rip = add(sp, offset)?;
                        let pc = c.read(rip, WORD_BYTES)? as u64;
                        let cfa = c.read(add(rip, MACHINE_RSP_OFFSET)?, WORD_BYTES)? as u64;
                        c.check_cfa(cfa)?;
                        return Ok(Some(Caller { pc, cfa, regs }));
                    }
                    ALLOC_LARGE | ALLOC_SMALL => sp = add(sp, offset)?,
                    SET_FPREG => {
                        let fp = header[FRAME_INFO];
                        let value = regs.get(&register(fp & NIBBLE)?).ok_or_else(bad)?;
                        sp = (*value as u64)
                            .checked_sub(u64::from(fp >> NIBBLE_BITS) * FRAME_SCALE)
                            .ok_or_else(bad)?;
                    }
                    PUSH_NONVOL | SAVE_NONVOL | SAVE_NONVOL_FAR => {
                        regs.insert(register(info)?, c.read(add(sp, offset)?, WORD_BYTES)?);
                        if op == PUSH_NONVOL {
                            sp = add(sp, WORD_BYTES as u64)?;
                        }
                    }
                    SAVE_XMM128 | SAVE_XMM128_FAR => {
                        let id = gimli::X86_64::XMM0.0 + u16::from(info);
                        regs.insert(id, c.read(add(sp, offset)?, XMM_BYTES)?);
                    }
                    _ => return Err(bad()),
                }
            }
            if header[0] & CHAIN_INFO == 0 {
                let pc = c.read(sp, WORD_BYTES)? as u64;
                let cfa = add(sp, WORD_BYTES as u64)?;
                return Ok(Some(Caller { pc, cfa, regs }));
            }
            let next = HEADER + count.next_multiple_of(CODE_ALIGNMENT) * CODE_BYTES;
            record = bytes.get(next..next + FUNCTION_BYTES).ok_or_else(bad)?;
            if rva(record, 0) > pc {
                return Err(bad());
            }
        }
        Err(bad())
    }
}
