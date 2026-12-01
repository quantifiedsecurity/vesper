//! Lower straight-line generator bodies to ordinary constructors and methods.
use super::{K, Parser};
use crate::ast::*;

const GEN: &str = "gen";
const YIELD: &str = "yield";
const FROM: &str = "from";
const YIELD_MARKER: &str = "$generator_yield";
const RECEIVER: &str = "$generator_self";
const STATE: &str = "$generator_state";
const PC: &str = "$generator_pc";
const BODY_RESULT: &str = "$generator_body_result";
const DONE: i128 = -1;
const OPTION_NONE: &str = "Option::None";
const OPTION_SOME: &str = "Option::Some";

impl Parser<'_> {
    pub(super) fn at_generator_item(&self, offset: usize) -> bool {
        let head =
            offset + usize::from(matches!(self.nth(offset), K::Copy | K::Affine | K::Linear));
        self.at_word(head, GEN) && self.nth(head + 1) == K::Fn
    }

    pub(super) fn at_yield(&self) -> bool {
        self.at_word(0, YIELD)
            && !self.bound_values.contains(YIELD)
            && !matches!(self.nth(1), K::Dot | K::ColonColon | K::LBracket | K::Eq)
            && (self.nth(1) != K::LParen
                || self.tokens[self.index(1)].span.start != self.span().end)
    }

    pub(super) fn yield_expr(&mut self) -> Expr {
        let start = self.start();
        self.bump_token();
        let bare = |kind| {
            matches!(
                kind,
                K::Semi | K::RBrace | K::RParen | K::RBracket | K::Comma | K::Eof
            )
        };
        let delegate = self.at_word(0, FROM) && !bare(self.nth(1));
        if delegate {
            self.bump_token();
            self.eat(K::Inout);
        }
        let value = if bare(self.kind()) {
            Expr {
                kind: ExprKind::Tuple(vec![]),
                span: start..self.end(),
            }
        } else {
            self.expr()
        };
        let span = start..self.end();
        match &mut self.generator_suspensions {
            None => self.diagnostic(Diagnostic::new(
                "E0221",
                "`yield` is only allowed in a generator body outside closures and handlers",
                span.clone(),
            )),
            Some(suspensions) => {
                *suspensions += 1;
                if delegate && !self.surface {
                    self.diagnostic(Diagnostic::new(
                        "E0002",
                        "generator delegation is not supported yet",
                        span.clone(),
                    ));
                }
            }
        }
        Expr {
            kind: ExprKind::Unary(YIELD_MARKER.into(), Box::new(value)),
            span,
        }
    }

    pub(super) fn generator_function(&mut self, start: usize) -> Function {
        let mode_span = self.span();
        let mode = self.mode().unwrap_or(Mode::Affine);
        self.bump_token(); // contextual `gen`
        let old_rows = self.row_names.clone();
        let old_values = self.bound_values.mark();
        let header = self.function_header();
        let outer = self.generator_suspensions.replace(0);
        let body = self.block();
        let suspensions = std::mem::replace(&mut self.generator_suspensions, outer)
            .expect("generator body retains its suspension scope");
        self.row_names = old_rows;
        self.bound_values.restore(old_values);
        let span = start..self.end();

        let mut constructor = Function {
            name: header.name,
            fip: false,
            generics: header.generics,
            params: header.params,
            result: header.result,
            effects: Effects::default(),
            body: None,
            span: span.clone(),
        };
        if mode == Mode::Copy {
            self.diagnostic(Diagnostic::new(
                "E0002",
                "a generator must be affine or linear",
                mode_span,
            ));
            return constructor;
        }
        if self.surface {
            constructor.body = Some(body);
            return constructor;
        }
        if mode == Mode::Linear || !constructor.generics.is_empty() {
            self.diagnostic(Diagnostic::new(
                "E0002",
                "linear and generic generator lowering is not supported yet",
                span,
            ));
            return constructor;
        }
        for param in &constructor.params {
            if param.pass == Pass::Inout || (param.pass == Pass::In && is_view(&param.ty)) {
                self.diagnostic(Diagnostic::new(
                    "E0320",
                    "generator parameters are captured before stepping and cannot retain mutable borrows or views",
                    param.span.clone(),
                ));
                return constructor;
            }
            if !copy_parameter(&param.ty) || !param.projections.is_empty() {
                self.diagnostic(Diagnostic::new(
                    "E0002",
                    "this generator parameter requires owned capture lowering",
                    param.span.clone(),
                ));
                return constructor;
            }
        }

        let Some(steps) = split_steps(body, suspensions) else {
            self.diagnostic(Diagnostic::new(
                "E0002",
                "this generator requires control-flow or local-state lowering",
                span,
            ));
            return constructor;
        };
        let item_type = constructor.result.clone();
        let state_name = format!("Gen${}", constructor.name);
        let state_type = Type::named(&state_name);
        let (adt, mut initial) = state(&state_name, &constructor.params, &span);
        let mut next = next_method(
            state_type.clone(),
            &constructor.params,
            item_type,
            header.effects,
            steps,
            &span,
        );
        // Checked types, calls and moves use expression spans as keys. Keep
        // user expression locations and give each generated expression its
        // own key, anchored to this declaration after package assembly.
        let mut end = self.source.len();
        let mut mark = |node: &mut Expr| {
            if node.span == span {
                end += 1;
                node.span.end = end;
            }
        };
        super::walk_exprs(&mut initial, &mut mark);
        super::function_exprs(&mut next, &mut mark);
        constructor.result = state_type.clone();
        constructor.body = Some(initial);
        self.extra_items.push(Item::Adt(adt));
        self.extra_items.push(Item::Impl {
            ty: state_type,
            generics: vec![],
            methods: vec![next],
        });
        constructor
    }
}

