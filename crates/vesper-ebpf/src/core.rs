//! BTF CO-RE (Compile Once, Run Everywhere) relocations (design §27.1
//! item 4, `@btf_core`).
//!
//! A program describes the kernel types it touches with *local* types
//! ([`LocalType`]): only the members it uses, named as in the kernel. Each
//! relocation ([`CoreRelo`]) names an instruction whose immediate (or
//! memory offset) holds a value computed from the local type — a member's
//! byte offset, a type's size, whether a field exists, an enumerator's
//! value — and is rewritten for the running kernel by matching names
//! against the kernel's BTF:
//!
//! * [`apply`] does that in user space against a parsed target BTF (for
//!   example `/sys/kernel/btf/vmlinux`), the way libbpf and aya do;
//! * the ELF writer emits the relocations as `.BTF.ext` `core_relo`
//!   records, which aya-obj (`Object::relocate_btf`) and the kernel itself
//!   (`BPF_PROG_LOAD` with `core_relos`) apply.
//!
//! Matching follows libbpf's rules for the supported kinds: candidates are
//! the target types of the same kind whose name equals the local name with
//! any `___flavor` suffix removed; members match by name, looking through
//! anonymous structs and unions; member types must be of compatible kinds;
//! candidates that do not contain the field are dropped; candidates that
//! disagree are an error. Bitfield members get libbpf's load offset, load
//! size and the two shift amounts that extract them from a 64-bit load
//! (`FIELD_LSHIFT_U64`, `FIELD_RSHIFT_U64`); `TYPE_ID_LOCAL` and
//! `TYPE_ID_TARGET` give the type's id in the program's and the target's
//! BTF; `TYPE_MATCHES` is libbpf's recursive `bpf_core_types_match`.
//!
//! Candidates are searched in vmlinux first and, only when vmlinux has
//! none, in the kernel modules' split BTF ([`apply_with_modules`],
//! `/sys/kernel/btf/<module>`), as libbpf does.
//!
//! In the port build (`vesper-port`), local values, candidate filtering,
//! the per-candidate matching, combining and [`patch`] run in Vesper
//! (`vesper/src/core.ves`); the by-name lookup and the walk over modules
//! stay here.

// The port build forwards the matcher to `@vesper/ebpf` (module `core.ves`);
// the Rust bodies it replaces stay for the default build.
#![cfg_attr(vesper_port, allow(dead_code, unused_imports))]

use crate::btf::{Btf, BtfType, PTR_SIZE};
use crate::insn::{RawInsn, class};
use std::fmt;

/// How deep `types_match` and `find_member` follow nested types.
const MAX_MATCH_DEPTH: u32 = 32;
/// Bits per byte, as the `u64` the bit offsets are.
const BYTE_BITS: u64 = u8::BITS as u64;
/// The widest load a field relocation describes (a `u64`), and its width
/// in bits.
const MAX_LOAD_BYTES: u64 = size_of::<u64>() as u64;
const MAX_LOAD_BITS: u64 = u64::BITS as u64;
/// The local type id passed to the port when there is none.
const NO_LOCAL_ID: u64 = u64::MAX;

/// The port's preorder encoding of a [`LocalType`] (`vesper/src/core.ves`,
/// and the local types `btf_ext.ves` returns): each node is `NODE_WORDS`
/// words (tag, name as two words, size, flag: signed or union, count:
/// array length, members or enumerators), followed by its pointee or
/// element node, or by its `MEMBER_WORDS`-word members (name as two
/// words, byte offset, bitfield flag, bit offset, bits) each followed by
/// its type node, or by its `ENUMERATOR_WORDS`-word enumerators (name as
/// two words, value).
pub(crate) mod tree {
    pub(crate) const VOID: u64 = 0;
    pub(crate) const INT: u64 = 1;
    pub(crate) const PTR: u64 = 2;
    pub(crate) const ARRAY: u64 = 3;
    pub(crate) const STRUCT: u64 = 4;
    pub(crate) const ENUM: u64 = 5;
    pub(crate) const NODE_WORDS: usize = 6;
    pub(crate) const MEMBER_WORDS: usize = 6;
    pub(crate) const ENUMERATOR_WORDS: usize = 3;
}

/// A program-side description of a kernel type.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LocalType {
    Void,
    Int {
        name: String,
        size: u32,
        signed: bool,
    },
    Ptr(Box<LocalType>),
    Array {
        elem: Box<LocalType>,
        len: u32,
    },
    Struct {
        name: String,
        union: bool,
        size: u32,
        members: Vec<LocalMember>,
    },
    Enum {
        name: String,
        size: u32,
        values: Vec<(String, i64)>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LocalMember {
    pub name: String,
    pub ty: LocalType,
    /// Byte offset in the local layout (for a bitfield, the byte holding
    /// its first bit).
    pub offset: u32,
    /// Set for a bitfield member.
    pub bitfield: Option<Bitfield>,
}

/// A bitfield member's position in its struct.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Bitfield {
    /// Bit offset from the start of the struct.
    pub bit_offset: u32,
    /// Width in bits (1..=64).
    pub bits: u32,
}

impl LocalType {
    pub fn int(name: &str, size: u32, signed: bool) -> LocalType {
        LocalType::Int {
            name: name.to_owned(),
            size,
            signed,
        }
    }

    /// A struct whose members are laid out at the given byte offsets.
    pub fn structure(name: &str, size: u32, members: Vec<(&str, LocalType, u32)>) -> LocalType {
        LocalType::Struct {
            name: name.to_owned(),
            union: false,
            size,
            members: members
                .into_iter()
                .map(|(n, ty, offset)| LocalMember {
                    name: n.to_owned(),
                    ty,
                    offset,
                    bitfield: None,
                })
                .collect(),
        }
    }

    /// A struct with bitfield members: (name, type, bit offset, bit width;
    /// width 0 = an ordinary member at that bit offset).
    pub fn structure_bits(
        name: &str,
        size: u32,
        members: Vec<(&str, LocalType, u32, u32)>,
    ) -> LocalType {
        LocalType::Struct {
            name: name.to_owned(),
            union: false,
            size,
            members: members
                .into_iter()
                .map(|(n, ty, bit_offset, bits)| LocalMember {
                    name: n.to_owned(),
                    ty,
                    offset: bit_offset / u8::BITS,
                    bitfield: (bits != 0).then_some(Bitfield { bit_offset, bits }),
                })
                .collect(),
        }
    }

    pub fn enumeration(name: &str, size: u32, values: &[(&str, i64)]) -> LocalType {
        LocalType::Enum {
            name: name.to_owned(),
            size,
            values: values.iter().map(|(n, v)| ((*n).to_owned(), *v)).collect(),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            LocalType::Int { name, .. }
            | LocalType::Struct { name, .. }
            | LocalType::Enum { name, .. } => name,
            _ => "",
        }
    }

