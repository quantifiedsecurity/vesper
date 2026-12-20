//! PVH direct boot (§37.1.1): load an x86_64 ELF kernel that carries the Xen
//! `XEN_ELFNOTE_PHYS32_ENTRY` note and build the `hvm_start_info` handoff.
//!
//! The loader follows the PVH boot ABI (Xen `docs/misc/pvh.pandoc` and
//! `xen/include/public/arch-x86/hvm/start_info.h`, the protocol Linux, Firecracker
//! and Cloud Hypervisor use): the vCPU starts in 32-bit protected mode with
//! paging off, `CR0.PE` set, `CR4 = 0`, `EFER = 0`, flat 4 GiB code and data
//! segments, a 32-bit TSS, `EFLAGS.IF` clear and `EBX` holding the guest
//! physical address of `hvm_start_info` (magic `0x336ec578`, version 1). The
//! memory map is a table of `hvm_memmap_table_entry` records; there is no ACPI
//! RSDP (`rsdp_paddr = 0`) and no modules.
//!
//! Untrusted ELF bytes are bounds-checked throughout; malformed headers,
//! overlapping or out-of-RAM segments, segments over the boot structures,
//! missing, duplicate or out-of-range entry notes and an entry point outside
//! every executable segment are typed [`PvhError`]s. The result is a
//! [`BootCpuState`] the KVM backend installs; validated here without KVM.
#![forbid(unsafe_code)]

use crate::guest_mem::{GuestMemory, MemError};

pub const XEN_ELFNOTE_PHYS32_ENTRY: u32 = 18;
pub const HVM_START_MAGIC: u32 = 0x336e_c578;
pub const HVM_START_INFO_VERSION: u32 = 1;
pub const HVM_START_INFO_BYTES: usize = 56;
pub const HVM_MEMMAP_ENTRY_BYTES: usize = 24;
pub const HVM_MEMMAP_TYPE_RAM: u32 = 1;
/// Boot GDT (null, code, data, TSS descriptors), as Firecracker places it.
pub const BOOT_GDT_GPA: u64 = 0x500;
pub const BOOT_GDT_ENTRIES: usize = 4;
pub const START_INFO_GPA: u64 = 0x6000;
pub const MEMMAP_GPA: u64 = 0x7000;
pub const MAX_MEMMAP_ENTRIES: usize = 128;
pub const CMDLINE_GPA: u64 = 0x2_0000;
pub const CMDLINE_MAX_BYTES: usize = 4096;
pub const CODE_SELECTOR: u16 = 0x08;
pub const DATA_SELECTOR: u16 = 0x10;
pub const TSS_SELECTOR: u16 = 0x18;
const ELF_HEADER_BYTES: usize = 64;
const PHDR_BYTES: usize = 56;
const MAX_PHDRS: usize = 64;
const PT_LOAD: u32 = 1;
const PT_NOTE: u32 = 4;
const PF_X: u32 = 1;
const PF_R: u32 = 4;
const EM_X86_64: u16 = 62;
const ET_EXEC: u16 = 2;
/// Bytes of one GDT descriptor.
const GDT_ENTRY_BYTES: usize = 8;
/// `hvm_start_info` and the memory map share the pages from
/// [`START_INFO_GPA`] up to [`MEMMAP_GPA`]'s page end.
const START_INFO_AREA_BYTES: u64 = 0x2000;
/// Guest-physical ranges the loader writes itself.
const BOOT_AREAS: [(u64, u64); 3] = [
    (BOOT_GDT_GPA, (BOOT_GDT_ENTRIES * GDT_ENTRY_BYTES) as u64),
    (START_INFO_GPA, START_INFO_AREA_BYTES),
    (CMDLINE_GPA, CMDLINE_MAX_BYTES as u64),
];
/// The ELF notes' owner name for Xen notes (`namesz` counts the NUL).
const XEN_NOTE_NAME: &[u8; 4] = b"Xen\0";
/// A PVH entry note's descriptor: a 32-bit or a 64-bit address.
const ENTRY_NOTE_U32_BYTES: usize = size_of::<u32>();
const ENTRY_NOTE_U64_BYTES: usize = size_of::<u64>();

/// The ELF64 file header (`Elf64_Ehdr`): identification bytes and field
/// offsets.
mod ehdr {
    pub const MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
    pub const CLASS: usize = 4;
    pub const DATA: usize = 5;
    pub const IDENT_VERSION: usize = 6;
    pub const ELFCLASS64: u8 = 2;
    pub const ELFDATA2LSB: u8 = 1;
    pub const EV_CURRENT: u8 = 1;
    pub const TYPE: usize = 16;
    pub const MACHINE: usize = 18;
    pub const VERSION: usize = 20;
    pub const ENTRY: usize = 24;
    pub const PHOFF: usize = 32;
    pub const EHSIZE: usize = 52;
    pub const PHENTSIZE: usize = 54;
    pub const PHNUM: usize = 56;
}

