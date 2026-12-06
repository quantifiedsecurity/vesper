//! Object BTF for programs that need more than map definitions: the
//! `.BTF` of an emitted object (maps, one `FUNC` per subprogram, extern
//! `FUNC`s for kfuncs in a `.ksyms` `DATASEC`, the local types of CO-RE
//! relocations) and its `.BTF.ext` (func info, line info and CO-RE
//! relocation records), plus the reader for both.
//!
//! Layout of `.BTF.ext` (`struct btf_ext_header`, version 1): a 32-byte
//! header with the offset and length of the func-info, line-info and
//! CO-RE-relocation subsections (relative to the end of the header); each
//! subsection is a record size followed by one block per program section
//! (section name offset into the `.BTF` strings, record count, records).
//! Instruction offsets in the records are in bytes.
//!
//! [`parse_ext`], [`local_type`] and [`maps_from_btf`] run in Vesper
//! (`vesper/src/btf_ext.ves`); their frozen Rust bodies live in the seed
//! copy (`seed/src/engine/btf_ext.rs`) until Stage 2. The writer
//! ([`build`]) stays here with the BTF builder.

use crate::btf::{
    BTF_MAGIC, BTF_VERSION, Btf, BtfBuilder, BtfError, FUNC_EXTERN, FuncInfo, VAR_GLOBAL_ALLOCATED,
    VOID_TYPE, add_func_types,
};
use crate::core::{CoreKind, CoreRelo, CoreSpec, LocalType};
use crate::insn::RawInsn;
use crate::program::{LineInfo, MapDef, MapKind, Program};
use std::collections::HashMap;

const EXT_HDR_LEN: u32 = 32;
/// `bpf_line_info.line_col`: line in the high 22 bits, column in the low 10.
#[cfg(any(test, not(vesper_port)))]
const LINE_COL_SHIFT: u32 = 10;
#[cfg(any(test, not(vesper_port)))]
const LINE_COL_MASK: u32 = 0x3ff;
const LINE_REC_SIZE: u32 = 16;
const CORE_REC_SIZE: u32 = 16;
/// A record word: every `.BTF.ext` record is a run of `u32`s.
const REC_WORD: u32 = size_of::<u32>() as u32;
/// Index of the local type id in a CO-RE record (see
/// [`ObjectBtf::core_records`]).
const CORE_REC_TYPE_ID: usize = 1;
/// Size of one `__uint()` member of a BTF-defined map: a pointer.
pub(crate) const MAP_FIELD_BYTES: u32 = crate::btf::PTR_SIZE;

/// The port's `btf_ext_maps_from_btf` result: the status, the error code
/// and its detail, or from `MAPS_AT` one record per map (offset in
/// `.maps`, name, kernel type, key size, value size, max entries, flags).
const MAPS_ERROR_CODE_AT: usize = 1;
const MAPS_ERROR_DETAIL_AT: usize = 2;
const MAPS_AT: usize = 2;
const MAP_RECORD_WORDS: usize = 7;

fn bad(m: impl Into<String>) -> BtfError {
    BtfError(m.into())
}

/// `.BTF` and `.BTF.ext` of one program section.
#[derive(Clone, Debug)]
pub struct ObjectBtf {
    pub btf: Vec<u8>,
    pub ext: Vec<u8>,
    /// Byte offset of each map in `.maps`.
    pub map_offsets: Vec<u64>,
    pub maps_size: u64,
    /// The func-info records (instruction offsets in slots).
    pub func_info: Vec<FuncInfo>,
    /// Line-info records `[insn byte offset, file, line text, line << 10 | col]`.
    pub line_records: Vec<[u32; 4]>,
    /// CO-RE records `[insn byte offset, local type id, access string, kind]`.
    pub core_records: Vec<[u32; 4]>,
}

/// The `__uint()` members of a BTF-defined map.
pub(crate) fn map_fields(m: &MapDef) -> Vec<(&'static str, u32)> {
    crate::elf::map_fields(m)
}

struct Types<'a> {
    b: &'a mut BtfBuilder,
    cache: HashMap<LocalType, u32>,
    u32_index: Option<u32>,
}

