//! Build a control-flow graph for generators with nested suspensions.
use super::*;
use std::collections::VecDeque;

mod linear;
pub(super) use linear::is_hidden_state;

type BlockId = usize;

enum Exit {
    Done,
    Jump(BlockId),
    Yield(Expr, BlockId),
    Delegate(Expr, BlockId),
    Branch(Expr, BlockId, BlockId),
    Match(Expr, Vec<(Pattern, BlockId)>),
}

impl Exit {
    fn successors(&self, mut visit: impl FnMut(BlockId, Option<&Pattern>)) {
        match self {
            Self::Done => {}
            Self::Jump(target) | Self::Yield(_, target) | Self::Delegate(_, target) => {
                visit(*target, None)
            }
            Self::Branch(_, yes, no) => {
                visit(*yes, None);
                visit(*no, None);
            }
            Self::Match(_, arms) => {
                for (pattern, target) in arms {
                    visit(*target, Some(pattern));
                }
            }
        }
    }

    fn operand(&self) -> Option<&Expr> {
        match self {
            Self::Yield(value, _)
            | Self::Delegate(value, _)
            | Self::Branch(value, _, _)
            | Self::Match(value, _) => Some(value),
            _ => None,
        }
    }
}

struct Block {
    statements: Vec<Statement>,
    exit: Exit,
}

struct Destination {
    pattern: Pattern,
    ty: Type,
    mutable: bool,
}

#[derive(Clone, Copy)]
struct LoopTargets {
    repeat: BlockId,
    finish: BlockId,
}

struct RangeState {
    cursor: String,
    upper: String,
    ty: Type,
}

struct Graph<'a> {
    blocks: Vec<Block>,
    ranges: &'a BTreeMap<usize, RangeState>,
    generated_at: &'a Span,
}

pub(super) struct Header<'a> {
    pub(super) state_type: Type,
    pub(super) params: &'a [Param],
    pub(super) generics: &'a [Generic],
    pub(super) item_type: Type,
    pub(super) effects: Effects,
    pub(super) mode: Mode,
    pub(super) span: &'a Span,
}

pub(super) struct Lowered {
    pub(super) entry: i128,
    pub(super) slots: Vec<Slot>,
    pub(super) next: Function,
    pub(super) linear: Option<linear::Frame>,
}

pub(super) fn lower(
    header: Header<'_>,
    mut body: Expr,
    function_results: &FunctionResults,
    record_fields: &RecordFields,
) -> Result<Lowered, Diagnostic> {
    let Header {
        state_type,
        params,
        generics,
        item_type,
        effects,
        mode,
        span,
    } = header;
    let mut bindings = Bindings::new(
        params,
        function_results,
        record_fields,
        span,
        Some(&item_type),
        generics,
    );
    if mode == Mode::Linear {
        for p in params {
            bindings
                .locals
                .entry(p.name.clone())
                .or_insert_with(|| Local {
                    span: p.span.clone(),
                    ty: p.ty.clone(),
                    mutable: false,
                    simple: true,
                    slot: None,
                });
        }
    }
    bindings.rename(&mut body, &BTreeMap::new());
    if let Some(error) = bindings.loan_error.take() {
        return Err(error);
    }
    let mut graph = Graph {
        blocks: vec![],
        ranges: &bindings.ranges,
        generated_at: span,
    };
    let done = graph.push(vec![], Exit::Done);
    let entry = graph.expression(body, done, None)?;
    graph.merge_jumps(entry);
    let live = graph.live_in(&bindings.locals);
    let mut slots = Vec::new();
    for names in &live {
        for name in names {
            let local = bindings
                .locals
                .get_mut(name)
                .expect("live names are local bindings");
            if local.slot.is_some() {
                continue;
            }
            if local.ty == Type::Infer || is_view(&local.ty) {
                return Err(Diagnostic::new(
                    if is_view(&local.ty) { "E0320" } else { "E0002" },
                    "a local crossing a generator control-flow edge needs a known, owned type with a supported usage mode",
                    local.span.clone(),
                ));
            }
            let index = slots.len();
            local.slot = Some(index);
            slots.push(Slot {
                name: name.clone(),
                field: format!("$generator_slot_{index}"),
                ty: local.ty.clone(),
                mutable: local.mutable,
            });
        }
    }
    let live = live
        .into_iter()
        .map(|names| {
            names
                .into_iter()
                .map(|name| bindings.locals[&name].slot.unwrap())
                .collect()
        })
        .collect::<Vec<Vec<_>>>();
    if mode == Mode::Linear {
        let linear = linear::Frame::new(state_type.clone(), generics, &slots, &live, entry, span);
        let next = linear.next_method(graph, &slots, &live, item_type, effects, span);
        return Ok(Lowered {
            entry: 0,
            slots: vec![],
            next,
            linear: Some(linear),
        });
    }
    let captures: Vec<_> = params
        .iter()
        .filter(|param| is_direct_generator_capture(&param.ty, generics, record_fields))
        .collect();
    let next = graph.next_method(
        state_type, &captures, item_type, effects, &slots, &live, span,
    );
    Ok(Lowered {
        entry: entry as i128,
        slots,
        next,
        linear: None,
    })
}