/// `Elf64_Phdr` field offsets.
mod phdr {
    pub const TYPE: usize = 0;
    pub const FLAGS: usize = 4;
    pub const OFFSET: usize = 8;
    pub const VADDR: usize = 16;
    pub const PADDR: usize = 24;
    pub const FILESZ: usize = 32;
    pub const MEMSZ: usize = 40;
    pub const ALIGN: usize = 48;
}

/// An ELF note: `namesz`, `descsz` and `type` (LE u32 each), then the name
/// and the descriptor, each padded to [`note::ALIGN`].
mod note {
    pub const NAMESZ: usize = 0;
    pub const DESCSZ: usize = 4;
    pub const TYPE: usize = 8;
    pub const HEADER_BYTES: usize = 12;
    pub const ALIGN: usize = 4;
}

/// `hvm_start_info` field offsets (the fields left zero are not listed).
mod start_info {
    pub const MAGIC: usize = 0;
    pub const VERSION: usize = 4;
    pub const CMDLINE_PADDR: usize = 24;
    pub const MEMMAP_PADDR: usize = 40;
    pub const MEMMAP_ENTRIES: usize = 48;
}

/// `hvm_memmap_table_entry` field offsets.
mod memmap_entry {
    pub const ADDR: usize = 0;
    pub const SIZE: usize = 8;
    pub const TYPE: usize = 16;
}

/// `pvh_parse`'s output: five words per `PT_LOAD` segment.
mod segment_words {
    pub const COUNT: usize = 5;
    pub const PADDR: usize = 0;
    pub const FILE_OFFSET: usize = 1;
    pub const FILE_BYTES: usize = 2;
    pub const MEM_BYTES: usize = 3;
    pub const EXECUTABLE: usize = 4;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PvhError {
    Truncated,
    BadMagic,
    NotElf64LittleEndian,
    NotX86_64Executable,
    BadProgramHeaders,
    NoLoadSegment,
    SegmentFileRange { index: usize },
    SegmentOverflow { index: usize },
    SegmentOutsideRam { index: usize },
    SegmentsOverlap { a: usize, b: usize },
    SegmentOverBootData { index: usize },
    MalformedNote,
    MissingPvhNote,
    DuplicatePvhNote,
    EntryAbove4G,
    EntryNotExecutable { entry: u32 },
    CmdlineTooLong,
    CmdlineNul,
    TooManyMemmapEntries,
    BootDataOutsideRam,
    Memory(MemError),
}
impl From<MemError> for PvhError {
    fn from(value: MemError) -> Self {
        Self::Memory(value)
    }
}
impl std::fmt::Display for PvhError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for PvhError {}

/// One `PT_LOAD` segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadSegment {
    pub paddr: u64,
    pub file_offset: u64,
    pub file_bytes: u64,
    pub mem_bytes: u64,
    pub executable: bool,
}

/// A validated PVH kernel image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PvhImage {
    pub entry: u32,
    pub segments: Vec<LoadSegment>,
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, PvhError> {
    let s = b.get(at..at + 2).ok_or(PvhError::Truncated)?;
    Ok(u16::from_le_bytes(s.try_into().expect("2")))
}
fn u32_at(b: &[u8], at: usize) -> Result<u32, PvhError> {
    let s = b.get(at..at + 4).ok_or(PvhError::Truncated)?;
    Ok(u32::from_le_bytes(s.try_into().expect("4")))
}
fn u64_at(b: &[u8], at: usize) -> Result<u64, PvhError> {
    let s = b.get(at..at + 8).ok_or(PvhError::Truncated)?;
    Ok(u64::from_le_bytes(s.try_into().expect("8")))
}
fn overlaps(a: (u64, u64), b: (u64, u64)) -> bool {
    a.0 < b.0.saturating_add(b.1) && b.0 < a.0.saturating_add(a.1)
}
fn align_note(n: usize) -> Option<usize> {
    n.checked_add(note::ALIGN - 1)
        .map(|v| v & !(note::ALIGN - 1))
}

