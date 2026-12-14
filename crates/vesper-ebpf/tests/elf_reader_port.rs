//! The Vesper ELF reader against the Rust reader it replaced (the `object`
//! crate's), result for result: every corpus object, then thousands of
//! objects rebuilt from them as ELF32 or ELF64, little- or big-endian, with
//! REL, RELA or CREL relocations, extended section indices, extra symbol
//! tables and changed section, symbol and relocation fields, then the same
//! objects with random bytes overwritten, cut short or extended, and other
//! file magics. Reader lane (#7734).

mod common;

use common::Rng;
use std::collections::BTreeSet;
use vesper_ebpf::Program;
use vesper_ebpf::elf::{
    ElfError, read_object_reference, read_object_vesper, write_object_reference,
};

const CASES: u64 = 4_000;
const BYTE_CASES: u64 = 4_000;

const EM_BPF: u16 = 247;
const ET_REL: u16 = 1;
const EV_CURRENT: u8 = 1;
const ELFCLASS32: u8 = 1;
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const ELFDATA2MSB: u8 = 2;
const EI_NIDENT: usize = 16;
const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];

const SHT_PROGBITS: u32 = 1;
const SHT_SYMTAB: u32 = 2;
const SHT_STRTAB: u32 = 3;
const SHT_RELA: u32 = 4;
const SHT_NOBITS: u32 = 8;
const SHT_REL: u32 = 9;
const SHT_DYNSYM: u32 = 11;
const SHT_SYMTAB_SHNDX: u32 = 18;
const SHT_CREL: u32 = 0x4000_0014;
const SHF_ALLOC: u64 = 0x2;
const SHF_EXECINSTR: u64 = 0x4;
const SHN_ABS: u16 = 0xfff1;
const SHN_COMMON: u16 = 0xfff2;
const SHN_XINDEX: u16 = 0xffff;
const STT_NOTYPE: u8 = 0;
const STT_OBJECT: u8 = 1;
const STT_FUNC: u8 = 2;
const STT_GNU_IFUNC: u8 = 10;
const STT_MASK: u8 = 0xf;
const R_BPF_64_64: u32 = 1;
const R_BPF_64_32: u32 = 10;

/// ELF64 header fields the corpus decoder reads.
const E64_SHOFF: usize = 0x28;
const E64_SHNUM: usize = 0x3c;
const E64_SHSTRNDX: usize = 0x3e;
const SHDR64_SIZE: usize = 64;
/// ELF64 section header fields (in section 0, `sh_size`, `sh_link` and
/// `sh_info` hold the counts that overflow the file header).
const SH64_TYPE: usize = 4;
const SH64_FLAGS: usize = 8;
const SH64_OFFSET: usize = 24;
const SH64_SIZE: usize = 32;
const SH64_LINK: usize = 40;
const SH64_INFO: usize = 44;
const SH64_ALIGN: usize = 48;
/// ELF64 symbol and relocation fields.
const ST64_NAME: usize = 0;
const ST64_INFO: usize = 4;
const ST64_OTHER: usize = 5;
const ST64_SHNDX: usize = 6;
const ST64_VALUE: usize = 8;
const ST64_SIZE: usize = 16;
const R64_OFFSET: usize = 0;
const R64_INFO: usize = 8;
const R64_ADDEND: usize = 16;
const R64_SYM_SHIFT: u32 = 32;
const SYM64_SIZE: usize = 24;
const REL64_SIZE: usize = 16;
const RELA64_SIZE: usize = 24;

const SECTION_NAMES: [&[u8]; 12] = [
    b"xdp",
    b"license",
    b".maps",
    b".BTF",
    b".BTF.ext",
    b"tc",
    b"kprobe/sys_open",
    b"",
    b".text",
    b"license\xff",
    b"\xff",
    b".relxdp",
];

#[derive(Clone, Debug)]
struct Sym {
    name: u32,
    info: u8,
    other: u8,
    shndx: u16,
    value: u64,
    size: u64,
}

#[derive(Clone, Debug)]
struct Rel {
    offset: u64,
    sym: u32,
    typ: u32,
    addend: i64,
}

#[derive(Clone, Debug)]
enum Body {
    Raw(Vec<u8>),
    Syms(Vec<Sym>),
    Rel(Vec<Rel>),
    Rela(Vec<Rel>),
    Crel {
        rels: Vec<Rel>,
        rela: bool,
        shift: u32,
    },
    Nobits(u64),
    Words(Vec<u32>),
    /// The section names, built when the object is encoded.
    Names,
}