impl Types<'_> {
    fn index_type(&mut self) -> u32 {
        if let Some(t) = self.u32_index {
            return t;
        }
        let t = self
            .b
            .int("__ARRAY_SIZE_TYPE__", size_of::<u32>() as u32, false);
        self.u32_index = Some(t);
        t
    }

    fn local(&mut self, t: &LocalType) -> u32 {
        if let Some(&id) = self.cache.get(t) {
            return id;
        }
        let id = match t {
            LocalType::Void => 0,
            LocalType::Int { name, size, signed } => self.b.int(name, *size, *signed),
            LocalType::Ptr(to) => {
                let to = self.local(to);
                self.b.ptr(to)
            }
            LocalType::Array { elem, len } => {
                let e = self.local(elem);
                let i = self.index_type();
                self.b.array(e, i, *len)
            }
            LocalType::Struct {
                name,
                union,
                size,
                members,
            } => {
                let tys: Vec<u32> = members.iter().map(|m| self.local(&m.ty)).collect();
                if members.iter().any(|m| m.bitfield.is_some()) {
                    let ms: Vec<(&str, u32, u32, u32)> = members
                        .iter()
                        .zip(&tys)
                        .map(|(m, &t)| match m.bitfield {
                            Some(bf) => (m.name.as_str(), t, bf.bit_offset, bf.bits),
                            None => (m.name.as_str(), t, m.offset * u8::BITS, 0),
                        })
                        .collect();
                    self.b.aggregate_bits(name, *union, *size, &ms)
                } else {
                    let ms: Vec<(&str, u32, u32)> = members
                        .iter()
                        .zip(&tys)
                        .map(|(m, &t)| (m.name.as_str(), t, m.offset * u8::BITS))
                        .collect();
                    self.b.structure(name, *union, *size, &ms)
                }
            }
            LocalType::Enum { name, size, values } => {
                let vs: Vec<(&str, i64)> = values.iter().map(|(n, v)| (n.as_str(), *v)).collect();
                self.b.enumeration(name, *size, &vs)
            }
        };
        self.cache.insert(t.clone(), id);
        id
    }
}

/// A subsection of records of `rec_size` bytes, each the first words of
/// an entry of `records`.
fn subsection(rec_size: u32, sec_name: u32, records: &[[u32; 4]]) -> Vec<u8> {
    let words = (rec_size / REC_WORD) as usize;
    let mut out = Vec::new();
    out.extend_from_slice(&rec_size.to_le_bytes());
    if !records.is_empty() {
        out.extend_from_slice(&sec_name.to_le_bytes());
        out.extend_from_slice(&(records.len() as u32).to_le_bytes());
        for r in records {
            for w in &r[..words] {
                out.extend_from_slice(&w.to_le_bytes());
            }
        }
    }
    out
}

/// Rust reference `.BTF.ext` binary encoder, kept for differential tests and
/// `#[cfg(not(vesper_port))]` builds.
pub fn build_ext_reference(
    sec: u32,
    fi: &[[u32; 4]],
    lines: &[[u32; 4]],
    core: &[[u32; 4]],
) -> Vec<u8> {
    let f = subsection(FuncInfo::REC_SIZE, sec, fi);
    let l = subsection(LINE_REC_SIZE, sec, lines);
    let c = subsection(CORE_REC_SIZE, sec, core);
    let mut ext = Vec::new();
    ext.extend_from_slice(&BTF_MAGIC.to_le_bytes());
    ext.push(BTF_VERSION);
    ext.push(0); // flags
    let mut off = 0u32;
    ext.extend_from_slice(&EXT_HDR_LEN.to_le_bytes());
    for part in [&f, &l, &c] {
        ext.extend_from_slice(&off.to_le_bytes());
        ext.extend_from_slice(&(part.len() as u32).to_le_bytes());
        off += part.len() as u32;
    }
    for part in [f, l, c] {
        ext.extend_from_slice(&part);
    }
    ext
}

#[cfg(vesper_port)]
fn build_ext_vesper(sec: u32, fi: &[[u32; 4]], lines: &[[u32; 4]], core: &[[u32; 4]]) -> Vec<u8> {
    let fi_words: Vec<u64> = fi.iter().flatten().map(|&w| u64::from(w)).collect();
    let line_words: Vec<u64> = lines.iter().flatten().map(|&w| u64::from(w)).collect();
    let core_words: Vec<u64> = core.iter().flatten().map(|&w| u64::from(w)).collect();
    crate::port_binding::btf_ext_build_ext(u64::from(sec), &fi_words, &line_words, &core_words)
}

/// Encode `.BTF.ext` bytes from section name offset and record tables.
pub fn build_ext(sec: u32, fi: &[[u32; 4]], lines: &[[u32; 4]], core: &[[u32; 4]]) -> Vec<u8> {
    #[cfg(vesper_port)]
    {
        build_ext_vesper(sec, fi, lines, core)
    }
    #[cfg(not(vesper_port))]
    {
        build_ext_reference(sec, fi, lines, core)
    }
}