/// Finds the PVH entry in one note segment's bytes. `Ok(None)` if absent.
fn scan_notes(notes: &[u8], found: &mut Option<u32>) -> Result<(), PvhError> {
    let mut at = 0usize;
    while at < notes.len() {
        let namesz =
            u32_at(notes, at + note::NAMESZ).map_err(|_| PvhError::MalformedNote)? as usize;
        let descsz =
            u32_at(notes, at + note::DESCSZ).map_err(|_| PvhError::MalformedNote)? as usize;
        let kind = u32_at(notes, at + note::TYPE).map_err(|_| PvhError::MalformedNote)?;
        let name_at = at + note::HEADER_BYTES;
        let desc_at = name_at
            .checked_add(align_note(namesz).ok_or(PvhError::MalformedNote)?)
            .ok_or(PvhError::MalformedNote)?;
        let next = desc_at
            .checked_add(align_note(descsz).ok_or(PvhError::MalformedNote)?)
            .ok_or(PvhError::MalformedNote)?;
        if desc_at.checked_add(descsz).is_none_or(|e| e > notes.len()) {
            return Err(PvhError::MalformedNote);
        }
        let name = &notes[name_at..name_at + namesz];
        if name == XEN_NOTE_NAME && kind == XEN_ELFNOTE_PHYS32_ENTRY {
            if found.is_some() {
                return Err(PvhError::DuplicatePvhNote);
            }
            let desc = &notes[desc_at..desc_at + descsz];
            let entry = match descsz {
                ENTRY_NOTE_U32_BYTES => u64::from(u32_at(desc, 0)?),
                ENTRY_NOTE_U64_BYTES => u64_at(desc, 0)?,
                _ => return Err(PvhError::MalformedNote),
            };
            *found = Some(u32::try_from(entry).map_err(|_| PvhError::EntryAbove4G)?);
        }
        if next <= at {
            return Err(PvhError::MalformedNote);
        }
        at = next;
    }
    Ok(())
}

/// Parses and validates a PVH ELF against the guest RAM layout.
pub fn parse_pvh_elf(elf: &[u8], memory: &GuestMemory) -> Result<PvhImage, PvhError> {
    let mut ram = [0u64; crate::guest_mem::MAX_LAYOUT_WORDS];
    let words = memory.layout_words(&mut ram);
    // Room for one segment per declared program header (the port
    // checks the count; this only sizes the buffer).
    let declared = elf
        .get(ehdr::PHNUM..ehdr::PHNUM + size_of::<u16>())
        .map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])));
    let mut out = vec![0u64; segment_words::COUNT * declared.min(MAX_PHDRS)];
    let (entry, count) =
        crate::binding::pvh_parse(elf, &ram[..words], &mut out).map_err(PvhError::from)?;
    let segments = out
        .as_chunks::<{ segment_words::COUNT }>()
        .0
        .iter()
        .take(count as usize)
        .map(|w| LoadSegment {
            paddr: w[segment_words::PADDR],
            file_offset: w[segment_words::FILE_OFFSET],
            file_bytes: w[segment_words::FILE_BYTES],
            mem_bytes: w[segment_words::MEM_BYTES],
            executable: w[segment_words::EXECUTABLE] != 0,
        })
        .collect();
    Ok(PvhImage { entry, segments })
}

/// The Rust implementation of [`parse_pvh_elf`], for the differential
/// and ABBA tests.
#[doc(hidden)]
pub fn parse_pvh_elf_reference(elf: &[u8], memory: &GuestMemory) -> Result<PvhImage, PvhError> {
    if elf.len() < ELF_HEADER_BYTES {
        return Err(PvhError::Truncated);
    }
    if elf[..ehdr::MAGIC.len()] != ehdr::MAGIC {
        return Err(PvhError::BadMagic);
    }
    if elf[ehdr::CLASS] != ehdr::ELFCLASS64
        || elf[ehdr::DATA] != ehdr::ELFDATA2LSB
        || elf[ehdr::IDENT_VERSION] != ehdr::EV_CURRENT
    {
        return Err(PvhError::NotElf64LittleEndian);
    }
    if u16_at(elf, ehdr::TYPE)? != ET_EXEC || u16_at(elf, ehdr::MACHINE)? != EM_X86_64 {
        return Err(PvhError::NotX86_64Executable);
    }
    let phoff =
        usize::try_from(u64_at(elf, ehdr::PHOFF)?).map_err(|_| PvhError::BadProgramHeaders)?;
    let phentsize = usize::from(u16_at(elf, ehdr::PHENTSIZE)?);
    let phnum = usize::from(u16_at(elf, ehdr::PHNUM)?);
    if phentsize != PHDR_BYTES || phnum == 0 || phnum > MAX_PHDRS {
        return Err(PvhError::BadProgramHeaders);
    }
    if phoff
        .checked_add(phnum * PHDR_BYTES)
        .is_none_or(|e| e > elf.len())
    {
        return Err(PvhError::BadProgramHeaders);
    }
    let mut segments = Vec::new();
    let mut entry = None;
    for i in 0..phnum {
        let p = phoff + i * PHDR_BYTES;
        let kind = u32_at(elf, p + phdr::TYPE)?;
        let flags = u32_at(elf, p + phdr::FLAGS)?;
        let offset = u64_at(elf, p + phdr::OFFSET)?;
        let paddr = u64_at(elf, p + phdr::PADDR)?;
        let filesz = u64_at(elf, p + phdr::FILESZ)?;
        let memsz = u64_at(elf, p + phdr::MEMSZ)?;
        let file_end = offset
            .checked_add(filesz)
            .filter(|&e| e <= elf.len() as u64)
            .ok_or(PvhError::SegmentFileRange { index: i })?;
        match kind {
            PT_LOAD => {
                if filesz > memsz || memsz == 0 {
                    return Err(PvhError::SegmentFileRange { index: i });
                }
                paddr
                    .checked_add(memsz)
                    .ok_or(PvhError::SegmentOverflow { index: i })?;
                if !memory.contains(paddr, memsz) {
                    return Err(PvhError::SegmentOutsideRam { index: i });
                }
                if BOOT_AREAS.iter().any(|&a| overlaps((paddr, memsz), a)) {
                    return Err(PvhError::SegmentOverBootData { index: i });
                }
                segments.push(LoadSegment {
                    paddr,
                    file_offset: offset,
                    file_bytes: filesz,
                    mem_bytes: memsz,
                    executable: flags & PF_X != 0,
                });
            }
            PT_NOTE => scan_notes(&elf[offset as usize..file_end as usize], &mut entry)?,
            _ => {}
        }
    }
    if segments.is_empty() {
        return Err(PvhError::NoLoadSegment);
    }
    for a in 0..segments.len() {
        for b in a + 1..segments.len() {
            if overlaps(
                (segments[a].paddr, segments[a].mem_bytes),
                (segments[b].paddr, segments[b].mem_bytes),
            ) {
                return Err(PvhError::SegmentsOverlap { a, b });
            }
        }
    }
    let entry = entry.ok_or(PvhError::MissingPvhNote)?;
    let e = u64::from(entry);
    if !segments
        .iter()
        .any(|s| s.executable && s.paddr <= e && e < s.paddr + s.file_bytes)
    {
        return Err(PvhError::EntryNotExecutable { entry });
    }
    Ok(PvhImage { entry, segments })
}