#[derive(Clone, Debug)]
struct Sec {
    name: Vec<u8>,
    ty: u32,
    flags: u64,
    link: u32,
    info: u32,
    align: u64,
    entsize: Option<u64>,
    body: Body,
}

/// A relocatable object as its sections (the null section left out, so
/// section `i` here has index `i + 1`).
#[derive(Clone, Debug)]
struct Elf {
    is64: bool,
    big: bool,
    machine: u16,
    secs: Vec<Sec>,
    shstrndx: u16,
}

struct W {
    big: bool,
    buf: Vec<u8>,
}

impl W {
    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    fn u16(&mut self, v: u16) {
        let b = if self.big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        };
        self.buf.extend_from_slice(&b);
    }
    fn u32(&mut self, v: u32) {
        let b = if self.big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        };
        self.buf.extend_from_slice(&b);
    }
    fn u64(&mut self, v: u64) {
        let b = if self.big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        };
        self.buf.extend_from_slice(&b);
    }
    fn word(&mut self, is64: bool, v: u64) {
        if is64 {
            self.u64(v)
        } else {
            self.u32(v as u32)
        }
    }
    fn align(&mut self, a: usize) {
        while !self.buf.len().is_multiple_of(a.max(1)) {
            self.buf.push(0);
        }
    }
}

fn uleb(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn sleb(out: &mut Vec<u8>, mut v: i64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        let done = (v == 0 && b & 0x40 == 0) || (v == -1 && b & 0x40 != 0);
        if done {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

/// LLVM's CREL encoding: a header with the count, the addend flag and the
/// offset shift, then per relocation the offset delta and flags for which
/// of symbol, type and addend change.
fn crel(rels: &[Rel], rela: bool, shift: u32) -> Vec<u8> {
    let mut out = Vec::new();
    uleb(
        &mut out,
        ((rels.len() as u64) << 3) | (u64::from(rela) << 2) | u64::from(shift),
    );
    let flag_bits = if rela { 3 } else { 2 };
    let (mut off, mut sym, mut typ, mut addend) = (0u64, 0u32, 0u32, 0i64);
    for r in rels {
        let o = r.offset >> shift;
        let delta = o.wrapping_sub(off);
        off = o;
        let mut flags = 0u64;
        if r.sym != sym {
            flags |= 1;
        }
        if r.typ != typ {
            flags |= 2;
        }
        if rela && r.addend != addend {
            flags |= 4;
        }
        let first = (delta << flag_bits) | flags;
        let low = (first & 0x7f) as u8;
        let rest = delta >> (7 - flag_bits);
        if rest == 0 {
            out.push(low);
        } else {
            out.push(low | 0x80);
            uleb(&mut out, rest);
        }
        if flags & 1 != 0 {
            sleb(&mut out, i64::from(r.sym.wrapping_sub(sym) as i32));
            sym = r.sym;
        }
        if flags & 2 != 0 {
            sleb(&mut out, i64::from(r.typ.wrapping_sub(typ) as i32));
            typ = r.typ;
        }
        if flags & 4 != 0 {
            sleb(&mut out, r.addend.wrapping_sub(addend));
            addend = r.addend;
        }
    }
    out
}

fn sym_size(is64: bool) -> u64 {
    if is64 { 24 } else { 16 }
}

fn encode(elf: &Elf) -> Vec<u8> {
    let (is64, big) = (elf.is64, elf.big);
    let mut names = Vec::new();
    let mut name_at = Vec::new();
    names.push(0u8);
    for s in &elf.secs {
        name_at.push(names.len() as u32);
        names.extend_from_slice(&s.name);
        names.push(0);
    }
    let mut w = W {
        big,
        buf: Vec::new(),
    };
    w.buf.extend_from_slice(&ELF_MAGIC);
    w.u8(if is64 { ELFCLASS64 } else { ELFCLASS32 });
    w.u8(if big { ELFDATA2MSB } else { ELFDATA2LSB });
    w.u8(EV_CURRENT);
    w.align(EI_NIDENT);
    w.u16(ET_REL);
    w.u16(elf.machine);
    w.u32(u32::from(EV_CURRENT));
    w.word(is64, 0);
    w.word(is64, 0);
    let shoff_at = w.buf.len();
    w.word(is64, 0);
    w.u32(0);
    w.u16(if is64 { 64 } else { 52 });
    w.u16(0);
    w.u16(0);
    w.u16(if is64 { 64 } else { 40 });
    w.u16((elf.secs.len() + 1) as u16);
    w.u16(elf.shstrndx);
    let mut placed = Vec::new();
    for s in &elf.secs {
        w.align(s.align.clamp(1, 8) as usize);
        let at = w.buf.len() as u64;
        let (size, entsize) = match &s.body {
            Body::Raw(d) => {
                w.buf.extend_from_slice(d);
                (d.len() as u64, 0)
            }
            Body::Names => {
                w.buf.extend_from_slice(&names);
                (names.len() as u64, 0)
            }
            Body::Nobits(n) => (*n, 0),
            Body::Words(ws) => {
                for v in ws {
                    w.u32(*v);
                }
                (ws.len() as u64 * 4, 4)
            }
            Body::Syms(syms) => {
                for y in syms {
                    w.u32(y.name);
                    if is64 {
                        w.u8(y.info);
                        w.u8(y.other);
                        w.u16(y.shndx);
                        w.u64(y.value);
                        w.u64(y.size);
                    } else {
                        w.u32(y.value as u32);
                        w.u32(y.size as u32);
                        w.u8(y.info);
                        w.u8(y.other);
                        w.u16(y.shndx);
                    }
                }
                (syms.len() as u64 * sym_size(is64), sym_size(is64))
            }
            Body::Rel(rels) | Body::Rela(rels) => {
                let rela = matches!(s.body, Body::Rela(_));
                for r in rels {
                    w.word(is64, r.offset);
                    if is64 {
                        w.u64((u64::from(r.sym) << 32) | u64::from(r.typ));
                    } else {
                        w.u32((r.sym << 8) | (r.typ & 0xff));
                    }
                    if rela {
                        w.word(is64, r.addend as u64);
                    }
                }
                let one = match (is64, rela) {
                    (true, true) => 24,
                    (true, false) => 16,
                    (false, true) => 12,
                    (false, false) => 8,
                };
                (rels.len() as u64 * one, one)
            }
            Body::Crel { rels, rela, shift } => {
                let d = crel(rels, *rela, *shift);
                w.buf.extend_from_slice(&d);
                (d.len() as u64, 1)
            }
        };
        placed.push((at, size, s.entsize.unwrap_or(entsize)));
    }
    w.align(if is64 { 8 } else { 4 });
    let shoff = w.buf.len() as u64;
    let shentsize = if is64 { 64 } else { 40 };
    w.buf.extend(std::iter::repeat_n(0u8, shentsize));
    for (i, s) in elf.secs.iter().enumerate() {
        let (at, size, entsize) = placed[i];
        w.u32(name_at[i]);
        w.u32(s.ty);
        w.word(is64, s.flags);
        w.word(is64, 0);
        w.word(is64, at);
        w.word(is64, size);
        w.u32(s.link);
        w.u32(s.info);
        w.word(is64, s.align);
        w.word(is64, entsize);
    }
    let mut v = W {
        big,
        buf: Vec::new(),
    };
    v.word(is64, shoff);
    w.buf[shoff_at..shoff_at + v.buf.len()].copy_from_slice(&v.buf);
    w.buf
}

fn le16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}
fn le64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().expect("8 bytes"))
}

