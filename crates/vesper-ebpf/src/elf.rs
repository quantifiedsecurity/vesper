//! BPF ELF emission and read-back. The writer ([`write_object`]) runs in
//! Vesper (`vesper/src/elf.ves`), laying the object out byte for byte as
//! the `object` crate does; the `object` crate's writer stays as
//! [`write_object_reference`] for the differential test and the seed
//! build. Reading an object back ([`read_object`]) also runs its ELF
//! container (header, sections, symbols, REL/RELA/CREL relocations) in
//! Vesper, with the `object` crate's reader kept as
//! [`read_object_reference`].
//!
//! The emitted relocatable object follows the layout libbpf and aya load:
//!
//! * one executable section per program, named after its program type
//!   (`xdp`, `tc`, `tracepoint/<category>/<event>`, `kprobe/<function>`),
//!   holding the instructions with `LD_IMM64` map immediates set
//!   to zero and an `R_BPF_64_64` relocation (in `.relxdp`) to the map's
//!   symbol for each;
//! * `license` with the NUL-terminated license string;
//! * `.maps` with one zero-filled BTF-defined map variable per map
//!   (`__uint(type, ...)`, `__uint(key_size, ...)`, ... members encoded,
//!   as clang does, as pointers to arrays whose length is the value);
//! * `.BTF` with the minimal type information describing `.maps`
//!   (`int`, the array and pointer types, one struct and `VAR` per map and
//!   the `.maps` `DATASEC`);
//! * for programs with subprograms, kfunc calls, CO-RE relocations or line
//!   info, a richer `.BTF` and a `.BTF.ext` instead ([`crate::btf_ext`]):
//!   one `FUNC` per subprogram (func info), line info, CO-RE relocation
//!   records with their local types, and extern `FUNC`s in `.ksyms` for
//!   kfuncs, whose call sites carry an `R_BPF_64_32` relocation against an
//!   undefined symbol of the kfunc's name (as clang emits for `__ksym`).
//!
//! Map definitions are read back from the BTF by [`read_object`], so the
//! round trip exercises the same information an external loader uses.

use crate::insn::{RawInsn, slots_from_bytes};
use crate::program::{MapDef, MapKind, Program, ProgramType};
use object::write::{Object, Relocation, SectionId, Symbol, SymbolId, SymbolSection};
use object::{
    Architecture, BinaryFormat, Endianness, Object as _, ObjectSection as _, ObjectSymbol as _,
    RelocationFlags, SectionKind, SymbolFlags, SymbolKind, SymbolScope,
};
use std::collections::HashMap;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ElfError {
    Write(String),
    Read(String),
    Malformed(String),
}

impl fmt::Display for ElfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ElfError::Write(m) => write!(f, "ELF write: {m}"),
            ElfError::Read(m) => write!(f, "ELF read: {m}"),
            ElfError::Malformed(m) => write!(f, "malformed BPF object: {m}"),
        }
    }
}

impl std::error::Error for ElfError {}

/// Section name for a program type (libbpf `SEC()` convention).
pub fn section_name(t: ProgramType) -> &'static str {
    #[cfg(vesper_port)]
    {
        const SECTION_NAMES: [&str; 4] = ["xdp", "classifier", "tracepoint", "kprobe"];
        let tag = match t {
            ProgramType::Xdp => SEC_XDP,
            ProgramType::SchedCls => SEC_SCHED_CLS,
            ProgramType::Tracepoint => SEC_TRACEPOINT,
            ProgramType::Kprobe => SEC_KPROBE,
        };
        let idx = crate::port_binding::elf_section_name_index(tag) as usize;
        SECTION_NAMES[idx]
    }
    #[cfg(not(vesper_port))]
    {
        section_name_reference(t)
    }
}

#[doc(hidden)]
pub fn section_name_reference(t: ProgramType) -> &'static str {
    match t {
        ProgramType::Xdp => "xdp",
        ProgramType::SchedCls => "classifier",
        ProgramType::Tracepoint => "tracepoint",
        ProgramType::Kprobe => "kprobe",
    }
}

/// The program section of `prog`: the type's name, then `/` and the
/// attach target when there is one (`kprobe/do_unlinkat`,
/// `tracepoint/syscalls/sys_enter_openat`).
pub fn program_section(prog: &Program) -> String {
    #[cfg(vesper_port)]
    {
        let code = match prog.prog_type {
            ProgramType::Xdp => SEC_XDP,
            ProgramType::SchedCls => SEC_SCHED_CLS,
            ProgramType::Tracepoint => SEC_TRACEPOINT,
            ProgramType::Kprobe => SEC_KPROBE,
        };
        let bytes = crate::port_binding::elf_program_section(code, prog.attach.as_bytes());
        String::from_utf8(bytes).expect("program_section produces valid UTF-8")
    }
    #[cfg(not(vesper_port))]
    {
        program_section_reference(prog)
    }
}

/// Rust reference `program_section`, kept for differential tests and
/// `#[cfg(not(vesper_port))]` builds.
pub fn program_section_reference(prog: &Program) -> String {
    if prog.attach.is_empty() {
        section_name(prog.prog_type).to_owned()
    } else {
        format!("{}/{}", section_name(prog.prog_type), prog.attach)
    }
}

#[cfg(vesper_port)]
const SEC_XDP: u64 = 0;
#[cfg(vesper_port)]
const SEC_SCHED_CLS: u64 = 1;
#[cfg(vesper_port)]
const SEC_TRACEPOINT: u64 = 2;
#[cfg(vesper_port)]
const SEC_KPROBE: u64 = 3;
#[cfg(vesper_port)]
const SEC_META_WORDS: usize = 2;

/// Program type and attach target of a program section name (libbpf
/// names, including the `classifier` and `tp` aliases).
pub fn parse_section(name: &str) -> Option<(ProgramType, String)> {
    #[cfg(vesper_port)]
    {
        let mut meta = [0u64; SEC_META_WORDS];
        if crate::port_binding::elf_parse_section(name.as_bytes(), &mut meta) == 0 {
            return None;
        }
        let t = match meta[0] {
            SEC_XDP => ProgramType::Xdp,
            SEC_SCHED_CLS => ProgramType::SchedCls,
            SEC_TRACEPOINT => ProgramType::Tracepoint,
            SEC_KPROBE => ProgramType::Kprobe,
            _ => return None,
        };
        let attach_start = meta[1] as usize;
        let attach = name.get(attach_start..).unwrap_or("").to_owned();
        Some((t, attach))
    }
    #[cfg(not(vesper_port))]
    {
        parse_section_reference(name)
    }
}

/// Rust reference `parse_section`, kept for differential tests and
/// `#[cfg(not(vesper_port))]` builds.
pub fn parse_section_reference(name: &str) -> Option<(ProgramType, String)> {
    let (head, attach) = match name.split_once('/') {
        Some((h, a)) => (h, a.to_owned()),
        None => (name, String::new()),
    };
    let t = match head {
        "xdp" => ProgramType::Xdp,
        "tc" | "classifier" => ProgramType::SchedCls,
        "tracepoint" | "tp" => ProgramType::Tracepoint,
        "kprobe" => ProgramType::Kprobe,
        _ => return None,
    };
    if t == ProgramType::Xdp && !attach.is_empty() {
        return None;
    }
    Some((t, attach))
}

// ---------------------------------------------------------------- BTF ---

const BTF_MAGIC: u16 = 0xeb9f;
const KIND_INT: u32 = 1;
const KIND_PTR: u32 = 2;
const KIND_ARRAY: u32 = 3;
const KIND_STRUCT: u32 = 4;
const KIND_VAR: u32 = 14;
const KIND_DATASEC: u32 = 15;
const BTF_INT_SIGNED: u32 = 1;
const VAR_GLOBAL_ALLOCATED: u32 = 1;

/// Fields of one BTF-defined map, in emission order.
#[doc(hidden)]
pub fn map_fields(m: &MapDef) -> Vec<(&'static str, u32)> {
    #[cfg(vesper_port)]
    {
        const MAX_MAP_FIELDS: usize = 5;
        const FIELD_PAIR_STRIDE: usize = 2;
        const FIELD_TYPE: u64 = 0;
        const FIELD_KEY_SIZE: u64 = 1;
        const FIELD_VALUE_SIZE: u64 = 2;
        const FIELD_MAX_ENTRIES: u64 = 3;
        const FIELD_MAP_FLAGS: u64 = 4;
        let mut buf = [0u64; MAX_MAP_FIELDS * FIELD_PAIR_STRIDE];
        let n = crate::port_binding::elf_map_fields(
            u64::from(m.kind.kernel_type()),
            m.kind == MapKind::RingBuf,
            u64::from(m.key_size),
            u64::from(m.value_size),
            u64::from(m.max_entries),
            u64::from(m.flags),
            &mut buf,
        ) as usize;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let base = i * FIELD_PAIR_STRIDE;
            let name = match buf[base] {
                FIELD_TYPE => "type",
                FIELD_KEY_SIZE => "key_size",
                FIELD_VALUE_SIZE => "value_size",
                FIELD_MAX_ENTRIES => "max_entries",
                FIELD_MAP_FLAGS => "map_flags",
                _ => unreachable!("unknown map field tag"),
            };
            out.push((name, buf[base + 1] as u32));
        }
        out
    }
    #[cfg(not(vesper_port))]
    {
        map_fields_reference(m)
    }
}