/// A segment register as KVM's `kvm_segment` describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentState {
    pub base: u64,
    pub limit: u32,
    pub selector: u16,
    pub kind: u8,
    pub present: bool,
    pub dpl: u8,
    pub db: bool,
    pub s: bool,
    pub l: bool,
    pub g: bool,
}

/// Initial vCPU state of the PVH ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootCpuState {
    pub rip: u64,
    pub rbx: u64,
    pub rflags: u64,
    pub cr0: u64,
    pub cr4: u64,
    pub efer: u64,
    pub gdt_base: u64,
    pub gdt_limit: u16,
    pub cs: SegmentState,
    /// DS, ES, SS (and FS, GS).
    pub data: SegmentState,
    pub tr: SegmentState,
}

const CR0_PE: u64 = 1;
const CR0_ET: u64 = 1 << 4;
/// RFLAGS bit 1 is reserved and always set.
pub(crate) const RFLAGS_RESERVED: u64 = 1 << 1;

/// x86 segment descriptor layout (Intel SDM Vol. 3A §3.4.5) and the boot
/// GDT's entries.
mod seg {
    /// Base bits 0..24 sit at descriptor bit 16.
    pub const BASE_LOW_MASK: u64 = 0x00ff_ffff;
    pub const BASE_LOW_SHIFT: u32 = 16;
    /// Base bits 24..32 and limit bits 16..20 sit 32 bits above their place
    /// in the value.
    pub const BASE_HIGH_MASK: u64 = 0xff00_0000;
    pub const LIMIT_LOW_MASK: u64 = 0xffff;
    pub const LIMIT_HIGH_MASK: u64 = 0xf_0000;
    pub const HIGH_FIELDS_SHIFT: u32 = 32;
    /// The access byte, then the G/DB/L flags nibble, from this bit.
    pub const FLAGS_SHIFT: u32 = 40;
    pub const TYPE_SHIFT: u32 = 40;
    pub const TYPE_MASK: u64 = 0xf;
    pub const S_BIT: u32 = 44;
    pub const DPL_SHIFT: u32 = 45;
    pub const DPL_MASK: u64 = 0b11;
    pub const P_BIT: u32 = 47;
    pub const L_BIT: u32 = 53;
    pub const DB_BIT: u32 = 54;
    pub const G_BIT: u32 = 55;
    /// With G set the limit counts 4 KiB pages.
    pub const PAGE_SHIFT: u32 = 12;
    pub const PAGE_OFFSET_MASK: u32 = 0xfff;
    /// Flat 4 GiB code (execute/read) and data (read/write) segments and a
    /// 32-bit TSS (104 bytes), Firecracker-style `flags`.
    pub const CODE_FLAGS: u16 = 0xc09b;
    pub const DATA_FLAGS: u16 = 0xc093;
    pub const TSS_FLAGS: u16 = 0x008b;
    pub const FLAT_LIMIT: u32 = 0xfffff;
    pub const TSS_LIMIT: u32 = 0x67;
    /// Boot GDT indices (entry 0 is the null descriptor).
    pub const CODE: usize = 1;
    pub const DATA: usize = 2;
    pub const TSS: usize = 3;
}

