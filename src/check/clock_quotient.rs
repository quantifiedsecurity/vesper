//! Elaborate opaque types into nominal, single-field records. Their fields
//! have unspellable names. In particular a clock has no runtime field.
use super::{Checker, try_option};
use crate::ast::*;

pub(super) const CODE: &str = "E1598";
pub(super) const REPRESENTATION: &str = "$repr";
pub(super) const PRIVATE_ACCESS: &str = "private quotient representation";
pub(super) const PRIVATE_CONSTRUCTOR: &str =
    "only a checked quotient operation can construct a representative";
const REPR_FIELD: &str = "repr";
pub(super) const DELAYED: &str = "$delayed";
const RESPECTS: &str = "@respects";
const BAD_RELATION: &str = "quotient needs a pure equivalence relation on its representation";
const BAD_OPERATION: &str = "quotient operation needs a verified congruence certificate";

pub(super) fn present(module: &Module) -> bool {
    module
        .trait_bounds
        .iter()
        .any(|b| b.trait_ref.name == CLOCK_BOUND_TYPE)
        || module
            .items
            .iter()
            .any(|item| matches!(item, Item::Impl { ty, .. } if ty.name() == QUOTIENT_TYPE))
}

fn record(name: &str, generics: Vec<Generic>, mode: Mode, field: &str, ty: Type) -> Item {
    Item::Adt(Adt {
        name: name.into(),
        generics,
        mode,
        is_enum: false,
        variants: vec![Variant {
            name: name.into(),
            fields: vec![Field {
                name: field.into(),
                ty,
                modality: None,
                temperature: None,
            }],
            named: true,
        }],
        tile_width: None,
        wire: false,
        span: 0..0,
    })
}

fn tail(expr: &Expr) -> &Expr {
    match &expr.kind {
        ExprKind::Block {
            statements,
            tail: Some(t),
        } if statements.is_empty() => tail(t),
        _ => expr,
    }
}

// Each accepted relation is equality after a total, deterministic
// projection. Matching both projections is the equivalence proof.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Relation {
    Equality,
    Universal,
    Mask(u64),
    Remainder(u64),
}

fn natural(e: &Expr) -> Option<u64> {
    match e.kind {
        ExprKind::Literal(Literal::Int(v)) => u64::try_from(v).ok(),
        _ => None,
    }
}

fn projection(e: &Expr) -> Option<(&str, Relation)> {
    let (arg, relation) = match &e.kind {
        ExprKind::Name(_) => (e, Relation::Equality),
        ExprKind::Binary(op, a, b) if op == "&" => (&**a, Relation::Mask(natural(b)?)),
        ExprKind::Binary(op, a, b) if op == "%" && natural(b)? != 0 => {
            (&**a, Relation::Remainder(natural(b)?))
        }
        _ => return None,
    };
    let ExprKind::Name(name) = &arg.kind else {
        return None;
    };
    Some((name, relation))
}