/// The sections of an object the Rust writer emitted (ELF64,
/// little-endian), as a model to rebuild.
fn decode(b: &[u8]) -> Elf {
    let shoff = le64(b, E64_SHOFF) as usize;
    let shnum = le16(b, E64_SHNUM) as usize;
    let shstrndx = le16(b, E64_SHSTRNDX);
    let hdr = |i: usize| shoff + i * SHDR64_SIZE;
    let strtab_at = le64(b, hdr(shstrndx as usize) + 24) as usize;
    let mut secs = Vec::new();
    for i in 1..shnum {
        let h = hdr(i);
        let name_off = le32(b, h) as usize;
        let name_start = strtab_at + name_off;
        let name_end = name_start + b[name_start..].iter().position(|&c| c == 0).expect("name");
        let ty = le32(b, h + SH64_TYPE);
        let at = le64(b, h + SH64_OFFSET) as usize;
        let size = le64(b, h + SH64_SIZE) as usize;
        let data = if ty == SHT_NOBITS {
            &[][..]
        } else {
            &b[at..at + size]
        };
        let body = if i == shstrndx as usize {
            Body::Names
        } else {
            match ty {
                SHT_SYMTAB => Body::Syms(
                    data.chunks(SYM64_SIZE)
                        .map(|e| Sym {
                            name: le32(e, ST64_NAME),
                            info: e[ST64_INFO],
                            other: e[ST64_OTHER],
                            shndx: le16(e, ST64_SHNDX),
                            value: le64(e, ST64_VALUE),
                            size: le64(e, ST64_SIZE),
                        })
                        .collect(),
                ),
                SHT_REL | SHT_RELA => {
                    let one = if ty == SHT_REL {
                        REL64_SIZE
                    } else {
                        RELA64_SIZE
                    };
                    let rels = data
                        .chunks(one)
                        .map(|e| Rel {
                            offset: le64(e, R64_OFFSET),
                            sym: (le64(e, R64_INFO) >> R64_SYM_SHIFT) as u32,
                            typ: le64(e, R64_INFO) as u32,
                            addend: if ty == SHT_RELA {
                                le64(e, R64_ADDEND) as i64
                            } else {
                                0
                            },
                        })
                        .collect();
                    if ty == SHT_REL {
                        Body::Rel(rels)
                    } else {
                        Body::Rela(rels)
                    }
                }
                SHT_NOBITS => Body::Nobits(size as u64),
                _ => Body::Raw(data.to_vec()),
            }
        };
        secs.push(Sec {
            name: b[name_start..name_end].to_vec(),
            ty,
            flags: le64(b, h + SH64_FLAGS),
            link: le32(b, h + SH64_LINK),
            info: le32(b, h + SH64_INFO),
            align: le64(b, h + SH64_ALIGN),
            entsize: None,
            body,
        });
    }
    Elf {
        is64: true,
        big: false,
        machine: EM_BPF,
        secs,
        shstrndx,
    }
}