/// GDT descriptor from Firecracker-style `flags` (access byte plus the G/DB/L
/// nibble in bits 12..16), base and 20-bit limit.
fn gdt_entry(flags: u16, base: u32, limit: u32) -> u64 {
    let base = u64::from(base);
    let limit = u64::from(limit);
    ((base & seg::BASE_HIGH_MASK) << seg::HIGH_FIELDS_SHIFT)
        | ((base & seg::BASE_LOW_MASK) << seg::BASE_LOW_SHIFT)
        | (limit & seg::LIMIT_LOW_MASK)
        | ((limit & seg::LIMIT_HIGH_MASK) << seg::HIGH_FIELDS_SHIFT)
        | (u64::from(flags) << seg::FLAGS_SHIFT)
}
fn bit(entry: u64, at: u32) -> bool {
    (entry >> at) & 1 == 1
}
fn segment_from(selector: u16, entry: u64) -> SegmentState {
    let limit_raw = ((entry & seg::LIMIT_LOW_MASK)
        | ((entry >> seg::HIGH_FIELDS_SHIFT) & seg::LIMIT_HIGH_MASK)) as u32;
    let g = bit(entry, seg::G_BIT);
    SegmentState {
        base: ((entry >> seg::BASE_LOW_SHIFT) & seg::BASE_LOW_MASK)
            | ((entry >> seg::HIGH_FIELDS_SHIFT) & seg::BASE_HIGH_MASK),
        limit: if g {
            (limit_raw << seg::PAGE_SHIFT) | seg::PAGE_OFFSET_MASK
        } else {
            limit_raw
        },
        selector,
        kind: ((entry >> seg::TYPE_SHIFT) & seg::TYPE_MASK) as u8,
        s: bit(entry, seg::S_BIT),
        dpl: ((entry >> seg::DPL_SHIFT) & seg::DPL_MASK) as u8,
        present: bit(entry, seg::P_BIT),
        l: bit(entry, seg::L_BIT),
        db: bit(entry, seg::DB_BIT),
        g,
    }
}

/// Writes the segments, boot GDT, `hvm_start_info`, memory map and command
/// line into guest memory and returns the initial vCPU state. Bytes past
/// `p_filesz` up to `p_memsz` are zeroed.
pub fn load_pvh(
    image: &PvhImage,
    elf: &[u8],
    memory: &mut GuestMemory,
    cmdline: &str,
) -> Result<BootCpuState, PvhError> {
    let mut ram = [0u64; crate::guest_mem::MAX_LAYOUT_WORDS];
    let n = memory.layout_words(&mut ram);
    crate::binding::pvh_load(
        image.entry,
        &image.segments,
        elf,
        cmdline.as_bytes(),
        &ram[..n],
        memory.boot_memory(),
    )
    .map_err(PvhError::from)
}