/// Build the object BTF of `prog`, whose code lives in section `section`.
pub fn build(prog: &Program, section: &str) -> Result<ObjectBtf, BtfError> {
    let mut b = BtfBuilder::new();
    // maps, encoded as clang encodes `__uint(name, value)` members
    let int = b.int("int", size_of::<i32>() as u32, true);
    let mut ptr_for: HashMap<u32, u32> = HashMap::new();
    let mut map_offsets = Vec::new();
    let mut vars = Vec::new();
    let mut at = 0u64;
    for m in &prog.maps {
        let fields = map_fields(m);
        let mut members = Vec::new();
        for (i, &(n, v)) in fields.iter().enumerate() {
            let t = match ptr_for.get(&v) {
                Some(&t) => t,
                None => {
                    let arr = b.array(int, int, v);
                    let p = b.ptr(arr);
                    ptr_for.insert(v, p);
                    p
                }
            };
            members.push((n, t, i as u32 * MAP_FIELD_BYTES * u8::BITS));
        }
        let size = MAP_FIELD_BYTES * fields.len() as u32;
        let st = b.structure("", false, size, &members);
        let var = b.var(&m.name, st, VAR_GLOBAL_ALLOCATED);
        vars.push((var, at as u32, size));
        map_offsets.push(at);
        at += size as u64;
    }
    if !vars.is_empty() {
        b.datasec(".maps", at as u32, &vars);
    }
    let func_info = add_func_types(&mut b, prog);
    // kfunc externs: `extern void name(void) __ksym;`
    let mut kfunc_names: Vec<&str> = prog.kfuncs.iter().map(|k| k.name.as_str()).collect();
    kfunc_names.sort_unstable();
    kfunc_names.dedup();
    if !kfunc_names.is_empty() {
        let proto = b.func_proto(VOID_TYPE, &[]);
        let ks: Vec<(u32, u32, u32)> = kfunc_names
            .iter()
            .map(|n| (b.func(n, proto, FUNC_EXTERN), 0, 0))
            .collect();
        b.datasec(".ksyms", 0, &ks);
    }
    // CO-RE local types and records
    let mut core = Vec::new();
    {
        let mut t = Types {
            b: &mut b,
            cache: HashMap::new(),
            u32_index: None,
        };
        for r in &prog.core_relos {
            let root = t.local(&r.spec.root);
            let access = t.b.str(&r.spec.access_string());
            core.push([
                (r.slot * RawInsn::SIZE) as u32,
                root,
                access,
                r.spec.kind.code(),
            ]);
        }
    }
    let mut lines = Vec::new();
    for l in &prog.lines {
        let Some(line_col) = pack_line(l.line, l.col) else {
            return Err(bad(format!("line info {}:{} out of range", l.line, l.col)));
        };
        lines.push([
            (l.slot * RawInsn::SIZE) as u32,
            b.str(&l.file),
            b.str(&l.text),
            line_col,
        ]);
    }
    let sec = b.str(section);
    let fi: Vec<[u32; 4]> = func_info
        .iter()
        .map(|f| [f.insn_off * RawInsn::SIZE as u32, f.type_id, 0, 0])
        .collect();
    let ext = build_ext(sec, &fi, &lines, &core);
    Ok(ObjectBtf {
        btf: b.finish(),
        ext,
        map_offsets,
        maps_size: at,
        func_info,
        line_records: lines,
        core_records: core,
    })
}

/// The object-BTF type id of each CO-RE relocation's root type, in
/// [`Program::core_relos`] order: what `TYPE_ID_LOCAL` evaluates to and
/// what a `TYPE_ID_*` instruction holds before relocation.
pub fn local_root_ids(prog: &Program) -> Result<Vec<u32>, BtfError> {
    // the ids do not depend on the section name
    let section = crate::elf::section_name(crate::program::ProgramType::Xdp);
    Ok(build(prog, section)?
        .core_records
        .iter()
        .map(|r| r[CORE_REC_TYPE_ID])
        .collect())
}

/// Write each `TYPE_ID_*` relocation's local id ([`local_root_ids`]) into
/// its instruction, so the program agrees with the BTF this crate emits
/// for it. Used by `Asm::finish` and when reading an object, whose own BTF
/// may number its types differently.
pub(crate) fn assign_local_ids(prog: &mut Program) -> Result<(), BtfError> {
    if !prog.core_relos.iter().any(|r| r.spec.kind.needs_local_id()) {
        return Ok(());
    }
    let ids = local_root_ids(prog)?;
    for (r, id) in prog.core_relos.iter().zip(ids) {
        if r.spec.kind.needs_local_id() {
            let i = prog
                .insns
                .get_mut(r.slot)
                .ok_or_else(|| bad(format!("CO-RE relocation past the end at {}", r.slot)))?;
            i.imm = id as i32;
        }
    }
    Ok(())
}

