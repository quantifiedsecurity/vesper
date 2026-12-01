//! `?` on `Option[T]` (P3b gaps lane 7, #1092; manuscript `TryExpr`).
//!
//! The checker records which `?` expressions return from the enclosing
//! function. A second pass uses an ordinary match and return so the early
//! exit receives the same ownership and control checks as handwritten code.
use super::loop_rules::ControlFrame;
use super::{Checker, Env, bound_capabilities, compatible};
use crate::ast::*;
use std::collections::BTreeMap;

#[derive(Clone)]
pub(super) enum EarlyTry {
    Option,
    Result { annotation: Option<Type> },
}

impl Checker<'_> {
    /// Types `e?` with `e: Option[payload]`: the enclosing function or
    /// closure must return `Option` (E0200).
    pub(super) fn try_option(&mut self, e: &Expr, payload: &Type) -> Type {
        let result = self.try_return_type();
        match result {
            Some(Type::Named(n, args)) if n == "Option" && args.len() == 1 => {}
            Some(Type::Infer) => {}
            _ => {
                self.error(
                    "E0200",
                    "'?' on Option[T] requires a function returning Option",
                    e.span.clone(),
                );
                return Type::Infer;
            }
        }
        self.early_tries
            .insert((e.span.start, e.span.end), EarlyTry::Option);
        payload.clone()
    }

    fn try_return_type(&self) -> Option<Type> {
        self.control.iter().rev().find_map(|frame| match frame {
            ControlFrame::Function { expected, .. } => Some(expected.clone()),
            _ => None,
        })
    }

    pub(super) fn try_result(
        &mut self,
        e: &Expr,
        value: &Expr,
        env: &Env,
        ok: &Type,
        error: &Type,
    ) -> Type {
        // A bare Err has no success payload to infer; give it a concrete layout.
        let result = if *ok == Type::Infer {
            Type::unit()
        } else {
            ok.clone()
        };
        let effect = Effect {
            label: None,
            name: "Fail".into(),
            args: vec![error.clone()],
        };
        let matches = |actual: &Effect| {
            actual.name == effect.name
                && actual.args.len() == 1
                && compatible(&actual.args[0], error)
                && bound_capabilities(&actual.args[0]) == bound_capabilities(error)
        };
        let admits_fail = self.active_effect(&effect).map_or_else(
            || {
                self.allowed
                    .instances
                    .iter()
                    .any(|inst| inst.label.is_none() && matches(inst))
            },
            |inst| matches(&inst),
        );
        if !admits_fail
            && let Some(Type::Named(name, args)) = self.try_return_type()
            && name == "Result"
            && let [_, return_error] = args.as_slice()
            && compatible(return_error, error)
            && (*error == Type::Infer
                || bound_capabilities(return_error) == bound_capabilities(error))
        {
            let needs_annotation = *ok == Type::Infer
                || (*return_error != Type::Infer
                    && matches!(error, Type::Infer | Type::IntLiteral(_)));
            let annotation = needs_annotation.then(|| {
                Type::Named(
                    "Result".into(),
                    vec![crate::numeric::default_type(&result), return_error.clone()],
                )
            });
            self.early_tries
                .insert((e.span.start, e.span.end), EarlyTry::Result { annotation });
        } else {
            self.require_effect(&effect, env, e.span.clone());
            if *ok == Type::Infer {
                self.constrain_literals(
                    value,
                    &Type::Named("Result".into(), vec![result.clone(), error.clone()]),
                );
            }
        }
        result
    }
}

/// The name bound to the payload of the `k`th rewritten `?`.
fn payload(k: usize) -> String {
    format!("$try{k}")
}

/// Rewrites every `?` whose span is in `tries` in `module`. `after` is past
/// every span the module's checked world uses.
pub(super) fn desugar(
    module: &Module,
    tries: &BTreeMap<(usize, usize), EarlyTry>,
    after: usize,
) -> Module {
    let mut module = module.clone();
    let mut next = after;
    let mut count = 0;
    let mut rewrite = |e: &mut Expr| {
        rewrite_expr(e, tries, &mut next, &mut count);
    };
    for item in &mut module.items {
        let functions: Vec<&mut Function> = match item {
            Item::Function(f) => vec![f],
            Item::Impl { methods, .. } => methods.iter_mut().collect(),
            Item::Trait(t) => t.methods.iter_mut().collect(),
            Item::Conformance(c) => c.methods.iter_mut().collect(),
            Item::Adt(_) | Item::Effect(_) => vec![],
        };
        for f in functions {
            if let Some(body) = &mut f.body {
                rewrite(body);
            }
        }
    }
    module
}

fn fresh(next: &mut usize) -> Span {
    let span = *next..*next + 1;
    *next += 2;
    span
}