impl Graph<'_> {
    fn push(&mut self, statements: Vec<Statement>, exit: Exit) -> BlockId {
        let id = self.blocks.len();
        self.blocks.push(Block { statements, exit });
        id
    }

    fn expression(
        &mut self,
        value: Expr,
        next: BlockId,
        targets: Option<LoopTargets>,
    ) -> Result<BlockId, Diagnostic> {
        let span = value.span.clone();
        Ok(match value.kind {
            ExprKind::Block {
                mut statements,
                tail,
            } => {
                if let Some(tail) = tail {
                    if needs_edges(&tail, targets) {
                        statements.push(Statement::Expr(*tail));
                    } else {
                        let span = tail.span.clone();
                        statements.push(bind(BODY_RESULT, Type::unit(), *tail, &span));
                    }
                }
                self.statements(statements, next, targets)?
            }
            ExprKind::Unary(op, item) if op == YIELD_MARKER => {
                validate_ordinary(&item, targets)?;
                self.push(vec![], Exit::Yield(*item, next))
            }
            ExprKind::Unary(op, source) if op == BORROW_DELEGATE_MARKER => {
                if !is_place(&source) {
                    return Err(Diagnostic::new(
                        "E0320",
                        "borrowed generator delegation requires a mutable local or field place",
                        source.span.clone(),
                    ));
                }
                self.push(vec![], Exit::Delegate(*source, next))
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                validate_ordinary(&condition, targets)?;
                let yes = self.expression(*then, next, targets)?;
                let no = match otherwise {
                    Some(otherwise) => self.expression(*otherwise, next, targets)?,
                    None => next,
                };
                self.push(vec![], Exit::Branch(*condition, yes, no))
            }
            ExprKind::Match { value, arms } => {
                validate_ordinary(&value, targets)?;
                let arms = arms
                    .into_iter()
                    .map(|(pattern, arm)| Ok((pattern, self.expression(arm, next, targets)?)))
                    .collect::<Result<_, Diagnostic>>()?;
                self.push(vec![], Exit::Match(*value, arms))
            }
            ExprKind::Loop(body) if contains_yield(&body) => {
                let repeat = self.push(vec![], Exit::Done);
                let start = self.expression(
                    *body,
                    repeat,
                    Some(LoopTargets {
                        repeat,
                        finish: next,
                    }),
                )?;
                self.blocks[repeat].exit = Exit::Jump(start);
                repeat
            }
            ExprKind::For { pat, iter, body } if self.ranges.contains_key(&span.start) => {
                let ExprKind::Range {
                    start,
                    end,
                    inclusive,
                } = iter.kind
                else {
                    unreachable!()
                };
                validate_ordinary(&start, targets)?;
                validate_ordinary(&end, targets)?;
                self.range(pat, (*start, *end), inclusive, *body, next, &span)?
            }
            ExprKind::Break(None) if targets.is_some() => targets.unwrap().finish,
            ExprKind::Continue if targets.is_some() => targets.unwrap().repeat,
            ExprKind::Return(_) => self.push(vec![], Exit::Done),
            kind => {
                let value = Expr { kind, span };
                validate_ordinary(&value, targets)?;
                self.push(vec![Statement::Expr(value)], Exit::Jump(next))
            }
        })
    }

    fn statements(
        &mut self,
        statements: Vec<Statement>,
        mut target: BlockId,
        targets: Option<LoopTargets>,
    ) -> Result<BlockId, Diagnostic> {
        let mut pending = Vec::new();
        for statement in statements.into_iter().rev() {
            match statement {
                Statement::Expr(value) if needs_edges(&value, targets) => {
                    target = self.flush(&mut pending, target);
                    target = self.expression(value, target, targets)?;
                }
                Statement::Let {
                    pat,
                    ty,
                    value,
                    mutable,
                } if needs_edges(&value, targets) => {
                    if ty == Type::Infer {
                        return Err(Diagnostic::new(
                            "E0200",
                            "a binding initialized across generator suspension needs a type annotation",
                            pat.span,
                        ));
                    }
                    target = self.flush(&mut pending, target);
                    target = self.initialize(
                        value,
                        &Destination {
                            pattern: pat,
                            ty,
                            mutable,
                        },
                        target,
                        targets,
                    )?;
                }
                statement => pending.push(statement),
            }
        }
        Ok(self.flush(&mut pending, target))
    }

    fn initialize(
        &mut self,
        value: Expr,
        dest: &Destination,
        next: BlockId,
        targets: Option<LoopTargets>,
    ) -> Result<BlockId, Diagnostic> {
        let span = value.span.clone();
        let unit = || expr(ExprKind::Tuple(vec![]), &span);
        Ok(match value.kind {
            ExprKind::Block { statements, tail } => {
                let tail = tail.map_or_else(unit, |value| *value);
                let after = self.initialize(tail, dest, next, targets)?;
                self.statements(statements, after, targets)?
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                validate_ordinary(&condition, targets)?;
                let yes = self.initialize(*then, dest, next, targets)?;
                let no = otherwise.map_or_else(unit, |value| *value);
                let no = self.initialize(no, dest, next, targets)?;
                self.push(vec![], Exit::Branch(*condition, yes, no))
            }
            ExprKind::Match { value, arms } => {
                validate_ordinary(&value, targets)?;
                let arms = arms
                    .into_iter()
                    .map(|(pattern, arm)| Ok((pattern, self.initialize(arm, dest, next, targets)?)))
                    .collect::<Result<_, Diagnostic>>()?;
                self.push(vec![], Exit::Match(*value, arms))
            }
            ExprKind::Unary(ref op, _) if op == YIELD_MARKER || op == BORROW_DELEGATE_MARKER => {
                let after = self.initialize(unit(), dest, next, targets)?;
                self.expression(value, after, targets)?
            }
            ExprKind::Return(_) | ExprKind::Break(None) | ExprKind::Continue => {
                self.expression(value, next, targets)?
            }
            kind => {
                let value = Expr { kind, span };
                validate_ordinary(&value, targets)?;
                self.push(
                    vec![Statement::Let {
                        pat: dest.pattern.clone(),
                        ty: dest.ty.clone(),
                        value,
                        mutable: dest.mutable,
                    }],
                    Exit::Jump(next),
                )
            }
        })
    }

    fn range(
        &mut self,
        pat: Pattern,
        (start, end): (Expr, Expr),
        inclusive: bool,
        body: Expr,
        finish: BlockId,
        origin: &Span,
    ) -> Result<BlockId, Diagnostic> {
        let range = &self.ranges[&origin.start];
        if vesper_core::numeric::IntegerKind::from_type(&range.ty).is_none() {
            return Err(Diagnostic::new(
                "E0200",
                "a suspending range loop needs known integer bounds",
                origin.clone(),
            ));
        }
        let span = self.generated_at;
        let compare = |op: &str| {
            expr(
                ExprKind::Binary(
                    op.into(),
                    Box::new(name(&range.cursor, span)),
                    Box::new(name(&range.upper, span)),
                ),
                span,
            )
        };
        let header = self.push(vec![], Exit::Done);
        // A closed range exits before incrementing its last value, even
        // when that value is the maximum of the index type.
        let successor = expr(
            ExprKind::Binary(
                "+%".into(),
                Box::new(name(&range.cursor, span)),
                Box::new(integer(1, span)),
            ),
            span,
        );
        let increment = expr(
            ExprKind::Assign(
                "=".into(),
                Box::new(name(&range.cursor, span)),
                Box::new(successor),
            ),
            span,
        );
        let advance = self.push(vec![Statement::Expr(increment)], Exit::Jump(header));
        let repeat = if inclusive {
            self.push(vec![], Exit::Branch(compare("=="), finish, advance))
        } else {
            advance
        };
        let body = self.expression(body, repeat, Some(LoopTargets { repeat, finish }))?;
        let enter = self.push(
            vec![Statement::Let {
                pat,
                ty: range.ty.clone(),
                value: name(&range.cursor, span),
                mutable: false,
            }],
            Exit::Jump(body),
        );
        self.blocks[header].exit =
            Exit::Branch(compare(if inclusive { "<=" } else { "<" }), enter, finish);
        let mut initialize = bind(&range.cursor, range.ty.clone(), start, span);
        if let Statement::Let { mutable, .. } = &mut initialize {
            *mutable = true;
        }
        Ok(self.push(
            vec![initialize, bind(&range.upper, range.ty.clone(), end, span)],
            Exit::Jump(header),
        ))
    }

    fn flush(&mut self, pending: &mut Vec<Statement>, next: BlockId) -> BlockId {
        if pending.is_empty() {
            return next;
        }
        pending.reverse();
        let statements = std::mem::take(pending);
        self.push(statements, Exit::Jump(next))
    }

    /// Keep straight-line work in the same block when no other edge enters
    /// its continuation. Only bindings that cross the remaining edges spill.
    fn merge_jumps(&mut self, entry: BlockId) {
        let mut incoming = vec![0; self.blocks.len()];
        incoming[entry] = 1;
        for block in &self.blocks {
            block.exit.successors(|target, _| incoming[target] += 1);
        }
        for id in 0..self.blocks.len() {
            while let Exit::Jump(target) = self.blocks[id].exit {
                // A delegation resumes at its own poll. Its initializer
                // belongs to the predecessor, which runs just once.
                if target == id
                    || incoming[target] != 1
                    || matches!(self.blocks[target].exit, Exit::Delegate(..))
                {
                    break;
                }
                let exit = std::mem::replace(&mut self.blocks[target].exit, Exit::Done);
                let mut statements = std::mem::take(&mut self.blocks[target].statements);
                self.blocks[id].statements.append(&mut statements);
                self.blocks[id].exit = exit;
            }
        }
    }

    fn live_in(&self, locals: &BTreeMap<String, Local>) -> Vec<BTreeSet<String>> {
        let mut uses = Vec::new();
        let mut defs = Vec::new();
        let mut predecessors = vec![Vec::new(); self.blocks.len()];
        for (id, block) in self.blocks.iter().enumerate() {
            let mut used = BTreeSet::new();
            let mut defined = BTreeSet::new();
            for statement in &block.statements {
                match statement {
                    Statement::Let { pat, value, .. } => {
                        used.extend(free_names(value).difference(&defined).cloned());
                        defined.extend(pattern_names(pat));
                    }
                    Statement::Expr(value) => {
                        used.extend(free_names(value).difference(&defined).cloned())
                    }
                }
            }
            if let Some(operand) = block.exit.operand() {
                used.extend(free_names(operand).difference(&defined).cloned());
            }
            used.retain(|name| locals.contains_key(name));
            uses.push(used);
            defs.push(defined);
            block.exit.successors(|successor, _| {
                predecessors[successor].push(id);
            });
        }
        let mut live = uses;
        let mut queue: VecDeque<_> = (0..self.blocks.len()).collect();
        let mut queued = vec![true; self.blocks.len()];
        while let Some(id) = queue.pop_front() {
            queued[id] = false;
            let old_size = live[id].len();
            self.blocks[id].exit.successors(|successor, pattern| {
                if successor == id {
                    return;
                }
                let bound = pattern.map(pattern_names).unwrap_or_default();
                let across_edge = live[successor]
                    .difference(&defs[id])
                    .filter(|name| !bound.contains(*name))
                    .cloned()
                    .collect::<Vec<_>>();
                live[id].extend(across_edge);
            });
            if old_size != live[id].len() {
                for &predecessor in &predecessors[id] {
                    if !queued[predecessor] {
                        queued[predecessor] = true;
                        queue.push_back(predecessor);
                    }
                }
            }
        }
        live
    }

    #[allow(clippy::too_many_arguments)]
    fn next_method(
        self,
        state_type: Type,
        params: &[&Param],
        item_type: Type,
        effects: Effects,
        slots: &[Slot],
        live: &[Vec<usize>],
        span: &Span,
    ) -> Function {
        let dispatch = Dispatch {
            slots,
            live,
            item_type: &item_type,
            span,
            linear: None,
        };
        let mut arms = Vec::with_capacity(self.blocks.len() + 1);
        for (pc, block) in self.blocks.into_iter().enumerate() {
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
                .collect();
            let saved = restore_slots(&live[pc], slots, &mut statements, span);
            statements.extend(block.statements);
            let body = dispatch.block(statements, dispatch.exit(pc, block.exit));
            let body = if let Some((value, saved)) = saved {
                expr(
                    ExprKind::Match {
                        value: Box::new(value),
                        arms: vec![
                            (saved, body),
                            (
                                dispatch.pattern(PatternKind::Wild),
                                dispatch.finish(none(span.clone())),
                            ),
                        ],
                    },
                    span,
                )
            } else {
                body
            };
            arms.push((
                dispatch.pattern(PatternKind::Literal(Literal::Int(pc as i128))),
                body,
            ));
        }
        arms.push((
            dispatch.pattern(PatternKind::Wild),
            dispatch.finish(none(span.clone())),
        ));
        let branch = expr(
            ExprKind::Match {
                value: Box::new(name(PC, span)),
                arms,
            },
            span,
        );
        let mut pc = bind(PC, Type::named("i64"), field(STATE, span), span);
        if let Statement::Let { mutable, .. } = &mut pc {
            *mutable = true;
        }
        let body = dispatch.block(
            vec![pc, set_state(DONE, span)],
            expr(ExprKind::Loop(Box::new(branch)), span),
        );
        stepping_method(state_type, item_type, effects, body, span)
    }
}

