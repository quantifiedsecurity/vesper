//! BTF (BPF Type Format): a reader for every kind the kernel defines and a
//! builder for the `.BTF` this crate emits.
//!
//! The reader is used on the kernel's own BTF (`/sys/kernel/btf/vmlinux`,
//! about 150k types) to resolve kfunc ids and CO-RE relocations, and on
//! objects this crate wrote. Malformed input is a [`BtfError`], never a
//! panic: every offset and length is checked.

use std::collections::HashMap;
use std::fmt;

pub const BTF_MAGIC: u16 = 0xeb9f;
/// `BTF_VERSION`.
pub const BTF_VERSION: u8 = 1;
/// `sizeof(struct btf_header)`.
pub const BTF_HDR_LEN: u32 = 24;
/// Byte offsets of `struct btf_header` fields: `hdr_len`, `str_off` and
/// `str_len`.
const HDR_LEN_AT: usize = 4;
const HDR_STR_OFF_AT: usize = 16;
const HDR_STR_LEN_AT: usize = 20;

/// `btf_type.info`: vlen in bits 0-15, kind in bits 24-28, kind_flag in
/// bit 31 (`BTF_INFO_KIND`, `BTF_INFO_VLEN`, `BTF_INFO_KFLAG`).
const INFO_VLEN_MASK: u32 = 0xffff;
const INFO_KIND_SHIFT: u32 = 24;
#[cfg_attr(vesper_port, allow(dead_code))]
const INFO_KIND_MASK: u32 = 0x1f;
const INFO_KFLAG_SHIFT: u32 = 31;
/// A member's offset word when kind_flag is set: bit offset in bits 0-23,
/// bitfield size in bits 24-31 (`BTF_MEMBER_BIT_OFFSET`/`_BITFIELD_SIZE`).
const MEMBER_BIT_OFFSET_MASK: u32 = 0xff_ffff;
const MEMBER_BITFIELD_SHIFT: u32 = 24;
/// The `BTF_KIND_INT` word: encoding in bits 24-27, offset in bits 16-23,
/// bits in 0-7 (`BTF_INT_ENCODING`, `BTF_INT_OFFSET`, `BTF_INT_BITS`).
const INT_ENCODING_SHIFT: u32 = 24;
#[cfg_attr(vesper_port, allow(dead_code))]
const INT_ENCODING_MASK: u32 = 0xf;
#[cfg_attr(vesper_port, allow(dead_code))]
const INT_OFFSET_SHIFT: u32 = 16;
#[cfg_attr(vesper_port, allow(dead_code))]
const INT_BYTE_MASK: u32 = 0xff;
/// Upper bound on a vector preallocated from an untrusted vlen.
#[cfg_attr(vesper_port, allow(dead_code))]
const MAX_PREALLOC: usize = 4096;
/// How many typedefs and modifiers [`Btf::skip_mods`] follows, and how
/// deep [`Btf::size_of`] nests through arrays.
#[cfg(any(test, not(vesper_port)))]
const MAX_RESOLVE_DEPTH: u32 = 64;
/// Size of a pointer on the BPF target.
pub(crate) const PTR_SIZE: u32 = 8;
/// Type id 0, `void`.
pub(crate) const VOID_TYPE: u32 = 0;

/// The port's `btf_parse` result words: the status, then the type count
/// (or the error code and its detail), then one record per type: kind,
/// name, four kind-specific words and the number `n` of trailing items,
/// followed by `n` member (4 words), enumerator or parameter (2 words) or
/// datasec variable (3 words) entries.
const PARSE_ERROR_CODE_AT: usize = 1;
const PARSE_ERROR_DETAIL_AT: usize = 2;
const PARSE_COUNT_AT: usize = 1;
const PARSE_RECORDS_AT: usize = 2;
const TYPE_RECORD_WORDS: usize = 7;
const MEMBER_WORDS: usize = 4;
const ENUMERATOR_WORDS: usize = 2;
const PARAM_WORDS: usize = 2;
const DATASEC_VAR_WORDS: usize = 3;

pub const KIND_INT: u32 = 1;
pub const KIND_PTR: u32 = 2;
pub const KIND_ARRAY: u32 = 3;
pub const KIND_STRUCT: u32 = 4;
pub const KIND_UNION: u32 = 5;
pub const KIND_ENUM: u32 = 6;
pub const KIND_FWD: u32 = 7;
pub const KIND_TYPEDEF: u32 = 8;
pub const KIND_VOLATILE: u32 = 9;
pub const KIND_CONST: u32 = 10;
pub const KIND_RESTRICT: u32 = 11;
pub const KIND_FUNC: u32 = 12;
pub const KIND_FUNC_PROTO: u32 = 13;
pub const KIND_VAR: u32 = 14;
pub const KIND_DATASEC: u32 = 15;
pub const KIND_FLOAT: u32 = 16;
pub const KIND_DECL_TAG: u32 = 17;
pub const KIND_TYPE_TAG: u32 = 18;
pub const KIND_ENUM64: u32 = 19;

pub const INT_SIGNED: u32 = 1;
pub const INT_CHAR: u32 = 2;
pub const INT_BOOL: u32 = 4;

/// `BTF_FUNC_STATIC`, `BTF_FUNC_GLOBAL`, `BTF_FUNC_EXTERN`.
pub const FUNC_STATIC: u32 = 0;
pub const FUNC_GLOBAL: u32 = 1;
pub const FUNC_EXTERN: u32 = 2;
pub const VAR_GLOBAL_ALLOCATED: u32 = 1;
pub const VAR_GLOBAL_EXTERN: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BtfError(pub String);

impl fmt::Display for BtfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BTF: {}", self.0)
    }
}

impl std::error::Error for BtfError {}

fn bad(m: impl Into<String>) -> BtfError {
    BtfError(m.into())
}

/// A struct or union member.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member {
    pub name: u32,
    pub ty: u32,
    /// Bit offset from the start of the aggregate.
    pub bit_offset: u32,
    /// Nonzero for a bitfield (only with `kind_flag`).
    pub bitfield_size: u32,
}

/// One type. Names are offsets into the string section ([`Btf::name`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BtfType {
    Void,
    Int {
        name: u32,
        size: u32,
        encoding: u32,
        offset: u32,
        bits: u32,
    },
    Ptr {
        ty: u32,
    },
    Array {
        elem: u32,
        index: u32,
        len: u32,
    },
    Struct {
        name: u32,
        size: u32,
        union: bool,
        members: Vec<Member>,
    },
    Enum {
        name: u32,
        size: u32,
        signed: bool,
        values: Vec<(u32, i64)>,
    },
    Fwd {
        name: u32,
        union: bool,
    },
    Typedef {
        name: u32,
        ty: u32,
    },
    Volatile {
        ty: u32,
    },
    Const {
        ty: u32,
    },
    Restrict {
        ty: u32,
    },
    Func {
        name: u32,
        proto: u32,
        linkage: u32,
    },
    FuncProto {
        ret: u32,
        params: Vec<(u32, u32)>,
    },
    Var {
        name: u32,
        ty: u32,
        linkage: u32,
    },
    Datasec {
        name: u32,
        size: u32,
        vars: Vec<(u32, u32, u32)>,
    },
    Float {
        name: u32,
        size: u32,
    },
    DeclTag {
        name: u32,
        ty: u32,
        component: i32,
    },
    TypeTag {
        name: u32,
        ty: u32,
    },
}

