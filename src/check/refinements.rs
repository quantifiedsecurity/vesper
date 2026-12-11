use super::Checker;
use crate::ast::{
    Diagnostic, ENSURES_TYPE, PATTERN_REFINEMENT_TYPE, STRONG_UPDATE_TYPE, SUBSET_REFINEMENT_TYPE,
    Span, TraitBoundSyntax, Type, WHERE_PREDICATE,
};

const UNAVAILABLE: &str = "E1599";

pub(super) fn check_where_predicate(bound: &TraitBoundSyntax) -> Option<Diagnostic> {
    (bound.trait_ref.name == WHERE_PREDICATE).then(|| {
        Diagnostic::new(
            UNAVAILABLE,
            "where predicates are not supported yet",
            bound.span.clone(),
        )
    })
}

impl Checker<'_> {
    pub(super) fn check_refinements(&mut self, ty: &Type, span: &Span) -> bool {
        let message = match ty.name() {
            STRONG_UPDATE_TYPE => "strong-update signatures are not supported yet",
            ENSURES_TYPE => "ensures clauses are not supported yet",
            SUBSET_REFINEMENT_TYPE | PATTERN_REFINEMENT_TYPE => {
                "refinement types are not supported yet"
            }
            _ => return false,
        };
        self.error(UNAVAILABLE, message, span.clone());
        true
    }
}