    pub fn size(&self) -> u64 {
        #[cfg(vesper_port)]
        {
            const TAG_VOID: u64 = 0;
            const TAG_INT: u64 = 1;
            const TAG_PTR: u64 = 2;
            const TAG_STRUCT: u64 = 4;
            const TAG_ENUM: u64 = 5;
            let mut cur = self;
            let mut lens = Vec::new();
            while let LocalType::Array { elem, len } = cur {
                lens.push(u64::from(*len));
                cur = elem;
            }
            let (tag, base_size) = match cur {
                LocalType::Void => (TAG_VOID, 0),
                LocalType::Ptr(_) => (TAG_PTR, 0),
                LocalType::Int { size, .. } => (TAG_INT, u64::from(*size)),
                LocalType::Struct { size, .. } => (TAG_STRUCT, u64::from(*size)),
                LocalType::Enum { size, .. } => (TAG_ENUM, u64::from(*size)),
                LocalType::Array { .. } => unreachable!(),
            };
            crate::port_binding::core_local_type_size(tag, base_size, &lens)
        }
        #[cfg(not(vesper_port))]
        {
            self.size_reference()
        }
    }

    #[doc(hidden)]
    pub fn size_reference(&self) -> u64 {
        match self {
            LocalType::Void => 0,
            LocalType::Int { size, .. }
            | LocalType::Struct { size, .. }
            | LocalType::Enum { size, .. } => *size as u64,
            LocalType::Ptr(_) => PTR_SIZE.into(),
            LocalType::Array { elem, len } => elem.size_reference() * *len as u64,
        }
    }
}

/// `enum bpf_core_relo_kind` values this crate supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CoreKind {
    FieldByteOffset,
    FieldByteSize,
    FieldExists,
    FieldSigned,
    /// Left shift that puts the field's top bit at bit 63 of a 64-bit
    /// value loaded with the field's load size (little endian).
    FieldLshiftU64,
    /// Right shift that then moves the field to bit 0.
    FieldRshiftU64,
    TypeIdLocal,
    TypeIdTarget,
    TypeExists,
    TypeSize,
    EnumvalExists,
    EnumvalValue,
    TypeMatches,
}

impl CoreKind {
    pub fn code(self) -> u32 {
        match self {
            CoreKind::FieldByteOffset => 0,
            CoreKind::FieldByteSize => 1,
            CoreKind::FieldExists => 2,
            CoreKind::FieldSigned => 3,
            CoreKind::FieldLshiftU64 => 4,
            CoreKind::FieldRshiftU64 => 5,
            CoreKind::TypeIdLocal => 6,
            CoreKind::TypeIdTarget => 7,
            CoreKind::TypeExists => 8,
            CoreKind::TypeSize => 9,
            CoreKind::EnumvalExists => 10,
            CoreKind::EnumvalValue => 11,
            CoreKind::TypeMatches => 12,
        }
    }

    /// Every supported kind, in code order.
    const ALL: [CoreKind; 13] = [
        CoreKind::FieldByteOffset,
        CoreKind::FieldByteSize,
        CoreKind::FieldExists,
        CoreKind::FieldSigned,
        CoreKind::FieldLshiftU64,
        CoreKind::FieldRshiftU64,
        CoreKind::TypeIdLocal,
        CoreKind::TypeIdTarget,
        CoreKind::TypeExists,
        CoreKind::TypeSize,
        CoreKind::EnumvalExists,
        CoreKind::EnumvalValue,
        CoreKind::TypeMatches,
    ];

    pub fn from_code(c: u32) -> Option<CoreKind> {
        #[cfg(vesper_port)]
        {
            if crate::port::ffi::core_is_valid_kind(u64::from(c)) {
                Some(Self::ALL[c as usize])
            } else {
                None
            }
        }
        #[cfg(not(vesper_port))]
        {
            Self::from_code_reference(c)
        }
    }

    #[cfg(any(test, not(vesper_port)))]
    pub fn from_code_reference(c: u32) -> Option<CoreKind> {
        Self::ALL.into_iter().find(|k| k.code() == c)
    }

    #[doc(hidden)]
    pub fn kind_flags(self) -> u64 {
        #[cfg(vesper_port)]
        {
            crate::port_binding::core_kind_flags(u64::from(self.code()))
        }
        #[cfg(not(vesper_port))]
        {
            self.kind_flags_reference()
        }
    }

    #[doc(hidden)]
    pub fn kind_flags_reference(self) -> u64 {
        const FLAG_FIELD: u64 = 1;
        const FLAG_TYPE: u64 = 2;
        const FLAG_NEEDS_LOCAL_ID: u64 = 4;
        const FLAG_EXISTS: u64 = 8;
        const FLAG_ENUMVAL: u64 = 16;
        let mut f = 0;
        if matches!(
            self,
            CoreKind::FieldByteOffset
                | CoreKind::FieldByteSize
                | CoreKind::FieldExists
                | CoreKind::FieldSigned
                | CoreKind::FieldLshiftU64
                | CoreKind::FieldRshiftU64
        ) {
            f |= FLAG_FIELD;
        }
        if matches!(
            self,
            CoreKind::TypeIdLocal
                | CoreKind::TypeIdTarget
                | CoreKind::TypeExists
                | CoreKind::TypeSize
                | CoreKind::TypeMatches
        ) {
            f |= FLAG_TYPE;
        }
        if matches!(self, CoreKind::TypeIdLocal | CoreKind::TypeIdTarget) {
            f |= FLAG_NEEDS_LOCAL_ID;
        }
        if matches!(
            self,
            CoreKind::FieldExists
                | CoreKind::TypeExists
                | CoreKind::EnumvalExists
                | CoreKind::TypeMatches
        ) {
            f |= FLAG_EXISTS;
        }
        if matches!(self, CoreKind::EnumvalExists | CoreKind::EnumvalValue) {
            f |= FLAG_ENUMVAL;
        }
        f
    }

    fn is_field(self) -> bool {
        const FLAG_FIELD: u64 = 1;
        (self.kind_flags() & FLAG_FIELD) != 0
    }

    fn is_type(self) -> bool {
        const FLAG_TYPE: u64 = 2;
        (self.kind_flags() & FLAG_TYPE) != 0
    }

    /// The kinds whose value is the program's own type id.
    pub fn needs_local_id(self) -> bool {
        const FLAG_NEEDS_LOCAL_ID: u64 = 4;
        (self.kind_flags() & FLAG_NEEDS_LOCAL_ID) != 0
    }

