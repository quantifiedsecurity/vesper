//! C header front end over a preprocessor-free subset, parsed by @vesper/migrate.
//!
//! The reader accepts preprocessed input. To avoid a host preprocessor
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

pub mod readers;
pub use readers::analyze_header;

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

impl CType {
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
}

/// Strip comments, keeping newlines so line numbers stay correct.
const STATUS_SHIFT: u32 = 32;
const PAYLOAD_MASK: u64 = 0xffff_ffff;

const STRIP_OK: u64 = 0;
const STRIP_UNTERMINATED_BLOCK: u64 = 1;
const STRIP_UNTERMINATED_LIT: u64 = 2;

const FILTER_OK: u64 = 0;
const FILTER_LINE_CONTINUATION: u64 = 1;
const FILTER_BAD_INCLUDE: u64 = 2;
const FILTER_BAD_DEFINE: u64 = 3;
const FILTER_UNMATCHED_ENDIF: u64 = 4;
const FILTER_UNSUPPORTED_DIRECTIVE: u64 = 5;
const FILTER_UNTERMINATED_COND: u64 = 6;

/// Strips `//` and `/* ... */` comments from a C header via `@vesper/migrate`.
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

fn integer_type(tags: &[u8]) -> CType {
    match crate::binding::migrate_c_int_specifiers(tags) {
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

/// Evaluate an enumerator or array-size constant expression.
///
/// C evaluates these in `int` (C11 6.7.2.2 requires enumerator values to be
/// representable as `int`). The evaluator models signed `int` arithmetic only:
/// unsigned or long literals, and any intermediate value outside the `int`
/// range (overflow is undefined, an out-of-range literal changes type), make
/// the expression unsupported rather than silently computed in wider math.
fn eval_int_literal(radix: u8, digits: &str) -> Option<i128> {
    let mut out = [0u64];
    crate::binding::migrate_c_eval_int_literal(radix, digits.as_bytes(), &mut out)
        .then(|| i128::from(out[0]))
}

fn eval_unary(is_minus: bool, v: i128) -> Option<i128> {
    let v64 = i64::try_from(v).ok()?;
    let mut out = [0u64];
    crate::binding::migrate_c_eval_unary(is_minus, v64 as u64, &mut out)
        .then(|| i128::from(out[0] as i64))
}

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

fn classify_ptr_param(pointee: &CType, next_is_len: bool, decayed: bool) -> u8 {
    let (kind, is_byte) = match pointee {
        CType::Scalar(s) => (0, matches!(s, Scalar::U8 | Scalar::I8)),
        CType::Struct(_) => (1, false),
        CType::Refused(_, _) => (2, false),
        _ => (3, false),
    };
    crate::binding::migrate_c_classify_ptr_param(kind, is_byte, next_is_len, decayed)
}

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
        {
            i = crate::binding::migrate_c_lift_param_step(i as u64, false) as usize;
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

/// Whether `text` contains a typedef whose declared name is `name`.
fn redefines(text: &str, name: &str) -> bool {
    crate::binding::migrate_redefines(text.as_bytes(), name.as_bytes())
}
