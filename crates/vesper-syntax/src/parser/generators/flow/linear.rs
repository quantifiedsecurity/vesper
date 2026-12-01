//! Linear frames carry the owners of one continuation in an enum variant.
use super::*;

const SAVED_STATE: &str = "$generator_saved_state";
const NEXT_STATE: &str = "$generator_next_state";
const CONTINUATION_PREFIX: &str = "_generator_continuation_";

pub(in crate::parser::generators) fn is_hidden_state(adt: &Adt) -> bool {
    adt.mode == Mode::Linear && adt.is_enum && adt.name.starts_with(CONTINUATION_PREFIX)
}

pub(in crate::parser::generators) struct Frame {
    pub(in crate::parser::generators) adt: Adt,
    pub(in crate::parser::generators) initial: Expr,
    pub(in crate::parser::generators) exhaust: Function,
    outer: Type,
    pub(in crate::parser::generators) state: Type,
}

impl Frame {
    pub(super) fn new(
        outer: Type,
        generics: &[Generic],
        slots: &[Slot],
        live: &[Vec<usize>],
        entry: BlockId,
        effects: &Effects,
        span: &Span,
    ) -> Self {
        let Type::Named(outer_name, args) = &outer else {
            unreachable!()
        };
        let state_name = format!("{CONTINUATION_PREFIX}{outer_name}");
        let state = Type::Named(state_name.clone(), args.clone());
        let mut variants = live
            .iter()
            .enumerate()
            .map(|(id, live)| Variant {
                name: variant_name(&state, id),
                fields: live
                    .iter()
                    .enumerate()
                    .map(|(field, &slot)| Field {
                        name: field.to_string(),
                        ty: slots[slot].ty.clone(),
                        modality: None,
                        temperature: None,
                    })
                    .collect(),
                named: false,
            })
            .collect::<Vec<_>>();
        variants.push(Variant {
            name: done_name(&state),
            fields: vec![],
            named: false,
        });
        let adt = Adt {
            name: state_name,
            mode: Mode::Linear,
            generics: generics.to_vec(),
            variants,
            is_enum: true,
            tile_width: None,
            span: span.clone(),
        };
        let initial = construct(
            &state,
            &variant_name(&state, entry),
            slots,
            &live[entry],
            span,
        );
        let exhaust = exhaust(&outer, &state, effects.clone(), span);
        Self {
            adt,
            initial,
            exhaust,
            outer,
            state,
        }
    }

    pub(super) fn state_at(
        &self,
        id: BlockId,
        slots: &[Slot],
        live: &[usize],
        span: &Span,
    ) -> Expr {
        construct(
            &self.state,
            &variant_name(&self.state, id),
            slots,
            live,
            span,
        )
    }

    pub(super) fn exchange(&self, next: Expr, span: &Span) -> Expr {
        expr(
            ExprKind::Call {
                callee: Box::new(name("replace", span)),
                types: vec![],
                args: vec![
                    argument(Pass::Inout, field(STATE, span)),
                    argument(Pass::Sink, next),
                ],
            },
            span,
        )
    }

    pub(super) fn discharge(&self, previous: Expr, span: &Span) -> Expr {
        receiver_call(
            outer_value(&self.outer, previous, span),
            Pass::Sink,
            GENERATOR_EXHAUST_METHOD,
            span,
        )
    }