fn rels_of(body: &Body) -> Option<Vec<Rel>> {
    match body {
        Body::Rel(r) | Body::Rela(r) => Some(r.clone()),
        Body::Crel { rels, .. } => Some(rels.clone()),
        _ => None,
    }
}

fn symtab(elf: &Elf) -> Option<usize> {
    elf.secs.iter().position(|s| s.ty == SHT_SYMTAB)
}

fn text(elf: &Elf) -> Option<usize> {
    elf.secs
        .iter()
        .position(|s| s.ty == SHT_PROGBITS && s.flags & SHF_EXECINSTR != 0)
}

/// `elf` with any of its sections, symbols and relocations changed.
fn mutate(rng: &mut Rng, mut elf: Elf) -> Elf {
    if rng.chance(40) {
        elf.is64 = !elf.is64;
    }
    if rng.chance(40) {
        elf.big = !elf.big;
    }
    if rng.chance(3) {
        elf.machine = rng.pick(&[0, 62, 0xf7f7]);
    }
    let n = elf.secs.len() as u64;
    // Relocation encodings.
    for s in &mut elf.secs {
        if let Some(rels) = rels_of(&s.body)
            && rng.chance(40)
        {
            match rng.below(3) {
                0 => {
                    s.ty = SHT_REL;
                    s.body = Body::Rel(rels);
                }
                1 => {
                    s.ty = SHT_RELA;
                    s.body = Body::Rela(rels);
                }
                _ => {
                    s.ty = SHT_CREL;
                    let shift = if rng.chance(70) {
                        3
                    } else {
                        rng.below(4) as u32
                    };
                    s.body = Body::Crel {
                        rels,
                        rela: rng.chance(50),
                        shift,
                    };
                }
            }
        }
    }
    // Relocation fields.
    for s in &mut elf.secs {
        let (Body::Rel(rels) | Body::Rela(rels) | Body::Crel { rels, .. }) = &mut s.body else {
            continue;
        };
        if rng.chance(10) {
            rels.reverse();
        }
        for r in rels.iter_mut() {
            if rng.chance(4) {
                r.typ = rng.pick(&[0, 2, R_BPF_64_64, R_BPF_64_32, 99, 0x1_0001]);
            }
            if rng.chance(4) {
                r.sym = rng.pick(&[0, 1, 2, 3, 50, 0xff_ffff]);
            }
            if rng.chance(4) {
                r.offset = r
                    .offset
                    .wrapping_add(rng.pick(&[1, 4, 8, 4096, u64::MAX - 7]));
            }
            if rng.chance(4) {
                r.addend = rng.pick(&[0, -1, 8, i64::MIN]);
            }
        }
        if rng.chance(3) {
            rels.clear();
        }
    }
    // Symbols.
    let sections = n as u16 + 1;
    for s in &mut elf.secs {
        let Body::Syms(syms) = &mut s.body else {
            continue;
        };
        for y in syms.iter_mut() {
            if rng.chance(6) {
                y.shndx = rng.pick(&[
                    0,
                    1,
                    2,
                    3,
                    sections,
                    sections - 1,
                    SHN_ABS,
                    SHN_COMMON,
                    0xff00,
                ]);
            }
            if rng.chance(6) {
                let kind = rng.pick(&[STT_NOTYPE, STT_OBJECT, STT_FUNC, STT_GNU_IFUNC]);
                y.info = (y.info & !STT_MASK) | kind;
            }
            if rng.chance(5) {
                y.value = rng.pick(&[0, 8, 16, 3, 1 << 20, u64::MAX]);
            }
            if rng.chance(4) {
                y.name = rng.pick(&[0, 1, 3, 1000, u32::MAX]);
            }
        }
        if rng.chance(10) {
            syms.push(Sym {
                name: 1,
                info: (1 << 4) | STT_FUNC,
                other: 0,
                shndx: 1,
                value: rng.below(4) * 8,
                size: 0,
            });
        }
    }
    // Extended section indices: move some symbols' sections into a
    // SYMTAB_SHNDX table.
    if let Some(st) = symtab(&elf)
        && rng.chance(20)
        && let Body::Syms(syms) = &mut elf.secs[st].body
    {
        let mut words = Vec::new();
        for y in syms.iter_mut() {
            if rng.chance(50) {
                words.push(u32::from(y.shndx));
                y.shndx = SHN_XINDEX;
            } else {
                words.push(rng.pick(&[0, 1, 7]));
            }
        }
        if rng.chance(10) {
            words.pop();
        }
        let link = if rng.chance(90) {
            st as u32 + 1
        } else {
            rng.below(n + 2) as u32
        };
        elf.secs.push(Sec {
            name: b".symtab_shndx".to_vec(),
            ty: SHT_SYMTAB_SHNDX,
            flags: 0,
            link,
            info: 0,
            align: 4,
            entsize: None,
            body: Body::Words(words),
        });
    }
    // A dynamic symbol table, a copy of the static one.
    if let Some(st) = symtab(&elf)
        && rng.chance(10)
    {
        let mut d = elf.secs[st].clone();
        d.ty = SHT_DYNSYM;
        d.name = b".dynsym".to_vec();
        elf.secs.push(d);
    }
    // A second program section.
    if let Some(t) = text(&elf)
        && rng.chance(5)
    {
        let mut d = elf.secs[t].clone();
        d.name = rng.pick(&SECTION_NAMES).to_vec();
        elf.secs.push(d);
    }
    let n = elf.secs.len() as u64;
    // Section fields.
    for (i, s) in elf.secs.iter_mut().enumerate() {
        if i + 1 == elf.shstrndx as usize {
            if rng.chance(3) {
                s.ty = rng.pick(&[SHT_PROGBITS, SHT_NOBITS]);
            }
            continue;
        }
        if rng.chance(3) {
            s.name = rng.pick(&SECTION_NAMES).to_vec();
        }
        if rng.chance(3) {
            s.flags = rng.pick(&[0, SHF_ALLOC, SHF_EXECINSTR, SHF_ALLOC | SHF_EXECINSTR]);
        }
        if rng.chance(3) {
            s.link = {
                let r = rng.below(n + 1) as u32;
                rng.pick(&[0, 1, n as u32, n as u32 + 1, r])
            };
        }
        if rng.chance(3) {
            s.info = {
                let r = rng.below(n + 1) as u32;
                rng.pick(&[0, 1, n as u32, n as u32 + 1, r])
            };
        }
        if rng.chance(2) {
            s.entsize = Some(rng.pick(&[0, 1, 8, 12, 16, 24, 32]));
        }
        if rng.chance(2) {
            s.ty = rng.pick(&[SHT_PROGBITS, SHT_STRTAB, SHT_NOBITS, SHT_SYMTAB, SHT_REL, 0]);
        }
        if rng.chance(2) && matches!(s.body, Body::Raw(_)) {
            s.body = Body::Nobits(rng.below(64));
        }
        if rng.chance(2)
            && let Body::Raw(d) = &mut s.body
        {
            d.truncate(rng.below(d.len() as u64 + 1) as usize);
        }
    }
    if rng.chance(3) {
        elf.shstrndx = {
            let r = rng.below(n + 1) as u16;
            rng.pick(&[0, 1, n as u16 + 1, SHN_XINDEX, r])
        };
    }
    elf
}

