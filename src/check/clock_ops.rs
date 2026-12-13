//! Clock operations elaborate to checked functions over the private Later record.
//! The runtime driver passes the previous tick's value to a pure copy closure.
//! It never invokes a recursive step to construct its own input.
use super::{
    clock_quotient::{CODE, DELAYED},
    try_option,
};
use crate::ast::*;
use std::collections::{BTreeMap, BTreeSet};

const DELAY: &str = "delay";
const FORCE: &str = "force_tick";
const FIX: &str = "guarded_fix";
const BAD_CLOCK: &str = "clock operation requires a clock bound in this scope";
const GHOST_FORCE: &str = "ghost forcing requires universal quantification and a fresh clock";
const BAD_STEP: &str = "guarded_fix needs a pure copy step with no instantaneous cycle";
const DRIVER_PARAMETERS: usize = 3;
const STEP: usize = 2;

// Only these generated bodies may see the representation of Later. The
// constructor and projection are renamed before resolution and type checking.
const OPERATIONS: &str = r#"
fn delay[k: clock, T: mod affine](sink value: T) -> Later[k, T] { Payload { inner: value } }
fn force_tick[k: clock, T: mod affine](sink previous: Later[k, T]) -> T { previous.inner }
fn guarded_fix[k: clock, T: mod copy](seed: T, ticks: u64, step: copy fn(Later[k, T]) -> T) -> T {
    let mut state_value = seed;
    for i in 0..ticks {
        let previous: Later[k, T] = Payload { inner: state_value };
        state_value = step(previous);
    }
    state_value
}
"#;

pub(super) fn mismatch(expected: &Type, actual: &Type, span: Span) -> Option<Diagnostic> {
    match (expected, actual) {
        (Type::Named(name, a), Type::Named(other, b))
            if name == LATER_TYPE && other == name && a.first() != b.first() =>
        {
            Some(Diagnostic::new(
                CODE,
                "a delayed value cannot change its clock",
                span,
            ))
        }
        (Type::Function { params, .. }, Type::Function { .. }) if matches!(params.as_slice(), [(_, t)] if t.name() == LATER_TYPE) => {
            Some(Diagnostic::new(CODE, BAD_STEP, span))
        }
        _ => None,
    }
}

fn operation(e: &Expr) -> Option<(&str, &str)> {
    let ExprKind::Index(op, index) = &e.kind else {
        return None;
    };
    let (ExprKind::Name(op), ExprKind::Name(index)) = (&op.kind, &index.kind) else {
        return None;
    };
    matches!(op.as_str(), DELAY | FORCE | FIX).then_some((op, index))
}

fn private(name: &str) -> String {
    format!("$clock_{name}")
}

struct Scope<'a> {
    locals: Vec<String>,
    clocks: &'a BTreeSet<&'a str>,
    used: &'a mut BTreeSet<String>,
    dependencies: &'a mut BTreeSet<String>,
    steps: &'a mut BTreeMap<String, Span>,
    indirect: bool,
}

