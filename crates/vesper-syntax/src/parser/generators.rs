//! Lower generator bodies to ordinary constructors and methods.
mod flow;
use super::{GENERATOR_KEYWORD, K, Parser};
use crate::ast::*;
use std::collections::{BTreeMap, BTreeSet};

const GEN: &str = "gen";
const YIELD: &str = "yield";
const FROM: &str = "from";
const YIELD_MARKER: &str = "$generator_yield";
const RECEIVER: &str = "$generator_self";
const STATE: &str = GENERATOR_STATE_FIELD;
const PC: &str = "$generator_pc";
const BODY_RESULT: &str = "$generator_body_result";
const ITEM: &str = "$generator_item";
const DONE: i128 = -1;
const OPTION_NONE: &str = "Option::None";
const OPTION_SOME: &str = "Option::Some";

impl Parser<'_> {
    fn generator_keyword(&mut self) {
        self.trivia();
        self.builder.start_node(GENERATOR_KEYWORD);
        self.bump_token();
        self.builder.finish_node();
    }

    pub(super) fn at_generator_item(&self, offset: usize) -> bool {
        let head =
            offset + usize::from(matches!(self.nth(offset), K::Copy | K::Affine | K::Linear));
        self.at_word(head, GEN) && self.nth(head + 1) == K::Fn
    }

    pub(super) fn at_yield(&self) -> bool {
        self.at_word(0, YIELD)
            && !matches!(self.nth(1), K::Dot | K::ColonColon | K::Eq)
            && (!matches!(self.nth(1), K::LParen | K::LBracket)
                || self.tokens[self.index(1)].span.start != self.span().end)
            && (!self.bound_values.contains(YIELD)
                || matches!(
                    self.nth(1),
                    K::Lower
                        | K::Upper
                        | K::SelfKw
                        | K::Int
                        | K::SuffixedInt
                        | K::Float
                        | K::SuffixedFloat
                        | K::String
                        | K::True
                        | K::False
                        | K::LBrace
                        | K::If
                        | K::Match
                ))
    }

    pub(super) fn yield_expr(&mut self) -> Expr {
        let start = self.start();
        self.generator_keyword();
        let bare = |kind| {
            matches!(
                kind,
                K::Semi | K::RBrace | K::RParen | K::RBracket | K::Comma | K::Eof
            )
        };
        let delegate = self.at_word(0, FROM) && !bare(self.nth(1));
        if delegate {
            self.generator_keyword();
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
                "E0222",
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
        self.generator_keyword();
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
        if !constructor.generics.is_empty() {
            self.diagnostic(Diagnostic::new(
                "E0002",
                "generic generator lowering is not supported yet",
                span,
            ));
            return constructor;
        }
        if mode == Mode::Linear && !is_copy_scalar_or_tuple(&constructor.result) {
            self.diagnostic(Diagnostic::new(
                "E0002",
                "this linear generator requires typed exhaustion lowering for its yielded item",
                span,
            ));
            return constructor;
        }
        for param in &constructor.params {
            if param.pass == Pass::Inout || is_view(&param.ty) || !param.projections.is_empty() {
                self.diagnostic(Diagnostic::new(
                    "E0320",
                    "generator parameters are captured before stepping and cannot retain mutable borrows or views",
                    param.span.clone(),
                ));
                return constructor;
            }
            if param.ty == Type::Infer
                || (mode == Mode::Linear && !is_copy_scalar_or_tuple(&param.ty))
            {
                self.diagnostic(Diagnostic::new(
                    "E0002",
                    "this generator parameter requires a known type and supported capture mode",
                    param.span.clone(),
                ));
                return constructor;
            }
        }

        let item_type = constructor.result.clone();
        let state_name = format!("Gen${}", constructor.name);
        let state_type = Type::named(&state_name);
        let straight = if constructor
            .params
            .iter()
            .all(|p| is_copy_scalar_or_tuple(&p.ty))
        {
            split_steps(body.clone(), suspensions)
                .and_then(|mut steps| plan_slots(&mut steps).ok().map(|slots| (steps, slots)))
        } else {
            None
        };
        let lowered = if let Some((steps, slots)) = straight {
            let next = next_method(
                state_type.clone(),
                &constructor.params,
                item_type,
                header.effects,
                steps,
                &slots,
                &span,
            );
            Ok((0, slots, next))
        } else {
            flow::lower(
                state_type.clone(),
                &constructor.params,
                item_type,
                header.effects,
                body,
                mode,
                &span,
            )
        };
        let (entry, slots, next) = match lowered {
            Ok(lowered) => lowered,
            Err(diagnostic) => {
                self.diagnostic(diagnostic);
                return constructor;
            }
        };
        let (adt, mut initial) =
            state(&state_name, mode, &constructor.params, &slots, entry, &span);
        let mut methods = vec![next];
        if mode == Mode::Linear {
            methods.push(drain_method(
                state_type.clone(),
                methods[0].effects.clone(),
                &span,
            ));
            methods.push(exhaust_method(&adt, state_type.clone(), &span));
        }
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
        for method in &mut methods {
            super::function_exprs(method, &mut mark);
        }
        constructor.result = state_type.clone();
        constructor.body = Some(initial);
        self.extra_items.push(Item::Adt(adt));
        self.extra_items.push(Item::Impl {
            ty: state_type,
            generics: vec![],
            methods,
        });
        constructor
    }
}