/// Rust reference `map_fields`, kept for differential tests and
/// `#[cfg(not(vesper_port))]` builds.
#[doc(hidden)]
pub fn map_fields_reference(m: &MapDef) -> Vec<(&'static str, u32)> {
    let mut f = vec![("type", m.kind.kernel_type())];
    if m.kind != MapKind::RingBuf {
        f.push(("key_size", m.key_size));
        f.push(("value_size", m.value_size));
    }
    f.push(("max_entries", m.max_entries));
    if m.flags != 0 {
        f.push(("map_flags", m.flags));
    }
    f
}

#[derive(Default)]
struct BtfBuilder {
    types: Vec<u8>,
    strings: Vec<u8>,
    str_index: HashMap<String, u32>,
    count: u32,
}

impl BtfBuilder {
    fn new() -> Self {
        let mut b = Self::default();
        b.strings.push(0);
        b
    }

    fn str(&mut self, s: &str) -> u32 {
        if s.is_empty() {
            return 0;
        }
        if let Some(&o) = self.str_index.get(s) {
            return o;
        }
        let o = self.strings.len() as u32;
        self.strings.extend_from_slice(s.as_bytes());
        self.strings.push(0);
        self.str_index.insert(s.to_owned(), o);
        o
    }

    fn u32(&mut self, v: u32) {
        self.types.extend_from_slice(&v.to_le_bytes());
    }

    fn header(&mut self, name: u32, kind: u32, vlen: u32, size_or_type: u32) -> u32 {
        self.u32(name);
        self.u32((kind << 24) | (vlen & 0xffff));
        self.u32(size_or_type);
        self.count += 1;
        self.count
    }

    fn finish(self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&BTF_MAGIC.to_le_bytes());
        out.push(1); // version
        out.push(0); // flags
        out.extend_from_slice(&24u32.to_le_bytes()); // hdr_len
        out.extend_from_slice(&0u32.to_le_bytes()); // type_off
        out.extend_from_slice(&(self.types.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.types.len() as u32).to_le_bytes()); // str_off
        out.extend_from_slice(&(self.strings.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.types);
        out.extend_from_slice(&self.strings);
        out
    }
}

/// Words per map in the Vesper writer's input (`vesper/src/elf.ves`):
/// name offset and length in the concatenated names, kernel type, key
/// size, value size, max entries, flags and the ring buffer flag.
#[cfg(vesper_port)]
const MAP_WORDS: usize = 8;

/// Minimal `.BTF` for the program's `.maps` section: backed by
/// [`maps_btf_vesper`] (`vesper/src/elf.ves`) when `vesper_port` is active.
pub fn maps_btf(maps: &[MapDef]) -> (Vec<u8>, Vec<u64>, u64) {
    #[cfg(vesper_port)]
    {
        maps_btf_vesper(maps)
    }
    #[cfg(not(vesper_port))]
    {
        maps_btf_reference(maps)
    }
}

/// The Vesper `.maps` BTF writer (`vesper/src/elf.ves`), for the
/// differential test and the ABBA run.
#[cfg(vesper_port)]
#[doc(hidden)]
pub fn maps_btf_vesper(maps: &[MapDef]) -> (Vec<u8>, Vec<u64>, u64) {
    let mut words = Vec::with_capacity(maps.len() * MAP_WORDS);
    let mut names = Vec::new();
    let mut offsets = Vec::with_capacity(maps.len());
    let mut at = 0u64;
    for m in maps {
        words.extend_from_slice(&[
            names.len() as u64,
            m.name.len() as u64,
            u64::from(m.kind.kernel_type()),
            u64::from(m.key_size),
            u64::from(m.value_size),
            u64::from(m.max_entries),
            u64::from(m.flags),
            u64::from(m.kind == MapKind::RingBuf),
        ]);
        names.extend_from_slice(m.name.as_bytes());
        offsets.push(at);
        at += u64::from(crate::btf_ext::MAP_FIELD_BYTES) * map_fields(m).len() as u64;
    }
    let blob = crate::port::ffi::elf_maps_btf(&words, &names);
    (blob, offsets, at)
}

/// The Rust `.maps` BTF writer.
#[doc(hidden)]
pub fn maps_btf_reference(maps: &[MapDef]) -> (Vec<u8>, Vec<u64>, u64) {
    let mut b = BtfBuilder::new();
    let int_name = b.str("int");
    let int = b.header(int_name, KIND_INT, 0, 4);
    b.u32((BTF_INT_SIGNED << 24) | 32);
    let mut ptr_for: HashMap<u32, u32> = HashMap::new();
    let mut offsets = Vec::new();
    let mut vars = Vec::new();
    let mut at = 0u64;
    for m in maps {
        let fields = map_fields(m);
        let mut member_types = Vec::new();
        for &(_, v) in &fields {
            let t = match ptr_for.get(&v) {
                Some(&t) => t,
                None => {
                    let arr = b.header(0, KIND_ARRAY, 0, 0);
                    b.u32(int);
                    b.u32(int);
                    b.u32(v);
                    let ptr = b.header(0, KIND_PTR, 0, arr);
                    ptr_for.insert(v, ptr);
                    ptr
                }
            };
            member_types.push(t);
        }
        let size = 8 * fields.len() as u32;
        let names: Vec<u32> = fields.iter().map(|(n, _)| b.str(n)).collect();
        let st = b.header(0, KIND_STRUCT, fields.len() as u32, size);
        for (i, (&n, &t)) in names.iter().zip(&member_types).enumerate() {
            b.u32(n);
            b.u32(t);
            b.u32(i as u32 * 64);
        }
        let vname = b.str(&m.name);
        let var = b.header(vname, KIND_VAR, 0, st);
        b.u32(VAR_GLOBAL_ALLOCATED);
        vars.push((var, at, size));
        offsets.push(at);
        at += size as u64;
    }
    if !vars.is_empty() {
        let sname = b.str(".maps");
        b.header(sname, KIND_DATASEC, vars.len() as u32, at as u32);
        for (t, off, size) in vars {
            b.u32(t);
            b.u32(off as u32);
            b.u32(size);
        }
    }
    (b.finish(), offsets, at)
}

/// Parse the `.maps` definitions back out of a `.BTF` blob. Returns
/// `(offset in .maps, def)` per map variable.
pub fn parse_maps_btf(btf: &[u8]) -> Result<Vec<(u64, MapDef)>, ElfError> {
    #[cfg(vesper_port)]
    {
        parse_maps_btf_vesper(btf)
    }
    #[cfg(not(vesper_port))]
    {
        parse_maps_btf_reference(btf)
    }
}

#[cfg(vesper_port)]
#[doc(hidden)]
pub fn parse_maps_btf_vesper(btf: &[u8]) -> Result<Vec<(u64, MapDef)>, ElfError> {
    const PARSE_MAP_WORDS: usize = 8;
    let bad = |m: &str| ElfError::Malformed(format!("BTF: {m}"));
    let mut words = Vec::new();
    let status = crate::port::ffi::elf_parse_maps_btf(btf, &mut words);
    if status != 0 {
        let msg = match status {
            1 => "bad header",
            2 => "truncated",
            3 => "section out of range",
            4 => "unsupported kind",
            5 => "type id out of range",
            6 => "datasec entry is not a VAR",
            7 => "map variable is not a struct",
            8 | 9 => "map member is not __uint()",
            10 => "map without type",
            11 => "invalid name",
            _ => "malformed BTF",
        };
        return Err(bad(msg));
    }
    let mut out = Vec::with_capacity(words.len() / PARSE_MAP_WORDS);
    for chunk in words.as_chunks::<PARSE_MAP_WORDS>().0 {
        let off = chunk[0];
        let name_start = chunk[1] as usize;
        let name_len = chunk[2] as usize;
        let name = std::str::from_utf8(&btf[name_start..name_start + name_len])
            .map_err(|_| bad("non-UTF-8 name"))?;
        let kind = MapKind::from_kernel_type(chunk[3] as u32)
            .ok_or_else(|| bad(&format!("unsupported map type {}", chunk[3])))?;
        let mut def = MapDef::new(
            name,
            kind,
            chunk[4] as u32,
            chunk[5] as u32,
            chunk[6] as u32,
        );
        def.flags = chunk[7] as u32;
        out.push((off, def));
    }
    Ok(out)
}