    fn is_exists(self) -> bool {
        const FLAG_EXISTS: u64 = 8;
        (self.kind_flags() & FLAG_EXISTS) != 0
    }

    fn is_enumval(self) -> bool {
        const FLAG_ENUMVAL: u64 = 16;
        (self.kind_flags() & FLAG_ENUMVAL) != 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoreError {
    /// A member name in a path does not exist in the local type.
    UnknownLocalMember(String),
    /// The access path does not fit the local type.
    BadAccess(String),
    /// No target type matches (the kind needs a match).
    NoMatch(String),
    /// Candidates give different values.
    Ambiguous(String),
    /// A bitfield that no load of at most 8 bytes covers, or a shift
    /// relocation of a member wider than 8 bytes.
    Bitfield(String),
    /// The instruction cannot carry the value.
    BadInstruction { slot: usize, detail: String },
    /// The instruction's value is not the local value.
    LocalMismatch {
        slot: usize,
        found: u64,
        expected: u64,
    },
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoreError::UnknownLocalMember(m) => write!(f, "CO-RE: unknown local member {m}"),
            CoreError::BadAccess(m) => write!(f, "CO-RE: bad access: {m}"),
            CoreError::NoMatch(m) => write!(f, "CO-RE: no target type matches {m}"),
            CoreError::Ambiguous(m) => write!(f, "CO-RE: candidates disagree for {m}"),
            CoreError::Bitfield(m) => write!(f, "CO-RE: bitfield {m} cannot be loaded"),
            CoreError::BadInstruction { slot, detail } => {
                write!(f, "CO-RE: instruction {slot}: {detail}")
            }
            CoreError::LocalMismatch {
                slot,
                found,
                expected,
            } => write!(
                f,
                "CO-RE: instruction {slot} holds {found}, the local value is {expected}"
            ),
        }
    }
}

impl std::error::Error for CoreError {}

/// What a relocation computes, relative to a local root type.
///
/// `access` is the libbpf access string as numbers: for field kinds the
/// first entry indexes the root as an array (normally 0) and each further
/// entry is a member index (struct/union) or element index (array); for
/// type kinds it is `[0]`; for enumerator kinds it is `[enumerator index]`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CoreSpec {
    pub kind: CoreKind,
    pub root: LocalType,
    pub access: Vec<u32>,
}

/// One relocation of the instruction at `slot`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CoreRelo {
    pub slot: usize,
    pub spec: CoreSpec,
}

fn parse_array_index(p: &str, len: u32) -> Result<u32, CoreError> {
    #[cfg(vesper_port)]
    {
        const ARR_BAD_INDEX: u64 = u64::MAX;
        const ARR_OUT_OF_RANGE: u64 = u64::MAX - 1;
        match crate::port_binding::core_parse_array_index(p.as_bytes(), u64::from(len)) {
            ARR_BAD_INDEX => Err(CoreError::BadAccess(format!("array index {p}"))),
            ARR_OUT_OF_RANGE => Err(CoreError::BadAccess(format!("index {p} >= {len}"))),
            i => Ok(i as u32),
        }
    }
    #[cfg(not(vesper_port))]
    {
        parse_array_index_reference(p, len)
    }
}

#[doc(hidden)]
pub fn parse_array_index_reference(p: &str, len: u32) -> Result<u32, CoreError> {
    let i: u32 = p
        .parse()
        .map_err(|_| CoreError::BadAccess(format!("array index {p}")))?;
    if i >= len {
        return Err(CoreError::BadAccess(format!("index {i} >= {len}")));
    }
    Ok(i)
}

impl CoreSpec {
    /// A field relocation for `root.path[0].path[1]...` (member names;
    /// a decimal component indexes an array).
    pub fn field(kind: CoreKind, root: LocalType, path: &[&str]) -> Result<CoreSpec, CoreError> {
        if !kind.is_field() {
            return Err(CoreError::BadAccess(format!(
                "{kind:?} is not a field kind"
            )));
        }
        let mut access = vec![0];
        let mut cur = &root;
        for p in path {
            match cur {
                LocalType::Struct { members, .. } => {
                    let i = members
                        .iter()
                        .position(|m| m.name == *p)
                        .ok_or_else(|| CoreError::UnknownLocalMember((*p).to_owned()))?;
                    access.push(i as u32);
                    cur = &members[i].ty;
                }
                LocalType::Array { elem, len } => {
                    let i = parse_array_index(p, *len)?;
                    access.push(i);
                    cur = elem;
                }
                _ => return Err(CoreError::BadAccess(format!("{p} into a scalar"))),
            }
        }
        if path.is_empty() {
            return Err(CoreError::BadAccess("empty field path".into()));
        }
        Ok(CoreSpec { kind, root, access })
    }

    pub fn of_type(kind: CoreKind, root: LocalType) -> Result<CoreSpec, CoreError> {
        if !kind.is_type() {
            return Err(CoreError::BadAccess(format!("{kind:?} is not a type kind")));
        }
        Ok(CoreSpec {
            kind,
            root,
            access: vec![0],
        })
    }

    pub fn enumval(kind: CoreKind, root: LocalType, name: &str) -> Result<CoreSpec, CoreError> {
        if !kind.is_enumval() {
            return Err(CoreError::BadAccess(format!(
                "{kind:?} is not an enumval kind"
            )));
        }
        let LocalType::Enum { values, .. } = &root else {
            return Err(CoreError::BadAccess(
                "enumval relocation on a non-enum".into(),
            ));
        };
        let i = values
            .iter()
            .position(|v| v.0 == name)
            .ok_or_else(|| CoreError::UnknownLocalMember(name.to_owned()))?;
        Ok(CoreSpec {
            kind,
            root,
            access: vec![i as u32],
        })
    }

    /// The libbpf access string ("0:1:2").
    pub fn access_string(&self) -> String {
        #[cfg(vesper_port)]
        {
            let words: Vec<u64> = self.access.iter().map(|&x| u64::from(x)).collect();
            let bytes = crate::port_binding::core_access_string(&words);
            String::from_utf8(bytes).unwrap_or_default()
        }
        #[cfg(not(vesper_port))]
        {
            self.access_string_reference()
        }
    }

    #[doc(hidden)]
    pub fn access_string_reference(&self) -> String {
        self.access
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(":")
    }

    fn describe(&self) -> String {
        format!(
            "{:?} {}:{}",
            self.kind,
            self.root.name(),
            self.access_string()
        )
    }