/// What [`parse_ext`] reads back from `.BTF.ext` for one section.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObjectExt {
    /// (BTF function name, entry slot), sorted by slot.
    pub functions: Vec<(String, usize)>,
    pub lines: Vec<LineInfo>,
    pub core_relos: Vec<CoreRelo>,
}

/// Parse the `.BTF.ext` records of `section` against the object's `.BTF`.
pub fn parse_ext(btf: &Btf, ext: &[u8], section: &str) -> Result<ObjectExt, BtfError> {
    let w = crate::port::ffi::btf_ext_parse(
        &btf.table,
        &btf.index,
        btf.strings(),
        ext,
        section.as_bytes(),
    );
    if w[0] == crate::port::RESULT_ERR {
        return Err(port::error(btf, &w));
    }
    let mut out = ObjectExt::default();
    let mut r = crate::port::RESULT_PAYLOAD_AT;
    let mut next = || {
        r += 1;
        w[r - 1]
    };
    for _ in 0..next() {
        let name = btf.name(next() as u32).to_owned();
        out.functions.push((name, next() as usize));
    }
    for _ in 0..next() {
        let slot = next() as usize;
        let file = btf.name(next() as u32).to_owned();
        let text = btf.name(next() as u32).to_owned();
        let line = next() as u32;
        let col = next() as u32;
        out.lines.push(LineInfo {
            slot,
            file,
            text,
            line,
            col,
        });
    }
    for _ in 0..next() {
        let slot = next() as usize;
        let kind = CoreKind::from_code(next() as u32).expect("the port checked the kind");
        let access = (0..next()).map(|_| next() as u32).collect();
        let tree: Vec<u64> = (0..next()).map(|_| next()).collect();
        out.core_relos.push(CoreRelo {
            slot,
            spec: CoreSpec {
                kind,
                root: port::local(btf, &tree, &mut 0),
                access,
            },
        });
    }
    Ok(out)
}

/// Convert an object BTF type back into a [`LocalType`].
pub fn local_type(btf: &Btf, id: u32) -> Result<LocalType, BtfError> {
    let w = crate::port::ffi::btf_ext_local_type(&btf.table, &btf.index, id.into());
    if w[0] == crate::port::RESULT_ERR {
        return Err(port::error(btf, &w));
    }
    Ok(port::local(
        btf,
        &w[crate::port::RESULT_PAYLOAD_AT..],
        &mut 0,
    ))
}

/// Map definitions (offset in `.maps`, definition) from an object's BTF.
pub fn maps_from_btf(btf: &Btf) -> Result<Vec<(u64, MapDef)>, BtfError> {
    let w = crate::port::ffi::btf_ext_maps_from_btf(&btf.table, &btf.index, btf.strings());
    if w[0] == crate::port::RESULT_ERR {
        let detail = || w[MAPS_ERROR_DETAIL_AT];
        return Err(match w[MAPS_ERROR_CODE_AT] {
            1 => bad(".maps entry is not a VAR"),
            2 => bad("map is not a struct"),
            3 => bad("map member is not __uint()"),
            4 => bad(format!("unsupported map type {}", detail())),
            5 => bad(format!(
                "unsupported map member {}",
                btf.name(detail() as u32)
            )),
            _ => bad("map without type"),
        });
    }
    Ok(w[MAPS_AT..]
        .as_chunks::<MAP_RECORD_WORDS>()
        .0
        .iter()
        .map(
            |&[offset, name, kind, key_size, value_size, max_entries, flags]| {
                let mut def = MapDef::new(
                    btf.name(name as u32),
                    MapKind::from_kernel_type(kind as u32).expect("the port checked the type"),
                    key_size as u32,
                    value_size as u32,
                    max_entries as u32,
                );
                def.flags = flags as u32;
                (offset, def)
            },
        )
        .collect())
}

/// The decoding of `@vesper/ebpf` results (module
/// `btf_ext.ves`).
mod port {
    use super::bad;
    use crate::btf::{Btf, BtfError};
    use crate::core::tree;
    use crate::core::{Bitfield, LocalMember, LocalType};

