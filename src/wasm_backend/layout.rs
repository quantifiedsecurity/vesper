//! The uniform value representation: every Vesper value is one Wasm `i64`.
//!
//! Narrow integers are sign- or zero-extended, wider integers occupy the
//! full word, `bool` is 0 or 1, `Unit`/`Never` are 0, `f64` is its IEEE bits and
//! every aggregate is a pointer into linear memory. An aggregate block is a
//! sequence of 8-byte slots: tuples and structs store their fields in
//! declaration order; an enum stores its variant index in slot 0 and the
//! variant's fields after it. A `String` is a pointer to its byte length
//! (one slot) followed by its UTF-8 bytes; literals live in static data. Aggregates are immutable values: a field write
//! copies the block, so `let b = a; b.x = 1` leaves `a` unchanged.
#[allow(unused_imports)]
use super::Unsupported as _;
use super::{Unsupported, WasmError};
use crate::{ast::*, check::World, numeric::IntegerKind};
use std::collections::BTreeMap;

/// Bytes of one slot of an aggregate block (one uniform `i64` value).
pub(crate) const SLOT_BYTES: u64 = 8;
/// [`SLOT_BYTES`] as an `i64.const` operand.
pub(crate) const SLOT_BYTES_I64: i64 = SLOT_BYTES as i64;
/// Byte offset of the first field of an enum variant, after the variant
/// index in slot 0.
pub(crate) const ENUM_PAYLOAD_OFFSET: u64 = SLOT_BYTES;
/// Bytes of a `String` block's length slot; its UTF-8 bytes follow it.
pub(crate) const STR_HEADER_BYTES: u64 = SLOT_BYTES;
/// [`STR_HEADER_BYTES`] as an `i64.const` operand.
pub(crate) const STR_HEADER_BYTES_I64: i64 = STR_HEADER_BYTES as i64;
/// Alignment exponents (log2 of the byte alignment) of a Wasm `MemArg`.
pub(crate) const ALIGN_2_LOG2: u32 = 1;
pub(crate) const ALIGN_4_LOG2: u32 = 2;
pub(crate) const ALIGN_8_LOG2: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scalar {
    I64,
    I32,
    I16,
    I8,
    U64,
    U32,
    U16,
    U8,
    Bool,
    F64,
    Unit,
    Never,
}