#[doc(hidden)]
pub fn parse_maps_btf_reference(btf: &[u8]) -> Result<Vec<(u64, MapDef)>, ElfError> {
    let bad = |m: &str| ElfError::Malformed(format!("BTF: {m}"));
    let rd = |b: &[u8], at: usize| -> Result<u32, ElfError> {
        b.get(at..at + 4)
            .map(|s| u32::from_le_bytes(s.try_into().expect("4 bytes")))
            .ok_or_else(|| bad("truncated"))
    };
    if btf.len() < 24 || u16::from_le_bytes([btf[0], btf[1]]) != BTF_MAGIC {
        return Err(bad("bad header"));
    }
    let hdr_len = rd(btf, 4)? as usize;
    let type_off = rd(btf, 8)? as usize;
    let type_len = rd(btf, 12)? as usize;
    let str_off = rd(btf, 16)? as usize;
    let str_len = rd(btf, 20)? as usize;
    let span = |o: usize, l: usize| -> Result<&[u8], ElfError> {
        let s = hdr_len.checked_add(o).ok_or_else(|| bad("overflow"))?;
        let e = s.checked_add(l).ok_or_else(|| bad("overflow"))?;
        btf.get(s..e).ok_or_else(|| bad("section out of range"))
    };
    let types = span(type_off, type_len)?;
    let strs = span(str_off, str_len)?;
    let name = |o: u32| -> Result<String, ElfError> {
        let s = strs.get(o as usize..).ok_or_else(|| bad("name offset"))?;
        let end = s
            .iter()
            .position(|&c| c == 0)
            .ok_or_else(|| bad("unterminated name"))?;
        String::from_utf8(s[..end].to_vec()).map_err(|_| bad("non-UTF-8 name"))
    };
    // type id -> (kind, name_off, size_or_type, extra words)
    struct T {
        kind: u32,
        name: u32,
        sot: u32,
        extra: Vec<u32>,
        vlen: u32,
    }
    let mut table: Vec<T> = vec![T {
        kind: 0,
        name: 0,
        sot: 0,
        extra: vec![],
        vlen: 0,
    }];
    let mut at = 0;
    while at < types.len() {
        let n = rd(types, at)?;
        let info = rd(types, at + 4)?;
        let sot = rd(types, at + 8)?;
        at += 12;
        let kind = (info >> 24) & 0x1f;
        let vlen = info & 0xffff;
        let words = match kind {
            KIND_INT | KIND_VAR => 1,
            KIND_PTR => 0,
            KIND_ARRAY => 3,
            KIND_STRUCT | KIND_DATASEC => 3 * vlen as usize,
            k => return Err(bad(&format!("unsupported kind {k}"))),
        };
        let mut extra = Vec::with_capacity(words);
        for _ in 0..words {
            extra.push(rd(types, at)?);
            at += 4;
        }
        table.push(T {
            kind,
            name: n,
            sot,
            extra,
            vlen,
        });
    }
    let get = |id: u32| {
        table
            .get(id as usize)
            .ok_or_else(|| bad("type id out of range"))
    };
    let mut out = Vec::new();
    for t in &table {
        if t.kind != KIND_DATASEC || name(t.name)? != ".maps" {
            continue;
        }
        for v in t.extra.chunks(3) {
            let (var_id, off) = (v[0], v[1] as u64);
            let var = get(var_id)?;
            if var.kind != KIND_VAR {
                return Err(bad("datasec entry is not a VAR"));
            }
            let st = get(var.sot)?;
            if st.kind != KIND_STRUCT {
                return Err(bad("map variable is not a struct"));
            }
            let mut def = MapDef::new(&name(var.name)?, MapKind::Hash, 0, 0, 0);
            let mut kind = None;
            for mem in st.extra.chunks(3).take(st.vlen as usize) {
                let ptr = get(mem[1])?;
                if ptr.kind != KIND_PTR {
                    return Err(bad("map member is not __uint()"));
                }
                let arr = get(ptr.sot)?;
                if arr.kind != KIND_ARRAY {
                    return Err(bad("map member is not __uint()"));
                }
                let val = arr.extra[2];
                match name(mem[0])?.as_str() {
                    "type" => {
                        kind = Some(
                            MapKind::from_kernel_type(val)
                                .ok_or_else(|| bad(&format!("unsupported map type {val}")))?,
                        )
                    }
                    "key_size" => def.key_size = val,
                    "value_size" => def.value_size = val,
                    "max_entries" => def.max_entries = val,
                    "map_flags" => def.flags = val,
                    other => return Err(bad(&format!("unsupported map member {other}"))),
                }
            }
            def.kind = kind.ok_or_else(|| bad("map without type"))?;
            out.push((off, def));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- ELF ---

/// Whether the object needs function BTF and `.BTF.ext`: subprograms,
/// kfunc calls, CO-RE relocations or line info.
pub fn needs_ext(prog: &Program) -> bool {
    #[cfg(vesper_port)]
    {
        let subprog_count = crate::btf::subprog_starts(prog).len() as u64;
        crate::port_binding::elf_needs_ext(
            prog.kfuncs.len() as u64,
            prog.core_relos.len() as u64,
            prog.lines.len() as u64,
            subprog_count,
        )
    }
    #[cfg(not(vesper_port))]
    {
        needs_ext_reference(prog)
    }
}

/// Rust reference `needs_ext`, kept for differential tests and
/// `#[cfg(not(vesper_port))]` builds.
pub fn needs_ext_reference(prog: &Program) -> bool {
    !prog.kfuncs.is_empty()
        || !prog.core_relos.is_empty()
        || !prog.lines.is_empty()
        || crate::btf::subprog_starts(prog).len() > 1
}

/// Emit a relocatable BPF ELF object for `prog`: backed by
/// [`write_object_vesper`] (`vesper/src/elf.ves`) when `vesper_port` is
/// active.
pub fn write_object(prog: &Program) -> Result<Vec<u8>, ElfError> {
    #[cfg(vesper_port)]
    {
        write_object_vesper(prog)
    }
    #[cfg(not(vesper_port))]
    {
        write_object_reference(prog)
    }
}

/// Header words of the Vesper writer's flattened program (`WO_*` in
/// `vesper/src/elf.ves`): the section name, license and program name as
/// byte ranges of the names, whether the object has a `.BTF.ext`, whether
/// building it failed, the `.maps` size and the record counts. The
/// records follow: per map its name, offset and member count; per named
/// function and per kfunc call its name and slot; per map relocation its
/// slot and map.
#[cfg(vesper_port)]
mod wo {
    pub const HEADER_WORDS: usize = 13;
    pub const ERR_WORDS: usize = 2;
    pub const ERR_CODE: usize = 0;
    pub const ERR_DETAIL: usize = 1;
    pub const ERR_MISSING_SLOT: u64 = 1;
    pub const ERR_EXT: u64 = 2;
    pub const ERR_MISSING_MAP: u64 = 3;
}

/// The Vesper ELF writer (`vesper/src/elf.ves`), for the differential test
/// and the ABBA run.
#[cfg(vesper_port)]
#[doc(hidden)]
pub fn write_object_vesper(prog: &Program) -> Result<Vec<u8>, ElfError> {
    let section = program_section(prog);
    let rich = needs_ext(prog);
    let mut ext_error = None;
    let (btf, ext, offsets, maps_size) = if rich {
        match crate::btf_ext::build(prog, &section) {
            Ok(e) => (e.btf, e.ext, e.map_offsets, e.maps_size),
            Err(e) => {
                ext_error = Some(e.to_string());
                (Vec::new(), Vec::new(), Vec::new(), 0)
            }
        }
    } else if prog.maps.is_empty() {
        (Vec::new(), Vec::new(), Vec::new(), 0)
    } else {
        let (btf, offsets, size) = maps_btf(&prog.maps);
        (btf, Vec::new(), offsets, size)
    };
    let mut strs: Vec<u8> = Vec::new();
    let mut name = |s: &str| -> [u64; 2] {
        let at = strs.len() as u64;
        strs.extend_from_slice(s.as_bytes());
        [at, s.len() as u64]
    };
    let maps: Vec<(&MapDef, &u64)> = prog.maps.iter().zip(&offsets).collect();
    let [section_at, section_len] = name(&section);
    let [license_at, license_len] = name(&prog.license);
    let [name_at, name_len] = name(&prog.name);
    let mut words = vec![
        section_at,
        section_len,
        license_at,
        license_len,
        name_at,
        name_len,
        u64::from(rich),
        u64::from(ext_error.is_some()),
        maps_size,
        maps.len() as u64,
        prog.functions.len() as u64,
        prog.kfuncs.len() as u64,
        prog.map_relocs.len() as u64,
    ];
    debug_assert_eq!(words.len(), wo::HEADER_WORDS);
    for (m, off) in &maps {
        words.extend_from_slice(&name(&m.name));
        words.extend_from_slice(&[**off, map_fields(m).len() as u64]);
    }
    for (n, e) in &prog.functions {
        words.extend_from_slice(&name(n));
        words.push(*e as u64);
    }
    for k in &prog.kfuncs {
        words.extend_from_slice(&name(&k.name));
        words.push(k.slot as u64);
    }
    for &(at, map) in &prog.map_relocs {
        words.extend_from_slice(&[at as u64, map as u64]);
    }
    let mut err = [0u64; wo::ERR_WORDS];
    let bytes =
        crate::port::ffi::elf_write_object(&prog.insns, &strs, &words, &btf, &ext, &mut err);
    let detail = err[wo::ERR_DETAIL];
    match err[wo::ERR_CODE] {
        wo::ERR_MISSING_SLOT => Err(ElfError::Write(format!(
            "relocation at missing slot {detail}"
        ))),
        wo::ERR_EXT => Err(ElfError::Write(ext_error.unwrap_or_default())),
        wo::ERR_MISSING_MAP => Err(ElfError::Write(format!(
            "relocation to missing map {detail}"
        ))),
        _ => Ok(bytes),
    }
}

/// The Rust ELF writer (the `object` crate's), kept for the differential
/// test and `#[cfg(not(vesper_port))]` builds.
#[doc(hidden)]
pub fn write_object_reference(prog: &Program) -> Result<Vec<u8>, ElfError> {
    let mut obj = Object::new(BinaryFormat::Elf, Architecture::Bpf, Endianness::Little);
    let text = obj.add_section(
        Vec::new(),
        program_section(prog).into_bytes(),
        SectionKind::Text,
    );
    // map immediates are zero in the object; the relocation names the map
    let mut insns: Vec<RawInsn> = prog.insns.clone();
    for &(at, _) in &prog.map_relocs {
        let slot = insns
            .get_mut(at)
            .ok_or_else(|| ElfError::Write(format!("relocation at missing slot {at}")))?;
        slot.imm = 0;
    }
    let code = crate::insn::slots_to_bytes(&insns);
    obj.set_section_data(text, code.clone(), 8);

    let license = obj.add_section(Vec::new(), b"license".to_vec(), SectionKind::Data);
    let mut lic = prog.license.clone().into_bytes();
    lic.push(0);
    obj.set_section_data(license, lic.clone(), 1);
    obj.add_symbol(Symbol {
        name: b"_license".to_vec(),
        value: 0,
        size: lic.len() as u64,
        kind: SymbolKind::Data,
        scope: SymbolScope::Dynamic,
        weak: false,
        section: SymbolSection::Section(license),
        flags: SymbolFlags::None,
    });

    let mut map_syms: Vec<SymbolId> = Vec::new();
    let rich = needs_ext(prog);
    let ext = if rich {
        Some(
            crate::btf_ext::build(prog, &program_section(prog))
                .map_err(|e| ElfError::Write(e.to_string()))?,
        )
    } else {
        None
    };
    if let Some(ext) = &ext {
        let btf_sec = obj.add_section(Vec::new(), b".BTF".to_vec(), SectionKind::Metadata);
        obj.set_section_data(btf_sec, ext.btf.clone(), 4);
        let ext_sec = obj.add_section(Vec::new(), b".BTF.ext".to_vec(), SectionKind::Metadata);
        obj.set_section_data(ext_sec, ext.ext.clone(), 4);
    }
    if !prog.maps.is_empty() {
        let (btf, offsets, size) = match &ext {
            Some(e) => (Vec::new(), e.map_offsets.clone(), e.maps_size),
            None => maps_btf(&prog.maps),
        };
        let maps: SectionId = obj.add_section(Vec::new(), b".maps".to_vec(), SectionKind::Data);
        obj.set_section_data(maps, vec![0u8; size as usize], 8);
        for (m, off) in prog.maps.iter().zip(&offsets) {
            let size = map_struct_size(map_fields(m).len());
            map_syms.push(obj.add_symbol(Symbol {
                name: m.name.as_bytes().to_vec(),
                value: *off,
                size,
                kind: SymbolKind::Data,
                scope: SymbolScope::Dynamic,
                weak: false,
                section: SymbolSection::Section(maps),
                flags: SymbolFlags::None,
            }));
        }
        if ext.is_none() {
            let btf_sec = obj.add_section(Vec::new(), b".BTF".to_vec(), SectionKind::Metadata);
            obj.set_section_data(btf_sec, btf, 4);
        }
    }

    // the entry function and named subprograms
    let mut entries: Vec<(String, usize)> = vec![(prog.name.clone(), 0)];
    for (n, e) in &prog.functions {
        if *e != 0 {
            entries.push((n.clone(), *e));
        }
    }
    entries.sort_by_key(|(_, e)| *e);
    let starts: Vec<u64> = entries.iter().map(|(_, e)| *e as u64).collect();
    let spans = subprog_symbol_spans(&starts, insns.len() as u64);
    for (i, (n, _)) in entries.iter().enumerate() {
        let (value, size) = spans[i];
        obj.add_symbol(Symbol {
            name: n.as_bytes().to_vec(),
            value,
            size,
            kind: SymbolKind::Text,
            scope: if subprog_is_global(i as u64) {
                SymbolScope::Dynamic
            } else {
                SymbolScope::Compilation
            },
            weak: false,
            section: SymbolSection::Section(text),
            flags: SymbolFlags::None,
        });
    }

    // kfunc calls: R_BPF_64_32 against an undefined global symbol
    let mut kfunc_syms: HashMap<&str, SymbolId> = HashMap::new();
    for k in &prog.kfuncs {
        let sym = *kfunc_syms.entry(k.name.as_str()).or_insert_with(|| {
            obj.add_symbol(Symbol {
                name: k.name.as_bytes().to_vec(),
                value: 0,
                size: 0,
                kind: SymbolKind::Text,
                scope: SymbolScope::Dynamic,
                weak: false,
                section: SymbolSection::Undefined,
                flags: SymbolFlags::None,
            })
        });
        obj.add_relocation(
            text,
            Relocation {
                offset: slot_byte_offset(k.slot),
                symbol: sym,
                addend: 0,
                flags: RelocationFlags::Elf {
                    r_type: object::elf::R_BPF_64_32,
                },
            },
        )
        .map_err(|e| ElfError::Write(e.to_string()))?;
    }
    for &(at, map) in &prog.map_relocs {
        let sym = *map_syms
            .get(map)
            .ok_or_else(|| ElfError::Write(format!("relocation to missing map {map}")))?;
        obj.add_relocation(
            text,
            Relocation {
                offset: slot_byte_offset(at),
                symbol: sym,
                addend: 0,
                flags: RelocationFlags::Elf {
                    r_type: object::elf::R_BPF_64_64,
                },
            },
        )
        .map_err(|e| ElfError::Write(e.to_string()))?;
    }
    obj.write().map_err(|e| ElfError::Write(e.to_string()))
}

/// Read a BPF object written by [`write_object`] (or by clang for the same
/// subset) back into a [`Program`]: the `xdp` section, its map relocations
/// resolved against the BTF `.maps` definitions, and the license. The ELF
/// container is read by [`read_object_vesper`] (`vesper/src/elf.ves`) when
/// `vesper_port` is active.
pub fn read_object(bytes: &[u8]) -> Result<Program, ElfError> {
    #[cfg(vesper_port)]
    {
        read_object_vesper(bytes)
    }
    #[cfg(not(vesper_port))]
    {
        read_object_reference(bytes)
    }
}

/// The table `elf_read_object_table` returns (vesper/src/elf.ves `RO_*`).
#[cfg(vesper_port)]
mod ro {
    pub const HEADER_WORDS: usize = 6;
    pub const ERR: usize = 0;
    pub const MACHINE: usize = 1;
    pub const SECTIONS: usize = 2;
    pub const SYMBOLS: usize = 3;
    pub const SEC_WORDS: usize = 9;
    pub const SEC_TYPE: usize = 0;
    pub const SEC_FLAGS: usize = 1;
    pub const SEC_NAME: usize = 2;
    pub const SEC_DATA: usize = 5;
    pub const SYM_WORDS: usize = 7;
    pub const SYM_NAME: usize = 0;
    pub const SYM_TYPE: usize = 3;
    pub const SYM_SECTION: usize = 4;
    pub const SYM_VALUE: usize = 5;
    pub const SYM_UNDEFINED: usize = 6;
    /// A name or data entry: status, offset, length.
    pub const RANGE_STATUS: usize = 0;
    pub const RANGE_AT: usize = 1;
    pub const RANGE_LEN: usize = 2;
    pub const GOOD: u64 = 0;
    pub const OK: u64 = 0;
    pub const REL_WORDS: usize = 3;
    pub const REL_OFFSET: usize = 0;
    pub const REL_SYMBOL: usize = 1;
    pub const REL_TYPE: usize = 2;
    pub const EM_BPF: u64 = 247;
    pub const SHT_PROGBITS: u64 = 1;
    pub const SHF_ALLOC: u64 = 0x2;
    pub const SHF_EXECINSTR: u64 = 0x4;
    pub const STT_FUNC: u64 = 2;
    pub const STT_GNU_IFUNC: u64 = 10;
    /// The `object` crate's message for each parse error code (index 0 is
    /// success).
    pub const MESSAGES: [&str; 22] = [
        "",
        "Could not read file magic",
        "Unknown file magic",
        "Unsupported file format",
        "Invalid ELF header size or alignment",
        "Unsupported ELF header",
        "Missing ELF section headers for e_phnum overflow",
        "Invalid ELF section header entry size",
        "Invalid ELF section header offset or size",
        "Invalid ELF program header entry size",
        "Invalid ELF program header size or alignment",
        "Invalid ELF section header offset/size/alignment",
        "Missing ELF e_shstrndx",
        "Invalid ELF e_shstrndx",
        "Invalid ELF shstrtab size",
        "Invalid ELF symbol table data",
        "Invalid ELF section index",
        "Invalid ELF string section type",
        "Invalid ELF string section offset or size",
        "Invalid ELF symtab_shndx data",
        "Invalid ELF sh_info for relocation section",
        "Unsupported ELF sh_info for relocation section",
    ];
    pub const SECTION_NAME_OFFSET: &str = "Invalid ELF section name offset";
    pub const SECTION_NAME_UTF8: &str = "Non UTF-8 ELF section name";
    pub const SECTION_DATA: &str = "Invalid ELF section size or offset";
    pub const SYMBOL_INDEX: &str = "Invalid ELF symbol index";
    pub const SYMBOL_NAME_OFFSET: &str = "Invalid ELF symbol name offset";
    pub const SYMBOL_NAME_UTF8: &str = "Non UTF-8 ELF symbol name";
}

/// An object as the Vesper reader lists it: its sections and symbols, with
/// names and data as ranges of `bytes`.
#[cfg(vesper_port)]
struct VesperElf<'a> {
    bytes: &'a [u8],
    table: Vec<u64>,
    sections: usize,
    symbols: usize,
}

#[cfg(vesper_port)]
impl<'a> VesperElf<'a> {
    fn word(&self, at: usize) -> u64 {
        self.table.get(at).copied().unwrap_or(0)
    }

    fn sec(&self, i: usize, field: usize) -> u64 {
        self.word(ro::HEADER_WORDS + i * ro::SEC_WORDS + field)
    }

    fn sym(&self, k: usize, field: usize) -> u64 {
        self.word(ro::HEADER_WORDS + self.sections * ro::SEC_WORDS + k * ro::SYM_WORDS + field)
    }

    /// The bytes of a name or data entry starting at table word `at`.
    fn range(&self, at: usize) -> Option<&'a [u8]> {
        if self.word(at + ro::RANGE_STATUS) != ro::GOOD {
            return None;
        }
        let len = self.word(at + ro::RANGE_LEN) as usize;
        if len == 0 {
            // `object` reads no bytes, wherever an empty range starts.
            return Some(&[]);
        }
        let start = self.word(at + ro::RANGE_AT) as usize;
        self.bytes.get(start..start + len)
    }

    fn sec_at(&self, i: usize, field: usize) -> usize {
        ro::HEADER_WORDS + i * ro::SEC_WORDS + field
    }

    fn sec_name_bytes(&self, i: usize) -> Option<&'a [u8]> {
        self.range(self.sec_at(i, ro::SEC_NAME))
    }

    fn sec_name(&self, i: usize) -> Result<&'a str, ElfError> {
        let n = self
            .sec_name_bytes(i)
            .ok_or_else(|| ElfError::Read(ro::SECTION_NAME_OFFSET.into()))?;
        std::str::from_utf8(n).map_err(|_| ElfError::Read(ro::SECTION_NAME_UTF8.into()))
    }

    fn sec_data(&self, i: usize) -> Result<&'a [u8], ElfError> {
        self.range(self.sec_at(i, ro::SEC_DATA))
            .ok_or_else(|| ElfError::Read(ro::SECTION_DATA.into()))
    }

    /// The first section, the null one included, whose name reads as
    /// `name`.
    fn by_name(&self, name: &[u8]) -> Option<usize> {
        (0..self.sections).find(|&i| self.sec_name_bytes(i) == Some(name))
    }

    fn is_text(&self, i: usize) -> bool {
        let flags = self.sec(i, ro::SEC_FLAGS);
        self.sec(i, ro::SEC_TYPE) == ro::SHT_PROGBITS
            && flags & ro::SHF_ALLOC != 0
            && flags & ro::SHF_EXECINSTR != 0
    }

    fn sym_name(&self, k: usize) -> Result<&'a str, ElfError> {
        let at =
            ro::HEADER_WORDS + self.sections * ro::SEC_WORDS + k * ro::SYM_WORDS + ro::SYM_NAME;
        let n = self
            .range(at)
            .ok_or_else(|| ElfError::Read(ro::SYMBOL_NAME_OFFSET.into()))?;
        std::str::from_utf8(n).map_err(|_| ElfError::Read(ro::SYMBOL_NAME_UTF8.into()))
    }

    /// The symbol's section index plus one, or 0 for none.
    fn sym_section(&self, k: usize) -> u64 {
        self.sym(k, ro::SYM_SECTION)
    }
}