impl BtfType {
    pub fn name_off(&self) -> u32 {
        match *self {
            BtfType::Int { name, .. }
            | BtfType::Struct { name, .. }
            | BtfType::Enum { name, .. }
            | BtfType::Fwd { name, .. }
            | BtfType::Typedef { name, .. }
            | BtfType::Func { name, .. }
            | BtfType::Var { name, .. }
            | BtfType::Datasec { name, .. }
            | BtfType::Float { name, .. }
            | BtfType::DeclTag { name, .. }
            | BtfType::TypeTag { name, .. } => name,
            _ => 0,
        }
    }
}

/// Parsed BTF.
#[derive(Clone, Debug)]
pub struct Btf {
    /// Index = type id; entry 0 is `void`.
    pub types: Vec<BtfType>,
    strings: Vec<u8>,
    by_name: HashMap<String, Vec<u32>>,
    /// Number of types (including `void`) that came from the base BTF of
    /// split BTF; 0 for a standalone blob.
    base_len: usize,
    /// The port build: every type as the port's record words (see
    /// `vesper/src/btf.ves`, `void` included), for the ported CO-RE matcher
    /// and `.BTF.ext` reader.
    pub(crate) table: Vec<u64>,
    /// The port build: each type id's record offset in `table`.
    pub(crate) index: Vec<u64>,
}

fn rd32(b: &[u8], at: usize) -> Result<u32, BtfError> {
    #[cfg(vesper_port)]
    {
        const RD32_OUT_WORDS: usize = 1;
        let mut out_val = [0u64; RD32_OUT_WORDS];
        if crate::port_binding::btf_rd32(b, at as u64, &mut out_val) {
            Ok(out_val[0] as u32)
        } else {
            Err(bad("truncated"))
        }
    }
    #[cfg(not(vesper_port))]
    {
        rd32_reference(b, at)
    }
}

#[cfg(any(test, not(vesper_port)))]
fn rd32_reference(b: &[u8], at: usize) -> Result<u32, BtfError> {
    at.checked_add(size_of::<u32>())
        .and_then(|e| b.get(at..e))
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| bad("truncated"))
}

impl Btf {
    /// Parse a little-endian BTF blob.
    pub fn parse(btf: &[u8]) -> Result<Btf, BtfError> {
        Self::parse_with(btf, None)
    }

    /// Parse split BTF (a kernel module's `/sys/kernel/btf/<module>`) on
    /// top of `base`: its type ids continue after the base's and its name
    /// offsets continue after the base's string section. The result holds
    /// both, so ids and names resolve as the kernel resolves them.
    pub fn parse_split(btf: &[u8], base: &Btf) -> Result<Btf, BtfError> {
        if base.base_len != 0 {
            return Err(bad("the base of split BTF must not be split itself"));
        }
        Self::parse_with(btf, Some(base))
    }

    /// Types that came from the base BTF (all of them for vmlinux): ids
    /// below this belong to the base.
    pub fn base_len(&self) -> u32 {
        self.base_len as u32
    }

    /// The port build: `@vesper/ebpf` `btf_parse` decodes and validates the
    /// blob (module `btf.ves`); this builds the type table and the by-name
    /// index from its words.
    fn parse_with(btf: &[u8], base: Option<&Btf>) -> Result<Btf, BtfError> {
        let (base_types, base_strings) =
            base.map_or((1, &[][..]), |b| (b.types.len() as u64, &b.strings[..]));
        let w = crate::port::ffi::btf_parse(btf, base.is_some(), base_types, base_strings);
        if w[0] == crate::port::RESULT_ERR {
            let detail = || w[PARSE_ERROR_DETAIL_AT];
            return Err(match w[PARSE_ERROR_CODE_AT] {
                0 => bad("bad header"),
                1 => bad(format!("unsupported version {}", detail())),
                2 => bad("header too short"),
                3 => bad("section out of range"),
                4 => bad("string section must start and end with NUL"),
                5 => bad("truncated"),
                6 => bad(format!("unknown kind {}", detail())),
                7 => bad(format!("type {} refers past the type table", detail())),
                8 => bad("name offset out of range"),
                9 => bad("unterminated name"),
                _ => bad("non-UTF-8 name"),
            });
        }
        // the string section is the one span the port accepted
        let hdr_len = rd32(btf, HDR_LEN_AT)? as usize;
        let str_off = hdr_len + rd32(btf, HDR_STR_OFF_AT)? as usize;
        let own = &btf[str_off..str_off + rd32(btf, HDR_STR_LEN_AT)? as usize];
        let mut strings = base.map_or_else(Vec::new, |b| b.strings.clone());
        strings.extend_from_slice(own);
        let mut types = base.map_or_else(|| vec![BtfType::Void], |b| b.types.clone());
        let first_own = if base.is_some() { types.len() } else { 0 };
        let count = w[PARSE_COUNT_AT] as usize;
        types.reserve(count);
        let (mut table, mut index) = base.map_or_else(
            || (vec![0; TYPE_RECORD_WORDS], vec![0]),
            |b| (b.table.clone(), b.index.clone()),
        );
        let table_base = table.len() as u64;
        table.extend_from_slice(&w[PARSE_RECORDS_AT..]);
        let mut r = PARSE_RECORDS_AT;
        for _ in 0..count {
            index.push(table_base + (r - PARSE_RECORDS_AT) as u64);
            let (kind, name, a, b, c, d, n) = (
                w[r] as u32,
                w[r + 1] as u32,
                w[r + 2] as u32,
                w[r + 3] as u32,
                w[r + 4] as u32,
                w[r + 5] as u32,
                w[r + 6] as usize,
            );
            r += TYPE_RECORD_WORDS;
            let mut take = |k: usize| {
                let e = &w[r..r + k * n];
                r += k * n;
                e
            };
            types.push(match kind {
                KIND_INT => BtfType::Int {
                    name,
                    size: a,
                    encoding: b,
                    offset: c,
                    bits: d,
                },
                KIND_PTR => BtfType::Ptr { ty: a },
                KIND_ARRAY => BtfType::Array {
                    elem: a,
                    index: b,
                    len: c,
                },
                KIND_STRUCT | KIND_UNION => BtfType::Struct {
                    name,
                    size: a,
                    union: kind == KIND_UNION,
                    members: take(MEMBER_WORDS)
                        .as_chunks::<MEMBER_WORDS>()
                        .0
                        .iter()
                        .map(|m| Member {
                            name: m[0] as u32,
                            ty: m[1] as u32,
                            bit_offset: m[2] as u32,
                            bitfield_size: m[3] as u32,
                        })
                        .collect(),
                },
                KIND_ENUM | KIND_ENUM64 => BtfType::Enum {
                    name,
                    size: a,
                    signed: b != 0,
                    values: take(ENUMERATOR_WORDS)
                        .as_chunks::<ENUMERATOR_WORDS>()
                        .0
                        .iter()
                        .map(|v| (v[0] as u32, v[1] as i64))
                        .collect(),
                },
                KIND_FWD => BtfType::Fwd {
                    name,
                    union: a != 0,
                },
                KIND_TYPEDEF => BtfType::Typedef { name, ty: a },
                KIND_VOLATILE => BtfType::Volatile { ty: a },
                KIND_CONST => BtfType::Const { ty: a },
                KIND_RESTRICT => BtfType::Restrict { ty: a },
                KIND_FUNC => BtfType::Func {
                    name,
                    proto: a,
                    linkage: b,
                },
                KIND_FUNC_PROTO => BtfType::FuncProto {
                    ret: a,
                    params: take(PARAM_WORDS)
                        .as_chunks::<PARAM_WORDS>()
                        .0
                        .iter()
                        .map(|p| (p[0] as u32, p[1] as u32))
                        .collect(),
                },
                KIND_VAR => BtfType::Var {
                    name,
                    ty: a,
                    linkage: b,
                },
                KIND_DATASEC => BtfType::Datasec {
                    name,
                    size: a,
                    vars: take(DATASEC_VAR_WORDS)
                        .as_chunks::<DATASEC_VAR_WORDS>()
                        .0
                        .iter()
                        .map(|v| (v[0] as u32, v[1] as u32, v[2] as u32))
                        .collect(),
                },
                KIND_FLOAT => BtfType::Float { name, size: a },
                KIND_DECL_TAG => BtfType::DeclTag {
                    name,
                    ty: a,
                    component: b as i32,
                },
                _ => BtfType::TypeTag { name, ty: a },
            });
        }
        let mut b = Btf {
            types,
            strings,
            by_name: base.map_or_else(HashMap::new, |b| b.by_name.clone()),
            base_len: first_own,
            table,
            index,
        };
        let mut by_name = std::mem::take(&mut b.by_name);
        for (id, t) in b.types.iter().enumerate().skip(first_own) {
            let name = b.name(t.name_off());
            if !name.is_empty() {
                by_name.entry(name.to_owned()).or_default().push(id as u32);
            }
        }
        b.by_name = by_name;
        Ok(b)
    }