impl Scalar {
    pub(crate) fn integer_kind(self) -> Option<IntegerKind> {
        Some(match self {
            Self::I64 => IntegerKind::I64,
            Self::I32 => IntegerKind::I32,
            Self::I16 => IntegerKind::I16,
            Self::I8 => IntegerKind::I8,
            Self::U64 => IntegerKind::U64,
            Self::U32 => IntegerKind::U32,
            Self::U16 => IntegerKind::U16,
            Self::U8 => IntegerKind::U8,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct VariantShape {
    pub name: String,
    pub fields: Vec<(String, Type)>,
    pub named: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum Shape {
    Scalar(Scalar),
    Tuple(Vec<Type>),
    Struct {
        name: String,
        fields: Vec<(String, Type)>,
    },
    Enum {
        variants: Vec<VariantShape>,
    },
    /// `String`: an immutable byte block `[len, bytes...]`.
    Str,
    /// A generic parameter or inferred type: the value is carried uniformly
    /// but no type-directed operation may be applied to it.
    Opaque,
    Function,
}

impl Shape {
    pub(crate) fn scalar(&self) -> Option<Scalar> {
        if let Shape::Scalar(s) = self {
            Some(*s)
        } else {
            None
        }
    }
}

pub(crate) fn shape(world: &World, ty: &Type) -> Result<Shape, WasmError> {
    let ty = crate::numeric::default_type(ty);
    Ok(match &ty {
        Type::Named(n, args) => match n.as_str() {
            "i64" => Shape::Scalar(Scalar::I64),
            "i32" => Shape::Scalar(Scalar::I32),
            "i16" => Shape::Scalar(Scalar::I16),
            "i8" => Shape::Scalar(Scalar::I8),
            "u64" => Shape::Scalar(Scalar::U64),
            "u32" => Shape::Scalar(Scalar::U32),
            "u16" => Shape::Scalar(Scalar::U16),
            "u8" => Shape::Scalar(Scalar::U8),
            "bool" => Shape::Scalar(Scalar::Bool),
            "f64" => Shape::Scalar(Scalar::F64),
            "Unit" => Shape::Scalar(Scalar::Unit),
            "Never" => Shape::Scalar(Scalar::Never),
            "String" => Shape::Str,
            "f32" => {
                return Err(WasmError::unsupported(
                    Unsupported::Float32,
                    "",
                    "float kind f32".to_string(),
                ));
            }
            n if crate::numeric::is_integer_name(n) => {
                return Err(WasmError::unsupported(
                    Unsupported::IntegerWidth,
                    "",
                    format!("integer kind {n}"),
                ));
            }
            _ => {
                let Some(adt) = world.adts.get(n) else {
                    return Ok(Shape::Opaque);
                };
                let vars: BTreeMap<String, Type> = adt
                    .generics
                    .iter()
                    .zip(args)
                    .map(|(g, t)| (g.name.clone(), t.clone()))
                    .collect();
                let fields = |v: &Variant| {
                    v.fields
                        .iter()
                        .map(|f| (f.name.clone(), substitute(&f.ty, &vars)))
                        .collect::<Vec<_>>()
                };
                if adt.is_enum {
                    Shape::Enum {
                        variants: adt
                            .variants
                            .iter()
                            .map(|v| VariantShape {
                                name: v.name.clone(),
                                fields: fields(v),
                                named: v.named,
                            })
                            .collect(),
                    }
                } else {
                    Shape::Struct {
                        name: n.clone(),
                        fields: adt.variants.first().map(fields).unwrap_or_default(),
                    }
                }
            }
        },
        Type::Tuple(ts) if ts.is_empty() => Shape::Scalar(Scalar::Unit),
        Type::Tuple(ts) => Shape::Tuple(ts.clone()),
        Type::Function { .. } => Shape::Function,
        Type::IntLiteral(_) => Shape::Scalar(Scalar::I64),
        Type::Infer | Type::Row(_) => Shape::Opaque,
    })
}

/// Byte offset and type of field `name` of a tuple or struct value.
pub(crate) fn field(world: &World, ty: &Type, name: &str) -> Result<(u64, Type), WasmError> {
    match shape(world, ty)? {
        Shape::Tuple(ts) => {
            let i: usize = name.parse().map_err(|_| {
                WasmError::Invalid(format!("tuple field '{name}' of {ty} is not an index"))
            })?;
            let t = ts
                .get(i)
                .ok_or_else(|| WasmError::Invalid(format!("tuple {ty} has no field {i}")))?;
            Ok((SLOT_BYTES * i as u64, t.clone()))
        }
        Shape::Struct { fields, .. } => fields
            .iter()
            .position(|(n, _)| n == name)
            .map(|i| (SLOT_BYTES * i as u64, fields[i].1.clone()))
            .ok_or_else(|| WasmError::Invalid(format!("struct {ty} has no field '{name}'"))),
        _ => Err(WasmError::unsupported(
            Unsupported::Projection,
            "",
            format!("field '{name}' of {ty}"),
        )),
    }
}

/// Number of 8-byte slots of a struct or tuple block.
pub(crate) fn slots(world: &World, ty: &Type) -> Result<usize, WasmError> {
    Ok(match shape(world, ty)? {
        Shape::Tuple(ts) => ts.len(),
        Shape::Struct { fields, .. } => fields.len(),
        _ => return Err(WasmError::Invalid(format!("{ty} is not a product type"))),
    })
}

/// The variant of `constructor` in the enum or struct `ty`: (index, shape,
/// whether the type is an enum).
pub(crate) fn variant(
    world: &World,
    ty: &Type,
    constructor: &str,
) -> Result<(usize, VariantShape, bool), WasmError> {
    let short = constructor.rsplit("::").next().unwrap_or(constructor);
    match shape(world, ty)? {
        Shape::Enum { variants, .. } => variants
            .iter()
            .position(|v| v.name == short)
            .map(|i| (i, variants[i].clone(), true))
            .ok_or_else(|| WasmError::Invalid(format!("{ty} has no variant '{constructor}'"))),
        Shape::Struct { name, fields } => Ok((
            0,
            VariantShape {
                name,
                fields,
                named: true,
            },
            false,
        )),
        _ => Err(WasmError::Invalid(format!(
            "constructor '{constructor}' does not build {ty}"
        ))),
    }
}

/// Byte offset of field `index` of a variant block.
pub(crate) fn variant_offset(is_enum: bool, index: usize) -> u64 {
    SLOT_BYTES * (index as u64 + u64::from(is_enum))
}
