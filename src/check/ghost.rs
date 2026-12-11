use super::Checker;
use crate::ast::{Diagnostic, GHOST_DECL, GHOST_INDEX_BOUND, Span, TraitBoundSyntax, Type};

const UNAVAILABLE: &str = "E1597";
const MESSAGE: &str = "ghost constructs are not supported yet";

pub(super) fn check_ghost_bound(bound: &TraitBoundSyntax) -> Option<Diagnostic> {
    matches!(
        bound.trait_ref.name.as_str(),
        GHOST_DECL | GHOST_INDEX_BOUND
    )
    .then(|| Diagnostic::new(UNAVAILABLE, MESSAGE, bound.span.clone()))
}

impl Checker<'_> {
    pub(super) fn check_ghost(&mut self, span: Span) -> Type {
        self.error(UNAVAILABLE, MESSAGE, span);
        Type::Infer
    }
}