// What `classify_reloc` says a relocation is: the tags that the Vesper
// port's `elf_classify_reloc` returns too.
const RELOC_CLASS_KFUNC: u64 = 0;
const RELOC_CLASS_MAP: u64 = 1;
const RELOC_CLASS_ERR_UNSUPPORTED_CALL: u64 = 2;
#[cfg(any(test, not(vesper_port)))]
const RELOC_CLASS_ERR_UNSUPPORTED_RELOC: u64 = 3;
const RELOC_CLASS_ERR_NON_MAP: u64 = 4;

/// [`read_object`] with the ELF container read by the Vesper port
/// (vesper/src/elf.ves `read_object_table`) in place of the `object` crate,
/// for the differential test and the ABBA run.
#[cfg(vesper_port)]
#[doc(hidden)]
pub fn read_object_vesper(bytes: &[u8]) -> Result<Program, ElfError> {
    let table = crate::port::ffi::elf_read_object_table(bytes);
    let err = table.get(ro::ERR).copied().unwrap_or(ro::OK);
    if err != ro::OK {
        let msg = ro::MESSAGES.get(err as usize).copied().unwrap_or("");
        return Err(ElfError::Read(msg.into()));
    }
    let sections = table.get(ro::SECTIONS).copied().unwrap_or(0) as usize;
    let symbols = table.get(ro::SYMBOLS).copied().unwrap_or(0) as usize;
    let file = VesperElf {
        bytes,
        table,
        sections,
        symbols,
    };
    if file.word(ro::MACHINE) != ro::EM_BPF {
        return Err(ElfError::Malformed("not a BPF object".into()));
    }
    let mut found = None;
    for i in 1..file.sections {
        if !file.is_text(i) {
            continue;
        }
        let n = file.sec_name(i)?;
        if let Some(t) = parse_section(n) {
            if found.is_some() {
                return Err(ElfError::Malformed("more than one program section".into()));
            }
            found = Some((i, t));
        }
    }
    let (text, (prog_type, attach)) =
        found.ok_or_else(|| ElfError::Malformed("no program section".into()))?;
    let code = file.sec_data(text)?;
    let mut insns = slots_from_bytes(code).map_err(|e| ElfError::Malformed(e.to_string()))?;
    let license = match file.by_name(b"license") {
        Some(s) => {
            let d = file.sec_data(s)?;
            let end = cstr_len(d);
            String::from_utf8(d[..end].to_vec())
                .map_err(|_| ElfError::Malformed("license is not UTF-8".into()))?
        }
        None => return Err(ElfError::Malformed("no license section".into())),
    };
    let mut maps: Vec<MapDef> = Vec::new();
    let mut map_at: Vec<u64> = Vec::new();
    let maps_index = file.by_name(b".maps");
    let text_name = file.sec_name(text)?.to_owned();
    let mut ext = crate::btf_ext::ObjectExt::default();
    let malformed = |e: crate::btf::BtfError| ElfError::Malformed(e.to_string());
    match (file.by_name(b".BTF"), file.by_name(b".BTF.ext")) {
        (Some(b), Some(x)) => {
            let d = file.sec_data(b)?;
            let btf = crate::btf::Btf::parse(d).map_err(malformed)?;
            for (off, def) in crate::btf_ext::maps_from_btf(&btf).map_err(malformed)? {
                map_at.push(off);
                maps.push(def);
            }
            let xd = file.sec_data(x)?;
            ext = crate::btf_ext::parse_ext(&btf, xd, &text_name).map_err(malformed)?;
        }
        (Some(b), None) => {
            let d = file.sec_data(b)?;
            for (off, def) in parse_maps_btf(d)? {
                map_at.push(off);
                maps.push(def);
            }
        }
        (None, Some(_)) => return Err(ElfError::Malformed(".BTF.ext without .BTF".into())),
        (None, None) => {}
    }
    let mut kfuncs = Vec::new();
    let mut map_relocs = Vec::new();
    // One relocation section at a time, so the first bad record stops the
    // read before later sections are decoded.
    let mut rel_section = text as u64;
    loop {
        rel_section = crate::port::ffi::elf_read_object_next_reloc(&file.table, rel_section);
        if rel_section == 0 {
            break;
        }
        let relocs =
            crate::port::ffi::elf_read_object_section_relocs(bytes, &file.table, rel_section);
        for rel in relocs.as_chunks::<{ ro::REL_WORDS }>().0 {
            let off = rel[ro::REL_OFFSET];
            let sym_index = rel[ro::REL_SYMBOL] as usize;
            let r_type = rel[ro::REL_TYPE] as u32;
            let sym = if sym_index == 0 {
                None
            } else if sym_index < file.symbols {
                Some(sym_index)
            } else {
                return Err(ElfError::Read(ro::SYMBOL_INDEX.into()));
            };
            let (has_symbol, sym_undefined, sym_in_maps) = match sym {
                Some(k) => (
                    true,
                    file.sym(k, ro::SYM_UNDEFINED) != 0,
                    maps_index.is_some_and(|m| file.sym_section(k) == m as u64 + 1),
                ),
                None => (false, false, false),
            };
            match classify_reloc(r_type, has_symbol, sym_undefined, sym_in_maps) {
                RELOC_CLASS_KFUNC => {
                    let k = sym.expect("kfunc reloc has symbol");
                    let slot = apply_reloc(&mut insns, off, true, 0)?;
                    kfuncs.push(crate::program::KfuncRef {
                        slot,
                        name: file.sym_name(k)?.to_owned(),
                    });
                }
                RELOC_CLASS_MAP => {
                    let k = sym.expect("map reloc has symbol");
                    let m = find_u64(&map_at, file.sym(k, ro::SYM_VALUE))
                        .ok_or_else(|| ElfError::Malformed("relocation to unknown map".into()))?;
                    let slot = apply_reloc(&mut insns, off, false, m)?;
                    map_relocs.push((slot, m));
                }
                RELOC_CLASS_ERR_UNSUPPORTED_CALL => {
                    return Err(ElfError::Malformed(format!(
                        "unsupported call relocation at {off}"
                    )));
                }
                RELOC_CLASS_ERR_NON_MAP => {
                    return Err(ElfError::Malformed("relocation to a non-map symbol".into()));
                }
                _ => {
                    if !has_symbol
                        && (r_type == object::elf::R_BPF_64_32
                            || r_type == object::elf::R_BPF_64_64)
                    {
                        return Err(ElfError::Malformed("relocation without symbol".into()));
                    }
                    return Err(ElfError::Malformed(format!(
                        "unsupported relocation at {off}"
                    )));
                }
            }
        }
    }
    map_relocs.sort_unstable();
    let mut name = String::new();
    let mut functions = Vec::new();
    for k in 1..file.symbols {
        let kind = file.sym(k, ro::SYM_TYPE);
        if file.sym_section(k) == text as u64 + 1
            && (kind == ro::STT_FUNC || kind == ro::STT_GNU_IFUNC)
        {
            let n = file.sym_name(k)?.to_owned();
            let address = file.sym(k, ro::SYM_VALUE);
            if subprog_is_global(address) {
                name = n;
            } else {
                functions.push((n, byte_offset_to_slot(address)));
            }
        }
    }
    functions.sort_by_key(|(_, e)| *e);
    kfuncs.sort_by_key(|k| k.slot);
    let mut prog = Program {
        name,
        prog_type,
        insns,
        maps,
        map_relocs,
        functions,
        license,
        attach,
        kfuncs,
        core_relos: ext.core_relos,
        lines: ext.lines,
    };
    // TYPE_ID_* immediates name types of the object's BTF; renumber them
    // for the BTF this crate emits for the program
    crate::btf_ext::assign_local_ids(&mut prog).map_err(|e| ElfError::Malformed(e.0))?;
    Ok(prog)
}

