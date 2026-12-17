//! Lower generator bodies to ordinary constructors and methods.
mod flow;
use super::{GENERATOR_KEYWORD, K, Parser, RecordFields};
use crate::ast::*;
use std::collections::{BTreeMap, BTreeSet};

const GEN: &str = "gen";
const YIELD: &str = "yield";
const FROM: &str = "from";
const YIELD_MARKER: &str = "$generator_yield";
const DELEGATE_MARKER: &str = "$generator_yield_from";
const BORROW_DELEGATE_MARKER: &str = "$generator_yield_from_borrowed";
const YIELD_CONTEXT_DIAGNOSTIC: &str = "E0222";
const RECEIVER: &str = "$generator_self";
const STATE: &str = GENERATOR_STATE_FIELD;
const PC: &str = "$generator_pc";
const BODY_RESULT: &str = "$generator_body_result";
const ITEM: &str = "$generator_item";
const DONE: i128 = -1;
const OPTION_NONE: &str = "Option::None";
const OPTION_SOME: &str = "Option::Some";
pub(super) const INLINE_PREFIX: &str = "_generator_inline_";
const FRAME_PREFIX: &str = "_generator_";

#[derive(Default)]
pub(super) struct FunctionResults {
    pub(super) known: BTreeMap<String, Type>,
    constructors: BTreeMap<String, ConstructorSignature>,
    frame_parameters: BTreeMap<String, Vec<String>>,
}

struct ConstructorSignature {
    variables: Vec<String>,
    parameters: Vec<Type>,
    result: Type,
}

impl FunctionResults {
    fn method(&self, receiver: &Type, method: &str) -> Option<Type> {
        let Type::Named(name, arguments) = receiver else {
            return None;
        };
        let result = self.known.get(&format!("{name}::{method}"))?;
        let Some(parameters) = self.frame_parameters.get(name) else {
            return Some(result.clone());
        };
        (parameters.len() == arguments.len()).then(|| {
            let bindings = parameters
                .iter()
                .cloned()
                .zip(arguments.iter().cloned())
                .collect();
            substitute(result, &bindings)
        })
    }

    fn call(
        &self,
        name: &str,
        explicit: &[Type],
        args: &[Arg],
        estimate: impl Fn(&Expr) -> Type,
    ) -> Option<Type> {
        let Some(ConstructorSignature {
            variables,
            parameters,
            result,
        }) = self.constructors.get(name)
        else {
            return self.known.get(name).cloned();
        };
        if args.len() != parameters.len() {
            return None;
        }
        let bindings = if explicit.is_empty() {
            let mut bindings = BTreeMap::new();
            let mut defaults = BTreeMap::new();
            for (parameter, argument) in parameters.iter().zip(args) {
                match argument.expr.kind {
                    ExprKind::Literal(Literal::Int(n)) => bind_constructor_type(
                        parameter,
                        &vesper_core::numeric::default_type(&Type::IntLiteral(n)),
                        variables,
                        &mut defaults,
                    ),
                    _ => bind_constructor_type(
                        parameter,
                        &estimate(&argument.expr),
                        variables,
                        &mut bindings,
                    ),
                }
            }
            for (parameter, default) in defaults {
                bindings.entry(parameter).or_insert(default);
            }
            if bindings.len() != variables.len() {
                return None;
            }
            bindings
        } else {
            if explicit.len() != variables.len() {
                return None;
            }
            variables
                .iter()
                .cloned()
                .zip(explicit.iter().cloned())
                .collect()
        };
        Some(substitute(result, &bindings))
    }
}

fn bind_constructor_type(
    formal: &Type,
    actual: &Type,
    variables: &[String],
    bindings: &mut BTreeMap<String, Type>,
) {
    let (formals, actuals) = match (formal, actual) {
        (_, Type::Infer) => return,
        (Type::Named(name, args), _) if args.is_empty() && variables.contains(name) => {
            bindings
                .entry(name.clone())
                .or_insert_with(|| actual.clone());
            return;
        }
        (Type::Named(f, fs), Type::Named(a, args)) if f == a => (fs, args),
        (Type::Tuple(fs), Type::Tuple(args)) => (fs, args),
        _ => return,
    };
    if formals.len() == actuals.len() {
        for (formal, actual) in formals.iter().zip(actuals) {
            bind_constructor_type(formal, actual, variables, bindings);
        }
    }
}

