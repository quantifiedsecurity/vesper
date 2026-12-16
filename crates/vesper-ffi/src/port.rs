#[allow(unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod binding;

use crate::sys::CLayoutMismatch;
use crate::{
    Declaration, Endian, FieldKind, FieldLayout, Integer, LayoutError, LayoutErrorKind, WireLayout,
    WireType,
};

const STATUS_OK: u64 = 0;
const STATUS_MALFORMED: u64 = 1;
const STATUS_MISMATCHES: u64 = 2;

const MISMATCH_SIZE: u64 = 1;
const MISMATCH_ALIGN: u64 = 2;
const MISMATCH_MISSING_FIELD: u64 = 3;
const MISMATCH_FIELD_OFFSET: u64 = 4;
const MISMATCH_FIELD_SIZE: u64 = 5;

const MISMATCH_HEADER_WORDS: usize = 2;
const MISMATCH_RECORD_WORDS: usize = 4;

pub(crate) fn c_ident(s: &str) -> bool {
    binding::ffi_c_ident(s.as_bytes())
}

pub(crate) fn header_valid(s: &str) -> bool {
    binding::ffi_header_valid(s.as_bytes())
}

pub(crate) fn check_c_layout(
    layout: &WireLayout,
    fields: &[(String, usize, usize)],
    output: &str,
) -> Result<(), Vec<CLayoutMismatch>> {
    let mut wire_names = Vec::new();
    let mut wire_meta = Vec::with_capacity(fields.len() * 3);
    for (path, offset, size) in fields {
        wire_names.extend_from_slice(path.as_bytes());
        wire_meta.push(path.len() as u64);
        wire_meta.push(*offset as u64);
        wire_meta.push(*size as u64);
    }
    let words = binding::ffi_check_c_layout(
        output.as_bytes(),
        &wire_names,
        &wire_meta,
        layout.size() as u64,
        layout.alignment() as u64,
    );
    match words.first().copied() {
        Some(STATUS_OK) => Ok(()),
        Some(STATUS_MALFORMED) => {
            let line = words.get(1).copied().unwrap_or(0) as usize;
            Err(vec![CLayoutMismatch::Malformed { line }])
        }
        Some(STATUS_MISMATCHES) => {
            let count = words.get(1).copied().unwrap_or(0) as usize;
            let mut problems = Vec::with_capacity(count);
            for i in 0..count {
                let base = MISMATCH_HEADER_WORDS + i * MISMATCH_RECORD_WORDS;
                let kind = words.get(base).copied().unwrap_or(0);
                let idx = words.get(base + 1).copied().unwrap_or(0) as usize;
                let wire = words.get(base + 2).copied().unwrap_or(0) as usize;
                let c = words.get(base + 3).copied().unwrap_or(0) as usize;
                match kind {
                    MISMATCH_SIZE => problems.push(CLayoutMismatch::Size { wire, c }),
                    MISMATCH_ALIGN => problems.push(CLayoutMismatch::Alignment { wire, c }),
                    MISMATCH_MISSING_FIELD => {
                        let field = fields.get(idx).map(|f| f.0.clone()).unwrap_or_default();
                        problems.push(CLayoutMismatch::MissingField { field });
                    }
                    MISMATCH_FIELD_OFFSET => {
                        let field = fields.get(idx).map(|f| f.0.clone()).unwrap_or_default();
                        problems.push(CLayoutMismatch::FieldOffset { field, wire, c });
                    }
                    MISMATCH_FIELD_SIZE => {
                        let field = fields.get(idx).map(|f| f.0.clone()).unwrap_or_default();
                        problems.push(CLayoutMismatch::FieldSize { field, wire, c });
                    }
                    _ => {}
                }
            }
            Err(problems)
        }
        _ => Err(vec![CLayoutMismatch::Malformed { line: 0 }]),
    }
}

pub(crate) fn blake3(bytes: &[u8]) -> [u8; blake3::OUT_LEN] {
    let digest = binding::ffi_blake3(bytes);
    let mut out = [0u8; blake3::OUT_LEN];
    out.copy_from_slice(&digest);
    out
}