struct Dispatch<'a> {
    slots: &'a [Slot],
    live: &'a [Vec<usize>],
    item_type: &'a Type,
    span: &'a Span,
    linear: Option<&'a linear::Frame>,
}

impl Dispatch<'_> {
    fn exit(&self, pc: BlockId, exit: Exit) -> Expr {
        match exit {
            Exit::Done => self.finish(none(self.span.clone())),
            Exit::Jump(target) => self.jump(target),
            Exit::Yield(item, target) => {
                let item_span = item.span.clone();
                let statements = vec![bind(ITEM, self.item_type.clone(), item, &item_span)];
                self.suspend(statements, target)
            }
            Exit::Delegate(source, next) => {
                let (some_item, done) = super::super::option_pattern_pair(
                    self.pattern(PatternKind::Bind(ITEM.into())),
                    self.span,
                );
                expr(
                    ExprKind::Match {
                        value: Box::new(step_source(source, self.span)),
                        arms: vec![
                            (some_item, self.suspend(vec![], pc)),
                            (done, self.jump(next)),
                        ],
                    },
                    self.span,
                )
            }
            Exit::Branch(condition, yes, no) => expr(
                ExprKind::If {
                    condition: Box::new(condition),
                    then: Box::new(self.jump(yes)),
                    otherwise: Some(Box::new(self.jump(no))),
                },
                self.span,
            ),
            Exit::Match(value, arms) => expr(
                ExprKind::Match {
                    value: Box::new(value),
                    arms: arms
                        .into_iter()
                        .map(|(pattern, target)| (pattern, self.jump(target)))
                        .collect(),
                },
                self.span,
            ),
        }
    }

    fn suspend(&self, mut statements: Vec<Statement>, target: BlockId) -> Expr {
        if let Some(frame) = self.linear {
            let saved = frame.state_at(target, self.slots, &self.live[target], self.span);
            statements.push(Statement::Expr(
                frame.discharge(frame.exchange(saved, self.span), self.span),
            ));
        } else {
            statements.extend(self.save(target));
            statements.push(set_state(target as i128, self.span));
        }
        let item = some(name(ITEM, self.span), self.item_type.clone(), self.span);
        self.block(statements, self.finish(item))
    }

    fn save(&self, target: BlockId) -> impl Iterator<Item = Statement> {
        self.live[target]
            .iter()
            .map(|&index| save_slot(&self.slots[index], self.span))
    }

    fn jump(&self, target: BlockId) -> Expr {
        if let Some(frame) = self.linear {
            return frame.state_at(target, self.slots, &self.live[target], self.span);
        }
        let mut statements: Vec<_> = self.save(target).collect();
        statements.push(Statement::Expr(expr(
            ExprKind::Assign(
                "=".into(),
                Box::new(name(PC, self.span)),
                Box::new(integer(target as i128, self.span)),
            ),
            self.span,
        )));
        self.block(statements, expr(ExprKind::Continue, self.span))
    }

    fn finish(&self, value: Expr) -> Expr {
        expr(ExprKind::Break(Some(Box::new(value))), self.span)
    }

    fn pattern(&self, kind: PatternKind) -> Pattern {
        Pattern {
            kind,
            span: self.span.clone(),
            integer_kind: None,
            float_kind: None,
        }
    }

    fn block(&self, statements: Vec<Statement>, tail: Expr) -> Expr {
        expr(
            ExprKind::Block {
                statements,
                tail: Some(Box::new(tail)),
            },
            self.span,
        )
    }
}

fn contains_yield(value: &Expr) -> bool {
    // The parser already prohibits suspension inside closures and handlers.
    let mut copy = value.clone();
    let mut found = false;
    super::super::walk_exprs(&mut copy, &mut |value| {
        found |= matches!(&value.kind, ExprKind::Unary(op, _)
            if matches!(op.as_str(), YIELD_MARKER | DELEGATE_MARKER | BORROW_DELEGATE_MARKER));
    });
    found
}

fn is_place(value: &Expr) -> bool {
    place_root(value).is_some()
}

fn place_root(value: &Expr) -> Option<&str> {
    match &value.kind {
        ExprKind::Name(root) => Some(root),
        ExprKind::Field(receiver, _) => place_root(receiver),
        _ => None,
    }
}

fn contains_local_jump(value: &Expr) -> bool {
    // Walk only jumps that target the enclosing loop being lowered.
    let mut copy = value.clone();
    let mut found = false;
    walk_names(
        &mut copy,
        &mut |_, _| {},
        &mut |value| {
            if matches!(value.kind, ExprKind::Break(_) | ExprKind::Continue) {
                found = true;
            }
            !matches!(
                value.kind,
                ExprKind::Loop(_)
                    | ExprKind::For { .. }
                    | ExprKind::Closure { .. }
                    | ExprKind::Handle { .. }
            )
        },
        &BTreeMap::new(),
    );
    found
}

fn needs_edges(value: &Expr, targets: Option<LoopTargets>) -> bool {
    contains_yield(value) || (targets.is_some() && contains_local_jump(value))
}

fn validate_ordinary(value: &Expr, targets: Option<LoopTargets>) -> Result<(), Diagnostic> {
    if needs_edges(value, targets) {
        return Err(Diagnostic::new(
            "E0002",
            "this generator needs a statement-position block, conditional, or loop for suspension and loop transfers",
            value.span.clone(),
        ));
    }
    Ok(())
}

type Names = BTreeMap<String, String>;

fn hide(pattern: &Pattern, names: &mut Names) {
    for binding in pattern_names(pattern) {
        names.remove(&binding);
    }
}

struct Bindings<'a> {
    locals: BTreeMap<String, Local>,
    params: BTreeMap<String, (Type, Pass)>,
    function_results: &'a FunctionResults,
    record_fields: &'a RecordFields,
    ranges: BTreeMap<usize, RangeState>,
    generated_at: &'a Span,
    item_type: Option<&'a Type>,
    loan_error: Option<Diagnostic>,
}

