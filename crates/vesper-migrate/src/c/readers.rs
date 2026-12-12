//! Vesper declaration readers. The parser owns tokenization,
//! declarators, attributes and body boundaries. The adapter resolves type
//! names, invokes the shared lifter and checks the resulting Bridge layouts.
//! Unsupported grammar rejects the translation unit, never a partial export.
use super::*;
use crate::binding::{self, DeclarationNode as Node};
use std::path::Path;

// DeclarationNode.kind and Declarations.error in @vesper/migrate.
const FUNCTION: u64 = 0;
const RECORD: u64 = 1;
const ENUMERATION: u64 = 2;
const ALIAS: u64 = 3;
const MEMBER: u64 = 4;
const NONNULL_INDEX: u64 = 6;
const GLOBAL: u64 = 7;
const UNION: u64 = 8;
const MODULE: u64 = 9;
const FORWARD: u64 = 10;
const DOC: u64 = 11;
const VARIANT: u64 = 5;
const OPERAND: u64 = 12;
// Binary operators are contiguous, in migrate_c_eval_binary order.
const PLUS: u64 = 13;
const BIT_OR: u64 = 17;
const NEGATE: u64 = 18;
const PAREN: u64 = 19;
const IMPL: u64 = 20;
const INLINE_MODULE: u64 = 21;
const SCOPE_END: u64 = 22;
const CONSTANT: u64 = 23;
const IMPORT: u64 = 24;
const RUST_ALIAS: u64 = 25;
const TRAIT: u64 = 26;
const STATIC: u64 = 27;
// DeclarationNode.shape
const PLAIN: u64 = 0;
const NESTED_POINTER: u64 = 1;
const BITFIELD: u64 = 2;
const UNSUPPORTED_SHAPE: u64 = 3;
const ATOMIC: u64 = 4;
const PROJECTION: u64 = 5;
const REPR_MODIFIER: u64 = 6;
const GENERIC: u64 = 7;
const LIFETIME: u64 = 8;
const CALLBACK: u64 = 9;
const BORROWING: u64 = 10;
const LIFETIME_ARGUMENT: u64 = 11;
const COMPOUND: u64 = 12;
const STATIC_LIFETIME: &str = "static";
const INFERRED_LIFETIME: &str = "_";
const INTERIOR: u8 = 0;
const STD_STRING: u8 = 15;
const STD_UNARY: u8 = 16;
const STD_RESULT: u8 = 17;
const NAMED_TYPE: u8 = 19;
const FLOAT_TYPES: &[&str] = &["f32", "f64"];
const SIGNED_SIZE: &str = "isize";
const SINGLE_MODULE_NOTE: &str =
    "out-of-line module not followed from a single source; analyse the crate directory";
const LIMIT: u64 = 2;
const UNSUPPORTED: u64 = 3;

fn syntax(detail: impl Into<String>) -> MigrateError {
    MigrateError::new(ErrorKind::Syntax, None, detail)
}

fn unique(set: &mut BTreeSet<String>, name: &str) -> Result<(), MigrateError> {
    if set.insert(name.to_owned()) {
        Ok(())
    } else {
        Err(MigrateError::new(
            ErrorKind::Duplicate,
            None,
            format!("duplicate declaration '{name}'"),
        ))
    }
}

fn span(text: &str, start: u64, end: u64) -> Result<&str, MigrateError> {
    text.get(start as usize..end as usize)
        .ok_or_else(|| syntax("invalid declaration span"))
}

fn name(text: &str, d: Node) -> Result<&str, MigrateError> {
    span(text, d.name, d.end_name)
}

fn ty(text: &str, d: Node) -> Result<&str, MigrateError> {
    span(text, d.ty, d.end_ty)
}

// Rust paths local to the crate are resolved against the same flat
// public type environment as inherent impl owners. Keep foreign paths.
fn local_type(path: &str) -> &str {
    if matches!(path.split_once("::"), Some(("crate" | "self" | "super", _))) {
        path.rsplit("::").next().unwrap_or(path)
    } else {
        path
    }
}

fn integer(text: &str) -> Result<i128, MigrateError> {
    const BASES: [(&str, u32); 4] = [("0x", 16), ("0X", 16), ("0o", 8), ("0b", 2)];
    const DECIMAL: u32 = 10;
    const SUFFIXES: &[&str] = &[
        "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize",
    ];
    let (negative, literal) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let literal = SUFFIXES
        .iter()
        .find_map(|s| literal.strip_suffix(s))
        .unwrap_or(literal);
    let (digits, radix) = BASES
        .into_iter()
        .find_map(|(prefix, base)| literal.strip_prefix(prefix).map(|v| (v, base)))
        .unwrap_or((literal, DECIMAL));
    let n = i128::from_str_radix(&digits.replace('_', ""), radix)
        .map_err(|_| syntax("invalid integer constant"))?;
    Ok(if negative { -n } else { n })
}

const SCALARS: &[Scalar] = &[
    Scalar::U8,
    Scalar::I8,
    Scalar::U16,
    Scalar::I16,
    Scalar::U32,
    Scalar::I32,
    Scalar::U64,
    Scalar::I64,
    Scalar::Usize,
];

fn scalar(s: &str) -> Option<Scalar> {
    SCALARS.iter().copied().find(|v| v.name() == s)
}

// A well-formed but unliftable type refuses only its enclosing item.
// Malformed input and budget errors still invalidate the whole source.
enum TypeFailure {
    Invalid(MigrateError),
    Refused(RefusalReason, String),
}

impl From<MigrateError> for TypeFailure {
    fn from(error: MigrateError) -> Self {
        Self::Invalid(error)
    }
}

fn unknown_type(t: &str) -> String {
    format!("unknown type `{t}` (not a public crate item or supported std type)")
}

struct Reader<'a> {
    text: &'a str,
    rust: bool,
    type_depth: usize,
    type_budget: usize,
    aliases: BTreeMap<String, CType>,
    const_aliases: BTreeSet<String>,
    constants: BTreeMap<String, i128>,
    rust_types: BTreeSet<String>,
    rust_aliases: BTreeMap<String, Option<Node>>,
    rejected: BTreeMap<String, Refusal>,
    output: Migration,
}

fn c_literal(s: &str) -> Option<i128> {
    const OCTAL: u8 = 8;
    const HEX: u8 = 16;
    const DECIMAL: u8 = 10;
    if let Some(digits) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return (!digits.is_empty())
            .then(|| eval_int_literal(HEX, digits))
            .flatten();
    }
    eval_int_literal(if s.starts_with('0') { OCTAL } else { DECIMAL }, s)
}