    /// The string section (the base's first for split BTF).
    pub(crate) fn strings(&self) -> &[u8] {
        &self.strings
    }

    fn str_at(&self, off: u32) -> Result<&str, BtfError> {
        if off == 0 {
            return Ok("");
        }
        let s = self
            .strings
            .get(off as usize..)
            .ok_or_else(|| bad("name offset out of range"))?;
        let end = s
            .iter()
            .position(|&c| c == 0)
            .ok_or_else(|| bad("unterminated name"))?;
        std::str::from_utf8(&s[..end]).map_err(|_| bad("non-UTF-8 name"))
    }

    /// A name offset validated at parse time ("" when out of range).
    pub fn name(&self, off: u32) -> &str {
        self.str_at(off).unwrap_or("")
    }

    pub fn get(&self, id: u32) -> Option<&BtfType> {
        self.types.get(id as usize)
    }

    /// Ids of the types named `name`.
    pub fn by_name(&self, name: &str) -> &[u32] {
        self.by_name.get(name).map_or(&[], Vec::as_slice)
    }

    /// Id of the `FUNC` named `name`.
    #[cfg(vesper_port)]
    pub fn func_id(&self, name: &str) -> Option<u32> {
        let raw = self.by_name(name);
        if raw.is_empty() {
            return None;
        }
        let candidates: Vec<u64> = raw.iter().map(|&id| u64::from(id)).collect();
        let mut out = [0u64; 1];
        if crate::port::ffi::btf_func_id(&self.table, &self.index, &candidates, &mut out) {
            Some(out[0] as u32)
        } else {
            None
        }
    }

    #[cfg(not(vesper_port))]
    pub fn func_id(&self, name: &str) -> Option<u32> {
        self.func_id_reference(name)
    }

    #[cfg(any(test, not(vesper_port)))]
    pub fn func_id_reference(&self, name: &str) -> Option<u32> {
        self.by_name(name)
            .iter()
            .copied()
            .find(|&i| matches!(self.types[i as usize], BtfType::Func { .. }))
    }

    /// Follow typedefs and cv/type-tag modifiers.
    pub fn skip_mods(&self, id: u32) -> u32 {
        #[cfg(vesper_port)]
        {
            crate::port_binding::btf_skip_mods(&self.table, &self.index, u64::from(id)) as u32
        }
        #[cfg(not(vesper_port))]
        {
            self.skip_mods_reference(id)
        }
    }

    #[cfg(any(test, not(vesper_port)))]
    pub fn skip_mods_reference(&self, mut id: u32) -> u32 {
        for _ in 0..MAX_RESOLVE_DEPTH {
            match self.types.get(id as usize) {
                Some(
                    BtfType::Typedef { ty, .. }
                    | BtfType::Volatile { ty }
                    | BtfType::Const { ty }
                    | BtfType::Restrict { ty }
                    | BtfType::TypeTag { ty, .. },
                ) => id = *ty,
                _ => return id,
            }
        }
        id
    }

    /// Byte size of a type, following modifiers (`None` for void,
    /// functions, forward declarations and cycles).
    pub fn size_of(&self, id: u32) -> Option<u64> {
        #[cfg(vesper_port)]
        {
            let mut sz = 0u64;
            crate::port_binding::btf_size_of(&self.table, &self.index, u64::from(id), &mut sz)
                .then_some(sz)
        }
        #[cfg(not(vesper_port))]
        {
            self.size_of_reference(id)
        }
    }

    #[cfg(any(test, not(vesper_port)))]
    pub fn size_of_reference(&self, id: u32) -> Option<u64> {
        self.size_of_depth(id, 0)
    }

    #[cfg(any(test, not(vesper_port)))]
    fn size_of_depth(&self, id: u32, depth: u32) -> Option<u64> {
        if depth > MAX_RESOLVE_DEPTH {
            return None;
        }
        match self.types.get(self.skip_mods_reference(id) as usize)? {
            BtfType::Int { size, .. }
            | BtfType::Struct { size, .. }
            | BtfType::Enum { size, .. }
            | BtfType::Float { size, .. }
            | BtfType::Datasec { size, .. } => Some(*size as u64),
            BtfType::Ptr { .. } => Some(PTR_SIZE.into()),
            BtfType::Array { elem, len, .. } => self
                .size_of_depth(*elem, depth + 1)?
                .checked_mul(*len as u64),
            _ => None,
        }
    }