pub(super) fn infer_item_type(
    mut body: Expr,
    params: &[Param],
    function_results: &FunctionResults,
    record_fields: &RecordFields,
) -> Result<Type, Diagnostic> {
    let span = body.span.clone();
    let mut bindings = Bindings::new(params, function_results, record_fields, &span, None, &[]);
    bindings.rename(&mut body, &BTreeMap::new());
    if let Some(error) = bindings.loan_error.take() {
        return Err(error);
    }
    let mut item_type = None;
    let mut integer = false;
    let mut error = None;
    super::super::walk_exprs(&mut body, &mut |value| {
        if error.is_some() {
            return;
        }
        let ExprKind::Unary(op, operand) = &value.kind else {
            return;
        };
        let ty = match op.as_str() {
            YIELD_MARKER if matches!(operand.kind, ExprKind::Literal(Literal::Int(_))) => {
                integer = true;
                return;
            }
            YIELD_MARKER => bindings.simple_type(operand),
            BORROW_DELEGATE_MARKER => {
                match bindings.simple_type(&step_source((**operand).clone(), &value.span)) {
                    Type::Named(name, mut args) if name == "Option" && args.len() == 1 => {
                        args.remove(0)
                    }
                    _ => Type::Infer,
                }
            }
            _ => return,
        };
        if ty == Type::Infer || item_type.as_ref().is_some_and(|prior| *prior != ty) {
            error = Some(Diagnostic::new(
                "E0200",
                "cannot infer a common generator item type; add a result type to the generator",
                value.span.clone(),
            ));
        } else {
            item_type = Some(ty);
        }
    });
    if let Some(error) = error {
        return Err(error);
    }
    Ok(item_type.unwrap_or_else(|| {
        if integer {
            Type::named("i64")
        } else {
            Type::unit()
        }
    }))
}

impl<'a> Bindings<'a> {
    fn new(
        params: &[Param],
        function_results: &'a FunctionResults,
        record_fields: &'a RecordFields,
        generated_at: &'a Span,
        item_type: Option<&'a Type>,
        generics: &[Generic],
    ) -> Self {
        Self {
            locals: params
                .iter()
                .filter(|param| !is_direct_generator_capture(&param.ty, generics, record_fields))
                .map(|param| {
                    (
                        param.name.clone(),
                        Local {
                            span: param.span.clone(),
                            ty: param.ty.clone(),
                            mutable: false,
                            simple: true,
                            slot: None,
                        },
                    )
                })
                .collect(),
            params: params
                .iter()
                .map(|p| (p.name.clone(), (p.ty.clone(), p.pass)))
                .collect(),
            function_results,
            record_fields,
            ranges: BTreeMap::new(),
            generated_at,
            item_type,
            loan_error: None,
        }
    }
    fn rename(&mut self, value: &mut Expr, names: &Names) {
        if self.loan_error.is_some() {
            return;
        }
        let mut visit = rename_reference;
        match &mut value.kind {
            ExprKind::Block { statements, tail } => {
                let mut names = names.clone();
                for statement in statements {
                    match statement {
                        Statement::Expr(value) => self.rename(value, &names),
                        Statement::Let {
                            pat,
                            ty,
                            value,
                            mutable,
                        } => {
                            let suspends = contains_yield(value);
                            if suspends || contains_local_jump(value) {
                                self.rename(value, &names);
                            } else {
                                walk_names(value, &mut visit, &mut |_| true, &names);
                            }
                            let inferred = if *ty == Type::Infer {
                                self.simple_type(value)
                            } else {
                                ty.clone()
                            };
                            if suspends && *ty == Type::Infer {
                                ty.clone_from(&inferred);
                            }
                            self.rename_pattern(pat, &mut names, &inferred, *mutable);
                        }
                    }
                }
                if let Some(tail) = tail {
                    self.rename(tail, &names);
                }
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                let prelude = self.suspending_operand(condition, Type::named("bool"), names);
                self.rename(then, names);
                if let Some(otherwise) = otherwise {
                    self.rename(otherwise, names);
                }
                self.prepend(value, prelude);
            }
            ExprKind::Match {
                value: scrutinee,
                arms,
            } => {
                let prelude = self.suspending_operand(scrutinee, Type::Infer, names);
                let ty = self.simple_type(scrutinee);
                for (pattern, arm) in arms {
                    let mut names = names.clone();
                    self.rename_pattern(pattern, &mut names, &ty, false);
                    self.rename(arm, &names);
                }
                self.prepend(value, prelude);
            }
            ExprKind::Binary(op, left, right)
                if matches!(op.as_str(), "&&" | "||")
                    && (contains_yield(left) || contains_yield(right)) =>
            {
                let ExprKind::Binary(op, left, right) =
                    std::mem::replace(&mut value.kind, ExprKind::Tuple(vec![]))
                else {
                    unreachable!()
                };
                let and = op == "&&";
                let boolean = |value| {
                    Box::new(expr(
                        ExprKind::Literal(Literal::Bool(value)),
                        self.generated_at,
                    ))
                };
                let constant = boolean(!and);
                // Keep the right operand in a Boolean context even if the
                // enclosing expression discards the result.
                let right = Box::new(expr(
                    ExprKind::If {
                        condition: right,
                        then: boolean(true),
                        otherwise: Some(boolean(false)),
                    },
                    self.generated_at,
                ));
                let (then, otherwise) = if and {
                    (right, constant)
                } else {
                    (constant, right)
                };
                value.kind = ExprKind::If {
                    condition: left,
                    then,
                    otherwise: Some(otherwise),
                };
                self.rename(value, names);
            }
            ExprKind::Binary(op, left, right)
                if let Some(operator) = NumericOperator::from_spelling(op)
                    && (contains_yield(left) || contains_yield(right)) =>
            {
                let prelude = self.split_numeric_operands(operator, left, right, names);
                self.prepend(value, prelude);
            }
            ExprKind::Index(base, index) if contains_yield(base) || contains_yield(index) => {
                let prelude = self.split_array_index(base, index, names);
                self.prepend(value, prelude);
            }
            ExprKind::Field(base, _) if contains_yield(base) => {
                let prelude = self.suspending_operand(base, Type::Infer, names);
                if prelude.is_some() {
                    // Keep the receiver a temporary. A projection of a named
                    // place could otherwise partially move a linear receiver.
                    let saved = std::mem::replace(
                        &mut **base,
                        expr(ExprKind::Tuple(vec![]), self.generated_at),
                    );
                    **base = expr(
                        ExprKind::Block {
                            statements: vec![],
                            tail: Some(Box::new(saved)),
                        },
                        self.generated_at,
                    );
                }
                self.prepend(value, prelude);
            }
            ExprKind::Tuple(values) => {
                let prefix = values.iter().rposition(contains_yield);
                let prelude = self.split_operands(values.iter_mut(), prefix, names);
                self.prepend(value, prelude);
            }
            ExprKind::Call { callee, args, .. }
                if matches!(&callee.kind, ExprKind::Name(function)
                    if !names.contains_key(function) && !self.params.contains_key(function)) =>
            {
                let prefix = args.iter().rposition(|arg| contains_yield(&arg.expr));
                // Taking an operand early preserves sink semantics. A
                // borrow would instead change the place and loan lifetime.
                if let Some(last) = prefix
                    && args[..=last].iter().any(|arg| {
                        !matches!(arg.expr.kind, ExprKind::Literal(_))
                            && (arg.pass != Pass::Sink
                                || !arg.explicit
                                || !arg.projections.is_empty())
                    })
                {
                    walk_names(value, &mut visit, &mut |_| true, names);
                    return;
                }
                let prelude =
                    self.split_operands(args.iter_mut().map(|arg| &mut arg.expr), prefix, names);
                self.prepend(value, prelude);
            }
            ExprKind::Unary(op, operand) if op == YIELD_MARKER => {
                let ty = self.item_type.cloned().unwrap_or(Type::Infer);
                let prelude = self.suspending_operand(operand, ty, names);
                self.prepend(value, prelude);
            }
            ExprKind::Unary(op, operand) if op == "!" => {
                let prelude = self.suspending_operand(operand, Type::named("bool"), names);
                self.prepend(value, prelude);
            }
            ExprKind::Unary(op, operand)
                if contains_yield(operand)
                    && let Some(operator) = NumericOperator::from_prefix(op)
                        .or_else(|| conversion_result(op).map(|_| NumericOperator::Cast)) =>
            {
                let literal = if matches!(operator, NumericOperator::Cast) {
                    self.literal_operand_prelude(operand, names, |literal| {
                        matches!(
                            literal,
                            Literal::Int(_) | Literal::WideInt(_) | Literal::Float(_)
                        )
                    })
                } else {
                    None
                };
                let prelude = literal.or_else(|| {
                    self.rename_numeric_operand(operator, operand, names)
                        .map(|ty| self.capture_operand(operand, ty))
                });
                self.prepend(value, prelude);
            }
            ExprKind::Try(operand) => {
                let prelude = self.suspending_operand(operand, Type::Infer, names);
                self.prepend(value, prelude);
            }
            ExprKind::Loop(body) => self.rename(body, names),
            ExprKind::For { pat, iter, body }
                if matches!(iter.kind, ExprKind::Range { .. })
                    && (contains_yield(body) || contains_yield(iter)) =>
            {
                let ExprKind::Range { start, end, .. } = &mut iter.kind else {
                    unreachable!()
                };
                let prefix = [&**start, &**end].into_iter().rposition(contains_yield);
                let prelude =
                    self.split_operands([&mut **start, &mut **end].into_iter(), prefix, names);
                let ty = if matches!(start.kind, ExprKind::Literal(Literal::Int(_))) {
                    self.simple_type(end)
                } else {
                    self.simple_type(start)
                };
                let cursor = self.local(&ty, true, &iter.span);
                let upper = self.local(&ty, false, &iter.span);
                self.ranges.insert(
                    value.span.start,
                    RangeState {
                        cursor,
                        upper,
                        ty: ty.clone(),
                    },
                );
                let mut names = names.clone();
                self.rename_pattern(pat, &mut names, &ty, false);
                self.rename(body, &names);
                self.prepend(value, prelude);
            }
            ExprKind::For { pat, iter, body } if contains_yield(body) || contains_yield(iter) => {
                let source_suspends = contains_yield(iter);
                if source_suspends {
                    self.rename(iter, names);
                } else {
                    walk_names(iter, &mut visit, &mut |_| true, names);
                }
                let span = self.generated_at;
                let mut ty = self.simple_type(iter);
                let chunk_seq = matches!(&ty,
                    Type::Named(sequence, items) if sequence == "ChunkSeq" && items.len() == 1
                );
                let indexed_item = match &ty {
                    Type::Named(_, items) if chunk_seq => items.first(),
                    _ => fixed_array_item_type(&ty),
                };
                let can_index = match (place_root(iter), &iter.kind) {
                    (_, ExprKind::Name(name))
                        if matches!(ty, Type::Tuple(_))
                            && self.locals.get(name).is_some_and(|local| !local.mutable) =>
                    {
                        true
                    }
                    (Some(source), _) if indexed_item.is_some() => {
                        if let Err(error) =
                            self.check_sequence_loan(source, iter, pat, body, names, chunk_seq)
                        {
                            self.loan_error = Some(error);
                            return;
                        }
                        true
                    }
                    (
                        _,
                        ExprKind::Tuple(_)
                        | ExprKind::Call { .. }
                        | ExprKind::Block { .. }
                        | ExprKind::If { .. }
                        | ExprKind::Match { .. },
                    ) => true,
                    _ => false,
                };
                if let Some(item) = indexed_item
                    && can_index
                {
                    value.kind = self.owned_indexed_loop(pat, iter, body, &ty, item, names);
                    return;
                }
                let mut produced = self.method_result(&ty, "next");
                let mut statements = Vec::new();
                if produced == Type::Infer {
                    let stream = self.method_result(&ty, "into_stream");
                    if stream != Type::Infer {
                        produced = self.method_result(&stream, "next");
                        if !matches!(&produced, Type::Named(option, args)
                            if option == "Option" && args.len() == 1)
                        {
                            return;
                        }
                        if source_suspends {
                            statements.push(self.capture_operand(iter, ty));
                        }
                        let source =
                            std::mem::replace(iter, Box::new(expr(ExprKind::Tuple(vec![]), span)));
                        **iter = receiver_call(*source, Pass::Sink, "into_stream", span);
                        ty = stream;
                    }
                }
                let Type::Named(option, args) = produced else {
                    return;
                };
                let [item] = args.as_slice() else { return };
                if option != "Option" {
                    return;
                }
                let mut names = names.clone();
                self.rename_pattern(pat, &mut names, item, false);
                self.rename(body, &names);
                let source = self.local(&ty, true, span);
                let iter = std::mem::replace(iter, Box::new(expr(ExprKind::Tuple(vec![]), span)));
                let mut initialize = bind(&source, ty.clone(), *iter, span);
                if let Statement::Let { mutable, .. } = &mut initialize {
                    *mutable = true;
                }
                statements.push(initialize);
                let (some, absent) = super::super::option_pattern_pair(pat.clone(), span);
                let body = std::mem::replace(body, Box::new(expr(ExprKind::Tuple(vec![]), span)));
                let finish = self.owned_loop_finish(&ty, &source, span);
                let dispatch = expr(
                    ExprKind::Match {
                        value: Box::new(step_source(name(&source, span), span)),
                        arms: vec![(some, *body), (absent, finish)],
                    },
                    span,
                );
                value.kind = ExprKind::Block {
                    statements,
                    tail: Some(Box::new(expr(ExprKind::Loop(Box::new(dispatch)), span))),
                };
            }
            ExprKind::Unary(op, operand) if op == DELEGATE_MARKER => {
                if contains_yield(operand) {
                    self.rename(operand, names);
                } else {
                    walk_names(operand, &mut visit, &mut |_| true, names);
                }
                let ty = self.simple_type(operand);
                let span = value.span.clone();
                let source = self.local(&ty, true, &span);
                let operand = std::mem::replace(operand, Box::new(name(&source, &span)));
                let close = self.exhaust_owned(&ty, &source, self.generated_at);
                let mut initialize = bind(&source, ty, *operand, &span);
                if let Statement::Let { mutable, .. } = &mut initialize {
                    *mutable = true;
                }
                let poll = expr(
                    ExprKind::Unary(
                        BORROW_DELEGATE_MARKER.into(),
                        Box::new(name(&source, self.generated_at)),
                    ),
                    &span,
                );
                let mut statements = vec![initialize];
                let tail = if let Some(close) = close {
                    statements.push(Statement::Expr(poll));
                    close
                } else {
                    poll
                };
                value.kind = ExprKind::Block {
                    statements,
                    tail: Some(Box::new(tail)),
                };
            }
            _ => walk_names(value, &mut visit, &mut |_| true, names),
        }
    }