/// `bytes` with a few bytes overwritten (most often in the header or the
/// section header table), cut short or extended.
fn scramble(rng: &mut Rng, mut bytes: Vec<u8>) -> Vec<u8> {
    let len = bytes.len() as u64;
    for _ in 0..1 + rng.below(4) {
        let at = match rng.below(4) {
            0 => rng.below(64.min(len)),
            1 => len.saturating_sub(1 + rng.below(len.min(512))),
            _ => rng.below(len),
        } as usize;
        if at < bytes.len() {
            let r = rng.next() as u8;
            bytes[at] = rng.pick(&[0, 1, 0xff, 0x80, 0x7f, r]);
        }
    }
    if rng.chance(10) {
        bytes.truncate(rng.below(len + 1) as usize);
    }
    if rng.chance(5) {
        let k = rng.below(32) as usize;
        let extra = rng.bytes(k);
        bytes.extend_from_slice(&extra);
    }
    bytes
}

struct Tally {
    ok: u64,
    errors: BTreeSet<String>,
}

fn same(bytes: &[u8], what: &str, tally: &mut Tally) {
    let rust = read_object_reference(bytes);
    let port = read_object_vesper(bytes);
    assert_eq!(port, rust, "{what}: {bytes:02x?}");
    match rust {
        Ok(_) => tally.ok += 1,
        Err(e) => {
            tally.errors.insert(describe(&e));
        }
    }
}