    /// Total number of types including `void`.
    pub fn len(&self) -> usize {
        self.types.len()
    }

    pub fn is_empty(&self) -> bool {
        self.types.len() <= 1
    }
}

/// Builder for emitted BTF.
#[derive(Debug, Default)]
pub struct BtfBuilder {
    types: Vec<u8>,
    strings: Vec<u8>,
    str_index: HashMap<String, u32>,
    count: u32,
    /// Length of the base's string section for split BTF.
    str_base: u32,
}

impl BtfBuilder {
    pub fn new() -> Self {
        let mut b = Self::default();
        b.strings.push(0);
        b
    }

    /// A builder for split BTF on top of `base` (as a kernel module's):
    /// new type ids start after the base's last id.
    pub fn split(base: &Btf) -> Self {
        Self {
            count: base.types.len() as u32 - 1,
            str_base: base.strings.len() as u32,
            ..Self::default()
        }
    }

    /// Offset of `s` in the string section (added once).
    pub fn str(&mut self, s: &str) -> u32 {
        if s.is_empty() {
            return 0;
        }
        if let Some(&o) = self.str_index.get(s) {
            return o;
        }
        let o = self.str_base + self.strings.len() as u32;
        self.strings.extend_from_slice(s.as_bytes());
        self.strings.push(0);
        self.str_index.insert(s.to_owned(), o);
        o
    }

    pub fn word(&mut self, v: u32) {
        #[cfg(vesper_port)]
        {
            let encoded = crate::port_binding::btf_encode_word(u64::from(v));
            self.types.extend_from_slice(&encoded);
        }
        #[cfg(not(vesper_port))]
        {
            self.word_reference(v);
        }
    }

    #[cfg(any(test, not(vesper_port)))]
    fn word_reference(&mut self, v: u32) {
        self.types.extend_from_slice(&v.to_le_bytes());
    }

    /// Append a type header; returns the new type id.
    pub fn header(
        &mut self,
        name: u32,
        kind: u32,
        vlen: u32,
        kflag: bool,
        size_or_type: u32,
    ) -> u32 {
        #[cfg(vesper_port)]
        {
            const TYPE_HEADER_BYTES: usize = 12;
            let mut hdr = [0u8; TYPE_HEADER_BYTES];
            crate::port_binding::btf_type_header(
                u64::from(name),
                u64::from(kind),
                u64::from(vlen),
                kflag,
                u64::from(size_or_type),
                &mut hdr,
            );
            self.types.extend_from_slice(&hdr);
            self.count += 1;
            self.count
        }
        #[cfg(not(vesper_port))]
        {
            self.header_reference(name, kind, vlen, kflag, size_or_type)
        }
    }

    #[doc(hidden)]
    pub fn header_reference(
        &mut self,
        name: u32,
        kind: u32,
        vlen: u32,
        kflag: bool,
        size_or_type: u32,
    ) -> u32 {
        self.word(name);
        self.word(
            (kind << INFO_KIND_SHIFT)
                | (vlen & INFO_VLEN_MASK)
                | if kflag { 1 << INFO_KFLAG_SHIFT } else { 0 },
        );
        self.word(size_or_type);
        self.count += 1;
        self.count
    }

    pub fn int(&mut self, name: &str, size: u32, signed: bool) -> u32 {
        #[cfg(vesper_port)]
        {
            let n = u64::from(self.str(name));
            let encoded = crate::port_binding::btf_encode_int(n, u64::from(size), signed);
            self.types.extend_from_slice(&encoded);
            self.count += 1;
            self.count
        }
        #[cfg(not(vesper_port))]
        {
            self.int_reference(name, size, signed)
        }
    }

    #[doc(hidden)]
    pub fn int_reference(&mut self, name: &str, size: u32, signed: bool) -> u32 {
        let n = self.str(name);
        let t = self.header(n, KIND_INT, 0, false, size);
        self.word((if signed { INT_SIGNED } else { 0 } << INT_ENCODING_SHIFT) | (size * u8::BITS));
        t
    }

    pub fn ptr(&mut self, to: u32) -> u32 {
        #[cfg(vesper_port)]
        {
            let encoded = crate::port_binding::btf_encode_ptr(u64::from(to));
            self.types.extend_from_slice(&encoded);
            self.count += 1;
            self.count
        }
        #[cfg(not(vesper_port))]
        {
            self.ptr_reference(to)
        }
    }

    #[doc(hidden)]
    pub fn ptr_reference(&mut self, to: u32) -> u32 {
        self.header(0, KIND_PTR, 0, false, to)
    }

    pub fn array(&mut self, elem: u32, index: u32, len: u32) -> u32 {
        #[cfg(vesper_port)]
        {
            let encoded = crate::port_binding::btf_encode_array(
                u64::from(elem),
                u64::from(index),
                u64::from(len),
            );
            self.types.extend_from_slice(&encoded);
            self.count += 1;
            self.count
        }
        #[cfg(not(vesper_port))]
        {
            self.array_reference(elem, index, len)
        }
    }

    #[doc(hidden)]
    pub fn array_reference(&mut self, elem: u32, index: u32, len: u32) -> u32 {
        let t = self.header(0, KIND_ARRAY, 0, false, 0);
        self.word(elem);
        self.word(index);
        self.word(len);
        t
    }

    /// `members`: (name, type, bit offset).
    pub fn structure(
        &mut self,
        name: &str,
        union: bool,
        size: u32,
        members: &[(&str, u32, u32)],
    ) -> u32 {
        #[cfg(vesper_port)]
        {
            let names: Vec<u64> = members.iter().map(|m| u64::from(self.str(m.0))).collect();
            let types: Vec<u64> = members.iter().map(|m| u64::from(m.1)).collect();
            let offsets: Vec<u64> = members.iter().map(|m| u64::from(m.2)).collect();
            let n = u64::from(self.str(name));
            let encoded = crate::port_binding::btf_encode_aggregate(
                n,
                union,
                false,
                u64::from(size),
                &names,
                &types,
                &offsets,
                &[],
            );
            self.types.extend_from_slice(&encoded);
            self.count += 1;
            self.count
        }
        #[cfg(not(vesper_port))]
        {
            self.structure_reference(name, union, size, members)
        }
    }

    #[doc(hidden)]
    pub fn structure_reference(
        &mut self,
        name: &str,
        union: bool,
        size: u32,
        members: &[(&str, u32, u32)],
    ) -> u32 {
        let names: Vec<u32> = members.iter().map(|m| self.str(m.0)).collect();
        let n = self.str(name);
        let kind = if union { KIND_UNION } else { KIND_STRUCT };
        let t = self.header(n, kind, members.len() as u32, false, size);
        for (m, nm) in members.iter().zip(names) {
            self.word(nm);
            self.word(m.1);
            self.word(m.2);
        }
        t
    }