impl Reader<'_> {
    fn expression(&self, nodes: &[Node]) -> Option<i128> {
        let mut stack = Vec::new();
        for &n in nodes {
            let value = match n.kind {
                OPERAND => {
                    let token = ty(self.text, n).ok()?;
                    self.constants
                        .get(token)
                        .copied()
                        .or_else(|| c_literal(token))?
                }
                NEGATE => eval_unary(true, stack.pop()?)?,
                PLUS..=BIT_OR => {
                    let right = stack.pop()?;
                    let left = stack.pop()?;
                    let mut out = [0u64];
                    if !binding::migrate_c_eval_binary(
                        (n.kind - PLUS) as u8,
                        left as u64,
                        right as u64,
                        &mut out,
                    ) {
                        return None;
                    }
                    i128::from(out[0] as i64)
                }
                _ => return None,
            };
            stack.push(value);
        }
        if stack.len() == 1 { stack.pop() } else { None }
    }

    fn resolve(&self, d: Node) -> Result<CType, MigrateError> {
        let refusal = match d.shape {
            BITFIELD => Some((RefusalReason::Bitfield, "bit-field has no wire layout")),
            ATOMIC => Some((RefusalReason::InteriorMutability, "atomic object")),
            UNSUPPORTED_SHAPE => Some((RefusalReason::UnsupportedType, "unsupported declarator")),
            _ => None,
        };
        if let Some((reason, why)) = refusal {
            return Ok(CType::Refused(reason, why.into()));
        }
        const INTEGER_SPECS: &[&str] = &["signed", "unsigned", "char", "short", "int", "long"];
        let s = ty(self.text, d)?;
        let (d, s) = if self.rust {
            let Some(resolved) = self.unalias(d, s) else {
                return Ok(CType::Refused(
                    RefusalReason::UnsupportedType,
                    format!("ambiguous field type '{s}'"),
                ));
            };
            resolved
        } else {
            (d, s)
        };
        let shared = d.shared || self.const_aliases.contains(s);
        let mut base = if self.rust {
            if let Some(v) = scalar(s) {
                CType::Scalar(v)
            } else if s == "bool" {
                CType::CBool
            } else if s.is_empty() {
                CType::Void
            } else {
                CType::Struct(s.into())
            }
        } else if d.no_prototype && d.kind == MEMBER {
            CType::Refused(
                RefusalReason::FunctionPointer,
                "function pointers and callbacks are unsupported".into(),
            )
        } else if let Some(c) = builtin(s).or_else(|| self.aliases.get(s).cloned()) {
            c
        } else {
            let words = s.split_ascii_whitespace().collect::<Vec<_>>();
            match words.as_slice() {
                ["void"] => CType::Void,
                ["struct", t] => CType::Struct((*t).into()),
                ["enum", t] => CType::Enum((*t).into()),
                ["_Bool"] => CType::CBool,
                ["float" | "double"] => {
                    CType::Refused(RefusalReason::Floating, "floating point carrier".into())
                }
                _ => {
                    let tags = words
                        .iter()
                        .map(|w| {
                            INTEGER_SPECS
                                .iter()
                                .position(|x| x == w)
                                .map(|i| (i + 1) as u8)
                                .ok_or_else(|| syntax(format!("unknown type '{s}'")))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    integer_type(&tags)
                }
            }
        };
        if d.pointer && d.array || d.nonnull && d.nullable {
            return Err(syntax("unsupported or contradictory declarator"));
        }
        let qualifier = if d.nonnull {
            Nullability::Nonnull
        } else if d.nullable {
            Nullability::Nullable
        } else {
            Nullability::Unspecified
        };
        if d.pointer {
            if d.shape == NESTED_POINTER {
                base = CType::Pointer {
                    pointee: Box::new(base),
                    pointee_const: shared,
                    nullability: Nullability::Unspecified,
                };
            }
            base = CType::Pointer {
                pointee: Box::new(base),
                pointee_const: shared,
                nullability: qualifier,
            };
        } else if d.array {
            let len = if d.size == d.end_size {
                None
            } else if !self.rust {
                let tree = binding::migrate_c_array_bound(self.text.as_bytes(), d.size);
                let view = tree.as_ref();
                let n = (view.error() == 0 && view.pos() == d.end_size)
                    .then(|| self.expression(&view.nodes().iter().collect::<Vec<_>>()))
                    .flatten()
                    .and_then(|n| u64::try_from(n).ok());
                let Some(n) = n else {
                    return Ok(CType::Refused(
                        RefusalReason::UnsupportedType,
                        "unsupported array bound".into(),
                    ));
                };
                Some(n)
            } else {
                Some(
                    u64::try_from(integer(span(self.text, d.size, d.end_size)?)?)
                        .map_err(|_| syntax("invalid array size"))?,
                )
            };
            base = CType::Array {
                elem: Box::new(base),
                len,
                elem_const: shared,
            };
        } else if qualifier != Nullability::Unspecified {
            let CType::Pointer { nullability, .. } = &mut base else {
                return Err(syntax("nullability requires a pointer"));
            };
            *nullability = qualifier;
        }
        Ok(base)
    }

    fn alias(&mut self, key: &str, value: CType) -> Result<(), MigrateError> {
        if self.aliases.insert(key.to_owned(), value).is_some() {
            return Err(MigrateError::new(
                ErrorKind::Duplicate,
                None,
                format!("duplicate typedef '{key}'"),
            ));
        }
        Ok(())
    }

    fn record(&mut self, key: &str, d: Node, children: &[Node]) -> Result<(), MigrateError> {
        if self.rust {
            let reject = match d.shape {
                LIFETIME => Some((
                    RefusalReason::BorrowingType,
                    "struct has lifetime parameters, so it stores borrows".to_owned(),
                )),
                GENERIC => Some((
                    RefusalReason::Generic,
                    "type and const generics are not lifted".into(),
                )),
                UNSUPPORTED_SHAPE => Some((
                    RefusalReason::UnsupportedItem,
                    "tuple structs are unsupported".into(),
                )),
                _ => self.rejected_field(children)?,
            };
            if let Some((reason, detail)) = reject {
                self.rejected.insert(
                    key.into(),
                    Refusal::new(format!("struct {key}"), reason, detail),
                );
                return Ok(());
            }
        }
        let mut fields = Vec::new();
        let mut names = BTreeSet::new();
        let mut layout = Vec::new();
        let mut failure = None;
        for &field in children {
            let id = name(self.text, field)?;
            unique(&mut names, id)?;
            let t = self.resolve(field)?;
            fields.push(LiftedField {
                name: id.into(),
                ty: if self.rust {
                    let (node, text) = self
                        .unalias(field, ty(self.text, field)?)
                        .ok_or_else(|| syntax("unresolved Rust field alias"))?;
                    match self.aggregate_label(node, text) {
                        Ok(label) => label.unwrap_or_else(|| t.vesper()),
                        Err(TypeFailure::Invalid(e)) => return Err(e),
                        Err(TypeFailure::Refused(reason, detail)) => {
                            self.rejected.insert(
                                key.into(),
                                Refusal::new(
                                    format!("struct {key}"),
                                    reason,
                                    format!("field `{id}`: {detail}"),
                                ),
                            );
                            return Ok(());
                        }
                    }
                } else {
                    t.vesper()
                },
            });
            match wire_type(&t) {
                Ok(w) => layout.push(Field::new(id, w)),
                Err((reason, why)) => {
                    failure.get_or_insert_with(|| {
                        Refusal::new(
                            format!("struct {key}"),
                            reason,
                            format!("field `{id}`: {why}"),
                        )
                    });
                }
            }
        }
        if self.rust && (!d.c_abi || d.shape == REPR_MODIFIER) {
            failure = Some(Refusal::new(
                format!("struct {key}"),
                RefusalReason::WireLayout,
                "no #[repr(C)]: Rust struct layout is unspecified",
            ));
        }
        self.output.structs.push(LiftedStruct {
            name: key.into(),
            fields,
            wire: failure.map_or_else(|| Ok(Declaration::new(key, layout)), Err),
        });
        if !self.rust && d.ty != d.end_ty {
            self.alias(ty(self.text, d)?, CType::Struct(key.into()))?;
        }
        Ok(())
    }

    fn enumeration(&mut self, key: &str, d: Node, children: &[Node]) -> Result<(), MigrateError> {
        if self.rust && children.iter().any(|v| v.shape == UNSUPPORTED_SHAPE) {
            self.rejected.insert(
                key.into(),
                Refusal::new(
                    format!("enum {key}"),
                    RefusalReason::UnsupportedItem,
                    "data-carrying enums are not lifted",
                ),
            );
            return Ok(());
        }
        let mut variants = vec![];
        let mut names = BTreeSet::new();
        let mut next = 0;
        let mut begin = 0;
        let mut bad = None;
        for (i, &var) in children.iter().enumerate() {
            if var.kind != VARIANT {
                continue;
            }
            let id = name(self.text, var)?;
            unique(&mut names, id)?;
            let value = if self.rust {
                if var.ty == var.end_ty {
                    next
                } else {
                    integer(ty(self.text, var)?)?
                }
            } else {
                let v = if begin == i {
                    Some(next)
                } else {
                    self.expression(&children[begin..i])
                };
                begin = i + 1;
                let Some(v) =
                    v.filter(|v| var.shape != UNSUPPORTED_SHAPE && i32::try_from(*v).is_ok())
                else {
                    bad = Some(format!(
                        "enumerator `{id}` is not an integer constant expression in the supported subset"
                    ));
                    break;
                };
                if self.constants.insert(id.into(), v).is_some() {
                    return Err(MigrateError::new(
                        ErrorKind::Duplicate,
                        None,
                        format!("enumerator `{id}` defined twice"),
                    ));
                }
                v
            };
            variants.push((id.into(), value));
            next = value
                .checked_add(1)
                .ok_or_else(|| syntax("enum overflow"))?;
        }
        let carrier = if self.rust {
            match scalar(ty(self.text, d)?).filter(|v| !v.signed() && *v != Scalar::Usize) {
                None => {
                    let detail = if scalar(ty(self.text, d)?).is_some_and(|s| s.signed()) {
                        "signed #[repr] carriers are not .vsys enum carriers (they must be unsigned)"
                    } else {
                        "a Rust enum without #[repr(u8|u16|u32|u64)] has no stable ABI carrier"
                    };
                    Err(Refusal::new(
                        format!("enum {key}"),
                        RefusalReason::ImplementationDefinedCarrier,
                        detail,
                    ))
                }
                Some(repr)
                    if d.shape == REPR_MODIFIER
                        || variants
                            .iter()
                            .any(|(_, v)| *v < 0 || *v >= (1i128 << repr.bits())) =>
                {
                    Err(Refusal::new(
                        format!("enum {key}"),
                        RefusalReason::UnsupportedType,
                        "discriminant outside the carrier range",
                    ))
                }
                Some(repr) => Ok(repr),
            }
        } else {
            if d.ty != d.end_ty {
                self.alias(ty(self.text, d)?, CType::Enum(key.into()))?;
            }
            Err(match bad {
                Some(why) => {
                    Refusal::new(format!("enum {key}"), RefusalReason::UnsupportedType, why)
                }
                None => Refusal::new(
                    format!("enum {key}"),
                    RefusalReason::ImplementationDefinedCarrier,
                    "a C enum's ABI carrier is implementation-defined; pass it through a fixed-width typedef",
                ),
            })
        };
        self.output.enums.push(LiftedEnum {
            name: key.into(),
            variants,
            carrier,
        });
        Ok(())
    }

    fn prototype(
        &self,
        key: &str,
        d: Node,
        children: &[Node],
    ) -> Result<Result<LiftedFunction, Refusal>, MigrateError> {
        let item = format!("fn {key}");
        if d.private_symbol {
            return Ok(Err(Refusal::new(
                item,
                RefusalReason::UnsupportedItem,
                "static functions have no linkable symbol",
            )));
        }
        if d.no_prototype {
            return Ok(Err(Refusal::new(
                item,
                RefusalReason::UnsupportedItem,
                "`()` or K&R parameters declare no prototype in C; write `(void)`",
            )));
        }
        if d.variadic {
            return Ok(Err(Refusal::new(
                item,
                RefusalReason::Variadic,
                "variadic functions have no fixed ABI signature",
            )));
        }
        let mut indices = BTreeSet::new();
        let mut names = BTreeSet::new();
        let mut args = vec![];
        let mut decay = vec![];
        for &param in children {
            if param.kind == NONNULL_INDEX {
                indices.insert(
                    usize::try_from(integer(ty(self.text, param)?)?)
                        .map_err(|_| syntax("bad nonnull index"))?,
                );
                continue;
            }
            let id = name(self.text, param)?;
            let id = if id.is_empty() {
                format!("arg{}", args.len())
            } else {
                id.to_owned()
            };
            unique(&mut names, &id)?;
            // A typedef can supply the array bound even when the parameter
            // itself has no brackets. Record decay before erasing its extent.
            let resolved = self.resolve(param)?;
            decay.push(matches!(resolved, CType::Array { .. }));
            let t = match resolved {
                CType::Array {
                    elem, elem_const, ..
                } => CType::Pointer {
                    pointee: elem,
                    pointee_const: elem_const,
                    nullability: Nullability::Unspecified,
                },
                t => t,
            };
            args.push((id, t));
        }
        let nonnull = if d.nonnull_all {
            NonnullAttr::All
        } else if indices.is_empty() {
            NonnullAttr::None
        } else {
            NonnullAttr::Indices(indices)
        };
        Ok(lift_function(
            key,
            args,
            &decay,
            self.resolve(d)?,
            &(nonnull, d.returns_nonnull),
        ))
    }

    fn parse(mut self, limits: Limits) -> Result<Migration, MigrateError> {
        let tree = binding::migrate_declarations(
            self.text.as_bytes(),
            self.rust,
            limits.items as u64,
            limits.parameters as u64,
        );
        let view = tree.as_ref();
        if view.error() != 0 {
            let line = self.text.as_bytes()[..self.text.len().min(view.pos() as usize)]
                .iter()
                .filter(|b| **b == b'\n')
                .count()
                + 1;
            let (kind, msg) = match view.error() {
                LIMIT => (ErrorKind::Limit, "declaration budget exceeded"),
                UNSUPPORTED => (
                    ErrorKind::Syntax,
                    "unsupported declaration in Vesper reader",
                ),
                _ => (ErrorKind::Syntax, "invalid declaration in Vesper reader"),
            };
            return Err(MigrateError::new(kind, Some(line), msg));
        }
        let mut nodes = view.nodes().iter();
        let mut symbols = BTreeSet::new();
        let mut types = BTreeSet::new();
        let mut rust_functions = vec![];
        let mut scopes: Vec<Node> = vec![];
        let mut records = vec![];
        let mut pending = Vec::new();
        while let Some(d) = nodes.next() {
            if d.kind == DOC {
                pending.push(ty(self.text, d)?);
                continue;
            }
            let docs = std::mem::take(&mut pending);
            let children = nodes.by_ref().take(d.children as usize).collect::<Vec<_>>();
            if children.len() as u64 != d.children {
                return Err(syntax("incomplete declaration"));
            }
            let key = name(self.text, d)?;
            if d.kind == SCOPE_END {
                scopes.pop();
                continue;
            }
            let hidden = scopes.iter().any(|s| s.private_symbol || s.conditional);
            let method = scopes
                .last()
                .filter(|s| s.kind == IMPL)
                .map(|s| name(self.text, *s))
                .transpose()?;
            let symbol = if let Some(owner) = method {
                format!("{owner}::{key}")
            } else {
                key.to_string()
            };
            if matches!(d.kind, IMPL | INLINE_MODULE) {
                scopes.push(d);
            }
            if self.rust && (hidden || d.private_symbol && d.kind != RUST_ALIAS) {
                continue;
            }
            if d.conditional {
                let prefix = match d.kind {
                    FUNCTION => "fn",
                    MODULE | INLINE_MODULE => "mod",
                    RECORD => "struct",
                    ENUMERATION => "enum",
                    _ => "item",
                };
                self.output.refusals.push(Refusal::new(
                    format!("{prefix} {symbol}"),
                    RefusalReason::UnsupportedItem,
                    "conditional compilation requires a specific build",
                ));
                continue;
            }
            match d.kind {
                FORWARD | IMPL | INLINE_MODULE | IMPORT => continue,
                RUST_ALIAS => {
                    self.rust_aliases
                        .entry(key.into())
                        .and_modify(|e| *e = None)
                        .or_insert(Some(d));
                }
                CONSTANT => self.output.refusals.push(Refusal::new(
                    format!("const {key}"),
                    RefusalReason::UnsupportedItem,
                    "constants are not part of a migrated signature",
                )),
                TRAIT | STATIC => {
                    let (prefix, detail) = if d.kind == TRAIT {
                        (
                            "trait",
                            "traits are lifted by the Pact bridge, not by vesper migrate",
                        )
                    } else {
                        ("static", "global state is not lifted")
                    };
                    self.output.refusals.push(Refusal::new(
                        format!("{prefix} {key}"),
                        RefusalReason::UnsupportedItem,
                        detail,
                    ));
                }
                ALIAS => {
                    self.alias(key, self.resolve(d)?)?;
                    if !d.pointer && (d.shared || self.const_aliases.contains(ty(self.text, d)?)) {
                        self.const_aliases.insert(key.into());
                    }
                }
                RECORD | ENUMERATION => {
                    unique(&mut types, key)?;
                    if self.rust && d.kind == RECORD {
                        records.push((key, d, children));
                    } else if d.kind == RECORD {
                        self.record(key, d, &children)?;
                    } else {
                        self.enumeration(key, d, &children)?;
                    }
                }
                FUNCTION => {
                    unique(&mut symbols, &symbol)?;
                    if self.rust {
                        rust_functions.push((symbol, d, children, docs));
                    } else {
                        match self.prototype(key, d, &children)? {
                            Ok(f) => self.output.functions.push(f),
                            Err(r) => self.output.refusals.push(r),
                        }
                    }
                }
                GLOBAL => self.output.refusals.push(Refusal::new(
                    format!("global {key}"),
                    RefusalReason::UnsupportedItem,
                    "global variables are not part of a Bridge sys-spec",
                )),
                UNION => self.output.refusals.push(Refusal::new(
                    format!("union {key}"),
                    RefusalReason::Union,
                    "unions overlay fields and have no FieldTree or wire layout",
                )),
                MODULE => self.output.refusals.push(Refusal::new(
                    format!("mod {key}"),
                    RefusalReason::UnsupportedItem,
                    SINGLE_MODULE_NOTE,
                )),
                _ => return Err(syntax("unknown declaration kind")),
            }
        }
        // Resolve Rust fields against every visible declaration, including
        // later records. The second pass removes dependants of refused items.
        self.rust_types = types;
        // A rejected field type also rejects its containing type, even
        // when the definition appears later in another module.
        for (key, d, fields) in &records {
            self.record(key, *d, fields)?;
        }
        loop {
            let before = self.rejected.len();
            for (key, _, fields) in &records {
                if !self.rejected.contains_key(*key)
                    && let Some((reason, detail)) = self.rejected_field(fields)?
                {
                    self.rejected.insert(
                        (*key).into(),
                        Refusal::new(format!("struct {key}"), reason, detail),
                    );
                }
            }
            if before == self.rejected.len() {
                break;
            }
        }
        self.output
            .structs
            .retain(|s| !self.rejected.contains_key(&s.name));
        self.output.refusals.extend(self.rejected.values().cloned());
        for (key, d, params, docs) in rust_functions {
            if let Some((owner, _)) = key.split_once("::")
                && self.output.structure(owner).is_none()
                && self.output.enumeration(owner).is_none()
            {
                continue;
            }
            match self.rust_function(&key, d, &params, docs)? {
                Ok(f) => self.output.functions.push(f),
                Err(r) => self.output.refusals.push(r),
            }
        }
        crate::synth::check_wire_layouts(&mut self.output.structs);
        crate::synth::check_pointer_pointees(&mut self.output);
        if self.rust {
            self.output.functions.sort_by(|x, y| x.name.cmp(&y.name));
            self.output.structs.sort_by(|x, y| x.name.cmp(&y.name));
            self.output.enums.sort_by(|x, y| x.name.cmp(&y.name));
            self.output.refusals.sort();
        } else {
            let (keep, refused): (Vec<_>, Vec<_>) = self
                .output
                .functions
                .into_iter()
                .partition(|f| f.sys.is_ok());
            self.output.functions = keep;
            self.output
                .refusals
                .extend(refused.into_iter().filter_map(|f| f.sys.err()));
        }
        Ok(self.output)
    }
}

fn read(text: &str, origin: Origin, limits: Limits) -> Result<Migration, MigrateError> {
    Reader {
        text,
        rust: matches!(origin, Origin::RustCrate { .. }),
        type_depth: limits.nesting.min(Limits::default().nesting),
        type_budget: limits.source_bytes,
        aliases: BTreeMap::new(),
        const_aliases: BTreeSet::new(),
        constants: BTreeMap::new(),
        rejected: BTreeMap::new(),
        rust_types: BTreeSet::new(),
        rust_aliases: BTreeMap::new(),
        output: Migration {
            origin,
            functions: vec![],
            structs: vec![],
            enums: vec![],
            refusals: vec![],
        },
    }
    .parse(limits)
}

/// Parse a preprocessed C header and lift its declarations.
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
    read(
        &text,
        Origin::CHeader {
            header: header.into(),
        },
        limits,
    )
}