// The wire layout compiler's table (vesper/src/lib.ves): the name blob and the
// declaration words, with every string a (start, length) range of the blob.
const LAYOUT_OK: u64 = 0;
const LAYOUT_HEADER_WORDS: usize = 5;
const LAYOUT_FIELD_RESULT_WORDS: usize = 9;
/// Word offset of the first layout in a successful result (after `LAYOUT_OK`).
const LAYOUT_BODY_AT: usize = 1;
// Offsets inside a layout header: `[name_start, name_len, size, align, field_count]`.
const HEADER_NAME: usize = 0;
const HEADER_SIZE: usize = 2;
const HEADER_ALIGN: usize = 3;
const HEADER_FIELDS: usize = 4;
// Offsets inside a field record:
// `[name_start, name_len, offset, size, align, kind, bits, signed, endian]`.
const FIELD_NAME: usize = 0;
const FIELD_OFFSET: usize = 2;
const FIELD_SIZE: usize = 3;
const FIELD_ALIGN: usize = 4;
const FIELD_KIND: usize = 5;
const FIELD_BITS: usize = 6;
const FIELD_SIGNED: usize = 7;
const FIELD_ENDIAN: usize = 8;
// Offsets inside an error record:
// `[1, kind, rec_start, rec_len, has_field, f_start, f_len, a, b, c, cycle_count, cycle...]`.
const ERR_AT_KIND: usize = 1;
const ERR_AT_RECORD: usize = 2;
const ERR_AT_HAS_FIELD: usize = 4;
const ERR_AT_FIELD: usize = 5;
const ERR_AT_DETAIL: usize = 7;
const ERR_AT_CYCLE_COUNT: usize = 10;
const ERR_AT_CYCLE: usize = 11;
/// Words per cycle entry: name start and name length.
const ERR_CYCLE_WORDS: usize = 2;

const TY_INTEGER: u64 = 0;
const TY_BYTE_ARRAY: u64 = 1;
const TY_ZERO_PAD: u64 = 2;
const TY_STRUCT: u64 = 3;
const TY_BOOL: u64 = 4;
const TY_SPARSE_ENUM: u64 = 5;
const TY_UNSUPPORTED: u64 = 6;

const ENDIAN_NATIVE: u64 = 0;
const ENDIAN_LITTLE: u64 = 1;
const ENDIAN_BIG: u64 = 2;

const KIND_INTEGER: u64 = 0;
const KIND_BYTES: u64 = 1;
const KIND_PADDING: u64 = 2;

const ERR_DUPLICATE_DECLARATION: u64 = 1;
const ERR_DUPLICATE_FIELD: u64 = 2;
const ERR_EMPTY_NAME: u64 = 3;
const ERR_UNKNOWN_STRUCT: u64 = 4;
const ERR_RECURSIVE_STRUCT: u64 = 5;
const ERR_DEPTH_LIMIT: u64 = 6;
const ERR_COMPLEXITY_LIMIT: u64 = 7;
const ERR_INVALID_INTEGER_WIDTH: u64 = 8;
const ERR_UNSUPPORTED_TYPE: u64 = 9;
const ERR_IMPLICIT_PADDING: u64 = 10;
const ERR_SIZE_OVERFLOW: u64 = 11;

const UNSUPPORTED_BOOL: u64 = 1;
const UNSUPPORTED_SPARSE_ENUM: u64 = 2;
const UNSUPPORTED_BOOL_TEXT: &str = "bool does not admit every bit pattern";
const UNSUPPORTED_SPARSE_ENUM_TEXT: &str = "sparse enum does not admit every bit pattern";

struct Table {
    names: Vec<u8>,
    meta: Vec<u64>,
}

impl Table {
    fn string(&mut self, text: &str) -> (u64, u64) {
        let start = self.names.len() as u64;
        self.names.extend_from_slice(text.as_bytes());
        (start, text.len() as u64)
    }
    fn range(&mut self, text: &str) {
        let (start, len) = self.string(text);
        self.meta.push(start);
        self.meta.push(len);
    }
}