    /// A struct with bitfield members (`kind_flag` set): `members` are
    /// (name, type, bit offset, bitfield size; 0 for a plain member).
    pub fn structure_bits(
        &mut self,
        name: &str,
        size: u32,
        members: &[(&str, u32, u32, u32)],
    ) -> u32 {
        self.aggregate_bits(name, false, size, members)
    }

    /// [`Self::structure_bits`] for a struct or a union.
    pub fn aggregate_bits(
        &mut self,
        name: &str,
        union: bool,
        size: u32,
        members: &[(&str, u32, u32, u32)],
    ) -> u32 {
        #[cfg(vesper_port)]
        {
            let names: Vec<u64> = members.iter().map(|m| u64::from(self.str(m.0))).collect();
            let types: Vec<u64> = members.iter().map(|m| u64::from(m.1)).collect();
            let offsets: Vec<u64> = members.iter().map(|m| u64::from(m.2)).collect();
            let bitfields: Vec<u64> = members.iter().map(|m| u64::from(m.3)).collect();
            let n = u64::from(self.str(name));
            let encoded = crate::port_binding::btf_encode_aggregate(
                n,
                union,
                true,
                u64::from(size),
                &names,
                &types,
                &offsets,
                &bitfields,
            );
            self.types.extend_from_slice(&encoded);
            self.count += 1;
            self.count
        }
        #[cfg(not(vesper_port))]
        {
            self.aggregate_bits_reference(name, union, size, members)
        }
    }

    #[doc(hidden)]
    pub fn aggregate_bits_reference(
        &mut self,
        name: &str,
        union: bool,
        size: u32,
        members: &[(&str, u32, u32, u32)],
    ) -> u32 {
        let names: Vec<u32> = members.iter().map(|m| self.str(m.0)).collect();
        let n = self.str(name);
        let kind = if union { KIND_UNION } else { KIND_STRUCT };
        let t = self.header(n, kind, members.len() as u32, true, size);
        for (m, nm) in members.iter().zip(names) {
            self.word(nm);
            self.word(m.1);
            self.word((m.3 << MEMBER_BITFIELD_SHIFT) | (m.2 & MEMBER_BIT_OFFSET_MASK));
        }
        t
    }

    pub fn enumeration(&mut self, name: &str, size: u32, values: &[(&str, i64)]) -> u32 {
        #[cfg(vesper_port)]
        {
            let names: Vec<u64> = values.iter().map(|v| u64::from(self.str(v.0))).collect();
            let vals: Vec<u64> = values.iter().map(|v| v.1 as u64).collect();
            let n = u64::from(self.str(name));
            let encoded = crate::port_binding::btf_encode_enum(n, u64::from(size), &names, &vals);
            self.types.extend_from_slice(&encoded);
            self.count += 1;
            self.count
        }
        #[cfg(not(vesper_port))]
        {
            self.enumeration_reference(name, size, values)
        }
    }

    #[doc(hidden)]
    pub fn enumeration_reference(&mut self, name: &str, size: u32, values: &[(&str, i64)]) -> u32 {
        let signed = values.iter().any(|v| v.1 < 0);
        let names: Vec<u32> = values.iter().map(|v| self.str(v.0)).collect();
        let n = self.str(name);
        let wide = values
            .iter()
            .any(|v| v.1 > u32::MAX as i64 || v.1 < i32::MIN as i64);
        if wide {
            let t = self.header(n, KIND_ENUM64, values.len() as u32, signed, size);
            for (v, nm) in values.iter().zip(names) {
                self.word(nm);
                self.word(v.1 as u64 as u32);
                self.word((v.1 as u64 >> u32::BITS) as u32);
            }
            t
        } else {
            let t = self.header(n, KIND_ENUM, values.len() as u32, signed, size);
            for (v, nm) in values.iter().zip(names) {
                self.word(nm);
                self.word(v.1 as u32);
            }
            t
        }
    }

    pub fn func_proto(&mut self, ret: u32, params: &[(&str, u32)]) -> u32 {
        #[cfg(vesper_port)]
        {
            let names: Vec<u64> = params.iter().map(|p| u64::from(self.str(p.0))).collect();
            let types: Vec<u64> = params.iter().map(|p| u64::from(p.1)).collect();
            let encoded =
                crate::port_binding::btf_encode_func_proto(u64::from(ret), &names, &types);
            self.types.extend_from_slice(&encoded);
            self.count += 1;
            self.count
        }
        #[cfg(not(vesper_port))]
        {
            self.func_proto_reference(ret, params)
        }
    }

    #[doc(hidden)]
    pub fn func_proto_reference(&mut self, ret: u32, params: &[(&str, u32)]) -> u32 {
        let names: Vec<u32> = params.iter().map(|p| self.str(p.0)).collect();
        let t = self.header(0, KIND_FUNC_PROTO, params.len() as u32, false, ret);
        for (p, nm) in params.iter().zip(names) {
            self.word(nm);
            self.word(p.1);
        }
        t
    }

    pub fn func(&mut self, name: &str, proto: u32, linkage: u32) -> u32 {
        #[cfg(vesper_port)]
        {
            let n = u64::from(self.str(name));
            let encoded =
                crate::port_binding::btf_encode_func(n, u64::from(proto), u64::from(linkage));
            self.types.extend_from_slice(&encoded);
            self.count += 1;
            self.count
        }
        #[cfg(not(vesper_port))]
        {
            self.func_reference(name, proto, linkage)
        }
    }

    #[doc(hidden)]
    pub fn func_reference(&mut self, name: &str, proto: u32, linkage: u32) -> u32 {
        let n = self.str(name);
        self.header(n, KIND_FUNC, linkage, false, proto)
    }

    pub fn var(&mut self, name: &str, ty: u32, linkage: u32) -> u32 {
        #[cfg(vesper_port)]
        {
            let n = u64::from(self.str(name));
            let encoded = crate::port_binding::btf_encode_var(n, u64::from(ty), u64::from(linkage));
            self.types.extend_from_slice(&encoded);
            self.count += 1;
            self.count
        }
        #[cfg(not(vesper_port))]
        {
            self.var_reference(name, ty, linkage)
        }
    }

    #[doc(hidden)]
    pub fn var_reference(&mut self, name: &str, ty: u32, linkage: u32) -> u32 {
        let n = self.str(name);
        let t = self.header(n, KIND_VAR, 0, false, ty);
        self.word(linkage);
        t
    }

    /// `vars`: (var type id, offset, size).
    pub fn datasec(&mut self, name: &str, size: u32, vars: &[(u32, u32, u32)]) -> u32 {
        #[cfg(vesper_port)]
        {
            let var_ids: Vec<u64> = vars.iter().map(|v| u64::from(v.0)).collect();
            let offsets: Vec<u64> = vars.iter().map(|v| u64::from(v.1)).collect();
            let sizes: Vec<u64> = vars.iter().map(|v| u64::from(v.2)).collect();
            let n = u64::from(self.str(name));
            let encoded = crate::port_binding::btf_encode_datasec(
                n,
                u64::from(size),
                &var_ids,
                &offsets,
                &sizes,
            );
            self.types.extend_from_slice(&encoded);
            self.count += 1;
            self.count
        }
        #[cfg(not(vesper_port))]
        {
            self.datasec_reference(name, size, vars)
        }
    }