/// The Rust loader for differential tests.
#[doc(hidden)]
pub fn load_pvh_reference(
    image: &PvhImage,
    elf: &[u8],
    memory: &mut GuestMemory,
    cmdline: &str,
) -> Result<BootCpuState, PvhError> {
    if cmdline.len() >= CMDLINE_MAX_BYTES {
        return Err(PvhError::CmdlineTooLong);
    }
    if cmdline.as_bytes().contains(&0) {
        return Err(PvhError::CmdlineNul);
    }
    let layout = memory.layout();
    if layout.len() > MAX_MEMMAP_ENTRIES {
        return Err(PvhError::TooManyMemmapEntries);
    }
    let missing = |&(gpa, len): &(u64, u64)| {
        #[cfg(feature = "vesper-port")]
        {
            memory.locate_reference(gpa, len).is_err()
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            !memory.contains(gpa, len)
        }
    };
    if BOOT_AREAS.iter().any(missing) {
        return Err(PvhError::BootDataOutsideRam);
    }
    for (i, s) in image.segments.iter().enumerate() {
        let from =
            usize::try_from(s.file_offset).map_err(|_| PvhError::SegmentFileRange { index: i })?;
        let n =
            usize::try_from(s.file_bytes).map_err(|_| PvhError::SegmentFileRange { index: i })?;
        let bytes = elf
            .get(
                from..from
                    .checked_add(n)
                    .ok_or(PvhError::SegmentFileRange { index: i })?,
            )
            .ok_or(PvhError::SegmentFileRange { index: i })?;
        // A caller may construct an image directly instead of parsing it.
        let bss = s
            .mem_bytes
            .checked_sub(s.file_bytes)
            .ok_or(PvhError::SegmentOverflow { index: i })?;
        memory.write_reference(s.paddr, bytes)?;
        memory.zero_reference(s.paddr + s.file_bytes, bss)?;
    }
    let gdt = [
        0,
        gdt_entry(seg::CODE_FLAGS, 0, seg::FLAT_LIMIT),
        gdt_entry(seg::DATA_FLAGS, 0, seg::FLAT_LIMIT),
        gdt_entry(seg::TSS_FLAGS, 0, seg::TSS_LIMIT),
    ];
    for (i, e) in gdt.iter().enumerate() {
        memory.write_reference(
            BOOT_GDT_GPA + (GDT_ENTRY_BYTES * i) as u64,
            &e.to_le_bytes(),
        )?;
    }
    let mut cmd = cmdline.as_bytes().to_vec();
    cmd.push(0);
    memory.write_reference(CMDLINE_GPA, &cmd)?;
    for (i, (gpa, len)) in layout.iter().enumerate() {
        let mut e = [0u8; HVM_MEMMAP_ENTRY_BYTES];
        e[memmap_entry::ADDR..memmap_entry::SIZE].copy_from_slice(&gpa.to_le_bytes());
        e[memmap_entry::SIZE..memmap_entry::TYPE].copy_from_slice(&len.to_le_bytes());
        e[memmap_entry::TYPE..memmap_entry::TYPE + size_of::<u32>()]
            .copy_from_slice(&HVM_MEMMAP_TYPE_RAM.to_le_bytes());
        memory.write_reference(MEMMAP_GPA + (i * HVM_MEMMAP_ENTRY_BYTES) as u64, &e)?;
    }
    let mut info = [0u8; HVM_START_INFO_BYTES];
    info[start_info::MAGIC..start_info::VERSION].copy_from_slice(&HVM_START_MAGIC.to_le_bytes());
    info[start_info::VERSION..start_info::VERSION + size_of::<u32>()]
        .copy_from_slice(&HVM_START_INFO_VERSION.to_le_bytes());
    // flags 0, nr_modules 0, modlist_paddr 0.
    info[start_info::CMDLINE_PADDR..start_info::CMDLINE_PADDR + size_of::<u64>()]
        .copy_from_slice(&CMDLINE_GPA.to_le_bytes());
    // rsdp_paddr 0: no ACPI.
    info[start_info::MEMMAP_PADDR..start_info::MEMMAP_ENTRIES]
        .copy_from_slice(&MEMMAP_GPA.to_le_bytes());
    info[start_info::MEMMAP_ENTRIES..start_info::MEMMAP_ENTRIES + size_of::<u32>()]
        .copy_from_slice(&(layout.len() as u32).to_le_bytes());
    memory.write_reference(START_INFO_GPA, &info)?;
    Ok(BootCpuState {
        rip: u64::from(image.entry),
        rbx: START_INFO_GPA,
        rflags: RFLAGS_RESERVED,
        cr0: CR0_PE | CR0_ET,
        cr4: 0,
        efer: 0,
        gdt_base: BOOT_GDT_GPA,
        gdt_limit: (BOOT_GDT_ENTRIES * GDT_ENTRY_BYTES - 1) as u16,
        cs: segment_from(CODE_SELECTOR, gdt[seg::CODE]),
        data: segment_from(DATA_SELECTOR, gdt[seg::DATA]),
        tr: segment_from(TSS_SELECTOR, gdt[seg::TSS]),
    })
}

/// Builds a minimal PVH ELF for tests and the gated KVM run: one executable
/// `PT_LOAD` segment holding `code` at `paddr` and a `PT_NOTE` with the
/// 32-bit entry `paddr` (4-byte descriptor).
pub fn build_test_pvh_elf(paddr: u32, code: &[u8]) -> Vec<u8> {
    let size = crate::binding::pvh_elf_size(code.len() as u64)
        .and_then(|size| usize::try_from(size).ok())
        .expect("PVH guest length fits in host memory");
    let mut bytes = vec![0; size];
    assert!(crate::binding::pvh_encode_elf(paddr, code, &mut bytes));
    bytes
}