/// The kind of error, with the numbers in its message left out.
fn describe(e: &ElfError) -> String {
    let text = match e {
        ElfError::Read(m) => format!("read: {m}"),
        ElfError::Malformed(m) => format!("malformed: {m}"),
        ElfError::Write(m) => format!("write: {m}"),
    };
    text.chars().filter(|c| !c.is_ascii_digit()).collect()
}

fn corpus_objects() -> Vec<(String, Vec<u8>)> {
    common::corpus::corpus()
        .into_iter()
        .filter_map(|c| {
            write_object_reference(&c.prog)
                .ok()
                .map(|b| (c.name.to_owned(), b))
        })
        .collect()
}

#[test]
fn read_object_matches_the_rust_reader_on_the_corpus() {
    let objects = corpus_objects();
    assert!(!objects.is_empty());
    for (name, bytes) in &objects {
        let prog: Result<Program, _> = read_object_reference(bytes);
        assert!(prog.is_ok(), "{name}: {prog:?}");
        assert_eq!(read_object_vesper(bytes), prog, "{name}");
    }
}

#[test]
fn read_object_matches_the_rust_reader_on_other_file_kinds() {
    let mut tally = Tally {
        ok: 0,
        errors: BTreeSet::new(),
    };
    let mut cases: Vec<Vec<u8>> = vec![
        vec![],
        vec![0x7f],
        ELF_MAGIC.to_vec(),
        b"!<arch>\n".to_vec(),
        b"!<arch>\nfoo.o/          0           0     0     644     8         `\n".to_vec(),
        b"!<thin>\n".to_vec(),
        b"!<thin>\n/               0           0     0     644     8         `\n".to_vec(),
        b"\0asm\x01\0\0\0\0\0\0\0\0\0\0\0".to_vec(),
    ];
    for class in 0..4u8 {
        for data in 0..4u8 {
            let mut b = ELF_MAGIC.to_vec();
            b.extend_from_slice(&[class, data, EV_CURRENT]);
            b.resize(80, 0);
            cases.push(b.clone());
            b.truncate(EI_NIDENT);
            cases.push(b);
        }
    }
    for (i, b) in cases.iter().enumerate() {
        same(b, &format!("file kind {i}"), &mut tally);
    }
    assert!(tally.errors.len() >= 4, "{:?}", tally.errors);
    // object's message for a Mach-O or PE header depends on which of its
    // format features the build unifies: Bazel turns on `macho` and `pe`
    // through other workspace crates, Cargo for this package alone does not.
    // The port reads ELF only, so both readers just have to refuse them.
    let foreign: [&[u8]; 2] = [
        &[0xcf, 0xfa, 0xed, 0xfe, 7, 0, 0, 1, 3, 0, 0, 0, 1, 0, 0, 0],
        b"MZ\x90\x00\x03\x00\x00\x00\x04\x00\x00\x00\xff\xff\x00\x00",
    ];
    for bytes in foreign {
        assert!(read_object_reference(bytes).is_err(), "{bytes:02x?}");
        assert!(read_object_vesper(bytes).is_err(), "{bytes:02x?}");
    }
}

/// ELF64 header fields the header cases set.
const E64_PHOFF: usize = 0x20;
const E64_PHENTSIZE: usize = 0x36;
const E64_PHNUM: usize = 0x38;
const E64_SHENTSIZE: usize = 0x3a;
const PHDR64_SIZE: u64 = 56;
const PN_XNUM: u64 = 0xffff;