    /// Save the value of a suspending operand before entering its consumer.
    /// The ordinary copier for names is sufficient when it stays in one step.
    fn suspending_operand(
        &mut self,
        operand: &mut Expr,
        expected: Type,
        names: &Names,
    ) -> Option<Statement> {
        if !contains_yield(operand) {
            walk_names(operand, &mut rename_reference, &mut |_| true, names);
            return None;
        }
        self.rename(operand, names);
        let ty = if expected == Type::Infer {
            self.simple_type(operand)
        } else {
            expected
        };
        Some(self.capture_operand(operand, ty))
    }

    fn split_operands<'b>(
        &mut self,
        operands: impl Iterator<Item = &'b mut Expr>,
        prefix: Option<usize>,
        names: &Names,
    ) -> Vec<Statement> {
        let mut statements = Vec::new();
        for (index, operand) in operands.enumerate() {
            if prefix.is_some_and(|last| index <= last)
                && !matches!(operand.kind, ExprKind::Literal(_))
            {
                self.rename(operand, names);
                statements.push(self.capture_operand(operand, self.simple_type(operand)));
            } else {
                walk_names(operand, &mut rename_reference, &mut |_| true, names);
            }
        }
        statements
    }

    fn split_numeric_operands(
        &mut self,
        operator: NumericOperator,
        left: &mut Expr,
        right: &mut Expr,
        names: &Names,
    ) -> Vec<Statement> {
        let right_suspends = contains_yield(right);
        self.rename(left, names);
        if right_suspends {
            self.rename(right, names);
        } else {
            walk_names(right, &mut rename_reference, &mut |_| true, names);
        }
        // Comparisons return bool. A typed operand supplies the numeric width
        // for a contextual literal in the other operand's suspended block.
        let comparison_type = if matches!(operator, NumericOperator::Comparison) {
            [&*left, &*right]
                .into_iter()
                .find_map(|value| operator.fixed_operand_type(value, self.simple_type(value)))
        } else {
            None
        };
        let mut captures = Vec::new();
        for (operand, save) in [(left, true), (right, right_suspends)] {
            if !save || matches!(operand.kind, ExprKind::Literal(_)) {
                continue;
            }
            let ty = if needs_numeric_literal_context(operand) {
                comparison_type.clone()
            } else {
                operator.fixed_operand_type(operand, self.simple_type(operand))
            };
            let Some(ty) = ty else {
                return vec![];
            };
            captures.push((operand, ty));
        }
        // The left value must be saved before the right operand can change
        // its source. Keep the operator at the original point of use so
        // its overflow and division effects happen after both evaluations.
        captures
            .into_iter()
            .map(|(operand, ty)| self.capture_operand(operand, ty))
            .collect()
    }

    fn rename_numeric_operand(
        &mut self,
        operator: NumericOperator,
        operand: &mut Expr,
        names: &Names,
    ) -> Option<Type> {
        self.rename(operand, names);
        operator.fixed_operand_type(operand, self.simple_type(operand))
    }

    fn split_array_index(
        &mut self,
        base: &mut Expr,
        index: &mut Expr,
        names: &Names,
    ) -> Vec<Statement> {
        use vesper_core::numeric::IntegerKind;

        self.rename(base, names);
        let base_ty = self.simple_type(base);
        if fixed_array_item_type(&base_ty).is_none() {
            return vec![];
        }
        let copy_base = match &base.kind {
            ExprKind::Name(name) => self.is_immutable_binding(name),
            ExprKind::Tuple(_)
            | ExprKind::Call { .. }
            | ExprKind::Block { .. }
            | ExprKind::If { .. }
            | ExprKind::Match { .. } => true,
            _ => false,
        };
        if !copy_base {
            return vec![];
        }
        if !contains_yield(index) {
            walk_names(index, &mut rename_reference, &mut |_| true, names);
            return vec![self.capture_operand(base, base_ty)];
        }
        if let Some(prelude) = self.literal_operand_prelude(
            index,
            names,
            |literal| matches!(literal, Literal::Int(n) if !IntegerKind::default_for(*n).wide()),
        ) {
            return vec![self.capture_operand(base, base_ty), prelude];
        }
        let Some(index_ty) = self
            .rename_numeric_operand(NumericOperator::IntegerOnly, index, names)
            .filter(|ty| IntegerKind::from_type(ty).is_some_and(|k| !k.wide()))
        else {
            return vec![];
        };
        // Retain a by-value copy of the array, so polling the index never
        // has to hold or reconstruct a borrow of its source.
        vec![
            self.capture_operand(base, base_ty),
            self.capture_operand(index, index_ty),
        ]
    }

    fn is_immutable_binding(&self, name: &str) -> bool {
        self.locals
            .get(name)
            .map_or_else(|| self.params.contains_key(name), |local| !local.mutable)
    }

    fn literal_operand_prelude(
        &mut self,
        operand: &mut Expr,
        names: &Names,
        accepts: fn(&Literal) -> bool,
    ) -> Option<Statement> {
        // Run the block and leave its scope before using the literal. Its
        // consumer still sees the literal's usual typing and bounds facts.
        let literal = take_literal_tail(operand, self.generated_at, accepts)?;
        let mut block = std::mem::replace(operand, literal);
        self.rename(&mut block, names);
        Some(Statement::Expr(block))
    }

    fn capture_operand(&mut self, operand: &mut Expr, ty: Type) -> Statement {
        let span = operand.span.clone();
        let local = self.local(&ty, false, &span);
        let value = std::mem::replace(operand, name(&local, self.generated_at));
        bind(&local, ty, value, &span)
    }

    fn prepend(&self, value: &mut Expr, prelude: impl IntoIterator<Item = Statement>) {
        let statements: Vec<_> = prelude.into_iter().collect();
        if !statements.is_empty() {
            let tail = std::mem::replace(value, expr(ExprKind::Tuple(vec![]), self.generated_at));
            value.kind = ExprKind::Block {
                statements,
                tail: Some(Box::new(tail)),
            };
        }
    }

    fn rename_pattern(
        &mut self,
        pattern: &mut Pattern,
        names: &mut Names,
        ty: &Type,
        mutable: bool,
    ) {
        self.rename_pattern_bindings(pattern, names, &mut BTreeMap::new(), ty, mutable);
    }

    fn rename_pattern_bindings(
        &mut self,
        pattern: &mut Pattern,
        names: &mut Names,
        bound: &mut Names,
        ty: &Type,
        mutable: bool,
    ) {
        match &mut pattern.kind {
            PatternKind::Bind(name) => {
                let fresh = bound
                    .entry(name.clone())
                    .or_insert_with(|| self.local(ty, mutable, &pattern.span));
                names.insert(name.clone(), fresh.clone());
                name.clone_from(fresh);
            }
            PatternKind::Tuple(children) => {
                for (index, child) in children.iter_mut().enumerate() {
                    let child_ty = match ty {
                        Type::Tuple(types) => types.get(index).unwrap_or(&Type::Infer),
                        _ => &Type::Infer,
                    };
                    self.rename_pattern_bindings(child, names, bound, child_ty, mutable);
                }
            }
            PatternKind::Constructor { name, fields, .. } => {
                let child_ty = match (name.as_str(), ty) {
                    (OR_PATTERN, _) => ty,
                    ("Option::Some" | "Some", Type::Named(name, args)) if name == "Option" => {
                        args.first().unwrap_or(&Type::Infer)
                    }
                    ("Result::Ok" | "Ok", Type::Named(name, args)) if name == "Result" => {
                        args.first().unwrap_or(&Type::Infer)
                    }
                    ("Result::Err" | "Err", Type::Named(name, args)) if name == "Result" => {
                        args.get(1).unwrap_or(&Type::Infer)
                    }
                    _ => &Type::Infer,
                };
                for (_, child) in fields {
                    self.rename_pattern_bindings(child, names, bound, child_ty, mutable);
                }
            }
            _ => {}
        }
    }

    fn local(&mut self, ty: &Type, mutable: bool, span: &Span) -> String {
        let fresh = format!("$generator_local_{}", self.locals.len());
        self.locals.insert(
            fresh.clone(),
            Local {
                span: span.clone(),
                ty: ty.clone(),
                mutable,
                simple: true,
                slot: None,
            },
        );
        fresh
    }

    fn method_result(&self, receiver: &Type, method: &str) -> Type {
        self.function_results
            .method(receiver, method)
            .unwrap_or(Type::Infer)
    }

    fn check_sequence_loan(
        &self,
        source: &str,
        iter: &Expr,
        pat: &Pattern,
        body: &mut Expr,
        names: &Names,
        owns_sequence: bool,
    ) -> Result<(), Diagnostic> {
        // Only a sink parameter can own a ChunkSeq. An array may also
        // reside in a copied parameter; the checker verifies the capture's mode.
        let owned = self.params.get(source).map_or_else(
            || self.locals.contains_key(source),
            |(_, pass)| *pass == Pass::Sink || (!owns_sequence && *pass == Pass::In),
        );
        if !owned {
            return Err(Diagnostic::new(
                "E0320",
                "a suspended sequence loop needs a generator-owned local or sink capture",
                iter.span.clone(),
            ));
        }
        // The frame owns the sequence across suspensions. Reserve its place
        // for the whole original body, since the generated per-poll borrows do
        // not themselves enforce the source-level iteration loan.
        let mut scope = names.clone();
        for name in self.params.keys() {
            scope.entry(name.clone()).or_insert_with(|| name.clone());
        }
        hide(pat, &mut scope);
        let path = field_projection(iter);
        if let Some((name, span)) = sequence_loan_conflict(body, source, &path, &scope, true) {
            return Err(Diagnostic::new(
                "E0301",
                format!("cannot move or modify the iterated sequence '{name}' or retain a view across suspension"),
                span,
            )
            .with_related(iter.span.clone(), "this loop iterates the borrowed sequence"));
        }
        Ok(())
    }

    fn owned_indexed_loop(
        &mut self,
        pat: &mut Pattern,
        iter: &mut Expr,
        body: &mut Expr,
        sequence_ty: &Type,
        item_ty: &Type,
        names: &Names,
    ) -> ExprKind {
        let span = self.generated_at;
        let mut scope = names.clone();
        self.rename_pattern(pat, &mut scope, item_ty, false);
        self.rename(body, &scope);
        let mut statements = Vec::new();
        let sequence = if is_place(iter) {
            iter.clone()
        } else {
            let source = self.local(sequence_ty, false, span);
            let value = std::mem::replace(iter, expr(ExprKind::Tuple(vec![]), span));
            statements.push(bind(&source, sequence_ty.clone(), value, span));
            name(&source, span)
        };
        let index_ty = Type::named("u64");
        let index = self.local(&index_ty, true, span);
        let option_ty = Type::Named("Option".into(), vec![item_ty.clone()]);
        let polled = self.local(&option_ty, false, span);
        let index_value = || name(&index, span);
        let get = if let Type::Tuple(items) = sequence_ty {
            let in_bounds = expr(
                ExprKind::Binary(
                    "<".into(),
                    Box::new(index_value()),
                    Box::new(integer(items.len() as i128, span)),
                ),
                span,
            );
            let item = expr(
                ExprKind::Index(Box::new(sequence), Box::new(index_value())),
                span,
            );
            expr(
                ExprKind::If {
                    condition: Box::new(in_bounds),
                    then: Box::new(some(item, item_ty.clone(), span)),
                    otherwise: Some(Box::new(none(span.clone()))),
                },
                span,
            )
        } else {
            let mut get = receiver_call(sequence, Pass::In, "try_get", span);
            if let ExprKind::Call { args, .. } = &mut get.kind {
                args.push(Arg {
                    pass: Pass::In,
                    explicit: false,
                    expr: index_value(),
                    projections: vec![],
                });
            }
            get
        };
        let advance = expr(
            ExprKind::Assign(
                "=".into(),
                Box::new(index_value()),
                Box::new(expr(
                    ExprKind::Binary(
                        "+%".into(),
                        Box::new(index_value()),
                        Box::new(integer(1, span)),
                    ),
                    span,
                )),
            ),
            span,
        );
        let body = std::mem::replace(body, expr(ExprKind::Tuple(vec![]), span));
        let iteration = expr(
            ExprKind::Block {
                statements: vec![Statement::Expr(advance)],
                tail: Some(Box::new(body)),
            },
            span,
        );
        let (some, absent) = super::super::option_pattern_pair(pat.clone(), span);
        let dispatch = expr(
            ExprKind::Match {
                value: Box::new(name(&polled, span)),
                arms: vec![
                    (some, iteration),
                    (absent, expr(ExprKind::Break(None), span)),
                ],
            },
            span,
        );
        let poll = expr(
            ExprKind::Block {
                // Evaluating the call separately from the match copies the
                // element. No borrow of the sequence reaches the loop body.
                statements: vec![bind(&polled, option_ty, get, span)],
                tail: Some(Box::new(dispatch)),
            },
            span,
        );
        let mut start = bind(&index, index_ty, integer(0, span), span);
        if let Statement::Let { mutable, .. } = &mut start {
            *mutable = true;
        }
        statements.push(start);
        ExprKind::Block {
            statements,
            tail: Some(Box::new(expr(ExprKind::Loop(Box::new(poll)), span))),
        }
    }

    fn owned_loop_finish(&self, ty: &Type, source: &str, span: &Span) -> Expr {
        let finish = expr(ExprKind::Break(None), span);
        let Some(close) = self.exhaust_owned(ty, source, span) else {
            return finish;
        };
        expr(
            ExprKind::Block {
                statements: vec![Statement::Expr(close)],
                tail: Some(Box::new(finish)),
            },
            span,
        )
    }

    fn exhaust_owned(&self, ty: &Type, source: &str, span: &Span) -> Option<Expr> {
        if self.method_result(ty, GENERATOR_EXHAUST_METHOD) == Type::Infer {
            return None;
        }
        Some(receiver_call(
            name(source, span),
            Pass::Sink,
            GENERATOR_EXHAUST_METHOD,
            span,
        ))
    }

    fn simple_type(&self, value: &Expr) -> Type {
        estimate_type(
            value,
            &|name| {
                self.locals
                    .get(name)
                    .map(|local| &local.ty)
                    .or_else(|| self.params.get(name).map(|(ty, _)| ty))
                    .cloned()
            },
            self.function_results,
            self.record_fields,
        )
    }
}