fn is_view(ty: &Type) -> bool {
    match ty {
        Type::Named(name, args) => {
            matches!(name.as_str(), "Slice" | "Str" | "OsStrView") || args.iter().any(is_view)
        }
        Type::Tuple(types) => types.iter().any(is_view),
        _ => false,
    }
}

fn copy_parameter(ty: &Type) -> bool {
    match ty {
        Type::Named(name, args) => args.is_empty() && vesper_core::numeric::is_scalar_name(name),
        Type::Tuple(types) => types.iter().all(copy_parameter),
        _ => false,
    }
}

struct Step {
    statements: Vec<Statement>,
    item: Option<Expr>,
}

fn split_steps(body: Expr, suspensions: usize) -> Option<Vec<Step>> {
    let ExprKind::Block {
        mut statements,
        tail,
    } = body.kind
    else {
        return None;
    };
    if let Some(tail) = tail {
        if matches!(&tail.kind, ExprKind::Unary(op, _) if op == YIELD_MARKER) {
            statements.push(Statement::Expr(*tail));
        } else {
            let span = tail.span.clone();
            statements.push(bind(BODY_RESULT, Type::unit(), *tail, &span));
        }
    }
    let mut steps = vec![];
    let mut pending = vec![];
    for stmt in statements {
        match stmt {
            Statement::Expr(Expr {
                kind: ExprKind::Unary(op, item),
                ..
            }) if op == YIELD_MARKER => {
                if pending
                    .iter()
                    .any(|stmt| matches!(stmt, Statement::Let { .. }))
                {
                    return None;
                }
                steps.push(Step {
                    statements: std::mem::take(&mut pending),
                    item: Some(*item),
                });
            }
            other => pending.push(other),
        }
    }
    if steps.len() != suspensions {
        return None;
    }
    steps.push(Step {
        statements: pending,
        item: None,
    });
    Some(steps)
}

fn expr(kind: ExprKind, span: &Span) -> Expr {
    Expr {
        kind,
        span: span.clone(),
    }
}

fn name(name: &str, span: &Span) -> Expr {
    expr(ExprKind::Name(name.into()), span)
}

pub(super) fn none(span: Span) -> Expr {
    name(OPTION_NONE, &span)
}

fn integer(value: i128, span: &Span) -> Expr {
    expr(ExprKind::Literal(Literal::Int(value)), span)
}

fn field(field: &str, span: &Span) -> Expr {
    expr(
        ExprKind::Field(Box::new(name(RECEIVER, span)), field.into()),
        span,
    )
}

