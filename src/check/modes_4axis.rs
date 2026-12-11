use super::Checker;
use crate::ast::{Diagnostic, MODE_SPEC_TYPE, Span, TraitBoundSyntax, Type};

const UNAVAILABLE: &str = "E1596";
const MESSAGE: &str = "four-axis modes are not supported yet";

pub(super) fn check_mode_bound(bound: &TraitBoundSyntax) -> Option<Diagnostic> {
    (bound.trait_ref.name == MODE_SPEC_TYPE)
        .then(|| Diagnostic::new(UNAVAILABLE, MESSAGE, bound.span.clone()))
}

impl Checker<'_> {
    pub(super) fn check_modes_4axis(&mut self, ty: &Type, span: &Span) -> bool {
        if ty.name() != MODE_SPEC_TYPE {
            return false;
        }
        self.reject_four_axis_modes(span.clone());
        true
    }

    pub(super) fn reject_four_axis_modes(&mut self, span: Span) {
        self.error(UNAVAILABLE, MESSAGE, span);
    }
}