fn encode<'a>(declarations: impl IntoIterator<Item = &'a Declaration>, root: &str) -> Table {
    let declarations: Vec<&Declaration> = declarations.into_iter().collect();
    let mut table = Table {
        names: Vec::new(),
        meta: Vec::new(),
    };
    table.meta.push(declarations.len() as u64);
    table.range(root);
    for declaration in declarations {
        table.range(&declaration.name);
        table.meta.push(declaration.fields.len() as u64);
        for field in &declaration.fields {
            table.range(&field.name);
            let (tag, p0, p1, p2) = match &field.ty {
                WireType::Integer(integer) => {
                    let endian = match integer.endian {
                        Endian::Native => ENDIAN_NATIVE,
                        Endian::Little => ENDIAN_LITTLE,
                        Endian::Big => ENDIAN_BIG,
                    };
                    (
                        TY_INTEGER,
                        u64::from(integer.bits),
                        u64::from(integer.signed),
                        endian,
                    )
                }
                WireType::ByteArray(n) => (TY_BYTE_ARRAY, *n as u64, 0, 0),
                WireType::ZeroPad(n) => (TY_ZERO_PAD, *n as u64, 0, 0),
                WireType::Struct(name) => {
                    let (start, len) = table.string(name);
                    (TY_STRUCT, start, len, 0)
                }
                WireType::Bool => (TY_BOOL, 0, 0, 0),
                WireType::SparseEnum => (TY_SPARSE_ENUM, 0, 0, 0),
                WireType::Unsupported(text) => {
                    let (start, len) = table.string(text);
                    (TY_UNSUPPORTED, start, len, 0)
                }
            };
            table.meta.extend_from_slice(&[tag, p0, p1, p2]);
        }
    }
    table
}

fn text(names: &[u8], start: u64, len: u64) -> String {
    let start = start as usize;
    String::from_utf8_lossy(&names[start..start + len as usize]).into_owned()
}

fn word(words: &[u64], at: usize) -> u64 {
    words.get(at).copied().unwrap_or(0)
}

fn layout_error(words: &[u64], names: &[u8]) -> LayoutError {
    let kind = word(words, ERR_AT_KIND);
    let record = text(
        names,
        word(words, ERR_AT_RECORD),
        word(words, ERR_AT_RECORD + 1),
    );
    let field = (word(words, ERR_AT_HAS_FIELD) != 0).then(|| {
        text(
            names,
            word(words, ERR_AT_FIELD),
            word(words, ERR_AT_FIELD + 1),
        )
    });
    let (a, b, c) = (
        word(words, ERR_AT_DETAIL),
        word(words, ERR_AT_DETAIL + 1),
        word(words, ERR_AT_DETAIL + 2),
    );
    let kind = match kind {
        ERR_DUPLICATE_DECLARATION => LayoutErrorKind::DuplicateDeclaration,
        ERR_DUPLICATE_FIELD => LayoutErrorKind::DuplicateField,
        ERR_EMPTY_NAME => LayoutErrorKind::EmptyName,
        ERR_UNKNOWN_STRUCT => LayoutErrorKind::UnknownStruct(record.clone()),
        ERR_RECURSIVE_STRUCT => {
            let count = word(words, ERR_AT_CYCLE_COUNT) as usize;
            let cycle = (0..count)
                .map(|i| {
                    let at = ERR_AT_CYCLE + ERR_CYCLE_WORDS * i;
                    text(names, word(words, at), word(words, at + 1))
                })
                .collect();
            LayoutErrorKind::RecursiveStruct(cycle)
        }
        ERR_DEPTH_LIMIT => LayoutErrorKind::DepthLimit,
        ERR_COMPLEXITY_LIMIT => LayoutErrorKind::ComplexityLimit,
        ERR_INVALID_INTEGER_WIDTH => LayoutErrorKind::InvalidIntegerWidth(a as u16),
        ERR_UNSUPPORTED_TYPE => LayoutErrorKind::UnsupportedType(match a {
            UNSUPPORTED_BOOL => UNSUPPORTED_BOOL_TEXT.into(),
            UNSUPPORTED_SPARSE_ENUM => UNSUPPORTED_SPARSE_ENUM_TEXT.into(),
            _ => text(names, b, c),
        }),
        ERR_IMPLICIT_PADDING => LayoutErrorKind::ImplicitPadding {
            offset: a as usize,
            alignment: b as usize,
            suggested_bytes: c as usize,
        },
        _ => {
            debug_assert_eq!(kind, ERR_SIZE_OVERFLOW);
            LayoutErrorKind::SizeOverflow
        }
    };
    LayoutError {
        record,
        field,
        kind,
    }
}