/// Rust reference [`read_object`] on the `object` crate's reader, kept for
/// the differential tests and `#[cfg(not(vesper_port))]` builds.
#[doc(hidden)]
pub fn read_object_reference(bytes: &[u8]) -> Result<Program, ElfError> {
    let file = object::File::parse(bytes).map_err(|e| ElfError::Read(e.to_string()))?;
    if file.architecture() != Architecture::Bpf {
        return Err(ElfError::Malformed("not a BPF object".into()));
    }
    let sec = |n: &str| file.section_by_name(n);
    let mut found = None;
    for s in file.sections() {
        if s.kind() != SectionKind::Text {
            continue;
        }
        let n = s.name().map_err(|e| ElfError::Read(e.to_string()))?;
        if let Some(t) = parse_section(n) {
            if found.is_some() {
                return Err(ElfError::Malformed("more than one program section".into()));
            }
            found = Some((s, t));
        }
    }
    let (text, (prog_type, attach)) =
        found.ok_or_else(|| ElfError::Malformed("no program section".into()))?;
    let code = text.data().map_err(|e| ElfError::Read(e.to_string()))?;
    let mut insns = slots_from_bytes(code).map_err(|e| ElfError::Malformed(e.to_string()))?;
    let license = match sec("license") {
        Some(s) => {
            let d = s.data().map_err(|e| ElfError::Read(e.to_string()))?;
            let end = cstr_len(d);
            String::from_utf8(d[..end].to_vec())
                .map_err(|_| ElfError::Malformed("license is not UTF-8".into()))?
        }
        None => return Err(ElfError::Malformed("no license section".into())),
    };
    let mut maps: Vec<MapDef> = Vec::new();
    let mut map_at: Vec<u64> = Vec::new();
    let maps_index = sec(".maps").map(|s| s.index());
    let text_name = text
        .name()
        .map_err(|e| ElfError::Read(e.to_string()))?
        .to_owned();
    let mut ext = crate::btf_ext::ObjectExt::default();
    let malformed = |e: crate::btf::BtfError| ElfError::Malformed(e.to_string());
    match (sec(".BTF"), sec(".BTF.ext")) {
        (Some(b), Some(x)) => {
            let d = b.data().map_err(|e| ElfError::Read(e.to_string()))?;
            let btf = crate::btf::Btf::parse(d).map_err(malformed)?;
            for (off, def) in crate::btf_ext::maps_from_btf(&btf).map_err(malformed)? {
                map_at.push(off);
                maps.push(def);
            }
            let xd = x.data().map_err(|e| ElfError::Read(e.to_string()))?;
            ext = crate::btf_ext::parse_ext(&btf, xd, &text_name).map_err(malformed)?;
        }
        (Some(b), None) => {
            let d = b.data().map_err(|e| ElfError::Read(e.to_string()))?;
            for (off, def) in parse_maps_btf(d)? {
                map_at.push(off);
                maps.push(def);
            }
        }
        (None, Some(_)) => return Err(ElfError::Malformed(".BTF.ext without .BTF".into())),
        (None, None) => {}
    }
    let mut kfuncs = Vec::new();
    let mut map_relocs = Vec::new();
    for (off, rel) in text.relocations() {
        let r_type = match rel.flags() {
            RelocationFlags::Elf { r_type } => r_type,
            _ => 0,
        };
        let sym_opt = match rel.target() {
            object::RelocationTarget::Symbol(si) => Some(
                file.symbol_by_index(si)
                    .map_err(|e| ElfError::Read(e.to_string()))?,
            ),
            _ => None,
        };
        let (has_symbol, sym_undefined, sym_in_maps) = match &sym_opt {
            Some(sym) => (
                true,
                sym.is_undefined(),
                sym.section_index() == maps_index && maps_index.is_some(),
            ),
            None => (false, false, false),
        };
        match classify_reloc(r_type, has_symbol, sym_undefined, sym_in_maps) {
            RELOC_CLASS_KFUNC => {
                let sym = sym_opt.expect("kfunc reloc has symbol");
                let slot = apply_reloc(&mut insns, off, true, 0)?;
                kfuncs.push(crate::program::KfuncRef {
                    slot,
                    name: sym
                        .name()
                        .map_err(|e| ElfError::Read(e.to_string()))?
                        .to_owned(),
                });
            }
            RELOC_CLASS_MAP => {
                let sym = sym_opt.expect("map reloc has symbol");
                let m = find_u64(&map_at, sym.address())
                    .ok_or_else(|| ElfError::Malformed("relocation to unknown map".into()))?;
                let slot = apply_reloc(&mut insns, off, false, m)?;
                map_relocs.push((slot, m));
            }
            RELOC_CLASS_ERR_UNSUPPORTED_CALL => {
                return Err(ElfError::Malformed(format!(
                    "unsupported call relocation at {off}"
                )));
            }
            RELOC_CLASS_ERR_NON_MAP => {
                return Err(ElfError::Malformed("relocation to a non-map symbol".into()));
            }
            _ => {
                if !has_symbol
                    && (r_type == object::elf::R_BPF_64_32 || r_type == object::elf::R_BPF_64_64)
                {
                    return Err(ElfError::Malformed("relocation without symbol".into()));
                }
                return Err(ElfError::Malformed(format!(
                    "unsupported relocation at {off}"
                )));
            }
        }
    }
    map_relocs.sort_unstable();
    let mut name = String::new();
    let mut functions = Vec::new();
    for s in file.symbols() {
        if s.section_index() == Some(text.index()) && s.kind() == SymbolKind::Text {
            let n = s
                .name()
                .map_err(|e| ElfError::Read(e.to_string()))?
                .to_owned();
            if subprog_is_global(s.address()) {
                name = n;
            } else {
                functions.push((n, byte_offset_to_slot(s.address())));
            }
        }
    }
    functions.sort_by_key(|(_, e)| *e);
    kfuncs.sort_by_key(|k| k.slot);
    let mut prog = Program {
        name,
        prog_type,
        insns,
        maps,
        map_relocs,
        functions,
        license,
        attach,
        kfuncs,
        core_relos: ext.core_relos,
        lines: ext.lines,
    };
    // TYPE_ID_* immediates name types of the object's BTF; renumber them
    // for the BTF this crate emits for the program
    crate::btf_ext::assign_local_ids(&mut prog).map_err(|e| ElfError::Malformed(e.0))?;
    Ok(prog)
}

