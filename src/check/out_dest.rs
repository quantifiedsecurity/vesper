use super::Checker;
use crate::ast::{PARAM_INDEX_SELECTOR, Param, Pass, Span, Type};

pub(super) fn out_parameter(parameter: &Param) -> bool {
    parameter.pass == Pass::Out
        || parameter.projection_passes.contains(&Pass::Out)
        || parameter.ty.name() == PARAM_INDEX_SELECTOR
}

impl Checker<'_> {
    pub(super) fn check_out_dest(&mut self, span: Span) -> Type {
        self.error("E1595", "out destinations are not supported yet", span);
        Type::Infer
    }
}