/// Parse a single Rust module and lift its public declarations.
pub fn analyze_source(
    crate_name: &str,
    source: &str,
    limits: Limits,
) -> Result<Migration, MigrateError> {
    if source.len() > limits.source_bytes || source.len() > limits.total_bytes || limits.files == 0
    {
        return Err(MigrateError::new(
            ErrorKind::Limit,
            None,
            "Rust source budget exceeded",
        ));
    }
    crate::check_nesting(source, limits.nesting)?;
    read(
        source,
        Origin::RustCrate {
            name: crate_name.into(),
        },
        limits,
    )
}

impl Reader<'_> {
    fn rejected_field(
        &self,
        fields: &[Node],
    ) -> Result<Option<(RefusalReason, String)>, MigrateError> {
        for &f in fields {
            let field = name(self.text, f)?;
            let t = local_type(ty(self.text, f)?);
            // The wire type environment contains public crate items. A
            // private alias must not make an otherwise opaque field public.
            if self
                .rust_aliases
                .get(t)
                .is_some_and(|alias| alias.is_some_and(|d| d.private_symbol))
            {
                return Ok(Some((
                    RefusalReason::UnsupportedType,
                    format!("field `{field}`: {}", unknown_type(t)),
                )));
            }
            let Some((f, t)) = self.unalias(f, t) else {
                return Ok(Some((
                    RefusalReason::UnsupportedType,
                    format!("field `{field}`: ambiguous type `{t}`"),
                )));
            };
            let base = t.split('<').next().unwrap_or(t).trim();
            let last = base.rsplit("::").next().unwrap_or(base);
            if f.pointer || matches!(f.shape, BORROWING | LIFETIME_ARGUMENT) {
                return Ok(Some((
                    RefusalReason::BorrowingType,
                    format!("field `{field}` stores a borrow or raw pointer"),
                )));
            }
            if binding::migrate_rust_path_type_tag(last.as_bytes()) == INTERIOR {
                return Ok(Some((
                    RefusalReason::InteriorMutability,
                    format!(
                        "field `{field}`: `{last}` permits mutation through a shared reference"
                    ),
                )));
            }
            if f.shape != COMPOUND
                && binding::migrate_rust_path_type_tag(last.as_bytes()) == NAMED_TYPE
                && !self.rust_types.contains(t)
            {
                return Ok(Some((
                    RefusalReason::UnsupportedType,
                    format!("field `{field}`: {}", unknown_type(t)),
                )));
            }
            if let Some(err) = self.rejected.get(last) {
                return Ok(Some((
                    err.reason,
                    format!("field `{field}` uses refused type `{last}`"),
                )));
            }
            if f.shape == COMPOUND && !self.rejected.is_empty() {
                match self.render_type(t) {
                    Ok(_) => (),
                    Err(TypeFailure::Invalid(e)) => return Err(e),
                    Err(TypeFailure::Refused(reason, detail)) => {
                        return Ok(Some((reason, format!("field `{field}`: {detail}"))));
                    }
                }
            }
        }
        Ok(None)
    }

    fn unalias<'a>(&'a self, mut node: Node, initial: &'a str) -> Option<(Node, &'a str)> {
        let mut t = local_type(initial);
        let mut seen = BTreeSet::new();
        loop {
            if node.shape == COMPOUND && t.starts_with('(') {
                let tree = binding::migrate_type_parts(t.as_bytes());
                let view = tree.as_ref();
                let mut parts = view.nodes().iter();
                let head = parts.next()?;
                if view.error() == 0
                    && head.shape == PLAIN
                    && let Some(inner) = parts.next()
                {
                    let group = ty(t, inner).ok()?.trim();
                    // Only unwrap a name. Complex types need the aggregate
                    // checks below even when surrounded by parentheses.
                    if !group.is_empty()
                        && group
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        node.shape = PLAIN;
                        t = group;
                    }
                }
            }
            let Some(alias) = self.rust_aliases.get(t) else {
                break;
            };
            let alias = (*alias)?;
            if !seen.insert(t)
                || alias.shape == CALLBACK
                || node.pointer && alias.pointer
                || node.array && (alias.array || alias.pointer)
            {
                return None;
            }
            if alias.pointer {
                node = alias;
            } else if alias.array {
                node.array = true;
                node.size = alias.size;
                node.end_size = alias.end_size;
                node.shape = alias.shape;
            } else if alias.shape == COMPOUND {
                node.shape = alias.shape;
            }
            t = local_type(ty(self.text, alias).ok()?);
        }
        Some((node, t))
    }

    fn accesses(
        &self,
        d: Node,
        id: &str,
        shared: bool,
    ) -> Result<(Mode, Option<Vec<String>>), MigrateError> {
        let body = span(self.text, d.body, d.end_body)?;
        let scan = binding::migrate_field_accesses(body.as_bytes(), id.as_bytes());
        let mut summary = crate::lift::LegacyRustParamSummary {
            param_name: id.to_owned(),
            ty_name: String::new(),
            is_owned_move: false,
            is_unique_borrow: !shared,
            whole_value_access: scan.as_ref().error() != 0,
            read_field_paths: Vec::new(),
            mutated_field_paths: Vec::new(),
        };
        let view = scan.as_ref();
        let mut nodes = view.nodes().iter();
        while let Some(field) = nodes.next() {
            if field.shape != PROJECTION {
                summary.whole_value_access = true;
                break;
            }
            let mut path = name(body, field)?.to_string();
            for _ in 0..field.children {
                path.push('.');
                path.push_str(name(
                    body,
                    nodes
                        .next()
                        .ok_or_else(|| syntax("incomplete projection"))?,
                )?);
            }
            if shared || field.shared {
                summary.read_field_paths.push(path);
            } else {
                summary.mutated_field_paths.push(path);
            }
        }
        let lifted = summary.lift();
        Ok((lifted.mode, lifted.footprint))
    }

    // Render a checked type tree. A type with no Bridge carrier may
    // still be a useful Vesper signature, but can never become a syscall.
    fn render_type(&self, text: &str) -> Result<String, TypeFailure> {
        let mut budget = self.type_budget;
        self.render_part(text, 0, &mut budget)
    }

    fn render_part(
        &self,
        text: &str,
        depth: usize,
        budget: &mut usize,
    ) -> Result<String, TypeFailure> {
        if depth > self.type_depth {
            return Err(MigrateError::new(ErrorKind::Limit, None, "type nesting exceeded").into());
        }
        let text = text.trim();
        let text = if text.contains('<') {
            text
        } else {
            local_type(text)
        };
        if let Some(alias) = self.rust_aliases.get(text) {
            let alias = alias
                .filter(|a| !a.private_symbol && !a.pointer && a.shape != CALLBACK)
                .ok_or_else(|| {
                    TypeFailure::Refused(RefusalReason::UnsupportedType, unknown_type(text))
                })?;
            // A short chain of tuple aliases can double the expansion at
            // every hop. Bound all branches together, in addition to depth.
            let body = ty(self.text, alias)?;
            *budget = budget.checked_sub(body.len()).ok_or_else(|| {
                MigrateError::new(
                    ErrorKind::Limit,
                    None,
                    "type alias expansion exceeds source byte budget",
                )
            })?;
            let target = self.render_part(body, depth + 1, budget)?;
            return if alias.array {
                let n = array_len(span(self.text, alias.size, alias.end_size)?)?;
                Ok(format!("[{target}; {n}]"))
            } else {
                Ok(target)
            };
        }
        let parts = binding::migrate_type_parts(text.as_bytes());
        let view = parts.as_ref();
        if view.error() != 0 {
            return Err(syntax("malformed Rust type").into());
        }
        let mut nodes = view.nodes().iter();
        let head = nodes.next().ok_or_else(|| syntax("missing type"))?;
        if head.shape == GENERIC {
            return Err(TypeFailure::Refused(
                RefusalReason::Generic,
                "`impl Trait`/`dyn Trait` has no concrete layout".into(),
            ));
        }
        let mut args = Vec::new();
        for node in nodes {
            let value = ty(text, node)?;
            if node.kind == OPERAND {
                args.push(array_len(value)?.to_string());
            } else {
                args.push(self.render_part(value, depth + 1, budget)?);
            }
        }
        if head.kind == PAREN {
            return Ok(match args.as_slice() {
                [] => "Unit".into(),
                [one] if head.shape == PLAIN => one.clone(),
                _ => format!("({})", args.join(", ")),
            });
        }
        if head.array {
            return match args.as_slice() {
                [elem, len] => Ok(format!("[{elem}; {len}]")),
                _ => Err(syntax("unsupported unsized element").into()),
            };
        }
        let t = local_type(name(text, head)?);
        if let Some(err) = self.rejected.get(t) {
            return Err(TypeFailure::Refused(
                err.reason,
                format!("uses `{t}`, which was refused: {}", err.detail),
            ));
        }
        match (
            binding::migrate_rust_path_type_tag(t.as_bytes()),
            args.len(),
        ) {
            (STD_UNARY, 1) | (STD_RESULT, 2) => Ok(format!("{t}[{}]", args.join(", "))),
            (STD_STRING, 0) => Ok(t.into()),
            (_, 0)
                if self.rust_value(t).is_ok()
                    || self.rust_types.contains(t)
                    || FLOAT_TYPES.contains(&t)
                    || t == SIGNED_SIZE =>
            {
                Ok(t.into())
            }
            (NAMED_TYPE, _) if !self.rust_types.contains(t) => Err(TypeFailure::Refused(
                RefusalReason::UnsupportedType,
                unknown_type(t),
            )),
            _ => Err(TypeFailure::Refused(
                RefusalReason::Generic,
                format!("unsupported type or argument count for '{t}'"),
            )),
        }
    }

    fn aggregate_label(&self, d: Node, t: &str) -> Result<Option<String>, TypeFailure> {
        let compound =
            d.shape == COMPOUND || binding::migrate_rust_path_type_tag(t.as_bytes()) == STD_STRING;
        if d.array {
            let elem = self.render_type(t)?;
            return Ok(Some(if d.size == d.end_size {
                if !d.pointer {
                    return Err(syntax("unsized array by value").into());
                }
                slice_type(&elem)
            } else {
                let n = array_len(span(self.text, d.size, d.end_size)?)?;
                format!("[{elem}; {n}]")
            }));
        }
        if compound {
            self.render_type(t).map(Some)
        } else {
            Ok(None)
        }
    }

    fn rust_value(&self, t: &str) -> Result<SysValue, (RefusalReason, String)> {
        Ok(match t {
            "bool" => SysValue::Bool,
            n if let Some(e) = self.output.enumeration(n) => {
                if let Err(why) = &e.carrier {
                    return Err((why.reason, format!("enum `{n}`: {}", why.detail)));
                }
                SysValue::Enum(n.into())
            }
            n if self.output.structure(n).is_some() => {
                return Err((
                    RefusalReason::Aggregate,
                    format!("struct `{n}` by value is not modelled by .vsys"),
                ));
            }
            SIGNED_SIZE => {
                return Err((
                    RefusalReason::PlatformDependentWidth,
                    format!("`{t}` has no .vsys carrier"),
                ));
            }
            n if FLOAT_TYPES.contains(&n) => {
                return Err((
                    RefusalReason::Floating,
                    format!("`{n}` has no .vsys carrier"),
                ));
            }
            n => SysValue::Scalar(scalar(n).ok_or_else(|| {
                (
                    RefusalReason::UnsupportedType,
                    format!("unsupported Rust value type '{n}'"),
                )
            })?),
        })
    }

    fn rust_function(
        &self,
        key: &str,
        d: Node,
        args: &[Node],
        docs: Vec<&str>,
    ) -> Result<Result<LiftedFunction, Refusal>, MigrateError> {
        let item = format!("fn {key}");
        let refuse = |reason, detail| Ok(Err(Refusal::new(&item, reason, detail)));
        if d.shape == GENERIC {
            return refuse(
                RefusalReason::Generic,
                "type and const generics are not lifted".into(),
            );
        }
        if d.shape == UNSUPPORTED_SHAPE || args.iter().any(|a| a.shape == UNSUPPORTED_SHAPE) {
            return refuse(
                RefusalReason::UnsupportedItem,
                "unsupported function or parameter pattern".into(),
            );
        }
        if d.shape == BORROWING {
            return refuse(
                RefusalReason::BorrowingType,
                "return type stores a borrow".into(),
            );
        }
        if d.shape == CALLBACK {
            return refuse(
                RefusalReason::FunctionPointer,
                "return type: function pointers are unsupported".into(),
            );
        }
        if d.variadic {
            return refuse(RefusalReason::Variadic, "variadic function".into());
        }
        if d.pointer && !d.nonnull {
            return refuse(
                RefusalReason::RawPointerWithoutAnnotation,
                "returns a raw pointer".into(),
            );
        }
        if d.pointer {
            return refuse(
                RefusalReason::ReturnedBorrow,
                "returns a borrow; Vesper signatures are lifetime-free".into(),
            );
        }
        let owner = key.split_once("::").map(|(owner, _)| owner);
        let abi_error = if owner.is_some() {
            Some("methods are not C-ABI symbols".to_owned())
        } else if !d.c_abi {
            Some(
                "not `extern \"C\"`; a C-ABI shim is needed before a .vsys entry exists".to_owned(),
            )
        } else if !d.no_mangle {
            Some("missing #[no_mangle]; the symbol name is mangled".to_owned())
        } else {
            None
        };
        let mut seen = BTreeSet::new();
        let names = args
            .iter()
            .map(|&a| name(self.text, a))
            .collect::<Result<Vec<_>, _>>()?;
        let safe = crate::synth::safe_idents(names.iter().copied());
        let mut params = vec![];
        let mut sys = vec![];
        let mut notes = match crate::parse_annotations(docs, &item) {
            Ok(notes) => notes,
            Err(e) => return Ok(Err(e)),
        };
        let mut raw = Vec::new();
        let mut unsupported = None;
        let mut assumptions = Vec::new();
        let mut skip_length = false;
        for (index, ((&arg, &id), safe)) in args.iter().zip(&names).zip(safe).enumerate() {
            unique(&mut seen, id)?;
            if skip_length {
                skip_length = false;
                continue;
            }
            let safe = if arg.receiver { id.to_owned() } else { safe };
            let orig = if arg.receiver || ty(self.text, arg)? == "Self" {
                owner.ok_or_else(|| syntax("receiver outside impl"))?
            } else {
                ty(self.text, arg)?
            };
            let Some((arg, t)) = self.unalias(arg, orig) else {
                return refuse(
                    RefusalReason::UnsupportedType,
                    format!("ambiguous or recursive alias `{orig}`"),
                );
            };
            let lifetime = span(self.text, arg.lifetime, arg.end_lifetime)?;
            if arg.shape == LIFETIME_ARGUMENT {
                let base = t.split('<').next().unwrap_or(t).trim();
                if !lifetime.is_empty() && lifetime != INFERRED_LIFETIME {
                    return refuse(
                        RefusalReason::SelfReferentialLifetime,
                        format!(
                            "parameter `{id}`: `&'{lifetime}` borrows a referent that is itself parameterized by `'{lifetime}`"
                        ),
                    );
                }
                return refuse(
                    RefusalReason::BorrowingType,
                    format!("parameter `{id}`: `{base}` carries a lifetime, so it stores borrows"),
                );
            }
            if arg.shape == CALLBACK {
                return refuse(
                    RefusalReason::FunctionPointer,
                    format!("parameter `{id}`: function pointers are unsupported"),
                );
            }
            if arg.shape == BORROWING {
                return refuse(
                    RefusalReason::BorrowingType,
                    format!("parameter `{id}` stores a borrow"),
                );
            }
            if arg.shape == GENERIC {
                return refuse(
                    RefusalReason::Generic,
                    format!("parameter `{id}`: generic type"),
                );
            }
            if let Some(err) = self.rejected.get(t) {
                return refuse(
                    err.reason,
                    format!(
                        "parameter `{id}`: uses `{t}`, which was refused: {}",
                        err.detail
                    ),
                );
            }
            let mut label = t.to_string();
            let mut mode = Mode::Value;
            let mut footprint = None;
            let aggregate = match self.aggregate_label(arg, t) {
                Ok(label) => label,
                Err(TypeFailure::Refused(reason, detail)) => {
                    return refuse(reason, format!("parameter `{id}`: {detail}"));
                }
                Err(TypeFailure::Invalid(e)) => return Err(e),
            };
            let param = if arg.pointer
                && arg.nonnull
                && aggregate.is_none()
                && (matches!(t, "str" | "bool" | SIGNED_SIZE)
                    || FLOAT_TYPES.contains(&t)
                    || self.output.enumeration(t).is_some())
            {
                mode = if arg.shared { Mode::In } else { Mode::Inout };
                let (reason, why) = if t == "str" {
                    label = "Str".into();
                    (RefusalReason::NotCAbi, "Rust slices are fat pointers, not C ABI values; use an annotated pointer and length".into())
                } else if self.output.enumeration(t).is_some() {
                    (
                        RefusalReason::PointerParameter,
                        format!(
                            "borrowed `{t}` is not an integer or wire struct; point to its integer carrier"
                        ),
                    )
                } else {
                    (
                        RefusalReason::Aggregate,
                        "borrowed aggregates are not modelled by .vsys".into(),
                    )
                };
                unsupported.get_or_insert((reason, format!("`{id}`: {why}")));
                None
            } else if let Some(rendered) = aggregate {
                label = rendered;
                if arg.pointer {
                    if !arg.nonnull {
                        return refuse(
                            RefusalReason::OpaquePointer,
                            format!("unsupported aggregate pointee '{t}'"),
                        );
                    }
                    mode = if arg.shared { Mode::In } else { Mode::Inout };
                    if arg.array && arg.size == arg.end_size {
                        unsupported.get_or_insert((RefusalReason::NotCAbi, format!("`{id}`: Rust slices are fat pointers, not C ABI values; use an annotated pointer and length")));
                    } else {
                        unsupported.get_or_insert((
                            RefusalReason::Aggregate,
                            format!("`{id}`: borrowed aggregates are not modelled by .vsys"),
                        ));
                    }
                } else {
                    mode = Mode::Sink;
                    unsupported.get_or_insert((
                        RefusalReason::NotCAbi,
                        format!("`{id}`: `{label}` is not a C ABI value"),
                    ));
                }
                None
            } else if arg.pointer {
                if lifetime == STATIC_LIFETIME || !lifetime.is_empty() && d.bounded {
                    unsupported.get_or_insert((
                        RefusalReason::PointerParameter,
                        format!("borrow `{id}` may be retained"),
                    ));
                }
                if !arg.nonnull && !notes.contains_key(id) {
                    return refuse(
                        RefusalReason::RawPointerWithoutAnnotation,
                        format!(
                            "parameter `{id}` is a raw pointer; add `/// vesper-migrate: {id} in|inout [len <param>]`"
                        ),
                    );
                }
                let pointee = if let Some(s) = scalar(t) {
                    SysPointee::Scalar(s)
                } else if self.output.structure(t).is_some() {
                    SysPointee::Struct(t.into())
                } else {
                    return refuse(
                        RefusalReason::UnsupportedType,
                        format!("unknown Rust pointee '{t}'"),
                    );
                };
                mode = if arg.shared { Mode::In } else { Mode::Inout };
                if !arg.nonnull {
                    let note = notes.remove(id).expect("checked raw pointer annotation");
                    if arg.shared && note.access.writes() {
                        return refuse(
                            RefusalReason::BadAnnotation,
                            format!("`{id}` is `*const` but annotated {}", note.access.keyword()),
                        );
                    }
                    let nullable = note.nullable;
                    mode = if note.access.writes() {
                        Mode::Inout
                    } else {
                        Mode::In
                    };
                    let param = if let Some(len) = note.len {
                        let next = index + 1;
                        if names.get(next) != Some(&len.as_str())
                            || args[next].pointer
                            || args[next].array
                            || ty(self.text, args[next])? != Scalar::Usize.name()
                        {
                            return refuse(
                                RefusalReason::BadAnnotation,
                                format!(
                                    "`len {len}` must name the `usize` parameter that immediately follows `{id}`"
                                ),
                            );
                        }
                        skip_length = true;
                        assumptions.push(format!(
                            "`{id}` + `{len}` form a nocapture {}slice (from annotation)",
                            if nullable { "nullable " } else { "" }
                        ));
                        label = slice_type(t);
                        let access = if note.access.writes() {
                            Access::Inout
                        } else {
                            Access::In
                        };
                        SysParam::slice(pointee, access, nullable)
                    } else {
                        assumptions.push(format!(
                            "`{id}` is a {} nocapture {} element (from annotation)",
                            if nullable { "nullable" } else { "non-null" },
                            note.access.keyword()
                        ));
                        SysParam::Pointer {
                            pointee,
                            access: note.access,
                            nullable,
                        }
                    };
                    if nullable {
                        label = format!("Option[{label}]");
                    }
                    raw.push((safe.clone(), param.clone()));
                    Some(param)
                } else {
                    if self.output.structure(t).is_some() {
                        (mode, footprint) = self.accesses(d, id, arg.shared)?;
                    }
                    Some(SysParam::Pointer {
                        pointee,
                        access: if arg.shared {
                            PointerAccess::In
                        } else {
                            PointerAccess::Inout
                        },
                        nullable: false,
                    })
                }
            } else if self.output.structure(t).is_some() {
                mode = Mode::Sink;
                unsupported.get_or_insert((
                    RefusalReason::Aggregate,
                    format!("`{id}`: struct `{t}` by value is not modelled by .vsys"),
                ));
                None
            } else if t == SIGNED_SIZE || FLOAT_TYPES.contains(&t) {
                let reason = if t == SIGNED_SIZE {
                    RefusalReason::PlatformDependentWidth
                } else {
                    RefusalReason::Floating
                };
                unsupported.get_or_insert((reason, format!("unsupported ABI type `{t}`")));
                None
            } else {
                match self.rust_value(t) {
                    Ok(v) => Some(SysParam::Value(v)),
                    Err((reason, detail)) if self.output.enumeration(t).is_some() => {
                        mode = Mode::Sink;
                        unsupported.get_or_insert((reason, format!("`{id}`: {detail}")));
                        None
                    }
                    Err((reason, detail)) => return refuse(reason, detail),
                }
            };
            if let Some(p) = param {
                sys.push((safe.clone(), p));
            }
            params.push(LiftedParam {
                name: safe,
                mode,
                footprint,
                ty: label,
            });
        }
        if let Some(id) = notes.keys().next() {
            return refuse(
                RefusalReason::BadAnnotation,
                format!("annotation for `{id}` does not name a raw pointer parameter"),
            );
        }
        let result_ty = match ty(self.text, d)? {
            "Self" => owner.ok_or_else(|| syntax("Self outside impl"))?,
            other => other,
        };
        let Some((result_node, t)) = self.unalias(d, result_ty) else {
            return refuse(
                RefusalReason::UnsupportedType,
                "ambiguous return type".into(),
            );
        };
        if result_node.pointer {
            return refuse(
                RefusalReason::ReturnedBorrow,
                "returns a borrowed alias".into(),
            );
        }
        if let Some(err) = self.rejected.get(t) {
            return refuse(
                err.reason,
                format!("return type: uses `{t}`, which was refused: {}", err.detail),
            );
        }
        let aggregate = match self.aggregate_label(result_node, t) {
            Ok(label) => label,
            Err(TypeFailure::Refused(reason, detail)) => {
                return refuse(reason, format!("return type: {detail}"));
            }
            Err(TypeFailure::Invalid(e)) => return Err(e),
        };
        let result = if t.is_empty() && d.ty == d.end_ty {
            SysValue::Unit
        } else if let Some(label) = &aggregate {
            if label != "Unit" {
                unsupported.get_or_insert((
                    RefusalReason::NotCAbi,
                    format!("return: `{label}` is not a C ABI value"),
                ));
            }
            SysValue::Unit
        } else {
            match self.rust_value(t) {
                Ok(v) => v,
                Err((RefusalReason::UnsupportedType, detail))
                    if self.output.enumeration(t).is_none() =>
                {
                    return refuse(RefusalReason::UnsupportedType, detail);
                }
                Err((reason, detail)) => {
                    unsupported.get_or_insert((reason, format!("return: {detail}")));
                    SysValue::Unit
                }
            }
        };
        let sys = match (abi_error, unsupported, crate::synth::aliasing_pair(&raw)) {
            (Some(e), _, _) => Err(Refusal::new(
                format!("{item}: vsys"),
                RefusalReason::NotCAbi,
                e,
            )),
            (None, Some((reason, e)), _) => Err(Refusal::new(format!("{item}: vsys"), reason, e)),
            (None, None, Some(e)) => Err(Refusal::new(
                format!("{item}: vsys"),
                RefusalReason::AliasingPointers,
                e,
            )),
            (None, None, None) => Ok(SysSignature {
                params: sys,
                result,
            }),
        };
        Ok(Ok(LiftedFunction {
            name: key.into(),
            params,
            result: if t.is_empty() {
                "Unit".into()
            } else {
                aggregate.unwrap_or_else(|| t.into())
            },
            sys,
            assumptions,
        }))
    }
}

