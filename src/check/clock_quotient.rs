use super::Checker;
use crate::ast::{
    CLOCK_BOUND_TYPE, Diagnostic, Item, LATER_TYPE, Module, QUOTIENT_TYPE, Span, TraitBoundSyntax,
    Type,
};

const UNAVAILABLE: &str = "E1598";

pub(super) fn check_clock_bound(bound: &TraitBoundSyntax) -> Option<Diagnostic> {
    (bound.trait_ref.name == CLOCK_BOUND_TYPE).then(|| {
        Diagnostic::new(
            UNAVAILABLE,
            "clock binders are not supported yet",
            bound.span.clone(),
        )
    })
}

pub(super) fn check_quotient(module: &Module) -> Option<Diagnostic> {
    module
        .items
        .iter()
        .any(|item| matches!(item, Item::Impl { ty, .. } if ty.name() == QUOTIENT_TYPE))
        .then(|| {
            Diagnostic::new(
                UNAVAILABLE,
                "quotient declarations are not supported yet",
                0..0,
            )
        })
}

impl Checker<'_> {
    pub(super) fn check_clock_quotient(&mut self, ty: &Type, span: &Span) -> bool {
        if ty.name() != LATER_TYPE {
            return false;
        }
        self.error(
            UNAVAILABLE,
            "clock-indexed types are not supported yet",
            span.clone(),
        );
        true
    }
}