/// `bytes` with the little-endian field of `width` bytes at `at` set to
/// `value`.
fn set(bytes: &mut [u8], at: usize, width: usize, value: u64) {
    bytes[at..at + width].copy_from_slice(&value.to_le_bytes()[..width]);
}

#[test]
fn read_object_matches_the_rust_reader_on_header_counts() {
    let objects = corpus_objects();
    let (_, base) = &objects[0];
    let shoff = le64(base, E64_SHOFF) as usize;
    let shnum = u64::from(le16(base, E64_SHNUM));
    let shstrndx = u64::from(le16(base, E64_SHSTRNDX));
    let len = base.len() as u64;
    // (field, width, value) edits, applied together.
    let cases: Vec<Vec<(usize, usize, u64)>> = vec![
        // Program headers: none, present, past the end, a bad entry size,
        // and a count that overflows into section 0 (or has no section 0).
        vec![(E64_PHOFF, 8, 64), (E64_PHNUM, 2, 0)],
        vec![
            (E64_PHOFF, 8, 64),
            (E64_PHNUM, 2, 1),
            (E64_PHENTSIZE, 2, PHDR64_SIZE),
        ],
        vec![
            (E64_PHOFF, 8, len),
            (E64_PHNUM, 2, 1),
            (E64_PHENTSIZE, 2, PHDR64_SIZE),
        ],
        vec![
            (E64_PHOFF, 8, 64),
            (E64_PHNUM, 2, 1),
            (E64_PHENTSIZE, 2, 32),
        ],
        vec![
            (E64_PHOFF, 8, 64),
            (E64_PHNUM, 2, PN_XNUM),
            (E64_PHENTSIZE, 2, PHDR64_SIZE),
        ],
        vec![
            (E64_PHOFF, 8, 64),
            (E64_PHNUM, 2, PN_XNUM),
            (E64_PHENTSIZE, 2, PHDR64_SIZE),
            (shoff + SH64_INFO, 4, 1),
        ],
        vec![
            (E64_PHOFF, 8, 64),
            (E64_PHNUM, 2, PN_XNUM),
            (E64_SHOFF, 8, 0),
        ],
        vec![
            (E64_PHOFF, 8, 64),
            (E64_PHNUM, 2, PN_XNUM),
            (E64_SHENTSIZE, 2, 40),
        ],
        vec![
            (E64_PHOFF, 8, 64),
            (E64_PHNUM, 2, PN_XNUM),
            (E64_SHOFF, 8, len),
        ],
        // Section counts from section 0.
        vec![(E64_SHNUM, 2, 0), (shoff + SH64_SIZE, 8, shnum)],
        vec![(E64_SHNUM, 2, 0)],
        vec![(E64_SHNUM, 2, 0), (shoff + SH64_SIZE, 8, u64::MAX / 2)],
        vec![(E64_SHNUM, 2, 0), (E64_SHOFF, 8, len - 8)],
        vec![(E64_SHOFF, 8, 0)],
        vec![(E64_SHOFF, 8, u64::MAX)],
        // The name table's index from section 0.
        vec![
            (E64_SHSTRNDX, 2, u64::from(SHN_XINDEX)),
            (shoff + SH64_LINK, 4, shstrndx),
        ],
        vec![(E64_SHSTRNDX, 2, u64::from(SHN_XINDEX))],
        vec![
            (E64_SHSTRNDX, 2, u64::from(SHN_XINDEX)),
            (shoff + SH64_LINK, 4, shnum),
        ],
        // The name table reaching past the end of the address space.
        vec![(
            shoff + shstrndx as usize * SHDR64_SIZE + SH64_OFFSET,
            8,
            u64::MAX,
        )],
    ];
    let mut tally = Tally {
        ok: 0,
        errors: BTreeSet::new(),
    };
    for (i, edits) in cases.iter().enumerate() {
        let mut bytes = base.clone();
        for &(at, width, value) in edits {
            set(&mut bytes, at, width, value);
        }
        same(&bytes, &format!("header case {i}"), &mut tally);
    }
    assert!(tally.ok > 0);
    assert!(tally.errors.len() >= 8, "{:?}", tally.errors);
}