const BPF_INSN_BYTES: u64 = 8;
#[cfg(any(test, not(vesper_port)))]
const OPCODE_CALL: u8 = 0x85;
#[cfg(any(test, not(vesper_port)))]
const OPCODE_LD_IMM64: u8 = 0x18;
#[cfg(vesper_port)]
const RELOC_KIND_KFUNC: u64 = 0;
#[cfg(vesper_port)]
const RELOC_KIND_MAP: u64 = 1;
#[cfg(vesper_port)]
const RELOC_OK: u64 = 0;
#[cfg(vesper_port)]
const RELOC_ERR_UNSUPPORTED_CALL: u64 = 1;
#[cfg(vesper_port)]
const RELOC_ERR_PAST_CODE: u64 = 2;
#[cfg(vesper_port)]
const RELOC_ERR_NOT_CALL: u64 = 3;
#[cfg(vesper_port)]
const RELOC_ERR_MISALIGNED: u64 = 4;
#[cfg(vesper_port)]
const RELOC_ERR_NOT_LD_IMM64: u64 = 5;

fn apply_reloc(
    insns: &mut [RawInsn],
    off: u64,
    is_kfunc: bool,
    map_idx: usize,
) -> Result<usize, ElfError> {
    #[cfg(vesper_port)]
    {
        let kind = if is_kfunc {
            RELOC_KIND_KFUNC
        } else {
            RELOC_KIND_MAP
        };
        let code = crate::port_binding::elf_apply_reloc(insns, off, kind, map_idx as u64);
        match code {
            RELOC_OK => Ok((off / BPF_INSN_BYTES) as usize),
            RELOC_ERR_UNSUPPORTED_CALL => Err(ElfError::Malformed(format!(
                "unsupported call relocation at {off}"
            ))),
            RELOC_ERR_PAST_CODE => Err(ElfError::Malformed("relocation past the code".into())),
            RELOC_ERR_NOT_CALL => Err(ElfError::Malformed("kfunc relocation on a non-call".into())),
            RELOC_ERR_MISALIGNED => Err(ElfError::Malformed("misaligned relocation".into())),
            RELOC_ERR_NOT_LD_IMM64 => Err(ElfError::Malformed(
                "map relocation on a non-ld_imm64".into(),
            )),
            _ => Err(ElfError::Malformed(format!("unknown reloc error {code}"))),
        }
    }
    #[cfg(not(vesper_port))]
    {
        apply_reloc_reference(insns, off, is_kfunc, map_idx)
    }
}