    #[doc(hidden)]
    pub fn datasec_reference(&mut self, name: &str, size: u32, vars: &[(u32, u32, u32)]) -> u32 {
        let n = self.str(name);
        let t = self.header(n, KIND_DATASEC, vars.len() as u32, false, size);
        for v in vars {
            self.word(v.0);
            self.word(v.1);
            self.word(v.2);
        }
        t
    }

    pub fn finish(self) -> Vec<u8> {
        #[cfg(vesper_port)]
        {
            let mut out =
                Vec::with_capacity(BTF_HDR_LEN as usize + self.types.len() + self.strings.len());
            let mut hdr = [0u8; BTF_HDR_LEN as usize];
            crate::port_binding::btf_encode_header(
                self.types.len() as u64,
                self.strings.len() as u64,
                &mut hdr,
            );
            out.extend_from_slice(&hdr);
            out.extend_from_slice(&self.types);
            out.extend_from_slice(&self.strings);
            out
        }
        #[cfg(not(vesper_port))]
        {
            self.finish_reference()
        }
    }

    #[doc(hidden)]
    pub fn finish_reference(self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&BTF_MAGIC.to_le_bytes());
        out.push(BTF_VERSION);
        out.push(0); // flags
        out.extend_from_slice(&BTF_HDR_LEN.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // type_off
        out.extend_from_slice(&(self.types.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.types.len() as u32).to_le_bytes()); // str_off
        out.extend_from_slice(&(self.strings.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.types);
        out.extend_from_slice(&self.strings);
        out
    }
}

// The kernel's BTF directory and the name of vmlinux's BTF in it, as
// macros so that `VMLINUX_PATH` is built from them.
macro_rules! sys_btf_dir {
    () => {
        "/sys/kernel/btf"
    };
}
macro_rules! vmlinux_name {
    () => {
        "vmlinux"
    };
}
/// Where the running kernel exposes its BTF: vmlinux and one split BTF per
/// module.
const SYS_BTF_DIR: &str = sys_btf_dir!();
/// The file name of vmlinux's BTF in [`SYS_BTF_DIR`].
const VMLINUX_NAME: &str = vmlinux_name!();

/// Path of the running kernel's BTF.
pub const VMLINUX_PATH: &str = concat!(sys_btf_dir!(), "/", vmlinux_name!());

/// Parse the running kernel's BTF ([`VMLINUX_PATH`]).
pub fn host_vmlinux() -> Result<Btf, BtfError> {
    let bytes = std::fs::read(VMLINUX_PATH).map_err(|e| bad(format!("{VMLINUX_PATH}: {e}")))?;
    Btf::parse(&bytes)
}

/// The running kernel's module BTF (`/sys/kernel/btf/<module>`, split on
/// top of `vmlinux`), by module name. Empty when the kernel exposes none.
pub fn host_modules(vmlinux: &Btf) -> Result<Vec<(String, Btf)>, BtfError> {
    let dir = match std::fs::read_dir(SYS_BTF_DIR) {
        Ok(d) => d,
        Err(e) => return Err(bad(format!("{SYS_BTF_DIR}: {e}"))),
    };
    let mut out = Vec::new();
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name == VMLINUX_NAME {
            continue;
        }
        let bytes = std::fs::read(e.path()).map_err(|err| bad(format!("{name}: {err}")))?;
        out.push((
            name.clone(),
            Btf::parse_split(&bytes, vmlinux).map_err(|err| bad(format!("{name}: {err}")))?,
        ));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Write the BTF id of each kfunc call's target (`FUNC` named
/// [`KfuncRef::name`](crate::program::KfuncRef) in `target`) into its `CALL`
/// immediate, as libbpf does for `__ksym` externs in vmlinux. The result
/// is what `BPF_PROG_LOAD` takes (BTF object fd 0 = vmlinux).
pub fn resolve_kfuncs(prog: &crate::Program, target: &Btf) -> Result<crate::Program, BtfError> {
    const KFUNC_ERR_MISSING_SLOT: u64 = 1;
    const KFUNC_ERR_NOT_KFUNC_CALL: u64 = 2;
    let mut out = prog.clone();
    for k in &prog.kfuncs {
        let id = target
            .func_id(&k.name)
            .ok_or_else(|| bad(format!("kfunc {} is not in the target BTF", k.name)))?;
        let (in_bounds, code, src) = match out.insns.get(k.slot) {
            Some(insn) => (true, insn.code, insn.src),
            None => (false, 0, 0),
        };
        match resolve_kfunc_slot(in_bounds, code, src, id) {
            0 => {
                let slot = &mut out.insns[k.slot];
                slot.imm = id as i32;
                slot.off = 0;
            }
            KFUNC_ERR_MISSING_SLOT => {
                return Err(bad(format!("kfunc {} at missing slot {}", k.name, k.slot)));
            }
            KFUNC_ERR_NOT_KFUNC_CALL => {
                return Err(bad(format!("slot {} is not a kfunc call", k.slot)));
            }
            _ => return Err(bad("BTF id out of range")),
        }
    }
    Ok(out)
}

#[cfg(vesper_port)]
fn resolve_kfunc_slot(in_bounds: bool, code: u8, src: u8, id: u32) -> u64 {
    crate::port::ffi::btf_resolve_kfunc_slot(
        in_bounds,
        u64::from(code),
        u64::from(src),
        u64::from(id),
    )
}

#[cfg(not(vesper_port))]
fn resolve_kfunc_slot(in_bounds: bool, code: u8, src: u8, id: u32) -> u64 {
    resolve_kfunc_slot_reference(in_bounds, code, src, id)
}

#[cfg(any(test, not(vesper_port)))]
fn resolve_kfunc_slot_reference(in_bounds: bool, code: u8, src: u8, id: u32) -> u64 {
    const KFUNC_OK: u64 = 0;
    const KFUNC_ERR_MISSING_SLOT: u64 = 1;
    const KFUNC_ERR_NOT_KFUNC_CALL: u64 = 2;
    const KFUNC_ERR_ID_OUT_OF_RANGE: u64 = 3;
    if !in_bounds {
        return KFUNC_ERR_MISSING_SLOT;
    }
    if code != crate::insn::CALL || src != crate::insn::pseudo::KFUNC_CALL {
        return KFUNC_ERR_NOT_KFUNC_CALL;
    }
    if i32::try_from(id).is_err() {
        return KFUNC_ERR_ID_OUT_OF_RANGE;
    }
    KFUNC_OK
}

/// A `.BTF.ext` / `BPF_PROG_LOAD` func_info record (`struct
/// bpf_func_info`): the subprogram starting at instruction `insn_off` has
/// BTF type `type_id` (a `FUNC`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuncInfo {
    pub insn_off: u32,
    pub type_id: u32,
}

impl FuncInfo {
    pub const REC_SIZE: u32 = 8;