fn field_projection(mut value: &Expr) -> Vec<&str> {
    let mut path = Vec::new();
    while let ExprKind::Field(base, field) = &value.kind {
        path.push(field.as_str());
        value = base;
    }
    path.reverse();
    path
}

fn sequence_loan_conflict(
    body: &mut Expr,
    source: &str,
    path: &[&str],
    scope: &Names,
    allow_length: bool,
) -> Option<(String, Span)> {
    let captures = |value: &Expr| {
        matches!(
            value.kind,
            ExprKind::Closure { .. } | ExprKind::Handle { .. }
        )
    };
    let mut conflict = None;
    walk_names(
        body,
        &mut |value, scope| {
            if conflict.is_some() {
                return;
            }
            if allow_length && captures(value) {
                // A length read in a closure or handler could capture the
                // sequence itself. Check mentions without the read exception.
                conflict = sequence_loan_conflict(value, source, path, scope, false);
            } else if allow_length
                && let ExprKind::Call {
                    callee,
                    types,
                    args,
                } = &mut value.kind
            {
                // A method name is not a projection. Only its receiver can
                // identify a disjoint place.
                if let ExprKind::Field(receiver, method) = &mut callee.kind {
                    if method != "len"
                        || !types.is_empty()
                        || !args.is_empty()
                        || !is_place(receiver)
                        || field_projection(receiver) != path
                    {
                        conflict = sequence_loan_conflict(receiver, source, path, scope, true);
                    }
                } else {
                    conflict = sequence_loan_conflict(callee, source, path, scope, true);
                }
                for arg in args {
                    if arg.explicit
                        && arg.pass == Pass::In
                        && arg.projections.is_empty()
                        && is_place(&arg.expr)
                        && field_projection(&arg.expr) == path
                    {
                        continue;
                    }
                    if conflict.is_none() {
                        conflict = sequence_loan_conflict(&mut arg.expr, source, path, scope, true);
                    }
                }
            } else if let ExprKind::Name(name) = &value.kind
                && scope.get(name).is_some_and(|binding| binding == source)
            {
                conflict = Some((name.clone(), value.span.clone()));
            }
        },
        &mut |value| {
            !allow_length
                || !(captures(value)
                    || matches!(&value.kind, ExprKind::Call { .. })
                    || (is_place(value)
                        && field_projection(value)
                            .iter()
                            .zip(path)
                            .any(|(a, b)| a != b)))
        },
        scope,
    );
    conflict
}