    /// The local field reached by the access path: (bit offset, bitfield
    /// width or 0, type).
    fn local_field(&self) -> Result<(u64, u32, &LocalType), CoreError> {
        let (&first, rest) = self
            .access
            .split_first()
            .ok_or_else(|| CoreError::BadAccess("empty access".into()))?;
        let mut bits = first as u64 * self.root.size() * BYTE_BITS;
        let mut width = 0;
        let mut cur = &self.root;
        for &i in rest {
            match cur {
                LocalType::Struct { members, .. } => {
                    let m = members
                        .get(i as usize)
                        .ok_or_else(|| CoreError::BadAccess(format!("member {i}")))?;
                    match m.bitfield {
                        Some(b) => {
                            bits += b.bit_offset as u64;
                            width = b.bits;
                        }
                        None => bits += m.offset as u64 * BYTE_BITS,
                    }
                    cur = &m.ty;
                }
                LocalType::Array { elem, len } if i < *len => {
                    bits += i as u64 * elem.size() * BYTE_BITS;
                    cur = elem;
                }
                _ => return Err(CoreError::BadAccess(self.access_string())),
            }
        }
        Ok((bits, width, cur))
    }

    /// The value the instruction holds before relocation (computed from
    /// the local type, as clang computes it). The `TYPE_ID_*` kinds need
    /// the root's id in the program's BTF ([`Self::local_value_with`]).
    pub fn local_value(&self) -> Result<u64, CoreError> {
        self.local_value_with(None)
    }

    /// [`Self::local_value`] with the root's id in the program's BTF.
    pub fn local_value_with(&self, local_id: Option<u32>) -> Result<u64, CoreError> {
        let (lt, _) = port::encode(&self.root);
        let access: Vec<u64> = self.access.iter().map(|&a| a.into()).collect();
        let w = crate::port::ffi::core_local_value(
            self.kind.code().into(),
            &lt,
            &access,
            local_id.map_or(NO_LOCAL_ID, u64::from),
        );
        port::result(self, w[0], w[1], w[2])
    }

    /// Candidate ids for this relocation's root in `target`: same
    /// essential name, compatible kind. With `from`, only ids at or above
    /// it (the module's own types in a split BTF).
    pub fn candidates(&self, target: &Btf, from: u32) -> Vec<u32> {
        self.candidates_of(&port::encode(&self.root).0, target, from)
    }

    /// [`Self::candidates`] with the root already encoded.
    fn candidates_of(&self, lt: &[u64], target: &Btf, from: u32) -> Vec<u32> {
        let ids: Vec<u64> = target
            .by_name(essential_name(self.root.name()))
            .iter()
            .map(|&i| i.into())
            .collect();
        crate::port::ffi::core_candidates(lt, &target.table, &target.index, &ids, from.into())
            .into_iter()
            .map(|i| i as u32)
            .collect()
    }

    /// The value for the target kernel described by `target`, matching
    /// only `cands`; `None` when no candidate gives a value.
    fn value_over(&self, target: &Btf, cands: &[u32]) -> Result<Vec<u64>, CoreError> {
        let (lt, text) = port::encode(&self.root);
        self.value_over_of(&lt, &text, target, cands)
    }

    /// [`Self::value_over`] with the root already encoded.
    fn value_over_of(
        &self,
        lt: &[u64],
        text: &[u8],
        target: &Btf,
        cands: &[u32],
    ) -> Result<Vec<u64>, CoreError> {
        let access: Vec<u64> = self.access.iter().map(|&a| a.into()).collect();
        let cands: Vec<u64> = cands.iter().map(|&c| c.into()).collect();
        let w = crate::port::ffi::core_values(
            self.kind.code().into(),
            lt,
            text,
            &access,
            &target.table,
            &target.index,
            target.strings(),
            &cands,
        );
        if w[0] == crate::port::RESULT_ERR {
            return port::result(self, w[1], 0, w[2]).map(|_| Vec::new());
        }
        Ok(w[crate::port::RESULT_PAYLOAD_AT..].to_vec())
    }

    fn combine(&self, results: Vec<u64>) -> Result<u64, CoreError> {
        let w = crate::port::ffi::core_combine(self.kind.code().into(), &results);
        port::result(self, w[0], w[1], 0)
    }

    /// The value for the target kernel described by `target`.
    pub fn target_value(&self, target: &Btf) -> Result<u64, CoreError> {
        self.target_value_with(target, &[], None)
    }

    /// The value for vmlinux `vmlinux`, searching `modules` (split BTF on
    /// top of `vmlinux`, see [`Btf::parse_split`]) only when vmlinux has no
    /// candidate. `local_id` is needed by `TYPE_ID_LOCAL`.
    pub fn target_value_with(
        &self,
        vmlinux: &Btf,
        modules: &[&Btf],
        local_id: Option<u32>,
    ) -> Result<u64, CoreError> {
        if self.kind == CoreKind::TypeIdLocal {
            return self.local_value_with(local_id);
        }
        if modules.is_empty() {
            return port::target_value(self, vmlinux);
        }
        // the root is encoded once for every call below
        let (lt, text) = port::encode(&self.root);
        let cands = self.candidates_of(&lt, vmlinux, 0);
        if !cands.is_empty() || modules.is_empty() {
            let r = self.value_over_of(&lt, &text, vmlinux, &cands)?;
            return self.combine(r);
        }
        let mut all = Vec::new();
        for m in modules {
            let c = self.candidates_of(&lt, m, m.base_len());
            all.extend(self.value_over_of(&lt, &text, m, &c)?);
        }
        self.combine(all)
    }

    /// Walk the access path in target type `cand`; `None` when a member is
    /// missing or of an incompatible kind (the candidate does not match).
    fn target_field(&self, target: &Btf, cand: u32) -> Result<Option<u64>, CoreError> {
        let (&first, rest) = self
            .access
            .split_first()
            .ok_or_else(|| CoreError::BadAccess("empty access".into()))?;
        let Some(root_size) = target.size_of(cand) else {
            return Ok(None);
        };
        let mut bits: u64 = first as u64 * root_size * BYTE_BITS;
        let mut width = 0u32;
        let mut local = &self.root;
        let mut cur = cand;
        for &i in rest {
            match local {
                LocalType::Struct { members, .. } => {
                    let m = members
                        .get(i as usize)
                        .ok_or_else(|| CoreError::BadAccess(format!("member {i}")))?;
                    let Some((ty, off, bitfield)) = find_member(target, cur, &m.name, 0) else {
                        return Ok(None);
                    };
                    if !kind_compatible(&m.ty, target, ty) {
                        return Ok(None);
                    }
                    bits += off as u64;
                    width = bitfield;
                    local = &m.ty;
                    cur = ty;
                }
                LocalType::Array { elem, .. } => {
                    let Some(BtfType::Array { elem: te, len, .. }) =
                        target.get(target.skip_mods(cur))
                    else {
                        return Ok(None);
                    };
                    if i >= *len {
                        return Ok(None);
                    }
                    let Some(es) = target.size_of(*te) else {
                        return Ok(None);
                    };
                    bits += i as u64 * es * BYTE_BITS;
                    width = 0;
                    local = elem;
                    cur = *te;
                }
                _ => return Err(CoreError::BadAccess(self.access_string())),
            }
        }
        let Some(size) = target.size_of(cur) else {
            return Ok(None);
        };
        let signed = match target.get(target.skip_mods(cur)) {
            Some(BtfType::Int { encoding, .. }) => encoding & crate::btf::INT_SIGNED != 0,
            Some(BtfType::Enum { signed, .. }) => *signed,
            _ => false,
        };
        field_value(self.kind, bits, width, size, signed, &self.describe()).map(Some)
    }
}