    pub fn bytes(infos: &[FuncInfo]) -> Vec<u8> {
        #[cfg(vesper_port)]
        {
            let mut words = Vec::with_capacity(infos.len() * 2);
            for f in infos {
                words.push(u64::from(f.insn_off));
                words.push(u64::from(f.type_id));
            }
            crate::port_binding::btf_func_info_bytes(&words)
        }
        #[cfg(not(vesper_port))]
        {
            Self::bytes_reference(infos)
        }
    }

    /// Rust reference `FuncInfo` encoder, kept for differential tests and
    /// `#[cfg(not(vesper_port))]` builds.
    pub fn bytes_reference(infos: &[FuncInfo]) -> Vec<u8> {
        let mut out = Vec::with_capacity(infos.len() * Self::REC_SIZE as usize);
        for f in infos {
            out.extend_from_slice(&f.insn_off.to_le_bytes());
            out.extend_from_slice(&f.type_id.to_le_bytes());
        }
        out
    }
}

/// Entry slots of every subprogram: 0, the targets of BPF-to-BPF calls and
/// of `BPF_PSEUDO_FUNC` loads, sorted.
pub fn subprog_starts(prog: &crate::Program) -> Vec<usize> {
    #[cfg(vesper_port)]
    {
        crate::port::ffi::btf_subprog_starts(&prog.insns)
            .into_iter()
            .map(|x| x as usize)
            .collect()
    }
    #[cfg(not(vesper_port))]
    {
        subprog_starts_reference(prog)
    }
}

#[doc(hidden)]
pub fn subprog_starts_reference(prog: &crate::Program) -> Vec<usize> {
    use crate::insn::{CALL, LD_IMM64, pseudo};
    let mut starts = vec![0usize];
    let n = prog.insns.len() as i64;
    for (pc, i) in prog.insns.iter().enumerate() {
        let local_call = i.code == CALL && i.src == pseudo::CALL;
        let func_load = i.code == LD_IMM64 && i.src == pseudo::FUNC;
        if local_call || func_load {
            let t = pc as i64 + 1 + i.imm as i64;
            if (0..n).contains(&t) {
                starts.push(t as usize);
            }
        }
    }
    starts.sort_unstable();
    starts.dedup();
    starts
}

/// Sanitize `s` into a valid C identifier for BTF `FUNC` names.
pub fn c_identifier(s: &str) -> String {
    #[cfg(vesper_port)]
    {
        let bytes = crate::port_binding::btf_c_identifier(s.as_bytes());
        String::from_utf8(bytes).expect("c_identifier produces ASCII bytes")
    }
    #[cfg(not(vesper_port))]
    {
        c_identifier_reference(s)
    }
}

/// Rust reference `c_identifier`, kept for differential tests and
/// `#[cfg(not(vesper_port))]` builds.
pub fn c_identifier_reference(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

/// The `FUNC` types of a program's subprograms: the main program is
/// `int name(void *ctx)` (global), every other subprogram (BPF-to-BPF
/// callee or `bpf_loop` callback) is `int name(u64 a1, void *a2)`
/// (static, so the kernel verifies it in its caller's context). Returns
/// the builder (to add more types, e.g. for maps) and one func_info record
/// per subprogram.
pub fn add_func_types(b: &mut BtfBuilder, prog: &crate::Program) -> Vec<FuncInfo> {
    let int = b.int("int", size_of::<i32>() as u32, true);
    let u64t = b.int("unsigned long long", size_of::<u64>() as u32, false);
    let void_ptr = b.ptr(VOID_TYPE);
    let main_proto = b.func_proto(int, &[("ctx", void_ptr)]);
    let sub_proto = b.func_proto(int, &[("a1", u64t), ("a2", void_ptr)]);
    let mut infos = Vec::new();
    for start in subprog_starts(prog) {
        let named = prog
            .functions
            .iter()
            .find(|(_, e)| *e == start)
            .map(|(n, _)| n.clone());
        let (name, proto) = if start == 0 {
            (named.unwrap_or_else(|| prog.name.clone()), main_proto)
        } else {
            (named.unwrap_or_else(|| format!("sub_{start}")), sub_proto)
        };
        let linkage = func_linkage(start);
        let id = b.func(&c_identifier(&name), proto, linkage);
        infos.push(FuncInfo {
            insn_off: start as u32,
            type_id: id,
        });
    }
    infos
}

/// Program BTF for `BPF_PROG_LOAD` (`prog_btf_fd`) with func_info: the
/// kernel requires it for programs that pass callbacks (`bpf_loop`).
pub fn program_btf(prog: &crate::Program) -> (Vec<u8>, Vec<FuncInfo>) {
    let mut b = BtfBuilder::new();
    let infos = add_func_types(&mut b, prog);
    (b.finish(), infos)
}

#[cfg(test)]
mod ptr_func_differential {
    use super::*;

    #[test]
    fn vesper_ptr_and_func_match_reference() {
        let mut b1 = BtfBuilder::new();
        let mut b2 = BtfBuilder::new();
        let int1 = b1.int("int", 4, true);
        let int2 = b2.int("int", 4, true);
        let p1 = b1.ptr(int1);
        let p2 = b2.ptr_reference(int2);
        assert_eq!(p1, p2);
        let fp1 = b1.func_proto(int1, &[("ctx", p1)]);
        let fp2 = b2.func_proto(int2, &[("ctx", p2)]);
        let f1 = b1.func("xdp_prog", fp1, FUNC_GLOBAL);
        let f2 = b2.func_reference("xdp_prog", fp2, FUNC_GLOBAL);
        assert_eq!(f1, f2);
        assert_eq!(b1.finish(), b2.finish());
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_ptr_and_func() {
        const ITERS: usize = 5000;
        const EPOCHS: usize = 11;
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let mut b = BtfBuilder::new();
            let p = b.ptr(0);
            let _ = std::hint::black_box(b.func("xdp_prog", p, FUNC_GLOBAL));
        };
        let rust = || {
            let mut b = BtfBuilder::new();
            let p = b.ptr_reference(0);
            let _ = std::hint::black_box(b.func_reference("xdp_prog", p, FUNC_GLOBAL));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "btf::ptr+func port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(test)]
mod skip_mods_size_of_differential {
    use super::*;

    #[test]
    fn vesper_skip_mods_and_size_of_match_reference() {
        let mut b = BtfBuilder::new();
        let i32_id = b.int("i32", 4, true);
        let ptr_id = b.ptr(i32_id);
        let arr_id = b.array(i32_id, i32_id, 10);
        let st_id = b.structure("S", false, 16, &[("a", i32_id, 0)]);
        let en_id = b.enumeration("E", 4, &[("A", 1)]);
        let fp_id = b.func_proto(i32_id, &[("x", i32_id)]);
        let fn_id = b.func("f", fp_id, FUNC_GLOBAL);
        let btf = Btf::parse(&b.finish()).unwrap();
        for id in [
            VOID_TYPE, i32_id, ptr_id, arr_id, st_id, en_id, fp_id, fn_id, 999,
        ] {
            assert_eq!(btf.skip_mods(id), btf.skip_mods_reference(id), "id={id}");
            assert_eq!(btf.size_of(id), btf.size_of_reference(id), "id={id}");
        }
    }

    #[test]
    #[ignore]
    fn abba_skip_mods_and_size_of() {
        const WARMUP: usize = 200;
        const ITERS: usize = 20_000;
        const EPOCHS: usize = 7;
        let mut b = BtfBuilder::new();
        let i32_id = b.int("i32", 4, true);
        let ptr_id = b.ptr(i32_id);
        let arr_id = b.array(i32_id, i32_id, 10);
        let st_id = b.structure("S", false, 16, &[("a", i32_id, 0)]);
        let btf = Btf::parse(&b.finish()).unwrap();
        let time = |f: &dyn Fn()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(btf.skip_mods(arr_id));
            let _ = std::hint::black_box(btf.size_of(arr_id));
            let _ = std::hint::black_box(btf.size_of(ptr_id));
            let _ = std::hint::black_box(btf.size_of(st_id));
        };
        let rust = || {
            let _ = std::hint::black_box(btf.skip_mods_reference(arr_id));
            let _ = std::hint::black_box(btf.size_of_reference(arr_id));
            let _ = std::hint::black_box(btf.size_of_reference(ptr_id));
            let _ = std::hint::black_box(btf.size_of_reference(st_id));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "btf::skip_mods+size_of port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(all(test, vesper_port))]
mod rd32_word_differential {
    use super::*;

    #[test]
    fn vesper_rd32_and_word_match_reference() {
        let buf = [0x11u8, 0x22, 0x33, 0x44, 0x55, 0x66];
        for at in 0..=6 {
            assert_eq!(rd32(&buf, at), rd32_reference(&buf, at), "at={at}");
        }
        assert_eq!(
            rd32(&buf, usize::MAX - 1),
            rd32_reference(&buf, usize::MAX - 1)
        );

        for v in [0u32, 1, 0x1234_5678, u32::MAX] {
            let mut b_v = BtfBuilder::new();
            let mut b_r = BtfBuilder::new();
            b_v.word(v);
            b_r.word_reference(v);
            assert_eq!(b_v.types, b_r.types, "v={v}");
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_rd32_and_word() {
        const WARMUP: usize = 200;
        const ITERS: usize = 20_000;
        const EPOCHS: usize = 7;
        let buf = [0x11u8, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
        let mut b_v = BtfBuilder::new();
        let mut b_r = BtfBuilder::new();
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
            let _ = std::hint::black_box(rd32(&buf, 2));
            b_v.types.clear();
            b_v.word(0x1234_5678);
            let _ = std::hint::black_box(&b_v.types);
        };
        let mut rust = || {
            let _ = std::hint::black_box(rd32_reference(&buf, 2));
            b_r.types.clear();
            b_r.word_reference(0x1234_5678);
            let _ = std::hint::black_box(&b_r.types);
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
            "btf::rd32+word port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(all(test, vesper_port))]
mod func_id_kfunc_slot_differential {
    use super::*;

    fn sample_btf() -> Btf {
        let mut b = BtfBuilder::new();
        let i32t = b.int("int", 4, true);
        let proto = b.func_proto(i32t, &[("x", i32t)]);
        let _ = b.func("helper_fn", proto, FUNC_GLOBAL);
        Btf::parse(&b.finish()).unwrap()
    }

    #[test]
    fn vesper_func_id_and_resolve_kfunc_slot_match_reference() {
        let btf = sample_btf();
        for name in ["int", "helper_fn", "missing"] {
            assert_eq!(
                btf.func_id(name),
                btf.func_id_reference(name),
                "name={name}"
            );
        }
        for (in_bounds, code, src, id) in [
            (false, 0u8, 0u8, 0u32),
            (true, 0, crate::insn::pseudo::KFUNC_CALL, 1),
            (true, crate::insn::CALL, 0, 1),
            (true, crate::insn::CALL, crate::insn::pseudo::KFUNC_CALL, 1),
            (
                true,
                crate::insn::CALL,
                crate::insn::pseudo::KFUNC_CALL,
                i32::MAX as u32,
            ),
            (
                true,
                crate::insn::CALL,
                crate::insn::pseudo::KFUNC_CALL,
                i32::MAX as u32 + 1,
            ),
        ] {
            assert_eq!(
                resolve_kfunc_slot(in_bounds, code, src, id),
                resolve_kfunc_slot_reference(in_bounds, code, src, id),
                "in_bounds={in_bounds}, code={code}, src={src}, id={id}"
            );
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_func_id_and_kfunc_slot() {
        const WARMUP: usize = 200;
        const ITERS: usize = 20_000;
        const EPOCHS: usize = 7;
        let btf = sample_btf();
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
            let _ = std::hint::black_box(btf.func_id("helper_fn"));
            let _ = std::hint::black_box(resolve_kfunc_slot(
                true,
                crate::insn::CALL,
                crate::insn::pseudo::KFUNC_CALL,
                3,
            ));
        };
        let mut rust = || {
            let _ = std::hint::black_box(btf.func_id_reference("helper_fn"));
            let _ = std::hint::black_box(resolve_kfunc_slot_reference(
                true,
                crate::insn::CALL,
                crate::insn::pseudo::KFUNC_CALL,
                3,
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
            "btf::func_id+kfunc_slot port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(vesper_port)]
fn func_linkage(start: usize) -> u32 {
    crate::port::ffi::btf_func_linkage(start as u64) as u32
}

#[cfg(not(vesper_port))]
fn func_linkage(start: usize) -> u32 {
    func_linkage_reference(start)
}

#[cfg(any(test, not(vesper_port)))]
fn func_linkage_reference(start: usize) -> u32 {
    if start == 0 { FUNC_GLOBAL } else { FUNC_STATIC }
}

#[cfg(all(test, vesper_port))]
mod func_linkage_differential {
    use super::*;

    #[test]
    fn vesper_func_linkage_matches_reference() {
        for start in [0usize, 1, 2, 16, 1024, usize::MAX] {
            assert_eq!(
                func_linkage(start),
                func_linkage_reference(start),
                "start={start}"
            );
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_func_linkage() {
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
            let _ = std::hint::black_box(func_linkage(4));
        };
        let mut rust = || {
            let _ = std::hint::black_box(func_linkage_reference(4));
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
            "btf::func_linkage port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}
