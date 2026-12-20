//! Traverse source ranges without serializing the AST.
use super::*;

/// Visits each stored source range, including nested bindings and secondary
/// diagnostic labels.
pub trait VisitSpans {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span));
}

impl VisitSpans for Span {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        visit(self);
    }
}

impl<T: VisitSpans> VisitSpans for Vec<T> {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        self.iter_mut().for_each(|value| value.visit_spans(visit));
    }
}

impl<T: VisitSpans> VisitSpans for Option<T> {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        if let Some(value) = self {
            value.visit_spans(visit);
        }
    }
}

impl<T: VisitSpans> VisitSpans for Box<T> {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        (**self).visit_spans(visit);
    }
}

macro_rules! visit_fields {
    ($ty:ty, $($field:ident),+ $(,)?) => {
        impl VisitSpans for $ty {
            fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
                $(self.$field.visit_spans(visit);)+
            }
        }
    };
}

visit_fields!(Diagnostic, span, related);
visit_fields!(DiagnosticLabel, span);
visit_fields!(Field, ty);
visit_fields!(Variant, fields);
visit_fields!(Adt, span, variants);
visit_fields!(Param, span, ty);
visit_fields!(Function, span, params, result, effects, body);
visit_fields!(Effects, instances);
visit_fields!(Effect, args);
visit_fields!(EffectDecl, span, ops);
visit_fields!(TraitDecl, span, assoc, methods);
visit_fields!(AssocTypeDecl, span);
visit_fields!(AssocTypeBinding, span, ty);
visit_fields!(TraitRef, span, args);
visit_fields!(WhereClause, span, ty, trait_ref);
visit_fields!(
    Conformance,
    span,
    trait_ref,
    self_ty,
    where_clauses,
    assoc,
    methods
);
visit_fields!(TypeAlias, span, ty);
visit_fields!(UseDecl, span, names);
visit_fields!(UseName, span);
visit_fields!(ModelUse, span, scope);
visit_fields!(TraitBoundSyntax, span, trait_ref);
visit_fields!(
    Module,
    items,
    type_aliases,
    sugar_origins,
    model_uses,
    trait_bounds,
    uses
);
visit_fields!(Arg, expr);
visit_fields!(Clause, pats, body);

impl VisitSpans for SugarEffectRegion {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        visit(&mut self.expanded);
        self.holes.visit_spans(visit);
        for (place, _) in &mut self.places {
            visit(place);
        }
        visit(&mut self.call);
        visit(&mut self.rule);
    }
}

visit_fields!(ConstantDecl, span, ty, value);

impl VisitSpans for Item {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        match self {
            Self::Adt(adt) => adt.visit_spans(visit),
            Self::Function(function) => function.visit_spans(visit),
            Self::Constant(constant) => constant.visit_spans(visit),
            Self::Effect(effect) => effect.visit_spans(visit),
            Self::Impl { ty, methods, .. } => {
                ty.visit_spans(visit);
                methods.visit_spans(visit);
            }
            Self::Trait(trait_) => trait_.visit_spans(visit),
            Self::Conformance(conformance) => conformance.visit_spans(visit),
        }
    }
}

impl VisitSpans for Type {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        match self {
            Self::Named(_, arguments) | Self::Tuple(arguments) => arguments.visit_spans(visit),
            Self::Function {
                params,
                result,
                effects,
                ..
            } => {
                for (_, parameter) in params {
                    parameter.visit_spans(visit);
                }
                result.visit_spans(visit);
                effects.visit_spans(visit);
            }
            Self::Row(effects) => effects.visit_spans(visit),
            Self::PartITerm(term) => match term.as_mut() {
                PartITerm::Expr(expr) => expr.visit_spans(visit),
                PartITerm::Pattern(pattern) => pattern.visit_spans(visit),
            },
            Self::IntLiteral(_) | Self::Infer => {}
        }
    }
}

impl VisitSpans for Pattern {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        visit(&mut self.span);
        match &mut self.kind {
            PatternKind::Tuple(patterns) => patterns.visit_spans(visit),
            PatternKind::Range { first, last, .. } => {
                first.visit_spans(visit);
                last.visit_spans(visit);
            }
            PatternKind::Constructor { fields, .. } => {
                for (_, pattern) in fields {
                    pattern.visit_spans(visit);
                }
            }
            PatternKind::Wild | PatternKind::Bind(_) | PatternKind::Literal(_) => {}
        }
    }
}

impl VisitSpans for Statement {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        match self {
            Self::Let { pat, ty, value, .. } => {
                pat.visit_spans(visit);
                ty.visit_spans(visit);
                value.visit_spans(visit);
            }
            Self::Expr(expr) => expr.visit_spans(visit),
        }
    }
}

impl VisitSpans for Expr {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        visit(&mut self.span);
        match &mut self.kind {
            ExprKind::Literal(_) | ExprKind::Name(_) | ExprKind::Continue => {}
            ExprKind::Tuple(items) => items.visit_spans(visit),
            ExprKind::Struct { fields, .. } => {
                for (_, field) in fields {
                    field.visit_spans(visit);
                }
            }
            ExprKind::Block { statements, tail } => {
                statements.visit_spans(visit);
                tail.visit_spans(visit);
            }
            ExprKind::Call {
                callee,
                types,
                args,
            } => {
                callee.visit_spans(visit);
                types.visit_spans(visit);
                args.visit_spans(visit);
            }
            ExprKind::Field(child, _)
            | ExprKind::Try(child)
            | ExprKind::Unary(_, child)
            | ExprKind::Loop(child) => child.visit_spans(visit),
            ExprKind::Index(left, right)
            | ExprKind::Binary(_, left, right)
            | ExprKind::Assign(_, left, right)
            | ExprKind::Range {
                start: left,
                end: right,
                ..
            } => {
                left.visit_spans(visit);
                right.visit_spans(visit);
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                condition.visit_spans(visit);
                then.visit_spans(visit);
                otherwise.visit_spans(visit);
            }
            ExprKind::Match { value, arms } => {
                value.visit_spans(visit);
                for (pattern, body) in arms {
                    pattern.visit_spans(visit);
                    body.visit_spans(visit);
                }
            }
            ExprKind::Closure {
                params,
                result,
                effects,
                body,
                ..
            } => {
                params.visit_spans(visit);
                result.visit_spans(visit);
                effects.visit_spans(visit);
                body.visit_spans(visit);
            }
            ExprKind::Handle {
                effect,
                state,
                body,
                ret,
                ops,
                ..
            } => {
                effect.visit_spans(visit);
                if let Some((pattern, state)) = state {
                    pattern.visit_spans(visit);
                    state.visit_spans(visit);
                }
                body.visit_spans(visit);
                ret.visit_spans(visit);
                ops.visit_spans(visit);
            }
            ExprKind::For { pat, iter, body } => {
                pat.visit_spans(visit);
                iter.visit_spans(visit);
                body.visit_spans(visit);
            }
            ExprKind::Break(value) | ExprKind::Return(value) => value.visit_spans(visit),
        }
    }
}
