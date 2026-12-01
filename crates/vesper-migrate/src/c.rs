//! C header front end over a preprocessor-free subset, parsed with `lang-c`.
//!
//! `lang-c` needs preprocessed input. Rather than run a host preprocessor
//! (which differs across Linux, macOS and Windows CI), this front end accepts
//! a documented subset and rejects every other directive with
//! [`ErrorKind::Preprocessor`]:
//!
//! * comments (removed before parsing);
//! * `#include <stdint.h>`, `<stddef.h>`, `<stdbool.h>` (their types are
//!   built in);
//! * `#pragma once`, and include guards `#ifndef X` / `#define X` / `#endif`
//!   where the `#define` has no replacement list;
//! * `#ifdef __cplusplus` ... `#endif` blocks, which are skipped (the usual
//!   `extern "C" {` wrapper).
//!
//! Supported declarations: function prototypes, `struct` and `enum`
//! definitions, `typedef`s, pointers with const-ness, arrays and the
//! fixed-width integers. `int`/`unsigned`/`short`/`long long` are accepted
//! because they have one width on every supported target; `long`, plain
//! `char`, floating point, unions, bit-fields, variadics, function pointers and
//! globals are refused with a typed reason.

use std::collections::{BTreeMap, BTreeSet};

use lang_c::ast::{
    ArraySize, BinaryOperator, Constant, DeclarationSpecifier, Declarator, DeclaratorKind,
    DerivedDeclarator, Ellipsis, Expression, ExternalDeclaration, IntegerBase, IntegerSize,
    PointerQualifier, SpecifierQualifier, StorageClassSpecifier, StructDeclaration, StructKind,
    StructType, TypeQualifier, TypeSpecifier, UnaryOperator,
};
use lang_c::driver::{Config, Flavor, parse_preprocessed};
use vesper_ffi::{Declaration, Endian, Field, Integer, WireType};

use crate::{
    Access, ErrorKind, LiftedEnum, LiftedField, LiftedFunction, LiftedParam, LiftedStruct, Limits,
    MigrateError, Migration, Mode, Origin, PointerAccess, Refusal, RefusalReason, Scalar, SysParam,
    SysPointee, SysSignature, SysValue,
};

/// Types of `<stdint.h>`, `<stddef.h>` and `<stdbool.h>` that are built in.
const PRELUDE: &[(&str, &str)] = &[
    ("uint8_t", "unsigned char"),
    ("int8_t", "signed char"),
    ("uint16_t", "unsigned short"),
    ("int16_t", "short"),
    ("uint32_t", "unsigned int"),
    ("int32_t", "int"),
    ("uint64_t", "unsigned long long"),
    ("int64_t", "long long"),
    ("size_t", "unsigned long long"),
    ("uintptr_t", "unsigned long long"),
    ("intptr_t", "long long"),
    ("ptrdiff_t", "long long"),
    ("bool", "_Bool"),
];

#[cfg(feature = "vesper-port")]
fn builtin(name: &str) -> Option<CType> {
    match crate::binding::migrate_c_builtin_tag(name.as_bytes()) {
        1 => Some(CType::Scalar(Scalar::U8)),
        2 => Some(CType::Scalar(Scalar::I8)),
        3 => Some(CType::Scalar(Scalar::U16)),
        4 => Some(CType::Scalar(Scalar::I16)),
        5 => Some(CType::Scalar(Scalar::U32)),
        6 => Some(CType::Scalar(Scalar::I32)),
        7 => Some(CType::Scalar(Scalar::U64)),
        8 => Some(CType::Scalar(Scalar::I64)),
        9 => Some(CType::Scalar(Scalar::Usize)),
        10 => Some(CType::CBool),
        _ => None,
    }
}

#[cfg(not(feature = "vesper-port"))]
fn builtin(name: &str) -> Option<CType> {
    Some(match name {
        "uint8_t" => CType::Scalar(Scalar::U8),
        "int8_t" => CType::Scalar(Scalar::I8),
        "uint16_t" => CType::Scalar(Scalar::U16),
        "int16_t" => CType::Scalar(Scalar::I16),
        "uint32_t" => CType::Scalar(Scalar::U32),
        "int32_t" => CType::Scalar(Scalar::I32),
        "uint64_t" => CType::Scalar(Scalar::U64),
        "int64_t" => CType::Scalar(Scalar::I64),
        "size_t" | "uintptr_t" => CType::Scalar(Scalar::Usize),
        "intptr_t" | "ptrdiff_t" => CType::Scalar(Scalar::I64),
        "bool" => CType::CBool,
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CType {
    Void,
    Scalar(Scalar),
    CBool,
    Struct(String),
    Enum(String),
    Pointer {
        pointee: Box<CType>,
        pointee_const: bool,
        /// Clang `_Nonnull` / `_Nullable` on this pointer, if written.
        nullability: Nullability,
    },
    Array {
        elem: Box<CType>,
        len: Option<u64>,
        elem_const: bool,
    },
    Refused(RefusalReason, String),
}

/// Nullability a header states for one pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Nullability {
    /// Nothing written: C pointers may be null, so lifted as `Option`.
    Unspecified,
    /// `_Nonnull`, or listed by `__attribute__((nonnull))`.
    Nonnull,
    /// `_Nullable`.
    Nullable,
}

/// Pointer parameters named non-null by GNU `__attribute__((nonnull))` on a
/// function: every pointer (no arguments) or 1-based parameter indices.
#[derive(Debug, Clone, PartialEq, Eq)]
enum NonnullAttr {
    None,
    All,
    Indices(BTreeSet<usize>),
}

/// Collect `nonnull(...)` and `returns_nonnull` from attribute lists.
fn function_attributes<'a>(
    lists: impl IntoIterator<Item = &'a [lang_c::span::Node<lang_c::ast::Extension>]>,
    consts: &BTreeMap<String, i128>,
) -> Result<(NonnullAttr, bool), String> {
    let mut nonnull = NonnullAttr::None;
    let mut returns_nonnull = false;
    for list in lists {
        for ext in list {
            let lang_c::ast::Extension::Attribute(a) = &ext.node else {
                continue;
            };
            #[cfg(feature = "vesper-port")]
            let attr_tag = crate::binding::migrate_c_attr_tag(a.name.node.as_bytes());
            #[cfg(not(feature = "vesper-port"))]
            let attr_tag = match a.name.node.as_str() {
                "nonnull" | "__nonnull__" => 1u8,
                "returns_nonnull" | "__returns_nonnull__" => 2,
                _ => 0,
            };
            match attr_tag {
                1 => {
                    let current_kind = match &nonnull {
                        NonnullAttr::None => 0u8,
                        NonnullAttr::All => 1,
                        NonnullAttr::Indices(_) => 2,
                    };
                    #[cfg(feature = "vesper-port")]
                    let step = crate::binding::migrate_c_nonnull_attr_step(
                        current_kind,
                        a.arguments.is_empty(),
                    );
                    #[cfg(not(feature = "vesper-port"))]
                    let step = if a.arguments.is_empty() {
                        0u8
                    } else if current_kind == 1 {
                        1
                    } else {
                        2
                    };
                    match step {
                        0 => {
                            nonnull = NonnullAttr::All;
                        }
                        1 => {}
                        _ => {
                            let mut set = match std::mem::replace(&mut nonnull, NonnullAttr::None) {
                                NonnullAttr::Indices(set) => set,
                                _ => BTreeSet::new(),
                            };
                            for arg in &a.arguments {
                                let evaluated =
                                    eval(&arg.node, consts).and_then(|v| i64::try_from(v).ok());
                                let eval_ok = evaluated.is_some();
                                let val = evaluated.unwrap_or(0);
                                #[cfg(feature = "vesper-port")]
                                let valid =
                                    crate::binding::migrate_c_nonnull_arg_valid(eval_ok, val);
                                #[cfg(not(feature = "vesper-port"))]
                                let valid = eval_ok && val >= 1;
                                if !valid {
                                    return Err(
                                        "`nonnull` arguments must be 1-based parameter indices"
                                            .to_owned(),
                                    );
                                }
                                set.insert(val as usize);
                            }
                            nonnull = NonnullAttr::Indices(set);
                        }
                    }
                }
                2 => returns_nonnull = true,
                _ => {}
            }
        }
    }
    Ok((nonnull, returns_nonnull))
}

#[cfg(feature = "vesper-port")]
fn nullability(quals: &[lang_c::span::Node<PointerQualifier>]) -> Nullability {
    let tags: Vec<u8> = quals
        .iter()
        .map(|q| match &q.node {
            PointerQualifier::TypeQualifier(t) => match t.node {
                TypeQualifier::Nonnull => 1u8,
                TypeQualifier::Nullable => 2u8,
                _ => 0u8,
            },
            _ => 0u8,
        })
        .collect();
    match crate::binding::migrate_c_nullability(&tags) {
        1 => Nullability::Nonnull,
        2 => Nullability::Nullable,
        _ => Nullability::Unspecified,
    }
}

#[cfg(not(feature = "vesper-port"))]
fn nullability(quals: &[lang_c::span::Node<PointerQualifier>]) -> Nullability {
    let mut n = Nullability::Unspecified;
    for q in quals {
        if let PointerQualifier::TypeQualifier(t) = &q.node {
            match t.node {
                TypeQualifier::Nonnull => n = Nullability::Nonnull,
                TypeQualifier::Nullable => n = Nullability::Nullable,
                _ => {}
            }
        }
    }
    n
}

impl CType {
    #[cfg(feature = "vesper-port")]
    fn vesper(&self) -> String {
        let (kind, has_len, len, owned_inner): (u8, bool, u64, String) = match self {
            Self::Void => (0, false, 0, String::new()),
            Self::CBool => (1, false, 0, String::new()),
            Self::Scalar(s) => (2, false, 0, s.name().to_owned()),
            Self::Struct(n) | Self::Enum(n) => (2, false, 0, n.clone()),
            Self::Pointer { pointee, .. } => (3, false, 0, pointee.vesper()),
            Self::Array {
                elem, len: Some(n), ..
            } => (4, true, *n, elem.vesper()),
            Self::Array {
                elem, len: None, ..
            } => (4, false, 0, elem.vesper()),
            Self::Refused(..) => (5, false, 0, String::new()),
        };
        let mut out = vec![0u8; owned_inner.len() + 40];
        let written = crate::binding::migrate_render_ctype_vesper(
            kind,
            has_len,
            len,
            owned_inner.as_bytes(),
            &mut out,
        ) as usize;
        out.truncate(written);
        String::from_utf8(out).unwrap_or_default()
    }

    #[cfg(not(feature = "vesper-port"))]
    fn vesper(&self) -> String {
        match self {
            Self::Void => "Unit".into(),
            Self::Scalar(s) => s.name().into(),
            Self::CBool => "bool".into(),
            Self::Struct(n) | Self::Enum(n) => n.clone(),
            Self::Pointer { pointee, .. } => format!("NullablePtr[{}]", pointee.vesper()),
            Self::Array {
                elem, len: Some(n), ..
            } => format!("[{}; {n}]", elem.vesper()),
            Self::Array {
                elem, len: None, ..
            } => format!("[{}]", elem.vesper()),
            Self::Refused(..) => "<refused>".into(),
        }
    }
}

/// Strip comments, keeping newlines so line numbers stay correct.
#[cfg(feature = "vesper-port")]
const STATUS_SHIFT: u32 = 32;
#[cfg(feature = "vesper-port")]
const PAYLOAD_MASK: u64 = 0xffff_ffff;

#[cfg(feature = "vesper-port")]
const STRIP_OK: u64 = 0;
#[cfg(feature = "vesper-port")]
const STRIP_UNTERMINATED_BLOCK: u64 = 1;
#[cfg(feature = "vesper-port")]
const STRIP_UNTERMINATED_LIT: u64 = 2;

#[cfg(feature = "vesper-port")]
const FILTER_OK: u64 = 0;
#[cfg(feature = "vesper-port")]
const FILTER_LINE_CONTINUATION: u64 = 1;
#[cfg(feature = "vesper-port")]
const FILTER_BAD_INCLUDE: u64 = 2;
#[cfg(feature = "vesper-port")]
const FILTER_BAD_DEFINE: u64 = 3;
#[cfg(feature = "vesper-port")]
const FILTER_UNMATCHED_ENDIF: u64 = 4;
#[cfg(feature = "vesper-port")]
const FILTER_UNSUPPORTED_DIRECTIVE: u64 = 5;
#[cfg(feature = "vesper-port")]
const FILTER_UNTERMINATED_COND: u64 = 6;

/// Strips `//` and `/* ... */` comments from a C header via `@vesper/migrate`.
#[cfg(feature = "vesper-port")]
pub fn strip_comments(src: &str) -> Result<String, MigrateError> {
    let bytes = src.as_bytes();
    let mut out = vec![0u8; bytes.len()];
    let packed = crate::binding::migrate_strip_comments(bytes, &mut out);
    let status = packed >> STATUS_SHIFT;
    let payload = (packed & PAYLOAD_MASK) as usize;
    match status {
        STRIP_OK => {
            out.truncate(payload);
            String::from_utf8(out)
                .map_err(|_| MigrateError::new(ErrorKind::Syntax, None, "header is not UTF-8"))
        }
        STRIP_UNTERMINATED_BLOCK => Err(MigrateError::new(
            ErrorKind::Syntax,
            Some(payload),
            "unterminated block comment",
        )),
        STRIP_UNTERMINATED_LIT => Err(MigrateError::new(
            ErrorKind::Syntax,
            Some(payload),
            "unterminated literal",
        )),
        _ => Err(MigrateError::new(
            ErrorKind::Syntax,
            None,
            "unexpected comment stripper status",
        )),
    }
}

/// Blank every accepted directive (and skipped `__cplusplus` blocks) and
/// reject the rest via `@vesper/migrate`.
#[cfg(feature = "vesper-port")]
pub fn filter_directives(src: &str) -> Result<String, MigrateError> {
    let bytes = src.as_bytes();
    let mut out = vec![0u8; bytes.len()];
    let packed = crate::binding::migrate_filter_directives(bytes, &mut out);
    let status = packed >> STATUS_SHIFT;
    let payload = (packed & PAYLOAD_MASK) as usize;
    match status {
        FILTER_OK => {
            out.truncate(payload);
            String::from_utf8(out)
                .map_err(|_| MigrateError::new(ErrorKind::Syntax, None, "header is not UTF-8"))
        }
        FILTER_LINE_CONTINUATION => Err(MigrateError::new(
            ErrorKind::Preprocessor,
            Some(payload),
            "line continuations are outside the supported subset",
        )),
        FILTER_BAD_INCLUDE => Err(MigrateError::new(
            ErrorKind::Preprocessor,
            Some(payload),
            "only <stdint.h>, <stddef.h> and <stdbool.h> may be included; inline other headers",
        )),
        FILTER_BAD_DEFINE => Err(MigrateError::new(
            ErrorKind::Preprocessor,
            Some(payload),
            "macros are outside the supported subset (only include guards)",
        )),
        FILTER_UNMATCHED_ENDIF => Err(MigrateError::new(
            ErrorKind::Preprocessor,
            Some(payload),
            "#endif without a matching conditional",
        )),
        FILTER_UNSUPPORTED_DIRECTIVE => Err(MigrateError::new(
            ErrorKind::Preprocessor,
            Some(payload),
            "preprocessor directive outside the supported subset",
        )),
        FILTER_UNTERMINATED_COND => Err(MigrateError::new(
            ErrorKind::Preprocessor,
            None,
            "unterminated conditional",
        )),
        _ => Err(MigrateError::new(
            ErrorKind::Preprocessor,
            None,
            "unexpected directive filter status",
        )),
    }
}

/// Strips `//` and `/* ... */` comments from a C header.
#[cfg(not(feature = "vesper-port"))]
pub fn strip_comments(src: &str) -> Result<String, MigrateError> {
    let b = src.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    let mut line = 1;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let start = line;
                i += 2;
                loop {
                    if i + 1 >= b.len() {
                        return Err(MigrateError::new(
                            ErrorKind::Syntax,
                            Some(start),
                            "unterminated block comment",
                        ));
                    }
                    if b[i] == b'*' && b[i + 1] == b'/' {
                        i += 2;
                        out.push(b' ');
                        break;
                    }
                    if b[i] == b'\n' {
                        line += 1;
                        out.push(b'\n');
                    }
                    i += 1;
                }
            }
            q @ (b'"' | b'\'') => {
                out.push(q);
                i += 1;
                while i < b.len() && b[i] != q {
                    if b[i] == b'\n' {
                        return Err(MigrateError::new(
                            ErrorKind::Syntax,
                            Some(line),
                            "unterminated literal",
                        ));
                    }
                    if b[i] == b'\\' && i + 1 < b.len() {
                        out.push(b[i]);
                        i += 1;
                    }
                    out.push(b[i]);
                    i += 1;
                }
                if i < b.len() {
                    out.push(q);
                    i += 1;
                }
            }
            c => {
                if c == b'\n' {
                    line += 1;
                }
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out)
        .map_err(|_| MigrateError::new(ErrorKind::Syntax, None, "header is not UTF-8"))
}