pub(crate) fn registry_check(declarations: &[Declaration]) -> Result<(), LayoutError> {
    let table = encode(declarations, "");
    let words = binding::ffi_registry_check(&table.names, &table.meta);
    match word(&words, 0) {
        LAYOUT_OK => Ok(()),
        _ => Err(layout_error(&words, &table.names)),
    }
}

pub(crate) fn compile_layout(
    declarations: &[&Declaration],
    root: &str,
) -> Result<WireLayout, LayoutError> {
    let table = encode(declarations.iter().copied(), root);
    let words = binding::ffi_compile_layout(&table.names, &table.meta);
    if word(&words, 0) != LAYOUT_OK {
        return Err(layout_error(&words, &table.names));
    }
    let mut at = LAYOUT_BODY_AT;
    Ok(read_layout(&words, &mut at, &table.names))
}

fn read_layout(words: &[u64], at: &mut usize, names: &[u8]) -> WireLayout {
    let name = text(
        names,
        word(words, *at + HEADER_NAME),
        word(words, *at + HEADER_NAME + 1),
    );
    let size = word(words, *at + HEADER_SIZE) as usize;
    let alignment = word(words, *at + HEADER_ALIGN) as usize;
    let count = word(words, *at + HEADER_FIELDS) as usize;
    *at += LAYOUT_HEADER_WORDS;
    let mut fields = Vec::with_capacity(count);
    for _ in 0..count {
        let base = *at;
        *at += LAYOUT_FIELD_RESULT_WORDS;
        let kind = match word(words, base + FIELD_KIND) {
            KIND_INTEGER => {
                let endian = match word(words, base + FIELD_ENDIAN) {
                    ENDIAN_LITTLE => Endian::Little,
                    ENDIAN_BIG => Endian::Big,
                    _ => Endian::Native,
                };
                FieldKind::Integer(Integer {
                    bits: word(words, base + FIELD_BITS) as u16,
                    signed: word(words, base + FIELD_SIGNED) != 0,
                    endian,
                })
            }
            KIND_BYTES => FieldKind::Bytes,
            KIND_PADDING => FieldKind::Padding,
            _ => FieldKind::Struct(Box::new(read_layout(words, at, names))),
        };
        fields.push(FieldLayout {
            name: text(
                names,
                word(words, base + FIELD_NAME),
                word(words, base + FIELD_NAME + 1),
            ),
            offset: word(words, base + FIELD_OFFSET) as usize,
            size: word(words, base + FIELD_SIZE) as usize,
            alignment: word(words, base + FIELD_ALIGN) as usize,
            kind,
        });
    }
    WireLayout {
        name,
        size,
        alignment,
        fields,
    }
}

pub(crate) use vsys::parse_library;
#[cfg(test)]
pub(crate) use vsys::{error_kind, parse_canonical};

mod vsys {
    use crate::sys::{Error, ErrorKind, LibraryDescriptor, Limits, decode_canonical, refusal};

    /// Result of `ffi_vsys_parse`: the first byte, then the payload.
    const VSYS_PARSED: u8 = 0;
    /// Bytes of the `u64` start and end positions of an error record.
    const VSYS_POSITION_BYTES: usize = 8;
    /// Bytes of the `u32` code of an error record.
    const VSYS_CODE_BYTES: usize = 4;
    /// Offsets inside an error record `[1, kind, start, end, code, message..]`.
    const VSYS_AT_KIND: usize = 1;
    const VSYS_AT_START: usize = 2;
    const VSYS_AT_END: usize = VSYS_AT_START + VSYS_POSITION_BYTES;
    const VSYS_AT_CODE: usize = VSYS_AT_END + VSYS_POSITION_BYTES;
    const VSYS_AT_MESSAGE: usize = VSYS_AT_CODE + VSYS_CODE_BYTES;