fn rewrite_expr(
    e: &mut Expr,
    tries: &BTreeMap<(usize, usize), EarlyTry>,
    next: &mut usize,
    count: &mut usize,
) {
    for child in children(e) {
        rewrite_expr(child, tries, next, count);
    }
    let Some(exit) = tries.get(&(e.span.start, e.span.end)) else {
        return;
    };
    let ExprKind::Try(value) = &mut e.kind else {
        return;
    };
    let mut value = std::mem::replace(
        &mut **value,
        Expr {
            kind: ExprKind::Tuple(vec![]),
            span: e.span.clone(),
        },
    );
    let name = payload(*count);
    let error = format!("$try_error{count}");
    *count += 1;
    let question = e.span.end.saturating_sub(1)..e.span.end;
    let (success, failure, err_binder, exit_value) = match exit {
        EarlyTry::Option => (
            "Option::Some",
            "Option::None",
            None,
            ExprKind::Name("Option::None".into()),
        ),
        EarlyTry::Result { annotation } => {
            if let Some(ty) = annotation {
                let scrutinee = format!("$try_value{count}");
                value = Expr {
                    kind: ExprKind::Block {
                        statements: vec![Statement::Let {
                            pat: Pattern {
                                integer_kind: None,
                                float_kind: None,
                                kind: PatternKind::Bind(scrutinee.clone()),
                                span: fresh(next),
                            },
                            ty: ty.clone(),
                            value,
                            mutable: false,
                        }],
                        tail: Some(Box::new(Expr {
                            kind: ExprKind::Name(scrutinee),
                            span: fresh(next),
                        })),
                    },
                    span: fresh(next),
                };
            }
            (
                "Result::Ok",
                "Result::Err",
                Some(error.clone()),
                ExprKind::Call {
                    callee: Box::new(Expr {
                        kind: ExprKind::Name("Result::Err".into()),
                        span: fresh(next),
                    }),
                    types: vec![],
                    args: vec![Arg {
                        pass: Pass::Sink,
                        explicit: false,
                        projections: Vec::new(),
                        expr: Expr {
                            kind: ExprKind::Name(error),
                            span: fresh(next),
                        },
                    }],
                },
            )
        }
    };
    let constructor = |constructor: &str, binder: Option<String>, span: Span| Pattern {
        integer_kind: None,
        float_kind: None,
        kind: PatternKind::Constructor {
            name: constructor.into(),
            fields: binder
                .into_iter()
                .map(|name| {
                    (
                        "0".into(),
                        Pattern {
                            integer_kind: None,
                            float_kind: None,
                            kind: PatternKind::Bind(name),
                            span: question.clone(),
                        },
                    )
                })
                .collect(),
            named: false,
        },
        span,
    };
    let success = constructor(success, Some(name.clone()), e.span.clone());
    let failure = constructor(failure, err_binder, question.clone());
    let exit = Expr {
        kind: ExprKind::Return(Some(Box::new(Expr {
            kind: exit_value,
            span: fresh(next),
        }))),
        span: question,
    };
    let use_payload = Expr {
        kind: ExprKind::Name(name),
        span: fresh(next),
    };
    e.kind = ExprKind::Match {
        value: Box::new(value),
        arms: vec![(success, use_payload), (failure, exit)],
    };
}

/// The direct subexpressions of `e`.
pub(super) fn children(e: &mut Expr) -> Vec<&mut Expr> {
    if e.kind.control_children().is_some() {
        return e.kind.control_children_mut().unwrap_or_default();
    }
    match &mut e.kind {
        ExprKind::Literal(_) | ExprKind::Name(_) => vec![],
        ExprKind::Tuple(es) => es.iter_mut().collect(),
        ExprKind::Struct { fields, .. } => fields.iter_mut().map(|(_, e)| e).collect(),
        ExprKind::Block { statements, tail } => {
            let mut out: Vec<&mut Expr> = statements
                .iter_mut()
                .map(|s| match s {
                    Statement::Let { value, .. } => value,
                    Statement::Expr(e) => e,
                })
                .collect();
            if let Some(t) = tail {
                out.push(t);
            }
            out
        }
        ExprKind::Call { callee, args, .. } => {
            let mut out = vec![&mut **callee];
            out.extend(args.iter_mut().map(|a| &mut a.expr));
            out
        }
        ExprKind::Field(e, _) | ExprKind::Try(e) | ExprKind::Unary(_, e) => vec![&mut **e],
        ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) => {
            vec![&mut **a, &mut **b]
        }
        ExprKind::If {
            condition,
            then,
            otherwise,
        } => {
            let mut out = vec![&mut **condition, &mut **then];
            if let Some(o) = otherwise {
                out.push(o);
            }
            out
        }
        ExprKind::Match { value, arms } => {
            let mut out = vec![&mut **value];
            out.extend(arms.iter_mut().map(|(_, e)| e));
            out
        }
        ExprKind::Closure { body, .. } => vec![&mut **body],
        ExprKind::Handle {
            state,
            body,
            ret,
            ops,
            ..
        } => {
            let mut out = vec![];
            if let Some((_, e)) = state {
                out.push(&mut **e);
            }
            out.push(&mut **body);
            out.push(&mut ret.body);
            out.extend(ops.iter_mut().map(|c| &mut c.body));
            out
        }
        ExprKind::Loop(_)
        | ExprKind::For { .. }
        | ExprKind::Range { .. }
        | ExprKind::Break(_)
        | ExprKind::Continue
        | ExprKind::Return(_) => vec![],
    }
}
