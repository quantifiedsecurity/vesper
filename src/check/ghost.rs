//! Project checked source syntax to the proof and runtime languages.
//! Strip only the markers in the first pass: erasure must not conceal an
//! ill-typed initializer or a dropped or duplicated linear witness.
use super::{Checker, modes_4axis::*};
use crate::ast::*;
use std::collections::BTreeSet;

pub(super) const CODE: &str = "E1597";
pub(super) const INDEX_MESSAGE: &str = "invalid or incompatible refinement index";
pub(super) const LEAK: &str = "runtime code cannot observe a ghost value";
pub(super) const EFFECT: &str = "ghost code must terminate and cannot change runtime state";

impl Checker<'_> {
    pub(super) fn check_ghost(&mut self, span: Span) -> Type {
        self.error(CODE, INDEX_MESSAGE, span);
        Type::Infer
    }
}

pub(super) fn marked(e: &Expr, tag: &str) -> bool {
    matches!(&e.kind, ExprKind::Unary(op, _) if op == tag)
}

pub(super) fn erased(t: &Type) -> bool {
    matches!(t.name(), GHOST_TYPE | GHOST_MEASURE_TYPE)
}

fn strip(t: &mut Type, runtime: bool) {
    match t {
        Type::Named(n, args)
            if matches!(n.as_str(), MODE_SPEC_TYPE | GHOST_TYPE | GHOST_MEASURE_TYPE)
                || runtime && n == CAPSULE && args.len() == 1 =>
        {
            *t = args.remove(0);
            strip(t, runtime);
        }
        Type::Named(_, args) | Type::Tuple(args) => args.iter_mut().for_each(|t| strip(t, runtime)),
        Type::Function { params, result, .. } => {
            if runtime {
                params.retain(|(_, t)| !erased(t));
            }
            for (_, t) in params {
                strip(t, runtime);
            }
            strip(result, runtime);
        }
        _ => {}
    }
}

fn erase_pattern(p: &mut Pattern, fields: &BTreeSet<(String, String)>) {
    match &mut p.kind {
        PatternKind::Constructor {
            name,
            fields: items,
            ..
        } => {
            items.retain(|(key, _)| !fields.contains(&(name.clone(), key.clone())));
            for (_, p) in items {
                erase_pattern(p, fields);
            }
        }
        PatternKind::Tuple(parts) => {
            for p in parts {
                erase_pattern(p, fields);
            }
        }
        _ => {}
    }
}

fn project_fn(f: &mut Function, runtime: bool, fields: &BTreeSet<(String, String)>) {
    if runtime {
        f.params.retain(|p| !erased(&p.ty));
    }
    for p in &mut f.params {
        strip(&mut p.ty, runtime);
    }
    strip(&mut f.result, runtime);
    let Some(body) = &mut f.body else { return };
    // Keep the wrapper until its enclosing statement or call has used it
    // to filter its children, then strip it on a separate bottom-up walk.
    crate::parser::walk_exprs(body, &mut |e| match &mut e.kind {
        ExprKind::Block { statements, .. } => {
            if runtime {
                statements.retain(|st| match st {
                    Statement::Let { value, .. } => !marked(value, GHOST_LET_OPERATOR),
                    Statement::Expr(x) => !marked(x, GHOST_EXPR_OPERATOR),
                });
            }
            for st in statements {
                if let Statement::Let { ty, pat, .. } = st {
                    strip(ty, runtime);
                    if runtime {
                        erase_pattern(pat, fields);
                    }
                }
            }
        }
        ExprKind::Call { args, types, .. } => {
            if runtime {
                args.retain(|arg| !marked(&arg.expr, GHOST_ARG_OPERATOR));
            }
            types.iter_mut().for_each(|t| strip(t, runtime));
        }
        ExprKind::Closure { params, result, .. } => {
            if runtime {
                params.retain(|p| !erased(&p.ty));
            }
            for p in params {
                strip(&mut p.ty, runtime);
            }
            strip(result, runtime);
        }
        ExprKind::Struct {
            name,
            fields: items,
        } if runtime => {
            items.retain(|(key, _)| !fields.contains(&(name.clone(), key.clone())));
        }
        ExprKind::Match { arms, .. } if runtime => {
            for (pat, _) in arms {
                erase_pattern(pat, fields);
            }
        }
        _ => {}
    });
    crate::parser::walk_exprs(body, &mut |e| match &e.kind {
        ExprKind::Unary(op, x)
            if matches!(
                op.as_str(),
                GHOST_LET_OPERATOR | GHOST_EXPR_OPERATOR | GHOST_ARG_OPERATOR
            ) =>
        {
            *e = (**x).clone()
        }
        ExprKind::Binary(op, x, _) if op == MODE_SPEC_TYPE => *e = (**x).clone(),
        // Only after checking the opaque sink signatures can the two
        // ownership transfers become representation-preserving identities.
        ExprKind::Call { callee, args, .. }
            if runtime
                && matches!(&callee.kind,ExprKind::Name(n) if matches!(n.as_str(),SEAL|OPEN))
                && args.len() == 1 =>
        {
            *e = args[0].expr.clone()
        }
        _ => {}
    });
}