/// Rust reference `apply_reloc`, kept for differential tests and
/// `#[cfg(not(vesper_port))]` builds.
#[cfg(any(test, not(vesper_port)))]
fn apply_reloc_reference(
    insns: &mut [RawInsn],
    off: u64,
    is_kfunc: bool,
    map_idx: usize,
) -> Result<usize, ElfError> {
    use crate::insn::pseudo;
    if !off.is_multiple_of(BPF_INSN_BYTES) {
        return Err(ElfError::Malformed(if is_kfunc {
            format!("unsupported call relocation at {off}")
        } else {
            "misaligned relocation".into()
        }));
    }
    let slot = (off / BPF_INSN_BYTES) as usize;
    let s = insns
        .get_mut(slot)
        .ok_or_else(|| ElfError::Malformed("relocation past the code".into()))?;
    if is_kfunc {
        if s.code != OPCODE_CALL {
            return Err(ElfError::Malformed("kfunc relocation on a non-call".into()));
        }
        s.src = pseudo::KFUNC_CALL;
        s.imm = 0;
    } else {
        if s.code != OPCODE_LD_IMM64 {
            return Err(ElfError::Malformed(
                "map relocation on a non-ld_imm64".into(),
            ));
        }
        s.src = pseudo::MAP_FD;
        s.imm = map_idx as i32;
    }
    Ok(slot)
}

#[cfg(all(test, vesper_port))]
mod apply_reloc_differential {
    use super::*;

    fn sample_insns() -> Vec<RawInsn> {
        vec![
            RawInsn::new(OPCODE_CALL, 0, 0, 0, 0),
            RawInsn::new(OPCODE_LD_IMM64, 1, 0, 0, 0),
            RawInsn::new(0x00, 0, 0, 0, 0),
            RawInsn::new(0x95, 0, 0, 0, 0),
        ]
    }

    #[test]
    fn vesper_apply_reloc_matches_reference() {
        let cases = [
            (0_u64, true, 0_usize),
            (8, false, 3),
            (16, true, 0),
            (24, false, 0),
            (4, true, 0),
            (3, false, 1),
            (32, true, 0),
            (40, false, 2),
            (8, true, 0),
            (0, false, 7),
        ];
        for (off, is_kfunc, map_idx) in cases {
            let mut v_insns = sample_insns();
            let mut r_insns = sample_insns();
            let v_res = apply_reloc(&mut v_insns, off, is_kfunc, map_idx);
            let r_res = apply_reloc_reference(&mut r_insns, off, is_kfunc, map_idx);
            assert_eq!(v_res, r_res, "case ({off}, {is_kfunc}, {map_idx})");
            assert_eq!(v_insns, r_insns, "insns ({off}, {is_kfunc}, {map_idx})");
        }
    }

    #[test]
    #[ignore = "ABBA wall-clock benchmark; run with --ignored --nocapture"]
    fn abba_apply_reloc() {
        const ITERS: usize = 100_000;
        let mut insns = vec![
            RawInsn::new(OPCODE_CALL, 0, 0, 0, 0),
            RawInsn::new(OPCODE_LD_IMM64, 1, 0, 0, 0),
        ];
        let mut ratios = Vec::with_capacity(5);
        for round in 0..5 {
            let t_v0 = std::time::Instant::now();
            let mut acc_v = 0usize;
            for i in 0..ITERS {
                let is_kfunc = i % 2 == 0;
                let off = if is_kfunc { 0 } else { 8 };
                acc_v ^=
                    apply_reloc(std::hint::black_box(&mut insns), off, is_kfunc, i).unwrap_or(0);
            }
            let d_v = t_v0.elapsed().as_nanos();
            std::hint::black_box(acc_v);

            let t_r0 = std::time::Instant::now();
            let mut acc_r = 0usize;
            for i in 0..ITERS {
                let is_kfunc = i % 2 == 0;
                let off = if is_kfunc { 0 } else { 8 };
                acc_r ^= apply_reloc_reference(std::hint::black_box(&mut insns), off, is_kfunc, i)
                    .unwrap_or(0);
            }
            let d_r = t_r0.elapsed().as_nanos();
            std::hint::black_box(acc_r);

            let ratio = d_v as f64 / d_r.max(1) as f64;
            eprintln!("round {round}: vesper={d_v}ns rust={d_r}ns ratio={ratio:.3}x");
            ratios.push(ratio);
        }
        ratios.sort_by(|a, b| a.total_cmp(b));
        eprintln!("ABBA median={:.3}x", ratios[2]);
    }
}

#[cfg(vesper_port)]
const SYM_SPAN_STRIDE: usize = 2;

fn subprog_symbol_spans(starts: &[u64], insn_count: u64) -> Vec<(u64, u64)> {
    #[cfg(vesper_port)]
    {
        let mut out = vec![0u64; starts.len() * SYM_SPAN_STRIDE];
        crate::port_binding::elf_subprog_symbol_spans(starts, insn_count, &mut out);
        out.as_chunks::<SYM_SPAN_STRIDE>()
            .0
            .iter()
            .map(|c| (c[0], c[1]))
            .collect()
    }
    #[cfg(not(vesper_port))]
    {
        subprog_symbol_spans_reference(starts, insn_count)
    }
}

/// Rust reference `subprog_symbol_spans`, kept for differential tests and
/// `#[cfg(not(vesper_port))]` builds.
#[cfg(any(test, not(vesper_port)))]
fn subprog_symbol_spans_reference(starts: &[u64], insn_count: u64) -> Vec<(u64, u64)> {
    starts
        .iter()
        .enumerate()
        .map(|(i, &start)| {
            let end = starts.get(i + 1).copied().unwrap_or(insn_count);
            let len_slots = end.saturating_sub(start);
            (start * BPF_INSN_BYTES, len_slots * BPF_INSN_BYTES)
        })
        .collect()
}

#[cfg(all(test, vesper_port))]
mod subprog_symbol_spans_differential {
    use super::*;

    #[test]
    fn vesper_subprog_symbol_spans_match_reference() {
        let cases: [(&[u64], u64); 5] = [
            (&[], 0),
            (&[0], 10),
            (&[0, 4, 9], 15),
            (&[0, 2, 2, 7], 7),
            (&[0, 12], 8),
        ];
        for (starts, insn_count) in cases {
            assert_eq!(
                subprog_symbol_spans(starts, insn_count),
                subprog_symbol_spans_reference(starts, insn_count),
                "({starts:?}, {insn_count})"
            );
        }
    }

    #[test]
    #[ignore = "ABBA wall-clock benchmark; run with --ignored --nocapture"]
    fn abba_subprog_symbol_spans() {
        const ITERS: usize = 50_000;
        let starts = [0u64, 4, 11, 19, 27];
        let mut ratios = Vec::with_capacity(5);
        for round in 0..5 {
            let t_v0 = std::time::Instant::now();
            let mut acc_v = 0u64;
            for i in 0..ITERS {
                let s = subprog_symbol_spans(std::hint::black_box(&starts), 40 + (i as u64 & 7));
                acc_v ^= s[0].1;
            }
            let d_v = t_v0.elapsed().as_nanos();
            std::hint::black_box(acc_v);

            let t_r0 = std::time::Instant::now();
            let mut acc_r = 0u64;
            for i in 0..ITERS {
                let s = subprog_symbol_spans_reference(
                    std::hint::black_box(&starts),
                    40 + (i as u64 & 7),
                );
                acc_r ^= s[0].1;
            }
            let d_r = t_r0.elapsed().as_nanos();
            std::hint::black_box(acc_r);

            let ratio = d_v as f64 / d_r.max(1) as f64;
            eprintln!("round {round}: vesper={d_v}ns rust={d_r}ns ratio={ratio:.3}x");
            ratios.push(ratio);
        }
        ratios.sort_by(|a, b| a.total_cmp(b));
        eprintln!("ABBA median={:.3}x", ratios[2]);
    }
}

fn cstr_len(bytes: &[u8]) -> usize {
    #[cfg(vesper_port)]
    {
        crate::port_binding::elf_cstr_len(bytes) as usize
    }
    #[cfg(not(vesper_port))]
    {
        cstr_len_reference(bytes)
    }
}

#[cfg(any(test, not(vesper_port)))]
fn cstr_len_reference(bytes: &[u8]) -> usize {
    bytes.iter().position(|&c| c == 0).unwrap_or(bytes.len())
}

fn find_u64(hay: &[u64], needle: u64) -> Option<usize> {
    #[cfg(vesper_port)]
    {
        const IDX_OUT_WORDS: usize = 1;
        let mut idx_out = [0u64; IDX_OUT_WORDS];
        if crate::port_binding::elf_find_u64(hay, needle, &mut idx_out) {
            Some(idx_out[0] as usize)
        } else {
            None
        }
    }
    #[cfg(not(vesper_port))]
    {
        find_u64_reference(hay, needle)
    }
}

#[cfg(any(test, not(vesper_port)))]
fn find_u64_reference(hay: &[u64], needle: u64) -> Option<usize> {
    hay.iter().position(|&a| a == needle)
}