fn rename_reference(value: &mut Expr, names: &Names) {
    if let ExprKind::Name(name) = &mut value.kind
        && let Some(fresh) = names.get(name)
    {
        name.clone_from(fresh);
    }
}

pub(super) fn estimate_type(
    value: &Expr,
    binding_type: &impl Fn(&str) -> Option<Type>,
    function_results: &FunctionResults,
    record_fields: &RecordFields,
) -> Type {
    let estimate =
        |value: &Expr| estimate_type(value, binding_type, function_results, record_fields);
    match &value.kind {
        ExprKind::Name(name) => binding_type(name).unwrap_or(Type::Infer),
        ExprKind::Literal(Literal::Int(_)) => Type::named("i64"),
        ExprKind::Literal(Literal::Bool(_)) => Type::named("bool"),
        ExprKind::Literal(Literal::Float(_)) => Type::named("f64"),
        ExprKind::Struct { name, .. } => Type::named(name),
        ExprKind::Field(base, field) => match estimate(base) {
            Type::Named(name, args) => {
                let Some(record) = record_fields.get(&name) else {
                    return Type::Infer;
                };
                let Some(ty) = record.fields.get(field) else {
                    return Type::Infer;
                };
                if record.parameters.len() != args.len() {
                    Type::Infer
                } else if args.is_empty() {
                    ty.clone()
                } else {
                    substitute(ty, &record.parameters.iter().cloned().zip(args).collect())
                }
            }
            Type::Tuple(items) => field
                .parse::<usize>()
                .ok()
                .and_then(|index| items.get(index).cloned())
                .unwrap_or(Type::Infer),
            _ => Type::Infer,
        },
        ExprKind::Index(base, _) => fixed_array_item_type(&estimate(base))
            .cloned()
            .unwrap_or(Type::Infer),
        ExprKind::Unary(op, _) if op == YIELD_MARKER || op == BORROW_DELEGATE_MARKER => {
            Type::unit()
        }
        ExprKind::Unary(op, operand) => {
            if Pass::from_receiver_marker(op).is_some() {
                estimate(operand)
            } else if op == "!" {
                Type::named("bool")
            } else if let Some(operator) = NumericOperator::from_prefix(op) {
                operator
                    .fixed_operand_type(operand, estimate(operand))
                    .unwrap_or(Type::Infer)
            } else {
                conversion_result(op).unwrap_or(Type::Infer)
            }
        }
        ExprKind::Binary(op, left, right)
            if let Some(operator) = NumericOperator::from_spelling(op)
                && !needs_numeric_literal_context(left)
                && !needs_numeric_literal_context(right) =>
        {
            let ty = estimate(left);
            if operator.accepts(&ty) && ty == estimate(right) {
                match operator {
                    NumericOperator::Comparison => Type::named("bool"),
                    _ => ty,
                }
            } else {
                Type::Infer
            }
        }
        ExprKind::Try(operand) => match estimate(operand) {
            Type::Named(name, args) if matches!(name.as_str(), "Result" | "Option") => {
                args.into_iter().next().unwrap_or(Type::Infer)
            }
            _ => Type::Infer,
        },
        ExprKind::Block { tail, .. } => tail.as_deref().map_or_else(Type::unit, estimate),
        ExprKind::If {
            then, otherwise, ..
        } => {
            let yes = estimate(then);
            let no = otherwise.as_deref().map_or_else(Type::unit, estimate);
            if yes == no { yes } else { Type::Infer }
        }
        ExprKind::Match { arms, .. } => {
            let mut arm_types = arms.iter().map(|(_, body)| estimate(body));
            let first = arm_types.next().unwrap_or(Type::Infer);
            if arm_types.all(|ty| ty == first) {
                first
            } else {
                Type::Infer
            }
        }
        ExprKind::Call {
            callee,
            args,
            types,
        } => match &callee.kind {
            ExprKind::Name(function) => function_results
                .call(function, types, args, estimate)
                .or_else(|| {
                    if let [item] = types.as_slice()
                        && matches!(
                            (function.as_str(), args.len()),
                            ("ChunkSeq::new", 0) | ("ChunkSeq::with_capacity", 1)
                        )
                    {
                        Some(Type::Named("ChunkSeq".into(), vec![item.clone()]))
                    } else if args.len() == 1
                        && types.is_empty()
                        && binding_type(function).is_none()
                    {
                        conversion_result(function)
                    } else {
                        None
                    }
                })
                .unwrap_or(Type::Infer),
            ExprKind::Field(receiver, method) => {
                let ty = estimate(receiver);
                function_results.method(&ty, method).unwrap_or(Type::Infer)
            }
            _ => Type::Infer,
        },
        ExprKind::Tuple(values) => Type::Tuple(values.iter().map(estimate).collect()),
        _ => Type::Infer,
    }
}