pub(super) fn project(module: &Module, schema: &Schema<'_>, runtime: bool) -> Module {
    let mut m = module.clone();
    if schema.indexed {
        indices::project(&mut m, schema, runtime);
    }
    m.trait_bounds.retain(|b| {
        !matches!(
            b.trait_ref.name.as_str(),
            GHOST_DECL | GHOST_INDEX_BOUND | MODE_SPEC_TYPE
        )
    });
    if runtime {
        m.items.retain(|item| match item {
            Item::Adt(a) => !schema.ghost.contains(a.name.as_str()),
            Item::Function(f) => !erased(&f.result),
            _ => true,
        });
    }
    for item in &mut m.items {
        let functions = match item {
            Item::Adt(a) => {
                for v in &mut a.variants {
                    if runtime {
                        v.fields.retain(|f| !erased(&f.ty));
                    }
                    for f in &mut v.fields {
                        strip(&mut f.ty, runtime);
                    }
                }
                continue;
            }
            Item::Function(f) => std::slice::from_mut(f.as_mut()),
            Item::Impl { methods, .. } => {
                if runtime {
                    methods.retain(|f| !erased(&f.result));
                }
                methods.as_mut_slice()
            }
            Item::Effect(e) => e.ops.as_mut_slice(),
            Item::Trait(t) => t.methods.as_mut_slice(),
            Item::Conformance(c) => c.methods.as_mut_slice(),
        };
        for f in functions {
            project_fn(f, runtime, &schema.fields);
        }
    }
    if schema.capsule && !runtime {
        add_capsule(&mut m);
    }
    m
}

// A nominal wrapper with an unspellable field. All parameter, payload and
// return types still go through ordinary generic instantiation and moves.
fn add_capsule(m: &mut Module) {
    const SOURCE: &str = "struct Capsule[T] { payload: T } fn seal[T](sink x: T) -> Capsule[T] { Capsule { payload: x } } fn open[T](sink x: Capsule[T]) -> T { let Capsule { payload: y } = x; y }";
    const PAYLOAD: &str = "$capsule_payload";
    let text = " ".repeat(crate::integer_widths::module_end(m)) + SOURCE;
    let mut prelude = crate::parser::parse(&text).module;
    for item in &mut prelude.items {
        match item {
            Item::Adt(a) => a.variants[0].fields[0].name = PAYLOAD.into(),
            Item::Function(f) => {
                f.name = format!("{CAPSULE}::{}", f.name);
                crate::parser::walk_exprs(f.body.as_mut().unwrap(), &mut |e| match &mut e.kind {
                    ExprKind::Struct { fields, .. } => fields[0].0 = PAYLOAD.into(),
                    ExprKind::Block { statements, .. } => {
                        for st in statements {
                            if let Statement::Let {
                                pat:
                                    Pattern {
                                        kind: PatternKind::Constructor { fields, .. },
                                        ..
                                    },
                                ..
                            } = st
                            {
                                fields[0].0 = PAYLOAD.into();
                            }
                        }
                    }
                    _ => {}
                });
            }
            _ => {}
        }
    }
    m.items.extend(prelude.items);
}