impl Scope<'_> {
    fn walk(&mut self, e: &mut Expr, ghost: bool, step: Option<&Span>) -> Result<(), Diagnostic> {
        let mark = self.locals.len();
        let result = self.walk_inner(e, ghost, step);
        self.locals.truncate(mark);
        result
    }

    fn walk_inner(
        &mut self,
        e: &mut Expr,
        ghost: bool,
        step: Option<&Span>,
    ) -> Result<(), Diagnostic> {
        let ghost = ghost
            || matches!(&e.kind, ExprKind::Unary(op, _) if
            matches!(op.as_str(), GHOST_LET_OPERATOR | GHOST_EXPR_OPERATOR | GHOST_ARG_OPERATOR));
        match &mut e.kind {
            ExprKind::Block { statements, tail } => {
                for s in statements {
                    match s {
                        Statement::Let { pat, value, .. } => {
                            self.walk(value, ghost, step)?;
                            self.locals.extend(pattern_names(pat));
                        }
                        Statement::Expr(value) => self.walk(value, ghost, step)?,
                    }
                }
                if let Some(value) = tail {
                    self.walk(value, ghost, step)?;
                }
                return Ok(());
            }
            ExprKind::Closure { params, .. } => {
                self.locals.extend(params.iter().map(|p| p.name.clone()))
            }
            ExprKind::For { pat, iter, body } => {
                self.walk(iter, ghost, step)?;
                self.locals.extend(pattern_names(pat));
                return self.walk(body, ghost, step);
            }
            ExprKind::Match { value, arms } => {
                self.walk(value, ghost, step)?;
                for (pat, arm) in arms {
                    let mark = self.locals.len();
                    self.locals.extend(pattern_names(pat));
                    self.walk(arm, ghost, step)?;
                    self.locals.truncate(mark);
                }
                return Ok(());
            }
            ExprKind::Handle {
                state,
                body,
                ret,
                ops,
                ..
            } => {
                if let Some((_, init)) = state {
                    self.walk(init, ghost, step)?;
                }
                self.walk(body, ghost, step)?;
                for clause in std::iter::once(ret.as_mut()).chain(ops) {
                    let mark = self.locals.len();
                    self.locals
                        .extend(clause.pats.iter().flat_map(pattern_names));
                    self.walk(&mut clause.body, ghost, step)?;
                    self.locals.truncate(mark);
                }
                return Ok(());
            }
            _ => {}
        }
        if let ExprKind::Call {
            callee,
            types,
            args,
        } = &mut e.kind
        {
            if let Some((op, clock)) = operation(callee) {
                if !self.clocks.contains(clock) {
                    return Err(Diagnostic::new(CODE, BAD_CLOCK, callee.span.clone()));
                }
                if ghost && op != DELAY {
                    return Err(Diagnostic::new(CODE, GHOST_FORCE, e.span.clone()));
                }
                let driver = op == FIX;
                if driver
                    && (args.len() != DRIVER_PARAMETERS
                        || !matches!(&args[STEP].expr.kind,
                    ExprKind::Closure { mode: None | Some(Mode::Copy), effects, .. } if effects.instances.is_empty() && effects.tail.is_none()))
                {
                    return Err(Diagnostic::new(CODE, BAD_STEP, e.span.clone()));
                }
                self.used.insert(op.to_owned());
                *types = vec![Type::named(clock)];
                callee.kind = ExprKind::Name(private(op));
                for (i, arg) in args.iter_mut().enumerate() {
                    let origin = if driver && i == STEP {
                        Some(&e.span)
                    } else {
                        step
                    };
                    self.walk(&mut arg.expr, ghost, origin)?;
                }
                return Ok(());
            }
            if let ExprKind::Name(n) = &callee.kind
                && !self.locals.contains(n)
            {
                self.dependencies.insert(n.clone());
                if let Some(span) = step {
                    self.steps.entry(n.clone()).or_insert_with(|| span.clone());
                }
            } else if let Some(span) = step {
                return Err(Diagnostic::new(CODE, BAD_STEP, span.clone()));
            } else {
                self.indirect = true;
            }
        }
        for child in try_option::children(e) {
            self.walk(child, ghost, step)?;
        }
        Ok(())
    }
}

fn prepare(body: &mut Expr, base: usize) {
    body.span = (body.span.start + base)..(body.span.end + base);
    match &mut body.kind {
        ExprKind::Struct { name, fields } => {
            *name = LATER_TYPE.into();
            fields[0].0 = DELAYED.into();
        }
        ExprKind::Field(_, field) => *field = DELAYED.into(),
        ExprKind::Block { statements, .. } => {
            for stmt in statements {
                if let Statement::Let { pat, .. } = stmt {
                    pat.span = (pat.span.start + base)..(pat.span.end + base);
                }
            }
        }
        ExprKind::For { pat, .. } => pat.span = (pat.span.start + base)..(pat.span.end + base),
        _ => {}
    }
    for child in try_option::children(body) {
        prepare(child, base);
    }
}