/// libbpf's `bpf_core_calc_field_relo` for a field at bit offset `bits`
/// of width `width` (0 = not a bitfield) whose type is `size` bytes: a
/// bitfield is loaded with the smallest naturally aligned power-of-two
/// load (from its type's size up to 8 bytes) that covers it.
#[doc(hidden)]
pub fn field_value(
    kind: CoreKind,
    bits: u64,
    width: u32,
    size: u64,
    signed: bool,
    what: &str,
) -> Result<u64, CoreError> {
    #[cfg(vesper_port)]
    {
        const FIELD_VALUE_OK: u64 = 0;
        let mut out = [0u64; 1];
        let status = crate::port_binding::core_field_value(
            u64::from(kind.code()),
            bits,
            u64::from(width),
            size,
            signed,
            &mut out,
        );
        if status == FIELD_VALUE_OK {
            Ok(out[0])
        } else {
            Err(CoreError::Bitfield(what.to_owned()))
        }
    }
    #[cfg(not(vesper_port))]
    {
        field_value_reference(kind, bits, width, size, signed, what)
    }
}

/// Rust reference `field_value`, kept for differential tests and
/// `#[cfg(not(vesper_port))]` builds.
#[doc(hidden)]
pub fn field_value_reference(
    kind: CoreKind,
    bits: u64,
    width: u32,
    size: u64,
    signed: bool,
    what: &str,
) -> Result<u64, CoreError> {
    let (byte_off, byte_sz, bit_sz) = if width == 0 {
        if !bits.is_multiple_of(BYTE_BITS) {
            return Err(CoreError::Bitfield(what.to_owned()));
        }
        (bits / BYTE_BITS, size, size * BYTE_BITS)
    } else {
        let mut sz = size.max(1);
        let mut off = bits / BYTE_BITS / sz * sz;
        while bits + width as u64 - off * BYTE_BITS > sz * BYTE_BITS {
            if sz >= MAX_LOAD_BYTES {
                return Err(CoreError::Bitfield(what.to_owned()));
            }
            sz *= 2;
            off = bits / BYTE_BITS / sz * sz;
        }
        (off, sz, width as u64)
    };
    Ok(match kind {
        CoreKind::FieldByteOffset => byte_off,
        CoreKind::FieldByteSize => byte_sz,
        CoreKind::FieldExists => 1,
        CoreKind::FieldSigned => signed as u64,
        CoreKind::FieldLshiftU64 | CoreKind::FieldRshiftU64 => {
            if byte_sz > MAX_LOAD_BYTES {
                return Err(CoreError::Bitfield(what.to_owned()));
            }
            if kind == CoreKind::FieldLshiftU64 {
                MAX_LOAD_BITS - (bits + bit_sz - byte_off * BYTE_BITS)
            } else {
                MAX_LOAD_BITS - bit_sz
            }
        }
        _ => unreachable!("field kinds only"),
    })
}

/// libbpf's `bpf_core_names_match`: essential names equal; an anonymous
/// target matches only an anonymous local.
pub fn names_match(local: &str, target: &str) -> bool {
    #[cfg(vesper_port)]
    {
        crate::port_binding::core_names_match(local.as_bytes(), target.as_bytes())
    }
    #[cfg(not(vesper_port))]
    {
        names_match_reference(local, target)
    }
}

/// Rust reference `names_match`, kept for differential tests and
/// `#[cfg(not(vesper_port))]` builds.
pub fn names_match_reference(local: &str, target: &str) -> bool {
    if target.is_empty() {
        return local.is_empty();
    }
    essential_name_reference(local) == essential_name_reference(target)
}

/// libbpf's `__bpf_core_types_match` (`TYPE_MATCHES`): the local type,
/// with only the members it names, has the same shape in the target.
/// Behind a pointer, aggregates match by name and kind only (or a
/// forward declaration of the same kind).
#[cfg(vesper_port)]
#[allow(dead_code)]
fn types_match(local: &LocalType, target: &Btf, id: u32, behind_ptr: bool, depth: u32) -> bool {
    let (w, text) = port::encode(local);
    crate::port::ffi::core_types_match(
        &w,
        &text,
        0,
        &target.table,
        &target.index,
        target.strings(),
        id as u64,
        behind_ptr,
        depth as u64,
    )
}

#[cfg(not(vesper_port))]
#[allow(dead_code)]
fn types_match(local: &LocalType, target: &Btf, id: u32, behind_ptr: bool, depth: u32) -> bool {
    types_match_reference(local, target, id, behind_ptr, depth)
}

#[cfg(any(test, not(vesper_port)))]
#[allow(dead_code)]
fn types_match_reference(
    local: &LocalType,
    target: &Btf,
    id: u32,
    behind_ptr: bool,
    depth: u32,
) -> bool {
    if depth > MAX_MATCH_DEPTH {
        return false;
    }
    let tid = target.skip_mods(id);
    let Some(t) = target.get(tid) else {
        return false;
    };
    let tname = target.name(t.name_off());
    if !names_match(local.name(), tname) {
        return false;
    }
    match (local, t) {
        (LocalType::Void, BtfType::Void) => true,
        (
            LocalType::Int { size, signed, .. },
            BtfType::Int {
                size: ts, encoding, ..
            },
        ) => size == ts && *signed == (encoding & crate::btf::INT_SIGNED != 0),
        (
            LocalType::Enum { size, values, .. },
            BtfType::Enum {
                size: ts,
                values: tv,
                ..
            },
        ) => {
            size == ts
                && values.len() <= tv.len()
                && values
                    .iter()
                    .all(|(n, _)| tv.iter().any(|(tn, _)| names_match(n, target.name(*tn))))
        }
        (LocalType::Ptr(to), BtfType::Ptr { ty }) => {
            types_match_reference(to, target, *ty, true, depth + 1)
        }
        (
            LocalType::Array { elem, len },
            BtfType::Array {
                elem: te, len: tl, ..
            },
        ) => len == tl && types_match_reference(elem, target, *te, behind_ptr, depth + 1),
        (LocalType::Struct { union, .. }, BtfType::Fwd { union: tu, .. }) => {
            behind_ptr && union == tu
        }
        (
            LocalType::Struct { union, members, .. },
            BtfType::Struct {
                union: tu,
                members: tm,
                ..
            },
        ) => {
            if union != tu {
                return false;
            }
            if behind_ptr {
                return true;
            }
            members.len() <= tm.len()
                // bitfield widths are not compared (libbpf and the
                // kernel's bpf_core_composites_match do not either)
                && members.iter().all(|m| {
                    tm.iter().any(|t| {
                        names_match(&m.name, target.name(t.name))
                            && types_match_reference(&m.ty, target, t.ty, false, depth + 1)
                    })
                })
        }
        _ => false,
    }
}