#[test]
fn read_object_matches_the_rust_reader_on_rebuilt_objects() {
    let objects = corpus_objects();
    let mut rng = Rng(0x0e1f_4ead);
    let mut tally = Tally {
        ok: 0,
        errors: BTreeSet::new(),
    };
    for i in 0..CASES {
        let (name, bytes) = &objects[rng.below(objects.len() as u64) as usize];
        let elf = mutate(&mut rng, decode(bytes));
        let rebuilt = encode(&elf);
        same(&rebuilt, &format!("case {i} from {name}"), &mut tally);
    }
    // Both outcomes are exercised, and the errors cover most of the
    // reader's checks.
    assert!(tally.ok > CASES / 10, "{} objects", tally.ok);
    assert!(tally.errors.len() >= 15, "{:?}", tally.errors);
}

#[test]
fn read_object_matches_the_rust_reader_on_scrambled_bytes() {
    let objects = corpus_objects();
    let mut rng = Rng(0x5c4a_b1ed);
    let mut tally = Tally {
        ok: 0,
        errors: BTreeSet::new(),
    };
    for i in 0..BYTE_CASES {
        let (name, bytes) = &objects[rng.below(objects.len() as u64) as usize];
        let base = if rng.chance(50) {
            encode(&mutate(&mut rng, decode(bytes)))
        } else {
            bytes.clone()
        };
        let scrambled = scramble(&mut rng, base);
        same(&scrambled, &format!("case {i} from {name}"), &mut tally);
    }
    assert!(tally.ok > 0, "{} objects", tally.ok);
    assert!(tally.errors.len() >= 15, "{:?}", tally.errors);
}

/// Interleaved (ABBA) timing of the two readers on the mitigator's object;
/// run with `--release -- --ignored --nocapture`.
#[test]
#[ignore]
fn read_object_abba() {
    const EPOCHS: usize = 30;
    const CALLS: usize = 200;
    let prog = vesper_ebpf::mitigator::build(&Default::default()).expect("mitigator");
    let bytes = write_object_reference(&prog).expect("object");
    let time = |f: &dyn Fn(&[u8]) -> Result<Program, ElfError>| {
        let t = std::time::Instant::now();
        for _ in 0..CALLS {
            std::hint::black_box(f(std::hint::black_box(&bytes)).expect("program"));
        }
        t.elapsed().as_secs_f64()
    };
    let mut ratios = Vec::with_capacity(EPOCHS);
    for _ in 0..EPOCHS {
        let a1 = time(&read_object_vesper);
        let b1 = time(&read_object_reference);
        let b2 = time(&read_object_reference);
        let a2 = time(&read_object_vesper);
        ratios.push((a1 + a2) / (b1 + b2));
    }
    ratios.sort_by(f64::total_cmp);
    println!(
        "read_object ABBA: median {:.3}x Rust (min {:.3}x, max {:.3}x, {EPOCHS} epochs)",
        ratios[EPOCHS / 2],
        ratios[0],
        ratios[EPOCHS - 1]
    );
}

/// Object symbols that all name one long string, which the reader used to
/// rescan to its NUL for every symbol.
const SHARED_NAME_SYMBOLS: usize = 20_000;
const SHARED_NAME_BYTES: usize = 1_000_000;
/// Far above the linear reader's time (well under a second), and below
/// the 20 billion byte scans that rescanning the name for each symbol takes
/// (about 11 seconds on a fast machine).
const SHARED_NAME_TIME_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

#[test]
fn many_symbols_sharing_one_long_name_read_in_linear_time() {
    let objects = corpus_objects();
    let (_, base) = &objects[0];
    let mut elf = decode(base);
    let s = symtab(&elf).expect("symtab");
    let strtab = elf.secs[s].link as usize - 1;
    let name = match &mut elf.secs[strtab].body {
        Body::Raw(bytes) => {
            let at = bytes.len() as u32;
            bytes.extend(std::iter::repeat_n(b'x', SHARED_NAME_BYTES));
            bytes.push(0);
            at
        }
        other => panic!("strtab body {other:?}"),
    };
    let Body::Syms(syms) = &mut elf.secs[s].body else {
        panic!("symtab body");
    };
    syms.extend(std::iter::repeat_n(
        Sym {
            name,
            info: STT_OBJECT,
            other: 0,
            shndx: SHN_ABS,
            value: 0,
            size: 0,
        },
        SHARED_NAME_SYMBOLS,
    ));
    let bytes = encode(&elf);
    let start = std::time::Instant::now();
    let port = read_object_vesper(&bytes);
    let took = start.elapsed();
    assert_eq!(port, read_object_reference(&bytes));
    assert!(took < SHARED_NAME_TIME_LIMIT, "took {took:?}");
}