#[cfg(not(feature = "vesper-port"))]
fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(not(feature = "vesper-port"))]
#[derive(PartialEq)]
enum Cond {
    Guard,
    Cplusplus,
}

/// Blank every accepted directive (and skipped `__cplusplus` blocks) and
/// reject the rest.
#[cfg(not(feature = "vesper-port"))]
pub fn filter_directives(src: &str) -> Result<String, MigrateError> {
    let mut out = String::with_capacity(src.len());
    let mut stack: Vec<Cond> = vec![];
    let mut skip_depth = 0usize;
    for (index, raw) in src.split('\n').enumerate() {
        let line_no = index + 1;
        let err = |msg: &str| MigrateError::new(ErrorKind::Preprocessor, Some(line_no), msg);
        if index > 0 {
            out.push('\n');
        }
        let line = raw.trim();
        if line.ends_with('\\') {
            return Err(err("line continuations are outside the supported subset"));
        }
        let Some(directive) = line.strip_prefix('#') else {
            if skip_depth == 0 {
                out.push_str(raw);
            }
            continue;
        };
        let mut words = directive.split_whitespace();
        let name = words.next().unwrap_or("");
        let args: Vec<&str> = words.collect();
        if skip_depth > 0 {
            match name {
                "if" | "ifdef" | "ifndef" => skip_depth += 1,
                "endif" => {
                    skip_depth -= 1;
                    if skip_depth == 0 {
                        stack.pop();
                    }
                }
                _ => {}
            }
            continue;
        }
        match (name, args.as_slice()) {
            ("include", [h]) if matches!(*h, "<stdint.h>" | "<stddef.h>" | "<stdbool.h>") => {}
            ("include", _) => {
                return Err(err(
                    "only <stdint.h>, <stddef.h> and <stdbool.h> may be included; inline other headers",
                ));
            }
            ("pragma", ["once"]) => {}
            ("ifndef", [g]) if is_ident(g) => stack.push(Cond::Guard),
            ("define", [g]) if is_ident(g) && stack.last() == Some(&Cond::Guard) => {}
            ("define", _) => {
                return Err(err(
                    "macros are outside the supported subset (only include guards)",
                ));
            }
            ("ifdef", ["__cplusplus"]) => {
                stack.push(Cond::Cplusplus);
                skip_depth = 1;
            }
            ("endif", []) => {
                if stack.pop().is_none() {
                    return Err(err("#endif without a matching conditional"));
                }
            }
            _ => return Err(err("preprocessor directive outside the supported subset")),
        }
    }
    if !stack.is_empty() {
        return Err(MigrateError::new(
            ErrorKind::Preprocessor,
            None,
            "unterminated conditional",
        ));
    }
    Ok(out)
}

struct Ctx {
    typedefs: BTreeMap<String, CType>,
    structs: Vec<LiftedStruct>,
    struct_names: BTreeSet<String>,
    enums: Vec<LiftedEnum>,
    enum_names: BTreeSet<String>,
    constants: BTreeMap<String, i128>,
    functions: Vec<LiftedFunction>,
    refusals: Vec<Refusal>,
    items: usize,
    limits: Limits,
    anonymous: usize,
}

impl Ctx {
    fn count_item(&mut self) -> Result<(), MigrateError> {
        #[cfg(feature = "vesper-port")]
        let exceeded = {
            let mut c = [self.items as u64];
            let res = crate::binding::migrate_bump_exceeds_budget(&mut c, self.limits.items as u64);
            self.items = c[0] as usize;
            res
        };
        #[cfg(not(feature = "vesper-port"))]
        let exceeded = {
            self.items += 1;
            crate::exceeds_budget(self.items as u64, self.limits.items as u64)
        };
        if exceeded {
            return Err(MigrateError::new(
                ErrorKind::Limit,
                None,
                "item budget exceeded",
            ));
        }
        Ok(())
    }
}

#[cfg(feature = "vesper-port")]
fn int_specifiers(spec: &[&TypeSpecifier]) -> CType {
    let tags: Vec<u8> = spec
        .iter()
        .map(|s| match s {
            TypeSpecifier::Signed => 1u8,
            TypeSpecifier::Unsigned => 2u8,
            TypeSpecifier::Char => 3u8,
            TypeSpecifier::Short => 4u8,
            TypeSpecifier::Int => 5u8,
            TypeSpecifier::Long => 6u8,
            _ => 0u8,
        })
        .collect();
    match crate::binding::migrate_c_int_specifiers(&tags) {
        1 => CType::Scalar(Scalar::U8),
        2 => CType::Scalar(Scalar::I8),
        3 => CType::Scalar(Scalar::U16),
        4 => CType::Scalar(Scalar::I16),
        5 => CType::Scalar(Scalar::U32),
        6 => CType::Scalar(Scalar::I32),
        7 => CType::Scalar(Scalar::U64),
        8 => CType::Scalar(Scalar::I64),
        100 => CType::Refused(
            RefusalReason::UnsupportedType,
            "mixed type specifiers".into(),
        ),
        101 => CType::Refused(
            RefusalReason::PlatformDependentWidth,
            "plain `char` has implementation-defined signedness; use int8_t/uint8_t".into(),
        ),
        102 => CType::Refused(
            RefusalReason::PlatformDependentWidth,
            "`long` is 32-bit on Windows and 64-bit on LP64 targets; use a fixed-width integer"
                .into(),
        ),
        _ => CType::Refused(
            RefusalReason::UnsupportedType,
            "unsupported integer specifier combination".into(),
        ),
    }
}