/// `name___flavor` → `name`.
pub fn essential_name(n: &str) -> &str {
    #[cfg(vesper_port)]
    {
        let len = crate::port_binding::core_essential_name_len(n.as_bytes()) as usize;
        &n[..len.min(n.len())]
    }
    #[cfg(not(vesper_port))]
    {
        essential_name_reference(n)
    }
}

/// Rust reference `essential_name`, kept for differential tests and
/// `#[cfg(not(vesper_port))]` builds.
pub fn essential_name_reference(n: &str) -> &str {
    match n.find("___") {
        Some(i) => &n[..i],
        None => n,
    }
}

#[cfg(vesper_port)]
const LOCAL_TAG_VOID: u64 = 0;
#[cfg(vesper_port)]
const LOCAL_TAG_INT: u64 = 1;
#[cfg(vesper_port)]
const LOCAL_TAG_PTR: u64 = 2;
#[cfg(vesper_port)]
const LOCAL_TAG_ARRAY: u64 = 3;
#[cfg(vesper_port)]
const LOCAL_TAG_STRUCT: u64 = 4;
#[cfg(vesper_port)]
const LOCAL_TAG_ENUM: u64 = 5;

#[cfg(vesper_port)]
const BTF_KIND_VOID: u64 = 0;
#[cfg(vesper_port)]
const BTF_KIND_INT: u64 = 1;
#[cfg(vesper_port)]
const BTF_KIND_PTR: u64 = 2;
#[cfg(vesper_port)]
const BTF_KIND_ARRAY: u64 = 3;
#[cfg(vesper_port)]
const BTF_KIND_STRUCT: u64 = 4;
#[cfg(vesper_port)]
const BTF_KIND_UNION: u64 = 5;
#[cfg(vesper_port)]
const BTF_KIND_ENUM: u64 = 6;
#[cfg(vesper_port)]
const BTF_KIND_OTHER: u64 = 255;

/// Whether `local` and target `id` have compatible BTF kinds.
pub fn kind_compatible(local: &LocalType, target: &Btf, id: u32) -> bool {
    #[cfg(vesper_port)]
    {
        let (local_tag, local_union) = match local {
            LocalType::Void => (LOCAL_TAG_VOID, false),
            LocalType::Int { .. } => (LOCAL_TAG_INT, false),
            LocalType::Ptr(_) => (LOCAL_TAG_PTR, false),
            LocalType::Array { .. } => (LOCAL_TAG_ARRAY, false),
            LocalType::Struct { union, .. } => (LOCAL_TAG_STRUCT, *union),
            LocalType::Enum { .. } => (LOCAL_TAG_ENUM, false),
        };
        let target_kind = match target.get(target.skip_mods(id)) {
            Some(BtfType::Void) => BTF_KIND_VOID,
            Some(BtfType::Int { .. }) => BTF_KIND_INT,
            Some(BtfType::Ptr { .. }) => BTF_KIND_PTR,
            Some(BtfType::Array { .. }) => BTF_KIND_ARRAY,
            Some(BtfType::Struct { union: false, .. }) => BTF_KIND_STRUCT,
            Some(BtfType::Struct { union: true, .. }) => BTF_KIND_UNION,
            Some(BtfType::Enum { .. }) => BTF_KIND_ENUM,
            _ => BTF_KIND_OTHER,
        };
        crate::port_binding::core_kind_compatible(local_tag, local_union, target_kind)
    }
    #[cfg(not(vesper_port))]
    {
        kind_compatible_reference(local, target, id)
    }
}

/// Rust reference `kind_compatible`, kept for differential tests and
/// `#[cfg(not(vesper_port))]` builds.
pub fn kind_compatible_reference(local: &LocalType, target: &Btf, id: u32) -> bool {
    let t = target.get(target.skip_mods(id));
    match (local, t) {
        (LocalType::Struct { union, .. }, Some(BtfType::Struct { union: u, .. })) => union == u,
        (LocalType::Int { .. } | LocalType::Enum { .. }, Some(BtfType::Int { .. }))
        | (LocalType::Int { .. } | LocalType::Enum { .. }, Some(BtfType::Enum { .. })) => true,
        (LocalType::Ptr(_), Some(BtfType::Ptr { .. })) => true,
        (LocalType::Array { .. }, Some(BtfType::Array { .. })) => true,
        (LocalType::Void, Some(BtfType::Void)) => true,
        _ => false,
    }
}

/// Find member `name` of aggregate `id`, looking through anonymous
/// members: (member type, bit offset from the start of `id`, bitfield size).
#[cfg(vesper_port)]
fn find_member(btf: &Btf, id: u32, name: &str, depth: u32) -> Option<(u32, u32, u32)> {
    const OUT_LEN: usize = 3;
    let mut out = [0u64; OUT_LEN];
    if crate::port::ffi::core_find_member(
        &btf.table,
        &btf.index,
        btf.strings(),
        id as u64,
        name.as_bytes(),
        depth as u64,
        &mut out,
    ) {
        Some((out[0] as u32, out[1] as u32, out[2] as u32))
    } else {
        None
    }
}

#[cfg(not(vesper_port))]
fn find_member(btf: &Btf, id: u32, name: &str, depth: u32) -> Option<(u32, u32, u32)> {
    find_member_reference(btf, id, name, depth)
}