/// Rust guest encoder used by differential tests.
#[doc(hidden)]
pub fn build_test_pvh_elf_reference(paddr: u32, code: &[u8]) -> Vec<u8> {
    /// The two program headers: the code segment and the note.
    const PHNUM: u16 = 2;
    /// `p_align` of both segments.
    const SEGMENT_ALIGN: u64 = 4;
    let field = |b: &mut [u8], at: usize, value: &[u8]| {
        b[at..at + value.len()].copy_from_slice(value);
    };
    let mut note = Vec::new();
    note.extend_from_slice(&(XEN_NOTE_NAME.len() as u32).to_le_bytes());
    note.extend_from_slice(&(ENTRY_NOTE_U32_BYTES as u32).to_le_bytes());
    note.extend_from_slice(&XEN_ELFNOTE_PHYS32_ENTRY.to_le_bytes());
    note.extend_from_slice(XEN_NOTE_NAME);
    note.extend_from_slice(&paddr.to_le_bytes());
    let phoff = ELF_HEADER_BYTES;
    let note_off = phoff + usize::from(PHNUM) * PHDR_BYTES;
    let code_off = note_off + note.len();
    let mut elf = vec![0u8; ELF_HEADER_BYTES];
    field(&mut elf, 0, &ehdr::MAGIC);
    elf[ehdr::CLASS] = ehdr::ELFCLASS64;
    elf[ehdr::DATA] = ehdr::ELFDATA2LSB;
    elf[ehdr::IDENT_VERSION] = ehdr::EV_CURRENT;
    field(&mut elf, ehdr::TYPE, &ET_EXEC.to_le_bytes());
    field(&mut elf, ehdr::MACHINE, &EM_X86_64.to_le_bytes());
    field(
        &mut elf,
        ehdr::VERSION,
        &u32::from(ehdr::EV_CURRENT).to_le_bytes(),
    );
    field(&mut elf, ehdr::ENTRY, &u64::from(paddr).to_le_bytes());
    field(&mut elf, ehdr::PHOFF, &(phoff as u64).to_le_bytes());
    field(
        &mut elf,
        ehdr::EHSIZE,
        &(ELF_HEADER_BYTES as u16).to_le_bytes(),
    );
    field(
        &mut elf,
        ehdr::PHENTSIZE,
        &(PHDR_BYTES as u16).to_le_bytes(),
    );
    field(&mut elf, ehdr::PHNUM, &PHNUM.to_le_bytes());
    let program_header = |kind: u32, flags: u32, off: usize, paddr: u64, size: u64| {
        let mut p = vec![0u8; PHDR_BYTES];
        field(&mut p, phdr::TYPE, &kind.to_le_bytes());
        field(&mut p, phdr::FLAGS, &flags.to_le_bytes());
        field(&mut p, phdr::OFFSET, &(off as u64).to_le_bytes());
        field(&mut p, phdr::VADDR, &paddr.to_le_bytes());
        field(&mut p, phdr::PADDR, &paddr.to_le_bytes());
        field(&mut p, phdr::FILESZ, &size.to_le_bytes());
        field(&mut p, phdr::MEMSZ, &size.to_le_bytes());
        field(&mut p, phdr::ALIGN, &SEGMENT_ALIGN.to_le_bytes());
        p
    };
    elf.extend(program_header(
        PT_LOAD,
        PF_X | PF_R,
        code_off,
        u64::from(paddr),
        code.len() as u64,
    ));
    elf.extend(program_header(
        PT_NOTE,
        PF_R,
        note_off,
        0,
        note.len() as u64,
    ));
    elf.extend(note);
    elf.extend_from_slice(code);
    elf
}

#[cfg(test)]
mod loader_tests {
    use super::*;

    const ENTRY: u32 = 0x10_0000;
    const LAYOUT: &[(u64, u64)] = &[
        (0, 4096),
        (START_INFO_GPA, START_INFO_AREA_BYTES),
        (CMDLINE_GPA, CMDLINE_MAX_BYTES as u64),
        (ENTRY as u64, 8192),
        (0x1_0000_0000, 4096),
    ];

    #[test]
    fn malformed_segment_is_rejected_before_writing() {
        let elf = build_test_pvh_elf(ENTRY, &[1, 2]);
        let mut guest = GuestMemory::new(LAYOUT).unwrap();
        let mut image = parse_pvh_elf(&elf, &guest).unwrap();
        image.segments[0].mem_bytes = 1;
        assert_eq!(
            load_pvh(&image, &elf, &mut guest, ""),
            Err(PvhError::SegmentOverflow { index: 0 })
        );
        assert_eq!(guest.read_u16(u64::from(ENTRY)), Ok(0));
    }

    #[test]
    fn guest_elf_fixture_matches_rust_and_preserves_short_output() {
        let code: Vec<_> = (0..8192).map(|n| n as u8).collect();
        let mut cases = 0;
        for address in [0, 1, ENTRY, u32::MAX] {
            for length in [0, 1, 10, 255, 256, 4095, 4096, code.len()] {
                let input = &code[..length];
                let expected = build_test_pvh_elf_reference(address, input);
                assert_eq!(build_test_pvh_elf(address, input), expected);
                let mut short = vec![0x5a; expected.len() - 1];
                assert!(!crate::binding::pvh_encode_elf(address, input, &mut short));
                assert!(short.iter().all(|&byte| byte == 0x5a));
                let mut exact = vec![0x5a; expected.len()];
                assert!(crate::binding::pvh_encode_elf(address, input, &mut exact));
                assert_eq!(exact, expected);
                cases += 1;
            }
        }
        assert_eq!(crate::binding::pvh_elf_size(u64::MAX), None);
        println!("flip-gate differential differences=0 cases={cases}");
    }