#[cfg(not(feature = "vesper-port"))]
fn int_specifiers(spec: &[&TypeSpecifier]) -> CType {
    let (mut signed, mut unsigned, mut chars, mut shorts, mut ints, mut longs) = (0, 0, 0, 0, 0, 0);
    for s in spec {
        match s {
            TypeSpecifier::Signed => signed += 1,
            TypeSpecifier::Unsigned => unsigned += 1,
            TypeSpecifier::Char => chars += 1,
            TypeSpecifier::Short => shorts += 1,
            TypeSpecifier::Int => ints += 1,
            TypeSpecifier::Long => longs += 1,
            _ => {
                return CType::Refused(
                    RefusalReason::UnsupportedType,
                    "mixed type specifiers".into(),
                );
            }
        }
    }
    let sign_ok = signed + unsigned <= 1 && ints <= 1;
    let s = |sg, us| if unsigned == 1 { us } else { sg };
    match (sign_ok, chars, shorts, longs) {
        (true, 1, 0, 0) if ints == 0 && signed + unsigned == 1 => {
            CType::Scalar(s(Scalar::I8, Scalar::U8))
        }
        (true, 1, 0, 0) if ints == 0 => CType::Refused(
            RefusalReason::PlatformDependentWidth,
            "plain `char` has implementation-defined signedness; use int8_t/uint8_t".into(),
        ),
        (true, 0, 1, 0) => CType::Scalar(s(Scalar::I16, Scalar::U16)),
        (true, 0, 0, 0) => CType::Scalar(s(Scalar::I32, Scalar::U32)),
        (true, 0, 0, 1) => CType::Refused(
            RefusalReason::PlatformDependentWidth,
            "`long` is 32-bit on Windows and 64-bit on LP64 targets; use a fixed-width integer"
                .into(),
        ),
        (true, 0, 0, 2) => CType::Scalar(s(Scalar::I64, Scalar::U64)),
        _ => CType::Refused(
            RefusalReason::UnsupportedType,
            "unsupported integer specifier combination".into(),
        ),
    }
}

/// Evaluate an enumerator or array-size constant expression.
///
/// C evaluates these in `int` (C11 6.7.2.2 requires enumerator values to be
/// representable as `int`). The evaluator models signed `int` arithmetic only:
/// unsigned or long literals, and any intermediate value outside the `int`
/// range (overflow is undefined, an out-of-range literal changes type), make
/// the expression unsupported rather than silently computed in wider math.
#[cfg(feature = "vesper-port")]
fn eval_int_literal(radix: u8, digits: &str) -> Option<i128> {
    let mut out = [0u64];
    crate::binding::migrate_c_eval_int_literal(radix, digits.as_bytes(), &mut out)
        .then(|| i128::from(out[0]))
}

#[cfg(not(feature = "vesper-port"))]
fn eval_int_literal(radix: u8, digits: &str) -> Option<i128> {
    let v = if digits.is_empty() {
        0
    } else {
        i128::from(u64::from_str_radix(digits, u32::from(radix)).ok()?)
    };
    (i128::from(i32::MIN)..=i128::from(i32::MAX))
        .contains(&v)
        .then_some(v)
}

#[cfg(feature = "vesper-port")]
fn eval_unary(is_minus: bool, v: i128) -> Option<i128> {
    let v64 = i64::try_from(v).ok()?;
    let mut out = [0u64];
    crate::binding::migrate_c_eval_unary(is_minus, v64 as u64, &mut out)
        .then(|| i128::from(out[0] as i64))
}

#[cfg(not(feature = "vesper-port"))]
fn eval_unary(is_minus: bool, v: i128) -> Option<i128> {
    let res = if is_minus { -v } else { v };
    (i128::from(i32::MIN)..=i128::from(i32::MAX))
        .contains(&res)
        .then_some(res)
}

#[cfg(feature = "vesper-port")]
fn eval_binary(op: &BinaryOperator, l: i128, r: i128) -> Option<i128> {
    let kind = match op {
        BinaryOperator::Plus => 0,
        BinaryOperator::Minus => 1,
        BinaryOperator::Multiply => 2,
        BinaryOperator::ShiftLeft => 3,
        BinaryOperator::BitwiseOr => 4,
        _ => return None,
    };
    let l64 = i64::try_from(l).ok()?;
    let r64 = i64::try_from(r).ok()?;
    let mut out = [0u64];
    crate::binding::migrate_c_eval_binary(kind, l64 as u64, r64 as u64, &mut out)
        .then(|| i128::from(out[0] as i64))
}

#[cfg(not(feature = "vesper-port"))]
fn eval_binary(op: &BinaryOperator, l: i128, r: i128) -> Option<i128> {
    let v = match op {
        BinaryOperator::Plus => l + r,
        BinaryOperator::Minus => l - r,
        BinaryOperator::Multiply => l * r,
        BinaryOperator::ShiftLeft if l >= 0 && (0..31).contains(&r) => l << r,
        BinaryOperator::BitwiseOr => l | r,
        _ => return None,
    };
    (i128::from(i32::MIN)..=i128::from(i32::MAX))
        .contains(&v)
        .then_some(v)
}

fn eval(e: &Expression, consts: &BTreeMap<String, i128>) -> Option<i128> {
    match e {
        Expression::Constant(c) => match &c.node {
            Constant::Integer(i) => {
                let base_kind = match i.base {
                    IntegerBase::Decimal => 0u8,
                    IntegerBase::Octal => 1,
                    IntegerBase::Hexadecimal => 2,
                    IntegerBase::Binary => 3,
                };
                #[cfg(feature = "vesper-port")]
                let radix = crate::binding::migrate_c_eval_int_radix(
                    i.suffix.unsigned,
                    i.suffix.size == IntegerSize::Int,
                    i.suffix.imaginary,
                    base_kind,
                );
                #[cfg(not(feature = "vesper-port"))]
                let radix =
                    if i.suffix.unsigned || i.suffix.size != IntegerSize::Int || i.suffix.imaginary
                    {
                        0u8
                    } else {
                        match base_kind {
                            0 => 10,
                            1 => 8,
                            2 => 16,
                            _ => 2,
                        }
                    };
                if radix == 0 {
                    return None;
                }
                eval_int_literal(radix, &i.number)
            }
            _ => None,
        },
        Expression::Identifier(id) => {
            let val = consts.get(&id.node.name).copied();
            #[cfg(feature = "vesper-port")]
            let in_range = {
                let (found, fits_i64, bits) = match val.and_then(|v| i64::try_from(v).ok()) {
                    Some(n) => (true, true, n as u64),
                    None => (val.is_some(), false, 0u64),
                };
                crate::binding::migrate_c_eval_ident_in_i32(found, fits_i64, bits)
            };
            #[cfg(not(feature = "vesper-port"))]
            let in_range =
                val.is_some_and(|v| (i128::from(i32::MIN)..=i128::from(i32::MAX)).contains(&v));
            val.filter(|_| in_range)
        }
        Expression::UnaryOperator(u) => {
            let v = eval(&u.node.operand.node, consts)?;
            let is_minus = matches!(u.node.operator.node, UnaryOperator::Minus);
            let is_plus = matches!(u.node.operator.node, UnaryOperator::Plus);
            #[cfg(feature = "vesper-port")]
            let op_kind = crate::binding::migrate_c_eval_unary_op(is_minus, is_plus);
            #[cfg(not(feature = "vesper-port"))]
            let op_kind = if is_minus {
                1u8
            } else if is_plus {
                2
            } else {
                0
            };
            match op_kind {
                1 => eval_unary(true, v),
                2 => eval_unary(false, v),
                _ => None,
            }
        }
        Expression::BinaryOperator(b) => {
            let l = eval(&b.node.lhs.node, consts)?;
            let r = eval(&b.node.rhs.node, consts)?;
            eval_binary(&b.node.operator.node, l, r)
        }
        _ => None,
    }
}