fn bind(binding: &str, ty: Type, value: Expr, span: &Span) -> Statement {
    Statement::Let {
        pat: Pattern {
            kind: PatternKind::Bind(binding.into()),
            span: span.clone(),
            integer_kind: None,
            float_kind: None,
        },
        ty,
        value,
        mutable: false,
    }
}

fn state(state_name: &str, params: &[Param], span: &Span) -> (Adt, Expr) {
    let mut fields = vec![Field {
        name: STATE.into(),
        ty: Type::named("i64"),
        modality: None,
        temperature: None,
    }];
    let mut initial = vec![(STATE.into(), integer(0, span))];
    for param in params {
        fields.push(Field {
            name: param.name.clone(),
            ty: param.ty.clone(),
            modality: None,
            temperature: None,
        });
        initial.push((param.name.clone(), name(&param.name, span)));
    }
    (
        Adt {
            name: state_name.into(),
            mode: Mode::Affine,
            generics: vec![],
            variants: vec![Variant {
                name: state_name.into(),
                fields,
                named: true,
            }],
            is_enum: false,
            tile_width: None,
            span: span.clone(),
        },
        expr(
            ExprKind::Struct {
                name: state_name.into(),
                fields: initial,
            },
            span,
        ),
    )
}

fn next_method(
    state_type: Type,
    params: &[Param],
    item_type: Type,
    effects: Effects,
    steps: Vec<Step>,
    span: &Span,
) -> Function {
    let mut body = vec![
        bind(PC, Type::named("i64"), field(STATE, span), span),
        set_state(DONE, span),
    ];
    for (pc, step) in steps.into_iter().enumerate() {
        let pc = pc as i128;
        let mut statements = params
            .iter()
            .map(|param| {
                bind(
                    &param.name,
                    param.ty.clone(),
                    field(&param.name, span),
                    span,
                )
            })
            .collect::<Vec<_>>();
        statements.extend(step.statements);
        let value = if let Some(item) = step.item {
            let item_span = item.span.clone();
            // Evaluate the yield operand while the generator is fused, then publish
            // the resumption state only after the operand has completed.
            const ITEM: &str = "$generator_item";
            statements.push(bind(ITEM, item_type.clone(), item, &item_span));
            statements.push(set_state(pc + 1, span));
            expr(
                ExprKind::Call {
                    callee: Box::new(name(OPTION_SOME, span)),
                    types: vec![item_type.clone()],
                    args: vec![Arg {
                        pass: Pass::Sink,
                        explicit: true,
                        expr: name(ITEM, span),
                        projections: vec![],
                    }],
                },
                span,
            )
        } else {
            none(span.clone())
        };
        statements.push(Statement::Expr(expr(
            ExprKind::Return(Some(Box::new(value))),
            span,
        )));
        body.push(Statement::Expr(expr(
            ExprKind::If {
                condition: Box::new(expr(
                    ExprKind::Binary(
                        "==".into(),
                        Box::new(name(PC, span)),
                        Box::new(integer(pc, span)),
                    ),
                    span,
                )),
                then: Box::new(expr(
                    ExprKind::Block {
                        statements,
                        tail: None,
                    },
                    span,
                )),
                otherwise: None,
            },
            span,
        )));
    }
    Function {
        name: "next".into(),
        fip: false,
        generics: vec![],
        params: vec![Param {
            name: RECEIVER.into(),
            pass: Pass::Inout,
            projections: vec![],
            projection_passes: vec![],
            ty: state_type,
            span: span.clone(),
        }],
        result: Type::Named("Option".into(), vec![item_type]),
        effects,
        body: Some(expr(
            ExprKind::Block {
                statements: body,
                tail: Some(Box::new(none(span.clone()))),
            },
            span,
        )),
        span: span.clone(),
    }
}

fn set_state(pc: i128, span: &Span) -> Statement {
    Statement::Expr(expr(
        ExprKind::Assign(
            "=".into(),
            Box::new(field(STATE, span)),
            Box::new(integer(pc, span)),
        ),
        span,
    ))
}