#[cfg(any(test, not(vesper_port)))]
fn find_member_reference(btf: &Btf, id: u32, name: &str, depth: u32) -> Option<(u32, u32, u32)> {
    if depth > MAX_MATCH_DEPTH {
        return None;
    }
    let Some(BtfType::Struct { members, .. }) = btf.get(btf.skip_mods(id)) else {
        return None;
    };
    for m in members {
        let n = btf.name(m.name);
        if n == name {
            return Some((m.ty, m.bit_offset, m.bitfield_size));
        }
        if n.is_empty()
            && let Some((t, off, bf)) = find_member_reference(btf, m.ty, name, depth + 1)
        {
            return Some((t, m.bit_offset + off, bf));
        }
    }
    None
}

/// Write `value` into the instruction at `slot` (the forms the kernel's
/// `bpf_core_patch_insn` supports: ALU with an immediate, a load/store
/// offset, `LD_IMM64`), after checking it holds `expected`.
pub fn patch(
    insns: &mut [RawInsn],
    slot: usize,
    expected: u64,
    value: u64,
) -> Result<(), CoreError> {
    let bad = |d: &str| CoreError::BadInstruction {
        slot,
        detail: d.to_owned(),
    };
    let i = insns
        .get(slot)
        .copied()
        .unwrap_or(RawInsn::new(0, 0, 0, 0, 0));
    let next = insns.get(slot + 1).map(|n| n.imm as u32 as u64);
    let w = crate::port::ffi::core_patch(
        slot < insns.len(),
        i.code.into(),
        i.imm as u32 as u64,
        i.off as u16 as u64,
        next.is_some(),
        next.unwrap_or(0),
        expected,
        value,
    );
    match w[0] {
        crate::port::RESULT_OK => {
            if i.code & class::MASK == class::LD {
                insns[slot].imm = w[1] as u32 as i32;
                insns[slot + 1].imm = w[2] as u32 as i32;
            } else if matches!(i.code & class::MASK, class::LDX | class::ST | class::STX) {
                insns[slot].off = w[1] as i16;
            } else {
                insns[slot].imm = w[1] as u32 as i32;
            }
            Ok(())
        }
        crate::port::RESULT_ERR => Err(bad(match w[1] {
            1 => "past the end",
            2 => "value does not fit a 32-bit immediate",
            3 => "offset does not fit 16 bits",
            _ => "unsupported instruction for a CO-RE relocation",
        })),
        _ => Err(CoreError::LocalMismatch {
            slot,
            found: w[1],
            expected,
        }),
    }
}

/// Apply every relocation of `prog` for `target`; the result carries the
/// target values and no relocations.
pub fn apply(prog: &crate::Program, target: &Btf) -> Result<crate::Program, CoreError> {
    apply_with_modules(prog, target, &[])
}

/// [`apply`] with kernel modules: a relocation whose root type has no
/// candidate in `vmlinux` is resolved against `modules` (split BTF on top
/// of `vmlinux`, as `/sys/kernel/btf/<module>` is).
pub fn apply_with_modules(
    prog: &crate::Program,
    vmlinux: &Btf,
    modules: &[&Btf],
) -> Result<crate::Program, CoreError> {
    let mut out = prog.clone();
    let ids = if prog.core_relos.iter().any(|r| r.spec.kind.needs_local_id()) {
        crate::btf_ext::local_root_ids(prog).map_err(|e| CoreError::BadAccess(e.to_string()))?
    } else {
        Vec::new()
    };
    for (i, r) in prog.core_relos.iter().enumerate() {
        let id = ids.get(i).copied();
        let local = r.spec.local_value_with(id)?;
        let value = r.spec.target_value_with(vmlinux, modules, id)?;
        patch(&mut out.insns, r.slot, local, value)?;
    }
    out.core_relos.clear();
    Ok(out)
}

/// The port build's encoding of local types and its error codes (see
/// `vesper/src/core.ves`).
mod port {
    use super::{CoreError, CoreSpec, LocalType, essential_name, tree};
    use crate::btf::Btf;

    /// `t` as the port's preorder word tree, with its names in a text pool.
    /// [`CoreSpec::target_value_with`] without modules: one call into the
    /// port, the root encoded into a buffer this thread reuses.
    pub(super) fn target_value(spec: &CoreSpec, target: &Btf) -> Result<u64, CoreError> {
        thread_local! {
            static SCRATCH: std::cell::RefCell<(Vec<u64>, Vec<u8>)> =
                const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
        }
        let (code, value, bad) = SCRATCH.with(|s| {
            let (w, text) = &mut *s.borrow_mut();
            w.clear();
            text.clear();
            node(&spec.root, w, text);
            let (mut value, mut bad) = (0, 0);
            let code = crate::port::ffi::core_target_value(
                spec.kind.code().into(),
                w,
                text,
                &spec.access,
                &target.table,
                &target.index,
                target.strings(),
                target.by_name(essential_name(spec.root.name())),
                &mut value,
                &mut bad,
            );
            (code, value, bad)
        });
        result(spec, code, value, bad)
    }

    /// Words and text bytes reserved up front for an encoded type.
    const ENCODE_CAPACITY: usize = 64;

    pub(super) fn encode(t: &LocalType) -> (Vec<u64>, Vec<u8>) {
        let mut w = Vec::with_capacity(ENCODE_CAPACITY);
        let mut text = Vec::with_capacity(ENCODE_CAPACITY);
        node(t, &mut w, &mut text);
        (w, text)
    }

    fn name(n: &str, w: &mut Vec<u64>, text: &mut Vec<u8>) {
        w.push(text.len() as u64);
        w.push(n.len() as u64);
        text.extend_from_slice(n.as_bytes());
    }

    fn node(t: &LocalType, w: &mut Vec<u64>, text: &mut Vec<u8>) {
        match t {
            LocalType::Void => w.extend([tree::VOID, 0, 0, 0, 0, 0]),
            LocalType::Int {
                name: n,
                size,
                signed,
            } => {
                w.push(tree::INT);
                name(n, w, text);
                w.extend([(*size).into(), (*signed).into(), 0]);
            }
            LocalType::Ptr(to) => {
                w.extend([tree::PTR, 0, 0, 0, 0, 0]);
                node(to, w, text);
            }
            LocalType::Array { elem, len } => {
                w.extend([tree::ARRAY, 0, 0, 0, 0, (*len).into()]);
                node(elem, w, text);
            }
            LocalType::Struct {
                name: n,
                union,
                size,
                members,
            } => {
                w.push(tree::STRUCT);
                name(n, w, text);
                w.extend([(*size).into(), (*union).into(), members.len() as u64]);
                for m in members {
                    name(&m.name, w, text);
                    w.push(m.offset.into());
                    match m.bitfield {
                        Some(b) => w.extend([1, b.bit_offset.into(), b.bits.into()]),
                        None => w.extend([0, 0, 0]),
                    }
                    node(&m.ty, w, text);
                }
            }
            LocalType::Enum {
                name: n,
                size,
                values,
            } => {
                w.push(tree::ENUM);
                name(n, w, text);
                w.extend([(*size).into(), 0, values.len() as u64]);
                for (vn, v) in values {
                    name(vn, w, text);
                    w.push(*v as u64);
                }
            }
        }
    }