    /// Why the Vesper `.vsys` parser refused a library: its error kind (the
    /// discriminant of `sys::ErrorKind` plus one), the byte range it blames,
    /// the site's code and Rust's message text.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct VsysRefusal {
        pub(crate) kind: u8,
        pub(crate) start: u64,
        pub(crate) end: u64,
        pub(crate) code: u32,
        pub(crate) message: String,
    }

    /// The error kinds of `@vesper/vsys`' refusals, as numbered in `lexer.ves`.
    const KIND_SYNTAX: u8 = 1;
    const KIND_LIMIT: u8 = 2;
    const KIND_TYPE: u8 = 3;
    const KIND_DUPLICATE: u8 = 4;
    const KIND_UNSUPPORTED: u8 = 5;
    const KIND_TARGET: u8 = 6;
    const KIND_LINK: u8 = 7;

    /// The `sys` error kind `kind` numbers; `None` for a number `@vesper/vsys`
    /// does not use.
    pub(crate) fn error_kind(kind: u8) -> Option<ErrorKind> {
        match kind {
            KIND_SYNTAX => Some(ErrorKind::Syntax),
            KIND_LIMIT => Some(ErrorKind::Limit),
            KIND_TYPE => Some(ErrorKind::Type),
            KIND_DUPLICATE => Some(ErrorKind::Duplicate),
            KIND_UNSUPPORTED => Some(ErrorKind::Unsupported),
            KIND_TARGET => Some(ErrorKind::Target),
            KIND_LINK => Some(ErrorKind::Link),
            _ => None,
        }
    }

    /// The descriptor of the library `source`, parsed by `@vesper/vsys` under
    /// `limits` (already checked) and decoded from its canonical bytes.
    pub(crate) fn parse_library(source: &str, limits: Limits) -> Result<LibraryDescriptor, Error> {
        match parse_canonical(source, limits) {
            Ok(bytes) => decode_canonical(&bytes),
            Err(why) => Err(refusal(
                error_kind(why.kind).unwrap_or(ErrorKind::Syntax),
                why.start as usize..why.end as usize,
                why.message,
            )),
        }
    }

    fn le_word(bytes: &[u8], at: usize, width: usize) -> u64 {
        bytes.get(at..at + width).map_or(0, |b| {
            b.iter().rev().fold(0, |n, &byte| n << 8 | u64::from(byte))
        })
    }

    /// The canonical bytes of the library `source`, parsed by `@vesper/vsys`
    /// under `limits`.
    pub(crate) fn parse_canonical(source: &str, limits: Limits) -> Result<Vec<u8>, VsysRefusal> {
        let words = [
            limits.source_bytes,
            limits.tokens,
            limits.functions,
            limits.parameters,
            limits.enums,
            limits.variants,
            limits.string_bytes,
            limits.canonical_bytes,
            limits.wire_structs,
            limits.wire_fields,
        ]
        .map(|limit| limit as u64);
        let mut bytes = super::binding::ffi_vsys_parse(source.as_bytes(), &words);
        if bytes.first() == Some(&VSYS_PARSED) {
            bytes.remove(0);
            return Ok(bytes);
        }
        Err(VsysRefusal {
            kind: bytes.get(VSYS_AT_KIND).copied().unwrap_or(0),
            start: le_word(&bytes, VSYS_AT_START, VSYS_POSITION_BYTES),
            end: le_word(&bytes, VSYS_AT_END, VSYS_POSITION_BYTES),
            code: le_word(&bytes, VSYS_AT_CODE, VSYS_CODE_BYTES) as u32,
            message: String::from_utf8_lossy(bytes.get(VSYS_AT_MESSAGE..).unwrap_or_default())
                .into_owned(),
        })
    }
}