fn is_view(ty: &Type) -> bool {
    match ty {
        Type::Named(name, args)
            if name == "Box"
                && matches!(args.as_slice(), [Type::Named(name, _)] if name == DYN_TYPE) =>
        {
            false
        }
        Type::Named(name, args) => {
            matches!(name.as_str(), "Slice" | "Str" | OS_STR_VIEW_TYPE | DYN_TYPE)
                || args.iter().any(is_view)
        }
        Type::Tuple(types) => types.iter().any(is_view),
        _ => false,
    }
}

fn is_copy_scalar_or_tuple(ty: &Type) -> bool {
    match ty {
        Type::Named(name, args) => args.is_empty() && vesper_core::numeric::is_scalar_name(name),
        Type::Tuple(types) => types.iter().all(is_copy_scalar_or_tuple),
        _ => false,
    }
}

struct Step {
    statements: Vec<Statement>,
    item: Option<Expr>,
    before: Vec<usize>,
    after: Vec<usize>,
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
                steps.push(Step {
                    statements: std::mem::take(&mut pending),
                    item: Some(*item),
                    before: vec![],
                    after: vec![],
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
        before: vec![],
        after: vec![],
    });
    Some(steps)
}

struct Slot {
    name: String,
    field: String,
    ty: Type,
    mutable: bool,
}

struct Local {
    span: Span,
    ty: Type,
    mutable: bool,
    simple: bool,
    slot: Option<usize>,
}