pub(super) fn is_generated_adt(adt: &Adt) -> bool {
    flow::is_hidden_state(adt)
        || adt.variants.iter().any(|variant| {
            variant
                .fields
                .iter()
                .any(|field| field.name == GENERATOR_STATE_FIELD)
        })
}

struct GeneratorBody {
    mode: Mode,
    effects: Effects,
    body: Expr,
    suspensions: usize,
    mode_span: Span,
}

fn inline_follower(token: K) -> bool {
    matches!(token, K::Arrow | K::Eff | K::LBrace)
}

pub(super) fn has_inline_generators(source: &str, tokens: &[crate::lexer::Token]) -> bool {
    if !source.contains(GEN) {
        return false;
    }
    let mut previous_was_gen = false;
    for token in tokens.iter().filter(|token| !token.kind.trivia()) {
        if previous_was_gen && inline_follower(token.kind) {
            return true;
        }
        previous_was_gen = token.kind == K::Lower && &source[token.span.clone()] == GEN;
    }
    false
}

impl Parser<'_> {
    pub(super) fn bind_generator_parameters(&mut self, params: &[Param]) {
        for param in params {
            if self.capture_types {
                self.bound_values.insert_typed(
                    param.name.clone(),
                    super::scope::Capture {
                        ty: param.ty.clone(),
                        pass: param.pass,
                        span: param.span.clone(),
                        mutable: false,
                    },
                );
            } else {
                self.bound_values.insert(param.name.clone());
            }
        }
    }

    pub(super) fn bind_generator_local(
        &mut self,
        pat: &Pattern,
        ty: &Type,
        value: &Expr,
        mutable: bool,
    ) {
        if self.capture_types
            && let PatternKind::Bind(name) = &pat.kind
        {
            let ty = if *ty == Type::Infer {
                flow::estimate_type(
                    value,
                    &|name| {
                        self.bound_values
                            .capture(name)
                            .flatten()
                            .map(|capture| capture.ty.clone())
                    },
                    &self.function_results,
                    &self.record_fields,
                )
            } else {
                ty.clone()
            };
            self.bound_values.insert_typed(
                name.clone(),
                super::scope::Capture {
                    ty,
                    pass: Pass::Sink,
                    span: pat.span.clone(),
                    mutable,
                },
            );
        } else {
            super::pattern_bindings(pat, &mut self.bound_values);
        }
    }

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

    pub(super) fn at_inherent_generator(&self) -> bool {
        self.at_generator_item(usize::from(self.at_word(0, "pub")))
    }

    pub(super) fn at_generator_expression(&self) -> bool {
        let head = usize::from(matches!(self.kind(), K::Copy | K::Affine | K::Linear));
        self.at_word(head, GEN)
            && inline_follower(self.nth(head + 1))
            && !(self.no_struct && self.nth(head + 1) == K::LBrace)
    }

    fn generator_body(&mut self, mode: Mode, effects: Effects, mode_span: Span) -> GeneratorBody {
        let outer = self.generator_suspensions.replace(0);
        let body = self.block();
        let suspensions = std::mem::replace(&mut self.generator_suspensions, outer)
            .expect("generator body retains its suspension scope");
        GeneratorBody {
            mode,
            effects,
            body,
            suspensions,
            mode_span,
        }
    }

    pub(super) fn inline_generator(&mut self) -> Expr {
        let mode_span = self.span();
        let start = self.start();
        let mode = self.mode().unwrap_or(Mode::Affine);
        self.generator_keyword();
        if self.core_cst && mode == Mode::Copy {
            self.reject_copy_generator(mode_span.clone());
        }
        let result = if self.eat(K::Arrow) {
            self.ty()
        } else {
            Type::Infer
        };
        let effects = self.effects();
        let mut generator = self.generator_body(mode, effects, mode_span);
        let span = start..self.end();
        if self.surface || self.core_cst {
            return expr(
                ExprKind::Closure {
                    params: vec![],
                    mode: Some(mode),
                    result,
                    effects: generator.effects,
                    infer_effects: false,
                    body: Box::new(generator.body),
                },
                &span,
            );
        }

        let mut params = Vec::new();
        let mut arguments = Vec::new();
        let mut mutable_captures = Vec::new();
        for binding in free_names(&generator.body) {
            let Some(capture) = self
                .bound_values
                .capture(&binding)
                .map(|value| value.cloned())
            else {
                continue;
            };
            let Some(capture) = capture.filter(|capture| capture.ty != Type::Infer) else {
                self.diagnostic(Diagnostic::new(
                    "E0200",
                    format!("add a type annotation to the captured binding `{binding}`"),
                    span.clone(),
                ));
                return expr(ExprKind::Tuple(vec![]), &span);
            };
            if capture.mutable {
                let mut init = bind(&binding, capture.ty.clone(), name(&binding, &span), &span);
                if let Statement::Let { mutable, .. } = &mut init {
                    *mutable = true;
                }
                mutable_captures.push(init);
            }
            // Reserve the first synthetic keys at this constructor's start
            // for its arguments. Their positions must not depend on the
            // number of frame nodes emitted by a nested generator.
            self.generator_nodes += 1;
            let arg_span = span.start..self.source.len() + arguments.len() + 1;
            arguments.push(Arg {
                pass: capture.pass,
                explicit: true,
                expr: name(&binding, &arg_span),
                projections: vec![],
            });
            params.push(Param {
                name: binding,
                pass: capture.pass,
                projections: vec![],
                projection_passes: vec![],
                ty: capture.ty,
                span: capture.span,
            });
        }
        if let ExprKind::Block { statements, .. } = &mut generator.body.kind {
            statements.splice(..0, mutable_captures);
        }
        let mut constructor_name = format!("{INLINE_PREFIX}{start}");
        while self.bound_values.contains(&constructor_name) {
            constructor_name.push('_');
        }
        let constructor = self.lower_generator(
            Function {
                name: constructor_name.clone(),
                fip: false,
                generics: self.inline_generics.clone(),
                params,
                result,
                effects: Effects::default(),
                body: None,
                span: span.clone(),
            },
            generator,
            None,
            &[],
        );
        self.function_results
            .known
            .insert(constructor_name.clone(), constructor.result.clone());
        self.extra_items.push(Item::Function(Box::new(constructor)));
        let callee = name(&constructor_name, &self.generator_span(&span));
        expr(
            ExprKind::Call {
                callee: Box::new(callee),
                types: frame_arguments(&self.inline_generics),
                args: arguments,
            },
            &span,
        )
    }

    fn generator_span(&mut self, origin: &Span) -> Span {
        self.generator_nodes += 1;
        origin.start..self.source.len() + self.generator_nodes
    }

    pub(super) fn at_yield(&self) -> bool {
        self.at_word(0, YIELD)
            && !matches!(self.nth(1), K::Dot | K::ColonColon | K::Eq)
            && (!matches!(self.nth(1), K::LParen | K::LBracket)
                || self.tokens[self.index(1)].span.start != self.span().end)
            && (!self.bound_values.contains(YIELD)
                || self.generator_suspensions.is_some()
                    && matches!(self.nth(1), K::LParen | K::LBracket)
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
        let marker = if delegate {
            self.generator_keyword();
            if self.eat(K::Inout) {
                BORROW_DELEGATE_MARKER
            } else {
                DELEGATE_MARKER
            }
        } else {
            YIELD_MARKER
        };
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
                YIELD_CONTEXT_DIAGNOSTIC,
                "`yield` is only allowed in a generator body outside closures and handlers",
                span.clone(),
            )),
            Some(suspensions) => *suspensions += 1,
        }
        Expr {
            kind: ExprKind::Unary(marker.into(), Box::new(value)),
            span,
        }
    }

    pub(super) fn generator_function(
        &mut self,
        start: usize,
        owner: Option<(&Type, &[Generic])>,
    ) -> Function {
        let mode_span = self.span();
        let mode = self.mode().unwrap_or(Mode::Affine);
        self.generator_keyword();
        if self.core_cst && mode == Mode::Copy {
            self.reject_copy_generator(mode_span.clone());
        }
        let old_rows = self.row_names.clone();
        let old_values = self.bound_values.mark();
        let bound_start = self.trait_bounds.len();
        let mut header = self.function_header_with_default(Type::Infer);
        let bounds = self.trait_bounds[bound_start..].to_vec();
        if let Some((owner, _)) = owner
            && let Some(receiver) = header.params.first_mut()
            && receiver.name == "self"
            && (receiver.ty == Type::Infer || receiver.ty.name() == "Self")
        {
            receiver.ty = owner.clone();
            self.bind_generator_parameters(std::slice::from_ref(receiver));
        }
        let outer = self.inline_generics.len();
        if let Some((_, generics)) = owner {
            self.inline_generics.extend_from_slice(generics);
        }
        self.inline_generics.extend_from_slice(&header.generics);
        let generator = self.generator_body(mode, header.effects, mode_span);
        self.inline_generics.truncate(outer);
        self.row_names = old_rows;
        self.bound_values.restore(old_values);
        let span = start..self.end();

        let constructor = Function {
            name: header.name,
            fip: false,
            generics: header.generics,
            params: header.params,
            result: header.result,
            effects: Effects::default(),
            body: None,
            span: span.clone(),
        };
        if !self.surface
            && !self.core_cst
            && self.diagnostics.iter().any(|diagnostic| {
                diagnostic.code == YIELD_CONTEXT_DIAGNOSTIC
                    && span.start <= diagnostic.span.start
                    && diagnostic.span.end <= span.end
            })
        {
            return constructor;
        }
        self.lower_generator(constructor, generator, owner, &bounds)
    }

    fn reject_copy_generator(&mut self, span: Span) {
        self.diagnostic(Diagnostic::new(
            "E0002",
            "a generator must be affine or linear",
            span,
        ));
    }

    fn lower_generator(
        &mut self,
        mut constructor: Function,
        generator: GeneratorBody,
        owner: Option<(&Type, &[Generic])>,
        bounds: &[TraitBoundSyntax],
    ) -> Function {
        let GeneratorBody {
            mode,
            effects,
            body,
            suspensions,
            mode_span,
        } = generator;
        let span = constructor.span.clone();
        if mode == Mode::Copy {
            if !self.core_cst {
                self.reject_copy_generator(mode_span);
            }
            return constructor;
        }
        if self.surface {
            constructor.body = Some(body);
            return constructor;
        }
        if self.core_cst {
            for param in &constructor.params {
                if param.pass == Pass::Inout || is_view(&param.ty) || !param.projections.is_empty()
                {
                    break;
                }
                if param.ty == Type::Infer {
                    self.diagnostic(Diagnostic::new(
                        "E0002",
                        "this generator parameter requires a known type and supported capture mode",
                        param.span.clone(),
                    ));
                    break;
                }
            }
            constructor.body = Some(body);
            return constructor;
        }
        if constructor.result == Type::Infer {
            match flow::infer_item_type(
                body.clone(),
                &constructor.params,
                &self.function_results,
                &self.record_fields,
            ) {
                Ok(ty) => constructor.result = ty,
                Err(diagnostic) => {
                    self.diagnostic(diagnostic);
                    return constructor;
                }
            }
        }
        if owner.is_some_and(|(_, generics)| !generics.is_empty()) {
            self.diagnostic(Diagnostic::new(
                "E0002",
                "generator methods on generic receivers require generic implementation lowering",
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
            if param.ty == Type::Infer {
                self.diagnostic(Diagnostic::new(
                    "E0002",
                    "this generator parameter requires a known type and supported capture mode",
                    param.span.clone(),
                ));
                return constructor;
            }
        }

        let item_type = constructor.result.clone();
        // Pact type identifiers require ASCII identifier characters. Type
        // declarations in source start uppercase, which keeps this private.
        let mut state_name = match owner {
            Some((owner, _)) => {
                let owner = owner.name();
                let identifier = owner
                    .bytes()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>();
                format!(
                    "{FRAME_PREFIX}method_frame_{identifier}_{}",
                    constructor.name
                )
            }
            None => frame_name(&constructor.name),
        };
        while self.bound_values.contains(&state_name) {
            state_name.push('_');
        }
        let state_type = Type::Named(state_name.clone(), frame_arguments(&constructor.generics));
        // Copy captures can stay in frame fields even when the stream itself is linear.
        let straight = if constructor.params.iter().all(|p| {
            is_direct_generator_capture(&p.ty, &constructor.generics, &self.record_fields)
                || is_copy_generator_capture(&p.ty, &constructor.generics)
        }) {
            split_steps(body.clone(), suspensions)
                .and_then(|mut steps| plan_slots(&mut steps).ok().map(|slots| (steps, slots)))
        } else {
            None
        };
        let straight_captures = straight.is_some();
        let lowered = if let Some((steps, slots)) = straight {
            let next = next_method(
                state_type.clone(),
                &constructor.params,
                item_type,
                effects,
                steps,
                &slots,
                &span,
            );
            Ok(flow::Lowered {
                entry: 0,
                slots,
                next,
                linear: None,
            })
        } else {
            flow::lower(
                flow::Header {
                    state_type: state_type.clone(),
                    params: &constructor.params,
                    generics: &constructor.generics,
                    item_type,
                    effects,
                    mode,
                    span: &span,
                },
                body,
                &self.function_results,
                &self.record_fields,
            )
        };
        let flow::Lowered {
            entry,
            slots,
            next,
            linear,
        } = match lowered {
            Ok(lowered) => lowered,
            Err(diagnostic) => {
                self.diagnostic(diagnostic);
                return constructor;
            }
        };
        let frame_params = if linear.is_some() {
            &[][..]
        } else {
            &constructor.params
        };
        let (mut adt, mut initial) = state(
            &state_name,
            mode,
            frame_params,
            &slots,
            entry,
            &span,
            |ty| {
                straight_captures
                    || is_direct_generator_capture(ty, &constructor.generics, &self.record_fields)
            },
        );
        adt.generics = constructor.generics.clone();
        self.function_results
            .known
            .insert(format!("{state_name}::{}", next.name), next.result.clone());
        if !constructor.generics.is_empty() {
            let variables: Vec<_> = constructor
                .generics
                .iter()
                .map(|g| g.name.clone())
                .collect();
            self.function_results
                .frame_parameters
                .insert(state_name.clone(), variables.clone());
            if owner.is_none() {
                self.function_results.constructors.insert(
                    constructor.name.clone(),
                    ConstructorSignature {
                        variables,
                        parameters: constructor.params.iter().map(|p| p.ty.clone()).collect(),
                        result: state_type.clone(),
                    },
                );
            }
        }
        let mut methods = vec![next];
        let mut conformances = Vec::new();
        if mode == Mode::Linear {
            if !known_linear_item(
                &constructor.result,
                &constructor.generics,
                &self.record_fields,
            ) {
                methods.push(drain_method(
                    state_type.clone(),
                    methods[0].effects.clone(),
                    &span,
                ));
            }
            if let Some(linear) = linear {
                adt.variants[0].fields[0].ty = linear.state;
                let ExprKind::Struct { fields, .. } = &mut initial.kind else {
                    unreachable!()
                };
                fields[0].1 = linear.initial;
                methods.push(linear.exhaust);
                self.extra_items.push(Item::Adt(linear.adt));
            } else {
                methods.push(exhaust_method(&adt, state_type.clone(), &span));
            }
        } else {
            conformances =
                stream_conformances(&state_type, &constructor.generics, &methods[0], &span);
            if owner.is_none()
                && self.source.contains("try_next")
                && let Some(instance) = conformances
                    .iter()
                    .find(|instance| instance.trait_ref.name == "TryStream")
            {
                // Stage 2 dispatches this qualified stream call through the frame.
                methods.push(instance.methods[0].clone());
            }
        }
        // The user body executes inside next. Each generated entry point
        // must carry the evidence originally available on the constructor.
        for bound in bounds {
            self.trait_bounds
                .extend(methods.iter().map(|method| TraitBoundSyntax {
                    owner: format!("{state_name}::{}", method.name),
                    ..bound.clone()
                }));
            for conformance in &mut conformances {
                conformance.where_clauses.push(WhereClause {
                    ty: Type::named(&bound.param),
                    trait_ref: bound.trait_ref.clone(),
                    span: bound.span.clone(),
                });
            }
        }
        // Checked types, calls and moves use expression spans as keys. Keep
        // user expression locations and give each generated expression its
        // own key, anchored to this declaration after package assembly.
        // An inline constructor call and its generated frame share the
        // same start offset. Allocate their ends from one sequence so the
        // type of a frame slot cannot shadow the callee during discovery.
        let mut next = self.source.len() + self.generator_nodes;
        let mut mark = |node: &mut Expr| {
            generator_patterns(&mut node.kind, &span, &mut next);
            if node.span == span {
                next += 1;
                node.span = span.start..next;
            }
        };
        super::walk_exprs(&mut initial, &mut mark);
        for method in &mut methods {
            super::function_exprs(method, &mut mark);
        }
        for conformance in &mut conformances {
            for method in &mut conformance.methods {
                super::function_exprs(method, &mut mark);
            }
        }
        self.generator_nodes = next - self.source.len();
        constructor.result = state_type.clone();
        constructor.body = Some(initial);
        if mode == Mode::Linear {
            self.function_results.known.insert(
                format!("{state_name}::{GENERATOR_EXHAUST_METHOD}"),
                Type::unit(),
            );
        }
        self.extra_items.push(Item::Adt(adt));
        self.extra_items.push(Item::Impl {
            ty: state_type,
            generics: constructor.generics.clone(),
            methods,
        });
        self.extra_items
            .extend(conformances.into_iter().map(Item::Conformance));
        constructor
    }
}

fn frame_arguments(generics: &[Generic]) -> Vec<Type> {
    generics
        .iter()
        .map(|generic| {
            if generic.row {
                Type::Row(Effects {
                    instances: vec![],
                    tail: Some(generic.name.clone()),
                })
            } else {
                Type::named(&generic.name)
            }
        })
        .collect()
}

fn frame_name(constructor: &str) -> String {
    format!("{FRAME_PREFIX}frame_{constructor}")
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

fn is_direct_generator_capture(ty: &Type, generics: &[Generic], records: &RecordFields) -> bool {
    match ty {
        Type::Named(name, args) if args.is_empty() => {
            vesper_core::numeric::is_scalar_name(name)
                || (!generics.iter().any(|generic| generic.name == *name)
                    && records.get(name).is_some_and(|record| {
                        record.mode == Mode::Copy
                            && record.fields.is_empty()
                            && record.parameters.is_empty()
                    }))
        }
        Type::Tuple(items) => items
            .iter()
            .all(|item| is_direct_generator_capture(item, generics, records)),
        _ => false,
    }
}

fn is_copy_generator_capture(ty: &Type, generics: &[Generic]) -> bool {
    match ty {
        Type::Function { mode, .. } => *mode == Mode::Copy,
        Type::Named(name, args) => {
            args.is_empty()
                && (vesper_core::numeric::is_scalar_name(name)
                    || generics
                        .iter()
                        .any(|g| !g.row && g.name == *name && g.bound == Mode::Copy))
        }
        Type::Tuple(types) => types
            .iter()
            .all(|ty| is_copy_generator_capture(ty, generics)),
        _ => false,
    }
}

// Declarations outside the parser's scope are still resolved by the checker,
// which removes the generated drain when the yielded type is linear.
fn known_linear_item(ty: &Type, generics: &[Generic], records: &RecordFields) -> bool {
    match ty {
        Type::Named(name, _) => {
            !generics.iter().any(|generic| generic.name == *name)
                && records
                    .get(name)
                    .is_some_and(|record| record.mode == Mode::Linear)
        }
        Type::Tuple(items) => items
            .iter()
            .any(|item| known_linear_item(item, generics, records)),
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
        if matches!(&tail.kind, ExprKind::Unary(op, _) if op == YIELD_MARKER)
            || matches!(&tail.kind, ExprKind::Return(_))
        {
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
                kind: ExprKind::Return(_),
                ..
            }) => break,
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

fn generator_patterns(kind: &mut ExprKind, origin: &Span, next: &mut usize) {
    let mut mark = |pattern: &mut Pattern| mark_generator_pattern(pattern, origin, next);
    match kind {
        ExprKind::Block { statements, .. } => {
            for statement in statements {
                if let Statement::Let { pat, .. } = statement {
                    mark(pat);
                }
            }
        }
        ExprKind::Match { arms, .. } => {
            for (pattern, _) in arms {
                mark(pattern);
            }
        }
        ExprKind::For { pat, .. } => mark(pat),
        ExprKind::Handle {
            state, ret, ops, ..
        } => {
            if let Some((pattern, _)) = state {
                mark(pattern);
            }
            for clause in std::iter::once(ret.as_mut()).chain(ops.iter_mut()) {
                for pattern in &mut clause.pats {
                    mark(pattern);
                }
            }
        }
        _ => {}
    }
}

fn mark_generator_pattern(pattern: &mut Pattern, origin: &Span, next: &mut usize) {
    match &mut pattern.kind {
        PatternKind::Tuple(patterns) => {
            for pattern in patterns {
                mark_generator_pattern(pattern, origin, next);
            }
        }
        PatternKind::Constructor { fields, .. } => {
            for (_, pattern) in fields {
                mark_generator_pattern(pattern, origin, next);
            }
        }
        PatternKind::Range { first, last, .. } => {
            mark_generator_pattern(first, origin, next);
            mark_generator_pattern(last, origin, next);
        }
        _ => {}
    }
    if let PatternKind::Bind(name) = &pattern.kind
        && (name.starts_with('$') || pattern.span == *origin)
    {
        *next += 1;
        pattern.span = origin.start..*next;
    }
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
    payload_constructor(OPTION_SOME, vec![ty], value, span)
}

fn payload_constructor(constructor: &str, types: Vec<Type>, value: Expr, span: &Span) -> Expr {
    expr(
        ExprKind::Call {
            callee: Box::new(name(constructor, span)),
            types,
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

fn step_source(place: Expr, span: &Span) -> Expr {
    receiver_call(place, Pass::Inout, "next", span)
}

fn receiver_call(place: Expr, pass: Pass, method: &str, span: &Span) -> Expr {
    let receiver = expr(
        ExprKind::Unary(pass.receiver_marker().into(), Box::new(place)),
        span,
    );
    expr(
        ExprKind::Call {
            callee: Box::new(expr(
                ExprKind::Field(Box::new(receiver), method.into()),
                span,
            )),
            types: vec![],
            args: vec![],
        },
        span,
    )
}

fn stream_conformances(
    state_type: &Type,
    generics: &[Generic],
    next: &Function,
    span: &Span,
) -> Vec<Conformance> {
    let Type::Named(_, option_args) = &next.result else {
        unreachable!()
    };
    let item = &option_args[0];
    let make = |stream_trait: &str, args: Vec<Type>, method| Conformance {
        kind: ConformanceKind::Canonical,
        generics: generics.to_vec(),
        trait_ref: TraitRef {
            package: Some(GENERATOR_STREAM_PACKAGE.into()),
            name: stream_trait.into(),
            args,
            span: span.clone(),
        },
        self_ty: state_type.clone(),
        where_clauses: vec![],
        assoc: vec![],
        methods: vec![method],
        span: span.clone(),
    };
    let mut receiver_param = next.params[0].clone();
    receiver_param.name = "self".into();
    let receiver = expr(
        ExprKind::Unary(
            Pass::Inout.receiver_marker().into(),
            Box::new(name("self", span)),
        ),
        span,
    );
    let step = expr(
        ExprKind::Call {
            callee: Box::new(expr(
                ExprKind::Field(Box::new(receiver), next.name.clone()),
                span,
            )),
            types: vec![],
            args: vec![],
        },
        span,
    );
    let mut method = Function {
        name: next.name.clone(),
        fip: false,
        generics: vec![],
        params: vec![receiver_param],
        result: next.result.clone(),
        effects: next.effects.clone(),
        body: Some(step.clone()),
        span: span.clone(),
    };
    let mut instances = vec![make(
        "EffStream",
        vec![item.clone(), Type::Row(next.effects.clone())],
        method.clone(),
    )];
    if next.effects == Effects::default() {
        instances.push(make("Stream", vec![item.clone()], method.clone()));
        if let Type::Named(result, args) = item
            && result == "Result"
            && let [ok, err] = args.as_slice()
        {
            method.name = "try_next".into();
            method.result = Type::Named("Result".into(), vec![option(ok.clone()), err.clone()]);
            method.body = Some(try_projection(step, ok, err, span));
            instances.push(make("TryStream", args.clone(), method));
        }
    }
    instances
}

fn try_projection(step: Expr, ok: &Type, err: &Type, span: &Span) -> Expr {
    const RESULT_OK: &str = "Result::Ok";
    const RESULT_ERR: &str = "Result::Err";
    let pattern = |kind| Pattern {
        kind,
        span: span.clone(),
        integer_kind: None,
        float_kind: None,
    };
    let (some_item, done) =
        super::option_pattern_pair(pattern(PatternKind::Bind(ITEM.into())), span);
    let payload = |constructor: &str| {
        pattern(PatternKind::Constructor {
            name: constructor.into(),
            fields: vec![("0".into(), pattern(PatternKind::Bind(ITEM.into())))],
            named: false,
        })
    };
    let wrap = |constructor: &str, value| {
        payload_constructor(
            constructor,
            vec![option(ok.clone()), err.clone()],
            value,
            span,
        )
    };
    let projection = expr(
        ExprKind::Match {
            value: Box::new(name(ITEM, span)),
            arms: vec![
                (
                    payload(RESULT_OK),
                    wrap(RESULT_OK, some(name(ITEM, span), ok.clone(), span)),
                ),
                (payload(RESULT_ERR), wrap(RESULT_ERR, name(ITEM, span))),
            ],
        },
        span,
    );
    expr(
        ExprKind::Match {
            value: Box::new(step),
            arms: vec![
                (some_item, projection),
                (done, wrap(RESULT_OK, none(span.clone()))),
            ],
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
    direct_capture: impl Fn(&Type) -> bool,
) -> (Adt, Expr) {
    let mut fields = vec![Field {
        name: STATE.into(),
        ty: Type::named("i64"),
        modality: None,
        temperature: None,
    }];
    let mut initial = vec![(STATE.into(), integer(entry, span))];
    for param in params.iter().filter(|p| direct_capture(&p.ty)) {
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
        // Copy captures already have their own fields. A local slot with
        // the same name is uninitialized until the body reaches its let.
        let value = if params
            .iter()
            .any(|param| param.name == slot.name && !direct_capture(&param.ty))
        {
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
            wire: false,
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
    consuming_method(GENERATOR_DRAIN_METHOD, state_type, effects, body, span)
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
