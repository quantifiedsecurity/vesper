//! Lower typed process pipelines and implicit borrowed views.
use super::World;
use crate::ast::{Arg, Expr, ExprKind, Function, Item, Module, OS_STR_VIEW_TYPE, Pass, Type};
#[cfg(not(target_arch = "wasm32"))]
use crate::packages::script::PROCESS_PACKAGE;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

pub(super) const PIPE_OPERATOR: &str = "|";
/// The browser build has no package loader, so it has no process builders.
const PIPE_BUILDERS: [&str; 2] = ["pipe_commands", "pipe_command"];

#[cfg(not(target_arch = "wasm32"))]
static BUILDERS: LazyLock<[String; PIPE_BUILDERS.len()]> = LazyLock::new(|| {
    PIPE_BUILDERS.map(|name| crate::packages::mangled(PROCESS_PACKAGE, &[], name))
});
#[cfg(target_arch = "wasm32")]
static BUILDERS: LazyLock<[String; 0]> = LazyLock::new(|| []);

pub(super) fn pipe_function<'a>(world: &'a World, left: &Type) -> Option<&'a Function> {
    BUILDERS.iter().find_map(|name| {
        let f = world.functions.get(name)?;
        let [first, second] = f.params.as_slice() else {
            return None;
        };
        (f.generics.is_empty()
            && first.pass == Pass::Sink
            && second.pass == Pass::Sink
            && &first.ty == left)
            .then_some(f)
    })
}

/// Recheck the lowered calls normally so effects, temporary lifetimes and
/// ownership transfers follow the same rules as an explicit pipe builder.
pub(super) fn lower_pipes(
    module: &Module,
    sites: &BTreeMap<(usize, usize), String>,
) -> Option<Module> {
    if sites.is_empty() {
        return None;
    }
    let mut module = module.clone();
    let mut changed = false;
    visit(&mut module, &mut |expr| {
        let ExprKind::Binary(op, _, _) = &expr.kind else {
            return;
        };
        if op != PIPE_OPERATOR {
            return;
        }
        let Some(builder) = sites.get(&(expr.span.start, expr.span.end)) else {
            return;
        };
        let ExprKind::Binary(_, left, right) =
            std::mem::replace(&mut expr.kind, ExprKind::Tuple(Vec::new()))
        else {
            unreachable!("matched a binary operator")
        };
        expr.kind = ExprKind::Call {
            callee: Box::new(Expr {
                kind: ExprKind::Name(builder.clone()),
                span: expr.span.start..expr.span.start,
            }),
            types: vec![],
            args: [left, right]
                .into_iter()
                .map(|operand| Arg {
                    pass: Pass::Sink,
                    explicit: true,
                    projections: Vec::new(),
                    expr: *operand,
                })
                .collect(),
        };
        changed = true;
    });
    changed.then_some(module)
}

type Sites = BTreeSet<(usize, usize)>;

/// The view exists only on a shared parameter. Give it the existing byte
/// slice representation and remember where text can be lent implicitly.
pub(super) fn prepare_views(module: &Module) -> Option<(Module, Sites)> {
    let view = Type::named(OS_STR_VIEW_TYPE);
    let sites: Sites = module
        .items
        .iter()
        .flat_map(|item| match item {
            Item::Function(f) => std::slice::from_ref(f.as_ref()),
            Item::Impl { methods, .. } => methods,
            Item::Trait(t) => &t.methods,
            Item::Conformance(c) => &c.methods,
            Item::Adt(_) | Item::Effect(_) => &[],
        })
        .flat_map(|f| &f.params)
        .filter(|p| p.pass == Pass::In && p.projections.is_empty() && p.ty == view)
        .map(|p| (p.span.start, p.span.end))
        .collect();
    if sites.is_empty()
        || module
            .items
            .iter()
            .any(|item| matches!(item, Item::Adt(adt) if adt.name == OS_STR_VIEW_TYPE))
    {
        return None;
    }
    let mut module = module.clone();
    visit_functions(&mut module, &mut |f| {
        for p in &mut f.params {
            if p.ty == view && sites.contains(&(p.span.start, p.span.end)) {
                p.ty = Type::Named(crate::seq::SLICE_TYPE.into(), vec![Type::named("u8")]);
            }
        }
    });
    Some((module, sites))
}

#[derive(Clone, Copy)]
pub(super) enum BorrowedView {
    Bytes,
    Slice,
}

pub(super) type ViewSites = BTreeMap<(usize, usize), BorrowedView>;

pub(super) fn lower_view_args(
    module: &Module,
    sites: &ViewSites,
    mut next: usize,
) -> Option<Module> {
    if sites.is_empty() {
        return None;
    }
    let mut module = module.clone();
    let mut changed = false;
    visit(&mut module, &mut |expr| {
        let Some(view) = sites.get(&(expr.span.start, expr.span.end)) else {
            return;
        };
        // Keep the source operand's span, including any FFI call already
        // associated with it. Only the generated view gets a new span.
        let receiver = Expr {
            kind: std::mem::replace(&mut expr.kind, ExprKind::Tuple(vec![])),
            span: expr.span.clone(),
        };
        expr.span = next..next + 1;
        next += 2;
        expr.kind = ExprKind::Call {
            callee: Box::new(Expr {
                kind: ExprKind::Field(
                    Box::new(receiver),
                    match view {
                        BorrowedView::Bytes => crate::strings::StrOp::AsBytes.name(),
                        BorrowedView::Slice => "as_slice",
                    }
                    .into(),
                ),
                span: expr.span.start..expr.span.start,
            }),
            types: vec![],
            args: vec![],
        };
        changed = true;
    });
    changed.then_some(module)
}

fn visit(module: &mut Module, visit: &mut dyn FnMut(&mut Expr)) {
    visit_functions(module, &mut |f| {
        if let Some(body) = &mut f.body {
            crate::parser::walk_exprs(body, visit);
        }
    });
}

fn visit_functions(module: &mut Module, visit: &mut dyn FnMut(&mut Function)) {
    for item in &mut module.items {
        let functions: &mut [Function] = match item {
            Item::Function(f) => std::slice::from_mut(f.as_mut()),
            Item::Impl { methods, .. } => methods,
            Item::Trait(t) => &mut t.methods,
            Item::Conformance(c) => &mut c.methods,
            Item::Adt(_) | Item::Effect(_) => continue,
        };
        functions.iter_mut().for_each(&mut *visit);
    }
}