/// Compute live names backwards, then resolve each name to the binding in
/// scope at its suspension. Shadowed bindings receive independent slots.
fn plan_slots(steps: &mut [Step]) -> Result<Vec<Slot>, Diagnostic> {
    let mut live = BTreeSet::new();
    let mut live_after = Vec::with_capacity(steps.len());
    for step in steps.iter().rev() {
        live_after.push(live.clone());
        if let Some(item) = &step.item {
            live.extend(free_names(item));
        }
        for stmt in step.statements.iter().rev() {
            let value = match stmt {
                Statement::Let { pat, value, .. } => {
                    for bound in pattern_names(pat) {
                        live.remove(&bound);
                    }
                    value
                }
                Statement::Expr(value) => value,
            };
            live.extend(free_names(value));
        }
    }

    let mut slots = Vec::new();
    let mut active = BTreeMap::new();
    let mut saved = Vec::new();
    for (step, live) in steps.iter_mut().zip(live_after.into_iter().rev()) {
        step.before = std::mem::take(&mut saved);
        for stmt in &step.statements {
            if let Statement::Let {
                pat, ty, mutable, ..
            } = stmt
            {
                for name in pattern_names(pat) {
                    active.insert(
                        name,
                        Local {
                            span: pat.span.clone(),
                            ty: ty.clone(),
                            mutable: *mutable,
                            simple: matches!(pat.kind, PatternKind::Bind(_)),
                            slot: None,
                        },
                    );
                }
            }
        }
        for name in live {
            let Some(local) = active.get_mut(&name) else {
                continue;
            };
            if !local.simple || !is_copy_scalar_or_tuple(&local.ty) {
                return Err(Diagnostic::new(
                    if is_view(&local.ty) { "E0320" } else { "E0002" },
                    "a local live across `yield` currently needs a scalar or tuple type annotation and a simple binding",
                    local.span.clone(),
                ));
            }
            let index = *local.slot.get_or_insert_with(|| {
                let index = slots.len();
                slots.push(Slot {
                    name,
                    field: format!("$generator_slot_{index}"),
                    ty: local.ty.clone(),
                    mutable: local.mutable,
                });
                index
            });
            saved.push(index);
        }
        step.after.clone_from(&saved);
    }
    Ok(slots)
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

fn option(ty: Type) -> Type {
    Type::Named("Option".into(), vec![ty])
}

fn some(value: Expr, ty: Type, span: &Span) -> Expr {
    expr(
        ExprKind::Call {
            callee: Box::new(name(OPTION_SOME, span)),
            types: vec![ty],
            args: vec![Arg {
                pass: Pass::Sink,
                explicit: true,
                expr: value,
                projections: vec![],
            }],
        },
        span,
    )
}

fn state(
    state_name: &str,
    mode: Mode,
    params: &[Param],
    slots: &[Slot],
    entry: i128,
    span: &Span,
) -> (Adt, Expr) {
    let mut fields = vec![Field {
        name: STATE.into(),
        ty: Type::named("i64"),
        modality: None,
        temperature: None,
    }];
    let mut initial = vec![(STATE.into(), integer(entry, span))];
    for param in params.iter().filter(|p| is_copy_scalar_or_tuple(&p.ty)) {
        fields.push(Field {
            name: param.name.clone(),
            ty: param.ty.clone(),
            modality: None,
            temperature: None,
        });
        initial.push((param.name.clone(), name(&param.name, span)));
    }
    for slot in slots {
        fields.push(Field {
            name: slot.field.clone(),
            ty: option(slot.ty.clone()),
            modality: None,
            temperature: None,
        });
        let value = if params.iter().any(|p| p.name == slot.name) {
            some(name(&slot.name, span), slot.ty.clone(), span)
        } else {
            none(span.clone())
        };
        initial.push((slot.field.clone(), value));
    }
    (
        Adt {
            name: state_name.into(),
            mode,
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
    slots: &[Slot],
    span: &Span,
) -> Function {
    let body = vec![
        bind(PC, Type::named("i64"), field(STATE, span), span),
        set_state(DONE, span),
    ];
    let pattern = |kind| Pattern {
        kind,
        span: span.clone(),
        integer_kind: None,
        float_kind: None,
    };
    let mut arms = Vec::with_capacity(steps.len() + 1);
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
        let saved = restore_slots(&step.before, slots, &mut statements, span);
        statements.extend(step.statements);
        let value = if let Some(item) = step.item {
            let item_span = item.span.clone();
            // Evaluate the yield operand while the generator is fused, then publish
            // the resumption state only after the operand has completed.
            statements.push(bind(ITEM, item_type.clone(), item, &item_span));
            statements.extend(
                step.after
                    .iter()
                    .map(|&index| save_slot(&slots[index], span)),
            );
            statements.push(set_state(pc + 1, span));
            some(name(ITEM, span), item_type.clone(), span)
        } else {
            none(span.clone())
        };
        let body = expr(
            ExprKind::Block {
                statements,
                tail: Some(Box::new(value)),
            },
            span,
        );
        let body = if let Some((value, saved)) = saved {
            expr(
                ExprKind::Match {
                    value: Box::new(value),
                    arms: vec![
                        (saved, body),
                        (pattern(PatternKind::Wild), none(span.clone())),
                    ],
                },
                span,
            )
        } else {
            body
        };
        arms.push((pattern(PatternKind::Literal(Literal::Int(pc))), body));
    }
    arms.push((pattern(PatternKind::Wild), none(span.clone())));
    let dispatch = expr(
        ExprKind::Match {
            value: Box::new(name(PC, span)),
            arms,
        },
        span,
    );
    stepping_method(
        state_type,
        item_type,
        effects,
        expr(
            ExprKind::Block {
                statements: body,
                tail: Some(Box::new(dispatch)),
            },
            span,
        ),
        span,
    )
}

fn stepping_method(
    state_type: Type,
    item_type: Type,
    effects: Effects,
    body: Expr,
    span: &Span,
) -> Function {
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
        result: option(item_type),
        effects,
        body: Some(body),
        span: span.clone(),
    }
}

fn save_slot(slot: &Slot, span: &Span) -> Statement {
    assign_field(
        &slot.field,
        some(name(&slot.name, span), slot.ty.clone(), span),
        span,
    )
}

/// Match saved copy slots together. A missing slot finishes the step
/// without entering its body.
fn restore_slots(
    saved: &[usize],
    slots: &[Slot],
    statements: &mut Vec<Statement>,
    span: &Span,
) -> Option<(Expr, Pattern)> {
    if saved.is_empty() {
        return None;
    }
    let pattern = |kind| Pattern {
        kind,
        span: span.clone(),
        integer_kind: None,
        float_kind: None,
    };
    let mut values = Vec::with_capacity(saved.len());
    let mut patterns = Vec::with_capacity(saved.len());
    for &index in saved {
        let slot = &slots[index];
        let temp = format!("$generator_saved_{index}");
        let place = field(&slot.field, span);
        values.push(if is_copy_scalar_or_tuple(&slot.ty) {
            place
        } else {
            expr(
                ExprKind::Call {
                    callee: Box::new(name("replace", span)),
                    types: vec![],
                    args: vec![
                        Arg {
                            pass: Pass::Inout,
                            explicit: true,
                            expr: place,
                            projections: vec![],
                        },
                        Arg {
                            pass: Pass::Sink,
                            explicit: true,
                            expr: none(span.clone()),
                            projections: vec![],
                        },
                    ],
                },
                span,
            )
        });
        patterns.push(pattern(PatternKind::Constructor {
            name: OPTION_SOME.into(),
            fields: vec![("0".into(), pattern(PatternKind::Bind(temp.clone())))],
            named: false,
        }));
        statements.push(Statement::Let {
            pat: pattern(PatternKind::Bind(slot.name.clone())),
            ty: slot.ty.clone(),
            value: name(&temp, span),
            mutable: slot.mutable,
        });
    }
    Some((
        expr(ExprKind::Tuple(values), span),
        pattern(PatternKind::Tuple(patterns)),
    ))
}

fn set_state(pc: i128, span: &Span) -> Statement {
    assign_field(STATE, integer(pc, span), span)
}

fn assign_field(target: &str, value: Expr, span: &Span) -> Statement {
    Statement::Expr(expr(
        ExprKind::Assign("=".into(), Box::new(field(target, span)), Box::new(value)),
        span,
    ))
}

fn consuming_method(
    name: &str,
    state_type: Type,
    effects: Effects,
    body: Expr,
    span: &Span,
) -> Function {
    Function {
        name: name.into(),
        fip: false,
        generics: vec![],
        params: vec![Param {
            name: RECEIVER.into(),
            pass: Pass::Sink,
            projections: vec![],
            projection_passes: vec![],
            ty: state_type,
            span: span.clone(),
        }],
        result: Type::unit(),
        effects,
        body: Some(body),
        span: span.clone(),
    }
}

fn drain_method(state_type: Type, effects: Effects, span: &Span) -> Function {
    // Use the same exhaustion path as an ordinary owned stream loop.
    let wildcard = Pattern {
        kind: PatternKind::Wild,
        span: span.clone(),
        integer_kind: None,
        float_kind: None,
    };
    let body = expr(
        ExprKind::For {
            pat: wildcard,
            iter: Box::new(name(RECEIVER, span)),
            body: Box::new(expr(ExprKind::Tuple(vec![]), span)),
        },
        span,
    );
    consuming_method("drain", state_type, effects, body, span)
}

fn exhaust_method(adt: &Adt, state_type: Type, span: &Span) -> Function {
    // Only the checked exhaustion path can call this unspellable method.
    // Destructuring consumes the linear frame and checks each field's mode.
    let pattern = |kind| Pattern {
        kind,
        span: span.clone(),
        integer_kind: None,
        float_kind: None,
    };
    let fields = adt.variants[0]
        .fields
        .iter()
        .map(|field| (field.name.clone(), pattern(PatternKind::Wild)))
        .collect();
    let body = expr(
        ExprKind::Block {
            statements: vec![Statement::Let {
                pat: pattern(PatternKind::Constructor {
                    name: adt.name.clone(),
                    fields,
                    named: true,
                }),
                ty: state_type.clone(),
                value: name(RECEIVER, span),
                mutable: false,
            }],
            tail: None,
        },
        span,
    );
    consuming_method(
        GENERATOR_EXHAUST_METHOD,
        state_type,
        Effects::default(),
        body,
        span,
    )
}