impl Ctx {
    /// Resolve declaration specifiers to a base type; defines any struct/enum
    /// bodies it contains. Returns the type and whether it is `const`.
    fn base_type<'a>(
        &mut self,
        types: impl IntoIterator<Item = &'a TypeSpecifier>,
        is_const: bool,
        name_hint: Option<&str>,
    ) -> Result<(CType, bool), MigrateError> {
        let types: Vec<&TypeSpecifier> = types.into_iter().collect();
        let spec_kind = |t: &TypeSpecifier| -> u8 {
            match t {
                TypeSpecifier::Void => 1,
                TypeSpecifier::Bool => 2,
                TypeSpecifier::Float | TypeSpecifier::TS18661Float(_) => 3,
                TypeSpecifier::Long => 4,
                TypeSpecifier::Double => 5,
                TypeSpecifier::TypedefName(_) => 6,
                TypeSpecifier::Struct(_) => 7,
                TypeSpecifier::Enum(_) => 8,
                TypeSpecifier::Atomic(_) => 9,
                _ => 0,
            }
        };
        let first_kind = types.first().map_or(0, |t| spec_kind(t));
        let second_kind = types.get(1).map_or(0, |t| spec_kind(t));
        let all_int_specs = types.iter().all(|t| {
            matches!(
                t,
                TypeSpecifier::Signed
                    | TypeSpecifier::Unsigned
                    | TypeSpecifier::Char
                    | TypeSpecifier::Short
                    | TypeSpecifier::Int
                    | TypeSpecifier::Long
            )
        });
        #[cfg(feature = "vesper-port")]
        let class = crate::binding::migrate_c_classify_base_type(
            types.len(),
            first_kind,
            second_kind,
            all_int_specs,
        );
        #[cfg(not(feature = "vesper-port"))]
        let class = match types.len() {
            0 => 0u8,
            1 => match first_kind {
                1 => 1,
                2 => 2,
                3 | 5 => 3,
                6 => 4,
                7 => 5,
                8 => 6,
                9 => 7,
                _ if all_int_specs => 8,
                _ => 9,
            },
            2 if first_kind == 4 && second_kind == 5 => 3,
            _ if all_int_specs => 8,
            _ => 9,
        };
        let ty = match class {
            0 => CType::Refused(RefusalReason::UnsupportedType, "implicit int".into()),
            1 => CType::Void,
            2 => CType::CBool,
            3 => CType::Refused(RefusalReason::Floating, "floating point carrier".into()),
            4 => {
                let TypeSpecifier::TypedefName(id) = types[0] else {
                    unreachable!("class 4 requires TypedefName");
                };
                let n = &id.node.name;
                let builtin_ty = builtin(n);
                let typedef_ty = self.typedefs.get(n);
                #[cfg(feature = "vesper-port")]
                let src = crate::binding::migrate_c_typedef_source(
                    builtin_ty.is_some(),
                    typedef_ty.is_some(),
                );
                #[cfg(not(feature = "vesper-port"))]
                let src = if builtin_ty.is_some() {
                    0u8
                } else if typedef_ty.is_some() {
                    1
                } else {
                    2
                };
                match src {
                    0 => builtin_ty.expect("src 0 requires builtin"),
                    1 => typedef_ty.expect("src 1 requires typedef").clone(),
                    _ => CType::Refused(
                        RefusalReason::UnsupportedType,
                        format!("unknown typedef `{n}`"),
                    ),
                }
            }
            5 => {
                let TypeSpecifier::Struct(st) = types[0] else {
                    unreachable!("class 5 requires Struct");
                };
                self.structure(&st.node, name_hint)?
            }
            6 => {
                let TypeSpecifier::Enum(et) = types[0] else {
                    unreachable!("class 6 requires Enum");
                };
                let tag = et.node.identifier.as_ref().map(|i| i.node.name.clone());
                #[cfg(feature = "vesper-port")]
                let name_src =
                    crate::binding::migrate_c_tag_name_source(tag.is_some(), name_hint.is_some());
                #[cfg(not(feature = "vesper-port"))]
                let name_src = if tag.is_some() {
                    0u8
                } else if name_hint.is_some() {
                    1
                } else {
                    2
                };
                let name = match name_src {
                    0 => tag.expect("src 0 requires tag"),
                    1 => name_hint.expect("src 1 requires name_hint").to_owned(),
                    _ => {
                        self.anonymous += 1;
                        format!("anon_enum_{}", self.anonymous)
                    }
                };
                #[cfg(feature = "vesper-port")]
                let has_body =
                    crate::binding::migrate_c_enum_has_body(et.node.enumerators.len() as u64);
                #[cfg(not(feature = "vesper-port"))]
                let has_body = !et.node.enumerators.is_empty();
                if has_body {
                    self.define_enum(&name, &et.node)?;
                }
                CType::Enum(name)
            }
            7 => CType::Refused(
                RefusalReason::InteriorMutability,
                "_Atomic types are shared mutable state".into(),
            ),
            8 => int_specifiers(&types),
            _ => CType::Refused(
                RefusalReason::UnsupportedType,
                "unsupported type specifier".into(),
            ),
        };
        Ok((ty, is_const))
    }

    fn define_enum(&mut self, name: &str, et: &lang_c::ast::EnumType) -> Result<(), MigrateError> {
        self.count_item()?;
        if !self.enum_names.insert(name.to_owned()) {
            return Err(MigrateError::new(
                ErrorKind::Duplicate,
                None,
                format!("enum `{name}` defined twice"),
            ));
        }
        let mut next: i128 = 0;
        let mut variants = vec![];
        let mut bad = None;
        for e in &et.enumerators {
            let has_expr = e.node.expression.is_some();
            let evaluated = e
                .node
                .expression
                .as_ref()
                .and_then(|x| eval(&x.node, &self.constants));
            #[cfg(feature = "vesper-port")]
            let discr_action =
                crate::binding::migrate_c_enum_discr_action(has_expr, evaluated.is_some());
            #[cfg(not(feature = "vesper-port"))]
            let discr_action = if !has_expr {
                0u8
            } else if evaluated.is_some() {
                1
            } else {
                2
            };
            let v = match discr_action {
                0 => next,
                1 => evaluated.expect("action 1 requires evaluated expression"),
                _ => {
                    bad = Some(format!(
                        "enumerator `{}` is not an integer constant expression in the supported subset",
                        e.node.identifier.node.name
                    ));
                    break;
                }
            };
            let ident = e.node.identifier.node.name.clone();
            if self.constants.insert(ident.clone(), v).is_some() {
                return Err(MigrateError::new(
                    ErrorKind::Duplicate,
                    None,
                    format!("enumerator `{ident}` defined twice"),
                ));
            }
            variants.push((ident, v));
            #[cfg(feature = "vesper-port")]
            {
                next = i64::try_from(v)
                    .map(|x| i128::from(crate::binding::migrate_c_enum_next_value(x)))
                    .unwrap_or_else(|_| v.checked_add(1).unwrap_or(v));
            }
            #[cfg(not(feature = "vesper-port"))]
            {
                next = v.checked_add(1).unwrap_or(v);
            }
        }
        let item = format!("enum {name}");
        #[cfg(feature = "vesper-port")]
        let reason_code = crate::binding::migrate_c_enum_carrier_reason(bad.is_some());
        #[cfg(not(feature = "vesper-port"))]
        let reason_code = if bad.is_some() { 0u8 } else { 1u8 };
        let carrier = Err(if reason_code == 0 {
            let d = bad.unwrap_or_default();
            Refusal::new(item, RefusalReason::UnsupportedType, d)
        } else {
            Refusal::new(
                item,
                RefusalReason::ImplementationDefinedCarrier,
                "a C enum's ABI carrier is implementation-defined; pass it through a fixed-width typedef",
            )
        });
        self.enums.push(LiftedEnum {
            name: name.to_owned(),
            variants,
            carrier,
        });
        Ok(())
    }

    fn structure(
        &mut self,
        st: &StructType,
        name_hint: Option<&str>,
    ) -> Result<CType, MigrateError> {
        let tag = st.identifier.as_ref().map(|i| i.node.name.clone());
        #[cfg(feature = "vesper-port")]
        let name_src =
            crate::binding::migrate_c_tag_name_source(tag.is_some(), name_hint.is_some());
        #[cfg(not(feature = "vesper-port"))]
        let name_src = if tag.is_some() {
            0u8
        } else if name_hint.is_some() {
            1
        } else {
            2
        };
        let name = match name_src {
            0 => tag.clone().expect("src 0 requires tag"),
            1 => name_hint.expect("src 1 requires name_hint").to_owned(),
            _ => {
                self.anonymous += 1;
                format!("anon_struct_{}", self.anonymous)
            }
        };
        let is_union = st.kind.node == StructKind::Union;
        let has_decls = st.declarations.is_some();
        #[cfg(feature = "vesper-port")]
        let action = crate::binding::migrate_c_struct_kind_action(is_union, has_decls);
        #[cfg(not(feature = "vesper-port"))]
        let action = if is_union {
            if has_decls { 1u8 } else { 2u8 }
        } else if has_decls {
            0u8
        } else {
            3u8
        };
        match action {
            1 => {
                self.count_item()?;
                self.refusals.push(Refusal::new(
                    format!("union {name}"),
                    RefusalReason::Union,
                    "unions overlay fields and have no FieldTree or wire layout",
                ));
                return Ok(CType::Refused(
                    RefusalReason::Union,
                    format!("union `{name}`"),
                ));
            }
            2 => {
                return Ok(CType::Refused(
                    RefusalReason::Union,
                    format!("union `{name}`"),
                ));
            }
            3 => return Ok(CType::Struct(name)),
            _ => {}
        }
        let Some(decls) = &st.declarations else {
            unreachable!("action 0 requires declarations");
        };
        self.count_item()?;
        if !self.struct_names.insert(name.clone()) {
            return Err(MigrateError::new(
                ErrorKind::Duplicate,
                None,
                format!("struct `{name}` defined twice"),
            ));
        }
        let item = format!("struct {name}");
        let mut fields = vec![];
        let mut wire_fields = vec![];
        let mut refusal: Option<Refusal> = None;
        for d in decls {
            let StructDeclaration::Field(f) = &d.node else {
                continue;
            };
            let mut is_const = false;
            let mut specs = vec![];
            for s in &f.node.specifiers {
                let is_type_spec = matches!(&s.node, SpecifierQualifier::TypeSpecifier(_));
                let is_const_qual = matches!(
                    &s.node,
                    SpecifierQualifier::TypeQualifier(q) if q.node == TypeQualifier::Const
                );
                #[cfg(feature = "vesper-port")]
                let sq_kind = crate::binding::migrate_c_spec_qual_kind(is_type_spec, is_const_qual);
                #[cfg(not(feature = "vesper-port"))]
                let sq_kind = if is_type_spec {
                    1u8
                } else if is_const_qual {
                    2
                } else {
                    0
                };
                match (sq_kind, &s.node) {
                    (1, SpecifierQualifier::TypeSpecifier(t)) => specs.push(&t.node),
                    (2, _) => is_const = true,
                    _ => {}
                }
            }
            let (base, base_const) = self.base_type(specs, is_const, None)?;
            for sd in &f.node.declarators {
                #[cfg(feature = "vesper-port")]
                let field_status = crate::binding::migrate_c_struct_field_check(
                    sd.node.declarator.is_some(),
                    sd.node.bit_width.is_some(),
                );
                #[cfg(not(feature = "vesper-port"))]
                let field_status = if sd.node.declarator.is_none() {
                    1u8
                } else if sd.node.bit_width.is_some() {
                    2
                } else {
                    0
                };
                if field_status == 1 {
                    refusal.get_or_insert_with(|| {
                        Refusal::new(&item, RefusalReason::UnsupportedType, "anonymous member")
                    });
                    continue;
                }
                let Some(decl) = &sd.node.declarator else {
                    unreachable!("status != 1 requires declarator");
                };
                let (fname, ty) = self.declarator(&decl.node, base.clone(), base_const);
                let fname = fname.unwrap_or_default();
                if field_status == 2 {
                    refusal.get_or_insert_with(|| {
                        Refusal::new(
                            &item,
                            RefusalReason::Bitfield,
                            format!("bit-field `{fname}` has an implementation-defined layout"),
                        )
                    });
                }
                match wire_type(&ty) {
                    Ok(w) => wire_fields.push(Field::new(fname.clone(), w)),
                    Err((reason, why)) => {
                        refusal.get_or_insert_with(|| {
                            Refusal::new(&item, reason, format!("field `{fname}`: {why}"))
                        });
                    }
                }
                fields.push(LiftedField {
                    name: fname,
                    ty: ty.vesper(),
                });
            }
        }
        #[cfg(feature = "vesper-port")]
        let wire_ok = crate::binding::migrate_wire_layout_ok(refusal.is_some());
        #[cfg(not(feature = "vesper-port"))]
        let wire_ok = refusal.is_none();
        let wire = if wire_ok {
            Ok(Declaration::new(name.clone(), wire_fields))
        } else {
            Err(refusal.expect("wire_ok == false requires refusal"))
        };
        self.structs.push(LiftedStruct {
            name: name.clone(),
            fields,
            wire,
        });
        Ok(CType::Struct(name))
    }

    /// Apply a declarator's derived parts to a base type.
    fn declarator(
        &mut self,
        d: &Declarator,
        base: CType,
        base_const: bool,
    ) -> (Option<String>, CType) {
        let is_ident = matches!(&d.kind.node, DeclaratorKind::Identifier(_));
        let is_abstract = matches!(&d.kind.node, DeclaratorKind::Abstract);
        #[cfg(feature = "vesper-port")]
        let decl_kind = crate::binding::migrate_c_declarator_kind(is_ident, is_abstract);
        #[cfg(not(feature = "vesper-port"))]
        let decl_kind = if is_ident {
            0u8
        } else if is_abstract {
            1
        } else {
            2
        };
        let name = match (decl_kind, &d.kind.node) {
            (0, DeclaratorKind::Identifier(i)) => Some(i.node.name.clone()),
            (1, _) => None,
            (_, DeclaratorKind::Declarator(inner)) => {
                let is_fn = d
                    .derived
                    .iter()
                    .any(|x| matches!(x.node, DerivedDeclarator::Function(_)));
                let n = match &inner.node.kind.node {
                    DeclaratorKind::Identifier(i) => Some(i.node.name.clone()),
                    _ => None,
                };
                #[cfg(feature = "vesper-port")]
                let status = crate::binding::migrate_c_declarator_check(0, is_fn, 0, false);
                #[cfg(not(feature = "vesper-port"))]
                let status = if is_fn { 1u8 } else { 2u8 };
                let why = if status == 1 {
                    (
                        RefusalReason::FunctionPointer,
                        "function pointers and callbacks are unsupported",
                    )
                } else {
                    (
                        RefusalReason::UnsupportedType,
                        "parenthesized declarators are unsupported",
                    )
                };
                return (n, CType::Refused(why.0, why.1.into()));
            }
            _ => unreachable!("decl_kind matches DeclaratorKind"),
        };
        let mut ty = base;
        let mut cur_const = base_const;
        for part in &d.derived {
            let is_ptr = matches!(&part.node, DerivedDeclarator::Pointer(_));
            let is_array = matches!(&part.node, DerivedDeclarator::Array(_));
            #[cfg(feature = "vesper-port")]
            let derived_kind = crate::binding::migrate_c_derived_decl_kind(is_ptr, is_array);
            #[cfg(not(feature = "vesper-port"))]
            let derived_kind = if is_ptr {
                0u8
            } else if is_array {
                1
            } else {
                2
            };
            ty = match (derived_kind, &part.node) {
                (0, DerivedDeclarator::Pointer(quals)) => {
                    let t = CType::Pointer {
                        pointee: Box::new(ty),
                        pointee_const: cur_const,
                        nullability: nullability(quals),
                    };
                    #[cfg(feature = "vesper-port")]
                    {
                        let tags: Vec<u8> = quals
                            .iter()
                            .map(|q| {
                                if matches!(&q.node, PointerQualifier::TypeQualifier(t) if t.node == TypeQualifier::Const) {
                                    1u8
                                } else {
                                    0u8
                                }
                            })
                            .collect();
                        cur_const = crate::binding::migrate_c_has_const_qual(&tags);
                    }
                    #[cfg(not(feature = "vesper-port"))]
                    {
                        cur_const = quals.iter().any(|q| matches!(&q.node, PointerQualifier::TypeQualifier(t) if t.node == TypeQualifier::Const));
                    }
                    t
                }
                (1, DerivedDeclarator::Array(a)) => {
                    let (size_variant, len) = match &a.node.size {
                        ArraySize::Unknown => (0u8, None),
                        ArraySize::VariableExpression(e) | ArraySize::StaticExpression(e) => (
                            1u8,
                            eval(&e.node, &self.constants).and_then(|v| u64::try_from(v).ok()),
                        ),
                        ArraySize::VariableUnknown => (2u8, None),
                    };
                    #[cfg(feature = "vesper-port")]
                    let array_size_kind =
                        crate::binding::migrate_c_array_size_kind(size_variant, len.is_some());
                    #[cfg(not(feature = "vesper-port"))]
                    let array_size_kind = match size_variant {
                        0 => 0u8,
                        1 => {
                            if len.is_some() {
                                1
                            } else {
                                2
                            }
                        }
                        _ => 3,
                    };
                    let elem_is_array = matches!(ty, CType::Array { .. });
                    #[cfg(feature = "vesper-port")]
                    let status = crate::binding::migrate_c_declarator_check(
                        1,
                        false,
                        array_size_kind,
                        elem_is_array,
                    );
                    #[cfg(not(feature = "vesper-port"))]
                    let status = if array_size_kind == 2 {
                        3u8
                    } else if array_size_kind == 3 {
                        4u8
                    } else if elem_is_array {
                        5u8
                    } else {
                        0u8
                    };
                    match status {
                        3 => {
                            return (
                                name,
                                CType::Refused(
                                    RefusalReason::UnsupportedType,
                                    "array length is not a constant".into(),
                                ),
                            );
                        }
                        4 => {
                            return (
                                name,
                                CType::Refused(
                                    RefusalReason::UnsupportedType,
                                    "variable-length array".into(),
                                ),
                            );
                        }
                        5 => {
                            return (
                                name,
                                CType::Refused(
                                    RefusalReason::UnsupportedType,
                                    "multidimensional arrays are unsupported".into(),
                                ),
                            );
                        }
                        _ => {}
                    }
                    CType::Array {
                        elem: Box::new(ty),
                        len,
                        elem_const: cur_const,
                    }
                }
                (2, DerivedDeclarator::Function(_))
                | (2, DerivedDeclarator::KRFunction(_))
                | (2, DerivedDeclarator::Block(_)) => {
                    #[cfg(feature = "vesper-port")]
                    let status = crate::binding::migrate_c_declarator_check(2, false, 0, false);
                    #[cfg(not(feature = "vesper-port"))]
                    let status = 6u8;
                    if status == 6 {
                        return (
                            name,
                            CType::Refused(
                                RefusalReason::FunctionPointer,
                                "function types in this position are unsupported".into(),
                            ),
                        );
                    }
                    unreachable!();
                }
                _ => unreachable!("derived_kind matches DerivedDeclarator"),
            };
        }
        (name, ty)
    }
}