    #[cfg(feature = "vesper-port")]
    #[test]
    #[ignore = "benchmark; run in release with --ignored --nocapture"]
    fn abba_build_pvh() {
        use std::hint::black_box;
        let code = [0x5a; 4096];
        let run = |build: fn(u32, &[u8]) -> Vec<u8>| {
            let mut total = 0;
            for _ in 0..256 {
                total += black_box(build(ENTRY, black_box(&code))).len() as u64;
            }
            total
        };
        crate::port_abba::gate(
            "build_pvh",
            || run(build_test_pvh_elf_reference),
            || run(build_test_pvh_elf),
        );
    }

    fn compare(mut guest: GuestMemory, image: &PvhImage, elf: &[u8], cmdline: &str) {
        guest.boot_memory().fill(0xa5);
        let mut rust = guest.clone();
        let result = load_pvh(image, elf, &mut guest, cmdline);
        assert_eq!(result, load_pvh_reference(image, elf, &mut rust, cmdline));
        assert_eq!(guest.port_view(), rust.port_view());
    }

    #[test]
    fn discontiguous_guest_boot_matches_rust_including_partial_errors() {
        let elf = build_test_pvh_elf(ENTRY, &[1, 2, 3]);
        let memory = GuestMemory::new(LAYOUT).unwrap();
        let mut image = parse_pvh_elf(&elf, &memory).unwrap();
        image.segments[0].mem_bytes = 8192;
        image.segments.push(LoadSegment {
            paddr: 0x1_0000_0000,
            file_offset: 0,
            file_bytes: 0,
            mem_bytes: 4096,
            executable: false,
        });
        let mut cases = 0;
        let mut check = |guest, image: &PvhImage, bytes: &[u8], cmdline: &str| {
            compare(guest, image, bytes, cmdline);
            cases += 1;
        };
        for cmdline in [
            "",
            "quiet",
            "a\0b",
            &"x".repeat(CMDLINE_MAX_BYTES - 1),
            &"x".repeat(CMDLINE_MAX_BYTES),
        ] {
            check(memory.clone(), &image, &elf, cmdline);
        }
        for omitted in 0..LAYOUT.len() {
            let mut layout = LAYOUT.to_vec();
            layout.remove(omitted);
            check(GuestMemory::new(&layout).unwrap(), &image, &elf, "");
        }
        for first in [0, 1] {
            for (offset, bytes, len) in [
                (0, 1, 0),
                (0, 0, u64::MAX),
                (u64::MAX, 1, 1),
                (0, 1, 8193),
                (0, elf.len() as u64 + 1, 4096),
                (0, elf.len() as u64, 4096),
            ] {
                let mut changed = image.clone();
                let segment = &mut changed.segments[first];
                segment.file_offset = offset;
                segment.file_bytes = bytes;
                segment.mem_bytes = len;
                check(memory.clone(), &changed, &elf, "");
            }
        }
        for len in 0..=elf.len() {
            check(memory.clone(), &image, &elf[..len], "");
        }
        // Directly constructed images may overlap boot records or cross a
        // region boundary. Compare all bytes even when a later segment fails.
        for &(base, size) in LAYOUT {
            for address in [base, base + size - 1, base + size, u64::MAX] {
                for file_bytes in [0, 1, 2] {
                    for mem_bytes in [0, 1, 2, size, u64::MAX] {
                        for segment in 0..image.segments.len() {
                            let mut changed = image.clone();
                            let target = &mut changed.segments[segment];
                            target.paddr = address;
                            target.file_bytes = file_bytes;
                            target.mem_bytes = mem_bytes;
                            check(memory.clone(), &changed, &elf, "console=ttyS0");
                        }
                    }
                }
            }
        }
        println!("flip-gate differential differences=0 cases={cases}");
    }

    #[cfg(feature = "vesper-port")]
    #[test]
    #[ignore = "benchmark; run in release with --ignored --nocapture"]
    fn abba_load_pvh() {
        use std::hint::black_box;
        let elf = build_test_pvh_elf(ENTRY, &[0x5a; 4096]);
        let mut guest = GuestMemory::new(LAYOUT).unwrap();
        let mut rust = guest.clone();
        let mut image = parse_pvh_elf(&elf, &guest).unwrap();
        image.segments[0].mem_bytes = 8192;
        let run = |memory: &mut GuestMemory, port: bool| {
            let mut total = 0;
            for _ in 0..64 {
                let loader = if port { load_pvh } else { load_pvh_reference };
                let cpu = loader(&image, black_box(&elf), memory, "quiet").unwrap();
                black_box(&*memory);
                total += black_box(cpu).rip;
            }
            total
        };
        assert_eq!(run(&mut rust, false), run(&mut guest, true));
        assert_eq!(guest.port_view(), rust.port_view());
        crate::port_abba::gate(
            "load_pvh",
            || run(&mut rust, false),
            || run(&mut guest, true),
        );
    }
}