fn equivalence(module: &Module, name: &str, repr: &Type) -> Option<Relation> {
    let f = module.items.iter().find_map(|item| match item {
        Item::Function(f) if f.name == name => Some(f),
        _ => None,
    })?;
    let [left, right] = f.params.as_slice() else {
        return None;
    };
    if left.pass != Pass::In
        || right.pass != Pass::In
        || left.ty != *repr
        || right.ty != *repr
        || f.result != Type::named("bool")
        || f.effects != Effects::default()
        || !f.generics.is_empty()
        || left.name == right.name
    {
        return None;
    }
    match &tail(f.body.as_ref()?).kind {
        ExprKind::Literal(Literal::Bool(true)) => Some(Relation::Universal),
        ExprKind::Binary(op, a, b) if op == "==" => {
            let (x, projection_x) = projection(a)?;
            let (y, projection_y) = projection(b)?;
            if projection_x != projection_y
                || !((x == left.name && y == right.name) || (x == right.name && y == left.name))
            {
                return None;
            }
            match projection_x {
                Relation::Equality if super::integer(repr) || repr.name() == "bool" => {
                    Some(projection_x)
                }
                Relation::Mask(n) | Relation::Remainder(n) => {
                    let int = vesper_core::numeric::IntegerKind::from_name(repr.name())?;
                    (!int.signed()
                        && int.bits() <= u64::BITS
                        && n <= u64::MAX >> (u64::BITS - int.bits()))
                    .then_some(projection_x)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn representative(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Field(base, field) if field == REPR_FIELD
        && matches!(&base.kind, ExprKind::Name(n) if n == "self"))
}

impl Relation {
    // Observers must be equal. A replacement representative need only
    // remain related. Low-bit equality is a congruence for wrapping
    // arithmetic, while a sparse mask only commutes with bitwise operators.
    fn respects(self, f: &Function, e: &Expr, replacement: bool) -> bool {
        if self == Self::Equality {
            return true;
        }
        let stable = |e: &Expr| self.respects(f, e, false);
        if representative(e) {
            return replacement;
        }
        match &e.kind {
            ExprKind::Literal(_) => true,
            ExprKind::Name(name) => {
                name != "self"
                    && f.params.iter().any(|p| {
                        p.name == *name && (super::integer(&p.ty) || p.ty.name() == "bool")
                    })
            }
            ExprKind::Tuple(xs) => xs.iter().all(stable),
            ExprKind::Struct { fields, .. } => fields.iter().all(|(_, field)| stable(field)),
            ExprKind::Block { statements, tail } => {
                statements
                    .iter()
                    .all(|s| matches!(s, Statement::Expr(expr) if stable(expr)))
                    && tail.as_deref().is_none_or(stable)
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => stable(condition) && stable(then) && otherwise.as_deref().is_none_or(stable),
            ExprKind::Unary(_, value) => stable(value),
            ExprKind::Assign(op, lhs, rhs) => {
                op == "="
                    && representative(lhs)
                    && f.params
                        .iter()
                        .any(|p| p.name == "self" && p.pass == Pass::Inout)
                    && self.respects(f, rhs, true)
            }
            ExprKind::Binary(op, a, b) => {
                if representative(a)
                    && let Some(n) = natural(b)
                {
                    match self {
                        Self::Mask(mask) if op == "&" && (n & mask) == n => return true,
                        Self::Remainder(divisor) if op == "%" && divisor == n => return true,
                        _ => {}
                    }
                }
                let congruent = replacement
                    && match self {
                        Self::Universal => true,
                        Self::Mask(mask) => {
                            matches!(op.as_str(), "&" | "|" | "^")
                                || (mask & mask.wrapping_add(1) == 0
                                    && matches!(op.as_str(), "+%" | "-%" | "*%"))
                        }
                        Self::Remainder(n) => {
                            n.is_power_of_two() && matches!(op.as_str(), "+%" | "-%" | "*%")
                        }
                        Self::Equality => true,
                    };
                // Even with the universal relation, partial operators may
                // reveal their input by failing on only one representative.
                let congruent =
                    congruent && matches!(op.as_str(), "&" | "|" | "^" | "+%" | "-%" | "*%");
                self.respects(f, a, congruent) && self.respects(f, b, congruent)
            }
            _ => false,
        }
    }
}

fn expose_representation(e: &mut Expr, quotient: &str) {
    if let ExprKind::Struct { name, fields } = &mut e.kind
        && name == quotient
    {
        for (field, _) in fields {
            if field == REPR_FIELD {
                *field = REPRESENTATION.into();
            }
        }
    }
    if let ExprKind::Field(base, field) = &mut e.kind
        && field == REPR_FIELD
        && matches!(&base.kind, ExprKind::Name(n) if n == "self")
    {
        *field = REPRESENTATION.into();
    }
    for child in try_option::children(e) {
        expose_representation(child, quotient);
    }
}

pub(super) fn elaborate(module: &mut Module) -> Result<(), Diagnostic> {
    let mut records = vec![];
    if module
        .trait_bounds
        .iter()
        .any(|b| b.trait_ref.name == CLOCK_BOUND_TYPE)
    {
        super::clock_ops::elaborate(module)?;
        module
            .trait_bounds
            .retain(|b| b.trait_ref.name != CLOCK_BOUND_TYPE);
        records.push(record(
            LATER_TYPE,
            vec![
                Generic {
                    name: "K".into(),
                    bound: Mode::Linear,
                    row: false,
                },
                Generic {
                    name: "T".into(),
                    bound: Mode::Affine,
                    row: false,
                },
            ],
            Mode::Copy,
            DELAYED,
            Type::named("T"),
        ));
    }
    let mut world = super::World::default();
    for item in &module.items {
        if let Item::Adt(a) = item {
            world.adts.insert(a.name.clone(), a.clone());
        }
    }
    let mut replacements = vec![];
    for (index, item) in module.items.iter().enumerate() {
        let Item::Impl {
            ty: Type::Named(marker, data),
            generics,
            methods,
        } = item
        else {
            continue;
        };
        if marker != QUOTIENT_TYPE {
            continue;
        }
        let [
            name,
            repr,
            relation,
            Type::IntLiteral(bits),
            attributes @ ..,
        ] = data.as_slice()
        else {
            return Err(Diagnostic::new(
                CODE,
                "malformed quotient declaration",
                0..0,
            ));
        };
        let mode = match *bits {
            MODE_COPY => Mode::Copy,
            0 | MODE_AFFINE => Mode::Affine,
            MODE_LINEAR => Mode::Linear,
            _ => return Err(Diagnostic::new(CODE, "invalid quotient usage mode", 0..0)),
        };
        let relation = equivalence(module, relation.name(), repr)
            .ok_or_else(|| Diagnostic::new(CODE, BAD_RELATION, 0..0))?;
        let bounds = generics.iter().map(|g| (g.name.clone(), g.bound)).collect();
        if world.mode(repr, &bounds) > mode {
            return Err(Diagnostic::new(CODE, "invalid quotient usage mode", 0..0));
        }
        let attrs = match attributes {
            [Type::Tuple(rows)] => rows.as_slice(),
            _ => &[],
        };
        let mut methods = methods.clone();
        for (i, method) in methods.iter_mut().enumerate() {
            let marked = matches!(attrs.get(i), Some(Type::Tuple(a))
                if a.iter().filter(|t| t.name() == RESPECTS).count() == 1);
            if !marked
                || !method
                    .body
                    .as_ref()
                    .is_some_and(|body| relation.respects(method, body, false))
            {
                return Err(Diagnostic::new(CODE, BAD_OPERATION, method.span.clone()));
            }
            if let Some(body) = &mut method.body {
                expose_representation(body, name.name());
            }
        }
        records.push(record(
            name.name(),
            generics.clone(),
            mode,
            REPRESENTATION,
            repr.clone(),
        ));
        let args = generics.iter().map(|g| Type::named(&g.name)).collect();
        replacements.push((
            index,
            Item::Impl {
                ty: Type::Named(name.name().into(), args),
                generics: generics.clone(),
                methods,
            },
        ));
    }
    for (index, item) in replacements {
        module.items[index] = item;
    }
    module.items.extend(records);
    Ok(())
}

impl Checker<'_> {
    pub(super) fn private_representation(&self, ty: &Type, path: &[String]) -> bool {
        let Some((field, base)) = path.split_last() else {
            return false;
        };
        field == REPR_FIELD
            && self.world.field(ty, base).is_some_and(|owner| {
                self.world
                    .field(&owner, &[REPRESENTATION.to_owned()])
                    .is_some()
            })
    }

    pub(super) fn check_clock_quotient(
        &mut self,
        ty: &Type,
        generics: &[Generic],
        span: &Span,
    ) -> bool {
        let Type::Named(name, args) = ty else {
            return false;
        };
        if name != LATER_TYPE {
            return false;
        }
        let [clock, payload] = args.as_slice() else {
            self.error(CODE, "Later expects a clock and a payload", span.clone());
            return true;
        };
        // Lowercase non-row binders in this grammar are clocks. Index
        // binders and predicate parameters have separate pre-checks.
        if !matches!(clock, Type::Named(_, args) if args.is_empty())
            || !generics
                .iter()
                .any(|g| !g.row && g.name == clock.name() && g.name.starts_with(char::is_lowercase))
        {
            self.error(
                CODE,
                "Later requires a clock bound in this scope",
                span.clone(),
            );
            return true;
        }
        self.valid_type(payload, generics, span.clone());
        if self.world.mode(payload, &self.bounds) == Mode::Linear {
            self.error(CODE, "Later cannot delay a linear payload", span.clone());
        }
        true
    }
}