pub(super) fn elaborate(module: &mut Module) -> Result<(), Diagnostic> {
    let mut used = BTreeSet::new();
    let mut dependencies = BTreeMap::<String, BTreeSet<String>>::new();
    let mut step_calls = BTreeMap::new();
    let mut unverified = BTreeSet::new();
    let mut base = 0;
    for item in &mut module.items {
        let functions: &mut [Function] = match item {
            Item::Function(f) => std::slice::from_mut(f.as_mut()),
            Item::Impl { methods, .. } => methods,
            Item::Trait(t) => &mut t.methods,
            Item::Conformance(c) => &mut c.methods,
            _ => continue,
        };
        for f in functions {
            base = base.max(f.span.end);
            let Some(body) = &mut f.body else { continue };
            let clocks = module
                .trait_bounds
                .iter()
                .filter(|b| b.owner == f.name && b.trait_ref.name == CLOCK_BOUND_TYPE)
                .map(|b| b.param.as_str())
                .collect();
            let ghost = module
                .trait_bounds
                .iter()
                .any(|b| b.owner == f.name && b.trait_ref.name == GHOST_DECL);
            let mut scope = Scope {
                locals: f.params.iter().map(|p| p.name.clone()).collect(),
                clocks: &clocks,
                used: &mut used,
                dependencies: dependencies.entry(f.name.clone()).or_default(),
                steps: &mut step_calls,
                indirect: false,
            };
            scope.walk(body, ghost, None)?;
            if scope.indirect || !f.effects.instances.is_empty() || f.effects.tail.is_some() {
                unverified.insert(f.name.clone());
            }
        }
    }
    if used.is_empty() {
        return Ok(());
    }

    // The feedback edge runs through the previous tick. Evaluate every
    // instantaneous dependency reachable from the step in topological order.
    let mut pending = step_calls;
    let mut reachable = BTreeMap::new();
    while let Some((n, origin)) = pending.pop_first() {
        if reachable.contains_key(&n) {
            continue;
        }
        let Some(calls) = dependencies.get(&n) else {
            if crate::numeric::wrapping_intrinsic(&n).is_some() {
                continue;
            }
            return Err(Diagnostic::new(CODE, BAD_STEP, origin));
        };
        if unverified.contains(&n) {
            return Err(Diagnostic::new(CODE, BAD_STEP, origin));
        }
        for call in calls {
            pending
                .entry(call.clone())
                .or_insert_with(|| origin.clone());
        }
        reachable.insert(n, origin);
    }
    while !reachable.is_empty() {
        let ready: Vec<_> = reachable
            .keys()
            .filter(|n| dependencies[*n].iter().all(|m| !reachable.contains_key(m)))
            .cloned()
            .collect();
        if ready.is_empty() {
            let origin = reachable
                .values()
                .min_by_key(|span| span.start)
                .expect("cycle");
            return Err(Diagnostic::new(CODE, BAD_STEP, origin.clone()));
        }
        for n in ready {
            reachable.remove(&n);
        }
    }
    let prelude = crate::parser::parse(OPERATIONS);
    debug_assert!(prelude.diagnostics.is_empty(), "{:?}", prelude.diagnostics);
    for item in prelude.module.items {
        if let Item::Function(mut f) = item
            && used.contains(&f.name)
        {
            f.name = private(&f.name);
            f.span = (f.span.start + base)..(f.span.end + base);
            for p in &mut f.params {
                p.span = (p.span.start + base)..(p.span.end + base);
            }
            if let Some(body) = &mut f.body {
                prepare(body, base);
            }
            module.items.push(Item::Function(f));
        }
    }
    Ok(())
}