    /// A port result code as the crate's result.
    pub(super) fn result(
        spec: &CoreSpec,
        code: u64,
        value: u64,
        bad: u64,
    ) -> Result<u64, CoreError> {
        Err(match code {
            crate::port::RESULT_OK => return Ok(value),
            1 => CoreError::BadAccess("empty access".into()),
            2 => CoreError::BadAccess(format!("member {bad}")),
            3 => CoreError::BadAccess(spec.access_string()),
            4 => CoreError::Bitfield(spec.describe()),
            5 => CoreError::BadAccess("not an enum".into()),
            6 => CoreError::BadAccess("enumerator index".into()),
            7 => CoreError::BadAccess(format!(
                "{:?} needs the local type id of the program BTF",
                spec.kind
            )),
            8 => CoreError::NoMatch(spec.describe()),
            _ => CoreError::Ambiguous(spec.describe()),
        })
    }
}

#[cfg(all(test, vesper_port))]
mod find_member_differential {
    use super::*;
    use crate::btf::BtfBuilder;

    fn sample_btf() -> (Btf, u32) {
        let mut b = BtfBuilder::new();
        let u32t = b.int("unsigned int", 4, false);
        let u64t = b.int("long unsigned int", 8, false);
        let inner = b.structure("", true, 8, &[("a", u32t, 0), ("b", u64t, 0)]);
        let outer = b.structure(
            "outer",
            false,
            16,
            &[("head", u32t, 0), ("", inner, 64), ("tail", u32t, 128)],
        );
        (Btf::parse(&b.finish()).unwrap(), outer)
    }

    #[test]
    fn vesper_find_member_matches_reference() {
        let (btf, outer) = sample_btf();
        for name in ["head", "a", "b", "tail", "missing", ""] {
            for depth in [0u32, MAX_MATCH_DEPTH, MAX_MATCH_DEPTH + 1] {
                assert_eq!(
                    find_member(&btf, outer, name, depth),
                    find_member_reference(&btf, outer, name, depth),
                    "name={name:?}, depth={depth}"
                );
            }
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_find_member() {
        const WARMUP: usize = 200;
        const ITERS: usize = 10_000;
        const EPOCHS: usize = 7;
        let (btf, outer) = sample_btf();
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
            let _ = std::hint::black_box(find_member(&btf, outer, "b", 0));
        };
        let mut rust = || {
            let _ = std::hint::black_box(find_member_reference(&btf, outer, "b", 0));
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
            "core::find_member port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(all(test, vesper_port))]
mod types_match_differential {
    use super::*;
    use crate::btf::BtfBuilder;

    fn sample_btf() -> (Btf, u32, u32, u32, u32) {
        let mut b = BtfBuilder::new();
        let u32t = b.int("unsigned int", 4, false);
        let i32t = b.int("int", 4, true);
        let arr = b.array(u32t, i32t, 4);
        let en = b.enumeration("mode", 4, &[("MODE_A", 0), ("MODE_B", 1)]);
        let st = b.structure("item___v1", false, 8, &[("x", u32t, 0), ("y", i32t, 32)]);
        let ptr_st = b.ptr(st);
        (Btf::parse(&b.finish()).unwrap(), u32t, arr, en, ptr_st)
    }

    #[test]
    fn vesper_types_match_matches_reference() {
        let (btf, u32t, arr, en, ptr_st) = sample_btf();
        let u32_local = LocalType::Int {
            name: "unsigned int".into(),
            size: 4,
            signed: false,
        };
        let i32_local = LocalType::Int {
            name: "int".into(),
            size: 4,
            signed: true,
        };
        let arr_local = LocalType::Array {
            elem: Box::new(u32_local.clone()),
            len: 4,
        };
        let enum_local = LocalType::Enum {
            name: "mode".into(),
            size: 4,
            values: vec![("MODE_A".into(), 0)],
        };
        let st_local = LocalType::Struct {
            name: "item___local".into(),
            union: false,
            size: 8,
            members: vec![LocalMember {
                name: "x".into(),
                offset: 0,
                bitfield: None,
                ty: u32_local.clone(),
            }],
        };
        let ptr_local = LocalType::Ptr(Box::new(st_local.clone()));
        for (local, id) in [
            (&LocalType::Void, 0u32),
            (&u32_local, u32t),
            (&i32_local, u32t),
            (&arr_local, arr),
            (&enum_local, en),
            (&ptr_local, ptr_st),
            (&st_local, ptr_st),
        ] {
            for behind_ptr in [false, true] {
                for depth in [0u32, MAX_MATCH_DEPTH, MAX_MATCH_DEPTH + 1] {
                    assert_eq!(
                        types_match(local, &btf, id, behind_ptr, depth),
                        types_match_reference(local, &btf, id, behind_ptr, depth),
                        "id={id}, behind_ptr={behind_ptr}, depth={depth}"
                    );
                }
            }
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_types_match() {
        const WARMUP: usize = 100;
        const ITERS: usize = 5_000;
        const EPOCHS: usize = 7;
        let (btf, u32t, _, _, ptr_st) = sample_btf();
        let st_local = LocalType::Struct {
            name: "item".into(),
            union: false,
            size: 8,
            members: vec![LocalMember {
                name: "x".into(),
                offset: 0,
                bitfield: None,
                ty: LocalType::Int {
                    name: "unsigned int".into(),
                    size: 4,
                    signed: false,
                },
            }],
        };
        let ptr_local = LocalType::Ptr(Box::new(st_local));
        let _ = u32t;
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
            let _ = std::hint::black_box(types_match(&ptr_local, &btf, ptr_st, false, 0));
        };
        let mut rust = || {
            let _ = std::hint::black_box(types_match_reference(&ptr_local, &btf, ptr_st, false, 0));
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
            "core::types_match port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(all(test, vesper_port))]
mod core_kind_from_code_differential {
    use super::*;

    #[test]
    fn vesper_core_kind_from_code_matches_reference() {
        for c in [0u32, 1, 6, 12, 13, 100, u32::MAX] {
            assert_eq!(
                CoreKind::from_code(c),
                CoreKind::from_code_reference(c),
                "c={c}"
            );
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_core_kind_from_code() {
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
            let _ = std::hint::black_box(CoreKind::from_code(7));
        };
        let mut rust = || {
            let _ = std::hint::black_box(CoreKind::from_code_reference(7));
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
            "core::CoreKind::from_code port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}
