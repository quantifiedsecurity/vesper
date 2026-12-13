//! Checker rules for region operations (design §15.2). This file is a child
//! module of `check.rs` so that it types operands with the checker's own
//! ownership and capability machinery; the rules are documented on
//! [`crate::regions`].
use super::*;
use crate::regions::{self, REGION_EFFECT};

impl Checker<'_> {
    fn has_linear_region_payload(&self, ty: &Type, cap: &str) -> bool {
        if let Some((label, payload)) = regions::payload_parts(ty)
            && label == cap
            && self.mode(payload) == Mode::Linear
        {
            return true;
        }
        match ty {
            Type::Tuple(items) | Type::Named(_, items) => {
                items.iter().any(|t| self.has_linear_region_payload(t, cap))
            }
            _ => false,
        }
    }
    pub(super) fn region_deref(&mut self, operand: &Expr, env: &mut Env, span: Span) -> Type {
        let boxed = self.expr(operand, env, Usage::Borrow(Pass::In));
        let Some((label, payload)) = regions::box_parts(&boxed) else {
            if boxed != Type::Infer {
                self.error(
                    "E0798",
                    "dereference requires a RegionBox",
                    operand.span.clone(),
                );
            }
            return Type::Infer;
        };
        let Some(effect) = self.region_capability(label) else {
            self.error("E0401", "the region box's capability is not in scope", span);
            return Type::Infer;
        };
        if self.mode(payload) != Mode::Copy {
            self.error(
                "E0793",
                "dereference requires a copy region payload",
                operand.span.clone(),
            );
        }
        self.require_effect(&effect, env, span);
        payload.clone()
    }

    /// The built-in region capability a source label names, if any.
    pub(super) fn region_capability(&self, label: &str) -> Option<Effect> {
        if !crate::regions::active(self.world) {
            return None;
        }
        let target = self
            .cap_aliases
            .get(label)
            .map(String::as_str)
            .unwrap_or(label);
        self.caps
            .iter()
            .rev()
            .chain(self.allowed.instances.iter())
            .find(|e| e.label.as_deref() == Some(target))
            .filter(|e| e.name == REGION_EFFECT)
            .cloned()
    }

    /// Rewrites source region labels in an annotation to capabilities.
    pub(super) fn region_annotation(&self, ty: &Type) -> Type {
        if !crate::regions::active(self.world) {
            return ty.clone();
        }
        regions::normalize(ty, &self.cap_aliases)
    }

    /// [T-RegionAlloc] and the access rules: types `r.op(args)`.
    pub(super) fn region_op(
        &mut self,
        effect: &Effect,
        op: &str,
        args: &[Arg],
        env: &mut Env,
        span: Span,
        expected: &Type,
    ) -> Type {
        let Some(cap) = effect.label.clone() else {
            return Type::Infer;
        };
        let arity = match op {
            regions::CHECKPOINT_OPERATION | regions::USED_OPERATION => 0,
            regions::SLICE_OPERATION | regions::SLOTS_OPERATION => args.len().max(1),
            regions::BOX_OPERATION
            | regions::REF_OPERATION
            | regions::LEN_OPERATION
            | regions::GET_OPERATION
            | crate::regions::TAKE_OPERATION
            | regions::REWIND_OPERATION
            | regions::COMMIT_OPERATION => 1,
            regions::SET_OPERATION
            | regions::AT_OPERATION
            | regions::KEY_OPERATION
            | regions::LOOKUP_OPERATION
            | regions::REMOVE_OPERATION => 2,
            regions::INSERT_OPERATION => 3,
            _ => usize::MAX,
        };
        if args.len() != arity {
            let message = if arity == usize::MAX {
                format!("unknown region operation '{op}'")
            } else {
                format!(
                    "region operation '{op}' expects {arity} argument{}, found {}",
                    if arity == 1 { "" } else { "s" },
                    args.len()
                )
            };
            self.diagnostics
                .push(
                    Diagnostic::new("E0790", message, span.clone()).with_help(format!(
                        "region operations: {}",
                        regions::OPERATIONS.join(", ")
                    )),
                );
            for a in args {
                self.expr(&a.expr, env, Usage::Own);
            }
            return Type::Infer;
        }
        for a in args {
            if a.explicit && a.pass == Pass::Inout {
                self.error(
                    "E0308",
                    "region operations do not take inout arguments",
                    a.expr.span.clone(),
                );
            }
        }
        let result = match op {
            op if regions::allocation_type(op).is_some() => {
                let hint = regions::payload_parts(expected)
                    .map(|(_, p)| match p {
                        Type::Tuple(items)
                            if args.len() > 1
                                && items.len() == args.len()
                                && self.mode(p) != Mode::Copy =>
                        {
                            items[0].clone()
                        }
                        _ => p.clone(),
                    })
                    .unwrap_or(Type::Infer);
                let actual = self.expr_expected(&args[0].expr, env, Usage::Own, &hint);
                if !args[0].explicit {
                    self.record_place_marker(&args[0].expr, &span, Pass::Sink, &actual, env);
                }
                if hint != Type::Infer {
                    self.expect_type(&hint, &actual, args[0].expr.span.clone());
                }
                let payload = if hint == Type::Infer {
                    crate::numeric::default_type(&actual)
                } else {
                    refine_annotation(&hint, &actual)
                };
                if unresolved(&payload) || payload.name() == "Never" {
                    self.error(
                        "E0208",
                        "cannot infer the type of a region payload; add a type annotation",
                        args[0].expr.span.clone(),
                    );
                }
                for arg in &args[1..] {
                    let item = self.expr_expected(&arg.expr, env, Usage::Own, &payload);
                    self.expect_type(&payload, &item, arg.expr.span.clone());
                    if !arg.explicit {
                        self.record_place_marker(&arg.expr, &span, Pass::Sink, &item, env);
                    }
                }
                // Keep the arity in the type of the unique handle. A single
                // take transfers the entire product, and the ordinary tuple
                // exhaustion rules then account for each element separately.
                let payload = if args.len() > 1 && self.mode(&payload) != Mode::Copy {
                    Type::Tuple(vec![payload; args.len()])
                } else {
                    payload
                };
                let name = regions::allocation_type(op).expect("allocation operation");
                Type::Named(name.into(), vec![regions::region_row(&cap), payload])
            }
            regions::GET_OPERATION
            | regions::SET_OPERATION
            | regions::AT_OPERATION
            | regions::KEY_OPERATION
            | regions::INSERT_OPERATION
            | regions::LOOKUP_OPERATION
            | regions::REMOVE_OPERATION
            | regions::LEN_OPERATION
            | crate::regions::TAKE_OPERATION => {
                let usage = if op == crate::regions::TAKE_OPERATION {
                    Usage::Own
                } else {
                    Usage::Borrow(Pass::In)
                };
                let boxed = self.expr(&args[0].expr, env, usage);
                if op == crate::regions::TAKE_OPERATION && !args[0].explicit {
                    self.record_place_marker(&args[0].expr, &span, Pass::Sink, &boxed, env);
                }
                let Some((label, payload)) = regions::payload_parts(&boxed) else {
                    if boxed != Type::Infer {
                        self.error(
                            "E0798",
                            format!(
                                "region operation '{op}' expects region storage, found {}",
                                regions::display(&boxed)
                            ),
                            args[0].expr.span.clone(),
                        );
                    }
                    for a in &args[1..] {
                        self.expr(&a.expr, env, Usage::Own);
                    }
                    self.require_effect(effect, env, span);
                    return Type::Infer;
                };
                let payload = payload.clone();
                if matches!(
                    op,
                    regions::KEY_OPERATION
                        | regions::INSERT_OPERATION
                        | regions::LOOKUP_OPERATION
                        | regions::REMOVE_OPERATION
                ) && boxed.name() != regions::ARENA_TYPE
                {
                    self.error("E0798", "expected a SlotArena", args[0].expr.span.clone());
                }
                if matches!(op, regions::AT_OPERATION | regions::LEN_OPERATION)
                    && !regions::collection(boxed.name())
                {
                    self.error(
                        "E0798",
                        "expected a RegionSlice or SlotArena",
                        args[0].expr.span.clone(),
                    );
                }
                if label != cap {
                    self.diagnostics.push(
                        Diagnostic::new(
                            "E0792",
                            format!(
                                "this box belongs to {}, not to the region whose capability performs '{op}'",
                                regions::display(&regions::region_row(label))
                            ),
                            args[0].expr.span.clone(),
                        )
                        .with_help("access a box through the capability of the region that allocated it"),
                    );
                }
                let mode = self.mode(&payload);
                match op {
                    regions::GET_OPERATION
                    | regions::SET_OPERATION
                    | regions::AT_OPERATION
                    | regions::KEY_OPERATION
                    | regions::LOOKUP_OPERATION
                    | regions::REMOVE_OPERATION
                    | regions::INSERT_OPERATION
                        if mode != Mode::Copy =>
                    {
                        self.diagnostics.push(
                            Diagnostic::new(
                                "E0793",
                                format!(
                                    "'{op}' needs a copy payload, but {} is {mode:?}",
                                    regions::display(&payload)
                                ),
                                args[0].expr.span.clone(),
                            )
                            .with_help("move an affine or linear payload out with take"),
                        );
                    }
                    crate::regions::TAKE_OPERATION if mode == Mode::Copy => {
                        self.diagnostics.push(
                            Diagnostic::new(
                                "E0794",
                                format!(
                                    "'take' moves out of a unique box, but {} is copy and its box may be aliased",
                                    regions::display(&payload)
                                ),
                                args[0].expr.span.clone(),
                            )
                            .with_help("read a copy payload with get"),
                        );
                    }
                    _ => {}
                }
                match op {
                    regions::AT_OPERATION
                    | regions::KEY_OPERATION
                    | regions::LOOKUP_OPERATION
                    | regions::INSERT_OPERATION
                    | regions::REMOVE_OPERATION => {
                        let key =
                            Type::Named(regions::NODE_TYPE.into(), vec![regions::region_row(&cap)]);
                        let index_ty = if matches!(
                            op,
                            regions::LOOKUP_OPERATION | regions::REMOVE_OPERATION
                        ) {
                            key.clone()
                        } else {
                            Type::named("u64")
                        };
                        let index = self.expr_expected(&args[1].expr, env, Usage::Own, &index_ty);
                        self.expect_type(&index_ty, &index, args[1].expr.span.clone());
                        match op {
                            regions::INSERT_OPERATION => {
                                let item =
                                    self.expr_expected(&args[2].expr, env, Usage::Own, &payload);
                                self.expect_type(&payload, &item, args[2].expr.span.clone());
                                key
                            }
                            regions::KEY_OPERATION => key,
                            regions::REMOVE_OPERATION => payload,
                            _ => Type::Named(
                                regions::REF_TYPE.into(),
                                vec![regions::region_row(&cap), payload],
                            ),
                        }
                    }
                    regions::LEN_OPERATION => Type::named("u64"),
                    regions::SET_OPERATION => {
                        let value = self.expr_expected(&args[1].expr, env, Usage::Own, &payload);
                        self.expect_type(&payload, &value, args[1].expr.span.clone());
                        Type::unit()
                    }
                    _ => payload,
                }
            }
            regions::CHECKPOINT_OPERATION => regions::watermark_type(&cap),
            regions::REWIND_OPERATION | regions::COMMIT_OPERATION => {
                let mark = self.expr(&args[0].expr, env, Usage::Own);
                if !args[0].explicit {
                    self.record_place_marker(&args[0].expr, &span, Pass::Sink, &mark, env);
                }
                match regions::watermark_label(&mark) {
                    Some(l) if l == cap => {}
                    Some(l) => self.diagnostics.push(Diagnostic::new(
                        "E0792",
                        format!(
                            "this watermark belongs to {}, not to the region performing '{op}'",
                            regions::display(&regions::region_row(l))
                        ),
                        args[0].expr.span.clone(),
                    )),
                    None if mark != Type::Infer => self.error(
                        "E0798",
                        format!(
                            "region operation '{op}' expects a Watermark, found {}",
                            regions::display(&mark)
                        ),
                        args[0].expr.span.clone(),
                    ),
                    None => {}
                }
                if op == regions::REWIND_OPERATION {
                    let live = env
                        .bindings
                        .iter()
                        .filter(|(_, b)| !b.moved.iter().any(Vec::is_empty))
                        .filter(|(_, b)| self.has_linear_region_payload(&b.ty, &cap))
                        .map(|(n, b)| (n.clone(), b.span.clone()))
                        .collect::<Vec<_>>();
                    #[cfg(test)]
                    regions::proof::record_owners(
                        &span,
                        &cap,
                        env.bindings
                            .iter()
                            .map(|(n, b)| (n.as_str(), &b.ty, b.moved.as_slice())),
                        |ty| self.world.mode_reference(ty, &self.bounds) == Mode::Linear,
                        !live.is_empty(),
                    );
                    for (name, at) in live {
                        self.diagnostics.push(
                            Diagnostic::new(
                                "E0795",
                                format!(
                                    "cannot rewind while the linear region payload '{name}' is live"
                                ),
                                span.clone(),
                            )
                            .with_related(at, "linear box bound here")
                            .with_help("take and consume the linear payload before rewinding"),
                        );
                    }
                }
                Type::unit()
            }
            _ => Type::named("u64"),
        };
        self.require_effect(effect, env, span);
        result
    }

    /// Region-block handling inside [`Checker::handle`]: `Some(capacity)`
    /// for a parser-produced region block, an error for a hand-written
    /// handler of the built-in effect.
    pub(super) fn region_block(
        &mut self,
        effect: &Effect,
        ret: &Clause,
        span: Span,
    ) -> Result<Option<usize>, ()> {
        if effect.name != REGION_EFFECT || !crate::regions::active(self.world) {
            return Ok(None);
        }
        match regions::block_capacity(effect, ret) {
            Some(capacity) => Ok(Some(capacity)),
            None => {
                self.diagnostics.push(
                    Diagnostic::new(
                        "E0797",
                        "the built-in Region effect cannot be handled by hand",
                        span,
                    )
                    .with_help("open a lexical region with `region r { ... }`"),
                );
                Err(())
            }
        }
    }
}