    /// The local type tree at `w[*at..]` in the layout of [`tree`], with
    /// each name one offset into `btf` (its second word unused).
    pub(super) fn local(btf: &Btf, w: &[u64], at: &mut usize) -> LocalType {
        let [tag, name, _, size, flag, count]: [u64; tree::NODE_WORDS] = w
            [*at..*at + tree::NODE_WORDS]
            .try_into()
            .expect("a whole node");
        *at += tree::NODE_WORDS;
        let name = btf.name(name as u32).to_owned();
        match tag {
            tree::VOID => LocalType::Void,
            tree::INT => LocalType::Int {
                name,
                size: size as u32,
                signed: flag != 0,
            },
            tree::PTR => LocalType::Ptr(Box::new(local(btf, w, at))),
            tree::ARRAY => LocalType::Array {
                len: count as u32,
                elem: Box::new(local(btf, w, at)),
            },
            tree::STRUCT => {
                let mut members = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    let [name, _, offset, is_bitfield, bit_offset, bits]: [u64;
                        tree::MEMBER_WORDS] = w[*at..*at + tree::MEMBER_WORDS]
                        .try_into()
                        .expect("a whole member");
                    *at += tree::MEMBER_WORDS;
                    members.push(LocalMember {
                        name: btf.name(name as u32).to_owned(),
                        offset: offset as u32,
                        bitfield: (is_bitfield != 0).then_some(Bitfield {
                            bit_offset: bit_offset as u32,
                            bits: bits as u32,
                        }),
                        ty: local(btf, w, at),
                    });
                }
                LocalType::Struct {
                    name,
                    union: flag != 0,
                    size: size as u32,
                    members,
                }
            }
            _ => {
                let words = tree::ENUMERATOR_WORDS * count as usize;
                let values = w[*at..*at + words]
                    .as_chunks::<{ tree::ENUMERATOR_WORDS }>()
                    .0
                    .iter()
                    .map(|&[name, _, value]| (btf.name(name as u32).to_owned(), value as i64))
                    .collect();
                *at += words;
                LocalType::Enum {
                    name,
                    size: size as u32,
                    values,
                }
            }
        }
    }

    /// An error result `[1, code, x, y]` as the crate's error.
    pub(super) fn error(btf: &Btf, w: &[u64]) -> BtfError {
        let (x, y) = (w[2], w[3]);
        match w[1] {
            1 => bad(".BTF.ext: bad header"),
            2 => bad(".BTF.ext header too short"),
            3 => bad(".BTF.ext subsection out of range"),
            4 => bad(".BTF.ext truncated"),
            5 => bad(format!(".BTF.ext record size {x}")),
            6 => bad(".BTF.ext records past the end"),
            7 => bad(format!("instruction offset {x} is not a slot")),
            8 => bad(format!("func info type {x} is not a FUNC")),
            9 => bad(format!("unsupported CO-RE relocation kind {x}")),
            10 => {
                let p = &btf.strings()[x as usize..(x + y) as usize];
                let p = std::str::from_utf8(p).expect("a valid name");
                bad(format!("CO-RE access string {p:?}"))
            }
            11 => bad("CO-RE local type nests too deeply"),
            12 => bad(format!("no type {x}")),
            13 => bad("bad bitfield member in a CO-RE local type"),
            _ => bad(format!(
                "unsupported CO-RE local type {:?}",
                btf.get(x as u32).expect("the port found the type")
            )),
        }
    }
}

#[cfg(vesper_port)]
fn pack_line(line: u32, col: u32) -> Option<u32> {
    let mut packed = [0u64; 1];
    if crate::port::ffi::btf_ext_pack_line(line as u64, col as u64, &mut packed) {
        Some(packed[0] as u32)
    } else {
        None
    }
}

#[cfg(not(vesper_port))]
fn pack_line(line: u32, col: u32) -> Option<u32> {
    pack_line_reference(line, col)
}

#[cfg(any(test, not(vesper_port)))]
fn pack_line_reference(line: u32, col: u32) -> Option<u32> {
    if col > LINE_COL_MASK || line >= 1 << (u32::BITS - LINE_COL_SHIFT) {
        return None;
    }
    Some((line << LINE_COL_SHIFT) | col)
}

#[cfg(all(test, vesper_port))]
mod pack_line_differential {
    use super::*;

    #[test]
    fn vesper_pack_line_matches_reference() {
        for (line, col) in [
            (0u32, 0u32),
            (1, 0),
            (1, 1023),
            (1, 1024),
            ((1 << 22) - 1, 1023),
            (1 << 22, 0),
            (u32::MAX, u32::MAX),
        ] {
            assert_eq!(
                pack_line(line, col),
                pack_line_reference(line, col),
                "line={line}, col={col}"
            );
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_pack_line() {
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
            let _ = std::hint::black_box(pack_line(42, 7));
        };
        let mut rust = || {
            let _ = std::hint::black_box(pack_line_reference(42, 7));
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
            "btf_ext::pack_line port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}