    pub(super) fn next_method(
        &self,
        graph: Graph<'_>,
        slots: &[Slot],
        live: &[Vec<usize>],
        item_type: Type,
        effects: Effects,
        span: &Span,
    ) -> Function {
        let dispatch = Dispatch {
            slots,
            live,
            item_type: &item_type,
            span,
            linear: Some(self),
        };
        let mut arms = Vec::with_capacity(graph.blocks.len() + 1);
        for (pc, block) in graph.blocks.into_iter().enumerate() {
            let mut fields = Vec::with_capacity(live[pc].len());
            let mut statements = Vec::new();
            for (index, &id) in live[pc].iter().enumerate() {
                let slot = &slots[id];
                let restore = format!("$generator_saved_{id}");
                fields.push((
                    index.to_string(),
                    dispatch.pattern(PatternKind::Bind(restore.clone())),
                ));
                let mut assign = bind(&slot.name, slot.ty.clone(), name(&restore, span), span);
                if let Statement::Let { mutable, .. } = &mut assign {
                    *mutable = slot.mutable;
                }
                statements.push(assign);
            }
            statements.extend(block.statements);
            arms.push((
                variant_pattern(&self.state, &variant_name(&self.state, pc), fields, span),
                dispatch.block(statements, dispatch.exit(pc, block.exit)),
            ));
        }
        arms.push((
            variant_pattern(&self.state, &done_name(&self.state), vec![], span),
            dispatch.finish(none(span.clone())),
        ));
        let poll = expr(
            ExprKind::Match {
                value: Box::new(name(PC, span)),
                arms,
            },
            span,
        );
        let done = construct(&self.state, &done_name(&self.state), &[], &[], span);
        let pc = bind(PC, self.state.clone(), self.exchange(done, span), span);
        // The match consumes this iteration's continuation. The next
        // dispatch iteration takes a fresh owner from the frame.
        let following = bind(NEXT_STATE, self.state.clone(), poll, span);
        let advance = self.discharge(self.exchange(name(NEXT_STATE, span), span), span);
        let step = dispatch.block(vec![pc, following], advance);
        let body = expr(ExprKind::Loop(Box::new(step)), span);
        stepping_method(self.outer.clone(), item_type, effects, body, span)
    }
}

fn done_name(state: &Type) -> String {
    format!("{}_Done", state.name())
}

fn variant_name(state: &Type, pc: BlockId) -> String {
    format!("{}_Step_{pc}", state.name())
}

fn qualified_variant(state: &Type, variant: &str) -> String {
    format!("{}::{variant}", state.name())
}

fn construct(state: &Type, variant: &str, slots: &[Slot], live: &[usize], span: &Span) -> Expr {
    let Type::Named(_, args) = state else {
        unreachable!()
    };
    let callee = name(&qualified_variant(state, variant), span);
    if live.is_empty() && args.is_empty() {
        return callee;
    }
    expr(
        ExprKind::Call {
            callee: Box::new(callee),
            types: args.clone(),
            args: live
                .iter()
                .map(|&index| argument(Pass::Sink, name(&slots[index].name, span)))
                .collect(),
        },
        span,
    )
}

fn variant_pattern(
    state: &Type,
    variant: &str,
    fields: Vec<(String, Pattern)>,
    span: &Span,
) -> Pattern {
    pattern(
        PatternKind::Constructor {
            name: qualified_variant(state, variant),
            fields,
            named: false,
        },
        span,
    )
}

fn pattern(kind: PatternKind, span: &Span) -> Pattern {
    Pattern {
        kind,
        span: span.clone(),
        integer_kind: None,
        float_kind: None,
    }
}

fn argument(pass: Pass, value: Expr) -> Arg {
    Arg {
        pass,
        explicit: true,
        expr: value,
        projections: vec![],
    }
}

fn outer_value(outer: &Type, state: Expr, span: &Span) -> Expr {
    expr(
        ExprKind::Struct {
            name: outer.name().to_owned(),
            fields: vec![(STATE.into(), state)],
        },
        span,
    )
}

fn exhaust(outer: &Type, state: &Type, effects: Effects, span: &Span) -> Function {
    let saved = Statement::Let {
        pat: pattern(
            PatternKind::Constructor {
                name: outer.name().to_owned(),
                fields: vec![(
                    STATE.into(),
                    pattern(PatternKind::Bind(SAVED_STATE.into()), span),
                )],
                named: true,
            },
            span,
        ),
        ty: outer.clone(),
        value: name(RECEIVER, span),
        mutable: false,
    };
    // A successful step exchanges the idle variant. The other arm still
    // consumes a supplied continuation through the ordinary drain path.
    let active = outer_value(outer, name(SAVED_STATE, span), span);
    let finish = expr(
        ExprKind::Match {
            value: Box::new(name(SAVED_STATE, span)),
            arms: vec![
                (
                    variant_pattern(state, &done_name(state), vec![], span),
                    expr(ExprKind::Tuple(vec![]), span),
                ),
                (
                    pattern(PatternKind::Bind(SAVED_STATE.into()), span),
                    receiver_call(active, Pass::Sink, "drain", span),
                ),
            ],
        },
        span,
    );
    let body = expr(
        ExprKind::Block {
            statements: vec![saved],
            tail: Some(Box::new(finish)),
        },
        span,
    );
    consuming_method(GENERATOR_EXHAUST_METHOD, outer.clone(), effects, body, span)
}