#[cfg(feature = "vesper-port")]
fn wire_type(t: &CType) -> Result<WireType, (RefusalReason, String)> {
    let (kind, is_byte_elem, has_len, len_fits_usize) = match t {
        CType::Scalar(_) => (0u8, false, false, false),
        CType::CBool => (1, false, false, false),
        CType::Struct(_) => (2, false, false, false),
        CType::Array { elem, len, .. } => (
            3,
            matches!(**elem, CType::Scalar(Scalar::U8 | Scalar::I8)),
            len.is_some(),
            len.is_some_and(|n| usize::try_from(n).is_ok()),
        ),
        CType::Enum(_) => (4, false, false, false),
        CType::Pointer { .. } => (5, false, false, false),
        CType::Void => (6, false, false, false),
        CType::Refused(_, _) => (7, false, false, false),
    };
    match crate::binding::migrate_c_classify_wire_type(kind, is_byte_elem, has_len, len_fits_usize)
    {
        0 => {
            let CType::Scalar(s) = t else {
                unreachable!("class 0 requires CType::Scalar");
            };
            let bits = u16::from(s.bits());
            Ok(if s.signed() {
                WireType::Integer(Integer::signed(bits, Endian::Native))
            } else {
                WireType::Integer(Integer::unsigned(bits, Endian::Native))
            })
        }
        1 => Ok(WireType::Bool),
        2 => {
            let CType::Struct(n) = t else {
                unreachable!("class 2 requires CType::Struct");
            };
            Ok(WireType::Struct(n.clone()))
        }
        3 => {
            let CType::Array { len: Some(n), .. } = t else {
                unreachable!("class 3 requires sized CType::Array");
            };
            Ok(WireType::ByteArray(
                usize::try_from(*n).expect("len_fits_usize checked"),
            ))
        }
        4 => Err((RefusalReason::WireLayout, "array too large".to_string())),
        5 => Err((
            RefusalReason::WireLayout,
            "only fixed-length byte arrays have wire layouts".into(),
        )),
        6 => Err((
            RefusalReason::ImplementationDefinedCarrier,
            "C enum field has an implementation-defined size".into(),
        )),
        7 => Err((
            RefusalReason::Aggregate,
            "pointer fields have no wire layout".into(),
        )),
        8 => Err((RefusalReason::UnsupportedType, "void field".into())),
        9 => {
            let CType::Refused(r, d) = t else {
                unreachable!("class 9 requires CType::Refused");
            };
            Err((*r, d.clone()))
        }
        other => unreachable!("unexpected migrate_c_classify_wire_type class: {other}"),
    }
}

#[cfg(not(feature = "vesper-port"))]
fn wire_type(t: &CType) -> Result<WireType, (RefusalReason, String)> {
    Ok(match t {
        CType::Scalar(s) => {
            let bits = u16::from(s.bits());
            if s.signed() {
                WireType::Integer(Integer::signed(bits, Endian::Native))
            } else {
                WireType::Integer(Integer::unsigned(bits, Endian::Native))
            }
        }
        CType::CBool => WireType::Bool,
        CType::Struct(n) => WireType::Struct(n.clone()),
        CType::Array {
            elem, len: Some(n), ..
        } if matches!(**elem, CType::Scalar(Scalar::U8 | Scalar::I8)) => WireType::ByteArray(
            usize::try_from(*n)
                .map_err(|_| (RefusalReason::WireLayout, "array too large".to_string()))?,
        ),
        CType::Array { .. } => {
            return Err((
                RefusalReason::WireLayout,
                "only fixed-length byte arrays have wire layouts".into(),
            ));
        }
        CType::Enum(_) => {
            return Err((
                RefusalReason::ImplementationDefinedCarrier,
                "C enum field has an implementation-defined size".into(),
            ));
        }
        CType::Pointer { .. } => {
            return Err((
                RefusalReason::Aggregate,
                "pointer fields have no wire layout".into(),
            ));
        }
        CType::Void => return Err((RefusalReason::UnsupportedType, "void field".into())),
        CType::Refused(r, d) => return Err((*r, d.clone())),
    })
}

#[cfg(feature = "vesper-port")]
fn resolve_nonnull(
    item: &str,
    params: &[(String, CType)],
    nonnull_attr: &NonnullAttr,
) -> Result<Vec<bool>, Refusal> {
    let refuse = |reason, detail: String| Refusal::new(item, reason, detail);
    let is_pointer: Vec<u8> = params
        .iter()
        .map(|(_, ty)| u8::from(matches!(ty, CType::Pointer { .. })))
        .collect();
    let qual_nullability: Vec<u8> = params
        .iter()
        .map(|(_, ty)| match ty {
            CType::Pointer {
                nullability: Nullability::Nonnull,
                ..
            } => 1,
            CType::Pointer {
                nullability: Nullability::Nullable,
                ..
            } => 2,
            _ => 0,
        })
        .collect();
    let (nonnull_all, nonnull_indices): (bool, Vec<u64>) = match nonnull_attr {
        NonnullAttr::None => (false, vec![]),
        NonnullAttr::All => (true, vec![]),
        NonnullAttr::Indices(set) => (false, set.iter().map(|&i| i as u64).collect()),
    };
    let mut out = vec![0u8; params.len()];
    let packed = crate::binding::migrate_c_resolve_nonnull(
        &is_pointer,
        &qual_nullability,
        nonnull_all,
        &nonnull_indices,
        &mut out,
    );
    let status = packed >> 32;
    let payload = (packed & 0xFFFF_FFFF) as usize;
    match status {
        0 => Ok(out.into_iter().map(|b| b != 0).collect()),
        1 => Err(refuse(
            RefusalReason::BadAnnotation,
            format!("`nonnull({payload})` does not name a pointer parameter"),
        )),
        2 => {
            let pname = &params[payload].0;
            Err(refuse(
                RefusalReason::BadAnnotation,
                format!("parameter `{pname}` is `_Nullable` but listed by `nonnull`"),
            ))
        }
        _ => unreachable!("unexpected migrate_c_resolve_nonnull status: {status}"),
    }
}

#[cfg(not(feature = "vesper-port"))]
fn resolve_nonnull(
    item: &str,
    params: &[(String, CType)],
    nonnull_attr: &NonnullAttr,
) -> Result<Vec<bool>, Refusal> {
    let refuse = |reason, detail: String| Refusal::new(item, reason, detail);
    if let NonnullAttr::Indices(set) = nonnull_attr {
        for i in set {
            if !matches!(params.get(i - 1), Some((_, CType::Pointer { .. }))) {
                return Err(refuse(
                    RefusalReason::BadAnnotation,
                    format!("`nonnull({i})` does not name a pointer parameter"),
                ));
            }
        }
    }
    let mut nonnull = vec![false; params.len()];
    for (i, (pname, ty)) in params.iter().enumerate() {
        let CType::Pointer { nullability, .. } = ty else {
            continue;
        };
        let by_attr = match nonnull_attr {
            NonnullAttr::None => false,
            NonnullAttr::All => true,
            NonnullAttr::Indices(set) => set.contains(&(i + 1)),
        };
        if by_attr && *nullability == Nullability::Nullable {
            return Err(refuse(
                RefusalReason::BadAnnotation,
                format!("parameter `{pname}` is `_Nullable` but listed by `nonnull`"),
            ));
        }
        nonnull[i] = by_attr || *nullability == Nullability::Nonnull;
    }
    Ok(nonnull)
}