fn conversion_result(name: &str) -> Option<Type> {
    vesper_core::numeric::conversion(name)
        .map(|(_, kind)| Type::named(kind.name()))
        .or_else(|| {
            vesper_core::numeric::float::float_conversion(name)
                .map(|(_, kind)| Type::named(kind.name()))
        })
}

fn fixed_array_item_type(ty: &Type) -> Option<&Type> {
    let Type::Tuple(items) = ty else {
        return None;
    };
    items
        .first()
        .filter(|item| is_copy_scalar_or_tuple(item) && items.iter().all(|other| other == *item))
}

#[derive(Clone, Copy)]
enum NumericOperator {
    Arithmetic,
    Comparison,
    IntegerOnly,
    Cast,
}

impl NumericOperator {
    fn from_prefix(op: &str) -> Option<Self> {
        match op {
            "-" => Some(Self::Arithmetic),
            "~" => Some(Self::IntegerOnly),
            _ => None,
        }
    }

    fn from_spelling(op: &str) -> Option<Self> {
        use vesper_core::numeric;

        match op {
            "+" | "-" | "*" | "/" | "%" => Some(Self::Arithmetic),
            "==" | "!=" | "<" | "<=" | ">" | ">=" => Some(Self::Comparison),
            _ if numeric::is_bit_operator(op)
                || numeric::wrapping_operator(op).is_some()
                || numeric::wrapping_shift(op).is_some()
                || numeric::saturating_operator(op).is_some() =>
            {
                Some(Self::IntegerOnly)
            }
            _ => None,
        }
    }

    fn accepts(self, ty: &Type) -> bool {
        use vesper_core::numeric::{FloatKind, IntegerKind};

        IntegerKind::from_type(ty).is_some()
            || (!matches!(self, Self::IntegerOnly) && FloatKind::from_type(ty).is_some())
    }

    fn fixed_operand_type(self, value: &Expr, ty: Type) -> Option<Type> {
        (self.accepts(&ty) && !needs_numeric_literal_context(value)).then_some(ty)
    }
}

fn take_literal_tail(
    value: &mut Expr,
    generated_at: &Span,
    accepts: fn(&Literal) -> bool,
) -> Option<Expr> {
    match &mut value.kind {
        ExprKind::Block {
            tail: Some(tail), ..
        } => take_literal_tail(tail, generated_at, accepts),
        ExprKind::Literal(literal) if accepts(literal) => Some(std::mem::replace(
            value,
            expr(ExprKind::Tuple(vec![]), generated_at),
        )),
        _ => None,
    }
}

/// A temporary would fix the width of these results before the operator's
/// usual type context is available. Direct literals can stay in the operator.
fn needs_numeric_literal_context(value: &Expr) -> bool {
    match &value.kind {
        ExprKind::Literal(Literal::Int(_) | Literal::Float(_)) => true,
        ExprKind::Unary(op, operand) if op == "-" => needs_numeric_literal_context(operand),
        ExprKind::Block { tail, .. } => tail.as_deref().is_some_and(needs_numeric_literal_context),
        ExprKind::If {
            then, otherwise, ..
        } => {
            needs_numeric_literal_context(then)
                || otherwise
                    .as_deref()
                    .is_some_and(needs_numeric_literal_context)
        }
        ExprKind::Match { arms, .. } => arms
            .iter()
            .any(|(_, arm)| needs_numeric_literal_context(arm)),
        _ => false,
    }
}

/// Visit references in an expression that stays in a single block, with
/// the split-block bindings masked by the expression's own binders.
fn walk_names(
    expression: &mut Expr,
    visit: &mut impl FnMut(&mut Expr, &Names),
    descend: &mut impl FnMut(&Expr) -> bool,
    names: &Names,
) {
    visit(expression, names);
    if !descend(expression) {
        return;
    }
    let mut walk = |value: &mut Expr, names: &Names| walk_names(value, visit, descend, names);
    match &mut expression.kind {
        ExprKind::Literal(_) | ExprKind::Name(_) => {}
        ExprKind::Tuple(values) => values.iter_mut().for_each(|value| walk(value, names)),
        ExprKind::Struct { fields, .. } => {
            fields.iter_mut().for_each(|(_, value)| walk(value, names))
        }
        ExprKind::Block { statements, tail } => {
            let mut names = names.clone();
            for statement in statements {
                match statement {
                    Statement::Expr(value) => walk(value, &names),
                    Statement::Let { pat, value, .. } => {
                        walk(value, &names);
                        hide(pat, &mut names);
                    }
                }
            }
            if let Some(tail) = tail {
                walk(tail, &names);
            }
        }
        ExprKind::Call { callee, args, .. } => {
            walk(callee, names);
            args.iter_mut().for_each(|arg| walk(&mut arg.expr, names));
        }
        ExprKind::Field(value, _) | ExprKind::Try(value) | ExprKind::Unary(_, value) => {
            walk(value, names)
        }
        ExprKind::Index(left, right)
        | ExprKind::Binary(_, left, right)
        | ExprKind::Assign(_, left, right) => {
            walk(left, names);
            walk(right, names);
        }
        ExprKind::If {
            condition,
            then,
            otherwise,
        } => {
            walk(condition, names);
            walk(then, names);
            if let Some(otherwise) = otherwise {
                walk(otherwise, names);
            }
        }
        ExprKind::Match { value, arms } => {
            walk(value, names);
            for (pattern, arm) in arms {
                let mut names = names.clone();
                hide(pattern, &mut names);
                walk(arm, &names);
            }
        }
        ExprKind::Closure { params, body, .. } => {
            let mut names = names.clone();
            for param in params {
                names.remove(&param.name);
            }
            walk(body, &names);
        }
        ExprKind::Handle {
            state,
            body,
            ret,
            ops,
            ..
        } => {
            let mut names = names.clone();
            if let Some((pattern, initial)) = state {
                walk(initial, &names);
                hide(pattern, &mut names);
            }
            walk(body, &names);
            for clause in std::iter::once(ret.as_mut()).chain(ops) {
                let mut names = names.clone();
                for pattern in &clause.pats {
                    hide(pattern, &mut names);
                }
                walk(&mut clause.body, &names);
            }
        }
        ExprKind::For { pat, iter, body } => {
            walk(iter, names);
            let mut names = names.clone();
            hide(pat, &mut names);
            walk(body, &names);
        }
        control @ (ExprKind::Loop(_)
        | ExprKind::Range { .. }
        | ExprKind::Break(_)
        | ExprKind::Continue
        | ExprKind::Return(_)) => {
            for value in control.control_children_mut().into_iter().flatten() {
                walk(value, names);
            }
        }
    }
}