#[cfg(all(test, vesper_port))]
mod elf_scans_differential {
    use super::*;

    #[test]
    fn vesper_elf_scans_match_reference() {
        let cstr_cases: [&[u8]; 5] = [b"", b"\0", b"GPL\0extra", b"Dual BSD/GPL", b"abc\0\0"];
        for bytes in cstr_cases {
            assert_eq!(cstr_len(bytes), cstr_len_reference(bytes), "{bytes:?}");
        }

        let hay = [0u64, 16, 48, 96];
        for needle in [0u64, 16, 48, 96, 128] {
            assert_eq!(
                find_u64(&hay, needle),
                find_u64_reference(&hay, needle),
                "{needle}"
            );
        }
        assert_eq!(find_u64(&[], 0), find_u64_reference(&[], 0));
    }

    #[test]
    #[ignore = "ABBA wall-clock benchmark; run with --ignored --nocapture"]
    fn abba_elf_scans() {
        const ITERS: usize = 100_000;
        let lic = b"Dual BSD/GPL\0";
        let hay = [0u64, 16, 48, 96, 144];
        let mut ratios = Vec::with_capacity(5);
        for round in 0..5 {
            let t_v0 = std::time::Instant::now();
            let mut acc_v = 0usize;
            for i in 0..ITERS {
                acc_v ^= cstr_len(std::hint::black_box(lic));
                acc_v ^= find_u64(std::hint::black_box(&hay), (i as u64 & 3) * 48).unwrap_or(0);
            }
            let d_v = t_v0.elapsed().as_nanos();
            std::hint::black_box(acc_v);

            let t_r0 = std::time::Instant::now();
            let mut acc_r = 0usize;
            for i in 0..ITERS {
                acc_r ^= cstr_len_reference(std::hint::black_box(lic));
                acc_r ^= find_u64_reference(std::hint::black_box(&hay), (i as u64 & 3) * 48)
                    .unwrap_or(0);
            }
            let d_r = t_r0.elapsed().as_nanos();
            std::hint::black_box(acc_r);

            let ratio = d_v as f64 / d_r.max(1) as f64;
            eprintln!("round {round}: vesper={d_v}ns rust={d_r}ns ratio={ratio:.3}x");
            ratios.push(ratio);
        }
        ratios.sort_by(|a, b| a.total_cmp(b));
        eprintln!("ABBA median={:.3}x", ratios[2]);
    }
}

#[cfg(vesper_port)]
fn classify_reloc(r_type: u32, has_symbol: bool, sym_undefined: bool, sym_in_maps: bool) -> u64 {
    crate::port::ffi::elf_classify_reloc(u64::from(r_type), has_symbol, sym_undefined, sym_in_maps)
}

#[cfg(not(vesper_port))]
fn classify_reloc(r_type: u32, has_symbol: bool, sym_undefined: bool, sym_in_maps: bool) -> u64 {
    classify_reloc_reference(r_type, has_symbol, sym_undefined, sym_in_maps)
}

#[cfg(any(test, not(vesper_port)))]
fn classify_reloc_reference(
    r_type: u32,
    has_symbol: bool,
    sym_undefined: bool,
    sym_in_maps: bool,
) -> u64 {
    if r_type == object::elf::R_BPF_64_32 {
        if !has_symbol {
            return RELOC_CLASS_ERR_UNSUPPORTED_RELOC;
        }
        if !sym_undefined {
            return RELOC_CLASS_ERR_UNSUPPORTED_CALL;
        }
        return RELOC_CLASS_KFUNC;
    }
    if r_type != object::elf::R_BPF_64_64 || !has_symbol {
        return RELOC_CLASS_ERR_UNSUPPORTED_RELOC;
    }
    if !sym_in_maps {
        return RELOC_CLASS_ERR_NON_MAP;
    }
    RELOC_CLASS_MAP
}

#[cfg(all(test, vesper_port))]
mod classify_reloc_differential {
    use super::*;

    #[test]
    fn vesper_classify_reloc_matches_reference() {
        for r_type in [0u32, object::elf::R_BPF_64_64, object::elf::R_BPF_64_32, 99] {
            for has_symbol in [false, true] {
                for sym_undefined in [false, true] {
                    for sym_in_maps in [false, true] {
                        assert_eq!(
                            classify_reloc(r_type, has_symbol, sym_undefined, sym_in_maps),
                            classify_reloc_reference(
                                r_type,
                                has_symbol,
                                sym_undefined,
                                sym_in_maps
                            ),
                            "r_type={r_type}, has_symbol={has_symbol}, sym_undefined={sym_undefined}, sym_in_maps={sym_in_maps}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_classify_reloc() {
        const WARMUP: usize = 200;
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 7;
        let time = |f: &mut dyn FnMut()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let mut port = || {
            let _ =
                std::hint::black_box(classify_reloc(object::elf::R_BPF_64_64, true, false, true));
        };
        let mut rust = || {
            let _ = std::hint::black_box(classify_reloc_reference(
                object::elf::R_BPF_64_64,
                true,
                false,
                true,
            ));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (
                time(&mut port),
                time(&mut rust),
                time(&mut rust),
                time(&mut port),
            );
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "elf::classify_reloc port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(vesper_port)]
fn slot_byte_offset(slot: usize) -> u64 {
    crate::port::ffi::elf_slot_byte_offset(slot as u64)
}

#[cfg(not(vesper_port))]
fn slot_byte_offset(slot: usize) -> u64 {
    slot_byte_offset_reference(slot)
}

#[cfg(any(test, not(vesper_port)))]
fn slot_byte_offset_reference(slot: usize) -> u64 {
    (slot as u64).wrapping_mul(BPF_INSN_BYTES)
}

#[cfg(vesper_port)]
fn byte_offset_to_slot(addr: u64) -> usize {
    crate::port::ffi::elf_byte_offset_to_slot(addr) as usize
}

#[cfg(not(vesper_port))]
fn byte_offset_to_slot(addr: u64) -> usize {
    byte_offset_to_slot_reference(addr)
}

#[cfg(any(test, not(vesper_port)))]
fn byte_offset_to_slot_reference(addr: u64) -> usize {
    (addr / BPF_INSN_BYTES) as usize
}

#[cfg(all(test, vesper_port))]
mod slot_offset_differential {
    use super::*;

    #[test]
    fn vesper_slot_offset_matches_reference() {
        for slot in [0usize, 1, 7, 128, 65_535] {
            assert_eq!(
                slot_byte_offset(slot),
                slot_byte_offset_reference(slot),
                "slot={slot}"
            );
        }
        for addr in [0u64, 8, 16, 1024, 524_280] {
            assert_eq!(
                byte_offset_to_slot(addr),
                byte_offset_to_slot_reference(addr),
                "addr={addr}"
            );
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_slot_offset() {
        const WARMUP: usize = 200;
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 7;
        let time = |f: &mut dyn FnMut()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let mut port = || {
            let _ = std::hint::black_box((slot_byte_offset(12), byte_offset_to_slot(96)));
        };
        let mut rust = || {
            let _ = std::hint::black_box((
                slot_byte_offset_reference(12),
                byte_offset_to_slot_reference(96),
            ));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (
                time(&mut port),
                time(&mut rust),
                time(&mut rust),
                time(&mut port),
            );
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "elf::slot_offset port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(vesper_port)]
fn subprog_is_global(index_or_addr: u64) -> bool {
    crate::port::ffi::elf_subprog_is_global(index_or_addr)
}

#[cfg(not(vesper_port))]
fn subprog_is_global(index_or_addr: u64) -> bool {
    subprog_is_global_reference(index_or_addr)
}

#[cfg(any(test, not(vesper_port)))]
fn subprog_is_global_reference(index_or_addr: u64) -> bool {
    index_or_addr == 0
}

#[cfg(vesper_port)]
fn map_struct_size(field_count: usize) -> u64 {
    crate::port::ffi::elf_map_struct_size(field_count as u64)
}

#[cfg(not(vesper_port))]
fn map_struct_size(field_count: usize) -> u64 {
    map_struct_size_reference(field_count)
}

#[cfg(any(test, not(vesper_port)))]
fn map_struct_size_reference(field_count: usize) -> u64 {
    const MAP_FIELD_PTR_BYTES: u64 = 8;
    (field_count as u64).wrapping_mul(MAP_FIELD_PTR_BYTES)
}

#[cfg(all(test, vesper_port))]
mod subprog_scope_and_map_size_differential {
    use super::*;

    #[test]
    fn vesper_subprog_scope_and_map_size_match_reference() {
        for v in [0u64, 1, 8, 64, u64::MAX] {
            assert_eq!(
                subprog_is_global(v),
                subprog_is_global_reference(v),
                "v={v}"
            );
        }
        for count in [0usize, 1, 4, 5, 16] {
            assert_eq!(
                map_struct_size(count),
                map_struct_size_reference(count),
                "count={count}"
            );
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_subprog_scope_and_map_size() {
        const WARMUP: usize = 200;
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 7;
        let time = |f: &mut dyn FnMut()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let mut port = || {
            let _ = std::hint::black_box((subprog_is_global(1), map_struct_size(5)));
        };
        let mut rust = || {
            let _ = std::hint::black_box((
                subprog_is_global_reference(1),
                map_struct_size_reference(5),
            ));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (
                time(&mut port),
                time(&mut rust),
                time(&mut rust),
                time(&mut port),
            );
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "elf::subprog_scope+map_size port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}