#[cfg(feature = "vesper-port")]
fn classify_ptr_param(pointee: &CType, next_is_len: bool, decayed: bool) -> u8 {
    let (kind, is_byte) = match pointee {
        CType::Scalar(s) => (0, matches!(s, Scalar::U8 | Scalar::I8)),
        CType::Struct(_) => (1, false),
        CType::Refused(_, _) => (2, false),
        _ => (3, false),
    };
    crate::binding::migrate_c_classify_ptr_param(kind, is_byte, next_is_len, decayed)
}

#[cfg(not(feature = "vesper-port"))]
fn classify_ptr_param(pointee: &CType, next_is_len: bool, decayed: bool) -> u8 {
    match pointee {
        CType::Scalar(_) | CType::Struct(_) => {}
        CType::Refused(_, _) => return 2,
        _ => return 3,
    }
    if next_is_len {
        return 0;
    }
    if decayed {
        return 4;
    }
    if matches!(pointee, CType::Scalar(Scalar::U8 | Scalar::I8)) {
        return 5;
    }
    1
}

#[cfg(feature = "vesper-port")]
fn lift_return(
    item: &str,
    ret: CType,
    returns_nonnull: bool,
) -> Result<(String, SysValue), Refusal> {
    let refuse = |reason, detail: String| Refusal::new(item, reason, detail);
    let (ret_kind, ptr_is_scalar, ptr_nonnull_qual) = match &ret {
        CType::Void => (0u8, false, false),
        CType::Scalar(_) => (1, false, false),
        CType::Pointer {
            pointee,
            nullability,
            ..
        } => (
            2,
            matches!(**pointee, CType::Scalar(_)),
            *nullability == Nullability::Nonnull,
        ),
        CType::Struct(_) => (3, false, false),
        CType::CBool | CType::Enum(_) => (4, false, false),
        CType::Array { .. } => (5, false, false),
        CType::Refused(_, _) => (6, false, false),
    };
    let class = crate::binding::migrate_c_classify_ret(
        ret_kind,
        ptr_is_scalar,
        ptr_nonnull_qual,
        returns_nonnull,
    );
    match class {
        0 => {
            let mut buf = [0u8; 32];
            let n = crate::binding::migrate_c_render_ret(0, &[], &mut buf) as usize;
            Ok((
                String::from_utf8_lossy(&buf[..n]).into_owned(),
                SysValue::Unit,
            ))
        }
        1 => {
            let CType::Scalar(s) = ret else {
                unreachable!("class 1 requires CType::Scalar");
            };
            let sname = s.name();
            let mut buf = vec![0u8; sname.len() + 24];
            let n = crate::binding::migrate_c_render_ret(1, sname.as_bytes(), &mut buf) as usize;
            buf.truncate(n);
            Ok((
                String::from_utf8(buf).unwrap_or_default(),
                SysValue::Scalar(s),
            ))
        }
        2 | 3 => {
            let CType::Pointer { pointee, .. } = ret else {
                unreachable!("class 2/3 requires CType::Pointer");
            };
            let CType::Scalar(e) = *pointee else {
                unreachable!("class 2/3 requires scalar pointee");
            };
            let sname = e.name();
            let mut buf = vec![0u8; sname.len() + 32];
            let n =
                crate::binding::migrate_c_render_ret(class, sname.as_bytes(), &mut buf) as usize;
            buf.truncate(n);
            Ok((
                String::from_utf8(buf).unwrap_or_default(),
                SysValue::Address {
                    pointee: e,
                    nullable: class == 3,
                },
            ))
        }
        4 => Err(refuse(
            RefusalReason::OpaquePointer,
            "returns a non-scalar pointer".into(),
        )),
        5 => {
            let CType::Struct(n) = ret else {
                unreachable!("class 5 requires CType::Struct");
            };
            Err(refuse(
                RefusalReason::Aggregate,
                format!("returns struct `{n}` by value"),
            ))
        }
        6 => Err(refuse(
            RefusalReason::ImplementationDefinedCarrier,
            "returns a C `_Bool`/enum".into(),
        )),
        7 => Err(refuse(
            RefusalReason::UnsupportedType,
            "returns an array".into(),
        )),
        8 => {
            let CType::Refused(r, d) = ret else {
                unreachable!("class 8 requires CType::Refused");
            };
            Err(refuse(r, format!("return type: {d}")))
        }
        _ => unreachable!("unexpected migrate_c_classify_ret class: {class}"),
    }
}

#[cfg(not(feature = "vesper-port"))]
fn lift_return(
    item: &str,
    ret: CType,
    returns_nonnull: bool,
) -> Result<(String, SysValue), Refusal> {
    let refuse = |reason, detail: String| Refusal::new(item, reason, detail);
    match ret {
        CType::Void => Ok(("ForeignVal[Unit]".to_string(), SysValue::Unit)),
        CType::Scalar(s) => Ok((format!("ForeignVal[{}]", s.name()), SysValue::Scalar(s))),
        CType::Pointer {
            pointee,
            nullability,
            ..
        } => match *pointee {
            CType::Scalar(e) => {
                let nonnull = returns_nonnull || nullability == Nullability::Nonnull;
                Ok((
                    format!(
                        "ForeignVal[{}[{}]]",
                        if nonnull { "Ptr" } else { "NullablePtr" },
                        e.name()
                    ),
                    SysValue::Address {
                        pointee: e,
                        nullable: !nonnull,
                    },
                ))
            }
            _ => Err(refuse(
                RefusalReason::OpaquePointer,
                "returns a non-scalar pointer".into(),
            )),
        },
        CType::Struct(n) => Err(refuse(
            RefusalReason::Aggregate,
            format!("returns struct `{n}` by value"),
        )),
        CType::CBool | CType::Enum(_) => Err(refuse(
            RefusalReason::ImplementationDefinedCarrier,
            "returns a C `_Bool`/enum".into(),
        )),
        CType::Array { .. } => Err(refuse(
            RefusalReason::UnsupportedType,
            "returns an array".into(),
        )),
        CType::Refused(r, d) => Err(refuse(r, format!("return type: {d}"))),
    }
}