fn array_len(text: &str) -> Result<u64, MigrateError> {
    u64::try_from(integer(text)?).map_err(|_| syntax("invalid array size"))
}

fn slice_type(t: &str) -> String {
    if t == Scalar::U8.name() {
        "ByteSlice".into()
    } else {
        format!("Slice[{t}]")
    }
}

/// Resolve public out-of-line modules using only the two standard Rust
/// paths. Parse files separately before lifting the combined declarations
/// so an unterminated body cannot swallow a sibling file.
pub fn analyze_crate_dir(dir: &Path, limits: Limits) -> Result<Migration, MigrateError> {
    let io = |e: std::io::Error| MigrateError::new(ErrorKind::Io, None, e.to_string());
    let budget = || MigrateError::new(ErrorKind::Limit, None, "Rust crate budget exceeded");
    let bounded = |p: &Path| {
        use std::io::Read;
        let mut s = String::new();
        let meta = std::fs::metadata(p).map_err(io)?;
        if !meta.is_file() {
            return Err(syntax("expected a regular file"));
        }
        if meta.len() > limits.source_bytes as u64 {
            return Err(budget());
        }
        let f = std::fs::File::open(p).map_err(io)?;
        f.take((limits.source_bytes as u64).saturating_add(1))
            .read_to_string(&mut s)
            .map_err(io)?;
        if s.len() > limits.source_bytes {
            return Err(budget());
        }
        Ok(s)
    };
    let manifest = bounded(&dir.join("Cargo.toml"))?;
    let mut package = vec![0; manifest.len()];
    let n = binding::migrate_package_name(manifest.as_bytes(), &mut package) as usize;
    if n == 0 {
        return Err(syntax("missing Cargo package name"));
    }
    let crate_name =
        std::str::from_utf8(&package[..n]).map_err(|_| syntax("invalid crate name"))?;
    let root = dir.join("src").canonicalize().map_err(io)?;
    let mut queue = vec![(root.join("lib.rs"), root.clone())];
    let mut seen = BTreeSet::new();
    let mut text = String::new();
    let mut total = 0usize;
    while let Some((path, base)) = queue.pop() {
        let path = path.canonicalize().map_err(io)?;
        if !path.starts_with(&root) || !seen.insert(path.clone()) {
            return Err(syntax("invalid or repeated module path"));
        }
        if seen.len() > limits.files {
            return Err(budget());
        }
        let source = bounded(&path)?;
        total = total.checked_add(source.len()).ok_or_else(budget)?;
        if total > limits.total_bytes {
            return Err(budget());
        }
        crate::check_nesting(&source, limits.nesting)?;
        let tree = binding::migrate_declarations(
            source.as_bytes(),
            true,
            limits.items as u64,
            limits.parameters as u64,
        );
        if tree.as_ref().error() == LIMIT {
            return Err(budget());
        }
        if tree.as_ref().error() != 0 {
            return Err(syntax(format!(
                "invalid or unsupported declaration in {}",
                path.display()
            )));
        }
        // Public modules inside private or conditional scopes are not
        // visible. An inline module adds a component to the lookup path.
        let mut scopes = vec![Some(base)];
        for d in tree.as_ref().nodes().iter() {
            if d.kind == SCOPE_END {
                scopes.pop();
                continue;
            }
            let parent = scopes
                .last()
                .and_then(Option::as_ref)
                .filter(|_| !d.private_symbol && !d.conditional);
            if d.kind == IMPL || d.kind == INLINE_MODULE {
                let id = name(&source, d)?;
                scopes.push(
                    parent
                        .filter(|_| d.kind == INLINE_MODULE)
                        .map(|path| path.join(id)),
                );
                continue;
            }
            if d.kind != MODULE {
                continue;
            }
            let Some(base) = parent else {
                continue;
            };
            let id = name(&source, d)?;
            let flat = base.join(format!("{id}.rs"));
            let nested = base.join(id).join("mod.rs");
            if flat.is_file() && nested.is_file() {
                return Err(syntax("ambiguous module path"));
            }
            queue.push((if flat.is_file() { flat } else { nested }, base.join(id)));
        }
        text.push_str(&source);
        text.push('\n');
    }
    let mut m = read(
        &text,
        Origin::RustCrate {
            name: crate_name.into(),
        },
        limits,
    )?;
    m.refusals.retain(|r| r.detail != SINGLE_MODULE_NOTE);
    Ok(m)
}