/// Map a C parameter list onto `.vsys` parameters and Vesper parameters.
fn lift_function(
    name: &str,
    params: Vec<(String, CType)>,
    decayed: &[bool],
    ret: CType,
    (nonnull_attr, returns_nonnull): &(NonnullAttr, bool),
) -> Result<LiftedFunction, Refusal> {
    let item = format!("fn {name}");
    let refuse = |reason, detail: String| Refusal::new(&item, reason, detail);
    let nonnull = resolve_nonnull(&item, &params, nonnull_attr)?;
    let mut sys = vec![];
    let mut lifted = vec![];
    let mut assumptions = vec![];
    let safe = crate::synth::safe_idents(params.iter().map(|(n, _)| n.as_str()));
    let mut i = 0;
    while i < params.len() {
        let (_, ty) = &params[i];
        let pname = safe[i].clone();
        #[cfg(feature = "vesper-port")]
        {
            let kind = match ty {
                CType::Scalar(_) => 0u8,
                CType::Pointer { .. } => 1,
                CType::CBool | CType::Enum(_) => 2,
                CType::Struct(_) => 3,
                CType::Void => 4,
                CType::Refused(_, _) => 5,
                CType::Array { .. } => unreachable!("arrays decay before lifting"),
            };
            match crate::binding::migrate_c_classify_nonptr_param(kind) {
                0 => {
                    let CType::Scalar(s) = ty else {
                        unreachable!("class 0 requires CType::Scalar");
                    };
                    sys.push((pname.clone(), SysParam::Value(SysValue::Scalar(*s))));
                    lifted.push(LiftedParam {
                        name: pname,
                        mode: Mode::Value,
                        footprint: None,
                        ty: s.name().into(),
                    });
                }
                1 => {
                    let CType::Pointer {
                        pointee,
                        pointee_const,
                        ..
                    } = ty
                    else {
                        unreachable!("class 1 requires CType::Pointer");
                    };
                    let next_is_len =
                        matches!(params.get(i + 1), Some((_, CType::Scalar(Scalar::Usize))));
                    let class = classify_ptr_param(
                        pointee,
                        next_is_len,
                        decayed.get(i).copied().unwrap_or(false),
                    );
                    let element = match (&**pointee, class) {
                        (_, 2) => {
                            let CType::Refused(r, d) = &**pointee else {
                                unreachable!("class 2 requires CType::Refused");
                            };
                            return Err(refuse(*r, format!("parameter `{pname}`: {d}")));
                        }
                        (_, 3) => {
                            return Err(refuse(
                                RefusalReason::OpaquePointer,
                                format!(
                                    "parameter `{pname}` has an opaque, void or nested pointee"
                                ),
                            ));
                        }
                        (CType::Scalar(e), _) => SysPointee::Scalar(*e),
                        (CType::Struct(n), _) => SysPointee::Struct(n.clone()),
                        _ => unreachable!("classify_ptr_param handles non-scalar/non-struct"),
                    };
                    let nonnull = nonnull[i];
                    let shared = *pointee_const;
                    let borrow_mode = crate::binding::migrate_borrow_mode_id(!shared);
                    let null_id = crate::binding::migrate_ptr_null_note_id(nonnull);
                    let null_note = if null_id == 1 {
                        "non-null as the header declares (`nonnull`/`_Nonnull`)"
                    } else {
                        "nullable (`Option`) because the header does not declare it `nonnull`"
                    };
                    if class == 0 {
                        let access = if borrow_mode == 1 {
                            Access::In
                        } else {
                            Access::Inout
                        };
                        let len_name = &params[i + 1].0;
                        assumptions.push(format!(
                            "`{pname}` + `{len_name}` lifted to a nocapture {} slice of `{}`, {null_note}; a C header cannot show that the callee does not retain the pointer",
                            if borrow_mode == 1 { "shared" } else { "unique" },
                            element.name()
                        ));
                        let slice_ty = format!("CSlice[{}]", element.name());
                        lifted.push(LiftedParam {
                            name: pname.clone(),
                            mode: if borrow_mode == 1 {
                                Mode::In
                            } else {
                                Mode::Inout
                            },
                            footprint: None,
                            ty: if null_id == 1 {
                                slice_ty
                            } else {
                                format!("Option[{slice_ty}]")
                            },
                        });
                        sys.push((pname, SysParam::slice(element, access, null_id == 0)));
                        i = crate::binding::migrate_c_lift_param_step(i as u64, true) as usize;
                        continue;
                    }
                    if class == 4 {
                        return Err(refuse(
                            RefusalReason::ArrayWithoutLength,
                            format!(
                                "array parameter `{pname}` is not followed by a size_t length; its extent is unknown"
                            ),
                        ));
                    }
                    if class == 5 {
                        return Err(refuse(
                            RefusalReason::ArrayWithoutLength,
                            format!(
                                "byte pointer `{pname}` has no size_t length: a buffer or string of unknown extent, not one element"
                            ),
                        ));
                    }
                    let access = if borrow_mode == 1 {
                        PointerAccess::In
                    } else {
                        PointerAccess::Inout
                    };
                    assumptions.push(format!(
                        "`{pname}` lifted to a nocapture {} pointer to one `{}`, {null_note}; a C header cannot show single-element or non-retention",
                        access.keyword(),
                        element.name()
                    ));
                    lifted.push(LiftedParam {
                        name: pname.clone(),
                        mode: if borrow_mode == 1 {
                            Mode::In
                        } else {
                            Mode::Inout
                        },
                        footprint: None,
                        ty: if null_id == 1 {
                            element.name().to_owned()
                        } else {
                            format!("Option[{}]", element.name())
                        },
                    });
                    sys.push((
                        pname,
                        SysParam::Pointer {
                            pointee: element,
                            access,
                            nullable: null_id == 0,
                        },
                    ));
                }
                2 => {
                    return Err(refuse(
                        RefusalReason::ImplementationDefinedCarrier,
                        format!(
                            "parameter `{pname}` uses a C `_Bool`/enum whose ABI carrier is implementation-defined; use a fixed-width integer"
                        ),
                    ));
                }
                3 => {
                    let CType::Struct(n) = ty else {
                        unreachable!("class 3 requires CType::Struct");
                    };
                    return Err(refuse(
                        RefusalReason::Aggregate,
                        format!("parameter `{pname}` passes struct `{n}` by value"),
                    ));
                }
                4 => {
                    return Err(refuse(
                        RefusalReason::UnsupportedType,
                        format!("parameter `{pname}` has type void"),
                    ));
                }
                _ => {
                    let CType::Refused(r, d) = ty else {
                        unreachable!("class 5 requires CType::Refused");
                    };
                    return Err(refuse(*r, format!("parameter `{pname}`: {d}")));
                }
            }
        }
        #[cfg(not(feature = "vesper-port"))]
        match ty {
            CType::Scalar(s) => {
                sys.push((pname.clone(), SysParam::Value(SysValue::Scalar(*s))));
                lifted.push(LiftedParam {
                    name: pname,
                    mode: Mode::Value,
                    footprint: None,
                    ty: s.name().into(),
                });
            }
            CType::Pointer {
                pointee,
                pointee_const,
                ..
            } => {
                let next_is_len =
                    matches!(params.get(i + 1), Some((_, CType::Scalar(Scalar::Usize))));
                let class = classify_ptr_param(
                    pointee,
                    next_is_len,
                    decayed.get(i).copied().unwrap_or(false),
                );
                let element = match (&**pointee, class) {
                    (_, 2) => {
                        let CType::Refused(r, d) = &**pointee else {
                            unreachable!("class 2 requires CType::Refused");
                        };
                        return Err(refuse(*r, format!("parameter `{pname}`: {d}")));
                    }
                    (_, 3) => {
                        return Err(refuse(
                            RefusalReason::OpaquePointer,
                            format!("parameter `{pname}` has an opaque, void or nested pointee"),
                        ));
                    }
                    (CType::Scalar(e), _) => SysPointee::Scalar(*e),
                    (CType::Struct(n), _) => SysPointee::Struct(n.clone()),
                    _ => unreachable!("classify_ptr_param handles non-scalar/non-struct"),
                };
                let nonnull = nonnull[i];
                let shared = *pointee_const;
                let null_note = if nonnull {
                    "non-null as the header declares (`nonnull`/`_Nonnull`)"
                } else {
                    "nullable (`Option`) because the header does not declare it `nonnull`"
                };
                if class == 0 {
                    let access = if shared { Access::In } else { Access::Inout };
                    let len_name = &params[i + 1].0;
                    assumptions.push(format!(
                        "`{pname}` + `{len_name}` lifted to a nocapture {} slice of `{}`, {null_note}; a C header cannot show that the callee does not retain the pointer",
                        if shared { "shared" } else { "unique" },
                        element.name()
                    ));
                    let slice_ty = format!("CSlice[{}]", element.name());
                    lifted.push(LiftedParam {
                        name: pname.clone(),
                        mode: if shared { Mode::In } else { Mode::Inout },
                        footprint: None,
                        ty: if nonnull {
                            slice_ty
                        } else {
                            format!("Option[{slice_ty}]")
                        },
                    });
                    sys.push((pname, SysParam::slice(element, access, !nonnull)));
                    i += 2;
                    continue;
                }
                if class == 4 {
                    return Err(refuse(
                        RefusalReason::ArrayWithoutLength,
                        format!(
                            "array parameter `{pname}` is not followed by a size_t length; its extent is unknown"
                        ),
                    ));
                }
                if class == 5 {
                    return Err(refuse(
                        RefusalReason::ArrayWithoutLength,
                        format!(
                            "byte pointer `{pname}` has no size_t length: a buffer or string of unknown extent, not one element"
                        ),
                    ));
                }
                let access = if shared {
                    PointerAccess::In
                } else {
                    PointerAccess::Inout
                };
                assumptions.push(format!(
                    "`{pname}` lifted to a nocapture {} pointer to one `{}`, {null_note}; a C header cannot show single-element or non-retention",
                    access.keyword(),
                    element.name()
                ));
                lifted.push(LiftedParam {
                    name: pname.clone(),
                    mode: if shared { Mode::In } else { Mode::Inout },
                    footprint: None,
                    ty: if nonnull {
                        element.name().to_owned()
                    } else {
                        format!("Option[{}]", element.name())
                    },
                });
                sys.push((
                    pname,
                    SysParam::Pointer {
                        pointee: element,
                        access,
                        nullable: !nonnull,
                    },
                ));
            }
            CType::Array { .. } => unreachable!("arrays decay before lifting"),
            CType::CBool | CType::Enum(_) => {
                return Err(refuse(
                    RefusalReason::ImplementationDefinedCarrier,
                    format!(
                        "parameter `{pname}` uses a C `_Bool`/enum whose ABI carrier is implementation-defined; use a fixed-width integer"
                    ),
                ));
            }
            CType::Struct(n) => {
                return Err(refuse(
                    RefusalReason::Aggregate,
                    format!("parameter `{pname}` passes struct `{n}` by value"),
                ));
            }
            CType::Void => {
                return Err(refuse(
                    RefusalReason::UnsupportedType,
                    format!("parameter `{pname}` has type void"),
                ));
            }
            CType::Refused(r, d) => return Err(refuse(*r, format!("parameter `{pname}`: {d}"))),
        }
        #[cfg(feature = "vesper-port")]
        {
            i = crate::binding::migrate_c_lift_param_step(i as u64, false) as usize;
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            i += 1;
        }
    }
    if let Some(why) = crate::synth::aliasing_pair(&sys) {
        return Err(refuse(RefusalReason::AliasingPointers, why));
    }
    let (result, sys_result) = lift_return(&item, ret, *returns_nonnull)?;
    Ok(LiftedFunction {
        name: name.to_owned(),
        params: lifted,
        result,
        sys: Ok(SysSignature {
            params: sys,
            result: sys_result,
        }),
        assumptions,
    })
}

/// Analyse one C header. `header` names it in the result (for `.vsys`
/// `header = "..."`); `source` is its text.
pub fn analyze_header(
    header: &str,
    source: &str,
    limits: Limits,
) -> Result<Migration, MigrateError> {
    if crate::exceeds_budget(source.len() as u64, limits.source_bytes as u64) {
        return Err(MigrateError::new(
            ErrorKind::Limit,
            None,
            "header byte budget exceeded",
        ));
    }
    crate::check_nesting(source, limits.nesting)?;
    let text = filter_directives(&strip_comments(source)?)?;
    for (name, _) in PRELUDE {
        if redefines(&text, name) {
            return Err(MigrateError::new(
                ErrorKind::Duplicate,
                None,
                format!("header redefines built-in type `{name}`"),
            ));
        }
    }
    let mut full = String::with_capacity(text.len() + 512);
    for (name, def) in PRELUDE {
        full.push_str(&format!("typedef {def} {name}; "));
    }
    full.push('\n');
    full.push_str(&text);
    let config = Config {
        // Clang C11 accepts GNU `__attribute__` and the `_Nonnull` /
        // `_Nullable` qualifiers, which state pointer nullability.
        flavor: Flavor::ClangC11,
        ..Config::default()
    };
    let parsed = parse_preprocessed(&config, full).map_err(|e| {
        let mut expected: Vec<&str> = e.expected.iter().copied().collect();
        expected.sort_unstable();
        #[cfg(feature = "vesper-port")]
        let err_line = crate::binding::migrate_c_adjust_prelude_line(e.line as u64) as usize;
        #[cfg(not(feature = "vesper-port"))]
        let err_line = e.line.saturating_sub(1).max(1);
        MigrateError::new(
            ErrorKind::Syntax,
            Some(err_line),
            format!(
                "C syntax error at column {}; expected one of {}",
                e.column,
                expected.join(" ")
            ),
        )
    })?;
    let mut ctx = Ctx {
        typedefs: BTreeMap::new(),
        structs: vec![],
        struct_names: BTreeSet::new(),
        enums: vec![],
        enum_names: BTreeSet::new(),
        constants: BTreeMap::new(),
        functions: vec![],
        refusals: vec![],
        items: 0,
        limits,
        anonymous: 0,
    };
    let mut fn_names = BTreeSet::new();
    for ext in parsed.unit.0.iter().skip(PRELUDE.len()) {
        let is_decl = matches!(&ext.node, ExternalDeclaration::Declaration(_));
        let is_fn_def = matches!(&ext.node, ExternalDeclaration::FunctionDefinition(_));
        #[cfg(feature = "vesper-port")]
        let ext_kind = crate::binding::migrate_c_ext_decl_kind(is_decl, is_fn_def);
        #[cfg(not(feature = "vesper-port"))]
        let ext_kind = if is_decl {
            1u8
        } else if is_fn_def {
            2
        } else {
            0
        };
        let (specifiers, declarators): (
            &[lang_c::span::Node<DeclarationSpecifier>],
            Vec<&Declarator>,
        ) = match (ext_kind, &ext.node) {
            (1, ExternalDeclaration::Declaration(d)) => (
                &d.node.specifiers,
                d.node
                    .declarators
                    .iter()
                    .map(|i| &i.node.declarator.node)
                    .collect(),
            ),
            (2, ExternalDeclaration::FunctionDefinition(f)) => {
                (&f.node.specifiers, vec![&f.node.declarator.node])
            }
            _ => continue,
        };
        let mut storage = None;
        let mut is_const = false;
        let mut types = vec![];
        for s in specifiers {
            let is_storage = matches!(&s.node, DeclarationSpecifier::StorageClass(_));
            let is_type_spec = matches!(&s.node, DeclarationSpecifier::TypeSpecifier(_));
            let is_const_qual = matches!(
                &s.node,
                DeclarationSpecifier::TypeQualifier(q) if q.node == TypeQualifier::Const
            );
            #[cfg(feature = "vesper-port")]
            let spec_kind =
                crate::binding::migrate_c_decl_spec_kind(is_storage, is_type_spec, is_const_qual);
            #[cfg(not(feature = "vesper-port"))]
            let spec_kind = if is_storage {
                1u8
            } else if is_type_spec {
                2
            } else if is_const_qual {
                3
            } else {
                0
            };
            match (spec_kind, &s.node) {
                (1, DeclarationSpecifier::StorageClass(c)) => storage = Some(c.node.clone()),
                (2, DeclarationSpecifier::TypeSpecifier(t)) => types.push(&t.node),
                (3, _) => is_const = true,
                _ => {}
            }
        }
        // An anonymous struct/enum in a typedef takes the typedef's name.
        let is_typedef_storage = storage == Some(StorageClassSpecifier::Typedef);
        let first_derived_empty = declarators.first().is_some_and(|d| d.derived.is_empty());
        let first_ident = declarators.first().and_then(|d| match &d.kind.node {
            DeclaratorKind::Identifier(i) => Some(i.node.name.clone()),
            _ => None,
        });
        #[cfg(feature = "vesper-port")]
        let use_hint = crate::binding::migrate_c_typedef_hint_ok(
            is_typedef_storage,
            declarators.len() as u64,
            first_derived_empty,
            first_ident.is_some(),
        );
        #[cfg(not(feature = "vesper-port"))]
        let use_hint = is_typedef_storage
            && declarators.len() == 1
            && first_derived_empty
            && first_ident.is_some();
        let hint = if use_hint { first_ident } else { None };
        let (base, base_const) = ctx.base_type(types, is_const, hint.as_deref())?;
        for d in declarators {
            let is_kr_fn = matches!(
                d.derived.last().map(|x| &x.node),
                Some(DerivedDeclarator::KRFunction(_))
            );
            let is_fn = matches!(
                d.derived.last().map(|x| &x.node),
                Some(DerivedDeclarator::Function(_))
            );
            let is_typedef = storage == Some(StorageClassSpecifier::Typedef);
            let is_static = storage == Some(StorageClassSpecifier::Static);
            #[cfg(feature = "vesper-port")]
            let action =
                crate::binding::migrate_c_decl_action(is_kr_fn, is_fn, is_typedef, is_static);
            #[cfg(not(feature = "vesper-port"))]
            let action = if is_kr_fn {
                1u8
            } else if is_typedef {
                if is_fn { 2 } else { 3 }
            } else if !is_fn {
                4
            } else if is_static {
                5
            } else {
                6
            };
            if action == 1 {
                let name = match &d.kind.node {
                    DeclaratorKind::Identifier(i) => i.node.name.clone(),
                    _ => "<declarator>".into(),
                };
                ctx.count_item()?;
                ctx.refusals.push(Refusal::new(
                    format!("fn {name}"),
                    RefusalReason::UnsupportedItem,
                    "`()` or K&R parameters declare no prototype in C; write `(void)`",
                ));
                continue;
            }
            if action == 2 || action == 3 {
                ctx.count_item()?;
                let (name, ty) = ctx.declarator(d, base.clone(), base_const);
                let Some(name) = name else { continue };
                if action == 2 {
                    ctx.typedefs.insert(
                        name,
                        CType::Refused(RefusalReason::FunctionPointer, "function typedef".into()),
                    );
                } else if ctx.typedefs.insert(name.clone(), ty).is_some() {
                    return Err(MigrateError::new(
                        ErrorKind::Duplicate,
                        None,
                        format!("typedef `{name}` defined twice"),
                    ));
                }
                continue;
            }
            if action == 4 {
                let name = match &d.kind.node {
                    DeclaratorKind::Identifier(i) => i.node.name.clone(),
                    _ => "<declarator>".into(),
                };
                ctx.count_item()?;
                ctx.refusals.push(Refusal::new(
                    format!("global {name}"),
                    RefusalReason::UnsupportedItem,
                    "global variables are not part of a Bridge sys-spec",
                ));
                continue;
            }
            ctx.count_item()?;
            // Split off the function declarator; earlier parts apply to the return.
            let Some((last, before)) = d.derived.split_last() else {
                continue;
            };
            let DerivedDeclarator::Function(fd) = &last.node else {
                continue;
            };
            let ret_decl = Declarator {
                kind: d.kind.clone(),
                derived: before.to_vec(),
                extensions: vec![],
            };
            let (name, ret) = ctx.declarator(&ret_decl, base.clone(), base_const);
            let Some(name) = name else { continue };
            if !fn_names.insert(name.clone()) {
                return Err(MigrateError::new(
                    ErrorKind::Duplicate,
                    None,
                    format!("function `{name}` declared twice"),
                ));
            }
            let item = format!("fn {name}");
            if action == 5 {
                ctx.refusals.push(Refusal::new(
                    item,
                    RefusalReason::UnsupportedItem,
                    "static functions have no linkable symbol",
                ));
                continue;
            }
            #[cfg(feature = "vesper-port")]
            let proto_status = crate::binding::migrate_c_fn_proto_check(
                fd.node.ellipsis == Ellipsis::Some,
                fd.node.parameters.len() as u64,
                limits.parameters as u64,
                false,
            );
            #[cfg(not(feature = "vesper-port"))]
            let proto_status = if fd.node.ellipsis == Ellipsis::Some {
                1u8
            } else if fd.node.parameters.len() > limits.parameters {
                2
            } else if fd.node.parameters.is_empty() {
                3
            } else {
                0
            };
            match proto_status {
                1 => {
                    ctx.refusals.push(Refusal::new(
                        item,
                        RefusalReason::Variadic,
                        "variadic functions have no fixed ABI signature",
                    ));
                    continue;
                }
                2 => {
                    return Err(MigrateError::new(
                        ErrorKind::Limit,
                        None,
                        format!("function `{name}` exceeds the parameter budget"),
                    ));
                }
                3 => {
                    ctx.refusals.push(Refusal::new(
                        item,
                        RefusalReason::UnsupportedItem,
                        "`()` declares no prototype in C; write `(void)`",
                    ));
                    continue;
                }
                _ => {}
            }
            let mut params = vec![];
            let mut decayed = vec![];
            for (index, p) in fd.node.parameters.iter().enumerate() {
                let mut pc = false;
                let mut pt = vec![];
                // `P _Nonnull p` with a pointer typedef `P`: the qualifier is
                // a declaration specifier and applies to the typedef's pointer.
                let mut spec_null = Nullability::Unspecified;
                for s in &p.node.specifiers {
                    let is_type_spec = matches!(&s.node, DeclarationSpecifier::TypeSpecifier(_));
                    let qual_kind = match &s.node {
                        DeclarationSpecifier::TypeQualifier(q) => match q.node {
                            TypeQualifier::Const => 1u8,
                            TypeQualifier::Nonnull => 2,
                            TypeQualifier::Nullable => 3,
                            _ => 0,
                        },
                        _ => 0,
                    };
                    #[cfg(feature = "vesper-port")]
                    let ps_kind =
                        crate::binding::migrate_c_param_spec_kind(is_type_spec, qual_kind);
                    #[cfg(not(feature = "vesper-port"))]
                    let ps_kind = if is_type_spec {
                        1u8
                    } else if qual_kind == 1 {
                        2
                    } else if qual_kind == 2 {
                        3
                    } else if qual_kind == 3 {
                        4
                    } else {
                        0
                    };
                    match (ps_kind, &s.node) {
                        (1, DeclarationSpecifier::TypeSpecifier(t)) => pt.push(&t.node),
                        (2, _) => pc = true,
                        (3, _) => spec_null = Nullability::Nonnull,
                        (4, _) => spec_null = Nullability::Nullable,
                        _ => {}
                    }
                }
                let (mut pbase, pconst) = ctx.base_type(pt, pc, None)?;
                if let CType::Pointer { nullability, .. } = &mut pbase {
                    let spec_tag = match spec_null {
                        Nullability::Unspecified => 0u8,
                        Nullability::Nonnull => 1,
                        Nullability::Nullable => 2,
                    };
                    let ptr_tag = match *nullability {
                        Nullability::Unspecified => 0u8,
                        Nullability::Nonnull => 1,
                        Nullability::Nullable => 2,
                    };
                    #[cfg(feature = "vesper-port")]
                    let next_tag =
                        crate::binding::migrate_c_apply_spec_null(true, spec_tag, ptr_tag);
                    #[cfg(not(feature = "vesper-port"))]
                    let next_tag = if spec_tag != 0 { spec_tag } else { ptr_tag };
                    *nullability = match next_tag {
                        1 => Nullability::Nonnull,
                        2 => Nullability::Nullable,
                        _ => Nullability::Unspecified,
                    };
                }
                let (pname, mut pty) = match &p.node.declarator {
                    Some(decl) => ctx.declarator(&decl.node, pbase, pconst),
                    None => (None, pbase),
                };
                let is_void = pty == CType::Void;
                let is_array_ty = matches!(pty, CType::Array { .. });
                #[cfg(feature = "vesper-port")]
                let param_action = crate::binding::migrate_c_param_action(
                    fd.node.parameters.len() as u64,
                    pname.is_some(),
                    is_void,
                    is_array_ty,
                );
                #[cfg(not(feature = "vesper-port"))]
                let param_action = if fd.node.parameters.len() == 1 && pname.is_none() && is_void {
                    1u8
                } else if is_array_ty {
                    2
                } else {
                    0
                };
                if param_action == 1 {
                    break;
                }
                // Array parameters decay to pointers.
                let is_array = param_action == 2;
                if is_array {
                    let CType::Array {
                        elem, elem_const, ..
                    } = pty
                    else {
                        unreachable!("action 2 requires CType::Array");
                    };
                    pty = CType::Pointer {
                        pointee: elem,
                        pointee_const: elem_const,
                        nullability: Nullability::Unspecified,
                    };
                }
                decayed.push(is_array);
                params.push((pname.unwrap_or_else(|| format!("arg{index}")), pty));
            }
            let mut seen = BTreeSet::new();
            if let Some((dup, _)) = params.iter().find(|(n, _)| !seen.insert(n.clone())) {
                return Err(MigrateError::new(
                    ErrorKind::Duplicate,
                    None,
                    format!("function `{name}` repeats parameter `{dup}`"),
                ));
            }
            let extension_lists = specifiers
                .iter()
                .filter_map(|s| match &s.node {
                    DeclarationSpecifier::Extension(e) => Some(e.as_slice()),
                    _ => None,
                })
                .chain(std::iter::once(d.extensions.as_slice()));
            let attrs = match function_attributes(extension_lists, &ctx.constants) {
                Ok(a) => a,
                Err(why) => {
                    ctx.refusals
                        .push(Refusal::new(item, RefusalReason::BadAnnotation, why));
                    continue;
                }
            };
            match lift_function(&name, params, &decayed, ret, &attrs) {
                Ok(f) => ctx.functions.push(f),
                Err(r) => ctx.refusals.push(r),
            }
        }
    }
    // Wire layouts must compile through vesper_ffi; padding and unknown
    // struct references become refusals here.
    crate::synth::check_wire_layouts(&mut ctx.structs);
    let mut m = Migration {
        origin: Origin::CHeader {
            header: header.to_owned(),
        },
        functions: ctx.functions,
        structs: ctx.structs,
        enums: ctx.enums,
        refusals: ctx.refusals,
    };
    // A struct pointee needs a checked wire layout; otherwise the whole C
    // function is refused, as other unliftable C signatures are.
    crate::synth::check_pointer_pointees(&mut m);
    let (keep, refused): (Vec<_>, Vec<_>) = m.functions.into_iter().partition(|f| f.sys.is_ok());
    m.functions = keep;
    m.refusals
        .extend(refused.into_iter().filter_map(|f| f.sys.err()));
    Ok(m)
}

/// Whether `text` contains a typedef whose declared name is `name`.
#[cfg(feature = "vesper-port")]
fn redefines(text: &str, name: &str) -> bool {
    crate::binding::migrate_redefines(text.as_bytes(), name.as_bytes())
}

/// Whether `text` contains a typedef whose declared name is `name`.
#[cfg(not(feature = "vesper-port"))]
fn redefines(text: &str, name: &str) -> bool {
    text.split(';').any(|stmt| {
        let s = stmt.trim();
        s.starts_with("typedef")
            && s.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .next()
                == Some(name)
    })
}
